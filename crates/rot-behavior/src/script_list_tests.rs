//! Lists of numbers and references as Script properties, at runtime.
use std::collections::BTreeMap;

use rot_scene::PropertyValue;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

/// The log lines of `on_start` for a script on object `owner` in a scene
/// that also has objects `a` and `b`.
fn run(script: &str, props: BTreeMap<String, PropertyValue>) -> Vec<String> {
    let mut scene = empty_component_scene("lists");
    scene.objects.extend([
        simple_object("owner", None),
        simple_object("a", None),
        simple_object("b", None),
    ]);
    attach_file_script(
        &mut scene,
        "owner",
        "lists",
        "lists-file",
        "Assets/Lists.lua",
        script,
        props,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

const NUMBERS: &str = r#"return {
    properties = { steps = { "number", 0.5, 2, -3 }, speed = 2 },
    on_start = function(_, props, host)
        assert(type(props.steps) == "table")
        local parts = {}
        for i, step in ipairs(props.steps) do parts[i] = tostring(step) end
        host.log(#props.steps .. ": " .. table.concat(parts, " "))
    end,
}"#;

#[test]
fn a_number_list_reaches_lua_as_an_array_and_an_override_replaces_it() {
    assert_eq!(run(NUMBERS, BTreeMap::new()), ["3: 0.5 2.0 -3.0"]);
    let steps = |entries: Vec<f64>| {
        BTreeMap::from([("steps".to_owned(), PropertyValue::NumberList(entries))])
    };
    assert_eq!(run(NUMBERS, steps(vec![7.0, 8.5])), ["2: 7.0 8.5"]);
    assert_eq!(run(NUMBERS, steps(Vec::new())), ["0: "]);
    // A list of references in place of numbers is another kind: ignored.
    assert_eq!(
        run(
            NUMBERS,
            BTreeMap::from([(
                "steps".to_owned(),
                PropertyValue::ObjectList(vec![Some("a".into())])
            )])
        ),
        ["3: 0.5 2.0 -3.0"]
    );
    // A value of another kind left from an older declaration is ignored.
    assert_eq!(
        run(
            NUMBERS,
            BTreeMap::from([("steps".to_owned(), PropertyValue::Vec3([1.0, 2.0, 3.0]))])
        ),
        ["3: 0.5 2.0 -3.0"]
    );
}

const HINTED: &str = r#"return {
    properties = {
        speed = { 5, min = 0, max = 10 },
        mode = { "walk", options = { "walk", "run", "fly" } },
    },
    on_start = function(_, props, host)
        host.log(tostring(props.speed) .. " " .. props.mode)
    end,
}"#;

#[test]
fn a_range_clamps_and_a_stale_choice_falls_back_in_what_lua_reads() {
    let props = |speed: f64, mode: &str| {
        BTreeMap::from([
            ("speed".to_owned(), PropertyValue::Number(speed)),
            ("mode".to_owned(), PropertyValue::Text(mode.into())),
        ])
    };
    assert_eq!(run(HINTED, BTreeMap::new()), ["5.0 walk"]);
    assert_eq!(run(HINTED, props(7.5, "fly")), ["7.5 fly"]);
    // Saved before the range or options changed: clamped, or the default.
    assert_eq!(run(HINTED, props(25.0, "swim")), ["10.0 walk"]);
    assert_eq!(run(HINTED, props(-4.0, "run")), ["0.0 run"]);
}

const REFERENCES: &str = r#"return {
    properties = { stops = { "object" }, models = { "asset" } },
    on_start = function(_, props, host)
        local parts = {}
        for i = 1, #props.stops do
            local stop = props.stops[i]
            if stop == false then
                parts[i] = "empty"
            else
                parts[i] = tostring(stop.id) .. "/" .. tostring(stop.name)
            end
        end
        host.log(#props.stops .. ": " .. table.concat(parts, " "))
        local models = {}
        for i, model in ipairs(props.models) do models[i] = tostring(model) end
        host.log(#props.models .. ": " .. table.concat(models, " "))
    end,
}"#;

#[test]
fn a_reference_list_reaches_lua_as_handles_with_false_for_empty_entries() {
    assert_eq!(run(REFERENCES, BTreeMap::new()), ["0: ", "0: "]);
    let props = BTreeMap::from([
        (
            "stops".to_owned(),
            PropertyValue::ObjectList(vec![
                Some("b".into()),
                None,
                Some("a".into()),
                // A deleted target: a handle whose object is gone, as a
                // single reference to it would be.
                Some("gone".into()),
            ]),
        ),
        (
            "models".to_owned(),
            PropertyValue::AssetList(vec![Some("rock".into()), None]),
        ),
    ]);
    assert_eq!(
        run(REFERENCES, props),
        ["4: b/b empty a/a nil/nil", "2: rock false"]
    );
}
