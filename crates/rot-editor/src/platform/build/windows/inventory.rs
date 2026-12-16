//! Verify the exact staged names and bytes. Never descend through a name
//! until we have pinned and matched its parent.
use super::{changed, file_identity, Identity, Owner, PublicationDirectory, Staging, APPLICATION};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(PartialEq, Eq)]
struct Fingerprint {
    identity: Identity,
    digest: Option<[u8; 32]>,
}

impl Fingerprint {
    fn read(mut file: &File, cancelled: &AtomicBool) -> io::Result<Self> {
        let metadata = file.metadata()?;
        if !file_identity::is_direct(&metadata) {
            return Err(changed());
        }
        let digest = if metadata.is_file() {
            file.rewind()?;
            let mut digest = Sha256::new();
            use std::io::Read;
            const BLOCK: u64 = 1024 * 1024;
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if io::copy(&mut (&mut file).take(BLOCK), &mut digest)? < BLOCK {
                    break;
                }
            }
            Some(digest.finalize().into())
        } else if metadata.is_dir() {
            None
        } else {
            return Err(changed());
        };
        Ok(Self {
            identity: Identity::from_file(file)?,
            digest,
        })
    }

    fn bind(&self, path: &Path, cleanup: bool, cancelled: &AtomicBool) -> io::Result<File> {
        const READ: u32 = 0x8000_0000;
        const DELETE: u32 = 0x0001_0000;
        const SHARE_READ: u32 = 1;
        const SHARE_WRITE: u32 = 2;
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let directory = self.digest.is_none();
        let file = OpenOptions::new()
            .access_mode(READ | if cleanup { DELETE } else { 0 })
            .share_mode(SHARE_READ | if directory { SHARE_WRITE } else { 0 })
            .custom_flags(OPEN_REPARSE_POINT | if directory { BACKUP_SEMANTICS } else { 0 })
            .open(path)?;
        if Identity::from_file(&file)? != self.identity || Self::read(&file, cancelled)? != *self {
            return Err(changed());
        }
        Ok(file)
    }
}

#[derive(Default)]
pub(crate) struct Inventory(BTreeMap<PathBuf, Fingerprint>);

pub(super) struct Pins {
    _root: PublicationDirectory,
    _entries: BTreeMap<PathBuf, File>,
}

impl Inventory {
    pub(super) fn record(stage: &Staging, cancelled: &AtomicBool) -> io::Result<Self> {
        let inventory = Self::record_data(stage, cancelled)?;
        if !inventory
            .0
            .get(Path::new(APPLICATION))
            .is_some_and(|player| player.digest.is_some())
        {
            return Err(changed());
        }
        Ok(inventory)
    }

    /// A staged folder of game data with no player in it. It can be
    /// published; `pin_game` still refuses to run one.
    pub(super) fn record_data(stage: &Staging, cancelled: &AtomicBool) -> io::Result<Self> {
        let mut entries = BTreeMap::new();
        for (path, owner) in &stage.owners {
            entries.insert(path.clone(), Fingerprint::read(owner.file(), cancelled)?);
        }
        Ok(Self(entries))
    }

    pub(super) fn verify_names(&self, root: &Path) -> io::Result<()> {
        let mut count = 0;
        let directories = self
            .0
            .iter()
            .filter(|(_, entry)| entry.digest.is_none())
            .map(|(path, _)| path.as_path());
        for directory in std::iter::once(Path::new("")).chain(directories) {
            for child in fs::read_dir(root.join(directory))? {
                let child = child?;
                let relative = directory.join(child.file_name());
                let expected = self.0.get(&relative).ok_or_else(changed)?;
                let metadata = child.metadata()?;
                if !file_identity::is_direct(&metadata)
                    || expected.digest.is_none() != metadata.is_dir()
                    || expected.digest.is_some() != metadata.is_file()
                {
                    return Err(changed());
                }
                count += 1;
            }
        }
        if count != self.0.len() {
            return Err(changed());
        }
        Ok(())
    }

    /// Called with a verified root after open descendants had to be released.
    /// Keep matching siblings for cleanup even if another entry has changed.
    pub(super) fn reclaim(&self, stage: &mut Staging) -> io::Result<()> {
        for (path, expected) in &self.0 {
            let parent = path.parent().expect("relative child");
            if !parent.as_os_str().is_empty() && !stage.owners.contains_key(parent) {
                continue;
            }
            if let Ok(file) = expected.bind(&stage.path.join(path), true, &AtomicBool::new(false)) {
                stage.owners.insert(path.clone(), Owner::Verified(file));
            }
        }
        if stage.owners.len() != self.0.len() {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn pin_game(
        &self,
        path: &Path,
        root: PublicationDirectory,
        cancelled: &AtomicBool,
    ) -> io::Result<Pins> {
        let mut entries = BTreeMap::new();
        // Path order visits each direct directory before its children.
        for (relative, expected) in &self.0 {
            entries.insert(
                relative.clone(),
                expected.bind(&path.join(relative), false, cancelled)?,
            );
        }
        self.verify_names(path)?;
        if !entries.contains_key(Path::new(APPLICATION)) {
            return Err(changed());
        }
        Ok(Pins {
            _root: root,
            _entries: entries,
        })
    }
}
