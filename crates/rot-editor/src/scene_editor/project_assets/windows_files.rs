//! Held Windows paths and staged files for publishing new project assets.

use rot_support::platform::{
    valid_windows_leaf, PublicationDirectory, PublicationFile, PublicationFolder,
};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

pub(super) struct StagedFile {
    file: PublicationFile,
    keep: bool,
}

impl StagedFile {
    pub(super) fn create(directory: &AssetDirectory, leaf: &str) -> io::Result<Self> {
        let file = directory.held().create_file(leaf)?;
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
    held: HeldDirectory,
}

enum HeldDirectory {
    Existing(PublicationDirectory),
    CreatedAssets {
        folder: PublicationFolder,
        keep: bool,
    },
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
        Some(Self {
            source,
            held: HeldDirectory::Existing(root),
        })
    }

    pub(super) fn create_assets(root: &PublicationDirectory) -> io::Result<Self> {
        Ok(Self {
            source: "Assets".into(),
            held: HeldDirectory::CreatedAssets {
                folder: root.create_folder("Assets")?,
                keep: false,
            },
        })
    }

    pub(super) fn identity(&self) -> io::Result<[u64; 3]> {
        crate::platform::file_identity::Identity::from_file(self.held().as_file())
            .map(|identity| identity.volume_and_file_id())
    }

    pub(super) fn held(&self) -> &PublicationDirectory {
        match &self.held {
            HeldDirectory::Existing(directory) => directory,
            HeldDirectory::CreatedAssets { folder, .. } => folder.directory(),
        }
    }

    pub(super) fn keep_created(&mut self) {
        if let HeldDirectory::CreatedAssets { keep, .. } = &mut self.held {
            *keep = true;
        }
    }

    pub(super) fn pin_file(&self, name: &str) -> io::Result<File> {
        if !valid_component(name) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // Our directory handle and its ancestors deny renames and deletion.
        // pin_regular opens the final entry without traversing reparse points.
        crate::platform::file_identity::pin_regular(&self.held().path()?.join(name))
    }

    pub(super) fn occupied(&self, name: &str) -> io::Result<bool> {
        self.held().occupied(name)
    }
}

impl Drop for AssetDirectory {
    fn drop(&mut self) {
        if let HeldDirectory::CreatedAssets {
            folder,
            keep: false,
        } = &self.held
        {
            // Removes only the held directory, and only if it is still empty.
            let _ = folder.delete();
        }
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
