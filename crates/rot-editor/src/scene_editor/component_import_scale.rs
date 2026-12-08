//! An OBJ's or a model's Import Scale in the asset Inspector. The scale is
//! written to the sidecar through project history, so Edit → Undo restores
//! it, and the Assets watcher re-imports only that asset.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetKind, AssetStatus, AssetStore, ImportScale};
use rot_scene::{component_scene::ProjectPlayerEdit, SceneError};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

/// What the saved-file check found: the saved scenes and prefabs that
/// place the model, or why they could not all be read.
pub(super) type SavedPlacements = Result<Vec<String>, String>;

/// A background check of the saved files before an Inspector change.
#[derive(Clone)]
struct PendingScale {
    id: String,
    scale: f32,
    result: Arc<Mutex<Option<SavedPlacements>>>,
}

/// The refusal for placements in saved files, or `None` when there are
/// none. The Inspector and MCP both use it.
pub(super) fn saved_refusal(saved: &SavedPlacements) -> Option<String> {
    match saved {
        Ok(files) => match files.split_first() {
            None => None,
            Some((file, [])) => Some(Text::ImportScaleSaved.plain().replace("{file}", file)),
            Some((file, rest)) => Some(
                Text::ImportScaleSavedMore
                    .plain()
                    .replace("{file}", file)
                    .replace("{count}", &rest.len().to_string()),
            ),
        },
        Err(reason) => Some(
            Text::ImportScaleUnchecked
                .plain()
                .replace("{reason}", reason),
        ),
    }
}

/// The IDs a model's placements store: the model itself and its meshes.
/// Empty for an OBJ, whose placements have no node offsets.
pub(super) fn placement_ids(store: &AssetStore, id: &str) -> BTreeSet<String> {
    let mut ids = model_meshes(store, id);
    if store.model(id).is_some() {
        ids.insert(id.to_owned());
    }
    ids
}

/// The saved files that place `id`, read now. Used by MCP; the Inspector
/// runs the same scan on a background thread.
pub(super) fn saved_placements(store: &AssetStore, id: &str) -> SavedPlacements {
    let ids = placement_ids(store, id);
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    super::project_uses_scan::placements(store.root(), &ids, &|| false)
}

/// One planned change: the sidecar's scale before and after, and its
/// Undo entry. `None` when nothing changes.
pub(super) struct ScalePlan {
    pub(super) source: String,
    pub(super) before: Option<ImportScale>,
    pub(super) after: Option<ImportScale>,
    pub(super) history: ProjectPlayerEdit,
}

/// Every check an Import Scale change passes, shared by the Inspector and
/// MCP: a valid scale, a ready OBJ or model in Assets, and for a model no
/// placement in the open scene or in any saved scene or prefab.
pub(super) fn plan_import_scale(
    store: &AssetStore,
    id: &str,
    scale: Option<ImportScale>,
    open_scene: &serde_json::Value,
    saved: &SavedPlacements,
) -> Result<Option<ScalePlan>, String> {
    if let Some(scale) = scale {
        scale.validate().map_err(|error| error.to_string())?;
    }
    let (source, before) = scalable(store, id).ok_or("Choose a ready OBJ or model.")?;
    if !source.starts_with("Assets/") {
        return Err("Only an asset in Assets has a sidecar to keep its Import Scale.".into());
    }
    let ids = placement_ids(store, id);
    if !ids.is_empty() {
        if names_any(open_scene, &ids) {
            return Err(Text::ImportScalePlaced.plain().into());
        }
        if let Some(refusal) = saved_refusal(saved) {
            return Err(refusal);
        }
    }
    let after = scale.and_then(|scale| ImportScale::stored(scale.0));
    Ok(ImportScaleHistory::edit(id, &source, before, scale)
        .map_err(|error| error.to_string())?
        .map(|history| ScalePlan {
            source,
            before,
            after,
            history,
        }))
}

/// One side of an Import Scale Undo step. The field names differ from the
/// other import histories', so each entry reads back as its own kind.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportScaleHistory {
    scaled_asset: String,
    source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    import_scale: Option<ImportScale>,
}

impl ImportScaleHistory {
    pub(super) fn edit(
        id: &str,
        source: &str,
        before: Option<ImportScale>,
        after: Option<ImportScale>,
    ) -> Result<Option<ProjectPlayerEdit>, SceneError> {
        let after = after.and_then(|scale| ImportScale::stored(scale.0));
        if before == after {
            return Ok(None);
        }
        let state = |import_scale| Self {
            scaled_asset: id.into(),
            source: source.into(),
            import_scale,
        };
        let encode = |state: &Self| {
            serde_json::to_vec(state)
                .map(Into::into)
                .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        Ok(Some(ProjectPlayerEdit {
            before: encode(&state(before))?,
            after: encode(&state(after))?,
        }))
    }

    /// Undo or Redo: write `after` to the sidecar if it still holds `self`.
    pub(super) fn publish(
        &self,
        after: &Self,
        store: Option<&AssetStore>,
    ) -> Result<(), SceneError> {
        if self.scaled_asset != after.scaled_asset || self.source != after.source {
            return Err(SceneError::Invalid(
                "Import Scale history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid("Wait for project assets to load.".into()))?
            .edit_import_scale(
                &self.scaled_asset,
                &self.source,
                self.import_scale,
                after.import_scale,
            )
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

/// The asset's source and current scale when it is a ready OBJ or model
/// in Assets.
pub(super) fn scalable(store: &AssetStore, id: &str) -> Option<(String, Option<ImportScale>)> {
    if let Some(model) = store.model(id) {
        return Some((model.source.clone(), model.import_scale));
    }
    store
        .asset_info(id)
        .filter(|info| {
            info.kind == AssetKind::Mesh
                && info.status == AssetStatus::Ready
                && info.source.ends_with(".obj")
        })
        .map(|info| (info.source.clone(), info.import_scale))
}

/// The mesh IDs a model's placements use.
pub(super) fn model_meshes(store: &AssetStore, id: &str) -> BTreeSet<String> {
    store
        .model(id)
        .map(|model| {
            model
                .nodes
                .values()
                .flat_map(|node| node.mesh_id.iter().chain(&node.lod_mesh_ids).cloned())
                .collect()
        })
        .unwrap_or_default()
}

fn names_any(value: &serde_json::Value, ids: &BTreeSet<String>) -> bool {
    match value {
        serde_json::Value::String(text) => ids.contains(text),
        serde_json::Value::Array(items) => items.iter().any(|item| names_any(item, ids)),
        serde_json::Value::Object(map) => map.values().any(|item| names_any(item, ids)),
        _ => false,
    }
}

impl ComponentWorkspace {
    /// Change `id`'s Import Scale. A model placed in the open scene keeps
    /// the node offsets it was placed with, so its scale is refused until
    /// those placements are removed.
    /// `saved` is the saved-file check for this model, already run.
    pub(super) fn set_import_scale(
        &mut self,
        id: &str,
        scale: Option<ImportScale>,
        saved: &SavedPlacements,
    ) -> Result<(), String> {
        if self.runtime.in_play_mode() {
            return Err(Text::ImportScaleStopPlay.plain().into());
        }
        let store = self
            .assets
            .as_ref()
            .ok_or("Wait for the project assets to load.")?;
        let scene =
            serde_json::to_value(self.session.scene()).map_err(|error| error.to_string())?;
        let Some(ScalePlan {
            source,
            before,
            after,
            history,
        }) = plan_import_scale(store, id, scale, &scene, saved)?
        else {
            return Ok(());
        };
        self.session
            .edit_project_player(
                self.session.revision(),
                Text::ImportScale.plain(),
                history,
                || {
                    store
                        .edit_import_scale(id, &source, before, after)
                        .map_err(|error| SceneError::Invalid(error.to_string()))
                },
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// Apply a finished background check, if there is one.
    fn finish_scale_check(&mut self, ui: &egui::Ui) -> Option<String> {
        let key = egui::Id::unique("import-scale-check");
        let pending = ui.data(|data| data.get_temp::<PendingScale>(key))?;
        let result = pending.result.lock().ok()?.clone();
        let Some(saved) = result else {
            return Some(pending.id);
        };
        ui.data_mut(|data| data.remove::<PendingScale>(key));
        let files = egui::Id::unique(("import-scale-files", &pending.id));
        match &saved {
            Ok(list) if !list.is_empty() => {
                ui.data_mut(|data| {
                    data.insert_temp(files, Arc::new(list.clone()));
                });
            }
            _ => ui.data_mut(|data| data.remove::<Arc<Vec<String>>>(files)),
        }
        self.asset_import_error = self
            .set_import_scale(&pending.id, Some(ImportScale(pending.scale)), &saved)
            .err();
        None
    }

    /// Check the saved files off the UI thread, then apply the change.
    fn begin_scale_check(&mut self, ui: &egui::Ui, id: &str, scale: f32) {
        let Some(store) = self.assets.as_ref() else {
            return;
        };
        let ids = placement_ids(store, id);
        if ids.is_empty() {
            self.asset_import_error = self
                .set_import_scale(id, Some(ImportScale(scale)), &Ok(Vec::new()))
                .err();
            return;
        }
        let result = Arc::new(Mutex::new(None));
        let (root, sink, ctx) = (
            store.root().to_owned(),
            Arc::clone(&result),
            ui.ctx().clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("rot-import-scale-check".into())
            .spawn(move || {
                let found = super::project_uses_scan::placements(&root, &ids, &|| false);
                if let Ok(mut slot) = sink.lock() {
                    *slot = Some(found);
                }
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.asset_import_error = Some(
                Text::ImportScaleUnchecked
                    .plain()
                    .replace("{reason}", "the check could not start"),
            );
            return;
        }
        let pending = PendingScale {
            id: id.to_owned(),
            scale,
            result,
        };
        ui.data_mut(|data| data.insert_temp(egui::Id::unique("import-scale-check"), pending));
    }

    pub(super) fn import_scale_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let checking = self.finish_scale_check(ui);
        let Some(id) = self.asset_browser.selected.clone() else {
            return;
        };
        let Some((source, scale)) = self.assets.as_ref().and_then(|store| scalable(store, &id))
        else {
            return;
        };
        let editable = !blocked
            && !self.runtime.in_play_mode()
            && source.starts_with("Assets/")
            && checking.is_none();
        let memory = egui::Id::unique(("import-scale-draft", &id));
        let mut value = ui
            .data(|data| data.get_temp::<f32>(memory))
            .unwrap_or_else(|| ImportScale::factor(scale));
        ui.separator();
        let response = ui
            .add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label(Text::ImportScale.plain());
                    ui.add(
                        egui::DragValue::new(&mut value)
                            .range(ImportScale::RANGE)
                            .speed(0.01)
                            .max_decimals(4),
                    )
                    .labelled_by(label.id)
                })
                .inner
            })
            .inner;
        if response.changed() {
            ui.data_mut(|data| data.insert_temp(memory, value));
        }
        if response.drag_stopped() || response.lost_focus() {
            ui.data_mut(|data| data.remove::<f32>(memory));
            if value != ImportScale::factor(scale) {
                self.begin_scale_check(ui, &id, value);
            }
        }
        if checking.as_deref() == Some(id.as_str()) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(Text::ImportScaleChecking.plain());
            });
        }
        // The saved files that refused the last change, in full.
        let files = egui::Id::unique(("import-scale-files", &id));
        if let Some(list) = ui.data(|data| data.get_temp::<Arc<Vec<String>>>(files)) {
            if self.asset_import_error.is_some() {
                for file in list.iter() {
                    ui.weak(file);
                }
            } else {
                ui.data_mut(|data| data.remove::<Arc<Vec<String>>>(files));
            }
        }
        if !editable && self.runtime.in_play_mode() {
            ui.weak(Text::ImportScaleStopPlay.plain());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_scale_history_round_trips_through_the_sidecar() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(
            root.join("Assets/tri.obj"),
            "v 0 0 0\nv 10 0 0\nv 0 10 0\nf 1 2 3\n",
        )
        .unwrap();
        let (mut store, errors) = AssetStore::open_project(root).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let id = store.inspect()[0].id.clone();
        let sidecar = root.join("Assets/tri.obj.rotmeta");
        let original = std::fs::read(&sidecar).unwrap();
        let edit = ImportScaleHistory::edit(&id, "Assets/tri.obj", None, Some(ImportScale(0.5)))
            .unwrap()
            .unwrap();
        // The texture and sound history readers do not take this entry.
        assert!(serde_json::from_slice::<
            super::super::component_texture_settings::TextureSettingsHistory,
        >(&edit.before)
        .is_err());
        let before: ImportScaleHistory = serde_json::from_slice(&edit.before).unwrap();
        let after: ImportScaleHistory = serde_json::from_slice(&edit.after).unwrap();
        before.publish(&after, Some(&store)).unwrap();
        let changed = [sidecar.clone()].into();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(
            store.mesh(&id).unwrap().vertices[1].position,
            [5.0, 0.0, 0.0]
        );
        after.publish(&before, Some(&store)).unwrap();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(std::fs::read(&sidecar).unwrap(), original);
        assert_eq!(
            store.mesh(&id).unwrap().vertices[1].position,
            [10.0, 0.0, 0.0]
        );
        // A scale of 1 writes no history.
        assert!(
            ImportScaleHistory::edit(&id, "Assets/tri.obj", None, Some(ImportScale(1.0)))
                .unwrap()
                .is_none()
        );
    }

    use rot_assets::fixtures::{animated_glb, AnimatedFixture};
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession},
        Scene, Session,
    };
    use std::{collections::BTreeMap, fs, path::Path};

    /// Every file under `root` with its bytes: the sidecar, the import
    /// cache and the saved scenes.
    fn files(root: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut folders = vec![root.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    found.insert(path.clone(), fs::read(path).unwrap());
                }
            }
        }
        found
    }

    /// A project with Assets/Sample.glb, an open scene that does not place
    /// it, and (when `placed`) a saved, not-open level.scene.json that does.
    fn project(placed: bool) -> (tempfile::TempDir, ComponentWorkspace, String) {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(
            root.join("Assets/Sample.glb"),
            animated_glb(AnimatedFixture::default()),
        )
        .unwrap();
        let empty =
            || ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        let open = |path: &Path, store: AssetStore| {
            let mut workspace =
                ComponentWorkspace::new(path.to_owned(), ComponentSession::open(path).unwrap());
            workspace.meshes = store.mesh_snapshots();
            workspace.textures = store.texture_snapshots();
            workspace.assets = Some(store);
            workspace
        };
        let (store, warnings) = AssetStore::open_project(root).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let model = store.models().next().unwrap().id.clone();
        if placed {
            let level = root.join("level.scene.json");
            empty().save_new(&level).unwrap();
            let mut workspace = open(&level, store);
            workspace.place_model(&model, None, None).unwrap();
            workspace.session.save(&level).unwrap();
        }
        let path = root.join("open.scene.json");
        empty().save_new(&path).unwrap();
        let (store, warnings) = AssetStore::open_project(root).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        (project, open(&path, store), model)
    }

    fn change(workspace: &mut ComponentWorkspace, id: &str) -> Result<(), String> {
        let saved = saved_placements(workspace.assets.as_ref().unwrap(), id);
        workspace.set_import_scale(id, Some(ImportScale(0.5)), &saved)
    }

    #[test]
    fn a_saved_scene_that_places_the_model_refuses_its_import_scale() {
        let (project, mut workspace, id) = project(true);
        let before = files(project.path());
        assert_eq!(
            change(&mut workspace, &id).unwrap_err(),
            "Remove this model from level.scene.json before changing its Import Scale."
        );
        assert_eq!(files(project.path()), before);
        assert_eq!(workspace.session.revision(), 0);

        // The Inspector runs the same check off the UI thread and shows the
        // same refusal when it finishes.
        let ctx = egui::Context::default();
        let mut checking = true;
        ctx.run_ui(Default::default(), |ui| {
            workspace.begin_scale_check(ui, &id, 0.5);
        })
        .textures_delta
        .clear();
        for _ in 0..500 {
            ctx.run_ui(Default::default(), |ui| {
                checking = workspace.finish_scale_check(ui).is_some();
            })
            .textures_delta
            .clear();
            if !checking {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!checking);
        assert_eq!(
            workspace.asset_import_error.as_deref(),
            Some("Remove this model from level.scene.json before changing its Import Scale.")
        );
        assert_eq!(files(project.path()), before);
    }

    #[test]
    fn a_saved_prefab_that_places_the_model_refuses_its_import_scale() {
        let (project, mut workspace, id) = project(true);
        let root = project.path();
        fs::rename(
            root.join("level.scene.json"),
            root.join("Assets/Stall.prefab"),
        )
        .unwrap();
        let before = files(root);
        assert_eq!(
            change(&mut workspace, &id).unwrap_err(),
            "Remove this model from Assets/Stall.prefab before changing its Import Scale."
        );
        assert_eq!(files(root), before);

        // More than one file: the first is named and the rest counted; the
        // full list is in the check's result.
        fs::copy(
            root.join("Assets/Stall.prefab"),
            root.join("level.scene.json"),
        )
        .unwrap();
        let saved = saved_placements(workspace.assets.as_ref().unwrap(), &id);
        assert_eq!(
            saved,
            Ok(vec![
                "level.scene.json".to_owned(),
                "Assets/Stall.prefab".to_owned()
            ])
        );
        assert_eq!(
            saved_refusal(&saved).unwrap(),
            "Remove this model from level.scene.json and 1 more before changing its Import Scale."
        );
    }

    #[test]
    fn a_model_no_saved_file_places_takes_its_import_scale() {
        let (project, mut workspace, id) = project(false);
        let sidecar = project.path().join("Assets/Sample.glb.rotmeta");
        let original = fs::read(&sidecar).unwrap();
        change(&mut workspace, &id).unwrap();
        let written = String::from_utf8(fs::read(&sidecar).unwrap()).unwrap();
        assert_ne!(written.as_bytes(), original);
        assert!(written.contains("import_scale"), "{written}");
        assert_eq!(workspace.session.revision(), 1);
    }

    #[test]
    fn an_unreadable_saved_scene_refuses_rather_than_guessing() {
        let (project, mut workspace, id) = project(false);
        fs::write(project.path().join("broken.scene.json"), "{ not json").unwrap();
        let before = files(project.path());
        let refusal = change(&mut workspace, &id).unwrap_err();
        assert!(
            refusal.starts_with("Import Scale not changed: couldn't read broken.scene.json ("),
            "{refusal}"
        );
        assert_eq!(files(project.path()), before);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_mcp_command_returns_the_same_refusal_with_every_file() {
        let (project, mut workspace, id) = project(true);
        fs::copy(
            project.path().join("level.scene.json"),
            project.path().join("Assets/Stall.prefab"),
        )
        .unwrap();
        let before = files(project.path());
        let response = workspace.dispatch_asset_project_op(
            "token",
            "asset_import_scale",
            &serde_json::json!({
                "expected_session_token": "token",
                "expected_revision": "0",
                "asset_id": id,
                "import_scale": 0.5,
            }),
        );
        assert_eq!(response["ok"], false, "{response}");
        assert_eq!(response["error"]["code"], "asset_error");
        assert_eq!(
            response["error"]["message"],
            "Remove this model from level.scene.json and 1 more before changing its \
             Import Scale. Files: level.scene.json, Assets/Stall.prefab."
        );
        assert_eq!(files(project.path()), before);
    }
}
