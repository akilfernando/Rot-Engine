//! Root Motion from Animator layers: an override layer whose mask holds the
//! root bone moves the target as the same clip does on the base layer,
//! weighted as the pose is; an additive one adds its travel; a mask without
//! the root moves nothing.
use super::*;
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};

const IDLE: &str = "clip-idle";
const WALK: &str = "clip-walk";

/// A one-second loop: the root walks `distance` along +Z from 0.9 m up and
/// the hips sway; `distance` 0 stands still.
fn clip(distance: f32) -> Arc<Clip> {
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig/Root", "property": "translation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [[0.0, 0.9, 0.0], [0.0, 0.9, distance]]},
            {"node": "Rig/Root/Hips", "property": "translation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0], "values": [[0.0, 0.1, 0.0], [0.05, 0.1, 0.0], [0.0, 0.1, 0.0]]}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

fn object(id: &str, parent: Option<&str>, translation: [f32; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

/// Walker (moved) > Rig (Animator) > Root > Hips, the base state playing
/// `base` under `layers`.
fn scene(base: &str, layers: Value) -> ComponentScene {
    let mut machine = json!({"entry_state": "Base", "states": [{"name": "Base", "clip": base}]});
    if layers != json!([]) {
        machine["layers"] = layers;
    }
    let animator = json!({"id": "rig-animator", "enabled": true, "type": "animator",
        "binding": {"clip": base, "looping": true,
            "targets": {"Rig/Root": "root", "Rig/Root/Hips": "hips"}},
        "state_machine": machine,
        "root_motion": {"node": "Rig/Root", "target": "walker"}});
    let objects = vec![
        object("walker", None, [0.0; 3], json!([])),
        object("rig", Some("walker"), [0.0; 3], json!([animator])),
        object("root", Some("rig"), [0.0, 0.9, 0.0], json!([])),
        object("hips", Some("root"), [0.0, 0.1, 0.0], json!([])),
    ];
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "root-motion-layers", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

fn layer(mask: &str, weight: f32, additive: bool) -> Value {
    let mut layer = json!({"name": "Walk", "clip": WALK, "mask_root": mask, "weight": weight});
    if additive {
        layer["blending"] = json!("additive");
    }
    layer
}

/// The walker's and the root bone's poses after each of `ticks` 60 Hz ticks.
fn walk(scene: &ComponentScene, ticks: usize) -> Vec<(Transform, Transform)> {
    let mut engine = Engine::new(Limits {
        fixed_dt: 1.0 / 60.0,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips(
        [(IDLE.to_owned(), clip(0.0)), (WALK.to_owned(), clip(2.0))]
            .into_iter()
            .collect(),
    );
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let transforms = |runtime: &Runtime| {
        let all = runtime.component_transforms().unwrap();
        (all[0].clone(), all[2].clone())
    };
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            transforms(&runtime)
        })
        .collect()
}

fn z(poses: &[(Transform, Transform)]) -> f32 {
    poses.last().unwrap().0.translation[2]
}

#[test]
fn an_override_layer_over_the_root_moves_the_walker_as_the_base_layer_does() {
    let on_base = walk(&scene(WALK, json!([])), 150);
    let on_layer = walk(&scene(IDLE, json!([layer("Rig/Root", 1.0, false)])), 150);
    assert!((z(&on_base) - 5.0).abs() < 1e-3, "{}", z(&on_base));
    for (tick, (base, layered)) in on_base.iter().zip(&on_layer).enumerate() {
        let (a, b) = (base.0.translation, layered.0.translation);
        assert!(
            (0..3).all(|axis| (a[axis] - b[axis]).abs() < 1e-5),
            "tick {tick}: {a:?} on the base, {b:?} on the layer"
        );
        // The bone stays where the clip starts either way.
        assert_eq!(layered.1.translation, [0.0, 0.9, 0.0]);
    }
}

#[test]
fn a_mask_without_the_root_moves_nothing_and_half_weight_travels_half() {
    let hips_only = walk(
        &scene(IDLE, json!([layer("Rig/Root/Hips", 1.0, false)])),
        120,
    );
    assert_eq!(z(&hips_only), 0.0);
    let half = walk(&scene(IDLE, json!([layer("Rig/Root", 0.5, false)])), 120);
    assert!((z(&half) - 2.0).abs() < 1e-3, "{}", z(&half));
}

#[test]
fn an_additive_layer_adds_its_travel() {
    let added = walk(&scene(WALK, json!([layer("Rig/Root", 0.5, true)])), 120);
    // 2 m a loop from the base and half of 2 m from the layer.
    assert!((z(&added) - 6.0).abs() < 1e-3, "{}", z(&added));
    assert_eq!(added.last().unwrap().1.translation[2], 0.0);
}

#[test]
fn a_layer_outside_the_root_leaves_the_travel_exactly_as_before() {
    let plain = walk(&scene(WALK, json!([])), 150);
    let layered = walk(
        &scene(WALK, json!([layer("Rig/Root/Hips", 1.0, false)])),
        150,
    );
    let walker = |poses: &[(Transform, Transform)]| -> Vec<Transform> {
        poses.iter().map(|pose| pose.0.clone()).collect()
    };
    assert_eq!(walker(&plain), walker(&layered));
}
