//! `project_game_variables_set`: replace the project's Game Variables.
//! Callable by name and through `rot_tools`; not in the advertised list.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const SET: &str = "project_game_variables_set";
const MAX_VARIABLES: usize = 64;
const MAX_NAME: usize = 64;
const MAX_TEXT: usize = 4096;

pub(super) fn supported(name: &str) -> bool {
    name == SET
}

pub(super) fn list() -> Vec<Value> {
    let variable = object_schema(
        json!({
            "name":{"type":"string","minLength":1,"maxLength":MAX_NAME,
                "description":"Letters, digits and _, not starting with a digit."},
            "type":{"type":"string","enum":["number","boolean","text"]},
            "default":{"type":["number","boolean","string"],
                "description":"A value of the variable's type."}
        }),
        vec!["name", "type", "default"],
    );
    let schema = object_schema(
        json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "variables":{"type":"array","maxItems":MAX_VARIABLES,"items":variable,
                "description":"Every Game Variable, in order. A variable left out is removed; scripts that read it stop with an error naming it."}
        }),
        vec!["expected_session_token", "expected_revision", "variables"],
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
        &["expected_session_token", "expected_revision", "variables"],
        &[],
    ) && args["expected_session_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && canonical_u64(&args["expected_revision"])
        && args["variables"].as_array().is_some_and(|variables| {
            variables.len() <= MAX_VARIABLES
                && variables.iter().all(|variable| {
                    variable.as_object().is_some_and(|fields| {
                        exact_keys(fields, &["name", "type", "default"], &[])
                            && fields["name"]
                                .as_str()
                                .is_some_and(|name| !name.is_empty() && name.len() <= MAX_NAME)
                            && match (fields["type"].as_str(), &fields["default"]) {
                                (Some("number"), Value::Number(number)) => {
                                    number.as_f64().is_some_and(f64::is_finite)
                                }
                                (Some("boolean"), Value::Bool(_)) => true,
                                (Some("text"), Value::String(text)) => text.len() <= MAX_TEXT,
                                _ => false,
                            }
                    })
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_variable_arguments_are_checked() {
        let good = json!({"expected_session_token":"s","expected_revision":"3",
            "variables":[{"name":"presses","type":"number","default":0},
                {"name":"door_open","type":"boolean","default":false},
                {"name":"player","type":"text","default":"Ana"}]});
        assert!(valid(&good));
        assert!(valid(
            &json!({"expected_session_token":"s","expected_revision":"3","variables":[]})
        ));
        for bad in [
            json!({"expected_session_token":"s","expected_revision":"3",
                "variables":[{"name":"a","type":"number","default":"0"}]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "variables":[{"name":"a","type":"vector","default":0}]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "variables":[{"name":"","type":"number","default":0}]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "variables":[{"name":"a","type":"number"}]}),
            json!({"expected_session_token":"s","expected_revision":"3",
                "variables":[{"name":"a","type":"number","default":0,"value":1}]}),
            json!({"expected_revision":"3","variables":[]}),
        ] {
            assert!(!valid(&bad), "{bad}");
        }
        assert_eq!(list()[0]["name"], SET);
    }
}
