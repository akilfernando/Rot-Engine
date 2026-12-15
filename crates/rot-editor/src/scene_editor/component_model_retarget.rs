//! A model's Humanoid list and Take Clips From in the asset Inspector. The
//! list shows the node each standard bone maps to, with a picker to change
//! it; Take Clips From names the models whose clips this one gets
//! retargeted copies of. Both are written to the model's sidecar through
//! project history, so Edit → Undo restores them, and the Assets watcher
//! re-imports the model.
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text};
use eframe::egui;
use rot_assets::{AssetStore, ModelInfo};
use rot_scene::{
    component_scene::ProjectPlayerEdit,
    humanoid::{HumanBone, Humanoid, HumanoidMap},
    SceneError,
};

/// One side of a Humanoid map Undo step: the model's edited bones.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelHumanoidHistory {
    humanoid_model: String,
    source: String,
    #[serde(default, skip_serializing_if = "HumanoidMap::is_empty")]
    humanoid: HumanoidMap,
}

impl ModelHumanoidHistory {
    pub(super) fn edit(
        id: &str,
        source: &str,
        before: &HumanoidMap,
        after: &HumanoidMap,
    ) -> Result<Option<ProjectPlayerEdit>, SceneError> {
        if before == after {
            return Ok(None);
        }
        let encode = |humanoid: &HumanoidMap| {
            serde_json::to_vec(&Self {
                humanoid_model: id.into(),
                source: source.into(),
                humanoid: humanoid.clone(),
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
        if self.humanoid_model != after.humanoid_model || self.source != after.source {
            return Err(SceneError::Invalid(
                "Humanoid history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid(Text::AssetsLoading.plain().into()))?
            .edit_model_humanoid(
                &self.humanoid_model,
                &self.source,
                &self.humanoid,
                &after.humanoid,
            )
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

/// A change asked for in the Humanoid list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum HumanoidPick {
    /// Map the bone to the node at this path, or to none when empty.
    Set(HumanBone, String),
    /// Clear every edited bone: the automatic map again.
    Reset,
}

impl HumanoidPick {
    /// The model's edited bones after the pick.
    pub(super) fn apply(&self, model: &ModelInfo) -> HumanoidMap {
        match self {
            Self::Reset => HumanoidMap::new(),
            Self::Set(bone, path) => {
                let mut edits = model.humanoid.clone();
                edits.insert(*bone, path.clone());
                // An entry that agrees with the automatic map is not kept.
                let automatic = rot_scene::humanoid::auto_map(model);
                if automatic.get(bone).map_or("", String::as_str) == path {
                    edits.remove(bone);
                }
                edits
            }
        }
    }
}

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

/// One bone's row: its label and a picker of the model's nodes.
fn bone_row(
    ui: &mut egui::Ui,
    model: &ModelInfo,
    humanoid: &Humanoid,
    candidates: &[&str],
    bone: HumanBone,
    pick: &mut Option<HumanoidPick>,
) {
    let palette = editor_theme::colors(ui);
    let name_of = |path: &str| {
        model
            .nodes
            .get(path)
            .map_or(path.to_owned(), |node| node.name.clone())
    };
    let label = ui.label(bone.label());
    let current = humanoid.bones.get(&bone);
    let shown = match current {
        Some(path) => egui::RichText::new(name_of(path)),
        None if bone.required() => {
            egui::RichText::new(Text::ModelHumanoidMissing.plain()).color(palette.warning)
        }
        None => egui::RichText::new(Text::ModelHumanoidNone.plain()).weak(),
    };
    let response = egui::ComboBox::from_id_salt(("model-humanoid-bone", bone))
        .width(ui.available_width().max(160.0))
        .wrap_mode(egui::TextWrapMode::Truncate)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(current.is_none(), Text::ModelHumanoidNoNode.plain())
                .on_hover_text(Text::ModelHumanoidNoNodeTip.plain())
                .clicked()
                && current.is_some()
            {
                *pick = Some(HumanoidPick::Set(bone, String::new()));
            }
            for path in candidates {
                let chosen = current.is_some_and(|current| current == path);
                if ui
                    .selectable_label(chosen, name_of(path))
                    .on_hover_text(*path)
                    .clicked()
                    && !chosen
                {
                    *pick = Some(HumanoidPick::Set(bone, (*path).to_owned()));
                }
            }
        })
        .response
        .labelled_by(label.id);
    let edited = model.humanoid.contains_key(&bone);
    response.on_hover_text(match current {
        Some(path) if edited => Text::ModelHumanoidEditedTip.plain().replace("{path}", path),
        Some(path) => path.clone(),
        None => Text::ModelHumanoidPickTip.plain().to_owned(),
    });
    ui.end_row();
}

/// The Humanoid list: each standard bone and the node it maps to, with a
/// picker when `editable`, the required bones nothing maps, and edited
/// entries that were not used. Returns the change the creator picked.
pub(super) fn humanoid_list(
    ui: &mut egui::Ui,
    model: &ModelInfo,
    humanoid: &Humanoid,
    editable: bool,
) -> Option<HumanoidPick> {
    let palette = editor_theme::colors(ui);
    let candidates = rot_scene::humanoid::candidates(model);
    let mut pick = None;
    ui.add_enabled_ui(editable, |ui| {
        egui::Grid::new(("model-humanoid", &model.id))
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                for bone in HumanBone::ALL
                    .into_iter()
                    .filter(|bone| bone.finger().is_none())
                {
                    bone_row(ui, model, humanoid, &candidates, bone, &mut pick);
                }
            });
        for (side, title) in [
            (
                rot_scene::humanoid::Side::Left,
                Text::ModelHumanoidLeftFingers,
            ),
            (
                rot_scene::humanoid::Side::Right,
                Text::ModelHumanoidRightFingers,
            ),
        ] {
            egui::CollapsingHeader::new(title.plain())
                .id_salt(("model-humanoid-fingers", side))
                .show(ui, |ui| {
                    egui::Grid::new(("model-humanoid-fingers-grid", &model.id, side))
                        .num_columns(2)
                        .striped(true)
                        .show(ui, |ui| {
                            for bone in HumanBone::ALL
                                .into_iter()
                                .filter(|bone| bone.finger().is_some() && bone.side() == Some(side))
                            {
                                bone_row(ui, model, humanoid, &candidates, bone, &mut pick);
                            }
                        });
                })
                .header_response
                .on_hover_text(Text::ModelHumanoidFingersTip.plain());
        }
        let reset = ui
            .add_enabled(
                !model.humanoid.is_empty(),
                egui::Button::new(Text::ModelHumanoidReset.plain()),
            )
            .on_hover_text(Text::ModelHumanoidResetTip.plain());
        if reset.clicked() {
            pick = Some(HumanoidPick::Reset);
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
    pick
}

impl ComponentWorkspace {
    /// Replace the edited humanoid bones of model `id`, as one Undo step.
    /// An empty map returns it to its automatic map.
    pub(super) fn set_model_humanoid(
        &mut self,
        id: &str,
        edits: &HumanoidMap,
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
        rot_scene::humanoid::validate_edits(model, edits).map_err(|error| error.to_string())?;
        let before = model.humanoid.clone();
        let Some(history) = ModelHumanoidHistory::edit(id, &source, &before, edits)
            .map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        self.session
            .edit_project_player(
                self.session.revision(),
                Text::ModelHumanoid.plain(),
                history,
                || {
                    store
                        .edit_model_humanoid(id, &source, &before, edits)
                        .map_err(|error| SceneError::Invalid(error.to_string()))
                },
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// The MCP `humanoid` argument of `asset_import_scale`: an object of
    /// bone to node path or unique node name ("" for no node, null for
    /// automatic) merged over the edited bones, `{}` to only read, or null
    /// to reset every bone. Returns the map after the change.
    pub(super) fn set_model_humanoid_from_agent(
        &mut self,
        id: &str,
        value: &serde_json::Value,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        let invalid = |message: String| ("invalid_arguments", message);
        let store = self
            .assets
            .as_ref()
            .ok_or(("assets_unavailable", Text::AssetsLoading.plain().to_owned()))?;
        let model = store
            .model(id)
            .ok_or(("unknown_asset", Text::ModelLodsNoModel.plain().to_owned()))?;
        let mut edits = model.humanoid.clone();
        let automatic = rot_scene::humanoid::auto_map(model);
        match value {
            serde_json::Value::Null => edits.clear(),
            serde_json::Value::Object(bones) => {
                for (name, node) in bones {
                    let bone: HumanBone = serde_json::from_value(serde_json::json!(name))
                        .map_err(|_| invalid(format!("{name:?} is not a humanoid bone.")))?;
                    let Some(node) = node.as_str() else {
                        edits.remove(&bone);
                        continue;
                    };
                    let path = if node.is_empty() || model.nodes.contains_key(node) {
                        node.to_owned()
                    } else {
                        let mut named = model
                            .nodes
                            .iter()
                            .filter(|(_, found)| found.name == node)
                            .map(|(path, _)| path);
                        match (named.next(), named.next()) {
                            (Some(path), None) => path.clone(),
                            (Some(_), Some(_)) => {
                                return Err(invalid(format!(
                                    "Several nodes are named {node:?}; give the node's path."
                                )))
                            }
                            _ => {
                                return Err(invalid(format!(
                                    "{node:?} is not a node of this model."
                                )))
                            }
                        }
                    };
                    // An entry that agrees with the automatic map is not kept.
                    if automatic.get(&bone).map_or("", String::as_str) == path {
                        edits.remove(&bone);
                    } else {
                        edits.insert(bone, path);
                    }
                }
            }
            _ => return Err(invalid("humanoid must be an object or null.".into())),
        }
        let preview = rot_assets::ModelInfo {
            humanoid: edits.clone(),
            ..model.clone()
        };
        self.set_model_humanoid(id, &edits)
            .map_err(|message| ("asset_error", message))?;
        let report = Humanoid::of(&preview);
        Ok(serde_json::json!({
            "humanoid": report.bones,
            "humanoid_edited": edits.keys().collect::<Vec<_>>(),
            "humanoid_missing": report.missing.iter().map(|bone| bone.label()).collect::<Vec<_>>(),
            "reimport": "The Assets watcher re-imports the model and bakes its copies.",
        }))
    }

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
        let mut pick = None;
        ui.separator();
        ui.push_id(("model-retarget", &id), |ui| {
            egui::CollapsingHeader::new(Text::ModelHumanoid.plain())
                .id_salt("model-humanoid")
                .show(ui, |ui| {
                    pick = humanoid_list(ui, model, &humanoid, editable)
                })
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
        let edits = pick.map(|pick| pick.apply(model));
        if let Some(next) = next {
            self.asset_import_error = self.set_model_retarget(&id, &next).err();
        }
        if let Some(edits) = edits {
            self.asset_import_error = self.set_model_humanoid(&id, &edits).err();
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
                |ui| {
                    humanoid_list(ui, model, &Humanoid::of(model), true);
                },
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

    fn mannequin(workspace: &ComponentWorkspace) -> &ModelInfo {
        workspace
            .assets
            .as_ref()
            .unwrap()
            .model("mannequin")
            .unwrap()
    }

    /// The baked "Run (Runner)" copy's bytes and animated nodes.
    fn run_copy(workspace: &ComponentWorkspace) -> (Vec<u8>, Vec<String>) {
        let clip = &mannequin(workspace).clips["Run (Runner)"];
        let bytes = workspace.assets.as_ref().unwrap().clip(&clip.id).unwrap();
        let nodes = clip
            .targets
            .iter()
            .map(|target| target.node.clone())
            .collect();
        (bytes.as_ref().clone(), nodes)
    }

    fn node_path(model: &ModelInfo, name: &str) -> String {
        model
            .nodes
            .iter()
            .find(|(_, node)| node.name == name)
            .unwrap()
            .0
            .clone()
    }

    #[test]
    fn a_humanoid_remap_rebakes_the_copies_and_one_undo_restores_file_and_pose() {
        let (project, mut workspace) = project(true);
        let sidecar = project.path().join("Assets/Mannequin.glb.rotmeta");
        let original = fs::read(&sidecar).unwrap();
        let (before, _) = run_copy(&workspace);
        let spine_04 = node_path(mannequin(&workspace), "spine_04");
        let spine_03 = node_path(mannequin(&workspace), "spine_03");
        let upper_chest = |workspace: &ComponentWorkspace| {
            Humanoid::of(mannequin(workspace)).bones[&HumanBone::UpperChest].clone()
        };
        assert_eq!(upper_chest(&workspace), spine_03);

        // Map Upper Chest to the extra spine bone the automatic map skips.
        let pick = HumanoidPick::Set(HumanBone::UpperChest, spine_04.clone());
        let edits = pick.apply(mannequin(&workspace));
        workspace.set_model_humanoid("mannequin", &edits).unwrap();
        assert_eq!(workspace.session.revision(), 1);
        let written = fs::read_to_string(&sidecar).unwrap();
        assert!(written.contains("\"upper_chest\""), "{written}");
        reimport(&mut workspace, project.path());
        let (remapped, _) = run_copy(&workspace);
        assert_ne!(remapped, before, "the copy is baked again");
        assert_eq!(upper_chest(&workspace), spine_04);

        // One Undo restores the sidecar and the copy.
        assert!(workspace.history_step(1, true).is_ok());
        let json = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).unwrap();
        assert_eq!(json(&fs::read(&sidecar).unwrap()), json(&original));
        reimport(&mut workspace, project.path());
        assert_eq!(run_copy(&workspace).0, before);
        assert_eq!(upper_chest(&workspace), spine_03);
        let revision = workspace.session.revision();
        assert!(workspace.history_step(revision, false).is_ok());
        reimport(&mut workspace, project.path());
        assert_eq!(run_copy(&workspace).0, remapped);

        // No node for a required bone: the model is reported by name and
        // takes no copies.
        let mut edits = mannequin(&workspace).humanoid.clone();
        edits.insert(HumanBone::LeftHand, String::new());
        workspace.set_model_humanoid("mannequin", &edits).unwrap();
        reimport(&mut workspace, project.path());
        let model = mannequin(&workspace);
        assert_eq!(Humanoid::of(model).missing, [HumanBone::LeftHand]);
        assert!(copy_names(&workspace).is_empty());
        assert!(
            model
                .retarget_problems
                .iter()
                .any(|problem| problem.contains("Left Hand")),
            "{:?}",
            model.retarget_problems
        );

        // Reset to Automatic clears every pick and bakes the first copy again.
        let edits = HumanoidPick::Reset.apply(mannequin(&workspace));
        workspace.set_model_humanoid("mannequin", &edits).unwrap();
        assert!(!fs::read_to_string(&sidecar).unwrap().contains("humanoid"));
        reimport(&mut workspace, project.path());
        let model = mannequin(&workspace);
        assert!(model.humanoid.is_empty());
        assert_eq!(
            Humanoid::of(model).bones,
            rot_scene::humanoid::auto_map(model)
        );
        assert_eq!(run_copy(&workspace).0, before);
    }

    #[test]
    fn picking_the_automatic_node_keeps_no_edited_entry() {
        let (_project, workspace) = project(true);
        let model = mannequin(&workspace);
        let spine_03 = node_path(model, "spine_03");
        assert!(HumanoidPick::Set(HumanBone::UpperChest, spine_03)
            .apply(model)
            .is_empty());
        let none = HumanoidPick::Set(HumanBone::Neck, String::new()).apply(model);
        assert_eq!(none.get(&HumanBone::Neck).map(String::as_str), Some(""));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_mcp_call_reads_sets_and_resets_the_humanoid_map() {
        use serde_json::json;
        let (project, mut workspace) = project(true);
        let call =
            |workspace: &mut ComponentWorkspace, revision: u64, humanoid: serde_json::Value| {
                let args = json!({
                    "expected_session_token": "token",
                    "expected_revision": revision.to_string(),
                    "asset_id": "mannequin",
                    "humanoid": humanoid,
                });
                workspace.dispatch_asset_project_op("token", "asset_import_scale", &args)
            };
        let read = call(&mut workspace, 0, json!({}));
        assert_eq!(read["ok"], true, "{read}");
        assert_eq!(read["result"]["humanoid_edited"], json!([]));
        assert_eq!(
            read["result"]["humanoid"]["upper_chest"],
            json!(node_path(mannequin(&workspace), "spine_03"))
        );
        assert_eq!(workspace.session.revision(), 0, "a read changes nothing");
        // A unique node name is enough.
        let set = call(
            &mut workspace,
            0,
            json!({"upper_chest": "spine_04", "neck": ""}),
        );
        assert_eq!(set["ok"], true, "{set}");
        assert_eq!(
            set["result"]["humanoid_edited"],
            json!(["upper_chest", "neck"])
        );
        assert!(set["result"]["humanoid"].get("neck").is_none());
        assert_eq!(workspace.session.revision(), 1);
        reimport(&mut workspace, project.path());
        assert_eq!(mannequin(&workspace).humanoid.len(), 2);
        for bad in [
            json!({"tail": "spine_04"}),
            json!({"neck": "nowhere"}),
            json!(["neck"]),
        ] {
            let response = call(&mut workspace, 1, bad.clone());
            assert_eq!(response["ok"], false, "{bad}: {response}");
        }
        assert_eq!(workspace.session.revision(), 1);
        let reset = call(&mut workspace, 1, json!(null));
        assert_eq!(reset["ok"], true, "{reset}");
        assert_eq!(reset["result"]["humanoid_edited"], json!([]));
        assert_eq!(workspace.session.revision(), 2);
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
