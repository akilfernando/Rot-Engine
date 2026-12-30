//! Noise and sub emitters: how they move and spawn particles, that runs
//! repeat, and that Play and the Scene view preview agree.
use super::*;
use crate::{Engine, Limits, Runtime, ScriptLogLevel};
use rot_scene::{
    component_scene::ObjectNode,
    particles::{ParticleCollision, ParticleNoise, SubEmitter},
    ColliderRole, ColliderShape, Scene, Session, Transform,
};

const TICK: f64 = 1.0 / 60.0;

fn object(id: &str, at: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform {
            translation: at,
            ..Default::default()
        },
        components,
    }
}

fn system(id: &str, system: ParticleSystem) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::ParticleSystem(system),
    }
}

fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("noise-sub")).unwrap()).unwrap();
    scene.objects = objects;
    scene
}

/// Slow smoke rising from a small sphere, with or without noise.
fn smoke(noise: Option<ParticleNoise>) -> ParticleSystem {
    ParticleSystem {
        emission_rate: 30.0,
        start_speed: [0.5, 1.0],
        start_lifetime: [2.0, 3.0],
        shape: ParticleShape::Sphere { radius: 0.3 },
        force: [0.0, 0.5, 0.0],
        noise,
        ..Default::default()
    }
}

fn curling() -> Option<ParticleNoise> {
    Some(ParticleNoise {
        strength: 2.0,
        frequency: 0.8,
        scroll_speed: 0.5,
    })
}

/// Every particle drawn on each of `ticks` ticks of Play.
fn played(scene: &ComponentScene, ticks: usize) -> Vec<Vec<DrawParticle>> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            drawn(&runtime)
        })
        .collect()
}

fn drawn(runtime: &Runtime) -> Vec<DrawParticle> {
    runtime
        .draw_frame()
        .particles()
        .map(|frame| frame.particles.clone())
        .unwrap_or_default()
}

#[test]
fn noise_of_strength_zero_is_no_noise() {
    let still = ParticleNoise {
        strength: 0.0,
        ..curling().unwrap()
    };
    let without = played(
        &scene(vec![object("a", [0.0; 3], vec![system("s", smoke(None))])]),
        120,
    );
    let zero = played(
        &scene(vec![object(
            "a",
            [0.0; 3],
            vec![system("s", smoke(Some(still)))],
        )]),
        120,
    );
    assert_eq!(without, zero);
    let with = played(
        &scene(vec![object(
            "a",
            [0.0; 3],
            vec![system("s", smoke(curling()))],
        )]),
        120,
    );
    // Noise moves particles but leaves both random streams alone: the
    // same particles are emitted, only where they go differs.
    assert_eq!(with[0].len(), without[0].len());
    assert!(with.iter().zip(&without).all(|(a, b)| a.len() == b.len()));
    assert_ne!(with[119], without[119]);
    for (moved, plain) in with[119].iter().zip(&without[119]) {
        assert_eq!((moved.size, moved.color), (plain.size, plain.color));
    }
}

#[test]
fn noise_moves_particles_at_about_its_strength_and_leaves_velocity_alone() {
    // At rest without noise, a particle stays put; with noise it drifts,
    // and its velocity, the source of its next step, is never changed.
    let resting = ParticleSystem {
        emission_rate: 0.0,
        bursts: vec![rot_scene::particles::Burst {
            time: 0.0,
            count: 200,
        }],
        start_speed: [0.0; 2],
        start_lifetime: [60.0; 2],
        shape: ParticleShape::Box { size: [20.0; 3] },
        simulation_space: SimulationSpace::World,
        noise: Some(ParticleNoise {
            strength: 3.0,
            frequency: 0.5,
            scroll_speed: 0.0,
        }),
        ..Default::default()
    };
    let mut emitter = Emitter::new("drift", 0, &resting);
    emitter.emit(200, usize::MAX, Mat4::IDENTITY);
    let start: Vec<Vec3> = emitter.particles.iter().map(|p| p.position).collect();
    for _ in 0..60 {
        emitter.integrate(TICK, Vec3::ZERO, Mat4::IDENTITY, None);
    }
    assert!(emitter.particles.iter().all(|p| p.velocity == Vec3::ZERO));
    let travelled: f32 = emitter
        .particles
        .iter()
        .zip(&start)
        .map(|(particle, start)| particle.position.distance(*start))
        .sum::<f32>()
        / 200.0;
    // One second at strength 3: the field curves, so a little under 3.
    assert!((1.0..4.0).contains(&travelled), "{travelled}");
}

#[test]
fn a_noise_run_replays_exactly_and_matches_the_preview() {
    let component = system("smoke", smoke(curling()));
    let scene = scene(vec![object("a", [0.0; 3], vec![component.clone()])]);
    let first = played(&scene, 150);
    assert_eq!(first, played(&scene, 150), "the same seed replays the same");

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut preview = ParticlePreview::new(&[component]).unwrap();
    let shown = |frame: Option<Arc<ParticleFrame>>| {
        frame
            .map(|frame| frame.particles.clone())
            .unwrap_or_default()
    };
    // The preview's first advance is the game's reset frame.
    let mut previewed = vec![shown(preview.advance(glam::DMat4::IDENTITY, None, 0.0))];
    assert_eq!(previewed[0], drawn(&runtime));
    for tick in 0..150 {
        engine.step(&mut runtime).unwrap();
        previewed.push(shown(preview.advance(glam::DMat4::IDENTITY, None, TICK)));
        assert_eq!(previewed[tick + 1], drawn(&runtime), "tick {tick}");
    }
    // Restart starts the field's clock again, so the preview repeats.
    preview.restart();
    assert_eq!(
        shown(preview.advance(glam::DMat4::IDENTITY, None, 0.0)),
        previewed[0]
    );
    for (tick, expected) in previewed.iter().enumerate().skip(1) {
        let again = shown(preview.advance(glam::DMat4::IDENTITY, None, TICK));
        assert_eq!(&again, expected, "tick {tick} after Restart");
    }
}

/// A rocket rising from the origin for half a second, whose particle
/// bursts into `count` sparks on an object far away.
fn rocket_scene(count: u32, trigger: SubEmitterTrigger) -> ComponentScene {
    let rocket = ParticleSystem {
        emission_rate: 0.0,
        bursts: vec![rot_scene::particles::Burst {
            time: 0.0,
            count: 1,
        }],
        looping: false,
        start_speed: [4.0; 2],
        start_lifetime: [0.5; 2],
        shape: ParticleShape::Cone {
            angle_degrees: 0.0,
            radius: 0.0,
        },
        simulation_space: SimulationSpace::World,
        sub_emitters: vec![SubEmitter {
            trigger,
            target: "sparks".into(),
            count,
        }],
        ..Default::default()
    };
    let sparks = ParticleSystem {
        emission_rate: 0.0,
        play_on_start: false,
        start_speed: [0.0; 2],
        start_lifetime: [2.0; 2],
        shape: ParticleShape::Box { size: [0.0; 3] },
        simulation_space: SimulationSpace::World,
        max_particles: 10_000,
        ..Default::default()
    };
    let mut rocket_object = object("rocket", [0.0; 3], vec![system("rocket-system", rocket)]);
    // Point the cone's +Z up.
    rocket_object.transform.rotation = [-std::f32::consts::FRAC_PI_2, 0.0, 0.0];
    scene(vec![
        rocket_object,
        object(
            "sparks",
            [9.0, 9.0, 9.0],
            vec![system("sparks-system", sparks)],
        ),
    ])
}

#[test]
fn a_death_emits_count_particles_where_the_particle_died_in_play() {
    let scene = rocket_scene(7, SubEmitterTrigger::Death);
    let frames = played(&scene, 60);
    let last_rocket = frames
        .iter()
        .rposition(|frame| frame.len() == 1)
        .expect("the rocket flies");
    let died_at = Vec3::from_array(frames[last_rocket][0].position);
    assert!(died_at.y > 1.5, "it rose: {died_at}");
    // The tick after the rocket's last frame, the sparks are where it was.
    let burst = &frames[last_rocket + 1];
    assert_eq!(burst.len(), 7);
    for spark in burst {
        let at = Vec3::from_array(spark.position);
        assert!(at.distance(died_at) < 1e-4, "{at} against {died_at}");
    }
    // The burst outlives the rocket by its own lifetime, then ends.
    assert_eq!(frames[last_rocket + 30].len(), 7);
    assert!(frames.iter().all(|frame| frame.len() <= 7));
}

#[test]
fn the_preview_bursts_the_same_as_play() {
    let scene = rocket_scene(7, SubEmitterTrigger::Death);
    let frames = played(&scene, 60);
    let mut preview = ParticlePreview::for_object(&scene, 0, |_| true).unwrap();
    assert_eq!(
        preview.objects(),
        [0, 1],
        "the rocket and the object it targets"
    );
    assert!(preview.matches_object(&scene, 0, |_| true));
    let worlds = scene.world_matrices().unwrap();
    let poses: Vec<glam::DMat4> = preview.objects().iter().map(|&i| worlds[i]).collect();
    preview.advance_objects(&poses, None, 0.0, None, None);
    for (tick, expected) in frames.iter().enumerate() {
        let frame = preview.advance_objects(&poses, None, TICK, None, None);
        let shown = frame
            .map(|frame| frame.particles.clone())
            .unwrap_or_default();
        assert_eq!(&shown, expected, "tick {tick}");
    }
    assert!(frames.iter().any(|frame| frame.len() == 7));
    // Changing the target rebuilds the preview.
    let mut changed = scene.clone();
    let Component::ParticleSystem(sparks) = &mut changed.objects[1].components[0].kind else {
        panic!("sparks");
    };
    sparks.start_size = [2.0; 2];
    assert!(!preview.matches_object(&changed, 0, |_| true));
}

#[test]
fn a_hit_fires_a_collision_sub_emitter_in_play() {
    let mut scene = rocket_scene(3, SubEmitterTrigger::Collision);
    let Component::ParticleSystem(rocket) = &mut scene.objects[0].components[0].kind else {
        panic!("rocket");
    };
    // Dropped instead: it falls two units onto a floor and stays.
    rocket.start_speed = [0.0; 2];
    rocket.start_lifetime = [5.0; 2];
    rocket.gravity_modifier = 1.0;
    rocket.collision = Some(ParticleCollision {
        bounce: 0.0,
        lifetime_loss: 0.0,
        radius_scale: 0.0,
    });
    scene.objects[0].transform.translation = [0.0, 2.0, 0.0];
    let mut floor = object(
        "floor",
        [0.0, -0.5, 0.0],
        vec![ComponentInstance {
            id: "floor-collider".into(),
            enabled: true,
            kind: Component::Collider {
                role: ColliderRole::Blocker,
                offset: [0.0; 3],
                shape: ColliderShape::Box {
                    half_extents: [5.0, 0.5, 5.0],
                },
                friction: 0.5,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        }],
    );
    floor.name = "Floor".into();
    scene.objects.push(floor);
    let frames = played(&scene, 90);
    let first = frames
        .iter()
        .position(|frame| frame.len() > 1)
        .expect("the hit fires");
    assert_eq!(frames[first].len(), 4, "the particle and 3 sparks");
    for spark in &frames[first][1..] {
        assert!(spark.position[1].abs() < 0.01, "on the floor: {spark:?}");
    }
    // Resting on the floor it hits again each tick; every hit fires.
    assert!(frames[89].len() > 4);
}

#[test]
fn sub_emitter_events_are_capped_per_tick_with_one_warning() {
    let mut scene = rocket_scene(1, SubEmitterTrigger::Death);
    let Component::ParticleSystem(rocket) = &mut scene.objects[0].components[0].kind else {
        panic!("rocket");
    };
    rocket.bursts[0].count = 5_000;
    rocket.max_particles = 5_000;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let warnings = |runtime: &Runtime| {
        runtime
            .script_logs()
            .iter()
            .filter(|log| log.level == ScriptLogLevel::Warning)
            .map(|log| log.message.clone())
            .collect::<Vec<_>>()
    };
    let mut seen = Vec::new();
    let mut most = 0;
    for _ in 0..40 {
        engine.step(&mut runtime).unwrap();
        seen.extend(warnings(&runtime));
        let frame = drawn(&runtime);
        most = most.max(frame.len());
        if frame.len() < 5_000 && !frame.is_empty() {
            assert_eq!(frame.len(), sub_emitters::MAX_SUB_EMITTER_EVENTS);
        }
    }
    assert_eq!(most, 5_000);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains("4096"), "{seen:?}");
}

#[test]
#[ignore = "release benchmark for 10,000 particles with noise"]
fn bench_10k_noise_particles() {
    let scene = scene(vec![object(
        "a",
        [0.0; 3],
        vec![system(
            "smoke",
            ParticleSystem {
                max_particles: 10_000,
                emission_rate: 0.0,
                bursts: vec![rot_scene::particles::Burst {
                    time: 0.0,
                    count: 10_000,
                }],
                start_lifetime: [60.0; 2],
                start_speed: [0.5, 1.0],
                shape: ParticleShape::Sphere { radius: 5.0 },
                noise: curling(),
                ..Default::default()
            },
        )],
    )]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..20 {
        engine.step(&mut runtime).unwrap();
    }
    let mut times = [0; 200];
    for sample in &mut times {
        let before = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        *sample = before.elapsed().as_nanos();
    }
    assert_eq!(drawn(&runtime).len(), 10_000);
    times.sort_unstable();
    eprintln!(
        "10,000 particles with noise + extraction: p50 {:.3} ms, p95 {:.3} ms",
        times[times.len() / 2] as f64 / 1e6,
        times[times.len() * 95 / 100] as f64 / 1e6,
    );
}

#[test]
#[ignore = "release benchmark for a tick of sub emitter events at the cap"]
fn bench_sub_emitter_burst_at_the_cap() {
    let mut scene = rocket_scene(10, SubEmitterTrigger::Death);
    let Component::ParticleSystem(rocket) = &mut scene.objects[0].components[0].kind else {
        panic!("rocket");
    };
    rocket.bursts[0].count = sub_emitters::MAX_SUB_EMITTER_EVENTS as u32;
    rocket.max_particles = sub_emitters::MAX_SUB_EMITTER_EVENTS as u32;
    rocket.looping = true;
    rocket.duration = 0.5;
    let Component::ParticleSystem(sparks) = &mut scene.objects[1].components[0].kind else {
        panic!("sparks");
    };
    sparks.max_particles = 1_000_000;
    sparks.start_lifetime = [0.1; 2];
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut burst_ticks = Vec::new();
    let mut previous = drawn(&runtime).len();
    for _ in 0..300 {
        let before = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        let elapsed = before.elapsed().as_nanos();
        // The ticks where every rocket died and burst at once.
        let now = drawn(&runtime).len();
        if now >= previous + 40_000 {
            burst_ticks.push(elapsed);
        }
        previous = now;
    }
    assert!(!burst_ticks.is_empty());
    burst_ticks.sort_unstable();
    eprintln!(
        "4,096 sub emitter events (40,960 particles) in one tick, {} bursts: p50 {:.3} ms, max {:.3} ms",
        burst_ticks.len(),
        burst_ticks[burst_ticks.len() / 2] as f64 / 1e6,
        burst_ticks[burst_ticks.len() - 1] as f64 / 1e6,
    );
}
