//! Private, versioned text snapshots of explicitly saved Agent conversations.

use super::{SavedConversation, SavedSceneKey};
use crate::scene_editor::agent_panel::{PROMPT_CHARS, REPLY_CHARS, TURN_LIMIT};
use rustix::fd::OwnedFd;
use rustix::fs::{
    fchmod, flock, fstat, fsync, mkdirat, open, openat, renameat, statat, unlinkat, AtFlags,
    FileType, FlockOperation, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

const VERSION: u32 = 1;
const MAX_RECORD: usize = 512 * 1024;
const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const PRIVATE_FILE: Mode = Mode::RUSR.union(Mode::WUSR);

pub(super) struct Store {
    directory: PathBuf,
    identity: SlotIdentity,
    record_name: String,
}

pub(super) struct Observation {
    pub(super) stamp: Option<[u8; 32]>,
    pub(super) conversation: Result<Option<SavedConversation>, String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotIdentity {
    project_root: Vec<u8>,
    folder_identity: [u64; 2],
    filename: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    version: u32,
    slot: SlotIdentity,
    scene_id: String,
    saved_sha256: [u8; 32],
    publication: String,
    conversation: T,
}

impl Store {
    pub(super) fn for_scene(
        project_root: &Path,
        folder_identity: [u64; 2],
        exact_filename: &OsStr,
    ) -> Result<Self, String> {
        let directory = if let Some(path) = std::env::var_os("ROT_EDITOR_STATE") {
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err("ROT_EDITOR_STATE must be absolute to save conversations.".into());
            }
            path.parent()
                .ok_or("Editor state has no parent directory.")?
                .join("agent-conversations")
        } else {
            rot_support::platform::dirs::state_dir_raw()
                .ok_or("Cannot locate private local conversation storage.")?
                .join("rot")
                .join("agent-conversations")
        };
        Self::at(directory, project_root, folder_identity, exact_filename)
    }

    fn at(
        directory: PathBuf,
        project_root: &Path,
        folder_identity: [u64; 2],
        exact_filename: &OsStr,
    ) -> Result<Self, String> {
        if !directory.is_absolute() {
            return Err("The local conversation folder must be absolute.".into());
        }
        if !project_root.is_absolute()
            || Path::new(exact_filename).file_name() != Some(exact_filename)
            || exact_filename.as_bytes().contains(&0)
        {
            return Err("Open a saved scene in a verified project folder first.".into());
        }
        if directory.starts_with(project_root) {
            return Err(inside_project().to_string());
        }
        let identity = SlotIdentity {
            project_root: project_root.as_os_str().as_bytes().to_vec(),
            folder_identity,
            filename: exact_filename.as_bytes().to_vec(),
        };
        let mut hash = Sha256::new();
        for field in [
            b"rot-agent-conversation-slot-v1".as_slice(),
            &identity.project_root,
            &identity.filename,
            &folder_identity[0].to_be_bytes(),
            &folder_identity[1].to_be_bytes(),
        ] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field);
        }
        let record_name = format!("{:x}.json", hash.finalize());
        Ok(Self {
            directory,
            identity,
            record_name,
        })
    }

    pub(super) fn load(&self, key: &SavedSceneKey) -> Result<Observation, String> {
        self.check_key(key)?;
        let bytes = self
            .open_directory(false)
            .and_then(|dir| dir.map_or(Ok(None), |dir| self.read_record(&dir)))
            .map_err(|error| format!("Could not read the saved conversation. {error}"))?;
        Ok(match bytes {
            Some(bytes) => Observation {
                stamp: Some(Sha256::digest(&bytes).into()),
                conversation: self.decode(key, &bytes),
            },
            None => Observation {
                stamp: None,
                conversation: Ok(None),
            },
        })
    }

    pub(super) fn save(
        &self,
        key: &SavedSceneKey,
        conversation: &SavedConversation,
        expected: Option<[u8; 32]>,
    ) -> Result<[u8; 32], String> {
        self.check_key(key)?;
        check_text(conversation)?;
        // A second publication with the same text must still invalidate an old Forget.
        let publication = crate::connection::unpredictable()
            .map_err(|error| format!("Could not prepare the saved conversation. {error}"))?;
        let temporary_name = format!(".{publication}.tmp");
        let record = Record {
            version: VERSION,
            slot: self.identity.clone(),
            scene_id: key.scene_id.clone(),
            saved_sha256: key.saved_digest,
            publication,
            conversation,
        };
        let bytes =
            serde_json::to_vec(&record).map_err(|_| "Could not encode the saved conversation.")?;
        if bytes.len() > MAX_RECORD {
            return Err("The conversation is too large to save.".into());
        }
        let dir = self
            .open_directory(expected.is_none())
            .map_err(|error| format!("Could not open private conversation storage. {error}"))?
            .ok_or_else(|| changed_record().to_string())?;
        self.publish(&dir, &temporary_name, &bytes, expected)
            .map_err(|error| format!("Could not save the conversation. {error}"))?;
        Ok(Sha256::digest(&bytes).into())
    }

    pub(super) fn forget(&self, expected: Option<[u8; 32]>) -> Result<bool, String> {
        let remove = || -> io::Result<bool> {
            let Some(dir) = self.open_directory(false)? else {
                return Ok(false);
            };
            let _lock = lock_directory(&dir)?;
            let Some(current) = self.record_stamp(&dir)? else {
                return Ok(false);
            };
            if Some(current) != expected {
                return Err(changed_record());
            }
            unlinkat(&dir, self.record_name.as_str(), AtFlags::empty())?;
            fsync(&dir)?;
            Ok(true)
        };
        remove().map_err(|error| format!("Could not forget the saved conversation. {error}"))
    }

    fn check_key(&self, key: &SavedSceneKey) -> Result<(), String> {
        if key.file.as_bytes() != self.identity.filename.as_slice()
            || rot_scene::validate_id(&key.scene_id).is_err()
        {
            return Err("The saved scene does not match this conversation slot.".into());
        }
        Ok(())
    }

    fn decode(
        &self,
        key: &SavedSceneKey,
        bytes: &[u8],
    ) -> Result<Option<SavedConversation>, String> {
        let record: Record<SavedConversation> =
            serde_json::from_slice(bytes).map_err(|_| "The saved conversation is malformed.")?;
        if record.version != VERSION {
            return Err("This version of Rot cannot read the saved conversation.".into());
        }
        if record.slot != self.identity {
            return Err(
                "The saved conversation belongs to a different project or filename.".into(),
            );
        }
        if rot_scene::validate_id(&record.scene_id).is_err()
            || record.publication.len() != 64
            || !record
                .publication
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err("The saved conversation is malformed.".into());
        }
        check_text(&record.conversation)?;
        Ok(
            (record.scene_id == key.scene_id && record.saved_sha256 == key.saved_digest)
                .then_some(record.conversation),
        )
    }

    fn open_directory(&self, create: bool) -> io::Result<Option<OwnedFd>> {
        let mut dir = open("/", DIRECTORY, Mode::empty())?;
        let mut stat = fstat(&dir)?;
        for component in self.directory.components() {
            let name = match component {
                Component::RootDir => continue,
                Component::Normal(name) => name,
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput,
                    "The local conversation folder must use an absolute path without parent traversal.")),
            };
            dir = match openat(&dir, name, DIRECTORY, Mode::empty()) {
                Err(Errno::NOENT) if create => {
                    match mkdirat(&dir, name, Mode::RWXU) {
                        Ok(()) => fsync(&dir)?,
                        Err(Errno::EXIST) => {}
                        Err(error) => return Err(error.into()),
                    }
                    openat(&dir, name, DIRECTORY, Mode::empty())?
                }
                Err(Errno::NOENT) => return Ok(None),
                result => result?,
            };
            stat = fstat(&dir)?;
            if [stat.st_dev, stat.st_ino] == self.identity.folder_identity {
                return Err(inside_project());
            }
        }
        verify_private(&stat, FileType::Directory)?;
        Ok(Some(dir))
    }

    fn record_metadata(&self, dir: &OwnedFd) -> io::Result<Option<Stat>> {
        match statat(dir, self.record_name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => {
                verify_private(&stat, FileType::RegularFile)?;
                Ok(Some(stat))
            }
            Err(Errno::NOENT) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn read_record(&self, dir: &OwnedFd) -> io::Result<Option<Vec<u8>>> {
        if self.record_metadata(dir)?.is_none() {
            return Ok(None);
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match openat(dir, self.record_name.as_str(), flags, Mode::empty()) {
            Err(Errno::NOENT) => return Ok(None),
            result => result?,
        };
        let stat = fstat(&fd)?;
        verify_private(&stat, FileType::RegularFile)?;
        let size = usize::try_from(stat.st_size).map_err(|_| oversized_record())?;
        if size > MAX_RECORD {
            return Err(oversized_record());
        }
        let mut bytes = Vec::with_capacity(size);
        File::from(fd)
            .take(MAX_RECORD as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_RECORD {
            return Err(oversized_record());
        }
        Ok(Some(bytes))
    }

    fn record_stamp(&self, dir: &OwnedFd) -> io::Result<Option<[u8; 32]>> {
        Ok(self
            .read_record(dir)?
            .map(|bytes| Sha256::digest(bytes).into()))
    }

    fn publish(
        &self,
        dir: &OwnedFd,
        temporary_name: &str,
        bytes: &[u8],
        expected: Option<[u8; 32]>,
    ) -> io::Result<()> {
        let _lock = lock_directory(dir)?;
        if self.record_stamp(dir)? != expected {
            return Err(changed_record());
        }
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut file = File::from(openat(dir, temporary_name, flags, PRIVATE_FILE)?);
        let result = (|| -> io::Result<()> {
            fchmod(&file, PRIVATE_FILE)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            renameat(dir, temporary_name, dir, self.record_name.as_str())?;
            fsync(dir)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = unlinkat(dir, temporary_name, AtFlags::empty());
        }
        result
    }
}

fn check_text(conversation: &SavedConversation) -> Result<(), String> {
    let fits = |text: &str, limit: usize| text.chars().take(limit + 1).count() <= limit;
    if fits(&conversation.draft, PROMPT_CHARS)
        && conversation.recent.len() <= TURN_LIMIT
        && conversation.recent.iter().all(|turn| {
            fits(&turn.prompt, PROMPT_CHARS)
                && turn.reply.as_deref().is_none_or(|reply| {
                    fits(reply, REPLY_CHARS)
                        || reply
                            .strip_suffix('…')
                            .is_some_and(|prefix| fits(prefix, REPLY_CHARS))
                })
        })
    {
        return Ok(());
    }
    Err("The saved conversation exceeds its text limit.".into())
}

struct DirectoryLock<'a> {
    dir: &'a OwnedFd,
}

impl Drop for DirectoryLock<'_> {
    fn drop(&mut self) {
        // A forked child may still hold this open file description until exec.
        let _ = flock(self.dir, FlockOperation::Unlock);
    }
}

fn lock_directory(dir: &OwnedFd) -> io::Result<DirectoryLock<'_>> {
    match flock(dir, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(DirectoryLock { dir }),
        Err(Errno::WOULDBLOCK) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Another editor is saving a conversation. Try again.",
        )),
        Err(error) => Err(error.into()),
    }
}

fn verify_private(stat: &Stat, kind: FileType) -> io::Result<()> {
    if FileType::from_raw_mode(stat.st_mode) != kind
        || stat.st_uid != rustix::process::geteuid().as_raw()
        || stat.st_mode & 0o077 != 0
        || (kind == FileType::RegularFile && stat.st_nlink != 1)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Local conversation storage must be owned by this user and private, with no links.",
        ));
    }
    Ok(())
}

fn oversized_record() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "The saved conversation is too large.",
    )
}

fn changed_record() -> io::Error {
    io::Error::other("The saved conversation changed. Reopen this scene before saving or forgetting the conversation.")
}

fn inside_project() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Choose local conversation storage outside the project folder.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::agent_panel::Provider;
    use std::collections::VecDeque;
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

    fn fixture() -> (tempfile::TempDir, Store, SavedSceneKey) {
        let root = tempfile::tempdir().unwrap();
        let key = SavedSceneKey {
            file: OsString::from_vec(b"lift-\xff.scene.json".to_vec()),
            scene_id: "lift".into(),
            saved_digest: [9; 32],
        };
        let store = Store::at(
            root.path().join("private").join("agent-conversations"),
            &root.path().join("project"),
            [16, 64],
            &key.file,
        )
        .unwrap();
        (root, store, key)
    }

    fn snapshot() -> SavedConversation {
        SavedConversation {
            provider: Some(Provider::ClaudeCode),
            draft: "What about the Sliding Gate?".into(),
            asset_attachment: None,
            model_overrides: Default::default(),
            recent: VecDeque::from([super::super::SavedTurn {
                provider: Provider::Codex,
                prompt: "Find the lift".into(),
                reply: Some("Found Lift Dock".into()),
                game_capture: None,
            }]),
        }
    }

    #[test]
    fn opening_saved_chat_with_a_new_attachment_keeps_its_text_and_attachment() {
        use crate::scene_editor::agent_panel::{AssetAttachmentCategory, AssetAttachmentKey};

        let (_root, store, key) = fixture();
        let saved = snapshot();
        store.save(&key, &saved, None).unwrap();
        let mut panel = super::super::AgentPanel::default();
        assert!(panel.attach_asset(AssetAttachmentKey {
            id: "gate-latch".into(),
            category: AssetAttachmentCategory::Imported,
        }));
        let restored = store.load(&key).unwrap().conversation.unwrap().unwrap();
        panel.restore_observed_conversation(restored);
        assert_eq!(panel.draft, saved.draft);
        assert_eq!(panel.selected_provider, saved.provider);
        assert_eq!(panel.attached_asset_id(), Some("gate-latch"));
    }

    #[test]
    fn restores_text_only_in_the_matching_scene_and_project() {
        let (root, store, mut key) = fixture();
        let empty = store.load(&key).unwrap();
        assert!(empty.stamp.is_none() && empty.conversation.unwrap().is_none());
        assert!(!store.directory.exists());

        let expected = snapshot();
        let stamp = store.save(&key, &expected, empty.stamp).unwrap();
        let loaded = store.load(&key).unwrap();
        assert_eq!(loaded.stamp, Some(stamp));
        let restored = loaded.conversation.unwrap().unwrap();
        assert_eq!(restored.draft, expected.draft);
        assert_eq!(restored.provider, expected.provider);
        assert_eq!(restored.recent[0].provider, expected.recent[0].provider);
        assert_eq!(restored.recent[0].prompt, expected.recent[0].prompt);
        assert_eq!(restored.recent[0].reply, expected.recent[0].reply);
        assert!(restored.recent[0].game_capture.is_none());
        let path = store.directory.join(&store.record_name);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&store.directory).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let record: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(record["conversation"]["recent"][0]
            .get("game_capture")
            .is_none());

        key.saved_digest = [10; 32];
        let changed = store.load(&key).unwrap();
        assert_eq!(changed.stamp, Some(stamp));
        assert!(changed.conversation.unwrap().is_none());
        key.saved_digest = [9; 32];
        key.scene_id = "river".into();
        assert!(store.load(&key).unwrap().conversation.unwrap().is_none());

        for (project, identity, filename) in [
            (root.path().join("copy"), [16, 64], key.file.clone()),
            (root.path().join("project"), [16, 65], key.file.clone()),
            (
                root.path().join("project"),
                [16, 64],
                "lift.scene.json".into(),
            ),
        ] {
            let other = Store::at(store.directory.clone(), &project, identity, &filename).unwrap();
            assert_ne!(other.record_name, store.record_name);
            key.file = filename;
            assert!(other.load(&key).unwrap().stamp.is_none());
        }
    }

    #[test]
    fn forget_refuses_a_replacement_even_when_the_text_is_identical() {
        let (_root, store, key) = fixture();
        let original = store.load(&key).unwrap().stamp;
        let text = snapshot();
        store.save(&key, &text, original).unwrap();
        let first = store.load(&key).unwrap().stamp;
        assert!(store.forget(original).unwrap_err().contains("Reopen"));
        let second = store.save(&key, &text, first).unwrap();
        assert_ne!(Some(second), first);
        assert!(store.forget(first).unwrap_err().contains("Reopen"));
        let reopened = store.load(&key).unwrap();
        assert_eq!(reopened.stamp, Some(second));
        assert_eq!(fs::read_dir(&store.directory).unwrap().count(), 1);
        assert!(store.forget(reopened.stamp).unwrap());
        assert!(store.load(&key).unwrap().stamp.is_none());
        assert!(!store.forget(Some(second)).unwrap());
    }

    #[test]
    fn stale_save_cannot_replace_a_later_publication_or_recreate_a_forgotten_record() {
        let (root, store, key) = fixture();
        let other = Store::at(
            store.directory.clone(),
            &root.path().join("project"),
            [16, 64],
            &key.file,
        )
        .unwrap();
        let old_text = snapshot();
        let mut newer_text = snapshot();
        newer_text.draft = "The newer window's draft".into();
        let originally_absent = store.load(&key).unwrap().stamp;
        let first = store.save(&key, &old_text, originally_absent).unwrap();
        let error = other
            .save(&key, &newer_text, originally_absent)
            .unwrap_err();
        assert!(error.contains("Reopen"), "{error}");
        let observed = other.load(&key).unwrap().stamp;
        let second = other.save(&key, &newer_text, observed).unwrap();
        let error = store.save(&key, &old_text, Some(first)).unwrap_err();
        assert!(error.contains("Reopen"), "{error}");
        let current = store.load(&key).unwrap();
        assert_eq!(current.stamp, Some(second));
        assert_eq!(
            current.conversation.unwrap().unwrap().draft,
            newer_text.draft
        );
        assert!(other.forget(current.stamp).unwrap());
        let error = store.save(&key, &old_text, Some(second)).unwrap_err();
        assert!(error.contains("Reopen"), "{error}");
        assert!(store.load(&key).unwrap().stamp.is_none());
    }

    #[test]
    fn publication_releases_a_directory_description_with_a_retained_duplicate() {
        let (_root, store, key) = fixture();
        let text = snapshot();
        let stamp = store.save(&key, &text, None).unwrap();

        let dir = store.open_directory(false).unwrap().unwrap();
        // dup shares the open file description just as a child does before exec.
        let retained = rustix::io::dup(&dir).unwrap();
        let bytes = store.read_record(&dir).unwrap().unwrap();
        store
            .publish(&dir, ".current.tmp", &bytes, Some(stamp))
            .unwrap();
        drop(dir);
        let error = store.save(&key, &text, None).unwrap_err();
        assert!(error.contains("Reopen"), "{error}");

        let dir = store.open_directory(false).unwrap().unwrap();
        let retained_after_refusal = rustix::io::dup(&dir).unwrap();
        let error = store.publish(&dir, ".stale.tmp", &bytes, None).unwrap_err();
        assert!(error.to_string().contains("Reopen"), "{error}");
        drop(dir);
        assert!(store.forget(Some(stamp)).unwrap());
        assert!(store.load(&key).unwrap().stamp.is_none());

        drop((retained, retained_after_refusal));
    }

    #[test]
    fn contention_is_retryable_and_does_not_block_the_editor() {
        let (_root, store, key) = fixture();
        let text = snapshot();
        let stamp = store.save(&key, &text, None).unwrap();
        let other = store.open_directory(false).unwrap().unwrap();
        let lock = lock_directory(&other).unwrap();
        assert!(store
            .save(&key, &text, Some(stamp))
            .unwrap_err()
            .contains("Try again"));
        assert!(store.forget(Some(stamp)).unwrap_err().contains("Try again"));
        drop(lock);
        assert!(store.forget(Some(stamp)).unwrap());
    }

    #[test]
    fn refuses_storage_inside_the_project_before_creating_directories() {
        let (root, _store, key) = fixture();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let metadata = fs::metadata(&project).unwrap();
        let identity = [metadata.dev(), metadata.ino()];
        let directory = project.join("private").join("agent-conversations");
        assert!(Store::at(directory.clone(), &project, identity, &key.file).is_err());

        // A path may reach the verified project inode through another mount.
        let store = Store::at(directory, &root.path().join("alias"), identity, &key.file).unwrap();
        assert!(store
            .save(&key, &snapshot(), None)
            .unwrap_err()
            .contains("outside"));
        assert!(!project.join("private").exists());
    }

    #[test]
    fn refuses_malformed_foreign_oversized_or_unsafe_records() {
        let (root, store, key) = fixture();
        let text = snapshot();
        store.save(&key, &text, None).unwrap();
        let path = store.directory.join(&store.record_name);
        let good = fs::read(&path).unwrap();
        fs::write(&path, b"not JSON").unwrap();
        let damaged = store.load(&key).unwrap();
        assert!(damaged.conversation.is_err() && damaged.stamp.is_some());
        assert!(store.forget(damaged.stamp).unwrap());

        for change in ["version", "slot", "game_capture"] {
            let observed = store.load(&key).unwrap().stamp;
            store.save(&key, &text, observed).unwrap();
            let mut record: serde_json::Value = serde_json::from_slice(&good).unwrap();
            match change {
                "version" => record["version"] = (VERSION + 1).into(),
                "slot" => record["slot"]["folder_identity"][1] = 65.into(),
                _ => record["conversation"]["recent"][0]["game_capture"] = true.into(),
            }
            fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
            assert!(store.load(&key).unwrap().conversation.is_err(), "{change}");
        }
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_RECORD as u64 + 1)
            .unwrap();
        assert!(store.load(&key).is_err());

        fs::remove_file(&path).unwrap();
        let target = root.path().join("target.json");
        fs::write(&target, &good).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&target, &path).unwrap();
        assert!(store.load(&key).is_err());
        assert!(store.save(&key, &text, None).is_err());
        assert_eq!(fs::read(&target).unwrap(), good);
        fs::remove_file(&path).unwrap();
        fs::hard_link(&target, &path).unwrap();
        assert!(store.load(&key).is_err());
        fs::remove_file(&path).unwrap();
        fs::set_permissions(&store.directory, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(store.save(&key, &text, None).is_err());
    }

    #[test]
    fn allows_the_display_truncation_ellipsis_and_bounds_the_rest() {
        let (_root, store, key) = fixture();
        let mut text = snapshot();
        text.recent[0].reply = Some(format!("{}…", "é".repeat(REPLY_CHARS)));
        let stamp = store.save(&key, &text, None).unwrap();
        assert!(store.load(&key).unwrap().conversation.unwrap().is_some());
        text.recent[0].reply = Some("é".repeat(REPLY_CHARS + 1));
        assert!(store.save(&key, &text, Some(stamp)).is_err());
    }
}
