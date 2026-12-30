//! Loose bones in Play: a runner whose arm physics has while the clip plays
//! the rest, let go and taken back, turned about, saved in the middle.
//!
//! runner (moved by the script) > rig (Animator) > hips > spine > collar >
//! upper > fore > hand, and spine > off, the other arm. The collar and the
//! hand have no body. The clip swings the upper arm past the limits of its
//! Joint and turns the forearm off the axis of its Hinge.
use super::*;

const RUN: &str = "clip-run";
const RIG: [&str; 7] = ["hips", "spine", "collar", "upper", "fore", "hand", "off"];

fn run_clip() -> Arc<Clip> {
    let turn = |axis: DVec3, angle: f64| DQuat::from_axis_angle(axis.normalize(), angle).to_array();
    let track = |node: &str, values: [[f64; 4]; 3]| {
        json!({"node": node, "property": "rotation", "interpolation": "linear",
            "times": [0.0, 0.4, 0.8], "values": values})
    };
    let swing = |node: &str, axis: DVec3, from: f64, to: f64| {
        track(node, [turn(axis, from), turn(axis, to), turn(axis, from)])
    };
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 0.8, "tracks": [
            swing("Hips", DVec3::Y, -0.2, 0.2),
            swing("Collar", DVec3::Z, 0.0, 0.25),
            swing("Upper", DVec3::X, -0.8, 0.8),
            swing("Fore", DVec3::new(1.0, 0.3, 0.1), 0.4, 1.2),
            swing("Hand", DVec3::Z, -0.5, 0.5),
            swing("Off", DVec3::X, 0.8, -0.8),
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

pub(super) fn run_engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips([(RUN.to_owned(), run_clip())].into());
    engine
}

/// The runner's objects with `name` before each ID, standing at `x`.
fn runner(name: &str, x: f32) -> Vec<Value> {
    let id = |id: &str| format!("{name}{id}");
    let ball = |parent: &str, at: [f32; 3], limit: f32| {
        Some(
            json!({"kind": "ball", "connected_body": id(parent), "connected_anchor": at,
            "limits": [-limit, limit]}),
        )
    };
    let targets: serde_json::Map<_, _> = ["Hips", "Collar", "Upper", "Fore", "Hand", "Off"]
        .map(|bone| (bone.to_owned(), json!(id(&bone.to_lowercase()))))
        .into_iter()
        .collect();
    vec![
        object(&id("runner"), None, [x, 0.0, 0.0], json!([])),
        object(
            &id("rig"),
            Some(&id("runner")),
            [0.0; 3],
            json!([{"id": id("rig-animator"), "enabled": true, "type": "animator",
                "binding": {"clip": RUN, "looping": true, "targets": targets}}]),
        ),
        object(
            &id("hips"),
            Some(&id("rig")),
            [0.0, 1.0, 0.0],
            bone(
                &id("hips"),
                json!({"offset": [0.0, 0.0, 0.0],
                    "shape": {"type": "box", "half_extents": [0.16, 0.1, 0.1]}}),
                None,
            ),
        ),
        object(
            &id("spine"),
            Some(&id("hips")),
            [0.0, 0.15, 0.0],
            bone(
                &id("spine"),
                capsule(0.14, 0.45, false),
                ball("hips", [0.0, 0.15, 0.0], 0.4),
            ),
        ),
        object(
            &id("collar"),
            Some(&id("spine")),
            [0.08, 0.4, 0.0],
            json!([]),
        ),
        object(
            &id("upper"),
            Some(&id("collar")),
            [0.14, 0.0, 0.0],
            bone(
                &id("upper"),
                capsule(0.05, 0.3, true),
                ball("spine", [0.22, 0.4, 0.0], 0.5),
            ),
        ),
        object(
            &id("fore"),
            Some(&id("upper")),
            [0.0, -0.3, 0.0],
            bone(
                &id("fore"),
                capsule(0.04, 0.26, true),
                Some(json!({"kind": "hinge", "connected_body": id("upper"),
                    "connected_anchor": [0.0, -0.3, 0.0], "axis": [1.0, 0.0, 0.0],
                    "limits": [0.0, 2.2]})),
            ),
        ),
        object(&id("hand"), Some(&id("fore")), [0.0, -0.26, 0.0], json!([])),
        object(
            &id("off"),
            Some(&id("spine")),
            [-0.22, 0.4, 0.0],
            bone(
                &id("off"),
                capsule(0.05, 0.3, true),
                ball("spine", [-0.22, 0.4, 0.0], 0.5),
            ),
        ),
    ]
}

/// `characters` side by side over a floor, with `script` on an object of its
/// own.
pub(super) fn arms(characters: &[(&str, f32)], script: &str) -> ComponentScene {
    let mut objects = vec![
        object(
            "floor",
            None,
            [0.0, -0.5, 0.0],
            json!([{"id": "floor-collider", "enabled": true, "type": "collider",
                "role": "blocker", "offset": [0.0, 0.0, 0.0],
                "shape": {"type": "box", "half_extents": [50.0, 0.5, 50.0]}}]),
        ),
        object(
            "driver",
            None,
            [0.0; 3],
            json!([{"id": "driver-script", "enabled": true, "type": "script",
                "binding": {"object_id": "driver", "source_id": "driver", "enabled": true,
                    "properties": {}}}]),
        ),
    ];
    for (name, x) in characters {
        objects.extend(runner(name, *x));
    }
    let file = json!({"format": "rot-scene", "format_version": 23, "joints_follow_owner": true,
        "scene": {"id": "arms", "objects": objects}});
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

/// Runs at 3 units a second; `each` runs every tick with `tick`, `animator`
/// and `arm(weight, options)`.
pub(super) fn running(each: &str) -> String {
    format!(
        r#"local tick = 0
        return {{ on_update = function(_, _, dt, host)
            tick = tick + 1
            local runner = host.find("runner")
            local at = {{0, 0, 3 * tick * dt}}
            local facing = {{0, 0, 0}}
            local animator = host.find("rig"):component("Animator")
            local function arm(weight, options)
                animator:set_loose(host.find("upper"), weight, options)
            end
            {each}
            runner:set_transform({{translation = at, rotation = facing, scale = {{1, 1, 1}}}})
        end }}"#
    )
}

pub(super) fn start(script: &str) -> (Engine, Runtime) {
    let mut engine = run_engine();
    let runtime = engine
        .reset_component(&arms(&[("", 0.0)], script), 0)
        .unwrap();
    (engine, runtime)
}

pub(super) fn steps(engine: &mut Engine, runtime: &mut Runtime, count: usize) {
    for _ in 0..count {
        engine.step(runtime).unwrap();
    }
}

pub(super) fn local(runtime: &Runtime, id: &str) -> Transform {
    let world = runtime.component_world.as_ref().unwrap();
    world.local_transforms[world.object_indices[id]].clone()
}

pub(super) fn turn(runtime: &Runtime, id: &str) -> DQuat {
    crate::two_bone_ik::rotation_of(&local(runtime, id))
}

fn is_loose(runtime: &Runtime, id: &str) -> bool {
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    physics.is_loose(&format!("{id}-rb"))
}

/// Where the spine has the point the upper arm hangs from.
fn shoulder(runtime: &Runtime) -> DVec3 {
    let (at, turned) = drawn_pose(runtime, "collar");
    at + turned * DVec3::new(0.14, 0.0, 0.0)
}

fn bits(transform: &Transform) -> Vec<u32> {
    let parts = [transform.translation, transform.rotation, transform.scale];
    parts.concat().iter().map(|value| value.to_bits()).collect()
}

#[test]
fn the_clip_runs_above_and_below_a_loose_arm() {
    let (mut engine, mut runtime) = start(&running("if tick == 20 then arm(1) end"));
    let (mut plain_engine, mut plain) = start(&running(""));
    let mut most_apart = 0.0_f64;
    for tick in 1..=240 {
        engine.step(&mut runtime).unwrap();
        plain_engine.step(&mut plain).unwrap();
        // Everything but the two bones with bodies is exactly the clip's.
        for id in RIG {
            let same = bits(&local(&runtime, id)) == bits(&local(&plain, id));
            if tick < 20 || !["upper", "fore"].contains(&id) {
                assert!(same, "tick {tick}: {id}");
            }
        }
        assert_eq!(is_loose(&runtime, "upper"), tick >= 20, "tick {tick}");
        assert_eq!(is_loose(&runtime, "fore"), tick >= 20);
        assert!(!is_loose(&runtime, "off") && !is_loose(&runtime, "spine"));
        // The Joint holds the arm to the running body.
        let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
        assert!(gap < 0.01, "tick {tick}: {gap} from the shoulder");
        let elbow = {
            let (at, turned) = drawn_pose(&runtime, "upper");
            at + turned * DVec3::new(0.0, -0.3, 0.0)
        };
        let gap = drawn_pose(&runtime, "fore").0.distance(elbow);
        assert!(gap < 0.01, "tick {tick}: {gap} from the elbow");
        let apart = turn(&runtime, "upper").angle_between(turn(&plain, "upper"));
        most_apart = most_apart.max(apart);
    }
    assert!(most_apart > 0.4, "physics has the arm: {most_apart}");
}

/// How the arm's bones lie against the clip's, each tick: moved and turned.
fn against_the_clip(script: &str, ticks: usize) -> Vec<[(DVec3, DVec3); 2]> {
    let (mut engine, mut runtime) = start(script);
    let (mut plain_engine, mut plain) = start(&running(""));
    let mut seen = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        plain_engine.step(&mut plain).unwrap();
        seen.push(["upper", "fore"].map(|id| {
            let mut by = turn(&runtime, id) * turn(&plain, id).inverse();
            if by.w < 0.0 {
                by = -by;
            }
            let at = |pose: &Transform| DVec3::from_array(pose.translation.map(f64::from));
            let moved = at(&local(&runtime, id)) - at(&local(&plain, id));
            (moved, by.to_scaled_axis())
        }));
    }
    seen
}

#[test]
fn an_arm_is_let_go_and_taken_back_without_a_jump() {
    // Let go and taken back at each part of the clip's swing: past the limit
    // of the shoulder's Joint, and with the elbow off its axis. A jump is a
    // step off the clip that the tick before it does not lead up to.
    let jump =
        |seen: &[[(DVec3, DVec3); 2]], ticks: std::ops::Range<usize>, most: &mut (f64, f64)| {
            // Tick 1 is seen[0].
            for tick in ticks {
                let [before, last, now] = [tick - 3, tick - 2, tick - 1].map(|row| seen[row]);
                for ((a, b), c) in before.into_iter().zip(last).zip(now) {
                    most.0 = most.0.max(((c.0 - b.0) - (b.0 - a.0)).length());
                    most.1 = most.1.max(((c.1 - b.1) - (b.1 - a.1)).length());
                }
            }
        };
    let (mut go, mut back) = ((0.0, 0.0), (0.0, 0.0));
    for phase in [20, 26, 32, 38, 44, 50, 56, 62] {
        for length in [1, 2, 45] {
            let seen = against_the_clip(
                &running(&format!(
                    "if tick == {phase} then arm(1) end if tick == {phase} + {length} then arm(0) end"
                )),
                phase + length + 20,
            );
            jump(&seen, phase..phase + 1, &mut go);
            jump(&seen, phase + length..phase + length + 18, &mut back);
        }
    }
    eprintln!("largest jump: let go {go:?}, taken back {back:?}");
    assert!(go.0 < 0.01 && go.1 < 0.15, "let go: {go:?}");
    assert!(back.0 < 0.01 && back.1 < 0.15, "taken back: {back:?}");
}

#[test]
fn an_arm_taken_back_is_the_clips_again() {
    let (mut engine, mut runtime) = start(&running(
        "if tick == 20 then arm(1) end if tick == 90 then arm(0) end",
    ));
    let (mut plain_engine, mut plain) = start(&running(""));
    steps(&mut engine, &mut runtime, 89);
    steps(&mut plain_engine, &mut plain, 89);
    assert!(is_loose(&runtime, "upper"));
    let world = runtime.component_world.as_ref().unwrap();
    assert!((world.loose.weight(world.object_indices["upper"]) - 1.0).abs() < 1e-9);
    steps(&mut engine, &mut runtime, 1);
    steps(&mut plain_engine, &mut plain, 1);
    assert!(!is_loose(&runtime, "upper") && !is_loose(&runtime, "fore"));
    steps(&mut engine, &mut runtime, 16);
    steps(&mut plain_engine, &mut plain, 16);
    for _ in 0..60 {
        for id in RIG {
            assert_eq!(bits(&local(&runtime, id)), bits(&local(&plain, id)), "{id}");
            if !["collar", "hand"].contains(&id) {
                let (drawn, turned) = drawn_pose(&runtime, id);
                let (body, body_turned) = body_pose(&runtime, &format!("{id}-rb"));
                assert!(drawn.distance(body) < 1e-6 && turned.angle_between(body_turned) < 1e-6);
            }
        }
        steps(&mut engine, &mut runtime, 1);
        steps(&mut plain_engine, &mut plain, 1);
    }
    let world = runtime.component_world.as_ref().unwrap();
    assert!(world.loose.is_empty(), "nothing is left of it");
}

#[test]
fn a_push_in_the_tick_it_is_let_go_moves_the_arm() {
    let pushed = |push: &str| {
        let (mut engine, mut runtime) =
            start(&running(&format!("if tick == 20 then arm(1) {push} end")));
        steps(&mut engine, &mut runtime, 20);
        velocity(&runtime, "upper").0
    };
    let push = r#"host.find("upper"):component("RigidBody"):add_impulse({4, 0, 0})"#;
    let by = pushed(push) - pushed("");
    assert!(by.x > 1.0, "pushed by {by}");
}

#[test]
fn a_turn_of_the_whole_character_takes_a_loose_arm_along() {
    // Turning at 3 radians a second, then facing back at once and placed
    // somewhere else.
    let (mut engine, mut runtime) = start(&running(
        r#"if tick == 10 then arm(1) end
        facing = {0, math.min(tick, 80) * dt * 3, 0}
        if tick >= 100 then facing = {0, facing[2] + math.pi, 0} end
        if tick >= 120 then at = {30, 0, 0} end"#,
    ));
    for tick in 1..=200 {
        let before = velocity(&runtime, "upper").0.length();
        engine.step(&mut runtime).unwrap();
        let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
        assert!(gap < 0.02, "tick {tick}: {gap} from the shoulder");
        let speed = velocity(&runtime, "upper").0.length();
        assert!(speed < 12.0, "tick {tick}: flung at {speed}");
        if tick == 100 || tick == 120 {
            // Placed, not dragged there.
            assert!(
                (speed - before).abs() < 3.0,
                "tick {tick}: {before} to {speed}"
            );
        }
    }
}

#[test]
fn two_loose_characters_meet_and_neither_hits_itself() {
    let script = r#"local tick = 0
        return { on_update = function(_, _, dt, host)
            tick = tick + 1
            if tick ~= 10 then return end
            for _, name in ipairs({"a-", "b-"}) do
                local animator = host.find(name .. "rig"):component("Animator")
                animator:set_loose(host.find(name .. "upper"), 1)
                animator:set_loose(host.find(name .. "off"), 1)
            end
        end }"#;
    // The left arm of one hangs where the right arm of the other is.
    let run = |apart: f32| {
        let mut engine = run_engine();
        let scene = arms(&[("a-", 0.0), ("b-", apart)], script);
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut touched = false;
        for _ in 0..180 {
            engine.step(&mut runtime).unwrap();
            let world = runtime.component_world.as_ref().unwrap();
            let physics = world.physics.as_ref().unwrap().borrow();
            for (a, b) in physics.touching() {
                let name = |index: usize| world.scene.objects[index].id[..2].to_owned();
                if [a, b].iter().any(|&index| world.loose.holds(index)) {
                    assert_ne!(name(a), name(b), "a loose arm hits its own body");
                    touched = true;
                }
            }
        }
        touched
    };
    assert!(run(0.5), "two arms in one place push each other");
    assert!(!run(5.0));
}

#[test]
fn a_loose_arm_is_the_same_every_run_and_over_a_rebuild() {
    let run = |spawn: bool| {
        // Switching an object on or off rebuilds the physics world.
        let each = format!(
            "if tick == 20 then arm(1) end
            if {spawn} and tick % 7 == 0 then host.find(\"extra\"):set_enabled(tick % 2 == 0) end"
        );
        let mut scene = arms(&[("", 0.0)], &running(&each));
        let mut extra = scene.objects[0].clone();
        extra.id = "extra".into();
        extra.components[0].id = "extra-collider".into();
        extra.transform.translation = [0.0, -20.0, 0.0];
        scene.objects.push(extra);
        let mut engine = run_engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut poses = Vec::new();
        for _ in 0..150 {
            engine.step(&mut runtime).unwrap();
            poses.push([local(&runtime, "upper"), local(&runtime, "fore")]);
        }
        poses
    };
    let poses = run(false);
    let (again, rebuilt) = (run(false), run(true));
    for (tick, ((pose, again), rebuilt)) in poses.iter().zip(&again).zip(&rebuilt).enumerate() {
        for row in 0..2 {
            assert_eq!(bits(&pose[row]), bits(&again[row]), "tick {tick}");
            // A rebuild costs the solver its memory of the last step only.
            let turned = |pose: &Transform| crate::two_bone_ik::rotation_of(pose);
            let apart = turned(&pose[row]).angle_between(turned(&rebuilt[row]));
            assert!(apart < 0.05, "tick {tick}: {apart} after rebuilds");
        }
    }
}

#[test]
fn set_loose_says_what_is_wrong() {
    let error = |call: &str| {
        let (mut engine, mut runtime) = start(&running(&format!("if tick == 2 then {call} end")));
        engine.step(&mut runtime).unwrap();
        engine.step(&mut runtime).unwrap_err().message.clone()
    };
    for (call, part) in [
        (r#"arm(1.5)"#, "from 0 to 1"),
        (
            r#"animator:set_loose(host.find("rig"), 1)"#,
            "is not a bone below",
        ),
        (
            r#"animator:set_loose(host.find("floor"), 1)"#,
            "is not a bone below",
        ),
        (
            r#"animator:set_loose(host.find("hand"), 1)"#,
            "Create Ragdoll",
        ),
        (r#"arm(1, {second = 1})"#, "no option \"second\""),
        (r#"arm(1, {strength = 0})"#, "above 0"),
        (
            r#"animator.enabled = false host.find("rig"):component("Animator"):set_loose(host.self, 1)"#,
            "is not a bone below",
        ),
    ] {
        let message = error(call);
        assert!(message.contains(part), "{call}: {message}");
    }
}

#[path = "loose_bones_edge_tests.rs"]
mod edge;
#[path = "loose_bones_handover_tests.rs"]
mod handover;
#[path = "loose_bones_with_tests.rs"]
mod with;
