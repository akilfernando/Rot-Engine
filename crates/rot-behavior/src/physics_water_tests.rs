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
