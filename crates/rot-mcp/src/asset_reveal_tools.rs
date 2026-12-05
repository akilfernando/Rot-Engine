//! Requests for the creator to reveal a registered asset in the active editor.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const REQUEST: &str = "asset_reveal_request";
const FIELDS: &[&str] = &[
    "asset_id",
    "expected_session_token",
    "expected_revision",
    "expected_asset_revision",
];

pub(super) fn definition() -> Value {
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    json!({
        "name":REQUEST,
        "inputSchema":object_schema(json!({
            "asset_id":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                "description":"The exact registered ID from asset_entry_inspect."},
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256,
                "description":"session_token from asset_entry_inspect."},
            "expected_revision":revision,
            "expected_asset_revision":revision
        }), FIELDS.to_vec()),
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object()
        .is_some_and(|fields| exact_keys(fields, FIELDS, &[]))
        && args["asset_id"]
            .as_str()
            .is_some_and(|id| rot_scene::validate_id(id).is_ok())
        && args["expected_session_token"]
            .as_str()
            .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && canonical_u64(&args["expected_revision"])
        && canonical_u64(&args["expected_asset_revision"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ready, tool_catalog};

    #[test]
    fn asset_reveal_is_discoverable_and_preserves_the_creators_attachment() {
        let mut server = ready();
        server.observe_guards(&json!({"session_token":"new-scene","revision":"11"}));
        let call = |arguments| json!({"action":"call","name":REQUEST,"arguments":arguments});

        let list = tool_catalog::handle(
            &mut server,
            &json!({"action":"list"}),
            &mut |_, _| unreachable!(),
        );
        let entries = list["result"]["tools"].as_array().unwrap();
        let lookup = entries
            .iter()
            .position(|entry| entry["name"] == "asset_entry_inspect")
            .unwrap();
        assert!(entries[lookup]["description"]
            .as_str()
            .unwrap()
            .contains(REQUEST));
        assert_eq!(entries[lookup + 1]["name"], REQUEST);
        assert!(!tool_catalog::advertised(REQUEST));

        let described = tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":REQUEST}),
            &mut |_, _| unreachable!(),
        );
        assert_eq!(
            described["result"]["inputSchema"]["required"],
            json!(FIELDS)
        );
        assert_eq!(
            described["result"]["inputSchema"]["additionalProperties"],
            false
        );
        assert_eq!(described["result"]["annotations"]["readOnlyHint"], false);

        let request = json!({
            "asset_id":"step-right","expected_session_token":"earlier-scene",
            "expected_revision":"7","expected_asset_revision":"3"
        });
        let assert_refused = |server: &mut crate::Server, args| {
            let result = tool_catalog::handle(server, &call(args), &mut |_, _| unreachable!());
            assert_eq!(result["error"]["code"], "invalid_arguments");
        };
        for field in FIELDS {
            let mut missing = request.clone();
            missing.as_object_mut().unwrap().remove(*field);
            assert_refused(&mut server, missing);
        }
        for (field, value) in [
            ("asset_id", json!("../Assets/Step Right.vscript")),
            ("expected_session_token", json!("")),
            ("expected_revision", json!("07")),
            ("expected_asset_revision", json!("18446744073709551616")),
            ("source", json!("Assets/Step Right.vscript")),
            (
                "connection",
                json!({"project_id":"editor","epoch":"a".repeat(64)}),
            ),
        ] {
            let mut invalid = request.clone();
            invalid[field] = value;
            assert_refused(&mut server, invalid);
        }

        for reply in [
            json!({"ok":false,"error":{"code":"approval_required"}}),
            json!({"ok":false,"error":{"code":"stale_session"}}),
            json!({"ok":true,"result":{
                "status":"awaiting_creator","asset_id":"step-right","source":"Assets/Step Right.vscript",
                "review":"Show in Assets in Agent or AI Connection"
            }}),
        ] {
            let mut calls = 0;
            let response = tool_catalog::handle(
                &mut server,
                &call(request.clone()),
                &mut |name, forwarded| {
                    calls += 1;
                    assert_eq!(name, REQUEST);
                    assert_eq!(forwarded, &request);
                    reply.clone()
                },
            );
            assert_eq!(calls, 1);
            assert_eq!(response, reply);
        }
    }
}
