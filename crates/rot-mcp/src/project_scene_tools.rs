//! Read-only listing of saved scenes in the connected project.
use super::{exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const LIST: &str = "project_scene_list";

pub(super) fn definition() -> Value {
    let mut schema = object_schema(
        json!({
            "offset":{"type":"integer","minimum":0,"description":"Use next_offset from the previous page."},
            "expected_listing":{"type":"string","pattern":"^[0-9a-fA-F]{64}$","description":"Use listing from the previous page."}
        }),
        vec![],
    );
    schema["dependentRequired"] =
        json!({"offset":["expected_listing"],"expected_listing":["offset"]});
    json!({
        "name":LIST,
        "inputSchema":schema,
        "annotations":{"readOnlyHint":true,"openWorldHint":false}
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        fields.is_empty()
            || exact_keys(fields, &["offset", "expected_listing"], &[])
                && args["offset"].as_u64().is_some()
                && args["expected_listing"].as_str().is_some_and(|listing| {
                    listing.len() == 64 && listing.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ready, tool_catalog};

    #[test]
    fn saved_scene_listing_is_additional_and_forwards_only_paired_pages() {
        let mut server = ready();
        let call = |arguments| json!({"action":"call","name":LIST,"arguments":arguments});
        assert!(!tool_catalog::advertised(LIST));
        let listed = tool_catalog::handle(
            &mut server,
            &json!({"action":"list"}),
            &mut |_, _| unreachable!(),
        );
        assert!(listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == LIST
                && tool["description"]
                    .as_str()
                    .is_some_and(|description| description.contains("listing_changed"))));
        let described = tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":LIST}),
            &mut |_, _| unreachable!(),
        );
        assert_eq!(described["result"]["annotations"]["readOnlyHint"], true);
        let schema = &described["result"]["inputSchema"];
        assert_eq!(schema["required"], json!([]));
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["offset"]["type"], "integer");
        assert_eq!(schema["properties"]["offset"]["minimum"], 0);
        assert_eq!(
            schema["dependentRequired"],
            json!({"offset":["expected_listing"],"expected_listing":["offset"]})
        );

        let listing = "0a".repeat(32);
        let page = json!({
            "ok": true,
            "result": {
                "scenes":[{"file":"Scenes/Room.scene.json","open":true,"startup":true,"start_destination":false}],
                "listing":listing,"next_offset":1,"scene_count":2
            }
        });
        let changed = json!({"ok":false,"error":{"code":"listing_changed"}});
        let continuation = json!({"offset":1,"expected_listing":listing});
        for (arguments, editor_result) in [(json!({}), page), (continuation, changed)] {
            let mut calls = 0;
            let response = tool_catalog::handle(
                &mut server,
                &call(arguments.clone()),
                &mut |name, forwarded| {
                    calls += 1;
                    assert_eq!(name, LIST);
                    assert_eq!(forwarded, &arguments);
                    editor_result.clone()
                },
            );
            assert_eq!(response, editor_result);
            assert_eq!(calls, 1);
        }

        for arguments in [
            json!({"offset":0}),
            json!({"expected_listing":listing}),
            json!({"offset":"1","expected_listing":listing}),
            json!({"offset":-1,"expected_listing":listing}),
            json!({"offset":0.5,"expected_listing":listing}),
            json!({"offset":1,"expected_listing":"short"}),
            json!({"offset":1,"expected_listing":"z".repeat(64)}),
            json!({"path":"Scenes/Room.scene.json"}),
            json!({"root":"Assets"}),
            json!({"expected_revision":"7"}),
        ] {
            let response =
                tool_catalog::handle(&mut server, &call(arguments.clone()), &mut |_, _| {
                    unreachable!("{arguments}")
                });
            assert_eq!(response["error"]["code"], "invalid_arguments");
        }
    }
}
