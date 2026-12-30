//! Ragdolls in Play: a Kinematic chain on an Animator's bones follows the
//! animation, a script switches the Animator off and the bodies to Dynamic
//! in one tick, and the character falls, keeps its speed, holds its joint
//! limits and comes to rest. A rejected tick switches nothing; Reset brings
//! the animated character back; a Two Bone IK on the legs stops solving.
use super::*;
use crate::physics::ragdoll::tests::{body_pose, drawn_pose};
use glam::{DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::RigidBodyType;
use serde_json::{json, Value};

const STRIDE: &str = "clip-stride";
/// The runner's forward speed before it goes limp, in units per second.
const SPEED: f64 = 3.0;
const BODIES: [&str; 5] = ["hips", "spine", "head", "thigh", "shin"];

fn object(id: &str, parent: Option<&str>, translation: [f32; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

fn bone(id: &str, collider: Value, joint: Option<Value>) -> Value {
    let mut parts = vec![
        json!({"id": format!("{id}-collider"), "enabled": true, "type": "collider",
            "role": "blocker", "offset": collider["offset"], "shape": collider["shape"]}),
        json!({"id": format!("{id}-rb"), "enabled": true, "type": "rigid_body",
            "body_type": "kinematic", "linear_damping": 0.1, "angular_damping": 1.0}),
    ];
    if let Some(mut joint) = joint {
        joint["id"] = json!(format!("{id}-joint"));
        joint["enabled"] = json!(true);
        joint["type"] = json!("joint");
        parts.push(joint);
    }
    Value::Array(parts)
}

fn capsule(radius: f32, height: f32, down: bool) -> Value {
    let half = if down { -height / 2.0 } else { height / 2.0 };
    json!({"offset": [0.0, half, 0.0],
        "shape": {"type": "capsule", "radius": radius, "height": height}})
}

/// Runner (moved by the script) > rig (Animator) > hips > spine > head, and
/// hips > thigh > shin > foot. Every bone but the foot has a Kinematic body.
fn scene(script: &str, ik: bool) -> ComponentScene {
    let ball = |parent: &str, at: [f32; 3], limit: f32| {
        json!({"kind": "ball", "connected_body": parent, "connected_anchor": at,
            "limits": [-limit, limit]})
    };
    let mut foot = vec![];
    if ik {
        foot.push(
            json!({"id": "foot-ik", "enabled": true, "type": "two_bone_ik",
            "target": "ik-target"}),
        );
    }
    let objects = vec![
        object(
            "floor",
            None,
            [0.0, -0.5, 0.0],
            json!([{"id": "floor-collider", "enabled": true, "type": "collider",
                "role": "blocker", "offset": [0.0, 0.0, 0.0],
                "shape": {"type": "box", "half_extents": [30.0, 0.5, 30.0]}}]),
        ),
        object(
            "runner",
            None,
            [0.0; 3],
            json!([{"id": "runner-script", "enabled": true, "type": "script",
                "binding": {"object_id": "runner", "source_id": "driver", "enabled": true,
                    "properties": {}}}]),
        ),
        object(
            "rig",
            Some("runner"),
            [0.0; 3],
            json!([{"id": "rig-animator", "enabled": true, "type": "animator",
                "binding": {"clip": STRIDE, "looping": true,
                    "targets": {"Rig/Hips": "hips", "Rig/Hips/Thigh": "thigh"}}}]),
        ),
        object(
            "hips",
            Some("rig"),
            [0.0, 1.06, 0.0],
            bone(
                "hips",
                json!({"offset": [0.0, 0.0, 0.0],
                    "shape": {"type": "box", "half_extents": [0.2, 0.1, 0.15]}}),
                None,
            ),
        ),
        object(
            "spine",
            Some("hips"),
            [0.0, 0.15, 0.0],
            bone(
                "spine",
                capsule(0.12, 0.4, false),
                Some(ball("hips", [0.0, 0.15, 0.0], 0.4)),
            ),
        ),
        object(
            "head",
            Some("spine"),
            [0.0, 0.45, 0.0],
            bone(
                "head",
                capsule(0.12, 0.26, false),
                Some(ball("spine", [0.0, 0.45, 0.0], 0.4)),
            ),
        ),
        object(
            "thigh",
            Some("hips"),
            [0.12, -0.1, 0.0],
            bone(
                "thigh",
                capsule(0.07, 0.45, true),
                Some(ball("hips", [0.12, -0.1, 0.0], 0.6)),
            ),
        ),
        object(
            "shin",
            Some("thigh"),
            [0.0, -0.45, 0.0],
            bone(
                "shin",
                capsule(0.06, 0.45, true),
                Some(json!({"kind": "hinge", "connected_body": "thigh",
                    "connected_anchor": [0.0, -0.45, 0.0], "axis": [1.0, 0.0, 0.0],
                    "limits": [0.0, 2.0]})),
            ),
        ),
        object("foot", Some("shin"), [0.0, -0.45, 0.0], Value::Array(foot)),
        object("ik-target", None, [0.12, 3.0, 0.6], json!([])),
    ];
    let file = json!({"format": "rot-scene", "format_version": 23, "joints_follow_owner": true,
        "scene": {"id": "ragdoll", "objects": objects}});
    let mut scene =
        ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    scene.script_files.insert(
        "driver".into(),
        rot_scene::component_scene::ScriptFile {
            asset_id: "driver".into(),
            path: "Assets/driver.lua".into(),
            text: script.into(),
        },
    );
    scene
}

/// The runner moves forward until 0.5 s, then goes limp in that tick.
fn driver(after_switch: &str) -> String {
    format!(
        r#"local t = 0
        local limp = false
        return {{ on_update = function(_, _, dt, host)
            if limp then return end
            t = t + dt
            host.self:set_transform({{translation={{0, 0, {SPEED} * t}}, rotation={{0,0,0}}, scale={{1,1,1}}}})
            if t >= 0.5 then
                limp = true
                local animator = host.find("rig"):component("Animator")
                animator.enabled = false
                assert(animator.enabled == false, "the getter shows the staged switch")
                for _, id in ipairs({{"hips", "spine", "head", "thigh", "shin"}}) do
                    local body = host.find(id):component("RigidBody")
                    body.body_type = "dynamic"
                    assert(body.body_type == "dynamic", "the getter shows the staged switch")
                end
                {after_switch}
            end
        end }}"#
    )
}

/// A one-second stride: the hips sway about Y and the thigh swings about X.
fn stride_clip() -> Arc<Clip> {
    let turn = |axis: [f64; 3], angle: f64| {
        let (sin, cos) = (angle / 2.0).sin_cos();
        [axis[0] * sin, axis[1] * sin, axis[2] * sin, cos]
    };
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig/Hips", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0],
             "values": [turn([0.0, 1.0, 0.0], -0.2), turn([0.0, 1.0, 0.0], 0.2), turn([0.0, 1.0, 0.0], -0.2)]},
            {"node": "Rig/Hips/Thigh", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0],
             "values": [turn([1.0, 0.0, 0.0], -0.4), turn([1.0, 0.0, 0.0], 0.4), turn([1.0, 0.0, 0.0], -0.4)]}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips([(STRIDE.to_owned(), stride_clip())].into());
    engine
}

fn body_types(runtime: &Runtime) -> Vec<RigidBodyType> {
    let world = runtime.component_world.as_ref().unwrap();
    BODIES
        .iter()
        .map(|id| {
            let object = &world.scene.objects[world.object_indices[*id]];
            object
                .components
                .iter()
                .find_map(|part| match part.kind {
                    Component::RigidBody { body_type, .. } => Some(body_type),
                    _ => None,
                })
                .unwrap()
        })
        .collect()
}

fn velocity(runtime: &Runtime, id: &str) -> (DVec3, DVec3) {
    let physics = runtime
        .component_world
        .as_ref()
        .and_then(|world| world.physics.as_ref())
        .unwrap()
        .borrow();
    let (linear, angular) = physics.component_velocities(&format!("{id}-rb")).unwrap();
    (
        DVec3::from_array(linear.map(f64::from)),
        DVec3::from_array(angular.map(f64::from)),
    )
}

/// How far the owner's rotation is from its authored rotation against its
/// parent (identity here), in radians.
fn joint_turn(runtime: &Runtime, child: &str, parent: &str) -> DQuat {
    let child = body_pose(runtime, &format!("{child}-rb")).1;
    let parent = body_pose(runtime, &format!("{parent}-rb")).1;
    (parent.inverse() * child).normalize()
}

fn animators(runtime: &Runtime) -> usize {
    runtime.component_world.as_ref().unwrap().animations.len()
}

#[test]
fn a_kinematic_chain_on_an_animator_goes_limp_in_one_tick_and_comes_to_rest() {
    let mut engine = engine();
    let scene = scene(&driver(""), false);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // Before the switch the bodies are Kinematic and follow the animation.
    let mut ticks = 0;
    while body_types(&runtime)[0] == RigidBodyType::Kinematic {
        assert_eq!(animators(&runtime), 1);
        let before = velocity(&runtime, "hips").0;
        engine.step(&mut runtime).unwrap();
        ticks += 1;
        assert!(ticks < 60, "the script switches at 0.5 s");
        if body_types(&runtime)[0] == RigidBodyType::Kinematic {
            for id in BODIES {
                let (drawn, turn) = drawn_pose(&runtime, id);
                let (body, body_turn) = body_pose(&runtime, &format!("{id}-rb"));
                assert!(drawn.distance(body) < 1e-6, "{id} follows the animation");
                assert!(turn.angle_between(body_turn) < 1e-6, "{id} turns with it");
            }
            continue;
        }
        // The switch tick: every body is Dynamic at once, the Animator no
        // longer runs, and the hips kept their forward speed.
        assert!(body_types(&runtime)
            .iter()
            .all(|kind| *kind == RigidBodyType::Dynamic));
        assert_eq!(animators(&runtime), 0, "the Animator stopped posing");
        let after = velocity(&runtime, "hips").0;
        assert!((before.z - SPEED).abs() < 0.3, "Kinematic speed {before}");
        assert!(
            (after.z - before.z).abs() < 0.3,
            "kept its forward speed: {before} then {after}"
        );
    }
    // The bones are free: a script may now move them.
    let world = runtime.component_world.as_ref().unwrap();
    assert!(!world.protected(world.object_indices["thigh"]));

    let start = drawn_pose(&runtime, "hips").0;
    let mut worst_ball: f64 = 0.0;
    let mut knee = (f64::MAX, f64::MIN);
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        for (child, parent) in [("spine", "hips"), ("head", "spine"), ("thigh", "hips")] {
            let limit = if child == "thigh" { 0.6 } else { 0.4 };
            // Each axis stays within its limit, so the whole turn stays
            // within the limit on three axes at once.
            let turn = joint_turn(&runtime, child, parent).angle_between(DQuat::IDENTITY);
            worst_ball = worst_ball.max(turn / (limit * 3f64.sqrt()));
        }
        let shin = joint_turn(&runtime, "shin", "thigh");
        let (axis, angle) = shin.to_axis_angle();
        let bend = if axis.x < 0.0 { -angle } else { angle };
        knee = (knee.0.min(bend), knee.1.max(bend));
    }
    assert!(
        worst_ball < 1.1,
        "Ball limits hold over 600 ticks: {worst_ball}"
    );
    assert!(
        knee.0 > -0.15 && knee.1 < 2.15,
        "the knee stays in its hinge range: {knee:?}"
    );
    // It fell forward of where it went limp and lies on the floor, still.
    let rest = drawn_pose(&runtime, "hips").0;
    assert!(rest.z > start.z + 0.2, "carried forward: {start} to {rest}");
    for id in BODIES {
        let (at, _) = body_pose(&runtime, &format!("{id}-rb"));
        assert!(at.y > 0.0 && at.y < 0.5, "{id} lies on the floor at {at}");
        let (linear, angular) = velocity(&runtime, id);
        assert!(
            linear.length() < 0.05 && angular.length() < 0.1,
            "{id} is at rest: {linear} {angular}"
        );
    }

    // Reset brings the animated character back.
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(animators(&runtime), 1);
    assert!(body_types(&runtime)
        .iter()
        .all(|kind| *kind == RigidBodyType::Kinematic));
    engine.step(&mut runtime).unwrap();
    let (hips, _) = drawn_pose(&runtime, "hips");
    assert!((hips.y - 1.06).abs() < 1e-4, "standing again: {hips}");
}

#[test]
fn a_rejected_tick_switches_nothing() {
    let mut engine = engine();
    let mut runtime = engine
        .reset_component(&scene(&driver("error(\"stumble\")"), false), 0)
        .unwrap();
    let mut failed = false;
    for _ in 0..60 {
        if engine.step(&mut runtime).is_err() {
            failed = true;
            break;
        }
    }
    assert!(failed, "the switching tick fails");
    assert!(body_types(&runtime)
        .iter()
        .all(|kind| *kind == RigidBodyType::Kinematic));
    assert_eq!(animators(&runtime), 1, "the Animator still poses");
    let physics = runtime
        .component_world
        .as_ref()
        .and_then(|world| world.physics.as_ref())
        .unwrap()
        .borrow();
    for id in BODIES {
        let kind = physics.body_type(&format!("{id}-rb"));
        assert_eq!(kind, Some(RigidBodyType::Kinematic), "{id}");
    }
}

#[test]
fn two_bone_ik_lets_go_of_a_leg_whose_bodies_are_dynamic() {
    // The foot reaches for a target well above the hips. While the leg is
    // Kinematic the IK lifts it; once the bodies are Dynamic the chain is
    // skipped, so the leg falls with the rest instead of reaching up.
    let mut engine = engine();
    let mut runtime = engine
        .reset_component(&scene(&driver(""), true), 0)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    let foot = drawn_pose(&runtime, "foot").0;
    let hips = drawn_pose(&runtime, "hips").0;
    assert!(foot.y > hips.y, "IK lifts the foot while Kinematic: {foot}");
    for _ in 0..300 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(body_types(&runtime)[3], RigidBodyType::Dynamic);
    let foot = drawn_pose(&runtime, "foot").0;
    assert!(foot.y < 0.4, "the dynamic leg lies down: {foot}");
    let world = runtime.component_world.as_ref().unwrap();
    assert!(
        !world.protected(world.object_indices["shin"]),
        "IK no longer protects a dynamic chain"
    );
}

#[path = "animator_from_pose_tests.rs"]
mod from_pose;
#[path = "loose_bones_tests.rs"]
mod loose;
