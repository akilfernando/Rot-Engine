//! A model's Humanoid list and Take Clips From in the asset Inspector. The
//! list shows the node each standard bone maps to; Take Clips From names
//! the models whose clips this one gets retargeted copies of. The setting
//! is written to the model's sidecar through project history, so Edit →
//! Undo restores it, and the Assets watcher re-imports the model.
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text};
use eframe::egui;
use rot_assets::{AssetStore, ModelInfo};
use rot_scene::{
    component_scene::ProjectPlayerEdit,
    humanoid::{HumanBone, Humanoid},
    SceneError,
};

/// One side of a Take Clips From Undo step. Its field names differ from the
/// other import histories', so each entry reads back as its own kind.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelRetargetHistory {
    retarget_model: String,
    source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retarget_from: Vec<String>,
}

impl ModelRetargetHistory {
    pub(super) fn edit(
        id: &str,
        source: &str,
        before: &[String],
        after: &[String],
    ) -> Result<Option<ProjectPlayerEdit>, SceneError> {
        if before == after {
            return Ok(None);
        }
        let encode = |retarget_from: &[String]| {
            serde_json::to_vec(&Self {
                retarget_model: id.into(),
                source: source.into(),
                retarget_from: retarget_from.to_vec(),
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
        if self.retarget_model != after.retarget_model || self.source != after.source {
            return Err(SceneError::Invalid(
                "Take Clips From history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid(Text::AssetsLoading.plain().into()))?
            .edit_model_retarget(
                &self.retarget_model,
                &self.source,
                &self.retarget_from,
                &after.retarget_from,
            )
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

/// The models a model can take clips from: every other model whose bones
/// all map and that has clips of its own, as (ID, name).
pub(super) fn clip_sources(store: &AssetStore, id: &str) -> Vec<(String, String)> {
    let mut sources: Vec<(String, String)> = store
        .models()
        .filter(|model| {
            model.id != id
                && model.own_clips().next().is_some()
                && rot_scene::humanoid::map(model).is_ok()
        })
        .map(|model| (model.id.clone(), model_name(model).to_owned()))
        .collect();
    sources.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    sources
}

fn model_name(model: &ModelInfo) -> &str {
    std::path::Path::new(&model.source)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(&model.id)
}

/// Whether the model has a skeleton worth listing: some bone maps, or it
/// already takes clips.
fn shows_humanoid(model: &ModelInfo, humanoid: &Humanoid) -> bool {
    !humanoid.bones.is_empty() || !model.retarget_from.is_empty()
}

/// The read-only Humanoid list: each standard bone and the node it maps
/// to, the required bones nothing maps, and edited entries that were not
/// used.
pub(super) fn humanoid_list(ui: &mut egui::Ui, model: &ModelInfo, humanoid: &Humanoid) {
    let palette = editor_theme::colors(ui);
    egui::Grid::new(("model-humanoid", &model.id))
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            for bone in HumanBone::ALL {
                ui.label(bone.label());
                match humanoid.bones.get(&bone) {
                    Some(path) => {
                        let name = model
                            .nodes
                            .get(path)
                            .map_or(path.as_str(), |node| node.name.as_str());
                        ui.label(name).on_hover_text(path);
                    }
                    None if bone.required() => {
                        ui.colored_label(palette.warning, Text::ModelHumanoidMissing.plain());
                    }
                    None => {
                        ui.weak(Text::ModelHumanoidNone.plain());
                    }
                }
                ui.end_row();
            }
        });
    if !humanoid.missing.is_empty() {
        let names: Vec<&str> = humanoid.missing.iter().map(|bone| bone.label()).collect();
        ui.colored_label(
            palette.warning,
            Text::ModelHumanoidLacks
                .plain()
                .replace("{bones}", &names.join(", ")),
        );
    }
    for problem in &humanoid.problems {
        ui.colored_label(palette.warning, problem);
    }
}

impl ComponentWorkspace {
    /// Set the models `id` takes clips from, as one Undo step. Removing a
    /// model is refused while the open scene plays one of its copies.
    pub(super) fn set_model_retarget(
        &mut self,
        id: &str,
        sources: &[String],
    ) -> Result<(), String> {
        if self.runtime.in_play_mode() {
            return Err(Text::ModelRetargetStopPlay.plain().into());
        }
        let store = self.assets.as_ref().ok_or(Text::AssetsLoading.plain())?;
        let model = store.model(id).ok_or(Text::ModelLodsNoModel.plain())?;
        let source = model.source.clone();
        if !source.starts_with("Assets/") {
            return Err(Text::ModelRetargetNotInAssets.plain().into());
        }
        let before = model.retarget_from.clone();
        let scene =
            serde_json::to_string(self.session.scene()).map_err(|error| error.to_string())?;
        for (name, clip) in &model.clips {
            let removed = clip
                .from
                .as_ref()
                .is_some_and(|from| !sources.contains(from));
            if removed && scene.contains(&format!("\"{}\"", clip.id)) {
                let from = clip.from.as_deref().and_then(|from| store.model(from));
                let shown = from.map_or(name.as_str(), model_name);
                return Err(Text::ModelRetargetInUse.plain().replace("{model}", shown));
            }
        }
        let Some(history) = ModelRetargetHistory::edit(id, &source, &before, sources)
            .map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        self.session
            .edit_project_player(
                self.session.revision(),
                Text::ModelTakeClipsFrom.plain(),
                history,
                || {
                    store
                        .edit_model_retarget(id, &source, &before, sources)
                        .map_err(|error| SceneError::Invalid(error.to_string()))
                },
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(super) fn model_retarget_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let Some(id) = self.asset_browser.selected.clone() else {
            return;
        };
        let Some(store) = self.assets.as_ref() else {
            return;
        };
        let Some(model) = store.model(&id) else {
            return;
        };
        let humanoid = Humanoid::of(model);
        if !shows_humanoid(model, &humanoid) {
            return;
        }
        // Mapping every model is cheap, but not every frame.
        let memory = egui::Id::unique(("model-clip-sources", &id));
        let revision = store.revision();
        let sources = match ui.data(|data| data.get_temp::<(u64, Vec<(String, String)>)>(memory)) {
            Some((cached, sources)) if cached == revision => sources,
            _ => {
                let sources = clip_sources(store, &id);
                ui.data_mut(|data| data.insert_temp(memory, (revision, sources.clone())));
                sources
            }
        };
        let current = model.retarget_from.clone();
        let editable =
            !blocked && !self.runtime.in_play_mode() && model.source.starts_with("Assets/");
        let palette = editor_theme::colors(ui);
        let mut next = None;
        ui.separator();
        ui.push_id(("model-retarget", &id), |ui| {
            egui::CollapsingHeader::new(Text::ModelHumanoid.plain())
                .id_salt("model-humanoid")
                .show(ui, |ui| humanoid_list(ui, model, &humanoid))
                .header_response
                .on_hover_text(Text::ModelHumanoidHint.plain());
            ui.add_enabled_ui(editable, |ui| {
                egui::Grid::new("model-retarget-settings")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let name_of = |source: &String| {
                            sources
                                .iter()
                                .find(|(id, _)| id == source)
                                .map_or(source.clone(), |(_, name)| name.clone())
                        };
                        let shown = if current.is_empty() {
                            Text::ModelTakeClipsNone.plain().to_owned()
                        } else {
                            current.iter().map(name_of).collect::<Vec<_>>().join(", ")
                        };
                        // 0 is None; n is the nth source.
                        let selected = match current.as_slice() {
                            [] => 0,
                            [one] => sources
                                .iter()
                                .position(|(id, _)| id == one)
                                .map_or(usize::MAX, |index| index + 1),
                            _ => usize::MAX,
                        };
                        let options = std::iter::once((0, Text::ModelTakeClipsNone.plain())).chain(
                            sources
                                .iter()
                                .enumerate()
                                .map(|(index, (_, name))| (index + 1, name.as_str())),
                        );
                        let chosen = super::component_sound_audition::import_choice(
                            ui,
                            "model-take-clips-from",
                            Text::ModelTakeClipsFrom,
                            selected,
                            &shown,
                            options,
                        );
                        if chosen != selected {
                            next = Some(match chosen {
                                0 => Vec::new(),
                                index => vec![sources[index - 1].0.clone()],
                            });
                        }
                    });
            })
            .response
            .on_hover_text(Text::ModelTakeClipsFromHint.plain());
            let copies: Vec<&str> = model
                .clips
                .iter()
                .filter(|(_, clip)| clip.from.is_some())
                .map(|(name, _)| name.as_str())
                .collect();
            if !copies.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!(
                        "{}: {}",
                        Text::ModelTakeClipsCopies.plain(),
                        copies.join(", ")
                    ));
                });
            }
            for problem in &model.retarget_problems {
                ui.colored_label(palette.warning, problem);
            }
        });
        if let Some(next) = next {
            self.asset_import_error = self.set_model_retarget(&id, &next).err();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{
        component_scene::{Component, ComponentScene, ComponentSession},
        Scene, Session,
    };
    use std::fs;

    fn sample(name: &str) -> Vec<u8> {
        fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/content/retarget/Assets")
                .join(name),
        )
        .unwrap()
    }

    /// The Retarget sample's two models; the Mannequin takes no clips yet
    /// unless `takes` says so.
    fn project(takes: bool) -> (tempfile::TempDir, ComponentWorkspace) {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        for file in ["Runner.glb", "Runner.glb.rotmeta", "Mannequin.glb"] {
            fs::write(root.join("Assets").join(file), sample(file)).unwrap();
        }
        let sidecar: &[u8] = if takes {
            br#"{"id":"mannequin","retarget_from":["runner"]}"#
        } else {
            br#"{"id":"mannequin"}"#
        };
        fs::write(root.join("Assets/Mannequin.glb.rotmeta"), sidecar).unwrap();
        let (store, warnings) = AssetStore::open_project(root).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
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
        (project, workspace)
    }

    fn reimport(workspace: &mut ComponentWorkspace, root: &std::path::Path) {
        let sidecar = root.join("Assets/Mannequin.glb.rotmeta");
        let store = workspace.assets.as_mut().unwrap();
        assert!(store
            .update_project_files(&[sidecar].into(), || true)
            .is_empty());
    }

    fn copy_names(workspace: &ComponentWorkspace) -> Vec<String> {
        let model = workspace
            .assets
            .as_ref()
            .unwrap()
            .model("mannequin")
            .unwrap();
        model
            .clips
            .iter()
            .filter(|(_, clip)| clip.from.is_some())
            .map(|(name, _)| name.clone())
            .collect()
    }

    #[test]
    fn take_clips_from_is_one_undo_step_that_restores_the_sidecar() {
        let (project, mut workspace) = project(false);
        let sidecar = project.path().join("Assets/Mannequin.glb.rotmeta");
        let original = fs::read(&sidecar).unwrap();
        let store = workspace.assets.as_ref().unwrap();
        assert_eq!(
            clip_sources(store, "mannequin"),
            [("runner".to_owned(), "Runner".to_owned())]
        );
        assert!(
            clip_sources(store, "runner").is_empty(),
            "the Mannequin has no clips"
        );
        workspace
            .set_model_retarget("mannequin", &["runner".into()])
            .unwrap();
        assert_eq!(workspace.session.revision(), 1);
        let written = fs::read_to_string(&sidecar).unwrap();
        assert!(written.contains("\"retarget_from\""), "{written}");
        reimport(&mut workspace, project.path());
        assert_eq!(copy_names(&workspace), ["Run (Runner)", "Wave (Runner)"]);
        // Refusals write nothing.
        for bad in [vec!["nobody".to_owned()], vec!["mannequin".to_owned()]] {
            assert!(workspace.set_model_retarget("mannequin", &bad).is_err());
        }
        assert_eq!(workspace.session.revision(), 1);

        assert!(workspace.history_step(1, true).is_ok());
        let json = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).unwrap();
        assert_eq!(json(&fs::read(&sidecar).unwrap()), json(&original));
        reimport(&mut workspace, project.path());
        assert!(copy_names(&workspace).is_empty());
        let revision = workspace.session.revision();
        assert!(workspace.history_step(revision, false).is_ok());
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), written);
        reimport(&mut workspace, project.path());
        assert_eq!(copy_names(&workspace), ["Run (Runner)", "Wave (Runner)"]);
    }

    #[test]
    fn a_model_with_only_copies_is_placed_playing_a_copy_that_stays_while_used() {
        let (_project, mut workspace) = project(true);
        let run = workspace
            .assets
            .as_ref()
            .unwrap()
            .model("mannequin")
            .unwrap()
            .clips["Run (Runner)"]
            .id
            .clone();
        workspace.place_model("mannequin", None, None).unwrap();
        let clip = workspace
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::Animator { binding, .. } => Some(binding.clip.clone()),
                _ => None,
            })
            .expect("the placed Mannequin has an Animator");
        assert_eq!(clip, run);
        let revision = workspace.session.revision();
        let refused = workspace.set_model_retarget("mannequin", &[]).unwrap_err();
        assert_eq!(
            refused,
            "The open scene plays a copy from Runner. Choose another clip first."
        );
        assert_eq!(workspace.session.revision(), revision);
    }

    #[test]
    fn the_console_says_why_a_model_got_no_copies() {
        let (project, mut workspace) = project(false);
        fs::write(
            project.path().join("Assets/Mannequin.glb.rotmeta"),
            br#"{"id":"mannequin","retarget_from":["nobody"]}"#,
        )
        .unwrap();
        reimport(&mut workspace, project.path());
        assert!(copy_names(&workspace).is_empty());
        workspace.log_frame_messages();
        let entry = workspace
            .console
            .entries()
            .find(|entry| entry.text.contains("nobody"))
            .expect("the Console reports the missing source");
        assert_eq!(
            entry.text,
            "Mannequin takes clips from \"nobody\", which is not an imported model."
        );
        assert_eq!(entry.level, crate::console::Level::Warning);
    }

    #[test]
    fn the_humanoid_list_names_each_bone_and_what_is_missing() {
        let (_project, workspace) = project(true);
        let store = workspace.assets.as_ref().unwrap();
        let drawn = |model: &ModelInfo| {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 1200.0),
                    )),
                    ..Default::default()
                },
                |ui| humanoid_list(ui, model, &Humanoid::of(model)),
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let mannequin = drawn(store.model("mannequin").unwrap());
        for text in [
            "Hips",
            "pelvis",
            "Left Upper Arm",
            "upperarm_l",
            "Upper Chest",
            "spine_03",
        ] {
            assert!(
                mannequin.iter().any(|drawn| drawn == text),
                "{text}: {mannequin:?}"
            );
        }
        assert!(!mannequin
            .iter()
            .any(|drawn| drawn == Text::ModelHumanoidMissing.plain()));
        // Without its forearm the Runner misses a required bone.
        let mut runner = store.model("runner").unwrap().clone();
        let forearm = runner
            .nodes
            .iter()
            .find(|(_, node)| node.name == "LeftForeArm")
            .unwrap()
            .0
            .clone();
        runner.nodes.get_mut(&forearm).unwrap().name = "LeftElbowTwist".into();
        let runner = drawn(&runner);
        assert!(runner
            .iter()
            .any(|drawn| drawn == Text::ModelHumanoidMissing.plain()));
        assert!(
            runner
                .iter()
                .any(|drawn| drawn == "Missing required bones: Left Lower Arm."),
            "{runner:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_mcp_call_sets_take_clips_from_and_asset_inspect_reads_it_back() {
        use serde_json::json;
        let (project, mut workspace) = project(false);
        let call = |workspace: &mut ComponentWorkspace, revision: u64, extra: serde_json::Value| {
            let mut args = json!({
                "expected_session_token": "token",
                "expected_revision": revision.to_string(),
                "asset_id": "mannequin",
            });
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            workspace.dispatch_asset_project_op("token", "asset_import_scale", &args)
        };
        let response = call(&mut workspace, 0, json!({"retarget_from": ["runner"]}));
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["result"]["retarget_from"], json!(["runner"]));
        assert_eq!(workspace.session.revision(), 1);
        reimport(&mut workspace, project.path());
        let page = workspace.ai_command("session", "asset_inspect", &json!({}));
        let model = page["result"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|model| model["id"] == "mannequin")
            .unwrap()
            .clone();
        assert_eq!(model["retarget_from"], json!(["runner"]), "{model}");
        let names: Vec<_> = model["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|clip| (clip["name"].clone(), clip["from"].clone()))
            .collect();
        assert_eq!(
            names,
            [
                (json!("Run (Runner)"), json!("runner")),
                (json!("Wave (Runner)"), json!("runner"))
            ]
        );
        // An unknown model, the model itself and a bad shape change nothing.
        for bad in [
            json!({"retarget_from": ["nobody"]}),
            json!({"retarget_from": ["mannequin"]}),
            json!({"retarget_from": "runner"}),
        ] {
            let response = call(&mut workspace, 1, bad.clone());
            assert_eq!(response["ok"], false, "{bad}: {response}");
        }
        assert_eq!(workspace.session.revision(), 1);
        // An empty list removes the copies, as one more Undo step.
        let response = call(&mut workspace, 1, json!({"retarget_from": []}));
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(workspace.session.revision(), 2);
        reimport(&mut workspace, project.path());
        assert!(copy_names(&workspace).is_empty());
    }
}
