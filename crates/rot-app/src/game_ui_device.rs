//! Which device a player drives a Canvas with. Navigation removes the keys,
//! clicks and pad events its controls use before Input Actions see them;
//! this notes that they happened, so the device in use follows a player
//! through a menu as it does in the game.
use rot_scene::input::{GamepadAxis, GamepadEvent, GamepadFrame, MenuInput};

use crate::egui;

fn note_id() -> egui::Id {
    egui::Id::unique("rot-game-ui-menu-input")
}

/// What the player did before a Canvas took its share of it.
pub(crate) struct Before {
    keyboard: usize,
    pad: Vec<GamepadEvent>,
}

/// Key and mouse button presses, and wheel turns, in the input now.
fn keyboard_uses(ctx: &egui::Context) -> usize {
    ctx.input(|input| {
        let used = |event: &&egui::Event| {
            matches!(
                event,
                egui::Event::Key {
                    pressed: true,
                    repeat: false,
                    ..
                } | egui::Event::PointerButton { pressed: true, .. }
                    | egui::Event::MouseWheel { .. }
            )
        };
        input.events.iter().filter(used).count()
    })
}

impl Before {
    pub(crate) fn new(ctx: &egui::Context, pad: Option<&GamepadFrame>) -> Self {
        Self {
            keyboard: keyboard_uses(ctx),
            pad: pad.map_or_else(Vec::new, |pad| pad.events.clone()),
        }
    }

    /// Note what is gone, for this frame's [`take`].
    pub(crate) fn note(self, ctx: &egui::Context, pad: Option<&GamepadFrame>) {
        let mut menu = MenuInput {
            keyboard: keyboard_uses(ctx) < self.keyboard,
            ..MenuInput::default()
        };
        let mut left = pad
            .map_or(&[][..], |pad| pad.events.as_slice())
            .iter()
            .peekable();
        for event in &self.pad {
            if left.next_if(|kept| *kept == event).is_some() {
                continue;
            }
            match *event {
                GamepadEvent::Button(_, pressed) => menu.pad_button |= pressed,
                // A trigger may report -1 at rest.
                GamepadEvent::Axis(GamepadAxis::LeftTrigger | GamepadAxis::RightTrigger, value) => {
                    menu.pad_axis = menu.pad_axis.max(value)
                }
                GamepadEvent::Axis(_, value) => menu.pad_axis = menu.pad_axis.max(value.abs()),
            }
        }
        if !menu.is_empty() {
            let frame = ctx.cumulative_frame_nr();
            ctx.data_mut(|data| data.insert_temp(note_id(), (frame, menu)));
        }
    }
}

/// Note a click or wheel turn a Canvas in the world took.
pub(crate) fn note_keyboard(ctx: &egui::Context) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| {
        let (at, menu) = data.get_temp_mut_or_default::<(u64, MenuInput)>(note_id());
        if *at != frame {
            *menu = MenuInput::default();
        }
        *at = frame;
        menu.keyboard = true;
    });
}

/// What Canvas controls took this frame. It is given out once.
pub(crate) fn take(ctx: &egui::Context) -> MenuInput {
    ctx.data_mut(|data| data.remove_temp::<(u64, MenuInput)>(note_id()))
        .filter(|(frame, _)| ctx.cumulative_frame_nr() <= frame + 1)
        .map_or_else(MenuInput::default, |(_, menu)| menu)
}

#[cfg(test)]
#[path = "game_ui_device_tests.rs"]
mod tests;
