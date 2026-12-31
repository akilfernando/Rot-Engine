//! Simulate on GPU without a graphics device: what the game counts, what it
//! tells the renderer and what it says in the Console.
use super::super::*;
use crate::{Engine, Limits, Runtime, ScriptLogLevel};
use rot_scene::{
    component_scene::ObjectNode,
    particles::{gpu_rule, ParticleTrail, SubEmitter},
    Scene, Session, Transform,
};

fn object(id: &str, system: ParticleSystem) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: vec![ComponentInstance {
            id: format!("{id}-system"),
            enabled: true,
            kind: Component::ParticleSystem(system),
        }],
    }
}

fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("gpu")).unwrap()).unwrap();
    scene.objects = objects;
    scene
}

fn on_gpu() -> ParticleSystem {
    ParticleSystem {
        simulate_on_gpu: true,
        ..Default::default()
    }
}

fn warnings(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .filter(|log| log.level == ScriptLogLevel::Warning)
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn play_names_each_left_out_setting_once() {
    let mut off = object("Mist", on_gpu());
    off.enabled = false;
    if let Component::ParticleSystem(mist) = &mut off.components[0].kind {
        mist.trail = Some(ParticleTrail::default());
    }
    let scene = scene(vec![
        object(
            "Snow",
            ParticleSystem {
                collision: Some(Default::default()),
                ..on_gpu()
            },
        ),
        object(
            "Rocket",
            ParticleSystem {
                sub_emitters: vec![SubEmitter {
                    trigger: SubEmitterTrigger::Death,
                    target: "Snow".into(),
                    count: 2,
                }],
                ..Default::default()
            },
        ),
        off,
    ]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = warnings(&runtime);
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        seen.extend(warnings(&runtime));
    }
    assert_eq!(
        seen,
        [
            "Snow: Simulate on GPU leaves out Collision.",
            "Rocket: Sub Emitters cannot fire Snow, which simulates on the GPU.",
        ]
    );
}

/// Plays `scene` and returns the frame after each of `ticks`.
fn play(scene: &ComponentScene, ticks: usize) -> Vec<Option<Arc<ParticleFrame>>> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            runtime.draw_frame().particles().cloned()
        })
        .collect()
}

/// The numbers of a system that Simulates on GPU as the game counts them.
fn held(frame: &Option<Arc<ParticleFrame>>) -> u32 {
    (frame.iter().flat_map(|frame| &frame.gpu))
        .map(|system| system.held())
        .sum()
}

fn moving() -> ParticleSystem {
    ParticleSystem {
        emission_rate: 90.0,
        start_lifetime: [0.5, 0.5],
        bursts: vec![rot_scene::particles::Burst {
            time: 0.25,
            count: 40,
        }],
        ..Default::default()
    }
}

/// The game counts the same particles whichever way they move.
#[test]
fn as_many_are_alive_as_on_the_cpu() {
    let gpu = play(
        &scene(vec![object(
            "Snow",
            ParticleSystem {
                simulate_on_gpu: true,
                ..moving()
            },
        )]),
        300,
    );
    let cpu = play(&scene(vec![object("Snow", moving())]), 300);
    for (tick, (gpu, cpu)) in gpu.iter().zip(&cpu).enumerate() {
        let cpu = cpu.as_ref().map_or(0, |frame| frame.particles.len());
        assert_eq!(held(gpu) as usize, cpu, "tick {tick}");
        let gpu = gpu.as_ref().expect("a frame");
        assert!(gpu.particles.is_empty() && gpu.systems.is_empty());
    }
    // Two runs write down the same steps, and so the same particles.
    let again = play(
        &scene(vec![object(
            "Snow",
            ParticleSystem {
                simulate_on_gpu: true,
                ..moving()
            },
        )]),
        300,
    );
    let last = |frames: &[Option<Arc<ParticleFrame>>]| {
        gpu_rule::particles(&frames.last().unwrap().as_ref().unwrap().gpu[0])
    };
    assert_eq!(last(&gpu), last(&again));
}

/// Turning the switch on for one system changes nothing about another.
#[test]
fn a_cpu_system_draws_the_same_beside_one_on_the_gpu() {
    let alone = play(&scene(vec![object("Fire", moving())]), 60);
    let beside = play(
        &scene(vec![
            object("Fire", moving()),
            object(
                "Snow",
                ParticleSystem {
                    simulate_on_gpu: true,
                    ..moving()
                },
            ),
        ]),
        60,
    );
    for (alone, beside) in alone.iter().zip(&beside) {
        assert_eq!(
            alone.as_ref().unwrap().particles,
            beside.as_ref().unwrap().particles
        );
    }
}

/// The rule moves a particle as the CPU path does: the same one, set down on
/// both sides, stays with itself for ten seconds.
#[test]
fn the_rule_moves_a_particle_as_the_cpu_does() {
    let pose = Mat4::from_scale_rotation_translation(
        Vec3::new(1.5, 1.0, 0.75),
        glam::Quat::from_euler(glam::EulerRot::XYZ, 0.4, 1.1, -0.3),
        Vec3::new(3.0, 1.0, -2.0),
    );
    let gravity = Vec3::new(0.0, -9.81, 0.0);
    let zone = rot_scene::wind_zone::WindZone {
        strength: 1.0,
        ..Default::default()
    };
    let air = WindField::new(
        Default::default(),
        zone.placed(&DMat4::IDENTITY, 0.0).into_iter().collect(),
        0.0,
    );
    let plain = ParticleSystem {
        start_lifetime: [20.0, 20.0],
        ..on_gpu()
    };
    let noise = Some(rot_scene::particles::ParticleNoise::default());
    for (name, settings) in [
        ("plain", plain.clone()),
        (
            "drag",
            ParticleSystem {
                drag: 0.7,
                ..plain.clone()
            },
        ),
        (
            "noise",
            ParticleSystem {
                noise,
                drag: 0.5,
                ..plain.clone()
            },
        ),
        (
            "wind",
            ParticleSystem {
                wind: 0.5,
                drag: 0.5,
                ..plain.clone()
            },
        ),
        ("undragged wind", ParticleSystem { wind: 0.5, ..plain }),
    ] {
        for space in [SimulationSpace::Local, SimulationSpace::World] {
            let settings = ParticleSystem {
                simulation_space: space,
                gravity_modifier: 0.2,
                force: [0.1, 0.0, 0.2],
                ..settings.clone()
            };
            let mut gpu = Emitter::new("one", 0, &settings);
            gpu.gpu.as_mut().unwrap().begin();
            assert_eq!(gpu.emit(1, 1, pose), 1);
            let frame = |emitter: &Emitter| {
                let mut frame = ParticleFrame::default();
                emitter.extract(pose, &mut frame);
                gpu_rule::particles(&frame.gpu[0])[0]
            };
            let begun = frame(&gpu);
            let mut cpu = Emitter::new(
                "one",
                0,
                &ParticleSystem {
                    simulate_on_gpu: false,
                    ..settings
                },
            );
            cpu.particles.push(Particle {
                position: begun.position,
                velocity: begun.velocity,
                age: 0.0,
                lifetime: begun.lifetime,
                size: begun.size,
                frame: 0,
                rotation: begun.rotation,
                spin: begun.spin,
                trail: trails::NONE,
            });
            for tick in 0..600 {
                gpu.gpu.as_mut().unwrap().begin();
                for emitter in [&mut gpu, &mut cpu] {
                    let wind = Some(&air);
                    emitter.integrate_recording(
                        1.0 / 60.0,
                        (gravity, wind),
                        pose,
                        None,
                        None,
                        None,
                    );
                }
                let (gpu, cpu) = (frame(&gpu), &cpu.particles[0]);
                let far = (gpu.position - cpu.position).length();
                assert!(
                    far <= 1e-3 * (1.0 + cpu.position.length()),
                    "{name} {space:?} tick {tick}: {far}"
                );
            }
        }
    }
}

#[test]
fn stop_clear_restart_and_a_switch_in_play_follow_the_cpu_rules() {
    let commands = |action| {
        [Command {
            id: "Snow-system".into(),
            action,
        }]
    };
    let mut system = ParticleSystem {
        simulate_on_gpu: true,
        play_on_start: false,
        ..moving()
    };
    let pose = Arc::new(vec![DMat4::IDENTITY]);
    let mut game = Arc::new(scene(vec![object("Snow", system.clone())]));
    let hierarchy = ObjectHierarchy::build(&game.objects).unwrap();
    let mut runtime = ParticleRuntime::new(&game, &hierarchy);
    let advance = |runtime: &mut ParticleRuntime,
                   game: &Arc<ComponentScene>,
                   dt: f64,
                   commands: &[Command]| {
        runtime.advance(game, &hierarchy, &pose, dt, commands, None, None, &[])
    };
    let tick = 1.0 / 60.0;
    // A script's Emit with no time passing, as at the start.
    let emitted = held(&advance(
        &mut runtime,
        &game,
        0.0,
        &commands(Action::Emit(5)),
    ));
    assert_eq!(emitted, 5);
    advance(&mut runtime, &game, tick, &commands(Action::Play));
    for _ in 0..20 {
        advance(&mut runtime, &game, tick, &[]);
    }
    let paused = advance(&mut runtime, &game, 0.0, &[]);
    let again = advance(&mut runtime, &game, 0.0, &[]);
    assert_eq!(
        paused.as_ref().unwrap().gpu[0].steps.range(),
        again.as_ref().unwrap().gpu[0].steps.range(),
        "a pause writes down no step"
    );
    // Stop lets what lives live on.
    let stopped = held(&advance(&mut runtime, &game, tick, &commands(Action::Stop)));
    assert!(stopped > 0);
    assert_eq!(held(&advance(&mut runtime, &game, tick, &[])), stopped);
    assert!(advance(&mut runtime, &game, tick, &commands(Action::Clear)).is_none());
    let frame = advance(&mut runtime, &game, tick, &commands(Action::Restart));
    assert!(held(&frame) > 0);
    // An edit in Play keeps the particles; another space drops them.
    let before = held(&frame);
    system.start_color = [1.0, 0.0, 0.0, 1.0];
    game = Arc::new(scene(vec![object("Snow", system.clone())]));
    assert!(held(&advance(&mut runtime, &game, 0.0, &[])) >= before);
    let run = Arc::downgrade(&runtime.frame.as_ref().unwrap().gpu[0].run);
    drop((frame, paused, again));
    system.simulation_space = SimulationSpace::World;
    game = Arc::new(scene(vec![object("Snow", system.clone())]));
    assert_eq!(held(&advance(&mut runtime, &game, 0.0, &[])), 0);
    system.simulate_on_gpu = false;
    game = Arc::new(scene(vec![object("Snow", system.clone())]));
    let frame = advance(&mut runtime, &game, tick, &[]);
    assert!(frame.is_none_or(|frame| frame.gpu.is_empty()));
    assert_eq!(run.strong_count(), 0, "the renderer may let them go");
}

#[test]
fn a_scene_holds_two_million_and_says_so_once() {
    let snow = |id: &str| {
        object(
            id,
            ParticleSystem {
                simulate_on_gpu: true,
                max_particles: 1_000_000,
                emission_rate: 0.0,
                start_lifetime: [5.0, 5.0],
                bursts: vec![rot_scene::particles::Burst {
                    time: 0.0,
                    count: 1_000_000,
                }],
                ..Default::default()
            },
        )
    };
    let scene = scene(vec![snow("a"), snow("b"), snow("c"), object("d", moving())]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = warnings(&runtime);
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        seen.extend(warnings(&runtime));
    }
    let frame = runtime.draw_frame().particles().cloned();
    assert_eq!(held(&frame), 2_000_000);
    assert!(!frame.unwrap().particles.is_empty(), "the CPU has its own");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains("2000000"), "{seen:?}");
}

#[test]
fn a_preview_restarts_with_the_same_particles() {
    let snow = ParticleSystem {
        simulate_on_gpu: true,
        ..moving()
    };
    let components = object("Snow", snow).components;
    let mut preview = ParticlePreview::new(&components).unwrap();
    let run = |preview: &mut ParticlePreview| {
        let mut last = None;
        for _ in 0..40 {
            last = preview.advance(DMat4::IDENTITY, None, 1.0 / 60.0);
        }
        gpu_rule::particles(&last.unwrap().gpu[0])
    };
    let first = run(&mut preview);
    assert!(!first.is_empty() && preview.active());
    preview.restart();
    assert_eq!(run(&mut preview), first);
}

/// What the CPU spends on one tick of 100,000 and 1,000,000 particles, moved
/// here and only counted here. The drawing is `gpu_particle_cost_timing` in
/// rot-render.
#[test]
#[ignore = "release benchmark for a tick of 100,000 and 1,000,000 particles both ways"]
fn gpu_particle_tick_timing() {
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    eprintln!("load {}", load.trim());
    for count in [100_000_u32, 1_000_000] {
        for simulate_on_gpu in [false, true] {
            let system = ParticleSystem {
                simulate_on_gpu,
                max_particles: count,
                emission_rate: count as f32 / 10.0,
                start_lifetime: [10.0, 10.0],
                bursts: vec![rot_scene::particles::Burst { time: 0.0, count }],
                ..Default::default()
            };
            let mut preview = ParticlePreview::new(&object("a", system).components).unwrap();
            let mut times = Vec::new();
            let mut live = 0;
            for tick in 0..90 {
                let start = std::time::Instant::now();
                let frame = preview.advance(DMat4::IDENTITY, None, 1.0 / 60.0);
                if tick >= 30 {
                    times.push(start.elapsed().as_secs_f64() * 1e3);
                }
                live = held(&frame) as usize + frame.map_or(0, |frame| frame.particles.len());
            }
            times.sort_by(f64::total_cmp);
            eprintln!(
                "{live:>9} particles, on the GPU {simulate_on_gpu}: {:.4} ms a tick",
                times[times.len() / 2]
            );
        }
    }
}

/// The editor may let go of a frame at any moment, so also after the game
/// has emptied its spare frames and before it looks for one.
#[test]
fn a_frame_let_go_of_late_is_used_empty() {
    let system = ParticleSystem {
        simulate_on_gpu: true,
        ..moving()
    };
    let game = Arc::new(scene(vec![object("Snow", system)]));
    let hierarchy = ObjectHierarchy::build(&game.objects).unwrap();
    let mut runtime = ParticleRuntime::new(&game, &hierarchy);
    let pose = Arc::new(vec![DMat4::IDENTITY]);
    let shown = runtime.advance(&game, &hierarchy, &pose, 0.1, &[], None, None, &[]);
    assert!(held(&shown) > 0);
    runtime.drop_frame();
    drop(shown);
    let mut transient = None;
    let spare = spare_frame(&mut runtime.frames, &mut transient);
    assert!(spare.gpu.is_empty(), "or the system draws twice");
}
