//! `host.wind`: reading and setting the scene's Wind, refusals, that nothing
//! reaches the saved scene, and that the sway clock is the game's.
use super::*;
use crate::SceneSession;
use rot_scene::wind::Wind;

fn scene(code: &str, wind: Option<Wind>) -> ComponentScene {
    let mut scene = empty_component_scene("breezy");
    scene.wind = wind;
    scene.objects.push(simple_object("weather", None));
    attach_file_script(
        &mut scene,
        "weather",
        "weather",
        "weather-file",
        "Assets/Weather.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn start(scene: &ComponentScene) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(Vec::new(), "breezy".into());
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

const BREEZE: Wind = Wind {
    direction: 30.0,
    strength: 0.2,
    speed: 0.5,
};

#[test]
fn a_script_reads_and_sets_the_wind_and_the_scene_keeps_its_own() {
    let code = r#"local done = false
        return { on_update = function(_, _, _, host)
            if done then return end
            local now = host.wind.get()
            assert(now.strength == 0.2 and now.speed == 0.5, tostring(now.strength))
            assert(now.direction == 30, tostring(now.direction))
            host.wind.set({ strength = 0.5, direction = 90 })
            local staged = host.wind.get()
            assert(staged.strength == 0.5 and staged.direction == 90 and staged.speed == 0.5)
            done = true
        end }"#;
    let (mut engine, mut runtime) = start(&scene(code, Some(BREEZE)));
    assert_eq!(runtime.draw_frame().wind(), BREEZE);
    engine.step(&mut runtime).unwrap();
    let set = Wind {
        strength: 0.5,
        direction: 90.0,
        ..BREEZE
    };
    assert_eq!(runtime.draw_frame().wind(), set);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.draw_frame().wind(), set);
    // The scene itself keeps its authored Wind; nothing is saved.
    assert_eq!(runtime.draw_frame().scene().wind, Some(BREEZE));

    // A calm scene reads the defaults.
    let calm = r#"return { on_update = function(_, _, _, host)
            local now = host.wind.get()
            assert(now.strength == 0 and now.speed == 1 and now.direction == 0)
        end }"#;
    let (mut engine, mut runtime) = start(&scene(calm, None));
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.draw_frame().wind(), Wind::default());
}

#[test]
fn host_wind_refusals_are_named_errors() {
    for (call, message) in [
        (
            "host.wind.set({ strength = 2 })",
            "host.wind.set: wind.strength must be a number from 0 to 1",
        ),
        (
            "host.wind.set({ speed = -1 })",
            "host.wind.set: wind.speed must be a number from 0 to 10",
        ),
        (
            "host.wind.set({ strength = 0/0 })",
            "host.wind.set: wind.strength must be a number from 0 to 1",
        ),
        (
            "host.wind.set({ strength = \"high\" })",
            "host.wind.set: strength must be a number",
        ),
        (
            "host.wind.set({ gust = 1 })",
            "host.wind.set: unknown value \"gust\"; use direction, strength or speed",
        ),
        (
            "host.wind.set(0.5)",
            "host.wind.set takes a table such as {strength = 0.3}",
        ),
        ("host.wind.get = nil", "read-only"),
    ] {
        let code = format!("return {{ on_update = function(_, _, _, host) {call} end }}");
        let (mut engine, mut runtime) = start(&scene(&code, None));
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        // A refused call changes nothing.
        assert!(runtime.draw_frame().wind_override().is_none(), "{call}");
    }
}

/// The renderer sways plants by `Wind::turns` of the frame's shader time,
/// the game's clock: it stops while the game is paused and repeats exactly
/// in a replay.
#[test]
fn the_sway_clock_pauses_with_the_game_and_repeats_in_a_replay() {
    let code = r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            if ticks == 30 then host.set_time_scale(0) end
        end }"#;
    let run = || {
        let (mut engine, mut runtime) = start(&scene(code, Some(BREEZE)));
        (0..60)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                let frame = runtime.draw_frame();
                frame.wind().turns(frame.shader_time())
            })
            .collect::<Vec<f32>>()
    };
    let turns = run();
    assert!(turns[0] < turns[20], "{turns:?}");
    // Paused from the 31st tick: the sway holds still.
    assert!(
        turns[31..].iter().all(|turn| *turn == turns[31]),
        "{turns:?}"
    );
    assert_eq!(run(), turns);
}
