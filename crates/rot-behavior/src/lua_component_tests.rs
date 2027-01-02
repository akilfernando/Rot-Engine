//! Integration tests and 10k/frame release benchmark for unified Phase 4 Lua API.
use std::collections::BTreeMap;
use std::time::Instant;

use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode, ScriptFile,
    ScriptMovement,
};
use rot_scene::{
    BehaviorBinding, BindingTarget, DisplayProfile, LightKind, PropertyValue, Transform,
};

use crate::{DiagnosticCode, Engine, Limits, LiveComponentPatch, ScriptLogLevel};

pub(super) fn empty_component_scene(id: &str) -> ComponentScene {
    ComponentScene {
        folders: Default::default(),
        open_parts: Vec::new(),
        id: id.into(),
        objects: Vec::new(),
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
        materials: BTreeMap::new(),
        display: DisplayProfile::default(),
        background: None,
        sky: None,
        sky_image: None,
        fog: None,
        post_process: None,
        screen_color: None,
        ambient: None,
        sources: BTreeMap::new(),
        script_files: BTreeMap::new(),
        script_modules: BTreeMap::new(),
        animation_clips: BTreeMap::new(),
        timeline_sequences: BTreeMap::new(),
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
        shadow_distance: None,
        wind: None,
        baked_lighting: None,
        lightmap_texels_per_metre: None,
        physics_materials: Default::default(),
    }
}

pub(super) fn attach_file_script(
    scene: &mut ComponentScene,
    object_id: &str,
    component_id: &str,
    source_id: &str,
    path: &str,
    code: &str,
    props: BTreeMap<String, PropertyValue>,
) {
    scene.script_files.insert(
        source_id.into(),
        ScriptFile {
            asset_id: format!("asset-{source_id}"),
            path: path.into(),
            text: code.into(),
        },
    );
    let obj = scene
        .objects
        .iter_mut()
        .find(|o| o.id == object_id)
        .expect("object exists");
    obj.components.push(ComponentInstance {
        id: component_id.into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(object_id.into()),
                source_id: source_id.into(),
                enabled: true,
                properties: props,
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

pub(super) fn simple_object(id: &str, parent: Option<&str>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        components: Vec::new(),
    }
}

#[test]
fn button_click_runs_owner_and_emits_object_once_without_stepping() {
    use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiRect};

    let mut scene = empty_component_scene("button-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("button", Some("canvas")),
        simple_object("observer", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "button-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "button-component".into(),
            enabled: true,
            kind: Component::UiButton(UiButton::default()),
        },
    ]);
    attach_file_script(
        &mut scene,
        "button",
        "clicked",
        "clicked-file",
        "Assets/Button.lua",
        r#"return { on_click = function(transform, _, host)
            assert(host.frame() == 0)
            local button = assert(host.self:component("UiButton"))
            assert(button.interactable)
            button:set_interactable(false)
            transform.translation[1] = 2
            assert(host.audio.bus_volume("UI") == 1)
            host.audio.set_bus_volume("UI", .25)
            host.audio.set_paused(true)
            assert(host.audio.bus_volume("UI") == 1)
            host.log("owner called once")
        end }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        r#"return {
            on_start = function(_, _, host)
                host.on("ui_click", function(button, listener)
                    assert(button.id == "button" and listener.self.id == "observer")
                    assert(button:component("UiButton").interactable)
                    listener.log("event emitted once")
                end)
            end,
            on_update = function(_, _, _, host)
                assert(host.find("button").transform.translation[1] == 2)
            end
        }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let input = UiInput::Click("button".into());
    let devices = rot_scene::input::InputDevices::default();
    assert!(engine
        .dispatch_game_ui(&mut runtime, &input, &devices)
        .unwrap());
    assert_eq!(runtime.tick(), 0);
    assert!(runtime.audio_mixer().paused);
    let ui = runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .find(|bus| bus.id == "ui")
        .unwrap();
    assert_eq!(ui.volume, 0.25);
    assert_eq!(runtime.last_step_commit_revision(), None);
    let logs: Vec<_> = runtime
        .script_logs()
        .iter()
        .map(|log| log.message.as_str())
        .collect();
    assert_eq!(logs, ["owner called once", "event emitted once"]);
    assert!(!engine
        .dispatch_game_ui(&mut runtime, &input, &devices)
        .unwrap());
    assert_eq!(runtime.commit_revision(), 1);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.tick(), 1);
}

#[test]
fn a_text_list_property_reaches_lua_as_an_array_and_an_override_replaces_it() {
    const SCRIPT: &str = r#"return {
        properties = { lines = { "Hello", "Mind the gap" }, speed = 2 },
        on_start = function(_, props, host)
            assert(type(props.lines) == "table")
            host.log(#props.lines .. ": " .. table.concat(props.lines, " | "))
        end,
    }"#;
    let run = |props: BTreeMap<String, PropertyValue>| {
        let mut scene = empty_component_scene("list-test");
        scene.objects.push(simple_object("speaker", None));
        attach_file_script(
            &mut scene,
            "speaker",
            "talk",
            "talk-file",
            "Assets/Talk.lua",
            SCRIPT,
            props,
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        // on_start runs, and logs, during the reset.
        let runtime = engine.reset_component(&scene, 0).unwrap();
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run(BTreeMap::new()),
        ["2: Hello | Mind the gap"],
        "the default"
    );
    let lines = |entries: &[&str]| {
        BTreeMap::from([(
            "lines".to_owned(),
            PropertyValue::TextList(entries.iter().map(|entry| (*entry).to_owned()).collect()),
        )])
    };
    assert_eq!(
        run(lines(&["One", "Two", "Three"])),
        ["3: One | Two | Three"],
        "an Inspector override, in order"
    );
    assert_eq!(
        run(lines(&[])),
        ["0: "],
        "an emptied list is an empty array"
    );
    // A value of another kind left from an older declaration is ignored.
    assert_eq!(
        run(BTreeMap::from([(
            "lines".to_owned(),
            PropertyValue::Text("old".into())
        )])),
        ["2: Hello | Mind the gap"]
    );
}

#[test]
fn input_field_typing_stores_the_text_runs_owner_and_submit_without_stepping() {
    use rot_scene::game_ui::{UiCanvas, UiInput, UiInputField, UiRect};

    let mut scene = empty_component_scene("input-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("name", Some("canvas")),
        simple_object("observer", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "name-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "name-input".into(),
            enabled: true,
            kind: Component::UiInputField(UiInputField {
                text: "A".into(),
                max_length: 6,
                ..UiInputField::default()
            }),
        },
    ]);
    attach_file_script(
        &mut scene,
        "name",
        "typed",
        "typed-file",
        "Assets/Name.lua",
        r#"return {
            on_value_changed = function(_, _, host)
                assert(host.frame() == 0)
                local field = assert(host.self:component("UiInputField"))
                assert(field.max_length == 6 and field.interactable)
                host.log("typed " .. field.text)
                if field.text == "Adam" then
                    -- A script may correct the text; that does not call back again.
                    field:set_text("ADAM")
                    assert(field.text == "ADAM")
                end
            end,
            on_submit = function(_, _, host)
                host.log("submitted " .. host.self:component("UiInputField").text)
            end,
        }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        r#"return {
            on_start = function(_, _, host)
                host.on("ui_value_changed", function(object, listener)
                    listener.log("event " .. object:component("UiInputField").text)
                end)
                host.on("ui_submit", function(object, listener)
                    listener.log("submit event " .. object.id)
                end)
                host.on("lock", function(_, listener)
                    local field = listener.find("name"):component("UiInputField")
                    field:set_text("Eve")
                    listener.log("set " .. field.text)
                    field:set_interactable(false)
                end)
            end,
            on_update = function(_, _, _, host)
                if host.frame() == 1 then host.emit("lock") end
            end
        }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let devices = rot_scene::input::InputDevices::default();
    let shown = |runtime: &crate::Runtime| {
        let ui = runtime.draw_frame().ui().unwrap();
        let (entry, _) = ui.input_field("name").unwrap();
        ui.input_text(entry).unwrap().to_owned()
    };
    assert_eq!(shown(&runtime), "A", "the authored text");
    let send = |engine: &mut Engine, runtime: &mut crate::Runtime, event: UiInput| {
        engine.dispatch_game_ui(runtime, &event, &devices).unwrap()
    };
    let typed = |text: &str| UiInput::TextChanged("name".into(), text.into());
    let logs = |runtime: &crate::Runtime| -> Vec<String> {
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    };
    assert!(send(&mut engine, &mut runtime, typed("Ad")));
    assert_eq!(runtime.tick(), 0, "typing does not advance the simulation");
    assert_eq!(shown(&runtime), "Ad");
    assert_eq!(logs(&runtime), ["typed Ad", "event Ad"]);
    assert!(
        !send(&mut engine, &mut runtime, typed("Ad")),
        "the same text is not a change"
    );
    assert!(
        !send(&mut engine, &mut runtime, typed("seven77")),
        "over the limit"
    );
    assert!(!send(&mut engine, &mut runtime, typed("a\nb")), "two lines");
    assert!(send(&mut engine, &mut runtime, typed("Adam")));
    assert_eq!(
        shown(&runtime),
        "ADAM",
        "the owner's correction is what is shown"
    );
    assert_eq!(logs(&runtime), ["typed Adam", "event ADAM"]);

    assert!(send(
        &mut engine,
        &mut runtime,
        UiInput::Submit("name".into())
    ));
    assert_eq!(logs(&runtime), ["submitted ADAM", "submit event name"]);
    assert_eq!(runtime.tick(), 0);
    // A click is not accepted for an Input Field, nor text for a missing object.
    assert!(!send(
        &mut engine,
        &mut runtime,
        UiInput::Click("name".into())
    ));
    assert!(!send(
        &mut engine,
        &mut runtime,
        UiInput::TextChanged("missing".into(), "x".into())
    ));
    assert!(!send(
        &mut engine,
        &mut runtime,
        UiInput::Submit("canvas".into())
    ));

    // A script's own set_text validates and raises no callback; disabling refuses input.
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    let lines = logs(&runtime);
    // The log holds only the last tick; the stored text shows what the script set.
    assert_eq!(
        runtime.draw_frame().ui().unwrap().overrides["name-input"]
            .text
            .as_deref(),
        Some("Eve")
    );
    assert!(
        lines.iter().all(|line| !line.starts_with("typed")),
        "{lines:?}"
    );
    assert!(runtime
        .draw_frame()
        .ui()
        .unwrap()
        .input_field("name")
        .is_none());
    assert!(!send(&mut engine, &mut runtime, typed("Bob")));
    assert!(!send(
        &mut engine,
        &mut runtime,
        UiInput::Submit("name".into())
    ));

    // set_text refuses what the field may not hold, with a reason.
    for bad in ["much too long", "a\\nb"] {
        let mut scene = scene.clone();
        attach_file_script(
            &mut scene,
            "canvas",
            "bad",
            "bad-file",
            "Assets/Bad.lua",
            &format!(
                r#"return {{ on_start = function(_, _, host)
                    host.find("name"):component("UiInputField"):set_text("{bad}")
                end }}"#
            ),
            BTreeMap::new(),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let error = match engine.reset_component(&scene, 0) {
            Ok(mut runtime) => engine.step(&mut runtime).unwrap_err(),
            Err(error) => error,
        };
        assert!(
            error.message.contains("one line within max_length"),
            "{bad}: {}",
            error.message
        );
    }
}

#[test]
fn input_field_lua_reads_its_modes_and_sets_only_valid_text() {
    use rot_scene::game_ui::{
        UiCanvas, UiInput, UiInputContentType, UiInputField, UiInputLineType, UiRect,
    };

    for (line_type, content_type, line_name, content_name, multiline) in [
        (
            UiInputLineType::SingleLine,
            UiInputContentType::Standard,
            "single_line",
            "standard",
            false,
        ),
        (
            UiInputLineType::MultiLineSubmit,
            UiInputContentType::Standard,
            "multi_line_submit",
            "standard",
            true,
        ),
        (
            UiInputLineType::MultiLineNewline,
            UiInputContentType::Standard,
            "multi_line_newline",
            "standard",
            true,
        ),
        (
            UiInputLineType::SingleLine,
            UiInputContentType::Password,
            "single_line",
            "password",
            false,
        ),
    ] {
        let mut scene = empty_component_scene("input-modes");
        let mut canvas = simple_object("canvas", None);
        canvas.components.push(ComponentInstance {
            id: "canvas-component".into(),
            enabled: true,
            kind: Component::UiCanvas(UiCanvas::default()),
        });
        let mut object = simple_object("field", Some("canvas"));
        object.components.extend([
            ComponentInstance {
                id: "field-rect".into(),
                enabled: true,
                kind: Component::UiRect(UiRect::default()),
            },
            ComponentInstance {
                id: "field-input".into(),
                enabled: true,
                kind: Component::UiInputField(UiInputField {
                    max_length: UiInputField::MAX_LENGTH,
                    line_type,
                    content_type,
                    ..UiInputField::default()
                }),
            },
        ]);
        scene.objects.extend([canvas, object]);
        attach_file_script(
            &mut scene,
            "field",
            "input-modes",
            "input-modes-file",
            "Assets/InputModes.lua",
            &format!(
                r#"return {{
                    on_value_changed = function(_, _, host)
                        local field = assert(host.self:component("UiInputField"))
                        assert(field.text == "typed")
                        assert(field.line_type == "{line_name}", "line_type")
                        assert(field.content_type == "{content_name}", "content_type")
                        assert(not pcall(function() field.line_type = "single_line" end))
                        assert(not pcall(function() field.content_type = "standard" end))

                        if {multiline} then
                            field:set_text("first\nsecond")
                            assert(field.text == "first\nsecond")
                        else
                            assert(not pcall(function() field:set_text("first\nsecond") end))
                            field:set_text("corrected")
                        end
                        local corrected = field.text
                        for _, bad in ipairs({{"a\tb", "a\r\nb", string.rep("x", 4097)}}) do
                            local ok, err = pcall(function() field:set_text(bad) end)
                            assert(not ok)
                            assert(tostring(err):find("max_length", 1, true))
                            assert(field.text == corrected)
                        end
                        host.log("corrected once")
                    end,
                }}"#
            ),
            BTreeMap::new(),
        );

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let devices = rot_scene::input::InputDevices::default();
        let event = UiInput::TextChanged("field".into(), "typed".into());
        assert!(engine
            .dispatch_game_ui(&mut runtime, &event, &devices)
            .unwrap());
        let frame = runtime.draw_frame().ui().unwrap();
        let (entry, _) = frame.input_field("field").unwrap();
        let expected = if multiline {
            "first\nsecond"
        } else {
            "corrected"
        };
        assert_eq!(frame.input_text(entry), Some(expected));
        assert_eq!(runtime.tick(), 0);
        assert_eq!(runtime.script_logs().len(), 1);
        assert_eq!(runtime.script_logs()[0].message, "corrected once");
    }
}

#[test]
fn input_field_live_patch_replaces_only_text_the_new_mode_refuses() {
    use rot_scene::game_ui::{
        UiCanvas, UiInput, UiInputContentType as Content, UiInputField, UiInputLineType as Line,
        UiRect,
    };

    let mut scene = empty_component_scene("input-live-modes");
    let mut canvas = simple_object("canvas", None);
    canvas.components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    let mut object = simple_object("field", Some("canvas"));
    object.components.extend([
        ComponentInstance {
            id: "field-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "field-input".into(),
            enabled: true,
            kind: Component::UiInputField(UiInputField {
                line_type: Line::MultiLineNewline,
                ..UiInputField::default()
            }),
        },
    ]);
    scene.objects.extend([canvas, object]);
    attach_file_script(
        &mut scene,
        "field",
        "live-input",
        "live-input-file",
        "Assets/LiveInput.lua",
        r#"return { on_value_changed = function(_, _, host)
            host.log(host.self:component("UiInputField").text)
        end }"#,
        BTreeMap::new(),
    );

    let shown = |runtime: &crate::Runtime| {
        let ui = runtime.draw_frame().ui().unwrap();
        let (entry, _) = ui.input_field("field").unwrap();
        ui.input_text(entry).unwrap().to_owned()
    };
    let typed = |text: &str| UiInput::TextChanged("field".into(), text.into());
    let devices = rot_scene::input::InputDevices::default();
    for (line_type, content_type, text, expected) in [
        (Line::SingleLine, Content::Standard, "a\nb", ""),
        (Line::SingleLine, Content::Password, "a\nb", ""),
        (Line::SingleLine, Content::Password, "ab", "ab"),
        (Line::MultiLineSubmit, Content::Standard, "a\nb", "a\nb"),
    ] {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert!(engine
            .dispatch_game_ui(&mut runtime, &typed(text), &devices)
            .unwrap());
        assert_eq!(shown(&runtime), text);

        let mut edited = scene.clone();
        let Component::UiInputField(field) = &mut edited.objects[1].components[1].kind else {
            panic!("input field");
        };
        field.line_type = line_type;
        field.content_type = content_type;
        let patch = LiveComponentPatch::from_scene_diff(&scene, &edited).unwrap();
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        assert_eq!(shown(&runtime), expected, "{line_type:?} {content_type:?}");

        let next = format!("{expected}c");
        assert!(engine
            .dispatch_game_ui(&mut runtime, &typed(&next), &devices)
            .unwrap());
        assert_eq!(shown(&runtime), next);
        assert_eq!(runtime.script_logs().len(), 1);
        assert_eq!(runtime.script_logs()[0].message, next);
        assert_eq!(runtime.tick(), 0);
    }
}

#[test]
fn a_player_scroll_is_stored_and_emitted_and_a_script_sets_it_within_range() {
    use rot_scene::game_ui::{UiCanvas, UiInput, UiLayout, UiRect};

    let mut scene = empty_component_scene("scroll-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("list", Some("canvas")),
        simple_object("plain", Some("canvas")),
        simple_object("observer", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    for (index, scroll) in [(1, true), (2, false)] {
        let id = scene.objects[index].id.clone();
        scene.objects[index].components.extend([
            ComponentInstance {
                id: format!("{id}-rect"),
                enabled: true,
                kind: Component::UiRect(UiRect::default()),
            },
            ComponentInstance {
                id: format!("{id}-layout"),
                enabled: true,
                kind: Component::UiLayout(UiLayout {
                    scroll,
                    ..UiLayout::default()
                }),
            },
        ]);
    }
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        r#"return {
            on_start = function(_, _, host)
                local layout = host.find("list"):component("UiLayout")
                assert(layout.scroll == 0, "it starts at the top")
                host.on("ui_scrolled", function(object, listener)
                    local scroll = object:component("UiLayout").scroll
                    listener.log(string.format("scrolled %s %.2f", object.id, scroll))
                end)
                host.on("top", function(_, listener)
                    local layout = listener.find("list"):component("UiLayout")
                    layout.scroll = 5
                    assert(layout.scroll == 1, "past the end is the end")
                    layout.scroll = -1
                    assert(layout.scroll == 0, "before the start is the start")
                    layout.scroll = 0.75
                    listener.log("set " .. layout.scroll)
                end)
            end,
            on_update = function(_, _, _, host)
                if host.frame() == 1 then host.emit("top") end
            end
        }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let devices = rot_scene::input::InputDevices::default();
    let shown = |runtime: &crate::Runtime| {
        let ui = runtime.draw_frame().ui().unwrap();
        ui.scroll_value(ui.scroll("list").unwrap())
    };
    let logs = |runtime: &crate::Runtime| -> Vec<String> {
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    };
    let mut send = |runtime: &mut crate::Runtime, owner: &str, position: f32| {
        engine
            .dispatch_game_ui(
                runtime,
                &UiInput::Scrolled(owner.into(), position),
                &devices,
            )
            .unwrap()
    };
    assert_eq!(shown(&runtime), None, "nobody has moved it");
    assert!(send(&mut runtime, "list", 0.25));
    assert_eq!(
        runtime.tick(),
        0,
        "scrolling does not advance the simulation"
    );
    assert_eq!(shown(&runtime), Some(0.25));
    assert_eq!(logs(&runtime), ["scrolled list 0.25"]);
    assert!(
        !send(&mut runtime, "list", 0.25),
        "the same position is not a change"
    );
    assert!(
        !send(&mut runtime, "plain", 0.5),
        "a group that does not scroll"
    );
    assert!(!send(&mut runtime, "missing", 0.5));
    assert!(send(&mut runtime, "list", 2.0), "kept to the end");
    assert_eq!(shown(&runtime), Some(1.0));

    // A script's position is stored the same way and raises no event.
    let mut lines = Vec::new();
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
        lines.extend(logs(&runtime));
    }
    assert_eq!(shown(&runtime), Some(0.75));
    assert!(lines.contains(&"set 0.75".to_owned()), "{lines:?}");
    assert!(
        lines.iter().all(|line| !line.starts_with("scrolled")),
        "{lines:?}"
    );

    // A position that is not a number is refused, with a reason.
    let mut scene = scene.clone();
    attach_file_script(
        &mut scene,
        "canvas",
        "bad",
        "bad-file",
        "Assets/Bad.lua",
        r#"return { on_start = function(_, _, host)
            host.find("list"):component("UiLayout").scroll = 0 / 0
        end }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let error = match engine.reset_component(&scene, 0) {
        Ok(mut runtime) => engine.step(&mut runtime).unwrap_err(),
        Err(error) => error,
    };
    assert!(error.message.contains("finite number"), "{}", error.message);
}

#[test]
fn slider_change_stores_the_value_runs_owner_and_emits_without_stepping() {
    use rot_scene::game_ui::{UiCanvas, UiInput, UiRect, UiSlider};

    let mut scene = empty_component_scene("slider-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("volume", Some("canvas")),
        simple_object("observer", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "volume-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "volume-slider".into(),
            enabled: true,
            kind: Component::UiSlider(UiSlider {
                max_value: 10.0,
                value: 2.0,
                whole_numbers: true,
                ..UiSlider::default()
            }),
        },
    ]);
    attach_file_script(
        &mut scene,
        "volume",
        "changed",
        "changed-file",
        "Assets/Volume.lua",
        r#"return { on_value_changed = function(_, _, host)
            assert(host.frame() == 0)
            local slider = assert(host.self:component("UiSlider"))
            assert(slider.min_value == 0 and slider.max_value == 10 and slider.interactable)
            host.log("owner saw " .. slider.value)
            if slider.value == 7 then
                -- A script may correct the value; that does not call back again.
                slider:set_value(8.4)
                assert(slider.value == 8)
            end
        end }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        r#"return {
            on_start = function(_, _, host)
                host.on("ui_value_changed", function(object, listener)
                    assert(object.id == "volume")
                    listener.log("event saw " .. object:component("UiSlider").value)
                end)
                host.on("lock", function(_, listener)
                    local slider = listener.find("volume"):component("UiSlider")
                    slider:set_value(1000)
                    slider:set_interactable(false)
                end)
            end,
            on_update = function(_, _, _, host)
                if host.frame() == 1 then host.emit("lock") end
            end
        }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let devices = rot_scene::input::InputDevices::default();
    let shown = |runtime: &crate::Runtime| {
        let ui = runtime.draw_frame().ui().unwrap();
        let (entry, _) = ui.slider("volume").unwrap();
        ui.slider_value(entry).unwrap()
    };
    assert_eq!(shown(&runtime), 2.0);
    fn send(
        engine: &mut Engine,
        runtime: &mut crate::Runtime,
        devices: &rot_scene::input::InputDevices,
        value: f32,
    ) -> bool {
        engine
            .dispatch_game_ui(
                runtime,
                &UiInput::ValueChanged("volume".into(), value),
                devices,
            )
            .unwrap()
    }
    // 4.6 rounds to 5 with Whole Numbers; the same value again is not a change.
    assert!(send(&mut engine, &mut runtime, &devices, 4.6));
    assert_eq!(runtime.tick(), 0);
    assert_eq!(shown(&runtime), 5.0);
    let logs = |runtime: &crate::Runtime| -> Vec<String> {
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    };
    assert_eq!(logs(&runtime), ["owner saw 5.0", "event saw 5.0"]);
    assert!(!send(&mut engine, &mut runtime, &devices, 5.2));
    assert!(send(&mut engine, &mut runtime, &devices, 7.0));
    assert_eq!(
        shown(&runtime),
        8.0,
        "the owner's correction is what is shown"
    );
    assert_eq!(logs(&runtime), ["owner saw 7.0", "event saw 8.0"]);
    assert!(send(&mut engine, &mut runtime, &devices, -50.0));
    assert_eq!(shown(&runtime), 0.0);
    // A Button's click is not accepted for a Slider, nor a value for a missing object.
    assert!(!engine
        .dispatch_game_ui(&mut runtime, &UiInput::Click("volume".into()), &devices)
        .unwrap());
    assert!(!send(&mut engine, &mut runtime, &devices, 3.0) || shown(&runtime) == 3.0);
    assert!(!engine
        .dispatch_game_ui(
            &mut runtime,
            &UiInput::ValueChanged("missing".into(), 1.0),
            &devices
        )
        .unwrap());
    assert_eq!(runtime.tick(), 0);

    // A script's own set_value clamps and raises no callback; disabling refuses input.
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    let ui = runtime.draw_frame().ui().unwrap();
    assert!(ui.slider("volume").is_none(), "not interactable any more");
    let before = runtime.script_logs().len();
    assert!(!send(&mut engine, &mut runtime, &devices, 4.0));
    assert_eq!(runtime.script_logs().len(), before);
}

#[test]
fn toggle_change_stores_the_state_runs_owner_and_resets_to_authored() {
    use rot_scene::game_ui::{UiCanvas, UiInput, UiRect, UiToggle};

    let mut scene = empty_component_scene("toggle-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("mute", Some("canvas")),
        simple_object("observer", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "mute-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "mute-toggle".into(),
            enabled: true,
            kind: Component::UiToggle(UiToggle {
                is_on: true,
                ..UiToggle::default()
            }),
        },
    ]);
    attach_file_script(
        &mut scene,
        "mute",
        "changed",
        "changed-file",
        "Assets/Mute.lua",
        r#"return { on_value_changed = function(_, _, host)
            local toggle = assert(host.self:component("UiToggle"))
            assert(toggle.interactable)
            host.log("owner saw " .. tostring(toggle.is_on))
        end }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        r#"return {
            on_start = function(_, _, host)
                host.on("ui_value_changed", function(object, listener)
                    listener.log("event saw " .. tostring(object:component("UiToggle").is_on))
                end)
            end,
            on_update = function(_, _, _, host)
                local toggle = host.find("mute"):component("UiToggle")
                if host.frame() == 1 then
                    -- A script's own change shows and calls nobody back.
                    toggle:set_on(true)
                    assert(toggle.is_on)
                elseif host.frame() == 2 then
                    toggle:set_interactable(false)
                end
            end
        }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let devices = rot_scene::input::InputDevices::default();
    let shown = |runtime: &crate::Runtime| {
        let ui = runtime.draw_frame().ui().unwrap();
        let (entry, _) = ui.toggle("mute").unwrap();
        ui.toggle_on(entry).unwrap()
    };
    let logs = |runtime: &crate::Runtime| -> Vec<String> {
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    };
    fn send(
        engine: &mut Engine,
        runtime: &mut crate::Runtime,
        devices: &rot_scene::input::InputDevices,
        value: f32,
    ) -> bool {
        engine
            .dispatch_game_ui(
                runtime,
                &UiInput::ValueChanged("mute".into(), value),
                devices,
            )
            .unwrap()
    }
    assert!(shown(&runtime), "it starts as authored");
    // The state it already shows is not a change.
    assert!(!send(&mut engine, &mut runtime, &devices, 1.0));
    assert!(send(&mut engine, &mut runtime, &devices, 0.0));
    assert!(!shown(&runtime));
    assert_eq!(
        runtime.tick(),
        0,
        "a change does not advance the simulation"
    );
    assert_eq!(logs(&runtime), ["owner saw false", "event saw false"]);
    // A Toggle takes no click.
    assert!(!engine
        .dispatch_game_ui(&mut runtime, &UiInput::Click("mute".into()), &devices)
        .unwrap());

    // The script turns it back on: shown, and no callback ran for it.
    engine.step(&mut runtime).unwrap();
    assert!(shown(&runtime));
    assert!(logs(&runtime).is_empty(), "{:?}", logs(&runtime));
    // Not interactable: it leaves the interactive rows and refuses input.
    engine.step(&mut runtime).unwrap();
    assert!(runtime.draw_frame().ui().unwrap().toggle("mute").is_none());
    assert!(!send(&mut engine, &mut runtime, &devices, 0.0));

    // A new Play starts from the authored state.
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(send(&mut engine, &mut runtime, &devices, 0.0));
    assert!(!shown(&runtime));
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(shown(&runtime));
}

#[test]
fn a_toggle_group_keeps_one_on_and_tells_each_changed_toggle() {
    use rot_scene::game_ui::{UiCanvas, UiInput, UiRect, UiToggle};

    let mut scene = empty_component_scene("group-test");
    scene.objects.push(simple_object("canvas", None));
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    // Easy, Normal and Hard are one choice; Hints is on its own and Red is
    // in another group.
    for (id, group, on) in [
        ("easy", "difficulty", false),
        ("normal", "difficulty", true),
        ("hard", "difficulty", false),
        ("hints", "", true),
        ("red", "team", true),
    ] {
        let mut object = simple_object(id, Some("canvas"));
        object.components.extend([
            ComponentInstance {
                id: format!("{id}-rect"),
                enabled: true,
                kind: Component::UiRect(UiRect::default()),
            },
            ComponentInstance {
                id: format!("{id}-toggle"),
                enabled: true,
                kind: Component::UiToggle(UiToggle {
                    is_on: on,
                    group: group.into(),
                    ..UiToggle::default()
                }),
            },
        ]);
        scene.objects.push(object);
        attach_file_script(
            &mut scene,
            id,
            &format!("{id}-script"),
            &format!("{id}-file"),
            &format!("Assets/{id}.lua"),
            r#"return { on_value_changed = function(_, _, host)
                local toggle = host.self:component("UiToggle")
                local others = ""
                for _, id in ipairs({"easy", "normal", "hard"}) do
                    if host.find(id):component("UiToggle").is_on then others = others .. id .. " " end
                end
                host.log(host.self.id .. " " .. tostring(toggle.is_on) .. " [" .. toggle.group .. "] on: " .. others)
            end }"#,
            BTreeMap::new(),
        );
    }
    scene.objects.push(simple_object("observer", None));
    attach_file_script(
        &mut scene,
        "observer",
        "observed",
        "observed-file",
        "Assets/Observer.lua",
        r#"return { on_start = function(_, _, host)
            host.on("ui_value_changed", function(object, listener)
                listener.log("event " .. object.id)
            end)
        end }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let devices = rot_scene::input::InputDevices::default();
    let on = |runtime: &crate::Runtime| -> Vec<&'static str> {
        let ui = runtime.draw_frame().ui().unwrap();
        ["easy", "normal", "hard", "hints", "red"]
            .into_iter()
            .filter(|id| {
                let (entry, _) = ui.toggle(id).unwrap();
                ui.toggle_on(entry).unwrap()
            })
            .collect()
    };
    let logs = |runtime: &crate::Runtime| -> Vec<String> {
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    };
    fn send(
        engine: &mut Engine,
        runtime: &mut crate::Runtime,
        devices: &rot_scene::input::InputDevices,
        owner: &str,
        value: f32,
    ) -> bool {
        engine
            .dispatch_game_ui(
                runtime,
                &UiInput::ValueChanged(owner.into(), value),
                devices,
            )
            .unwrap()
    }
    assert_eq!(on(&runtime), ["normal", "hints", "red"]);
    // Hard on: Normal goes off. The clicked toggle hears first, then the one
    // switched off, and both already see the whole group as it now is.
    assert!(send(&mut engine, &mut runtime, &devices, "hard", 1.0));
    assert_eq!(on(&runtime), ["hard", "hints", "red"]);
    assert_eq!(
        logs(&runtime),
        [
            "hard true [difficulty] on: hard ",
            "event hard",
            "normal false [difficulty] on: hard ",
            "event normal",
        ]
    );
    // The one that is on stays on; nothing runs.
    assert!(!send(&mut engine, &mut runtime, &devices, "hard", 0.0));
    assert_eq!(on(&runtime), ["hard", "hints", "red"]);
    // Easy on: only Hard was on, so only Hard is told.
    assert!(send(&mut engine, &mut runtime, &devices, "easy", 1.0));
    assert_eq!(on(&runtime), ["easy", "hints", "red"]);
    assert_eq!(
        logs(&runtime),
        [
            "easy true [difficulty] on: easy ",
            "event easy",
            "hard false [difficulty] on: easy ",
            "event hard",
        ]
    );
    // A toggle without a group turns off freely and touches no group.
    assert!(send(&mut engine, &mut runtime, &devices, "hints", 0.0));
    assert_eq!(on(&runtime), ["easy", "red"]);
    assert_eq!(logs(&runtime), ["hints false [] on: easy ", "event hints"]);
    assert_eq!(runtime.tick(), 0);
}

#[test]
fn set_on_in_a_toggle_group_follows_the_click_rule() {
    use rot_scene::game_ui::{UiCanvas, UiRect, UiToggle};

    let mut scene = empty_component_scene("group-script-test");
    scene.objects.push(simple_object("canvas", None));
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    for (id, group, on) in [
        ("easy", "difficulty", false),
        ("normal", "difficulty", true),
        ("hard", "difficulty", false),
        ("hints", "", true),
        ("red", "team", true),
    ] {
        let mut object = simple_object(id, Some("canvas"));
        object.components.extend([
            ComponentInstance {
                id: format!("{id}-rect"),
                enabled: true,
                kind: Component::UiRect(UiRect::default()),
            },
            ComponentInstance {
                id: format!("{id}-toggle"),
                enabled: true,
                kind: Component::UiToggle(UiToggle {
                    is_on: on,
                    group: group.into(),
                    ..UiToggle::default()
                }),
            },
        ]);
        scene.objects.push(object);
    }
    scene.objects.push(simple_object("director", None));
    attach_file_script(
        &mut scene,
        "director",
        "director-script",
        "director-file",
        "Assets/Director.lua",
        r#"return { on_update = function(_, _, _, host)
            local function toggle(id) return host.find(id):component("UiToggle") end
            if host.frame() == 1 then
                -- On, as a click: the one that was on in its group turns off.
                toggle("hard"):set_on(true)
                assert(toggle("hard").is_on and not toggle("normal").is_on)
            elseif host.frame() == 2 then
                -- Off, as a click: the one that is on in a group stays on;
                -- a toggle without a group turns off.
                toggle("hard"):set_on(false)
                toggle("hints"):set_on(false)
            end
        end }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let on = |runtime: &crate::Runtime| -> Vec<&'static str> {
        let ui = runtime.draw_frame().ui().unwrap();
        ["easy", "normal", "hard", "hints", "red"]
            .into_iter()
            .filter(|id| {
                let (entry, _) = ui.toggle(id).unwrap();
                ui.toggle_on(entry).unwrap()
            })
            .collect()
    };
    assert_eq!(on(&runtime), ["normal", "hints", "red"]);
    engine.step(&mut runtime).unwrap();
    assert!(
        runtime.script_logs().is_empty(),
        "{:?}",
        runtime.script_logs()
    );
    assert_eq!(on(&runtime), ["hard", "hints", "red"]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(on(&runtime), ["hard", "red"]);
}

#[test]
fn a_language_set_from_lua_reaches_keyed_texts_and_scripts() {
    use rot_scene::game_ui::{UiCanvas, UiRect, UiText};

    let mut scene = empty_component_scene("locale-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("play", Some("canvas")),
        simple_object("quit", Some("canvas")),
        simple_object("title", Some("canvas")),
        simple_object("director", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    for (index, id, text, key) in [
        (1, "play", "Play", "menu.play"),
        (2, "quit", "Quit", "menu.quit"),
        (3, "title", "Rot Yard", ""),
    ] {
        scene.objects[index].components.extend([
            ComponentInstance {
                id: format!("{id}-rect"),
                enabled: true,
                kind: Component::UiRect(UiRect::default()),
            },
            ComponentInstance {
                id: format!("{id}-text"),
                enabled: true,
                kind: Component::UiText(UiText {
                    text: text.into(),
                    key: key.into(),
                    ..UiText::default()
                }),
            },
        ]);
    }
    attach_file_script(
        &mut scene,
        "director",
        "languages",
        "languages-file",
        "Assets/Languages.lua",
        r#"return {
            on_start = function(_, _, host)
                assert(host.locale.language() == "" and host.locale.text("menu.play") == nil)
                host.locale.add("fr", { ["menu.play"] = "Jouer" })
                host.locale.add("de", { ["menu.play"] = "Spielen", ["menu.quit"] = "Beenden" })
                host.locale.add("fr", { ["hud.score"] = "Points" })
                host.locale.set("fr")
                -- The same callback already reads what it staged.
                assert(host.locale.language() == "fr")
                assert(host.locale.text("menu.play") == "Jouer")
                assert(host.locale.text("hud.score") == "Points")
                assert(host.locale.text("menu.quit") == nil)
            end,
            on_update = function(_, _, _, host)
                local frame = host.frame()
                if frame == 1 then
                    host.locale.set("de")
                elseif frame == 2 then
                    host.find("play"):component("UiText"):set_text("Weiter")
                elseif frame == 3 then
                    host.locale.set("")
                end
                host.log(host.locale.language() .. ":" .. tostring(host.locale.text("menu.quit")))
            end
        }"#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // What the three Texts show, as the Canvas paints them.
    let shown = |runtime: &crate::Runtime| -> [String; 3] {
        let ui = runtime.draw_frame().ui().unwrap();
        let text_of = |id: &str| {
            ui.plan
                .layers
                .iter()
                .flat_map(|layer| &layer.rows)
                .flat_map(|row| &row.elements)
                .find_map(|element| match element {
                    rot_scene::game_ui::UiElement::Text { id: found, value } if found == id => {
                        Some(ui.text(found, value).into_owned())
                    }
                    _ => None,
                })
                .unwrap()
        };
        [
            text_of("play-text"),
            text_of("quit-text"),
            text_of("title-text"),
        ]
    };
    let log = |runtime: &crate::Runtime| runtime.script_logs()[0].message.clone();
    // French after start: Play is translated, Quit has no French string.
    assert_eq!(shown(&runtime), ["Jouer", "Quit", "Rot Yard"]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), ["Spielen", "Beenden", "Rot Yard"]);
    assert_eq!(
        log(&runtime),
        "de:Beenden",
        "the callback sees its own change"
    );
    // A script's own text wins over the language.
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), ["Weiter", "Beenden", "Rot Yard"]);
    // No language: the authored text, except where a script set it.
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), ["Weiter", "Quit", "Rot Yard"]);
    assert_eq!(log(&runtime), ":nil");
}

#[test]
fn the_language_survives_a_scene_load() {
    use rot_scene::game_ui::{UiCanvas, UiRect, UiText};

    let mut title = empty_component_scene("title");
    title.objects.push(simple_object("director", None));
    attach_file_script(
        &mut title,
        "director",
        "languages",
        "languages-file",
        "Assets/Languages.lua",
        r#"return {
            on_start = function(_, _, host)
                host.locale.add("fr", { ["hud.lives"] = "Vies" })
                host.locale.set("fr")
            end,
            on_update = function(_, _, _, host) host.load_scene("level") end,
        }"#,
        BTreeMap::new(),
    );
    let mut level = empty_component_scene("level");
    level.objects.extend([
        simple_object("canvas", None),
        simple_object("lives", Some("canvas")),
    ]);
    level.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    level.objects[1].components.extend([
        ComponentInstance {
            id: "lives-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "lives-text".into(),
            enabled: true,
            kind: Component::UiText(UiText {
                text: "Lives".into(),
                key: "hud.lives".into(),
                ..UiText::default()
            }),
        },
    ]);
    attach_file_script(
        &mut level,
        "lives",
        "hud",
        "hud-file",
        "Assets/Hud.lua",
        r#"return { on_start = function(_, _, host)
            host.log(host.locale.language() .. " " .. host.locale.text("hud.lives"))
        end }"#,
        BTreeMap::new(),
    );

    let level_file = "Levels/level.scene.json";
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(
            &title,
            0,
            false,
            crate::SceneSession::new(
                vec![
                    ("Levels/title.scene.json".into(), title.id.clone()),
                    (level_file.into(), level.id.clone()),
                ],
                "Levels/title.scene.json".into(),
            ),
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_scene_request(),
        Some(crate::SceneRequest::Load(level_file.into()))
    );
    // The level may start in another Engine and Lua VM.
    let mut level_engine = Engine::new(Limits::default()).unwrap();
    let runtime = level_engine
        .reset_component_with_session(
            &level,
            0,
            false,
            runtime.scene_session_for(level_file.into()),
        )
        .unwrap();
    assert_eq!(runtime.script_logs()[0].message, "fr Vies");
    let ui = runtime.draw_frame().ui().unwrap();
    assert_eq!(
        ui.strings.get("hud.lives").map(String::as_str),
        Some("Vies"),
        "the first frame of the new scene already has the language"
    );
}

#[test]
fn bad_locale_requests_fail_and_change_nothing() {
    use rot_scene::game_ui::{UiCanvas, UiRect, UiText};
    for (call, reason) in [
        ("host.locale.set('fr')", "Unknown language"),
        ("host.locale.add('', { a = 'b' })", "1 to 32 bytes"),
        ("host.locale.add(string.rep('l', 33), { a = 'b' })", "1 to 32 bytes"),
        ("host.locale.add('fr', { [''] = 'b' })", "1 to 128 bytes"),
        ("host.locale.add('fr', { [string.rep('k', 129)] = 'b' })", "1 to 128 bytes"),
        ("host.locale.add('fr', { a = 3 })", "key = string"),
        ("host.locale.add('fr', { 'first' })", "key = string"),
        ("host.locale.add('fr', { a = string.rep('x', 16385) })", "longer than a Text allows"),
        (
            "local t = {} for i = 1, 4097 do t['k' .. i] = 'v' end host.locale.add('fr', t)",
            "at most 4096 strings",
        ),
        (
            "for i = 1, 65 do host.locale.add('l' .. i, { a = 'b' }) end",
            "at most 64 languages",
        ),
        (
            "host.locale.add('fr', { ['menu.play'] = 'Jouer' }) host.locale.set('fr') error('later')",
            "later",
        ),
    ] {
        let mut scene = empty_component_scene("locale-errors");
        scene.objects.extend([
            simple_object("canvas", None),
            simple_object("play", Some("canvas")),
        ]);
        scene.objects[0].components.push(ComponentInstance {
            id: "canvas-component".into(),
            enabled: true,
            kind: Component::UiCanvas(UiCanvas::default()),
        });
        scene.objects[1].components.extend([
            ComponentInstance {
                id: "play-rect".into(),
                enabled: true,
                kind: Component::UiRect(UiRect::default()),
            },
            ComponentInstance {
                id: "play-text".into(),
                enabled: true,
                kind: Component::UiText(UiText {
                    text: "Play".into(),
                    key: "menu.play".into(),
                    ..UiText::default()
                }),
            },
        ]);
        attach_file_script(
            &mut scene,
            "play",
            "bad",
            "bad-file",
            "Assets/Bad.lua",
            &format!("return {{ on_update = function(_, _, _, host) {call} end }}"),
            BTreeMap::new(),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(reason), "{call}: {}", error.message);
        assert!(
            runtime.draw_frame().ui().unwrap().strings.is_empty(),
            "{call}: a failed tick changes no language"
        );
    }
}

#[test]
fn canvas_script_updates_commit_and_reveal_nested_ui_atomically() {
    use rot_scene::game_ui::{UiCanvas, UiImage, UiRect, UiText};

    let mut scene = empty_component_scene("canvas-test");
    scene.objects.extend([
        simple_object("root", None),
        simple_object("hidden", Some("root")),
        simple_object("score", Some("hidden")),
        simple_object("health", Some("root")),
        simple_object("controller", None),
    ]);
    scene.objects[1].enabled = false;
    let mut add = |owner: usize, id: &str, kind| {
        scene.objects[owner].components.push(ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        });
    };
    add(0, "canvas", Component::UiCanvas(UiCanvas::default()));
    add(1, "parent-rect", Component::UiRect(UiRect::default()));
    add(2, "score-rect", Component::UiRect(UiRect::default()));
    add(
        2,
        "score-text",
        Component::UiText(UiText {
            text: "Authored".into(),
            ..UiText::default()
        }),
    );
    add(3, "health-rect", Component::UiRect(UiRect::default()));
    add(3, "health-image", Component::UiImage(UiImage::default()));
    attach_file_script(
        &mut scene,
        "controller",
        "controller-script",
        "controller-src",
        "Assets/Controller.lua",
        r#"
            local text, image, hidden
            return {
                on_start = function(_, _, host)
                    text = assert(host.find("score"):component("UiText"))
                    image = assert(host.find("health"):component("UiImage", "health-image"))
                    hidden = assert(host.find("hidden"))
                end,
                on_update = function(_, _, _, host)
                    if host.frame() == 1 then
                        text:set_text("Coins: 3")
                        text:set_color({0.25, 0.5, 1, 0.7})
                        image:set_fill(0.5)
                        image:set_color({1, 0, 0})
                        hidden:set_enabled(true)
                        assert(text.text == "Authored" and image.fill == 1)
                    elseif host.frame() == 2 then
                        assert(text.text == "Coins: 3" and image.fill == 0.5)
                        hidden:set_enabled(false)
                    else
                        hidden:set_enabled(true)
                        text:set_text("Discard")
                        image:set_fill(0)
                        error("discard staged changes")
                    end
                end,
            }
        "#,
        BTreeMap::new(),
    );

    let visible = |runtime: &crate::Runtime| {
        runtime.draw_frame().ui().unwrap().plan.layers[0]
            .rows
            .iter()
            .flat_map(|row| &row.elements)
            .map(|element| element.id().to_owned())
            .collect::<Vec<_>>()
    };
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(visible(&runtime), ["health-image"]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(visible(&runtime), ["score-text", "health-image"]);
    let committed = runtime.draw_frame().ui().unwrap().overrides.clone();
    assert_eq!(committed["score-text"].text.as_deref(), Some("Coins: 3"));
    assert_eq!(committed["score-text"].color, Some([0.25, 0.5, 1.0, 0.7]));
    assert_eq!(committed["health-image"].fill, Some(0.5));
    assert_eq!(committed["health-image"].color, Some([1.0, 0.0, 0.0, 1.0]));
    let mut edited = scene.objects[2].components[1].clone();
    let Component::UiText(style) = &mut edited.kind else {
        unreachable!()
    };
    style.font_size = 48.0;
    let patch = LiveComponentPatch {
        components: vec![("score".into(), edited)],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    assert_eq!(runtime.draw_frame().ui().unwrap().overrides, committed);

    engine.step(&mut runtime).unwrap();
    assert_eq!(visible(&runtime), ["health-image"]);
    assert!(engine
        .step(&mut runtime)
        .unwrap_err()
        .message
        .contains("discard staged changes"));
    assert_eq!(runtime.tick(), 2);
    assert_eq!(visible(&runtime), ["health-image"]);
    assert_eq!(runtime.draw_frame().ui().unwrap().overrides, committed);
    assert!(!scene.objects[1].enabled);
    let Component::UiText(authored) = &scene.objects[2].components[1].kind else {
        unreachable!()
    };
    assert_eq!(authored.text, "Authored");
}

#[test]
fn lua_binding_event_commits_with_input_and_a_failed_tick_does_not_capture() {
    use rot_scene::input::{GamepadButton, GamepadEvent, GamepadFrame, KeyEventAccumulator};

    let mut scene = empty_component_scene("rebind");
    scene.objects.push(simple_object("actor", None));
    scene.actions = serde_json::from_value(serde_json::json!({
        "jump": {"kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]}}
    }))
    .unwrap();
    attach_file_script(
        &mut scene,
        "actor",
        "input",
        "controls",
        "Assets/controls.lua",
        r#"return {
          on_start = function(_, _, h)
            assert(h.bindings("jump")[1] == "key:space")
            h.on("binding_changed", function(change, h)
              assert(change.action == "jump" and change.slot == 1)
              assert(change.source == "gamepad:east" or change.source == "gamepad:west")
              assert(h.bindings("jump")[1] == change.source)
              local pose = h.self.transform
              pose.translation[1] = 7
              h.self:set_transform(pose)
            end)
            h.capture_binding("jump", 1)
          end,
          on_update = function(_, _, _, h)
            assert(h.gamepad_connected())
            if h.frame() == 1 then
              h.capture_binding("jump", 1)
            else
              h.reset_bindings()
              error("discard reset request")
            end
          end
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    input.binding_command(runtime.take_binding_command().unwrap());
    input.gamepad_frame(&GamepadFrame {
        connected: true,
        events: vec![GamepadEvent::Button(GamepadButton::East, true)],
        ..Default::default()
    });
    let mut devices = input.take_devices();
    let frame = input.take_snapshot().into_frame();
    engine
        .step_with_device_input(&mut runtime, &frame, None, &devices)
        .unwrap();
    input.commit_binding_change(devices.binding_change.take().unwrap());
    assert_eq!(runtime.object_translation("actor").unwrap()[0], 7.0);
    input.binding_command(runtime.take_binding_command().unwrap());
    input.gamepad_frame(&GamepadFrame {
        connected: true,
        events: vec![GamepadEvent::Button(GamepadButton::West, true)],
        ..Default::default()
    });
    let devices = input.take_devices();
    assert_eq!(
        devices.binding_change.as_ref().unwrap().source.id(),
        "gamepad:west"
    );
    let frame = input.take_snapshot().into_frame();
    assert!(engine
        .step_with_device_input(&mut runtime, &frame, None, &devices)
        .is_err());
    assert!(runtime.take_binding_command().is_none());
    assert_eq!(
        input.effective_bindings().sources("jump").unwrap()[0].id(),
        "gamepad:east"
    );
    assert_eq!(
        runtime.input_bindings().sources("jump").unwrap()[0].id(),
        "gamepad:east"
    );
    assert_eq!(runtime.authoring_snapshot().actions, scene.actions);
}

#[test]
fn startup_and_reload_observe_gamepad_and_publish_only_successful_binding_commands() {
    use rot_scene::input::{
        BindingCommand, CaptureTarget, GamepadButton, GamepadEvent, GamepadFrame,
        KeyEventAccumulator,
    };

    let mut scene = empty_component_scene("input-lifecycle");
    scene.objects.push(simple_object("actor", None));
    scene.actions = serde_json::from_value(serde_json::json!({
        "jump": {"kind":{"type":"button","keys":["space"]}}
    }))
    .unwrap();
    attach_file_script(
        &mut scene,
        "actor",
        "input",
        "controls",
        "Assets/controls.lua",
        r#"return { on_start = function(_, _, h)
            if h.gamepad_connected() then h.capture_binding("jump", 1) end
        end }"#,
        BTreeMap::new(),
    );
    let capture = BindingCommand::Capture(CaptureTarget {
        action: "jump".into(),
        slot: 1,
    });
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut headless = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(headless.take_binding_command(), None);
    let mut runtime = engine
        .reset_component_with_gamepad(&scene, 0, true)
        .unwrap();
    assert_eq!(runtime.take_binding_command(), Some(capture.clone()));

    let reload = |engine: &mut Engine, runtime: &mut crate::Runtime, body| {
        let mut file = scene.script_files["controls"].clone();
        file.text = format!("return {{ on_start = function(_, _, h) {body} end }}");
        engine.reload_component_file(runtime, "controls", file)
    };
    assert!(reload(
        &mut engine,
        &mut runtime,
        r#"assert(h.gamepad_connected()); h.capture_binding("jump", 1)"#
    )
    .unwrap());
    assert_eq!(runtime.take_binding_command(), Some(capture.clone()));
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    input.binding_command(capture);
    input.gamepad_frame(&GamepadFrame {
        connected: true,
        events: vec![GamepadEvent::Button(GamepadButton::East, true)],
        ..Default::default()
    });
    let devices = input.take_devices();
    let frame = input.take_snapshot().into_frame();
    engine
        .step_with_device_input(&mut runtime, &frame, None, &devices)
        .unwrap();
    let source =
        |runtime: &crate::Runtime| runtime.input_bindings().sources("jump").unwrap()[0].id();
    assert_eq!(source(&runtime), "gamepad:east");

    runtime.observe_gamepad_connection(false);
    let error = reload(
        &mut engine,
        &mut runtime,
        "assert(not h.gamepad_connected()); h.reset_bindings(); error('reject replacement')",
    )
    .unwrap_err();
    assert!(error.message.contains("reject replacement"));
    assert_eq!(runtime.take_binding_command(), None);
    assert_eq!(source(&runtime), "gamepad:east");
    assert!(reload(
        &mut engine,
        &mut runtime,
        "assert(not h.gamepad_connected()); h.reset_bindings()"
    )
    .unwrap());
    assert_eq!(runtime.take_binding_command(), Some(BindingCommand::Reset));
    assert_eq!(source(&runtime), "key:space");
    assert_eq!(runtime.authoring_snapshot().actions, scene.actions);
}

#[test]
fn cursor_requests_commit_atomically_and_mouse_position_is_a_tick_snapshot() {
    use rot_scene::input::{ActionFrame, CursorSettings, MousePosition};

    let mut scene = empty_component_scene("mouse");
    scene.objects.push(simple_object("subject", None));
    attach_file_script(
        &mut scene,
        "subject",
        "mouse-script",
        "mouse-source",
        "Assets/mouse.lua",
        r#"return {
            on_start = function(_, _, h)
                assert(h.mouse_position() == nil)
                h.set_cursor_locked(true)
            end,
            on_update = function(t, _, _, h)
                if h.frame() == 1 then
                    local x, y, u, v = h.mouse_position()
                    assert(x == 160 and y == 30 and u == 0.5 and v == 0.125)
                    t.translation[1] = u + v
                    h.set_cursor_visible(false)
                else
                    h.set_cursor_locked(false)
                    h.set_cursor_visible(true)
                    error("discard cursor writes")
                end
            end
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(
        runtime.cursor_settings(),
        CursorSettings {
            locked: true,
            visible: true
        }
    );
    engine
        .step_with_pointer_input(
            &mut runtime,
            &ActionFrame::default(),
            Some(MousePosition {
                pixels: [160.0, 30.0],
                normalized: [0.5, 0.125],
            }),
        )
        .unwrap();
    assert_eq!(runtime.object_translation("subject").unwrap()[0], 0.625);
    assert_eq!(
        runtime.cursor_settings(),
        CursorSettings {
            locked: true,
            visible: false
        }
    );
    assert!(engine.step(&mut runtime).is_err());
    assert_eq!(runtime.tick(), 1);
    assert_eq!(
        runtime.cursor_settings(),
        CursorSettings {
            locked: true,
            visible: false
        }
    );
}

#[test]
fn saved_play_check_reopens_and_replays_fractional_device_axes() {
    use crate::play_check::{
        self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection, Status,
    };
    use rot_scene::input::{ActionFrame, ActionValue};
    use rot_scene::StateValue;
    use std::sync::{atomic::AtomicBool, Arc};

    let mut scene = empty_component_scene("mouse-replay");
    scene.objects.push(simple_object("subject", None));
    scene.actions = serde_json::from_value(serde_json::json!({
        "look": {"kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"x"}},
        "move": {"kind":{"type":"axis1d","negative":[],"positive":[],"gamepad":"left_x"}}
    }))
    .unwrap();
    attach_file_script(
        &mut scene,
        "subject",
        "look-script",
        "look-source",
        "Assets/look.lua",
        r#"return {on_update=function(t, _, _, h)
            assert(not h.gamepad_connected())
            t.translation[1] = t.translation[1] + h.axis("look")
            t.translation[2] = t.translation[2] + h.axis("move")
        end}"#,
        BTreeMap::new(),
    );
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "b".repeat(64), 16_666_667)
            .unwrap();
    let case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "Mouse orbit".into(),
        identity: identity.clone(),
        frames: vec![
            ActionFrame(BTreeMap::from([(
                "look".into(),
                ActionValue::Axis1d { value: 2.75 },
            )])),
            ActionFrame(BTreeMap::from([(
                "move".into(),
                ActionValue::Axis1d { value: 0.625 },
            )])),
            ActionFrame(BTreeMap::from([(
                "look".into(),
                ActionValue::Axis1d { value: -0.375 },
            )])),
        ],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "subject".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3([2.375, 0.625, 0.0]),
                tolerance: None,
            },
        }],
        scene_load: None,
    };
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("case.json");
    std::fs::write(&path, case.encode().unwrap()).unwrap();
    let reopened = PlayCheck::decode(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(reopened.frames, case.frames);
    let report = play_check::run_component(
        &scene,
        &reopened,
        identity,
        &Default::default(),
        Arc::new(AtomicBool::new(false)),
    );
    assert_eq!(report.status, Status::Passed, "{report:?}");
    assert_eq!(report.completed_tick, 3);
}

#[test]
fn declared_defaults_references_tags_and_prefab_lifecycle_follow_committed_world() {
    use rot_scene::component_scene::RuntimePrefab;

    let mut scene = empty_component_scene("spawn-prefab");
    scene.objects.extend([
        simple_object("host", None),
        simple_object("renamed-target", None),
    ]);
    scene.objects[1].name = "Renamed Target".into();
    scene.objects[1].tags.push("find-me".into());
    attach_file_script(
        &mut scene,
        "host",
        "host-script",
        "host-src",
        "Assets/host.lua",
        r#"
        local root
        return {
            properties = {
                speed = 2, label = "first", active = true, offset = {3, 1, 0},
                target = "object", prefab = "prefab", unassigned = "sound",
            },
            on_start = function(pose, props, host)
                assert(props.speed == 2 and props.label == "saved" and props.active)
                assert(props.offset[1] == 3 and props.offset[2] == 1 and props.offset[3] == 0)
                assert(props.unassigned == nil and props.deleted == nil)
                assert(props.target.name == "Renamed Target" and props.target:has_tag("find-me"))
                assert(host.find_with_tag("find-me").id == props.target.id)
                pose.translation[1] = props.speed
                root = host.spawn(props.prefab, pose, props.target)
                assert(root.id == nil and #host.find_all_with_tag("find-me") == 1)
            end,
            on_update = function(_, props, dt, host)
                if host.frame() == 1 then
                    local tagged = host.find_all_with_tag("find-me")
                    assert(#tagged == 3 and tagged[1].id == props.target.id)
                    assert(root.parent.id == props.target.id and #root:children() == 1)
                    assert(root:has_tag("find-me") and root:children()[1]:has_tag("find-me"))
                    host.destroy(root)
                else
                    assert(#host.find_all_with_tag("find-me") == 1)
                end
            end,
        }
        "#,
        BTreeMap::from([
            ("label".into(), PropertyValue::Text("saved".into())),
            (
                "target".into(),
                PropertyValue::ObjectRef(Some("renamed-target".into())),
            ),
            (
                "prefab".into(),
                PropertyValue::PrefabRef(Some("crate".into())),
            ),
            ("deleted".into(), PropertyValue::Number(15.0)),
        ]),
    );
    let mut prefab = empty_component_scene("marker");
    prefab.objects.extend([
        simple_object("marker", None),
        simple_object("label", Some("marker")),
    ]);
    for object in &mut prefab.objects {
        object.tags.push("find-me".into());
    }
    prefab.objects[1].components.push(ComponentInstance {
        id: "mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0; 4],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    });
    attach_file_script(
        &mut prefab,
        "marker",
        "child-script",
        "child-src",
        "Assets/child.lua",
        r#"
        local initialized = false
        return {
            properties = { other = "object", sound = "sound" },
            on_enable = function(_, _, host) host.log("prefab enabled") end,
            on_start = function(_, props, host)
                assert(props.other.id == host.self:children()[1].id)
                assert(props.other:component("MeshRenderer") ~= nil)
                assert(host.self.parent.name == "Renamed Target")
                host.on("hello", function() initialized = true end)
                host.emit("hello")
                host.play_sound("sound")
                host.log("prefab started")
            end,
            on_update = function()
                assert(initialized)
            end,
            on_disable = function(_, _, host) host.log("prefab disabled") end,
            on_destroy = function(_, _, host) host.log("prefab destroyed") end,
        }
        "#,
        BTreeMap::from([
            (
                "other".into(),
                PropertyValue::ObjectRef(Some("label".into())),
            ),
            (
                "sound".into(),
                PropertyValue::SoundRef(rot_scene::SoundRef {
                    asset_id: Some("prefab-wav".into()),
                    gain: 1.0,
                    playback: Default::default(),
                }),
            ),
        ]),
    );
    scene
        .runtime_prefabs
        .insert("crate".into(), RuntimePrefab::new("crate", prefab).unwrap());
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let spawned = run.component_scene().unwrap();
    assert_eq!(
        run.object_translation("rot-prefab-1"),
        Some([2.0, 0.0, 0.0])
    );
    assert_eq!(spawned.objects.len(), 4);
    assert_eq!(spawned.objects[3].parent.as_deref(), Some("rot-prefab-1"));
    engine.step(&mut run).unwrap();
    assert_eq!(run.component_scene().unwrap().objects.len(), 2);
    let logs: Vec<_> = run
        .script_logs()
        .iter()
        .map(|log| log.message.as_str())
        .collect();
    assert_eq!(
        logs,
        [
            "prefab enabled",
            "prefab started",
            "prefab disabled",
            "prefab destroyed"
        ]
    );
    assert_eq!(run.audio_batch().unwrap().cues[0].asset_id, "prefab-wav");
    engine.step(&mut run).unwrap();
}

#[test]
fn events_deliver_payloads_across_scripts_support_off_and_prune_on_reload() {
    let mut scene = empty_component_scene("events");
    scene.objects.push(simple_object("sender", None));
    scene.objects.push(simple_object("listener", None));
    scene.objects.push(simple_object("target", None));

    attach_file_script(
        &mut scene,
        "listener",
        "listener-script",
        "listener-src",
        "Scripts/listener.lua",
        r#"
        local sub_id, seen_tag, seen_n, seen_target
        return {
            on_start = function(transform, props, host)
                seen_n = 0
                sub_id = host.on("ping", function(payload, sub_host)
                    seen_n = seen_n + payload.delta
                    seen_tag = payload.tag
                    seen_target = payload.who and payload.who.id or ""
                    local pose = sub_host.self.transform
                    pose.translation[1] = seen_n
                    pose.translation[2] = payload.meta.count
                    sub_host.self:set_transform(pose)
                    if payload.unsub then
                        sub_host.off(sub_id)
                    end
                    sub_host.log("got:" .. tostring(seen_tag) .. ":" .. tostring(seen_target))
                end)
            end,
        }
        "#,
        BTreeMap::new(),
    );

    attach_file_script(
        &mut scene,
        "sender",
        "sender-script",
        "sender-src",
        "Scripts/sender.lua",
        r#"
        local ticks = 0
        return {
            on_update = function(transform, props, dt, host)
                ticks = ticks + 1
                local who = host.find("target")
                host.emit("ping", {
                    delta = ticks,
                    tag = "hit",
                    who = who,
                    meta = { count = 7 },
                    unsub = ticks == 2,
                })
            end,
        }
        "#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.object_translation("listener"),
        Some([1.0, 7.0, 0.0])
    );
    assert_eq!(runtime.script_logs().len(), 1);
    assert_eq!(runtime.script_logs()[0].message, "got:hit:target");

    // Second step unsubscribes inside listener.
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.object_translation("listener"),
        Some([3.0, 7.0, 0.0])
    );

    // Third step no longer fires listener.
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.object_translation("listener"),
        Some([3.0, 7.0, 0.0])
    );
    assert!(runtime.script_logs().is_empty());

    // Reloading listener prunes stale subscriptions and binds replacement on_start cleanly.
    let replacement = ScriptFile {
        asset_id: "asset-listener-src".into(),
        path: "Scripts/listener.lua".into(),
        text: r#"
        return {
            on_start = function(transform, props, host)
                host.on("ping", function(payload, sub_host)
                    local pose = sub_host.self.transform
                    pose.translation[3] = payload.delta * 10
                    sub_host.self:set_transform(pose)
                end)
            end,
        }
        "#
        .into(),
    };
    assert!(engine
        .reload_component_file(&mut runtime, "listener-src", replacement)
        .unwrap());
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.object_translation("listener"),
        Some([3.0, 7.0, 40.0])
    );
}

#[test]
fn events_enforce_nested_emit_depth_limit() {
    let mut scene = empty_component_scene("event-depth");
    scene.objects.push(simple_object("loop", None));
    attach_file_script(
        &mut scene,
        "loop",
        "loop-script",
        "loop-src",
        "Scripts/loop.lua",
        r#"
        return {
            on_start = function(transform, props, host)
                host.on("recurse", function(_, h) h.emit("recurse", nil) end)
            end,
            on_update = function(transform, props, dt, host)
                host.emit("recurse", nil)
            end,
        }
        "#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let err = engine.step(&mut runtime).unwrap_err();
    assert_eq!(err.code, DiagnosticCode::Runtime);
    assert!(err.message.contains("depth exceeded limit"));
}

#[test]
fn coroutines_schedule_waits_frames_seconds_stop_reload_and_enforce_budgets() {
    let mut scene = empty_component_scene("coroutines");
    scene.objects.push(simple_object("actor", None));
    scene.objects.push(simple_object("native", None));

    attach_file_script(
        &mut scene,
        "actor",
        "actor-script",
        "actor-src",
        "Scripts/actor.lua",
        r#"
        return {
            on_start = function(transform, props, host)
                host.start_coroutine(function()
                    local p = host.self.transform
                    p.translation[1] = 1
                    host.self:set_transform(p)
                    host.wait_frames(2)
                    p = host.self.transform
                    p.translation[1] = 2
                    host.self:set_transform(p)
                    host.wait(0.25)
                    p = host.self.transform
                    p.translation[1] = 3
                    host.self:set_transform(p)
                end)
                local to_cancel = host.start_coroutine(function()
                    host.wait_frames(1)
                    local p = host.self.transform
                    p.translation[2] = 99
                    host.self:set_transform(p)
                end)
                host.stop_coroutine(to_cancel)
            end,
        }
        "#,
        BTreeMap::new(),
    );

    attach_file_script(
        &mut scene,
        "native",
        "native-script",
        "native-src",
        "Scripts/native.lua",
        r#"
        local co = coroutine.create(function(step_val)
            coroutine.yield(step_val * 2)
            return step_val * 3
        end)
        return {
            on_update = function(transform)
                local ok, val = coroutine.resume(co, 5)
                if ok and val then
                    transform.translation[1] = val
                end
            end,
        }
        "#,
        BTreeMap::new(),
    );

    // fixed_dt = 0.1s => wait(0.25) resumes on the 3rd subsequent tick (0.3s >= 0.25s).
    let mut engine = Engine::new(Limits {
        fixed_dt: 0.1,
        ..Limits::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.object_translation("actor"), Some([1.0, 0.0, 0.0]));

    engine.step(&mut runtime).unwrap(); // tick 1: frames remaining 2->1; native co -> 10
    assert_eq!(runtime.object_translation("actor"), Some([1.0, 0.0, 0.0]));
    assert_eq!(runtime.object_translation("native"), Some([10.0, 0.0, 0.0]));

    engine.step(&mut runtime).unwrap(); // tick 2: frames remaining 1->0 -> resumes to wait(0.25)
    assert_eq!(runtime.object_translation("actor"), Some([2.0, 0.0, 0.0]));
    assert_eq!(runtime.object_translation("native"), Some([15.0, 0.0, 0.0]));

    engine.step(&mut runtime).unwrap(); // tick 3: 0.1s
    engine.step(&mut runtime).unwrap(); // tick 4: 0.2s
    assert_eq!(runtime.object_translation("actor"), Some([2.0, 0.0, 0.0]));

    engine.step(&mut runtime).unwrap(); // tick 5: 0.3s >= 0.25s -> resumes & sets 3!
    assert_eq!(runtime.object_translation("actor"), Some([3.0, 0.0, 0.0]));

    // Test infinite-loop instruction limit inside BOTH host.start_coroutine and coroutine.create!
    for bad_code in [
        "return { on_start = function(t, p, host) host.start_coroutine(function() while true do end end) end }",
        "return { on_start = function() local c = coroutine.create(function() while true do end end); coroutine.resume(c) end }",
    ] {
        let mut bad_scene = empty_component_scene("inf-co");
        bad_scene.objects.push(simple_object("bad", None));
        attach_file_script(
            &mut bad_scene,
            "bad",
            "bad-script",
            "bad-src",
            "Scripts/bad.lua",
            bad_code,
            BTreeMap::new(),
        );
        let mut lim_engine = Engine::new(Limits::default()).unwrap();
        let err = lim_engine.reset_component(&bad_scene, 0).unwrap_err();
        assert_eq!(err.code, DiagnosticCode::InstructionLimit);
    }

    // Live reload cancels old active coroutines.
    let mut reload_scene = empty_component_scene("reload-co");
    reload_scene.objects.push(simple_object("actor", None));
    attach_file_script(
        &mut reload_scene,
        "actor",
        "actor-script",
        "actor-src",
        "Scripts/actor.lua",
        r#"
        return {
            on_start = function(t, p, host)
                host.start_coroutine(function()
                    host.wait_frames(2)
                    local pose = host.self.transform
                    pose.translation[2] = 77
                    host.self:set_transform(pose)
                end)
            end,
        }
        "#,
        BTreeMap::new(),
    );
    let mut rt = engine.reset_component(&reload_scene, 0).unwrap();
    engine.step(&mut rt).unwrap();
    assert!(engine
        .reload_component_file(
            &mut rt,
            "actor-src",
            ScriptFile {
                asset_id: "asset-actor-src".into(),
                path: "Scripts/actor.lua".into(),
                text: "return { on_start = function() end }".into(),
            },
        )
        .unwrap());
    engine.step(&mut rt).unwrap();
    assert_eq!(rt.object_translation("actor"), Some([0.0, 0.0, 0.0]));
}

#[test]
fn component_handles_and_logs_mutate_runtime_components_and_reflect_in_draw_frame() {
    let mut scene = empty_component_scene("components");
    let mut root = simple_object("root", None);
    root.transform.translation = [10.0, 0.0, 0.0];
    scene.objects.push(root);

    let mut prop = simple_object("prop", Some("root"));
    prop.transform.translation = [0.0, 2.0, 0.0];
    prop.components.push(ComponentInstance {
        id: "prop-mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0, 1.0, 1.0, 1.0],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    });
    prop.components.push(ComponentInstance {
        id: "prop-light".into(),
        enabled: true,
        kind: Component::Light {
            color: [1.0, 1.0, 1.0],
            intensity: 2.0,
            kind: LightKind::Point {
                range: 5.0,
                shadow: Default::default(),
            },
            affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        },
    });
    scene.objects.push(prop);

    let mut cam = simple_object("cam", None);
    cam.components.push(ComponentInstance {
        id: "main-cam".into(),
        enabled: true,
        kind: Component::Camera {
            priority: 0,
            output: None,
            view: CameraView::transform_perspective(60.0),
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    });
    scene.objects.push(cam);
    scene.gameplay_camera = Some("main-cam".into());

    let mut hidden = simple_object("hidden", None);
    hidden.enabled = false;
    hidden.components.push(ComponentInstance {
        id: "hidden-mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [0.5, 0.5, 0.5, 1.0],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    });
    scene.objects.push(hidden);

    attach_file_script(
        &mut scene,
        "root",
        "ctrl",
        "ctrl-src",
        "Scripts/ctrl.lua",
        r#"
        local tick = 0
        return {
            on_start = function(transform, props, host)
                local kids = host.self:children()
                assert(#kids == 1 and kids[1].id == "prop")
                assert(kids[1].parent.id == "root")
                local wt = kids[1].world_transform
                assert(math.abs(wt.translation[1] - 10) < 1e-4)
                assert(math.abs(wt.translation[2] - 2) < 1e-4)
                host.log("started")
            end,
            on_update = function(transform, props, dt, host)
                tick = tick + 1
                local prop = host.find("prop")
                local mesh = prop:component("MeshRenderer")
                local light = prop:component("Light")
                local cam_obj = host.find("cam")
                local cam = cam_obj:component("Camera")
                local hidden = host.find("hidden")
                if tick == 1 then
                    mesh:set_tint({0.25, 0.5, 0.75})
                    light:set_color({0.1, 0.2, 0.3})
                    light:set_intensity(4.5)
                    cam:set_fov(45)
                    hidden:set_enabled(true)
                    host.warn("adjusted visuals")
                elseif tick == 2 then
                    mesh:set_enabled(false)
                    light:set_enabled(false)
                    cam:set_enabled(false)
                end
            end,
        }
        "#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.script_logs().len(), 1);
    assert_eq!(runtime.script_logs()[0].level, ScriptLogLevel::Info);
    assert_eq!(runtime.script_logs()[0].message, "started");
    assert_eq!(runtime.draw_frame().scene().objects.len(), 1);

    // Tick 1: tint, light color/intensity, camera FOV, hidden object re-enabled.
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.draw_frame().scene().objects.len(), 2);
    assert_eq!(
        runtime.draw_frame().scene().objects[0].color,
        [0.25, 0.5, 0.75, 1.0]
    );
    let draw_light = runtime
        .draw_frame()
        .hierarchy()
        .unwrap()
        .lighting()
        .light("prop-light")
        .unwrap();
    assert_eq!(draw_light.color, [0.1, 0.2, 0.3]);
    assert_eq!(draw_light.intensity, 4.5);
    assert_eq!(
        runtime.transform_camera().unwrap().projection,
        rot_scene::component_scene::TransformProjection::Perspective {
            vertical_fov_degrees: 45.0
        }
    );
    assert_eq!(runtime.script_logs().len(), 1);
    assert_eq!(runtime.script_logs()[0].level, ScriptLogLevel::Warning);
    assert_eq!(runtime.script_logs()[0].message, "adjusted visuals");

    let saved = runtime.updated_component_scene().unwrap();
    assert!(
        saved
            .objects
            .iter()
            .find(|o| o.id == "hidden")
            .unwrap()
            .enabled
    );

    // Tick 2: MeshRenderer, Light, and Camera disabled cleanly (only hidden cube stays visible).
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.draw_frame().scene().objects.len(), 1);
    assert_eq!(runtime.draw_frame().scene().objects[0].id, "hidden");
    assert!(runtime.transform_camera().is_none());
    let disabled_light = runtime
        .draw_frame()
        .hierarchy()
        .unwrap()
        .lighting()
        .light("prop-light");
    assert!(disabled_light.is_none());
}

#[test]
fn component_sandbox_blocks_unsafe_globals_and_library_mutation() {
    let mut scene = empty_component_scene("sandbox");
    scene.objects.push(simple_object("actor", None));
    attach_file_script(
        &mut scene,
        "actor",
        "actor-script",
        "actor-src",
        "Scripts/sandbox.lua",
        r#"
        return {
            on_start = function(t, p, host)
                if io or os or debug or package or load or loadfile or dofile
                    or xpcall or not pcall or _G or setmetatable or getmetatable
                    or not math.random or not math.randomseed or string.dump
                then
                    host.warn("leak")
                else
                    local x = math.abs(-3)
                    local s = string.upper("ok")
                    local tbl = { 2, 1 }
                    table.sort(tbl)
                    for _, v in ipairs(tbl) do x = x + v end
                    t.translation[1] = x
                    host.log(s)
                end
            end,
        }
        "#,
        BTreeMap::new(),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.object_translation("actor"), Some([6.0, 0.0, 0.0]));
    assert_eq!(runtime.script_logs().len(), 1);
    assert_eq!(runtime.script_logs()[0].level, ScriptLogLevel::Info);
    assert_eq!(runtime.script_logs()[0].message, "OK");

    // Mutating shared library tables or host fails.
    for mutation in [
        "math.min = nil; return { on_start = function() end }",
        "return { on_start = function(t, p, host) host.log = nil end }",
    ] {
        let mut s = empty_component_scene("ro");
        s.objects.push(simple_object("a", None));
        attach_file_script(
            &mut s,
            "a",
            "s",
            "src",
            "Scripts/ro.lua",
            mutation,
            BTreeMap::new(),
        );
        assert!(engine.reset_component(&s, 0).is_err());
    }
}

/// P5B-136: editor scripts can write and read Assets files; a game script
/// gets none of it. Neither the `editor` table nor any file call on `host`
/// reaches a game script's environment.
#[test]
fn game_scripts_have_no_editor_table_or_file_calls() {
    let mut scene = empty_component_scene("no-files");
    scene.objects.push(simple_object("actor", None));
    attach_file_script(
        &mut scene,
        "actor",
        "actor-script",
        "actor-src",
        "Scripts/no_files.lua",
        r#"
        return {
            on_start = function(t, p, host)
                local found = {}
                if editor ~= nil then found[#found + 1] = "editor" end
                for _, name in ipairs({ "write_asset", "read_asset", "write", "read",
                    "open", "file", "files", "execute" }) do
                    if host[name] ~= nil then found[#found + 1] = "host." .. name end
                end
                if io or os or package or load or dofile or loadfile then
                    found[#found + 1] = "library"
                end
                if #found == 0 then host.log("none") else host.warn(table.concat(found, " ")) end
            end,
        }
        "#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let logs: Vec<_> = runtime
        .script_logs()
        .iter()
        .map(|log| (log.level, log.message.as_str()))
        .collect();
    assert_eq!(logs, [(ScriptLogLevel::Info, "none")]);
}

fn build_10k_script_scene(mutate_transforms: bool) -> ComponentScene {
    let mut scene = empty_component_scene("bench-10k");
    scene.script_files.insert(
        "mover".into(),
        ScriptFile {
            asset_id: "asset-mover".into(),
            path: "Scripts/mover.lua".into(),
            text: if mutate_transforms {
                r#"
                return {
                    on_update = function(transform, props, dt)
                        transform.translation[1] = transform.translation[1] + dt
                    end,
                }
                "#
                .into()
            } else {
                r#"
                local acc = 0
                return {
                    on_update = function(transform, props, dt)
                        acc = acc + dt
                    end,
                }
                "#
                .into()
            },
        },
    );
    scene.objects.reserve(10_000);
    for i in 0..10_000 {
        let id = format!("o{i:05}");
        let mut node = simple_object(&id, None);
        node.components.push(ComponentInstance {
            id: format!("s{i:05}"),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object(id),
                    source_id: "mover".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
        scene.objects.push(node);
    }
    scene
}

fn measure_10k_workload(mutate_transforms: bool, capture: bool) -> (f64, f64) {
    let scene = build_10k_script_scene(mutate_transforms);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut samples_ms = Vec::with_capacity(60);
    for frame in 0..70 {
        let start = Instant::now();
        if capture {
            engine.begin_script_profile();
        }
        engine.step(&mut runtime).unwrap();
        let report = capture.then(|| engine.finish_script_profile());
        if frame >= 10 {
            samples_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        if let Some(report) = report {
            assert_eq!(report.totals.calls, 10_000);
            assert_eq!(report.rows.len(), 1);
            assert_eq!(
                report.rows[0].callback,
                crate::script_profile::Callback::Update
            );
            assert_eq!(report.rows[0].owners.len(), 4);
            assert!(!report.detail_limited);
        }
    }
    assert_eq!(runtime.tick(), 70);
    let expected_x = if mutate_transforms {
        (runtime.tick() as f64 * Limits::default().fixed_dt) as f32
    } else {
        0.0
    };
    for id in ["o00000", "o09999"] {
        let [x, y, z] = runtime.object_translation(id).unwrap();
        assert!((x - expected_x).abs() < 1e-5 && y == 0.0 && z == 0.0);
    }
    samples_ms.sort_by(f64::total_cmp);
    let p50 = samples_ms[samples_ms.len() / 2];
    let p95 = samples_ms[(samples_ms.len() * 95) / 100];
    (p50, p95)
}

#[test]
fn batch_transform_validation_rejects_bad_vectors_and_allows_valid_replacement() {
    let mut base = empty_component_scene("batch-xform-validate");
    base.objects.push(simple_object("a", None));
    attach_file_script(
        &mut base,
        "a",
        "sa",
        "src",
        "Scripts/a.lua",
        r#"
        return {
            on_update = function(transform)
                transform.translation = { 1, 2, 3 }
            end,
        }
        "#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&base, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("a"), Some([1.0, 2.0, 3.0]));
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("a"), Some([1.0, 2.0, 3.0]));

    for bad_body in [
        "transform.translation.x = 1",
        "transform.translation[4] = 1",
        "transform.translation[0] = 1",
        "transform.translation = { [3]=3, [1]=1, [2]=2, x=1 }",
        "transform.translation[1] = 'oops'",
        "transform.translation[1] = 1/0",
        "transform.translation[1] = 0/0",
        "transform.translation[1] = 10001",
        "transform.rotation[2] = 1/0",
        "transform.scale[3] = 0",
        "transform.translation = { 1, 2 }",
    ] {
        let mut s = empty_component_scene("batch-xform-bad");
        s.objects.push(simple_object("a", None));
        attach_file_script(
            &mut s,
            "a",
            "sa",
            "src",
            "Scripts/a.lua",
            &format!("return {{ on_update = function(transform) {bad_body} end }}"),
            BTreeMap::new(),
        );
        let mut rt = engine.reset_component(&s, 0).unwrap();
        let err = engine.step(&mut rt).unwrap_err();
        assert_eq!(err.code, DiagnosticCode::InvalidOutput, "{bad_body}: {err}");
        assert_eq!(err.binding_id.as_deref(), Some("sa"), "{bad_body}: {err}");
    }
}

#[test]
#[ignore = "release performance benchmark for 10,000 script updates per frame <= 2 ms budget"]
fn bench_10k_script_updates_per_frame() {
    let (logic_p50, logic_p95) = measure_10k_workload(false, false);
    let (xform_p50, xform_p95) = measure_10k_workload(true, false);
    println!("10k scripts (logic-only): p50={logic_p50:.3} ms, p95={logic_p95:.3} ms");
    println!("10k scripts (transform-write): p50={xform_p50:.3} ms, p95={xform_p95:.3} ms");
    assert!(
        logic_p50 <= 2.0,
        "10k logic scripts exceeded 2.0 ms p50 budget: {logic_p50:.3} ms"
    );
    assert!(
        xform_p50 <= 2.0,
        "10k transform scripts exceeded 2.0 ms p50 budget: {xform_p50:.3} ms"
    );
}

#[test]
#[ignore = "release profiling overhead against the standard 10,000-script workloads"]
fn bench_10k_script_profile_capture() {
    for (label, mutate_transforms) in [("logic-only", false), ("transform-write", true)] {
        let (p50, p95) = measure_10k_workload(mutate_transforms, true);
        println!("10k profiled scripts ({label}): p50={p50:.3} ms, p95={p95:.3} ms");
    }
}

#[test]
#[ignore = "release measurement of shared Lua session writes"]
fn bench_10k_global_mutations() {
    let mut scene = build_10k_script_scene(false);
    scene.script_files.get_mut("mover").unwrap().text = r#"
        return {
            on_start = function(_, _, host)
                host.globals.totals = host.globals.totals or {seconds = 0}
            end,
            on_update = function(_, _, dt, host)
                local totals = host.globals.totals
                totals.seconds = totals.seconds + dt
            end,
        }
    "#
    .into();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    let mut samples_ms: Vec<_> = (0..60)
        .map(|_| {
            let start = Instant::now();
            engine.step(&mut runtime).unwrap();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    samples_ms.sort_by(f64::total_cmp);
    assert_eq!(runtime.tick(), 70);
    println!(
        "10k scripts (nested global write): p50={:.3} ms, p95={:.3} ms",
        samples_ms[30], samples_ms[57]
    );
}

#[test]
fn live_patch_breaks_shared_batch_arguments_for_only_the_edited_slot() {
    use rot_scene::PropertyValue;

    let mut scene = empty_component_scene("shared-batch-args");
    for owner in ["a", "b"] {
        scene.objects.push(simple_object(owner, None));
        attach_file_script(
            &mut scene,
            owner,
            &format!("script-{owner}"),
            "move",
            "Scripts/move.lua",
            "return { on_update = function(t, p) t.translation[1] = p.x or 1 end }",
            BTreeMap::new(),
        );
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let mut edited = scene.clone();
    let Component::Script { binding, .. } = &mut edited.objects[1].components[0].kind else {
        panic!("expected script");
    };
    binding
        .properties
        .insert("x".into(), PropertyValue::Number(3.0));
    let patch = LiveComponentPatch::from_scene_diff(&scene, &edited).unwrap();
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("a"), Some([1.0, 0.0, 0.0]));
    assert_eq!(runtime.object_translation("b"), Some([3.0, 0.0, 0.0]));

    // A variadic script can read the host even with only three named parameters.
    scene.script_files.get_mut("move").unwrap().text =
        "return { on_update = function(t, p, dt, ...) local host = ...; host.log('updated') end }"
            .into();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.script_logs().len(), 2);
}

#[test]
fn live_component_patch_updates_transforms_props_visuals_and_keeps_state() {
    use rot_scene::{DisplayProfile, Light, OpaqueMaterial, PropertyValue};

    let mut scene = empty_component_scene("live-patch");
    let mut runner = simple_object("runner", None);
    runner.components.push(ComponentInstance {
        id: "runner-mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0, 1.0, 1.0, 1.0],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    });
    let mut prop = simple_object("prop", None);
    let sun = Light::directional(None);
    prop.components.push(ComponentInstance {
        id: "sun".into(),
        enabled: true,
        kind: Component::Light {
            color: sun.color,
            intensity: 2.0,
            kind: sun.kind,
            affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        },
    });
    scene.objects.push(runner);
    scene.objects.push(prop);
    attach_file_script(
        &mut scene,
        "runner",
        "s-runner",
        "runner-src",
        "Scripts/runner.lua",
        r#"
        local starts = 0
        local counter = 0
        local saved_light = nil
        return {
            on_start = function(t, props, host)
                starts = starts + 1
                saved_light = host.find("prop"):component("Light")
                saved_light:set_intensity(9.0)
                host.start_coroutine(function()
                    host.wait_frames(2)
                    host.log("co:" .. tostring(counter))
                end)
            end,
            on_update = function(t, props, dt, host)
                counter = counter + 1
                t.translation[1] = t.translation[1] + props.step_size
                host.log("tick:" .. tostring(counter) .. ":" .. tostring(starts) .. ":" .. tostring(saved_light.intensity))
            end,
        }
        "#,
        BTreeMap::from([("step_size".into(), PropertyValue::Number(1.0))]),
    );

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.tick(), 1);
    assert_eq!(runtime.object_translation("runner"), Some([1.0, 0.0, 0.0]));
    assert_eq!(
        runtime
            .draw_frame()
            .hierarchy()
            .unwrap()
            .lighting()
            .light("sun")
            .unwrap()
            .intensity,
        9.0
    );

    // Live patch: move `prop`, update `runner`'s `step_size` to 3.0, update sun intensity to 5.0,
    // toggle mesh tint, and change display background without restarting Play.
    let mut patched = scene.clone();
    patched.objects[1].transform.translation = [4.0, 5.0, 6.0];
    let Component::Script { binding, .. } = &mut patched.objects[0].components[1].kind else {
        panic!("script component");
    };
    binding
        .properties
        .insert("step_size".into(), PropertyValue::Number(3.0));
    let Component::MeshRenderer { tint, .. } = &mut patched.objects[0].components[0].kind else {
        panic!("mesh component");
    };
    *tint = [0.25, 0.5, 0.75, 1.0];
    let Component::Light { intensity, .. } = &mut patched.objects[1].components[0].kind else {
        panic!("light component");
    };
    *intensity = 5.0;
    patched.materials.insert(
        "mat".into(),
        OpaqueMaterial {
            tint: [0.1, 0.2, 0.3],
            ..OpaqueMaterial::default()
        },
    );
    patched.display = DisplayProfile::surface_hdr();

    let patch = LiveComponentPatch::from_scene_diff(&scene, &patched)
        .expect("value edits produce live patch");
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    assert_eq!(runtime.tick(), 1, "tick must not reset on live patch");
    assert!(runtime.script_logs().is_empty(), "logs must not replay");
    assert_eq!(
        runtime.object_translation("runner"),
        Some([1.0, 0.0, 0.0]),
        "unchanged object keeps live script pose"
    );
    assert_eq!(runtime.object_translation("prop"), Some([4.0, 5.0, 6.0]));
    assert_eq!(
        runtime
            .draw_frame()
            .hierarchy()
            .unwrap()
            .lighting()
            .light("sun")
            .unwrap()
            .intensity,
        5.0,
        "live light edit supersedes prior Lua override"
    );
    assert_eq!(
        runtime.scene().objects[0].color,
        [0.25, 0.5, 0.75, 1.0],
        "mesh tint updates immediately"
    );
    assert_eq!(runtime.scene().display, DisplayProfile::surface_hdr());
    assert!(runtime.scene().materials.contains_key("mat"));

    // Next tick: script uses new `step_size` = 3.0, retains locals (`starts == 1`, `counter == 2`),
    // retains saved LightHandle seeing 5.0, and resumes coroutine started during `on_start`!
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.tick(), 2);
    assert_eq!(runtime.object_translation("runner"), Some([4.0, 0.0, 0.0]));
    assert!(runtime
        .script_logs()
        .iter()
        .any(|log| log.message == "tick:2:1:5.0"));
    assert!(runtime
        .script_logs()
        .iter()
        .any(|log| log.message == "co:2"));
}

#[test]
fn live_component_patch_diff_returns_none_for_structural_or_sound_edits() {
    use rot_scene::{PropertyValue, SoundPlayback, SoundRef};

    let mut base = empty_component_scene("diff");
    base.objects.push(simple_object("a", None));
    attach_file_script(
        &mut base,
        "a",
        "sa",
        "src",
        "Scripts/a.lua",
        "return { on_update = function() end }",
        BTreeMap::from([("x".into(), PropertyValue::Number(1.0))]),
    );

    let mut added = base.clone();
    added.objects.push(simple_object("b", None));
    assert!(LiveComponentPatch::from_scene_diff(&base, &added).is_none());

    let mut script_toggled = base.clone();
    script_toggled.objects[0].components[0].enabled = false;
    assert!(LiveComponentPatch::from_scene_diff(&base, &script_toggled).is_none());

    let mut added_sound = base.clone();
    let Component::Script { binding, .. } = &mut added_sound.objects[0].components[0].kind else {
        panic!("script");
    };
    binding.properties.insert(
        "sfx".into(),
        PropertyValue::SoundRef(SoundRef {
            asset_id: Some("boom".into()),
            gain: 1.0,
            playback: SoundPlayback::TwoD,
        }),
    );
    assert!(LiveComponentPatch::from_scene_diff(&base, &added_sound).is_none());

    // Value edit produces non-empty live patch.
    let mut tweaked = base.clone();
    tweaked.objects[0].transform.translation[1] = 2.5;
    let patch = LiveComponentPatch::from_scene_diff(&base, &tweaked).unwrap();
    assert!(!patch.is_empty());
}

#[test]
fn a_200_kib_lua_file_loads_and_runs_and_oversize_names_its_limit() {
    let mut code = String::from("local fns = {}\n");
    for index in 0..4_000 {
        code.push_str(&format!(
            "fns[{index}] = function(x) return x + {index} end\n"
        ));
    }
    while code.len() < 200 * 1024 {
        code.push_str("-- padding padding padding padding padding padding padding padding\n");
    }
    code.push_str(
        "return { on_update = function(transform, props, dt, host)\n\
         local pose = transform\n\
         pose.translation[1] = pose.translation[1] + 1\n\
         return pose end }\n",
    );
    assert!(code.len() >= 200 * 1024 && code.len() < rot_scene::MAX_SOURCE_BYTES);
    let mut scene = empty_component_scene("big-script");
    scene.objects.push(simple_object("mover", None));
    attach_file_script(
        &mut scene,
        "mover",
        "big-script",
        "big-src",
        "Scripts/big.lua",
        &code,
        BTreeMap::new(),
    );
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("mover"), Some([2.0, 0.0, 0.0]));

    scene.script_files.get_mut("big-src").unwrap().text =
        "x".repeat(rot_scene::MAX_SOURCE_BYTES + 1);
    let error = scene.validate().unwrap_err().to_string();
    assert!(error.contains("MAX_SOURCE_BYTES"), "{error}");
}

#[test]
fn an_infinite_loop_still_stops_with_a_readable_error_and_reports_its_time() {
    let mut scene = empty_component_scene("spin");
    scene.objects.push(simple_object("bad", None));
    attach_file_script(
        &mut scene,
        "bad",
        "bad-script",
        "bad-src",
        "Scripts/bad.lua",
        "return { on_update = function() while true do end end }",
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let started = Instant::now();
    let error = engine.step(&mut runtime).unwrap_err();
    let elapsed = started.elapsed();
    println!("infinite loop stopped after {elapsed:?} (debug build)");
    assert_eq!(error.code, DiagnosticCode::InstructionLimit);
    assert!(
        error.message.contains("instruction budget"),
        "{}",
        error.message
    );
}

fn project_module(path: &str, text: &str) -> ScriptFile {
    ScriptFile {
        asset_id: "module".into(),
        path: format!("Assets/{path}.lua"),
        text: text.into(),
    }
}

#[test]
fn project_require_shares_values_and_reloads_transitive_dependents() {
    let mut scene = empty_component_scene("require");
    for id in ["a", "b", "unrelated"] {
        scene.objects.push(simple_object(id, None));
    }
    for (id, code) in [
        (
            "a",
            r#"local a = require("Scripts/entry")
            assert(a == require("Scripts/entry"))
            a.count = (a.count or 0) + 1
            return {on_update = function(t) t.translation[1] = a.value + a.count end}"#,
        ),
        (
            "b",
            r#"local a = require("Scripts/entry")
            a.count = (a.count or 0) + 1
            return {on_update = function(t) t.translation[1] = a.value + a.count end}"#,
        ),
        (
            "unrelated",
            "local n = 0; return {on_update = function(t) n = n + 1; t.translation[1] = n end}",
        ),
    ] {
        attach_file_script(
            &mut scene,
            id,
            id,
            id,
            "Assets/attached.lua",
            code,
            BTreeMap::new(),
        );
    }
    for file in [
        project_module("Scripts/entry", r#"return require("Scripts/value")"#),
        project_module("Scripts/value", "return {value = 10}"),
    ] {
        scene.script_modules.insert(file.path.clone(), file);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let positions = |runtime: &crate::Runtime| {
        runtime
            .component_transforms()
            .unwrap()
            .iter()
            .map(|transform| transform.translation[0])
            .collect::<Vec<_>>()
    };
    engine.step(&mut runtime).unwrap();
    assert_eq!(positions(&runtime), [12.0, 12.0, 1.0]);
    assert!(engine
        .reload_project_module(
            &mut runtime,
            project_module("Scripts/value", "return {value = 20}")
        )
        .unwrap());
    engine.step(&mut runtime).unwrap();
    assert_eq!(positions(&runtime), [22.0, 22.0, 2.0]);
    let failure = engine
        .reload_project_module(
            &mut runtime,
            project_module("Scripts/value", "\nerror('broken module')"),
        )
        .unwrap_err();
    assert_eq!(
        failure.source_id.as_deref(),
        Some("Assets/Scripts/value.lua")
    );
    assert_eq!(failure.line, Some(2));
    engine.step(&mut runtime).unwrap();
    assert_eq!(positions(&runtime), [22.0, 22.0, 3.0]);

    let cycle = project_module("Scripts/value", r#"return require("Scripts/entry")"#);
    scene.script_modules.insert(cycle.path.clone(), cycle);
    let failure = engine.reset_component(&scene, 0).unwrap_err();
    assert!(failure.message.contains("Lua module cycle"));
    assert!(failure.message.contains("Assets/Scripts/entry.lua"));
    assert!(failure.message.contains("Assets/Scripts/value.lua"));
}

#[test]
fn project_require_rejects_escapes_and_attributes_callback_errors() {
    let mut scene = empty_component_scene("module-errors");
    scene.objects.push(simple_object("target", None));
    attach_file_script(
        &mut scene,
        "target",
        "target-script",
        "target-file",
        "Assets/target.lua",
        r#"local fails = require("library")
        return {on_update = function()
            fails()
        end}"#,
        BTreeMap::new(),
    );
    let file = project_module(
        "library",
        "\nreturn function()\n    error('callback failure')\nend",
    );
    scene.script_modules.insert(file.path.clone(), file);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let failure = engine.step(&mut runtime).unwrap_err();
    assert_eq!(failure.source_id.as_deref(), Some("Assets/library.lua"));
    assert_eq!(failure.line, Some(3));
    for name in [
        "../library",
        "/library",
        "nested/../../library",
        "library.lua",
        "C:/library",
    ] {
        scene.script_files.get_mut("target-file").unwrap().text =
            format!("return require({name:?})");
        let failure = engine.reset_component(&scene, 0).unwrap_err();
        assert!(
            failure.message.contains("invalid Lua module path"),
            "{failure}"
        );
    }
}

#[test]
fn clock_and_random_replay_and_lifecycle_removes_only_live_objects() {
    use std::sync::atomic::Ordering;

    let mut scene = empty_component_scene("lifecycle");
    scene.objects.push(simple_object("controller", None));
    scene.objects.push(simple_object("parent", None));
    scene
        .objects
        .push(simple_object("first-child", Some("parent")));
    scene
        .objects
        .push(simple_object("second-child", Some("parent")));
    for object in &mut scene.objects[2..] {
        object.name = "Child".into();
    }
    scene.objects[1].enabled = false;
    attach_file_script(
        &mut scene,
        "first-child",
        "child-script",
        "child-file",
        "Assets/child.lua",
        r#"return {
            on_enable = function(t, p, h) h.log("enabled") end,
            on_start = function(t, p, h) h.log("started") end,
            on_disable = function(t, p, h) h.log("disabled") end,
            on_destroy = function(t, p, h) h.log("destroyed") end,
        }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "controller",
        "controller-script",
        "controller-file",
        "Assets/controller.lua",
        r#"return {
            on_start = function(t, p, h)
                assert(h.frame() == 0 and h.time() == 0)
                local children = h.find_all("Child")
                assert(#children == 2 and children[1].id == "first-child" and #h.find_all("unknown") == 0)
            end,
            on_update = function(t, p, dt, h)
                assert(dt == h.dt() and h.time() == h.frame() * dt)
                t.translation[1] = math.random(1, 1000)
                local parent = h.find("parent")
                if h.frame() == 1 or h.frame() == 3 then parent:set_enabled(true) end
                if h.frame() == 2 then parent:set_enabled(false) end
                if h.frame() == 4 then h.destroy(parent) end
                if h.frame() == 5 then assert(parent == nil and #h.find_all("Child") == 0) end
            end,
            on_destroy = function(t, p, h) h.log("stopped") end,
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut sequences = Vec::new();
    for _ in 0..2 {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(runtime.component_scene().unwrap().objects.len(), 4);
        assert!(runtime.script_logs().is_empty());
        let mut rng = Vec::new();
        for expected in [
            &["enabled", "started"][..],
            &["disabled"],
            &["enabled"],
            &["disabled", "destroyed"],
            &[],
        ] {
            engine.step(&mut runtime).unwrap();
            rng.push(runtime.component_transforms().unwrap()[0].translation[0]);
            let logs: Vec<_> = runtime
                .script_logs()
                .iter()
                .map(|entry| entry.message.as_str())
                .collect();
            assert_eq!(logs, expected);
        }
        assert_eq!(runtime.component_scene().unwrap().objects.len(), 1);
        let cancel = engine.cancellation();
        cancel.store(true, Ordering::SeqCst);
        let (logs, error) = engine.stop_components(&runtime);
        assert_eq!(
            logs.iter()
                .map(|entry| entry.message.as_str())
                .collect::<Vec<_>>(),
            ["stopped"]
        );
        assert!(error.is_none(), "{error:?}");
        assert!(engine.stop_components(&runtime).0.is_empty());
        assert!(cancel.load(Ordering::SeqCst));
        cancel.store(false, Ordering::SeqCst);
        sequences.push(rng);
    }
    // The previous bundled Lua 5.4.9 produced these draws after the default Play seed (0, 0).
    assert_eq!(sequences[0], [962.0, 521.0, 940.0, 790.0, 176.0]);
    assert_eq!(sequences[0], sequences[1]);
}

#[test]
fn lua_camera_switch_blends_moving_endpoints_and_commits_only_on_success() {
    use rot_scene::component_scene::CameraView;
    use std::time::Duration;

    let mut scene = empty_component_scene("camera-switch");
    for (id, x, angle, fov, priority) in [
        ("follow", 0.0, 0.0, 40.0, 0),
        ("goal", 10.0, std::f32::consts::PI, 80.0, -10),
    ] {
        let mut object = simple_object(id, None);
        object.transform.translation[0] = x;
        object.transform.rotation[1] = angle;
        object.components.push(ComponentInstance {
            id: format!("{id}-lens"),
            enabled: true,
            kind: Component::Camera {
                output: None,
                view: CameraView::transform_perspective(fov),
                priority,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        });
        scene.objects.push(object);
    }
    attach_file_script(
        &mut scene,
        "follow",
        "director",
        "director",
        "Assets/director.lua",
        r#"return {
            on_update = function(_, _, _, h)
                local follow = h.find("follow")
                local goal = h.find("goal")
                local camera = goal:component("Camera")
                local tick = h.frame()
                for _, object in ipairs({follow, goal}) do
                    local pose = object.transform
                    pose.translation[1] = pose.translation[1] + 1
                    object:set_transform(pose)
                end
                if tick == 1 then
                    assert(h.active_camera().priority == 0)
                    assert(camera.priority == -10)
                    h.set_active_camera(camera, { blend = 10 })
                    assert(h.active_camera().fov == 40)
                elseif tick == 2 then
                    assert(h.active_camera() == camera and camera.priority == 1 and camera.fov == 80)
                elseif tick == 3 then
                    h.set_active_camera(camera, { blend = 0 })
                elseif tick == 4 then
                    camera:set_enabled(false)
                elseif tick == 5 then
                    camera:set_enabled(true)
                    h.set_active_camera(camera, { blend = 10 })
                    error("discard this switch")
                end
            end
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let active = |runtime: &crate::Runtime| {
        runtime
            .draw_frame()
            .active_camera()
            .unwrap()
            .component_id
            .clone()
    };
    assert_eq!(active(&runtime), "follow-lens");
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime), "goal-lens");
    let frame = runtime.draw_frame();
    let blend = frame.camera_blend().unwrap();
    let start = blend.started;
    let quarter = frame
        .blended_camera(start + Duration::from_millis(2500))
        .unwrap();
    let half = frame
        .blended_camera(start + Duration::from_secs(5))
        .unwrap();
    assert_eq!(quarter.eye[0], 2.5625);
    assert_eq!(half.eye[0], 6.0);
    assert!(half.forward[2].abs() < 1e-5);
    assert!((half.forward[0].abs() - 1.0).abs() < 1e-5);
    assert_eq!(
        half.projection,
        rot_scene::component_scene::TransformProjection::Perspective {
            vertical_fov_degrees: 60.0
        }
    );
    assert!(frame
        .blended_camera(start + Duration::from_secs(10))
        .is_none());

    engine.step(&mut runtime).unwrap();
    let blend = runtime.draw_frame().camera_blend().unwrap();
    assert_eq!(blend.started, start);
    assert_eq!(blend.from.eye[0], 2.0);
    assert_eq!(blend.to.eye[0], 12.0);
    assert_eq!(blend.sample(start + Duration::from_secs(5)).eye[0], 7.0);
    engine.step(&mut runtime).unwrap();
    assert!(runtime.draw_frame().camera_blend().is_none());
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime), "follow-lens");
    assert_eq!(
        engine.step(&mut runtime).unwrap_err().code,
        DiagnosticCode::Runtime
    );
    assert_eq!(active(&runtime), "follow-lens");
    assert!(runtime.draw_frame().camera_blend().is_none());
    assert_eq!(runtime.tick(), 4);
    let mut reset = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(active(&reset), "follow-lens");
    let reload = |engine: &mut Engine, runtime: &mut crate::Runtime, body: &str| {
        let mut file = scene.script_files["director"].clone();
        file.text = format!("return {{ on_start = function(_, _, h) {body} end }}");
        engine.reload_component_file(runtime, "director", file)
    };
    assert!(reload(
        &mut engine,
        &mut reset,
        r#"
        local goal = h.find('goal'):component('Camera')
        goal:set_priority(7)
        h.set_active_camera(goal, {blend = 10})
    "#
    )
    .unwrap());
    assert_eq!(active(&reset), "goal-lens");
    assert_eq!(reset.draw_frame().active_camera().unwrap().priority, 7);
    let first_blend = reset.draw_frame().camera_blend().unwrap().clone();
    assert!(reload(
        &mut engine,
        &mut reset,
        r#"
        h.set_active_camera(h.find('follow'):component('Camera'), {blend = 10})
    "#
    )
    .unwrap());
    assert_eq!(active(&reset), "follow-lens");
    let second_blend = reset.draw_frame().camera_blend().unwrap();
    assert_eq!(second_blend.from, first_blend.sample(second_blend.started));
    assert!(second_blend.source_id.is_none());
}

#[test]
fn audio_source_transport_and_positioned_cues_publish_only_on_commit() {
    use rot_scene::component_audio::{AudioSource, SourceAction};
    use rot_scene::SoundRef;
    let mut scene = empty_component_scene("audio-play");
    scene.objects.extend([
        simple_object("sound", None),
        simple_object("listener", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "loop".into(),
        enabled: true,
        kind: Component::AudioSource(AudioSource {
            clip: Some("loop-clip".into()),
            play_on_start: false,
            spatial_blend: 1.0,
            ..AudioSource::default()
        }),
    });
    scene.objects[1].components.push(ComponentInstance {
        id: "ears".into(),
        enabled: true,
        kind: Component::AudioListener,
    });
    let code = r#"
        local source
        return {
            on_start = function(_, _, h)
                source = assert(h.self:component("AudioSource", "loop"))
            end,
            on_update = function(_, _, _, h)
                if h.frame() == 1 then
                    assert(not source.is_playing)
                    source:set_volume(0.25)
                    source:set_pitch(2)
                    source:set_looping(true)
                    source:play()
                    assert(source.volume == 1 and not source.is_playing)
                elseif h.frame() == 2 then
                    assert(source.is_playing and source.looping and source.volume == 0.25 and source.pitch == 2)
                    source:stop()
                    h.play_sound_at("bell", {2, 0, -4}, 0.5)
                else
                    assert(not source.is_playing and source.volume == 0.25)
                    source:play()
                    h.play_sound_at("bell", {-2, 0, -4}, 1)
                    error("discard audio")
                end
            end,
        }
    "#;
    attach_file_script(
        &mut scene,
        "sound",
        "script",
        "audio",
        "Assets/audio.lua",
        code,
        [(
            "bell".into(),
            PropertyValue::SoundRef(SoundRef {
                asset_id: Some("bell".into()),
                gain: 0.8,
                playback: Default::default(),
            }),
        )]
        .into(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations([("loop-clip".into(), 0.25)].into());
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(runtime.audio_batch().is_none());
    let mut recorded = Vec::new();
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
        recorded.push(runtime.audio_batch().unwrap().clone());
    }
    assert_eq!(
        recorded[0]
            .commands
            .iter()
            .map(|command| command.action)
            .collect::<Vec<_>>(),
        [
            SourceAction::SetVolume(0.25),
            SourceAction::SetPitch(2.0),
            SourceAction::SetLooping(true),
            SourceAction::Play
        ]
    );
    assert_eq!(recorded[1].commands[0].action, SourceAction::Stop);
    assert_eq!(recorded[1].cues[0].position, Some([2.0, 0.0, -4.0]));
    assert_eq!(recorded[1].cues[0].gain, 0.4);
    assert!(engine
        .step(&mut runtime)
        .unwrap_err()
        .message
        .contains("discard audio"));
    assert_eq!(runtime.audio_batch(), recorded.last());
    assert_eq!(runtime.tick(), 2);
    assert!(!runtime.audio_source_snapshots()["loop"].playing);
}

#[test]
fn named_scene_load_and_reload_keep_globals_but_restore_authored_world() {
    use crate::{SceneRequest, SceneSession};

    let mut source = empty_component_scene("trail-one");
    source.objects.push(simple_object("driver", None));
    attach_file_script(
        &mut source,
        "driver",
        "start",
        "start-file",
        "Assets/Start.lua",
        r#"local nested
        return {
            on_start = function(_, _, host)
                nested = {score = 3, earned = true, items = {"gold"}}
                host.globals.trail = nested
                host.globals.alias = nested
                host.globals.self = host.globals
                assert(host.audio.bus_volume("Music") == .75)
                host.audio.set_bus_volume("Music", .5)
                assert(host.audio.bus_volume("Music") == .75)
            end,
            on_update = function(_, _, _, host)
                host.load_scene("trail-two")
                nested.score = nested.score + 7
                host.set_time_scale(.5)
                assert(host.time_scale() == 1)
                assert(host.audio.bus_volume("Music") == .5)
                host.audio.set_bus_volume("Music", .25)
                host.audio.set_paused(true)
            end,
        }"#,
        BTreeMap::new(),
    );
    let mut target = empty_component_scene("trail-two");
    let mut spawn = simple_object("driver", None);
    spawn.transform.translation[0] = 4.0;
    target.objects.push(spawn);
    attach_file_script(
        &mut target,
        "driver",
        "finish",
        "finish-file",
        "Assets/Finish.lua",
        r#"return {
            on_start = function(_, _, host)
                local session = host.globals
                assert(session.self == session and session.trail == session.alias)
                local trail = session.trail
                assert(trail.score == 10 and trail.earned and trail.items[1] == "gold")
                assert(host.time_scale() == .5 and host.time() > 0)
                assert(host.audio.bus_volume("Music") == .25)
                session.visits = (session.visits or 0) + 1
                host.log(session.visits)
            end,
            on_update = function(pose, _, _, host)
                pose.translation[2] = 11
                host.reload_scene()
            end,
        }"#,
        BTreeMap::new(),
    );

    let dt = Limits::default().fixed_dt;
    let target_file = "Levels/path-2.scene.json";
    let mut settings = rot_scene::audio_mixer::AudioMixerSettings::default();
    settings.buses[1].volume = 0.75;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(
            &source,
            0,
            false,
            SceneSession::new(
                vec![
                    ("Levels/path-1.scene.json".into(), source.id.clone()),
                    (target_file.into(), target.id.clone()),
                ],
                "Levels/path-1.scene.json".into(),
            )
            .with_audio_settings(settings.clone()),
        )
        .unwrap();
    assert_eq!(runtime.audio_mixer().settings.buses[1].volume, 0.5);
    engine.step(&mut runtime).unwrap();
    assert!(runtime.audio_mixer().paused);
    assert_eq!(runtime.tick(), 1);
    assert_eq!(runtime.scene_flow.time(), dt);
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::Load(target_file.into()))
    );

    // The destination may prepare/reset in a different Engine and Lua VM.
    let mut target_engine = Engine::new(Limits::default()).unwrap();
    runtime = target_engine
        .reset_component_with_session(
            &target,
            0,
            false,
            runtime.scene_session_for(target_file.into()),
        )
        .unwrap();
    assert_eq!(runtime.tick(), 0);
    assert_eq!(runtime.script_logs()[0].message, "1");
    assert!(runtime.audio_mixer().paused);
    target_engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.component_transforms().unwrap()[0].translation,
        [4.0, 11.0, 0.0]
    );
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::Load(target_file.into()))
    );
    runtime = target_engine
        .reset_component_with_session(
            &target,
            0,
            false,
            runtime.scene_session_for(target_file.into()),
        )
        .unwrap();
    assert_eq!(runtime.tick(), 0);
    assert_eq!(runtime.script_logs()[0].message, "2");
    assert_eq!(
        runtime.component_transforms().unwrap()[0].translation,
        [4.0, 0.0, 0.0]
    );
    let fresh = engine
        .reset_component_with_session(
            &source,
            0,
            false,
            SceneSession::new(Vec::new(), "Levels/path-1.scene.json".into())
                .with_audio_settings(settings),
        )
        .unwrap();
    assert_eq!(fresh.audio_mixer().settings.buses[1].volume, 0.5);
    assert!(!fresh.audio_mixer().paused);
    for (call, expected) in [
        ("host.audio.bus_volume('music')", "Unknown audio bus"),
        ("host.audio.set_bus_volume('Music', 1/0)", "between 0 and 1"),
        (
            "host.audio.set_bus_volume('Music', '0.5')",
            "must be a number",
        ),
        ("host.audio.set_paused(1)", "requires a boolean"),
        ("host.audio.bus_volume = false", "read-only"),
    ] {
        source.script_files.get_mut("start-file").unwrap().text =
            format!("return {{ on_start=function(_, _, host) {call} end }}");
        let diagnostic = engine.reset_component(&source, 0).unwrap_err();
        assert!(diagnostic.message.contains(expected), "{diagnostic:?}");
    }
}

#[test]
fn unknown_scene_reports_catalog_and_discards_request_scale_and_globals() {
    use crate::{SceneRequest, SceneSession};

    let mut source = empty_component_scene("town");
    source.objects.extend([
        simple_object("driver", None),
        simple_object("observer", None),
    ]);
    attach_file_script(
        &mut source,
        "driver",
        "start",
        "start-file",
        "Assets/Start.lua",
        r#"local score
        return {
            on_start = function(_, _, host)
                score = {coins = 5}
                host.globals.score = score
            end,
            on_update = function(pose, _, _, host)
                if host.frame() == 1 then
                    host.emit("watch_score")
                    return
                end
                score.coins = 9
                host.globals.score = {"discarded"}
                pose.translation[1] = 2
                host.set_time_scale(0)
                host.load_scene("forest.scene.json")
                host.quit()
                host.audio.set_bus_volume("Music", .125)
                host.audio.set_paused(true)
                host.load_scene("missing")
            end,
        }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut source,
        "observer",
        "observe",
        "observe-file",
        "Assets/Observe.lua",
        r#"local cached
        return {
            on_start = function(_, _, host)
                host.on("watch_score", function(_, h) cached = h.globals.score end)
                host.on("check_score", function(_, h)
                    assert(cached == h.globals.score and cached.coins == 5)
                end)
            end,
        }"#,
        BTreeMap::new(),
    );
    let mut forest = empty_component_scene("forest");
    forest.objects.push(simple_object("reader", None));
    attach_file_script(
        &mut forest,
        "reader",
        "read",
        "read-file",
        "Assets/Read.lua",
        r#"return {on_start = function(_, _, host)
            assert(host.globals.score.coins == 5)
            host.load_scene("town.scene.json")
            host.quit()
        end}"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(
            &source,
            0,
            false,
            SceneSession::new(
                vec![
                    ("town.scene.json".into(), "Town".into()),
                    ("Levels/forest.scene.json".into(), "Forest".into()),
                ],
                "town.scene.json".into(),
            ),
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    let mixer = runtime.audio_mixer().clone();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(std::sync::Arc::ptr_eq(&mixer, runtime.audio_mixer()));
    for expected in [
        "missing",
        "Town (town.scene.json)",
        "Forest (Levels/forest.scene.json)",
    ] {
        assert!(error.message.contains(expected), "{error:?}");
    }
    assert_eq!(runtime.tick(), 1);
    assert_eq!(runtime.time_scale(), 1.0);
    assert_eq!(runtime.take_scene_request(), None);
    assert_eq!(
        runtime.component_transforms().unwrap()[0],
        Transform::default()
    );

    let mut repaired = source.script_files["start-file"].clone();
    repaired.text =
        r#"return {on_update = function(_, _, _, host) host.emit("check_score") end}"#.into();
    assert!(engine
        .reload_component_file(&mut runtime, "start-file", repaired)
        .unwrap());
    engine.step(&mut runtime).unwrap();

    let mut transferred = engine
        .reset_component_with_session(
            &forest,
            0,
            false,
            runtime.scene_session_for("Levels/forest.scene.json".into()),
        )
        .unwrap();
    assert_eq!(transferred.take_scene_request(), Some(SceneRequest::Quit));
}

#[test]
fn time_scale_zero_freezes_updates_and_rigid_bodies_but_unscaled_wait_resumes_play() {
    use rot_scene::component_scene::RigidBodyType;
    use rot_scene::{ColliderRole, ColliderShape};

    let mut scene = empty_component_scene("slow-motion");
    let mut body = simple_object("falling", None);
    body.transform.translation[1] = 12.0;
    body.components.extend([
        ComponentInstance {
            id: "body".into(),
            enabled: true,
            kind: Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        },
        ComponentInstance {
            id: "collider".into(),
            enabled: true,
            kind: Component::Collider {
                shape: ColliderShape::Sphere { radius: 0.5 },
                role: ColliderRole::Blocker,
                offset: [0.0; 3],
                friction: 0.5,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        },
    ]);
    scene.objects.extend([body, simple_object("clock", None)]);
    attach_file_script(
        &mut scene,
        "clock",
        "control",
        "control-file",
        "Assets/Time.lua",
        r#"return {
            on_start = function(_, _, host)
                host.set_time_scale(0)
                host.start_coroutine(function()
                    host.wait(.025)
                    assert(host.frame() == 6)
                    host.log("scaled wait")
                end)
                host.start_coroutine(function()
                    host.wait_unscaled(.05)
                    assert(host.frame() == 3 and host.time() == 0 and host.dt() == 0)
                    assert(math.abs(host.unscaled_dt() - 1/60) < 1e-9)
                    host.log("unscaled wait")
                    host.set_time_scale(.5)
                end)
            end,
            on_update = function(pose, _, dt, host)
                assert(host.frame() > 3 and host.time_scale() == .5)
                assert(math.abs(dt - 1/120) < 1e-9 and dt == host.dt())
                assert(math.abs(host.time() - (host.frame() - 3) * dt) < 1e-9)
                pose.translation[1] = pose.translation[1] + dt
            end,
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=3 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), tick);
        assert_eq!(
            runtime.component_transforms().unwrap()[0].translation[1],
            12.0
        );
        assert_eq!(
            runtime.component_transforms().unwrap()[1].translation[0],
            0.0
        );
        if tick == 3 {
            assert_eq!(runtime.script_logs()[0].message, "unscaled wait");
        } else {
            assert!(runtime.script_logs().is_empty());
        }
    }
    assert_eq!(runtime.time_scale(), 0.5);
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    let transforms = runtime.component_transforms().unwrap();
    assert!((transforms[1].translation[0] - 0.025).abs() < 1e-6);
    assert!(transforms[0].translation[1] < 12.0 && transforms[0].translation[1] > 11.99);
    assert_eq!(runtime.script_logs()[0].message, "scaled wait");
}

#[test]
fn particle_lua_manual_emission_stop_and_failed_tick_are_transactional() {
    use rot_scene::{
        game_ui::{UiButton, UiCanvas, UiInput, UiRect},
        input::InputDevices,
        particles::ParticleSystem,
    };
    use std::sync::Arc;

    let mut scene = empty_component_scene("particles-lua");
    scene.objects.extend([
        simple_object("emitter", Some("canvas")),
        simple_object("canvas", None),
    ]);
    scene.objects[0].components.extend([
        ComponentInstance {
            id: "rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "button".into(),
            enabled: true,
            kind: Component::UiButton(UiButton::default()),
        },
    ]);
    scene.objects[1].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[0].components.push(ComponentInstance {
        id: "sparks".into(),
        enabled: true,
        kind: Component::ParticleSystem(ParticleSystem {
            play_on_start: false,
            emission_rate: 0.0,
            ..Default::default()
        }),
    });
    attach_file_script(
        &mut scene,
        "emitter",
        "script",
        "sparks-lua",
        "sparks.lua",
        r#"
local system
local phase = 0
return {
    on_start = function(_, _, host)
        system = host.self:component("ParticleSystem", "sparks")
        assert(not system.is_playing)
        system:emit(2)
    end,
    on_click = function(_, _, host)
        assert(system.is_playing)
        system:stop()
        system:emit(1)
        assert(system.is_playing)
        host.set_time_scale(1)
    end,
    on_update = function(_, _, _, host)
        phase = phase + 1
        if phase == 1 then
            assert(not system.is_playing)
            system:play()
            assert(not system.is_playing)
            host.set_time_scale(0)
        else
            assert(not system.is_playing)
            system:emit(9)
            error("discard this emission")
        end
    end,
}
        "#,
        Default::default(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.draw_frame().particles().unwrap().particles.len(), 2);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.time_scale(), 0.0);
    let after_one = Arc::clone(runtime.draw_frame().particles().unwrap());
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.tick(), 2);
    assert!(Arc::ptr_eq(
        runtime.draw_frame().particles().unwrap(),
        &after_one
    ));
    assert!(engine
        .dispatch_game_ui(
            &mut runtime,
            &UiInput::Click("emitter".into()),
            &InputDevices::default()
        )
        .unwrap());
    assert_eq!(runtime.tick(), 2);
    let committed = Arc::clone(runtime.draw_frame().particles().unwrap());
    assert_eq!(committed.particles.len(), 3);
    assert_eq!(after_one.particles[..2], committed.particles[..2]);
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("discard this emission"), "{error:?}");
    assert!(Arc::ptr_eq(
        runtime.draw_frame().particles().unwrap(),
        &committed
    ));
    assert_eq!(runtime.tick(), 2);
}

#[test]
fn particle_start_bursts_follow_spawn_and_destroy() {
    use rot_scene::particles::{Burst, ParticleSystem};

    let mut scene = empty_component_scene("particles-spawn");
    scene.objects.extend([
        simple_object("spawner", None),
        simple_object("template", None),
    ]);
    scene.objects[1].enabled = false;
    scene.objects[1].components.push(ComponentInstance {
        id: "sparkles".into(),
        enabled: true,
        kind: Component::ParticleSystem(ParticleSystem {
            emission_rate: 0.0,
            bursts: vec![Burst {
                time: 0.0,
                count: 3,
            }],
            ..Default::default()
        }),
    });
    attach_file_script(
        &mut scene,
        "spawner",
        "script",
        "spawner-lua",
        "spawner.lua",
        r#"local spawned
return {
    on_start = function(pose, _, host)
        pose.translation[1] = 4
        spawned = host.spawn(assert(host.find("template")), pose)
    end,
    on_update = function(_, _, _, host)
        host.destroy(spawned)
    end,
}"#,
        Default::default(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let frame = runtime.draw_frame().particles().unwrap();
    assert_eq!(frame.systems.len(), 1);
    assert_eq!(frame.systems[0].center, [4.0, 0.0, 0.0]);
    assert_eq!(frame.particles.len(), 3);
    engine.step(&mut runtime).unwrap();
    assert!(runtime.draw_frame().particles().is_none());
}

#[test]
fn lua_save_stages_fresh_values_and_persists_only_an_accepted_runtime() {
    use crate::SceneSession;
    use rot_support::save_data::{SaveMap, SaveStore};
    use serde_json::json;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let store = SaveStore::for_game(&base, "Trail").unwrap();
    let mut source = empty_component_scene("save-source");
    source.objects.push(simple_object("driver", None));
    attach_file_script(
        &mut source,
        "driver",
        "save",
        "save-file",
        "Assets/Save.lua",
        r#"return {
            on_start = function(_, _, h)
                local s = h.save
                assert(s.get("unknown", 15) == 15 and s.get("unknown") == nil)
                s.clear()
                local a = s.slot("Save_A")
                a.set("rot.settings", "ordinary key")
                assert(a.get("rot.settings") == "ordinary key")
                a.clear()
                assert(a.get("rot.settings") == nil and #s.slots() == 1)
                local original = {objects = {"world", {score = 14}}, earned = true}
                a.set("progress", original)
                original.objects[2].score = 20
                local first = a.get("progress")
                assert(first.earned and first.objects[2].score == 14)
                first.objects[2].score = 12
                assert(a.get("progress").objects[2].score == 14)
                s.set("winner", "世界")
                s.set("temporary", true)
                s.delete("temporary")
                assert(s.get("temporary") == nil)
                local slots = s.slots()
                assert(#slots == 2 and slots[1] == "default" and slots[2] == "save_a")
            end,
            on_update = function(_, _, _, h)
                h.save.set("winner", "rolled back")
                h.save.slot("save_a").clear()
                assert(h.save.get("winner") == "rolled back")
                error("tick rejected")
            end,
            on_destroy = function(_, _, h) h.save.set("quit", true) end,
        }"#,
        BTreeMap::new(),
    );
    let data: SaveMap = [("rot.settings".to_owned(), json!({"volumes":{"music":0.2}}))]
        .into_iter()
        .collect();
    store.write("default", &Default::default(), &data).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session =
        || SceneSession::new(Vec::new(), "save-source".into()).with_save_store(store.clone());
    let mut runtime = engine
        .reset_component_with_session(&source, 0, false, session())
        .unwrap();
    assert_eq!(store.load("default").unwrap().data, data);
    assert_eq!(store.slots().unwrap(), ["default"]);
    assert!(runtime.flush_saves().is_empty());
    assert!(engine.step(&mut runtime).is_err());
    assert!(runtime.flush_saves().is_empty());
    assert_eq!(store.load("default").unwrap().data["winner"], json!("世界"));
    assert_eq!(
        store.load("default").unwrap().data["rot.settings"],
        data["rot.settings"]
    );
    assert_eq!(
        store.load("save_a").unwrap().data["progress"]["objects"][1]["score"],
        json!(14)
    );
    assert!(engine.stop_components(&runtime).1.is_none());
    assert!(!store.load("default").unwrap().data.contains_key("quit"));
    assert!(runtime.flush_saves().is_empty());

    let mut reader = empty_component_scene("save-restart");
    reader.objects.push(simple_object("driver", None));
    attach_file_script(
        &mut reader,
        "driver",
        "save",
        "save-file",
        "Assets/Save.lua",
        r#"return {on_start = function(_, _, h)
            assert(h.save.get("winner") == "世界" and h.save.get("quit") == true)
            assert(h.save.slot("SAVE_A").get("progress").objects[2].score == 14)
        end}"#,
        BTreeMap::new(),
    );
    let mut fresh = Engine::new(Limits::default()).unwrap();
    fresh
        .reset_component_with_session(&reader, 0, false, session())
        .unwrap();
}

#[test]
fn lua_save_refuses_malformed_or_oversized_values_without_publishing() {
    use crate::SceneSession;
    use rot_support::save_data::SaveStore;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let store = SaveStore::for_game(&base, "Validation").unwrap();
    let mut scene = empty_component_scene("save-validation");
    scene.objects.push(simple_object("driver", None));
    for (attempt, expected) in [
        (
            "local cycle = {}; cycle.self = cycle; s.set('ok', cycle)",
            "cycles",
        ),
        ("s.set('ok', {[2] = 4})", "contiguous"),
        ("s.set('ok', {'one', age = 4})", "either all"),
        ("s.set('ok', {[false] = 4})", "either all"),
        ("s.set('ok', 0/0)", "finite"),
        ("s.set('ok', 1/0)", "finite"),
        ("s.set('ok', function() end)", "plain tables"),
        ("s.set('ok', string.char(255))", "utf-8"),
        ("s.set('ok', nil)", "plain tables"),
        ("s.set(1, true)", "UTF-8 string"),
        ("s.slot('../outside')", "save slot must"),
        ("s.slot('lpt1')", "device name"),
        ("s.set('ok', string.rep('x', 16 * 1024 * 1024))", "16 MiB"),
        ("s.set = 42", "read-only"),
        ("s.get('rot.settings')", "reserved"),
        ("s.set('rot.settings', true)", "reserved"),
        ("s.delete('rot.settings')", "reserved"),
    ] {
        scene.objects[0].components.clear();
        attach_file_script(
            &mut scene,
            "driver",
            "save",
            "save-file",
            "Assets/Save.lua",
            &format!("return {{on_start = function(_, _, h) local s = h.save; s.set('ok', 42); {attempt} end}}"),
            BTreeMap::new(),
        );
        let session =
            SceneSession::new(Vec::new(), "save-validation".into()).with_save_store(store.clone());
        let Err(error) = Engine::new(Limits::default())
            .unwrap()
            .reset_component_with_session(&scene, 0, false, session)
        else {
            panic!("invalid save succeeded: {attempt}");
        };
        assert!(error.message.contains(expected), "{attempt}: {error:?}");
        assert!(!base.join("Validation").exists());
    }
}

#[test]
fn save_settings_restore_before_start_carry_absent_actions_and_reset_only_bindings() {
    use crate::SceneSession;
    use rot_scene::input::{InputKey, KeyEventAccumulator};
    use rot_support::save_data::SaveStore;
    use serde_json::json;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let store = SaveStore::for_game(&base, "Settings").unwrap();
    let session =
        || SceneSession::new(Vec::new(), "settings".into()).with_save_store(store.clone());
    let mut game = empty_component_scene("settings");
    game.objects.push(simple_object("actor", None));
    game.actions = serde_json::from_value(json!({
        "jump": {"kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]}}
    }))
    .unwrap();
    attach_file_script(
        &mut game,
        "actor",
        "controls",
        "settings-code",
        "Assets/Settings.lua",
        r#"return {on_start = function(_, _, h)
            assert(h.audio.bus_volume("Music") == 1)
            h.audio.set_bus_volume("Music", .25)
            h.capture_binding("jump", 2)
            h.save.set("progress", 17)
        end}"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine
        .reset_component_with_session(&game, 0, false, session())
        .unwrap();
    let mut keys = KeyEventAccumulator::with_bindings(run.input_bindings()).unwrap();
    keys.binding_command(run.take_binding_command().unwrap());
    keys.key_event(InputKey::J, true);
    let devices = keys.take_devices();
    let frame = keys.take_snapshot().into_frame();
    engine
        .step_with_device_input(&mut run, &frame, None, &devices)
        .unwrap();
    assert!(run.flush_saves().is_empty());

    let mut title = empty_component_scene("title");
    title.objects.push(simple_object("actor", None));
    attach_file_script(
        &mut title,
        "actor",
        "controls",
        "settings-code",
        "Assets/Settings.lua",
        r#"return {on_start = function(_, _, h)
            assert(h.audio.bus_volume("Music") == .25)
            h.audio.set_bus_volume("Master", .5)
        end}"#,
        BTreeMap::new(),
    );
    let mut fresh = Engine::new(Limits::default()).unwrap();
    let title_runtime = fresh
        .reset_component_with_session(&title, 0, false, session())
        .unwrap();
    assert!(title_runtime.flush_saves().is_empty());

    game.script_files.get_mut("settings-code").unwrap().text = r#"
        return {on_start = function(_, _, h)
            local slots = h.bindings("jump")
            assert(slots[1] == "key:space" and slots[2] == "key:j")
            assert(h.audio.bus_volume("Music") == .25 and h.audio.bus_volume("Master") == .5)
            assert(h.save.get("progress") == 17)
            h.reset_bindings()
        end}
    "#
    .into();
    let reset = fresh
        .reset_component_with_session(
            &game,
            0,
            false,
            title_runtime.scene_session_for("settings".into()),
        )
        .unwrap();
    assert_eq!(
        reset.input_bindings().sources("jump").unwrap()[1].id(),
        "gamepad:south"
    );
    assert!(reset.flush_saves().is_empty());
    let data = store.load("default").unwrap().data;
    assert_eq!(data["progress"], json!(17));
    assert_eq!(
        data["rot.settings"],
        json!({"volumes": {"music": 0.25, "master": 0.5}})
    );
}

#[test]
fn script_profile_tracks_packed_nested_and_resumed_callbacks_across_aborted_tick() {
    use crate::script_profile::{Callback, Report};
    let mut scene = empty_component_scene("profile-fixture");
    for (owner, code) in [
        (
            "mover",
            r#"return { on_update = function(t, _, _, host)
            t.translation[1] = t.translation[1] + 1
            host.emit("first")
        end }"#,
        ),
        (
            "first",
            r#"return { on_start = function(_, _, host)
            host.on("first", function(_, listener)
                listener.emit("second")
                if listener.frame() == 3 then error("expected profile failure") end
            end)
        end }"#,
        ),
        (
            "second",
            r#"local first = true; return { on_start = function(_, _, host)
            host.on("second", function(_, listener)
                if not first then return end
                first = false
                listener.start_coroutine(function()
                    listener.wait_frames(2)
                end)
            end)
        end }"#,
        ),
    ] {
        scene.objects.push(simple_object(owner, None));
        attach_file_script(
            &mut scene,
            owner,
            &format!("script-{owner}"),
            owner,
            &format!("Scripts/{owner}.lua"),
            code,
            BTreeMap::new(),
        );
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.begin_script_profile();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let startup = engine.finish_script_profile();
    assert_eq!(startup.totals.calls, 2);
    assert!(startup
        .rows
        .iter()
        .all(|row| row.callback == Callback::Start));

    let check = |report: &Report, owner: &str, kind, count, failures| {
        let row = report
            .rows
            .iter()
            .find(|row| {
                row.callback == kind && row.owners[0].owner.object_id.as_deref() == Some(owner)
            })
            .unwrap();
        assert_eq!((row.totals.calls, row.totals.failed), (count, failures));
        assert!(row.source_hash.is_some(), "{owner} {kind:?}: {row:?}");
    };
    engine.begin_script_profile();
    engine.step(&mut runtime).unwrap();
    let report = engine.finish_script_profile();
    assert_eq!(report.totals.calls, 4);
    check(&report, "mover", Callback::Update, 1, 0);
    check(&report, "first", Callback::Listener, 1, 0);
    check(&report, "second", Callback::Listener, 1, 0);
    check(&report, "second", Callback::Coroutine, 1, 0);
    assert_eq!(runtime.object_translation("mover"), Some([1.0, 0.0, 0.0]));

    engine.begin_script_profile();
    engine.step(&mut runtime).unwrap();
    let resumed = engine.finish_script_profile();
    assert_eq!(resumed.totals.calls, 4);
    check(&resumed, "second", Callback::Coroutine, 1, 0);

    let revision = runtime.commit_revision();
    engine.begin_script_profile();
    let error = engine.step(&mut runtime).unwrap_err();
    let report = engine.finish_script_profile();
    assert!(error.message.contains("expected profile failure"));
    assert_eq!(report.totals.calls, 3);
    check(&report, "mover", Callback::Update, 1, 1);
    check(&report, "first", Callback::Listener, 1, 1);
    check(&report, "second", Callback::Listener, 1, 0);
    assert_eq!(runtime.tick(), 2);
    assert_eq!(runtime.commit_revision(), revision);
    assert_eq!(runtime.object_translation("mover"), Some([2.0, 0.0, 0.0]));
}

#[test]
fn lua_camera_switch_uses_destination_viewport_and_ignores_auxiliary_priority() {
    use rot_scene::{camera_output::CameraOutput, component_scene::CameraView};

    let left = [0.0, 0.0, 0.5, 1.0];
    let right = [0.5, 0.0, 0.5, 1.0];
    let viewport = |rect, primary, order| {
        Some(CameraOutput::Viewport {
            rect,
            primary,
            order,
        })
    };
    let mut scene = empty_component_scene("camera-output-switch");
    for (owner, priority, output) in [
        ("left", 0, viewport(left, true, 2)),
        ("right", -1, viewport(right, true, -2)),
        ("default", -2, None),
        ("auxiliary", i32::MAX, viewport(right, false, 0)),
    ] {
        let mut object = simple_object(owner, None);
        object.components.push(ComponentInstance {
            id: format!("{owner}-lens"),
            enabled: true,
            kind: Component::Camera {
                view: CameraView::transform_perspective(45.0),
                priority,
                output,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        });
        scene.objects.push(object);
    }
    attach_file_script(
        &mut scene,
        "left",
        "director",
        "director",
        "Assets/director.lua",
        r#"return {
            on_update = function(_, _, _, h)
                local camera = function(id) return h.find(id):component("Camera") end
                if h.frame() == 1 then
                    assert(h.active_camera() == camera("left"))
                    assert(camera("auxiliary").priority == 2147483647)
                    h.set_active_camera(camera("right"), { blend = 2 })
                elseif h.frame() == 2 then
                    assert(h.active_camera() == camera("right"))
                    assert(camera("right").priority == 1)
                    h.set_active_camera(camera("default"))
                elseif h.frame() == 3 then
                    camera("auxiliary"):set_fov(65)
                elseif h.frame() == 4 then
                    h.set_active_camera(camera("auxiliary"))
                end
            end
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.draw_frame().primary_viewport(), Some((left, 2)));
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.draw_frame().primary_viewport(), Some((right, -2)));
    assert!(runtime.draw_frame().camera_blend().is_some());
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.draw_frame().primary_viewport(), None);
    assert_eq!(
        runtime.draw_frame().active_camera().unwrap().component_id,
        "default-lens"
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.draw_frame().camera_outputs()[0].pose.projection,
        rot_scene::component_scene::TransformProjection::Perspective {
            vertical_fov_degrees: 65.0
        },
    );
    let rejected = engine.step(&mut runtime).unwrap_err();
    assert!(rejected.message.contains("Auxiliary cameras"));
    assert_eq!(runtime.tick(), 3);
}

#[path = "lua_component_locale_tests.rs"]
mod locale_table_tests;

#[path = "lua_locale_dates_tests.rs"]
mod locale_dates_tests;

#[path = "lua_language_assets_tests.rs"]
mod language_assets_tests;

#[path = "lua_component_quality_tests.rs"]
mod quality_tests;

#[path = "lua_camera_view_tests.rs"]
mod camera_view_tests;
#[path = "lua_component_post_tests.rs"]
mod post_tests;
#[path = "lua_component_shader_tests.rs"]
mod shader_tests;
#[path = "lua_component_wind_tests.rs"]
mod wind_tests;

#[path = "lua_camera_shake_tests.rs"]
mod camera_shake_tests;

#[path = "lua_screen_position_tests.rs"]
mod screen_position_tests;

#[path = "debug_draw_tests.rs"]
mod debug_draw_tests;

#[path = "lua_component_window_tests.rs"]
mod window_tests;
