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
    /// The playing rumble; dropping it stops it.
    effect: Option<gilrs::ff::Effect>,
    rumble: crate::RumbleControl,
}

/// Set `ROT_GAMEPAD_RUMBLE=off` to keep rumble away from every controller.
fn rumble_allowed() -> bool {
    std::env::var_os("ROT_GAMEPAD_RUMBLE").is_none_or(|value| value != "off")
}

impl Gamepads {
    /// Play or stop what the runtime asked for.
    pub fn rumble(
        &mut self,
        (command, moment): (rot_scene::input::RumbleCommand, Option<crate::RumbleStop>),
    ) {
        let mut control = std::mem::take(&mut self.rumble);
        match moment {
            Some(moment) => control.stop_for(moment, self),
            None => control.command(command, self),
        }
        self.rumble = control;
    }

    pub fn stop_rumble(&mut self, moment: crate::RumbleStop) {
        let mut control = std::mem::take(&mut self.rumble);
        control.stop_for(moment, self);
        self.rumble = control;
    }

    pub fn advance_rumble(&mut self, elapsed: std::time::Duration) {
        let mut control = std::mem::take(&mut self.rumble);
        control.advance(elapsed, self);
        self.rumble = control;
    }

    pub fn poll(&mut self) -> GamepadFrame {
        if !self.initialized {
            self.initialized = true;
            self.backend = match GilrsBuilder::new()
                .with_default_filters(false)
                .with_force_feedback(rumble_allowed())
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
                // A rumble belongs to the controller that was first.
                self.effect = None;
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

impl crate::RumbleOutput for Gamepads {
    /// Fails soft: without a controller that rumbles, nothing happens.
    fn play(&mut self, rumble: rot_scene::input::Rumble) -> bool {
        use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder, Repeat, Replay, Ticks};
        self.effect = None;
        if !rumble_allowed() {
            return false;
        }
        let (Some(backend), Some(&id)) = (&mut self.backend, self.connected.front()) else {
            return false;
        };
        if !backend.gamepad(id).is_ff_supported() {
            return false;
        }
        let length = Ticks::from_ms((rumble.seconds * 1000.0).round() as u32);
        let motor = |kind| BaseEffect {
            kind,
            scheduling: Replay {
                play_for: length,
                ..Default::default()
            },
            envelope: Default::default(),
        };
        let magnitude = |strength: f32| (strength.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let effect = EffectBuilder::new()
            .add_effect(motor(BaseEffectType::Strong {
                magnitude: magnitude(rumble.low),
            }))
            .add_effect(motor(BaseEffectType::Weak {
                magnitude: magnitude(rumble.high),
            }))
            .repeat(Repeat::For(length))
            .gamepads(&[id])
            .finish(backend);
        match effect.and_then(|effect| effect.play().map(|()| effect)) {
            Ok(effect) => {
                self.effect = Some(effect);
                true
            }
            Err(error) => {
                log::debug!("Gamepad rumble unavailable: {error}");
                false
            }
        }
    }

    fn stop(&mut self) {
        if let Some(effect) = self.effect.take() {
            let _ = effect.stop();
        }
    }
}
