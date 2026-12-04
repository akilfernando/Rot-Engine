//! List saved scenes and request creator review of opening or creating a scene.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const LIST: &str = "project_scene_list";
pub(super) const OPEN_REQUEST: &str = "project_scene_open_request";
pub(super) const CREATE_REQUEST: &str = "project_scene_create_request";
const MAX_CREATE_STEM_BYTES: usize = 120;
const OPEN_FIELDS: &[&str] = &[
    "file",
    "expected_listing",
    "expected_session_token",
    "expected_revision",
];
const CREATE_FIELDS: &[&str] = &["name", "expected_session_token", "expected_revision"];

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

pub(super) fn open_request_definition() -> Value {
    json!({
        "name":OPEN_REQUEST,
        "inputSchema":object_schema(json!({
            "file":{"type":"string","minLength":1,"maxLength":255,
                "description":"Use the exact sibling filename returned as file by project_scene_list."},
            "expected_listing":{"type":"string","pattern":"^[0-9a-fA-F]{64}$",
                "description":"Use listing from project_scene_list."},
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20}
        }), OPEN_FIELDS.to_vec()),
        "annotations":{"readOnlyHint":false,"openWorldHint":false}
    })
}

pub(super) fn create_request_definition() -> Value {
    json!({
        "name":CREATE_REQUEST,
        "inputSchema":object_schema(json!({
            "name":{"type":"string","minLength":1,
                "description":"Suggested scene name in the current project folder. After trimming, use up to 120 UTF-8 bytes plus an optional .scene.json suffix."},
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20}
        }), CREATE_FIELDS.to_vec()),
        "annotations":{"readOnlyHint":false,"openWorldHint":false}
    })
}

fn valid_listing(value: &Value) -> bool {
    value.as_str().is_some_and(|listing| {
        listing.len() == 64 && listing.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        fields.is_empty()
            || exact_keys(fields, &["offset", "expected_listing"], &[])
                && args["offset"].as_u64().is_some()
                && valid_listing(&args["expected_listing"])
    })
}

pub(super) fn is_review_request(name: &str) -> bool {
    matches!(name, OPEN_REQUEST | CREATE_REQUEST)
}

pub(super) fn valid_review_request(name: &str, args: &Value) -> bool {
    let Some(fields) = args.as_object() else {
        return false;
    };
    let supplied_pins = args["expected_session_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && canonical_u64(&args["expected_revision"]);
    if !supplied_pins {
        return false;
    }
    match name {
        OPEN_REQUEST => {
            exact_keys(fields, OPEN_FIELDS, &[])
                && args["file"]
                    .as_str()
                    .is_some_and(|file| rot_scene::validate_scene_file(file).is_ok())
                && valid_listing(&args["expected_listing"])
        }
        CREATE_REQUEST => {
            exact_keys(fields, CREATE_FIELDS, &[])
                && args["name"].as_str().map(str::trim).is_some_and(|name| {
                    let stem = name.strip_suffix(".scene.json").unwrap_or(name);
                    stem.len() <= MAX_CREATE_STEM_BYTES
                        && rot_scene::validate_scene_file(stem).is_ok()
                })
        }
        _ => false,
    }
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
                "scenes":[{"file":"Room.scene.json","open":true,"startup":true,"start_destination":false}],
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

    #[test]
    fn open_request_is_additional_and_forwards_explicit_scene_and_listing_pins() {
        let mut server = ready();
        let mut local =
            |arguments| tool_catalog::handle(&mut server, &arguments, &mut |_, _| unreachable!());
        assert!(!tool_catalog::advertised(OPEN_REQUEST));
        let additional = local(json!({"action":"list"}));
        assert!(additional["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == OPEN_REQUEST));
        let description = local(json!({"action":"describe","name":OPEN_REQUEST}));
        let definition = &description["result"];
        assert_eq!(definition["inputSchema"]["required"], json!(OPEN_FIELDS));
        assert_eq!(definition["inputSchema"]["additionalProperties"], false);
        assert_eq!(definition["annotations"]["readOnlyHint"], false);
        let description = definition["description"].as_str().unwrap();
        assert!(description.contains("Linux") && description.contains("awaiting_creator"));

        let file = "Second Room.scene.json";
        let arguments = json!({
            "file":file,"expected_listing":"A9".repeat(32),
            "expected_session_token":"first-room","expected_revision":"9007199254740993"
        });
        let call = |arguments| json!({"action":"call","name":OPEN_REQUEST,"arguments":arguments});
        for editor_result in [
            json!({"ok":true,"result":{"file":file,"status":"awaiting_creator"}}),
            json!({"ok":false,"error":{"code":"stale_revision"}}),
        ] {
            let mut calls = 0;
            let response = tool_catalog::handle(
                &mut server,
                &call(arguments.clone()),
                &mut |name, forwarded| {
                    calls += 1;
                    assert_eq!(name, OPEN_REQUEST);
                    assert_eq!(forwarded, &arguments);
                    editor_result.clone()
                },
            );
            assert_eq!(response, editor_result);
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn open_request_rejects_paths_and_unpinned_arguments_before_dispatch() {
        let mut server = ready();
        let args = json!({
            "file":"room-two.scene.json","expected_listing":"a1".repeat(32),
            "expected_session_token":"first-room","expected_revision":"0"
        });
        let mut rejected = |arguments| {
            let response = tool_catalog::handle(
                &mut server,
                &json!({"action":"call","name":OPEN_REQUEST,"arguments":arguments}),
                &mut |op, _| panic!("unexpected dispatch of {op}"),
            );
            assert_eq!(response["error"]["code"], "invalid_arguments");
        };
        for field in OPEN_FIELDS {
            let mut missing = args.clone();
            missing.as_object_mut().unwrap().remove(*field);
            rejected(missing);
        }
        for (field, value) in [
            ("file", json!("")),
            ("file", json!("Scenes/room-two.scene.json")),
            ("file", json!("../room-two.scene.json")),
            ("file", json!("/project/room-two.scene.json")),
            ("file", json!(r"C:\room-two.scene.json")),
            ("file", json!("room\ntwo.scene.json")),
            ("file", json!("a".repeat(256))),
            ("expected_listing", json!("short")),
            ("expected_listing", json!("z0".repeat(32))),
            ("expected_session_token", json!("")),
            ("expected_revision", json!("01")),
            ("expected_revision", json!("18446744073709551616")),
            ("path", json!("/elsewhere/scene.json")),
            ("open_now", json!(true)),
        ] {
            let mut invalid = args.clone();
            invalid[field] = value;
            rejected(invalid);
        }
        // The inventory can list a configured startup scene without a .scene suffix.
        let mut startup = args;
        startup["file"] = json!("rot-legacy-start.json");
        assert!(valid_review_request(OPEN_REQUEST, &startup));
    }

    #[test]
    fn create_request_forwards_a_suggestion_and_the_editor_review_receipt() {
        let mut server = ready();
        assert!(!tool_catalog::advertised(CREATE_REQUEST));
        let described = tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":CREATE_REQUEST}),
            &mut |_, _| unreachable!(),
        );
        let definition = &described["result"];
        assert_eq!(definition["inputSchema"]["required"], json!(CREATE_FIELDS));
        assert_eq!(definition["inputSchema"]["additionalProperties"], false);
        assert_eq!(definition["annotations"]["readOnlyHint"], false);
        let description = definition["description"].as_str().unwrap();
        assert!(description.contains("Linux") && description.contains("awaiting_creator"));

        let name = "é".repeat(60);
        let file = format!("{name}.scene.json");
        let arguments = json!({
            "name":format!("  {file}  "),"expected_session_token":"first-room",
            "expected_revision":"9007199254740993"
        });
        let receipt = json!({"ok":true,"result":{
            "status":"awaiting_creator","name":name,"file":file,
            "review":"AI Connection → Review New Scene Request"
        }});
        let mut count = 0;
        let response = tool_catalog::handle(
            &mut server,
            &json!({"action":"call","name":CREATE_REQUEST,"arguments":arguments}),
            &mut |method, sent| {
                count += 1;
                assert_eq!(method, CREATE_REQUEST);
                assert_eq!(sent, &arguments);
                receipt.clone()
            },
        );
        assert_eq!(count, 1);
        assert_eq!(response, receipt);
    }

    #[test]
    fn create_request_rejects_paths_and_unpinned_arguments_before_dispatch() {
        let mut server = ready();
        let args = json!({
            "name":format!("  {}  ", "é".repeat(60)),
            "expected_session_token":"first-room",
            "expected_revision":"0"
        });
        assert!(valid_review_request(CREATE_REQUEST, &args));

        let mut rejected = |arguments| {
            let reply = tool_catalog::handle(
                &mut server,
                &json!({"action":"call","name":CREATE_REQUEST,"arguments":arguments}),
                &mut |method, _| panic!("unexpected dispatch of {method}"),
            );
            assert_eq!(reply["error"]["code"], "invalid_arguments");
        };
        for field in CREATE_FIELDS {
            let mut missing = args.clone();
            missing.as_object_mut().unwrap().remove(*field);
            rejected(missing);
        }
        for (field, value) in [
            ("name", json!("  ")),
            ("name", json!("é".repeat(61))),
            ("name", json!(format!("{}.scene.json", "é".repeat(61)))),
            ("name", json!(".scene.json")),
            ("name", json!("Rooms/Landing")),
            ("name", json!("../Landing")),
            ("name", json!(r"C:\Landing")),
            ("name", json!("New\nLanding")),
            ("name", json!(123)),
            ("expected_session_token", json!("")),
            ("expected_revision", json!("01")),
            ("file", json!("Landing.scene.json")),
            ("open_now", json!(true)),
        ] {
            let mut invalid = args.clone();
            invalid[field] = value;
            rejected(invalid);
        }
    }
}
