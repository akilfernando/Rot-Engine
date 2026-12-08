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

const TAGGED_LIFT: &str = r#"{
    "variables": [{ "name": "tag", "value": "gate" }],
    "events": [{ "on": "start", "actions": [
        { "do": "for_each_tagged", "tag": { "var": "tag" }, "actions": [
            { "do": "wait", "seconds": 0.25 },
            { "do": "move", "target": "$current", "by": [0, 2.5, 0], "per_second": false }
        ] },
        { "do": "move", "target": "self", "by": [0, 1, 0], "per_second": false }
    ] }]
}"#;

fn tagged_object(id: &str, tag: &str, x: f32) -> rot_scene::component_scene::ObjectNode {
    let mut object = box_object(id, [x, 0.0, 0.0], [0.2; 3], None);
    object.tags.push(tag.into());
    object
}

#[test]
fn tagged_loop_matches_zero_one_or_many_in_scene_order() {
    for count in [0, 1, 3] {
        let mut scene = base_scene();
        scene
            .objects
            .push(box_object("trigger", [0.0; 3], [0.2; 3], None));
        scene.objects.push(tagged_object("excluded", "Gate", 1.0));
        // IDs sort differently from the scene order.
        let targets = ["north", "east", "center"];
        for (index, id) in targets[..count].iter().enumerate() {
            scene
                .objects
                .push(tagged_object(id, "gate", index as f32 + 2.0));
        }
        attach(&mut scene, "trigger", TAGGED_LIFT, BTreeMap::new());
        let mut engine = Engine::new(Limits {
            fixed_dt: 0.1,
            ..Limits::default()
        })
        .unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(
            runtime.object_translation("trigger").unwrap()[1],
            if count == 0 { 1.0 } else { 0.0 }
        );
        for tick in 1..=10 {
            engine.step(&mut runtime).unwrap();
            for (index, id) in targets[..count].iter().enumerate() {
                let expected = if tick >= 3 * (index + 1) { 2.5 } else { 0.0 };
                assert_eq!(
                    runtime.object_translation(id).unwrap()[1],
                    expected,
                    "{id} at {tick}"
                );
            }
        }
        assert_eq!(runtime.object_translation("trigger").unwrap()[1], 1.0);
        assert_eq!(runtime.object_translation("excluded").unwrap()[1], 0.0);
    }
}

#[test]
fn nested_tagged_loops_restore_the_outer_object() {
    let mut scene = base_scene();
    scene.objects = vec![
        box_object("trigger", [0.0; 3], [0.2; 3], None),
        tagged_object("first", "gate", 1.0),
        tagged_object("marker", "marker", 2.0),
        tagged_object("second", "gate", 3.0),
    ];
    attach(
        &mut scene,
        "trigger",
        r#"{ "events": [{ "on": "start", "actions": [
            { "do": "for_each_tagged", "tag": "gate", "actions": [
                { "do": "move", "target": "$current", "by": [0, 1, 0], "per_second": false },
                { "do": "for_each_tagged", "tag": "marker", "actions": [
                    { "do": "move", "target": "$current", "by": [0, 10, 0], "per_second": false }
                ] },
                { "do": "move", "target": "$current", "by": [0, 2, 0], "per_second": false }
            ] }
        ] }] }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.object_translation("first").unwrap()[1], 3.0);
    assert_eq!(runtime.object_translation("second").unwrap()[1], 3.0);
    assert_eq!(runtime.object_translation("marker").unwrap()[1], 20.0);
    assert_eq!(runtime.object_translation("trigger").unwrap()[1], 0.0);
}

#[test]
fn a_tagged_loop_continues_when_its_current_object_is_removed_while_waiting() {
    let mut scene = base_scene();
    scene.objects = vec![
        box_object("trigger", [0.0; 3], [0.2; 3], None),
        tagged_object("first", "gate", 1.0),
        tagged_object("second", "gate", 2.0),
        box_object("remover", [3.0, 0.0, 0.0], [0.2; 3], None),
    ];
    attach(&mut scene, "trigger", TAGGED_LIFT, BTreeMap::new());
    attach(
        &mut scene,
        "remover",
        r#"{ "variables": [{ "name": "gone", "type": "object" }],
            "events": [{ "on": "start", "actions": [
                { "do": "wait", "seconds": 0.1 },
                { "do": "destroy", "target": "gone" }
            ] }]
        }"#,
        [(
            "gone".into(),
            PropertyValue::ObjectRef(Some("first".into())),
        )]
        .into(),
    );
    let mut engine = Engine::new(Limits {
        fixed_dt: 0.1,
        ..Limits::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("first"), None);
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("second").unwrap()[1], 0.0);
    }
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("second").unwrap()[1], 2.5);
    assert_eq!(runtime.object_translation("trigger").unwrap()[1], 1.0);
}

#[test]
fn shutter_puzzle_sensor_lifts_the_three_shutters_in_order() {
    let mut scene = ComponentScene::read_json(
        &include_bytes!("../../../examples/content/shutter-puzzle/shutter-puzzle.scene.json")[..],
    )
    .unwrap();
    let Component::Script { binding, .. } = &scene
        .objects
        .iter()
        .find(|object| object.id == "pressure-plate")
        .unwrap()
        .components
        .iter()
        .find(|component| component.id == "pressure-plate-script")
        .unwrap()
        .kind
    else {
        panic!("sample's pressure plate needs a Visual Script");
    };
    let source = binding.source_id.clone();
    let text = compile(include_str!(
        "../../../examples/content/shutter-puzzle/Assets/Shutters.vscript"
    ))
    .unwrap();
    assert!(!text.contains("on_update"));
    assert_eq!(text.matches("host.find_all_with_tag").count(), 1);
    scene
        .bake_script_assets(
            [(
                source.clone(),
                ScriptFile {
                    asset_id: source,
                    path: "Assets/Shutters.vscript".into(),
                    text,
                },
            )]
            .into(),
        )
        .unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let order = ["shutter-left", "shutter-middle", "shutter-right"];
    let mut raised_at = Vec::new();
    for tick in 1..=150 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(
            runtime.object_translation("untagged-prop").unwrap()[1],
            1.25
        );
        let heights = order.map(|id| runtime.object_translation(id).unwrap()[1]);
        let prefix = heights.iter().take_while(|y| **y == 3.75).count();
        assert!(
            heights[prefix..].iter().all(|y| *y == 1.25),
            "tick {tick}: {heights:?}"
        );
        if prefix > raised_at.len() {
            assert_eq!(prefix, raised_at.len() + 1, "tick {tick}: {heights:?}");
            raised_at.push(tick);
        }
    }
    assert_eq!(raised_at.len(), 3, "{raised_at:?}");
    for interval in raised_at.windows(2) {
        assert!(
            (15..=16).contains(&(interval[1] - interval[0])),
            "{raised_at:?}"
        );
    }
    eprintln!("Shutter Puzzle, raised at ticks {raised_at:?}");
}

#[test]
#[ignore = "measure optimized callback time"]
fn tagged_loop_activation_cost() {
    use crate::script_profile::Callback;
    use rot_scene::input::{ActionDefinition, ActionFrame, ActionValue, ButtonState};

    let mut scene = base_scene();
    scene
        .actions
        .insert("activate".into(), ActionDefinition::default());
    scene
        .objects
        .push(box_object("trigger", [0.0; 3], [0.2; 3], None));
    for index in 0..100 {
        let mut object = tagged_object(&format!("shutter-{index}"), "gate", index as f32 + 1.0);
        object.components.clear(); // Measure the script, without unrelated collider work.
        scene.objects.push(object);
    }
    attach(
        &mut scene,
        "trigger",
        r#"{ "events": [
            { "on": "update", "actions": [
                { "do": "if", "condition": { "get": "button", "name": "activate" }, "then": [
                    { "do": "emit", "event": "lift" }
                ] }
            ] },
            { "on": "event", "name": "lift", "actions": [
                { "do": "for_each_tagged", "tag": "gate", "actions": [
                    { "do": "move", "target": "$current", "by": [0, 0.125, 0], "per_second": false }
                ] }
            ] }
        ] }"#,
        BTreeMap::new(),
    );
    let input = ActionFrame(
        [(
            "activate".into(),
            ActionValue::Button(ButtonState {
                held: true,
                ..ButtonState::default()
            }),
        )]
        .into(),
    );
    const CALLS: usize = 1_000;
    for matches in [100, 1] {
        for object in &mut scene.objects[(matches + 1)..] {
            object.tags.clear();
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..100 {
            engine.step_with_input(&mut runtime, &input).unwrap();
        }
        engine.begin_script_profile();
        for _ in 0..CALLS {
            engine.step(&mut runtime).unwrap();
        }
        let idle = engine.finish_script_profile();
        assert_eq!(idle.totals.calls, CALLS as u64);
        assert!(idle.rows.iter().all(|row| row.callback == Callback::Update));
        engine.begin_script_profile();
        for _ in 0..CALLS {
            engine.step_with_input(&mut runtime, &input).unwrap();
        }
        let active = engine.finish_script_profile();
        let lift = active
            .rows
            .iter()
            .find(|row| row.callback == Callback::Listener)
            .unwrap();
        assert_eq!((lift.totals.calls, lift.totals.failed), (CALLS as u64, 0));
        assert_eq!(runtime.object_translation("shutter-0").unwrap()[1], 137.5);
        assert_eq!(
            runtime.object_translation("shutter-99").unwrap()[1],
            if matches == 100 { 137.5 } else { 0.0 }
        );
        eprintln!(
            "matches={matches} activation={:.2} us idle update={:.2} us (mean exclusive Lua time; {CALLS} calls, idle lift calls 0)",
            lift.totals.time.as_secs_f64() * 1e6 / CALLS as f64,
            idle.totals.time.as_secs_f64() * 1e6 / CALLS as f64,
        );
    }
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
        .unwrap()
        .fields;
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
