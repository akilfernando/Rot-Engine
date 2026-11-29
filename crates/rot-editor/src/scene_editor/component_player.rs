//! Native project Player settings, published one field at a time.
use super::super::project_startup::{Observation, ProjectDirectory};
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_app::creation::{
    PlayerWindow, PlayerWindowMode, DEFAULT_WINDOW_SIZE, MAX_WINDOW_SIZE, MIN_WINDOW_SIZE,
};
use std::ops::RangeInclusive;

use rot_scene::{component_scene::ProjectPlayerEdit, SceneError};

#[derive(Default)]
pub(super) enum HistoryChange {
    #[default]
    Other,
    Input,
    Audio,
    Physics(Box<rot_scene::physics_settings::PhysicsSettings>),
}

pub(super) fn publish_history(
    project: Result<&ProjectDirectory, &String>,
    edit: &ProjectPlayerEdit,
) -> Result<HistoryChange, SceneError> {
    let observe = project
        .map_err(Clone::clone)
        .and_then(ProjectDirectory::observe);
    let observed = observe.map_err(SceneError::Invalid)?;
    let decode = |bytes: &[u8]| {
        serde_json::from_slice(bytes).map_err(|error| SceneError::Invalid(error.to_string()))
    };
    if let Ok(before) =
        serde_json::from_slice::<super::component_build_scenes::BuildScenesHistory>(&edit.before)
    {
        let after: super::component_build_scenes::BuildScenesHistory =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_build_scenes_profile(&before.build_scenes, &after.build_scenes)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Other);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_input_settings::InputProfile>(&edit.before)
    {
        let after: super::component_input_settings::InputProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_input_settings(before.input, after.input)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Input);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_audio_settings::AudioProfile>(&edit.before)
    {
        let after: super::component_audio_settings::AudioProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_audio_settings(&before.audio, after.audio)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Audio);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_physics_settings::PhysicsProfile>(&edit.before)
    {
        let after: super::component_physics_settings::PhysicsProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_physics_settings(&before.physics, after.physics.clone())
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Physics(Box::new(after.physics)));
    }
    let before = decode(&edit.before)?;
    let after = decode(&edit.after)?;
    observed
        .replace_player_window(&before, after)
        .map(|()| HistoryChange::Other)
        .map_err(SceneError::Invalid)
}

pub(super) struct PlayerSettings {
    observed: Observation,
    error: Option<String>,
}

fn dimension(
    ui: &mut egui::Ui,
    value: &mut u32,
    label: Text,
    default: u32,
    range: RangeInclusive<u32>,
) {
    let mut text = if *value == default {
        String::new()
    } else {
        value.to_string()
    };
    let before = text.clone();
    let response = ui_kit::property_row_with_label(ui, label.plain(), |ui, label| {
        let width = ui.available_width();
        component_field::text(ui, &mut text, |edit| {
            edit.char_limit(8)
                .desired_width(width)
                .hint_text(default.to_string())
        })
        .labelled_by(label)
    });
    let mut invalid = None;
    if text != before {
        let number = if text.trim().is_empty() {
            Some(default)
        } else {
            text.trim()
                .parse::<u32>()
                .ok()
                .filter(|v| range.contains(v))
        };
        invalid = Some(number.is_none());
        if let Some(number) = number {
            *value = number;
        }
    }
    component_field::number_feedback(ui, &response, invalid);
}

impl ComponentWorkspace {
    pub(super) fn show_player_settings(&mut self, ui: &mut egui::Ui) {
        if self.player_settings.is_none() {
            self.player_settings = Some(
                self.startup_project
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(ProjectDirectory::observe)
                    .map(|observed| PlayerSettings {
                        observed,
                        error: None,
                    }),
            );
        }
        let Some(Ok(settings)) = &mut self.player_settings else {
            if let Some(Err(error)) = &self.player_settings {
                ui_kit::status_warning(ui, error);
            }
            return;
        };
        if !settings.observed.player_settings_editable() {
            component_field::warn(ui, Text::PlayerRepairSettings);
            return;
        }
        let prior = settings.observed.player_window();
        let mut player = prior
            .as_ref()
            .map_or_else(|_| PlayerWindow::default(), |value| (*value).clone());
        let initial = player.clone();
        let mut title = player.title.clone().unwrap_or_default();
        ui_kit::property_row_with_label(ui, Text::PlayerWindowTitle.plain(), |ui, label| {
            let width = ui.available_width();
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::PlayerWindowTitle, ui.next_auto_id());
            component_field::text(ui, &mut title, |edit| {
                edit.hint_text(Text::PlayerDefault.plain())
                    .char_limit(129)
                    .desired_width(width)
            })
            .labelled_by(label);
        });
        player.title = (!title.is_empty()).then_some(title);
        let mut size = player.effective_size();
        dimension(
            ui,
            &mut size.width,
            Text::PlayerInitialWidth,
            DEFAULT_WINDOW_SIZE.width,
            MIN_WINDOW_SIZE.width..=MAX_WINDOW_SIZE.width,
        );
        dimension(
            ui,
            &mut size.height,
            Text::PlayerInitialHeight,
            DEFAULT_WINDOW_SIZE.height,
            MIN_WINDOW_SIZE.height..=MAX_WINDOW_SIZE.height,
        );
        if size != initial.effective_size() {
            player.initial_size = (size != DEFAULT_WINDOW_SIZE).then_some(size);
        }
        ui_kit::property_row_with_label(ui, Text::PlayerWindowMode.plain(), |ui, label| {
            egui::ComboBox::from_id_salt("player-window-mode")
                .selected_text(player.effective_mode().label())
                .show_ui(ui, |ui| {
                    for mode in [
                        PlayerWindowMode::Windowed,
                        PlayerWindowMode::BorderlessFullscreen,
                    ] {
                        if ui
                            .selectable_label(player.effective_mode() == mode, mode.label())
                            .clicked()
                        {
                            if player.effective_mode() != mode {
                                player.mode = (mode != PlayerWindowMode::default()).then_some(mode);
                            }
                            ui.close();
                        }
                    }
                })
                .response
                .labelled_by(label);
        });
        if let Some(error) = settings.error.as_ref().or_else(|| prior.as_ref().err()) {
            ui_kit::status_warning(ui, error);
        }
        if player == initial {
            return;
        }
        let label = if player.title != initial.title {
            Text::PlayerWindowTitle
        } else if player.effective_size().width != initial.effective_size().width {
            Text::PlayerInitialWidth
        } else if player.effective_size().height != initial.effective_size().height {
            Text::PlayerInitialHeight
        } else {
            Text::PlayerWindowMode
        };
        let publish = || -> Result<(), SceneError> {
            let before = settings
                .observed
                .raw_player_window()
                .map_err(SceneError::Invalid)?;
            let encode = |profile| {
                serde_json::to_vec(profile)
                    .map(Into::into)
                    .map_err(|error| SceneError::Invalid(error.to_string()))
            };
            let edit = ProjectPlayerEdit {
                before: encode(&before)?,
                after: encode(&player)?,
            };
            self.session.edit_project_player(
                self.session.revision(),
                label.plain(),
                edit,
                || {
                    settings
                        .observed
                        .set_player_window(player)
                        .map_err(SceneError::Invalid)
                },
            )?;
            Ok(())
        };
        match publish() {
            Ok(()) => {
                self.player_settings = None;
                self.game_view.project_size = None;
                self.startup_settings = None;
                self.error = None;
                self.observe_runtime();
            }
            Err(error) => {
                settings.error = Some(match error {
                    SceneError::Invalid(message)
                        if message == super::super::project_startup::CHANGED =>
                    {
                        Text::PlayerReopen.plain().into()
                    }
                    error => error.to_string(),
                });
            }
        }
        ui.ctx().request_repaint();
    }
}
