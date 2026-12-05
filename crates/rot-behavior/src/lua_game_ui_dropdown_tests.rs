//! A Dropdown during Play: a player's choice, the script calls and the
//! changed event.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance};
use rot_scene::game_ui::{UiCanvas, UiDropdown, UiDropdownOption, UiInput, UiRect};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

fn scene(observer: &str) -> rot_scene::component_scene::ComponentScene {
    let mut scene = empty_component_scene("dropdown-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("size", Some("canvas")),
        simple_object("observer", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    let option = |text: &str| UiDropdownOption {
        text: text.into(),
        key: String::new(),
    };
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "size-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "size-dropdown".into(),
            enabled: true,
            kind: Component::UiDropdown(UiDropdown {
                options: vec![option("Small"), option("Medium"), option("Large")],
                value: 1,
                ..UiDropdown::default()
            }),
        },
    ]);
    attach_file_script(
        &mut scene,
        "size",
        "changed",
        "changed-file",
        "Assets/Size.lua",
        r#"return { on_value_changed = function(_, _, host)
            local dropdown = assert(host.self:component("UiDropdown"))
            host.log("owner saw " .. dropdown.value .. " " .. dropdown.options[dropdown.value])
        end }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        observer,
        BTreeMap::new(),
    );
    scene
}

const OBSERVER: &str = r#"return {
    on_start = function(_, _, host)
        host.on("ui_value_changed", function(object, listener)
            listener.log("event saw " .. object:component("UiDropdown").value)
        end)
    end,
    on_update = function(_, _, _, host)
        local dropdown = host.find("size"):component("UiDropdown")
        if host.frame() == 1 then
            -- A script's own change shows and calls nobody back.
            dropdown:set_value(3)
            assert(dropdown.value == 3)
        elseif host.frame() == 2 then
            dropdown:set_options({ "Low", { text = "High", key = "quality.high" } })
            -- The choice moves to the last option that is left.
            assert(dropdown.value == 2)
            assert(#dropdown.options == 2 and dropdown.options[1] == "Low")
        elseif host.frame() == 3 then
            dropdown:show()
        elseif host.frame() == 4 then
            dropdown:hide()
        end
    end
}"#;

fn send(engine: &mut Engine, runtime: &mut crate::Runtime, value: f32) -> bool {
    engine
        .dispatch_game_ui(
            runtime,
            &UiInput::ValueChanged("size".into(), value),
            &rot_scene::input::InputDevices::default(),
        )
        .unwrap()
}

fn shown(runtime: &crate::Runtime) -> (u32, Vec<String>) {
    let ui = runtime.draw_frame().ui().unwrap();
    let (entry, _) = ui.dropdown("size").unwrap();
    (
        ui.dropdown_value(entry).unwrap(),
        ui.dropdown_options(entry)
            .iter()
            .map(|option| option.text.clone())
            .collect(),
    )
}

fn logs(runtime: &crate::Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn a_choice_runs_the_owner_and_the_event_once_and_script_calls_run_neither() {
    let scene = scene(OBSERVER);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(shown(&runtime).0, 1, "it starts as authored");
    // The option it shows is not a change; another is, once.
    assert!(!send(&mut engine, &mut runtime, 1.0));
    assert!(send(&mut engine, &mut runtime, 2.0));
    assert_eq!(shown(&runtime).0, 2);
    assert_eq!(
        runtime.tick(),
        0,
        "a choice does not advance the simulation"
    );
    assert_eq!(logs(&runtime), ["owner saw 3 Large", "event saw 3"]);
    assert!(!send(&mut engine, &mut runtime, 2.0));
    // An option it does not have is refused; a Dropdown takes no click.
    assert!(!send(&mut engine, &mut runtime, 3.0));
    assert!(!send(&mut engine, &mut runtime, -1.0));
    assert!(!engine
        .dispatch_game_ui(
            &mut runtime,
            &UiInput::Click("size".into()),
            &rot_scene::input::InputDevices::default()
        )
        .unwrap());

    // Frame 1: set_value(3) shows option 3 and calls nobody.
    assert!(send(&mut engine, &mut runtime, 0.0));
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime).0, 2);
    assert!(logs(&runtime).is_empty(), "{:?}", logs(&runtime));
    // Frame 2: new options; the choice moves to the last one left.
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), (1, vec!["Low".into(), "High".into()]));
    assert!(logs(&runtime).is_empty(), "{:?}", logs(&runtime));
    // A player's choice among the new options.
    assert!(send(&mut engine, &mut runtime, 0.0));
    assert_eq!(logs(&runtime), ["owner saw 1 Low", "event saw 1"]);
    // Frame 3: show() asks the host to open the list.
    engine.step(&mut runtime).unwrap();
    let request = runtime.ui_session().dropdown.clone();
    assert!(matches!(&request, Some((_, owner, true)) if owner == "size"));
    // Frame 4: hide() asks it to close, as a newer request.
    engine.step(&mut runtime).unwrap();
    let hide = runtime.ui_session().dropdown.clone();
    assert!(matches!(&hide, Some((_, owner, false)) if owner == "size"));
    assert_ne!(request.unwrap().0, hide.unwrap().0);

    // A new Play starts from the authored options and value.
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(
        shown(&runtime),
        (1, vec!["Small".into(), "Medium".into(), "Large".into()])
    );
}

/// The error a script call on frame 1 raises.
fn error_of(call: &str) -> String {
    let scene = scene(&format!(
        r#"return {{ on_update = function(_, _, _, host)
            if host.frame() ~= 1 then return end
            local dropdown = host.find("size"):component("UiDropdown")
            {call}
            host.log("value " .. dropdown.value .. " of " .. #dropdown.options)
        end }}"#
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    match engine.step(&mut runtime) {
        Ok(()) => logs(&runtime).join("; "),
        Err(error) => error.message,
    }
}

#[test]
fn set_value_and_set_options_refuse_what_the_dropdown_cannot_hold() {
    for (call, problem) in [
        ("dropdown:set_value(4)", "Dropdown value must be an option from 1 to 3"),
        ("dropdown:set_value(0)", "Dropdown value must be an option from 1 to 3"),
        (
            "local many = {} for index = 1, 65 do many[index] = 'Option ' .. index end dropdown:set_options(many)",
            "A Dropdown holds at most 64 options",
        ),
        (
            "dropdown:set_options({ 'one\\ntwo' })",
            "A Dropdown option is one line of at most 256 characters",
        ),
        (
            "dropdown:set_options({ 5 })",
            "Dropdown options are strings or tables with text and key",
        ),
    ] {
        let message = error_of(call);
        assert!(message.contains(problem), "{call}: {message}");
    }
    // An empty list is allowed: the value reads 0 and the list does not open.
    assert_eq!(error_of("dropdown:set_options({})"), "value 0 of 0");
    assert_eq!(error_of("dropdown:set_value(3)"), "value 3 of 3");
}
