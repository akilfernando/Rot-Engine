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
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            gamepad_dead_zone: 0.15,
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
#[derive(Clone, Debug, Default)]
pub struct GamepadFrame {
    pub connected: bool,
    pub device_changed: bool,
    pub events: Vec<GamepadEvent>,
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
