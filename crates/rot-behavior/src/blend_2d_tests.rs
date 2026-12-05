//! P5B-147: a Blend Tree on two Float parameters blends its clips by
//! gradient band weights, keeps clips of different lengths in step, takes
//! clip events from the clip with the greatest weight and refuses clips that
//! share a position.
use super::*;
use rot_scene::component_scene::ComponentScene;
use rot_scene::{AnimatorBlendChild, AnimatorBlendTree, AnimatorParam};
use serde_json::json;

/// A clip whose arm translation runs from `start` to `start + travel` and
/// whose rotation about Z is `degrees` throughout.
fn arm_clip(duration: f32, start: [f32; 3], travel: [f32; 3], degrees: f32) -> Arc<Clip> {
    let end = [0, 1, 2].map(|i| start[i] + travel[i]);
    let quat = glam::Quat::from_rotation_z(degrees.to_radians()).to_array();
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": duration, "tracks": [
            {"node": "Rig/Arm", "property": "translation", "interpolation": "linear",
             "times": [0.0, duration], "values": [start, end]},
            {"node": "Rig/Arm", "property": "rotation", "interpolation": "step",
             "times": [0.0], "values": [quat]}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

const CROSS: [(&str, [f32; 2]); 5] = [
    ("clip_idle", [0.0, 0.0]),
    ("clip_forward", [0.0, 1.0]),
    ("clip_back", [0.0, -1.0]),
    ("clip_left", [-1.0, 0.0]),
    ("clip_right", [1.0, 0.0]),
];

/// The test rig with state Idle as a two-parameter tree over `children`.
fn tree_scene(
    script: Option<&str>,
    children: &[(&str, [f32; 2])],
    clips: Vec<(&str, Arc<Clip>)>,
) -> (ComponentScene, Engine) {
    let (mut scene, mut engine) = build_sm_scene(script, false);
    let (_, machine) = test_machine_mut(&mut scene);
    machine.transitions.clear();
    for name in ["move_x", "move_y"] {
        machine
            .parameters
            .insert(name.into(), AnimatorParam::Float { default: 0.0 });
    }
    machine.states[0].clip.clear();
    machine.states[0].blend = Some(AnimatorBlendTree {
        parameter: "move_x".into(),
        parameter_y: Some("move_y".into()),
        children: children
            .iter()
            .map(|(clip, [x, y])| AnimatorBlendChild {
                clip: (*clip).into(),
                threshold: *x,
                threshold_y: *y,
            })
            .collect(),
    });
    let mut all: BTreeMap<String, Arc<Clip>> = BTreeMap::new();
    for state in ["clip_run", "clip_attack", "clip_dash"] {
        all.insert(state.into(), arm_clip(1.0, [0.0; 3], [0.0; 3], 0.0));
    }
    for (id, clip) in clips {
        all.insert(id.into(), clip);
    }
    engine.set_clips(all);
    (scene, engine)
}

fn cross_clips() -> Vec<(&'static str, Arc<Clip>)> {
    vec![
        ("clip_idle", arm_clip(1.0, [0.0; 3], [0.0; 3], 0.0)),
        (
            "clip_forward",
            arm_clip(1.0, [0.0, 0.0, 4.0], [0.0; 3], 0.0),
        ),
        ("clip_back", arm_clip(1.0, [0.0, 0.0, -4.0], [0.0; 3], 0.0)),
        ("clip_left", arm_clip(1.0, [-4.0, 0.0, 0.0], [0.0; 3], 0.0)),
        ("clip_right", arm_clip(1.0, [4.0, 0.0, 0.0], [0.0; 3], 90.0)),
    ]
}

fn set(engine: &mut Engine, runtime: &mut Runtime, x: f32, y: f32) {
    let mut patch = LiveComponentPatch::default();
    for (parameter, value) in [("move_x", x), ("move_y", y)] {
        patch
            .animator_params
            .push(LiveAnimatorParamPatch::SetFloat {
                component_id: "rig-anim".into(),
                parameter: parameter.into(),
                value,
            });
    }
    engine.apply_live_patch(runtime, &patch).unwrap();
}

fn arm(runtime: &Runtime) -> Transform {
    runtime.component_transforms().unwrap()[1].clone()
}

fn near(actual: [f32; 3], expected: [f32; 3], what: &str) {
    for i in 0..3 {
        assert!(
            (actual[i] - expected[i]).abs() < 1e-5,
            "{what}: {actual:?}, expected {expected:?}"
        );
    }
}

#[test]
fn two_parameter_pose_has_each_clip_at_its_position_midway_and_outside() {
    let (scene, mut engine) = tree_scene(None, &CROSS, cross_clips());
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // At each clip's own position its pose is exact.
    for ((_, [x, y]), expected) in CROSS.iter().zip([
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 4.0],
        [0.0, 0.0, -4.0],
        [-4.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
    ]) {
        set(&mut engine, &mut runtime, *x, *y);
        assert_eq!(arm(&runtime).translation, expected, "at ({x}, {y})");
    }
    assert!((arm(&runtime).rotation[2] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    // Midway from Idle to Forward.
    set(&mut engine, &mut runtime, 0.0, 0.5);
    near(arm(&runtime).translation, [0.0, 0.0, 2.0], "midway");
    // Diagonal: Idle, Forward and Right a third each. The rotation is the
    // one-parameter tree's slerp applied in child order: 0, 0, then 90° at 1/3.
    set(&mut engine, &mut runtime, 0.5, 0.5);
    near(
        arm(&runtime).translation,
        [4.0 / 3.0, 0.0, 4.0 / 3.0],
        "diagonal",
    );
    assert!((arm(&runtime).rotation[2] - 30f32.to_radians()).abs() < 1e-5);
    // Beyond Forward the pose is Forward's, as a one-parameter tree clamps.
    set(&mut engine, &mut runtime, 0.0, 5.0);
    assert_eq!(arm(&runtime).translation, [0.0, 0.0, 4.0]);
    // Far out between Forward and Right they share it.
    set(&mut engine, &mut runtime, 6.0, 6.0);
    near(arm(&runtime).translation, [2.0, 0.0, 2.0], "far diagonal");
}

#[test]
fn clips_on_one_line_blend_as_a_one_parameter_tree_does() {
    let clips = || {
        vec![
            ("clip_idle", arm_clip(1.0, [0.0; 3], [0.0; 3], 0.0)),
            (
                "clip_forward",
                arm_clip(1.0, [4.0, 0.0, 0.0], [0.0; 3], 90.0),
            ),
            ("clip_back", arm_clip(1.0, [8.0, 0.0, 0.0], [0.0; 3], -60.0)),
        ]
    };
    let line = [
        ("clip_idle", [0.0, 0.0]),
        ("clip_forward", [1.0, 0.0]),
        ("clip_back", [3.0, 0.0]),
    ];
    let (two, mut engine) = tree_scene(None, &line, clips());
    let mut one = two.clone();
    test_machine_mut(&mut one).1.states[0]
        .blend
        .as_mut()
        .unwrap()
        .parameter_y = None;
    let mut planar = engine.reset_component(&two, 0).unwrap();
    let mut linear = engine.reset_component(&one, 0).unwrap();
    for x in [-1.0, 0.0, 0.25, 0.5, 1.0, 1.7, 2.9, 3.0, 4.0] {
        // Off the line, the projection onto it decides.
        set(&mut engine, &mut planar, x, 2.5);
        set(&mut engine, &mut linear, x, 0.0);
        let (a, b) = (arm(&planar), arm(&linear));
        near(a.translation, b.translation, &format!("x = {x}"));
        near(a.rotation, b.rotation, &format!("x = {x}"));
    }
}

#[test]
fn clips_of_different_lengths_stay_in_step_by_weighted_normalised_time() {
    let clips = vec![
        (
            "clip_idle",
            arm_clip(1.0, [2.0, 0.0, 0.0], [4.0, 0.0, 0.0], 0.0),
        ),
        (
            "clip_forward",
            arm_clip(3.0, [10.0, 0.0, 0.0], [4.0, 0.0, 0.0], 0.0),
        ),
        (
            "clip_right",
            arm_clip(2.0, [20.0, 0.0, 0.0], [4.0, 0.0, 0.0], 0.0),
        ),
    ];
    let children = [
        ("clip_idle", [0.0, 0.0]),
        ("clip_forward", [0.0, 1.0]),
        ("clip_right", [1.0, 0.0]),
    ];
    let (scene, mut engine) = tree_scene(None, &children, clips);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // Weights 1/3 each: one loop is (1 + 3 + 2) / 3 = 2 seconds.
    set(&mut engine, &mut runtime, 0.5, 0.5);
    for tick in 1..=200 {
        engine.step(&mut runtime).unwrap();
        let phase = f64::from(tick) * 0.125 / 2.0;
        let normalized = runtime.animator_snapshots()[0].normalized_time;
        assert!((f64::from(normalized) - phase).abs() < 1e-5, "tick {tick}");
        let expected = (2.0 + 10.0 + 20.0) / 3.0 + 4.0 * phase.fract();
        assert!(
            (f64::from(arm(&runtime).translation[0]) - expected).abs() < 1e-4,
            "tick {tick}: {:?}",
            arm(&runtime)
        );
    }
}

#[test]
fn clip_events_come_from_the_heaviest_clip_once_per_crossing() {
    let script = r#"
        return {on_animation_event = function(pose, _, name)
            local values = {Any = 1, Idle = 10, Forward = 100, Right = 1000}
            pose.translation[1] = pose.translation[1] + values[name]
        end}
    "#;
    let (mut scene, mut engine) = tree_scene(Some(script), &CROSS, cross_clips());
    test_machine_mut(&mut scene).1.states[0].events = vec![
        event_marker("Any", 0.5, None),
        event_marker("Idle", 0.5, Some("clip_idle")),
        event_marker("Forward", 0.5, Some("clip_forward")),
        event_marker("Right", 0.5, Some("clip_right")),
    ];
    let mut count = |y_at: &dyn Fn(u32) -> (f32, f32)| {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for tick in 1..=24 {
            let (x, y) = y_at(tick);
            set(&mut engine, &mut runtime, x, y);
            engine.step(&mut runtime).unwrap();
        }
        rig_x(&runtime)
    };
    // The point swings between Idle and Forward on every tick, so the heavier
    // clip changes on every tick; each loop (8 ticks) still fires one marker
    // of one clip, and Any once. Crossings are on ticks 4, 12 and 20.
    let swing = |tick: u32| (0.0, if tick.is_multiple_of(2) { 0.25 } else { 0.75 });
    assert_eq!(count(&swing), 3.0 * (1.0 + 10.0));
    let swing = |tick: u32| (0.0, if tick.is_multiple_of(2) { 0.75 } else { 0.25 });
    assert_eq!(count(&swing), 3.0 * (1.0 + 100.0));
    // Idle, Forward and Right tie on the diagonal: the earliest child wins.
    assert_eq!(count(&|_| (0.5, 0.5)), 3.0 * (1.0 + 10.0));
    assert_eq!(count(&|_| (0.9, 0.2)), 3.0 * (1.0 + 1000.0));
}

#[test]
fn two_clips_at_one_position_or_a_missing_second_parameter_are_refused_by_name() {
    let mut same = CROSS;
    same[4].1 = [0.0, 1.0];
    let (scene, mut engine) = tree_scene(None, &same, cross_clips());
    let error = engine.reset_component(&scene, 0).unwrap_err();
    assert!(
        error.message.contains("two clips at the same position")
            && error.message.contains("clip_forward")
            && error.message.contains("clip_right"),
        "{error:?}"
    );
    let (mut scene, mut engine) = tree_scene(None, &CROSS, cross_clips());
    test_machine_mut(&mut scene)
        .1
        .parameters
        .insert("move_y".into(), AnimatorParam::Bool { default: false });
    let error = engine.reset_component(&scene, 0).unwrap_err();
    assert!(error.message.contains("parameter_y"), "{error:?}");
    let (scene, mut engine) = tree_scene(None, &CROSS[..1], cross_clips());
    let error = engine.reset_component(&scene, 0).unwrap_err();
    assert!(error.message.contains("at least two clips"), "{error:?}");
}
