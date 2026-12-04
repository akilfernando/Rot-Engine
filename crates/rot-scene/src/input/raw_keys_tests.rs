use super::*;
use serde_json::json;

fn jump_map() -> ActionMap {
    serde_json::from_value(json!({"jump":{"kind":{"type":"button","keys":["space"]}}})).unwrap()
}

#[test]
fn every_key_is_seen_bound_or_not_with_its_edges_once() {
    let mut input = KeyEventAccumulator::new(jump_map()).unwrap();
    input.key_event(InputKey::Q, true);
    input.key_event(InputKey::Space, true);
    let first = input.take_snapshot().raw_keys();
    assert!(first.held.contains(InputKey::Q) && first.held.contains(InputKey::Space));
    assert!(first.pressed.contains(InputKey::Q) && first.pressed.contains(InputKey::Space));
    let second = input.take_snapshot().raw_keys();
    assert!(second.held.contains(InputKey::Q));
    assert!(second.pressed.is_empty(), "a press is reported in one tick");
    // An unbound key's release and a tap within one tick.
    input.key_event(InputKey::Q, false);
    input.key_event(InputKey::E, true);
    input.key_event(InputKey::E, false);
    let third = input.take_snapshot().raw_keys();
    assert!(third.released.contains(InputKey::Q) && !third.held.contains(InputKey::Q));
    assert!(third.pressed.contains(InputKey::E) && third.released.contains(InputKey::E));
    assert!(!third.held.contains(InputKey::E));
    // Losing focus drops held keys without a release edge.
    input.cancel();
    assert!(input.take_snapshot().raw_keys().is_empty());
}

#[test]
fn raw_keys_record_and_replay_and_old_frames_still_load() {
    let mut input = KeyEventAccumulator::new(jump_map()).unwrap();
    input.key_event(InputKey::W, true);
    input.key_event(InputKey::LeftShift, true);
    let recorded = serde_json::to_value(input.take_snapshot().into_frame()).unwrap();
    assert_eq!(
        recorded,
        json!({
            "$keys": {"type":"keys","held":["w","left_shift"],"pressed":["w","left_shift"]},
            "jump": {"type":"button","held":false,"pressed":false,"released":false}
        })
    );
    let replayed: ActionFrame = serde_json::from_value(recorded).unwrap();
    let replayed = replayed.validate_against(&jump_map()).unwrap();
    assert!(replayed.raw_keys().held.contains(InputKey::LeftShift));
    assert_eq!(
        serde_json::to_value(&replayed).unwrap()["$keys"]["held"],
        json!(["w", "left_shift"])
    );
    // A frame recorded before raw keys has no entry and reads no keys.
    let old: ActionFrame = serde_json::from_value(
        json!({"jump":{"type":"button","held":true,"pressed":true,"released":false}}),
    )
    .unwrap();
    let old = old.validate_against(&jump_map()).unwrap();
    assert!(old.raw_keys().is_empty());
    assert!(!serde_json::to_value(old.into_frame())
        .unwrap()
        .as_object()
        .unwrap()
        .contains_key(RAW_KEYS_ID));
    // An empty tick writes nothing extra either.
    let mut idle = KeyEventAccumulator::new(jump_map()).unwrap();
    assert_eq!(
        serde_json::to_value(idle.take_snapshot().into_frame()).unwrap(),
        json!({"jump":{"type":"button","held":false,"pressed":false,"released":false}})
    );
}

#[test]
fn bad_raw_key_entries_are_named_errors() {
    for frame in [
        json!({"$keys":{"type":"keys","held":["not_a_key"]}}),
        json!({"$keys":{"type":"keys","down":["w"]}}),
        json!({"$other":{"type":"keys"}}),
    ] {
        assert!(serde_json::from_value::<ActionFrame>(frame).is_err());
    }
    let wrong: ActionFrame = serde_json::from_value(
        json!({"$keys":{"type":"button","held":false,"pressed":false,"released":false}}),
    )
    .unwrap();
    assert!(wrong
        .validate_against(&jump_map())
        .unwrap_err()
        .to_string()
        .contains("$keys"));
    let misplaced: ActionFrame =
        serde_json::from_value(json!({"jump":{"type":"keys","held":["w"]}})).unwrap();
    assert!(misplaced.validate_against(&jump_map()).is_err());
}

#[test]
fn a_key_held_across_a_scene_change_is_not_pressed_again() {
    let mut input = KeyEventAccumulator::new(jump_map()).unwrap();
    input.key_event(InputKey::Space, true);
    input.key_event(InputKey::Q, true);
    input.take_snapshot();
    input.switch_scene(KeyEventAccumulator::new(jump_map()).unwrap());
    let next = input.take_snapshot().raw_keys();
    assert!(next.is_empty(), "{next:?}");
    input.key_event(InputKey::Space, false);
    input.key_event(InputKey::Q, false);
    assert!(
        input.take_snapshot().raw_keys().is_empty(),
        "no release edge"
    );
}
