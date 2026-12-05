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
    // A value of another kind left from an older declaration is ignored.
    assert_eq!(
        run(
            NUMBERS,
            BTreeMap::from([("steps".to_owned(), PropertyValue::Vec3([1.0, 2.0, 3.0]))])
        ),
        ["3: 0.5 2.0 -3.0"]
    );
}
