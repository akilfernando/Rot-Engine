//! A staged scene and its direct project directory stay held through publication.
use super::SCENE_FILENAME_TAKEN;
use super::{error, open_direct_regular, stamp, Identity, ProjectDirectory, Stamp};
use crate::scene_editor::component_workspace::component_new_scene::new_scene_id;
use rot_support::platform::{PublicationDirectory, PublicationFile};
use std::{fs::File, io, path::Path};

pub(super) struct StagedScene {
    file: PublicationFile,
    directory: PublicationDirectory,
    cleanup_armed: bool,
}

pub(in crate::scene_editor) struct PublishedSceneGuard {
    _staged: StagedScene,
}

impl StagedScene {
    pub(super) fn create(project: &ProjectDirectory, filename: &str) -> Result<Self, String> {
        let directory = PublicationDirectory::open(&project.root).map_err(error)?;
        verify_directory(&directory, project)?;
        if directory.occupied(filename).map_err(error)? {
            return Err(SCENE_FILENAME_TAKEN.into());
        }
        let leaf = format!(".{}.tmp", new_scene_id());
        let file = directory.create_file(&leaf).map_err(error)?;
        Ok(Self {
            file,
            directory,
            cleanup_armed: true,
        })
    }

    pub(super) fn as_file(&self) -> &File {
        self.file.as_file()
    }

    pub(super) fn publish(
        mut self,
        project: &ProjectDirectory,
        path: &Path,
        expected: &Stamp,
    ) -> Result<PublishedSceneGuard, String> {
        if let Err(failure) = self.rename_and_verify(project, path, expected) {
            return Err(self.fail(failure));
        }
        self.cleanup_armed = false;
        Ok(PublishedSceneGuard { _staged: self })
    }

    fn rename_and_verify(
        &self,
        project: &ProjectDirectory,
        path: &Path,
        expected: &Stamp,
    ) -> Result<(), String> {
        verify_directory(&self.directory, project)?;
        project.verify()?;
        if stamp(self.as_file())? != *expected {
            return Err("The prepared scene changed before it could be created.".into());
        }
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a validated direct UTF-8 filename");
        if let Err(failure) = self.file.rename_noclobber(filename) {
            if failure.kind() == io::ErrorKind::AlreadyExists
                || self
                    .directory
                    .occupied(filename)
                    .is_ok_and(|occupied| occupied)
            {
                return Err(SCENE_FILENAME_TAKEN.into());
            }
            return Err(error(failure));
        }
        // Wine can report a different volume ID on the source handle after the
        // rename. Compare a fresh direct handle with the complete pre-move stamp.
        let published = open_direct_regular(path).map_err(error)?;
        if stamp(&published)? != *expected {
            return Err("The new scene was replaced before it could be opened.".into());
        }
        project.verify()
    }

    pub(super) fn fail(mut self, failure: String) -> String {
        match self.discard() {
            Ok(()) => failure,
            Err(cleanup) => format!("{failure} Could not remove the prepared scene: {cleanup}"),
        }
    }

    fn discard(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.cleanup_armed) {
            self.file.delete()?;
        }
        Ok(())
    }
}

impl Drop for StagedScene {
    fn drop(&mut self) {
        if let Err(failure) = self.discard() {
            log::warn!("Could not remove the prepared scene: {failure}");
        }
    }
}

fn verify_directory(
    directory: &PublicationDirectory,
    project: &ProjectDirectory,
) -> Result<(), String> {
    if Identity::from_file(directory.as_file()).map_err(error)? != project.identity {
        return Err("The project folder moved or was replaced. Reopen the project.".into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn new_scene_staging_cleans_up_when_the_reopened_file_has_a_different_identity() {
    use rot_scene::{component_scene::ComponentScene, Scene, Session};
    use std::{fs, io::Write};

    let folder = tempfile::tempdir().unwrap();
    let project = ProjectDirectory::capture(folder.path()).unwrap();
    let filename = "Room.scene.json";
    let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("room")).unwrap()).unwrap();
    let mut prepared = project.prepare_scene(filename, &scene).unwrap();

    // Simulate a final lookup returning a different entry with identical
    // content and last-write time. Cleanup must only touch the held file.
    let other = tempfile::tempdir().unwrap();
    let foreign_path = other.path().canonicalize().unwrap().join(filename);
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let mut foreign = File::options()
        .create_new(true)
        .write(true)
        .open(&foreign_path)
        .unwrap();
    foreign.write_all(&bytes).unwrap();
    foreign
        .set_modified(prepared.stamp.modified.unwrap())
        .unwrap();
    drop(foreign);
    let foreign_stamp = stamp(&open_direct_regular(&foreign_path).unwrap()).unwrap();
    assert_eq!(foreign_stamp.bytes, prepared.stamp.bytes);
    assert_eq!(foreign_stamp.modified, prepared.stamp.modified);
    assert_ne!(foreign_stamp.identity, prepared.stamp.identity);
    prepared.path = foreign_path.clone();

    assert_eq!(
        prepared.publish().err().as_deref(),
        Some("The new scene was replaced before it could be opened.")
    );
    assert!(fs::read_dir(folder.path()).unwrap().next().is_none());
    assert_eq!(fs::read(foreign_path).unwrap(), bytes);
}
