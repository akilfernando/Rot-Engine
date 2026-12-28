//! Build into a new direct sibling. Every child starts life in this table
//! before we write to it. Cleanup never enumerates a tree to decide what to delete.
use super::{directory_matches, file_identity, open_directory, spawn, Identity, APPLICATION};
use rot_support::platform::{
    delete_open_file, valid_windows_leaf, PublicationDirectory, PublicationFile, PublicationFolder,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

mod inventory;
use inventory::{Inventory, Pins};

fn changed() -> io::Error {
    io::Error::other("The prepared game folder or its contents changed. Build again.")
}

fn leaf(path: &Path) -> io::Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| valid_windows_leaf(name))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a direct build entry.",
            )
        })
}

enum Owner {
    Directory(PublicationFolder),
    File(PublicationFile),
    Verified(File),
}

impl Owner {
    fn file(&self) -> &File {
        match self {
            Self::Directory(dir) => dir.directory().as_file(),
            Self::File(file) => file.as_file(),
            Self::Verified(file) => file,
        }
    }
}

pub(crate) struct Staging {
    submitted: PathBuf,
    parent: PublicationDirectory,
    root: PublicationFolder,
    path: PathBuf,
    owners: BTreeMap<PathBuf, Owner>,
    armed: bool,
}

impl Staging {
    pub(crate) fn new(parent: &Path, submitted: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pinned = PublicationDirectory::open(parent)?;
        if !directory_matches(parent, pinned.as_file()) || submitted.canonicalize()? != parent {
            return Err(changed());
        }
        // A leftover or a concurrent build never becomes our staging directory.
        for _ in 0..128 {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!(".rot-build-{}-{serial:x}", std::process::id());
            let root = match pinned.create_folder(&name) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                other => other?,
            };
            return Ok(Self {
                submitted: submitted.to_owned(),
                parent: pinned,
                root,
                path: parent.join(name),
                owners: BTreeMap::new(),
                armed: true,
            });
        }
        Err(io::Error::other("Could not reserve a new build folder."))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn parent_matches(&self) -> bool {
        let parent = self.path.parent().expect("build sibling");
        directory_matches(parent, self.parent.as_file())
            && self.submitted.canonicalize().is_ok_and(|p| p == parent)
    }

    pub(crate) fn stage_matches(&self) -> bool {
        directory_matches(&self.path, self.root.directory().as_file())
    }

    fn folder(&self, relative: &Path) -> io::Result<&PublicationDirectory> {
        if relative.as_os_str().is_empty() {
            return Ok(self.root.directory());
        }
        match self.owners.get(relative) {
            Some(Owner::Directory(folder)) => Ok(folder.directory()),
            _ => Err(changed()),
        }
    }

    pub(crate) fn mkdir(&mut self, path: &Path) -> io::Result<()> {
        let relative = path.strip_prefix(&self.path).map_err(|_| changed())?;
        let parent = self.folder(relative.parent().ok_or_else(changed)?)?;
        let folder = parent.create_folder(leaf(relative)?)?;
        self.owners
            .insert(relative.to_owned(), Owner::Directory(folder));
        Ok(())
    }

    pub(crate) fn mkdir_all(&mut self, path: &Path) -> io::Result<()> {
        let mut relative = PathBuf::new();
        for component in path
            .strip_prefix(&self.path)
            .map_err(|_| changed())?
            .components()
        {
            let Component::Normal(name) = component else {
                return Err(changed());
            };
            let child = relative.join(name);
            if !self.owners.contains_key(&child) {
                let folder = self.folder(&relative)?.create_folder(leaf(&child)?)?;
                self.owners.insert(child.clone(), Owner::Directory(folder));
            } else {
                self.folder(&child)?;
            }
            relative = child;
        }
        Ok(())
    }

    fn create(&mut self, path: &Path) -> io::Result<&File> {
        let relative = path.strip_prefix(&self.path).map_err(|_| changed())?;
        let parent = self.folder(relative.parent().ok_or_else(changed)?)?;
        let file = parent.create_file(leaf(relative)?)?;
        Ok(self
            .owners
            .entry(relative.to_owned())
            .or_insert(Owner::File(file))
            .file())
    }

    pub(crate) fn write(
        &mut self,
        path: impl AsRef<Path>,
        bytes: impl AsRef<[u8]>,
    ) -> io::Result<()> {
        self.create(path.as_ref())?.write_all(bytes.as_ref())
    }

    pub(crate) fn payload(
        &mut self,
        path: &Path,
        payload: rot_assets::ExportPayload,
    ) -> Result<(), rot_assets::AssetError> {
        payload.write_into(self.create(path)?)
    }

    pub(crate) fn copy_player(&mut self, _path: &Path, player: &mut File) -> io::Result<()> {
        io::copy(player, &mut self.create(&self.path.join(APPLICATION))?)?;
        Ok(())
    }

    pub(crate) fn inventory(&self, cancelled: &AtomicBool) -> io::Result<Inventory> {
        Inventory::record(self, cancelled)
    }

    /// The inventory of a folder that holds game data and no player: the
    /// cook Play makes for its extra players, which run the player beside
    /// the editor.
    pub(crate) fn inventory_data(&self, cancelled: &AtomicBool) -> io::Result<Inventory> {
        Inventory::record_data(self, cancelled)
    }

    pub(crate) fn publish_ready(
        &mut self,
        destination: &Path,
        inventory: Inventory,
        cancelled: &AtomicBool,
    ) -> io::Result<PublishedFolder> {
        self.handoff(
            destination,
            inventory,
            false,
            || cancelled.load(Ordering::Relaxed),
            |_| {},
        )
    }

    #[cfg(test)]
    pub(crate) fn publish(&mut self, destination: &Path) -> io::Result<PublishedFolder> {
        let cancel = AtomicBool::new(false);
        let inventory = self.inventory(&cancel)?;
        self.publish_ready(destination, inventory, &cancel)
    }

    #[cfg(test)]
    fn transfer(
        &mut self,
        destination: &Path,
        close_children: bool,
        after_move: impl FnOnce(&mut Self),
    ) -> io::Result<PublishedFolder> {
        let inventory = self.inventory(&AtomicBool::new(false))?;
        self.handoff(destination, inventory, close_children, || false, after_move)
    }

    fn handoff(
        &mut self,
        destination: &Path,
        inventory: Inventory,
        close_children: bool,
        cancelled: impl Fn() -> bool,
        after_move: impl FnOnce(&mut Self),
    ) -> io::Result<PublishedFolder> {
        let name = leaf(destination)?;
        if !self.armed
            || !self.stage_matches()
            || !self.parent_matches()
            || destination.parent() != self.path.parent()
        {
            return Err(changed());
        }
        let expected = Identity::from_file(self.root.directory().as_file())?;
        inventory.verify_names(&self.path)?;
        if !self.parent_matches() {
            return Err(changed());
        }
        // Some filesystems refuse a directory rename while a descendant is open.
        // Keep the root and its ancestor chain throughout both paths.
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let retry = if close_children {
            true
        } else {
            match self.root.rename_noclobber(name) {
                Ok(()) => false,
                Err(e)
                    if matches!(e.raw_os_error(), Some(5 | 32 | 33))
                        && !self.parent.occupied(name)? =>
                {
                    true
                }
                Err(e) => return Err(e),
            }
        };
        let moved = if retry {
            // A cancelled first attempt can still discard by handle. Avoid
            // reopening and hashing the whole game just to clean it up.
            if cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.owners.clear();
            if cancelled() {
                Err(io::ErrorKind::Interrupted.into())
            } else {
                self.root.rename_noclobber(name)
            }
        } else {
            Ok(())
        };
        if moved.is_ok() {
            self.path = destination.to_owned();
            after_move(self);
        }
        // A handle opened before a rename can report the wrong volume on
        // Wine. Compare a fresh handle to the original, full identity.
        let directory = open_directory(&self.path).map_err(io::Error::other)?;
        if Identity::from_file(&directory)? != expected || self.path.canonicalize()? != self.path {
            return Err(changed());
        }
        if retry {
            inventory.reclaim(self)?;
        }
        moved?;
        inventory.verify_names(&self.path)?;
        if !self.parent_matches() {
            return Err(changed());
        }
        self.armed = false;
        self.owners.clear();
        Ok(PublishedFolder {
            directory,
            expected,
            inventory,
            prepared: None,
        })
    }

    pub(crate) fn discard(&mut self) -> io::Result<()> {
        if !std::mem::take(&mut self.armed) {
            return Ok(());
        }
        // Reverse component order removes children before their parents.
        // An unrecognized entry keeps its directory non-empty.
        let mut failed = false;
        while let Some((_, owner)) = self.owners.pop_last() {
            failed |= delete_open_file(owner.file()).is_err();
        }
        if self.root.delete().is_err() || failed {
            return Err(io::Error::other(format!(
                "Some files remain at {}. Check this folder before removing it.",
                self.path.display()
            )));
        }
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = self.discard();
    }
}

pub(crate) struct PublishedFolder {
    directory: File,
    expected: Identity,
    inventory: Inventory,
    prepared: Option<io::Result<Pins>>,
}

impl PublishedFolder {
    pub(crate) fn matches(&self, path: &Path) -> bool {
        directory_matches(path, &self.directory)
            && Identity::from_file(&self.directory).is_ok_and(|id| id == self.expected)
    }

    fn for_run(&self, application: &Path, cancelled: &AtomicBool) -> io::Result<Pins> {
        let path = application.parent().ok_or_else(changed)?;
        if application != path.join(APPLICATION) {
            return Err(changed());
        }
        let root = PublicationDirectory::open(path)?;
        if !self.matches(path) || Identity::from_file(root.as_file())? != self.expected {
            return Err(changed());
        }
        self.inventory.pin_game(path, root, cancelled)
    }

    /// Hash and pin on the build worker. The editor still decides whether
    /// Run was cancelled when it receives the worker's result.
    pub(crate) fn prepare_run(&mut self, application: &Path, cancelled: &AtomicBool) {
        self.prepared = Some(self.for_run(application, cancelled));
    }

    pub(crate) fn launch(&self, application: &Path) -> io::Result<()> {
        self.launch_with(application, spawn)
    }

    fn launch_with(
        &self,
        application: &Path,
        start: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        let _pins = self
            .prepared
            .as_ref()
            .ok_or_else(changed)?
            .as_ref()
            .map_err(|error| io::Error::new(error.kind(), error.to_string()))?;
        let path = application.parent().ok_or_else(changed)?;
        if application != path.join(APPLICATION) || !self.matches(path) {
            return Err(changed());
        }
        // The worker's handles keep every verified entry in place while
        // the result travels to the editor. Check for newly added names.
        self.inventory.verify_names(path)?;
        start(application)
    }

    pub(crate) fn finish_run(&mut self) {
        self.prepared = None;
        self.inventory = Inventory::default();
    }

    #[cfg(test)]
    pub(crate) fn fixture(path: &Path) -> io::Result<Self> {
        let directory = open_directory(path)?;
        Ok(Self {
            expected: Identity::from_file(&directory)?,
            directory,
            inventory: Inventory::default(),
            prepared: None,
        })
    }
}

#[cfg(test)]
mod tests;
