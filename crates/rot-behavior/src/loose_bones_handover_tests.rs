//! A bone changing hands while something else changes too: a blend from a
//! pose, a state cut in, IK over the arm, a change of the time scale, a
//! character that starts, runs and stops at once, and bones that come and go.
use super::with::{animator, clip, component, part, reaching, saving, still};
use super::*;
use rot_support::save_data::SaveStore;

/// How a bone turns against its parent, each tick.
fn turning(scene: &ComponentScene, id: &str, ticks: usize) -> Vec<DVec3> {
    let mut engine = run_engine();
    engine.set_clips(
        [
            (RUN.to_owned(), run_clip()),
            (
                "raised".into(),
                clip(0.8, json!([still("Upper", DVec3::Z, 1.6)])),
            ),
        ]
        .into(),
    );
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut was = turn(&runtime, id);
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            let now = turn(&runtime, id);
            let by = now * was.inverse();
            was = now;
            (if by.w < 0.0 { -by } else { by }).to_scaled_axis()
        })
        .collect()
}

/// The largest change from one tick's turn to the next in `ticks`, counted
/// from 1.
fn jolt(turns: &[DVec3], ticks: std::ops::RangeInclusive<usize>) -> f64 {
    ticks
        .map(|tick| (turns[tick - 1] - turns[tick - 2]).length())
        .fold(0.0, f64::max)
}

fn arm_scene(each: &str) -> ComponentScene {
    arms(&[("", 0.0)], &running(each))
}

#[test]
fn play_from_pose_takes_over_a_bone_given_back_without_a_jump() {
    for (what, script) in [
        (
            "in the tick it is given back",
            "if tick == 20 then arm(1) end
            if tick == 60 then arm(0) animator:play_from_pose(nil, 0.5) end",
        ),
        (
            "on its way back",
            "if tick == 20 then arm(1) end if tick == 55 then arm(0) end
            if tick == 60 then animator:play_from_pose(nil, 0.5) end",
        ),
        (
            "given back a tick after",
            "if tick == 20 then arm(1) end if tick == 61 then arm(0) end
            if tick == 60 then animator:play_from_pose(nil, 0.5) end",
        ),
        (
            "pulled all the time",
            "if tick == 20 then arm(0.5) end
            if tick == 60 then animator:play_from_pose(nil, 0.5) end",
        ),
    ] {
        let turns = turning(&arm_scene(script), "upper", 90);
        let most = jolt(&turns, 59..=88);
        assert!(most < 0.2, "{what}: {most}");
    }
}

#[test]
fn a_bone_let_go_again_on_its_way_back_does_not_jump() {
    for (what, script) in [
        (
            "and given back a tick later",
            "if tick == 20 or tick == 68 then arm(1) end
            if tick == 65 or tick == 69 then arm(0) end",
        ),
        (
            "and given back at once",
            "if tick == 20 then arm(1) end if tick == 65 then arm(0) end
            if tick == 68 then arm(1) arm(0) end",
        ),
        (
            "and pulled",
            "if tick == 20 then arm(1) end if tick == 65 then arm(0) end
            if tick == 68 then arm(0.5) end",
        ),
    ] {
        let turns = turning(&arm_scene(script), "upper", 90);
        let most = jolt(&turns, 64..=88);
        assert!(most < 0.15, "{what}: {most}");
    }
}

#[test]
fn ik_over_a_part_of_the_arm_does_not_jump_when_it_is_given_back() {
    let script = r#"local fore = host.find("fore")
        if tick == 20 then animator:set_loose(fore, 1) end
        if tick == 60 then animator:set_loose(fore, 0) end"#;
    for id in ["upper", "fore"] {
        let turns = turning(&reaching(&running(script)), id, 90);
        let most = jolt(&turns, 59..=88);
        assert!(most < 0.15, "{id}: {most}");
    }
}

#[test]
fn a_state_cut_in_does_not_fling_the_arm() {
    for (what, script) in [
        (
            "given back in that tick",
            r#"if tick == 20 then arm(1) end
            if tick == 60 then animator:play("Raised") arm(0) end"#,
        ),
        (
            "given back a tick later",
            r#"if tick == 20 then arm(1) end if tick == 61 then arm(0) end
            if tick == 60 then animator:play("Raised") end"#,
        ),
        (
            "pulled",
            r#"if tick == 20 then arm(0.5) end
            if tick == 60 then animator:play("Raised") end"#,
        ),
    ] {
        let mut scene = arm_scene(script);
        let Component::Animator { state_machine, .. } = &mut animator(&mut scene).kind else {
            unreachable!();
        };
        *state_machine = Some(
            serde_json::from_value(json!({
                "entry_state": "Run", "transitions": [],
                "states": [{"name": "Run", "clip": RUN, "looping": true},
                    {"name": "Raised", "clip": "raised", "looping": true}]
            }))
            .unwrap(),
        );
        let turns = turning(&scene, "upper", 90);
        // It goes to where the new state has it, the shortest way and no
        // further: about 1.6 radians.
        let most = jolt(&turns, 59..=88);
        let way: f64 = turns[59..88].iter().map(|by| by.length()).sum();
        assert!(most < 0.3 && way < 3.5, "{what}: {most}, {way} in all");
    }
}

#[test]
fn a_bone_given_back_as_time_slows_keeps_its_own_speed() {
    // At a tenth of the speed the arm takes 150 ticks to come back.
    let script = |act: &str| {
        arm_scene(&format!(
            "if tick == 20 then arm(1) end
            if tick == 50 then host.set_time_scale(0.1) end {act}"
        ))
    };
    let slow = turning(&script("if tick == 51 then arm(0) end"), "upper", 200);
    let before = slow[48].length();
    let most = slow[51..].iter().map(|by| by.length()).fold(0.0, f64::max);
    assert!(
        most < before.max(0.1) * 0.5,
        "{before} a tick at full speed, then {most}"
    );
}

/// How far the arm is from its shoulder and how fast it goes against the
/// spine's place, at the most, over `ticks`.
fn held(script: &str, ticks: std::ops::RangeInclusive<usize>) -> (f64, f64) {
    let (mut engine, mut runtime) = start(script);
    let (mut gap, mut speed) = (0.0_f64, 0.0_f64);
    let mut was = None;
    for tick in 1..=*ticks.end() {
        engine.step(&mut runtime).unwrap();
        let (shoulder, arm) = (shoulder(&runtime), drawn_pose(&runtime, "fore").0);
        let from = arm - shoulder;
        if ticks.contains(&tick) {
            gap = gap.max(drawn_pose(&runtime, "upper").0.distance(shoulder));
            if let Some(was) = was {
                speed = speed.max(from.distance(was) * 60.0);
            }
        }
        was = Some(from);
    }
    (gap, speed)
}

#[test]
fn a_fast_character_does_not_throw_its_loose_arm_about() {
    let rushing = |act: &str| {
        running(&format!("if tick == 20 then arm(1) end {act}"))
            .replace("3 * tick * dt", "far(tick) * dt")
            .replace(
                "local tick = 0",
                "local tick = 0
                local function far(tick) return SPEED end",
            )
    };
    let calm = held(&rushing("").replace("SPEED", "3 * tick"), 21..=120).1;
    for (what, speed) in [
        ("fast all the time", "90 * tick"),
        ("off at once", "90 * math.max(tick - 60, 0)"),
        ("stopped at once", "90 * math.min(tick, 60)"),
        (
            "there and back",
            "tick < 60 and 3 * tick or 90 * 60 + 3 * tick",
        ),
    ] {
        let (gap, speed) = held(&rushing("").replace("SPEED", speed), 21..=120);
        assert!(gap < 0.03, "{what}: {gap} from the shoulder");
        assert!(speed < calm + 4.0, "{what}: {speed}, {calm} at a walk");
    }
}

#[test]
fn a_stopped_character_leaves_its_loose_arm_no_speed() {
    let (mut engine, mut runtime) = start(
        &running("if tick == 20 then arm(1) end")
            .replace("3 * tick * dt", "90 * math.min(tick, 60) * dt"),
    );
    steps(&mut engine, &mut runtime, 50);
    let speed = velocity(&runtime, "upper").0.z;
    assert!((speed - 90.0).abs() < 8.0, "it goes along: {speed}");
    steps(&mut engine, &mut runtime, 14);
    let speed = velocity(&runtime, "upper").0.z;
    assert!(speed.abs() < 8.0, "and stops: {speed}");
}

#[test]
fn a_look_at_on_a_loose_bone_leaves_its_own_pose_alone() {
    // No clip keys the spine: it stands as the scene has it.
    let looking = |each: &str| {
        let mut scene = arm_scene(&format!(
            r#"local look = host.find("spine"):component("LookAt")
            if tick == 100 then look.weight = 0 end
            local function spine(weight) animator:set_loose(host.find("spine"), weight) end
            {each}"#
        ));
        let mut target = scene.objects[0].clone();
        target.id = "ball".into();
        target.parent = Some("hips".into());
        target.components.clear();
        target.transform.translation = [3.0, 0.5, 3.0];
        scene.objects.push(target);
        part(&mut scene, "spine").push(component(json!({"id": "spine-look", "enabled": true,
            "type": "look_at", "target": "ball", "speed": 720.0})));
        scene
    };
    let end = |each: &str| {
        let mut engine = run_engine();
        let mut runtime = engine.reset_component(&looking(each), 0).unwrap();
        steps(&mut engine, &mut runtime, 40);
        let turned = turn(&runtime, "spine").angle_between(DQuat::IDENTITY);
        steps(&mut engine, &mut runtime, 160);
        (turned, turn(&runtime, "spine"))
    };
    let (turned, plain) = end("");
    assert!(turned > 0.3, "it looks aside: {turned}");
    let (_, back) = end("if tick == 45 then spine(1) end if tick == 60 then spine(0) end");
    let off = back.angle_between(plain);
    assert!(off < 1e-3, "its own pose is turned by {off}");
}

#[test]
fn a_bone_switched_off_and_on_below_a_loose_one_is_loose_again() {
    let (mut engine, mut runtime) = start(&running(
        r#"if tick == 20 then arm(1) end
        if tick == 40 then host.find("fore"):set_enabled(false) end
        if tick == 50 then host.find("fore"):set_enabled(true) end
        if tick == 80 then arm(0) end"#,
    ));
    steps(&mut engine, &mut runtime, 45);
    assert!(is_loose(&runtime, "upper") && !is_loose(&runtime, "fore"));
    steps(&mut engine, &mut runtime, 10);
    assert!(is_loose(&runtime, "fore"), "it hangs from the loose arm");
    for tick in 56..80 {
        engine.step(&mut runtime).unwrap();
        let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
        assert!(gap < 0.02, "tick {tick}: {gap}");
    }
    steps(&mut engine, &mut runtime, 25);
    assert!(!is_loose(&runtime, "upper") && !is_loose(&runtime, "fore"));
}

/// The arm falls off a character on `under`, a body its runner is a child of.
fn on_a_body(half: [f32; 3], offset: f32) -> (f64, bool) {
    let mut scene = arms(
        &[("", 0.0)],
        r#"local tick = 0
        return { on_update = function(_, _, _, host)
            tick = tick + 1
            if tick == 5 then
                host.find("rig"):component("Animator"):set_loose(host.find("upper"), 1)
            end
        end }"#,
    );
    part(&mut scene, "upper").retain(|part| !matches!(part.kind, Component::Joint { .. }));
    let lift = object(
        "lift",
        None,
        [0.0, 5.0, 0.0],
        json!([
            {"id": "lift-rb", "enabled": true, "type": "rigid_body", "body_type": "kinematic",
                "mass": 1.0},
            {"id": "lift-collider", "enabled": true, "type": "collider", "role": "blocker",
                "offset": [0.0, offset, 0.0], "shape": {"type": "box", "half_extents": half}},
        ]),
    );
    scene.objects.push(serde_json::from_value(lift).unwrap());
    let runner = scene.objects.iter_mut().find(|row| row.id == "runner");
    runner.unwrap().parent = Some("lift".into());
    let mut engine = run_engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut touched = false;
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
        let world = runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        if !world.loose.holds(world.object_indices["fore"]) {
            continue;
        }
        let lift = world.object_indices["lift"];
        let arm = ["upper", "fore"].map(|id| world.object_indices[id]);
        touched |= physics
            .touching()
            .iter()
            .any(|&(a, b)| (a == lift && arm.contains(&b)) || (b == lift && arm.contains(&a)));
    }
    (drawn_pose(&runtime, "upper").0.y, touched)
}

#[test]
fn a_loose_arm_hits_the_lift_its_character_stands_on() {
    let (rests, touched) = on_a_body([2.0, 0.25, 2.0], -0.25);
    assert!(touched && rests > 4.9, "the arm lies at {rests}");
    // A body around the character is its own.
    let (_, touched) = on_a_body([0.3, 0.9, 0.3], 0.9);
    assert!(!touched, "the arm hits its own character");
}

#[test]
fn a_loose_bone_takes_the_clips_scale() {
    let grow = clip(
        0.8,
        json!([{"node": "Upper", "property": "scale", "interpolation": "linear",
            "times": [0.0, 0.4, 0.8],
            "values": [[1.0, 1.0, 1.0], [1.5, 1.5, 1.5], [1.0, 1.0, 1.0]]}]),
    );
    let run = |each: &str| {
        let mut engine = run_engine();
        engine.set_clips([(RUN.to_owned(), grow.clone())].into());
        let mut runtime = engine.reset_component(&arm_scene(each), 0).unwrap();
        (0..60)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                local(&runtime, "upper").scale[0]
            })
            .collect::<Vec<_>>()
    };
    let loose = run("if tick == 10 then arm(1) end if tick == 40 then arm(0) end");
    assert_eq!(loose, run(""));
}

#[test]
fn a_restore_after_set_loose_in_a_tick_has_the_last_word() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Arms").unwrap();
    let game = arm_scene(
        r#"if tick == 5 then host.save.objects("clean", { runner }) end
        if tick == 20 then arm(1) assert(host.save.restore("clean")) end
        if tick == 40 then assert(host.save.restore("clean")) arm(1) end"#,
    );
    let (mut engine, mut runtime) = saving(&game, &store);
    steps(&mut engine, &mut runtime, 21);
    assert!(!is_loose(&runtime, "upper"), "restored last");
    steps(&mut engine, &mut runtime, 20);
    assert!(is_loose(&runtime, "upper"), "let go last");
}
