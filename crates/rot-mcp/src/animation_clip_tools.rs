//! Animation Clip files through `rot_tools`: list and read clips, create
//! one, and replace one's keys in shared Undo. Not advertised.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const INSPECT: &str = "project_animation_clip_inspect";
pub(super) const CREATE: &str = "project_animation_clip_create";
pub(super) const EDIT: &str = "project_animation_clip_edit";

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | CREATE | EDIT)
}

/// The clip file's own JSON; the editor checks keys and tracks.
fn clip_schema() -> Value {
    let list = |description: &str| json!({"type":"array","maxItems":256,"items":{"type":"object"},"description":description});
    let mut schema = object_schema(
        json!({
            "duration":{"type":"number","minimum":0.01,"maximum":3600,
                "description":"Length in seconds. Defaults to 1."},
            "keys":list("Pose keys: time, translation, rotation (radians), scale, ease (linear, smooth, ease_in, ease_out, step or curve) and, with ease curve only, curve: [x1, y1, x2, y2] Bezier handles, x 0..1, y -1..2. The first key is the start pose: players add each key's change since it to their object's saved pose."),
            "property_tracks":list("Keyed fields: component (a catalog type such as light), field, and keys of time, value, ease and curve as on pose keys. The player's first component of that type is keyed."),
            "events":list("Events: time, name and an optional number or text value, sent to on_animation_event."),
        }),
        vec![],
    );
    schema["description"] =
        json!("Animation Clip file content, as project_animation_clip_inspect returns it.");
    schema
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let session = json!({"type":"string","minLength":1,"maxLength":256});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let inspect = object_schema(json!({"clip_id":id}), vec![]);
    let create = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "name":{"type":"string","minLength":1,"maxLength":120,
                "description":"File name without .anim.json."},
            "folder":{"type":"string","minLength":6,"maxLength":512,
                "description":"Folder inside Assets. Defaults to Assets."},
            "clip":clip_schema(),
        }),
        vec!["expected_session_token", "expected_revision", "name"],
    );
    let edit = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "clip_id":id,
            "expected_digest":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "clip":clip_schema(),
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "clip_id",
            "expected_digest",
            "clip",
        ],
    );
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":CREATE,"inputSchema":create,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":EDIT,"inputSchema":edit,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

fn valid_clip(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let list = |key: &str| {
        map.get(key).is_none_or(|items| {
            items
                .as_array()
                .is_some_and(|items| items.len() <= 256 && items.iter().all(Value::is_object))
        })
    };
    exact_keys(map, &[], &["duration", "keys", "property_tracks", "events"])
        && map.get("duration").is_none_or(|duration| {
            duration
                .as_f64()
                .is_some_and(|seconds| (0.01..=3600.0).contains(&seconds))
        })
        && list("keys")
        && list("property_tracks")
        && list("events")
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
            exact_keys(map, &[], &["clip_id"])
                && map
                    .get("clip_id")
                    .is_none_or(super::material_tools::valid_id)
        }
        CREATE => {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision", "name"],
                &["folder", "clip"],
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
                && map.get("clip").is_none_or(valid_clip)
        }
        EDIT => {
            exact_keys(
                map,
                &[
                    "expected_session_token",
                    "expected_revision",
                    "clip_id",
                    "expected_digest",
                    "clip",
                ],
                &[],
            ) && session(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && super::material_tools::valid_id(&args["clip_id"])
                && args["expected_digest"].as_str().is_some_and(|digest| {
                    digest.len() == 64
                        && digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
                && valid_clip(&args["clip"])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_clip_tools_are_described_but_not_advertised_and_forward_checked_calls() {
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
            "clip_id":"clip-bob", "expected_digest":"a".repeat(64),
            "clip":{"duration":2.0,"keys":[{"time":0.0}]},
        });
        for broken in [
            {
                let mut bad = edit.clone();
                bad.as_object_mut().unwrap().remove("clip");
                bad
            },
            {
                let mut bad = edit.clone();
                bad["clip"]["loop"] = json!(true);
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
