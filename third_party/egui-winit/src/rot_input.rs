//! Rot's native input side channel. Standard egui events and modifiers stay intact.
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
