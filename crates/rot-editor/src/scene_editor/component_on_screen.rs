//! On-Screen Control: creating a stick or a button on the Canvas, its
//! Inspector rows, and what the Inspector says when it cannot work.
use super::component_game_ui::{color, flag, selection};
use crate::scene_editor::{combo_focus::ComboFocus, component_field};
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::game_ui::{UiOnScreenControl, UiOnScreenKind, UiRect};
use rot_scene::input::{accepts, ActionKind, ActionMap};

/// A new control in the corner a thumb reaches, 200 or 160 units across. A
/// stick starts with the project's first 2D Axis.
pub(super) fn created(control: UiOnScreenKind, actions: &ActionMap) -> (UiRect, Component) {
    let (corner, offset_min, offset_max) = match control {
        UiOnScreenKind::Stick => ([0.0, 0.0], [60.0, 60.0], [260.0, 260.0]),
        UiOnScreenKind::Button => ([1.0, 0.0], [-220.0, 60.0], [-60.0, 220.0]),
    };
    let axis = actions
        .iter()
        .find(|(_, action)| matches!(action.kind, ActionKind::Axis2d { .. }))
        .filter(|_| control == UiOnScreenKind::Stick);
    let rect = UiRect::anchored(corner, corner, offset_min, offset_max);
    let value = UiOnScreenControl {
        control,
        action: axis.map(|(id, _)| id.clone()).unwrap_or_default(),
        ..Default::default()
    };
    (rect, Component::UiOnScreenControl(value))
}

/// Whether an object sits on a Canvas in the world.
fn in_world(owner: &str, objects: &[ObjectNode]) -> bool {
    let find = |id: &str| objects.iter().find(|object| object.id == id);
    let mut above = find(owner);
    // A scene's parents never loop; the bound keeps a broken one finite.
    for _ in 0..objects.len() {
        let Some(object) = above else {
            return false;
        };
        for part in &object.components {
            if let Component::UiCanvas(canvas) = &part.kind {
                return canvas.world.is_some();
            }
        }
        above = object.parent.as_deref().and_then(find);
    }
    false
}

/// `actions` is the project's map, or none while the game runs, when the
/// action is shown and not chosen.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    value: &mut UiOnScreenControl,
    owner: &str,
    objects: &[ObjectNode],
    actions: Option<&ActionMap>,
) {
    selection(
        ui,
        Text::UiOnScreenKind,
        &mut value.control,
        &[
            (UiOnScreenKind::Stick, Text::UiOnScreenStick),
            (UiOnScreenKind::Button, Text::UiOnScreenButton),
        ],
    );
    let stick = value.control == UiOnScreenKind::Stick;
    match actions {
        Some(actions) => action_field(ui, &mut value.action, stick, actions),
        None => ui_kit::property_row(ui, Text::UiOnScreenAction.plain(), |ui| {
            ui.add(egui::Label::new(&value.action).truncate())
                .on_hover_text(Text::UiOnScreenActionHint.plain());
        }),
    }
    let problem = if in_world(owner, objects) {
        Some(Text::UiOnScreenWorld)
    } else if value.action.is_empty() {
        Some(Text::UiOnScreenNoAction)
    } else if actions.is_some_and(|actions| {
        !actions
            .get(&value.action)
            .is_some_and(|action| accepts(&action.kind, stick))
    }) {
        Some(Text::UiOnScreenWrongAction)
    } else {
        None
    };
    if let Some(problem) = problem {
        ui.label(egui::RichText::new(problem.plain()).color(ui.visuals().warn_fg_color))
            .on_hover_text(Text::UiOnScreenActionHint.plain());
    }
    color(ui, Text::UiColor, &mut value.color);
    ui_kit::with_row_tip(ui, Some(Text::UiActiveColorHint.plain()), |ui| {
        color(ui, Text::UiActiveColor, &mut value.active_color);
    });
    flag(
        ui,
        Text::UiTouchOnly,
        Text::UiTouchOnlyHint,
        &mut value.touch_only,
    );
}

/// The Input Actions that fit the control, by their labels.
fn action_field(ui: &mut egui::Ui, value: &mut String, stick: bool, actions: &ActionMap) {
    let name = |id: &str| {
        actions
            .get(id)
            .and_then(|action| action.label.clone())
            .unwrap_or_else(|| id.to_owned())
    };
    ui_kit::property_row_with_label(ui, Text::UiOnScreenAction.plain(), |ui, label_id| {
        let salt = Text::UiOnScreenAction.plain();
        let focus = ComboFocus::capture(ui, salt);
        let shown = if value.is_empty() {
            Text::CameraLookNone.plain().to_owned()
        } else {
            name(value)
        };
        let mut chosen = None;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(value.is_empty(), Text::CameraLookNone.plain())
                    .clicked()
                {
                    chosen = Some(String::new());
                }
                for (id, _) in actions
                    .iter()
                    .filter(|(_, action)| accepts(&action.kind, stick))
                {
                    if ui
                        .selectable_label(value == id, name(id))
                        .on_hover_text(id)
                        .clicked()
                    {
                        chosen = Some(id.clone());
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(Text::UiOnScreenActionHint.plain());
        focus.restore(ui, &response, chosen.is_some());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::UiOnScreenAction, response.id);
        if let Some(chosen) = chosen.filter(|chosen| chosen != value) {
            *value = chosen;
            component_field::note(ui, Text::UiOnScreenAction);
        }
    });
}
