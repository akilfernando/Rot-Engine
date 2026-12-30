//! A sprite's 2D rig through `rot_tools`: read it, and make or change it with
//! its bone objects in shared Undo. Not advertised.
use super::{canonical_u64, exact_keys, object_schema};
use rot_scene::sprite_rig::{Rig2d, RigBone, RigSettings};
use serde_json::{json, Value};

pub(super) const INSPECT: &str = "sprite_rig_inspect";
pub(super) const EDIT: &str = "sprite_rig_edit";

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | EDIT)
}

fn bone_schema() -> Value {
    let end = |what: &str| {
        json!({"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2,
            "description":format!("{what}: pixels from the frame's top-left corner, X right and Y down.")})
    };
    object_schema(
        json!({
            "name":{"type":"string","minLength":1,"maxLength":Rig2d::MAX_BONE_NAME},
            "parent":{"type":"string","description":"The bone it is on. Leave out for a root bone."},
            "from":end("Where it turns"),
            "to":end("Its tip"),
            "order":{"type":"integer","minimum":-100,"maximum":100,
                "description":"Parts that follow a bone of a higher order draw over the rest."},
        }),
        vec!["name", "from", "to"],
    )
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"string","minLength":1,"maxLength":256});
    let inspect = object_schema(json!({"object_id":id}), vec!["object_id"]);
    let edit = object_schema(
        json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "object_id":id,
            "expected_digest":{"type":"string","pattern":"^[0-9a-f]{64}$",
                "description":"Needed when the sprite has a rig; from sprite_rig_inspect."},
            "bones":{"type":"array","maxItems":Rig2d::MAX_BONES,"items":bone_schema(),
                "description":"All bones. A bone keeps its object while it keeps its name. Weights are worked out again."},
            "settings":object_schema(
                json!({
                    "detail":{"type":"integer","minimum":1,"maximum":10,
                        "description":"How close the outline runs and how small the triangles are. 5 to start with."},
                    "alpha":{"type":"integer","minimum":1,"maximum":255,
                        "description":"Pixels with at least this much alpha are in the shape. 10 to start with."},
                }),
                vec!["detail", "alpha"],
            ),
            "create_bones":{"type":"boolean",
                "description":"Put a child object for each bone into the scene. Defaults to true."},
        }),
        vec!["expected_session_token", "expected_revision", "object_id"],
    );
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":EDIT,"inputSchema":edit,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

pub(super) fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    let text = |value: &Value| {
        value
            .as_str()
            .is_some_and(|text| !text.is_empty() && text.len() <= 256)
    };
    let read = |name: &str| map.get(name).cloned();
    match name {
        INSPECT => exact_keys(map, &["object_id"], &[]) && text(&args["object_id"]),
        EDIT => {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision", "object_id"],
                &["expected_digest", "bones", "settings", "create_bones"],
            ) && text(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && text(&args["object_id"])
                && read("expected_digest").is_none_or(|digest| {
                    digest.as_str().is_some_and(|digest| {
                        digest.len() == 64
                            && (digest.bytes())
                                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                    })
                })
                && read("bones").is_none_or(|bones| {
                    serde_json::from_value::<Vec<RigBone>>(bones)
                        .is_ok_and(|bones| bones.len() <= Rig2d::MAX_BONES)
                })
                && read("settings").is_none_or(|settings| {
                    serde_json::from_value::<RigSettings>(settings).is_ok_and(|settings| {
                        RigSettings::DETAIL.contains(&settings.detail) && settings.alpha > 0
                    })
                })
                && read("create_bones").is_none_or(|create| create.is_boolean())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprite_rig_tools_are_described_but_not_advertised_and_forward_checked_calls() {
        let mut server = super::super::tests::ready();
        let mut unexpected = |_: &str, _: &Value| panic!("no editor request expected");
        for name in [INSPECT, EDIT] {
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
        let call = |arguments: &Value| json!({"action":"call","name":EDIT,"arguments":arguments});
        let edit = json!({
            "expected_session_token":"scene", "expected_revision":"4", "object_id":"hero",
            "bones":[{"name":"Body","from":[10,30],"to":[10,12]},
                {"name":"Head","parent":"Body","from":[10,12],"to":[10,2.5],"order":1}],
            "settings":{"detail":6,"alpha":10}, "create_bones":true,
        });
        for (key, value) in [
            ("expected_digest", json!("nope")),
            ("settings", json!({"detail":11,"alpha":10})),
            ("settings", json!({"detail":5})),
            ("create_bones", json!("yes")),
            ("bones", json!([{"name":"Body","from":[10],"to":[10,12]}])),
            (
                "bones",
                json!([{"name":"Body","from":[1,2],"to":[10,12],"length":3}]),
            ),
            ("weights", json!([])),
        ] {
            let mut bad = edit.clone();
            bad[key] = value;
            let result =
                super::super::tool_catalog::handle(&mut server, &call(&bad), &mut unexpected);
            assert_eq!(result["error"]["code"], "invalid_arguments", "{bad}");
        }
        let mut forwarded = Vec::new();
        let mut bridge = |operation: &str, supplied: &Value| {
            forwarded.push((operation.to_owned(), supplied.clone()));
            json!({"ok":true,"result":{}})
        };
        let result = super::super::tool_catalog::handle(&mut server, &call(&edit), &mut bridge);
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(forwarded, [(EDIT.to_owned(), edit)]);
    }
}
