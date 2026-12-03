//! Project scene order, published through the shared undo history.
use super::super::project_startup::{BuildScenesProfile, Observation, ProjectDirectory};
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{component_scene::ProjectPlayerEdit, SceneError};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BuildScenesHistory {
    pub(super) build_scenes: BuildScenesProfile,
}

pub(super) struct BuildScenesSettings {
    observed: Observation,
    scenes: Vec<(String, String)>,
    candidates: Option<Result<Vec<String>, String>>,
}

pub(super) fn publish(
    session: &mut rot_scene::component_scene::ComponentSession,
    observed: &Observation,
    scenes: Vec<(String, String)>,
) -> Result<(), SceneError> {
    let before = observed
        .build_scenes_profile()
        .map_err(SceneError::Invalid)?;
    let after = observed
        .build_scenes_profile_with(scenes)
        .map_err(SceneError::Invalid)?;
    let encode = |profile: &BuildScenesProfile| {
        serde_json::to_vec(&BuildScenesHistory {
            build_scenes: profile.clone(),
        })
        .map(Into::into)
        .map_err(|e| SceneError::Invalid(e.to_string()))
    };
    let edit = ProjectPlayerEdit {
        before: encode(&before)?,
        after: encode(&after)?,
    };
    session.edit_project_player(
        session.revision(),
        Text::BuildScenesEdit.plain(),
        edit,
        || {
            observed
                .replace_build_scenes_profile(&before, &after)
                .map_err(SceneError::Invalid)
        },
    )?;
    Ok(())
}

impl ComponentWorkspace {
    pub(super) fn show_build_scenes(&mut self, ui: &mut egui::Ui, editable: bool) {
        let state = self.build_scenes_settings.get_or_insert_with(|| {
            let observed = self
                .startup_project
                .as_ref()
                .map_err(Clone::clone)
                .and_then(ProjectDirectory::observe)?;
            let scenes = observed.play_scene_list()?;
            Ok(BuildScenesSettings {
                observed,
                scenes,
                candidates: None,
            })
        });
        let state = match state {
            Ok(state) => state,
            Err(error) => {
                ui_kit::status_warning(ui, error);
                return;
            }
        };
        ui.heading(Text::BuildScenes.plain());
        let mut changed = None;
        let mut added = None;
        ui.add_enabled_ui(editable, |ui| {
            if state.scenes.is_empty() {
                ui.weak(Text::BuildScenesEmpty.plain());
            }
            for (index, (file, _)) in state.scenes.iter().enumerate() {
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}.", index + 1));
                        let width = (ui.available_width() - 160.0).max(64.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, 24.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(width);
                                ui.add(egui::Label::new(file).truncate())
                                    .on_hover_text(file);
                            },
                        );
                        ui.add_sized(
                            [48.0, 24.0],
                            egui::Label::new(
                                egui::RichText::new(if index == 0 {
                                    Text::BuildScenesStartup.plain()
                                } else {
                                    ""
                                })
                                .weak(),
                            ),
                        );
                        if ui
                            .add_enabled_ui(index > 0, |ui| {
                                scene_button(ui, "↑", Text::BuildScenesMoveUp, file)
                            })
                            .inner
                            .clicked()
                        {
                            let mut scenes = state.scenes.clone();
                            scenes.swap(index, index - 1);
                            changed = Some(scenes);
                        }
                        if ui
                            .add_enabled_ui(index + 1 < state.scenes.len(), |ui| {
                                scene_button(ui, "↓", Text::BuildScenesMoveDown, file)
                            })
                            .inner
                            .clicked()
                        {
                            let mut scenes = state.scenes.clone();
                            scenes.swap(index, index + 1);
                            changed = Some(scenes);
                        }
                        if scene_button(ui, "×", Text::BuildScenesRemove, file).clicked() {
                            let mut scenes = state.scenes.clone();
                            scenes.remove(index);
                            changed = Some(scenes);
                        }
                    })
                });
            }
            egui::ComboBox::from_id_salt("add-build-scene")
                .selected_text(Text::BuildScenesAdd.plain())
                .show_ui(ui, |ui| {
                    let candidates = state.candidates.get_or_insert_with(|| {
                        let project = self.startup_project.as_ref().map_err(Clone::clone)?;
                        let cancelled = std::sync::atomic::AtomicBool::new(false);
                        Ok(project
                            .scene_rows("", &cancelled)?
                            .into_iter()
                            .map(|row| row.filename)
                            .collect())
                    });
                    match candidates {
                        Ok(rows) => {
                            for file in rows {
                                if !state.scenes.iter().any(|(existing, _)| existing == file)
                                    && ui.selectable_label(false, &*file).clicked()
                                {
                                    added = Some(file.clone());
                                }
                            }
                        }
                        Err(error) => {
                            ui.colored_label(editor_theme::colors(ui).error, error);
                        }
                    }
                });
        });
        if let Some(file) = added {
            match self
                .startup_project
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|project| project.scene_for_build(&file))
            {
                Ok(scene) => {
                    let mut scenes = state.scenes.clone();
                    scenes.push(scene);
                    changed = Some(scenes);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(scenes) = changed {
            let result = publish(&mut self.session, &state.observed, scenes);
            match result {
                Ok(()) => {
                    self.build_scenes_settings = None;
                    self.player_settings = None;
                    self.startup_settings = None;
                    self.error = None;
                    self.observe_runtime();
                }
                Err(error) => {
                    self.error = Some(match error {
                        SceneError::Invalid(message)
                            if message == super::super::project_startup::CHANGED =>
                        {
                            Text::BuildScenesReopen.plain().into()
                        }
                        other => other.to_string(),
                    });
                }
            }
        }
    }
}

fn scene_button(ui: &mut egui::Ui, icon: &str, action: Text, file: &str) -> egui::Response {
    ui_kit::icon_button(
        ui,
        icon,
        &action.plain().replace("{scene}", file),
        None,
        false,
    )
}
