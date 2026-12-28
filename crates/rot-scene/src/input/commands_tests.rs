use super::*;
use serde_json::json;

#[test]
fn a_frame_carries_typed_commands_through_validation_and_back() {
    let map: ActionMap = serde_json::from_value(json!({
        "fire": {"kind": {"type":"button", "keys":["space"]}}
    }))
    .unwrap();
    let frame: ActionFrame = serde_json::from_value(json!({
        "$commands": {"type": "commands", "lines": ["give_key", "time_scale 0.2"]}
    }))
    .unwrap();
    let validated = frame.validate_against(&map).unwrap();
    assert_eq!(validated.commands(), ["give_key", "time_scale 0.2"]);
    assert_eq!(validated.clone().into_frame(), {
        let mut expected = frame.clone();
        expected
            .0
            .insert("fire".into(), ActionValue::Button(Default::default()));
        expected
    });
    let neutral = ActionFrame::default().validate_against(&map).unwrap();
    assert!(neutral.commands().is_empty());
    assert!(!neutral.into_frame().0.contains_key(COMMANDS_ID));
    for bad in [
        json!({"$commands": {"type": "commands", "lines": ["two\nlines"]}}),
        json!({"$commands": {"type": "commands", "lines": ["  "]}}),
        json!({"$commands": {"type": "commands", "lines": ["x".repeat(MAX_COMMAND_BYTES + 1)]}}),
        json!({"$commands": {"type": "commands", "lines": vec!["a"; MAX_COMMAND_LINES + 1]}}),
        json!({"$commands": {"type": "keys"}}),
    ] {
        let frame: ActionFrame = serde_json::from_value(bad.clone()).unwrap();
        assert!(frame.validate_against(&map).is_err(), "{bad}");
    }
}
