//! Strict bounded schemas for editor-owned transient inspection and framing.
use serde_json::{json, Map, Value};

pub fn supported(name: &str) -> bool {
    matches!(name, "viewport_inspect" | "viewport_frame")
}

fn fields(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "viewport_inspect" => Some(&[]),
        "viewport_frame" => Some(&[
            "expected_session_token",
            "expected_revision",
            "object_id",
            "direction",
            "saved_view",
        ]),
        _ => None,
    }
}

pub fn list() -> Vec<Value> {
    [
        ("viewport_inspect", "Inspect Scene or Game. Defaults to the last focused visible view."),
        ("viewport_frame", "Frame a visible v23 object and its descendants in the editor."),
    ].into_iter().map(|(name, description)| {
        let mut properties = Map::new();
        for field in fields(name).unwrap() {
            let schema = match *field {
                "expected_session_token" => json!({"type":"string","minLength":1,"maxLength":256}),
                "expected_revision" => json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20}),
                "object_id" => json!({"type":"string","minLength":1,"maxLength":128}),
                "direction" => json!({"enum":["front","side","top"]}),
                "saved_view" => json!({"type":"string","maxLength":40}),
                _ => unreachable!(),
            };
            properties.insert((*field).into(), schema);
        }
        if name == "viewport_inspect" {
            properties.insert("view".into(), view_schema());
        }
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required(name),"additionalProperties":false},"annotations":{"readOnlyHint":name=="viewport_inspect","openWorldHint":false}})
    }).collect()
}

/// A frame names an object and a direction, or a saved view.
fn required(name: &str) -> &'static [&'static str] {
    match name {
        "viewport_frame" => &["expected_session_token", "expected_revision"],
        _ => &[],
    }
}

pub fn valid(name: &str, args: &Value) -> bool {
    let Some(fields) = fields(name) else {
        return false;
    };
    let Some(map) = args.as_object() else {
        return false;
    };
    if name == "viewport_inspect" {
        return super::exact_keys(map, fields, &["view"]) && valid_view(args);
    }
    let guards = args["expected_session_token"]
        .as_str()
        .is_some_and(|s| !s.is_empty() && s.len() <= 256)
        && super::canonical_u64(&args["expected_revision"]);
    if map.contains_key("saved_view") {
        return guards
            && super::exact_keys(map, &fields[..2], &["saved_view"])
            && args["saved_view"]
                .as_str()
                .is_some_and(|name| !name.trim().is_empty() && name.chars().count() <= 40);
    }
    guards
        && super::exact_keys(map, &fields[..4], &[])
        && args["object_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id.len() <= 128)
        && matches!(args["direction"].as_str(), Some("front" | "side" | "top"))
}

pub(super) fn view_schema() -> Value {
    json!({"enum":["scene","game"]})
}

pub(super) fn valid_view(args: &Value) -> bool {
    args.get("view")
        .is_none_or(|view| matches!(view.as_str(), Some("scene" | "game")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_view_schema_validates_inspect_and_frame() {
        assert!(valid("viewport_inspect", &json!({})));
        assert!(valid("viewport_inspect", &json!({"view":"game"})));
        assert!(!valid(
            "viewport_inspect",
            &json!({"view":"camera_preview"})
        ));
        assert!(!valid("viewport_inspect", &json!({"view":null})));
        assert!(!valid("viewport_inspect", &json!({"path":"anything"})));
        let args = json!({
            "expected_session_token":"s",
            "expected_revision":"0",
            "object_id":"cube",
            "direction":"front"
        });
        assert!(valid("viewport_frame", &args));
        for (field, bad) in [
            ("expected_revision", json!("01")),
            ("direction", json!("back")),
            ("object_id", json!("")),
        ] {
            let mut invalid = args.clone();
            invalid[field] = bad;
            assert!(!valid("viewport_frame", &invalid));
        }
        let view = json!({
            "expected_session_token":"s",
            "expected_revision":"0",
            "saved_view":"Front door"
        });
        assert!(valid("viewport_frame", &view));
        let mut both = view.clone();
        both["object_id"] = json!("cube");
        assert!(!valid("viewport_frame", &both));
        for bad in [json!(" "), json!("x".repeat(41)), json!(3)] {
            let mut invalid = view.clone();
            invalid["saved_view"] = bad;
            assert!(!valid("viewport_frame", &invalid));
        }
        let mut half = args.clone();
        half.as_object_mut().unwrap().remove("direction");
        assert!(!valid("viewport_frame", &half));
        for legacy in ["viewport_camera", "viewport_player_view", "scene_select"] {
            assert!(!supported(legacy));
            assert!(!valid(legacy, &json!({})));
        }
    }
}
