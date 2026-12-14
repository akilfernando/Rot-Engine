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

pub(super) const LIGHT_BAKE: &str = "scene_light_probe_bake";
const LIGHT_REQUIRED: &[&str] = &["expected_session_token", "expected_revision"];
const LIGHT_TARGET: &[&str] = &["object_id", "component_id"];

/// Bake one Light Probe, or every enabled one when the target is left out.
pub(super) fn light_definition() -> Value {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    json!({
        "name": LIGHT_BAKE,
        "description": "",
        "inputSchema": super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":revision,
            "object_id":id,
            "component_id":id,
        }), LIGHT_REQUIRED.to_vec()),
        "annotations": {"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}
    })
}

pub(super) fn light_valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        super::exact_keys(fields, LIGHT_REQUIRED, LIGHT_TARGET)
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            && super::canonical_u64(&args["expected_revision"])
            && match (fields.get("object_id"), fields.get("component_id")) {
                (None, None) => true,
                (Some(object), Some(component)) => {
                    super::material_tools::valid_id(object)
                        && super::material_tools::valid_id(component)
                }
                _ => false,
            }
    })
}

pub(super) const LIGHTING_BAKE: &str = "scene_lighting_bake";

/// Bake the sky and bounce light of the open scene's static scenery.
pub(super) fn lighting_definition() -> Value {
    let revision = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    json!({
        "name": LIGHTING_BAKE,
        "description": "",
        "inputSchema": super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":revision,
        }), LIGHT_REQUIRED.to_vec()),
        "annotations": {"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}
    })
}

pub(super) fn lighting_valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        super::exact_keys(fields, LIGHT_REQUIRED, &[])
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            && super::canonical_u64(&args["expected_revision"])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_bake_is_discoverable_but_not_advertised() {
        let mut server = super::super::tests::ready();
        let described = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":LIGHTING_BAKE}),
            &mut |_, _| panic!("discovery should not contact the editor"),
        );
        assert_eq!(
            described["result"]["inputSchema"]["required"],
            json!(LIGHT_REQUIRED)
        );
        assert!(!super::super::tool_catalog::advertised(LIGHTING_BAKE));
        let args = json!({"expected_session_token":"token","expected_revision":"3"});
        assert!(lighting_valid(&args));
        for field in LIGHT_REQUIRED {
            let mut invalid = args.clone();
            invalid.as_object_mut().unwrap().remove(*field);
            assert!(!lighting_valid(&invalid), "{field}");
        }
        let mut invalid = args.clone();
        invalid["object_id"] = json!("room");
        assert!(!lighting_valid(&invalid));
        invalid = args;
        invalid["expected_revision"] = json!("03");
        assert!(!lighting_valid(&invalid));
    }

    #[test]
    fn light_probe_bake_is_discoverable_and_takes_one_probe_or_all() {
        let mut server = super::super::tests::ready();
        let described = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":LIGHT_BAKE}),
            &mut |_, _| panic!("discovery should not contact the editor"),
        );
        assert_eq!(
            described["result"]["inputSchema"]["required"],
            json!(LIGHT_REQUIRED)
        );
        let all = json!({"expected_session_token":"token","expected_revision":"3"});
        assert!(light_valid(&all));
        let mut one = all.clone();
        one["object_id"] = json!("kiln");
        assert!(!light_valid(&one), "an owner needs its component");
        one["component_id"] = json!("light");
        assert!(light_valid(&one));
        for field in LIGHT_REQUIRED {
            let mut invalid = one.clone();
            invalid.as_object_mut().unwrap().remove(*field);
            assert!(!light_valid(&invalid), "{field}");
        }
        let mut invalid = one.clone();
        invalid["expected_asset_revision"] = json!("4");
        assert!(!light_valid(&invalid));
        invalid = one;
        invalid["component_id"] = json!("../probe");
        assert!(!light_valid(&invalid));
    }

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
