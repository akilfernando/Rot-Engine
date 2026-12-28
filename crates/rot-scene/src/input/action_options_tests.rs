use super::*;
use serde_json::json;

fn map(value: serde_json::Value) -> ActionMap {
    serde_json::from_value(value).unwrap()
}

fn identity(map: &ActionMap) -> String {
    serde_json::to_string(&action_map_identity_wire(map)).unwrap()
}

#[test]
fn old_actions_save_byte_for_byte_and_keep_their_identity() {
    // Written before interactions and processors existed, including the
    // legacy Left Mouse identity form.
    let file = r#"{"fire":{"kind":{"type":"button","keys":["space"],"mouse_buttons":["left"]}},"look":{"label":"Look","kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"x","sensitivity":0.5}},"move":{"set":"walk","kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left"}}}"#;
    let actions: ActionMap = serde_json::from_str(file).unwrap();
    validate_action_map(&actions).unwrap();
    assert_eq!(serde_json::to_string(&actions).unwrap(), file);
    assert_eq!(
        identity(&actions),
        r#"{"fire":{"kind":{"type":"button","keys":["space"],"primary_mouse":true}},"look":{"label":"Look","kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"x","sensitivity":0.5}},"move":{"set":"walk","kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left"}}}"#
    );
    // An all-default processors object is not written.
    let explicit = map(json!({
        "look": {"processors": {"scale": 1.0, "invert": false},
                 "kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"x"}}
    }));
    assert!(!serde_json::to_string(&explicit)
        .unwrap()
        .contains("processors"));
}

#[test]
fn new_fields_round_trip_and_change_the_identity() {
    let file = json!({
        "fire": {"kind":{"type":"button","keys":["space"],"mouse_buttons":["left"]},
                 "interaction":{"type":"hold","seconds":0.5}},
        "move": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left"},
                 "processors":{"invert_y":true,"scale":2.0,"dead_zone":0.25}}
    });
    let actions = map(file.clone());
    validate_action_map(&actions).unwrap();
    assert_eq!(serde_json::to_value(&actions).unwrap(), file);
    let fire = identity(&actions);
    // The legacy Left Mouse form must not hide the interaction.
    assert!(fire.contains("\"interaction\""), "{fire}");
    assert!(fire.contains("\"processors\""), "{fire}");
    // A missing time takes the kind's starting value.
    let defaulted = map(json!({
        "dodge": {"kind":{"type":"button","keys":["q"]},"interaction":{"type":"double_tap"}}
    }));
    assert_eq!(
        defaulted["dodge"].interaction,
        Some(ActionInteraction {
            kind: InteractionKind::DoubleTap,
            seconds: 0.3
        })
    );
}

#[test]
fn a_wrong_kind_or_range_is_a_named_error() {
    let error =
        |value: serde_json::Value| validate_action_map(&map(value)).unwrap_err().to_string();
    let message = error(json!({
        "look": {"kind":{"type":"axis1d","negative":[],"positive":[]},"interaction":{"type":"hold"}}
    }));
    assert!(message.contains("'look' is an axis;"), "{message}");
    assert!(message.contains("interaction needs a button"), "{message}");
    let message = error(json!({
        "jump": {"kind":{"type":"button","keys":["space"]},"processors":{"invert":true}}
    }));
    assert!(
        message.contains("'jump' is a button; processors need"),
        "{message}"
    );
    let message = error(json!({
        "look": {"kind":{"type":"axis1d","negative":[],"positive":[]},"processors":{"invert_y":true}}
    }));
    assert!(message.contains("invert_y needs a 2D axis"), "{message}");
    let message = error(json!({
        "jump": {"kind":{"type":"button","keys":["space"]},"interaction":{"type":"tap","seconds":20}}
    }));
    assert!(
        message.contains("seconds must be from 0.05 to 10"),
        "{message}"
    );
    let message = error(json!({
        "look": {"kind":{"type":"axis1d","negative":[],"positive":[]},"processors":{"dead_zone":1.5}}
    }));
    assert!(
        message.contains("dead zone must be between 0 and 1"),
        "{message}"
    );
    assert!(serde_json::from_value::<ActionMap>(json!({
        "look": {"kind":{"type":"axis1d","negative":[],"positive":[]},"processors":{"curve":2}}
    }))
    .is_err());
}

#[test]
fn invert_scale_and_a_dead_zone_reshape_one_action_and_not_its_neighbour() {
    let actions = map(json!({
        "turn": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"],"gamepad":"left_x"},
                 "processors":{"invert":true,"scale":2.0,"dead_zone":0.5}},
        "steer": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"],"gamepad":"left_x"}},
        "move": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":[],"right":[]},
                 "processors":{"invert_y":true,"scale":0.5}},
        "walk": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":[],"right":[]}}
    }));
    let mut input = KeyEventAccumulator::new(actions.clone()).unwrap();
    input.set_settings(InputSettings {
        gamepad_dead_zone: 0.1,
        ..Default::default()
    });
    input.gamepad_frame(&GamepadFrame {
        connected: true,
        events: vec![GamepadEvent::Axis(GamepadAxis::LeftX, 0.4)],
        ..Default::default()
    });
    input.key_event(InputKey::W, true);
    let mut frame = input.take_snapshot();
    let axis = |frame: &ValidatedActionFrame, id: &str| match frame.get(id) {
        Some(ActionValue::Axis1d { value }) => *value,
        other => panic!("{other:?}"),
    };
    let axis2 = |frame: &ValidatedActionFrame, id: &str| match frame.get(id) {
        Some(ActionValue::Axis2d { x, y }) => [*x, *y],
        other => panic!("{other:?}"),
    };
    // 0.4 is inside turn's own dead zone of 0.5, but outside the project's.
    assert_eq!(axis(&frame, "turn"), 0.0);
    let steer = axis(&frame, "steer");
    assert!((steer - (0.4 - 0.1) / 0.9).abs() < 1e-6, "{steer}");
    // The snapshot is what is recorded; processors apply when a tick takes it.
    assert_eq!(axis2(&frame, "move"), [0.0, 1.0]);
    frame.apply_processors(&actions);
    assert_eq!(axis2(&frame, "move"), [0.0, -0.5]);
    assert_eq!(axis2(&frame, "walk"), [0.0, 1.0]);
    assert!((axis(&frame, "steer") - steer).abs() < 1e-12);
    // Keys on the inverted, scaled action.
    input.gamepad_frame(&GamepadFrame {
        connected: true,
        events: vec![GamepadEvent::Axis(GamepadAxis::LeftX, 0.0)],
        ..Default::default()
    });
    input.key_event(InputKey::D, true);
    let mut frame = input.take_snapshot();
    frame.apply_processors(&actions);
    assert_eq!(axis(&frame, "turn"), -2.0);
    assert_eq!(axis(&frame, "steer"), 1.0);
}

#[test]
fn the_mouse_part_takes_the_same_factor() {
    let actions = map(json!({
        "yaw": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"],"mouse":"x","sensitivity":0.5},
                "processors":{"invert":true,"scale":3.0}}
    }));
    let bindings = std::sync::Arc::new(SessionBindings::new(actions.clone()));
    let mut input = KeyEventAccumulator::with_bindings(bindings.clone()).unwrap();
    input.key_event(InputKey::D, true);
    input.mouse_motion(4.0, 0.0);
    let mut frame = input
        .take_snapshot()
        .with_mouse_motion([4.0, 0.0, 0.0])
        .with_devices(bindings, false);
    frame.apply_processors(&actions);
    let Some(ActionValue::Axis1d { value }) = frame.get("yaw") else {
        panic!()
    };
    // (1 + 4 * 0.5) * -3: a rate of -3 and a distance of -6.
    assert_eq!(*value, -9.0);
    assert_eq!(frame.mouse_part("yaw"), -6.0);
}

#[test]
fn a_saved_rebinding_keeps_the_interaction_and_resets_when_it_changes() {
    let authored = map(json!({
        "charge": {"kind":{"type":"button","keys":["e"]},"interaction":{"type":"hold","seconds":0.5}}
    }));
    let bindings = SessionBindings::new(authored.clone());
    let change = bindings
        .propose(
            &CaptureTarget {
                action: "charge".into(),
                slot: 1,
            },
            BindingSource::Key(InputKey::Q),
        )
        .unwrap();
    let saved = change.bindings.saved_override("charge").unwrap();
    // Restored onto the same authored action: the new key, same interaction.
    let mut restored = SessionBindings::new(authored.clone());
    restored.restore_override("charge", saved.clone());
    assert_eq!(
        restored.sources("charge").unwrap(),
        [BindingSource::Key(InputKey::Q)]
    );
    assert_eq!(
        restored.actions()["charge"].interaction,
        authored["charge"].interaction
    );
    // The author changed the interaction: the saved rebinding is dropped.
    let mut changed = authored;
    changed.get_mut("charge").unwrap().interaction =
        Some(ActionInteraction::new(InteractionKind::Tap));
    let mut reset = SessionBindings::new(changed);
    reset.restore_override("charge", saved);
    assert_eq!(
        reset.sources("charge").unwrap(),
        [BindingSource::Key(InputKey::E)]
    );
}

/// Editing one action of the project map keeps a player's saved rebinding of
/// another and drops the rebinding of the edited one (P5B-194).
#[test]
fn editing_the_project_map_keeps_other_saved_rebindings() {
    let authored = map(json!({
        "jump": {"kind":{"type":"button","keys":["space"]}},
        "dash": {"kind":{"type":"button","keys":["e"]}}
    }));
    let change = SessionBindings::new(authored.clone())
        .propose(
            &CaptureTarget {
                action: "jump".into(),
                slot: 1,
            },
            BindingSource::Key(InputKey::J),
        )
        .unwrap();
    let saved = change.bindings.saved_override("jump").unwrap();

    let mut dash_edited = authored.clone();
    dash_edited.get_mut("dash").unwrap().kind = ActionKind::Button {
        keys: vec![InputKey::Q],
        mouse_buttons: vec![],
        gamepad_buttons: vec![],
    };
    let mut kept = SessionBindings::new(dash_edited);
    kept.restore_override("jump", saved.clone());
    assert_eq!(
        kept.sources("jump").unwrap(),
        [BindingSource::Key(InputKey::J)]
    );

    let mut jump_edited = authored;
    jump_edited.get_mut("jump").unwrap().label = Some("Hop".into());
    let mut dropped = SessionBindings::new(jump_edited);
    dropped.restore_override("jump", saved);
    assert_eq!(
        dropped.sources("jump").unwrap(),
        [BindingSource::Key(InputKey::Space)]
    );
}
