//! The wind in Play: a body, a particle, a script and the plants of the same
//! frame all read the same wind at a point, where zones overlap, gust and
//! turn, and none of them where nothing takes wind.
use std::collections::BTreeMap;

use glam::{DVec3, Vec3};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::particles::{Burst, ParticleSystem, SimulationSpace};
use rot_scene::wind::Wind;
use rot_scene::wind_zone::{WindField, WindShape, WindZone, PUSH};
use rot_scene::RigidBodyType;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::physics::tests::{box_object, rb_component};
use crate::{Engine, Limits, ParticlePreview, Runtime};

const DT: f64 = 1.0 / 60.0;

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

/// A weightless box at `at` that takes `wind`.
fn floater(id: &str, at: [f32; 3], body_type: RigidBodyType, amount: f32) -> ObjectNode {
    let body = rb_component(&format!("{id}-rb"), body_type);
    let mut object = box_object(id, at, [0.1; 3], Some(body));
    for component in &mut object.components {
        if let Component::RigidBody {
            gravity_scale,
            angular_damping,
            wind,
            ..
        } = &mut component.kind
        {
            (*gravity_scale, *angular_damping, *wind) = (0.0, 0.0, amount);
        }
    }
    object
}

/// One particle at rest where its object is, which lives on.
fn mote(id: &str, at: [f32; 3], system: ParticleSystem) -> ObjectNode {
    let mut object = simple_object(id, None);
    object.transform.translation = at;
    object.components.push(part(
        &format!("{id}-ps"),
        Component::ParticleSystem(ParticleSystem {
            start_speed: [0.0; 2],
            start_lifetime: [100.0; 2],
            emission_rate: 0.0,
            looping: false,
            bursts: vec![Burst {
                time: 0.0,
                count: 1,
            }],
            shape: rot_scene::particles::ParticleShape::Sphere { radius: 0.0 },
            simulation_space: SimulationSpace::World,
            wind: 1.0,
            ..system
        }),
    ));
    object
}

fn zone(id: &str, at: [f32; 3], turn: [f32; 3], zone: WindZone) -> ObjectNode {
    let mut object = simple_object(id, None);
    object.transform.translation = at;
    object.transform.rotation = turn;
    object
        .components
        .push(part(&format!("{id}-zone"), Component::WindZone(zone)));
    object
}

/// A breeze, a fan that turns, a blast and a draught, one over the other.
fn gale() -> ComponentScene {
    let mut scene = empty_component_scene("gale");
    scene.wind = Some(Wind {
        direction: 40.0,
        strength: 0.3,
        speed: 0.7,
    });
    scene.objects.extend([
        zone(
            "fan",
            [0.0, 1.0, 3.0],
            [0.2, 0.3, 0.0],
            WindZone {
                size: [8.0, 6.0, 20.0],
                strength: 1.5,
                gusts: 0.6,
                speed: 2.0,
                ..WindZone::default()
            },
        ),
        zone(
            "blast",
            [-1.0, 0.0, 0.5],
            [0.0; 3],
            WindZone {
                shape: WindShape::Sphere,
                radius: 5.0,
                outward: true,
                strength: 0.8,
                ..WindZone::default()
            },
        ),
        zone(
            "draught",
            [50.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            WindZone {
                shape: WindShape::Scene,
                strength: 0.2,
                ..WindZone::default()
            },
        ),
        floater("leaf", [0.5, 1.0, 0.25], RigidBodyType::Dynamic, 0.5),
        mote("dust", [0.5, 1.0, 0.25], ParticleSystem::default()),
    ]);
    scene
}

fn with_script(mut scene: ComponentScene, each: &str) -> ComponentScene {
    scene.objects.insert(0, simple_object("driver", None));
    let script = format!(
        r#"local tick = 0
        return {{ on_update = function(_, _, dt, host)
            tick = tick + 1
            {each}
        end }}"#
    );
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &script,
        BTreeMap::new(),
    );
    scene.validate().unwrap();
    scene
}

fn play(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

/// The wind the frame's plants read at `point`.
fn at_plants(runtime: &Runtime, point: DVec3) -> Vec3 {
    let frame = runtime.draw_frame();
    let zones = frame.hierarchy().unwrap().wind_zones();
    let field = WindField::over(frame.wind(), zones, frame.shader_time());
    Vec3::from_array(field.at(point.as_vec3().to_array()))
}

/// A body's centre and velocity.
fn body(runtime: &Runtime, id: &str) -> (DVec3, DVec3) {
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    let (velocity, _) = physics.component_velocities(&format!("{id}-rb")).unwrap();
    let at = world.world_matrices[world.object_indices[id]].w_axis;
    (at.truncate(), DVec3::from_array(velocity.map(f64::from)))
}

fn particle(runtime: &Runtime) -> Vec3 {
    let frame = runtime.draw_frame().particles().unwrap();
    assert_eq!(frame.particles.len(), 1);
    Vec3::from_array(frame.particles[0].position)
}

#[test]
fn a_plant_a_particle_and_a_body_read_the_same_wind_where_zones_overlap() {
    // The fan turns, and the script reads the wind as the tick begins.
    let scene = with_script(
        gale(),
        r#"local fan = host.find("fan")
        fan:set_transform({translation = {0, 1, 3}, rotation = {0.2, 0.3 + tick * 0.01, 0},
            scale = {1, 1, 1}})
        local w = host.wind.at({0.5, 1, 0.25})
        host.log(string.format("%.9g %.9g %.9g", w[1], w[2], w[3]))"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    let mut before = body(&runtime, "leaf");
    let mut dust: Vec<Vec3> = Vec::new();
    let mut plants = Vec::new();
    let mut strongest = 0.0_f32;
    let still = DVec3::new(0.5, 1.0, 0.25);
    for tick in 0..240 {
        let began = runtime
            .draw_frame()
            .hierarchy()
            .unwrap()
            .wind_zones()
            .to_vec();
        engine.step(&mut runtime).unwrap();
        // A script reads this tick's wind, with the zones as the tick began.
        let log = runtime.take_script_logs().remove(0).message;
        let heard: Vec<f32> = log.split(' ').map(|word| word.parse().unwrap()).collect();
        let frame = runtime.draw_frame();
        let field = WindField::over(frame.wind(), &began, frame.shader_time());
        assert_eq!(heard, field.at(still.as_vec3().to_array()), "tick {tick}");
        // The body: the speed this tick gave it, where it was. The zones have
        // not moved since the frame, but the body has.
        let after = body(&runtime, "leaf");
        let felt = ((after.1 - before.1) / DT / f64::from(PUSH) / 0.5).as_vec3();
        let shown = at_plants(&runtime, before.0);
        assert!(
            felt.distance(shown) < 1e-3,
            "tick {tick}: a body feels {felt}, plants {shown}"
        );
        strongest = strongest.max(shown.length());
        before = after;
        dust.push(particle(&runtime));
        if let [.., a, b, c] = dust[..] {
            // Two steps apart: the speed this tick gave the particle at `b`.
            let felt = ((c - b) - (b - a)) / (DT * DT) as f32 / PUSH;
            let shown = at_plants(&runtime, b.as_dvec3());
            assert!(
                felt.distance(shown) < 0.02,
                "tick {tick}: a particle feels {felt}, plants {shown}"
            );
        }
        plants.push(at_plants(&runtime, still));
    }
    assert!(strongest > 0.8, "it blows: {strongest}");
    let moved = plants[10].distance(plants[200]);
    assert!(moved > 0.05, "the wind changes: {moved}");
}

#[test]
fn a_replay_and_the_preview_give_the_same_wind() {
    let run = || {
        let (mut engine, mut runtime) = play(&gale());
        (0..180)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                let (at, speed) = body(&runtime, "leaf");
                (
                    [at, speed].map(|v| v.to_array().map(f64::to_bits)),
                    particle(&runtime).to_array().map(f32::to_bits),
                )
            })
            .collect::<Vec<_>>()
    };
    let first = run();
    assert_eq!(first, run());

    // The Scene view's preview, at the same moments of its own clock.
    let scene = gale();
    let index = scene
        .objects
        .iter()
        .position(|object| object.id == "dust")
        .unwrap();
    let mut preview = ParticlePreview::for_object(&scene, index, |_| true).unwrap();
    assert!(preview.feels_wind());
    let (_, runtime) = play(&scene);
    let zones = runtime.draw_frame().hierarchy().unwrap().wind_zones();
    let pose = [glam::DMat4::from_translation(DVec3::new(0.5, 1.0, 0.25))];
    let mut time = 0.0;
    // As the Scene view does: drawn once before its clock runs.
    preview.advance_objects(&pose, None, 0.0, None, None);
    for (tick, (_, played)) in first.iter().enumerate() {
        let field = WindField::over(scene.wind.unwrap(), zones, time as f32);
        let frame = preview
            .advance_objects(&pose, None, DT, None, Some(&field))
            .unwrap();
        time += DT;
        let shown = frame.particles[0].position.map(f32::to_bits);
        assert_eq!(shown, *played, "tick {tick}");
    }
}

#[test]
fn a_local_system_drifts_as_a_world_one_and_drag_settles_it() {
    let steady = WindZone {
        shape: WindShape::Scene,
        strength: 1.0,
        gusts: 0.0,
        ..WindZone::default()
    };
    let run = |space: SimulationSpace| {
        let mut scene = empty_component_scene("drift");
        let system = ParticleSystem {
            drag: 2.0,
            ..ParticleSystem::default()
        };
        let mut dust = mote("dust", [1.0, 2.0, 3.0], system);
        dust.transform.rotation = [0.3, 1.0, -0.4];
        dust.transform.scale = [2.0, 0.5, 1.0];
        if let Component::ParticleSystem(system) = &mut dust.components[0].kind {
            system.simulation_space = space;
        }
        scene
            .objects
            .extend([zone("fan", [0.0; 3], [0.0; 3], steady.clone()), dust]);
        let (mut engine, mut runtime) = play(&scene);
        for _ in 0..299 {
            engine.step(&mut runtime).unwrap();
        }
        let last = particle(&runtime);
        engine.step(&mut runtime).unwrap();
        (last, (particle(&runtime) - last) / DT as f32)
    };
    let (at, speed) = run(SimulationSpace::World);
    // Wind of 1 pushes at 10; a drag of 2 a second settles it at 5.
    assert!(
        (speed - Vec3::new(0.0, 0.0, -5.0)).length() < 0.02,
        "{speed}"
    );
    // Frames hold world places for both.
    let (local, _) = run(SimulationSpace::Local);
    assert!(local.distance(at) < 0.05, "{local} {at}");
}

#[test]
fn only_what_takes_wind_moves_and_only_while_a_zone_is_on() {
    let mut scene = empty_component_scene("switch");
    let steady = WindZone {
        size: [4.0; 3],
        strength: 1.0,
        gusts: 0.0,
        falloff: 0.0,
        ..WindZone::default()
    };
    let mut fan = zone("fan", [0.0; 3], [0.0; 3], steady);
    fan.parent = Some("stand".into());
    scene.objects.extend([
        simple_object("stand", None),
        fan,
        floater("light", [0.0; 3], RigidBodyType::Dynamic, 1.0),
        floater("heavy", [0.0, 1.0, 0.0], RigidBodyType::Dynamic, 0.0),
        floater("shelf", [0.0, -1.0, 0.0], RigidBodyType::Kinematic, 1.0),
        floater("far", [9.0, 0.0, 0.0], RigidBodyType::Dynamic, 1.0),
    ]);
    // Heavy or not, a body with the same Wind speeds up the same.
    for object in &mut scene.objects {
        for component in &mut object.components {
            if let Component::RigidBody { mass, .. } = &mut component.kind {
                *mass = 40.0;
            }
        }
    }
    let scene = with_script(
        scene,
        r#"if tick == 4 then host.find("stand"):set_enabled(false) end
        if tick == 8 then host.find("stand"):set_enabled(true) end"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    let mut gained = Vec::new();
    let mut speed = 0.0;
    for _ in 0..12 {
        engine.step(&mut runtime).unwrap();
        let now = -body(&runtime, "light").1.z;
        gained.push(((now - speed) * 60.0).round() as i32);
        speed = now;
        for still in ["heavy", "far"] {
            assert_eq!(body(&runtime, still).1, DVec3::ZERO, "{still}");
        }
    }
    // The tick that switches it counts, as it does for the plants it draws.
    assert_eq!(gained, [10, 10, 10, 0, 0, 0, 0, 10, 10, 10, 10, 10]);
    let world = runtime.component_world.as_ref().unwrap();
    let shelf = &world.local_transforms[world.object_indices["shelf"]];
    assert_eq!(shelf.translation, [0.0, -1.0, 0.0]);
}

#[test]
fn a_sleeping_body_wakes_when_the_wind_reaches_it() {
    let mut scene = empty_component_scene("wake");
    let mut floor = box_object("floor", [0.0, -0.6, 0.0], [20.0, 0.5, 20.0], None);
    floor.transform.scale = [1.0; 3];
    let mut leaf = floater("leaf", [0.0, 0.0, 0.0], RigidBodyType::Dynamic, 1.0);
    for component in &mut leaf.components {
        if let Component::RigidBody { gravity_scale, .. } = &mut component.kind {
            *gravity_scale = 1.0;
        }
    }
    let fan = WindZone {
        strength: 3.0,
        gusts: 0.0,
        ..WindZone::default()
    };
    let mut fan = zone("fan", [0.0; 3], [0.0; 3], fan);
    fan.enabled = false;
    scene.objects.extend([floor, leaf, fan]);
    let scene = with_script(
        scene,
        r#"if tick == 300 then host.find("fan"):set_enabled(true) end"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    for _ in 0..299 {
        engine.step(&mut runtime).unwrap();
    }
    let rest = body(&runtime, "leaf");
    assert_eq!(rest.1, DVec3::ZERO, "it sleeps");
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(body(&runtime, "leaf").0.z < rest.0.z - 0.5);
}

#[test]
fn host_wind_at_says_what_is_wrong() {
    let scene = with_script(
        empty_component_scene("ask"),
        r#"local calm = host.wind.at({1, 2, 3})
        host.log(#calm .. " " .. calm[1] .. " " .. calm[2] .. " " .. calm[3])
        for _, bad in ipairs({{1, 2}, {1, 2, 0/0}}) do
            local ok, message = pcall(host.wind.at, bad)
            host.log(tostring(ok) .. " " .. tostring(message))
        end"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    engine.step(&mut runtime).unwrap();
    let logs: Vec<_> = (runtime.take_script_logs().into_iter())
        .map(|log| log.message)
        .collect();
    assert_eq!(logs[0], "3 0.0 0.0 0.0");
    for log in &logs[1..] {
        assert!(
            log.starts_with("false") && log.contains("host.wind.at: position must be a table"),
            "{log}"
        );
    }
}
