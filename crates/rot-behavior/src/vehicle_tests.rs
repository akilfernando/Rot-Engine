//! Vehicles in Play: a four-wheeled 1,000 kg car settles on its springs,
//! drives, brakes, reverses, steers and climbs a 15° ramp from a script's
//! throttle, brake and steer; its wheel objects ride, steer and spin; a
//! rejected tick and Reset leave nothing behind; runs repeat exactly.
use super::*;
use crate::physics::ragdoll::tests::{body_pose, drawn_pose};
use glam::{DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

const MASS: f64 = 1000.0;
/// Rigid Body linear damping: with 6,000 N the top speed is 6 m/s.
const DAMPING: f64 = 1.0;
const WHEELS: [&str; 4] = ["wheel-fl", "wheel-fr", "wheel-rl", "wheel-rr"];
/// Height of the car's origin over flat ground at rest: radius plus rest
/// length, less the springs' compression under the car's weight. Rapier
/// adds gravity over 4 substeps after the wheels' impulses, so a car held
/// still by them reports 3/8 of a step's fall, g·dt·3/8, as its velocity
/// at each update and the dampers carry that share of the weight.
fn rest_height() -> f64 {
    use rot_scene::vehicle::{
        DEFAULT_DAMPING, DEFAULT_RADIUS, DEFAULT_REST_LENGTH, DEFAULT_STIFFNESS,
    };
    let g = 9.81;
    let damped = 4.0 * f64::from(DEFAULT_DAMPING) * g * Limits::default().fixed_dt * 3.0 / 8.0;
    let compression = (MASS * g - damped) / (4.0 * f64::from(DEFAULT_STIFFNESS));
    f64::from(DEFAULT_RADIUS + DEFAULT_REST_LENGTH) - compression
}

fn object(
    id: &str,
    parent: Option<&str>,
    translation: [f64; 3],
    rotation: [f64; 3],
    components: Value,
) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": rotation, "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

fn solid(id: &str, half: [f64; 3]) -> Value {
    json!([{"id": format!("{id}-collider"), "enabled": true, "type": "collider",
        "role": "blocker", "offset": [0.0, 0.0, 0.0],
        "shape": {"type": "box", "half_extents": half}}])
}

/// Flat ground, a 15° ramp rising toward -Z from z = -5 to a platform in
/// the lane at x = 0, and the car at z = 10 facing -Z, its wheels just
/// touching: in the ramp's lane, or on open ground at x = -15.
fn scene(script: Option<&str>) -> ComponentScene {
    scene_at(script, START_X)
}

/// Where the car starts when it is not in the ramp's lane.
const START_X: f64 = -15.0;

fn scene_at(script: Option<&str>, x: f64) -> ComponentScene {
    let slope = 15f64.to_radians();
    let ramp_half = [3.0, 0.25, 5.0];
    let lift = ramp_half[2] * slope.sin();
    let ramp_y = lift - ramp_half[1] * slope.cos();
    let ramp_z = -5.0 - ramp_half[2] * slope.cos();
    let top = 2.0 * lift;
    let mut car = vec![
        json!({"id": "car-body", "enabled": true, "type": "rigid_body", "mass": MASS,
            "linear_damping": DAMPING}),
        json!({"id": "car-box", "enabled": true, "type": "collider", "role": "blocker",
            "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [0.9, 0.3, 2.0]}}),
        json!({"id": "car-vehicle", "enabled": true, "type": "vehicle", "wheels": [
            {"object": WHEELS[0], "position": [-0.8, 0.0, -1.3], "steers": true},
            {"object": WHEELS[1], "position": [0.8, 0.0, -1.3], "steers": true},
            {"object": WHEELS[2], "position": [-0.8, 0.0, 1.3], "drives": true},
            {"object": WHEELS[3], "position": [0.8, 0.0, 1.3], "drives": true}
        ]}),
    ];
    if script.is_some() {
        car.push(
            json!({"id": "car-script", "enabled": true, "type": "script",
            "binding": {"object_id": "car", "source_id": "driver", "enabled": true,
                "properties": {}}}),
        );
    }
    let mut objects = vec![
        object(
            "floor",
            None,
            [0.0, -0.5, 0.0],
            [0.0; 3],
            solid("floor", [40.0, 0.5, 40.0]),
        ),
        object(
            "ramp",
            None,
            [0.0, ramp_y, ramp_z],
            [slope, 0.0, 0.0],
            solid("ramp", ramp_half),
        ),
        object(
            "platform",
            None,
            [0.0, top - 0.5, -30.0],
            [0.0; 3],
            solid("platform", [3.0, 0.5, 15.4]),
        ),
        object("car", None, [x, 0.7, 10.0], [0.0; 3], Value::Array(car)),
    ];
    // Wheel objects sit at the wheel centres at rest length.
    for (id, x, z) in [
        (WHEELS[0], -0.8, -1.3),
        (WHEELS[1], 0.8, -1.3),
        (WHEELS[2], -0.8, 1.3),
        (WHEELS[3], 0.8, 1.3),
    ] {
        objects.push(object(
            id,
            Some("car"),
            [x, -0.3, z],
            [0.0, 0.0, std::f64::consts::FRAC_PI_2],
            json!([]),
        ));
    }
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "vehicle", "objects": objects}});
    let mut scene =
        ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    if let Some(script) = script {
        scene.script_files.insert(
            "driver".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "driver".into(),
                path: "Assets/driver.lua".into(),
                text: script.into(),
            },
        );
    }
    scene.validate().unwrap();
    scene
}

/// A driver that runs `plan` each tick with `t` (seconds) and `car` (the
/// Vehicle handle), then logs the speed scripts read.
fn driver(plan: &str) -> String {
    format!(
        r#"local car
        return {{
            on_start = function(_, _, host) car = assert(host.self:component("Vehicle")) end,
            on_update = function(_, _, dt, host)
                local t = host.time()
                {plan}
                host.log(string.format("%.9f", car.speed))
            end,
        }}"#
    )
}

fn engine() -> Engine {
    Engine::new(Limits::default()).unwrap()
}

fn physics(runtime: &Runtime) -> std::cell::Ref<'_, crate::physics::PhysicsState> {
    runtime
        .component_world
        .as_ref()
        .and_then(|world| world.physics.as_ref())
        .unwrap()
        .borrow()
}

fn speed(runtime: &Runtime) -> f64 {
    physics(runtime).vehicle_speed("car-vehicle").unwrap()
}

/// The car's heading: its forward (-Z) in world space.
fn heading(runtime: &Runtime) -> DVec3 {
    body_pose(runtime, "car-body").1 * DVec3::NEG_Z
}

fn run(engine: &mut Engine, runtime: &mut Runtime, ticks: usize) {
    for _ in 0..ticks {
        engine.step(runtime).unwrap();
    }
}

#[test]
fn a_parked_car_settles_at_its_rest_height_and_stays_still() {
    // No script: the physics-only path runs the vehicle too.
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(None), 0).unwrap();
    run(&mut engine, &mut runtime, 180);
    let (settled, turn) = body_pose(&runtime, "car-body");
    let expected = rest_height();
    assert!(
        (settled.y - expected).abs() < 0.001,
        "rests at {} not {expected}",
        settled.y
    );
    assert!(turn.angle_between(DQuat::IDENTITY) < 1e-3, "level: {turn}");
    // Every wheel touches the floor, compressed by a quarter of the weight.
    for index in 0..4 {
        let (state, rest) = physics(&runtime)
            .vehicle_wheel("car-vehicle", index)
            .unwrap();
        assert!(state.grounded, "wheel {index}");
        assert!(((rest - state.length) - (0.65 - expected)).abs() < 0.001);
    }
    // Wheel objects ride the springs: centres at radius above the floor.
    for id in WHEELS {
        let (at, _) = drawn_pose(&runtime, id);
        assert!((at.y - 0.35).abs() < 0.001, "{id} centre at {at}");
    }
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        let (at, turn) = body_pose(&runtime, "car-body");
        assert!(at.distance(settled) < 1e-3, "still: {at} vs {settled}");
        assert!(turn.angle_between(DQuat::IDENTITY) < 1e-3);
    }
    assert!(speed(&runtime).abs() < 1e-3);
}

#[test]
fn throttle_reaches_a_steady_speed_and_the_brake_stops_it() {
    let mut engine = engine();
    let script = driver("if t < 7 then car.throttle = 1 else car.throttle = 0; car.brake = 1 end");
    let mut runtime = engine.reset_component(&scene(Some(&script)), 0).unwrap();
    let at = |seconds: f64, runtime: &mut Runtime, engine: &mut Engine| {
        while runtime.scene_flow.time() < seconds - 1e-9 {
            engine.step(runtime).unwrap();
        }
        speed(runtime)
    };
    let five = at(5.0, &mut runtime, &mut engine);
    let six = at(6.0, &mut runtime, &mut engine);
    // 6,000 N against 1,000 kg with linear damping 1 settles near 6 m/s.
    assert!(five > 5.0 && six > 5.0, "{five} {six}");
    assert!((six - five).abs() < 0.05 * six, "steady: {five} then {six}");
    // Scripts read the same speed.
    let logs = runtime.take_script_logs();
    let read: f64 = logs.last().unwrap().message.parse().unwrap();
    assert!((read - six).abs() < 0.2, "Lua speed {read} vs {six}");
    let stop = at(9.0, &mut runtime, &mut engine);
    assert!(stop.abs() < 0.05, "braked to a stop: {stop}");
    assert!(heading(&runtime).dot(DVec3::NEG_Z) > 0.999, "straight on");
    let (pose, _) = body_pose(&runtime, "car-body");
    assert!(pose.z < 10.0 - 30.0, "drove forward along -Z: {pose}");
}

#[test]
fn reverse_from_rest_and_a_sleeping_car_wakes_for_it() {
    let mut engine = engine();
    let script = driver("if t > 4 then car.throttle = -1 end");
    let mut runtime = engine.reset_component(&scene(Some(&script)), 0).unwrap();
    run(&mut engine, &mut runtime, 235);
    assert!(
        physics(&runtime).vehicle_sleeping("car-vehicle"),
        "a parked car falls asleep"
    );
    let start = body_pose(&runtime, "car-body").0;
    run(&mut engine, &mut runtime, 120);
    assert!(speed(&runtime) < -1.0, "reversing: {}", speed(&runtime));
    let end = body_pose(&runtime, "car-body").0;
    assert!(end.z > start.z + 1.0, "backed toward +Z: {start} to {end}");
    // The rear wheels roll backward.
    let spins = physics(&runtime).vehicle_wheel_spins("car-vehicle");
    assert!(spins.iter().all(|spin| *spin < -1.0), "{spins:?}");
}

#[test]
fn steering_right_turns_the_car_right() {
    let mut engine = engine();
    let script = driver("car.throttle = 0.6; if t > 1 then car.steer = 1 end");
    let mut runtime = engine.reset_component(&scene(Some(&script)), 0).unwrap();
    run(&mut engine, &mut runtime, 180);
    let forward = heading(&runtime);
    let (pose, _) = body_pose(&runtime, "car-body");
    // Facing -Z, right is +X: the nose swings toward +X and so does the car.
    assert!(forward.x > 0.3, "heading {forward}");
    assert!(pose.x > START_X + 0.5, "moved right: {pose}");
    assert!(forward.y.abs() < 0.05, "upright: {forward}");
    // The front wheel objects turn right too (a negative turn about +Y).
    let world = runtime.component_world.as_ref().unwrap();
    let local = &world.local_transforms[world.object_indices[WHEELS[0]]];
    let turn = crate::two_bone_ik::rotation_of(local);
    // The cylinder's axis, authored along X; turning right swings it
    // toward +Z (forward = up × axle).
    let axle = turn * DVec3::Y;
    let axle = if axle.x < 0.0 { -axle } else { axle };
    let steer = axle.z.atan2(axle.x);
    assert!(steer > 0.4, "front wheel steered right: axle {axle}");
}

#[test]
fn the_car_climbs_a_fifteen_degree_ramp() {
    let mut engine = engine();
    let script = driver("car.throttle = 1");
    let mut runtime = engine
        .reset_component(&scene_at(Some(&script), 0.0), 0)
        .unwrap();
    let mut climbed = false;
    let mut pitches = Vec::new();
    for _ in 0..900 {
        engine.step(&mut runtime).unwrap();
        let (at, _) = body_pose(&runtime, "car-body");
        // All four wheels on the slope: the car lies along it, its nose a
        // little higher as the driven rear wheels squat under the pull.
        if (-12.5..-7.5).contains(&at.z) {
            pitches.push(heading(&runtime).y.asin().to_degrees());
        }
        if at.z < -18.0 {
            let top = 2.0 * 5.0 * 15f64.to_radians().sin();
            assert!(
                (at.y - (top + rest_height())).abs() < 0.05,
                "on the platform at {at}"
            );
            climbed = true;
            break;
        }
    }
    assert!(climbed, "reached the platform");
    assert!(!pitches.is_empty());
    for pitch in &pitches {
        assert!(
            (15.0..16.5).contains(pitch),
            "on the slope at {pitch}°: {pitches:?}"
        );
    }
}

#[test]
fn a_rejected_tick_changes_nothing_and_reset_starts_fresh() {
    let mut engine = engine();
    let script = driver(
        "car.throttle = 1; car.steer = 0.5
        if t > 2 then car.throttle = -1; car.brake = 0.5; error(\"stall\") end",
    );
    let scene = scene(Some(&script));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut before = None;
    for _ in 0..200 {
        let pose = body_pose(&runtime, "car-body");
        let spins = physics(&runtime).vehicle_wheel_spins("car-vehicle");
        let wheel = drawn_pose(&runtime, WHEELS[0]);
        if engine.step(&mut runtime).is_err() {
            before = Some((pose, spins, wheel));
            break;
        }
    }
    let (pose, spins, wheel) = before.expect("the script fails after 2 s");
    assert_eq!(body_pose(&runtime, "car-body"), pose);
    assert_eq!(physics(&runtime).vehicle_wheel_spins("car-vehicle"), spins);
    assert_eq!(drawn_pose(&runtime, WHEELS[0]), wheel);
    let inputs = physics(&runtime).vehicle_inputs("car-vehicle").unwrap();
    assert_eq!(
        (inputs.throttle, inputs.brake, inputs.steer),
        (1.0, 0.0, 0.5)
    );

    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(
        physics(&runtime).vehicle_inputs("car-vehicle").unwrap(),
        Default::default()
    );
    assert!(physics(&runtime)
        .vehicle_wheel_spins("car-vehicle")
        .iter()
        .all(|spin| *spin == 0.0));
    let (at, turn) = body_pose(&runtime, "car-body");
    assert!(at.distance(DVec3::new(START_X, 0.7, 10.0)) < 1e-6, "{at}");
    assert_eq!(turn, DQuat::IDENTITY);
}

#[test]
fn two_runs_give_identical_poses() {
    let script = driver("car.throttle = 1; car.steer = math.sin(t)");
    let scene = scene(Some(&script));
    let poses = || {
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut poses = Vec::new();
        for _ in 0..300 {
            engine.step(&mut runtime).unwrap();
            poses.push((
                body_pose(&runtime, "car-body"),
                drawn_pose(&runtime, WHEELS[1]),
            ));
        }
        poses
    };
    assert_eq!(poses(), poses());
}

#[test]
fn scripts_read_each_wheel_and_cannot_move_a_wheel_object() {
    let mut engine = engine();
    let script = driver(
        r#"if t > 1 and not checked then
            checked = true
            local wheel = car:wheel(3)
            assert(wheel.grounded, "grounded")
            assert(wheel.compression > 0.05 and wheel.compression < 0.08, wheel.compression)
            assert(wheel.ground.id == "floor", "stands on the floor")
            assert(car:wheel(5) == nil and car:wheel(0) == nil)
            car.throttle = 2
            assert(car.throttle == 1, "clamped")
            car.brake = -1
            assert(car.brake == 0, "clamped")
            car.steer = -0.25
            assert(car.steer == -0.25)
            car.throttle = 0
            host.log("checked")
        end"#,
    );
    let mut runtime = engine.reset_component(&scene(Some(&script)), 0).unwrap();
    let mut checked = false;
    for _ in 0..70 {
        engine.step(&mut runtime).unwrap();
        checked |= runtime
            .take_script_logs()
            .iter()
            .any(|log| log.message == "checked");
    }
    assert!(checked);
    let inputs = physics(&runtime).vehicle_inputs("car-vehicle").unwrap();
    assert_eq!(
        (inputs.throttle, inputs.brake, inputs.steer),
        (0.0, 0.0, -0.25)
    );

    for (plan, expected) in [
        (
            r#"host.find("wheel-fl"):set_transform({translation={0,0,0}, rotation={0,0,0}, scale={1,1,1}})"#,
            "the Vehicle car-vehicle on \"car\" steers, spins and lifts this wheel",
        ),
        ("car.steer = 0/0", "Vehicle steer must be a finite number"),
    ] {
        let script = driver(plan);
        let mut runtime = engine.reset_component(&scene(Some(&script)), 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
    }
}

#[test]
fn a_live_edit_keeps_inputs_and_wheel_spin() {
    let mut engine = engine();
    let script = driver("if t < 0.05 then car.throttle = 1 end");
    let scene = scene(Some(&script));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    run(&mut engine, &mut runtime, 120);
    let spins = physics(&runtime).vehicle_wheel_spins("car-vehicle");
    assert!(spins[2] > 1.0, "rolling: {spins:?}");
    let mut vehicle = scene.objects[3].components[2].clone();
    let Component::Vehicle(edit) = &mut vehicle.kind else {
        unreachable!()
    };
    edit.max_engine_force = 3000.0;
    let patch = LiveComponentPatch {
        components: vec![("car".into(), vehicle)],
        ..Default::default()
    };
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    let after = physics(&runtime);
    assert_eq!(after.vehicle_inputs("car-vehicle").unwrap().throttle, 1.0);
    assert_eq!(after.vehicle_wheel_spins("car-vehicle"), spins);
}

/// 50 cars driving in circles on open ground, with and without Engines,
/// against the same 50 bodies with no Vehicle. Run with
/// `cargo test --release -p rot-behavior --lib bench_50_vehicles -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark"]
fn bench_50_vehicles() {
    use std::time::Instant;
    let template = scene(None);
    let car = template.objects.iter().position(|o| o.id == "car").unwrap();
    let fleet = |vehicles: bool, engines: bool| {
        let mut scene = template.clone();
        scene.objects.retain(|o| o.id == "floor");
        for i in 0..50 {
            let rename = |id: &str| format!("{id}-{i:02}");
            let mut body = template.objects[car].clone();
            body.id = rename("car");
            body.transform.translation = [
                (i % 10) as f32 * 7.0 - 31.5,
                0.7,
                (i / 10) as f32 * 7.0 - 14.0,
            ];
            body.components
                .retain(|part| vehicles || !matches!(part.kind, Component::Vehicle(_)));
            for part in &mut body.components {
                part.id = rename(&part.id);
                if let Component::Vehicle(vehicle) = &mut part.kind {
                    if engines {
                        vehicle.engine = Some(Default::default());
                    }
                    for id in rot_scene::vehicle::wheel_objects_mut(vehicle) {
                        *id = rename(id);
                    }
                }
            }
            scene.objects.push(body);
            for wheel in WHEELS {
                let mut object = template
                    .objects
                    .iter()
                    .find(|o| o.id == wheel)
                    .unwrap()
                    .clone();
                object.id = rename(wheel);
                object.parent = Some(rename("car"));
                scene.objects.push(object);
            }
        }
        scene.validate().unwrap();
        scene
    };
    let measure = |vehicles: bool, engines: bool| {
        let mut engine = engine();
        let mut runtime = engine
            .reset_component(&fleet(vehicles, engines), 0)
            .unwrap();
        if vehicles {
            let writes = (0..50)
                .map(|i| {
                    let write = crate::physics::vehicle::VehicleInputWrite {
                        throttle: Some(1.0),
                        brake: None,
                        steer: Some(0.5),
                        ..Default::default()
                    };
                    (format!("car-vehicle-{i:02}"), write)
                })
                .collect();
            runtime
                .component_world
                .as_ref()
                .and_then(|world| world.physics.as_ref())
                .unwrap()
                .borrow_mut()
                .apply_vehicle_inputs(&writes);
        }
        run(&mut engine, &mut runtime, 60);
        let mut samples: Vec<f64> = (0..240)
            .map(|_| {
                let start = Instant::now();
                engine.step(&mut runtime).unwrap();
                start.elapsed().as_secs_f64() * 1_000.0
            })
            .collect();
        samples.sort_by(f64::total_cmp);
        if vehicles {
            assert!(speed_of(&runtime, "car-vehicle-00") > 2.0, "driving");
        }
        (
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
        )
    };
    let (bodies_p50, bodies_p95) = measure(false, false);
    let (cars_p50, cars_p95) = measure(true, false);
    let (geared_p50, geared_p95) = measure(true, true);
    eprintln!(
        "BENCH_50_VEHICLES engine_p50={cars_p50:.3}ms engine_p95={cars_p95:.3}ms \
         engines_on_p50={geared_p50:.3}ms engines_on_p95={geared_p95:.3}ms \
         bodies_only_p50={bodies_p50:.3}ms bodies_only_p95={bodies_p95:.3}ms"
    );
}

fn speed_of(runtime: &Runtime, component: &str) -> f64 {
    physics(runtime).vehicle_speed(component).unwrap()
}

#[path = "vehicle_engine_tests.rs"]
mod engine_tests;

#[path = "path_mesh_tests.rs"]
mod path_mesh_tests;
