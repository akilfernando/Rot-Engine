use super::*;
use serde_json::json;

fn input() -> KeyEventAccumulator {
    let map = serde_json::from_value(json!({"fire": {"kind": {
        "type": "button", "keys": ["space"], "mouse_buttons": ["left"]
    }}}))
    .unwrap();
    KeyEventAccumulator::new(map).unwrap()
}

fn event(finger: u64, phase: TouchPhase, x: f32, y: f32) -> TouchEvent {
    TouchEvent {
        finger,
        phase,
        position: MousePosition {
            pixels: [x, y],
            normalized: [x / 200.0, y / 100.0],
        },
        ui: false,
        mouse: finger == 1,
    }
}

fn send(input: &mut KeyEventAccumulator, touches: &[TouchEvent]) {
    input.native_frame(&NativeInputFrame {
        touches: touches.to_vec(),
        ..NativeInputFrame::default()
    });
}

/// `(id, phase, x, dx)` of each finger in the next tick.
fn tick(input: &mut KeyEventAccumulator) -> Vec<(u8, TouchPhase, f32, f32)> {
    let frame = input.take_snapshot();
    let touches = frame.touches().iter();
    touches.map(|t| (t.id, t.phase, t.x, t.dx)).collect()
}

use TouchPhase::{Began, Cancelled, Ended, Moved};

#[test]
fn two_fingers_keep_their_own_id_place_and_movement() {
    let mut input = input();
    send(
        &mut input,
        &[event(7, Began, 10.0, 5.0), event(8, Began, 100.0, 5.0)],
    );
    assert_eq!(
        tick(&mut input),
        [(1, Began, 10.0, 0.0), (2, Began, 100.0, 0.0)]
    );
    // Only the second moves, in two steps the tick adds up.
    send(
        &mut input,
        &[event(8, Moved, 110.0, 5.0), event(8, Moved, 130.0, 5.0)],
    );
    assert_eq!(
        tick(&mut input),
        [(1, Moved, 10.0, 0.0), (2, Moved, 130.0, 30.0)]
    );
    // A catch-up tick repeats the places without the movement.
    assert_eq!(
        tick(&mut input),
        [(1, Moved, 10.0, 0.0), (2, Moved, 130.0, 0.0)]
    );
    // The first lifts past the edge; the second goes on, and the number is
    // free for the next finger only after the tick that ended it.
    send(
        &mut input,
        &[event(7, Ended, -20.0, 5.0), event(9, Began, 50.0, 5.0)],
    );
    assert_eq!(
        tick(&mut input),
        [
            (1, Ended, -20.0, -30.0),
            (2, Moved, 130.0, 0.0),
            (3, Began, 50.0, 0.0)
        ]
    );
    send(&mut input, &[event(10, Began, 60.0, 5.0)]);
    assert_eq!(
        tick(&mut input)
            .iter()
            .map(|t| (t.0, t.1))
            .collect::<Vec<_>>(),
        [(1, Began), (2, Moved), (3, Moved)]
    );
    assert_eq!(input.input_device(), InputDevice::Touch);
}

#[test]
fn a_tap_within_one_tick_begins_and_ends_on_two() {
    let mut input = input();
    send(
        &mut input,
        &[
            event(1, Began, 10.0, 5.0),
            event(1, Moved, 14.0, 5.0),
            event(1, Ended, 16.0, 5.0),
        ],
    );
    assert_eq!(tick(&mut input), [(1, Began, 10.0, 0.0)]);
    assert_eq!(tick(&mut input), [(1, Ended, 16.0, 6.0)]);
    assert_eq!(tick(&mut input), []);
}

#[test]
fn an_eleventh_finger_is_never_heard_of() {
    let mut input = input();
    let mut down: Vec<_> = (1..=11).map(|n| event(n, Began, n as f32, 0.0)).collect();
    send(&mut input, &down);
    let first = tick(&mut input);
    assert_eq!(first.len(), MAX_TOUCHES);
    assert_eq!(first[9].2, 10.0);
    // One lifts, and the finger that did not fit still says nothing.
    down = vec![
        event(3, Ended, 3.0, 0.0),
        event(11, Moved, 90.0, 0.0),
        event(11, Ended, 95.0, 0.0),
    ];
    send(&mut input, &down);
    let next = tick(&mut input);
    assert_eq!(next.len(), 10);
    assert_eq!(next[2].1, Ended);
    assert_eq!(tick(&mut input).len(), 9);
}

#[test]
fn a_cancel_reports_a_finger_once_and_only_when_a_script_saw_it() {
    let mut input = input();
    send(&mut input, &[event(1, Began, 10.0, 5.0)]);
    tick(&mut input);
    send(&mut input, &[event(2, Began, 40.0, 5.0)]);
    // Finger 2 went down since the last tick: no script has heard of it.
    input.cancel();
    input.cancel();
    assert_eq!(tick(&mut input), [(1, Cancelled, 10.0, 0.0)]);
    // The fingers are still on the screen, and say no more.
    send(
        &mut input,
        &[event(1, Moved, 30.0, 5.0), event(2, Ended, 40.0, 5.0)],
    );
    assert_eq!(tick(&mut input), []);
    // An end the last tick had not reported yet stays an end.
    send(&mut input, &[event(3, Began, 10.0, 5.0)]);
    tick(&mut input);
    send(&mut input, &[event(3, Ended, 12.0, 5.0)]);
    input.cancel();
    assert_eq!(tick(&mut input), [(1, Ended, 12.0, 2.0)]);
}

#[test]
fn a_new_scene_reads_the_old_ones_fingers_as_cancelled() {
    let mut keys = input();
    send(&mut keys, &[event(1, Began, 10.0, 5.0)]);
    tick(&mut keys);
    keys.switch_scene(input());
    send(&mut keys, &[event(1, Moved, 30.0, 5.0)]);
    assert_eq!(tick(&mut keys), [(1, Cancelled, 10.0, 0.0)]);
    assert_eq!(tick(&mut keys), []);
}

#[test]
fn a_frame_carries_touches_only_while_there_are_any() {
    let mut input = input();
    let actions = input.map().clone();
    let before = serde_json::to_string(&input.take_snapshot()).unwrap();
    assert_eq!(
        before,
        r#"{"fire":{"type":"button","held":false,"pressed":false,"released":false}}"#
    );
    send(&mut input, &[event(1, Began, 50.0, 25.0)]);
    let snapshot = input.take_snapshot();
    let text = serde_json::to_string(&snapshot).unwrap();
    let written = concat!(
        r#""$touches":{"type":"touches","touches":[{"id":1,"phase":"began","#,
        r#""x":50.0,"y":25.0,"nx":0.25,"ny":0.25,"mouse":true}]}"#
    );
    assert!(text.contains(written), "{text}");
    assert!(text.contains(r#""$device":{"type":"device","device":"touch"}"#));
    let read: ActionFrame = serde_json::from_str(&text).unwrap();
    assert_eq!(read, snapshot.clone().into_frame());
    let replayed = read.validate_against(&actions).unwrap();
    assert_eq!(replayed.touches(), snapshot.touches());
    assert_eq!(serde_json::to_string(&replayed).unwrap(), text);
}

#[test]
fn a_frame_refuses_touches_no_screen_could_give() {
    let actions = ActionMap::new();
    let touch = |id: u32| json!({"id":id,"phase":"moved","x":1,"y":1,"nx":0.1,"ny":0.1});
    let check = |touches: serde_json::Value| {
        serde_json::from_value::<ActionFrame>(
            json!({"$touches":{"type":"touches","touches":touches}}),
        )
        .map_err(|error| error.to_string())
        .and_then(|frame| {
            frame
                .validate_only_against(&actions)
                .map_err(|error| error.to_string())
        })
    };
    assert!(check(json!([touch(1), touch(10)])).is_ok());
    assert!(check(json!([touch(0)])).unwrap_err().contains("1 to 10"));
    assert!(check(json!([touch(11)])).unwrap_err().contains("1 to 10"));
    assert!(check(json!([touch(2), touch(2)]))
        .unwrap_err()
        .contains("repeats touch 2"));
    let many: Vec<_> = (1..=11).map(touch).collect();
    assert!(check(json!(many)).unwrap_err().contains("at most 10"));
    assert!(check(json!([{"id":1,"phase":"held","x":1,"y":1,"nx":0,"ny":0}])).is_err());
    assert!(check(json!([{"id":1,"phase":"began","x":1,"y":1,"nx":0,"ny":0,"tilt":1}])).is_err());
}

#[test]
fn a_frame_made_by_hand_keeps_the_promises_of_a_finger() {
    let touch = |id, phase| Touch {
        id,
        phase,
        x: 1.0,
        y: 1.0,
        nx: 0.1,
        ny: 0.1,
        dx: 0.0,
        dy: 0.0,
        ui: false,
        mouse: false,
    };
    let read = |history: &mut TouchHistory, given: &[Touch]| {
        let touches = history.admit(given);
        touches.iter().map(|t| (t.id, t.phase)).collect::<Vec<_>>()
    };
    let mut history = TouchHistory::default();
    // Neither a move nor an end of a finger that never began.
    assert_eq!(read(&mut history, &[touch(1, Moved), touch(2, Ended)]), []);
    assert_eq!(read(&mut history, &[touch(1, Began)]), [(1, Began)]);
    assert_eq!(read(&mut history, &[touch(1, Moved)]), [(1, Moved)]);
    // Left out of the next frame, it is gone, and says so once.
    assert_eq!(read(&mut history, &[]), [(1, Cancelled)]);
    assert_eq!(read(&mut history, &[]), []);
    // The first tick of a new scene.
    assert_eq!(read(&mut history, &[touch(3, Cancelled)]), [(3, Cancelled)]);
}

#[test]
fn a_finger_is_the_touch_device_until_another_is_used() {
    let mut input = input();
    // The finger is also the mouse: it presses and moves it in one frame.
    input.native_frame(&NativeInputFrame {
        transitions: vec![(PhysicalInput::Mouse(MouseButton::Left), true)],
        motion: [90.0, 0.0],
        menu: MenuInput {
            keyboard: true,
            ..MenuInput::default()
        },
        touches: vec![event(1, Began, 1.0, 1.0)],
        ..NativeInputFrame::default()
    });
    assert_eq!(input.input_device(), InputDevice::Touch);
    // A click counts as the mouse; so does a real movement of it.
    input.mouse_motion(DEVICE_MOUSE_PIXELS, 0.0);
    assert_eq!(input.input_device(), InputDevice::Keyboard);
    send(&mut input, &[event(1, Moved, 2.0, 1.0)]);
    assert_eq!(input.input_device(), InputDevice::Touch);
    input.key_event(InputKey::Space, true);
    assert_eq!(input.input_device(), InputDevice::Keyboard);
}
