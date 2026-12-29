//! Which kind of device the player last used. The input accumulator decides
//! it from physical events, and each tick's frame carries the answer, so a
//! recorded run replays the same switches.
use serde::{Deserialize, Serialize};

use super::{GamepadAxis, GamepadStick, PhysicalInput};

/// The frame entry that carries the device in use. It is written only while
/// that is not the keyboard: a frame without it means Keyboard and Mouse, as every
/// frame recorded before this entry existed does.
pub const DEVICE_ID: &str = "$device";

/// How far the mouse has to end up from where it was, in pixels, within
/// [`DEVICE_MOUSE_TICKS`] to count as use. A bump or a jitter stays under it.
pub const DEVICE_MOUSE_PIXELS: f64 = 24.0;

/// How many ticks one stretch of mouse movement is measured over: half a
/// second at 60 ticks a second.
pub const DEVICE_MOUSE_TICKS: u8 = 30;

/// How far the wheel has to turn within the same stretch, in notches.
pub const DEVICE_SCROLL_LINES: f64 = 0.5;

/// The least a stick or trigger has to be pushed, from 0 to 1, whatever the
/// project's dead zone is. A larger dead zone replaces it.
pub const DEVICE_AXIS_MINIMUM: f32 = 0.15;

/// The kind of device a player uses.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputDevice {
    /// The keyboard and the mouse, which count as one device.
    #[default]
    Keyboard,
    Gamepad,
    /// A finger on a touch screen, on the game or on a Canvas.
    Touch,
}

impl InputDevice {
    /// The name scripts see.
    pub fn id(self) -> &'static str {
        match self {
            Self::Keyboard => "keyboard",
            Self::Gamepad => "gamepad",
            Self::Touch => "touch",
        }
    }
}

/// How far a stick or trigger is pushed, from an axis event on it. `axes`
/// already holds the event's value. A trigger that rests at -1 is not pushed.
fn pushed(axis: GamepadAxis, axes: &[f32]) -> f32 {
    match GamepadStick::of(axis) {
        Some(stick) => {
            let (x, y) = stick.axes();
            axes[x as usize].hypot(axes[y as usize])
        }
        None => axes[axis as usize],
    }
}

/// Decides the device in use from physical events.
#[derive(Clone, Debug, Default)]
pub(super) struct DeviceTracker {
    device: InputDevice,
    travel: [f64; 2],
    scroll: f64,
    /// Ticks left in the current stretch of mouse movement; 0 is none.
    ticks: u8,
}

impl DeviceTracker {
    pub(super) fn device(&self) -> InputDevice {
        self.device
    }

    fn select(&mut self, device: InputDevice) {
        *self = Self {
            device,
            ..Self::default()
        };
    }

    /// A key, mouse button or pad button went down.
    pub(super) fn press(&mut self, input: PhysicalInput) {
        self.select(match input {
            PhysicalInput::Key(_) | PhysicalInput::Mouse(_) => InputDevice::Keyboard,
            PhysicalInput::Gamepad(_) => InputDevice::Gamepad,
        });
    }

    /// A finger touched the screen or moved on it.
    pub(super) fn touch(&mut self) {
        self.select(InputDevice::Touch);
    }

    /// The mouse moved by `[x, y]` pixels and the wheel by `scroll` notches.
    pub(super) fn mouse(&mut self, [x, y]: [f64; 2], scroll: f64) {
        if self.device == InputDevice::Keyboard
            || !(x.is_finite() && y.is_finite() && scroll.is_finite())
            || (x == 0.0 && y == 0.0 && scroll == 0.0)
        {
            return;
        }
        if self.ticks == 0 {
            self.ticks = DEVICE_MOUSE_TICKS;
        }
        self.travel[0] += x;
        self.travel[1] += y;
        self.scroll += scroll;
        if self.travel[0].hypot(self.travel[1]) >= DEVICE_MOUSE_PIXELS
            || self.scroll.abs() >= DEVICE_SCROLL_LINES
        {
            self.select(InputDevice::Keyboard);
        }
    }

    /// A stick or trigger moved.
    pub(super) fn axis(&mut self, axis: GamepadAxis, axes: &[f32], dead_zone: f32) {
        if pushed(axis, axes) > dead_zone.max(DEVICE_AXIS_MINIMUM) {
            self.select(InputDevice::Gamepad);
        }
    }

    /// A tick passed: a stretch of mouse movement that never reached the
    /// threshold is forgotten when its ticks run out.
    pub(super) fn tick(&mut self) {
        if self.ticks > 0 {
            self.ticks -= 1;
            if self.ticks == 0 {
                self.select(self.device);
            }
        }
    }
}

/// Input that Canvas controls took before Input Actions could see it. It
/// still says which device the player uses, and does nothing else.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MenuInput {
    /// A key or mouse button went down, or the wheel turned.
    pub keyboard: bool,
    /// A pad button went down.
    pub pad_button: bool,
    /// The furthest a stick or trigger was pushed, from 0 to 1.
    pub pad_axis: f32,
}

impl MenuInput {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Add what an older frame that was not delivered held.
    pub fn absorb(&mut self, old: Self) {
        self.keyboard |= old.keyboard;
        self.pad_button |= old.pad_button;
        self.pad_axis = self.pad_axis.max(old.pad_axis);
    }
}

impl DeviceTracker {
    pub(super) fn menu(&mut self, menu: MenuInput, dead_zone: f32) {
        if menu.keyboard {
            self.select(InputDevice::Keyboard);
        }
        if menu.pad_button || menu.pad_axis > dead_zone.max(DEVICE_AXIS_MINIMUM) {
            self.select(InputDevice::Gamepad);
        }
    }
}
