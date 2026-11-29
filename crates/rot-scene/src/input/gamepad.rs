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
