//! Timeline files through `rot_tools`: list and read files, create one,
//! and replace one's content in shared Undo. Not advertised. A Timeline
//! component plays a file through `scene_components_edit` (`sequence` and
//! `bindings`).
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const INSPECT: &str = "project_timeline_inspect";
pub(super) const CREATE: &str = "project_timeline_create";
pub(super) const EDIT: &str = "project_timeline_edit";

const LISTS: [&str; 11] = [
    "tracks",
    "events",
    "activations",
    "audio",
    "camera_cuts",
    "animations",
    "clips",
    "property_tracks",
    "fades",
    "effects",
    "timelines",
];

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | CREATE | EDIT)
}

/// The file's own JSON; the editor checks each list.
fn timeline_schema() -> Value {
    let list = |description: &str| json!({"type":"array","maxItems":256,"items":{"type":"object"},"description":description});
    let mut schema = object_schema(
        json!({
            "duration":{"type":"number","minimum":0.01,"maximum":3600,
                "description":"Length in seconds. Defaults to 5."},
            "tracks":list("Pose keys per slot: {target: slot name, keys}, keys as on a Timeline component."),
            "events":list("Events as on a Timeline component."),
            "activations":list("{target: slot name, start, end}."),
            "audio":list("{time, source: slot name, volume, length?, offset?, fade_in?, fade_out?}; plays the slot's object's first Audio Source."),
            "camera_cuts":list("{time, camera: slot name, blend}; cuts to the slot's object's first Camera."),
            "animations":list("{time, animator: slot name, state, crossfade}; the slot's object's first Animator."),
            "clips":list("{time, length, animator: slot name, clip: model clip asset ID, offset, speed}; the slot's object's first Animator."),
            "property_tracks":list("{target: slot name, component: a catalog type such as light, field, keys}; the slot's object's first component of that type."),
            "fades":list("Fades as on a Timeline component; no slot."),
            "effects":list("{system: slot name, start, end?}; the slot's object's first Particle System."),
            "timelines":list("{timeline: slot name, start, end?}; the slot's object's first Timeline."),
        }),
        vec![],
    );
    schema["description"] =
        json!("Timeline file content, as project_timeline_inspect returns it. Slot names are 1..64 bytes.");
    schema
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let session = json!({"type":"string","minLength":1,"maxLength":256});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let inspect = object_schema(json!({"timeline_id":id}), vec![]);
    let create = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "name":{"type":"string","minLength":1,"maxLength":120,
                "description":"File name without .timeline.json."},
            "folder":{"type":"string","minLength":6,"maxLength":512,
                "description":"Folder inside Assets. Defaults to Assets."},
            "timeline":timeline_schema(),
        }),
        vec!["expected_session_token", "expected_revision", "name"],
    );
    let edit = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "timeline_id":id,
            "expected_digest":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "timeline":timeline_schema(),
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "timeline_id",
            "expected_digest",
            "timeline",
        ],
    );
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":CREATE,"inputSchema":create,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":EDIT,"inputSchema":edit,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

fn valid_timeline(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let mut allowed = vec!["duration"];
    allowed.extend(LISTS);
    exact_keys(map, &[], &allowed)
        && map.get("duration").is_none_or(|duration| {
            duration
                .as_f64()
                .is_some_and(|seconds| (0.01..=3600.0).contains(&seconds))
        })
        && LISTS.iter().all(|key| {
            map.get(*key).is_none_or(|items| {
                items
                    .as_array()
                    .is_some_and(|items| items.len() <= 256 && items.iter().all(Value::is_object))
            })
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
            exact_keys(map, &[], &["timeline_id"])
                && map
                    .get("timeline_id")
                    .is_none_or(super::material_tools::valid_id)
        }
        CREATE => {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision", "name"],
                &["folder", "timeline"],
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
                && map.get("timeline").is_none_or(valid_timeline)
        }
        EDIT => {
            exact_keys(
                map,
                &[
                    "expected_session_token",
                    "expected_revision",
                    "timeline_id",
                    "expected_digest",
                    "timeline",
                ],
                &[],
            ) && session(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && super::material_tools::valid_id(&args["timeline_id"])
                && args["expected_digest"].as_str().is_some_and(|digest| {
                    digest.len() == 64
                        && digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
                && valid_timeline(&args["timeline"])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_file_tools_are_described_but_not_advertised_and_forward_checked_calls() {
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
            "timeline_id":"timeline-gate", "expected_digest":"a".repeat(64),
            "timeline":{"duration":2.0,"tracks":[{"target":"Door","keys":[{"time":0.0}]}]},
        });
        for broken in [
            {
                let mut bad = edit.clone();
                bad.as_object_mut().unwrap().remove("timeline");
                bad
            },
            {
                let mut bad = edit.clone();
                bad["timeline"]["looping"] = json!(true);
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
