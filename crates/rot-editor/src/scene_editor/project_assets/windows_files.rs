//! Held Windows paths and staged files for publishing new project assets.

use rot_support::platform::{valid_windows_leaf, PublicationDirectory, PublicationFile};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

pub(super) struct StagedFile {
    file: PublicationFile,
    keep: bool,
}

impl StagedFile {
    pub(super) fn create(directory: &AssetDirectory, leaf: &str) -> io::Result<Self> {
        let file = directory.held.create_file(leaf)?;
        Ok(Self { file, keep: false })
    }

    pub(super) fn as_file(&self) -> &File {
        self.file.as_file()
    }

    pub(super) fn write_bytes(
        directory: &AssetDirectory,
        leaf: &str,
        bytes: &[u8],
    ) -> io::Result<Self> {
        let staged = Self::create(directory, leaf)?;
        staged.as_file().write_all(bytes)?;
        staged.as_file().sync_all()?;
        Ok(staged)
    }

    pub(super) fn publish(&self, target: &str) -> io::Result<()> {
        self.file.rename_noclobber(target)
    }

    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = self.file.delete();
        }
    }
}

pub(super) struct AssetDirectory {
    pub(super) source: String,
    held: PublicationDirectory,
}

impl AssetDirectory {
    pub(super) fn open(
        mut root: PublicationDirectory,
        folder: &Path,
        create_assets: bool,
    ) -> Option<Self> {
        let relative = folder.to_str()?.replace('\\', "/");
        let mut components = relative.split('/');
        if components.next() != Some("Assets") || !components.clone().all(valid_component) {
            return None;
        }

        let project = root.path().ok()?;
        root.enter("Assets", create_assets && relative == "Assets")
            .ok()?;
        for name in components {
            root.enter(name, false).ok()?;
        }
        let source = relative_asset_path(&project, &root.path().ok()?)?;
        Some(Self { source, held: root })
    }

    pub(super) fn occupied(&self, name: &str) -> io::Result<bool> {
        self.held.occupied(name)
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
    !name.starts_with('.') && valid_windows_leaf(name)
}
