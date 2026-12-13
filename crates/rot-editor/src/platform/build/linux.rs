//! Linux retains the descriptor-relative no-replace handoff and archive path.
use super::{directory_matches, open_directory, spawn, APPLICATION};
use std::{
    fs::{self, File},
    io,
    path::Path,
};

pub(crate) struct Staging {
    temp: Option<tempfile::TempDir>,
    directory: File,
    pub(crate) parent: File,
}

impl Staging {
    pub(crate) fn new(parent: &Path, _submitted: &Path) -> io::Result<Self> {
        let owner = open_directory(parent)?;
        let temp = tempfile::Builder::new()
            .prefix(".rot-build-")
            .tempdir_in(parent)?;
        let directory = open_directory(temp.path())?;
        Ok(Self {
            temp: Some(temp),
            directory,
            parent: owner,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.temp.as_ref().expect("unpublished build").path()
    }

    pub(crate) fn parent_matches(&self) -> bool {
        directory_matches(
            self.path().parent().expect("temporary sibling"),
            &self.parent,
        )
    }

    pub(crate) fn stage_matches(&self) -> bool {
        directory_matches(self.path(), &self.directory)
    }

    pub(crate) fn mkdir(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    pub(crate) fn mkdir_all(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    pub(crate) fn write(
        &mut self,
        path: impl AsRef<Path>,
        bytes: impl AsRef<[u8]>,
    ) -> io::Result<()> {
        fs::write(path, bytes)
    }

    pub(crate) fn payload(
        &mut self,
        path: &Path,
        payload: rot_assets::ExportPayload,
    ) -> Result<(), rot_assets::AssetError> {
        payload.write_to(path)
    }

    pub(crate) fn copy_player(&mut self, path: &Path, _player: &mut File) -> io::Result<()> {
        // Preserve the executable's Unix mode and existing filesystem copy path.
        fs::copy(path, self.path().join(APPLICATION))?;
        Ok(())
    }

    pub(crate) fn publish(&mut self, destination: &Path) -> io::Result<PublishedFolder> {
        use rustix::fs::{renameat_with, RenameFlags};
        let directory = self.directory.try_clone()?;
        renameat_with(
            &self.parent,
            self.path().file_name().expect("staging directory name"),
            &self.parent,
            destination.file_name().expect("build directory name"),
            RenameFlags::NOREPLACE,
        )?;
        let _ = self.temp.take().expect("unpublished build").keep();
        if !directory_matches(destination.parent().expect("output parent"), &self.parent)
            || !directory_matches(destination, &directory)
        {
            return Err(io::Error::other(
                "The published build folder could not be verified.",
            ));
        }
        Ok(PublishedFolder(directory))
    }
}

pub(crate) struct PublishedFolder(File);

impl PublishedFolder {
    pub(crate) fn matches(&self, path: &Path) -> bool {
        directory_matches(path, &self.0)
    }

    pub(crate) fn launch(&self, application: &Path) -> io::Result<()> {
        spawn(application)
    }

    #[cfg(test)]
    pub(crate) fn fixture(path: &Path) -> io::Result<Self> {
        open_directory(path).map(Self)
    }
}

#[test]
fn build_refuses_an_unexpected_link_in_place_of_the_assets_folder() {
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let outside = parent.join("external");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("file"), b"untouched").unwrap();
    let mut stage = Staging::new(&parent, &parent).unwrap();
    let destination = stage.path().join("assets");
    std::os::unix::fs::symlink(&outside, &destination).unwrap();
    assert!(stage.mkdir(&destination).is_err());
    assert_eq!(fs::read(outside.join("file")).unwrap(), b"untouched");
}
