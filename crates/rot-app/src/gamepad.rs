//! Shared desktop gamepad reader. The action accumulator applies the project
//! dead zone so the native backend uses only the D-pad compatibility filter.
use std::collections::VecDeque;

use gilrs::{
    ev::filter::{axis_dpad_to_button, Filter},
    Axis, Button, EventType, GamepadId, Gilrs, GilrsBuilder,
};
use rot_scene::input::{GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame};

#[derive(Default)]
pub struct Gamepads {
    backend: Option<Gilrs>,
    initialized: bool,
    connected: VecDeque<GamepadId>,
}

impl Gamepads {
    pub fn poll(&mut self) -> GamepadFrame {
        if !self.initialized {
            self.initialized = true;
            self.backend = match GilrsBuilder::new()
                .with_default_filters(false)
                .with_force_feedback(false)
                .set_update_state(false)
                .build()
            {
                Ok(backend) => {
                    self.connected.extend(backend.gamepads().map(|(id, _)| id));
                    Some(backend)
                }
                Err(error) => {
                    log::debug!("Gamepad input unavailable: {error}");
                    None
                }
            };
        }
        let Some(backend) = &mut self.backend else {
            return GamepadFrame::default();
        };
        let mut update = GamepadFrame::default();
        while let Some(event) = backend
            .next_event()
            .filter_ev(&axis_dpad_to_button, backend)
        {
            backend.update(&event);
            let active = self.connected.front().copied();
            match event.event {
                EventType::Disconnected => self.connected.retain(|&id| id != event.id),
                EventType::Connected => {
                    if !self.connected.contains(&event.id) {
                        self.connected.push_back(event.id);
                    }
                }
                event_type if active == Some(event.id) => {
                    if let Some(event) = convert(event_type) {
                        update.events.push(event);
                    }
                }
                _ => {}
            }
            if self.connected.front().copied() != active {
                update.device_changed = true;
                update.events.clear();
            }
        }
        backend.inc();
        update.connected = !self.connected.is_empty();
        update
    }
}

fn convert(event: EventType) -> Option<GamepadEvent> {
    match event {
        EventType::ButtonPressed(button, _) => button_event(button, true),
        EventType::ButtonReleased(button, _) => button_event(button, false),
        EventType::ButtonChanged(Button::LeftTrigger2, value, _) => {
            Some(GamepadEvent::Axis(GamepadAxis::LeftTrigger, value))
        }
        EventType::ButtonChanged(Button::RightTrigger2, value, _) => {
            Some(GamepadEvent::Axis(GamepadAxis::RightTrigger, value))
        }
        EventType::AxisChanged(axis, value, _) => axis_event(axis, value),
        _ => None,
    }
}

fn button_event(button: Button, pressed: bool) -> Option<GamepadEvent> {
    let button = match button {
        Button::South => GamepadButton::South,
        Button::East => GamepadButton::East,
        Button::West => GamepadButton::West,
        Button::North => GamepadButton::North,
        Button::LeftTrigger => GamepadButton::LeftShoulder,
        Button::RightTrigger => GamepadButton::RightShoulder,
        Button::LeftThumb => GamepadButton::LeftStick,
        Button::RightThumb => GamepadButton::RightStick,
        Button::Start => GamepadButton::Start,
        Button::Select => GamepadButton::Select,
        Button::DPadUp => GamepadButton::DpadUp,
        Button::DPadDown => GamepadButton::DpadDown,
        Button::DPadLeft => GamepadButton::DpadLeft,
        Button::DPadRight => GamepadButton::DpadRight,
        _ => return None,
    };
    Some(GamepadEvent::Button(button, pressed))
}

fn axis_event(axis: Axis, value: f32) -> Option<GamepadEvent> {
    let (axis, value) = match axis {
        Axis::LeftStickX => (GamepadAxis::LeftX, value),
        Axis::LeftStickY => (GamepadAxis::LeftY, -value),
        Axis::RightStickX => (GamepadAxis::RightX, value),
        Axis::RightStickY => (GamepadAxis::RightY, -value),
        Axis::LeftZ => (GamepadAxis::LeftTrigger, value.max(0.0)),
        Axis::RightZ => (GamepadAxis::RightTrigger, value.max(0.0)),
        _ => return None,
    };
    Some(GamepadEvent::Axis(axis, value))
}
