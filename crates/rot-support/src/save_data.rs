//! Bounded, versioned game saves and isolated editor Play saves.
use crate::platform::save_files::SaveDirectory;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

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

#[derive(Debug, Default)]
pub struct LoadedSlot {
    pub data: SaveMap,
    pub revision: SlotRevision,
    pub recovery: Option<Recovery>,
    /// The accepted runtime can quarantine an empty slot without saving data.
    pub needs_quarantine: bool,
}

#[derive(Clone, Debug)]
pub struct SaveStore {
    root: PathBuf,
    editor: bool,
    warned: Arc<Mutex<BTreeSet<String>>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    format: String,
    version: u32,
    data: T,
}

#[derive(Default)]
struct SaveFile {
    revision: FileRevision,
    bytes: Vec<u8>,
    data: Option<SaveMap>,
}

impl SaveFile {
    fn read(directory: &SaveDirectory, name: &str) -> io::Result<Self> {
        let Some(bytes) = directory.read(name, MAX_SAVE_BYTES)? else {
            return Ok(Self::default());
        };
        if bytes.len() > MAX_SAVE_BYTES {
            return Ok(Self {
                revision: FileRevision::Oversized,
                ..Self::default()
            });
        }
        let data = if let Ok(value) = crate::strict_json::parse(&bytes) {
            serde_json::from_value::<Envelope<SaveMap>>(value)
                .ok()
                .filter(|file| file.format == "rot-save" && file.version == 1)
                .map(|file| file.data)
        } else {
            None
        };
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
            warned: Arc::default(),
        })
    }

    pub fn load(&self, name: &str) -> io::Result<LoadedSlot> {
        let id = slot_id(name)?;
        let Some(directory) = SaveDirectory::open(&self.root, false)? else {
            return Ok(LoadedSlot::default());
        };
        let (primary, backup) = read_pair(&directory, &id)?;
        let recovery = if primary.data.is_some() {
            None
        } else if backup.data.is_some() {
            Some(Recovery::Backup)
        } else if primary.damaged() || backup.damaged() {
            Some(Recovery::Empty)
        } else {
            None
        };
        Ok(LoadedSlot {
            data: primary.data.or(backup.data).unwrap_or_default(),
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

    /// Serialize before opening or creating anything. A stale revision never
    /// overwrites a save produced by another writer.
    pub fn write(
        &self,
        name: &str,
        expected: &SlotRevision,
        data: &SaveMap,
    ) -> io::Result<SlotRevision> {
        let id = slot_id(name)?;
        let bytes = encode(data)?;
        let directory = SaveDirectory::open(&self.root, true)?
            .ok_or_else(|| io::Error::from(ErrorKind::NotFound))?;
        let _lock = directory.lock()?;
        let (primary, backup) = read_pair(&directory, &id)?;
        if primary.revision != expected.primary || backup.revision != expected.backup {
            return Err(io::Error::new(
                ErrorKind::WouldBlock,
                "save slot changed since it was loaded",
            ));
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
        let backup_revision = if primary.data.is_some() {
            directory.prepare(&primary.bytes)?.publish(&backup_name)?;
            directory.sync()?;
            primary.revision
        } else {
            backup.revision.clone()
        };
        pending.publish(&primary_name)?;
        let backup_revision = if primary.data.is_none() && backup.damaged() {
            directory.remove(&backup_name)?;
            FileRevision::Missing
        } else {
            backup_revision
        };
        directory.sync()?;
        Ok(SlotRevision {
            primary: FileRevision::Present(Sha256::digest(&bytes).into()),
            backup: backup_revision,
        })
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
            let (primary, backup) = read_pair(&directory, id)?;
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
        let (primary, backup) = read_pair(&directory, &id)?;
        if primary.revision != expected.primary || backup.revision != expected.backup {
            return Err(io::Error::new(
                ErrorKind::WouldBlock,
                "save slot changed since it was loaded",
            ));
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

fn read_pair(directory: &SaveDirectory, slot: &str) -> io::Result<(SaveFile, SaveFile)> {
    Ok((
        SaveFile::read(directory, &format!("{slot}.json"))?,
        SaveFile::read(directory, &format!("{slot}.json.bak"))?,
    ))
}

/// Serialize the exact on-disk representation while it is still in memory.
pub fn encode(data: &SaveMap) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    write_bounded(data, &mut output)?;
    Ok(output)
}

/// Enforce the on-disk limit without constructing another copy of the slot.
pub fn validate_size(data: &SaveMap) -> io::Result<()> {
    write_bounded(data, io::sink())
}

fn write_bounded(data: &SaveMap, output: impl Write) -> io::Result<()> {
    struct Limited<W> {
        output: W,
        remaining: usize,
    }
    impl<W: Write> Write for Limited<W> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.remaining {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "save slot exceeds 16 MiB",
                ));
            }
            let written = self.output.write(bytes)?;
            self.remaining -= written;
            Ok(written)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.output.flush()
        }
    }
    let output = Limited {
        output,
        remaining: MAX_SAVE_BYTES,
    };
    serde_json::to_writer(
        output,
        &Envelope {
            format: "rot-save".into(),
            version: 1,
            data,
        },
    )
    .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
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
        oversized_file.set_len(MAX_SAVE_BYTES as u64 + 1).unwrap();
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
