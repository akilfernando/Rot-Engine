//! `project_lua_completion_write`: write the project's Lua completion files.
//! Callable by name and through `rot_tools`; not in the advertised list.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const WRITE: &str = "project_lua_completion_write";
const FIELDS: &[&str] = &["expected_session_token", "expected_revision"];

pub(super) fn definition() -> Value {
    json!({
        "name":WRITE,
        "inputSchema":object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
        }), FIELDS.to_vec()),
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false},
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        exact_keys(fields, FIELDS, &[])
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|token| !token.is_empty() && token.len() <= 256)
            && canonical_u64(&args["expected_revision"])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_completion_arguments_are_only_the_guards() {
        assert!(valid(
            &json!({"expected_session_token":"s","expected_revision":"3"})
        ));
        for bad in [
            json!({}),
            json!({"expected_session_token":"","expected_revision":"3"}),
            json!({"expected_session_token":"s","expected_revision":"03"}),
            json!({"expected_session_token":"s","expected_revision":"3","replace":true}),
        ] {
            assert!(!valid(&bad), "{bad}");
        }
    }
}
