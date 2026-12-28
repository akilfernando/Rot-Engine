use super::*;
use serde_json::json;

fn move_map(stick: bool, mouse: bool) -> ActionMap {
    let mut kind = json!({"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]});
    if stick {
        kind["stick"] = json!("left");
    }
    if mouse {
        kind["mouse"] = json!(true);
        kind["sensitivity"] = json!(0.5);
    }
    serde_json::from_value(json!({"move": {"kind": kind}})).unwrap()
}

fn read(input: &mut KeyEventAccumulator) -> [f64; 2] {
    match input.take_snapshot().get("move") {
        Some(ActionValue::Axis2d { x, y }) => [*x, *y],
        other => panic!("expected a 2D value, got {other:?}"),
    }
}

fn length([x, y]: [f64; 2]) -> f64 {
    x.hypot(y)
}

#[test]
fn a_diagonal_from_keys_is_as_long_as_a_straight_push() {
    let mut input = KeyEventAccumulator::new(move_map(false, false)).unwrap();
    input.key_event(InputKey::D, true);
    assert_eq!(read(&mut input), [1.0, 0.0]);
    input.key_event(InputKey::W, true);
    let diagonal = read(&mut input);
    assert!((length(diagonal) - 1.0).abs() < 1e-12, "{diagonal:?}");
    assert!((diagonal[0] - diagonal[1]).abs() < 1e-12);
    assert!(diagonal[1] > 0.0, "W is up, and up is positive y");
    input.key_event(InputKey::S, true);
    assert_eq!(read(&mut input), [1.0, 0.0], "opposite keys cancel");
    input.key_event(InputKey::D, false);
    input.key_event(InputKey::A, true);
    assert_eq!(read(&mut input), [-1.0, 0.0]);
}

#[test]
fn a_stick_uses_a_circular_dead_zone_and_never_exceeds_one_with_keys() {
    let mut input = KeyEventAccumulator::new(move_map(true, false)).unwrap();
    input.set_settings(InputSettings {
        gamepad_dead_zone: 0.2,
        ..Default::default()
    });
    let stick = |input: &mut KeyEventAccumulator, x: f32, y: f32| {
        input.gamepad_frame(&GamepadFrame {
            connected: true,
            events: vec![
                GamepadEvent::Axis(GamepadAxis::LeftX, x),
                GamepadEvent::Axis(GamepadAxis::LeftY, y),
            ],
            ..Default::default()
        });
    };
    // Each axis alone is inside a square dead zone of 0.2 would pass, but
    // the point lies inside the circle: the stick reads as centred.
    stick(&mut input, 0.15, 0.13);
    assert_eq!(read(&mut input), [0.0, 0.0]);
    // A full diagonal push: the raw length is about 1.41; the value is 1.
    stick(&mut input, 1.0, -1.0);
    let full = read(&mut input);
    assert!((length(full) - 1.0).abs() < 1e-6, "{full:?}");
    assert!(full[0] > 0.0 && full[1] > 0.0, "stick up reads positive y");
    // Halfway between the dead zone and full push reads 0.5 long.
    stick(&mut input, 0.6, 0.0);
    let half = read(&mut input);
    assert!((half[0] - 0.5).abs() < 1e-6 && half[1] == 0.0, "{half:?}");
    // Keys and the stick together are clamped to length 1.
    input.key_event(InputKey::W, true);
    let both = read(&mut input);
    assert!((length(both) - 1.0).abs() < 1e-9, "{both:?}");
}

#[test]
fn mouse_motion_adds_a_scaled_distance_once_and_up_is_positive() {
    let mut input = KeyEventAccumulator::new(move_map(false, true)).unwrap();
    input.mouse_motion(4.0, -2.0);
    assert_eq!(read(&mut input), [2.0, 1.0]);
    assert_eq!(read(&mut input), [0.0, 0.0], "motion is delivered once");
}

#[test]
fn the_file_shape_round_trips_and_writes_only_what_differs() {
    let map = move_map(true, true);
    let written = serde_json::to_value(&map).unwrap();
    assert_eq!(
        written,
        json!({"move":{"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left","mouse":true,"sensitivity":0.5}}})
    );
    let plain = serde_json::to_value(move_map(false, false)).unwrap();
    assert_eq!(
        plain,
        json!({"move":{"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]}}})
    );
    assert!(validate_action_map(&map).is_ok());
    let overlap: ActionMap = serde_json::from_value(json!({"move":{"kind":
        {"type":"axis2d","up":["w"],"down":["w"],"left":[],"right":[]}}}))
    .unwrap();
    assert!(validate_action_map(&overlap).is_err());
    for invalid in [
        json!({"type":"axis2d","up":[],"down":[],"left":[]}),
        json!({"type":"axis2d","up":[],"down":[],"left":[],"right":[],"stick":"middle"}),
        json!({"type":"axis2d","up":[],"down":[],"left":[],"right":[],"extra":1}),
    ] {
        assert!(serde_json::from_value::<ActionKind>(invalid).is_err());
    }
}

#[test]
fn supplied_2d_frames_validate_their_length() {
    let keys = move_map(false, false);
    let frame = |x: f64, y: f64| -> ActionFrame {
        serde_json::from_value(json!({"move":{"type":"axis2d","x":x,"y":y}})).unwrap()
    };
    let half = std::f64::consts::FRAC_1_SQRT_2;
    assert!(frame(half, half).validate_against(&keys).is_ok());
    assert!(frame(1.0, 1.0).validate_against(&keys).is_err());
    assert!(frame(3.0, 1.0)
        .validate_against(&move_map(false, true))
        .is_ok());
    let wrong: ActionFrame =
        serde_json::from_value(json!({"move":{"type":"axis1d","value":1}})).unwrap();
    assert!(wrong.validate_against(&keys).is_err());
    assert_eq!(
        ValidatedActionFrame::neutral(&keys).unwrap().get("move"),
        Some(&ActionValue::Axis2d { x: 0.0, y: 0.0 })
    );
    assert_eq!(
        serde_json::to_value(frame(1.0, 0.0)).unwrap(),
        json!({"move":{"type":"axis2d","x":1,"y":0}})
    );
}

#[test]
fn rebinding_a_2d_action_keeps_directions_and_takes_a_whole_stick() {
    let bindings = SessionBindings::new(move_map(false, false));
    assert_eq!(
        bindings
            .sources("move")
            .unwrap()
            .into_iter()
            .map(BindingSource::id)
            .collect::<Vec<_>>(),
        ["up:w", "down:s", "left:a", "right:d"]
    );
    let target = |slot| CaptureTarget {
        action: "move".into(),
        slot,
    };
    let change = bindings
        .propose(&target(1), BindingSource::Key(InputKey::ArrowUp))
        .unwrap();
    assert_eq!(change.source, BindingSource::UpKey(InputKey::ArrowUp));
    assert!(bindings
        .propose(&target(5), BindingSource::Key(InputKey::I))
        .is_none());
    let stick = bindings
        .propose(&target(5), BindingSource::GamepadAxis(GamepadAxis::RightY))
        .unwrap();
    assert_eq!(
        stick.source,
        BindingSource::GamepadStick(GamepadStick::Right)
    );
    assert!(bindings
        .propose(
            &target(5),
            BindingSource::GamepadAxis(GamepadAxis::LeftTrigger)
        )
        .is_none());
    let mouse = bindings
        .propose(&target(5), BindingSource::MouseAxis(MouseAxis::Y))
        .unwrap();
    assert_eq!(mouse.source, BindingSource::MouseMotion);
    assert!(matches!(
        mouse.bindings.actions()["move"].kind,
        ActionKind::Axis2d { mouse: true, .. }
    ));
    let mut restored = SessionBindings::new(move_map(false, false));
    restored.restore_override("move", stick.bindings.saved_override("move").unwrap());
    assert_eq!(
        restored.sources("move").unwrap().last(),
        Some(&BindingSource::GamepadStick(GamepadStick::Right))
    );
}
