//! Private, versioned text snapshots of explicitly saved Agent conversations.

use super::{SavedConversation, SavedSceneKey};
use crate::scene_editor::agent_panel::{PROMPT_CHARS, REPLY_CHARS, TURN_LIMIT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
#[path = "persistence/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "persistence/windows.rs"]
mod platform;
use platform::{default_directory, os_bytes, FolderIdentity};

const VERSION: u32 = 1;
const MAX_RECORD: usize = 512 * 1024;

pub(super) struct Store {
    directory: PathBuf,
    identity: SlotIdentity,
    record_name: String,
}

pub(super) struct Observation<T = SavedConversation> {
    pub(super) stamp: Option<[u8; 32]>,
    pub(super) conversation: Result<Option<T>, String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotIdentity {
    project_root: Vec<u8>,
    folder_identity: FolderIdentity,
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
        folder_identity: FolderIdentity,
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
            default_directory().ok_or("Cannot locate private local conversation storage.")?
        };
        Self::at(directory, project_root, folder_identity, exact_filename)
    }

    fn at(
        directory: PathBuf,
        project_root: &Path,
        folder_identity: FolderIdentity,
        exact_filename: &OsStr,
    ) -> Result<Self, String> {
        if !directory.is_absolute() {
            return Err("The local conversation folder must be absolute.".into());
        }
        if !project_root.is_absolute()
            || Path::new(exact_filename).file_name() != Some(exact_filename)
            || exact_filename.as_encoded_bytes().contains(&0)
            || (cfg!(windows) && exact_filename.as_encoded_bytes().contains(&b':'))
        {
            return Err("Open a saved scene in a verified project folder first.".into());
        }
        if directory.starts_with(project_root) {
            return Err(inside_project().to_string());
        }
        let identity = SlotIdentity {
            project_root: os_bytes(project_root.as_os_str()),
            folder_identity,
            filename: os_bytes(exact_filename),
        };
        let mut hash = Sha256::new();
        for field in [
            b"rot-agent-conversation-slot-v1".as_slice(),
            &identity.project_root,
            &identity.filename,
        ] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field);
        }
        for word in folder_identity {
            hash.update(8u64.to_be_bytes());
            hash.update(word.to_be_bytes());
        }
        let record_name = format!("{:x}.json", hash.finalize());
        Ok(Self {
            directory,
            identity,
            record_name,
        })
    }

    pub(super) fn load(&self, key: &SavedSceneKey) -> Result<Observation, String> {
        self.read_payload(key, check_text)
    }

    pub(super) fn goal_slot(mut self) -> Self {
        self.record_name.insert_str(0, "goal-");
        self
    }

    pub(super) fn read_payload<T: serde::de::DeserializeOwned>(
        &self,
        key: &SavedSceneKey,
        validate: fn(&T) -> Result<(), String>,
    ) -> Result<Observation<T>, String> {
        self.check_key(key)?;
        let bytes = self
            .open_directory(false)
            .and_then(|dir| dir.map_or(Ok(None), |dir| self.read_record(&dir)))
            .map_err(|error| format!("Could not read the saved conversation. {error}"))?;
        Ok(match bytes {
            Some(bytes) => Observation {
                stamp: Some(Sha256::digest(&bytes).into()),
                conversation: self.decode(key, &bytes, validate),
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
        check_text(conversation)?;
        self.publish_payload(key, conversation, expected)
    }

    pub(super) fn publish_payload<T: Serialize>(
        &self,
        key: &SavedSceneKey,
        conversation: &T,
        expected: Option<[u8; 32]>,
    ) -> Result<[u8; 32], String> {
        self.check_key(key)?;
        // A second publication with the same text must still invalidate an old Forget.
        let publication = crate::connection::unpredictable()
            .map_err(|error| format!("Could not prepare the saved conversation. {error}"))?;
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
        self.publish(&dir, &record.publication, &bytes, expected)
            .map_err(|error| format!("Could not save the conversation. {error}"))?;
        Ok(Sha256::digest(&bytes).into())
    }

    pub(super) fn forget(&self, expected: Option<[u8; 32]>) -> Result<bool, String> {
        self.remove_record(expected)
            .map_err(|error| format!("Could not forget the saved conversation. {error}"))
    }

    fn check_key(&self, key: &SavedSceneKey) -> Result<(), String> {
        if os_bytes(&key.file) != self.identity.filename
            || rot_scene::validate_id(&key.scene_id).is_err()
        {
            return Err("The saved scene does not match this conversation slot.".into());
        }
        Ok(())
    }

    fn decode<T: serde::de::DeserializeOwned>(
        &self,
        key: &SavedSceneKey,
        bytes: &[u8],
        validate: fn(&T) -> Result<(), String>,
    ) -> Result<Option<T>, String> {
        let record: Record<T> =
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
        validate(&record.conversation)?;
        Ok(
            (record.scene_id == key.scene_id && record.saved_sha256 == key.saved_digest)
                .then_some(record.conversation),
        )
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
fn assert_parked_conversation_rejects_stale_save_and_forget(
    store: &Store,
    key: &SavedSceneKey,
    newer_text: &SavedConversation,
) {
    use super::{AgentPanel, ConversationState};

    let original_key = || SavedSceneKey {
        file: key.file.clone(),
        scene_id: key.scene_id.clone(),
        saved_digest: key.saved_digest,
    };
    for exists in [false, true] {
        if exists {
            store.save(key, newer_text, None).unwrap();
        }
        let observed = store.load(key).unwrap();
        assert_eq!(observed.stamp.is_some(), exists);
        let mut first = AgentPanel {
            draft: "An unsent note in the first editor".into(),
            conversation_state: ConversationState {
                inspected: true,
                stamp: observed.stamp,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut sibling = first.for_sibling_scene(
            Some(original_key()),
            SavedSceneKey {
                file: "sibling.scene.json".into(),
                scene_id: "sibling".into(),
                saved_digest: [5; 32],
            },
        );
        let publication = store.save(key, newer_text, observed.stamp).unwrap();
        let returned = sibling.for_sibling_scene(None, original_key());
        assert_eq!(returned.draft, "An unsent note in the first editor");
        assert!(!returned.needs_conversation_observation());
        let stamp = returned.conversation_state.stamp;
        assert_eq!(stamp, observed.stamp);
        assert!(store
            .save(key, newer_text, stamp)
            .unwrap_err()
            .contains("Reopen"));
        assert!(store.forget(stamp).unwrap_err().contains("Reopen"));
        assert_eq!(store.load(key).unwrap().stamp, Some(publication));
        assert!(store.forget(Some(publication)).unwrap());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{platform::lock_directory, *};
    use crate::scene_editor::agent_panel::Provider;
    use std::collections::VecDeque;
    use std::ffi::OsString;
    use std::fs::{self, File};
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

    #[test]
    fn goal_slot_is_independent_and_rejects_a_replaced_scene_or_damaged_record() {
        use crate::scene_editor::agent_panel::goal::{sample, Goal};
        let (_root, store, mut key) = fixture();
        store.save(&key, &snapshot(), None).unwrap();
        let slot = store.goal_slot();
        let digest = slot.publish_payload(&key, &sample(), None).unwrap();
        let read = |key: &SavedSceneKey| {
            slot.read_payload(key, |g: &Goal| {
                g.valid().then_some(()).ok_or_else(|| "bad goal".into())
            })
            .unwrap()
            .conversation
        };
        assert!(read(&key).unwrap().is_some());
        assert!(slot.publish_payload(&key, &sample(), None).is_err());
        key.saved_digest = [8; 32];
        assert!(read(&key).unwrap().is_none());
        key.saved_digest = [9; 32];
        key.scene_id = "replacement".into();
        assert!(read(&key).unwrap().is_none());
        fs::write(slot.directory.join(&slot.record_name), b"{").unwrap();
        assert!(read(&key).is_err());
        assert!(slot.publish_payload(&key, &sample(), Some(digest)).is_err());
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
    fn parked_conversation_keeps_the_observed_publication_on_linux() {
        let (_root, store, key) = fixture();
        assert_parked_conversation_rejects_stale_save_and_forget(&store, &key, &snapshot());
    }

    #[test]
    fn opening_saved_chat_with_a_new_attachment_keeps_its_text_and_attachment() {
        use crate::scene_editor::agent_panel::{AssetAttachmentCategory, AssetAttachmentKey};

        let (_root, store, key) = fixture();
        let saved = snapshot();
        store.save(&key, &saved, None).unwrap();
        let mut panel = super::super::AgentPanel::default();
        assert!(panel.attach_asset(AssetAttachmentKey::asset(
            "gate-latch".into(),
            AssetAttachmentCategory::Imported,
        )));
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
        store.publish(&dir, "current", &bytes, Some(stamp)).unwrap();
        drop(dir);
        let error = store.save(&key, &text, None).unwrap_err();
        assert!(error.contains("Reopen"), "{error}");

        let dir = store.open_directory(false).unwrap().unwrap();
        let retained_after_refusal = rustix::io::dup(&dir).unwrap();
        let error = store.publish(&dir, "stale", &bytes, None).unwrap_err();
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
