//! Compiled Visual Scripts run through the same component runtime as Lua.
use std::collections::BTreeMap;

use rot_assets::visual_script::compile;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, ColliderRole, PropertyValue, RigidBodyType};

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits};

fn attach(
    scene: &mut ComponentScene,
    object: &str,
    json: &str,
    properties: BTreeMap<String, PropertyValue>,
) {
    let source = format!("{object}-vscript");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Assets/{object}.vscript"),
            text: compile(json).unwrap(),
        },
    );
    let object_node = scene
        .objects
        .iter_mut()
        .find(|node| node.id == object)
        .unwrap();
    object_node.components.push(ComponentInstance {
        id: format!("{object}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(object.into()),
                source_id: source,
                enabled: true,
                properties,
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

fn rotation_y(runtime: &crate::Runtime, index: usize) -> f32 {
    runtime.component_transform_snapshot().unwrap()[index].rotation[1]
}

const SPINNER: &str = r#"{
    "variables": [{ "name": "speed", "value": 90 }],
    "events": [{ "on": "update", "actions": [{ "do": "rotate", "by": [0, { "var": "speed" }, 0] }] }]
}"#;

#[test]
fn update_rotate_turns_the_object_and_reads_the_per_object_variable() {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    scene
        .objects
        .push(box_object("spinner", [0.0; 3], [0.5; 3], None));
    scene
        .objects
        .push(box_object("fast", [3.0, 0.0, 0.0], [0.5; 3], None));
    attach(&mut scene, "spinner", SPINNER, BTreeMap::new());
    attach(
        &mut scene,
        "fast",
        SPINNER,
        [("speed".to_owned(), PropertyValue::Number(180.0))].into(),
    );
    let mut engine = Engine::new(Limits {
        fixed_dt: 0.1,
        ..Limits::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(rotation_y(&runtime, 0), 0.0);
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    let expected = 90f32.to_radians() * 0.2;
    assert!(
        (rotation_y(&runtime, 0) - expected).abs() < 1e-4,
        "{}",
        rotation_y(&runtime, 0)
    );
    assert!(
        (rotation_y(&runtime, 1) - 2.0 * expected).abs() < 1e-4,
        "{}",
        rotation_y(&runtime, 1)
    );
}

#[test]
fn start_wait_then_set_enabled_acts_after_the_wait() {
    let mut scene = base_scene();
    scene
        .objects
        .push(box_object("door", [0.0; 3], [0.5; 3], None));
    scene
        .objects
        .push(box_object("lamp", [0.0, 3.0, 0.0], [0.5; 3], None));
    attach(
        &mut scene,
        "door",
        r#"{ "variables": [{ "name": "lamp", "type": "object" }],
          "events": [{ "on": "start", "actions": [{ "do": "move", "by": [0, 0, 3], "per_second": false }] },
          { "on": "start", "actions": [
            { "do": "move", "by": [1, 0, 0], "per_second": false },
            { "do": "wait", "seconds": 0.25 },
            { "do": "set_enabled", "value": false },
            { "do": "set_enabled", "target": "lamp", "value": false }
        ] }] }"#,
        [(
            "lamp".to_owned(),
            PropertyValue::ObjectRef(Some("lamp".into())),
        )]
        .into(),
    );
    let mut engine = Engine::new(Limits {
        fixed_dt: 0.1,
        ..Limits::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // The coroutine's first action runs immediately, through the object handle.
    assert_eq!(runtime.object_translation("door"), Some([1.0, 0.0, 3.0]));
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_enabled("door"), Some(true));
    }
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_enabled("door"), Some(false));
    assert_eq!(runtime.object_enabled("lamp"), Some(false));
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(runtime.object_enabled("lamp"), Some(false));
    assert_eq!(runtime.object_enabled("door"), Some(false));
}

#[test]
fn trigger_enter_if_and_add_count_entries() {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    let mut zone = box_object("zone", [0.0; 3], [1.0; 3], None);
    if let Component::Collider { role, .. } = &mut zone.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    scene.objects.push(zone);
    scene.objects.push(box_object(
        "visitor",
        [0.0; 3],
        [0.25; 3],
        Some(rb_component("visitor-rb", RigidBodyType::Dynamic)),
    ));
    attach(
        &mut scene,
        "zone",
        r#"{ "variables": [{ "name": "count", "value": 0 }],
             "events": [{ "on": "trigger_enter", "actions": [
                { "do": "add", "var": "count", "value": 1 },
                { "do": "if", "condition": { "left": { "var": "count" }, "op": "==", "right": 1 },
                  "then": [{ "do": "log", "message": { "var": "count" } }, { "do": "move", "target": "other", "by": [0, 5, 0], "per_second": false }],
                  "else": [{ "do": "log", "message": "again" }] }
             ] }] }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut logs = Vec::new();
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
        logs.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message),
        );
    }
    assert_eq!(logs, ["1"], "{logs:?}");
    assert_eq!(
        runtime.object_translation("visitor").map(|t| t[1].round()),
        Some(5.0)
    );
}

#[test]
fn declared_variables_are_script_properties_in_declaration_order() {
    let file = ScriptFile {
        asset_id: "door".into(),
        path: "Assets/Door.vscript".into(),
        text: compile(
            r#"{ "variables": [
                { "name": "speed", "value": 2.5 }, { "name": "open", "value": true },
                { "name": "label", "value": "Door" }, { "name": "offset", "value": [0, 1, 0] },
                { "name": "target", "type": "object" }, { "name": "hit", "type": "sound" },
                { "name": "coin", "type": "prefab" }
            ], "events": [] }"#,
        )
        .unwrap(),
    };
    let properties = crate::inspect_script_properties(&file, BTreeMap::new())
        .unwrap()
        .unwrap();
    let names: Vec<_> = properties.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["speed", "open", "label", "offset", "target", "hit", "coin"]
    );
    assert_eq!(properties[0].1, PropertyValue::Number(2.5));
    assert_eq!(properties[1].1, PropertyValue::Bool(true));
    assert_eq!(properties[2].1, PropertyValue::Text("Door".into()));
    assert_eq!(properties[3].1, PropertyValue::Vec3([0.0, 1.0, 0.0]));
    assert_eq!(properties[4].1, PropertyValue::ObjectRef(None));
    assert!(matches!(properties[5].1, PropertyValue::SoundRef(_)));
    assert_eq!(properties[6].1, PropertyValue::PrefabRef(None));
}
