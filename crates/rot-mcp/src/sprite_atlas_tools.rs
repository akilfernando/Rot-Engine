//! Sprite Atlas files through `rot_tools`: list files, read how one packed,
//! create one, and replace one's values in shared Undo. Not advertised.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const INSPECT: &str = "project_sprite_atlas_inspect";
pub(super) const CREATE: &str = "project_sprite_atlas_create";
pub(super) const EDIT: &str = "project_sprite_atlas_edit";

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | CREATE | EDIT)
}

/// The file's own JSON.
fn atlas_schema() -> Value {
    let mut schema = object_schema(
        json!({
            "textures":{"type":"array","maxItems":rot_scene::SpriteAtlas::MAX_TEXTURES,
                "items":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"},
                "description":"Asset IDs of Base Color textures to pack."},
            "folder":{"type":"boolean",
                "description":"Also pack every Base Color texture in the file's folder and below."},
            "padding":{"enum":rot_scene::SpriteAtlas::PADDINGS,
                "description":"Pixels of its own edge around each picture. Defaults to 4."},
            "max_size":{"enum":rot_scene::SpriteAtlas::MAX_SIZES,
                "description":"Longest edge of a page in pixels. Defaults to 2048."},
        }),
        vec![],
    );
    schema["description"] = json!("Pictures packed into shared pages, so the sprites and tilemaps that use them draw together. Scenes and scripts keep naming the textures themselves. A texture that a material uses stays out; inspect one atlas for its pages and what it left out.");
    schema
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let session = json!({"type":"string","minLength":1,"maxLength":256});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let inspect = object_schema(json!({"atlas_id":id}), vec![]);
    let create = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "name":{"type":"string","minLength":1,"maxLength":120,
                "description":"File name without .atlas."},
            "folder":{"type":"string","minLength":6,"maxLength":512,
                "description":"Folder inside Assets. Defaults to Assets."},
            "atlas":atlas_schema(),
        }),
        vec!["expected_session_token", "expected_revision", "name"],
    );
    let edit = object_schema(
        json!({
            "expected_session_token":session,
            "expected_revision":revision,
            "atlas_id":id,
            "expected_digest":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "atlas":atlas_schema(),
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "atlas_id",
            "expected_digest",
            "atlas",
        ],
    );
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":CREATE,"inputSchema":create,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
        json!({"name":EDIT,"inputSchema":edit,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

fn valid_atlas(value: &Value) -> bool {
    serde_json::from_value::<rot_scene::SpriteAtlas>(value.clone())
        .is_ok_and(|atlas| atlas.validate().is_ok())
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
            exact_keys(map, &[], &["atlas_id"])
                && map
                    .get("atlas_id")
                    .is_none_or(super::material_tools::valid_id)
        }
        CREATE => {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision", "name"],
                &["folder", "atlas"],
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
                && map.get("atlas").is_none_or(valid_atlas)
        }
        EDIT => {
            exact_keys(
                map,
                &[
                    "expected_session_token",
                    "expected_revision",
                    "atlas_id",
                    "expected_digest",
                    "atlas",
                ],
                &[],
            ) && session(&args["expected_session_token"])
                && canonical_u64(&args["expected_revision"])
                && super::material_tools::valid_id(&args["atlas_id"])
                && args["expected_digest"].as_str().is_some_and(|digest| {
                    digest.len() == 64
                        && digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
                && valid_atlas(&args["atlas"])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprite_atlas_tools_are_described_but_not_advertised_and_forward_checked_calls() {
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
            "atlas_id":"atlas-level", "expected_digest":"a".repeat(64),
            "atlas":{"textures":["coin"],"folder":true,"padding":8},
        });
        for broken in [
            {
                let mut bad = edit.clone();
                bad.as_object_mut().unwrap().remove("atlas");
                bad
            },
            {
                let mut bad = edit.clone();
                bad["atlas"]["pages"] = json!(1);
                bad
            },
            {
                let mut bad = edit.clone();
                bad["atlas"]["padding"] = json!(3);
                bad
            },
            {
                let mut bad = edit.clone();
                bad["atlas"]["textures"] = json!(["coin", "coin"]);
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
