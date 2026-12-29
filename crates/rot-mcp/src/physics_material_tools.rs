//! Physics Material files through `rot_tools`: list and read files, create
//! one, and replace one's values in shared Undo. Not advertised. A Collider
//! uses a file through its `material` field (`scene_components_edit`).
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const INSPECT: &str = "project_physics_material_inspect";
pub(super) const CREATE: &str = "project_physics_material_create";
pub(super) const EDIT: &str = "project_physics_material_edit";

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | CREATE | EDIT)
}

/// The file's own JSON.
fn material_schema() -> Value {
    let rule = json!({"enum":["average","minimum","multiply","maximum"]});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    let mut schema = object_schema(
        json!({
            "friction":unit,
            "bounciness":unit,
            "friction_combine":rule,
            "bounce_combine":rule,
        }),
        vec![],
    );
    schema["description"] = json!("Physics Material values. friction defaults to 0.5 and bounciness to 0. A left-out friction_combine is minimum and a left-out bounce_combine is maximum, as a plain Collider. When two colliders differ, maximum beats multiply, which beats minimum, which beats average.");
    schema
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let session = json!({"type":"string","minLength":1,"maxLength":256});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let inspect = object_schema(json!({"material_id":id}), vec![]);
    let create = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "name":{"type":"string","minLength":1,"maxLength":120,
                "description":"File name without .physmat.json."},
            "folder":{"type":"string","minLength":6,"maxLength":512,
                "description":"Folder inside Assets. Defaults to Assets."},
            "material":material_schema(),
        }),
        vec!["expected_session_token", "expected_revision", "name"],
    );
    let edit = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "material_id":id,
            "expected_digest":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "material":material_schema(),
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "material_id",
            "expected_digest",
            "material",
        ],
    );
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":CREATE,"inputSchema":create,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":EDIT,"inputSchema":edit,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

fn valid_material(value: &Value) -> bool {
    value.as_object().is_some_and(|map| {
        exact_keys(
            map,
            &[],
            &[
                "friction",
                "bounciness",
                "friction_combine",
                "bounce_combine",
            ],
        ) && serde_json::from_value::<rot_scene::physics_material::PhysicsMaterial>(value.clone())
            .is_ok()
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
            exact_keys(map, &[], &["material_id"])
                && map
                    .get("material_id")
                    .is_none_or(super::material_tools::valid_id)
        }
        CREATE => {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision", "name"],
                &["folder", "material"],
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
                && map.get("material").is_none_or(valid_material)
        }
        EDIT => {
            exact_keys(
                map,
                &[
                    "expected_session_token",
                    "expected_revision",
                    "material_id",
                    "expected_digest",
                    "material",
                ],
                &[],
            ) && session(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && super::material_tools::valid_id(&args["material_id"])
                && args["expected_digest"].as_str().is_some_and(|digest| {
                    digest.len() == 64
                        && digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
                && valid_material(&args["material"])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_material_tools_are_described_but_not_advertised_and_forward_checked_calls() {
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
            "material_id":"physmat-bouncy", "expected_digest":"a".repeat(64),
            "material":{"friction":0.2,"bounciness":0.9,"bounce_combine":"maximum"},
        });
        for broken in [
            {
                let mut bad = edit.clone();
                bad.as_object_mut().unwrap().remove("material");
                bad
            },
            {
                let mut bad = edit.clone();
                bad["material"]["grip"] = json!(1);
                bad
            },
            {
                let mut bad = edit.clone();
                bad["material"]["bounciness"] = json!(1.5);
                bad
            },
            {
                let mut bad = edit.clone();
                bad["material"]["friction_combine"] = json!("sum");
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
