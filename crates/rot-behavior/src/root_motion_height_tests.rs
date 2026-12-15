//! Root Motion with Include Height: a clip's rise and fall move the target,
//! a plain object or a Character Controller, and the bone holds its
//! starting height. The controller is stopped by a ceiling, a loop that ends
//! where it began does not drift, and 60 Hz and 20 Hz agree.
use super::*;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::BindingTarget;
use serde_json::{json, Value};

const CLIMB: &str = "clip-climb";

/// A clip of the `Rig/Root` bone through `keys` of (time, [x, y, z]).
fn root_clip(keys: &[(f32, [f32; 3])]) -> Arc<Clip> {
    let duration = keys.last().unwrap().0;
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": duration, "tracks": [
            {"node": "Rig/Root", "property": "translation", "interpolation": "linear",
             "times": keys.iter().map(|key| key.0).collect::<Vec<_>>(),
             "values": keys.iter().map(|key| key.1).collect::<Vec<_>>()}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

/// One second up 1 m and forward 1 m, from a bone 0.9 m up.
fn climb() -> Arc<Clip> {
    root_clip(&[(0.0, [0.0, 0.9, 0.0]), (1.0, [0.0, 1.9, 1.0])])
}

fn object(id: &str, parent: Option<&str>, translation: [f32; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

/// Walker (moved) > Rig (Animator) > Root (bone); `extra` objects beside.
fn scene(looping: bool, height: bool, controller: bool, extra: Vec<Value>) -> ComponentScene {
    let mut root_motion = json!({"node": "Rig/Root", "target": "walker"});
    if height {
        root_motion["include_height"] = json!(true);
    }
    let animator = json!({"id": "rig-animator", "enabled": true, "type": "animator",
        "binding": {"clip": CLIMB, "looping": looping, "targets": {"Rig/Root": "root"}},
        "root_motion": root_motion});
    let walker = if controller {
        json!([{"id": "walker-cc", "enabled": true, "type": "character_controller",
            "radius": 0.3, "height": 1.8, "offset": [0.0, 0.9, 0.0], "slope_limit_degrees": 45.0,
            "step_height": 0.3, "skin_width": 0.02, "snap_to_ground": 0.0}])
    } else {
        json!([])
    };
    let mut objects = vec![
        object("walker", None, [0.0; 3], walker),
        object("rig", Some("walker"), [0.0; 3], json!([animator])),
        object("root", Some("rig"), [0.0, 0.9, 0.0], json!([])),
    ];
    objects.extend(extra);
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "root-motion-height", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

fn engine(dt: f64, clip: Arc<Clip>) -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: dt,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips([(CLIMB.to_owned(), clip)].into_iter().collect());
    engine
}

fn pose<'a>(runtime: &'a Runtime, id: &str) -> &'a Transform {
    let index = runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap();
    &runtime.component_transforms().unwrap()[index]
}

fn run(engine: &mut Engine, scene: &ComponentScene, ticks: usize) -> Runtime {
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
    }
    runtime
}

#[test]
fn include_height_round_trips_and_is_left_out_when_off() {
    let on = scene(false, true, false, Vec::new());
    let mut bytes = Vec::new();
    on.write_json(&mut bytes).unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        saved["scene"]["objects"][1]["components"][0]["root_motion"]["include_height"],
        json!(true),
        "{saved}"
    );
    assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), on);
    let off = scene(false, false, false, Vec::new());
    let mut bytes = Vec::new();
    off.write_json(&mut bytes).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("include_height"));
}

#[test]
fn a_climb_clip_raises_a_plain_object_and_a_controller_by_its_travel() {
    for controller in [false, true] {
        let mut engine = engine(1.0 / 60.0, climb());
        let mut runtime = engine
            .reset_component(&scene(false, true, controller, Vec::new()), 0)
            .unwrap();
        for _ in 0..90 {
            engine.step(&mut runtime).unwrap();
            // The bone holds its starting height and place.
            assert_eq!(pose(&runtime, "root").translation, [0.0, 0.9, 0.0]);
        }
        let walker = pose(&runtime, "walker").translation;
        let tolerance = if controller { 2e-2 } else { 1e-4 };
        assert!(
            (walker[1] - 1.0).abs() < tolerance && (walker[2] - 1.0).abs() < tolerance,
            "controller {controller}: {walker:?}"
        );
    }
    // Without Include Height the bone keeps the rise and the walker stays down.
    let mut engine = engine(1.0 / 60.0, climb());
    let runtime = run(&mut engine, &scene(false, false, false, Vec::new()), 90);
    let walker = pose(&runtime, "walker").translation;
    assert!(
        walker[1].abs() < 1e-6 && (walker[2] - 1.0).abs() < 1e-4,
        "{walker:?}"
    );
    assert!((pose(&runtime, "root").translation[1] - 1.9).abs() < 1e-4);
}

#[test]
fn a_ceiling_stops_the_controller() {
    // The ceiling's underside is 2.35 m up; the capsule is 1.8 m tall.
    let ceiling = object(
        "ceiling",
        None,
        [0.0, 2.6, 0.0],
        json!([{"id": "ceiling-collider", "enabled": true, "type": "collider", "role": "blocker",
            "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [3.0, 0.25, 3.0]}}]),
    );
    let mut engine = engine(1.0 / 60.0, climb());
    let runtime = run(&mut engine, &scene(false, true, true, vec![ceiling]), 90);
    let walker = pose(&runtime, "walker").translation;
    assert!(
        (0.45..0.56).contains(&walker[1]),
        "stopped under the ceiling: {walker:?}"
    );
    // Forward travel carries on under it.
    assert!((walker[2] - 1.0).abs() < 2e-2, "{walker:?}");
}

/// A one-second loop that rises 0.5 m and comes back down while walking
/// 1 m forward, ends where it began in height.
fn hop() -> Arc<Clip> {
    root_clip(&[
        (0.0, [0.0, 0.9, 0.0]),
        (0.3, [0.0, 1.4, 0.3]),
        (1.0, [0.0, 0.9, 1.0]),
    ])
}

#[test]
fn a_height_loop_does_not_drift_over_600_ticks_and_60_and_20_hz_agree() {
    let mut finals = Vec::new();
    for hz in [60.0, 20.0] {
        let mut engine = engine(1.0 / hz, hop());
        let mut runtime = engine
            .reset_component(&scene(true, true, false, Vec::new()), 0)
            .unwrap();
        let ticks = (10.0 * hz) as usize;
        let mut highest = 0.0_f32;
        for tick in 1..=ticks {
            engine.step(&mut runtime).unwrap();
            let walker = pose(&runtime, "walker").translation;
            highest = highest.max(walker[1]);
            if tick % hz as usize == 0 {
                // Back on the ground at every loop seam.
                assert!(walker[1].abs() < 1e-4, "{hz} Hz tick {tick}: {walker:?}");
            }
        }
        assert!(highest > 0.4, "the hop rose: {highest}");
        let walker = pose(&runtime, "walker").translation;
        assert!((walker[2] - 10.0).abs() < 1e-3, "{hz} Hz: {walker:?}");
        finals.push(walker);
    }
    for axis in 0..3 {
        assert!(
            (finals[0][axis] - finals[1][axis]).abs() < 1e-3,
            "{finals:?}"
        );
    }
}

/// The rule for a Character Controller: it has no gravity of its own. Root
/// motion moves it first in the tick, then a script's `controller:move`
/// adds to it, so a script that applies gravity while the clip rises gets
/// the sum of the two.
#[test]
fn a_scripts_gravity_adds_to_the_clips_rise_through_the_controller() {
    let mut falling = scene(false, true, true, Vec::new());
    falling.script_files.insert(
        "gravity".into(),
        ScriptFile {
            asset_id: "gravity".into(),
            path: "Assets/gravity.lua".into(),
            text: r#"return { on_update = function(_, _, dt, host)
                host.self:component("CharacterController"):move({0, -0.5 * dt, 0})
            end }"#
                .into(),
        },
    );
    falling.objects[0].components.push(ComponentInstance {
        id: "walker-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("walker".into()),
                source_id: "gravity".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    let mut engine = engine(1.0 / 60.0, climb());
    let runtime = run(&mut engine, &falling, 60);
    let walker = pose(&runtime, "walker").translation;
    // 1 m of rise less 0.5 m of fall over the clip's second.
    assert!((walker[1] - 0.5).abs() < 2e-2, "{walker:?}");
}
