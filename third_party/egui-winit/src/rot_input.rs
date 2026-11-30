//! Rot's native input side channel and per-viewport policies.
use std::sync::Arc;

use egui::{Context, Id, ViewportId};
use winit::keyboard::{KeyCode, PhysicalKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotModifierKey {
    LeftShift,
    RightShift,
    LeftCtrl,
    RightCtrl,
    LeftAlt,
    RightAlt,
}

impl RotModifierKey {
    pub(crate) fn from_winit(key: PhysicalKey) -> Option<Self> {
        match key {
            PhysicalKey::Code(KeyCode::ShiftLeft) => Some(Self::LeftShift),
            PhysicalKey::Code(KeyCode::ShiftRight) => Some(Self::RightShift),
            PhysicalKey::Code(KeyCode::ControlLeft) => Some(Self::LeftCtrl),
            PhysicalKey::Code(KeyCode::ControlRight) => Some(Self::RightCtrl),
            PhysicalKey::Code(KeyCode::AltLeft) => Some(Self::LeftAlt),
            PhysicalKey::Code(KeyCode::AltRight) => Some(Self::RightAlt),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RotModifierEvent {
    pub before_event: usize,
    pub key: RotModifierKey,
    pub pressed: bool,
}

fn modifiers_id(viewport: ViewportId) -> Id {
    viewport.0.with("rot-sides")
}

pub(crate) fn publish_modifiers(
    ctx: &Context,
    viewport: ViewportId,
    events: &mut Vec<RotModifierEvent>,
) {
    ctx.data_mut(|data| {
        let id = modifiers_id(viewport);
        if events.is_empty() {
            data.remove::<Arc<[RotModifierEvent]>>(id);
        } else {
            data.insert_temp(id, Arc::<[RotModifierEvent]>::from(events.as_slice()));
            events.clear();
        }
    });
}

pub fn rot_modifier_events(ctx: &Context) -> Arc<[RotModifierEvent]> {
    let id = modifiers_id(ctx.viewport_id());
    ctx.data(|data| data.get_temp(id))
        .unwrap_or_default()
}

/// Sustain raw motion without absolute pointer events, and honor native
/// visibility while a game owns the pointer. The host applies actual OS grabs.
pub fn rot_set_game_cursor(ctx: &Context, locked: bool, hidden: bool) {
    let id = ctx.viewport_id().0.with("rot-game-cursor");
    ctx.data_mut(|data| {
        if locked || hidden {
            data.insert_temp(id, (locked, hidden));
        } else {
            data.remove::<(bool, bool)>(id);
        }
    });
}

pub(crate) fn game_cursor(ctx: &Context, viewport: ViewportId) -> (bool, bool) {
    ctx.data(|data| data.get_temp(viewport.0.with("rot-game-cursor")))
        .unwrap_or_default()
}

/// Route the platform copy, cut and paste chords to the host's key bindings
/// in this viewport. A focused text edit always keeps the native clipboard.
pub fn rot_set_clipboard_key_routing(ctx: &Context, enabled: bool) {
    let id = ctx.viewport_id().0.with("rot-clipboard-keys");
    ctx.data_mut(|data| {
        if enabled {
            data.insert_temp(id, true);
        } else {
            data.remove::<bool>(id);
        }
    });
}

pub(crate) fn hosts_clipboard_chord(
    ctx: &Context,
    viewport: ViewportId,
    modifiers: egui::Modifiers,
    key: egui::Key,
) -> bool {
    modifiers.command_only()
        && matches!(key, egui::Key::C | egui::Key::X | egui::Key::V)
        && ctx.data(|data| {
            data.get_temp(viewport.0.with("rot-clipboard-keys"))
                .unwrap_or(false)
        })
        && !ctx.text_edit_focused()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, OutputCommand, RawInput, TextEdit};

    #[test]
    fn clipboard_chord_routing_preserves_text_and_dedicated_keys() {
        let ctx = Context::default();
        let root = ViewportId::ROOT;
        let other = ViewportId(Id::unique("other"));
        let modifiers = Modifiers::CTRL | Modifiers::COMMAND;
        let routed = |viewport, key| hosts_clipboard_chord(&ctx, viewport, modifiers, key);

        for key in [Key::C, Key::X, Key::V] {
            assert!(!routed(root, key));
        }
        rot_set_clipboard_key_routing(&ctx, true);
        for key in [Key::C, Key::X, Key::V] {
            assert!(routed(root, key));
            assert!(!routed(other, key));
        }
        for key in [Key::Copy, Key::Cut, Key::Paste, Key::Insert, Key::Delete] {
            assert!(!routed(root, key));
        }

        let mut value = String::new();
        let id = Id::unique("clipboard-text");
        let show_text = |ui: &mut egui::Ui, value: &mut String| {
            ui.add(TextEdit::singleline(value).id(id)).request_focus();
        };
        ctx.run_ui(RawInput::default(), |ui| show_text(ui, &mut value))
            .textures_delta
            .clear();
        assert!(ctx.text_edit_focused());
        for key in [Key::C, Key::X, Key::V] {
            assert!(!routed(root, key));
        }
        let mut output = ctx.run_ui(
            RawInput {
                events: vec![
                    Event::Paste("local text".into()),
                    Event::Key {
                        key: Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    },
                    Event::Copy,
                    Event::Cut,
                ],
                ..Default::default()
            },
            |ui| show_text(ui, &mut value),
        );
        output.textures_delta.clear();
        assert!(value.is_empty());
        assert_eq!(
            output.platform_output.commands.iter()
                .filter(|command| matches!(command, OutputCommand::CopyText(text) if text == "local text"))
                .count(),
            2
        );

        ctx.memory_mut(|memory| memory.surrender_focus(id));
        assert!(routed(root, Key::V));
        rot_set_clipboard_key_routing(&ctx, false);
        assert!(!routed(root, Key::V));
    }
}
