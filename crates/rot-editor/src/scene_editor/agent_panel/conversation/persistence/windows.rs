//! Windows owner-private conversation storage.

use super::{changed_record, Store, MAX_RECORD};
use rot_support::platform::ipc::{FileStamp, PrivateDir};
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, fs::File, io, os::windows::ffi::OsStrExt, path::PathBuf};

pub(super) type FolderIdentity = [u64; 3];
const LOCK_NAME: &str = "conversation.lock";

pub(super) fn default_directory() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Rot-Agent-Conversations"))
}

pub(super) fn os_bytes(value: &OsStr) -> Vec<u8> {
    value.encode_wide().flat_map(u16::to_le_bytes).collect()
}

impl Store {
    pub(super) fn open_directory(&self, create: bool) -> io::Result<Option<PrivateDir>> {
        PrivateDir::open_outside(&self.directory, self.identity.folder_identity, create)
    }

    pub(super) fn read_record(&self, dir: &PrivateDir) -> io::Result<Option<Vec<u8>>> {
        Ok(self.read_entry(dir)?.map(|(bytes, _)| bytes))
    }

    pub(super) fn publish(
        &self,
        dir: &PrivateDir,
        _publication: &str,
        bytes: &[u8],
        expected: Option<[u8; 32]>,
    ) -> io::Result<()> {
        let _lock = lock_directory(dir)?;
        let previous = self.read_entry(dir)?;
        check_stamp(
            previous.as_ref().map(|(bytes, _)| bytes.as_slice()),
            expected,
        )?;
        dir.publish(&self.record_name, bytes, previous.map(|(_, leaf)| leaf))?;
        Ok(())
    }

    pub(super) fn remove_record(&self, expected: Option<[u8; 32]>) -> io::Result<bool> {
        let Some(dir) = self.open_directory(false)? else {
            return Ok(false);
        };
        let _lock = lock_directory(&dir)?;
        let Some((bytes, leaf)) = self.read_entry(&dir)? else {
            return Ok(false);
        };
        check_stamp(Some(&bytes), expected)?;
        dir.remove_if_same(&self.record_name, leaf)?;
        Ok(true)
    }

    fn read_entry(&self, dir: &PrivateDir) -> io::Result<Option<(Vec<u8>, FileStamp)>> {
        match dir.read_file(&self.record_name, MAX_RECORD) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            result => result.map(Some),
        }
    }
}

fn check_stamp(bytes: Option<&[u8]>, expected: Option<[u8; 32]>) -> io::Result<()> {
    let current: Option<[u8; 32]> = bytes.map(|bytes| Sha256::digest(bytes).into());
    if current != expected {
        return Err(changed_record());
    }
    Ok(())
}

struct DirectoryLock(File);

impl Drop for DirectoryLock {
    fn drop(&mut self) {
        // Closing the handle may release the Windows byte lock asynchronously.
        let _ = self.0.unlock();
    }
}

fn lock_directory(dir: &PrivateDir) -> io::Result<DirectoryLock> {
    dir.try_empty_lock(LOCK_NAME)?
        .map(DirectoryLock)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "Another editor is saving a conversation. Try again.",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::agent_panel::conversation::{
        SavedConversation, SavedSceneKey, SavedTurn,
    };
    use crate::scene_editor::agent_panel::Provider;
    use std::{
        collections::VecDeque, ffi::OsString, fs, os::windows::ffi::OsStringExt, path::Path,
    };

    fn fixture() -> (tempfile::TempDir, PathBuf, Store, SavedSceneKey) {
        let profile = tempfile::Builder::new()
            .prefix("rot-conversation-")
            .tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap())
            .unwrap();
        let path = profile.path().join("Project");
        fs::create_dir(&path).unwrap();
        let project = path.canonicalize().unwrap();
        let folder = crate::platform::file_identity::open_directory(&project).unwrap();
        let id = fs_id::FileID::new(&folder).unwrap();
        let file_id = id.internal_file_id();
        let key = SavedSceneKey {
            // Keep the exact UTF-16 units, including a filename that cannot be
            // losslessly converted to a Rust string.
            file: OsString::from_wide(&[b'L' as u16, 0xd800, b'.' as u16, b'j' as u16]),
            scene_id: "lift".into(),
            saved_digest: [9; 32],
        };
        let store = Store::at(
            profile.path().join("state").join("agent-conversations"),
            &project,
            [id.storage_id(), file_id as u64, (file_id >> 64) as u64],
            &key.file,
        )
        .unwrap();
        (profile, project, store, key)
    }

    fn snapshot() -> SavedConversation {
        SavedConversation {
            provider: Some(Provider::Codex),
            draft: "What about the gate?".into(),
            asset_attachment: None,
            model_overrides: Default::default(),
            recent: VecDeque::from([SavedTurn {
                provider: Provider::Codex,
                prompt: "Find the lift".into(),
                reply: Some("Found Lift Dock".into()),
                game_capture: None,
            }]),
        }
    }

    #[test]
    fn windows_conversation_recovers_text_only_for_the_exact_saved_slot() {
        let (profile, project, store, mut key) = fixture();
        let empty = store.load(&key).unwrap();
        assert!(empty.stamp.is_none() && empty.conversation.unwrap().is_none());
        assert!(!profile.path().join("state").exists());

        let expected = snapshot();
        let stamp = store.save(&key, &expected, None).unwrap();
        let observed = store.load(&key).unwrap();
        assert_eq!(observed.stamp, Some(stamp));
        let restored = observed.conversation.unwrap().unwrap();
        assert_eq!(restored.draft, expected.draft);
        assert_eq!(restored.provider, expected.provider);
        assert_eq!(restored.recent[0].prompt, expected.recent[0].prompt);
        assert_eq!(restored.recent[0].reply, expected.recent[0].reply);
        let record: serde_json::Value =
            serde_json::from_slice(&fs::read(store.directory.join(&store.record_name)).unwrap())
                .unwrap();
        assert_eq!(
            record["slot"]["filename"],
            serde_json::json!([76, 0, 0, 216, 46, 0, 106, 0])
        );
        assert_eq!(
            record["slot"]["project_root"],
            serde_json::json!(os_bytes(project.as_os_str()))
        );
        assert!(record["conversation"].get("asset_attachment").is_none());
        assert!(record["conversation"].get("model_overrides").is_none());
        assert!(record["conversation"]["recent"][0]
            .get("game_capture")
            .is_none());

        key.saved_digest = [10; 32];
        let changed = store.load(&key).unwrap();
        assert_eq!(changed.stamp, Some(stamp));
        assert!(changed.conversation.unwrap().is_none());
        key.saved_digest = [9; 32];
        key.scene_id = "second".into();
        assert!(store.load(&key).unwrap().conversation.unwrap().is_none());

        let mut different_identity = store.identity.folder_identity;
        different_identity[2] ^= 1;
        let different = Store::at(
            store.directory.clone(),
            &project,
            different_identity,
            &key.file,
        )
        .unwrap();
        assert_ne!(different.record_name, store.record_name);
        assert!(different.load(&key).unwrap().stamp.is_none());
        let case_variant = OsString::from_wide(&[b'l' as u16, 0xd800, b'.' as u16, b'j' as u16]);
        let different = Store::at(
            store.directory.clone(),
            &project,
            store.identity.folder_identity,
            &case_variant,
        )
        .unwrap();
        assert_ne!(different.record_name, store.record_name);
        key.file = case_variant;
        assert!(different.load(&key).unwrap().stamp.is_none());
    }

    #[test]
    fn windows_conversation_keeps_the_observed_publication_after_a_scene_switch() {
        let (_profile, _project, store, key) = fixture();
        super::super::assert_parked_conversation_rejects_stale_save_and_forget(
            &store,
            &key,
            &snapshot(),
        );
    }

    #[test]
    fn windows_conversation_admits_one_first_save_and_refuses_stale_writes() {
        use std::{sync::Barrier, thread};

        let (_profile, _project, store, key) = fixture();
        let arrive = Barrier::new(2);
        let [first, second] = thread::scope(|scope| {
            let contender = || {
                arrive.wait();
                store.save(&key, &snapshot(), None)
            };
            let first = scope.spawn(contender);
            let second = scope.spawn(contender);
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_ne!(first.is_ok(), second.is_ok());
        let (stamp, refused) = match (first, second) {
            (Ok(stamp), Err(error)) | (Err(error), Ok(stamp)) => (stamp, error),
            other => panic!("Unexpected initial save results: {other:?}"),
        };
        assert!(
            refused.contains("Reopen") || refused.contains("Try again"),
            "{refused}"
        );

        let observe = store.load(&key).unwrap();
        assert_eq!(observe.stamp, Some(stamp));
        let again = store.save(&key, &snapshot(), observe.stamp).unwrap();
        assert_ne!(stamp, again);
        assert!(store
            .save(&key, &snapshot(), Some(stamp))
            .unwrap_err()
            .contains("Reopen"));
        assert!(store.forget(Some(stamp)).unwrap_err().contains("Reopen"));
        assert_eq!(store.load(&key).unwrap().stamp, Some(again));
        assert!(store.forget(Some(again)).unwrap());
        assert!(store
            .save(&key, &snapshot(), Some(again))
            .unwrap_err()
            .contains("Reopen"));
        assert!(store.load(&key).unwrap().stamp.is_none());
    }

    #[test]
    fn windows_conversation_fails_fast_during_contention_and_refuses_invalid_records() {
        let (profile, _project, store, key) = fixture();
        let text = snapshot();
        let stamp = store.save(&key, &text, None).unwrap();
        let dir = store.open_directory(false).unwrap().unwrap();
        let held = lock_directory(&dir).unwrap();
        assert!(store
            .save(&key, &text, Some(stamp))
            .unwrap_err()
            .contains("Try again"));
        assert!(store.forget(Some(stamp)).unwrap_err().contains("Try again"));
        drop(held);
        assert!(store.forget(Some(stamp)).unwrap());

        let path = store.directory.join(&store.record_name);
        fs::write(&path, b"unprotected").unwrap();
        assert!(store.load(&key).is_err());
        assert!(store.save(&key, &text, None).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"unprotected");
        fs::remove_file(&path).unwrap();
        let outside = profile.path().join("outside");
        fs::create_dir(&outside).unwrap();
        junction(&path, &outside);
        assert!(store.load(&key).is_err());
        assert!(store.forget(None).is_err());
        assert!(outside.read_dir().unwrap().next().is_none());
        fs::remove_dir(&path).unwrap();

        let oversized = dir.create_file(&store.record_name).unwrap();
        oversized.set_len(MAX_RECORD as u64 + 1).unwrap();
        drop(oversized);
        assert!(store.load(&key).is_err());
    }

    #[test]
    fn windows_conversation_creates_nothing_in_project_path_aliases() {
        let (profile, project, original, key) = fixture();
        let case_variant = profile.path().join("pROJECT");
        assert!(case_variant.is_dir());
        let alias = profile.path().join("alias");
        junction(&alias, &profile.path().join("Project"));
        for path in [case_variant, alias.clone()] {
            let store = Store::at(
                path.join("private").join("agent-conversations"),
                &project,
                original.identity.folder_identity,
                &key.file,
            )
            .unwrap();
            assert!(store.load(&key).is_err());
            assert!(store.save(&key, &snapshot(), None).is_err());
            assert!(!project.join("private").exists());
        }
        fs::remove_dir(alias).unwrap();

        fs::create_dir(project.join("nested")).unwrap();
        let mixed_separators = PathBuf::from(format!(
            r"{}/nested\private\agent-conversations",
            project.display()
        ));
        assert!(PrivateDir::open_outside(
            &mixed_separators,
            original.identity.folder_identity,
            true,
        )
        .is_err());
        assert!(!project.join("nested").join("private").exists());
    }

    fn junction(path: &Path, target: &Path) {
        let result = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(path)
            .arg(target)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
}
