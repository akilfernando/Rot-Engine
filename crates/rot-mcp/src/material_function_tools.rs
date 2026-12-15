//! Material Function files through `rot_tools`: list and read files,
//! create one, and replace one's content in shared Undo. Not advertised.
//! A material places a file with a `function` node in its
//! `material_graph` (`scene_material_set`).
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const INSPECT: &str = "project_material_function_inspect";
pub(super) const CREATE: &str = "project_material_function_create";
pub(super) const EDIT: &str = "project_material_function_edit";

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | CREATE | EDIT)
}

/// The file's own JSON; the editor checks the nodes.
fn function_schema() -> Value {
    let value_type = json!({"enum":["float","color"]});
    let mut schema = object_schema(
        json!({
            "inputs":{"type":"array","maxItems":rot_scene::MAX_MATERIAL_FUNCTION_INPUTS,
                "items":object_schema(json!({
                    "name":{"type":"string","minLength":1,
                        "maxLength":rot_scene::MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES},
                    "type":value_type,
                }), vec!["name", "type"]),
                "description":"Named inputs a function node connects."},
            "nodes":{"type":"array","maxItems":rot_scene::MAX_MATERIAL_GRAPH_NODES,
                "items":{"type":"object"},
                "description":"Material graph nodes as in scene_material_set, plus {type: function_input, name, value_type} to read an input. A function node places another function file (3 levels deep from a material at most, never this file). No output node and no Float or Color parameter."},
            "output":object_schema(json!({
                "type":value_type,
                "source":{"type":["string","null"],"description":"The node ID the function returns."},
            }), vec!["type"]),
        }),
        vec!["output"],
    );
    schema["description"] =
        json!("Material Function content, as project_material_function_inspect returns it.");
    schema
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let session = json!({"type":"string","minLength":1,"maxLength":256});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let inspect = object_schema(json!({"function_id":id}), vec![]);
    let create = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "name":{"type":"string","minLength":1,"maxLength":120,
                "description":"File name without .matfn.json."},
            "folder":{"type":"string","minLength":6,"maxLength":512,
                "description":"Folder inside Assets. Defaults to Assets."},
            "function":function_schema(),
        }),
        vec!["expected_session_token", "expected_revision", "name"],
    );
    let edit = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "function_id":id,
            "expected_digest":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "function":function_schema(),
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "function_id",
            "expected_digest",
            "function",
        ],
    );
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":CREATE,"inputSchema":create,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":EDIT,"inputSchema":edit,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

fn valid_function(value: &Value) -> bool {
    value.as_object().is_some_and(|map| {
        exact_keys(map, &[], &["inputs", "nodes", "output"])
            && serde_json::from_value::<rot_scene::MaterialFunction>(value.clone()).is_ok()
    })
}

pub(super) fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    let session = |value: &Value| {
        value
            .as_str()
            .is_some_and(|token| !token.is_empty() && token.len() <= 256)
    };
    match name {
        INSPECT => {
            exact_keys(map, &[], &["function_id"])
                && map
                    .get("function_id")
                    .is_none_or(super::material_tools::valid_id)
        }
        CREATE => {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision", "name"],
                &["folder", "function"],
            ) && session(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && args["name"]
                    .as_str()
                    .is_some_and(|name| !name.is_empty() && name.len() <= 120)
                && map.get("folder").is_none_or(|folder| {
                    folder.as_str().is_some_and(|folder| {
                        folder.len() <= 512 && (folder == "Assets" || folder.starts_with("Assets/"))
                    })
                })
                && map.get("function").is_none_or(valid_function)
        }
        EDIT => {
            exact_keys(
                map,
                &[
                    "expected_session_token",
                    "expected_revision",
                    "function_id",
                    "expected_digest",
                    "function",
                ],
                &[],
            ) && session(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && super::material_tools::valid_id(&args["function_id"])
                && args["expected_digest"].as_str().is_some_and(|digest| {
                    digest.len() == 64
                        && digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
                && valid_function(&args["function"])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_function_tools_are_described_but_not_advertised_and_forward_checked_calls() {
        let mut server = super::super::tests::ready();
        let mut unexpected = |_: &str, _: &Value| panic!("no editor request expected");
        for name in [INSPECT, CREATE, EDIT] {
            assert!(!super::super::tool_catalog::advertised(name), "{name}");
            let described = super::super::tool_catalog::handle(
                &mut server,
                &json!({"action":"describe","name":name}),
                &mut unexpected,
            );
            assert_eq!(described["ok"], true, "{name}: {described}");
            assert_eq!(
                described["result"]["annotations"]["readOnlyHint"],
                name == INSPECT
            );
        }
        let call = |name: &str, arguments: Value| json!({"action":"call","name":name,"arguments":arguments});
        let edit = json!({
            "expected_session_token":"scene", "expected_revision":"4",
            "function_id":"matfn-belt", "expected_digest":"a".repeat(64),
            "function":{
                "inputs":[{"name":"Speed","type":"float"}],
                "nodes":[
                    {"id":"speed","position":[0,0],"kind":{"type":"function_input","name":"Speed","value_type":"float"}}
                ],
                "output":{"type":"float","source":"speed"}
            },
        });
        for broken in [
            {
                let mut bad = edit.clone();
                bad.as_object_mut().unwrap().remove("function");
                bad
            },
            {
                let mut bad = edit.clone();
                bad["function"]["looping"] = json!(true);
                bad
            },
            {
                let mut bad = edit.clone();
                bad["function"]["inputs"][0]["type"] = json!("vector");
                bad
            },
            {
                let mut bad = edit.clone();
                bad["expected_digest"] = json!("nope");
                bad
            },
        ] {
            let result = super::super::tool_catalog::handle(
                &mut server,
                &call(EDIT, broken.clone()),
                &mut unexpected,
            );
            assert_eq!(result["error"]["code"], "invalid_arguments", "{broken}");
        }
        let mut forwarded = Vec::new();
        let mut bridge = |operation: &str, supplied: &Value| {
            forwarded.push((operation.to_owned(), supplied.clone()));
            json!({"ok":true,"result":{}})
        };
        let result =
            super::super::tool_catalog::handle(&mut server, &call(EDIT, edit.clone()), &mut bridge);
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(forwarded, [(EDIT.to_owned(), edit)]);
    }
}
