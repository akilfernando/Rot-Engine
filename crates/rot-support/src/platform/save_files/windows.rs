use super::{read_bounded, unique_name, unsafe_entry};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

const REPARSE_POINT_ATTRIBUTE: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const SHARE_READ_WRITE: u32 = 3;

fn reparse(metadata: &Metadata) -> bool {
    metadata.file_attributes() & REPARSE_POINT_ATTRIBUTE != 0
}

pub struct SaveDirectory {
    path: PathBuf,
    // Deny deletion of each path component while doing path-based operations.
    _ancestors: Vec<File>,
}

impl SaveDirectory {
    pub fn open(path: &Path, create: bool) -> io::Result<Option<Self>> {
        let mut current = PathBuf::new();
        let mut ancestors = Vec::new();
        for component in path.components() {
            current.push(component.as_os_str());
            if !matches!(component, Component::Normal(_)) {
                continue;
            }
            let open = || {
                OpenOptions::new()
                    .read(true)
                    .share_mode(SHARE_READ_WRITE)
                    .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
                    .open(&current)
            };
            let directory = match open() {
                Err(error) if error.kind() == ErrorKind::NotFound && create => {
                    match fs::create_dir(&current) {
                        Ok(()) => {}
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                    open()?
                }
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                result => result?,
            };
            let metadata = directory.metadata()?;
            if !metadata.is_dir() || reparse(&metadata) {
                return Err(unsafe_entry());
            }
            ancestors.push(directory);
        }
        Ok(Some(Self {
            path: path.to_owned(),
            _ancestors: ancestors,
        }))
    }

    pub fn lock(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(self.path.join(".rot-save-lock"))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || reparse(&metadata) {
            return Err(unsafe_entry());
        }
        // A File unlocks when its handle closes.
        file.lock()?;
        Ok(file)
    }

    pub fn read(&self, name: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        let path = self.path.join(name);
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_file() && !reparse(&metadata) => {}
            Ok(_) => return Err(unsafe_entry()),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if reparse(&file.metadata()?) {
            return Err(unsafe_entry());
        }
        read_bounded(file, limit).map(Some)
    }

    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in self.path.read_dir()? {
            if let Ok(name) = entry?.file_name().into_string() {
                names.push(name);
            }
        }
        Ok(names)
    }

    pub fn prepare(&self, bytes: &[u8]) -> io::Result<Pending<'_>> {
        let mut file = tempfile::Builder::new()
            .prefix(".rot-save-pending-")
            .tempfile_in(&self.path)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        Ok(Pending {
            directory: self,
            file,
        })
    }

    pub fn quarantine(&self, name: &str) -> io::Result<()> {
        let source = self.path.join(name);
        let opened = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&source)?;
        let meta = opened.metadata()?;
        if !meta.is_file() || reparse(&meta) {
            return Err(unsafe_entry());
        }
        loop {
            match fs::hard_link(&source, self.path.join(unique_name("damaged"))) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                result => return result,
            }
        }
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.path.join(name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Pending<'a> {
    directory: &'a SaveDirectory,
    file: tempfile::NamedTempFile,
}

impl Pending<'_> {
    pub fn publish(self, name: &str) -> io::Result<()> {
        let target = self.directory.path.join(name);
        match target.symlink_metadata() {
            Ok(meta) if meta.is_file() && !reparse(&meta) => {}
            Ok(_) => return Err(unsafe_entry()),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        self.file
            .persist(target)
            .map(|_| ())
            .map_err(|failure| failure.error)
    }
}
