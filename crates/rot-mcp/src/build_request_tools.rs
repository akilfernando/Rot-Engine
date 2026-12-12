//! Ask the creator to run the existing standalone builder and read its exact receipt.
use serde_json::{json, Value};

pub(super) const REQUEST: &str = "creation_build_request";
const INSPECT: &str = "creation_build_request_inspect";
const GUARDS: &[&str] = &[
    "expected_session_token",
    "expected_revision",
    "expected_asset_revision",
];

pub(super) fn supported(name: &str) -> bool {
    matches!(name, REQUEST | INSPECT)
}

pub(super) fn list() -> Vec<Value> {
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    vec![
        json!({
            "name":REQUEST,
            "description":super::tool_description(REQUEST),
            "inputSchema":super::object_schema(json!({
                "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
                "expected_revision":revision,
                "expected_asset_revision":revision
            }), GUARDS.to_vec()),
            "annotations":{"readOnlyHint":false,"openWorldHint":false}
        }),
        json!({
            "name":INSPECT,
            "description":super::tool_description(INSPECT),
            "inputSchema":super::object_schema(json!({
                "request_id":{"type":"integer","minimum":1,"maximum":u64::MAX}
            }), vec!["request_id"]),
            "annotations":{"readOnlyHint":true,"openWorldHint":false}
        }),
    ]
}

pub(super) fn valid(name: &str, arguments: &Value) -> bool {
    let Some(args) = arguments.as_object() else {
        return false;
    };
    match name {
        REQUEST => {
            super::exact_keys(args, GUARDS, &[])
                && args["expected_session_token"]
                    .as_str()
                    .is_some_and(|token| !token.is_empty() && token.len() <= 256)
                && super::canonical_u64(&args["expected_revision"])
                && super::canonical_u64(&args["expected_asset_revision"])
        }
        INSPECT => {
            super::exact_keys(args, &["request_id"], &[])
                && args["request_id"].as_u64().is_some_and(|id| id > 0)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ready, Server};

    fn catalog(
        server: &mut Server,
        arguments: Value,
        bridge: impl FnMut(&str, &Value) -> Value,
    ) -> Value {
        let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"rot_tools","arguments":arguments}});
        server
            .handle(&serde_json::to_vec(&rpc).unwrap(), bridge)
            .unwrap()["result"]["structuredContent"]
            .clone()
    }

    fn call(name: &str, arguments: Value) -> Value {
        json!({"action":"call","name":name,"arguments":arguments})
    }

    fn pins() -> Value {
        json!({
            "expected_session_token":"session",
            "expected_revision":"9007199254740993",
            "expected_asset_revision":"18446744073709551615"
        })
    }

    #[test]
    fn build_requests_are_additional_commands_with_explicit_guards() {
        let mut server = ready();
        let mut local = |args| catalog(&mut server, args, |_, _| unreachable!());
        let primary = crate::listed(false);
        let primary = primary["tools"].as_array().unwrap();
        let additional = local(json!({"action":"list"}));
        let additional = additional["result"]["tools"].as_array().unwrap();
        for (name, fields, read_only) in [
            (REQUEST, GUARDS, false),
            (INSPECT, &["request_id"][..], true),
            ("creation_export_inspect", &[][..], true),
        ] {
            assert!(additional.iter().any(|tool| tool["name"] == name));
            assert!(primary.iter().all(|tool| tool["name"] != name));
            let schema = local(json!({"action":"describe","name":name}));
            let response = &schema["result"];
            assert_eq!(response["inputSchema"]["required"], json!(fields));
            assert_eq!(response["inputSchema"]["additionalProperties"], false);
            assert_eq!(response["annotations"]["readOnlyHint"], read_only);
        }
        for forbidden in [
            "creation_build_request_cancel",
            "creation_export_start",
            "creation_export_cancel",
        ] {
            assert_eq!(
                local(call(forbidden, json!({})))["error"]["code"],
                "unknown_additional_tool"
            );
        }
    }

    #[test]
    fn build_request_forwarding_preserves_the_exact_guards_and_receipt() {
        let mut server = ready();
        let request_id = u64::MAX;
        for (name, args, result) in [
            (
                REQUEST,
                pins(),
                json!({"request_id":request_id,"state":"awaiting_review"}),
            ),
            (
                INSPECT,
                json!({"request_id":request_id}),
                json!({"request_id":request_id,"state":"built","destination":"/disposable/game"}),
            ),
        ] {
            let receipt = json!({"ok":true,"result":result});
            let mut count = 0;
            let response = catalog(&mut server, call(name, args.clone()), |method, sent| {
                count += 1;
                assert_eq!(method, name);
                assert_eq!(sent, &args);
                receipt.clone()
            });
            assert_eq!(count, 1);
            assert_eq!(response, receipt);
        }
    }

    #[test]
    fn build_request_routing_envelope_requires_a_discovered_connection() {
        let mut adapter = crate::Adapter::default();
        let mut request = pins();
        request["connection"] = json!({"project_id":"chosen","epoch":"a".repeat(64)});
        assert_eq!(
            adapter.call(REQUEST, &request)["error"]["code"],
            "connection_changed"
        );
    }

    #[test]
    fn build_requests_reject_unpinned_authority_and_non_integer_ids_before_forwarding() {
        let mut server = ready();
        let mut rejected = |name, arguments| {
            let reply = catalog(&mut server, call(name, arguments), |method, _| {
                panic!("malformed request reached editor as {method}")
            });
            assert_eq!(reply["error"]["code"], "invalid_arguments");
        };
        for field in GUARDS {
            let mut missing = pins();
            missing.as_object_mut().unwrap().remove(*field);
            rejected(REQUEST, missing);
            let mut malformed = pins();
            malformed[*field] = Value::Null;
            rejected(REQUEST, malformed);
        }
        for (field, value) in [
            ("expected_session_token", json!("")),
            ("expected_session_token", json!("a".repeat(257))),
            ("expected_revision", json!("01")),
            ("expected_asset_revision", json!("18446744073709551616")),
            ("destination", json!("other-build")),
            ("options", json!({})),
            ("path", json!("other-project")),
            ("cancel", json!(true)),
            ("connection", json!({"project_id":"other","epoch":"old"})),
        ] {
            let mut invalid = pins();
            invalid[field] = value;
            rejected(REQUEST, invalid);
        }
        let mut invalid = pins();
        invalid["connection"] = json!({"project_id":"chosen","epoch":"a".repeat(64)});
        invalid["destination"] = json!("other-build");
        rejected(REQUEST, invalid);
        for request_id in [
            Value::Null,
            json!(0),
            json!(-1),
            json!("1"),
            json!(1.0),
            serde_json::from_str("18446744073709551616").unwrap(),
        ] {
            rejected(INSPECT, json!({"request_id":request_id}));
        }
        rejected(INSPECT, json!({}));
        rejected(INSPECT, json!({"request_id":1,"cancel":true}));
    }
}
