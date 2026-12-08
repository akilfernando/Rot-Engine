//! The action form's Interaction rows (Button) and processor rows (Axis and
//! 2D Axis): Invert, Scale and an optional Dead Zone.
use eframe::egui;
use rot_scene::input::{
    ActionInteraction, ActionKind, ActionProcessors, InteractionKind, INTERACTION_SECONDS,
};

use super::{closing_key, restore_combo};
use crate::strings::Text;

/// Drop what no longer applies after the kind changed.
pub(super) fn keep_applicable(
    kind: &ActionKind,
    interaction: &mut Option<ActionInteraction>,
    processors: &mut ActionProcessors,
) {
    match kind {
        ActionKind::Button { .. } => *processors = ActionProcessors::default(),
        ActionKind::Axis1d { .. } => {
            *interaction = None;
            processors.invert_y = false;
        }
        ActionKind::Axis2d { .. } => *interaction = None,
    }
}

fn interaction_name(kind: Option<InteractionKind>) -> &'static str {
    match kind {
        None => Text::InteractionPress.plain(),
        Some(InteractionKind::Hold) => Text::InteractionHold.plain(),
        Some(InteractionKind::Tap) => Text::InteractionTap.plain(),
        Some(InteractionKind::DoubleTap) => Text::InteractionDoubleTap.plain(),
    }
}

/// The rows for the draft's kind. Returns whether one changed and the ids
/// of the controls drawn.
pub(super) fn rows(
    ui: &mut egui::Ui,
    kind: &ActionKind,
    interaction: &mut Option<ActionInteraction>,
    processors: &mut ActionProcessors,
    admit: bool,
    selected: &mut bool,
) -> (bool, Vec<egui::Id>) {
    let mut changed = false;
    let mut ids = Vec::new();
    let mut row =
        |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui) -> egui::Response| {
            let response = crate::ui_kit::property_row(ui, label, |ui| add(ui));
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
            changed |= response.changed();
            ids.push(response.id);
        };
    match kind {
        ActionKind::Button { .. } => {
            row(ui, Text::InputInteraction.plain(), &mut |ui| {
                interaction_picker(ui, interaction, admit, selected)
            });
            if let Some(interaction) = interaction {
                let label = match interaction.kind {
                    InteractionKind::Hold => Text::InputHoldTime,
                    InteractionKind::Tap => Text::InputTapTime,
                    InteractionKind::DoubleTap => Text::InputDoubleTapTime,
                };
                row(ui, label.plain(), &mut |ui| {
                    ui.add_enabled(
                        admit,
                        egui::DragValue::new(&mut interaction.seconds)
                            .range(INTERACTION_SECONDS)
                            .speed(0.01)
                            .suffix(" s"),
                    )
                    .on_hover_text(Text::InputInteractionTimeHelp.plain())
                });
            }
        }
        ActionKind::Axis1d { .. } | ActionKind::Axis2d { .. } => {
            let two = matches!(kind, ActionKind::Axis2d { .. });
            let invert = if two {
                Text::InputInvertX
            } else {
                Text::InputInvert
            };
            row(ui, invert.plain(), &mut |ui| {
                ui.add_enabled(admit, egui::Checkbox::without_text(&mut processors.invert))
                    .on_hover_text(Text::InputInvertHelp.plain())
            });
            if two {
                row(ui, Text::InputInvertY.plain(), &mut |ui| {
                    ui.add_enabled(
                        admit,
                        egui::Checkbox::without_text(&mut processors.invert_y),
                    )
                    .on_hover_text(Text::InputInvertHelp.plain())
                });
            }
            row(ui, Text::InputScale.plain(), &mut |ui| {
                ui.add_enabled(
                    admit,
                    egui::DragValue::new(&mut processors.scale).speed(0.01),
                )
                .on_hover_text(Text::InputScaleHelp.plain())
            });
            if kind.uses_gamepad() || processors.dead_zone.is_some() {
                row(ui, Text::InputDeadZone.plain(), &mut |ui| {
                    dead_zone(ui, &mut processors.dead_zone, admit)
                });
            }
        }
    }
    (changed, ids)
}

fn interaction_picker(
    ui: &mut egui::Ui,
    interaction: &mut Option<ActionInteraction>,
    admit: bool,
    selected: &mut bool,
) -> egui::Response {
    let id = "action_interaction";
    let trigger = ui.make_persistent_id(egui::IdSalt::new(id));
    let closing = closing_key(ui, trigger);
    let before = interaction.map(|value| value.kind);
    let mut chose = false;
    let mut response = egui::ComboBox::from_id_salt(id)
        .selected_text(interaction_name(before))
        .show_ui(ui, |ui| {
            for value in std::iter::once(None).chain(InteractionKind::ALL.into_iter().map(Some)) {
                if ui
                    .selectable_label(before == value, interaction_name(value))
                    .clicked()
                    && admit
                {
                    if value != before {
                        *interaction = value.map(ActionInteraction::new);
                    }
                    chose = true;
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(Text::InputInteractionHelp.plain());
    restore_combo(ui, &response, chose || closing);
    *selected |= chose;
    if before != interaction.map(|value| value.kind) {
        response.mark_changed();
    }
    response
}

/// A checkbox that overrides the project's dead zone, and its value.
fn dead_zone(ui: &mut egui::Ui, value: &mut Option<f32>, admit: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let mut set = value.is_some();
        let mut response = ui
            .add_enabled(
                admit,
                egui::Checkbox::new(&mut set, Text::InputDeadZoneOverride.plain()),
            )
            .on_hover_text(Text::InputDeadZoneHelp.plain());
        if response.changed() {
            *value = set.then_some(value.unwrap_or(0.15));
        }
        if let Some(amount) = value {
            let field = ui.add_enabled(
                admit,
                egui::DragValue::new(amount).range(0.0..=1.0).speed(0.01),
            );
            if field.changed() {
                response.mark_changed();
            }
            response = response.union(field);
        }
        response
    })
    .inner
}
