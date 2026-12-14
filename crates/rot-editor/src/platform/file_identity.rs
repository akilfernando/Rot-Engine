//! Identity and no-follow file opens for project startup and scene selection.
use std::{fs::File, io};

#[cfg(unix)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    device: u64,
    inode: u64,
}

#[cfg(unix)]
impl Identity {
    pub(crate) fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn device_and_inode(&self) -> [u64; 2] {
        [self.device, self.inode]
    }
}

#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity(fs_id::FileID);

#[cfg(windows)]
impl Identity {
    pub(crate) fn volume_and_file_id(&self) -> [u64; 3] {
        let file = self.0.internal_file_id();
        [self.0.storage_id(), file as u64, (file >> 64) as u64]
    }
}

#[cfg(not(any(unix, windows)))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity(std::time::SystemTime);

impl Identity {
    pub(crate) fn from_file(file: &File) -> io::Result<Self> {
        #[cfg(unix)]
        return file
            .metadata()
            .map(|metadata| Self::from_metadata(&metadata));

        #[cfg(windows)]
        return fs_id::FileID::new(file).map(Self);

        #[cfg(not(any(unix, windows)))]
        file.metadata()?.created().map(Self)
    }
}

pub(crate) fn is_direct(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT_ATTRIBUTE: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT_ATTRIBUTE == 0
    }
    #[cfg(not(windows))]
    !metadata.is_symlink()
}

/// Open the regular file at `path` only if it is not a symlink, and is still
/// the entry that was checked when it opens.
#[cfg(unix)]
pub(crate) fn open_regular(path: &std::path::Path) -> io::Result<File> {
    let checked = path.symlink_metadata()?;
    let refused = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file without symlinks.",
        )
    };
    if !checked.is_file() || !is_direct(&checked) {
        return Err(refused());
    }
    let file = File::open(path)?;
    if Identity::from_file(&file)? != Identity::from_metadata(&checked) {
        return Err(refused());
    }
    Ok(file)
}

/// Whether another directory entry names the same file (a hard link), so
/// reading it could read a file kept elsewhere.
pub(crate) fn has_other_links(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.nlink() > 1
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

#[cfg(windows)]
const SHARE_READ: u32 = 1;
#[cfg(windows)]
const SHARE_ALL: u32 = SHARE_READ | 2 | 4; // Include write and delete.

#[cfg(windows)]
fn open_entry(path: &std::path::Path, directory: bool, share_mode: u32) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let flags = OPEN_REPARSE_POINT | if directory { BACKUP_SEMANTICS } else { 0 };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(share_mode)
        .custom_flags(flags)
        .open(path)?;
    let metadata = file.metadata()?;
    if is_direct(&metadata)
        && if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        }
    {
        Ok(file)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file or directory without reparse points.",
        ))
    }
}

#[cfg(windows)]
pub(crate) fn open_directory(path: &std::path::Path) -> io::Result<File> {
    // Opening with OPEN_REPARSE_POINT protects the last component. Reject
    // junctions and other reparse points in ancestor directories as well.
    for ancestor in path.ancestors().skip(1) {
        let metadata = ancestor.symlink_metadata()?;
        if !metadata.is_dir() || !is_direct(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a direct project folder without reparse points.",
            ));
        }
    }
    open_entry(path, true, SHARE_ALL)
}

#[cfg(windows)]
pub(crate) fn open_regular(path: &std::path::Path) -> io::Result<File> {
    open_entry(path, false, SHARE_ALL)
}

/// Keep a direct scene file in place through pathname-based adoption.
#[cfg(windows)]
pub(crate) fn pin_regular(path: &std::path::Path) -> io::Result<File> {
    open_entry(path, false, SHARE_READ)
}

#[cfg(windows)]
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) identity: Identity,
    pub(crate) size: u64,
    last_write: u64,
}

#[cfg(windows)]
impl Stamp {
    pub(crate) fn read(file: &File) -> io::Result<Self> {
        use std::os::windows::fs::MetadataExt;
        let metadata = file.metadata()?;
        Ok(Self {
            identity: Identity::from_file(file)?,
            size: metadata.len(),
            last_write: metadata.last_write_time(),
        })
    }

    pub(crate) fn matches(&self, path: &std::path::Path) -> bool {
        open_regular(path)
            .and_then(|file| Self::read(&file))
            .is_ok_and(|current| current == *self)
    }
}
