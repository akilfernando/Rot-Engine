//! Platform-specific directories and optional local IPC primitives.

pub mod dirs;
#[cfg(windows)]
#[allow(unsafe_code)]
mod open_files;
#[cfg(windows)]
pub use open_files::{
    delete_open_file, file_change_time, windows_names_equal, MoveFile, PublicationDirectory,
    PublicationFile, PublicationFolder,
};
#[cfg(feature = "ipc")]
pub mod ipc;
pub mod locale;
pub(crate) mod save_files;

const LEAF_UNITS: usize = 255;

/// Windows names accepted as one ordinary directory entry. Internal staging
/// names may start with a dot.
pub fn valid_windows_leaf(name: &str) -> bool {
    if name.is_empty()
        || name.encode_utf16().count() > LEAF_UNITS
        || name.ends_with(['.', ' '])
        || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !matches!(
        (stem.get(..3), stem.get(3..)),
        (
            Some("COM" | "LPT"),
            Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
    )
}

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
