use super::*;
use serde_json::json;

fn input() -> KeyEventAccumulator {
    let map = serde_json::from_value(json!({"jump": {"kind": {
        "type": "button", "keys": ["space"], "gamepad_buttons": ["south"]
    }}}))
    .unwrap();
    KeyEventAccumulator::new(map).unwrap()
}

fn pad(input: &mut KeyEventAccumulator, events: Vec<GamepadEvent>) {
    input.gamepad_frame(&GamepadFrame {
        connected: true,
        events,
        ..Default::default()
    });
}

/// An accumulator whose device in use is already the gamepad.
fn on_gamepad() -> KeyEventAccumulator {
    let mut input = input();
    tap_south(&mut input);
    assert_eq!(input.input_device(), InputDevice::Gamepad);
    input
}

fn tap_south(input: &mut KeyEventAccumulator) {
    pad(
        input,
        vec![
            GamepadEvent::Button(GamepadButton::South, true),
            GamepadEvent::Button(GamepadButton::South, false),
        ],
    );
}

fn after(change: impl FnOnce(&mut KeyEventAccumulator)) -> InputDevice {
    let mut input = on_gamepad();
    change(&mut input);
    input.input_device()
}

#[test]
fn buttons_select_their_device_and_a_connection_or_a_release_does_not() {
    let mut input = input();
    assert_eq!(input.input_device(), InputDevice::Keyboard);
    pad(&mut input, Vec::new());
    assert_eq!(
        input.input_device(),
        InputDevice::Keyboard,
        "a pad that only connects is not in use"
    );
    input.key_event(InputKey::Space, true);
    pad(
        &mut input,
        vec![GamepadEvent::Button(GamepadButton::South, true)],
    );
    assert_eq!(input.input_device(), InputDevice::Gamepad);
    // Letting go of a key, and the window repeating one that is held, are
    // not new use.
    input.key_event(InputKey::Space, true);
    input.key_event(InputKey::Space, false);
    assert_eq!(input.input_device(), InputDevice::Gamepad);
    // A key no action uses still says where the player's hands are.
    input.key_event(InputKey::K, true);
    assert_eq!(input.input_device(), InputDevice::Keyboard);
    let south = |pressed| vec![GamepadEvent::Button(GamepadButton::South, pressed)];
    pad(&mut input, south(false));
    assert_eq!(input.input_device(), InputDevice::Keyboard);
    pad(&mut input, south(true));
    input.key_event(InputKey::K, true);
    assert_eq!(input.input_device(), InputDevice::Gamepad, "K was held");
    input.physical_event(PhysicalInput::Mouse(MouseButton::Left), true);
    assert_eq!(input.input_device(), InputDevice::Keyboard);
}

#[test]
fn sticks_and_triggers_select_the_gamepad_only_past_the_dead_zone() {
    let push = |dead_zone: f32, events: Vec<GamepadEvent>| {
        let mut input = input();
        input.set_settings(InputSettings {
            gamepad_dead_zone: dead_zone,
            ..Default::default()
        });
        pad(&mut input, events);
        input.input_device()
    };
    use GamepadAxis::{LeftTrigger, LeftX, LeftY, RightX, RightY};
    let axis = |axis, value| GamepadEvent::Axis(axis, value);
    // The least push that counts is 0.15, also with no dead zone at all.
    for dead_zone in [0.0, 0.15] {
        for (events, device) in [
            (vec![axis(LeftX, 0.149)], InputDevice::Keyboard),
            (vec![axis(LeftX, -0.151)], InputDevice::Gamepad),
            (vec![axis(LeftTrigger, 0.149)], InputDevice::Keyboard),
            (vec![axis(LeftTrigger, 0.151)], InputDevice::Gamepad),
            // A trigger that reports -1 at rest is at rest.
            (vec![axis(LeftTrigger, -1.0)], InputDevice::Keyboard),
            // A stick is measured as a circle, one stick at a time.
            (
                vec![axis(LeftX, 0.12), axis(LeftY, 0.12)],
                InputDevice::Gamepad,
            ),
            (
                vec![axis(LeftX, 0.12), axis(RightY, 0.12)],
                InputDevice::Keyboard,
            ),
            (vec![axis(RightX, f32::NAN)], InputDevice::Keyboard),
        ] {
            assert_eq!(push(dead_zone, events.clone()), device, "{events:?}");
        }
    }
    // A larger dead zone, set for a worn stick, holds here too.
    assert_eq!(push(0.3, vec![axis(LeftX, 0.29)]), InputDevice::Keyboard);
    assert_eq!(push(0.3, vec![axis(LeftX, 0.31)]), InputDevice::Gamepad);
}

#[test]
fn a_bumped_mouse_keeps_the_gamepad_and_a_moved_one_does_not() {
    // One movement, just under and at the distance.
    assert_eq!(after(|i| i.mouse_motion(23.9, 0.0)), InputDevice::Gamepad);
    assert_eq!(after(|i| i.mouse_motion(0.0, 24.0)), InputDevice::Keyboard);
    // It adds up over a few ticks.
    let slide = |pixels: f64, ticks: usize| {
        after(|input| {
            for _ in 0..ticks {
                input.mouse_motion(pixels, 0.0);
                input.take_snapshot();
            }
        })
    };
    assert_eq!(slide(5.0, 5), InputDevice::Keyboard);
    // A slow creep is under the distance in every stretch of 30 ticks.
    assert_eq!(slide(0.79, 600), InputDevice::Gamepad);
    // Shaking on the spot ends up where it began.
    let shaken = after(|input| {
        for step in 0..600 {
            input.mouse_motion(if step % 2 == 0 { 9.0 } else { -9.0 }, 0.0);
            input.take_snapshot();
        }
    });
    assert_eq!(shaken, InputDevice::Gamepad);
    // The wheel.
    assert_eq!(after(|i| i.mouse_scroll(0.4)), InputDevice::Gamepad);
    assert_eq!(after(|i| i.mouse_scroll(-0.5)), InputDevice::Keyboard);
    // Movement from before the pad was used does not count after it.
    let restarted = after(|input| {
        input.mouse_motion(20.0, 0.0);
        tap_south(input);
        input.mouse_motion(20.0, 0.0);
    });
    assert_eq!(restarted, InputDevice::Gamepad);
}

#[test]
fn input_a_menu_took_still_says_which_device_is_in_use() {
    let menu = |input: &mut KeyEventAccumulator, menu| {
        input.native_frame(&NativeInputFrame {
            menu,
            ..Default::default()
        });
        input.input_device()
    };
    let mut input = input();
    let pad_axis = |pad_axis| MenuInput {
        pad_axis,
        ..Default::default()
    };
    assert_eq!(menu(&mut input, pad_axis(0.149)), InputDevice::Keyboard);
    assert_eq!(menu(&mut input, pad_axis(0.151)), InputDevice::Gamepad);
    let keyboard = MenuInput {
        keyboard: true,
        ..Default::default()
    };
    assert_eq!(menu(&mut input, keyboard), InputDevice::Keyboard);
    let button = MenuInput {
        pad_button: true,
        ..Default::default()
    };
    assert_eq!(menu(&mut input, button), InputDevice::Gamepad);
    let actions = input.take_snapshot();
    assert_eq!(actions.get("jump").map(ActionValue::is_neutral), Some(true));
}

#[test]
fn the_device_outlives_a_scene_change_and_a_lost_focus() {
    let mut input = on_gamepad();
    input.switch_scene(self::input());
    assert_eq!(input.input_device(), InputDevice::Gamepad);
    input.cancel();
    assert_eq!(input.input_device(), InputDevice::Gamepad);
    // A pad that is gone was still the last device used.
    input.gamepad_frame(&GamepadFrame::default());
    assert_eq!(input.input_device(), InputDevice::Gamepad);
}

#[test]
fn a_frame_carries_the_gamepad_and_nothing_for_the_keyboard() {
    let mut input = input();
    let map = input.map().clone();
    input.key_event(InputKey::Space, true);
    let keyboard = input.take_snapshot();
    assert!(!serde_json::to_string(&keyboard)
        .unwrap()
        .contains(DEVICE_ID));
    assert!(!keyboard.into_frame().0.contains_key(DEVICE_ID));

    tap_south(&mut input);
    let snapshot = input.take_snapshot();
    let written = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(
        written[DEVICE_ID],
        json!({"type": "device", "device": "gamepad"})
    );
    let read: ActionFrame = serde_json::from_value(written).unwrap();
    assert_eq!(read, snapshot.clone().into_frame());
    let validated = read.validate_against(&map).unwrap();
    assert_eq!(validated.input_device(), InputDevice::Gamepad);

    // Frames from before the entry existed mean Keyboard and Mouse.
    let old: ActionFrame = serde_json::from_value(json!({})).unwrap();
    let old = old.validate_against(&map).unwrap();
    assert_eq!(old.input_device(), InputDevice::Keyboard);
    // The entry holds a device and nothing else.
    for bad in [
        json!({"$device": {"type": "device", "device": "joystick"}}),
        json!({"$device": {"type": "device"}}),
        json!({"$device": {"type": "axis1d", "value": 1}}),
    ] {
        let refused = serde_json::from_value::<ActionFrame>(bad.clone())
            .map_err(|_| ())
            .and_then(|frame| frame.validate_against(&map).map_err(|_| ()));
        assert!(refused.is_err(), "{bad}");
    }
}
