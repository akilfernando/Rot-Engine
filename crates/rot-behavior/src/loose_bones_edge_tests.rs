//! What ends or meets a loose bone: its own Character Controller, an
//! Animator switched off, objects that come and go, a paused game and an
//! edit during Play.
use super::*;
use rot_scene::component_scene::ComponentInstance;

fn runner_parts(scene: &mut ComponentScene) -> &mut Vec<ComponentInstance> {
    let runner = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "runner");
    &mut runner.unwrap().components
}

#[test]
fn a_loose_arm_is_not_in_its_own_characters_way() {
    let walk = |act: &str| {
        let script = format!(
            r#"local tick = 0
            return {{ on_update = function(_, _, dt, host)
                tick = tick + 1
                {act}
                host.find("runner"):component("CharacterController"):move({{0, -0.05, 3 * dt}})
            end }}"#
        );
        let mut scene = arms(&[("", 0.0)], &script);
        runner_parts(&mut scene).push(
            serde_json::from_value(json!({"id": "cc", "enabled": true,
                "type": "character_controller", "radius": 0.3, "height": 1.8,
                "offset": [0.0, 0.95, 0.0]}))
            .unwrap(),
        );
        // The body's own Kinematic colliders would stop the capsule, loose or
        // not: only the arm keeps its own.
        for object in &mut scene.objects {
            if ["hips", "spine", "off"].contains(&object.id.as_str()) {
                object
                    .components
                    .retain(|part| !matches!(part.kind, Component::Collider { .. }));
            }
        }
        for id in ["upper", "fore"] {
            let bone = scene
                .objects
                .iter_mut()
                .find(|object| object.id == id)
                .unwrap();
            if act.is_empty() {
                bone.components
                    .retain(|part| !matches!(part.kind, Component::Collider { .. }));
            }
        }
        let mut engine = run_engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        steps(&mut engine, &mut runtime, 150);
        if !act.is_empty() {
            let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
            assert!(gap < 0.01, "{gap}");
            let speed = velocity(&runtime, "upper").0.length();
            assert!(speed < 6.0, "the capsule throws the arm out at {speed}");
        }
        local(&runtime, "runner").translation[2]
    };
    let clear = walk("");
    let loose = walk(
        r#"if tick == 1 then
            host.find("rig"):component("Animator"):set_loose(host.find("upper"), 1)
        end"#,
    );
    assert!(clear > 6.0, "walks 3 units a second: {clear}");
    assert!(
        (loose - clear).abs() < 0.2,
        "{loose} with a loose arm, {clear} without"
    );
}

#[test]
fn switching_the_animator_off_leaves_the_arm_where_it_is() {
    let (mut engine, mut runtime) = start(&running(
        "if tick == 20 then arm(1) end if tick == 50 then animator.enabled = false end",
    ));
    steps(&mut engine, &mut runtime, 49);
    let was = [local(&runtime, "upper"), local(&runtime, "fore")];
    steps(&mut engine, &mut runtime, 30);
    assert!(!is_loose(&runtime, "upper"));
    assert_eq!(bits(&local(&runtime, "upper")), bits(&was[0]));
    assert_eq!(bits(&local(&runtime, "fore")), bits(&was[1]));
    let world = runtime.component_world.as_ref().unwrap();
    assert!(world.loose.is_empty());

    // Switched off and all bodies Dynamic in one tick: the whole ragdoll
    // falls and the arm keeps its speed.
    let limp = r#"if tick == 20 then arm(1) end
        if tick >= 50 then runner = {set_transform = function() end} end
        if tick == 50 then
            animator.enabled = false
            for _, id in ipairs({"hips", "spine", "upper", "fore", "off"}) do
                host.find(id):component("RigidBody").body_type = "dynamic"
            end
        end"#;
    let (mut engine, mut runtime) = start(&running(limp));
    steps(&mut engine, &mut runtime, 49);
    let was = velocity(&runtime, "upper").0;
    steps(&mut engine, &mut runtime, 1);
    let now = velocity(&runtime, "upper").0;
    assert!(was.distance(now) < 1.5, "{was} then {now}");
    steps(&mut engine, &mut runtime, 200);
    let hips = drawn_pose(&runtime, "hips").0;
    assert!(hips.y < 0.5, "it lies: {hips}");
}

#[test]
fn a_loose_arm_outlives_objects_before_it_and_goes_with_its_character() {
    let script = running(
        r#"if tick == 20 then arm(1) end
        if tick == 30 then host.destroy(host.find("first")) end
        if tick == 60 then host.destroy(host.find("fore")) end"#,
    );
    let mut scene = arms(&[("", 0.0)], &script);
    let mut first = scene.objects[0].clone();
    first.id = "first".into();
    first.components.clear();
    scene.objects.insert(0, first);
    let mut engine = run_engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=120 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(is_loose(&runtime, "upper"), tick >= 20);
        let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
        assert!(gap < 0.01, "tick {tick}: {gap}");
    }
    let script = r#"local tick = 0
        return { on_update = function(_, _, _, host)
            tick = tick + 1
            if tick == 5 then
                host.find("rig"):component("Animator"):set_loose(host.find("upper"), 1)
            end
            if tick == 20 then host.find("runner"):set_enabled(false) end
            if tick == 30 then host.find("runner"):set_enabled(true) end
            if tick == 40 then host.destroy(host.find("runner")) end
        end }"#;
    let mut runtime = engine
        .reset_component(&arms(&[("", 0.0)], script), 0)
        .unwrap();
    steps(&mut engine, &mut runtime, 25);
    assert!(runtime.component_world.as_ref().unwrap().loose.is_empty());
    steps(&mut engine, &mut runtime, 10);
    assert!(
        !is_loose(&runtime, "upper"),
        "shown again, it is the clip's"
    );
    steps(&mut engine, &mut runtime, 10);
}

#[test]
fn a_paused_game_holds_a_loose_arm_and_one_on_its_way_back() {
    let pause = |at: usize| {
        running(&format!(
            "if tick == 20 then arm(1) end if tick == 50 then arm(0) end
            if tick == {at} then host.set_time_scale(0) end"
        ))
    };
    for at in [40, 55] {
        let (mut engine, mut runtime) = start(&pause(at).replace("3 * tick * dt", "0"));
        steps(&mut engine, &mut runtime, at);
        // The tick after the call is the first at the new scale.
        steps(&mut engine, &mut runtime, 1);
        let was = local(&runtime, "upper");
        steps(&mut engine, &mut runtime, 30);
        let turned = crate::two_bone_ik::rotation_of(&was).angle_between(turn(&runtime, "upper"));
        assert!(turned < 1e-3, "paused at {at}: turned {turned}");
    }
}

/// Run by hand for the cost: `cargo test -p rot-behavior --lib
/// cost_of_ten_loose_arms -- --ignored --nocapture`.
#[test]
#[ignore = "prints timings"]
fn cost_of_ten_loose_arms() {
    let names: Vec<String> = (0..10).map(|index| format!("c{index}-")).collect();
    let crowd: Vec<(&str, f32)> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index as f32 * 2.0))
        .collect();
    let script = |weight: f32| {
        format!(
            r#"local tick = 0
            return {{ on_update = function(_, _, dt, host)
                tick = tick + 1
                for index = 0, 9 do
                    local name = "c" .. index .. "-"
                    host.find(name .. "runner"):set_transform({{
                        translation = {{index * 2, 0, 3 * tick * dt}},
                        rotation = {{0, 0, 0}}, scale = {{1, 1, 1}}}})
                    if tick == 20 then
                        host.find(name .. "rig"):component("Animator")
                            :set_loose(host.find(name .. "upper"), {weight})
                    end
                end
            end }}"#
        )
    };
    // The two take turns, so that load on the machine falls on both.
    let mut runs = [
        ("no arm loose", 0.0),
        ("ten loose", 1.0),
        ("ten pulled", 0.5),
    ]
    .map(|(name, weight)| {
        let mut engine = run_engine();
        let mut runtime = engine
            .reset_component(&arms(&crowd, &script(weight)), 0)
            .unwrap();
        steps(&mut engine, &mut runtime, 60);
        assert_eq!(is_loose(&runtime, "c9-upper"), weight > 0.0);
        (name, engine, runtime, Vec::new())
    });
    for _ in 0..600 {
        for (_, engine, runtime, times) in &mut runs {
            let start = std::time::Instant::now();
            engine.step(runtime).unwrap();
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
    }
    for (name, _, _, times) in &mut runs {
        times.sort_by(f64::total_cmp);
        eprintln!(
            "{name}: median {:.3} ms, 95th percentile {:.3} ms a tick",
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
}

#[test]
fn wind_moves_a_loose_arm_and_no_other_bone() {
    let run = |blows: bool| {
        let mut scene = arms(&[("", 0.0)], &running("if tick == 5 then arm(1) end"));
        for object in &mut scene.objects {
            for component in &mut object.components {
                if let Component::RigidBody { wind, .. } = &mut component.kind {
                    *wind = 1.0;
                }
            }
        }
        if blows {
            scene.wind = Some(rot_scene::wind::Wind {
                direction: 0.0,
                strength: 1.0,
                speed: 0.0,
            });
        }
        let mut engine = run_engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        steps(&mut engine, &mut runtime, 60);
        ["spine", "off", "upper", "fore"].map(|id| turn(&runtime, id))
    };
    let (calm, blown) = (run(false), run(true));
    assert_eq!(calm[..2], blown[..2]);
    let apart = |bone: usize| calm[bone].angle_between(blown[bone]);
    assert!(apart(2) > 0.1, "{}", apart(2));
}
