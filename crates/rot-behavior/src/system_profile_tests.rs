//! System spans in a profiled Play tick: each system once, in order,
//! inside the tick; nothing while no capture runs; the same results either way.
use super::*;
use crate::system_profile::System;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::BindingTarget;
use serde_json::{json, Value};

const SWAY: &str = "clip-sway";

fn sway_clip() -> Arc<Clip> {
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig/Root", "property": "translation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0],
             "values": [[0.0, 0.9, 0.0], [0.3, 1.0, 0.0], [0.0, 0.9, 0.0]]}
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

/// An Animator rig, a box falling onto a floor, and a script that drifts
/// the rig by a seeded random step each tick.
fn scene() -> ComponentScene {
    let objects = vec![
        object(
            "rig",
            None,
            [0.0; 3],
            json!([{"id": "rig-animator", "enabled": true, "type": "animator",
                "binding": {"clip": SWAY, "looping": true, "targets": {"Rig/Root": "root"}}}]),
        ),
        object("root", Some("rig"), [0.0, 0.9, 0.0], json!([])),
        object(
            "box",
            None,
            [2.0, 3.0, 0.0],
            json!([{"id": "box-body", "enabled": true, "type": "rigid_body", "body_type": "dynamic"},
                {"id": "box-collider", "enabled": true, "type": "collider", "role": "blocker",
                 "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}}]),
        ),
        object(
            "floor",
            None,
            [0.0, -0.25, 0.0],
            json!([{"id": "floor-collider", "enabled": true, "type": "collider", "role": "blocker",
                "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [10.0, 0.25, 10.0]}}]),
        ),
    ];
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "system-spans", "objects": objects}});
    let mut scene =
        ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    scene.script_files.insert(
        "drift".into(),
        ScriptFile {
            asset_id: "drift".into(),
            path: "Assets/drift.lua".into(),
            text: "return { on_update = function(t, _, dt)
                t.translation[1] = t.translation[1] + math.random() * dt
            end }"
                .into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "rig-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("rig".into()),
                source_id: "drift".into(),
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

fn engine() -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: 1.0 / 60.0,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips([(SWAY.to_owned(), sway_clip())].into_iter().collect());
    engine
}

/// Every object's pose after `ticks` ticks, each profiled or not.
fn run(ticks: usize, profiled: bool) -> Vec<Transform> {
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    for _ in 0..ticks {
        if profiled {
            engine.begin_script_profile();
        }
        engine.step(&mut runtime).unwrap();
        if profiled {
            assert_eq!(engine.finish_script_profile().ticks.len(), 1);
        }
    }
    runtime.component_transforms().unwrap().to_vec()
}

#[test]
fn a_profiled_tick_records_each_system_once_in_order_inside_the_tick() {
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    engine.step(&mut runtime).unwrap();
    engine.begin_script_profile();
    engine.step(&mut runtime).unwrap();
    let report = engine.finish_script_profile();
    assert_eq!(report.totals.calls, 1, "the drift script's on_update");
    let [tick] = report.ticks.as_slice() else {
        panic!("one tick: {:?}", report.ticks);
    };
    let order: Vec<System> = tick.spans.iter().map(|span| span.system).collect();
    assert_eq!(
        order,
        [
            System::Input,
            System::Timeline,
            System::Animators,
            System::Events,
            System::Scripts,
            System::Coroutines,
            System::LateUpdate,
            System::Ai,
            System::Navigation,
            System::NetSync,
            System::TwoBoneIk,
            System::Transforms,
            System::Physics,
            System::Particles,
            System::Audio,
        ]
    );
    for pair in tick.spans.windows(2) {
        assert!(
            pair[1].start >= pair[0].start + pair[0].duration,
            "{:?} starts after {:?} ends",
            pair[1].system,
            pair[0].system
        );
    }
    let sum: std::time::Duration = tick.spans.iter().map(|span| span.duration).sum();
    assert!(sum <= tick.total, "{sum:?} > {:?}", tick.total);
    let last = tick.spans.last().unwrap();
    assert!(last.start + last.duration <= tick.total);
}

#[test]
fn no_capture_records_no_spans_and_profiling_changes_no_result() {
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    engine.begin_script_profile();
    let report = engine.finish_script_profile();
    assert!(
        report.ticks.is_empty(),
        "ticks run outside a capture leave nothing"
    );
    assert_eq!(report.totals.calls, 0);

    let (on, off) = (run(90, true), run(90, false));
    let bits = |poses: &[Transform]| {
        poses
            .iter()
            .flat_map(|pose| {
                pose.translation
                    .iter()
                    .chain(&pose.rotation)
                    .chain(&pose.scale)
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(bits(&on), bits(&off));
    // The box fell and the script drifted the rig, so the run did something.
    assert!(off[2].translation[1] < 2.9, "{:?}", off[2]);
    assert!(off[0].translation[0] > 0.0, "{:?}", off[0]);
}

/// The graded-look sample's Turn scene with its camera script attached.
fn turn_scene() -> ComponentScene {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/graded-look")
        .canonicalize()
        .expect("the graded-look sample");
    let mut scene = ComponentScene::open(folder.join("turn.scene.json")).unwrap();
    scene.script_files.insert(
        "turn-source".into(),
        ScriptFile {
            asset_id: "turn-source".into(),
            path: "Assets/turn.lua".into(),
            text: std::fs::read_to_string(folder.join("Assets/turn.lua")).unwrap(),
        },
    );
    for component in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::Script { source_kind, .. } = &mut component.kind {
            *source_kind = None;
        }
    }
    scene
}

#[test]
#[ignore = "prints the tick cost with and without a capture on the graded-look sample"]
fn system_spans_cost_on_the_graded_look_sample() {
    let scene = turn_scene();
    let mut results: [Vec<f64>; 2] = Default::default();
    // Alternate the modes so drift in machine load falls on both.
    for round in 0..6 {
        let profiled = round % 2 == 1;
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for tick in 0..660 {
            let start = std::time::Instant::now();
            if profiled {
                engine.begin_script_profile();
            }
            engine.step(&mut runtime).unwrap();
            if profiled {
                let report = engine.finish_script_profile();
                assert_eq!(report.ticks.len(), 1);
                assert_eq!(report.totals.calls, 1, "the camera's on_update");
            }
            if tick >= 60 {
                results[usize::from(profiled)].push(start.elapsed().as_secs_f64() * 1.0e6);
            }
        }
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    for (profiled, samples) in results.iter_mut().enumerate() {
        samples.sort_by(f64::total_cmp);
        let mean = samples.iter().sum::<f64>() / samples.len() as f64;
        eprintln!(
            "graded-look Turn tick, capture {}: median {:.1} us, mean {:.1} us, p95 {:.1} us, n={} (load average {})",
            if profiled == 1 { "on" } else { "off" },
            samples[samples.len() / 2],
            mean,
            samples[samples.len() * 95 / 100],
            samples.len(),
            load.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
        );
    }
}
