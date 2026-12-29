//! `project_shader_values_set`: replace the project's Shader Values.
//! Callable by name and through `rot_tools`; not in the advertised list.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const SET: &str = "project_shader_values_set";
const MAX_VALUES: usize = 8;
const MAX_NAME: usize = 64;
/// Each type's name and how many numbers its default has.
const TYPES: [(&str, usize); 5] = [
    ("number", 1),
    ("vector2", 2),
    ("vector3", 3),
    ("vector4", 4),
    ("color", 3),
];

pub(super) fn supported(name: &str) -> bool {
    name == SET
}

pub(super) fn list() -> Vec<Value> {
    let value = object_schema(
        json!({
            "name":{"type":"string","minLength":1,"maxLength":MAX_NAME,
                "description":"Letters, digits and _, not starting with a digit, and no WGSL word."},
            "type":{"type":"string","enum":TYPES.map(|(name, _)| name)},
            "default":{"type":["number","array"],"items":{"type":"number"},"maxItems":4,
                "description":"A number, or an array of the type's 2 to 4 numbers. A color is linear RGB."}
        }),
        vec!["name", "type", "default"],
    );
    let schema = object_schema(
        json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "values":{"type":"array","maxItems":MAX_VALUES,"items":value,
                "description":"Every Shader Value, in order. A material whose shader reads one left out draws as built in until it is back."}
        }),
        vec!["expected_session_token", "expected_revision", "values"],
    );
    vec![json!({"name":SET,"inputSchema":schema,
        "annotations":{"readOnlyHint":false,"openWorldHint":false}})]
}

fn finite(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|number| (number as f32).is_finite())
}

pub(super) fn valid(args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    exact_keys(
        map,
        &["expected_session_token", "expected_revision", "values"],
        &[],
    ) && args["expected_session_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && canonical_u64(&args["expected_revision"])
        && args["values"].as_array().is_some_and(|values| {
            values.len() <= MAX_VALUES
                && values.iter().all(|value| {
                    value.as_object().is_some_and(|fields| {
                        exact_keys(fields, &["name", "type", "default"], &[])
                            && fields["name"]
                                .as_str()
                                .is_some_and(|name| !name.is_empty() && name.len() <= MAX_NAME)
                            && TYPES.iter().any(|(name, lanes)| {
                                fields["type"] == *name
                                    && match &fields["default"] {
                                        Value::Array(numbers) => {
                                            *lanes > 1
                                                && numbers.len() == *lanes
                                                && numbers.iter().all(finite)
                                        }
                                        number => *lanes == 1 && finite(number),
                                    }
                            })
                    })
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_value_arguments_are_checked() {
        let with = |values: Value| json!({"expected_session_token":"s","expected_revision":"3","values":values});
        assert!(valid(&with(json!([
            {"name":"wetness","type":"number","default":0},
            {"name":"sun_tint","type":"color","default":[1,0.5,0.25]},
            {"name":"flow","type":"vector2","default":[1,0]}
        ]))));
        assert!(valid(&with(json!([]))));
        let nine: Vec<_> = (0..9)
            .map(|n| json!({"name":format!("v{n}"),"type":"number","default":0}))
            .collect();
        for bad in [
            with(json!([{"name":"a","type":"number","default":[0]}])),
            with(json!([{"name":"a","type":"color","default":[0,0]}])),
            with(json!([{"name":"a","type":"color","default":0}])),
            with(json!([{"name":"a","type":"number","default":1e60}])),
            with(json!([{"name":"a","type":"boolean","default":true}])),
            with(json!([{"name":"","type":"number","default":0}])),
            with(json!([{"name":"a","type":"number"}])),
            with(json!(nine)),
            json!({"expected_revision":"3","values":[]}),
        ] {
            assert!(!valid(&bad), "{bad}");
        }
        assert_eq!(list()[0]["name"], SET);
    }
}
