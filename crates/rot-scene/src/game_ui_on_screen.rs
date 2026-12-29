//! On-Screen Control: a stick or a button on the Canvas that feeds an Input
//! Action, for a finger on a touch screen or the mouse.
use serde::{Deserialize, Serialize};

use super::{is_false, valid_color};
use crate::input::InputDevice;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiOnScreenKind {
    /// A round pad with a knob that follows the finger.
    #[default]
    Stick,
    /// A round button held while the finger is down.
    Button,
}

/// Its Rect Transform is its size and place: the control is the largest
/// circle that fits in the middle of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiOnScreenControl {
    pub control: UiOnScreenKind,
    /// The Input Action's ID; empty for none.
    pub action: String,
    /// The disc; drawn over an Image on the same object. Transparent for
    /// none.
    pub color: [f32; 4],
    /// A stick's knob, or a button's disc while it is held.
    pub active_color: [f32; 4],
    /// Shown and working only while touch is the device in use.
    #[serde(skip_serializing_if = "is_false")]
    pub touch_only: bool,
}

impl Default for UiOnScreenControl {
    fn default() -> Self {
        Self {
            control: UiOnScreenKind::Stick,
            action: String::new(),
            color: [1.0, 1.0, 1.0, 0.25],
            active_color: [1.0, 1.0, 1.0, 0.5],
            touch_only: false,
        }
    }
}

impl UiOnScreenControl {
    /// A stick knob's size as a share of the disc.
    pub const KNOB: f32 = 0.4;

    pub fn is_valid(&self) -> bool {
        (self.action.is_empty() || crate::validate_id(&self.action).is_ok())
            && valid_color(self.color)
            && valid_color(self.active_color)
    }

    /// Whether it shows and works while the player uses `device`; `None`
    /// is a Canvas that no game runs.
    pub fn shows(&self, device: Option<InputDevice>) -> bool {
        !self.touch_only || device.is_none_or(|device| device == InputDevice::Touch)
    }
}
