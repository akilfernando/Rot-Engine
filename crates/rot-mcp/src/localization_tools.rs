use super::{canonical_u64, exact_keys, object_schema};
use rot_scene::{
    game_ui::{MAX_UI_KEY_BYTES, MAX_UI_TEXT_BYTES},
    localization::MAX_LANGUAGE_BYTES,
};
use serde_json::{json, Value};

const INSPECT: &str = "project_localization_inspect";
const EDIT: &str = "project_localization_edit";
const MAX_KEY_PAGE: u64 = 64;

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | EDIT)
}

pub(super) fn list() -> Vec<Value> {
    let key = json!({"type":"string","minLength":1,"maxLength":MAX_UI_KEY_BYTES,
        "description":"Exact case-sensitive localization key, up to 128 UTF-8 bytes."});
    let language = json!({"type":"string","minLength":1,"maxLength":MAX_LANGUAGE_BYTES,
        "description":"Language name, up to 32 UTF-8 bytes."});
    let inspect = object_schema(
        json!({
        "after_key":{"type":"string","minLength":1,"maxLength":MAX_UI_KEY_BYTES,
            "description":"Resume a key list at the previous next_after_key."},
        "limit":{"type":"integer","minimum":1,"maximum":MAX_KEY_PAGE,
            "description":"Keys per page. Defaults to 64. Omit this and after_key when reading an exact key."},
            "key":key,
            "language":language,
            "check":{"type":"integer","minimum":0,
                "description":"Read the Check list from this row, with limit. 0 rereads changed Scenes in Build."}
        }),
        vec![],
    );
    let edit = object_schema(
        json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "expected_table_identity":{"type":"string","pattern":"^(missing|[0-9a-f]{64})$"},
            "edit":{"oneOf":[
                object_schema(json!({"action":{"const":"add_language"},"language":language}),vec!["action","language"]),
                object_schema(json!({"action":{"const":"add_key"},"key":key}),vec!["action","key"]),
                object_schema(json!({
                    "action":{"const":"set_translation"},"key":key,"language":language,
                    "text":{"type":"string","maxLength":MAX_UI_TEXT_BYTES,"description":"Up to 16 KiB UTF-8. Empty clears the translation."}
                }),vec!["action","key","language","text"]),
                object_schema(json!({"action":{"const":"clear_translation"},"key":key,"language":language}),vec!["action","key","language"])
            ]}
        }),
        vec![
            "expected_session_token",
            "expected_revision",
            "expected_table_identity",
            "edit",
        ],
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
    let bounded = |value: &Value, max: usize, allow_empty: bool| {
        value
            .as_str()
            .is_some_and(|text| (allow_empty || !text.is_empty()) && text.len() <= max)
    };
    if name == INSPECT {
        return exact_keys(
            map,
            &[],
            &["after_key", "limit", "key", "language", "check"],
        ) && map
            .get("after_key")
            .is_none_or(|value| bounded(value, MAX_UI_KEY_BYTES, false))
            && map
                .get("key")
                .is_none_or(|value| bounded(value, MAX_UI_KEY_BYTES, false))
            && map.get("language").is_none_or(|value| {
                map.contains_key("key") && bounded(value, MAX_LANGUAGE_BYTES, false)
            })
            && map.get("limit").is_none_or(|value| {
                value
                    .as_u64()
                    .is_some_and(|n| (1..=MAX_KEY_PAGE).contains(&n))
            })
            && map.get("check").is_none_or(|value| {
                value.as_u64().is_some()
                    && !map.contains_key("key")
                    && !map.contains_key("after_key")
            })
            && (!map.contains_key("key")
                || !map.contains_key("after_key") && !map.contains_key("limit"));
    }

    let edit = &args["edit"];
    let Some(edit_fields) = edit.as_object() else {
        return false;
    };
    let fields: &[&str] = match edit["action"].as_str() {
        Some("add_language") => &["action", "language"],
        Some("add_key") => &["action", "key"],
        Some("set_translation") => &["action", "key", "language", "text"],
        Some("clear_translation") => &["action", "key", "language"],
        _ => return false,
    };
    exact_keys(
        map,
        &[
            "expected_session_token",
            "expected_revision",
            "expected_table_identity",
            "edit",
        ],
        &[],
    ) && bounded(&args["expected_session_token"], 256, false)
        && canonical_u64(&args["expected_revision"])
        && args["expected_table_identity"]
            .as_str()
            .is_some_and(|identity| {
                identity == "missing"
                    || identity.len() == 64
                        && identity
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            })
        && exact_keys(edit_fields, fields, &[])
        && edit_fields
            .get("language")
            .is_none_or(|value| bounded(value, MAX_LANGUAGE_BYTES, false))
        && edit_fields
            .get("key")
            .is_none_or(|value| bounded(value, MAX_UI_KEY_BYTES, false))
        && edit_fields
            .get("text")
            .is_none_or(|value| bounded(value, MAX_UI_TEXT_BYTES, true))
}

/// The `localization` object of `project_player_edit`'s profile.
pub(super) fn player_profile_schema() -> Value {
    let language = json!({"type":"string","minLength":1,"maxLength":MAX_LANGUAGE_BYTES});
    let mut schema = object_schema(
        json!({"default_language":language,"fallback_language":language,"fonts":{"type":"array","maxItems":rot_scene::localization::MAX_FONTS,"items":{"type":"string","minLength":1,"maxLength":512}},"directions":{"type":"object","maxProperties":rot_scene::localization::MAX_LANGUAGES,"additionalProperties":{"enum":["automatic","left_to_right","right_to_left"]}}}),
        vec![],
    );
    schema["description"] = json!("Language columns of strings.csv. default_language starts when no system language matches (omit for the first column); fallback_language fills keys the shown language lacks; fonts lists project font files (.ttf, .otf, .ttc) for game text in order; directions says which way a column reads when its tag (ar, he, fa) does not.");
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localization_catalog_forwards_only_explicit_guarded_edits() {
        let mut server = super::super::tests::ready();
        let mut forwarded = Vec::new();
        let mut bridge = |name: &str, args: &Value| {
            forwarded.push((name.to_owned(), args.clone()));
            json!({"ok":true,"result":{"session_token":"session","revision":"12"}})
        };
        let catalog = |action, name, arguments| {
            if action == "list" {
                json!({"action":action})
            } else if action == "describe" {
                json!({"action":action,"name":name})
            } else {
                json!({"action":action,"name":name,"arguments":arguments})
            }
        };
        let listed = super::super::tool_catalog::handle(
            &mut server,
            &catalog("list", "", json!({})),
            &mut bridge,
        );
        for name in [INSPECT, EDIT] {
            assert!(listed["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == name));
        }
        let described = super::super::tool_catalog::handle(
            &mut server,
            &catalog("describe", EDIT, json!({})),
            &mut bridge,
        );
        assert_eq!(
            described["result"]["inputSchema"]["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_table_identity",
                "edit"
            ])
        );
        let read = catalog("call", INSPECT, json!({"key":"menu.play","language":"fr"}));
        assert_eq!(
            super::super::tool_catalog::handle(&mut server, &read, &mut bridge)["ok"],
            true
        );
        let change = json!({
            "expected_session_token":"session",
            "expected_revision":"12",
            "expected_table_identity":"missing",
            "edit":{"action":"add_language","language":"Français"}
        });
        for (field, bad) in [
            ("expected_revision", json!("012")),
            ("expected_table_identity", json!("1")),
            (
                "edit",
                json!({"action":"clear_translation","key":"menu.play","language":"fr","path":"outside.csv"}),
            ),
        ] {
            let mut invalid = change.clone();
            invalid[field] = bad;
            let reply = super::super::tool_catalog::handle(
                &mut server,
                &catalog("call", EDIT, invalid),
                &mut bridge,
            );
            assert_eq!(reply["error"]["code"], "invalid_arguments");
        }
        for guard in [
            "expected_session_token",
            "expected_revision",
            "expected_table_identity",
        ] {
            let mut invalid = change.clone();
            invalid.as_object_mut().unwrap().remove(guard);
            let reply = super::super::tool_catalog::handle(
                &mut server,
                &catalog("call", EDIT, invalid),
                &mut bridge,
            );
            assert_eq!(reply["error"]["code"], "invalid_arguments");
        }
        let reply = super::super::tool_catalog::handle(
            &mut server,
            &catalog("call", EDIT, change.clone()),
            &mut bridge,
        );
        assert_eq!(reply["ok"], true);
        assert_eq!(
            forwarded,
            [
                (INSPECT.into(), read["arguments"].clone()),
                (EDIT.into(), change)
            ]
        );
    }

    #[test]
    fn the_check_page_takes_an_offset_and_a_limit_and_no_key() {
        assert!(valid(INSPECT, &json!({"check": 0})));
        assert!(valid(INSPECT, &json!({"check": 128, "limit": 64})));
        for bad in [
            json!({"check": -1}),
            json!({"check": "0"}),
            json!({"check": 0, "key": "menu.play"}),
            json!({"check": 0, "after_key": "menu.play"}),
            json!({"check": 0, "limit": 65}),
        ] {
            assert!(!valid(INSPECT, &bad), "{bad}");
        }
    }
}
