//! `host.shader`: when a set shows, what holds it, and refusals.
use super::*;
use crate::SceneSession;
use rot_scene::shader_values::{ShaderValue, ShaderValueKind};

fn scene(code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("rainy");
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

fn values() -> Vec<ShaderValue> {
    vec![
        ShaderValue {
            name: "wetness".into(),
            kind: ShaderValueKind::Number,
            default: [0.25, 0.0, 0.0, 0.0],
        },
        ShaderValue {
            name: "sun_tint".into(),
            kind: ShaderValueKind::Color,
            default: [1.0, 0.5, 0.25, 0.0],
        },
    ]
}

fn session() -> SceneSession {
    SceneSession::new(
        vec![
            ("rainy".into(), "Rainy".into()),
            ("dry".into(), "Dry".into()),
        ],
        "rainy".into(),
    )
    .with_shader_values(&values())
}

fn start(code: &str) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(&scene(code), 0, false, session())
        .unwrap();
    (engine, runtime)
}

fn row(runtime: &crate::Runtime, index: usize) -> [f32; 4] {
    runtime.draw_frame().shader_values().unwrap().rows()[index]
}

#[test]
fn a_set_shows_in_the_next_frame_and_holds_across_ticks_and_scenes() {
    let code = r#"local done = false
        return { on_update = function(_, _, _, host)
            if done then
                assert(host.shader.get("wetness") == 0.75)
                return
            end
            assert(host.shader.get("wetness") == 0.25)
            local tint = host.shader.get("sun_tint")
            assert(#tint == 3 and tint[1] == 1 and tint[3] == 0.25)
            host.shader.set("wetness", 0.5)
            host.shader.set("wetness", 0.75)
            host.shader.set("sun_tint", {0, 1, 0.3})
            assert(host.shader.get("wetness") == 0.75, "the last set wins")
            assert(host.shader.get("sun_tint")[3] == 0.3)
            done = true
        end }"#;
    let (mut engine, mut runtime) = start(code);
    assert_eq!(row(&runtime, 0)[0], 0.25, "the default when Play starts");
    engine.step(&mut runtime).unwrap();
    assert_eq!(row(&runtime, 0), [0.75, 0.0, 0.0, 0.0]);
    assert_eq!(row(&runtime, 1), [0.0, 1.0, 0.3, 0.0]);
    let shown = std::sync::Arc::clone(runtime.draw_frame().shader_values().unwrap());
    engine.step(&mut runtime).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&shown, runtime.draw_frame().shader_values().unwrap()),
        "a tick that sets nothing keeps the same values"
    );
    // A scene load keeps what was set; a new session starts at defaults.
    let next = runtime.scene_session_for("dry".into());
    let arrived = engine
        .reset_component_with_session(
            &scene("return { on_update = function() end }"),
            0,
            false,
            next,
        )
        .unwrap();
    assert_eq!(row(&arrived, 0)[0], 0.75);
    let again = engine
        .reset_component_with_session(
            &scene("return { on_update = function() end }"),
            0,
            false,
            session(),
        )
        .unwrap();
    assert_eq!(row(&again, 0)[0], 0.25);
}

#[test]
fn a_project_without_values_gives_its_frames_none() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component(&scene("return { on_update = function() end }"), 0)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime.draw_frame().shader_values().is_none());
}

#[test]
fn refusals_name_the_value_and_change_nothing() {
    for (call, message) in [
        (
            "host.shader.set(\"wetnes\", 1)",
            "host.shader.set: \"wetnes\" is not a Shader Value; use wetness, sun_tint",
        ),
        (
            "host.shader.get(\"wetnes\")",
            "host.shader.get: \"wetnes\" is not a Shader Value",
        ),
        (
            "host.shader.set(\"wetness\", 0/0)",
            "Shader Value \"wetness\" needs finite numbers",
        ),
        (
            "host.shader.set(\"wetness\", 1e60)",
            "Shader Value \"wetness\" needs finite numbers",
        ),
        (
            "host.shader.set(\"wetness\", {1, 2})",
            "Shader Value \"wetness\" is a number, not 2",
        ),
        (
            "host.shader.set(\"sun_tint\", 1)",
            "Shader Value \"sun_tint\" is a color of 3 numbers, not 1",
        ),
        (
            "host.shader.set(\"wetness\", \"wet\")",
            "\"wetness\" takes a number or a table",
        ),
        ("host.shader.set(1, 1)", "takes a Shader Value's name first"),
        ("host.shader.set = nil", "read-only"),
    ] {
        let code = format!(
            "return {{ on_update = function(_, _, _, host) host.shader.set(\"wetness\", 9) {call} end }}"
        );
        let (mut engine, mut runtime) = start(&code);
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        assert_eq!(row(&runtime, 0)[0], 0.25, "{call}");
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let code = "return { on_update = function(_, _, _, host) host.shader.set(\"wetness\", 1) end }";
    let mut runtime = engine.reset_component(&scene(code), 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("this project has none; add one in Project Settings"),
        "{}",
        error.message
    );
}
