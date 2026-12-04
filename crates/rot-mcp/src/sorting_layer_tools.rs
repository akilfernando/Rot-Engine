//! `project_sorting_layers_set`: replace the project's Sorting Layers.
//! Callable by name and through `rot_tools`; not in the advertised list.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const SET: &str = "project_sorting_layers_set";
const MAX_LAYERS: usize = 32;
const MAX_NAME: usize = 128;

pub(super) fn supported(name: &str) -> bool {
    name == SET
}

pub(super) fn list() -> Vec<Value> {
    let layer = object_schema(
        json!({
            "id":{"type":"integer","minimum":0,"maximum":u32::MAX,
                "description":"Keep an existing layer's ID; omit it for a new layer."},
            "name":{"type":"string","minLength":1,"maxLength":MAX_NAME}
        }),
        vec!["name"],
    );
    let schema = object_schema(
        json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "layers":{"type":"array","minItems":1,"maxItems":MAX_LAYERS,"items":layer,
                "description":"Every layer in draw order, back first. Must hold Default (id 0). A layer left out is removed; its draws draw on Default."}
        }),
        vec!["expected_session_token", "expected_revision", "layers"],
    );
    vec![json!({"name":SET,"inputSchema":schema,
        "annotations":{"readOnlyHint":false,"openWorldHint":false}})]
}

pub(super) fn valid(args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    exact_keys(
        map,
        &["expected_session_token", "expected_revision", "layers"],
        &[],
    ) && args["expected_session_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && canonical_u64(&args["expected_revision"])
        && args["layers"].as_array().is_some_and(|layers| {
            (1..=MAX_LAYERS).contains(&layers.len())
                && layers.iter().all(|layer| {
                    layer.as_object().is_some_and(|fields| {
                        exact_keys(fields, &["name"], &["id"])
                            && fields["name"]
                                .as_str()
                                .is_some_and(|name| !name.is_empty() && name.len() <= MAX_NAME)
                            && fields.get("id").is_none_or(|id| {
                                id.as_u64().is_some_and(|id| id <= u64::from(u32::MAX))
                            })
                    })
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorting_layer_arguments_are_checked() {
        let good = json!({"expected_session_token":"s","expected_revision":"3",
            "layers":[{"name":"Background"},{"id":0,"name":"Default"}]});
        assert!(valid(&good));
        for bad in [
            json!({"expected_session_token":"s","expected_revision":"3","layers":[]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "layers":[{"id":-1,"name":"Default"}]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "layers":[{"name":""}]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "layers":[{"name":"A","order":1}]}),
            json!({"expected_revision":"3","layers":[{"name":"Default"}]}),
        ] {
            assert!(!valid(&bad), "{bad}");
        }
        assert_eq!(list()[0]["name"], SET);
    }
}
