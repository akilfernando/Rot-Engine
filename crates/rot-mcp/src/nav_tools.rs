//! `scene_nav_path`: a path through the scene as authored, as a script's
//! `host.nav.path` finds it. Callable through `rot_tools`; not advertised.
use serde_json::{json, Value};

pub(super) const PATH: &str = "scene_nav_path";
const REQUIRED: &[&str] = &["expected_session_token", "expected_revision", "from", "to"];
const OPTIONAL: &[&str] = &["radius", "agent_component_id"];
/// Points within this many units of 0, as `host.nav` takes them.
const MAX_COORDINATE: f64 = 1.0e6;

pub(super) fn definition() -> Value {
    let point = json!({"type":"array","minItems":3,"maxItems":3,
        "items":{"type":"number","minimum":-MAX_COORDINATE,"maximum":MAX_COORDINATE}});
    json!({
        "name":PATH,
        "inputSchema":super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "from":point,
            "to":point,
            "radius":{"type":"number","minimum":0.05,"maximum":100},
            "agent_component_id":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"},
        }),REQUIRED.to_vec()),
        "annotations":{"readOnlyHint":true,"openWorldHint":false},
    })
}

fn point(value: &Value) -> bool {
    value.as_array().is_some_and(|values| {
        values.len() == 3
            && values.iter().all(|value| {
                value
                    .as_f64()
                    .is_some_and(|value| value.is_finite() && value.abs() <= MAX_COORDINATE)
            })
    })
}

pub(super) fn valid(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        super::exact_keys(fields, REQUIRED, OPTIONAL)
            && !(fields.contains_key("radius") && fields.contains_key("agent_component_id"))
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|token| !token.is_empty() && token.len() <= 256)
            && super::canonical_u64(&args["expected_revision"])
            && point(&args["from"])
            && point(&args["to"])
            && fields.get("radius").is_none_or(|radius| {
                radius
                    .as_f64()
                    .is_some_and(|radius| (0.05..=100.0).contains(&radius))
            })
            && fields
                .get("agent_component_id")
                .is_none_or(super::material_tools::valid_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_path_is_hidden_read_only_and_checks_its_arguments() {
        let mut server = super::super::tests::ready();
        let mut unexpected = |_: &str, _: &Value| panic!("no editor request expected");
        let describe = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":PATH}),
            &mut unexpected,
        );
        assert_eq!(describe["result"]["annotations"]["readOnlyHint"], true);
        assert_eq!(
            describe["result"]["inputSchema"]["required"],
            json!(REQUIRED)
        );
        assert!(!super::super::tool_catalog::advertised(PATH));

        let call = |arguments| json!({"action":"call","name":PATH,"arguments":arguments});
        let args = json!({
            "expected_session_token":"scene", "expected_revision":"3",
            "from":[-6, 0, 0], "to":[6, 0.5, 0],
        });
        let mut refused = vec![];
        for missing in REQUIRED {
            let mut invalid = args.clone();
            invalid.as_object_mut().unwrap().remove(*missing);
            refused.push(invalid);
        }
        for (field, value) in [
            ("from", json!([0, 0])),
            ("to", json!([0, 0, "1"])),
            ("to", json!([0, 0, 2e6])),
            ("radius", json!(0.01)),
            ("radius", json!(101)),
            ("agent_component_id", json!("no spaces")),
            ("speed", json!(1)),
        ] {
            let mut invalid = args.clone();
            invalid[field] = value;
            refused.push(invalid);
        }
        let mut both = args.clone();
        both["radius"] = json!(1);
        both["agent_component_id"] = json!("walker-nav");
        refused.push(both);
        for invalid in refused {
            let result = super::super::tool_catalog::handle(
                &mut server,
                &call(invalid.clone()),
                &mut unexpected,
            );
            assert_eq!(result["error"]["code"], "invalid_arguments", "{invalid}");
        }
        for extra in [
            json!({"radius":0.5}),
            json!({"agent_component_id":"walker-nav"}),
        ] {
            let mut accepted = args.clone();
            for (key, value) in extra.as_object().unwrap() {
                accepted[key] = value.clone();
            }
            assert!(valid(&accepted), "{accepted}");
        }
        let mut bridge = |operation: &str, supplied: &Value| {
            assert_eq!(operation, PATH);
            assert_eq!(supplied, &args);
            json!({"ok":true, "result":{"status":"complete", "points":[], "length":12.0}})
        };
        let result =
            super::super::tool_catalog::handle(&mut server, &call(args.clone()), &mut bridge);
        assert_eq!(result["result"]["status"], "complete", "{result}");
    }
}
