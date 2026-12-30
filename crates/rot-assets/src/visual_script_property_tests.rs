//! Component Property values and the Set Component Property action.
use super::*;

fn failure(json: &str) -> String {
    compile(json).unwrap_err().to_string()
}

fn on(event: &str, actions: &str) -> String {
    format!(
        r#"{{ "variables": [{{ "name": "lamp", "type": "object" }}, {{ "name": "count", "value": 0 }}],
  "events": [{{ "on": "{event}", "actions": [{actions}] }}] }}"#
    )
}

#[test]
fn every_property_reads_and_sets_and_round_trips_through_the_model() {
    for row in RUNTIME_FIELDS {
        let value = match row.ty() {
            VariableType::Number => "0.5",
            VariableType::Boolean => "true",
            VariableType::Text => "\"Hello\"",
            _ => "[1, 0.5, 0]",
        };
        let json = format!(
            r#"{{
  "variables": [
    {{ "name": "lamp", "type": "object" }}
  ],
  "events": [
    {{
      "on": "update",
      "actions": [
        {{ "do": "set_component_property", "component": "{0}", "field": "{1}", "value": {value} }},
        {{ "do": "set_component_property", "component": "{0}", "field": "{1}", "value": {{ "component": "{0}", "field": "{1}", "target": "lamp" }}, "target": "lamp" }},
        {{ "do": "log", "message": {{ "component": "{0}", "field": "{1}" }} }}
      ]
    }}
  ]
}}
"#,
            row.component, row.field
        );
        let script = VisualScript::parse(&json).unwrap_or_else(|error| panic!("{json}\n{error}"));
        assert_eq!(script.to_json(), json, "the file saves as it was");
        let lua = compile(&json).unwrap_or_else(|error| panic!("{json}\n{error}"));
        assert_eq!(script.compile().unwrap(), lua);
        let kind = lua_string(row.lua_kind);
        let read = format!(
            "property(host, host.self, {kind}, {}, ",
            lua_string(row.read)
        );
        assert!(lua.contains(&read), "{read}\n{lua}");
        assert!(
            lua.contains(&format!("property(host, v.lamp, {kind}, ")),
            "{lua}"
        );
        // A method is called through `set_property`; an assigned property is
        // set through `set_field`, which only scripts that need it carry.
        let (helper, key) = match row.write {
            Setter::Method(method) => ("set_property", method),
            Setter::Assign => ("set_field", row.read),
        };
        let set = format!("{helper}(host, host.self, {kind}, {}, ", lua_string(key));
        assert!(lua.contains(&set), "{set}\n{lua}");
        assert!(lua.contains(&format!("{helper}(host, v.lamp, {kind}, ")));
        assert_eq!(
            lua.contains("local function set_field("),
            row.write == Setter::Assign
        );
        assert_eq!(
            lua.contains("local function whole("),
            row.kind == ValueKind::Whole
        );
        // Numbers are held to the range in the Lua, so a set never raises.
        match (row.kind, row.range) {
            (ValueKind::Number, Some((low, high))) => assert!(
                lua.contains(&format!("hold(0.5, {}, {})", number(low), number(high))),
                "{lua}"
            ),
            (ValueKind::Number, None) => assert!(lua.contains(", 0.5, \"On Update"), "{lua}"),
            (ValueKind::Whole, None) => assert!(lua.contains("whole(0.5)"), "{lua}"),
            (ValueKind::Color, Some((low, high))) => assert!(
                lua.contains(&format!(
                    "{{ hold(d[1], {0}, {1}), hold(d[2], {0}, {1}), hold(d[3], {0}, {1}) }}",
                    number(low),
                    number(high)
                )),
                "{lua}"
            ),
            (ValueKind::Text, _) => assert!(lua.contains("text(\"Hello\")"), "{lua}"),
            (ValueKind::Toggle, _) => assert!(
                lua.contains(&format!("{}, true, ", lua_string(key))),
                "{lua}"
            ),
            other => panic!("{}.{}: {other:?} has no check", row.component, row.field),
        }
        // The place in the warning names the event, action and path.
        assert!(lua.contains("\"On Update › Set Component Property (events[0].actions[0])\""));
        assert!(lua.contains("\"On Update › Log (events[0].actions[2].message)\""));
    }
}

#[test]
fn helpers_appear_only_in_scripts_that_use_them() {
    let plain = compile(&on("start", r#"{ "do": "log", "message": 1 }"#)).unwrap();
    assert!(!plain.contains("local function property("));
    assert!(!plain.contains("local function warn_once("));
    let reads = compile(&on(
        "start",
        r#"{ "do": "log", "message": { "component": "light", "field": "intensity" } }"#,
    ))
    .unwrap();
    assert!(reads.contains("local function warn_once("));
    assert!(reads.contains("local function property("));
    assert!(
        reads.find("local function warn_once(") < reads.find("local function component_on("),
        "warn_once comes first"
    );
}

#[test]
fn other_and_current_object_are_allowed_only_where_they_exist() {
    let other_value = r#"{ "do": "log", "message": { "component": "light", "field": "intensity", "target": "other" } }"#;
    compile(&on("trigger_enter", other_value)).unwrap();
    assert_eq!(
        failure(&on("start", other_value)),
        "events[0].actions[0].message.target: \"other\" exists only in trigger and collision events"
    );
    let current = r#"{ "do": "for_each_tagged", "tag": "lamp", "actions": [
        { "do": "set_component_property", "component": "light", "field": "intensity", "target": "$current",
          "value": { "component": "light", "field": "intensity", "target": "$current" } }
    ] }"#;
    let lua = compile(&on("start", current)).unwrap();
    assert!(lua.contains("property(host, (current.id and current), \"Light\""));
    // The loop's tag is read before the loop, where there is no Current Object.
    assert_eq!(
        failure(&on(
            "start",
            r#"{ "do": "for_each_tagged", "tag": { "component": "ui_text", "field": "text", "target": "$current" }, "actions": [] }"#
        )),
        "events[0].actions[0].tag.target: Current Object exists only inside For Each Tagged Object actions"
    );
    // After the loop, the next action is outside it again.
    assert_eq!(
        failure(&on(
            "start",
            &format!(
                r#"{current}, {{ "do": "log", "message": {{ "component": "light", "field": "intensity", "target": "$current" }} }}"#
            )
        )),
        "events[0].actions[1].message.target: Current Object exists only inside For Each Tagged Object actions"
    );
    // Inside an If in a trigger event, Other still exists.
    compile(&on(
        "trigger_enter",
        &format!(r#"{{ "do": "if", "condition": true, "then": [{other_value}] }}"#),
    ))
    .unwrap();
}

#[test]
fn mistakes_are_refused_with_the_path() {
    for (actions, expected) in [
        (
            r#"{ "do": "set_component_property", "component": "rigid_body", "field": "mass", "value": 1 }"#,
            "events[0].actions[0].component: no properties of a component \"rigid_body\"; expected one of light, lens_flare, light_2d, mesh_renderer, audio_source, ui_image, ui_text",
        ),
        (
            r#"{ "do": "set_component_property", "component": "light", "field": "tint", "value": [1, 1, 1] }"#,
            "events[0].actions[0].field: Light has no property \"tint\"; expected one of color, enabled, intensity",
        ),
        (
            r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": "bright" }"#,
            "events[0].actions[0].value: expected a number, found text",
        ),
        (
            r#"{ "do": "set_component_property", "component": "mesh_renderer", "field": "tint", "value": 1 }"#,
            "events[0].actions[0].value: expected an [x, y, z] vector, found a number",
        ),
        (
            r#"{ "do": "set_component_property", "component": "audio_source", "field": "looping", "value": 1 }"#,
            "events[0].actions[0].value: expected a Boolean, found a number",
        ),
        (
            r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 1, "target": "other" }"#,
            "events[0].actions[0].target: \"other\" exists only in trigger and collision events",
        ),
        (
            r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 1, "target": "count" }"#,
            "events[0].actions[0].target: \"count\" is a number, not an object variable",
        ),
        (
            r#"{ "do": "set_component_property", "component": "light", "value": 1 }"#,
            "events[0].actions[0]: do \"set_component_property\" needs \"field\"",
        ),
        (
            r#"{ "do": "wait", "seconds": { "component": "ui_text", "field": "text" } }"#,
            "events[0].actions[0].seconds: expected a number, found text",
        ),
        (
            r#"{ "do": "log", "message": { "component": "camera", "field": "fov" } }"#,
            "events[0].actions[0].message.field: Camera has no property \"fov\"; expected one of enabled, priority, view.vertical_fov_degrees",
        ),
        (
            r#"{ "do": "log", "message": { "component": "light" } }"#,
            "events[0].actions[0].message: needs \"field\"",
        ),
        (
            r#"{ "do": "log", "message": { "component": "light", "field": 3 } }"#,
            "events[0].actions[0].message.field: expected a name in quotes",
        ),
        (
            r#"{ "do": "log", "message": { "component": "light", "field": "intensity", "of": "lamp" } }"#,
            "events[0].actions[0].message.of: unknown key",
        ),
        (
            r#"{ "do": "log", "message": { "component": "light", "field": "intensity", "target": "nobody" } }"#,
            "events[0].actions[0].message.target: no variable named \"nobody\"",
        ),
    ] {
        let message = failure(&on("start", actions));
        assert!(message.starts_with(expected), "{actions}\n{message}");
    }
}

#[test]
fn text_takes_any_value_and_reads_out_by_name() {
    let lua = compile(&on(
        "start",
        r#"{ "do": "set_component_property", "component": "ui_text", "field": "text", "value": { "var": "count" } }"#,
    ))
    .unwrap();
    assert!(lua.contains("\"set_text\", text(v.count), "), "{lua}");
    let read = |json: &str| match VisualScript::parse(&on(
        "start",
        &format!(r#"{{ "do": "log", "message": {json} }}"#),
    ))
    .unwrap()
    .events[0]
        .actions("actions")
        .unwrap()[0]
        .arg("message")
    {
        Some(Arg::Value(expr)) => sentence(expr),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        read(r#"{ "component": "light", "field": "intensity" }"#),
        "Light Intensity"
    );
    assert_eq!(
        read(r#"{ "component": "audio_source", "field": "looping", "target": "lamp" }"#),
        "lamp's Audio Source Loop"
    );
    assert_eq!(
        read(
            r#"{ "calc": "multiply", "args": [{ "component": "light", "field": "intensity", "target": "other" }, 2] }"#
        ),
        "Other's Light Intensity × 2"
    );
}

/// Saving refuses a number written in the file outside its field's range and
/// names the field; loading the same file still compiles and holds it.
#[test]
fn saving_refuses_a_value_outside_the_range_and_a_field_with_no_entry() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Assets")).unwrap();
    std::fs::write(root.path().join("Assets/Lamp.vscript"), on("start", "")).unwrap();
    let save = |actions: &str| {
        write_project_visual_script(root.path(), "Assets/Lamp.vscript", &on("start", actions))
            .map_err(|error| error.to_string())
    };
    let outside = r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 20 }"#;
    assert_eq!(
        save(outside).unwrap_err(),
        "events[0].actions[0].value: Light Intensity takes 0..16; 20 is outside it"
    );
    assert!(compile(&on("start", outside))
        .unwrap()
        .contains("hold(20.0, 0.0, 16.0)"));
    let channel = r#"{ "do": "if", "condition": true, "then": [
        { "do": "set_component_property", "component": "ui_text", "field": "color", "value": [1, 2, 0] }
    ] }"#;
    assert_eq!(
        save(channel).unwrap_err(),
        "events[0].actions[0].then[0].value: Text Color takes 0..1; 2 is outside it"
    );
    let unknown =
        r#"{ "do": "set_component_property", "component": "light", "field": "range", "value": 2 }"#;
    assert!(save(unknown)
        .unwrap_err()
        .starts_with("events[0].actions[0].field: Light has no property \"range\""));
    // A value in range, or one read when the script runs, saves.
    save(r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 16 }"#).unwrap();
    save(r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": { "var": "count" } }"#).unwrap();
}
