//! Frozen axes hold against script velocity writes and live edits.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, RigidBodyType};

use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, LiveComponentPatch};

fn body(lock_translation: [bool; 3], lock_rotation: [bool; 3]) -> ComponentInstance {
    ComponentInstance {
        id: "part-rb".into(),
        enabled: true,
        kind: Component::RigidBody {
            body_type: RigidBodyType::Dynamic,
            mass: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 0.0,
            lock_translation,
            lock_rotation,
            ccd: false,
            wind: 0.0,
        },
    }
}

fn scene_with(lock_translation: [bool; 3], lock_rotation: [bool; 3], lua: &str) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "part",
        [0.0, 0.0, 0.0],
        [0.5; 3],
        Some(body(lock_translation, lock_rotation)),
    ));
    scene.script_files.insert(
        "part-src".into(),
        ScriptFile {
            asset_id: "part-src".into(),
            path: "Scripts/part.lua".into(),
            text: lua.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "part-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("part".into()),
                source_id: "part-src".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

const PUSH: &str = r#"return {
    on_update = function(transform, properties, dt, host)
        local body = host.self:component("RigidBody")
        body:set_velocity({1, 0, 3})
        body:set_angular_velocity({2, 2, 2})
    end,
}"#;

#[test]
fn set_velocity_leaves_frozen_axes_exactly_as_authored() {
    let scene = scene_with([false, false, true], [true, true, false], PUSH);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..120 {
        engine.step(&mut runtime).unwrap();
    }
    let at = runtime.object_translation("part").unwrap();
    assert!(at[0] > 1.0, "free X must move, got {at:?}");
    assert_eq!(at[2], 0.0, "frozen Z must stay as authored");
    let turn = runtime.component_transforms().unwrap()[0].rotation;
    assert_eq!(turn[0], 0.0, "frozen rotation X must stay");
    assert_eq!(turn[1], 0.0, "frozen rotation Y must stay");
    assert!(
        turn[2].abs() > 0.1,
        "free rotation Z must turn, got {turn:?}"
    );
}

#[test]
fn a_freeze_turned_on_during_play_stops_motion_on_that_axis() {
    let scene = scene_with(
        [false; 3],
        [false; 3],
        r#"return {
    on_start = function(o, props, host)
        host.self:component("RigidBody"):set_velocity({0, 0, 2})
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    let z = runtime.object_translation("part").unwrap()[2];
    assert!(z > 0.1, "body must be moving along Z first, got {z}");

    let mut frozen = scene.clone();
    for component in &mut frozen.objects[0].components {
        if component.id == "part-rb" {
            component.kind = body([false, false, true], [false; 3]).kind;
        }
    }
    let patch = LiveComponentPatch::from_scene_diff(&scene, &frozen).unwrap();
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    let after = runtime.object_translation("part").unwrap()[2];
    assert!(
        (after - z).abs() < 0.05,
        "Z must stop once frozen: before {z}, after {after}"
    );
}
