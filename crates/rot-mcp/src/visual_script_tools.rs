use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

const INSPECT: &str = "visual_script_source_inspect";
const REPLACE: &str = "visual_script_source_replace";
pub(super) const PROPOSE: &str = "visual_script_source_propose";
const LUA_INSPECT: &str = "lua_script_source_inspect";
pub(super) const LUA_PROPOSE: &str = "lua_script_source_propose";
pub(super) const CREATE: &str = "visual_script_create";
pub(super) const LUA_CREATE: &str = "lua_script_create";
const LUA_TEMPLATES: [&str; 2] = ["plain", "walk_controller"];

// Leave space for the authenticated bridge envelope around the arguments.
const MAX_ARGUMENT_BYTES: usize = 56 * 1024;
const MAX_ASSET_ID_BYTES: usize = 128;
const MAX_NAME_BYTES: usize = 128;
const MAX_FOLDER_BYTES: usize = 256;

pub(super) fn supported(name: &str) -> bool {
    matches!(
        name,
        INSPECT | REPLACE | PROPOSE | LUA_INSPECT | LUA_PROPOSE | CREATE | LUA_CREATE
    )
}

/// A file name without folders: no separators, no leading dot, no controls.
fn leaf_name(value: &Value) -> bool {
    value.as_str().is_some_and(|name| {
        let stem = name.trim();
        !stem.is_empty()
            && name.len() <= MAX_NAME_BYTES
            && !stem.starts_with('.')
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control)
    })
}

/// `Assets` or a folder below it, written with `/`, never leaving it.
fn assets_folder(value: &Value) -> bool {
    value.as_str().is_some_and(|folder| {
        folder.len() <= MAX_FOLDER_BYTES
            && !folder.contains('\\')
            && !folder.chars().any(char::is_control)
            && folder.split('/').next() == Some("Assets")
            && folder
                .split('/')
                .all(|part| !part.is_empty() && !part.starts_with('.'))
    })
}

fn create_schema(lua: bool) -> Value {
    let decimal = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let mut schema = object_schema(
        json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":decimal,
            "expected_asset_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20,
                "description":"asset_revision from asset_inspect."},
            "name":{"type":"string","minLength":1,"maxLength":MAX_NAME_BYTES,
                "description":"File name, such as Spin or Spin.vscript. No folders."},
            "folder":{"type":"string","minLength":1,"maxLength":MAX_FOLDER_BYTES,
                "description":"Existing folder: Assets (default) or one inside it, such as Assets/Logic."}
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "name",
        ],
    );
    if lua {
        schema["properties"]["name"]["description"] =
            json!("File name, such as Walk or Walk.lua. No folders.");
        schema["properties"]["template"] = json!({
            "type":"string",
            "enum":LUA_TEMPLATES,
            "description":"plain uses the Assets > Create > Lua Script starter. walk_controller uses the built-in Walk Controller. See topic:walk_controller."
        });
        schema["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("template"));
    }
    schema
}

pub(super) fn list() -> Vec<Value> {
    let asset_id = json!({"type":"string","minLength":1,"maxLength":MAX_ASSET_ID_BYTES});
    let digest = json!({"type":"string","pattern":"^[0-9a-f]{64}$"});
    let decimal = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let offset = json!({"type":"integer","minimum":0,"description":"UTF-8 byte offset."});
    let mut inspect = object_schema(
        json!({"asset_id":asset_id,"offset":offset,"expected_source_digest":digest}),
        vec!["asset_id"],
    );
    inspect["dependentRequired"] =
        json!({"offset":["expected_source_digest"],"expected_source_digest":["offset"]});
    let mut lua_inspect = inspect.clone();
    lua_inspect["properties"]["expected_asset_revision"] = decimal.clone();
    lua_inspect["properties"]["expected_asset_revision"]["description"] =
        json!("Asset revision returned on the first source page. Required on Windows for subsequent pages.");
    lua_inspect["dependentRequired"]["expected_asset_revision"] =
        json!(["offset", "expected_source_digest"]);
    let replacement = |description: &str| {
        let mut schema = object_schema(
            json!({
                "asset_id":asset_id,
                "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
                "expected_revision":decimal,
                "expected_asset_revision":decimal,
                "expected_source_digest":digest,
                "start":offset,
                "end":offset,
                "text":{"type":"string","maxLength":MAX_ARGUMENT_BYTES,"description":description}
            }),
            vec![
                "asset_id",
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "expected_source_digest",
                "text",
            ],
        );
        schema["dependentRequired"] = json!({"start":["end"],"end":["start"]});
        schema
    };
    let replace = replacement("Original JSON for a whole replacement, or text to insert in [start, end). The complete file must compile. Encoded arguments must fit within 56 KiB.");
    let propose = replacement("Lua source for a whole replacement, or text to insert in [start, end). The complete file must compile. Encoded arguments must fit within 56 KiB.");
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":REPLACE,"inputSchema":replace,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":PROPOSE,"inputSchema":replace,"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}}),
        json!({"name":CREATE,"inputSchema":create_schema(false),"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}}),
        json!({"name":LUA_CREATE,"inputSchema":create_schema(true),"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}}),
        json!({"name":LUA_INSPECT,"inputSchema":lua_inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":LUA_PROPOSE,"inputSchema":propose,"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}}),
    ]
}

pub(super) fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    let bounded = |field: &str, limit| {
        args[field]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= limit)
    };
    let digest = || {
        args["expected_source_digest"].as_str().is_some_and(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    };
    if matches!(name, CREATE | LUA_CREATE) {
        let base = [
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "name",
        ];
        let mut required = base.to_vec();
        if name == LUA_CREATE {
            required.push("template");
        }
        return exact_keys(map, &required, &["folder"])
            && (name == CREATE
                || args["template"]
                    .as_str()
                    .is_some_and(|template| LUA_TEMPLATES.contains(&template)))
            && bounded("expected_session_token", 256)
            && canonical_u64(&args["expected_revision"])
            && canonical_u64(&args["expected_asset_revision"])
            && leaf_name(&args["name"])
            && map.get("folder").is_none_or(assets_folder);
    }
    if !bounded("asset_id", MAX_ASSET_ID_BYTES) {
        return false;
    }
    if matches!(name, INSPECT | LUA_INSPECT) {
        let optional: &[&str] = if name == LUA_INSPECT {
            &[
                "offset",
                "expected_source_digest",
                "expected_asset_revision",
            ]
        } else {
            &["offset", "expected_source_digest"]
        };
        let revision = map.get("expected_asset_revision");
        return exact_keys(map, &["asset_id"], optional)
            && match map.get("offset") {
                Some(offset) => {
                    offset.as_u64().is_some() && digest() && revision.is_none_or(canonical_u64)
                }
                None => !map.contains_key("expected_source_digest") && revision.is_none(),
            };
    }
    matches!(name, REPLACE | PROPOSE | LUA_PROPOSE)
        && exact_keys(
            map,
            &[
                "asset_id",
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "expected_source_digest",
                "text",
            ],
            &["start", "end"],
        )
        && bounded("expected_session_token", 256)
        && canonical_u64(&args["expected_revision"])
        && canonical_u64(&args["expected_asset_revision"])
        && digest()
        && args["text"].is_string()
        && match (map.get("start"), map.get("end")) {
            (Some(start), Some(end)) => start
                .as_u64()
                .zip(end.as_u64())
                .is_some_and(|(a, b)| a <= b),
            (None, None) => true,
            _ => false,
        }
        && serde_json::to_vec(args).is_ok_and(|bytes| bytes.len() <= MAX_ARGUMENT_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_operations_discover_and_forward_only_pinned_bounded_requests() {
        let mut server = super::super::tests::ready();
        let call = |name, arguments| json!({"action":"call","name":name,"arguments":arguments});
        let listed = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"list"}),
            &mut |_, _| unreachable!(),
        );
        assert!(listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == PROPOSE
                && tool["description"]
                    .as_str()
                    .unwrap()
                    .contains("AI Connection")));

        for (name, readonly) in [
            (INSPECT, true),
            (REPLACE, false),
            (PROPOSE, false),
            (LUA_INSPECT, true),
            (LUA_PROPOSE, false),
        ] {
            assert!(!super::super::tool_catalog::advertised(name));
            let describe = super::super::tool_catalog::handle(
                &mut server,
                &json!({"action":"describe","name":name}),
                &mut |_, _| unreachable!(),
            );
            assert_eq!(describe["result"]["annotations"]["readOnlyHint"], readonly);
            if !readonly {
                assert!(describe["result"]["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("expected_session_token")));
            }
        }
        let digest = "a".repeat(64);
        let read = json!({"asset_id":"logic","offset":4096,"expected_source_digest":digest});
        let write = json!({
            "asset_id":"logic","expected_session_token":"scene",
            "expected_revision":1,"expected_asset_revision":9,
            "expected_source_digest":digest,"start":4096,"end":4100,"text":"gate"
        });
        for (name, args) in [
            (INSPECT, read.clone()),
            (REPLACE, write.clone()),
            (PROPOSE, write.clone()),
            (LUA_INSPECT, read),
            (LUA_PROPOSE, write.clone()),
        ] {
            let response = super::super::tool_catalog::handle(
                &mut server,
                &call(name, args),
                &mut |forwarded, args| {
                    assert_eq!(forwarded, name);
                    if matches!(name, REPLACE | PROPOSE | LUA_PROPOSE) {
                        assert_eq!(args["expected_revision"], "1");
                        assert_eq!(args["expected_asset_revision"], "9");
                    }
                    json!({"ok":true,"result":{}})
                },
            );
            assert_eq!(response["ok"], true);
        }
        for name in [REPLACE, PROPOSE, LUA_PROPOSE] {
            for (field, value) in [
                ("expected_session_token", Value::Null),
                ("expected_source_digest", json!("short")),
                ("start", json!(4101)),
                ("text", json!("\u{0000}".repeat(16_000))),
                ("path", json!("Assets/Logic/Walk.lua")),
            ] {
                let mut args = write.clone();
                args[field] = value;
                let response = super::super::tool_catalog::handle(
                    &mut server,
                    &call(name, args),
                    &mut |_, _| unreachable!(),
                );
                assert_eq!(response["error"]["code"], "invalid_arguments");
            }
        }
        for name in [INSPECT, LUA_INSPECT] {
            assert!(!valid(name, &json!({"asset_id":"logic","offset":1})));
        }
    }

    #[test]
    fn lua_source_pages_allow_the_existing_catalog_revision_guard() {
        let mut continuation = json!({
            "asset_id":"logic",
            "offset":512,
            "expected_source_digest":"a".repeat(64),
            "expected_asset_revision":"5",
        });
        assert!(valid(LUA_INSPECT, &continuation));
        assert!(!valid(INSPECT, &continuation));
        continuation["expected_asset_revision"] = json!("05");
        assert!(!valid(LUA_INSPECT, &continuation));
        assert!(!valid(
            LUA_INSPECT,
            &json!({"asset_id":"logic","expected_asset_revision":"5"})
        ));
    }

    #[test]
    fn source_proposals_keep_client_pins_and_return_the_editor_outcome() {
        use super::super::tool_catalog::handle as catalog;

        for (name, full_file) in [(PROPOSE, r#"{"events":[]}"#), (LUA_PROPOSE, "return {}")] {
            let mut server = super::super::tests::ready();
            server.observe_guards(&json!({"session_token":"new_scene","revision":"9"}));
            let call = |arguments| json!({"action":"call","name":name,"arguments":arguments});
            let proposal = json!({
                "asset_id":"logic","expected_session_token":"prior_scene",
                "expected_revision":"8","expected_asset_revision":"5",
                "expected_source_digest":"a".repeat(64),"text":full_file
            });

            for guard in ["expected_session_token", "expected_revision"] {
                let mut omitted = proposal.clone();
                omitted.as_object_mut().unwrap().remove(guard);
                let refused = catalog(&mut server, &call(omitted), &mut |_, _| {
                    unreachable!("the adapter must keep the client's scene guards")
                });
                assert_eq!(refused["error"]["code"], "invalid_arguments");
            }
            let mut unpaired = proposal.clone();
            unpaired["start"] = json!(0);
            let refused = catalog(&mut server, &call(unpaired), &mut |_, _| unreachable!());
            assert_eq!(refused["error"]["code"], "invalid_arguments");

            for editor_outcome in [
                json!({"ok":false,"error":{"code":"stale_session"}}),
                json!({"ok":false,"error":{"code":"unsupported_platform"}}),
                json!({"ok":true,"result":{"status":"awaiting_review","proposal_id":"1"}}),
            ] {
                let mut calls = 0;
                let response = catalog(
                    &mut server,
                    &call(proposal.clone()),
                    &mut |forwarded, args| {
                        calls += 1;
                        assert_eq!(forwarded, name);
                        assert_eq!(args, &proposal);
                        editor_outcome.clone()
                    },
                );
                assert_eq!(calls, 1);
                assert_eq!(response, editor_outcome);
            }
        }
    }

    #[test]
    fn lua_creation_accepts_only_builtin_templates_and_requires_all_guards() {
        let mut server = super::super::tests::ready();
        let describe = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":LUA_CREATE}),
            &mut |_, _| unreachable!(),
        );
        let schema = &describe["result"]["inputSchema"];
        assert_eq!(
            schema["properties"]["template"]["enum"],
            json!(["plain", "walk_controller"])
        );
        assert_eq!(
            schema["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "name",
                "template"
            ])
        );
        let mut args = json!({
            "expected_session_token":"scene","expected_revision":"3",
            "expected_asset_revision":"8","name":"Behavior"
        });
        let call = |args: &Value| json!({"action":"call","name":LUA_CREATE,"arguments":args});
        let missing = super::super::tool_catalog::handle(
            &mut server,
            &call(&args),
            &mut |_, _| unreachable!(),
        );
        assert_eq!(missing["error"]["code"], "invalid_arguments");
        for template in ["walk_controller", "plain"] {
            args["template"] = json!(template);
            let response = super::super::tool_catalog::handle(
                &mut server,
                &call(&args),
                &mut |name, incoming| {
                    assert_eq!(name, LUA_CREATE);
                    assert_eq!(incoming, &args);
                    json!({"ok":true,"result":{}})
                },
            );
            assert_eq!(response["ok"], true);
        }
        for (key, rejected) in [
            ("expected_session_token", Value::Null),
            ("expected_revision", Value::Null),
            ("expected_asset_revision", Value::Null),
            ("template", json!("arbitrary_lua")),
            ("name", json!("../Walk")),
            ("source", json!("return {}")),
            ("text", json!("return {}")),
        ] {
            let mut malformed = args.clone();
            malformed[key] = rejected;
            let response = super::super::tool_catalog::handle(
                &mut server,
                &call(&malformed),
                &mut |_, _| unreachable!(),
            );
            assert_eq!(
                response["error"]["code"], "invalid_arguments",
                "{malformed}"
            );
        }
        assert!(!valid(CREATE, &args));
    }

    #[test]
    fn creation_is_discoverable_pinned_and_confined_to_assets() {
        let mut server = super::super::tests::ready();
        assert!(!super::super::tool_catalog::advertised(CREATE));
        let listed = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"list"}),
            &mut |_, _| unreachable!(),
        );
        assert!(listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == CREATE && tool["description"] != ""));
        let describe = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":CREATE}),
            &mut |_, _| unreachable!(),
        );
        // The guards stay required: the adapter never fills them in.
        assert_eq!(
            describe["result"]["inputSchema"]["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "name"
            ])
        );
        assert_eq!(describe["result"]["annotations"]["readOnlyHint"], false);
        let good = json!({
            "expected_session_token":"scene","expected_revision":3,
            "expected_asset_revision":"8","name":"Spin","folder":"Assets/Logic"
        });
        let call = |arguments: &Value| json!({"action":"call","name":CREATE,"arguments":arguments});
        let mut forwarded = 0;
        let response =
            super::super::tool_catalog::handle(&mut server, &call(&good), &mut |name, args| {
                forwarded += 1;
                assert_eq!(name, CREATE);
                assert_eq!(args["expected_revision"], "3");
                assert_eq!(args["folder"], "Assets/Logic");
                json!({"ok":true,"result":{}})
            });
        assert_eq!(response["ok"], true);
        assert_eq!(forwarded, 1);
        let mut unguarded = good.clone();
        unguarded
            .as_object_mut()
            .unwrap()
            .remove("expected_session_token");
        let mut bad = vec![unguarded];
        for (field, value) in [
            ("name", json!("../Spin")),
            ("name", json!("Logic/Spin")),
            ("name", json!("Logic\\Spin")),
            ("name", json!("/etc/passwd")),
            ("name", json!(".hidden")),
            ("name", json!("")),
            ("name", json!("   ")),
            ("name", json!("Sp\nin")),
            ("name", json!("a".repeat(129))),
            ("folder", json!("Assets/..")),
            ("folder", json!("Assets/../..")),
            ("folder", json!("/home")),
            ("folder", json!("/Assets")),
            ("folder", json!("Assets/")),
            ("folder", json!("Assets//Logic")),
            ("folder", json!("Other")),
            ("folder", json!("Assets\\Logic")),
            ("expected_asset_revision", json!("01")),
            ("source", json!("Assets/Spin.vscript")),
        ] {
            let mut args = good.clone();
            args[field] = value;
            bad.push(args);
        }
        for args in bad {
            let response =
                super::super::tool_catalog::handle(&mut server, &call(&args), &mut |_, _| {
                    unreachable!("{args}")
                });
            assert_eq!(response["error"]["code"], "invalid_arguments", "{args}");
        }
    }
}
