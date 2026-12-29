//! Which scenes of a project are open together, in
//! `open-scenes/<hash>.json` beside the preferences: the project folder is
//! hashed as a scene is for `scene-views`. A project with one scene open
//! has no file.
use super::{PreferenceLock, Workspace};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The most scenes open together, the active one included.
pub(crate) const MAX_OPEN_SCENES: usize = 8;

#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    /// File names in the project folder, in the order they were opened.
    scenes: Vec<String>,
}

impl Workspace {
    fn open_scenes_path(&self, project: &Path) -> Result<Option<PathBuf>, String> {
        let Some(state) = &self.storage.path else {
            return Ok(None);
        };
        let project = project.canonicalize().map_err(|error| error.to_string())?;
        let id = Sha256::digest(project.as_os_str().as_encoded_bytes());
        Ok(Some(
            state
                .with_file_name("open-scenes")
                .join(format!("{id:x}.json")),
        ))
    }

    /// The scenes last open together in `project`; empty for one scene. A
    /// file that cannot be read counts as none.
    pub(crate) fn open_scenes(&self, project: &Path) -> Vec<String> {
        let Ok(Some(path)) = self.open_scenes_path(project) else {
            return Vec::new();
        };
        let Ok(bytes) = rot_assets::read_regular_file(&path, 64 * 1024) else {
            return Vec::new();
        };
        let Ok(stored) = serde_json::from_slice::<Stored>(&bytes) else {
            return Vec::new();
        };
        let mut scenes = Vec::new();
        for file in stored.scenes {
            if scenes.len() < MAX_OPEN_SCENES
                && rot_scene::validate_scene_file(&file).is_ok()
                && !scenes.contains(&file)
            {
                scenes.push(file);
            }
        }
        scenes
    }

    /// Remember the scenes open together in `project`. One or none removes
    /// the file.
    pub(crate) fn set_open_scenes(&self, project: &Path, scenes: &[String]) -> Result<(), String> {
        let Some(path) = self.open_scenes_path(project)? else {
            return Ok(());
        };
        if scenes.len() < 2 {
            return match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(error.to_string())
                }
                _ => Ok(()),
            };
        }
        if self.open_scenes(project) == scenes {
            return Ok(());
        }
        let parent = path.parent().expect("open scenes directory");
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let lock = PreferenceLock::acquire(&path)?;
        let mut output =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        serde_json::to_writer(
            &mut output,
            &Stored {
                scenes: scenes.to_vec(),
            },
        )
        .map_err(|error| error.to_string())?;
        output
            .as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        output
            .persist(&lock.path)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_scenes_are_kept_for_each_project_and_one_scene_keeps_no_file() {
        let folder = tempfile::tempdir().unwrap();
        let (village, city) = (folder.path().join("village"), folder.path().join("city"));
        std::fs::create_dir(&village).unwrap();
        std::fs::create_dir(&city).unwrap();
        let workspace = Workspace::at_for_test(folder.path().join("editor.json"));
        let names = |files: &[&str]| files.iter().map(|file| (*file).to_owned()).collect();
        let two: Vec<String> = names(&["a.scene.json", "b.scene.json"]);
        assert!(workspace.open_scenes(&village).is_empty());
        workspace.set_open_scenes(&village, &two).unwrap();
        assert_eq!(workspace.open_scenes(&village), two);
        assert!(workspace.open_scenes(&city).is_empty());
        let stored = workspace.open_scenes_path(&village).unwrap().unwrap();
        std::fs::write(
            &stored,
            br#"{"scenes":["a.scene.json","../b.scene.json","a.scene.json"],"later":1}"#,
        )
        .unwrap();
        assert_eq!(workspace.open_scenes(&village), two[..1]);
        std::fs::write(&stored, b"{").unwrap();
        assert!(workspace.open_scenes(&village).is_empty());
        workspace.set_open_scenes(&village, &two[..1]).unwrap();
        assert!(!stored.exists());
        workspace.set_open_scenes(&village, &[]).unwrap();
        assert!(!folder.path().join("editor.json").exists());
    }
}
