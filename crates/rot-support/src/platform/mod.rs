//! Platform-specific directories and optional local IPC primitives.

pub mod dirs;
#[cfg(feature = "ipc")]
pub mod ipc;
pub mod locale;
pub(crate) mod save_files;

/// Keeps an existing Windows directory and its ancestors in place for
/// operations that must use a pathname.
#[cfg(windows)]
pub struct PinnedDirectory {
    _directory: save_files::SaveDirectory,
}

#[cfg(windows)]
impl PinnedDirectory {
    /// Open a canonical path without following reparse points.
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let directory =
            save_files::SaveDirectory::open(path, false)?.ok_or(std::io::ErrorKind::NotFound)?;
        Ok(Self {
            _directory: directory,
        })
    }
}

#[cfg(feature = "audio-device")]
pub mod audio;
