//! Saved repeatable play checks execute in an isolated editor-owned runtime.
use serde_json::{json, Value};

pub(super) const REFRESH_REQUEST: &str = "play_check_refresh_request";

pub fn supported(name: &str) -> bool {
    matches!(
        name,
        "play_check_inspect" | "play_check_start" | REFRESH_REQUEST | "play_check_cancel"
    )
}

pub fn list() -> Vec<Value> {
    let decimal = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let token = json!({"type":"string","minLength":1,"maxLength":256});
    let saved_scene = json!({
        "type":"object",
        "properties":{"expected_session_token":token,"expected_revision":decimal,"expected_asset_revision":decimal},
        "required":["expected_session_token","expected_revision","expected_asset_revision"],
        "additionalProperties":false
    });
    let mut start = saved_scene.clone();
    start["properties"]["current_scene"] = json!({"type":"boolean","description":"Try the saved check on the current saved scene when the scene is all that changed. Default false."});
    vec![
        json!({"name":"play_check_inspect",
            "description":"Inspect bounded saved play-check metadata and active or retained operation receipts (up to eight). Optional operation_id selects a known receipt; details true includes bounded expected/actual assertion values. Inspect after an uncertain start response before retrying. Read-only; does not run or author a case.",
            "inputSchema":{"type":"object","properties":{"operation_id":decimal,"details":{"type":"boolean"}},"required":[],"additionalProperties":false},
            "annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":"play_check_start",
            "description":"Start the current saved scene's sidecar Play Check in an isolated runtime, including its optional captured scene load. Returns operation_id and running state for inspection. Requires current session, saved scene revision and asset revision (0 for an absent catalog), with no save/open/publication in flight. Preserves human drafts, live preview/input and shared history. The creator authors and captures the case in Play Checks. A scene-load receipt reports expected and actual rooms and crossing frame. A passing check validates its declared assertions. After a saved scene edit the check is stale. When that receipt has can_run_current_scene, pass current_scene true to try the same inputs and assertions on the scene as saved now. Its receipts have current_scene true. The saved check does not change and stays stale until it is refreshed. Changed inputs or resources and a scene-load check are refused.",
            "inputSchema":start,
            "annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":REFRESH_REQUEST,
            "description":"Ask the creator to review refreshing the active saved single-scene Play Check. Requires current session, saved scene revision and asset revision (0 for an absent catalog). Publication requires native confirmation and preserves the check's name, recorded input frames and expectations. Returns operation_id. Poll play_check_inspect for the outcome.",
            "inputSchema":saved_scene,
            "annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":"play_check_cancel",
            "description":"Request cancellation of the exact play-check operation using its operation_id and current session. No scene revision is required, so authoring changes do not prevent cancellation. Inspect its retained outcome; does not stop the user's live preview or undo authored work.",
            "inputSchema":{"type":"object","properties":{"expected_session_token":token,"operation_id":decimal},"required":["expected_session_token","operation_id"],"additionalProperties":false},
            "annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

pub fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    if name == "play_check_inspect" {
        return super::exact_keys(map, &[], &["operation_id", "details"])
            && map.get("operation_id").is_none_or(super::canonical_u64)
            && map.get("details").is_none_or(Value::is_boolean);
    }
    let fields: &[&str] = match name {
        "play_check_start" | REFRESH_REQUEST => &[
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
        ],
        "play_check_cancel" => &["expected_session_token", "operation_id"],
        _ => return false,
    };
    let optional: &[&str] = match name {
        "play_check_start" => &["current_scene"],
        _ => &[],
    };
    super::exact_keys(map, fields, optional)
        && map.get("current_scene").is_none_or(Value::is_boolean)
        && map["expected_session_token"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 256)
        && fields[1..]
            .iter()
            .all(|field| super::canonical_u64(&map[*field]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain_error, tests::ready, valid_arguments};

    #[test]
    fn play_check_refresh_request_is_discoverable_and_forwards_exact_guards() {
        let mut server = ready();
        let wire = |arguments| {
            json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"rot_tools","arguments":arguments}
            })
            .to_string()
        };
        let search = server
            .handle(
                wire(json!({"action":"list","arguments":{"query":"refresh stale play check"}}))
                    .as_bytes(),
                |_, _| panic!("discovery must be handled by the adapter"),
            )
            .unwrap();
        let tools = &search["result"]["structuredContent"]["result"]["tools"];
        assert_eq!(tools[0]["name"], REFRESH_REQUEST, "{search}");
        assert_eq!(tools[0]["advertised"], false);

        let describe = server
            .handle(
                wire(json!({"action":"describe","name":REFRESH_REQUEST})).as_bytes(),
                |_, _| panic!("description must be handled by the adapter"),
            )
            .unwrap();
        let definition = &describe["result"]["structuredContent"]["result"];
        assert_eq!(
            definition["inputSchema"]["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision"
            ])
        );
        assert_eq!(definition["inputSchema"]["additionalProperties"], false);

        let guards = json!({
            "expected_session_token":"session",
            "expected_revision":"9007199254740993",
            "expected_asset_revision":"18446744073709551615",
        });
        let receipt = json!({"ok":true,"result":{"operation_id":"42"}});
        let call =
            |arguments| wire(json!({"action":"call","name":REFRESH_REQUEST,"arguments":arguments}));
        let response = server
            .handle(call(guards.clone()).as_bytes(), |name, arguments| {
                assert_eq!(name, REFRESH_REQUEST);
                assert_eq!(arguments, &guards);
                receipt.clone()
            })
            .unwrap();
        assert_eq!(response["result"]["structuredContent"], receipt);
        for (field, value) in [
            ("frames", json!([])),
            ("expectations", json!([])),
            ("path", json!("other.json")),
            ("expected_session_token", json!("")),
            ("expected_revision", json!("-1")),
            ("expected_asset_revision", json!("01")),
        ] {
            let mut invalid = guards.clone();
            invalid[field] = value;
            let refused = server
                .handle(call(invalid).as_bytes(), |_, _| {
                    panic!("{field} must be rejected by the adapter")
                })
                .unwrap();
            assert_eq!(
                refused["result"]["structuredContent"]["error"]["code"], "invalid_arguments",
                "{refused}"
            );
        }
        for field in guards.as_object().unwrap().keys() {
            let mut missing = guards.clone();
            missing.as_object_mut().unwrap().remove(field);
            let refused = server
                .handle(call(missing).as_bytes(), |_, _| {
                    panic!("the adapter must not supply a missing {field}")
                })
                .unwrap();
            assert_eq!(
                refused["result"]["structuredContent"]["error"]["code"], "invalid_arguments",
                "{refused}"
            );
        }
    }

    #[test]
    fn a_run_on_the_current_scene_is_described_and_forwarded() {
        let mut server = ready();
        let mut call = |arguments: Value, forward: &mut dyn FnMut(&str, &Value) -> Value| {
            let wire = json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"rot_tools","arguments":arguments}
            });
            server
                .handle(wire.to_string().as_bytes(), |name, arguments| {
                    forward(name, arguments)
                })
                .unwrap()["result"]["structuredContent"]
                .clone()
        };
        let described = call(
            json!({"action":"describe","name":"play_check_start"}),
            &mut |_, _| panic!("the adapter describes tools itself"),
        );
        let definition = &described["result"];
        let schema = &definition["inputSchema"];
        assert_eq!(schema["properties"]["current_scene"]["type"], "boolean");
        assert!(!schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("current_scene")));
        assert!(definition["description"]
            .as_str()
            .unwrap()
            .contains("current_scene"));

        let guards = json!({
            "expected_session_token":"session",
            "expected_revision":"4",
            "expected_asset_revision":"2",
        });
        for value in [json!(true), json!(false)] {
            let mut arguments = guards.clone();
            arguments["current_scene"] = value;
            let receipt = json!({"ok":true,"result":{"operation_id":"7","current_scene":true}});
            let answer = call(
                json!({"action":"call","name":"play_check_start","arguments":arguments}),
                &mut |name, forwarded| {
                    assert_eq!(name, "play_check_start");
                    assert_eq!(forwarded, &arguments);
                    receipt.clone()
                },
            );
            assert_eq!(answer, receipt);
        }
        for value in [Value::Null, json!("true"), json!(1)] {
            let mut arguments = guards.clone();
            arguments["current_scene"] = value;
            assert!(!valid("play_check_start", &arguments));
        }
        let mut refresh = guards.clone();
        refresh["current_scene"] = json!(true);
        assert!(!valid(REFRESH_REQUEST, &refresh));
    }

    // Unique wire risk: an isolated saved-case operation must not accept caller
    // code/paths or lose guard precision, and cancel must not acquire scene guards.
    #[test]
    fn saved_check_shapes_and_owner_receipts_are_preserved() {
        let mut server = ready();
        let start = json!({"expected_session_token":"session","expected_revision":"9007199254740993","expected_asset_revision":"0"});
        let cancel =
            json!({"expected_session_token":"session","operation_id":"18446744073709551615"});
        let inspect = json!({"operation_id":"18446744073709551615","details":true});
        for (name, args) in [
            ("play_check_inspect", json!({})),
            ("play_check_inspect", inspect.clone()),
            ("play_check_start", start.clone()),
            ("play_check_cancel", cancel.clone()),
        ] {
            assert!(valid_arguments(name, &args));
            let receipt =
                domain_error("stale_case", "Saved check no longer matches current inputs");
            let response = server.handle(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string().as_bytes(),
                |forwarded_name, forwarded_args| {
                    assert_eq!(forwarded_name, name);
                    assert_eq!(forwarded_args, &args);
                    receipt.clone()
                },
            ).unwrap();
            assert_eq!(response["result"]["structuredContent"], receipt);
        }
        for (name, args, field) in [
            ("play_check_start", &start, "expected_revision"),
            ("play_check_start", &start, "expected_asset_revision"),
            ("play_check_cancel", &cancel, "operation_id"),
            ("play_check_inspect", &inspect, "operation_id"),
        ] {
            for value in [
                Value::Null,
                json!(1),
                json!("01"),
                json!("-1"),
                json!("18446744073709551616"),
            ] {
                let mut invalid = args.clone();
                invalid[field] = value;
                assert!(!valid_arguments(name, &invalid), "{name} {field}");
            }
        }
        for (name, args) in [("play_check_start", &start), ("play_check_cancel", &cancel)] {
            for field in args.as_object().unwrap().keys() {
                let mut missing = args.clone();
                missing.as_object_mut().unwrap().remove(field);
                assert!(!valid_arguments(name, &missing));
            }
            for value in [Value::Null, json!(""), json!("é".repeat(129))] {
                let mut invalid = args.clone();
                invalid["expected_session_token"] = value;
                assert!(!valid_arguments(name, &invalid));
            }
        }
        for (name, args, field, value) in [
            ("play_check_start", &start, "path", json!("other.json")),
            ("play_check_start", &start, "case", json!({})),
            ("play_check_start", &start, "script", json!("return true")),
            (
                "play_check_cancel",
                &cancel,
                "expected_revision",
                json!("0"),
            ),
            ("play_check_inspect", &inspect, "details", Value::Null),
            ("play_check_inspect", &inspect, "details", json!("true")),
        ] {
            let mut invalid = args.clone();
            invalid[field] = value;
            assert!(!valid_arguments(name, &invalid));
        }
        assert!(!valid("unknown", &json!({})));
        assert!(!valid("play_check_inspect", &json!([])));
    }
}
