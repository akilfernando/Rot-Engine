//! On-Screen Controls as one more source of an Input Action.
use super::*;
use serde_json::json;

fn input() -> KeyEventAccumulator {
    let mut input = KeyEventAccumulator::new(
        serde_json::from_value(json!({
            "jump": {"kind": {"type":"button","keys":["space"],"gamepad_buttons":["south"]}},
            "move": {"kind": {"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],
                "stick":"left"}},
            "steer": {"kind": {"type":"axis1d","negative":["a"],"positive":["d"],
                "gamepad":"left_x"}},
            "step": {"kind": {"type":"axis1d","negative":["q"],"positive":["e"]}}
        }))
        .unwrap(),
    )
    .unwrap();
    input.set_settings(InputSettings {
        gamepad_dead_zone: 0.0,
        ..Default::default()
    });
    input
}

fn send(input: &mut KeyEventAccumulator, on_screen: Vec<OnScreenEvent>) {
    input.native_frame(&NativeInputFrame {
        on_screen,
        ..Default::default()
    });
}

fn down(control: &str, action: &str, value: OnScreenValue) -> OnScreenEvent {
    OnScreenEvent::Down {
        control: control.into(),
        action: action.into(),
        value,
    }
}

fn up(control: &str) -> OnScreenEvent {
    OnScreenEvent::Up {
        control: control.into(),
    }
}

/// One tick, checked against the map as a recording of it would be.
fn tick(input: &mut KeyEventAccumulator) -> ValidatedActionFrame {
    let map = input.map().clone();
    let frame = input.take_snapshot();
    let text = serde_json::to_string(&frame.clone().into_frame()).unwrap();
    let read: ActionFrame = serde_json::from_str(&text).unwrap();
    let again = read.validate_against(&map).unwrap();
    for id in map.keys() {
        assert_eq!(again.get(id), frame.get(id), "{text}");
    }
    frame
}

fn button(frame: &ValidatedActionFrame) -> (bool, bool, bool) {
    match frame.get("jump") {
        Some(ActionValue::Button(state)) => (state.held, state.pressed, state.released),
        other => panic!("{other:?}"),
    }
}

fn axis2d(frame: &ValidatedActionFrame) -> [f64; 2] {
    match frame.get("move") {
        Some(ActionValue::Axis2d { x, y }) => [*x, *y],
        other => panic!("{other:?}"),
    }
}

fn axis1d(frame: &ValidatedActionFrame, id: &str) -> f64 {
    match frame.get(id) {
        Some(ActionValue::Axis1d { value }) => *value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_button_presses_once_however_many_sources_hold_the_action() {
    let mut input = input();
    send(&mut input, vec![down("a", "jump", OnScreenValue::Button)]);
    assert_eq!(button(&tick(&mut input)), (true, true, false));
    // The key and a second button join, and the first lets go: still held.
    input.key_event(InputKey::Space, true);
    send(
        &mut input,
        vec![down("b", "jump", OnScreenValue::Button), up("a")],
    );
    assert_eq!(button(&tick(&mut input)), (true, false, false));
    send(&mut input, vec![up("b")]);
    assert_eq!(button(&tick(&mut input)), (true, false, false));
    input.key_event(InputKey::Space, false);
    assert_eq!(button(&tick(&mut input)), (false, false, true));
    // The key goes first this time.
    input.key_event(InputKey::Space, true);
    send(&mut input, vec![down("a", "jump", OnScreenValue::Button)]);
    tick(&mut input);
    input.key_event(InputKey::Space, false);
    assert_eq!(button(&tick(&mut input)), (true, false, false));
    send(&mut input, vec![up("a")]);
    assert_eq!(button(&tick(&mut input)), (false, false, true));
    // A tap within one tick is heard.
    send(
        &mut input,
        vec![down("a", "jump", OnScreenValue::Button), up("a")],
    );
    assert_eq!(button(&tick(&mut input)), (false, true, true));
}

#[test]
fn a_stick_adds_to_the_keys_and_the_gamepad_up_to_the_whole_way() {
    let mut input = input();
    send(
        &mut input,
        vec![down("s", "move", OnScreenValue::Stick([0.5, 0.0]))],
    );
    assert_eq!(axis2d(&tick(&mut input)), [0.5, 0.0]);
    // It keeps its place on ticks with nothing new, and follows the finger.
    assert_eq!(axis2d(&tick(&mut input)), [0.5, 0.0]);
    let to = |value| OnScreenEvent::Move {
        control: "s".into(),
        value,
    };
    send(&mut input, vec![to([0.0, -0.25])]);
    assert_eq!(axis2d(&tick(&mut input)), [0.0, -0.25]);
    // With a key the other way it cancels out, and never passes length 1.
    input.key_event(InputKey::W, true);
    assert_eq!(axis2d(&tick(&mut input)), [0.0, 0.75]);
    send(&mut input, vec![to([1.0, 0.0])]);
    let [x, y] = axis2d(&tick(&mut input));
    assert!(
        (x.hypot(y) - 1.0).abs() < 1e-9 && (x - y).abs() < 1e-9,
        "{x} {y}"
    );
    input.key_event(InputKey::W, false);
    send(&mut input, vec![up("s")]);
    assert_eq!(axis2d(&tick(&mut input)), [0.0, 0.0]);
}

#[test]
fn a_stick_on_a_1d_axis_gives_its_sideways_part() {
    let mut input = input();
    send(
        &mut input,
        vec![
            down("s", "steer", OnScreenValue::Stick([-0.25, 0.5])),
            down("t", "step", OnScreenValue::Stick([0.6, 0.0])),
        ],
    );
    let frame = tick(&mut input);
    assert_eq!(axis1d(&frame, "steer"), -0.25);
    // An axis on keys alone stays -1, 0 or 1, as its frames must.
    assert_eq!(axis1d(&frame, "step"), 1.0);
    send(
        &mut input,
        vec![OnScreenEvent::Move {
            control: "t".into(),
            value: [-0.4, 0.0],
        }],
    );
    assert_eq!(axis1d(&tick(&mut input), "step"), 0.0);
}

#[test]
fn the_dead_zone_is_the_actions_own_or_the_projects() {
    let mut input = input();
    input.set_settings(InputSettings {
        gamepad_dead_zone: 0.2,
        ..Default::default()
    });
    send(
        &mut input,
        vec![down("s", "move", OnScreenValue::Stick([0.1, 0.1]))],
    );
    assert_eq!(axis2d(&tick(&mut input)), [0.0, 0.0]);
    send(
        &mut input,
        vec![OnScreenEvent::Move {
            control: "s".into(),
            value: [0.6, 0.0],
        }],
    );
    assert!((axis2d(&tick(&mut input))[0] - 0.5).abs() < 1e-6);
}

#[test]
fn a_cancel_or_a_new_scene_lets_go_until_the_control_is_pressed_again() {
    for new_scene in [false, true] {
        let mut input = input();
        let both = || {
            vec![
                down("a", "jump", OnScreenValue::Button),
                down("s", "move", OnScreenValue::Stick([1.0, 0.0])),
            ]
        };
        send(&mut input, both());
        tick(&mut input);
        if new_scene {
            let next = KeyEventAccumulator::new(input.map().clone()).unwrap();
            input.switch_scene(next);
        } else {
            input.cancel();
        }
        // The finger is still down and slides.
        send(
            &mut input,
            vec![OnScreenEvent::Move {
                control: "s".into(),
                value: [0.5, 0.0],
            }],
        );
        let frame = tick(&mut input);
        assert_eq!(button(&frame), (false, false, false));
        assert_eq!(axis2d(&frame), [0.0, 0.0]);
        send(&mut input, vec![up("a"), up("s")]);
        assert_eq!(button(&tick(&mut input)), (false, false, false));
        send(&mut input, both());
        let frame = tick(&mut input);
        assert_eq!(button(&frame), (true, true, false));
        assert_eq!(axis2d(&frame), [1.0, 0.0]);
    }
}

#[test]
fn a_control_on_a_missing_or_unfitting_action_does_nothing() {
    let mut input = input();
    send(
        &mut input,
        vec![
            down("a", "gone", OnScreenValue::Button),
            down("b", "move", OnScreenValue::Button),
            down("s", "jump", OnScreenValue::Stick([1.0, 0.0])),
            down("t", "gone", OnScreenValue::Stick([1.0, 0.0])),
            up("a"),
            up("never"),
        ],
    );
    let frame = tick(&mut input);
    assert_eq!(button(&frame), (false, false, false));
    assert_eq!(axis2d(&frame), [0.0, 0.0]);
}
