//! Optional verification data for a Development Build's saved startup scene.
use super::super::play_checks::{component_check_assets, read_case, CheckResources};
use super::{BuildRequest, PublishError};
use rot_app::creation::{component_play_check, CreationManifest};
use rot_app::ResourceRoot;
use rot_assets::AssetStore;
use rot_behavior::play_check::{sidecar_path, PlayCheck, PACKAGED_PATH};
use rot_scene::component_scene::SavedComponentPin;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct BuildPlayCheck {
    path: PathBuf,
    resources: Result<CheckResources, String>,
}

impl BuildRequest {
    pub(super) fn prepare_development(&mut self, development: bool, assets: Option<&AssetStore>) {
        self.development = development;
        if !development {
            return;
        }
        let path = sidecar_path(self.source.path());
        let observed = path.symlink_metadata();
        if observed
            .as_ref()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        {
            return;
        }
        let resources = observed.map_err(|error| error.to_string()).and_then(|_| {
            if self.script_prefabs.scene_parts().next().is_some() {
                return Err("This scene uses additive parts. Run the check in the editor.".into());
            }
            if self.placed_prefabs.refreshes(&self.source) {
                return Err("Build refreshed a linked prefab. Reopen and save the scene, then update its Play Check.".into());
            }
            component_check_assets(self.source.scene(), assets)
                .map(|resources| resources.with_actions(&self.actions))
        });
        self.play_check = Some(BuildPlayCheck { path, resources });
    }
}

impl BuildPlayCheck {
    pub(super) fn stage(
        self,
        files: &mut super::host_build::Staging,
        stage: &Path,
        source: &SavedComponentPin,
        manifest: &CreationManifest,
        cancel: &AtomicBool,
    ) -> Result<Option<String>, PublishError> {
        let case_name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let prepared = (|| {
            let bytes = read_case(&self.path)?;
            let case = PlayCheck::decode(&bytes)?;
            if case.scene_load.is_some() {
                return Err("This Play Check expects a room load. Run it in the editor.".into());
            }
            let resources = self
                .resources?
                .with_game_variables(&manifest.game_variables)
                .with_shader_values(&manifest.shader_values);
            let (identity, _) = resources.identity(source, &manifest.physics)?;
            let stale = case.identity.stale_fields(&identity);
            if !stale.is_empty() {
                return Err(format!(
                    "Changed {}. Capture the saved scene again in Play Checks.",
                    stale.join(", ")
                ));
            }
            for (index, frame) in case.frames.iter().enumerate() {
                frame
                    .validate_only_against(resources.actions())
                    .map_err(|error| format!("Input frame {}: {error}", index + 1))?;
            }
            let root = ResourceRoot::new(stage)?;
            let stamp = component_play_check::encode_stamp(&root, manifest, &bytes, cancel)?;
            source
                .with_verified_saved(|| ())
                .map_err(|error| error.to_string())?;
            if read_case(&self.path)? != bytes {
                return Err(
                    "The saved check changed while building. Build again to include it.".into(),
                );
            }
            Ok((bytes, stamp))
        })();
        if cancel.load(Ordering::Relaxed) {
            return Err(PublishError::Cancelled);
        }
        let (bytes, stamp) = match prepared {
            Ok(payload) => payload,
            Err(diagnostic) => {
                return Ok(Some(format!(
                    "Play Check {case_name} was left out. {diagnostic}"
                )));
            }
        };
        let case_path = stage.join(PACKAGED_PATH);
        let directory = case_path.parent().expect("package check is in resources");
        files
            .mkdir_all(directory)
            .map_err(|error| error.to_string())?;
        files
            .write(case_path, bytes)
            .map_err(|error| error.to_string())?;
        files
            .write(stage.join(component_play_check::STAMP_PATH), stamp)
            .map_err(|error| error.to_string())?;
        Ok(None)
    }
}
