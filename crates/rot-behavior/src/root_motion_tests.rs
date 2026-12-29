//! Root Motion in Play: travel adds up across loop seams at any tick rate,
//! blends with the pose, stays out of the bone, is stopped by walls through a
//! Character Controller, and commits only with its tick.
use super::*;
use glam::{DQuat, EulerRot};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{yaw_of, BindingTarget, Planar};
use serde_json::{json, Value};

const WALK: &str = "clip-walk";
const SLOW: &str = "clip-slow";
const FAST: &str = "clip-fast";

/// A one-second clip whose root walks `distance` along +Z, turns `degrees`
/// left, and bobs between 0.9 and 1.0 m.
fn walk_clip(distance: f32, degrees: f32) -> Arc<Clip> {
    let half = (degrees.to_radians() / 2.0).sin_cos();
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig/Root", "property": "translation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0],
             "values": [[0.0, 0.9, 0.0], [0.0, 1.0, distance / 2.0], [0.0, 0.9, distance]]},
            {"node": "Rig/Root", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [[0.0, 0.0, 0.0, 1.0], [0.0, half.0, 0.0, half.1]]}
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

/// Walker (moved) > Rig (Animator) > Root (bone), with an optional wall at z = 3.
fn scene(machine: Option<Value>, controller: bool, wall: bool) -> ComponentScene {
    let mut animator = json!({"id": "rig-animator", "enabled": true, "type": "animator",
        "binding": {"clip": WALK, "looping": true, "targets": {"Rig/Root": "root"}},
        "root_motion": {"node": "Rig/Root", "target": "walker"}});
    if let Some(machine) = machine {
        animator["state_machine"] = machine;
    }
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
    if wall {
        objects.push(object(
            "wall",
            None,
            [0.0, 1.0, 3.0],
            json!([{"id": "wall-collider", "enabled": true, "type": "collider", "role": "blocker",
                "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [3.0, 1.0, 0.25]}}]),
        ));
    }
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "root-motion", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

fn engine(dt: f64, clips: &[(&str, Arc<Clip>)]) -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: dt,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips(
        clips
            .iter()
            .map(|(id, clip)| ((*id).to_owned(), Arc::clone(clip)))
            .collect(),
    );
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

fn planar(transform: &Transform) -> Planar {
    let [x, y, z] = transform.rotation.map(f64::from);
    Planar {
        x: f64::from(transform.translation[0]),
        z: f64::from(transform.translation[2]),
        yaw: yaw_of(DQuat::from_euler(EulerRot::ZYX, z, y, x)),
    }
}

fn assert_near(actual: Planar, expected: Planar, what: &str) {
    let yaw = (actual.yaw - expected.yaw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    assert!(
        (actual.x - expected.x).abs() < 1e-3
            && (actual.z - expected.z).abs() < 1e-3
            && yaw.abs() < 1e-3,
        "{what}: {actual:?}, expected {expected:?}"
    );
}

#[test]
fn travel_adds_up_over_loops_at_60_and_20_hz_and_the_bone_stays_in_place() {
    let loop_move = Planar {
        x: 0.0,
        z: 2.0,
        yaw: std::f64::consts::FRAC_PI_2,
    };
    for hz in [60.0, 20.0] {
        for (degrees, each) in [
            (
                0.0,
                Planar {
                    yaw: 0.0,
                    ..loop_move
                },
            ),
            (90.0, loop_move),
        ] {
            let mut engine = engine(1.0 / hz, &[(WALK, walk_clip(2.0, degrees))]);
            let mut runtime = engine
                .reset_component(&scene(None, false, false), 0)
                .unwrap();
            let mut expected = Planar::IDENTITY;
            let mut path = 0.0;
            for loops in 1..=5 {
                for tick in 0..hz as usize {
                    engine.step(&mut runtime).unwrap();
                    let bone = pose(&runtime, "root");
                    assert_eq!([bone.translation[0], bone.translation[2]], [0.0, 0.0]);
                    assert!(planar(bone).yaw.abs() < 1e-6, "the bone does not turn");
                    // Height stays on the bone: 0.9 m at a loop seam, 1.0 m halfway.
                    if tick + 1 == hz as usize / 2 {
                        assert!((bone.translation[1] - 1.0).abs() < 1e-4, "{bone:?}");
                    }
                }
                let before = expected;
                expected = expected.then(each);
                path += ((expected.x - before.x).powi(2) + (expected.z - before.z).powi(2)).sqrt();
                assert_near(
                    planar(pose(&runtime, "walker")),
                    expected,
                    &format!("{hz} Hz, {degrees}° turn, after {loops} loops"),
                );
                assert!((path - 2.0 * f64::from(loops)).abs() < 1e-9);
            }
            if degrees == 0.0 {
                assert!((planar(pose(&runtime, "walker")).z - 10.0).abs() < 1e-3);
            }
        }
    }
}

#[test]
fn a_crossfade_travels_the_blended_distance() {
    let machine = json!({
        "entry_state": "Slow",
        "parameters": {"fast": {"type": "bool"}},
        "states": [{"name": "Slow", "clip": SLOW}, {"name": "Fast", "clip": FAST}],
        "transitions": [{"from": "Slow", "to": "Fast", "duration": 0.5,
            "conditions": [{"op": "is_true", "parameter": "fast"}]}]
    });
    let mut engine = engine(
        0.125,
        &[
            (WALK, walk_clip(1.0, 0.0)),
            (SLOW, walk_clip(1.0, 0.0)),
            (FAST, walk_clip(3.0, 0.0)),
        ],
    );
    let mut runtime = engine
        .reset_component(&scene(Some(machine), false, false), 0)
        .unwrap();
    for _ in 0..8 {
        engine.step(&mut runtime).unwrap();
    }
    assert!((planar(pose(&runtime, "walker")).z - 1.0).abs() < 1e-6);
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                animator_params: vec![LiveAnimatorParamPatch::SetBool {
                    component_id: "rig-animator".into(),
                    parameter: "fast".into(),
                    value: true,
                }],
                ..Default::default()
            },
        )
        .unwrap();
    // Four blended ticks at weights 1/4, 1/2, 3/4 and 1 of the fast clip,
    // then four fast ones: 1 + 0.125 * (4 + 2 * 2.5) + 4 * 0.375.
    for _ in 0..8 {
        engine.step(&mut runtime).unwrap();
    }
    let z = planar(pose(&runtime, "walker")).z;
    assert!((z - 3.625).abs() < 1e-5, "{z}");
}

fn script(text: &str) -> (ScriptFile, ComponentInstance) {
    (
        ScriptFile {
            asset_id: "mover".into(),
            path: "Assets/mover.lua".into(),
            text: text.into(),
        },
        ComponentInstance {
            id: "walker-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("walker".into()),
                    source_id: "mover".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        },
    )
}

fn with_script(mut scene: ComponentScene, text: &str) -> ComponentScene {
    let (file, component) = script(text);
    scene.script_files.insert("mover".into(), file);
    scene.objects[0].components.push(component);
    scene
}

#[test]
fn a_character_controller_carries_root_travel_into_walls_and_adds_script_moves() {
    let clips = [(WALK, walk_clip(2.0, 0.0))];
    let mut engine = engine(1.0 / 60.0, &clips);
    let mut runtime = engine.reset_component(&scene(None, true, true), 0).unwrap();
    for _ in 0..240 {
        engine.step(&mut runtime).unwrap();
    }
    // The capsule (radius 0.3) stops at the wall's face at z = 2.75.
    let z = planar(pose(&runtime, "walker")).z;
    assert!((2.3..2.46).contains(&z), "stopped at the wall: {z}");

    let mut open = engine
        .reset_component(&scene(None, true, false), 0)
        .unwrap();
    for _ in 0..240 {
        engine.step(&mut open).unwrap();
    }
    assert!((planar(pose(&open, "walker")).z - 8.0).abs() < 1e-3);

    // A script's controller:move in the same tick starts where root motion left it.
    let sideways = with_script(
        scene(None, true, false),
        r#"return { on_update = function(_, _, dt, host)
            host.self:component("CharacterController"):move({1.5 * dt, 0, 0})
        end }"#,
    );
    let mut runtime = engine.reset_component(&sideways, 0).unwrap();
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    let walked = planar(pose(&runtime, "walker"));
    assert!((walked.x - 1.5).abs() < 1e-3, "{walked:?}");
    assert!((walked.z - 2.0).abs() < 1e-3, "{walked:?}");
}

#[test]
fn a_rejected_tick_moves_nothing_and_reset_returns_to_the_start() {
    let clips = [(WALK, walk_clip(2.0, 90.0))];
    let failing = with_script(
        scene(None, true, false),
        r#"local ticks = 0
        return { on_update = function()
            ticks = ticks + 1
            if ticks == 31 then error("abort tick") end
        end }"#,
    );
    let mut engine = engine(1.0 / 60.0, &clips);
    let mut runtime = engine.reset_component(&failing, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let before = pose(&runtime, "walker").clone();
    assert!(planar(&before).z > 0.5, "{before:?}");
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("abort tick"), "{error:?}");
    assert_eq!(pose(&runtime, "walker"), &before);

    let again = engine.reset_component(&failing, 0).unwrap();
    assert_eq!(pose(&again, "walker"), &Transform::default());
    assert_eq!(pose(&again, "root").translation, [0.0, 0.9, 0.0]);
}

#[test]
fn scripts_switch_root_motion_and_a_dynamic_body_target_is_refused() {
    let clips = [(WALK, walk_clip(2.0, 0.0))];
    let switching = with_script(
        scene(None, false, false),
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            local animator = host.find("rig"):component("Animator")
            if ticks == 30 then
                assert(animator.root_motion == true)
                animator.root_motion = false
                assert(animator.root_motion == false)
            end
        end }"#,
    );
    let mut engine = engine(1.0 / 60.0, &clips);
    let mut runtime = engine.reset_component(&switching, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let stopped = planar(pose(&runtime, "walker")).z;
    assert!((stopped - 1.0).abs() < 1e-3, "{stopped}");
    for _ in 0..15 {
        engine.step(&mut runtime).unwrap();
    }
    // Off: the walker stays and the bone plays its own travel again.
    assert!((planar(pose(&runtime, "walker")).z - stopped).abs() < 1e-9);
    assert!((pose(&runtime, "root").translation[2] - 1.5).abs() < 1e-3);

    let mut plain = scene(None, false, false);
    let Component::Animator { root_motion, .. } = &mut plain.objects[1].components[0].kind else {
        unreachable!();
    };
    *root_motion = None;
    let refused = with_script(
        plain,
        r#"return { on_update = function(_, _, _, host)
            host.find("rig"):component("Animator").root_motion = true
        end }"#,
    );
    let mut runtime = engine.reset_component(&refused, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("no Root Motion node"), "{error:?}");

    let mut dynamic = scene(None, false, false);
    dynamic.objects[0].components.push(ComponentInstance {
        id: "walker-body".into(),
        enabled: true,
        kind: serde_json::from_value(json!({"type": "rigid_body", "body_type": "dynamic"}))
            .unwrap(),
    });
    let error = engine.reset_component(&dynamic, 0).unwrap_err();
    assert!(
        error.message.contains("walker has a Dynamic Rigid Body"),
        "{error:?}"
    );
}

/// 100 walkers, each an Animator on a two-bone rig, with or without Root
/// Motion; the median and p99 of 600 fixed ticks in milliseconds.
fn bench_100_animators(root_motion: bool) -> (f64, f64) {
    let mut objects = Vec::new();
    for index in 0..100_u8 {
        let walker = format!("walker-{index:03}");
        let rig = format!("rig-{index:03}");
        let (root, hips) = (format!("root-{index:03}"), format!("hips-{index:03}"));
        let mut animator = json!({"id": format!("{rig}-animator"), "enabled": true, "type": "animator",
            "binding": {"clip": WALK, "looping": true,
                "targets": {"Rig/Root": root, "Rig/Root/Hips": hips}}});
        if root_motion {
            animator["root_motion"] = json!({"node": "Rig/Root", "target": walker});
        }
        let (x, z) = (f32::from(index % 10) * 2.0, f32::from(index / 10) * 2.0);
        objects.push(object(&walker, None, [x, 0.0, z], json!([])));
        objects.push(object(&rig, Some(&walker), [0.0; 3], json!([animator])));
        objects.push(object(&root, Some(&rig), [0.0, 0.9, 0.0], json!([])));
        objects.push(object(&hips, Some(&root), [0.0, 0.1, 0.0], json!([])));
    }
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "root-motion-bench", "objects": objects}});
    let scene = ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    let mut engine = engine(1.0 / 60.0, &[(WALK, walk_clip(1.4, 30.0))]);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    let last = planar(pose(&runtime, "walker-099"));
    assert_eq!(last.x != 18.0 || last.z != 18.0, root_motion, "{last:?}");
    samples.sort_by(f64::total_cmp);
    (
        samples[samples.len() / 2],
        samples[samples.len() * 99 / 100],
    )
}

#[test]
#[ignore = "release performance benchmark: 100 Animators with Root Motion"]
fn bench_100_animators_root_motion() {
    let (median, p99) = bench_100_animators(true);
    println!(
        "root motion bench: 100 Animators with Root Motion, tick median {median:.3} ms, p99 {p99:.3} ms"
    );
}

#[test]
#[ignore = "release performance benchmark: the same 100 Animators without Root Motion"]
fn bench_100_animators_without_root_motion() {
    let (median, p99) = bench_100_animators(false);
    println!(
        "root motion bench: 100 Animators without Root Motion, tick median {median:.3} ms, p99 {p99:.3} ms"
    );
}

/// P5B-129: a skinned mesh bound to the root bone travels with the target.
/// Its joint matrix is the bone held in place under the walker: at a loop
/// seam 0.9 m up, halfway 1.0 m up, and as far along +Z as the walker went.
#[test]
fn a_skinned_mesh_on_the_root_bone_travels_with_the_target() {
    use rot_scene::component_scene::Geometry;
    let mut skinned = scene(None, false, false);
    skinned.objects[1].components.extend([
        ComponentInstance {
            id: "rig-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        },
        ComponentInstance {
            id: "rig-skin".into(),
            enabled: true,
            kind: Component::Skin {
                joints: vec!["root".into()],
                inverse_bind_matrices: vec![glam::Mat4::IDENTITY.to_cols_array()],
            },
        },
    ]);
    let mut engine = engine(1.0 / 60.0, &[(WALK, walk_clip(2.0, 0.0))]);
    let mut runtime = engine.reset_component(&skinned, 0).unwrap();
    let joint = |runtime: &Runtime| {
        let matrices = runtime.draw_frame.hierarchy().unwrap().skin_matrices();
        assert_eq!(matrices.len(), 1, "one joint is skinned");
        matrices[0].w_axis.truncate()
    };
    for (ticks, expected) in [
        (30, glam::Vec3::new(0.0, 1.0, 1.0)),
        (30, glam::Vec3::new(0.0, 0.9, 2.0)),
        (60, glam::Vec3::new(0.0, 0.9, 4.0)),
    ] {
        for _ in 0..ticks {
            engine.step(&mut runtime).unwrap();
        }
        let walker = planar(pose(&runtime, "walker"));
        assert!(
            (walker.z - f64::from(expected.z)).abs() < 1e-3,
            "{walker:?}"
        );
        let shown = joint(&runtime);
        assert!(
            shown.abs_diff_eq(expected, 1e-3),
            "the skinned joint is at {shown:?}, expected {expected:?}"
        );
    }
}

/// P5B-129: a blend-tree state travels the blend of its children's travel.
/// Halfway between a 1 m and a 3 m walk, each one-second loop moves 2 m.
#[test]
fn a_blend_tree_state_travels_the_blended_distance() {
    let machine = json!({
        "entry_state": "Walk",
        "parameters": {"speed": {"type": "float", "default": 0.5}},
        "states": [{"name": "Walk", "blend": {"parameter": "speed", "children": [
            {"clip": SLOW, "threshold": 0.0},
            {"clip": FAST, "threshold": 1.0}
        ]}}]
    });
    let mut engine = engine(
        1.0 / 60.0,
        &[
            (WALK, walk_clip(1.0, 0.0)),
            (SLOW, walk_clip(1.0, 0.0)),
            (FAST, walk_clip(3.0, 0.0)),
        ],
    );
    let mut runtime = engine
        .reset_component(&scene(Some(machine), false, false), 0)
        .unwrap();
    for loops in 1..=3 {
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
            let bone = pose(&runtime, "root");
            assert_eq!([bone.translation[0], bone.translation[2]], [0.0, 0.0]);
        }
        let z = planar(pose(&runtime, "walker")).z;
        assert!(
            (z - 2.0 * f64::from(loops)).abs() < 1e-3,
            "after {loops} loops: {z}"
        );
    }
}

/// P5B-129: a Kinematic Rigid Body target moves by the root travel as a
/// staged transform, loop after loop; it is not refused as a Dynamic one
/// is, and physics does not hold it back where it started.
#[test]
fn a_kinematic_body_target_travels_with_root_motion() {
    let mut kinematic = scene(None, false, false);
    kinematic.objects[0].components.extend([
        ComponentInstance {
            id: "walker-body".into(),
            enabled: true,
            kind: serde_json::from_value(json!({"type": "rigid_body", "body_type": "kinematic"}))
                .unwrap(),
        },
        ComponentInstance {
            id: "walker-collider".into(),
            enabled: true,
            kind: serde_json::from_value(json!({"type": "collider", "role": "blocker",
                "offset": [0.0, 0.9, 0.0], "shape": {"type": "box", "half_extents": [0.3, 0.9, 0.3]}}))
            .unwrap(),
        },
    ]);
    let mut engine = engine(1.0 / 60.0, &[(WALK, walk_clip(2.0, 90.0))]);
    let mut runtime = engine.reset_component(&kinematic, 0).unwrap();
    let mut expected = Planar::IDENTITY;
    let each = Planar {
        x: 0.0,
        z: 2.0,
        yaw: std::f64::consts::FRAC_PI_2,
    };
    for loops in 1..=3 {
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        expected = expected.then(each);
        assert_near(
            planar(pose(&runtime, "walker")),
            expected,
            &format!("kinematic walker after {loops} loops"),
        );
    }
}

/// P5B-147: a two-parameter tree travels the weighted blend of its clips'
/// travel. Halfway on the diagonal between a 3 m forward walk and a 3 m
/// side step, with a standing clip at the centre, each clip has a third:
/// each one-second loop moves 1 m forward and 1 m sideways.
#[test]
fn a_two_parameter_tree_travels_the_weighted_blend_of_its_clips() {
    let side = {
        let bytes = serde_json::to_vec(&json!({
            "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
                {"node": "Rig/Root", "property": "translation", "interpolation": "linear",
                 "times": [0.0, 1.0], "values": [[0.0, 0.9, 0.0], [3.0, 0.9, 0.0]]}
            ]
        }))
        .unwrap();
        Arc::new(Clip::decode(&bytes).unwrap())
    };
    let machine = json!({
        "entry_state": "Move",
        "parameters": {"x": {"type": "float", "default": 0.5}, "y": {"type": "float", "default": 0.5}},
        "states": [{"name": "Move", "blend": {"parameter": "x", "parameter_y": "y", "children": [
            {"clip": WALK, "threshold": 0.0},
            {"clip": FAST, "threshold": 0.0, "threshold_y": 1.0},
            {"clip": SLOW, "threshold": 1.0}
        ]}}]
    });
    let mut engine = engine(
        1.0 / 60.0,
        &[
            (WALK, walk_clip(0.0, 0.0)),
            (SLOW, side),
            (FAST, walk_clip(3.0, 0.0)),
        ],
    );
    let mut runtime = engine
        .reset_component(&scene(Some(machine), false, false), 0)
        .unwrap();
    for loops in 1..=3 {
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
            let bone = pose(&runtime, "root");
            assert_eq!([bone.translation[0], bone.translation[2]], [0.0, 0.0]);
        }
        let expected = Planar {
            x: f64::from(loops),
            z: f64::from(loops),
            yaw: 0.0,
        };
        assert_near(
            planar(pose(&runtime, "walker")),
            expected,
            &format!("after {loops} loops"),
        );
    }
}
