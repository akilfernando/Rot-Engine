//! Objects kept across a scene change: `host.keep`, Keep Across Scenes and
//! the carry into the next scene.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession};

fn keep_component(scene: &mut ComponentScene, object: &str) {
    scene
        .objects
        .iter_mut()
        .find(|o| o.id == object)
        .expect("object exists")
        .components
        .push(ComponentInstance {
            id: format!("{object}-keep"),
            enabled: true,
            kind: Component::KeepAcrossScenes,
        });
}

fn marked(runtime: &Runtime) -> Vec<String> {
    runtime.scene_flow.kept.marked.iter().cloned().collect()
}

#[test]
fn keep_and_release_apply_with_the_tick_and_the_component_marks_from_the_start() {
    let mut scene = empty_component_scene("keep-marks");
    for (id, parent) in [
        ("keeper", None),
        ("box", None),
        ("lid", Some("box")),
        ("marked", None),
    ] {
        scene.objects.push(simple_object(id, parent));
    }
    keep_component(&mut scene, "marked");
    attach_file_script(
        &mut scene,
        "keeper",
        "keeper-script",
        "keeper-file",
        "Assets/Keeper.lua",
        r#"local tick = 0
        return {
            on_start = function(_, _, host)
                assert(host.is_kept(host.find("marked")))
                assert(not host.is_kept(host.find("box")))
                assert(not host.arrived_kept)
            end,
            on_update = function(_, _, _, host)
                tick = tick + 1
                local box, lid = host.find("box"), host.find("lid")
                if tick == 1 then
                    host.keep(box)
                    -- A child goes with its kept parent.
                    assert(host.is_kept(box) and host.is_kept(lid))
                elseif tick == 2 then
                    assert(host.is_kept(lid))
                    host.release(box)
                    host.release(host.find("marked"))
                    host.keep(lid)
                    assert(not host.is_kept(box) and host.is_kept(lid))
                elseif tick == 3 then
                    host.keep(box)
                    error("discard this tick")
                end
            end,
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(marked(&runtime), ["marked"]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(marked(&runtime), ["box", "marked"]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(marked(&runtime), ["lid"]);
    // A failed tick changes nothing.
    assert!(engine.step(&mut runtime).is_err());
    assert_eq!(marked(&runtime), ["lid"]);
}

#[test]
fn keep_warns_at_the_call_about_a_reference_that_would_stay_behind() {
    let mut scene = empty_component_scene("keep-warning");
    scene.objects.push(simple_object("keeper", None));
    scene.objects.push(simple_object("door", None));
    attach_file_script(
        &mut scene,
        "keeper",
        "keeper-script",
        "keeper-file",
        "Assets/Keeper.lua",
        r#"return {
            properties = { target = "object" },
            on_start = function(_, _, host)
                host.keep(host.self)
            end,
        }"#,
        BTreeMap::from([(
            "target".to_owned(),
            rot_scene::PropertyValue::ObjectRef(Some("door".into())),
        )]),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let warning = runtime
        .script_logs()
        .iter()
        .find(|log| log.level == crate::ScriptLogLevel::Warning)
        .expect("a warning at the call");
    assert!(
        warning.message.contains("\"keeper\" refers to \"door\""),
        "{}",
        warning.message
    );
    assert_eq!(marked(&runtime), ["keeper"]);
    let error = runtime.kept_objects().unwrap_err();
    assert!(error.contains("\"keeper\" refers to \"door\""), "{error}");
}
