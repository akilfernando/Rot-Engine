//! A scene load behind a loading screen: `host.load_scene_async`, its
//! progress, activation and how it gives way to other scene requests.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession, ScriptLogLevel};

const FOREST: &str = "Levels/forest.scene.json";

fn entries() -> Vec<(String, String)> {
    vec![
        ("town.scene.json".into(), "Town".into()),
        (FOREST.into(), "Forest".into()),
    ]
}

/// A town whose driver runs `code`.
fn town(code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("town");
    scene.objects.push(simple_object("driver", None));
    attach_file_script(
        &mut scene,
        "driver",
        "drive",
        "drive-file",
        "Assets/Drive.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(
            scene,
            0,
            false,
            SceneSession::new(entries(), "town.scene.json".into()),
        )
        .unwrap();
    (engine, runtime)
}

/// Each tick's logged lines and the tick a scene request arrived at.
type Ran = (Vec<(u64, String)>, Option<(u64, SceneRequest)>);

fn run(scene: &ComponentScene, ticks: u64) -> Ran {
    let (mut engine, mut runtime) = start(scene);
    let mut logs = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        logs.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| (runtime.tick(), log.message)),
        );
        if let Some(request) = runtime.take_scene_request() {
            return (logs, Some((runtime.tick(), request)));
        }
    }
    (logs, None)
}

const PROGRESS: &str = r#"return {on_update = function(_, _, _, host)
    host.log(string.format("%.4f %s", host.scene_load_progress(), tostring(host.scene_load_ready())))
    if host.frame() == 1 then host.load_scene_async("Forest") end
end}"#;

#[test]
fn async_load_counts_six_stages_and_switches_six_ticks_after_the_call() {
    let scene = town(PROGRESS);
    let (logs, request) = run(&scene, 20);
    let expected: Vec<(u64, String)> = [
        "0.0000 false",
        "0.1667 false",
        "0.3333 false",
        "0.5000 false",
        "0.6667 false",
        "0.8333 false",
        "1.0000 true",
    ]
    .iter()
    .enumerate()
    .map(|(at, line)| (at as u64 + 1, (*line).to_owned()))
    .collect();
    assert_eq!(logs, expected);
    // The call is in tick 1; the request arrives at the end of tick 7.
    assert_eq!(request, Some((7, SceneRequest::Load(FOREST.into()))));
    assert_eq!(run(&scene, 20), (logs, request), "the same twice");
}

#[test]
fn a_load_asked_for_in_on_start_counts_startup_as_tick_zero() {
    let scene = town(
        r#"return {
            on_start = function(_, _, host) host.load_scene_async("Forest") end,
            on_update = function() end,
        }"#,
    );
    let (engine, runtime) = start(&scene);
    drop(engine);
    assert_eq!(runtime.scene_load().unwrap().stage, 1);
    let (_, request) = run(&scene, 20);
    assert_eq!(request, Some((6, SceneRequest::Load(FOREST.into()))));
}

#[test]
fn activate_false_holds_the_load_until_activate_scene() {
    let scene = town(
        r#"return {on_update = function(_, _, _, host)
            if host.frame() == 1 then host.load_scene_async("Forest", {activate = false}) end
            if host.frame() == 12 then host.activate_scene() end
        end}"#,
    );
    let (mut engine, mut runtime) = start(&scene);
    for _ in 0..11 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(
            runtime.take_scene_request(),
            None,
            "tick {}",
            runtime.tick()
        );
    }
    let load = runtime.scene_load().unwrap();
    assert!(load.is_ready() && !load.activate);
    // Activation in a tick that began ready switches at its end.
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.tick(), 12);
    assert_eq!(runtime.activated_scene_load(), Some(1));
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::Load(FOREST.into()))
    );
    assert_eq!(runtime.activated_scene_load(), None);
    assert!(runtime.scene_load().is_none());
}

#[test]
fn activate_scene_before_ready_switches_once_ready() {
    let scene = town(
        r#"return {on_update = function(_, _, _, host)
            if host.frame() == 1 then host.load_scene_async("Forest", {activate = false}) end
            if host.frame() == 3 then host.activate_scene() end
        end}"#,
    );
    let (_, request) = run(&scene, 20);
    assert_eq!(request, Some((7, SceneRequest::Load(FOREST.into()))));
}

#[test]
fn a_second_call_warns_and_is_ignored() {
    let scene = town(
        r#"return {on_update = function(_, _, _, host)
            if host.frame() == 1 then host.load_scene_async("Forest") end
            if host.frame() == 3 then host.load_scene_async("Town") end
        end}"#,
    );
    let (mut engine, mut runtime) = start(&scene);
    let mut warnings = Vec::new();
    let mut request = None;
    for _ in 0..20 {
        engine.step(&mut runtime).unwrap();
        warnings.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .filter(|log| log.level == ScriptLogLevel::Warning)
                .map(|log| (runtime.tick(), log.message)),
        );
        if let Some(taken) = runtime.take_scene_request() {
            request = Some((runtime.tick(), taken));
            break;
        }
    }
    assert_eq!(
        warnings,
        [(
            3,
            "host.load_scene_async ignored: a scene load is already in progress.".to_owned()
        )]
    );
    assert_eq!(request, Some((7, SceneRequest::Load(FOREST.into()))));
}

#[test]
fn load_scene_reload_and_quit_replace_a_pending_async_load() {
    for (call, expected) in [
        (
            r#"host.load_scene("Town")"#,
            SceneRequest::Load("town.scene.json".into()),
        ),
        (
            "host.reload_scene()",
            SceneRequest::Load("town.scene.json".into()),
        ),
        ("host.quit()", SceneRequest::Quit),
    ] {
        let scene = town(&format!(
            r#"return {{on_update = function(_, _, _, host)
                if host.frame() == 1 then host.load_scene_async("Forest") end
                if host.frame() == 3 then {call} end
            end}}"#
        ));
        let (mut engine, mut runtime) = start(&scene);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut runtime).unwrap();
        assert!(runtime.scene_load().is_some());
        engine.step(&mut runtime).unwrap();
        assert!(runtime.scene_load().is_none(), "{call}");
        assert_eq!(runtime.activated_scene_load(), None, "{call}");
        assert_eq!(runtime.take_scene_request(), Some(expected), "{call}");
    }
    // In one pass, the last load call wins.
    let scene = town(
        r#"return {on_update = function(_, _, _, host)
            if host.frame() == 1 then
                host.load_scene_async("Forest")
                host.load_scene("Town")
            end
        end}"#,
    );
    let (_, request) = run(&scene, 20);
    assert_eq!(
        request,
        Some((1, SceneRequest::Load("town.scene.json".into())))
    );
}

#[test]
fn an_unknown_name_fails_at_the_call_as_load_scene_does() {
    let scene = town(
        r#"return {on_update = function(_, _, _, host)
            host.load_scene_async("missing")
        end}"#,
    );
    let (mut engine, mut runtime) = start(&scene);
    let error = engine.step(&mut runtime).unwrap_err();
    for expected in [
        "missing",
        "Town (town.scene.json)",
        "Forest (Levels/forest.scene.json)",
    ] {
        assert!(error.message.contains(expected), "{error:?}");
    }
    assert_eq!(runtime.tick(), 0);
    assert!(runtime.scene_load().is_none());
}

#[test]
fn a_failed_load_warns_and_leaves_the_scene_running() {
    let scene = town(
        r#"return {on_update = function(pose, _, _, host)
            pose.translation[1] = host.frame()
            if host.frame() == 1 then host.load_scene_async("Forest") end
            if host.frame() == 4 then host.activate_scene() end
        end}"#,
    );
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    // The host prepares it and cannot.
    let serial = runtime.scene_load().unwrap().serial;
    runtime.report_scene_load_stage(serial, 2);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.scene_load().unwrap().stage, 2, "the host's stage");
    runtime.fail_scene_load(serial, "Missing packaged scene.");
    let logs = runtime.take_script_logs();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].level, ScriptLogLevel::Warning);
    assert_eq!(
        logs[0].message,
        "Scene load of \"Levels/forest.scene.json\" failed. Missing packaged scene."
    );
    assert!(runtime.scene_load().is_none());
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.take_scene_request(), None);
    }
    assert_eq!(runtime.tick(), 12);
    assert_eq!(
        runtime.component_transforms().unwrap()[0].translation[0],
        12.
    );
}

#[test]
fn activate_scene_without_a_load_warns() {
    let scene = town(
        r#"return {on_update = function(_, _, _, host)
            if host.frame() == 1 then host.activate_scene() end
        end}"#,
    );
    let (logs, request) = run(&scene, 3);
    assert_eq!(
        logs,
        [(
            1,
            "host.activate_scene ignored: no scene load is in progress.".to_owned()
        )]
    );
    assert_eq!(request, None);
}

#[test]
fn a_host_reported_stage_replaces_counting_and_ready_switches_after_one_tick() {
    let scene = town(PROGRESS);
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    let serial = runtime.scene_load().unwrap().serial;
    for stage in [0, 0, 3, 3] {
        runtime.report_scene_load_stage(serial, stage);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.take_scene_request(), None);
    }
    runtime.report_scene_load_stage(serial, crate::SCENE_LOAD_STAGES);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.activated_scene_load(), Some(serial));
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::Load(FOREST.into()))
    );
    let lines: Vec<_> = runtime
        .take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect();
    assert_eq!(lines, ["1.0000 true"]);
}

#[test]
fn a_kept_object_and_a_global_written_during_the_load_arrive_as_they_are_at_the_switch() {
    let mut scene = town(
        r#"return {
            on_start = function(_, _, host) host.keep(host.find("crate")) end,
            on_update = function(_, _, _, host)
                if host.frame() == 1 then host.load_scene_async("Forest") end
                if host.frame() == 5 then host.globals.written = "during the load" end
            end,
        }"#,
    );
    scene.objects.push(simple_object("crate", None));
    attach_file_script(
        &mut scene,
        "crate",
        "lift",
        "lift-file",
        "Assets/Lift.lua",
        r#"return {on_update = function(pose, _, _, host)
            pose.translation[2] = host.frame()
        end}"#,
        BTreeMap::new(),
    );
    let (mut engine, mut runtime) = start(&scene);
    let request = loop {
        engine.step(&mut runtime).unwrap();
        if let Some(request) = runtime.take_scene_request() {
            break request;
        }
    };
    assert_eq!(runtime.tick(), 7);
    let SceneRequest::Load(file) = request else {
        panic!("{request:?}");
    };
    let mut forest = empty_component_scene("forest");
    forest.objects.push(simple_object("reader", None));
    attach_file_script(
        &mut forest,
        "reader",
        "read",
        "read-file",
        "Assets/Read.lua",
        r#"return {on_start = function(_, _, host)
            host.log(host.globals.written)
        end}"#,
        BTreeMap::new(),
    );
    let kept = runtime.carry_kept_into(&mut forest).unwrap();
    let mut arrived = engine
        .reset_component_with_session(
            &forest,
            0,
            false,
            runtime.scene_session_for(file).with_kept(kept),
        )
        .unwrap();
    let lines: Vec<_> = arrived
        .take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect();
    assert_eq!(lines, ["during the load"]);
    // Its pose at the switch tick, not at the request in tick 1.
    assert_eq!(arrived.object_translation("crate").unwrap()[1], 7.0);
}
