//! Force Volumes push Dynamic bodies through the real fixed step.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::force_volume::ForceVolume;
use rot_scene::{ColliderRole, ColliderShape, RigidBodyType, Transform};

use super::VolumeCommand;
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

const DT: f64 = 1.0 / 60.0;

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

fn volume(id: &str, translation: [f32; 3], value: ForceVolume) -> ObjectNode {
    object(
        id,
        translation,
        vec![ComponentInstance {
            id: format!("{id}-volume"),
            enabled: true,
            kind: Component::ForceVolume(value),
        }],
    )
}

/// A ball of radius 0.5 and `mass` with no damping; `gravity` scales the
/// scene's gravity for it.
fn ball(id: &str, translation: [f32; 3], mass: f32, gravity: f32) -> ObjectNode {
    let mut body = rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic);
    if let Component::RigidBody {
        mass: m,
        gravity_scale,
        angular_damping,
        ..
    } = &mut body.kind
    {
        *m = mass;
        *gravity_scale = gravity;
        *angular_damping = 0.0;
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

fn push(force: [f32; 3], size: f32) -> ForceVolume {
    ForceVolume {
        size: [size; 3],
        force,
        ..ForceVolume::default()
    }
}

fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.extend(objects);
    scene.validate().unwrap();
    scene
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

fn velocity(runtime: &Runtime, body: &str) -> [f64; 3] {
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    let slot = &physics.body_slots[physics.component_to_body[body]];
    let v = physics.world.bodies[slot.handle].linvel();
    [v.x, v.y, v.z]
}

/// Each tick's position of each of `ids`.
fn run(scene: &ComponentScene, ticks: usize, ids: &[&str]) -> Vec<Vec<[f32; 3]>> {
    let (mut engine, mut runtime) = start(scene);
    let mut paths = vec![Vec::new(); ids.len()];
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        for (path, id) in paths.iter_mut().zip(ids) {
            path.push(runtime.object_translation(id).unwrap());
        }
    }
    paths
}

fn close(actual: [f64; 3], expected: [f64; 3], what: &str) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-6,
            "{what}: {actual:?} against {expected:?}"
        );
    }
}

#[test]
fn inside_a_body_accelerates_at_the_set_rate_or_at_force_over_mass() {
    // Weightless balls in a 20 m box pushed along +X at 6 for 30 ticks.
    let balls = || {
        vec![
            ball("light", [-1.0, 0.0, 0.0], 1.0, 0.0),
            ball("heavy", [1.0, 0.0, 3.0], 50.0, 0.0),
        ]
    };
    let mut objects = balls();
    objects.push(volume("fan", [0.0; 3], push([6.0, 0.0, 0.0], 20.0)));
    let (mut engine, mut runtime) = start(&scene(objects));
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let speed = 6.0 * 30.0 * DT;
    close(velocity(&runtime, "light-rb"), [speed, 0.0, 0.0], "light");
    close(velocity(&runtime, "heavy-rb"), [speed, 0.0, 0.0], "heavy");

    // Off, the 6 is newtons: the heavy ball gets a fiftieth of the speed.
    let mut objects = balls();
    objects.push(volume(
        "fan",
        [0.0; 3],
        ForceVolume {
            force_is_acceleration: false,
            ..push([6.0, 0.0, 0.0], 20.0)
        },
    ));
    let (mut engine, mut runtime) = start(&scene(objects));
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    close(
        velocity(&runtime, "light-rb"),
        [speed, 0.0, 0.0],
        "light, newtons",
    );
    close(
        velocity(&runtime, "heavy-rb"),
        [speed / 50.0, 0.0, 0.0],
        "heavy, newtons",
    );
}

#[test]
fn a_body_outside_falls_exactly_as_without_the_volume() {
    let falling = || vec![ball("ball", [5.0, 3.0, 0.0], 1.0, 1.0)];
    let without = run(&scene(falling()), 120, &["ball"]);
    let mut objects = falling();
    objects.push(volume("fan", [0.0; 3], push([0.0, 30.0, 0.0], 4.0)));
    assert_eq!(run(&scene(objects), 120, &["ball"]), without, "outside");
    // A switched-off volume, and one with no Force or Drag, change nothing
    // for a body inside either.
    let inside = || vec![ball("ball", [0.0, 3.0, 0.0], 1.0, 1.0)];
    let without = run(&scene(inside()), 120, &["ball"]);
    let mut off = inside();
    off.push(volume(
        "fan",
        [0.0, 3.0, 0.0],
        push([0.0, 30.0, 0.0], 100.0),
    ));
    off[1].components[0].enabled = false;
    assert_eq!(run(&scene(off), 120, &["ball"]), without, "disabled");
    let mut idle = inside();
    idle.push(volume("fan", [0.0, 3.0, 0.0], push([0.0; 3], 100.0)));
    assert_eq!(run(&scene(idle), 120, &["ball"]), without, "no force");
}

/// The velocity a weightless ball at `at` has after one tick in `fan`.
fn one_tick(fan: ObjectNode, at: [f32; 3]) -> [f64; 3] {
    let (mut engine, mut runtime) = start(&scene(vec![ball("ball", at, 2.0, 0.0), fan]));
    engine.step(&mut runtime).unwrap();
    velocity(&runtime, "ball-rb")
}

#[test]
fn a_turned_volume_pushes_along_its_own_axes() {
    let mut fan = volume("fan", [0.0; 3], push([3.0, 0.0, 0.0], 4.0));
    // Turned a quarter about Y, its +X is the world's -Z.
    fan.transform.rotation = [0.0, std::f32::consts::FRAC_PI_2, 0.0];
    close(
        one_tick(fan, [0.0, 0.0, 0.0]),
        [0.0, 0.0, -3.0 * DT],
        "turned",
    );
}

#[test]
fn scale_changes_the_box_not_the_push_and_a_zero_scale_pushes_nothing() {
    let scaled = |scale: [f32; 3]| {
        let mut fan = volume("fan", [0.0; 3], push([0.0, 3.0, 0.0], 2.0));
        fan.transform.scale = scale;
        fan
    };
    // A 2 m box stretched five times along X reaches x 4.
    close(
        one_tick(scaled([5.0, 1.0, 1.0]), [4.0, 0.0, 0.0]),
        [0.0, 3.0 * DT, 0.0],
        "stretched",
    );
    close(
        one_tick(scaled([1.0, 1.0, 1.0]), [4.0, 0.0, 0.0]),
        [0.0; 3],
        "unstretched",
    );
    // Scenes and scripts refuse a zero or negative scale, so a volume
    // meets one only through a damaged world pose. Then a flat box has
    // nothing inside, and a mirrored one is the same box with the same push.
    for scale in [[0.0, 1.0, 1.0], [-1.0, 1.0, 1.0]] {
        let mut objects = vec![ball("ball", [0.5, 0.0, 0.0], 2.0, 0.0)];
        objects.push(scaled(scale));
        let mut refused = base_scene();
        refused.objects.extend(objects);
        assert!(refused.validate().is_err(), "{scale:?}");
    }
    let (_, runtime) = start(&scene(vec![
        ball("ball", [0.5, 0.0, 0.0], 2.0, 0.0),
        scaled([1.0, 1.0, 1.0]),
    ]));
    let world = runtime.component_world.as_ref().unwrap();
    let owner = world.object_indices["fan"];
    let mut physics = world.physics.as_ref().unwrap().borrow_mut();
    let mut pushed = |scale: glam::DVec3| {
        let mut matrices = world.world_matrices.as_ref().clone();
        matrices[owner] = glam::DMat4::from_scale(scale);
        physics.apply_force_volumes(
            &world.scene,
            &world.hierarchy,
            &matrices,
            &world.world_rotations,
            DT,
        );
        let handle = physics.body_slots[physics.component_to_body["ball-rb"]].handle;
        let force = physics.world.bodies[handle].user_force();
        physics.world.bodies[handle].reset_forces(false);
        physics.bodies_with_forces.clear();
        [force.x, force.y, force.z]
    };
    assert_eq!(pushed(glam::DVec3::new(0.0, 1.0, 1.0)), [0.0; 3], "flat");
    assert_eq!(
        pushed(glam::DVec3::new(-1.0, 1.0, 1.0)),
        [0.0, 6.0, 0.0],
        "mirrored"
    );
}

#[test]
fn falloff_fades_the_push_from_the_middle_to_the_faces() {
    let faded = || {
        volume(
            "fan",
            [0.0; 3],
            ForceVolume {
                falloff: 1.0,
                ..push([4.0, 0.0, 0.0], 10.0)
            },
        )
    };
    close(one_tick(faded(), [0.0; 3]), [4.0 * DT, 0.0, 0.0], "middle");
    // 4.5 of the 5 m half size along Z is 0.9 of the way to the face.
    let near = one_tick(faded(), [0.0, 0.0, 4.5]);
    close(near, [0.4 * DT, 0.0, 0.0], "near a face");
    // Half falloff leaves half the push at the faces.
    let half = volume(
        "fan",
        [0.0; 3],
        ForceVolume {
            falloff: 0.5,
            ..push([4.0, 0.0, 0.0], 10.0)
        },
    );
    close(
        one_tick(half, [5.0, 0.0, 0.0]),
        [2.0 * DT, 0.0, 0.0],
        "at a face",
    );
}

#[test]
fn overlapping_volumes_add() {
    let (mut engine, mut runtime) = start(&scene(vec![
        ball("ball", [0.0; 3], 1.0, 0.0),
        volume("east", [0.0; 3], push([3.0, 0.0, 0.0], 10.0)),
        volume("north", [1.0, 0.0, 0.0], push([1.0, 0.0, 4.0], 10.0)),
    ]));
    engine.step(&mut runtime).unwrap();
    close(
        velocity(&runtime, "ball-rb"),
        [4.0 * DT, 0.0, 4.0 * DT],
        "both",
    );
}

#[test]
fn drag_brings_a_falling_body_to_a_steady_speed_and_never_reverses_it() {
    let thick = ForceVolume {
        drag: 2.0,
        ..push([0.0; 3], 1000.0)
    };
    let (mut engine, mut runtime) = start(&scene(vec![
        ball("ball", [0.0, 400.0, 0.0], 1.0, 1.0),
        volume("air", [0.0; 3], thick),
    ]));
    let mut speeds = Vec::new();
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        let v = velocity(&runtime, "ball-rb");
        assert!(v[1] <= 0.0, "never rises: {v:?}");
        speeds.push(-v[1]);
    }
    // Each step keeps 1 / (1 + 2 dt) of the speed and gravity adds g dt,
    // so it settles where they balance.
    let k = 2.0 * DT;
    let steady = 9.81 * DT * (1.0 + k) / k;
    let last = *speeds.last().unwrap();
    assert!((last - steady).abs() < 1e-3, "{last} against {steady}");
    assert!(
        speeds.windows(2).all(|pair| pair[1] >= pair[0]),
        "speeds up to it"
    );
    assert!(speeds[59] < steady && speeds[59] > 0.5 * steady);
}

#[test]
fn no_drag_and_no_step_length_can_reverse_a_body() {
    let (_, runtime) = start(&scene(vec![
        ball("ball", [0.0; 3], 3.0, 0.0),
        volume(
            "air",
            [0.0; 3],
            ForceVolume {
                drag: ForceVolume::MAX_DRAG,
                ..push([0.0; 3], 10.0)
            },
        ),
    ]));
    let world = runtime.component_world.as_ref().unwrap();
    let mut physics = world.physics.as_ref().unwrap().borrow_mut();
    let handle = physics.body_slots[physics.component_to_body["ball-rb"]].handle;
    let moving = rapier3d_f64::math::Vector::new(5.0, -2.0, 1.0);
    physics.world.bodies[handle].set_linvel(moving, true);
    for dt in [1.0 / 240.0, DT, 0.5, 10.0] {
        physics.apply_force_volumes(
            &world.scene,
            &world.hierarchy,
            &world.world_matrices,
            &world.world_rotations,
            dt,
        );
        let body = &physics.world.bodies[handle];
        let after = moving + body.user_force() * (dt / body.mass());
        for axis in 0..3 {
            assert!(
                after[axis] * moving[axis] >= 0.0 && after[axis].abs() < moving[axis].abs(),
                "dt {dt}: {after:?} from {moving:?}"
            );
        }
        physics.bodies_with_forces.clear();
        physics.world.bodies[handle].reset_forces(false);
    }
}

#[test]
fn a_sleeping_body_wakes_when_a_volume_over_it_is_switched_on() {
    let mut floor = box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        Some(rb_component("floor-rb", RigidBodyType::Static)),
    );
    floor.transform.translation = [0.0, -0.5, 0.0];
    let mut lift = volume("lift", [0.0, 1.0, 0.0], push([0.0, 20.0, 0.0], 4.0));
    lift.components[0].enabled = false;
    let (mut engine, mut runtime) = start(&scene(vec![
        floor,
        ball("ball", [0.0, 0.5, 0.0], 1.0, 1.0),
        lift,
    ]));
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
    }
    let asleep = |runtime: &Runtime| {
        let world = runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        let handle = physics.body_slots[physics.component_to_body["ball-rb"]].handle;
        physics.world.bodies[handle].is_sleeping()
    };
    assert!(asleep(&runtime), "it fell asleep on the floor");
    let patch = crate::LiveComponentPatch {
        components: vec![(
            "lift".into(),
            ComponentInstance {
                id: "lift-volume".into(),
                enabled: true,
                kind: Component::ForceVolume(push([0.0, 20.0, 0.0], 4.0)),
            },
        )],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    engine.step(&mut runtime).unwrap();
    assert!(!asleep(&runtime));
    let rising = velocity(&runtime, "ball-rb")[1];
    assert!(rising > 0.1, "lifted on the next tick: {rising}");
}

#[test]
fn a_network_driven_body_and_kinematic_bodies_get_no_push() {
    let mut kinematic = ball("mover", [1.0, 0.0, 0.0], 1.0, 0.0);
    if let Component::RigidBody { body_type, .. } = &mut kinematic.components[1].kind {
        *body_type = RigidBodyType::Kinematic;
    }
    let (_, runtime) = start(&scene(vec![
        ball("ball", [0.0; 3], 1.0, 0.0),
        kinematic,
        volume("fan", [0.0; 3], push([3.0, 0.0, 0.0], 10.0)),
    ]));
    let world = runtime.component_world.as_ref().unwrap();
    let owner = world.object_indices["ball"];
    let mut physics = world.physics.as_ref().unwrap().borrow_mut();
    let apply = |physics: &mut super::PhysicsState| {
        physics.apply_force_volumes(
            &world.scene,
            &world.hierarchy,
            &world.world_matrices,
            &world.world_rotations,
            DT,
        );
        std::mem::take(&mut physics.bodies_with_forces).len()
    };
    assert_eq!(apply(&mut physics), 1, "only the Dynamic ball");
    assert!(physics.set_driven(owner, true, None));
    assert_eq!(apply(&mut physics), 0, "a driven body is left alone");
}

/// Each body's pose and velocity, to the bit.
fn state(physics: &super::PhysicsState) -> Vec<[f64; 6]> {
    physics
        .body_slots
        .iter()
        .map(|slot| {
            let body = &physics.world.bodies[slot.handle];
            let (at, v) = (body.translation(), body.linvel());
            [at.x, at.y, at.z, v.x, v.y, v.z]
        })
        .collect()
}

#[test]
fn a_copy_of_the_physics_mid_push_steps_on_to_the_same_state() {
    // The copy networking and a failed tick restore from: taken after the
    // forces are added and before the step, with a script's Force set.
    let (_, runtime) = start(&scene(vec![
        ball("ball", [0.0, 2.0, 0.0], 1.0, 1.0),
        ball("crate", [2.0, 2.0, 0.0], 4.0, 1.0),
        volume(
            "fan",
            [0.0, 2.0, 0.0],
            ForceVolume {
                falloff: 0.5,
                drag: 1.0,
                ..push([2.0, 12.0, 0.0], 8.0)
            },
        ),
    ]));
    let world = runtime.component_world.as_ref().unwrap();
    let mut physics = world.physics.as_ref().unwrap().borrow().clone();
    let step = |physics: &mut super::PhysicsState| {
        physics.apply_force_volumes(
            &world.scene,
            &world.hierarchy,
            &world.world_matrices,
            &world.world_rotations,
            DT,
        );
        physics.step(DT);
    };
    for _ in 0..20 {
        step(&mut physics);
    }
    physics.apply_force_volume_writes(&[(
        "fan-volume".into(),
        VolumeCommand::Force([-3.0, 9.0, 1.0]),
    )]);
    physics.apply_force_volumes(
        &world.scene,
        &world.hierarchy,
        &world.world_matrices,
        &world.world_rotations,
        DT,
    );
    assert_eq!(physics.bodies_with_forces.len(), 2, "both are pushed");
    let mut copy = physics.clone();
    physics.step(DT);
    copy.step(DT);
    for _ in 0..40 {
        step(&mut physics);
        step(&mut copy);
    }
    assert_eq!(state(&physics), state(&copy));
    // And the script's Force came over: a copy without it differs.
    let mut plain = copy.clone();
    plain.force_volumes.overrides = BTreeMap::new();
    step(&mut plain);
    step(&mut copy);
    assert_ne!(state(&plain), state(&copy));
}

/// 16 volumes over 1,000 falling bodies: the whole fixed step, against the
/// same falling bodies with no volume, and the volume forces alone. Every
/// body gets the same push, so none touch and both runs keep all 1,000
/// awake, and the push is straight up so none drifts out of its volume.
/// Run with `--ignored --nocapture`; the figures depend on the profile.
#[test]
#[ignore = "benchmark"]
fn bench_16_volumes_over_1000_bodies() {
    use std::time::Instant;
    let bodies = || {
        (0..1000)
            .map(|i| {
                let (x, y, z) = (
                    (i % 10) as f32 * 1.5 - 7.0,
                    (i / 100) as f32 * 1.5 + 1.0,
                    ((i / 10) % 10) as f32 * 1.5 - 7.0,
                );
                ball(&format!("body-{i:04}"), [x, y, z], 1.0, 1.0)
            })
            .collect::<Vec<_>>()
    };
    let timed = |objects: Vec<ObjectNode>| {
        let (mut engine, mut runtime) = start(&scene(objects));
        for _ in 0..30 {
            engine.step(&mut runtime).unwrap();
        }
        let mut steps = Vec::with_capacity(240);
        for _ in 0..240 {
            let start = Instant::now();
            engine.step(&mut runtime).unwrap();
            steps.push(start.elapsed().as_secs_f64() * 1_000.0);
        }
        steps.sort_by(f64::total_cmp);
        (steps[120], steps[228], runtime)
    };
    let (none_p50, none_p95, _) = timed(bodies());
    let mut objects = bodies();
    for i in 0..16 {
        let (x, z) = ((i % 4) as f32 * 4.0 - 6.0, (i / 4) as f32 * 4.0 - 6.0);
        objects.push(volume(
            &format!("volume-{i:02}"),
            [x, 8.0, z],
            ForceVolume {
                size: [4.0, 2000.0, 4.0],
                drag: 0.5,
                ..push([0.0, 2.0, 0.0], 4.0)
            },
        ));
    }
    let (with_p50, with_p95, runtime) = timed(objects);
    let world = runtime.component_world.as_ref().unwrap();
    let mut physics = world.physics.as_ref().unwrap().borrow_mut();
    let mut forces = Vec::with_capacity(240);
    let mut pushed = usize::MAX;
    for _ in 0..240 {
        let start = Instant::now();
        physics.apply_force_volumes(
            &world.scene,
            &world.hierarchy,
            &world.world_matrices,
            &world.world_rotations,
            DT,
        );
        forces.push(start.elapsed().as_secs_f64() * 1_000.0);
        pushed = pushed.min(physics.bodies_with_forces.len());
        physics.bodies_with_forces.clear();
    }
    forces.sort_by(f64::total_cmp);
    eprintln!(
        "BENCH_16_VOLUMES_1000_BODIES none_p50={none_p50:.3}ms none_p95={none_p95:.3}ms \
         with_p50={with_p50:.3}ms with_p95={with_p95:.3}ms volumes_p50={:.3}ms \
         volumes_p95={:.3}ms pushed={pushed}",
        forces[120], forces[228]
    );
    assert_eq!(pushed, 1000, "every body is inside a volume");
}
