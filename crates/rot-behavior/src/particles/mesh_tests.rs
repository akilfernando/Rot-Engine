//! Render As Mesh: the same numbers as billboards, tumbling that repeats,
//! identities that are never reused, and the scene's limit.
use super::*;
use crate::{Engine, Limits};
use rot_scene::{
    component_scene::{ComponentInstance, Geometry, ObjectNode},
    particles::{
        Burst, DrawMeshParticle, ParticleCollision, ParticleMesh, ParticleTrail, SubEmitter,
    },
    ColliderRole, ColliderShape, Scene, Session, Transform,
};

const TICK: f64 = 1.0 / 60.0;

/// Rubble that uses every random stream a system has.
fn rubble() -> ParticleSystem {
    ParticleSystem {
        max_particles: 60,
        gravity_modifier: 1.0,
        simulation_space: SimulationSpace::World,
        start_lifetime: [0.5, 1.5],
        start_speed: [1.0, 4.0],
        start_size: [0.2, 0.6],
        emission_rate: 40.0,
        spin: [90.0, 360.0],
        random_spin_direction: true,
        shape: ParticleShape::Sphere { radius: 0.5 },
        mesh: Some(ParticleMesh::default()),
        ..Default::default()
    }
}

fn scene_of(systems: &[(&str, ParticleSystem)]) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("rubble")).unwrap()).unwrap();
    for (id, system) in systems {
        scene.objects.push(object(
            id,
            [0.0, 3.0, 0.0],
            Component::ParticleSystem(system.clone()),
        ));
    }
    scene
}

fn object(id: &str, translation: [f32; 3], kind: Component) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform {
            translation,
            ..Default::default()
        },
        components: vec![ComponentInstance {
            id: format!("{id}-part"),
            enabled: true,
            kind,
        }],
    }
}

fn floor() -> ObjectNode {
    object(
        "floor",
        [0.0, -0.5, 0.0],
        Component::Collider {
            role: ColliderRole::Blocker,
            offset: [0.0; 3],
            shape: ColliderShape::Box {
                half_extents: [20.0, 0.5, 20.0],
            },
            friction: 0.5,
            bounciness: 0.0,
            one_way: None,
            material: None,
        },
    )
}

/// Runs a scene and gives each tick's frame, or an empty one, and every
/// Console line about the mesh limit.
fn play(scene: &ComponentScene, ticks: usize) -> (Vec<Arc<ParticleFrame>>, Vec<String>) {
    let session = crate::SceneSession::new(Vec::new(), scene.id.clone());
    play_session(scene, ticks, session)
}

fn play_session(
    scene: &ComponentScene,
    ticks: usize,
    session: crate::SceneSession,
) -> (Vec<Arc<ParticleFrame>>, Vec<String>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    let mut lines = Vec::new();
    let mut listen = |runtime: &mut crate::Runtime| {
        lines.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message)
                .filter(|line| line.contains("draw as meshes")),
        );
    };
    listen(&mut runtime);
    let frames = (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            listen(&mut runtime);
            runtime
                .draw_frame()
                .particles()
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    assert!(runtime.flush_saves().is_empty());
    (frames, lines)
}

#[test]
fn a_mesh_system_draws_the_numbers_its_billboards_would() {
    let meshes = rubble();
    let billboards = ParticleSystem {
        mesh: None,
        ..rubble()
    };
    let (drawn, _) = play(&scene_of(&[("rocks", meshes)]), 150);
    let (flat, _) = play(&scene_of(&[("rocks", billboards)]), 150);
    for (tick, (drawn, flat)) in drawn.iter().zip(&flat).enumerate() {
        assert!(drawn.particles.is_empty() && drawn.systems.is_empty());
        assert!(flat.meshes.is_empty() && flat.mesh_systems.is_empty());
        assert_eq!(drawn.meshes.len(), flat.particles.len(), "tick {tick}");
        for (mesh, billboard) in drawn.meshes.iter().zip(&flat.particles) {
            assert_eq!(
                (mesh.position, mesh.size, mesh.color),
                (billboard.position, billboard.size, billboard.color),
                "tick {tick}"
            );
        }
    }
    assert!(drawn[149].meshes.len() > 20);
    let system = &drawn[149].mesh_systems[0];
    assert_eq!(system.owner_id.as_deref(), Some("rocks"));
    assert_eq!(&*system.component_id, "rocks-part");
    assert_eq!((system.start, system.count), (0, drawn[149].meshes.len()));
}

#[test]
fn two_runs_and_the_preview_tumble_the_same_tick_by_tick() {
    let mut scene = scene_of(&[(
        "rocks",
        ParticleSystem {
            collision: Some(ParticleCollision {
                bounce: 0.4,
                lifetime_loss: 0.1,
                radius_scale: 1.0,
            }),
            ..rubble()
        },
    )]);
    scene.objects.push(floor());
    let (first, _) = play(&scene, 150);
    let (second, _) = play(&scene, 150);
    let colliders = PreviewColliders::build(&scene, &crate::CollisionMeshes::default()).unwrap();
    let mut preview = ParticlePreview::for_object(&scene, 0, |_| true).unwrap();
    let pose = DMat4::from_translation(glam::DVec3::new(0.0, 3.0, 0.0));
    for _ in 0..2 {
        // Restart plays the very same tumble again.
        preview.restart();
        preview.advance_objects(&[pose], None, 0.0, Some(&colliders), None);
        for (tick, (first, second)) in first.iter().zip(&second).enumerate() {
            assert_eq!(first.meshes, second.meshes, "tick {tick}");
            let shown = preview.advance_objects(&[pose], None, TICK, Some(&colliders), None);
            let shown = shown.map(|frame| frame.meshes.clone()).unwrap_or_default();
            assert_eq!(first.meshes, shown, "tick {tick}");
        }
    }
    // They landed on the floor and turned while they flew.
    let last = &first[149].meshes;
    assert!(last.iter().all(|rock| rock.position[1] > 0.0));
    assert!(last.iter().any(|rock| rock.position[1] < 0.5));
}

#[test]
fn each_particle_keeps_its_number_and_axis_and_no_number_is_used_twice() {
    let (frames, _) = play(&scene_of(&[("rocks", rubble())]), 300);
    let mut seen = std::collections::BTreeMap::<u32, (usize, DrawMeshParticle)>::new();
    let mut turned = 0;
    for (tick, frame) in frames.iter().enumerate() {
        let mut last = None;
        for rock in &frame.meshes {
            assert!(last < Some(rock.id), "in order and different in a frame");
            last = Some(rock.id);
            if let Some((when, before)) = seen.insert(rock.id, (tick, *rock)) {
                assert_eq!(when + 1, tick, "{} left and came back", rock.id);
                let step = glam::Vec3::from_array(rock.position)
                    .distance(glam::Vec3::from_array(before.position));
                assert!(step < 0.4, "{} jumped {step}", rock.id);
                // 90 to 360 degrees a second is 1.5 to 6 degrees a tick.
                let degrees = glam::Quat::from_array(rock.rotation)
                    .angle_between(glam::Quat::from_array(before.rotation))
                    .to_degrees();
                assert!((1.4..6.1).contains(&degrees), "{degrees}");
                turned += 1;
            }
        }
    }
    assert!(turned > 1_000 && seen.len() > 150);
}

#[test]
fn tumbling_starts_every_which_way_and_off_stands_as_modelled() {
    let burst = |mesh: ParticleMesh, spin: f32| ParticleSystem {
        emission_rate: 0.0,
        max_particles: 400,
        bursts: vec![Burst {
            time: 0.0,
            count: 400,
        }],
        spin: [spin; 2],
        mesh: Some(mesh),
        ..Default::default()
    };
    let (frames, _) = play(
        &scene_of(&[("rocks", burst(ParticleMesh::default(), 0.0))]),
        3,
    );
    let ups: Vec<Vec3> = frames[0]
        .meshes
        .iter()
        .map(|rock| glam::Quat::from_array(rock.rotation) * Vec3::Y)
        .collect();
    assert_eq!(ups.len(), 400);
    let mean = ups.iter().sum::<Vec3>() / 400.0;
    assert!(mean.length() < 0.15, "leans one way: {mean}");
    // Without Spin the start turn holds.
    for (first, last) in frames[0].meshes.iter().zip(&frames[2].meshes) {
        assert_eq!(first.rotation, last.rotation);
    }

    let upright = ParticleMesh {
        tumble: false,
        ..Default::default()
    };
    let (frames, _) = play(&scene_of(&[("coins", burst(upright, 90.0))]), 61);
    for coin in &frames[60].meshes {
        let turn = glam::Quat::from_array(coin.rotation);
        assert!((turn * Vec3::Y).distance(Vec3::Y) < 1e-4, "still upright");
        let turned = turn.angle_between(glam::Quat::IDENTITY).to_degrees();
        // The burst at time 0 is 61 ticks old, at 1.5 degrees a tick.
        assert!((turned - 91.5).abs() < 0.1, "{turned}");
    }
}

#[test]
fn a_local_system_turns_its_particles_with_the_object_and_does_not_scale_them() {
    let system = ParticleSystem {
        emission_rate: 0.0,
        play_on_start: false,
        mesh: Some(ParticleMesh {
            tumble: false,
            ..Default::default()
        }),
        ..Default::default()
    };
    let turn = glam::Quat::from_rotation_z(1.0);
    let pose = Mat4::from_scale_rotation_translation(Vec3::splat(3.0), turn, Vec3::ZERO);
    for (space, expected) in [
        (SimulationSpace::Local, turn),
        (SimulationSpace::World, glam::Quat::IDENTITY),
    ] {
        let mut emitter = Emitter::new(
            "coins",
            0,
            &ParticleSystem {
                simulation_space: space,
                ..system.clone()
            },
        );
        emitter.emit(1, usize::MAX, pose);
        let mut frame = ParticleFrame::default();
        emitter.extract(pose, &mut frame);
        let coin = frame.meshes[0];
        assert_eq!(coin.size, 1.0);
        let drawn = glam::Quat::from_array(coin.rotation);
        assert!(drawn.angle_between(expected) < 1e-3, "{space:?}");
    }
}

#[test]
fn a_mesh_system_fires_sub_emitters_and_draws_trails_alone() {
    let mut scene = scene_of(&[
        (
            "rocks",
            ParticleSystem {
                sub_emitters: vec![SubEmitter {
                    trigger: Default::default(),
                    target: "dust".into(),
                    count: 3,
                }],
                trail: Some(ParticleTrail::default()),
                ..rubble()
            },
        ),
        (
            "dust",
            ParticleSystem {
                emission_rate: 0.0,
                mesh: Some(ParticleMesh {
                    geometry: Geometry::Primitive {
                        shape: rot_scene::Primitive::Sphere,
                    },
                    cast_shadows: false,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ),
    ]);
    scene.objects.push(floor());
    let (frames, _) = play(&scene, 120);
    let last = &frames[119];
    // Components come in the order of their IDs.
    let [dust, rocks] = &last.mesh_systems[..] else {
        panic!("two mesh systems: {:?}", last.mesh_systems);
    };
    assert_eq!(&*dust.component_id, "dust-part");
    assert!(dust.count >= 3 && dust.count % 3 == 0);
    assert_eq!(dust.start + dust.count, rocks.start);
    assert!(!dust.draw.cast_shadows && rocks.draw.cast_shadows);
    // The ribbons are a system without billboards.
    let [trails] = &last.systems[..] else {
        panic!("one ribbon system");
    };
    assert_eq!(trails.count, 0);
    assert_eq!(trails.trail, Some(0..last.trail_points.len()));
    assert!(last.particles.is_empty());
}

#[test]
fn particles_that_shrink_to_nothing_are_not_drawn() {
    let system = ParticleSystem {
        size_over_lifetime: [0.0, 0.0],
        ..rubble()
    };
    let (frames, _) = play(&scene_of(&[("rocks", system)]), 30);
    assert!(frames
        .iter()
        .all(|frame| frame.meshes.is_empty() && frame.mesh_systems.is_empty()));
}

#[test]
fn a_scene_stops_at_its_mesh_limit_and_says_so_once() {
    let burst = |count: u32, mesh: Option<ParticleMesh>| ParticleSystem {
        emission_rate: 0.0,
        max_particles: count,
        start_lifetime: [100.0; 2],
        bursts: vec![Burst { time: 0.0, count }],
        mesh,
        ..Default::default()
    };
    let limit = ParticleMesh::MAX_LIVE as u32;
    let mesh = Some(ParticleMesh::default());
    let scene = scene_of(&[
        ("a-full", burst(limit - 5, mesh.clone())),
        ("b-over", burst(100, mesh)),
        ("c-smoke", burst(100, None)),
    ]);
    let (frames, lines) = play(&scene, 6);
    let counts: Vec<usize> = frames[2].mesh_systems.iter().map(|s| s.count).collect();
    assert_eq!(counts, [ParticleMesh::MAX_LIVE - 5, 5]);
    assert_eq!(frames[2].particles.len(), 100, "billboards are not counted");
    assert_eq!(lines.len(), 1, "{lines:?}");
    // A scene that ends exactly at the limit is told nothing.
    let exact = scene_of(&[("only", burst(limit, Some(ParticleMesh::default())))]);
    let (frames, lines) = play(&exact, 6);
    assert_eq!(frames[5].meshes.len(), ParticleMesh::MAX_LIVE);
    assert!(lines.is_empty(), "{lines:?}");
}

/// A save keeps no particles, as for billboards: rubble in the air flies on
/// through a save and a restore, and a new game's starts as it always does.
#[test]
fn a_save_and_a_restore_leave_the_rubble_flying() {
    const SAVES: &str = r#"
local step = 0
return {
  on_update = function(_, _, _, h)
    step = step + 1
    if step == 40 then h.save.objects("level", { h.find("rocks") }) end
    if step == 70 then h.save.restore("level") end
  end,
}"#;
    let (plain, _) = play(&scene_of(&[("rocks", rubble())]), 120);
    let mut scene = scene_of(&[("rocks", rubble())]);
    scene
        .objects
        .push(crate::lua_component_tests::simple_object("driver", None));
    crate::lua_component_tests::attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        SAVES,
        Default::default(),
    );
    let temp = tempfile::tempdir().unwrap();
    let store =
        rot_support::save_data::SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Rubble")
            .unwrap();
    for run in 0..2 {
        let session =
            crate::SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
        let (saved, _) = play_session(&scene, 120, session);
        for (tick, (saved, plain)) in saved.iter().zip(&plain).enumerate() {
            assert_eq!(saved.meshes, plain.meshes, "run {run}, tick {tick}");
        }
        assert!(saved[70].meshes.len() > 20);
    }
    let level = &store.load("default").unwrap().data["level"];
    assert_eq!(level["objects"].as_array().unwrap().len(), 1, "{level}");
}

#[test]
#[ignore = "release benchmark for 1,000, 10,000 and 20,000 tumbling mesh particles"]
fn bench_mesh_particles() {
    for count in [1_000, 10_000, 20_000] {
        for mesh in [None, Some(ParticleMesh::default())] {
            let name = if mesh.is_some() {
                "meshes"
            } else {
                "billboards"
            };
            let scene = scene_of(&[(
                "rocks",
                ParticleSystem {
                    max_particles: count,
                    emission_rate: 0.0,
                    bursts: vec![Burst { time: 0.0, count }],
                    start_lifetime: [60.0; 2],
                    spin: [90.0, 360.0],
                    mesh,
                    ..Default::default()
                },
            )]);
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            for _ in 0..20 {
                engine.step(&mut runtime).unwrap();
            }
            let mut times = [0; 100];
            for sample in &mut times {
                let before = std::time::Instant::now();
                engine.step(&mut runtime).unwrap();
                *sample = before.elapsed().as_nanos();
            }
            let frame = runtime.draw_frame().particles().cloned().unwrap();
            assert_eq!(frame.meshes.len() + frame.particles.len(), count as usize);
            times.sort_unstable();
            eprintln!(
                "{count:>6} {name:<10} step + extraction: p50 {:.3} ms, p95 {:.3} ms",
                times[50] as f64 / 1e6,
                times[95] as f64 / 1e6,
            );
        }
    }
}
