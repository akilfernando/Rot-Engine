//! Vehicles with an Engine: the drive force follows the torque curve and
//! the gear, the car levels off at the speed its top gear and maximum revs
//! give, the gearbox shifts up and down at its revs with a pause between,
//! reverses from rest and shifts by hand; the handbrake locks the wheels
//! that do not steer; runs repeat and a rejected tick keeps gear and revs.
use super::*;
use crate::physics::vehicle::Gearbox;
use rot_scene::component_scene::RigidBodyType;
use rot_scene::vehicle::Engine;
use rot_scene::{ColliderShape, Curve, CurveEase, CurveKey};

/// The test scene with `engine` on the car, `damping` on its body and the
/// floor stretched to 2 km so it can reach its top speed.
fn engine_scene(script: Option<&str>, engine: Option<Engine>, damping: f64) -> ComponentScene {
    let mut scene = scene(script);
    for object in &mut scene.objects {
        for component in &mut object.components {
            match &mut component.kind {
                Component::Vehicle(vehicle) => vehicle.engine = engine.clone(),
                Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    linear_damping,
                    ..
                } => *linear_damping = damping as f32,
                Component::Collider {
                    shape: ColliderShape::Box { half_extents },
                    ..
                } if object.id == "floor" => half_extents[2] = 1000.0,
                _ => {}
            }
        }
    }
    scene.validate().unwrap();
    scene
}

fn flat(rpm: (f64, f64), torque: f64) -> Curve {
    Curve {
        keys: vec![
            CurveKey::new(rpm.0, torque, CurveEase::Linear),
            CurveKey::new(rpm.1, torque, CurveEase::Linear),
        ],
    }
}

/// Two gears and a flat 300 N·m: 18.3 m/s at 3,000 rpm in top gear.
fn quick_engine() -> Engine {
    Engine {
        idle_rpm: 800.0,
        max_rpm: 3000.0,
        torque_curve: flat((800.0, 3000.0), 300.0),
        gears: vec![2.0, 1.0],
        reverse_ratio: 2.0,
        final_drive: 6.0,
        shift_up_rpm: 2600.0,
        shift_down_rpm: 1000.0,
        shift_time: 0.25,
    }
}

/// Three gears for the shift tests.
fn three_gears() -> Engine {
    Engine {
        idle_rpm: 800.0,
        max_rpm: 4000.0,
        torque_curve: flat((800.0, 4000.0), 250.0),
        gears: vec![2.5, 1.6, 1.0],
        reverse_ratio: 2.5,
        final_drive: 5.0,
        shift_up_rpm: 3400.0,
        shift_down_rpm: 1500.0,
        shift_time: 0.25,
    }
}

fn gearbox(runtime: &Runtime) -> (i32, f64) {
    let physics = physics(runtime);
    let gearbox = physics.vehicle_gearbox("car-vehicle").unwrap();
    (gearbox.gear, gearbox.rpm)
}

fn ticks(seconds: f64) -> usize {
    (seconds / Limits::default().fixed_dt).round() as usize
}

#[test]
fn the_drive_force_follows_the_torque_curve_times_the_gear() {
    let engine = Engine::default();
    let mut held = Gearbox::new(engine.clone());
    let final_drive = f64::from(engine.final_drive);
    // Three revs in three gears: 170 N·m at idle, 185 between the first two
    // keys, 200 at the peak.
    for (gear, rpm, torque) in [(1, 1000.0, 170.0), (2, 2500.0, 185.0), (3, 4000.0, 200.0)] {
        held.gear = gear;
        held.rpm = rpm;
        assert_eq!(engine.torque(rpm), torque);
        let expected = torque * engine.ratio(gear) * final_drive;
        let (drive, brake) = held.drive(1.0);
        assert!(
            (drive - expected).abs() < 1e-9,
            "gear {gear}: {drive} vs {expected}"
        );
        assert_eq!(brake, 0.0);
        let (half, _) = held.drive(0.5);
        assert!((half - expected / 2.0).abs() < 1e-9);
    }
    // None at the maximum revs and none in neutral.
    held.rpm = f64::from(engine.max_rpm);
    assert_eq!(held.drive(1.0), (0.0, 0.0));
    held.rpm = 3000.0;
    held.gear = 0;
    assert_eq!(held.drive(1.0), (0.0, 0.0));
    // Reverse pushes backward; throttle against the gear brakes instead.
    held.gear = -1;
    let (back, _) = held.drive(-1.0);
    assert!(back < 0.0);
    assert_eq!(held.drive(1.0), (0.0, 1.0));

    // In Play, from rest in first gear at idle: each driving wheel pushes
    // with its share over its radius.
    let mut runner = super::engine();
    let script = driver("car.throttle = 1");
    let mut runtime = runner
        .reset_component(
            &engine_scene(Some(&script), Some(engine.clone()), DAMPING),
            0,
        )
        .unwrap();
    runner.step(&mut runtime).unwrap();
    let radius = f64::from(rot_scene::vehicle::DEFAULT_RADIUS);
    let share = 170.0 * engine.ratio(1) * final_drive / 2.0 / radius;
    let forces = physics(&runtime).vehicle_wheel_forces("car-vehicle");
    assert_eq!(forces.len(), 4);
    assert_eq!(&forces[..2], &[0.0, 0.0], "front wheels do not drive");
    for force in &forces[2..] {
        assert!((force - share).abs() < 1e-6, "{forces:?} vs {share}");
    }
    assert_eq!(gearbox(&runtime), (1, 1000.0));
}

#[test]
fn with_no_damping_the_car_levels_off_at_its_top_gear_and_maximum_revs() {
    let engine = quick_engine();
    let top = f64::from(engine.max_rpm)
        / RPM_PER_RADIAN
        / (engine.ratio(2) * f64::from(engine.final_drive))
        * f64::from(rot_scene::vehicle::DEFAULT_RADIUS);
    let mut runner = super::engine();
    let script = driver("car.throttle = 1");
    let mut runtime = runner
        .reset_component(&engine_scene(Some(&script), Some(engine), 0.0), 0)
        .unwrap();
    run(&mut runner, &mut runtime, ticks(8.0));
    let eight = speed(&runtime);
    let (gear, rpm) = gearbox(&runtime);
    run(&mut runner, &mut runtime, ticks(2.0));
    let ten = speed(&runtime);
    assert_eq!(gear, 2, "in top gear");
    assert!(rpm > 2900.0, "at the maximum revs: {rpm}");
    for speed in [eight, ten] {
        assert!(
            (speed - top).abs() < 0.05 * top,
            "{speed} m/s against {top} m/s"
        );
    }
    assert!(
        (ten - eight).abs() < 0.01 * top,
        "level: {eight} then {ten}"
    );
    eprintln!("top speed {top:.3} m/s; at 8 s {eight:.3}, at 10 s {ten:.3}");
}

/// Revs per minute for one radian per second.
const RPM_PER_RADIAN: f64 = 60.0 / std::f64::consts::TAU;

#[test]
fn the_gearbox_shifts_up_and_down_at_its_revs_once_per_pause() {
    let engine = three_gears();
    let pause = ticks(f64::from(engine.shift_time));
    let mut runner = super::engine();
    let script = driver("if t < 6 then car.throttle = 1 else car.throttle = 0; car.brake = 1 end");
    let mut runtime = runner
        .reset_component(&engine_scene(Some(&script), Some(engine.clone()), 0.0), 0)
        .unwrap();
    let mut last = gearbox(&runtime);
    let mut shifts = Vec::new();
    for tick in 0..ticks(10.0) {
        runner.step(&mut runtime).unwrap();
        let now = gearbox(&runtime);
        if now.0 != last.0 {
            // The revs the step before the shift left decide it.
            shifts.push((tick, last.0, now.0, last.1));
        }
        last = now;
    }
    let gears: Vec<_> = shifts.iter().map(|shift| shift.2).collect();
    assert_eq!(gears, [2, 3, 2, 1], "{shifts:?}");
    for (_, from, to, rpm) in &shifts {
        if to > from {
            assert!(*rpm >= f64::from(engine.shift_up_rpm), "up at {rpm}");
        } else {
            assert!(*rpm <= f64::from(engine.shift_down_rpm), "down at {rpm}");
        }
    }
    for pair in shifts.windows(2) {
        assert!(
            pair[1].0 - pair[0].0 >= pause,
            "one shift per {pause}-tick pause: {shifts:?}"
        );
    }
    assert!(speed(&runtime).abs() < 0.05, "braked to a stop");
}

#[test]
fn negative_throttle_from_rest_selects_reverse_and_forward_again() {
    let mut runner = super::engine();
    let script = driver("if t < 3 then car.throttle = -1 else car.throttle = 1 end");
    let mut runtime = runner
        .reset_component(
            &engine_scene(Some(&script), Some(Engine::default()), DAMPING),
            0,
        )
        .unwrap();
    runner.step(&mut runtime).unwrap();
    assert_eq!(gearbox(&runtime).0, -1, "reverse from rest");
    run(&mut runner, &mut runtime, ticks(2.9));
    assert!(speed(&runtime) < -1.0, "backing up: {}", speed(&runtime));
    // Forward throttle brakes the reversing car, then selects first.
    run(&mut runner, &mut runtime, ticks(4.0));
    assert_eq!(gearbox(&runtime).0, 1);
    assert!(
        speed(&runtime) > 1.0,
        "driving forward: {}",
        speed(&runtime)
    );
}

#[test]
fn a_script_shifts_by_hand_and_a_gear_that_does_not_exist_is_refused() {
    let mut runner = super::engine();
    let script = driver(
        r#"car.throttle = 1
        if not shifted then
            shifted = true
            assert(car.automatic == true and car.gear == 1)
            car.automatic = false
            assert(car.automatic == false, "reads the staged value")
            car:shift(3)
            assert(car.gear == 3, "reads the staged gear")
        end"#,
    );
    let scene = engine_scene(Some(&script), Some(Engine::default()), 0.0);
    let mut runtime = runner.reset_component(&scene, 0).unwrap();
    run(&mut runner, &mut runtime, ticks(4.0));
    let (gear, rpm) = gearbox(&runtime);
    assert_eq!(gear, 3, "held in third with automatic shifting off");
    assert!(rpm > 1000.0, "{rpm}");
    assert!(
        !physics(&runtime)
            .vehicle_inputs("car-vehicle")
            .unwrap()
            .automatic
    );

    for (plan, expected) in [
        (
            "car:shift(6)",
            "Vehicle gear must be a whole number from -1 to 5",
        ),
        (
            "car:shift(-2)",
            "Vehicle gear must be a whole number from -1 to 5",
        ),
        (
            "car:shift(1.5)",
            "Vehicle gear must be a whole number from -1 to 5",
        ),
        (
            "car:shift('2')",
            "Vehicle gear must be a whole number from -1 to 5",
        ),
        (
            "car.automatic = 1",
            "Vehicle automatic must be true or false",
        ),
    ] {
        let script = driver(plan);
        let scene = engine_scene(Some(&script), Some(Engine::default()), DAMPING);
        let mut runtime = runner.reset_component(&scene, 0).unwrap();
        let error = runner.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{plan}: {}",
            error.message
        );
    }
    // Without an Engine there is nothing to shift.
    let script = driver("assert(car.gear == 0 and car.rpm == 0); car:shift(1)");
    let mut runtime = runner.reset_component(&scene_of(&script), 0).unwrap();
    let error = runner.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("Vehicle has no Engine to shift"),
        "{}",
        error.message
    );
}

fn scene_of(script: &str) -> ComponentScene {
    super::scene(Some(script))
}

#[test]
fn scripts_read_revs_and_gear_and_set_the_handbrake() {
    let mut runner = super::engine();
    let script = driver(
        r#"if not checked then
            checked = true
            assert(car.rpm == 1000, car.rpm)
            assert(car.gear == 1, car.gear)
            assert(car.handbrake == false)
            car.handbrake = true
            assert(car.handbrake == true, "reads the staged value")
            host.log("checked")
        end
        if t > 1 then host.log(string.format("rpm %.0f gear %d", car.rpm, car.gear)) end
        car.throttle = 1"#,
    );
    let scene = engine_scene(Some(&script), Some(Engine::default()), DAMPING);
    let mut runtime = runner.reset_component(&scene, 0).unwrap();
    runner.step(&mut runtime).unwrap();
    let logs = runtime.take_script_logs();
    assert!(logs.iter().any(|log| log.message == "checked"), "{logs:?}");
    run(&mut runner, &mut runtime, ticks(0.5));
    assert!(
        physics(&runtime)
            .vehicle_inputs("car-vehicle")
            .unwrap()
            .handbrake
    );

    let script = driver("car.handbrake = 'yes'");
    let mut runtime = runner.reset_component(&scene_of(&script), 0).unwrap();
    let error = runner.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("Vehicle handbrake must be true or false"),
        "{}",
        error.message
    );
    // Scripts see the revs climb as the car pulls away.
    let script = driver("car.throttle = 1; host.log(string.format('rpm %.3f', car.rpm))");
    let scene = engine_scene(Some(&script), Some(Engine::default()), 0.0);
    let mut runtime = runner.reset_component(&scene, 0).unwrap();
    run(&mut runner, &mut runtime, ticks(2.0));
    let rpm: f64 = runtime
        .take_script_logs()
        .iter()
        .rev()
        .find_map(|log| log.message.strip_prefix("rpm ")?.parse().ok())
        .unwrap();
    assert!(
        (rpm - gearbox(&runtime).1).abs() < 200.0 && rpm > 1500.0,
        "{rpm}"
    );
}

#[test]
fn the_handbrake_stops_a_moving_car_while_the_steering_wheels_turn() {
    let mut runner = super::engine();
    let script =
        driver("if t < 3 then car.throttle = 1 else car.throttle = 0; car.handbrake = true end");
    let scene = engine_scene(Some(&script), Some(Engine::default()), 0.0);
    let mut runtime = runner.reset_component(&scene, 0).unwrap();
    run(&mut runner, &mut runtime, ticks(3.0));
    let moving = speed(&runtime);
    assert!(moving > 8.0, "moving: {moving}");
    run(&mut runner, &mut runtime, 2);
    let spins = physics(&runtime).vehicle_wheel_spins("car-vehicle");
    run(&mut runner, &mut runtime, ticks(0.5));
    let later = physics(&runtime).vehicle_wheel_spins("car-vehicle");
    assert!(
        later[0] > spins[0] + 1.0,
        "front wheels roll: {spins:?} {later:?}"
    );
    assert_eq!(&later[2..], &spins[2..], "rear wheels locked");
    let mut stopped = None;
    for tick in 0..ticks(6.0) {
        runner.step(&mut runtime).unwrap();
        if speed(&runtime).abs() < 0.05 {
            stopped = Some(tick);
            break;
        }
    }
    let stopped = stopped.expect("the handbrake stops the car");
    assert!(heading(&runtime).dot(DVec3::NEG_Z) > 0.99, "straight on");
    eprintln!(
        "handbrake: {moving:.2} m/s to a stop in {:.2} s",
        stopped as f64 * Limits::default().fixed_dt
    );
}

#[test]
fn engine_runs_repeat_exactly_and_a_rejected_tick_keeps_gear_and_revs() {
    let script = driver(
        "car.throttle = 1; car.steer = math.sin(t) * 0.3; car.handbrake = t > 4 and t < 4.5",
    );
    let scene = engine_scene(Some(&script), Some(three_gears()), 0.0);
    let run_once = || {
        let mut runner = super::engine();
        let mut runtime = runner.reset_component(&scene, 0).unwrap();
        let mut poses = Vec::new();
        for _ in 0..ticks(6.0) {
            runner.step(&mut runtime).unwrap();
            let (gear, rpm) = gearbox(&runtime);
            poses.push((body_pose(&runtime, "car-body"), gear, rpm.to_bits()));
        }
        poses
    };
    let first = run_once();
    assert!(first.iter().any(|pose| pose.1 >= 2), "shifted up");
    assert_eq!(first, run_once());

    let script = driver(
        "car.throttle = 1
        if t > 2 then car:shift(3); car.handbrake = true; car.automatic = false; error('stall') end",
    );
    let scene = engine_scene(Some(&script), Some(three_gears()), DAMPING);
    let mut runner = super::engine();
    let mut runtime = runner.reset_component(&scene, 0).unwrap();
    let mut before = None;
    for _ in 0..ticks(3.0) {
        let state = gearbox(&runtime);
        let pose = body_pose(&runtime, "car-body");
        if runner.step(&mut runtime).is_err() {
            before = Some((state, pose));
            break;
        }
    }
    let (state, pose) = before.expect("the script fails after 2 s");
    assert!(state.1 > 1000.0, "revving: {state:?}");
    assert_eq!(gearbox(&runtime), state);
    assert_eq!(body_pose(&runtime, "car-body"), pose);
    let inputs = physics(&runtime).vehicle_inputs("car-vehicle").unwrap();
    assert!(!inputs.handbrake && inputs.automatic);
}

/// A Vehicle without an Engine through the same plan as before engines:
/// prints a digest of its poses so a run on the code before this change
/// can be compared by hand, and checks that it repeats.
#[test]
fn a_vehicle_without_an_engine_drives_the_same_poses() {
    let script = driver(
        "car.throttle = t < 4 and 1 or -1; car.steer = math.sin(t); car.brake = t > 6 and 0.5 or 0",
    );
    let scene = super::scene(Some(&script));
    let digest = || {
        let mut runner = super::engine();
        let mut runtime = runner.reset_component(&scene, 0).unwrap();
        let mut digest = 0u64;
        for _ in 0..ticks(8.0) {
            runner.step(&mut runtime).unwrap();
            let (at, turn) = body_pose(&runtime, "car-body");
            let wheel = drawn_pose(&runtime, WHEELS[2]);
            for value in [at.x, at.y, at.z, turn.x, turn.y, turn.z, turn.w]
                .into_iter()
                .chain(wheel.0.to_array())
            {
                digest = digest.rotate_left(7) ^ value.to_bits();
            }
        }
        digest
    };
    let first = digest();
    eprintln!("NO_ENGINE_POSE_DIGEST {first:016x}");
    assert_eq!(first, digest());
}

/// The vehicle sample's buggy (its body and Vehicle from the scene file) on
/// the long flat floor at full throttle: it shifts through its gears and
/// levels off at the speed its top gear and Max RPM give, which the
/// sample's light damping does not hold back.
#[test]
fn the_sample_buggy_reaches_the_top_speed_its_engine_sets() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/vehicle/buggy-course.scene.json");
    let sample = ComponentScene::read_json(std::fs::read(path).unwrap().as_slice()).unwrap();
    let buggy = sample.objects.iter().find(|o| o.id == "buggy").unwrap();
    let part = |wanted: fn(&Component) -> bool| {
        buggy
            .components
            .iter()
            .find(|c| wanted(&c.kind))
            .unwrap()
            .kind
            .clone()
    };
    let body = part(|kind| matches!(kind, Component::RigidBody { .. }));
    let Component::Vehicle(mut vehicle) = part(|kind| matches!(kind, Component::Vehicle(_))) else {
        unreachable!()
    };
    for (wheel, id) in vehicle.wheels.iter_mut().zip(WHEELS) {
        wheel.object = Some(id.into());
    }
    let engine = vehicle.engine.clone().expect("the buggy has an Engine");
    let radius = f64::from(vehicle.wheels[2].radius);
    let script = driver("car.throttle = 1");
    let mut scene = engine_scene(Some(&script), None, 0.0);
    let car = scene.objects.iter_mut().find(|o| o.id == "car").unwrap();
    for component in &mut car.components {
        match component.kind {
            Component::RigidBody { .. } => component.kind = body.clone(),
            Component::Vehicle(_) => component.kind = Component::Vehicle(vehicle.clone()),
            _ => {}
        }
    }
    scene.validate().unwrap();
    let in_gear = |gear: i32| {
        f64::from(engine.max_rpm)
            / RPM_PER_RADIAN
            / (engine.ratio(gear) * f64::from(engine.final_drive))
            * radius
    };
    let top = in_gear(engine.top_gear());
    let mut runner = super::engine();
    let mut runtime = runner.reset_component(&scene, 0).unwrap();
    let mut last = gearbox(&runtime);
    let mut reached = None;
    let dt = Limits::default().fixed_dt;
    for tick in 1..=ticks(40.0) {
        runner.step(&mut runtime).unwrap();
        let now = gearbox(&runtime);
        if now.0 != last.0 {
            eprintln!(
                "BUGGY shift {} to {} at {:.2} s, {:.0} rpm, {:.2} m/s",
                last.0,
                now.0,
                tick as f64 * dt,
                last.1,
                speed(&runtime)
            );
        }
        last = now;
        if reached.is_none() && speed(&runtime) > 0.98 * top {
            reached = Some(tick as f64 * dt);
        }
    }
    let end = speed(&runtime);
    let gears: Vec<String> = (1..=engine.top_gear())
        .map(|gear| format!("{gear}: {:.2}", in_gear(gear)))
        .collect();
    eprintln!(
        "BUGGY top speed by gear (m/s) {}; overall {top:.2}; after 40 s {end:.2}; \
         98% of top at {reached:?} s",
        gears.join(", ")
    );
    assert_eq!(last.0, engine.top_gear(), "in top gear");
    assert!((end - top).abs() < 0.05 * top, "{end} m/s against {top}");
}
