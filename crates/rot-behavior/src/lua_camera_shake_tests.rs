//! `Camera:shake` and the player's shake setting.
use super::*;
use crate::SceneSession;
use rot_scene::component_scene::TransformCameraPose;
use rot_support::save_data::SaveStore;

/// A camera that looks along -Z from (0, 2, 8) and a script on `probe`.
fn scene(script: &str) -> ComponentScene {
    let mut scene = empty_component_scene("shake");
    let mut camera = simple_object("camera", None);
    camera.transform.translation = [0.0, 2.0, 8.0];
    camera.components.push(ComponentInstance {
        id: "lens".into(),
        enabled: true,
        kind: Component::Camera {
            view: CameraView::transform_perspective(60.0),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    });
    scene.objects.extend([camera, simple_object("probe", None)]);
    scene.gameplay_camera = Some("lens".into());
    attach_file_script(
        &mut scene,
        "probe",
        "probe-script",
        "probe-file",
        "Assets/probe.lua",
        script,
        BTreeMap::new(),
    );
    scene
}

/// Shake on the first tick, then count ticks.
const SHAKE_ONCE: &str = r#"local ticks = 0
return { on_update = function(_, _, _, h)
    ticks = ticks + 1
    if ticks == 1 then
        h.find("camera"):component("Camera"):shake({ strength = 4, seconds = 0.5, seed = 7 })
    end
end }"#;

fn session(store: Option<&SaveStore>) -> SceneSession {
    let session = SceneSession::new(Vec::new(), "shake".into());
    match store {
        Some(store) => session.with_save_store(store.clone()),
        None => session,
    }
}

fn start(scene: &ComponentScene, session: SceneSession) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

/// Steady and drawn poses for `ticks` ticks.
fn run(scene: &ComponentScene, ticks: usize) -> Vec<(TransformCameraPose, TransformCameraPose)> {
    let (mut engine, mut runtime) = start(scene, session(None));
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            let draw = runtime.draw_frame();
            (
                draw.transform_camera().unwrap(),
                draw.shaken_transform_camera().unwrap(),
            )
        })
        .collect()
}

fn moved(a: &TransformCameraPose, b: &TransformCameraPose) -> f64 {
    let v = |p: [f32; 3]| glam::DVec3::from_array(p.map(f64::from));
    (v(a.eye) - v(b.eye)).length() + (v(a.forward) - v(b.forward)).length()
}

#[test]
fn a_shake_moves_only_the_drawn_view_decays_to_nothing_and_repeats() {
    let shaken = run(&scene(SHAKE_ONCE), 40);
    let steady = run(&scene("return { on_start = function() end }"), 40);
    // The camera's pose for gameplay is the same as without the shake.
    for ((shaken, _), (steady, _)) in shaken.iter().zip(&steady) {
        assert_eq!(shaken, steady);
    }
    // 0.5 seconds is 30 ticks at 60 per second.
    let offsets: Vec<f64> = shaken
        .iter()
        .map(|(steady, drawn)| moved(steady, drawn))
        .collect();
    assert!(offsets[0] > 1e-4, "{offsets:?}");
    assert!(offsets[..29].iter().all(|offset| *offset > 0.0));
    // Strength 4 moves at most 0.2 units and turns at most 2 degrees per axis.
    assert!(offsets.iter().all(|offset| *offset < 0.6), "{offsets:?}");
    let early: f64 = offsets[..8].iter().sum();
    let late: f64 = offsets[20..28].iter().sum();
    assert!(late < early * 0.5, "{early} {late}");
    assert!(
        offsets[30..].iter().all(|offset| *offset == 0.0),
        "{offsets:?}"
    );
    // The same seed shakes the same.
    assert_eq!(run(&scene(SHAKE_ONCE), 40), shaken);
    // Without a seed the camera, tick and order choose one, which also
    // repeats.
    let unseeded = SHAKE_ONCE.replace(", seed = 7", "");
    let first = run(&scene(&unseeded), 20);
    assert_eq!(run(&scene(&unseeded), 20), first);
    assert_ne!(first, shaken[..20]);
}

#[test]
fn rays_in_a_shaking_tick_use_the_steady_view_and_the_transform_is_untouched() {
    let script = r#"local ticks = 0
    local x0, y0
    return { on_update = function(transform, _, _, h)
        ticks = ticks + 1
        local camera = h.find("camera"):component("Camera")
        if ticks == 1 then
            x0, y0 = camera:world_to_screen({ 0, 0, 0 })
        end
        camera:shake({ strength = 10, seconds = 1 })
        local x, y = camera:world_to_screen({ 0, 0, 0 })
        assert(x == x0 and y == y0, "steady " .. x .. "," .. y)
        local _, direction = camera:screen_ray(100, 50)
        assert(direction, "a ray")
    end }"#;
    let scene = scene(script);
    let (mut engine, mut runtime) = start(&scene, session(None));
    for _ in 0..10 {
        engine
            .step_with_device_input(
                &mut runtime,
                &rot_scene::input::ActionFrame::default(),
                None,
                &rot_scene::input::InputDevices {
                    game_screen: Some([200, 100]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(runtime.object_translation("camera"), Some([0.0, 2.0, 8.0]));
    }
    let draw = runtime.draw_frame();
    assert!(
        moved(
            &draw.transform_camera().unwrap(),
            &draw.shaken_transform_camera().unwrap()
        ) > 0.0
    );
}

#[test]
fn shakes_add_up_to_a_limit_and_pause_with_the_game() {
    // Forty strong shakes in one tick: at most 32 are kept and the sum is
    // held to strength 10 (0.5 units, 5 degrees per axis).
    let script = r#"local ticks = 0
    return { on_update = function(_, _, _, h)
        ticks = ticks + 1
        local camera = h.find("camera"):component("Camera")
        if ticks == 1 then
            for i = 1, 40 do camera:shake({ strength = 10, seconds = 2, seed = i }) end
        elseif ticks == 10 then
            h.set_time_scale(0)
        end
    end }"#;
    let (mut engine, mut runtime) = start(&scene(script), session(None));
    let mut drawn = Vec::new();
    for _ in 0..20 {
        engine.step(&mut runtime).unwrap();
        let draw = runtime.draw_frame();
        let shakes = draw.camera_shakes().unwrap();
        for value in shakes[0].shake.offset {
            assert!(value.abs() <= 0.5 + 1e-9, "{value}");
        }
        for value in shakes[0].shake.turn {
            assert!(value.abs() <= 5f64.to_radians() + 1e-9, "{value}");
        }
        drawn.push(draw.shaken_transform_camera().unwrap());
    }
    let world = runtime.component_world.as_ref().unwrap();
    assert_eq!(world.shakes["lens"].len(), 32);
    // Time scale 0 from tick 10 holds the view where it was.
    assert_ne!(drawn[8], drawn[9]);
    assert!(drawn[10..].iter().all(|pose| *pose == drawn[10]));
}

#[test]
fn the_shake_setting_scales_every_shake_and_zero_moves_nothing() {
    let with = |setting: &str| {
        let script = SHAKE_ONCE.replace(
            "if ticks == 1 then",
            &format!("if ticks == 1 then h.set_shake_scale({setting}) assert(h.shake_scale() == {setting})"),
        );
        let (mut engine, mut runtime) = start(&scene(&script), session(None));
        // The setting reaches the drawn view from the tick after the call.
        engine.step(&mut runtime).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.shake_scale(), setting.parse::<f64>().unwrap());
        runtime
            .draw_frame()
            .camera_shakes()
            .map(|shakes| shakes[0].shake)
    };
    let full = with("1").unwrap();
    let half = with("0.5").unwrap();
    for axis in 0..3 {
        assert!((half.offset[axis] - full.offset[axis] * 0.5).abs() < 1e-12);
        assert!((half.turn[axis] - full.turn[axis] * 0.5).abs() < 1e-12);
    }
    assert_eq!(with("0"), None);
}

#[test]
fn the_shake_setting_is_saved_and_loads_in_the_next_session() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Shake").unwrap();
    let chooser = scene(
        r#"return { on_start = function(_, _, host)
            assert(host.shake_scale() == 1)
            host.set_shake_scale(0.25)
        end }"#,
    );
    let (_, first) = start(&chooser, session(Some(&store)));
    assert_eq!(first.shake_scale(), 0.25);
    assert!(first.flush_saves().is_empty());
    let saved = &store.load("default").unwrap().data["rot.settings"]["camera_shake"];
    assert_eq!(saved.as_f64(), Some(0.25));
    let (_, second) = start(
        &scene("return { on_start = function() end }"),
        session(Some(&store)),
    );
    assert_eq!(second.shake_scale(), 0.25);
    let (_, fresh) = start(
        &scene("return { on_start = function() end }"),
        session(None),
    );
    assert_eq!(fresh.shake_scale(), 1.0);
    let (_, kept) = start(
        &scene("return { on_start = function() end }"),
        session(None).with_shake_scale(0.25),
    );
    assert_eq!(kept.shake_scale(), 0.25);
}

#[test]
fn bad_shake_arguments_and_settings_are_refused() {
    let usage = "shake takes { strength = 0 to 10, seconds = 0 to 60";
    for (call, message) in [
        ("camera:shake()", usage),
        ("camera:shake(3)", usage),
        ("camera:shake({ seconds = 1 })", usage),
        ("camera:shake({ strength = 1 })", usage),
        ("camera:shake({ strength = 0, seconds = 1 })", usage),
        ("camera:shake({ strength = 11, seconds = 1 })", usage),
        ("camera:shake({ strength = 1, seconds = 61 })", usage),
        (
            "camera:shake({ strength = 1, seconds = 1, frequency = 0 })",
            usage,
        ),
        (
            "camera:shake({ strength = 1, seconds = 1, frequency = 0 / 0 })",
            usage,
        ),
        ("camera:shake({ strength = '1', seconds = 1 })", usage),
        (
            "camera:shake({ strength = 1, seconds = 1, seed = -1 })",
            usage,
        ),
        (
            "camera:shake({ strength = 1, seconds = 1, seed = 1.5 })",
            usage,
        ),
        (
            "camera:shake({ strength = 1, seconds = 1, power = 2 })",
            usage,
        ),
        (
            "h.set_shake_scale(1.5)",
            "host.set_shake_scale takes a number from 0 to 1",
        ),
        (
            "h.set_shake_scale(-0.1)",
            "host.set_shake_scale takes a number from 0 to 1",
        ),
        (
            "h.set_shake_scale('1')",
            "host.set_shake_scale takes a number from 0 to 1",
        ),
    ] {
        let script = format!(
            r#"return {{ on_update = function(_, _, _, h)
                local camera = h.find("camera"):component("Camera")
                {call}
            end }}"#
        );
        let (mut engine, mut runtime) = start(&scene(&script), session(None));
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        assert!(runtime.draw_frame().camera_shakes().is_none());
        assert_eq!(runtime.shake_scale(), 1.0);
    }
}
