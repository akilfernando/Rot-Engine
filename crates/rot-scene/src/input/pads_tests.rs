use super::*;
use serde_json::json;

fn map() -> ActionMap {
    serde_json::from_value(json!({
        "move": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left"}},
        "jump": {"kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]}},
        "steer": {"kind":{"type":"axis1d","negative":[],"positive":[],"gamepad":"right_x"}}
    }))
    .unwrap()
}

fn slot(connected: bool, changed: bool, events: Vec<GamepadEvent>) -> PadSlotFrame {
    PadSlotFrame {
        connected,
        changed,
        events,
    }
}

fn press(button: GamepadButton) -> GamepadEvent {
    GamepadEvent::Button(button, true)
}

#[test]
fn a_pad_takes_the_lowest_free_slot_and_keeps_it_until_it_disconnects() {
    let mut slots = PadSlots::<u32>::default();
    assert_eq!(slots.connect(10), Some(0));
    assert_eq!(slots.connect(20), Some(1));
    assert_eq!(slots.connect(10), None, "a pad already in a slot keeps it");
    assert_eq!(slots.connect(30), Some(2));
    // The first pad leaves: the others keep their slots.
    assert_eq!(slots.disconnect(10), Some(0));
    assert_eq!(slots.slot(20), Some(1));
    assert_eq!(slots.slot(30), Some(2));
    assert_eq!(slots.disconnect(10), None);
    // A new pad fills the lowest free slot, the one the first pad left.
    assert_eq!(slots.connect(40), Some(0));
    assert_eq!(slots.connect(50), Some(3));
    assert_eq!(slots.connect(60), None, "a fifth pad gets no slot");
    assert_eq!(slots.occupied(), [true; 4]);
    // Reconnecting after a slot frees takes the lowest free one.
    assert_eq!(slots.disconnect(20), Some(1));
    assert_eq!(slots.disconnect(50), Some(3));
    assert_eq!(slots.connect(20), Some(1));
    assert_eq!(slots.occupied(), [true, true, true, false]);
}

#[test]
fn the_router_keeps_the_first_pad_and_sends_every_pad_to_its_slot() {
    let mut router = PadRouter::<u32>::default();
    let mut frame = GamepadFrame::default();
    assert!(router.route(&mut frame, 7, PadInput::Connected));
    assert!(!router.route(&mut frame, 8, PadInput::Connected));
    assert!(!router.route(&mut frame, 7, PadInput::Event(press(GamepadButton::South))));
    assert!(!router.route(&mut frame, 8, PadInput::Event(press(GamepadButton::East))));
    assert_eq!(frame.events, [press(GamepadButton::South)]);
    assert_eq!(frame.first_slot, Some(0));
    assert_eq!(frame.slots[0], slot(true, true, vec![]));
    assert_eq!(
        frame.slots[1],
        slot(true, true, vec![press(GamepadButton::East)])
    );
    assert!(frame.connected && frame.device_changed);

    // The first pad leaves: the second becomes first and keeps slot 2.
    let mut frame = GamepadFrame::default();
    assert!(!router.route(&mut frame, 7, PadInput::Event(press(GamepadButton::North))));
    assert!(router.route(&mut frame, 7, PadInput::Disconnected));
    assert!(!router.route(&mut frame, 8, PadInput::Event(press(GamepadButton::West))));
    assert!(frame.device_changed);
    assert_eq!(frame.events, [press(GamepadButton::West)]);
    assert_eq!(frame.first_slot, Some(1));
    assert_eq!(frame.slots[0], slot(false, true, vec![]));
    assert_eq!(frame.slots[1], slot(true, false, vec![]));

    // It comes back into slot 1 but is now second in line.
    let mut frame = GamepadFrame::default();
    assert!(!router.route(&mut frame, 7, PadInput::Connected));
    assert_eq!(router.first(), Some(8));
    assert_eq!(frame.first_slot, Some(1));
    assert_eq!(frame.slot_connections(), [true, true, false, false]);

    // A first pad's events before the first pad changes stay in its slot.
    let mut frame = GamepadFrame::default();
    router.route(&mut frame, 8, PadInput::Event(press(GamepadButton::Start)));
    router.route(&mut frame, 7, PadInput::Disconnected);
    router.route(&mut frame, 7, PadInput::Connected);
    router.route(&mut frame, 8, PadInput::Disconnected);
    assert_eq!(router.first(), Some(7));
    assert!(frame.events.is_empty());
    assert_eq!(frame.slots[1], slot(false, true, vec![]));
    assert_eq!(frame.slots[0], slot(true, true, vec![]));
}

#[test]
fn two_slots_read_independently_and_slot_two_never_changes_the_existing_reads() {
    let mut input = KeyEventAccumulator::new(map()).unwrap();
    let mut frame = GamepadFrame {
        connected: true,
        device_changed: true,
        first_slot: Some(0),
        events: vec![
            GamepadEvent::Axis(GamepadAxis::LeftX, 1.0),
            press(GamepadButton::South),
        ],
        ..Default::default()
    };
    frame.slots[0] = slot(true, true, vec![]);
    frame.slots[1] = slot(
        true,
        true,
        vec![
            GamepadEvent::Axis(GamepadAxis::LeftY, 1.0),
            GamepadEvent::Axis(GamepadAxis::RightX, -0.575),
        ],
    );
    input.gamepad_frame(&frame);
    let snapshot = input.take_snapshot();
    // The existing reads: the first pad only.
    assert_eq!(
        snapshot.get("move"),
        Some(&ActionValue::Axis2d { x: 1.0, y: 0.0 })
    );
    assert_eq!(
        snapshot.get("steer"),
        Some(&ActionValue::Axis1d { value: 0.0 })
    );
    assert!(matches!(snapshot.get("jump"), Some(ActionValue::Button(b)) if b.pressed && b.held));
    // Slot 1 is the same pad; slot 2 its own stick and nothing else.
    assert_eq!(
        snapshot.pad_value(0, "move"),
        Some(ActionValue::Axis2d { x: 1.0, y: 0.0 })
    );
    assert_eq!(
        snapshot.pad_value(1, "move"),
        Some(ActionValue::Axis2d { x: 0.0, y: -1.0 })
    );
    assert!(
        matches!(snapshot.pad_value(1, "steer"), Some(ActionValue::Axis1d { value }) if (value + 0.5).abs() < 1e-6)
    );
    assert!(
        matches!(snapshot.pad_value(1, "jump"), Some(ActionValue::Button(b)) if !b.held && !b.pressed)
    );
    assert_eq!(
        snapshot.pad_value(2, "move"),
        Some(ActionValue::Axis2d { x: 0.0, y: 0.0 })
    );
    assert_eq!(snapshot.pad_value(1, "missing"), None);
    assert_eq!(snapshot.pads().count(), 2);

    // The same run with slot 2 silent gives the same existing reads.
    let mut alone = KeyEventAccumulator::new(map()).unwrap();
    frame.slots[1] = PadSlotFrame::default();
    alone.gamepad_frame(&frame);
    let alone = alone.take_snapshot();
    assert_eq!(
        snapshot.iter().collect::<Vec<_>>(),
        alone.iter().collect::<Vec<_>>()
    );

    // Keys never reach a slot.
    input.key_event(InputKey::D, true);
    input.key_event(InputKey::Space, true);
    let keys = input.take_snapshot();
    assert_eq!(
        keys.pad_value(1, "move"),
        Some(ActionValue::Axis2d { x: 0.0, y: -1.0 })
    );
    assert!(matches!(keys.pad_value(1, "jump"), Some(ActionValue::Button(b)) if !b.held));
}

#[test]
fn a_disconnect_clears_only_its_slot() {
    let mut input = KeyEventAccumulator::new(map()).unwrap();
    let mut frame = GamepadFrame::default();
    frame.slots[0] = slot(true, true, vec![press(GamepadButton::South)]);
    frame.slots[1] = slot(
        true,
        true,
        vec![
            press(GamepadButton::South),
            GamepadEvent::Axis(GamepadAxis::LeftX, -1.0),
        ],
    );
    input.gamepad_frame(&frame);
    input.take_snapshot();
    let mut frame = GamepadFrame::default();
    frame.slots[0] = slot(true, false, vec![]);
    frame.slots[1] = slot(false, true, vec![]);
    input.gamepad_frame(&frame);
    let after = input.take_snapshot();
    assert!(after.pads().connected(0) && !after.pads().connected(1));
    assert!(matches!(after.pad_value(0, "jump"), Some(ActionValue::Button(b)) if b.held));
    // The empty slot reads at rest at once.
    assert!(
        matches!(after.pad_value(1, "jump"), Some(ActionValue::Button(b)) if !b.held && !b.released)
    );
    assert_eq!(
        after.pad_value(1, "move"),
        Some(ActionValue::Axis2d { x: 0.0, y: 0.0 })
    );
    let later = input.take_snapshot();
    assert!(later.pads().0[1].actions.is_empty());
    // A new pad in slot 2 starts from rest.
    let mut frame = GamepadFrame::default();
    frame.slots[0] = slot(true, false, vec![]);
    frame.slots[1] = slot(true, true, vec![]);
    input.gamepad_frame(&frame);
    let back = input.take_snapshot();
    assert!(back.pads().connected(1));
    assert!(
        matches!(back.pad_value(1, "jump"), Some(ActionValue::Button(b)) if !b.held && !b.pressed)
    );
    assert!(matches!(back.pad_value(0, "jump"), Some(ActionValue::Button(b)) if b.held));
}

#[test]
fn the_first_slot_reads_events_canvas_navigation_left_in_place() {
    let mut input = KeyEventAccumulator::new(map()).unwrap();
    let mut frame = GamepadFrame {
        connected: true,
        first_slot: Some(2),
        events: vec![],
        ..Default::default()
    };
    // Canvas took the press out of `events`: neither read sees it.
    frame.slots[2] = slot(true, true, vec![]);
    input.gamepad_frame(&frame);
    let snapshot = input.take_snapshot();
    assert!(matches!(snapshot.pad_value(2, "jump"), Some(ActionValue::Button(b)) if !b.pressed));
    frame.events.push(press(GamepadButton::South));
    frame.slots[2].changed = false;
    input.gamepad_frame(&frame);
    let snapshot = input.take_snapshot();
    assert!(matches!(snapshot.pad_value(2, "jump"), Some(ActionValue::Button(b)) if b.pressed));
}

#[test]
fn slots_survive_a_scene_change_without_a_second_press_and_rest_on_cancel() {
    let mut input = KeyEventAccumulator::new(map()).unwrap();
    let mut frame = GamepadFrame::default();
    frame.slots[1] = slot(true, true, vec![press(GamepadButton::South)]);
    input.gamepad_frame(&frame);
    input.take_snapshot();
    input.switch_scene(KeyEventAccumulator::new(map()).unwrap());
    assert_eq!(input.pad_connections(), [false, true, false, false]);
    let next = input.take_snapshot();
    assert!(
        matches!(next.pad_value(1, "jump"), Some(ActionValue::Button(b)) if !b.held && !b.pressed)
    );
    input.cancel();
    assert!(input.take_snapshot().pads().connected(1));
    let mut fresh = KeyEventAccumulator::new(map()).unwrap();
    fresh.set_pad_connections([false, true, false, false]);
    assert_eq!(fresh.take_snapshot().pads().count(), 1);
}

#[test]
fn pads_record_compactly_round_trip_and_old_frames_still_load() {
    let mut input = KeyEventAccumulator::new(map()).unwrap();
    let mut frame = GamepadFrame::default();
    frame.slots[1] = slot(
        true,
        true,
        vec![
            press(GamepadButton::South),
            GamepadEvent::Axis(GamepadAxis::LeftX, 1.0),
        ],
    );
    frame.slots[3] = slot(true, true, vec![]);
    input.gamepad_frame(&frame);
    let recorded = serde_json::to_value(input.take_snapshot().into_frame()).unwrap();
    assert_eq!(
        recorded["$pads"],
        json!({
            "type": "pads",
            "2": {"connected": true, "actions": {
                "jump": {"type":"button","held":true,"pressed":true,"released":false},
                "move": {"type":"axis2d","x":1,"y":0}
            }},
            "4": {"connected": true}
        })
    );
    let replayed: ActionFrame = serde_json::from_value(recorded.clone()).unwrap();
    let replayed = replayed.validate_against(&map()).unwrap();
    assert_eq!(
        replayed.pad_value(1, "move"),
        Some(ActionValue::Axis2d { x: 1.0, y: 0.0 })
    );
    assert_eq!(serde_json::to_value(&replayed).unwrap(), recorded);
    assert_eq!(
        serde_json::to_value(replayed.into_frame()).unwrap(),
        recorded
    );
    // No pad: no entry, and every slot reads at rest.
    let mut idle = KeyEventAccumulator::new(map()).unwrap();
    let idle = idle.take_snapshot();
    assert_eq!(idle.pads().count(), 0);
    assert!(!serde_json::to_value(idle.into_frame())
        .unwrap()
        .as_object()
        .unwrap()
        .contains_key(PADS_ID));
    // Explicit neutral values load and write as nothing.
    let neutral: ActionFrame = serde_json::from_value(json!({"$pads":{"type":"pads",
        "1":{"connected":true,"actions":{"steer":{"type":"axis1d","value":0}}}}}))
    .unwrap();
    assert_eq!(
        serde_json::to_value(neutral.validate_against(&map()).unwrap()).unwrap()["$pads"],
        json!({"type":"pads","1":{"connected":true}})
    );
}

#[test]
fn malformed_pad_entries_are_refused_with_their_path() {
    for (frame, expected) in [
        (
            json!({"$pads":{"type":"pads","5":{"connected":true}}}),
            "gamepad slot '5' must be 1 to 4",
        ),
        (
            json!({"$pads":{"type":"pads","01":{"connected":true}}}),
            "gamepad slot '01'",
        ),
        (
            json!({"$pads":{"type":"pads","1":{"connected":true,"held":[]}}}),
            "unknown field",
        ),
    ] {
        let error = serde_json::from_value::<ActionFrame>(frame).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    for (frame, expected) in [
        (
            json!({"$pads":{"type":"keys","held":["w"]}}),
            "'$pads' must hold gamepad slots",
        ),
        (
            json!({"$pads":{"type":"pads","2":{"actions":{"jump":{"type":"button","held":true,"pressed":false,"released":false}}}}}),
            "'$pads' slot 2 has action values but is not connected",
        ),
        (
            json!({"$pads":{"type":"pads","3":{"connected":true,"actions":{"fly":{"type":"axis1d","value":1}}}}}),
            "'$pads' slot 3 contains unknown action 'fly'",
        ),
        (
            json!({"$pads":{"type":"pads","1":{"connected":true,"actions":{"steer":{"type":"axis1d","value":1.5}}}}}),
            "'$pads' slot 1 action 'steer' axis value must be between -1 and 1",
        ),
        (
            json!({"$pads":{"type":"pads","1":{"connected":true,"actions":{"move":{"type":"axis2d","x":1,"y":1}}}}}),
            "'$pads' slot 1 action 'move' 2D value must be no longer than 1",
        ),
        (
            json!({"$pads":{"type":"pads","4":{"connected":true,"actions":{"jump":{"type":"axis1d","value":1}}}}}),
            "'$pads' slot 4 action 'jump' has the wrong value kind",
        ),
        (
            json!({"jump":{"type":"pads"}}),
            "input frame action 'jump' has the wrong value kind",
        ),
    ] {
        let parsed: ActionFrame = serde_json::from_value(frame).unwrap();
        let error = parsed.validate_against(&map()).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn an_older_frame_is_absorbed_without_losing_or_misplacing_events() {
    let mut old = GamepadFrame {
        connected: true,
        first_slot: Some(0),
        events: vec![press(GamepadButton::South)],
        ..Default::default()
    };
    old.slots[0] = slot(true, false, vec![]);
    old.slots[1] = slot(true, true, vec![press(GamepadButton::East)]);
    // The first pad changed: its old events move to its slot.
    let mut new = GamepadFrame {
        connected: true,
        device_changed: true,
        first_slot: Some(1),
        events: vec![press(GamepadButton::North)],
        ..Default::default()
    };
    new.slots[0] = slot(true, false, vec![press(GamepadButton::West)]);
    new.slots[1] = slot(true, false, vec![]);
    new.absorb_older(old.clone());
    assert_eq!(new.events, [press(GamepadButton::North)]);
    assert_eq!(
        new.slots[0].events,
        [press(GamepadButton::South), press(GamepadButton::West)]
    );
    assert_eq!(
        new.slots[1],
        slot(true, true, vec![press(GamepadButton::East)])
    );
    assert!(new.has_button_changes());
    // A slot whose pad changed drops the old events.
    let mut gone = GamepadFrame::default();
    gone.slots[1] = slot(false, true, vec![]);
    gone.absorb_older(old);
    assert_eq!(gone.slots[1], slot(false, true, vec![]));
    assert_eq!(gone.events, [press(GamepadButton::South)]);
    assert!(!GamepadFrame::default().has_changes());
}
