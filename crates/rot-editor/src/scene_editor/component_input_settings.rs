//! Per-project input controls published through the shared edit history.
use super::super::project_startup::ProjectDirectory;
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::ProjectPlayerEdit,
    input::{GamepadLabels, InputSettings},
    SceneError,
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "component_input_tests.rs"]
mod tests;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputProfile {
    pub input: InputSettings,
}

fn label_set(labels: GamepadLabels) -> Text {
    match labels {
        GamepadLabels::Neutral => Text::GamepadLabelsNeutral,
        GamepadLabels::Xbox => Text::GamepadLabelsXbox,
        GamepadLabels::PlayStation => Text::GamepadLabelsPlayStation,
        GamepadLabels::Nintendo => Text::GamepadLabelsNintendo,
    }
}

/// The names prompts use for gamepad buttons.
fn gamepad_labels(ui: &mut egui::Ui, labels: &mut GamepadLabels) {
    ui_kit::property_row_with_label(ui, Text::GamepadLabels.plain(), |ui, label| {
        let response = egui::ComboBox::from_id_salt("gamepad-labels")
            .selected_text(label_set(*labels).plain())
            .show_ui(ui, |ui| {
                for choice in GamepadLabels::ALL {
                    ui.selectable_value(labels, choice, label_set(choice).plain());
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::GamepadLabelsHelp.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::GamepadLabels, response.id);
        #[cfg(not(test))]
        let _ = response;
    });
}

impl ComponentWorkspace {
    pub(super) fn refresh_input_settings(&mut self) {
        self.input_settings_observation = None;
        if let Ok(settings) = self
            .startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
            .and_then(|observed| observed.input_settings())
        {
            self.runtime.set_input_settings(settings);
        }
    }

    pub(super) fn show_input_settings(&mut self, ui: &mut egui::Ui, editable: bool) {
        let observed = self.input_settings_observation.get_or_insert_with(|| {
            self.startup_project
                .as_ref()
                .map_err(Clone::clone)
                .and_then(ProjectDirectory::observe)
        });
        let prior = observed
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|observed| observed.input_settings());
        let before = match prior {
            Ok(before) => before,
            Err(error) => {
                ui_kit::status_warning(ui, &error);
                return;
            }
        };
        let mut input = before;
        ui.add_enabled_ui(editable, |ui| {
            ui_kit::property_row_with_label(ui, Text::GamepadDeadZone.plain(), |ui, label| {
                let palette = ui_kit::colors(ui);
                egui::Frame::NONE
                    .fill(palette.field)
                    .stroke(egui::Stroke::new(1.0, palette.control_border))
                    .corner_radius(ui_kit::tokens::RADIUS_CONTROL)
                    .show(ui, |ui| {
                        ui.spacing_mut().interact_size.x =
                            ui_kit::tokens::MIN_NUMBER_FIELD + ui_kit::tokens::SPACE_L;
                        component_field::number(
                            ui,
                            &mut input.gamepad_dead_zone,
                            Text::GamepadDeadZone,
                            0.01,
                            0.0..=1.0,
                        )
                        .labelled_by(label)
                        .on_hover_text(Text::GamepadDeadZoneHelp.plain());
                    });
            });
            gamepad_labels(ui, &mut input.gamepad_labels);
            let touch =
                ui_kit::checkbox_row(ui, &mut input.touch_as_mouse, Text::TouchAsMouse.plain())
                    .on_hover_text(Text::TouchAsMouseHelp.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::TouchAsMouse, touch.id);
            #[cfg(not(test))]
            let _ = touch;
        });
        if input == before {
            return;
        }
        let label = if input.touch_as_mouse != before.touch_as_mouse {
            Text::TouchAsMouse
        } else if input.gamepad_labels != before.gamepad_labels {
            Text::GamepadLabels
        } else {
            Text::GamepadDeadZone
        };
        let encode = |input| {
            serde_json::to_vec(&InputProfile { input })
                .map(Into::into)
                .map_err(|error| SceneError::Invalid(error.to_string()))
        };
        let publish = (|| {
            let edit = ProjectPlayerEdit {
                before: encode(before)?,
                after: encode(input)?,
            };
            self.session
                .edit_project_player(self.session.revision(), label.plain(), edit, || {
                    observed
                        .as_ref()
                        .map_err(|error| SceneError::Invalid(error.clone()))?
                        .replace_input_settings(before, input)
                        .map_err(SceneError::Invalid)
                })
        })();
        match publish {
            Ok(_) => {
                self.input_settings_observation = None;
                self.runtime.set_input_settings(input);
                self.error = None;
                self.observe_runtime();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}
