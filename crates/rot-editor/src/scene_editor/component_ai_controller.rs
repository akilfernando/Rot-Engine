//! Ordered patrol rules in the standard component Inspector.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    ai_controller::{
        AiAction, AiCondition, AiController, AiState, AiTransition, MAX_STATES, MAX_TRANSITIONS,
    },
    component_scene::ObjectNode,
};
use std::collections::BTreeSet;

pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    controller: &mut AiController,
    objects: &[ObjectNode],
    owner: &str,
) {
    let tags = Tags { objects, owner };
    let states = state_labels(&controller.states);
    state_picker(ui, Text::AiEntryState, &mut controller.entry, &states);

    let count = controller.states.len();
    let can_add_rule = controller
        .states
        .iter()
        .map(|state| state.transitions.len())
        .sum::<usize>()
        < MAX_TRANSITIONS;
    let mut operation = None;
    for (index, state) in controller.states.iter_mut().enumerate() {
        ui.push_id(&states[index].0, |ui| {
            egui::CollapsingHeader::new(&states[index].1)
                .id_salt("state")
                .default_open(state.id == controller.entry)
                .show(ui, |ui| {
                    ui_kit::property_row_with_label(
                        ui,
                        Text::ComponentName.plain(),
                        |ui, label| {
                            let before = state.name.clone();
                            let width = visible_field_width(ui);
                            let response = component_field::text(ui, &mut state.name, |edit| {
                                edit.desired_width(width)
                            })
                            .labelled_by(label)
                            .on_hover_text(Text::AiStateName.plain());
                            crate::editor_theme::paint_focus_ring(ui, &response);
                            #[cfg(test)]
                            component_field::remember_test_field(
                                ui,
                                Text::AiStateName,
                                response.id,
                            );
                            if state.name != before {
                                component_field::note(ui, Text::AiStateName);
                            }
                        },
                    );
                    action_picker(ui, &mut state.action, &tags);
                    transitions(ui, state, &states, &tags, can_add_rule);
                    if let Some(edit) =
                        list_actions(ui, index, count, count > 1, Text::AiRemoveState)
                    {
                        operation = Some((index, edit));
                    }
                });
        });
    }
    if let Some((index, operation)) = operation {
        match operation {
            ListEdit::Move(to) => controller.states.swap(index, to),
            ListEdit::Remove => remove_state(controller, index),
        }
        component_field::note(ui, Text::AiController);
    }
    if ui
        .add_enabled(
            count < MAX_STATES,
            egui::Button::new(Text::AiAddState.plain()),
        )
        .on_hover_text(Text::AiAddState.plain())
        .on_disabled_hover_text(Text::AiStateLimit.plain())
        .clicked()
    {
        let index = (1..)
            .find(|index| {
                let candidate = format!("state-{index}");
                !controller.states.iter().any(|state| state.id == candidate)
            })
            .expect("a free local state ID");
        controller.states.push(AiState {
            id: format!("state-{index}"),
            name: Text::AiNewState
                .plain()
                .replace("{number}", &index.to_string()),
            action: AiAction::Wait,
            transitions: Vec::new(),
        });
        component_field::note(ui, Text::AiAddState);
    }
}

pub(in crate::scene_editor) fn play_values(
    ui: &mut egui::Ui,
    controller: &AiController,
    state_id: Option<&str>,
) {
    let state = state_id.and_then(|id| controller.states.iter().find(|state| state.id == id));
    ui_kit::property_row(ui, Text::AiCurrentState.plain(), |ui| {
        let label = state.map_or(Text::AiStateInactive.plain(), |state| &state.name);
        ui.add(egui::Label::new(label).truncate())
            .on_hover_text(label);
    });
}

fn state_labels(states: &[AiState]) -> Vec<(String, String)> {
    states
        .iter()
        .enumerate()
        .map(|(index, state)| {
            let duplicate = states
                .iter()
                .any(|other| other.id != state.id && other.name == state.name);
            let label = if duplicate {
                format!("{} ({})", state.name, index + 1)
            } else {
                state.name.clone()
            };
            (state.id.clone(), label)
        })
        .collect()
}

fn remove_state(controller: &mut AiController, index: usize) {
    let removed = controller.states.remove(index);
    let fallback = &controller.states[0].id;
    if controller.entry == removed.id {
        controller.entry.clone_from(fallback);
    }
    let fallback = fallback.clone();
    for state in &mut controller.states {
        for transition in &mut state.transitions {
            if transition.target == removed.id {
                transition.target.clone_from(&fallback);
            }
        }
    }
}

pub(super) enum ListEdit {
    Move(usize),
    Remove,
}

pub(super) fn list_actions(
    ui: &mut egui::Ui,
    index: usize,
    count: usize,
    can_remove: bool,
    remove: Text,
) -> Option<ListEdit> {
    let mut operation = None;
    ui.horizontal_wrapped(|ui| {
        for (destination, label) in [
            (index.checked_sub(1), Text::ComponentMoveUp),
            (
                (index + 1 < count).then_some(index + 1),
                Text::ComponentMoveDown,
            ),
        ] {
            let response = ui
                .add_enabled(destination.is_some(), egui::Button::new(label.plain()))
                .on_hover_text(label.plain());
            crate::editor_theme::paint_focus_ring(ui, &response);
            if response.clicked() {
                operation = destination.map(ListEdit::Move);
            }
        }
        let response = ui
            .add_enabled(can_remove, egui::Button::new(remove.plain()))
            .on_hover_text(if remove == Text::AiRemoveState {
                Text::AiRemoveStateHelp.plain()
            } else {
                remove.plain()
            });
        crate::editor_theme::paint_focus_ring(ui, &response);
        if response.clicked() {
            operation = Some(ListEdit::Remove);
        }
    });
    operation
}

fn transitions(
    ui: &mut egui::Ui,
    state: &mut AiState,
    states: &[(String, String)],
    tags: &Tags<'_>,
    can_add_rule: bool,
) {
    ui.separator();
    ui.strong(Text::AiTransitions.plain())
        .on_hover_text(Text::AiTransitionOrder.plain());
    let mut operation = None;
    let count = state.transitions.len();
    for (index, transition) in state.transitions.iter_mut().enumerate() {
        let condition = condition_label(&transition.condition).plain();
        let target = state_label(&transition.target, states);
        egui::CollapsingHeader::new(format!("{condition} → {target}"))
            .id_salt(("transition", index))
            .show(ui, |ui| {
                state_picker(ui, Text::AiTransitionTarget, &mut transition.target, states);
                condition_picker(ui, &mut transition.condition, tags);
                if let Some(edit) = list_actions(ui, index, count, true, Text::AiRemoveTransition) {
                    operation = Some((index, edit));
                }
            });
    }
    if let Some((index, edit)) = operation {
        match edit {
            ListEdit::Move(to) => state.transitions.swap(index, to),
            ListEdit::Remove => {
                state.transitions.remove(index);
            }
        }
        component_field::note(ui, Text::AiTransitions);
    }
    if ui
        .add_enabled(
            can_add_rule,
            egui::Button::new(Text::AiAddTransition.plain()),
        )
        .on_hover_text(Text::AiAddTransition.plain())
        .on_disabled_hover_text(Text::AiTransitionLimit.plain())
        .clicked()
    {
        let target = states
            .iter()
            .find(|(id, _)| id != &state.id)
            .map_or_else(|| state.id.clone(), |(id, _)| id.clone());
        state.transitions.push(AiTransition {
            target,
            condition: AiCondition::After { seconds: 1.0 },
        });
        component_field::note(ui, Text::AiAddTransition);
    }
}

fn state_label<'a>(id: &str, states: &'a [(String, String)]) -> &'a str {
    states
        .iter()
        .find(|(key, _)| key == id)
        .map_or(Text::AiStateUnavailable.plain(), |(_, label)| label)
}

fn state_picker(
    ui: &mut egui::Ui,
    property: Text,
    value: &mut String,
    states: &[(String, String)],
) {
    let selected = state_label(value, states);
    if let Some(chosen) = picker(
        ui,
        property,
        selected,
        states.iter().map(|(id, name)| (id, name.as_str())),
    ) {
        value.clone_from(chosen);
    }
}

pub(super) struct Tags<'a> {
    pub(super) objects: &'a [ObjectNode],
    pub(super) owner: &'a str,
}

impl Tags<'_> {
    fn available(&self) -> impl Iterator<Item = &str> {
        self.objects
            .iter()
            .filter(|object| object.id != self.owner)
            .flat_map(|object| object.tags.iter().map(String::as_str))
    }

    pub(super) fn default_tag(&self) -> String {
        self.available().next().unwrap_or("target").to_owned()
    }
}

fn action_picker(ui: &mut egui::Ui, action: &mut AiAction, tags: &Tags<'_>) {
    let selected = match action {
        AiAction::Wait => Text::AiWait,
        AiAction::MoveTo { .. } => Text::AiMoveTo,
    };
    if let Some(choice) = picker(
        ui,
        Text::AiAction,
        selected.plain(),
        [Text::AiWait, Text::AiMoveTo]
            .into_iter()
            .map(|label| (label, label.plain())),
    ) {
        *action = if choice == Text::AiWait {
            AiAction::Wait
        } else {
            AiAction::MoveTo {
                tag: tags.default_tag(),
            }
        };
    }
    if let AiAction::MoveTo { tag } = action {
        tag_picker(ui, tag, tags);
    }
}

fn condition_label(condition: &AiCondition) -> Text {
    match condition {
        AiCondition::Arrived => Text::AiArrived,
        AiCondition::Unreachable => Text::AiUnreachable,
        AiCondition::After { .. } => Text::AiAfter,
        AiCondition::TargetWithin { .. } => Text::AiTargetWithin,
        AiCondition::TargetOutside { .. } => Text::AiTargetOutside,
    }
}

fn condition_picker(ui: &mut egui::Ui, condition: &mut AiCondition, tags: &Tags<'_>) {
    let selected = condition_label(condition);
    if let Some(choice) = picker(
        ui,
        Text::AiCondition,
        selected.plain(),
        [
            Text::AiArrived,
            Text::AiUnreachable,
            Text::AiAfter,
            Text::AiTargetWithin,
            Text::AiTargetOutside,
        ]
        .into_iter()
        .map(|label| (label, label.plain())),
    ) {
        let (tag, distance) = match &*condition {
            AiCondition::TargetWithin { tag, distance }
            | AiCondition::TargetOutside { tag, distance } => (tag.clone(), *distance),
            _ => (tags.default_tag(), 5.0),
        };
        *condition = match choice {
            Text::AiArrived => AiCondition::Arrived,
            Text::AiUnreachable => AiCondition::Unreachable,
            Text::AiAfter => AiCondition::After { seconds: 1.0 },
            Text::AiTargetWithin => AiCondition::TargetWithin { tag, distance },
            Text::AiTargetOutside => AiCondition::TargetOutside { tag, distance },
            _ => unreachable!(),
        };
    }
    match condition {
        AiCondition::After { seconds } => number(ui, Text::AiSeconds, seconds),
        AiCondition::TargetWithin { tag, distance }
        | AiCondition::TargetOutside { tag, distance } => {
            tag_picker(ui, tag, tags);
            number(ui, Text::AiDistance, distance);
        }
        _ => {}
    }
}

pub(super) fn tag_picker(ui: &mut egui::Ui, value: &mut String, tags: &Tags<'_>) {
    ui_kit::property_row_with_label(ui, Text::AiTargetTag.plain(), |ui, label| {
        let previous = value.clone();
        let spacing = ui.spacing();
        let browse_width = (spacing.icon_width + 2.0 * spacing.button_padding.x)
            .max(ui_kit::tokens::CONTROL_HEIGHT)
            + 2.0 * spacing.item_spacing.x;
        let text_width =
            (visible_field_width(ui) - browse_width).max(ui_kit::tokens::CONTROL_HEIGHT);
        component_field::text(ui, value, |edit| edit.desired_width(text_width))
            .labelled_by(label)
            .on_hover_text(Text::AiTagHelp.plain());
        let mut selected = false;
        let focus = crate::scene_editor::combo_focus::ComboFocus::capture(ui, "tags");
        let response = egui::ComboBox::from_id_salt("tags")
            .width(0.0)
            .selected_text("")
            .show_ui(ui, |ui| {
                let tags: BTreeSet<_> = tags.available().collect();
                if tags.is_empty() {
                    ui.weak(Text::AiNoTags.plain());
                }
                for tag in tags {
                    if ui.selectable_label(value.as_str() == tag, tag).clicked() {
                        tag.clone_into(value);
                        selected = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::AiChooseTag.plain());
        focus.restore(ui, &response, selected);
        if *value != previous {
            component_field::note(ui, Text::AiTargetTag);
        }
    });
}

pub(super) fn visible_field_width(ui: &egui::Ui) -> f32 {
    // The two-axis Inspector reserves space for its scrollbar inside the
    // layout width. Leave room for the focus stroke at the visible edge.
    let visible = ui.clip_rect().right() - ui.cursor().left();
    (ui.available_width().min(visible) - ui_kit::tokens::SPACE_XS)
        .max(ui_kit::tokens::CONTROL_HEIGHT)
}

pub(super) fn number(ui: &mut egui::Ui, property: Text, field: &mut f64) {
    ui_kit::property_row_with_label(ui, property.plain(), |ui, label| {
        component_field::number(ui, field, property, 0.05, 0.0..=f64::MAX)
            .labelled_by(label)
            .on_hover_text(property.plain());
    });
}

pub(super) fn picker<'a, T>(
    ui: &mut egui::Ui,
    property: Text,
    selected: &str,
    options: impl IntoIterator<Item = (T, &'a str)>,
) -> Option<T> {
    let mut choice = None;
    ui_kit::property_row_with_label(ui, property.plain(), |ui, label| {
        let salt = property.plain();
        let focus = crate::scene_editor::combo_focus::ComboFocus::capture(ui, salt);
        let mut selected_option = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(selected)
            .width(visible_field_width(ui))
            .wrap_mode(egui::TextWrapMode::Truncate)
            .show_ui(ui, |ui| {
                for (value, name) in options {
                    let active = name == selected;
                    if ui.selectable_label(active, name).clicked() {
                        if !active {
                            choice = Some(value);
                            component_field::note(ui, property);
                        }
                        selected_option = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(property.plain());
        focus.restore(ui, &response, selected_option);
        crate::editor_theme::paint_focus_ring(ui, &response);
    });
    choice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_state_repairs_entry_and_incoming_transitions() {
        let mut controller = AiController::default();
        controller.states.push(AiState {
            id: "pursue".into(),
            name: "Pursue".into(),
            action: AiAction::MoveTo {
                tag: "visitor".into(),
            },
            transitions: vec![AiTransition {
                target: "idle".into(),
                condition: AiCondition::After { seconds: 2.0 },
            }],
        });
        remove_state(&mut controller, 0);
        assert_eq!(controller.entry, "pursue");
        assert_eq!(controller.states[0].transitions[0].target, "pursue");
        assert!(controller.validate().is_ok());
    }
}
