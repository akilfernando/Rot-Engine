//! Project Settings → Game Variables, and `project_game_variables_set`.
//!
//! The list lives in `.rot-project.json`. Each edit replaces the whole list
//! after checking the file still holds the list it started from, and is one
//! step in the shared Undo history holding the list before and after.
use super::super::project_startup::{Observation, ProjectDirectory};
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::ProjectPlayerEdit,
    game_variables::{GameValue, GameVariable, GameVariableType},
    SceneError,
};
use serde::{Deserialize, Serialize};

/// The Undo history's record of the list.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GameVariablesProfile {
    pub variables: Vec<GameVariable>,
}

/// The page's copy of the project list and the last refused change.
#[derive(Default)]
pub(super) struct GameVariablesPage {
    pub(super) list: Vec<GameVariable>,
    error: Option<String>,
}

impl GameVariablesPage {
    pub(super) fn new(list: Vec<GameVariable>) -> Self {
        Self { list, error: None }
    }
}

/// One change on the page, applied after the rows are drawn.
#[derive(Debug, PartialEq)]
enum Change {
    Rename(usize, String),
    Type(usize, GameVariableType),
    Default(usize, GameValue),
    Remove(usize),
    Add,
}

pub(super) fn type_text(ty: GameVariableType) -> Text {
    match ty {
        GameVariableType::Number => Text::VisualScriptNumberType,
        GameVariableType::Boolean => Text::VisualScriptBooleanType,
        GameVariableType::Text => Text::VisualScriptTextType,
    }
}

/// `list` after `change`. The caller checks the result.
fn changed(list: &[GameVariable], change: Change) -> Vec<GameVariable> {
    let mut next = list.to_vec();
    match change {
        Change::Rename(index, name) => next[index].name = name.trim().to_owned(),
        Change::Type(index, ty) => {
            next[index].ty = ty;
            next[index].default = ty.zero();
        }
        Change::Default(index, value) => next[index].default = value,
        Change::Remove(index) => {
            next.remove(index);
        }
        Change::Add => {
            let name = (1..)
                .map(|number| format!("variable{number}"))
                .find(|name| !list.iter().any(|variable| variable.name == *name))
                .expect("a free name");
            next.push(GameVariable {
                name,
                ty: GameVariableType::Number,
                default: GameValue::Number(0.0),
            });
        }
    }
    next
}

impl ComponentWorkspace {
    pub(super) fn observed_project(&self) -> Result<Observation, SceneError> {
        self.startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
            .map_err(SceneError::Invalid)
    }

    /// Read the list from the project again, as after Undo.
    pub(super) fn refresh_game_variables(&mut self) {
        match self
            .observed_project()
            .and_then(|observed| observed.game_variables().map_err(SceneError::Invalid))
        {
            Ok(list) => self.game_variables = GameVariablesPage::new(list),
            Err(error) => self.game_variables.error = Some(error.to_string()),
        }
    }

    /// `project_game_variables` in `scene_inspect`.
    pub(super) fn inspect_game_variables(&self) -> serde_json::Value {
        match self
            .observed_project()
            .and_then(|observed| observed.game_variables().map_err(SceneError::Invalid))
        {
            Ok(list) => serde_json::json!(list),
            Err(error) => serde_json::json!({"error": error.to_string()}),
        }
    }

    /// Replace the project's list in one shared Undo step.
    pub(super) fn set_game_variables(
        &mut self,
        after: Vec<GameVariable>,
    ) -> Result<(), SceneError> {
        rot_scene::game_variables::validate(&after).map_err(SceneError::Invalid)?;
        let observed = self.observed_project()?;
        let before = observed.game_variables().map_err(SceneError::Invalid)?;
        if before == after {
            self.game_variables = GameVariablesPage::new(after);
            return Ok(());
        }
        let encode = |variables: &[GameVariable]| {
            serde_json::to_vec(&GameVariablesProfile {
                variables: variables.to_vec(),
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
            Text::GameVariablesPage.plain(),
            history,
            || {
                observed
                    .replace_game_variables(&before, after.clone())
                    .map_err(SceneError::Invalid)
            },
        )?;
        self.game_variables = GameVariablesPage::new(after);
        Ok(())
    }

    /// `project_game_variables_set`: the whole list, in order.
    pub(super) fn edit_game_variables(
        &mut self,
        requested: &serde_json::Value,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        if !self.input_action_editable() {
            return Err(("play_active", Text::GameVariablesStopPlay.plain().into()));
        }
        let list: Vec<GameVariable> = serde_json::from_value(requested.clone())
            .map_err(|error| ("invalid_game_variables", error.to_string()))?;
        rot_scene::game_variables::validate(&list)
            .map_err(|error| ("invalid_game_variables", error))?;
        self.set_game_variables(list.clone())
            .map_err(|error| ("game_variables_unavailable", error.to_string()))?;
        Ok(serde_json::json!({
            "game_variables": list,
            "revision": self.session.revision().to_string(),
        }))
    }

    pub(super) fn show_game_variables(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.heading(Text::GameVariablesPage.plain())
            .on_hover_text(Text::GameVariablesHint.plain());
        if self.startup_project.is_err() {
            ui.weak(Text::GameVariablesUnavailable.plain());
            return;
        }
        if !editable {
            ui.weak(Text::GameVariablesStopPlay.plain());
        }
        let mut change = None;
        ui.add_enabled_ui(editable, |ui| {
            change = rows(ui, &self.game_variables.list);
            ui.add_space(ui_kit::tokens::SPACE_XS);
            let add = ui_kit::button(ui, Text::GameVariablesAdd.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::GameVariablesAdd, add.id);
            if add.clicked() {
                change = Some(Change::Add);
            }
        });
        if let Some(error) = &self.game_variables.error {
            ui_kit::status_warning(ui, error);
        }
        if let Some(change) = change {
            let next = changed(&self.game_variables.list, change);
            match self.set_game_variables(next) {
                Ok(()) => self.game_variables.error = None,
                Err(error) => self.game_variables.error = Some(error.to_string()),
            }
        }
    }
}

/// Name, Type, Default and Remove for each variable, under column headings.
fn rows(ui: &mut egui::Ui, list: &[GameVariable]) -> Option<Change> {
    if list.is_empty() {
        return None;
    }
    let mut change = None;
    let width = ui.available_width();
    let (name_width, type_width) = (width * 0.32, width * 0.2);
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
                ui.label(
                    egui::RichText::new(Text::VisualScriptDefault.plain())
                        .color(ui_kit::colors(ui).secondary),
                )
                .id,
            ]
        })
        .inner;
    for (index, variable) in list.iter().enumerate() {
        ui.push_id(("game-variable", index), |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(ui_kit::tokens::ROW_HEIGHT);
                let mut name = variable.name.clone();
                let field = component_field::text(ui, &mut name, |edit| {
                    edit.desired_width(name_width - ui_kit::tokens::SPACE_S)
                        .char_limit(64)
                })
                .labelled_by(header[0]);
                #[cfg(test)]
                if index + 1 == list.len() {
                    component_field::remember_test_field(ui, Text::VisualScriptName, field.id);
                }
                let _ = field;
                if name != variable.name {
                    change = Some(Change::Rename(index, name));
                }
                let mut chosen = variable.ty;
                egui::ComboBox::from_id_salt("type")
                    .width(type_width - ui_kit::tokens::SPACE_S)
                    .selected_text(type_text(variable.ty).plain())
                    .show_ui(ui, |ui| {
                        for option in GameVariableType::ALL {
                            ui.selectable_value(&mut chosen, option, type_text(option).plain());
                        }
                    })
                    .response
                    .labelled_by(header[1]);
                if chosen != variable.ty {
                    change = Some(Change::Type(index, chosen));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_kit::icon_button(ui, "×", Text::GameVariablesRemove.plain(), None, false)
                        .clicked()
                    {
                        change = Some(Change::Remove(index));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if let Some(value) = default_ui(ui, &variable.default, header[2]) {
                            change = Some(Change::Default(index, value));
                        }
                    });
                });
            });
        });
    }
    change
}

fn default_ui(ui: &mut egui::Ui, value: &GameValue, label: egui::Id) -> Option<GameValue> {
    match value {
        GameValue::Number(number) => {
            let mut edited = *number;
            component_field::number(ui, &mut edited, Text::Value, 0.1, -f64::MAX..=f64::MAX)
                .labelled_by(label);
            (edited != *number && edited.is_finite()).then_some(GameValue::Number(edited))
        }
        GameValue::Boolean(flag) => {
            let mut edited = *flag;
            ui.checkbox(&mut edited, "").labelled_by(label);
            (edited != *flag).then_some(GameValue::Boolean(edited))
        }
        GameValue::Text(text) => {
            let mut edited = text.clone();
            let width = ui.available_width();
            component_field::text(ui, &mut edited, |edit| {
                edit.desired_width(width)
                    .char_limit(rot_scene::game_variables::MAX_TEXT_BYTES)
            })
            .labelled_by(label);
            (edited != *text).then_some(GameValue::Text(edited))
        }
    }
}

#[cfg(test)]
#[path = "component_game_variables_tests.rs"]
mod tests;
