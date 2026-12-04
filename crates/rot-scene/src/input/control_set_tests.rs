use super::*;
use serde_json::json;

#[test]
fn a_control_set_is_written_only_when_given_and_must_be_an_id() {
    let file = json!({
        "jump": {"set":"walk","kind":{"type":"button","keys":["space"]}},
        "pause": {"kind":{"type":"button","keys":["p"]}}
    });
    let map: ActionMap = serde_json::from_value(file.clone()).unwrap();
    assert!(validate_action_map(&map).is_ok());
    assert_eq!(map["jump"].set.as_deref(), Some("walk"));
    assert_eq!(map["pause"].set, None);
    assert_eq!(serde_json::to_value(&map).unwrap(), file);
    let bad: ActionMap = serde_json::from_value(
        json!({"jump": {"set":"two words","kind":{"type":"button","keys":["space"]}}}),
    )
    .unwrap();
    let error = validate_action_map(&bad).unwrap_err().to_string();
    assert!(error.contains("control set"), "{error}");
    // The set is part of the action's identity, as its label is.
    let plain: ActionMap =
        serde_json::from_value(json!({"jump": {"kind":{"type":"button","keys":["space"]}}}))
            .unwrap();
    let identity = |map: &ActionMap| serde_json::to_string(&action_map_identity_wire(map)).unwrap();
    assert_ne!(identity(&plain), identity(&map));
    assert!(!identity(&plain).contains("set"));
}
