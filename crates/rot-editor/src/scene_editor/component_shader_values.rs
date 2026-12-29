//! Project Settings → Shader Values, and `project_shader_values_set`.
//!
//! The list lives in `.rot-project.json`. Each edit replaces the whole list
//! after checking the file still holds the list it started from, and is one
//! step in the shared Undo history, as Game Variables are. Views of the
//! edited scene draw with every value at its default.
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::ProjectPlayerEdit,
    shader_values::{self, ShaderValue, ShaderValueKind, ShaderValues, MAX_SHADER_VALUES},
    SceneError,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The Undo history's record of the list.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ShaderValuesProfile {
    pub shader_values: Vec<ShaderValue>,
}

/// The page's copy of the project list and the last refused change.
#[derive(Default)]
pub(super) struct ShaderValuesPage {
    pub(super) list: Vec<ShaderValue>,
    /// What edit views draw with; none for an empty list.
    shown: Option<Arc<ShaderValues>>,
    error: Option<String>,
}

impl ShaderValuesPage {
    pub(super) fn new(list: Vec<ShaderValue>) -> Self {
        Self {
            shown: (!list.is_empty()).then(|| Arc::new(ShaderValues::new(&list))),
            list,
            error: None,
        }
    }

    /// The project's values at their defaults, for a view of the edited
    /// scene and for checking a shader that reads them.
    pub(super) fn shown(&self) -> Option<Arc<ShaderValues>> {
        self.shown.clone()
    }
}

/// One change on the page, applied after the rows are drawn.
#[derive(Debug, PartialEq)]
enum Change {
    Rename(usize, String),
    Kind(usize, ShaderValueKind),
    Default(usize, [f32; 4]),
    Remove(usize),
    Add,
}

fn kind_text(kind: ShaderValueKind) -> Text {
    match kind {
        ShaderValueKind::Number => Text::ShaderValueNumber,
        ShaderValueKind::Vector2 => Text::ShaderValueVector2,
        ShaderValueKind::Vector3 => Text::ShaderValueVector3,
        ShaderValueKind::Vector4 => Text::ShaderValueVector4,
        ShaderValueKind::Color => Text::ShaderValueColor,
    }
}

/// `list` after `change`. The caller checks the result.
fn changed(list: &[ShaderValue], change: Change) -> Vec<ShaderValue> {
    let mut next = list.to_vec();
    match change {
        Change::Rename(index, name) => next[index].name = name.trim().to_owned(),
        Change::Kind(index, kind) => {
            // The numbers both kinds have stay.
            next[index].kind = kind;
            next[index].default[kind.lanes()..].fill(0.0);
        }
        Change::Default(index, value) => next[index].default = value,
        Change::Remove(index) => {
            next.remove(index);
        }
        Change::Add => {
            let name = (1..)
                .map(|number| format!("value{number}"))
                .find(|name| !list.iter().any(|value| value.name == *name))
                .expect("a free name");
            next.push(ShaderValue {
                name,
                kind: ShaderValueKind::Number,
                default: [0.0; 4],
            });
        }
    }
    next
}

impl ComponentWorkspace {
    fn project_shader_values(&self) -> Result<Vec<ShaderValue>, SceneError> {
        self.observed_project()
            .and_then(|observed| observed.shader_values().map_err(SceneError::Invalid))
    }

    /// Read the list from the project again, as after Undo.
    pub(super) fn refresh_shader_values(&mut self) {
        match self.project_shader_values() {
            Ok(list) => self.shader_values = ShaderValuesPage::new(list),
            Err(error) => self.shader_values.error = Some(error.to_string()),
        }
    }

    /// `project_shader_values` in `scene_inspect`.
    pub(super) fn inspect_shader_values(&self) -> serde_json::Value {
        match self.project_shader_values() {
            Ok(list) => serde_json::json!(list),
            Err(error) => serde_json::json!({"error": error.to_string()}),
        }
    }

    /// Replace the project's list in one shared Undo step.
    pub(super) fn set_shader_values(&mut self, after: Vec<ShaderValue>) -> Result<(), SceneError> {
        shader_values::validate(&after).map_err(SceneError::Invalid)?;
        let observed = self.observed_project()?;
        let before = observed.shader_values().map_err(SceneError::Invalid)?;
        if before == after {
            self.shader_values = ShaderValuesPage::new(after);
            return Ok(());
        }
        let encode = |values: &[ShaderValue]| {
            serde_json::to_vec(&ShaderValuesProfile {
                shader_values: values.to_vec(),
            })
            .map(Into::into)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        let history = ProjectPlayerEdit {
            before: encode(&before)?,
            after: encode(&after)?,
        };
        self.session.edit_project_player(
            self.session.revision(),
            Text::ShaderValuesPage.plain(),
            history,
            || {
                observed
                    .replace_shader_values(&before, after.clone())
                    .map_err(SceneError::Invalid)
            },
        )?;
        self.shader_values = ShaderValuesPage::new(after);
        Ok(())
    }

    /// `project_shader_values_set`: the whole list, in order.
    pub(super) fn edit_shader_values(
        &mut self,
        requested: &serde_json::Value,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        if !self.input_action_editable() {
            return Err(("play_active", Text::ShaderValuesStopPlay.plain().into()));
        }
        let list: Vec<ShaderValue> = serde_json::from_value(requested.clone())
            .map_err(|error| ("invalid_shader_values", error.to_string()))?;
        shader_values::validate(&list).map_err(|error| ("invalid_shader_values", error))?;
        self.set_shader_values(list.clone())
            .map_err(|error| ("shader_values_unavailable", error.to_string()))?;
        Ok(serde_json::json!({
            "shader_values": list,
            "revision": self.session.revision().to_string(),
        }))
    }

    pub(super) fn show_shader_values(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.heading(Text::ShaderValuesPage.plain())
            .on_hover_text(Text::ShaderValuesHint.plain());
        if self.startup_project.is_err() {
            ui.weak(Text::ShaderValuesUnavailable.plain());
            return;
        }
        if !editable {
            ui.weak(Text::ShaderValuesStopPlay.plain());
        }
        let mut change = None;
        ui.add_enabled_ui(editable, |ui| {
            change = rows(ui, &self.shader_values.list);
            ui.add_space(ui_kit::tokens::SPACE_XS);
            ui.add_enabled_ui(self.shader_values.list.len() < MAX_SHADER_VALUES, |ui| {
                let add = ui_kit::button(ui, Text::ShaderValuesAdd.plain())
                    .on_hover_text(Text::ShaderValuesHint.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ShaderValuesAdd, add.id);
                if add.clicked() {
                    change = Some(Change::Add);
                }
            });
        });
        if let Some(error) = &self.shader_values.error {
            ui_kit::status_warning(ui, error);
        }
        if let Some(change) = change {
            let next = changed(&self.shader_values.list, change);
            match self.set_shader_values(next) {
                Ok(()) => self.shader_values.error = None,
                Err(error) => self.shader_values.error = Some(error.to_string()),
            }
        }
    }
}

/// Name, Type, Default and Remove for each value, under column headings.
fn rows(ui: &mut egui::Ui, list: &[ShaderValue]) -> Option<Change> {
    if list.is_empty() {
        return None;
    }
    let mut change = None;
    let width = ui.available_width();
    let (name_width, type_width) = (width * 0.3, width * 0.18);
    let heading = |ui: &mut egui::Ui, text: Text, width: f32| {
        ui.allocate_ui_with_layout(
            egui::vec2(width, ui_kit::tokens::ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(width);
                ui.label(egui::RichText::new(text.plain()).color(ui_kit::colors(ui).secondary))
                    .id
            },
        )
        .inner
    };
    let header = ui
        .horizontal(|ui| {
            [
                heading(ui, Text::VisualScriptName, name_width),
                heading(ui, Text::VisualScriptType, type_width),
                heading(ui, Text::VisualScriptDefault, type_width),
            ]
        })
        .inner;
    for (index, value) in list.iter().enumerate() {
        ui.push_id(("shader-value", index), |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(ui_kit::tokens::ROW_HEIGHT);
                let mut name = value.name.clone();
                let field = component_field::text(ui, &mut name, |edit| {
                    edit.desired_width(name_width - ui_kit::tokens::SPACE_S)
                        .char_limit(64)
                })
                .labelled_by(header[0])
                .on_hover_text(Text::ShaderValuesNameTip.plain());
                #[cfg(test)]
                if index + 1 == list.len() {
                    component_field::remember_test_field(ui, Text::VisualScriptName, field.id);
                }
                let _ = field;
                if name != value.name {
                    change = Some(Change::Rename(index, name));
                }
                let mut chosen = value.kind;
                egui::ComboBox::from_id_salt("type")
                    .width(type_width - ui_kit::tokens::SPACE_S)
                    .selected_text(kind_text(value.kind).plain())
                    .show_ui(ui, |ui| {
                        for option in ShaderValueKind::ALL {
                            ui.selectable_value(&mut chosen, option, kind_text(option).plain());
                        }
                    })
                    .response
                    .labelled_by(header[1])
                    .on_hover_text(Text::ShaderValuesTypeTip.plain());
                if chosen != value.kind {
                    change = Some(Change::Kind(index, chosen));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_kit::icon_button(ui, "×", Text::ShaderValuesRemove.plain(), None, false)
                        .clicked()
                    {
                        change = Some(Change::Remove(index));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if let Some(default) = default_ui(ui, value, header[2]) {
                            change = Some(Change::Default(index, default));
                        }
                    });
                });
            });
        });
    }
    change
}

fn default_ui(ui: &mut egui::Ui, value: &ShaderValue, label: egui::Id) -> Option<[f32; 4]> {
    let mut edited = value.default;
    let tip = Text::ShaderValuesDefaultTip.plain();
    if value.kind == ShaderValueKind::Color {
        let mut color = [edited[0], edited[1], edited[2]];
        if ui
            .color_edit_button_rgb(&mut color)
            .labelled_by(label)
            .on_hover_text(tip)
            .changed()
        {
            edited[..3].copy_from_slice(&color);
        }
    } else {
        for lane in &mut edited[..value.kind.lanes()] {
            component_field::number(ui, lane, Text::Value, 0.01, f32::MIN..=f32::MAX)
                .labelled_by(label)
                .on_hover_text(tip);
        }
    }
    (edited != value.default && edited.iter().all(|lane| lane.is_finite())).then_some(edited)
}

#[cfg(test)]
#[path = "component_shader_values_tests.rs"]
mod tests;
