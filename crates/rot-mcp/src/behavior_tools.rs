//! Bounded data authoring only; execution remains an editor-owned asynchronous workflow.
use serde_json::{json, Map, Value};
const TOOLS: &[(&str, &str, &[&str])] = &[
    ("behavior_inspect","Page through the project's action definitions with binding warnings, at most 16 rows.",&["kind"]),
    ("behavior_action","Read one complete project action definition under current session/revision authority, with any Linux player F11 conflict.",&["action_id"]),
    ("behavior_action_set","Replace/upsert a complete authored action definition. At most 256 actions and 16 total keys per action. Left/right Shift, Ctrl, and Alt can be bound individually. Button actions accept mouse_buttons and gamepad_buttons. Axes accept mouse, sensitivity and a gamepad axis. 2D axes (axis2d) accept up, down, left and right keys, a stick and mouse motion. Buttons accept an interaction (hold, tap, double_tap); axes accept processors. Cross-action key sharing is allowed. Repeated/opposite keys and reserved Escape/Tab reject. F11 is preserved with a warning because the Linux player consumes it for fullscreen. Edits the project map in .rot-project.json as one shared Undo step; the scene is unchanged. Clean human drafts required; live runtime map stays immutable until Reset.",&["action_id","definition"]),
    ("behavior_action_remove","Remove one project action definition through shared Undo; Undo restores it. Existing script references remain available for repair; no live runtime map mutation.",&["action_id"]),
];
pub fn supported(name: &str) -> bool {
    TOOLS.iter().any(|t| t.0 == name)
}
fn fields(name: &str) -> Option<Vec<&'static str>> {
    let mut fields = TOOLS.iter().find(|t| t.0 == name)?.2.to_vec();
    if name != "behavior_inspect" {
        fields.extend(["expected_session_token", "expected_revision"]);
    }
    Some(fields)
}
fn optional(name: &str) -> &'static [&'static str] {
    match name {
        "behavior_inspect" => &["offset"],
        _ => &[],
    }
}
fn action_keys_schema() -> Value {
    json!({"type":"array","maxItems":rot_scene::input::MAX_KEYS_PER_ACTION,"items":{"type":"string","minLength":1,"maxLength":16,"pattern":"^[a-z0-9_]+$"},
        "description":"Logical IDs: a..z, 0..9, arrow_left/right/up/down, space, enter, backspace, delete, insert, home, end, page_up/down, f1..f12. Escape/Tab are reserved. F11 is valid in saved maps but toggles fullscreen in the Linux player. The sided modifiers are left_shift, right_shift, left_ctrl, right_ctrl, left_alt, and right_alt. Each key is an independent source. Empty means unbound. The editor validates membership, repeats and axis overlap."})
}
fn gamepad_buttons() -> impl Iterator<Item = &'static str> {
    rot_scene::input::GamepadButton::ALL
        .iter()
        .map(|button| button.id())
}
fn gamepad_axes() -> impl Iterator<Item = &'static str> {
    rot_scene::input::GamepadAxis::ALL
        .iter()
        .map(|axis| axis.id())
}
fn action_definition_schema() -> Value {
    super::object_schema(
        json!({
            "label":{"type":["string","null"],"minLength":1,"maxLength":128,
                "description":"Optional display label;1..128 UTF-8 bytes without surrounding whitespace or controls."},
            "set":{"type":["string","null"],"minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.-]+$",
                "description":"Optional control set. Scripts turn a set off and on with host.disable_control_set and host.enable_control_set."},
            "interaction":super::object_schema(json!({"type":{"enum":["hold","tap","double_tap"]},"seconds":{"type":"number","minimum":0.05,"maximum":10}}),vec!["type"]),
            "processors":super::object_schema(json!({"invert":{"type":"boolean"},"invert_y":{"type":"boolean"},"scale":{"type":"number"},"dead_zone":{"type":"number","minimum":0,"maximum":1}}),vec![]),
            "kind":{"oneOf":[
                super::object_schema(json!({"type":{"const":"button"},"keys":action_keys_schema(),"mouse_buttons":{"type":"array","maxItems":3,"uniqueItems":true,"items":{"enum":["left","right","middle"]}},"gamepad_buttons":{"type":"array","maxItems":rot_scene::input::GamepadButton::ALL.len(),"uniqueItems":true,"items":{"enum":gamepad_buttons().collect::<Vec<_>>()}},"primary_mouse":{"type":"boolean","deprecated":true,"description":"Legacy alias for Left Mouse."}}), vec!["type","keys"]),
                super::object_schema(json!({"type":{"const":"axis1d"},"negative":action_keys_schema(),"positive":action_keys_schema(),"mouse":{"enum":["x","y","scroll",null]},"gamepad":{"enum":gamepad_axes().map(Some).chain([None]).collect::<Vec<_>>() },"sensitivity":{"type":"number","default":1.0,"description":"Scale the mouse delta only. Negative values invert it."}}), vec!["type","negative","positive"]),
                super::object_schema(json!({"type":{"const":"axis2d"},"up":action_keys_schema(),"down":action_keys_schema(),"left":action_keys_schema(),"right":action_keys_schema(),"stick":{"enum":["left","right",null]},"mouse":{"type":"boolean","default":false,"description":"Add mouse motion; up is positive y."},"sensitivity":{"type":"number","default":1.0,"description":"Scale the mouse motion only."}}), vec!["type","up","down","left","right"])
            ],"description":"Complete typed binding; present arrays are required. Axis directions share the total key limit. Opposite held directions cancel; the scaled mouse delta is added. An axis2d reads x right and y up; keys and the stick give at most length 1."}
        }),
        vec!["kind"],
    )
}
// Structural wire bounds only. Shared Session validation owns the finite key
// vocabulary, reserved keys, duplicates/overlap and display-label semantics.
fn valid_action_keys(value: &Value) -> bool {
    value.as_array().is_some_and(|keys| {
        keys.len() <= rot_scene::input::MAX_KEYS_PER_ACTION
            && keys.iter().all(|key| {
                key.as_str().is_some_and(|key| {
                    !key.is_empty()
                        && key.len() <= 16
                        && key.bytes().all(|byte| {
                            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                        })
                })
            })
    })
}
fn valid_action_definition(value: &Value) -> bool {
    value.as_object().is_some_and(|definition| {
        if !super::exact_keys(
            definition,
            &["kind"],
            &["label", "set", "interaction", "processors"],
        ) || !definition
            .get("interaction")
            .is_none_or(|value| value.is_null() || valid_interaction(value))
            || !definition.get("processors").is_none_or(valid_processors)
            || !definition.get("label").is_none_or(|label| {
                label.is_null() || label.as_str().is_some_and(|label| label.len() <= 128)
            })
            || !definition.get("set").is_none_or(|set| {
                set.is_null()
                    || set
                        .as_str()
                        .is_some_and(|set| rot_scene::validate_id(set).is_ok())
            })
        {
            return false;
        }
        definition["kind"].as_object().is_some_and(|kind| {
            match kind.get("type").and_then(Value::as_str) {
                Some("button") => {
                    super::exact_keys(
                        kind,
                        &["type", "keys"],
                        &["mouse_buttons", "primary_mouse", "gamepad_buttons"],
                    ) && kind.get("primary_mouse").is_none_or(Value::is_boolean)
                        && kind.get("gamepad_buttons").is_none_or(|value| {
                            value.as_array().is_some_and(|buttons| {
                                buttons.len() <= rot_scene::input::GamepadButton::ALL.len()
                                    && buttons.iter().all(|button| {
                                        button.as_str().is_some_and(|id| {
                                            gamepad_buttons().any(|valid| valid == id)
                                        })
                                    })
                            })
                        })
                        && kind.get("mouse_buttons").is_none_or(|value| {
                            value.as_array().is_some_and(|buttons| {
                                buttons.len() <= 3
                                    && buttons.iter().all(|button| {
                                        matches!(button.as_str(), Some("left" | "right" | "middle"))
                                    })
                            })
                        })
                        && valid_action_keys(&kind["keys"])
                }
                Some("axis1d") => {
                    super::exact_keys(
                        kind,
                        &["type", "negative", "positive"],
                        &["mouse", "sensitivity", "gamepad"],
                    ) && kind.get("mouse").is_none_or(|value| {
                        value.is_null() || matches!(value.as_str(), Some("x" | "y" | "scroll"))
                    }) && kind.get("gamepad").is_none_or(|value| {
                        value.is_null()
                            || value
                                .as_str()
                                .is_some_and(|id| gamepad_axes().any(|valid| valid == id))
                    }) && kind
                        .get("sensitivity")
                        .is_none_or(|value| value.as_f64().is_some_and(|n| (n as f32).is_finite()))
                        && valid_action_keys(&kind["negative"])
                        && valid_action_keys(&kind["positive"])
                        && kind["negative"].as_array().unwrap().len()
                            + kind["positive"].as_array().unwrap().len()
                            <= rot_scene::input::MAX_KEYS_PER_ACTION
                }
                Some("axis2d") => valid_axis2d(kind),
                _ => false,
            }
        })
    })
}
/// Button only, seconds 0.05 to 10; the editor names a wrong-kind use.
fn valid_interaction(value: &Value) -> bool {
    value.as_object().is_some_and(|interaction| {
        super::exact_keys(interaction, &["type"], &["seconds"])
            && matches!(
                interaction["type"].as_str(),
                Some("hold" | "tap" | "double_tap")
            )
            && interaction
                .get("seconds")
                .is_none_or(|n| n.as_f64().is_some_and(|n| (0.05..=10.0).contains(&n)))
    })
}
/// Axis and 2D Axis only; invert_y for a 2D Axis.
fn valid_processors(value: &Value) -> bool {
    value.as_object().is_some_and(|processors| {
        super::exact_keys(
            processors,
            &[],
            &["invert", "invert_y", "scale", "dead_zone"],
        ) && ["invert", "invert_y"]
            .iter()
            .all(|key| processors.get(*key).is_none_or(Value::is_boolean))
            && processors
                .get("scale")
                .is_none_or(|n| n.as_f64().is_some_and(|n| (n as f32).is_finite()))
            && processors
                .get("dead_zone")
                .is_none_or(|n| n.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)))
    })
}
fn valid_axis2d(kind: &Map<String, Value>) -> bool {
    const DIRECTIONS: [&str; 4] = ["up", "down", "left", "right"];
    super::exact_keys(
        kind,
        &["type", "up", "down", "left", "right"],
        &["stick", "mouse", "sensitivity"],
    ) && kind
        .get("stick")
        .is_none_or(|value| value.is_null() || matches!(value.as_str(), Some("left" | "right")))
        && kind.get("mouse").is_none_or(Value::is_boolean)
        && kind
            .get("sensitivity")
            .is_none_or(|value| value.as_f64().is_some_and(|n| (n as f32).is_finite()))
        && DIRECTIONS.iter().all(|key| valid_action_keys(&kind[*key]))
        && DIRECTIONS
            .iter()
            .map(|key| kind[*key].as_array().map_or(0, Vec::len))
            .sum::<usize>()
            <= rot_scene::input::MAX_KEYS_PER_ACTION
}
fn shape(field: &str) -> Value {
    match field {
        "expected_revision" | "offset" => {
            json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20})
        }
        "expected_session_token" => json!({"type":"string","minLength":1,"maxLength":256}),
        "kind" => json!({"const":"actions"}),
        "action_id" => {
            json!({"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.-]+$",
            "description":"Stable action ID; current and reversible history reservations cannot be silently reused."})
        }
        "definition" => action_definition_schema(),
        _ => unreachable!("unexpected field {field}"),
    }
}
pub fn list() -> Vec<Value> {
    TOOLS.iter().map(|(name,description,_)|{
        let required=fields(name).unwrap();
        let mut properties:Map<String,Value>=required.iter().map(|f|(f.to_string(),shape(f))).collect();
        for field in optional(name) {properties.insert((*field).into(),shape(field));}
        let schema=super::object_schema(Value::Object(properties),required);
        json!({"name":name,"description":description,"inputSchema":schema,"annotations":{"readOnlyHint":matches!(*name,"behavior_inspect"|"behavior_action"),"openWorldHint":false}})
    }).collect()
}
fn valid_stable_id(value: &Value) -> bool {
    value.as_str().is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    })
}
pub fn valid(name: &str, args: &Value) -> bool {
    let Some(required) = fields(name) else {
        return false;
    };
    let Some(args) = args.as_object() else {
        return false;
    };
    if !required.iter().all(|k| args.contains_key(*k)) {
        return false;
    }
    args.iter().all(|(field, value)| {
        if !required.contains(&field.as_str()) && !optional(name).contains(&field.as_str()) {
            return false;
        }
        match field.as_str() {
            "expected_revision" | "offset" => super::canonical_u64(value),
            "definition" => valid_action_definition(value),
            "action_id" => valid_stable_id(value),
            "kind" => value == "actions",
            "expected_session_token" => value
                .as_str()
                .is_some_and(|v| !v.is_empty() && v.len() <= 256),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_2d_action_definition_passes_the_adapter_and_bad_shapes_do_not() {
        let mut set =
            json!({"expected_session_token":"session","expected_revision":"1","action_id":"move"});
        for definition in [
            json!({"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]}}),
            json!({"kind":{"type":"axis2d","up":[],"down":[],"left":[],"right":[],"stick":"right","mouse":true,"sensitivity":-0.5}}),
        ] {
            set["definition"] = definition;
            assert!(valid("behavior_action_set", &set), "{set}");
        }
        for definition in [
            json!({"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"]}}),
            json!({"kind":{"type":"axis2d","up":[],"down":[],"left":[],"right":[],"stick":"left_x"}}),
            json!({"kind":{"type":"axis2d","up":[],"down":[],"left":[],"right":[],"mouse":"x"}}),
            json!({"kind":{"type":"axis2d","up":vec!["a"; 9],"down":vec!["b"; 8],"left":[],"right":[]}}),
        ] {
            set["definition"] = definition;
            assert!(!valid("behavior_action_set", &set), "{set}");
        }
    }

    #[test]
    fn an_action_may_carry_an_interaction_or_processors() {
        let mut set =
            json!({"expected_session_token":"session","expected_revision":"1","action_id":"a"});
        let button = json!({"type":"button","keys":["space"]});
        let stick = json!({"type":"axis2d","up":[],"down":[],"left":[],"right":[],"stick":"left"});
        for definition in [
            json!({"kind":button,"interaction":{"type":"hold","seconds":0.4}}),
            json!({"kind":button,"interaction":{"type":"double_tap"}}),
            json!({"kind":button,"interaction":null}),
            json!({"kind":stick,"processors":{"invert":true,"invert_y":true,"scale":-2,"dead_zone":0.3}}),
            json!({"kind":stick,"processors":{}}),
        ] {
            set["definition"] = definition;
            assert!(valid("behavior_action_set", &set), "{set}");
        }
        for definition in [
            json!({"kind":button,"interaction":{"type":"press"}}),
            json!({"kind":button,"interaction":{"type":"hold","seconds":20}}),
            json!({"kind":button,"interaction":{"type":"tap","pulse":true}}),
            json!({"kind":stick,"processors":{"dead_zone":1.5}}),
            json!({"kind":stick,"processors":{"curve":"cubic"}}),
            json!({"kind":stick,"processors":null}),
        ] {
            set["definition"] = definition;
            assert!(!valid("behavior_action_set", &set), "{set}");
        }
        let schema = list()
            .into_iter()
            .find(|tool| tool["name"] == "behavior_action_set")
            .unwrap();
        let properties = &schema["inputSchema"]["properties"]["definition"]["properties"];
        assert!(properties["interaction"].is_object() && properties["processors"].is_object());
    }

    #[test]
    fn an_action_may_name_a_control_set() {
        let mut set =
            json!({"expected_session_token":"session","expected_revision":"1","action_id":"move"});
        let kind = json!({"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]});
        for name in [json!("walk"), json!("menu.main"), Value::Null] {
            set["definition"] = json!({"set": name, "kind": kind});
            assert!(valid("behavior_action_set", &set), "{set}");
        }
        for name in [
            json!(""),
            json!("two words"),
            json!(7),
            json!("x".repeat(129)),
        ] {
            set["definition"] = json!({"set": name, "kind": kind});
            assert!(!valid("behavior_action_set", &set), "{set}");
        }
    }

    #[test]
    fn behavior_action_tools_validate_shapes_and_reject_retired_names() {
        for retired in [
            "behavior_source",
            "behavior_source_set",
            "behavior_source_remove",
            "behavior_create",
            "behavior_binding",
            "behavior_binding_set",
            "behavior_binding_remove",
            "behavior_property",
            "behavior_property_set",
            "behavior_state_default",
            "behavior_state_default_set",
            "behavior_command",
            "behavior_command_set",
        ] {
            assert!(!supported(retired), "{retired} must be retired");
            assert!(!valid(retired, &json!({})), "{retired} must reject");
        }
        assert!(!valid("behavior_inspect", &json!({"kind":"sources"})));
        assert!(!valid("behavior_inspect", &json!({"kind":"bindings"})));
        assert!(!valid("behavior_inspect", &json!({"kind":"diagnostics"})));
        let mut server = super::super::tests::ready();
        let action = json!({"expected_session_token":"session","expected_revision":"9007199254740993","action_id":"move"});
        let mut set = action.clone();
        set["definition"] = json!({"label":"Traverse","kind":{"type":"axis1d","negative":["a","arrow_left"],"positive":["d","arrow_right"]}});
        let tools = list();
        assert_eq!(tools.len(), 4);
        for (index, (name, args, readonly)) in [
            ("behavior_action", action.clone(), true),
            ("behavior_action_set", set.clone(), false),
            ("behavior_action_remove", action.clone(), false),
            (
                "behavior_inspect",
                json!({"kind":"actions","offset":"0"}),
                true,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(valid(name, &args));
            let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
            assert_eq!(tool["annotations"]["readOnlyHint"], readonly);
            let domain = json!({"ok":false,"error":{"code":"stale_revision","message":"Inspect current revision"}});
            let request = json!({"jsonrpc":"2.0","id":index+2,"method":"tools/call","params":{"name":name,"arguments":args}});
            let response = server
                .handle(
                    &serde_json::to_vec(&request).unwrap(),
                    |forwarded_name, forwarded| {
                        assert_eq!(forwarded_name, name);
                        assert_eq!(forwarded, &args);
                        domain.clone()
                    },
                )
                .unwrap();
            assert_eq!(response["result"]["structuredContent"], domain);
        }
        for definition in [
            Value::Null,
            json!({"kind":{"type":"button","keys":["a"],"physical":true}}),
            json!({"kind":{"type":"axis1d","negative":[]}}),
            json!({"kind":{"type":"axis1d","negative":vec!["a"; rot_scene::input::MAX_KEYS_PER_ACTION],"positive":["b"]}}),
            json!({"kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"z"}}),
            json!({"kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"x","sensitivity":"1"}}),
            json!({"kind":{"type":"button","keys":[],"mouse_buttons":["extra"]}}),
            json!({"kind":{"type":"vector2","keys":[]}}),
            json!({"kind":{"type":"button","keys":[1]}}),
        ] {
            let mut invalid = set.clone();
            invalid["definition"] = definition;
            assert!(!valid("behavior_action_set", &invalid));
        }
        let mut invalid = set.clone();
        invalid["path"] = "/unavailable".into();
        assert!(!valid("behavior_action_set", &invalid));
        invalid = set.clone();
        invalid.as_object_mut().unwrap().remove("expected_revision");
        assert!(!valid("behavior_action_set", &invalid));
        invalid = action;
        invalid["expected_revision"] = "01".into();
        assert!(!valid("behavior_action", &invalid));
        for (value, accepted) in [
            (json!(true), true),
            (json!(false), true),
            (Value::Null, false),
            (json!("true"), false),
        ] {
            let mut mouse_button = set.clone();
            mouse_button["definition"] =
                json!({"kind":{"type":"button","keys":[],"primary_mouse":value}});
            assert_eq!(valid("behavior_action_set", &mouse_button), accepted);
        }
        let mut native = set.clone();
        for kind in [
            json!({"type":"button","keys":["right_shift"],"mouse_buttons":["right","middle"],"gamepad_buttons":["south","dpad_up"]}),
            json!({"type":"axis1d","negative":["left_ctrl"],"positive":[],"mouse":"scroll","sensitivity":0.25,"gamepad":"right_trigger"}),
        ] {
            native["definition"] = json!({"kind":kind});
            assert!(valid("behavior_action_set", &native));
        }
        let mut unbound = set;
        unbound["definition"] = json!({"kind":{"type":"button","keys":[]}});
        assert!(valid("behavior_action_set", &unbound));
        // Finite-key membership/reservations remain the editor's owning check,
        // rather than a second independently maintained key table in this crate.
        unbound["definition"]["kind"]["keys"] = json!(["future_key"]);
        assert!(valid("behavior_action_set", &unbound));
    }
}
