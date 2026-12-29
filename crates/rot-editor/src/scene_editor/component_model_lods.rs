//! A model's generated LODs in the asset Inspector: LOD Count and each
//! level's Triangles %. The ratios are written to the model's sidecar
//! through project history, so Edit → Undo restores them, and the Assets
//! watcher re-imports the model.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{validate_lods, AssetStore, LodRatio, DEFAULT_LOD_RATIOS, MAX_MODEL_LODS};
use rot_scene::{component_scene::ProjectPlayerEdit, SceneError};

const COUNT_LABELS: [&str; MAX_MODEL_LODS + 1] = ["0", "1", "2", "3"];

/// One side of a model LOD Undo step. Its field names differ from the
/// other import histories', so each entry reads back as its own kind.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelLodHistory {
    lod_model: String,
    source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lods: Vec<LodRatio>,
}

impl ModelLodHistory {
    pub(super) fn edit(
        id: &str,
        source: &str,
        before: &[LodRatio],
        after: &[LodRatio],
    ) -> Result<Option<ProjectPlayerEdit>, SceneError> {
        if before == after {
            return Ok(None);
        }
        let encode = |lods: &[LodRatio]| {
            serde_json::to_vec(&Self {
                lod_model: id.into(),
                source: source.into(),
                lods: lods.to_vec(),
            })
            .map(Into::into)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        Ok(Some(ProjectPlayerEdit {
            before: encode(before)?,
            after: encode(after)?,
        }))
    }

    /// Undo or Redo: write `after` to the sidecar if it still holds `self`.
    pub(super) fn publish(
        &self,
        after: &Self,
        store: Option<&AssetStore>,
    ) -> Result<(), SceneError> {
        if self.lod_model != after.lod_model || self.source != after.source {
            return Err(SceneError::Invalid(
                "Model LOD history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid(Text::AssetsLoading.plain().into()))?
            .edit_model_lods(&self.lod_model, &self.source, &self.lods, &after.lods)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

/// `lods` with `count` levels: extra levels are dropped, new ones take the
/// default ratios, halved where a default is not below the level before.
pub(super) fn with_count(lods: &[f32], count: usize) -> Vec<f32> {
    let mut next: Vec<f32> = lods.iter().copied().take(count).collect();
    let start = next.len();
    for &default in DEFAULT_LOD_RATIOS
        .iter()
        .take(count.min(MAX_MODEL_LODS))
        .skip(start)
    {
        let last = next.last().copied().unwrap_or(1.0);
        next.push(if default < last { default } else { last * 0.5 });
    }
    next
}

impl ComponentWorkspace {
    /// Set a model's generated LOD ratios as one Undo step.
    pub(super) fn set_model_lods(&mut self, id: &str, lods: &[f32]) -> Result<(), String> {
        if self.runtime.in_play_mode() {
            return Err(Text::ModelLodsStopPlay.plain().into());
        }
        let store = self.assets.as_ref().ok_or(Text::AssetsLoading.plain())?;
        let model = store.model(id).ok_or(Text::ModelLodsNoModel.plain())?;
        let source = model.source.clone();
        if !source.starts_with("Assets/") {
            return Err(Text::ModelLodsNotInAssets.plain().into());
        }
        let after: Vec<LodRatio> = lods.iter().map(|&ratio| LodRatio(ratio)).collect();
        validate_lods(&after).map_err(|error| error.to_string())?;
        let before = model.lods.clone();
        let Some(history) = ModelLodHistory::edit(id, &source, &before, &after)
            .map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        self.session
            .edit_project_player(
                self.session.revision(),
                Text::ModelLods.plain(),
                history,
                || {
                    store
                        .edit_model_lods(id, &source, &before, &after)
                        .map_err(|error| SceneError::Invalid(error.to_string()))
                },
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(super) fn model_lod_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let Some(id) = self.asset_browser.selected.clone() else {
            return;
        };
        let Some(model) = self.assets.as_ref().and_then(|store| store.model(&id)) else {
            return;
        };
        let lods: Vec<f32> = model.lods.iter().map(|ratio| ratio.0).collect();
        let editable =
            !blocked && !self.runtime.in_play_mode() && model.source.starts_with("Assets/");
        let mut next = None;
        ui.push_id(("model-lods", &id), |ui| {
            ui.add_enabled_ui(editable, |ui| {
                egui::Grid::new("model-lod-settings")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let count = super::component_sound_audition::import_choice(
                            ui,
                            "model-lod-count",
                            Text::ModelLodCount,
                            lods.len(),
                            COUNT_LABELS[lods.len()],
                            COUNT_LABELS.iter().copied().enumerate(),
                        );
                        if count != lods.len() {
                            next = Some(with_count(&lods, count));
                        }
                        for (index, &ratio) in lods.iter().enumerate() {
                            let memory = egui::Id::unique(("model-lod-draft", &id, index));
                            let mut percent = ui
                                .data(|data| data.get_temp::<f64>(memory))
                                .unwrap_or(f64::from(ratio) * 100.0);
                            let label = ui.label(format!(
                                "{} {} {}",
                                Text::MeshLodLevel.plain(),
                                index + 1,
                                Text::ModelLodTriangles.plain()
                            ));
                            let response = ui
                                .add(
                                    egui::DragValue::new(&mut percent)
                                        .range(0.1..=99.9)
                                        .speed(0.1)
                                        .max_decimals(2)
                                        .suffix("%"),
                                )
                                .labelled_by(label.id)
                                .on_hover_text(Text::ModelLodTrianglesHint.plain());
                            ui.end_row();
                            if response.changed() {
                                ui.data_mut(|data| data.insert_temp(memory, percent));
                            }
                            if response.drag_stopped() || response.lost_focus() {
                                ui.data_mut(|data| data.remove::<f64>(memory));
                                let ratio_after = (percent * 0.01) as f32;
                                if ratio_after != ratio {
                                    let mut changed = lods.clone();
                                    changed[index] = ratio_after;
                                    next = Some(changed);
                                }
                            }
                        }
                    });
            })
            .response
            .on_hover_text(Text::ModelLodCountHint.plain());
        });
        if let Some(next) = next {
            self.asset_import_error = self.set_model_lods(&id, &next).err();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{
        component_scene::{Component, ComponentScene, ComponentSession, Geometry},
        Scene, Session,
    };
    use std::fs;

    fn project() -> (tempfile::TempDir, ComponentWorkspace, String) {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(
            root.join("Assets/Ball.glb"),
            rot_assets::fixtures::sphere_glb(16, 24),
        )
        .unwrap();
        let (store, warnings) = AssetStore::open_project(root).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let id = store.models().next().unwrap().id.clone();
        let path = root.join("open.scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut workspace =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        workspace.meshes = store.mesh_snapshots();
        workspace.textures = store.texture_snapshots();
        workspace.assets = Some(store);
        (project, workspace, id)
    }

    fn reimport(workspace: &mut ComponentWorkspace, root: &std::path::Path) {
        let sidecar = root.join("Assets/Ball.glb.rotmeta");
        let store = workspace.assets.as_mut().unwrap();
        assert!(store
            .update_project_files(&[sidecar].into(), || true)
            .is_empty());
        workspace.meshes = store.mesh_snapshots();
    }

    #[test]
    fn model_lods_are_one_undo_step_that_restores_the_sidecar() {
        let (project, mut workspace, id) = project();
        let sidecar = project.path().join("Assets/Ball.glb.rotmeta");
        let original = fs::read(&sidecar).unwrap();
        workspace.set_model_lods(&id, &with_count(&[], 2)).unwrap();
        assert_eq!(workspace.session.revision(), 1);
        let written = fs::read_to_string(&sidecar).unwrap();
        assert!(written.contains("\"lods\""), "{written}");
        reimport(&mut workspace, project.path());
        let model = workspace.assets.as_ref().unwrap().model(&id).unwrap();
        assert_eq!(model.lods, [LodRatio(0.5), LodRatio(0.25)]);
        // Refusals write nothing.
        assert!(workspace.set_model_lods(&id, &[0.25, 0.5]).is_err());
        assert!(workspace.set_model_lods(&id, &[1.0]).is_err());
        assert_eq!(workspace.session.revision(), 1);

        assert!(workspace.history_step(1, true).is_ok());
        assert_eq!(fs::read(&sidecar).unwrap(), original);
        reimport(&mut workspace, project.path());
        assert!(workspace
            .assets
            .as_ref()
            .unwrap()
            .model(&id)
            .unwrap()
            .lods
            .is_empty());
        let revision = workspace.session.revision();
        assert!(workspace.history_step(revision, false).is_ok());
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), written);
    }

    #[test]
    fn count_changes_keep_ratios_descending() {
        assert_eq!(with_count(&[], 3), DEFAULT_LOD_RATIOS);
        assert_eq!(with_count(&[0.5, 0.25, 0.125], 1), [0.5]);
        assert_eq!(with_count(&[0.1], 3), [0.1, 0.05, 0.025]);
        assert_eq!(with_count(&[0.6], 2), [0.6, 0.25]);
    }

    #[test]
    fn placing_a_model_with_lods_and_use_model_lods_fill_the_list() {
        let (project, mut workspace, id) = project();
        workspace.set_model_lods(&id, &[0.5, 0.25]).unwrap();
        reimport(&mut workspace, project.path());
        let model = workspace
            .assets
            .as_ref()
            .unwrap()
            .model(&id)
            .unwrap()
            .clone();
        let ball = model
            .nodes
            .values()
            .find(|node| !node.lod_mesh_ids.is_empty())
            .unwrap()
            .clone();
        workspace.place_model(&id, None, None).unwrap();
        let renderer = workspace
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::MeshRenderer {
                    geometry: Geometry::Imported { asset },
                    lod_levels,
                    ..
                } if Some(asset) == ball.mesh_id.as_ref() => Some(lod_levels.clone()),
                _ => None,
            })
            .unwrap();
        let expected = crate::scene_editor::component_lod::model_lod_levels(&ball.lod_mesh_ids);
        assert_eq!(renderer, expected);
        assert_eq!(
            expected
                .iter()
                .map(|level| level.screen_height)
                .collect::<Vec<_>>(),
            [0.30, 0.15]
        );
        // Mesh pickers name each level after its mesh.
        workspace.asset_browser.refresh(
            workspace.assets.as_ref().unwrap(),
            Vec::new(),
            &[],
            &[],
            &[],
        );
        for (index, lod) in ball.lod_mesh_ids.iter().enumerate() {
            assert_eq!(
                workspace.asset_browser.imported_mesh_label(lod).unwrap(),
                format!("Ball.glb · Ball · LOD {}", index + 1)
            );
        }
        // Use Model LODs finds the same levels for the base mesh.
        let base = Geometry::Imported {
            asset: ball.mesh_id.clone().unwrap(),
        };
        assert_eq!(
            crate::scene_editor::component_lod::model_lods_for(workspace.assets.as_ref(), &base),
            ball.lod_mesh_ids
        );
    }

    /// Draw Level of Detail for `base` and click the drawn `label`.
    fn click_in_lod_fields(
        workspace: &ComponentWorkspace,
        base: &Geometry,
        levels: &mut Vec<rot_scene::component_scene::MeshLodLevel>,
        label: &str,
    ) {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        let mut frame = |levels: &mut Vec<_>, events: Vec<egui::Event>| {
            time += 0.02;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500.0, 900.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::scene_editor::component_lod::fields(
                        ui,
                        base,
                        levels,
                        &mut false,
                        &workspace.meshes,
                        workspace.assets.as_ref(),
                        &workspace.asset_browser,
                        false,
                    );
                },
            );
            output.textures_delta.clear();
            let mut found = None;
            for clipped in &output.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    if text.galley.job.text == label {
                        found = Some(text.galley.rect.translate(text.pos.to_vec2()).center());
                    }
                }
            }
            found
        };
        frame(levels, Vec::new());
        let at = frame(levels, Vec::new()).unwrap_or_else(|| panic!("{label} is not drawn"));
        frame(levels, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(
                levels,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    }

    #[test]
    fn use_model_lods_replaces_the_list_with_the_generated_levels() {
        let (project, mut workspace, id) = project();
        workspace.set_model_lods(&id, &[0.5, 0.25]).unwrap();
        reimport(&mut workspace, project.path());
        let ball = workspace
            .assets
            .as_ref()
            .unwrap()
            .model(&id)
            .unwrap()
            .nodes
            .values()
            .find(|node| !node.lod_mesh_ids.is_empty())
            .unwrap()
            .clone();
        let base = Geometry::Imported {
            asset: ball.mesh_id.clone().unwrap(),
        };
        // A renderer placed before the model had LODs, with one hand-made level.
        let mut levels = vec![rot_scene::component_scene::MeshLodLevel {
            screen_height: 0.5,
            geometry: Geometry::Cube,
        }];
        click_in_lod_fields(
            &workspace,
            &base,
            &mut levels,
            Text::MeshLodUseModel.plain(),
        );
        assert_eq!(
            levels,
            crate::scene_editor::component_lod::model_lod_levels(&ball.lod_mesh_ids)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_mcp_call_sets_lods_and_asset_inspect_reads_them_back() {
        use serde_json::json;
        let (project, mut workspace, id) = project();
        let call = |workspace: &mut ComponentWorkspace, revision: u64, extra: serde_json::Value| {
            let mut args = json!({
                "expected_session_token": "token",
                "expected_revision": revision.to_string(),
                "asset_id": id,
            });
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            workspace.dispatch_asset_project_op("token", "asset_import_scale", &args)
        };
        let response = call(&mut workspace, 0, json!({"lods": [0.5, 0.25]}));
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["result"]["lods"], json!([0.5, 0.25]));
        assert_eq!(workspace.session.revision(), 1);
        reimport(&mut workspace, project.path());
        let page = workspace.ai_command("session", "asset_inspect", &json!({}));
        let model = page["result"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|model| model["id"] == id.as_str())
            .unwrap()
            .clone();
        assert_eq!(model["lods"], json!([0.5, 0.25]), "{model}");
        let stored = workspace.assets.as_ref().unwrap().model(&id).unwrap();
        let ball = stored
            .nodes
            .values()
            .find(|node| !node.lod_mesh_ids.is_empty())
            .unwrap();
        assert_eq!(
            model["mesh_lods"],
            json!([{"mesh_id": ball.mesh_id, "lod_mesh_ids": ball.lod_mesh_ids}])
        );
        // Neither field, and a bad ratio, are refused without a change.
        for bad in [json!({}), json!({"lods": [0.5, 0.75]})] {
            let response = call(&mut workspace, 1, bad.clone());
            assert_eq!(response["ok"], false, "{bad}: {response}");
        }
        // An empty list removes them, as one more Undo step.
        let response = call(&mut workspace, 1, json!({"lods": []}));
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(workspace.session.revision(), 2);
        reimport(&mut workspace, project.path());
        let page = workspace.ai_command("session", "asset_inspect", &json!({}));
        assert!(page["result"]["models"][0].get("lods").is_none());
    }
}
