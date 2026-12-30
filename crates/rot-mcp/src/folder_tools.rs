//! Folders of the Hierarchy: one extended tool with an action.
use serde_json::{json, Value};
use std::collections::HashSet;

pub const NAME: &str = "scene_folder_edit";

fn id(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|id| rot_scene::validate_id(id).is_ok())
}

fn ids(value: &Value) -> bool {
    value.as_array().is_some_and(|ids| {
        let mut seen = HashSet::with_capacity(ids.len().min(256));
        (1..=256).contains(&ids.len())
            && ids
                .iter()
                .all(|value| id(value) && seen.insert(value.as_str()))
    })
}

pub fn valid(args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    // The keys each action needs, those it may have, and how many of the
    // latter.
    let (needs, may, count): (&[&str], &[&str], _) = match args["action"].as_str() {
        Some("create") => (&["name"], &["parent_id", "object_ids"], 0..=2),
        Some("rename") => (&["folder_id", "name"], &[], 0..=0),
        Some("delete") => (&["folder_id"], &[], 0..=0),
        Some("move") => (
            &["folder_id"],
            &["parent_id", "before_id", "after_id"],
            1..=1,
        ),
        Some("put") => (&["folder_id", "object_ids"], &[], 0..=0),
        _ => return false,
    };
    let guards = ["action", "expected_session_token", "expected_revision"];
    let required: Vec<&str> = guards.iter().chain(needs).copied().collect();
    let none_folder = args["action"] == "put";
    super::exact_keys(map, &required, may)
        && count.contains(&(map.len() - required.len()))
        && super::canonical_u64(&args["expected_revision"])
        && args["expected_session_token"]
            .as_str()
            .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && map.iter().all(|(key, value)| match key.as_str() {
            "folder_id" => id(value) || none_folder && value.is_null(),
            "parent_id" => id(value) || value.is_null(),
            "before_id" | "after_id" => id(value),
            "object_ids" => ids(value),
            "name" => value
                .as_str()
                .is_some_and(|name| !name.is_empty() && name.len() <= 128),
            _ => true,
        })
}

pub fn tool() -> Value {
    let id = json!({"type":"string","minLength":1,"maxLength":128});
    let or_null = |text: &str| json!({"type":["string","null"],"minLength":1,"maxLength":128,"description":text});
    json!({
        "name":NAME,
        "inputSchema":super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "action":{"enum":["create","rename","delete","move","put"],"description":"create: name, optional parent_id and object_ids. rename: folder_id, name. delete: folder_id; what is in it stays. move: folder_id and one of parent_id, before_id, after_id. put: object_ids and folder_id."},
            "folder_id":or_null("From folders in scene_inspect. For put, null takes the objects out of their folder."),
            "name":id,
            "parent_id":or_null("The folder to be in, last. Null is the top."),
            "before_id":{"type":"string","minLength":1,"maxLength":128,"description":"A folder to be listed before."},
            "after_id":{"type":"string","minLength":1,"maxLength":128,"description":"A folder to be listed after."},
            "object_ids":{"type":"array","items":id,"minItems":1,"maxItems":256,"uniqueItems":true},
        }), vec!["expected_session_token","expected_revision","action"]),
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_action_takes_its_own_fields() {
        let args = |fields: Value| {
            let mut args = json!({"expected_session_token":"session","expected_revision":"0"});
            args.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            args
        };
        for fields in [
            json!({"action":"create","name":"Lights"}),
            json!({"action":"create","name":"Lights","parent_id":null,"object_ids":["lamp"]}),
            json!({"action":"rename","folder_id":"f","name":"Lights"}),
            json!({"action":"delete","folder_id":"f"}),
            json!({"action":"move","folder_id":"f","parent_id":null}),
            json!({"action":"move","folder_id":"f","before_id":"g"}),
            json!({"action":"put","folder_id":null,"object_ids":["lamp","sun"]}),
        ] {
            assert!(valid(&args(fields.clone())), "{fields}");
        }
        for fields in [
            json!({}),
            json!({"action":"open","folder_id":"f"}),
            json!({"action":"create"}),
            json!({"action":"create","name":""}),
            json!({"action":"create","name":"Lights","folder_id":"f"}),
            json!({"action":"create","name":"Lights","object_ids":["lamp","lamp"]}),
            json!({"action":"delete","folder_id":null}),
            json!({"action":"move","folder_id":"f"}),
            json!({"action":"move","folder_id":"f","before_id":"g","after_id":"h"}),
            json!({"action":"move","folder_id":"f","before_id":null}),
            json!({"action":"put","folder_id":"f","object_ids":[]}),
            json!({"action":"put","object_ids":["lamp"]}),
        ] {
            assert!(!valid(&args(fields.clone())), "{fields}");
        }
        assert!(!super::super::tool_catalog::advertised(NAME));
    }
}
