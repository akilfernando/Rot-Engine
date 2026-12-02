use rot_scene::timeline::MAX_TIMELINE_DURATION;
use serde_json::{json, Value};

pub(super) const SHOT_INSPECT: &str = "scene_timeline_shot_inspect";
const FIELDS: &[&str] = &[
    "expected_session_token",
    "expected_revision",
    "object_id",
    "component_id",
    "seconds",
];

pub(super) fn definition() -> Value {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    json!({
        "name":SHOT_INSPECT,
        "inputSchema":super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "object_id":id,
            "component_id":id,
            "seconds":{"type":"number","minimum":0,"maximum":MAX_TIMELINE_DURATION},
        }),FIELDS.to_vec()),
        "annotations":{"readOnlyHint":true,"openWorldHint":false},
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        super::exact_keys(fields, FIELDS, &[])
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|token| !token.is_empty() && token.len() <= 256)
            && super::canonical_u64(&args["expected_revision"])
            && super::material_tools::valid_id(&args["object_id"])
            && super::material_tools::valid_id(&args["component_id"])
            && args["seconds"]
                .as_f64()
                .is_some_and(|seconds| (0.0..=f64::from(MAX_TIMELINE_DURATION)).contains(&seconds))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_shot_is_read_only_and_only_forwards_explicit_guards() {
        let mut server = super::super::tests::ready();
        let mut unexpected = |_: &str, _: &Value| panic!("no editor request expected");
        let describe = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":SHOT_INSPECT}),
            &mut unexpected,
        );
        assert_eq!(describe["result"]["annotations"]["readOnlyHint"], true);
        assert_eq!(describe["result"]["inputSchema"]["required"], json!(FIELDS));
        assert!(!super::super::tool_catalog::advertised(SHOT_INSPECT));

        let call = |arguments| json!({"action":"call","name":SHOT_INSPECT,"arguments":arguments});
        let args = json!({
            "expected_session_token":"scene", "expected_revision":"12",
            "object_id":"director", "component_id":"arrival-timeline", "seconds":4.0,
        });
        for missing in FIELDS {
            let mut invalid = args.clone();
            invalid.as_object_mut().unwrap().remove(*missing);
            let result =
                super::super::tool_catalog::handle(&mut server, &call(invalid), &mut unexpected);
            assert_eq!(result["error"]["code"], "invalid_arguments", "{missing}");
        }
        for seconds in [json!(-1), json!(3601), json!("4.0"), Value::Null] {
            let mut invalid = args.clone();
            invalid["seconds"] = seconds;
            assert!(!valid(&invalid));
        }
        let mut bridge = |operation: &str, supplied: &Value| {
            assert_eq!(operation, SHOT_INSPECT);
            assert_eq!(supplied, &args);
            json!({"ok":false, "error":{"code":"stale_revision"}})
        };
        let result =
            super::super::tool_catalog::handle(&mut server, &call(args.clone()), &mut bridge);
        assert_eq!(result["error"]["code"], "stale_revision");
    }
}
