//! Joints that break: how their load is measured, when they let go and what
//! stays broken.
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, JointKind};
use rot_scene::RigidBodyType;

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

const KINDS: [JointKind; 5] = [
    JointKind::Fixed,
    JointKind::Hinge,
    JointKind::Slider,
    JointKind::Ball,
    JointKind::Spring,
];

/// A Joint on `id` holding it to `connected`, or to the world at `at`.
pub(crate) fn joint(
    id: &str,
    kind: JointKind,
    connected: Option<&str>,
    anchor: [f32; 3],
    at: [f32; 3],
    limits: [Option<f32>; 2],
) -> ComponentInstance {
    ComponentInstance {
        id: format!("{id}-joint"),
        enabled: true,
        kind: Component::Joint {
            kind,
            connected_body: connected.map(str::to_owned),
            anchor,
            connected_anchor: at,
            axis: [0.0, 0.0, 1.0],
            limits: None,
            rest_length: 0.0,
            stiffness: 4000.0,
            damping: 200.0,
            collide_connected: false,
            motor: None,
            break_force: limits[0],
            break_torque: limits[1],
        },
    }
}

pub(crate) fn body(
    id: &str,
    at: [f32; 3],
    half: [f32; 3],
    mass: f32,
) -> rot_scene::component_scene::ObjectNode {
    let mut object = box_object(
        id,
        at,
        half,
        Some(rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic)),
    );
    for component in &mut object.components {
        if let Component::RigidBody { mass: value, .. } = &mut component.kind {
            *value = mass;
        }
    }
    object
}

/// A 2 kg sign whose joint is at its top edge, 5 units up.
fn sign(kind: JointKind, limits: [Option<f32>; 2]) -> ComponentScene {
    let mut scene = base_scene();
    let mut sign = body("sign", [0.0, 5.0, 0.0], [0.5, 0.25, 0.05], 2.0);
    sign.components.push(joint(
        "sign",
        kind,
        None,
        [0.0, 0.25, 0.0],
        [0.0, 5.25, 0.0],
        limits,
    ));
    scene.objects.push(sign);
    scene
}

fn load(runtime: &Runtime, id: &str) -> ([f64; 3], [f64; 3]) {
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    physics.joint_impulse(id).unwrap()
}

fn momentum(runtime: &Runtime, bodies: &[(&str, f64)]) -> [f64; 3] {
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    let mut total = [0.0; 3];
    for (id, mass) in bodies {
        let (velocity, _) = physics.component_velocities(id).unwrap();
        for axis in 0..3 {
            total[axis] += mass * f64::from(velocity[axis]);
        }
    }
    total
}

fn length(value: [f64; 3]) -> f64 {
    value.iter().map(|axis| axis * axis).sum::<f64>().sqrt()
}

/// Start `scene` with bodies already moving.
pub(crate) fn moving(
    engine: &mut Engine,
    scene: &ComponentScene,
    velocities: &[(&str, [f32; 3])],
    iterations: usize,
) -> Runtime {
    let runtime = engine.reset_component(scene, 0).unwrap();
    {
        let world = runtime.component_world.as_ref().unwrap();
        let mut physics = world.physics.as_ref().unwrap().borrow_mut();
        physics.set_solver_iterations(iterations);
        physics.set_component_velocities(
            &velocities
                .iter()
                .map(|(id, velocity)| ((*id).to_owned(), (*velocity, [0.0; 3])))
                .collect(),
        );
    }
    runtime
}

fn broken(runtime: &Runtime, id: &str) -> bool {
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    physics.joint_broken(id)
}

pub(crate) fn attach(scene: &mut ComponentScene, object: &str, text: &str) {
    crate::lua_component_tests::attach_file_script(
        scene,
        object,
        &format!("{object}-script"),
        &format!("{object}-source"),
        &format!("Assets/{object}.lua"),
        text,
        Default::default(),
    );
}

/// The lines scripts printed over `ticks` ticks, each with its tick.
pub(crate) fn printed(
    engine: &mut Engine,
    runtime: &mut Runtime,
    ticks: u64,
) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    for _ in 0..ticks {
        engine.step(runtime).unwrap();
        let tick = runtime.tick();
        lines.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|entry| (tick, entry.message)),
        );
    }
    lines
}

const HEAR: &str = r#"
return {
  on_joint_break = function(transform, properties, info, host)
    host.log(string.format("%s %.0f %s %s", host.self.id, info.force,
      tostring(info.object_id), tostring(info.joint.broken)))
  end,
}
"#;

/// A blow lands within one of the solver's substeps, and Rapier's own joint
/// impulse is the last one's: the measure must see it, and see the same
/// however many substeps there are.
#[test]
fn a_blow_on_a_joint_measures_the_same_at_any_number_of_substeps() {
    for kind in [JointKind::Fixed, JointKind::Hinge, JointKind::Ball] {
        let mut peaks = Vec::new();
        for iterations in [4, 6, 8] {
            let mut scene = sign(kind, [Some(1.0e9), None]);
            scene
                .objects
                .push(body("ball", [0.1, 5.0, 2.05], [0.1; 3], 0.5));
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = moving(
                &mut engine,
                &scene,
                &[("ball-rb", [0.0, 1.0, -20.0])],
                iterations,
            );
            let bodies = [("sign-rb", 2.0), ("ball-rb", 0.5)];
            let mut before = momentum(&runtime, &bodies);
            let mut peak = 0.0_f64;
            for tick in 0..12 {
                engine.step(&mut runtime).unwrap();
                let after = momentum(&runtime, &bodies);
                let (push, _) = load(&runtime, "sign-joint");
                // What both bodies lost and gravity did not give went into
                // the world through the joint.
                let gravity = [0.0, -9.81 * 2.5 / 60.0, 0.0];
                let missing = length(std::array::from_fn(|axis| {
                    after[axis] - before[axis] - gravity[axis] - push[axis]
                }));
                let allowed = 0.05 + 0.15 * length(push);
                assert!(
                    missing < allowed,
                    "{kind:?} at {iterations}, tick {tick}: {missing} of {push:?}"
                );
                before = after;
                peak = peak.max(length(push) * 60.0);
            }
            assert!(peak > 200.0, "{kind:?} at {iterations}: {peak} N");
            peaks.push(peak);
        }
        for peak in &peaks {
            assert!((peak / peaks[0] - 1.0).abs() < 0.03, "{kind:?}: {peaks:?}");
        }
    }
}

#[test]
fn a_hanging_weight_pulls_with_its_mass_times_gravity() {
    for kind in [
        JointKind::Fixed,
        JointKind::Hinge,
        JointKind::Ball,
        JointKind::Slider,
    ] {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let scene = sign(kind, [Some(1.0e9), None]);
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..5 {
            engine.step(&mut runtime).unwrap();
            let force = length(load(&runtime, "sign-joint").0) * 60.0;
            assert!((force - 19.62).abs() < 0.05, "{kind:?}: {force}");
        }
    }
}

/// Ten links of 2 kg on ball joints: each joint carries what hangs below it.
/// The solver lets a chain sag a little, so take the mean over two seconds.
#[test]
fn a_chain_shares_its_weight_down_its_length() {
    let mut scene = base_scene();
    for link in 0..10_usize {
        let id = format!("link{link}");
        let mut part = body(&id, [0.0, 20.0 - link as f32, 0.0], [0.05, 0.4, 0.05], 2.0);
        let above = link.checked_sub(1).map(|above| format!("link{above}"));
        let at = if above.is_some() {
            [0.0, -0.5, 0.0]
        } else {
            [0.0, 20.5, 0.0]
        };
        // One joint that can break is enough to measure what it hangs with.
        let limit = (link == 4).then_some(1.0e9);
        part.components.push(joint(
            &id,
            JointKind::Ball,
            above.as_deref(),
            [0.0, 0.5, 0.0],
            at,
            [limit, None],
        ));
        scene.objects.push(part);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut pulls = [0.0; 10];
    for _ in 0..120 {
        engine.step(&mut runtime).unwrap();
        for (link, pull) in pulls.iter_mut().enumerate() {
            *pull += length(load(&runtime, &format!("link{link}-joint")).0) / 2.0;
        }
    }
    for (link, pull) in pulls.into_iter().enumerate() {
        let expected = 19.62 * (10 - link) as f64;
        assert!(
            (pull / expected - 1.0).abs() < 0.05,
            "{link}: {pull} of {expected}"
        );
    }
}

#[test]
fn each_kind_holds_below_its_break_force_and_lets_go_above_it() {
    for kind in KINDS {
        // The spring bobs, so it pulls a little over its weight at first.
        for (limit, breaks) in [(60.0, false), (15.0, true)] {
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine
                .reset_component(&sign(kind, [Some(limit), None]), 0)
                .unwrap();
            for _ in 0..60 {
                engine.step(&mut runtime).unwrap();
            }
            assert_eq!(
                broken(&runtime, "sign-joint"),
                breaks,
                "{kind:?} at {limit} N"
            );
            let height = runtime.object_translation("sign").unwrap()[1];
            assert_eq!(height < 3.0, breaks, "{kind:?} at {limit} N: {height}");
        }
    }
}

/// A 2 kg board held out 1 unit from a fixed joint twists it by 19.6 N m.
#[test]
fn a_fixed_joint_lets_go_past_its_break_torque() {
    for (limit, breaks) in [(25.0, false), (15.0, true)] {
        let mut scene = base_scene();
        let mut board = body("board", [1.0, 5.0, 0.0], [1.0, 0.05, 0.2], 2.0);
        board.components.push(joint(
            "board",
            JointKind::Fixed,
            None,
            [-1.0, 0.0, 0.0],
            [0.0, 5.0, 0.0],
            [None, Some(limit)],
        ));
        scene.objects.push(board);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(broken(&runtime, "board-joint"), breaks, "{limit} N m");
    }
}

/// Eight planks of 4 kg end to end, hinged to each other and to the world at
/// both ends, straight at first.
pub(crate) fn bridge(limit: f32) -> ComponentScene {
    let mut scene = base_scene();
    for plank in 0..8_usize {
        let id = format!("plank{plank}");
        let x = plank as f32 - 3.5;
        let mut part = body(&id, [x, 5.0, 0.0], [0.45, 0.05, 1.0], 4.0);
        let before = plank.checked_sub(1).map(|before| format!("plank{before}"));
        let at = if before.is_some() {
            [0.5, 0.0, 0.0]
        } else {
            [-4.0, 5.0, 0.0]
        };
        part.components.push(joint(
            &id,
            JointKind::Hinge,
            before.as_deref(),
            [-0.5, 0.0, 0.0],
            at,
            [Some(limit), None],
        ));
        if plank == 7 {
            let mut end = joint(
                "end",
                JointKind::Hinge,
                None,
                [0.5, 0.0, 0.0],
                [4.0, 5.0, 0.0],
                [Some(limit), None],
            );
            end.id = "end-joint".into();
            part.components.push(end);
        }
        scene.objects.push(part);
    }
    scene
}

#[test]
fn a_bridge_holds_itself_and_snaps_under_a_heavy_crate() {
    for (weight, snaps) in [(None, false), (Some(5.0), false), (Some(200.0), true)] {
        let mut scene = bridge(5000.0);
        if let Some(mass) = weight {
            scene
                .objects
                .push(body("load", [0.5, 5.3, 0.0], [0.25; 3], mass));
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut snapped = Vec::new();
        for _ in 0..240 {
            engine.step(&mut runtime).unwrap();
            if snapped.is_empty() {
                snapped = (0..8)
                    .map(|plank| format!("plank{plank}-joint"))
                    .filter(|id| broken(&runtime, id))
                    .collect();
            }
        }
        assert_eq!(!snapped.is_empty(), snaps, "{weight:?}: {snapped:?}");
        let low = runtime.object_translation("plank4").unwrap()[1];
        assert_eq!(low < 3.0, snaps, "{weight:?}: {low}");
    }
}

/// Two equal runs break the same joints in the same ticks and leave the same
/// poses.
#[test]
fn two_equal_runs_break_alike() {
    let run = || {
        let mut scene = bridge(3000.0);
        scene
            .objects
            .push(body("load", [0.5, 6.0, 0.0], [0.25; 3], 60.0));
        for plank in 0..8 {
            attach(&mut scene, &format!("plank{plank}"), HEAR);
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let heard = printed(&mut engine, &mut runtime, 240);
        (heard, runtime.component_transforms().unwrap().to_vec())
    };
    let first = run();
    assert!(!first.0.is_empty());
    assert_eq!(first, run());
}

/// Both objects hear once, in the tick after the break.
#[test]
fn scripts_on_both_objects_hear_one_break() {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "beam",
        [0.0, 6.0, 0.0],
        [0.5; 3],
        Some(rb_component("beam-rb", RigidBodyType::Static)),
    ));
    let mut lamp = body("lamp", [0.0, 5.0, 0.0], [0.25; 3], 2.0);
    lamp.components.push(joint(
        "lamp",
        JointKind::Ball,
        Some("beam"),
        [0.0, 0.5, 0.0],
        [0.0, -0.5, 0.0],
        [Some(15.0), None],
    ));
    scene.objects.push(lamp);
    attach(&mut scene, "beam", HEAR);
    attach(&mut scene, "lamp", HEAR);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let heard = printed(&mut engine, &mut runtime, 120);
    assert_eq!(
        heard,
        [
            (2, "lamp 20 beam true".to_owned()),
            (2, "beam 20 lamp true".to_owned())
        ]
    );
}

/// Switching the object off and on again does not mend the joint, and a
/// rebuild in between does not either.
#[test]
fn a_broken_joint_stays_broken_when_its_object_is_switched_off_and_on() {
    let mut scene = sign(JointKind::Ball, [Some(15.0), None]);
    scene
        .objects
        .push(crate::lua_component_tests::simple_object("driver", None));
    attach(
        &mut scene,
        "driver",
        r#"
        local tick = 0
        return { on_update = function(transform, properties, dt, host)
          tick = tick + 1
          if tick == 5 then host.find("sign"):set_enabled(false) end
          if tick == 8 then host.find("sign"):set_enabled(true) end
        end }"#,
    );
    attach(&mut scene, "sign", HEAR);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let heard = printed(&mut engine, &mut runtime, 90);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(broken(&runtime, "sign-joint"));
    let height = runtime.object_translation("sign").unwrap()[1];
    assert!(height < 3.0, "{height}");
}

/// A save made while the joint held puts it back whole; one made after puts
/// it back broken. Neither tells a script.
#[test]
fn a_restore_puts_a_joint_back_as_it_was_saved() {
    let temp = tempfile::tempdir().unwrap();
    let store =
        rot_support::save_data::SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Joints")
            .unwrap();
    // The joint holds the sign until a load is dropped on it by raising the
    // sign's gravity-like push.
    let mut scene = sign(JointKind::Ball, [Some(60.0), None]);
    scene
        .objects
        .push(crate::lua_component_tests::simple_object("driver", None));
    attach(&mut scene, "sign", HEAR);
    attach(
        &mut scene,
        "driver",
        r#"
        local tick = 0
        return { on_update = function(transform, properties, dt, host)
          tick = tick + 1
          local sign = host.find("sign")
          local function say(name)
            host.log(name .. " " .. tostring(sign:component("Joint").broken))
          end
          if tick == 3 then host.save.objects("whole", { sign }) end
          if tick == 5 then sign:component("RigidBody"):add_impulse({ 0, -4, 0 }) end
          if tick == 9 then say("hit") host.save.objects("broken", { sign }) end
          if tick == 10 then host.save.restore("whole") end
          if tick == 40 then say("whole") host.save.restore("broken") end
          if tick == 41 then say("broken") end
        end }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = crate::SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store);
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let mut heard = printed(&mut engine, &mut runtime, 39);
    let held = runtime.object_translation("sign").unwrap()[1];
    assert!((held - 5.0).abs() < 0.2, "held again: {held}");
    heard.extend(printed(&mut engine, &mut runtime, 60));
    let heard: Vec<_> = heard.into_iter().map(|(_, line)| line).collect();
    assert_eq!(heard.len(), 4, "{heard:?}");
    assert!(heard[0].starts_with("sign ") && heard[0].ends_with(" nil true"));
    assert_eq!(heard[1..], ["hit true", "whole false", "broken true"]);
    assert!(runtime.object_translation("sign").unwrap()[1] < 3.0);
}

/// A joint on a body another game controls is that game's to break.
#[test]
fn a_joint_on_a_network_driven_body_does_not_break_here() {
    let scene = sign(JointKind::Ball, [Some(5.0), None]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    for driven in [false, true] {
        let runtime = engine.reset_component(&scene, 0).unwrap();
        let world = runtime.component_world.as_ref().unwrap();
        let owner = world.object_indices["sign"];
        let mut physics = world.physics.as_ref().unwrap().borrow_mut();
        if driven {
            assert!(physics.set_driven(owner, true, None));
        }
        for _ in 0..5 {
            physics.step(1.0 / 60.0);
        }
        assert_eq!(physics.joint_broken("sign-joint"), !driven);
    }
}

/// A scene whose joints cannot break takes none of the measuring path.
#[test]
fn a_scene_without_break_limits_measures_nothing() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component(&sign(JointKind::Hinge, [None, None]), 0)
        .unwrap();
    let world = runtime.component_world.as_ref().unwrap();
    assert!(!world.physics.as_ref().unwrap().borrow().measures_joints());
}
