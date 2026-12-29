use serde::{Deserialize, Serialize};

use crate::SceneError;

macro_rules! controls {
    ($name:ident { $($variant:ident: $wire:literal => $label:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
        #[repr(u8)]
        pub enum $name {
            $(#[serde(rename = $wire)] $variant,)+
        }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub fn id(self) -> &'static str { match self { $(Self::$variant => $wire,)+ } }
            pub fn label(self) -> &'static str { match self { $(Self::$variant => $label,)+ } }
        }
    };
}

controls!(GamepadButton {
    South: "south" => "South",
    East: "east" => "East",
    West: "west" => "West",
    North: "north" => "North",
    LeftShoulder: "left_shoulder" => "Left Shoulder",
    RightShoulder: "right_shoulder" => "Right Shoulder",
    LeftStick: "left_stick" => "Left Stick Click",
    RightStick: "right_stick" => "Right Stick Click",
    Start: "start" => "Start",
    Select: "select" => "Select",
    DpadUp: "dpad_up" => "D-Pad Up",
    DpadDown: "dpad_down" => "D-Pad Down",
    DpadLeft: "dpad_left" => "D-Pad Left",
    DpadRight: "dpad_right" => "D-Pad Right",
});

controls!(GamepadAxis {
    LeftX: "left_x" => "Left Stick X",
    LeftY: "left_y" => "Left Stick Y",
    RightX: "right_x" => "Right Stick X",
    RightY: "right_y" => "Right Stick Y",
    LeftTrigger: "left_trigger" => "Left Trigger",
    RightTrigger: "right_trigger" => "Right Trigger",
});

controls!(GamepadStick {
    Left: "left" => "Left Stick",
    Right: "right" => "Right Stick",
});

impl GamepadStick {
    /// The stick's horizontal and vertical axes.
    pub fn axes(self) -> (GamepadAxis, GamepadAxis) {
        match self {
            Self::Left => (GamepadAxis::LeftX, GamepadAxis::LeftY),
            Self::Right => (GamepadAxis::RightX, GamepadAxis::RightY),
        }
    }

    /// The stick an axis belongs to; triggers belong to none.
    pub fn of(axis: GamepadAxis) -> Option<Self> {
        match axis {
            GamepadAxis::LeftX | GamepadAxis::LeftY => Some(Self::Left),
            GamepadAxis::RightX | GamepadAxis::RightY => Some(Self::Right),
            GamepadAxis::LeftTrigger | GamepadAxis::RightTrigger => None,
        }
    }
}

pub(super) const AXES: usize = GamepadAxis::ALL.len();
pub const AXIS_CAPTURE_THRESHOLD: f32 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputSettings {
    pub gamepad_dead_zone: f32,
    /// The names prompts use for gamepad buttons.
    #[serde(skip_serializing_if = "super::GamepadLabels::is_default")]
    pub gamepad_labels: super::GamepadLabels,
    /// The first finger on a touch screen is also the mouse.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub touch_as_mouse: bool,
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            gamepad_dead_zone: 0.15,
            gamepad_labels: super::GamepadLabels::Neutral,
            touch_as_mouse: true,
        }
    }
}

impl InputSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(self) -> Result<(), SceneError> {
        if !(0.0..=1.0).contains(&self.gamepad_dead_zone) {
            return Err(SceneError::Invalid(
                "Gamepad dead zone must be between 0 and 1.".into(),
            ));
        }
        Ok(())
    }

    /// Apply the dead zone to a stick as a circle: inside it the stick is
    /// centred, and outside it the length rises from 0 to 1 at full push in
    /// the stick's own direction. The result is never longer than 1.
    pub fn normalize_stick(self, x: f32, y: f32) -> [f32; 2] {
        let length = x.hypot(y);
        if !length.is_finite() || length <= self.gamepad_dead_zone || self.gamepad_dead_zone >= 1.0
        {
            return [0.0, 0.0];
        }
        let scaled =
            (length.min(1.0) - self.gamepad_dead_zone) / (1.0 - self.gamepad_dead_zone) / length;
        [x * scaled, y * scaled]
    }

    pub fn normalize(self, raw: f32) -> f32 {
        let magnitude = raw.abs().min(1.0);
        if !raw.is_finite() || magnitude <= self.gamepad_dead_zone {
            return 0.0;
        }
        raw.signum() * (magnitude - self.gamepad_dead_zone) / (1.0 - self.gamepad_dead_zone)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GamepadEvent {
    Button(GamepadButton, bool),
    Axis(GamepadAxis, f32),
}

/// Polled state of the first connected pad. A change of physical device
/// clears only pad controls before accepting further events.
///
/// `slots` carry every pad by its slot (see [`super::PadSlots`]). The
/// first pad's events are in `events` only, and its slot reads them from
/// there after its own `events`, so whatever Canvas navigation removes
/// from `events` never reaches that slot either.
#[derive(Clone, Debug, Default)]
pub struct GamepadFrame {
    pub connected: bool,
    pub device_changed: bool,
    pub events: Vec<GamepadEvent>,
    /// The slot of the pad that `events` come from.
    pub first_slot: Option<usize>,
    pub slots: [PadSlotFrame; super::MAX_GAMEPADS],
}

/// One gamepad slot in a polled frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadSlotFrame {
    pub connected: bool,
    /// A pad took or left the slot since the last frame.
    pub changed: bool,
    pub events: Vec<GamepadEvent>,
}

impl GamepadFrame {
    /// Whether the frame changes anything a reader keeps.
    pub fn has_changes(&self) -> bool {
        self.device_changed
            || !self.events.is_empty()
            || self
                .slots
                .iter()
                .any(|slot| slot.changed || !slot.events.is_empty())
    }

    /// Whether a button went down or up, or a pad came or went.
    pub fn has_button_changes(&self) -> bool {
        let button = |events: &[GamepadEvent]| {
            events
                .iter()
                .any(|event| matches!(event, GamepadEvent::Button(..)))
        };
        self.device_changed
            || button(&self.events)
            || self
                .slots
                .iter()
                .any(|slot| slot.changed || button(&slot.events))
    }

    /// Put the events of an older frame that was not delivered in front of
    /// this one's, dropping those of a pad that has since gone.
    pub fn absorb_older(&mut self, mut old: GamepadFrame) {
        if self.device_changed {
            // The old first pad's events still belong to its slot.
            if let Some(slot) = old.first_slot {
                let mut events = std::mem::take(&mut old.slots[slot].events);
                events.append(&mut old.events);
                old.slots[slot].events = events;
            }
        } else {
            old.events.append(&mut self.events);
            self.events = old.events;
            self.device_changed = old.device_changed;
        }
        for (new, old) in self.slots.iter_mut().zip(old.slots) {
            if !new.changed {
                let mut events = old.events;
                events.append(&mut new.events);
                new.events = events;
                new.changed = old.changed;
            }
        }
    }

    /// Which slots hold a pad.
    pub fn slot_connections(&self) -> [bool; super::MAX_GAMEPADS] {
        std::array::from_fn(|slot| self.slots[slot].connected)
    }
}

/// A request to rumble the gamepad: the low-frequency (strong) and
/// high-frequency (weak) motor strengths from 0 to 1, and how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rumble {
    pub low: f32,
    pub high: f32,
    pub seconds: f32,
}

impl Rumble {
    /// The longest one request may last.
    pub const MAX_SECONDS: f32 = 5.0;

    pub fn new(low: f64, high: f64, seconds: f64) -> Result<Self, String> {
        for (name, value) in [("low", low), ("high", high)] {
            if !(0.0..=1.0).contains(&value) {
                return Err(format!("rumble {name} strength must be from 0 to 1"));
            }
        }
        if !(0.0..=f64::from(Self::MAX_SECONDS)).contains(&seconds) {
            return Err(format!(
                "rumble seconds must be from 0 to {}",
                Self::MAX_SECONDS
            ));
        }
        Ok(Self {
            low: low as f32,
            high: high as f32,
            seconds: seconds as f32,
        })
    }
}

/// What a script asked the gamepad to do this tick. Output only: nothing a
/// script reads depends on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RumbleCommand {
    Start(Rumble),
    Stop,
}
