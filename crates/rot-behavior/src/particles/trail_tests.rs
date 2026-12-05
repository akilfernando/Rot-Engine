//! Trails: the points behind each particle over time, at the cap, at death
//! and when it stops or turns back.
use super::*;
use rot_scene::particles::{DrawTrailPoint, ParticleTrail};

const TICK: f64 = 1.0 / 60.0;

/// Particles leaving along +X at one unit a second, one unit wide, with a
/// one-second trail.
fn streak() -> ParticleSystem {
    ParticleSystem {
        emission_rate: 0.0,
        play_on_start: false,
        start_speed: [1.0; 2],
        start_size: [1.0; 2],
        start_lifetime: [10.0; 2],
        shape: ParticleShape::Box { size: [0.0; 3] },
        trail: Some(ParticleTrail {
            time: 1.0,
            width: 1.0,
            fade: true,
        }),
        ..Default::default()
    }
}

/// A Box shape emits along +Z, so turn the emitter to send it along +X.
fn along_x() -> Mat4 {
    Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2)
}

fn run(emitter: &mut Emitter, seconds: f64, pose: Mat4) {
    for _ in 0..(seconds / TICK).round() as usize {
        emitter.integrate(TICK, Vec3::ZERO, pose, None);
    }
}

fn drawn(emitter: &Emitter, pose: Mat4) -> ParticleFrame {
    let mut frame = ParticleFrame::default();
    emitter.extract(pose, &mut frame);
    frame
}

/// Each trail's points, split where a new trail starts.
fn trails(frame: &ParticleFrame) -> Vec<Vec<DrawTrailPoint>> {
    let mut out: Vec<Vec<DrawTrailPoint>> = Vec::new();
    for point in &frame.trail_points {
        if point.half_width < 0.0 {
            out.push(Vec::new());
        }
        out.last_mut().expect("starts a trail").push(*point);
    }
    out
}

#[test]
fn a_trail_reaches_back_its_time_and_fades_to_the_tail() {
    let mut emitter = Emitter::new("sparks", 0, &streak());
    emitter.emit(1, usize::MAX, along_x());
    // World space by default is Local; the pose turns the emitter.
    run(&mut emitter, 0.5, along_x());
    let early = trails(&drawn(&emitter, along_x()));
    assert_eq!(early.len(), 1);
    let early = &early[0];
    let x: Vec<f32> = early.iter().map(|point| point.position[0]).collect();
    assert!((x[0] - 0.5).abs() < 1e-4, "the head is the particle: {x:?}");
    assert!(
        x.last().unwrap().abs() < 1e-4,
        "half a second back is the start"
    );
    assert!(x.windows(2).all(|pair| pair[0] > pair[1]), "{x:?}");
    assert!(early.len() <= ParticleTrail::POINTS + 1);

    run(&mut emitter, 2.5, along_x());
    let frame = drawn(&emitter, along_x());
    let late = &trails(&frame)[0];
    let x: Vec<f32> = late.iter().map(|point| point.position[0]).collect();
    assert!((x[0] - 3.0).abs() < 1e-3, "{x:?}");
    assert!(
        (x.last().unwrap() - 2.0).abs() < 1e-3,
        "the tail is exactly one second back: {x:?}"
    );
    assert!(late.len() <= ParticleTrail::POINTS + 1, "{}", late.len());
    assert_eq!(late[0].fade, 1.0);
    assert!(late.last().unwrap().fade < 1e-6);
    assert!(late.windows(2).all(|pair| pair[0].fade > pair[1].fade));
    assert!(late[0].half_width < 0.0 && late[1..].iter().all(|p| p.half_width == 0.5));
    for point in late {
        let [x, y, z] = point.tangent;
        assert!((x - 1.0).abs() < 1e-4 && y.abs() < 1e-4 && z.abs() < 1e-4);
        assert_eq!(point.color, frame.particles[0].color);
    }
    assert_eq!(frame.systems[0].trail, Some(0..late.len()));
}

#[test]
fn without_fade_the_whole_trail_keeps_the_particles_alpha() {
    let mut emitter = Emitter::new(
        "sparks",
        0,
        &ParticleSystem {
            trail: Some(ParticleTrail {
                fade: false,
                ..streak().trail.unwrap()
            }),
            ..streak()
        },
    );
    emitter.emit(1, usize::MAX, along_x());
    run(&mut emitter, 2.0, along_x());
    let frame = drawn(&emitter, along_x());
    assert!(frame.trail_points.iter().all(|point| point.fade == 1.0));
}

#[test]
fn a_trail_ends_when_its_particle_dies() {
    let mut emitter = Emitter::new(
        "sparks",
        0,
        &ParticleSystem {
            start_lifetime: [0.5; 2],
            ..streak()
        },
    );
    emitter.emit(1, usize::MAX, along_x());
    run(&mut emitter, 0.4, along_x());
    assert!(drawn(&emitter, along_x()).trail_points.len() >= 2);
    run(&mut emitter, 0.2, along_x());
    let frame = drawn(&emitter, along_x());
    assert!(frame.particles.is_empty() && frame.trail_points.is_empty());
    // Its slot is free for the next particle.
    let trails = emitter.trails.as_ref().unwrap();
    assert_eq!(trails.slots(), 1_000);
    emitter.emit(1, usize::MAX, along_x());
    assert_ne!(emitter.particles[0].trail, trails::NONE);
}

#[test]
fn a_particle_at_rest_draws_no_ribbon() {
    let mut emitter = Emitter::new(
        "sparks",
        0,
        &ParticleSystem {
            start_speed: [0.0; 2],
            ..streak()
        },
    );
    emitter.emit(3, usize::MAX, Mat4::IDENTITY);
    run(&mut emitter, 2.0, Mat4::IDENTITY);
    let frame = drawn(&emitter, Mat4::IDENTITY);
    assert_eq!(frame.particles.len(), 3);
    assert!(frame.trail_points.is_empty());
    assert_eq!(frame.systems[0].trail, None);
}

#[test]
fn a_particle_that_turns_back_folds_its_ribbon_without_twisting() {
    // Thrown up against gravity: it rises, stops and falls back.
    let mut emitter = Emitter::new(
        "sparks",
        0,
        &ParticleSystem {
            start_speed: [4.0; 2],
            gravity_modifier: 1.0,
            simulation_space: SimulationSpace::World,
            ..streak()
        },
    );
    let up = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    emitter.emit(1, usize::MAX, up);
    let gravity = Vec3::new(0.0, -9.81, 0.0);
    let mut turned = false;
    for tick in 0..60 {
        emitter.integrate(TICK, gravity, up, None);
        let frame = drawn(&emitter, up);
        for trail in trails(&frame) {
            let heights: Vec<f32> = trail.iter().map(|point| point.position[1]).collect();
            turned |= heights.windows(3).any(|w| w[1] > w[0] && w[1] > w[2]);
            for pair in trail.windows(2) {
                let [a, b] = [pair[0].tangent, pair[1].tangent].map(Vec3::from_array);
                assert!(a.is_finite() && b.is_finite(), "tick {tick}");
                assert!((a.length() - 1.0).abs() < 1e-3, "tick {tick}: {a}");
                assert!(a.dot(b) >= 0.0, "tick {tick}: the edges swap at {a} {b}");
            }
        }
    }
    assert!(turned, "the trail held the top of the arc");
}

#[test]
fn local_trails_move_with_the_emitter_and_world_trails_stay() {
    for space in [SimulationSpace::Local, SimulationSpace::World] {
        let mut emitter = Emitter::new(
            "sparks",
            0,
            &ParticleSystem {
                simulation_space: space,
                ..streak()
            },
        );
        emitter.emit(1, usize::MAX, along_x());
        run(&mut emitter, 2.0, along_x());
        let here = drawn(&emitter, along_x());
        let moved = Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0)) * along_x();
        let there = drawn(&emitter, moved);
        let lift: Vec<f32> = here
            .trail_points
            .iter()
            .zip(&there.trail_points)
            .map(|(a, b)| b.position[1] - a.position[1])
            .collect();
        assert!(!lift.is_empty());
        let expected = if space == SimulationSpace::Local {
            5.0
        } else {
            0.0
        };
        assert!(
            lift.iter().all(|dy| (dy - expected).abs() < 1e-4),
            "{space:?}: {lift:?}"
        );
    }
}

#[test]
fn trails_are_capped_per_system_and_allocated_once() {
    let system = ParticleSystem {
        max_particles: 5_000,
        shape: ParticleShape::Sphere { radius: 1.0 },
        ..streak()
    };
    let mut emitter = Emitter::new("sparks", 0, &system);
    let storage = emitter.trails.as_ref().unwrap().bytes();
    assert_eq!(emitter.trails.as_ref().unwrap().slots(), 4_096);
    // 16 points of 16 bytes, a 2-byte ring and a 4-byte free slot each.
    assert_eq!(storage, 4_096 * (16 * 16 + 2 + 4));
    emitter.emit(5_000, usize::MAX, Mat4::IDENTITY);
    run(&mut emitter, 3.0, Mat4::IDENTITY);
    let frame = drawn(&emitter, Mat4::IDENTITY);
    let drawn_trails = trails(&frame);
    assert_eq!(frame.particles.len(), 5_000);
    assert_eq!(drawn_trails.len(), 4_096, "the rest draw without one");
    let points = frame.trail_points.len();
    assert!(drawn_trails.iter().all(|trail| trail.len() <= 17));
    assert!(points <= 4_096 * 17, "{points}");
    assert_eq!(emitter.trails.as_ref().unwrap().bytes(), storage);
    // Six vertices a billboard and six a ribbon segment, the empty ones
    // between trails included.
    let billboards = 6 * frame.particles.len();
    let ribbons = 6 * (points - 1);
    let most = 6 * (4_096 * 17 - 1);
    eprintln!(
        "5,000 particles, 4,096 trailed: {billboards} vertices without trails, {} with \
         ({points} points, {} bytes uploaded for them; at most {} vertices and {} bytes \
         at 17 points a trail); {storage} bytes held for the trails",
        billboards + ribbons,
        points * size_of::<DrawTrailPoint>(),
        billboards + most,
        4_096 * 17 * size_of::<DrawTrailPoint>(),
    );
}

#[test]
fn a_particle_costs_sixteen_bytes_more_than_before_this_package() {
    // 40 bytes before sheets, spin and trails: position, velocity, age,
    // lifetime and size. Now a frame (2), start rotation and spin (8) and a
    // trail slot (4) fill it to 56, whether or not a system uses them.
    assert_eq!(size_of::<Particle>(), 56);
    // A drawn trail point, uploaded only for systems with trails.
    assert_eq!(size_of::<DrawTrailPoint>(), 48);
}

#[test]
fn trails_do_not_move_particles_and_replay_the_same() {
    let plain = ParticleSystem {
        trail: None,
        start_speed: [1.0, 3.0],
        shape: ParticleShape::Sphere { radius: 1.0 },
        gravity_modifier: 1.0,
        ..streak()
    };
    let trailed = ParticleSystem {
        trail: streak().trail,
        ..plain.clone()
    };
    let simulate = |system: &ParticleSystem| {
        let mut emitter = Emitter::new("sparks", 0, system);
        emitter.emit(40, usize::MAX, Mat4::IDENTITY);
        for _ in 0..90 {
            emitter.integrate(TICK, Vec3::new(0.0, -9.81, 0.0), Mat4::IDENTITY, None);
        }
        drawn(&emitter, Mat4::IDENTITY)
    };
    let (without, with) = (simulate(&plain), simulate(&trailed));
    assert_eq!(without.particles, with.particles);
    assert!(without.trail_points.is_empty());
    assert_eq!(trails(&with).len(), 40);
    assert_eq!(with.trail_points, simulate(&trailed).trail_points);
}

#[test]
fn the_same_seed_draws_the_same_trails_in_play_and_in_the_preview() {
    use crate::{Engine, Limits};
    use rot_scene::{component_scene::ObjectNode, Scene, Session, Transform};
    let system = ParticleSystem {
        emission_rate: 20.0,
        play_on_start: true,
        start_speed: [1.0, 3.0],
        shape: ParticleShape::Cone {
            angle_degrees: 30.0,
            radius: 0.2,
        },
        spin: [-90.0, 90.0],
        random_spin_direction: true,
        sheet_columns: 2,
        sheet_mode: SheetMode::Random,
        ..streak()
    };
    let component = ComponentInstance {
        id: "sparks".into(),
        enabled: true,
        kind: Component::ParticleSystem(system),
    };
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("trails")).unwrap()).unwrap();
    scene.objects.push(ObjectNode {
        id: "emitter".into(),
        name: "Emitter".into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: vec![component.clone()],
    });
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut preview = ParticlePreview::new(&[component]).unwrap();
    // The preview's first advance is the game's reset frame.
    let contents = |frame: Option<&Arc<ParticleFrame>>| {
        frame.map(|frame| {
            (
                frame.particles.clone(),
                frame.looks.clone(),
                frame.trail_points.clone(),
            )
        })
    };
    let mut shown = preview.advance(glam::DMat4::IDENTITY, None, 0.0);
    let mut trailed = 0;
    for tick in 0..90 {
        let game = contents(runtime.draw_frame().particles());
        assert_eq!(game, contents(shown.as_ref()), "tick {tick}");
        trailed += game.map_or(0, |(_, _, points)| points.len());
        engine.step(&mut runtime).unwrap();
        shown = preview.advance(glam::DMat4::IDENTITY, None, TICK);
    }
    assert!(trailed > 0);
}
