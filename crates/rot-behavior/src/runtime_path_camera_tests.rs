use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};
use glam::DVec3;
use rot_scene::camera_path::CameraPath;
use rot_scene::component_scene::{
    CameraLookAt, CameraView, Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile,
    ScriptMovement,
};
use rot_scene::path::Path;
use rot_scene::{BehaviorBinding, BindingTarget};
use std::collections::BTreeMap;

const STRAIGHT: Path = Path {
    smooth: false,
    closed: false,
};

/// A path object "rail" whose children are points at `points`.
fn rail(scene: &mut ComponentScene, path: Path, points: &[[f32; 3]]) {
    let mut holder = box_object("rail", [0.0; 3], [0.5; 3], None);
    holder.components = vec![ComponentInstance {
        id: "rail-path".into(),
        enabled: true,
        kind: Component::Path(path),
    }];
    scene.objects.push(holder);
    for (index, point) in points.iter().enumerate() {
        let mut child = box_object(&format!("point-{index}"), *point, [0.5; 3], None);
        child.components.clear();
        child.parent = Some("rail".into());
        scene.objects.push(child);
    }
}

fn dolly(settings: CameraPath, look_at: Option<CameraLookAt>) -> ObjectNode {
    let mut view = CameraView::transform_perspective(60.0);
    let CameraView::Transform(lens) = &mut view else {
        unreachable!()
    };
    *lens.path_mut() = Some(settings);
    *lens.look_at_mut() = look_at;
    let mut object = box_object("dolly", [0.0, 30.0, 0.0], [0.5; 3], None);
    object.components = vec![ComponentInstance {
        id: "lens".into(),
        enabled: true,
        kind: Component::Camera {
            view,
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    }];
    object
}

/// A script on `owner` running `body` each tick with `frame`, `h` and `x`
/// (set `x` to move the owner along X).
fn script(scene: &mut ComponentScene, owner: &str, body: &str) {
    let source = format!("{owner}-walk");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Assets/{owner}.lua"),
            text: format!(
                r#"return {{
    on_update = function(o, props, dt, h)
        local frame = h.frame()
        local x = nil
        {body}
        if x then
            local pose = h.self.transform
            pose.translation[1] = x
            h.self:set_transform(pose)
        end
    end,
}}"#
            ),
        },
    );
    let object = scene.objects.iter_mut().find(|o| o.id == owner).unwrap();
    object.components.push(ComponentInstance {
        id: format!("{owner}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: source,
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

/// A straight rail from x -20 to 20 at height 2, ten units behind a player
/// at the origin who runs `walk`, and a camera on the rail tracking them.
fn tracking(damping: f32, look: bool, walk: &str) -> ComponentScene {
    let mut scene = base_scene();
    rail(
        &mut scene,
        STRAIGHT,
        &[[-20.0, 2.0, 10.0], [20.0, 2.0, 10.0]],
    );
    let mut player = box_object("player", [0.0; 3], [0.5; 3], None);
    player.components.clear();
    scene.objects.push(player);
    script(&mut scene, "player", walk);
    let settings = CameraPath {
        target: Some("player".into()),
        damping,
        ..CameraPath::new("rail".into())
    };
    let look = look.then(|| CameraLookAt::new("player".into()));
    scene.objects.push(dolly(settings, look));
    scene.gameplay_camera = Some("lens".into());
    scene
}

fn vec(value: [f32; 3]) -> DVec3 {
    DVec3::from_array(value.map(f64::from))
}

fn eye(runtime: &Runtime) -> DVec3 {
    vec(runtime.transform_camera().expect("a gameplay camera").eye)
}

fn forward(runtime: &Runtime) -> DVec3 {
    vec(runtime
        .transform_camera()
        .expect("a gameplay camera")
        .forward)
}

fn on_rail(eye: DVec3) -> bool {
    (eye.y - 2.0).abs() < 1e-5 && (eye.z - 10.0).abs() < 1e-5 && eye.x.abs() <= 20.0 + 1e-5
}

#[test]
fn a_camera_keeps_level_with_a_moving_target_and_reaches_it_within_the_damping_time() {
    let run = || {
        // Still at 0, then a jump to 8 on frame 10.
        let scene = tracking(0.5, false, "if frame >= 10 then x = 8.0 end");
        let mut engine = Engine::new(Limits::default()).unwrap();
        let dt = Limits::default().fixed_dt;
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        // Play starts level with the target, and faces along the path.
        assert!((eye(&runtime) - DVec3::new(0.0, 2.0, 10.0)).length() < 1e-5);
        assert!((forward(&runtime) - DVec3::X).length() < 1e-5);
        let mut eyes = Vec::new();
        while runtime.object_translation("player").unwrap()[0] < 8.0 {
            engine.step(&mut runtime).unwrap();
            eyes.push(eye(&runtime));
        }
        // The tick the target jumped already moved the camera once.
        let damping = (0.5 / dt).round() as usize;
        for tick in 2..=damping {
            engine.step(&mut runtime).unwrap();
            let covered = eye(&runtime).x / 8.0;
            if tick + 1 == damping {
                assert!(covered < 0.95, "{covered} at tick {tick}");
            }
            eyes.push(eye(&runtime));
        }
        let covered = eye(&runtime).x / 8.0;
        assert!((covered - 0.9502).abs() < 2e-3, "{covered}");
        for _ in 0..120 {
            engine.step(&mut runtime).unwrap();
            eyes.push(eye(&runtime));
        }
        assert!((eye(&runtime).x - 8.0).abs() < 1e-3);
        assert!(eyes.iter().all(|eye| on_rail(*eye)));
        eyes
    };
    // The same inputs give the same poses.
    assert_eq!(run(), run());
}

#[test]
fn the_camera_stays_on_the_path_when_the_target_leaves_it() {
    // Runs to x 50 and off the side, well past the rail's end at 20.
    let scene = tracking(0.0, false, "x = frame * 1.0");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for frame in 1..=60 {
        engine.step(&mut runtime).unwrap();
        let eye = eye(&runtime);
        assert!(on_rail(eye), "frame {frame}: {eye}");
        let player = f64::from(runtime.object_translation("player").unwrap()[0]);
        assert!((eye.x - player.min(20.0)).abs() < 1e-4, "frame {frame}");
    }
    assert!((eye(&runtime) - DVec3::new(20.0, 2.0, 10.0)).length() < 1e-5);
}

#[test]
fn a_script_sets_position_and_it_is_used_the_same_tick() {
    let mut scene = base_scene();
    rail(
        &mut scene,
        STRAIGHT,
        &[[-20.0, 2.0, 10.0], [20.0, 2.0, 10.0]],
    );
    scene.objects.push(dolly(
        CameraPath {
            position: 4.0,
            ..CameraPath::new("rail".into())
        },
        None,
    ));
    script(
        &mut scene,
        "dolly",
        r#"local camera = h.self:component("Camera")
        if frame == 3 then
            assert(camera.path_position == 4)
            camera:set_path_position(15)
            assert(camera.path_position == 15)
        end
        if frame == 4 then assert(camera.path_position == 15) end
        if frame == 6 then camera:set_path_position(-99) end
        if frame == 7 then assert(not pcall(camera.set_path_position, camera, 2e6)) end"#,
    );
    scene.gameplay_camera = Some("lens".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!((eye(&runtime).x - -16.0).abs() < 1e-5);
    let mut seen = Vec::new();
    for _ in 1..=8 {
        engine.step(&mut runtime).unwrap();
        assert!(runtime
            .script_logs()
            .iter()
            .all(|log| !log.message.contains("assert")));
        seen.push(eye(&runtime).x);
    }
    // Ticks 1 and 2 at 4 along; the third tick's call moves it at once; an
    // open path holds a distance before its start to the start.
    assert_eq!(
        seen.iter().map(|x| (x + 20.0).round()).collect::<Vec<_>>(),
        [4.0, 4.0, 15.0, 15.0, 15.0, 0.0, 0.0, 0.0]
    );
}

#[test]
fn a_timeline_keys_position_and_it_is_used_the_same_tick() {
    use rot_scene::timeline::{Timeline, TimelineEase};
    use rot_scene::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack, TimelineValue};
    let mut scene = base_scene();
    rail(
        &mut scene,
        STRAIGHT,
        &[[-20.0, 2.0, 10.0], [20.0, 2.0, 10.0]],
    );
    scene
        .objects
        .push(dolly(CameraPath::new("rail".into()), None));
    let key = |time, value| TimelinePropertyKey {
        time,
        value: TimelineValue::Number(value),
        ease: TimelineEase::Linear,
        curve: None,
    };
    let mut director = box_object("director", [0.0; 3], [0.5; 3], None);
    director.components = vec![ComponentInstance {
        id: "director-timeline".into(),
        enabled: true,
        kind: Component::Timeline(Timeline {
            duration: 1.0,
            property_tracks: vec![TimelinePropertyTrack {
                target: "dolly".into(),
                component: "lens".into(),
                field: "view.path.position".into(),
                keys: vec![key(0.0, 0.0), key(1.0, 30.0)],
            }],
            ..Timeline::default()
        }),
    }];
    scene.objects.push(director);
    scene.gameplay_camera = Some("lens".into());
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=90 {
        engine.step(&mut runtime).unwrap();
        // A tick shows the key at its start, as a keyed light does.
        let time = (f64::from(tick - 1) / 60.0).min(1.0);
        let along = eye(&runtime).x + 20.0;
        assert!((along - 30.0 * time).abs() < 1e-3, "tick {tick}: {along}");
    }
}

#[test]
fn look_at_still_turns_a_camera_on_a_path() {
    let scene = tracking(0.0, true, "x = -10.0 + frame * 0.25");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for frame in 0..=60 {
        if frame > 0 {
            engine.step(&mut runtime).unwrap();
        }
        let eye = eye(&runtime);
        assert!(on_rail(eye), "{eye}");
        let player = vec(runtime.object_translation("player").unwrap());
        let wanted = (player - eye).normalize();
        assert!(
            forward(&runtime).angle_between(wanted) < 1e-5,
            "frame {frame}"
        );
    }
}

#[test]
fn no_table_is_measured_again_on_a_tick_where_no_point_moved() {
    let mut scene = tracking(0.25, false, "x = math.sin(frame * 0.1) * 10.0");
    // A point that moves only from frame 30.
    script(
        &mut scene,
        "point-1",
        "if frame >= 30 and frame < 33 then x = 20.0 + frame end",
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let builds = |runtime: &Runtime| {
        let world = runtime.component_world.as_ref().unwrap();
        world.draw_plan.paths()[0].cache.builds()
    };
    engine.step(&mut runtime).unwrap();
    let start = builds(&runtime);
    for _ in 2..30 {
        engine.step(&mut runtime).unwrap();
    }
    // The target moved every tick; the path did not.
    assert_eq!(builds(&runtime), start);
    for _ in 30..40 {
        engine.step(&mut runtime).unwrap();
    }
    // Three ticks moved a point: three new measurements, then none.
    assert_eq!(builds(&runtime), start + 3);
}

#[test]
fn a_missing_or_too_short_path_holds_the_camera_with_one_warning() {
    let mut scene = base_scene();
    rail(&mut scene, STRAIGHT, &[[-20.0, 2.0, 10.0]]);
    scene
        .objects
        .push(dolly(CameraPath::new("rail".into()), None));
    scene.gameplay_camera = Some("lens".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut warnings = 0;
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
        // Where its own object is.
        assert!((eye(&runtime) - DVec3::new(0.0, 30.0, 0.0)).length() < 1e-5);
        warnings += runtime
            .script_logs()
            .iter()
            .filter(|log| log.message.contains("fewer than two points"))
            .count();
    }
    assert_eq!(warnings, 1);

    // A path object that is not there is a warning too, not a refusal.
    let mut scene = base_scene();
    scene
        .objects
        .push(dolly(CameraPath::new("nowhere".into()), None));
    scene.gameplay_camera = Some("lens".into());
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime
        .script_logs()
        .iter()
        .any(|log| log.message.contains("Path nowhere is missing")));
}

#[test]
fn a_script_measures_a_path_and_places_a_point_along_it() {
    let mut scene = base_scene();
    rail(
        &mut scene,
        STRAIGHT,
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 5.0]],
    );
    // A disabled point is skipped.
    let mut off = box_object("point-off", [99.0; 3], [0.5; 3], None);
    off.components.clear();
    off.parent = Some("rail".into());
    off.enabled = false;
    scene.objects.push(off);
    let mut probe = box_object("probe", [0.0; 3], [0.5; 3], None);
    probe.components.clear();
    scene.objects.push(probe);
    script(
        &mut scene,
        "probe",
        r#"local rail = h.find("rail"):component("Path")
        assert(rail.length == 15, rail.length)
        assert(rail.point_count == 3)
        assert(rail.smooth == false and rail.closed == false)
        local at = rail:position_at(12)
        assert(at[1] == 10 and at[2] == 0 and at[3] == 2, at[3])
        local along = rail:direction_at(12)
        assert(math.abs(along[3] - 1) < 1e-6)
        assert(rail:nearest_distance({ 4, 3, -1 }) == 4)
        assert(rail:position_at(99)[3] == 5)
        assert(not pcall(rail.position_at, rail, 0 / 0))
        h.log("measured")"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let logs: Vec<_> = runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect();
    assert!(logs.iter().any(|log| log == "measured"), "{logs:?}");
}

/// Tick cost of one camera on a 64-point smooth closed path with a target
/// moving every tick. Run with
/// `cargo test --release -p rot-behavior --lib bench_path_camera -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark"]
fn bench_path_camera_64_point_smooth_path_moving_target() {
    let mut scene = base_scene();
    let points: Vec<[f32; 3]> = (0..64)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / 64.0;
            [
                30.0 * angle.cos(),
                2.0 + (angle * 3.0).sin(),
                30.0 * angle.sin(),
            ]
        })
        .collect();
    rail(
        &mut scene,
        Path {
            smooth: true,
            closed: true,
        },
        &points,
    );
    let mut player = box_object("player", [0.0; 3], [0.5; 3], None);
    player.components.clear();
    scene.objects.push(player);
    script(&mut scene, "player", "x = math.sin(frame * 0.01) * 25.0");
    scene.objects.push(dolly(
        CameraPath {
            target: Some("player".into()),
            damping: 0.3,
            ..CameraPath::new("rail".into())
        },
        Some(CameraLookAt::new("player".into())),
    ));
    scene.gameplay_camera = Some("lens".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let ticks = 6000;
    let mut time = |with_camera: bool| {
        let mut scene = scene.clone();
        if !with_camera {
            scene.objects.retain(|object| object.id != "dolly");
            scene.gameplay_camera = None;
        }
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..600 {
            engine.step(&mut runtime).unwrap();
        }
        let start = std::time::Instant::now();
        for _ in 0..ticks {
            engine.step(&mut runtime).unwrap();
        }
        start.elapsed().as_secs_f64() * 1e9 / f64::from(ticks)
    };
    let without = time(false);
    let with = time(true);
    eprintln!(
        "path camera: {with:.0} ns a tick with the camera, {without:.0} ns without, {:.0} ns for the camera",
        with - without
    );
}
