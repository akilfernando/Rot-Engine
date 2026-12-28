//! Bounded, versioned game saves and isolated editor Play saves.
use crate::platform::save_files::SaveDirectory;
pub use crate::save_format::{
    validate_size, SaveRules, SaveSettings, FIRST_SAVE_VERSION, MAX_SAVE_KEY_BYTES,
    MAX_SAVE_VERSION,
};
use crate::save_format::{Decoded, MAX_FILE_BYTES};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub const MAX_SAVE_BYTES: usize = 16 * 1024 * 1024;
pub type SaveMap = serde_json::Map<String, serde_json::Value>;

/// Slot IDs are case insensitive across platforms.
pub fn slot_id(name: &str) -> io::Result<String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || windows_device(name)
    {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "save slot must contain 1–64 ASCII letters, digits, hyphens or underscores and cannot be a device name",
        ));
    }
    Ok(name.to_ascii_lowercase())
}

fn windows_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        upper.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

fn safe_game_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
        && !windows_device(name)
}

/// Produce a portable game directory name from a project basename or a legacy title.
pub fn game_directory_name(name: &str) -> String {
    const ESCAPED_PREFIX: &str = ".rot-game-";
    if safe_game_name(name) && !name.to_ascii_lowercase().starts_with(ESCAPED_PREFIX) {
        return name.to_owned();
    }
    format!("{ESCAPED_PREFIX}{:x}", Sha256::digest(name.as_bytes()))
}

/// Detect lost updates between an observed slot and its subsequent publication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotRevision {
    primary: FileRevision,
    backup: FileRevision,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum FileRevision {
    #[default]
    Missing,
    Present([u8; 32]),
    Oversized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Backup,
    Empty,
}

#[derive(Debug)]
pub struct LoadedSlot {
    pub data: SaveMap,
    /// The Save Version that wrote the slot, or the project's for a slot
    /// with nothing in it.
    pub version: u32,
    /// The project notices edits and the slot's check value does not match.
    pub edited: bool,
    pub revision: SlotRevision,
    pub recovery: Option<Recovery>,
    /// The accepted runtime can quarantine an empty slot without saving data.
    pub needs_quarantine: bool,
}

#[derive(Clone, Debug)]
pub struct SaveStore {
    root: PathBuf,
    editor: bool,
    rules: SaveRules,
    warned: Arc<Mutex<BTreeSet<String>>>,
    /// Held while a file is replaced or read, never for longer: Windows does
    /// not replace a file another thread has open.
    files: Arc<Mutex<()>>,
    /// The next write fails between its backup and its slot.
    #[cfg(test)]
    fail_half_way: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct SaveFile {
    revision: FileRevision,
    bytes: Vec<u8>,
    data: Option<Decoded>,
}

impl SaveFile {
    fn read(directory: &SaveDirectory, name: &str, rules: &SaveRules) -> io::Result<Self> {
        let Some(bytes) = directory.read(name, MAX_FILE_BYTES)? else {
            return Ok(Self::default());
        };
        if bytes.len() > MAX_FILE_BYTES {
            return Ok(Self {
                revision: FileRevision::Oversized,
                ..Self::default()
            });
        }
        let data = crate::save_format::decode(&bytes, rules);
        Ok(Self {
            revision: FileRevision::Present(Sha256::digest(&bytes).into()),
            bytes,
            data,
        })
    }

    fn damaged(&self) -> bool {
        self.revision != FileRevision::Missing && self.data.is_none()
    }
}

impl SaveStore {
    /// The caller selects a data base and a portable game name at the package root.
    pub fn for_game(data_base: &Path, game_name: &str) -> io::Result<Self> {
        if !safe_game_name(game_name) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid game save directory name",
            ));
        }
        Self::new(data_base.join(game_name).join("saves"), false)
    }

    pub fn for_editor(project_root: &Path) -> io::Result<Self> {
        Self::new(project_root.join(".rot-cache").join("play-saves"), true)
    }

    fn new(root: PathBuf, editor: bool) -> io::Result<Self> {
        if !root.is_absolute() || root.components().any(|part| part == Component::ParentDir) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "save root must be absolute without parent components",
            ));
        }
        Ok(Self {
            root,
            editor,
            rules: SaveRules::default(),
            warned: Arc::default(),
            files: Arc::default(),
            #[cfg(test)]
            fail_half_way: Arc::default(),
        })
    }

    /// The same store, following a project's save settings.
    pub fn with_rules(mut self, rules: SaveRules) -> Self {
        self.rules = rules;
        self
    }

    pub fn rules(&self) -> &SaveRules {
        &self.rules
    }

    fn files(&self) -> MutexGuard<'_, ()> {
        self.files
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Both files of a slot as one writer in this process left them.
    fn read(&self, directory: &SaveDirectory, id: &str) -> io::Result<(SaveFile, SaveFile)> {
        let _files = self.files();
        read_pair(directory, id, &self.rules)
    }

    fn empty(&self) -> LoadedSlot {
        LoadedSlot {
            data: SaveMap::new(),
            version: self.rules.version,
            edited: false,
            revision: SlotRevision::default(),
            recovery: None,
            needs_quarantine: false,
        }
    }

    pub fn load(&self, name: &str) -> io::Result<LoadedSlot> {
        let id = slot_id(name)?;
        let Some(directory) = SaveDirectory::open(&self.root, false)? else {
            return Ok(self.empty());
        };
        let (primary, backup) = self.read(&directory, &id)?;
        let recovery = if primary.data.is_some() {
            None
        } else if backup.data.is_some() {
            Some(Recovery::Backup)
        } else if primary.damaged() || backup.damaged() {
            Some(Recovery::Empty)
        } else {
            None
        };
        let found = primary.data.or(backup.data).unwrap_or(Decoded {
            data: SaveMap::new(),
            version: self.rules.version,
            edited: false,
        });
        Ok(LoadedSlot {
            data: found.data,
            version: found.version,
            edited: found.edited,
            revision: SlotRevision {
                primary: primary.revision,
                backup: backup.revision,
            },
            needs_quarantine: recovery == Some(Recovery::Empty),
            recovery: recovery.filter(|_| {
                self.warned
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .insert(id)
            }),
        })
    }

    /// Publish `data` with the project's own Save Version.
    pub fn write(
        &self,
        name: &str,
        expected: &SlotRevision,
        data: &SaveMap,
    ) -> io::Result<SlotRevision> {
        let mut revision = expected.clone();
        self.publish(name, &mut revision, data, self.rules.version)?;
        Ok(revision)
    }

    /// Serialize before opening or creating anything. A stale revision never
    /// overwrites a save produced by another writer. `revision` follows each
    /// file as it is replaced, so a write that fails half way can be tried
    /// again.
    pub fn publish(
        &self,
        name: &str,
        revision: &mut SlotRevision,
        data: &SaveMap,
        version: u32,
    ) -> io::Result<()> {
        let id = slot_id(name)?;
        let bytes = crate::save_format::encode(data, version, &self.rules)?;
        let directory = SaveDirectory::open(&self.root, true)?
            .ok_or_else(|| io::Error::from(ErrorKind::NotFound))?;
        let _lock = directory.lock()?;
        let (primary, backup) = self.read(&directory, &id)?;
        if primary.revision != revision.primary || backup.revision != revision.backup {
            return Err(changed_since_loaded());
        }
        let primary_name = format!("{id}.json");
        let backup_name = format!("{id}.json.bak");
        let pending = directory.prepare(&bytes)?;
        // Quarantine before replacement and leave old names intact until publication.
        if primary.damaged() && backup.data.is_none() {
            directory.quarantine(&primary_name)?;
        }
        if backup.damaged() {
            directory.quarantine(&backup_name)?;
        }
        if primary.damaged() && backup.data.is_none() || backup.damaged() {
            directory.sync()?;
        }
        if primary.data.is_some() {
            let copy = directory.prepare(&primary.bytes)?;
            {
                let _files = self.files();
                copy.publish(&backup_name)?;
            }
            revision.backup = primary.revision;
            directory.sync()?;
        }
        #[cfg(test)]
        if self
            .fail_half_way
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return Err(io::Error::other("half way"));
        }
        {
            let _files = self.files();
            pending.publish(&primary_name)?;
        }
        revision.primary = FileRevision::Present(Sha256::digest(&bytes).into());
        if primary.data.is_none() && backup.damaged() {
            directory.remove(&backup_name)?;
            revision.backup = FileRevision::Missing;
        }
        directory.sync()
    }

    pub fn slots(&self) -> io::Result<Vec<String>> {
        let Some(directory) = SaveDirectory::open(&self.root, false)? else {
            return Ok(Vec::new());
        };
        let names = directory.names()?;
        let mut slots = BTreeSet::new();
        for id in names
            .iter()
            .filter_map(|name| file_slot_id(name))
            .collect::<BTreeSet<_>>()
        {
            let (primary, backup) = self.read(&directory, id)?;
            if primary.data.is_some() || backup.data.is_some() {
                slots.insert(id.to_owned());
            }
        }
        Ok(slots.into_iter().collect())
    }

    /// Move unrecoverable data aside once an accepted runtime has read it.
    /// A candidate runtime's read alone never changes the filesystem.
    pub fn quarantine_empty(
        &self,
        name: &str,
        expected: &SlotRevision,
    ) -> io::Result<SlotRevision> {
        let id = slot_id(name)?;
        let Some(directory) = SaveDirectory::open(&self.root, false)? else {
            return Ok(SlotRevision::default());
        };
        let _lock = directory.lock()?;
        let (primary, backup) = self.read(&directory, &id)?;
        if primary.revision != expected.primary || backup.revision != expected.backup {
            return Err(changed_since_loaded());
        }
        if primary.data.is_some() || backup.data.is_some() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "save slot is recoverable",
            ));
        }
        let damaged = [
            (primary.damaged(), format!("{id}.json")),
            (backup.damaged(), format!("{id}.json.bak")),
        ];
        for (_, file) in damaged.iter().filter(|(bad, _)| *bad) {
            directory.quarantine(file)?;
        }
        directory.sync()?;
        for (_, file) in damaged.iter().filter(|(bad, _)| *bad) {
            directory.remove(file)?;
        }
        directory.sync()?;
        Ok(SlotRevision::default())
    }

    /// Remove managed files in the editor Play save directory only.
    pub fn clear_editor(&self) -> io::Result<()> {
        if !self.editor {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "only editor Play save data can be cleared",
            ));
        }
        let Some(directory) = SaveDirectory::open(&self.root, false)? else {
            return Ok(());
        };
        let _lock = directory.lock()?;
        for name in directory.names()? {
            if file_slot_id(&name).is_some() || name.starts_with(".rot-save-damaged-") {
                directory.remove(&name)?;
            }
        }
        directory.sync()?;
        self.warned
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
        Ok(())
    }
}

fn file_slot_id(name: &str) -> Option<&str> {
    let id = name
        .strip_suffix(".json")
        .or_else(|| name.strip_suffix(".json.bak"))?;
    (slot_id(id).ok().as_deref() == Some(id)).then_some(id)
}

fn read_pair(
    directory: &SaveDirectory,
    slot: &str,
    rules: &SaveRules,
) -> io::Result<(SaveFile, SaveFile)> {
    Ok((
        SaveFile::read(directory, &format!("{slot}.json"), rules)?,
        SaveFile::read(directory, &format!("{slot}.json.bak"), rules)?,
    ))
}

pub(crate) fn changed_since_loaded() -> io::Error {
    io::Error::new(
        ErrorKind::WouldBlock,
        "save slot changed since it was loaded",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn encode(data: &SaveMap) -> io::Result<Vec<u8>> {
        crate::save_format::encode(data, FIRST_SAVE_VERSION, &SaveRules::default())
    }
    use tempfile::TempDir;

    fn fixture() -> (TempDir, SaveStore, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap().join("games");
        let root = base.join("My 世界").join("saves");
        let store = SaveStore::for_game(&base, "My 世界").unwrap();
        (temp, store, root)
    }

    fn map(value: serde_json::Value) -> SaveMap {
        [("key".to_owned(), value)].into_iter().collect()
    }

    /// Files an editor from before Save Version wrote.
    const OLD: &[u8] = include_bytes!("../tests/saves/default.json");
    const OLD_BACKUP: &[u8] = include_bytes!("../tests/saves/default.bak.json");

    fn at_version(store: &SaveStore, version: u32) -> SaveStore {
        let settings = SaveSettings {
            version,
            ..SaveSettings::default()
        };
        store.clone().with_rules(settings.rules("My 世界"))
    }

    #[test]
    fn a_file_from_before_save_versions_reads_the_same_and_is_rewritten_byte_for_byte() {
        let (_temp, store, root) = fixture();
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("default.json"), OLD).unwrap();
        fs::write(root.join("default.json.bak"), OLD_BACKUP).unwrap();
        for project in [1, 3] {
            let loaded = at_version(&store, project).load("default").unwrap();
            assert_eq!(loaded.version, 1);
            assert_eq!(loaded.recovery, None);
            assert_eq!(loaded.data["name"], "世界 \"quoted\" \\ \n");
            assert_eq!(loaded.data["numbers"][2], 9_007_199_254_740_993_i64);
            assert_eq!(loaded.data["tick"], 2);
        }
        let loaded = store.load("default").unwrap();
        assert_eq!(encode(&loaded.data).unwrap(), OLD);
        store
            .write("default", &loaded.revision, &loaded.data)
            .unwrap();
        assert_eq!(fs::read(root.join("default.json")).unwrap(), OLD);
        assert_eq!(fs::read(root.join("default.json.bak")).unwrap(), OLD);
    }

    #[test]
    fn a_save_version_is_recorded_only_above_one() {
        let (_temp, store, root) = fixture();
        let file = root.join("default.json");
        let data = map(json!(1));
        store
            .write("default", &SlotRevision::default(), &data)
            .unwrap();
        assert_eq!(
            fs::read(&file).unwrap(),
            br#"{"format":"rot-save","version":1,"data":{"key":1}}"#
        );
        let newer = at_version(&store, 3);
        let loaded = newer.load("default").unwrap();
        assert_eq!(loaded.version, 1);
        assert_eq!(newer.load("other").unwrap().version, 3);
        newer.write("default", &loaded.revision, &data).unwrap();
        assert_eq!(
            fs::read(&file).unwrap(),
            br#"{"format":"rot-save","version":2,"save_version":3,"data":{"key":1}}"#
        );
        // A project at an older version reads it and learns its number.
        let loaded = store.load("default").unwrap();
        assert_eq!((loaded.version, &loaded.data), (3, &data));
        for bad in [
            r#"{"format":"rot-save","version":1,"save_version":3,"data":{}}"#,
            r#"{"format":"rot-save","version":2,"save_version":null,"data":{}}"#,
            r#"{"format":"rot-save","version":2,"extra":3,"data":{}}"#,
            r#"{"format":"rot-save","version":3,"data":{}}"#,
        ] {
            assert!(
                crate::save_format::decode(bad.as_bytes(), &SaveRules::default()).is_none(),
                "{bad}"
            );
        }
    }

    fn noticing(store: &SaveStore, version: u32, key: &str) -> SaveStore {
        let settings = SaveSettings {
            version,
            notice_edits: true,
            key: key.into(),
        };
        settings.validate().unwrap();
        store.clone().with_rules(settings.rules("My 世界"))
    }

    #[test]
    fn a_changed_byte_in_the_data_is_noticed_and_the_slot_still_loads() {
        let (_temp, store, root) = fixture();
        let file = root.join("default.json");
        for version in [1, 3] {
            let store = noticing(&store, version, "blue door");
            let data = map(json!({"coins": 10, "name": "世界", "rate": 0.1}));
            store
                .write("default", &store.load("default").unwrap().revision, &data)
                .unwrap();
            let loaded = store.load("default").unwrap();
            assert_eq!((loaded.version, loaded.edited), (version, false));
            assert_eq!(loaded.data, data);
            let written = fs::read_to_string(&file).unwrap();
            let start = if version == 1 {
                r#"{"format":"rot-save","version":2,"check":""#
            } else {
                r#"{"format":"rot-save","version":2,"save_version":3,"check":""#
            };
            let rest = written.strip_prefix(start).unwrap();
            assert!(rest[..64].bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(rest[64..].starts_with(r#"","data":{"key":{"coins":10,"#));

            fs::write(&file, written.replace("\"coins\":10", "\"coins\":90")).unwrap();
            let edited = store.load("default").unwrap();
            assert!(edited.edited);
            assert_eq!(edited.data["key"]["coins"], 90);
            assert_eq!(edited.recovery, None);
            // Spaces are not data, but the check is over the bytes stored.
            fs::write(&file, written.replace("\"coins\":10", "\"coins\": 10")).unwrap();
            assert!(store.load("default").unwrap().edited);
            // So is the version beside it.
            if version == 3 {
                fs::write(
                    &file,
                    written.replace("\"save_version\":3", "\"save_version\":2"),
                )
                .unwrap();
                assert!(store.load("default").unwrap().edited);
            }
            // The next write by the game makes a file that matches.
            store
                .write("default", &store.load("default").unwrap().revision, &data)
                .unwrap();
            assert!(!store.load("default").unwrap().edited);
        }
    }

    #[test]
    fn a_missing_check_value_is_not_an_edit_and_a_changed_key_is() {
        let (_temp, store, root) = fixture();
        let file = root.join("default.json");
        fs::create_dir_all(&root).unwrap();
        fs::write(&file, OLD).unwrap();
        let red = noticing(&store, 1, "red");
        let loaded = red.load("default").unwrap();
        assert!(!loaded.edited);
        red.write("default", &loaded.revision, &loaded.data)
            .unwrap();
        assert!(!red.load("default").unwrap().edited);
        assert!(noticing(&store, 1, "blue").load("default").unwrap().edited);
        assert!(noticing(&store, 1, "").load("default").unwrap().edited);
        // Another game's saves do not match either.
        let settings = SaveSettings {
            notice_edits: true,
            key: "red".into(),
            ..SaveSettings::default()
        };
        let other = store.clone().with_rules(settings.rules("Other"));
        assert!(other.load("default").unwrap().edited);
        // A project that does not notice edits reads the file as it is.
        let loaded = store.load("default").unwrap();
        assert!(!loaded.edited);
        assert_eq!(encode(&loaded.data).unwrap(), OLD);
        // Without its check value the file is not edited.
        let written = fs::read_to_string(&file).unwrap();
        let at = written.find(r#","check":""#).unwrap();
        let end = at + r#","check":"","#.len() + 64 - 1;
        fs::write(&file, format!("{}{}", &written[..at], &written[end..])).unwrap();
        let loaded = red.load("default").unwrap();
        assert!(!loaded.edited);
        assert_eq!(loaded.recovery, None);
        assert_eq!(encode(&loaded.data).unwrap(), OLD);
    }

    #[test]
    fn the_largest_slot_reads_back_with_every_field() {
        let (_temp, store, _root) = fixture();
        let overhead = encode(&map(json!(""))).unwrap().len();
        let exact = map(json!("a".repeat(MAX_SAVE_BYTES - overhead)));
        let store = noticing(&store, MAX_SAVE_VERSION, "key");
        store
            .write("default", &SlotRevision::default(), &exact)
            .unwrap();
        let loaded = store.load("default").unwrap();
        assert_eq!((loaded.data, loaded.edited), (exact, false));
    }

    #[test]
    fn a_write_that_fails_half_way_can_be_tried_again() {
        let (_temp, store, root) = fixture();
        let mut revision = store
            .write("default", &SlotRevision::default(), &map(json!(1)))
            .unwrap();
        revision = store.write("default", &revision, &map(json!(2))).unwrap();
        store
            .fail_half_way
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let error = store
            .publish("default", &mut revision, &map(json!(3)), 1)
            .unwrap_err();
        assert_eq!(error.to_string(), "half way");
        let read = |name: &str| fs::read(root.join(name)).unwrap();
        assert_eq!(read("default.json"), read("default.json.bak"));
        store
            .publish("default", &mut revision, &map(json!(3)), 1)
            .unwrap();
        assert_eq!(read("default.json"), encode(&map(json!(3))).unwrap());
        assert_eq!(read("default.json.bak"), encode(&map(json!(2))).unwrap());
    }

    #[test]
    fn portable_names_and_lazy_reads() {
        let (temp, store, root) = fixture();
        for name in [
            "",
            ".",
            "..",
            "foo/bar",
            "foo\\bar",
            "a.b",
            "a b",
            "ö",
            "con",
            "LPT1",
            "NUL",
            &"A".repeat(65),
        ] {
            assert_eq!(
                store.load(name).unwrap_err().kind(),
                ErrorKind::InvalidInput,
                "{name}"
            );
        }
        assert_eq!(slot_id("Save_1-A").unwrap(), "save_1-a");
        assert_eq!(game_directory_name("My 世界"), "My 世界");
        for name in [
            "..",
            "escape/path",
            "C:\\escape",
            "NUL.json",
            "COM²",
            "trailing.",
            "trailing ",
            ".ROT-GAME-literal",
        ] {
            let safe = game_directory_name(name);
            assert_ne!(safe, name);
            assert!(SaveStore::for_game(temp.path(), &safe).is_ok());
        }
        assert!(store.slots().unwrap().is_empty());
        assert!(store.load("default").unwrap().data.is_empty());
        assert!(!temp.path().join("games").exists());
        assert!(!root.exists());
    }

    #[test]
    fn roundtrip_isolation_and_clear() {
        let (temp, store, root) = fixture();
        let editor = SaveStore::for_editor(&temp.path().canonicalize().unwrap()).unwrap();
        editor.clear_editor().unwrap();
        assert!(!temp.path().join(".rot-cache").exists());
        let expected = map(json!({"name":"世界", "steps":[1,true,{"nested":42}]}));
        store
            .write("Z", &SlotRevision::default(), &expected)
            .unwrap();
        store
            .write("a", &SlotRevision::default(), &map(json!(0)))
            .unwrap();
        editor
            .write("Z", &SlotRevision::default(), &map(json!("editor")))
            .unwrap();
        assert_eq!(store.slots().unwrap(), ["a", "z"]);
        let reopened =
            SaveStore::for_game(root.parent().unwrap().parent().unwrap(), "My 世界").unwrap();
        assert_eq!(reopened.load("z").unwrap().data, expected);
        assert_eq!(editor.load("z").unwrap().data, map(json!("editor")));
        assert!(store.clear_editor().is_err());
        editor.clear_editor().unwrap();
        assert!(editor.slots().unwrap().is_empty());
        assert_eq!(reopened.load("z").unwrap().data, expected);
    }

    #[test]
    fn recovery_keeps_last_valid_backup_and_preserves_both_bad_files() {
        let (_temp, store, root) = fixture();
        let primary = root.join("default.json");
        let backup = root.join("default.json.bak");
        let data = map(json!(1));
        let revision = store
            .write("default", &SlotRevision::default(), &data)
            .unwrap();
        store.write("default", &revision, &map(json!(2))).unwrap();
        fs::write(&primary, b"{").unwrap();
        fs::write(root.join(".rot-save-pending-fake"), b"junk").unwrap();
        let recovered = store.load("default").unwrap();
        assert_eq!(recovered.data, data);
        assert_eq!(recovered.recovery, Some(Recovery::Backup));
        assert_eq!(store.load("default").unwrap().recovery, None);
        assert_eq!(store.slots().unwrap(), ["default"]);
        store
            .write("default", &recovered.revision, &map(json!(3)))
            .unwrap();
        assert_eq!(fs::read(&backup).unwrap(), encode(&data).unwrap());
        fs::write(&primary, b"bad primary").unwrap();
        fs::write(&backup, b"bad backup").unwrap();
        let fresh =
            SaveStore::for_game(root.parent().unwrap().parent().unwrap(), "My 世界").unwrap();
        let empty = fresh.load("default").unwrap();
        assert_eq!(empty.recovery, Some(Recovery::Empty));
        assert!(empty.data.is_empty());
        assert!(fresh.slots().unwrap().is_empty());
        assert_eq!(fs::read(&primary).unwrap(), b"bad primary");
        assert_eq!(fs::read(&backup).unwrap(), b"bad backup");
        fresh
            .write("default", &empty.revision, &map(json!(4)))
            .unwrap();
        let quarantined: BTreeSet<_> = fs::read_dir(&root)
            .unwrap()
            .map(Result::unwrap)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".rot-save-damaged-")
            })
            .map(|entry| fs::read(entry.path()).unwrap())
            .collect();
        assert_eq!(
            quarantined,
            [b"bad primary".to_vec(), b"bad backup".to_vec()].into()
        );
        assert!(!backup.exists());
        assert_eq!(fresh.load("default").unwrap().data, map(json!(4)));
    }

    #[test]
    fn concurrent_writers_never_silently_overwrite_from_a_stale_revision() {
        let (_temp, store, _root) = fixture();
        let first = store.clone();
        let second = store.clone();
        let result = std::thread::scope(|scope| {
            let left =
                scope.spawn(|| first.write("default", &SlotRevision::default(), &map(json!(1))));
            let right =
                scope.spawn(|| second.write("default", &SlotRevision::default(), &map(json!(2))));
            [left.join().unwrap(), right.join().unwrap()]
        });
        assert_eq!(result.iter().filter(|result| result.is_ok()).count(), 1);
        let error = result.into_iter().find_map(Result::err).unwrap();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        let value = &store.load("default").unwrap().data["key"];
        assert!(*value == 1 || *value == 2);
    }

    #[test]
    fn limit_covers_envelope_and_refuses_oversize_before_creating_directories() {
        let (_temp, store, root) = fixture();
        let overhead = encode(&map(json!(""))).unwrap().len();
        let exact = map(json!("a".repeat(MAX_SAVE_BYTES - overhead)));
        assert_eq!(encode(&exact).unwrap().len(), MAX_SAVE_BYTES);
        let excessive = map(json!("a".repeat(MAX_SAVE_BYTES - overhead + 1)));
        let error = store
            .write("default", &SlotRevision::default(), &excessive)
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(!root.exists());
        fs::create_dir_all(&root).unwrap();
        let oversized_file = fs::File::create(root.join("default.json")).unwrap();
        oversized_file.set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
        assert_eq!(
            store.load("default").unwrap().recovery,
            Some(Recovery::Empty)
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_special_files_cannot_read_or_write_external_data() {
        use std::os::unix::fs::symlink;
        let (temp, store, root) = fixture();
        let sentinel = temp.path().join("sentinel");
        let original = encode(&map(json!("outside"))).unwrap();
        fs::write(&sentinel, &original).unwrap();
        let external = temp.path().join("external");
        fs::create_dir(&external).unwrap();
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        symlink(&external, &root).unwrap();
        assert!(store.load("default").is_err());
        assert!(store
            .write("default", &SlotRevision::default(), &map(json!(1)))
            .is_err());
        assert!(fs::read_dir(&external).unwrap().next().is_none());
        fs::remove_file(&root).unwrap();
        fs::create_dir(&root).unwrap();
        let primary = root.join("default.json");
        let backup = root.join("default.json.bak");
        symlink(&sentinel, &primary).unwrap();
        assert!(store.load("default").is_err());
        fs::remove_file(&primary).unwrap();
        // A non-regular file is rejected before opening it.
        fs::create_dir(&primary).unwrap();
        assert!(store.load("default").is_err());
        fs::remove_dir(&primary).unwrap();
        let data = map(json!(1));
        let revision = store
            .write("default", &SlotRevision::default(), &data)
            .unwrap();
        symlink(&sentinel, &backup).unwrap();
        assert!(store.write("default", &revision, &map(json!(2))).is_err());
        assert_eq!(fs::read(&primary).unwrap(), encode(&data).unwrap());
        assert_eq!(fs::read(&sentinel).unwrap(), original);
        let cache = temp.path().join(".rot-cache");
        symlink(&external, &cache).unwrap();
        let editor = SaveStore::for_editor(&temp.path().canonicalize().unwrap()).unwrap();
        assert!(editor.clear_editor().is_err());
        assert!(fs::read_dir(&external).unwrap().next().is_none());
    }

    #[test]
    fn failed_atomic_publication_cleans_stage_and_preserves_existing_file() {
        let (_temp, _store, root) = fixture();
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("old.json"), b"original").unwrap();
        fs::create_dir(root.join("blocked.json")).unwrap();
        let dir = SaveDirectory::open(&root, false).unwrap().unwrap();
        assert!(dir
            .prepare(b"future")
            .unwrap()
            .publish("blocked.json")
            .is_err());
        assert_eq!(fs::read(root.join("old.json")).unwrap(), b"original");
        assert!(dir
            .names()
            .unwrap()
            .iter()
            .all(|name| !name.starts_with(".rot-save-pending-")));
    }
}
