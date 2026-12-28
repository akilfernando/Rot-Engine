//! Saved scenes read for the Localization Check list: each file is opened
//! read-only, parsed and dropped. No lock, session or recovery file is made,
//! nothing is imported and nothing is written.
use super::*;

/// When a scene file was last seen, to tell a stale check from a current one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) struct SceneStamp(Stamp);

/// A saved scene as the check read it.
pub(in crate::scene_editor) struct CheckedScene {
    pub scene: ComponentScene,
    /// Opens this file in the editor with an object selected, through the
    /// ordinary scene switch that asks about unsaved changes.
    #[cfg(any(target_os = "linux", windows))]
    pub pin: Option<ScenePin>,
}

impl ProjectDirectory {
    /// Scenes in Build in order, each with its file's stamp, or `None` when
    /// the file cannot be opened.
    pub(in crate::scene_editor) fn build_scene_stamps(
        &self,
    ) -> Result<Vec<(String, Option<SceneStamp>)>, String> {
        let observed = self.observe()?;
        Ok(observed
            .play_scene_list()?
            .into_iter()
            .map(|(file, _)| {
                let stamp = observed.child_stamp(&file).ok().map(SceneStamp);
                (file, stamp)
            })
            .collect())
    }

    /// Read one saved scene's objects to check its text.
    pub(in crate::scene_editor) fn read_scene_for_check(
        &self,
        filename: &str,
    ) -> Result<CheckedScene, String> {
        validate_filename(filename)?;
        let observed = Observation::rooted(&self.root, Some(&self.identity))?;
        let file = observed
            .open_regular(filename)
            .map_err(|failure| format!("Couldn't read {filename}. {failure}"))?;
        let mut bytes = Vec::new();
        (&file)
            .take(rot_scene::MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|failure| format!("Couldn't read {filename}. {failure}"))?;
        if bytes.len() as u64 > rot_scene::MAX_FILE_BYTES {
            return Err(format!("{filename} is larger than a scene can be."));
        }
        let scene = ComponentScene::read_json(bytes.as_slice())
            .map_err(|failure| format!("{filename}: {failure}"))?;
        Ok(CheckedScene {
            scene,
            #[cfg(any(target_os = "linux", windows))]
            pin: self.pin_search_match(filename, &file, &bytes).ok(),
        })
    }
}

#[cfg(any(target_os = "linux", windows))]
impl ScenePin {
    /// The same pin, selecting `object` once the scene opens.
    pub(in crate::scene_editor) fn selecting(mut self, object: String) -> Self {
        if let Some(hit) = &mut self.search {
            hit.object = Some(object);
        }
        self
    }
}
