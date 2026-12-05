//! Capture one guarded project scene load for an isolated Play Check.
use super::{check, scene_load_assets, CheckIdentity, CheckResources, ScriptSources, Snapshot};
use crate::scene_editor::project_startup::Observation;
use rot_scene::{component_scene::SavedComponentPin, physics_settings::PhysicsSettings};

pub(super) struct PreparedLoad {
    observation: Observation,
    pub(super) source_file: String,
    pub(super) scenes: Vec<(String, String)>,
    pub(super) target: SavedComponentPin,
    pub(super) expected: check::ExpectedSceneLoad,
    pub(super) resources: CheckResources,
    pub(super) scripts: ScriptSources,
}

impl PreparedLoad {
    pub(super) fn capture(
        snapshot: &Snapshot,
        file: &str,
        previous_scene_id: Option<&str>,
        source: &CheckIdentity,
        physics: &PhysicsSettings,
    ) -> Result<Self, String> {
        let project = snapshot.project.as_ref().map_err(Clone::clone)?;
        let source_file = snapshot
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|_| snapshot.path.parent() == Some(project.root()))
            .ok_or("Scene-load checks start in a saved scene in the project folder.")?;
        rot_scene::validate_scene_file(file).map_err(|error| error.to_string())?;
        if file == source_file {
            return Err("Choose a different saved scene as the destination.".into());
        }
        let observation = project.observe()?;
        let scenes = observation.play_scene_list()?;
        let target_id = scenes
            .iter()
            .find_map(|(name, id)| (name == file).then_some(id))
            .ok_or_else(|| format!("{file} is not in Scenes in Build."))?;
        if previous_scene_id.is_some_and(|id| id != target_id) {
            return Err(format!(
                "{file} now has a different scene ID. Clear and select the destination again."
            ));
        }
        let current_source = observation.read_scene_pin(source_file, &snapshot.saved.scene().id)?;
        if current_source.sha256() != source.scene_sha256 {
            return Err("The saved starting scene changed outside the editor. Reopen it.".into());
        }
        let target = observation.read_scene_pin(file, target_id)?;
        let resources = scene_load_assets(target.scene(), snapshot.store())?;
        let (identity, scripts) = resources.identity(&target, physics)?;
        if identity.action_map_sha256 != source.action_map_sha256 {
            return Err("Use the same input map in the starting and destination scenes.".into());
        }
        let expected = check::ExpectedSceneLoad {
            file: file.to_owned(),
            scene_id: target_id.clone(),
            identity,
            build_scenes_sha256: check::build_scene_list_sha256(&scenes),
        };
        Ok(Self {
            observation,
            source_file: source_file.to_owned(),
            scenes,
            target,
            expected,
            resources,
            scripts,
        })
    }

    pub(super) fn verify(
        &self,
        source: &SavedComponentPin,
        resources: &CheckResources,
        source_identity: &CheckIdentity,
        physics: &PhysicsSettings,
    ) -> Result<(), String> {
        let observed_source = self
            .observation
            .read_scene_pin(&self.source_file, &source.scene().id)?;
        if observed_source.sha256() != source_identity.scene_sha256
            || resources.identity(source, physics)?.0 != *source_identity
        {
            return Err("The starting scene or its resources changed during preparation.".into());
        }
        let expected = &self.expected;
        let target = self
            .observation
            .read_scene_pin(&expected.file, &expected.scene_id)?;
        if self.resources.identity(&target, physics)?.0 != expected.identity {
            return Err(format!(
                "Destination {} or its resources changed.",
                expected.file
            ));
        }
        Ok(())
    }

    pub(super) fn check_expected(&self, saved: &check::ExpectedSceneLoad) -> Result<(), String> {
        if self.expected.build_scenes_sha256 != saved.build_scenes_sha256 {
            return Err("Scenes in Build changed. Capture the scene load again.".into());
        }
        let changed = saved.identity.stale_fields(&self.expected.identity);
        if !changed.is_empty() {
            return Err(format!(
                "Destination {} changed ({}). Capture the scene load again.",
                saved.file,
                changed.join(", ")
            ));
        }
        Ok(())
    }
}
