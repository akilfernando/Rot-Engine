use serde_json::{json, Value};

pub(super) const BAKE: &str = "scene_reflection_probe_bake";
const FIELDS: &[&str] = &[
    "expected_session_token",
    "expected_revision",
    "expected_asset_revision",
    "object_id",
    "component_id",
];

pub(super) fn definition() -> Value {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    json!({
        "name": BAKE,
        "description": "",
        "inputSchema": super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":revision,
            "expected_asset_revision":revision,
            "object_id":id,
            "component_id":id,
        }), FIELDS.to_vec()),
        "annotations": {"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        super::exact_keys(fields, FIELDS, &[])
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            && super::canonical_u64(&args["expected_revision"])
            && super::canonical_u64(&args["expected_asset_revision"])
            && super::material_tools::valid_id(&args["object_id"])
            && super::material_tools::valid_id(&args["component_id"])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflection_bake_is_discoverable_and_requires_explicit_guards() {
        let mut server = super::super::tests::ready();
        let described = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":BAKE}),
            &mut |_, _| panic!("discovery should not contact the editor"),
        );
        assert_eq!(
            described["result"]["inputSchema"]["required"],
            json!(FIELDS)
        );
        let args = json!({
            "expected_session_token":"token","expected_revision":"0","expected_asset_revision":"4",
            "object_id":"room","component_id":"probe",
        });
        assert!(valid(&args));
        for field in FIELDS {
            let mut invalid = args.clone();
            invalid.as_object_mut().unwrap().remove(*field);
            assert!(!valid(&invalid), "{field}");
        }
        let mut invalid = args.clone();
        invalid["expected_asset_revision"] = json!("04");
        assert!(!valid(&invalid));
        invalid = args;
        invalid["path"] = json!("outside.hdr");
        assert!(!valid(&invalid));
    }
}
