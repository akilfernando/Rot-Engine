//! `host.window`: reading the window, the resolution list, changing it,
//! refusals and the saved choice.
use super::*;
use crate::SceneSession;
use rot_scene::window_settings::{WindowMode, WindowState};

fn scene(code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("window");
    scene.objects.push(simple_object("menu", None));
    attach_file_script(
        &mut scene,
        "menu",
        "settings",
        "settings-file",
        "Assets/Settings.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn session() -> SceneSession {
    SceneSession::new(Vec::new(), "window".into())
}

fn start(scene: &ComponentScene, session: SceneSession) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

#[test]
fn host_window_get_reads_the_fixed_headless_window_until_a_host_reports() {
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            local w = host.window.get()
            local sizes = host.window.resolutions()
            local last = sizes[#sizes]
            host.log(string.format("%s %dx%d of %dx%d %s %s | %d sizes, last %dx%d",
                w.mode, w.width, w.height, w.display_width, w.display_height,
                tostring(w.refresh_rate), tostring(w.vsync), #sizes, last.width, last.height))
        end }"#,
    );
    let (mut engine, mut runtime) = start(&scene, session());
    assert_eq!(runtime.window_state(), WindowState::HEADLESS);
    engine.step(&mut runtime).unwrap();
    let seen = |runtime: &crate::Runtime| runtime.script_logs().last().unwrap().message.clone();
    assert_eq!(
        seen(&runtime),
        "Windowed 1280x720 of 1920x1080 nil true | 10 sizes, last 1920x1080"
    );
    // A host with a window reports it before the frame's ticks.
    runtime.set_window_state(WindowState {
        mode: WindowMode::Borderless,
        width: 1280,
        height: 720,
        display_width: 1280,
        display_height: 720,
        refresh_rate: Some(60.0),
        vsync: false,
    });
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        seen(&runtime),
        "Borderless 1280x720 of 1280x720 60.0 false | 3 sizes, last 1280x720"
    );
}

#[test]
fn the_window_table_is_read_only() {
    let code = "return { on_update = function(_, _, _, host) host.window.width = 1 end }";
    let (mut engine, mut runtime) = start(&scene(code), session());
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("read-only"), "{}", error.message);
}
