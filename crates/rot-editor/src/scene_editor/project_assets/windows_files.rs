//! Held Windows paths and staged files for publishing new project assets.

use rot_support::platform::{delete_open_file, rename_open_file_noclobber, PinnedDirectory};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const FILE_ACCESS: u32 = 0x8000_0000 | 0x4000_0000 | 0x0001_0000; // Read, write and delete.
const SHARE_READ: u32 = 1;

pub(super) struct StagedFile {
    pub(super) file: File,
    keep: bool,
}

impl StagedFile {
    pub(super) fn create(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(FILE_ACCESS)
            .share_mode(SHARE_READ)
            .open(path)?;
        Ok(Self { file, keep: false })
    }

    pub(super) fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        let mut staged = Self::create(path)?;
        staged.file.write_all(bytes)?;
        staged.file.sync_all()?;
        Ok(staged)
    }

    pub(super) fn publish(&self, target: &Path) -> io::Result<()> {
        rename_open_file_noclobber(&self.file, target)
    }

    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = delete_open_file(&self.file);
        }
    }
}

pub(super) struct AssetDirectory {
    pub(super) path: PathBuf,
    pub(super) source: String,
    _pin: PinnedDirectory,
}

impl AssetDirectory {
    pub(super) fn open(root: &Path, folder: &Path) -> Option<Self> {
        let source = folder.to_str()?.replace('\\', "/");
        let mut components = source.split('/');
        if components.next() != Some("Assets") || !components.all(valid_component) {
            return None;
        }

        let path = root.join(source);
        // The pin walks the user's path before canonicalization can hide a
        // reparse point. Use the directory entries' spelling in the catalog.
        let pin = PinnedDirectory::open(&path).ok()?;
        let path = path.canonicalize().ok()?;
        let source = relative_asset_path(root, &path)?;
        Some(Self {
            path,
            source,
            _pin: pin,
        })
    }
}

pub(super) fn relative_asset_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?.replace('\\', "/");
    let mut components = relative.split('/');
    if !components.next()?.eq_ignore_ascii_case("Assets")
        || !components.clone().all(valid_component)
    {
        return None;
    }
    Some(
        std::iter::once("Assets")
            .chain(components)
            .collect::<Vec<_>>()
            .join("/"),
    )
}

pub(super) fn valid_component(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('.')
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

pub(super) fn occupied(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
