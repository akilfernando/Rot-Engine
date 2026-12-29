//! Water floats Dynamic bodies through the real fixed step.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::water::Water;
use rot_scene::Transform;
use rot_scene::{BehaviorBinding, BindingTarget, ColliderRole, ColliderShape, RigidBodyType};

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

fn object(id: &str, translation: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: Transform {
            translation,
            ..Transform::default()
        },
        components,
    }
}

fn pond(translation: [f32; 3], water: Water) -> ObjectNode {
    object(
        "pond",
        translation,
        vec![ComponentInstance {
            id: "pond-water".into(),
            enabled: true,
            kind: Component::Water(water),
        }],
    )
}

/// A ball of radius 0.5 and `mass`.
fn ball(id: &str, translation: [f32; 3], mass: f32) -> ObjectNode {
    let mut body = rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic);
    if let Component::RigidBody { mass: m, .. } = &mut body.kind {
        *m = mass;
    }
    object(
        id,
        translation,
        vec![
            ComponentInstance {
                id: format!("{id}-col"),
                enabled: true,
                kind: Component::Collider {
                    role: ColliderRole::Blocker,
                    offset: [0.0; 3],
                    shape: ColliderShape::Sphere { radius: 0.5 },
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            },
            body,
        ],
    )
}

/// A calm 10 by 10 pond at y 0 over a floor whose top is at y -4.
fn scene(water: Water, balls: Vec<ObjectNode>) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -4.5, 0.0],
        [40.0, 0.5, 40.0],
        Some(rb_component("floor-rb", RigidBodyType::Static)),
    ));
    scene.objects.push(pond([0.0; 3], water));
    scene.objects.extend(balls);
    scene
}

fn calm(buoyancy: f32) -> Water {
    Water {
        size: [10.0, 10.0],
        wave_height: 0.0,
        buoyancy,
        ..Water::default()
    }
}

fn run(scene: &ComponentScene, ticks: usize, ids: &[&str]) -> (Runtime, Vec<Vec<[f32; 3]>>) {
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut paths = vec![Vec::new(); ids.len()];
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        for (path, id) in paths.iter_mut().zip(ids) {
            path.push(runtime.object_translation(id).unwrap());
        }
    }
    (runtime, paths)
}

#[test]
fn light_and_heavy_balls_float_half_submerged_at_buoyancy_one() {
    let scene = scene(
        calm(1.0),
        vec![
            ball("light", [-2.0, 2.0, 0.0], 1.0),
            ball("heavy", [2.0, 2.0, 0.0], 50.0),
        ],
    );
    let (_, paths) = run(&scene, 900, &["light", "heavy"]);
    for (id, path) in ["light", "heavy"].iter().zip(&paths) {
        let lowest = path.iter().map(|at| at[1]).fold(f32::MAX, f32::min);
        // Dropped from 2 above, it plunges but never reaches the floor,
        // where its centre would be at -3.5.
        assert!(lowest > -3.0, "{id} dipped but did not sink: {lowest}");
        // Half submerged is the centre on the surface; 10% of the height
        // is 0.1.
        let rest = path.last().unwrap()[1];
        assert!(rest.abs() < 0.1, "{id} rests at {rest}");
    }
}

#[test]
fn below_half_a_ball_sinks_to_the_floor_through_the_scripted_path() {
    // A script elsewhere sends the tick down the main step site.
    let mut scene = scene(calm(0.3), vec![ball("ball", [0.0, 2.0, 0.0], 1.0)]);
    scene.script_files.insert(
        "idle".into(),
        ScriptFile {
            asset_id: "idle".into(),
            path: "idle.lua".into(),
            text: "return { on_update = function() end }".into(),
        },
    );
    scene.objects.push(object(
        "thinker",
        [9.0, 9.0, 9.0],
        vec![script("thinker", "idle")],
    ));
    let (_, paths) = run(&scene, 600, &["ball"]);
    let rest = paths[0].last().unwrap()[1];
    assert!((rest - -3.5).abs() < 0.05, "on the floor: {rest}");
    // The water slowed it: without water it lands well before tick 120.
    let mut dry = scene.clone();
    dry.objects.retain(|o| o.id != "pond");
    let unslowed = run(&dry, 600, &["ball"]).1;
    let landed = |path: &[[f32; 3]]| path.iter().position(|at| at[1] < -3.4).unwrap();
    assert!(landed(&paths[0]) > landed(&unslowed[0]));
}

fn script(owner: &str, source: &str) -> ComponentInstance {
    ComponentInstance {
        id: format!("{owner}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: source.into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    }
}

#[test]
fn at_zero_or_outside_the_pond_a_body_falls_exactly_as_without_water() {
    let without = {
        let mut scene = scene(calm(1.0), vec![ball("ball", [0.0, 2.0, 0.0], 1.0)]);
        scene.objects.retain(|o| o.id != "pond");
        run(&scene, 240, &["ball"]).1
    };
    let at_zero = run(
        &scene(calm(0.0), vec![ball("ball", [0.0, 2.0, 0.0], 1.0)]),
        240,
        &["ball"],
    )
    .1;
    assert_eq!(at_zero, without, "bit-identical with buoyancy 0");
    // Moved and turned 45 degrees, the pond's corner no longer covers
    // (4.5, 4.5); it still covers (0, 6.5) on its diagonal.
    let turned = |at: [f32; 3]| {
        let mut scene = scene(calm(1.0), vec![ball("ball", at, 1.0)]);
        let pond = scene.objects.iter_mut().find(|o| o.id == "pond").unwrap();
        pond.transform.translation = [0.0, 0.0, 0.0];
        pond.transform.rotation = [0.0, 45f32.to_radians(), 0.0];
        scene
    };
    let outside = run(&turned([4.5, 2.0, 4.5]), 240, &["ball"]).1;
    let mut plain = turned([4.5, 2.0, 4.5]);
    plain.objects.retain(|o| o.id != "pond");
    assert_eq!(
        outside,
        run(&plain, 240, &["ball"]).1,
        "outside the rectangle"
    );
    let inside = run(&turned([0.0, 2.0, 6.5]), 600, &["ball"]).1;
    assert!(
        inside[0].last().unwrap()[1].abs() < 0.1,
        "{:?}",
        inside[0].last()
    );
}

#[test]
fn a_network_driven_body_gets_no_water_force() {
    let scene = scene(calm(1.0), vec![ball("ball", [0.0, -0.2, 0.0], 1.0)]);
    let (runtime, _) = run(&scene, 1, &["ball"]);
    let world = runtime.component_world.as_ref().unwrap();
    let owner = world.object_indices["ball"];
    let mut physics = world.physics.as_ref().unwrap().borrow_mut();
    physics.apply_water(&world.scene, &world.world_matrices, 0.0);
    assert_eq!(
        physics.bodies_with_forces.len(),
        1,
        "a simulated body is lifted"
    );
    physics.bodies_with_forces.clear();
    assert!(physics.set_driven(owner, true, None));
    physics.apply_water(&world.scene, &world.world_matrices, 0.0);
    assert!(physics.bodies_with_forces.is_empty());
}

#[test]
fn a_failed_tick_leaves_the_floating_body_where_it_was() {
    let mut scene = scene(calm(1.0), vec![ball("ball", [0.0, 1.0, 0.0], 1.0)]);
    scene.script_files.insert(
        "fail".into(),
        ScriptFile {
            asset_id: "fail".into(),
            path: "fail.lua".into(),
            text: "local n = 0\nreturn { on_update = function() n = n + 1; if n == 40 then error('boom') end end }".into(),
        },
    );
    scene.objects.push(object(
        "thinker",
        [9.0, 9.0, 9.0],
        vec![script("thinker", "fail")],
    ));
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..39 {
        engine.step(&mut runtime).unwrap();
    }
    let velocity = |runtime: &Runtime| {
        let world = runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        physics.component_velocities("ball-rb").unwrap()
    };
    let (at, moving) = (
        runtime.object_translation("ball").unwrap(),
        velocity(&runtime),
    );
    assert!(at[1] < 0.5, "in the water by now: {at:?}");
    assert!(engine.step(&mut runtime).is_err());
    assert_eq!(runtime.tick(), 39);
    assert_eq!(runtime.object_translation("ball").unwrap(), at);
    assert_eq!(velocity(&runtime), moving);
    let world = runtime.component_world.as_ref().unwrap();
    assert!(world
        .physics
        .as_ref()
        .unwrap()
        .borrow()
        .bodies_with_forces
        .is_empty());
}

/// A Dynamic box of `half` extents and mass 1, turned by `rotation`
/// (radians about X, Y, Z).
fn floater(id: &str, translation: [f32; 3], half: [f32; 3], rotation: [f32; 3]) -> ObjectNode {
    let mut node = box_object(
        id,
        translation,
        half,
        Some(rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic)),
    );
    node.transform.rotation = rotation;
    node
}

/// How far `id`'s own up leans from the world's, in degrees, and how far
/// its own X axis rises (positive when its +X end is higher).
fn lean(runtime: &Runtime, id: &str) -> (f64, f64) {
    let world = runtime.component_world.as_ref().unwrap();
    let matrix = world.world_matrices[world.object_indices[id]];
    let up = matrix.y_axis.truncate().normalize();
    let along = matrix.x_axis.truncate().normalize();
    (up.y.clamp(-1.0, 1.0).acos().to_degrees(), along.y)
}

/// Steps `scene` `ticks` times, calling `each` after every step.
fn play(scene: &ComponentScene, ticks: usize, mut each: impl FnMut(usize, &Runtime)) -> Runtime {
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for tick in 0..ticks {
        engine.step(&mut runtime).unwrap();
        each(tick, &runtime);
    }
    runtime
}

#[test]
fn a_wide_flat_box_tipped_thirty_degrees_rights_itself() {
    let scene = scene(
        calm(1.0),
        vec![floater(
            "raft",
            [0.0, 0.0, 0.0],
            [1.5, 0.2, 1.0],
            [0.0, 0.0, 30f32.to_radians()],
        )],
    );
    let mut first = 0.0;
    let runtime = play(&scene, 1200, |tick, runtime| {
        if tick == 0 {
            first = lean(runtime, "raft").0;
        }
    });
    assert!(first > 25.0, "it starts tipped: {first}");
    let (settled, _) = lean(&runtime, "raft");
    assert!(settled < 3.0, "level within 3 degrees: {settled}");
    // Level and at the same waterline as a body lifted at its centre:
    // half under at Buoyancy 1.
    let rest = runtime.object_translation("raft").unwrap()[1];
    assert!(rest.abs() < 0.04, "rests half under: {rest}");
}

#[test]
fn a_box_upside_down_stays_afloat() {
    let scene = scene(
        calm(1.0),
        vec![floater(
            "crate",
            [0.0, 0.5, 0.0],
            [0.5, 0.3, 0.4],
            [std::f32::consts::PI, 0.0, 0.0],
        )],
    );
    let mut lowest = f32::MAX;
    let runtime = play(&scene, 900, |_, runtime| {
        lowest = lowest.min(runtime.object_translation("crate").unwrap()[1]);
    });
    assert!(lowest > -0.5, "never went under: {lowest}");
    let rest = runtime.object_translation("crate").unwrap()[1];
    assert!(rest.abs() < 0.05, "floats half under: {rest}");
    let (lean, _) = lean(&runtime, "crate");
    assert!(lean > 177.0, "still upside down and level: {lean}");
}

/// Waves along +X with `speed`.
fn swell(speed: f32) -> Water {
    Water {
        size: [30.0, 30.0],
        wave_height: 0.3,
        wave_length: 6.0,
        wave_speed: speed,
        buoyancy: 1.0,
        ..Water::default()
    }
}

#[test]
fn a_long_plank_across_a_wave_tilts_with_it() {
    let plank = || floater("plank", [0.0, 0.0, 0.0], [1.5, 0.08, 0.3], [0.0; 3]);
    let water = swell(1.0);
    let (mut agree, mut counted, mut steepest) = (0, 0, 0.0_f64);
    let time = |tick: usize| (tick + 1) as f32 / 60.0;
    play(
        &scene(water.clone(), vec![plank()]),
        900,
        |tick, runtime| {
            if tick < 300 {
                return;
            }
            let x = runtime.object_translation("plank").unwrap()[0];
            let t = time(tick);
            let slope = water.height_at(x + 1.0, 0.0, t) - water.height_at(x - 1.0, 0.0, t);
            let (_, rise) = lean(runtime, "plank");
            steepest = steepest.max(rise.abs());
            if slope.abs() > 0.1 {
                counted += 1;
                agree += usize::from(rise.signum() == f64::from(slope).signum());
            }
        },
    );
    assert!(steepest.asin().to_degrees() > 3.0, "it tilts: {steepest}");
    assert!(counted > 100, "{counted} samples on a slope");
    assert!(
        agree * 10 >= counted * 8,
        "it leans with the slope under it: {agree} of {counted}"
    );
    // On calm water the same plank stays level.
    let mut most = 0.0_f64;
    play(&scene(calm(1.0), vec![plank()]), 600, |_, runtime| {
        most = most.max(lean(runtime, "plank").0);
    });
    assert!(most < 0.01, "calm water does not tilt it: {most}");
}

#[test]
fn two_runs_on_waves_agree_exactly() {
    let scene = scene(
        swell(1.5),
        vec![
            floater("a", [0.5, 0.3, -1.0], [1.2, 0.15, 0.5], [0.3, 0.2, 0.4]),
            floater("b", [-2.0, 1.0, 2.0], [0.4, 0.4, 0.4], [0.0, 0.0, 2.0]),
            ball("c", [3.0, 0.5, 0.0], 2.0),
        ],
    );
    let poses = |scene: &ComponentScene| {
        let mut poses = Vec::new();
        play(scene, 400, |_, runtime| {
            let world = runtime.component_world.as_ref().unwrap();
            poses.extend(["a", "b", "c"].map(|id| world.world_matrices[world.object_indices[id]]));
        });
        poses
    };
    let first = poses(&scene);
    assert_eq!(first, poses(&scene));
    // They did move on the waves.
    assert_ne!(first[0], first[first.len() - 3]);
}

#[test]
fn raising_buoyancy_from_zero_during_play_lifts_on_the_next_tick() {
    let scene = scene(calm(0.0), vec![ball("ball", [0.0, 0.0, 0.0], 1.0)]);
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..900 {
        engine.step(&mut runtime).unwrap();
    }
    let floor = runtime.object_translation("ball").unwrap()[1];
    assert!((floor - -3.5).abs() < 0.05, "on the floor: {floor}");
    let asleep = {
        let world = runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        let handle = physics.body_slots[physics.component_to_body["ball-rb"]].handle;
        physics.world.bodies[handle].is_sleeping()
    };
    assert!(asleep, "it fell asleep on the bottom");
    let patch = crate::LiveComponentPatch {
        components: vec![(
            "pond".into(),
            ComponentInstance {
                id: "pond-water".into(),
                enabled: true,
                kind: Component::Water(calm(1.0)),
            },
        )],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    engine.step(&mut runtime).unwrap();
    let world = runtime.component_world.as_ref().unwrap();
    let rising = world
        .physics
        .as_ref()
        .unwrap()
        .borrow()
        .component_velocities("ball-rb")
        .unwrap()
        .0[1];
    assert!(rising > 0.1, "lifted on the next tick: {rising}");
    for _ in 0..1200 {
        engine.step(&mut runtime).unwrap();
    }
    let rest = runtime.object_translation("ball").unwrap()[1];
    assert!(rest.abs() < 0.1, "floats: {rest}");
}

/// 200 boxes floating on waves: the whole fixed step, and the water forces
/// alone. Run in release with `--ignored --nocapture`.
#[test]
#[ignore = "release benchmark"]
fn bench_200_floating_bodies() {
    use std::time::Instant;
    let bodies = (0..200)
        .map(|i| {
            let (x, z) = ((i % 20) as f32 * 1.4 - 13.3, (i / 20) as f32 * 2.6 - 11.7);
            floater(
                &format!("body-{i:03}"),
                [x, 0.3, z],
                [0.5, 0.2, 0.4],
                [0.1, 0.0, 0.2],
            )
        })
        .collect();
    let scene = scene(swell(1.0), bodies);
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..120 {
        engine.step(&mut runtime).unwrap();
    }
    let p = |mut samples: Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        (
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
        )
    };
    let mut steps = Vec::with_capacity(240);
    for _ in 0..240 {
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        steps.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    let world = runtime.component_world.as_ref().unwrap();
    let mut physics = world.physics.as_ref().unwrap().borrow_mut();
    let mut forces = Vec::with_capacity(240);
    let mut lifted = usize::MAX;
    for tick in 0..240 {
        let start = Instant::now();
        physics.apply_water(&world.scene, &world.world_matrices, tick as f32 / 60.0);
        forces.push(start.elapsed().as_secs_f64() * 1_000.0);
        lifted = lifted.min(physics.bodies_with_forces.len());
        physics.bodies_with_forces.clear();
    }
    let (step_p50, step_p95) = p(steps);
    let (water_p50, water_p95) = p(forces);
    eprintln!(
        "BENCH_200_FLOATING step_p50={step_p50:.3}ms step_p95={step_p95:.3}ms \
         water_p50={water_p50:.3}ms water_p95={water_p95:.3}ms lifted={lifted}"
    );
    // Bodies jostle, and one riding a crest or knocked over the edge
    // can be out of the water on a tick.
    assert!(lifted >= 100, "most stay afloat: {lifted}");
}
