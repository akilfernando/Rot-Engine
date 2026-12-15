//! Group properties: declaration, the scene file shape, defaults for missing
//! fields, dropped fields and the Lua read.
use std::collections::BTreeMap;

use rot_scene::component_scene::ScriptFile;
use rot_scene::PropertyValue;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{inspect_script_properties, Engine, Limits, PropertyHint};

const WAVE: &str = r#"
return {
    properties = {
        wave = { group = {
            count = { 3, min = 1, max = 10 },
            delay = 0.5,
            prefab = "prefab",
            spot = { 1, 2, 3 },
            mode = { "walk", options = { "walk", "run" } },
        } },
        speed = 2,
    },
    on_update = function(transform, props, _, host)
        local wave = props.wave
        host.log(string.format("%g %g %s %g %s %s", wave.count, wave.delay,
            tostring(wave.prefab), wave.spot[3], wave.mode, tostring(wave.old)))
    end,
}
"#;

fn file(text: &str) -> ScriptFile {
    ScriptFile {
        asset_id: "wave".into(),
        path: "Assets/Wave.lua".into(),
        text: text.into(),
    }
}

fn group(fields: &[(&str, PropertyValue)]) -> PropertyValue {
    PropertyValue::Group(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    )
}

#[test]
fn a_group_declares_its_fields_in_file_order_with_their_hints() {
    let declared = inspect_script_properties(&file(WAVE), BTreeMap::new())
        .unwrap()
        .unwrap();
    assert_eq!(
        declared
            .fields
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["wave", "speed"]
    );
    let PropertyValue::Group(fields) = &declared.fields[0].1 else {
        panic!("a group");
    };
    assert_eq!(fields["count"], PropertyValue::Number(3.0));
    assert_eq!(fields["prefab"], PropertyValue::PrefabRef(None));
    assert_eq!(fields["spot"], PropertyValue::Vec3([1.0, 2.0, 3.0]));
    let Some(PropertyHint::Group { order, hints }) = declared.hint("wave") else {
        panic!("a group hint");
    };
    assert_eq!(order, &["count", "delay", "prefab", "spot", "mode"]);
    assert_eq!(
        hints["count"],
        PropertyHint::Range {
            min: 1.0,
            max: 10.0
        }
    );
    assert!(matches!(hints["mode"], PropertyHint::Options(_)));
}

#[test]
fn bad_groups_are_refused_with_the_property_name() {
    for (declaration, problem) in [
        (
            "wave = { group = { inner = { group = { a = 1 } } } }",
            "a group cannot hold a group",
        ),
        ("wave = { group = {} }", "needs 1 to 16 fields"),
        ("wave = { group = { 1, 2 } }", "needs named fields"),
        ("wave = { group = { a = 1 }, extra = 2 }", "beside group"),
        ("wave = { group = 5 }", "needs a table of named fields"),
        ("wave = { group = { a = {} } }", "\"wave\" field \"a\""),
    ] {
        let text =
            format!("return {{ properties = {{ {declaration} }}, on_update = function() end }}");
        let error = inspect_script_properties(&file(&text), BTreeMap::new()).unwrap_err();
        assert!(
            error.message.contains(problem) && error.message.contains("wave"),
            "{declaration}: {}",
            error.message
        );
    }
    let fields: Vec<String> = (0..17).map(|n| format!("f{n} = {n}")).collect();
    let text = format!(
        "return {{ properties = {{ wave = {{ group = {{ {} }} }} }} }}",
        fields.join(", ")
    );
    let error = inspect_script_properties(&file(&text), BTreeMap::new()).unwrap_err();
    assert!(
        error.message.contains("needs 1 to 16 fields"),
        "{}",
        error.message
    );
}

#[test]
fn the_scene_file_stores_a_group_as_one_property_and_reads_it_back() {
    let value = group(&[
        ("count", PropertyValue::Number(4.0)),
        ("prefab", PropertyValue::PrefabRef(Some("enemy".into()))),
    ]);
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        text,
        r#"{"type":"group","value":{"count":{"type":"number","value":4.0},"prefab":{"type":"prefab_ref","value":"enemy"}}}"#
    );
    assert_eq!(serde_json::from_str::<PropertyValue>(&text).unwrap(), value);
    let nested = r#"{"type":"group","value":{"a":{"type":"group","value":{}}}}"#;
    let nested: PropertyValue = serde_json::from_str(nested).unwrap();
    assert!(nested.validate().is_err(), "a group inside a group");

    // A whole scene with the group saves and loads unchanged.
    let mut scene = empty_component_scene("waves");
    scene.objects.push(simple_object("spawner", None));
    attach_file_script(
        &mut scene,
        "spawner",
        "spawner-script",
        "spawner-file",
        "Assets/Wave.lua",
        WAVE,
        BTreeMap::from([("wave".to_owned(), value)]),
    );
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let read = rot_scene::component_scene::ComponentScene::read_json(&bytes[..]).unwrap();
    assert_eq!(read, scene);
}

/// Missing fields take their default, a number outside its range is
/// clamped, a field of another kind takes the default and a field the
/// script no longer declares is not seen.
#[test]
fn lua_reads_each_field_with_defaults_for_missing_and_without_dropped_ones() {
    let saved = group(&[
        ("count", PropertyValue::Number(40.0)),
        ("spot", PropertyValue::Text("not a vector".into())),
        ("mode", PropertyValue::Text("run".into())),
        ("old", PropertyValue::Bool(true)),
    ]);
    let mut scene = empty_component_scene("waves");
    scene.objects.push(simple_object("spawner", None));
    attach_file_script(
        &mut scene,
        "spawner",
        "spawner-script",
        "spawner-file",
        "Assets/Wave.lua",
        WAVE,
        BTreeMap::from([("wave".to_owned(), saved)]),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let logs: Vec<_> = runtime
        .take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect();
    assert_eq!(logs, ["10 0.5 nil 3 run nil"]);
}
