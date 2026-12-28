use super::*;
use rot_assets::visual_script::{compile, VisualScript};

/// One focused 1280 × 800 frame of the editor with these events.
fn frame(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) -> Option<Outcome> {
    let mut outcome = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            editor.apply_history_shortcut(&Workspace::detached(), ui.ctx());
            outcome = editor.show(ui.ctx());
        },
    );
    output.textures_delta.clear();
    outcome
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn press(key_name: egui::Key) -> egui::Event {
    key(key_name, egui::Modifiers::NONE)
}

/// The control recorded under `name` in the last frame.
fn control(ctx: &egui::Context, name: &str) -> egui::Id {
    ctx.data(|data| data.get_temp(egui::Id::unique("visual-script-test").with(name)))
        .unwrap_or_else(|| panic!("no control {name}"))
}

/// Click a control with the pointer, as the creator would.
fn click(ctx: &egui::Context, editor: &mut Editor, name: &str) -> Option<Outcome> {
    // The dialog centers itself once it knows its size; it then stays put.
    let rect = |ctx: &egui::Context| {
        ctx.read_response(control(ctx, name))
            .unwrap_or_else(|| panic!("{name} was not drawn"))
            .rect
    };
    let (mut still, mut frames) = (0, 0);
    while still < 3 {
        let before = rect(ctx);
        frame(ctx, editor, Vec::new());
        still = if rect(ctx) == before { still + 1 } else { 0 };
        frames += 1;
        assert!(frames < 20, "{name} keeps moving");
    }
    let rect = rect(ctx);
    let pos = rect.center();
    frame(ctx, editor, vec![egui::Event::PointerMoved(pos)]);
    let mut outcome = None;
    for pressed in [true, false] {
        outcome = frame(
            ctx,
            editor,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .or(outcome);
    }
    // Move away so the next frame draws menus without hover.
    frame(
        ctx,
        editor,
        vec![egui::Event::PointerMoved(egui::pos2(2.0, 2.0))],
    )
    .or(outcome)
}

/// Type into a field: focus it, replace its text, press Enter.
fn type_into(ctx: &egui::Context, editor: &mut Editor, name: &str, text: &str) {
    let id = control(ctx, name);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(ctx, editor, Vec::new());
    assert!(
        ctx.memory(|memory| memory.has_focus(id)),
        "{name} has focus"
    );
    frame(
        ctx,
        editor,
        vec![
            key(egui::Key::A, egui::Modifiers::COMMAND),
            egui::Event::Text(text.into()),
        ],
    );
    frame(ctx, editor, vec![press(egui::Key::Enter)]);
    frame(ctx, editor, Vec::new());
    assert!(ctx.memory(|memory| memory.focused().is_none()));
}

fn draft(editor: &Editor) -> &VisualScript {
    editor.draft.as_ref().unwrap()
}

/// Add an On Update event and a Move action through the menus, type 2 into
/// its X, and press Enter: the editor gives the text to save.
fn author_a_mover(ctx: &egui::Context, editor: &mut Editor) -> String {
    frame(ctx, editor, Vec::new());
    click(ctx, editor, "add-event");
    assert_eq!(click(ctx, editor, "add-event:update"), None);
    assert_eq!(draft(editor).events.len(), 1);
    assert_eq!(draft(editor).events[0].spec.name, "update");
    click(ctx, editor, "events[0].actions+");
    click(ctx, editor, "events[0].actions+move");
    let event = &draft(editor).events[0];
    let Some(Arg::Actions(actions)) = event.arg("actions") else {
        panic!("{event:?}");
    };
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].spec.name, "move");
    type_into(ctx, editor, "events[0].actions[0].by[0]", "2");
    let Some(Outcome::Save(text)) = frame(ctx, editor, vec![press(egui::Key::Enter)]) else {
        panic!("Enter saves a draft that compiles");
    };
    text
}

#[test]
fn menus_add_an_event_and_an_action_and_a_typed_number_is_saved() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(r#"{ "events": [] }"#.into()),
    );
    let text = author_a_mover(&ctx, &mut editor);
    assert_eq!(
        text,
        r#"{
  "events": [
    {
      "on": "update",
      "actions": [
        { "do": "move", "by": [2, 0, 0] }
      ]
    }
  ]
}
"#
    );
    assert!(compile(&text).is_ok());
    assert!(!text.contains("on_update"), "the file is not the Lua");
}

#[test]
fn draft_history_keeps_a_recent_undo_under_the_size_budget() {
    let draft_at = |value| {
        VisualScript::parse(&format!(
            r#"{{ "variables": [{{ "name": "value", "value": {value} }}], "events": [] }}"#
        ))
        .unwrap()
    };
    let mut history = DraftHistory::default();
    history.observe(&draft_at(1), 32);
    history.observe(&draft_at(2), MAX_DRAFT_UNDO_BYTES + 1);
    history.observe(&draft_at(3), 32);
    assert_eq!(history.step(false), Some(draft_at(2)));
    assert_eq!(history.step(false), None, "the earlier snapshot was pruned");
    assert_eq!(history.step(true), Some(draft_at(3)));
}

#[test]
fn tagged_loop_can_be_authored_with_draft_undo_and_redo() {
    let ctx = egui::Context::default();
    let source = r#"{ "events": [{ "on": "start", "actions": [] }] }"#;
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(source.into()),
    );
    frame(&ctx, &mut editor, Vec::new());
    click(&ctx, &mut editor, "events[0].actions+");
    click(&ctx, &mut editor, "events[0].actions+for_each_tagged");
    type_into(&ctx, &mut editor, "events[0].actions[0].tag", "gate");
    click(&ctx, &mut editor, "events[0].actions[0].actions+");
    click(&ctx, &mut editor, "events[0].actions[0].actions+move");
    let body = |editor: &Editor| {
        let Some(Arg::Actions(actions)) = draft(editor).events[0].arg("actions") else {
            panic!("the event should have actions");
        };
        let Some(Arg::Actions(body)) = actions[0].arg("actions") else {
            panic!("the tagged loop should have a body");
        };
        body.len()
    };
    assert_eq!(body(&editor), 1);
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
    );
    assert_eq!(body(&editor), 0);
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(body(&editor), 1);
    let target = "events[0].actions[0].actions[0].target";
    click(&ctx, &mut editor, target);
    click(&ctx, &mut editor, &format!("{target}=$current"));
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("the loop draft should compile");
    };
    assert!(text.contains(r#""tag": "gate""#));
    assert!(text.contains(r#""target": "$current""#));
    let mut reopened = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(text.clone()),
    );
    assert_eq!(reopened.check().unwrap(), (text, None));
}

#[test]
fn an_invalid_draft_disables_save_and_says_where_in_words() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(r#"{ "events": [{ "on": "start", "actions": [{ "do": "set", "var": "count", "value": 1 }] }] }"#.into()),
    );
    assert_eq!(frame(&ctx, &mut editor, Vec::new()), None);
    let message = editor.check().unwrap().1.unwrap();
    assert!(
        message.starts_with("On Start › Set Variable › Variable: no variable named \"count\""),
        "{message}"
    );
    assert_eq!(click(&ctx, &mut editor, "save"), None);
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Enter)]),
        None
    );
    assert!(!ctx.read_response(control(&ctx, "save")).unwrap().enabled());
    // Declaring the variable makes it compile, and Save works.
    editor.draft.as_mut().unwrap().variables.push(Variable {
        name: "count".into(),
        value: VariableValue::Number(0.0),
    });
    frame(&ctx, &mut editor, Vec::new());
    assert!(matches!(
        click(&ctx, &mut editor, "save"),
        Some(Outcome::Save(_))
    ));
}

#[test]
fn visual_script_dialog_owns_history_before_the_scene_workspace() {
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("level.scene.json");
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(&path).unwrap();
    let mut workspace =
        ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    workspace.workspace = Workspace::detached();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut editor = Editor::open(
        "switch".into(),
        "Assets/Switch.vscript".into(),
        Ok("{\"events\":[]}".into()),
    );
    editor.check();
    editor.draft.as_mut().unwrap().events.push(Node::new(
        rot_assets::visual_script::event_spec("start").unwrap(),
    ));
    editor.check();
    workspace.visual_script = Some(editor);
    let mut draw = |events: Vec<egui::Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        draft(workspace.visual_script.as_ref().unwrap())
            .events
            .len()
    };
    assert_eq!(draw(Vec::new()), 1);
    assert_eq!(draw(vec![key(egui::Key::Z, egui::Modifiers::CTRL)]), 0);
    assert_eq!(
        draw(vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT
        )]),
        1
    );
}

#[test]
fn pending_save_and_conflict_keep_the_editable_draft_until_reload() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "mover".into(),
        "Assets/Mover.vscript".into(),
        Ok("{\"events\":[]}".into()),
    );
    let text = author_a_mover(&ctx, &mut editor);
    editor.saving = true;
    frame(&ctx, &mut editor, Vec::new());
    assert_eq!(editor.request_close(&ctx), None);
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        None
    );
    editor.saving = false;
    editor.save_failed(rot_assets::visual_script::SOURCE_CHANGED.into());
    frame(&ctx, &mut editor, Vec::new());
    assert_eq!(draft(&editor).to_json(), text);
    assert_eq!(click(&ctx, &mut editor, "reload"), Some(Outcome::Reload));
}

#[test]
fn escape_with_changes_asks_and_without_changes_closes() {
    let ctx = egui::Context::default();
    let json = r#"{ "events": [{ "on": "start", "actions": [] }] }"#;
    let mut editor = Editor::open("door".into(), "Assets/Door.vscript".into(), Ok(json.into()));
    frame(&ctx, &mut editor, Vec::new());
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        Some(Outcome::Close)
    );

    let mut editor = Editor::open("door".into(), "Assets/Door.vscript".into(), Ok(json.into()));
    frame(&ctx, &mut editor, Vec::new());
    editor.draft.as_mut().unwrap().variables.push(Variable {
        name: "speed".into(),
        value: VariableValue::Number(90.0),
    });
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        None
    );
    assert!(editor.confirm, "Escape with changes asks");
    frame(&ctx, &mut editor, Vec::new());
    // Escape in the question goes back to the editor with the changes.
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        None
    );
    assert!(!editor.confirm);
    assert_eq!(draft(&editor).variables.len(), 1);
    // Asked again, Enter saves.
    frame(&ctx, &mut editor, Vec::new());
    frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]);
    frame(&ctx, &mut editor, Vec::new());
    let Some(Outcome::Save(text)) = frame(&ctx, &mut editor, vec![press(egui::Key::Enter)]) else {
        panic!("Enter in the question saves");
    };
    assert!(
        text.contains("{ \"name\": \"speed\", \"value\": 90 }"),
        "{text}"
    );
    // Cancel asks too, and Discard closes without saving.
    assert_eq!(click(&ctx, &mut editor, "cancel"), None);
    assert!(editor.confirm);
    assert_eq!(click(&ctx, &mut editor, "discard"), Some(Outcome::Close));
}

#[test]
fn a_file_that_does_not_parse_offers_the_code_editor() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(r#"{ "events": [{ "on": "tick", "actions": [] }] }"#.into()),
    );
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Enter)]),
        None
    );
    assert!(editor
        .draft
        .as_ref()
        .unwrap_err()
        .contains("unknown event \"tick\""));
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        Some(Outcome::Close)
    );
}

#[test]
fn tab_reaches_every_kind_of_control() {
    let json = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content/visual-script/Assets/Gate.vscript"
    ))
    .unwrap();
    let ctx = egui::Context::default();
    let mut editor = Editor::open("gate".into(), "Assets/Gate.vscript".into(), Ok(json));
    frame(&ctx, &mut editor, Vec::new());
    frame(&ctx, &mut editor, Vec::new());
    let first = control(&ctx, "variables[0].name");
    assert!(
        ctx.memory(|memory| memory.has_focus(first)),
        "focus starts in the first field"
    );
    let wanted = [
        "variables[0].name",
        "events[0].actions[0].message",
        "events[0].actions[3].value",
        "events[0].actions[4].event",
        "events[1].name",
        "save",
    ];
    let mut reached = std::collections::BTreeSet::new();
    let mut stops = 0;
    for _ in 0..200 {
        frame(&ctx, &mut editor, vec![press(egui::Key::Tab)]);
        let Some(focused) = ctx.memory(|memory| memory.focused()) else {
            continue;
        };
        stops += 1;
        for name in wanted {
            if ctx.data(|data| {
                data.get_temp::<egui::Id>(egui::Id::unique("visual-script-test").with(name))
            }) == Some(focused)
            {
                reached.insert(name);
            }
        }
    }
    assert!(stops > 30, "{stops} stops");
    for name in wanted {
        if name == "events[0].actions[3].value" {
            continue; // A checkbox, not recorded.
        }
        assert!(
            reached.contains(name),
            "Tab never reached {name}: {reached:?}"
        );
    }
    assert_eq!(
        draft(&editor).to_json(),
        editor.saved,
        "Tab changes nothing"
    );
}

#[test]
fn game_variables_come_from_the_project_list_and_warn_when_missing_or_mistyped() {
    use rot_scene::game_variables::{GameValue, GameVariable, GameVariableType};
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "counter".into(),
        "Assets/Counter.vscript".into(),
        Ok(r#"{ "events": [] }"#.into()),
    );
    editor.games = vec![
        GameVariable {
            name: "label".into(),
            ty: GameVariableType::Text,
            default: GameValue::Text(String::new()),
        },
        GameVariable {
            name: "presses".into(),
            ty: GameVariableType::Number,
            default: GameValue::Number(0.0),
        },
    ];
    frame(&ctx, &mut editor, Vec::new());
    click(&ctx, &mut editor, "add-event");
    click(&ctx, &mut editor, "add-event:start");
    // Add to Game Variable picks the first number variable.
    click(&ctx, &mut editor, "events[0].actions+");
    click(&ctx, &mut editor, "events[0].actions+add_game_variable");
    click(&ctx, &mut editor, "events[0].actions+");
    click(&ctx, &mut editor, "events[0].actions+log");
    click(&ctx, &mut editor, "events[0].actions[1].message~");
    click(
        &ctx,
        &mut editor,
        "events[0].actions[1].message~Game Variable",
    );
    click(&ctx, &mut editor, "events[0].actions[1].message~game:label");
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("the script compiles");
    };
    assert!(
        text.contains(r#"{ "do": "add_game_variable", "game": "presses", "value": 1 }"#),
        "{text}"
    );
    assert!(
        text.contains(r#"{ "do": "log", "message": { "game": "label", "type": "text" } }"#),
        "{text}"
    );
    let games = &editor.games;
    assert_eq!(
        game_warning("presses", Some(VariableType::Number), games),
        None
    );
    assert_eq!(game_warning("label", None, games), None);
    assert_eq!(
        game_warning("score", None, games).as_deref(),
        Some("No Game Variable named \u{201c}score\u{201d} in Project Settings.")
    );
    assert_eq!(
        game_warning("label", Some(VariableType::Number), games).as_deref(),
        Some("\u{201c}label\u{201d} is text in Project Settings, used here as a number.")
    );
}

#[test]
fn a_button_event_takes_its_input_action_from_the_scenes_menu() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "counter".into(),
        "Assets/Counter.vscript".into(),
        Ok(r#"{ "events": [] }"#.into()),
    );
    editor.inputs = InputNames {
        buttons: vec!["jump".into(), "use".into()],
        axes: vec!["steer".into()],
    };
    frame(&ctx, &mut editor, Vec::new());
    click(&ctx, &mut editor, "add-event");
    click(&ctx, &mut editor, "add-event:button_pressed");
    // A new event names no action yet; Save says where.
    let message = editor.check().unwrap().1.unwrap();
    assert!(
        message.starts_with("On Button Pressed › Input Action: names are 1 to 128 bytes"),
        "{message}"
    );
    click(&ctx, &mut editor, "events[0].action?");
    click(&ctx, &mut editor, "events[0].action?use");
    assert_eq!(
        event_title(&draft(&editor).events[0]),
        "On Button Pressed: use"
    );
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("a button event with an action compiles");
    };
    assert!(
        text.contains(
            r#""on": "button_pressed",
      "action": "use","#
        ),
        "{text}"
    );
}

/// The text the editor saves goes through the asset worker, is read back,
/// and runs: one tick of Play moves the object.
#[cfg(target_os = "linux")]
#[test]
fn a_saved_visual_script_is_written_reimported_and_runs() {
    use crate::scene_editor::project_assets::{FileAction, ProjectAssets};
    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
    };
    use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session};
    use std::time::{Duration, Instant};

    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    let source = "Assets/Mover.vscript";
    std::fs::write(root.join(source), r#"{ "events": [] }"#).unwrap();

    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        String::new(),
        source.into(),
        rot_assets::visual_script::read_project_visual_script(root, source)
            .map_err(|error| error.to_string()),
    );
    let text = author_a_mover(&ctx, &mut editor);

    let worker = ProjectAssets::start(root.to_owned(), &egui::Context::default()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let next = || loop {
        if let Some(update) = worker.take_update() {
            break update.unwrap();
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    let first = next();
    let result = worker
        .file_action(
            FileAction::WriteVisualScript {
                source: source.into(),
                expected_digest: editor.opened_digest.clone(),
                text: text.clone(),
            },
            first.store.state_identity(),
        )
        .unwrap()
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert!(result.errors.is_empty(), "{result:?}");
    assert_eq!(std::fs::read_to_string(root.join(source)).unwrap(), text);
    let snapshot = loop {
        let snapshot = next();
        if snapshot.store.infos().any(|info| {
            info.source == source
                && snapshot
                    .store
                    .script(&info.id)
                    .is_some_and(|lua| lua.contains("on_update"))
        }) {
            break snapshot;
        }
    };
    let info = snapshot
        .store
        .infos()
        .find(|info| info.source == source)
        .unwrap()
        .clone();
    let lua = snapshot.store.script(&info.id).unwrap().to_owned();
    assert_eq!(lua, compile(&text).unwrap());
    // Text that does not compile is refused and the file is kept.
    let refused = worker
        .file_action(
            FileAction::WriteVisualScript {
                source: source.into(),
                expected_digest: rot_assets::visual_script::source_digest(&text),
                text: r#"{ "events": [{ "on": "update", "actions": [{ "do": "fly" }] }] }"#.into(),
            },
            snapshot.store.state_identity(),
        )
        .unwrap()
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert!(
        refused.errors[0].contains("unknown action \"fly\""),
        "{refused:?}"
    );
    assert_eq!(std::fs::read_to_string(root.join(source)).unwrap(), text);

    let mut legacy = Scene::empty("mover");
    legacy.objects.push(rot_scene::Object::cube("cube", None));
    let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
    scene.script_files.insert(
        info.id.clone(),
        ScriptFile {
            asset_id: info.id.clone(),
            path: source.into(),
            text: lua,
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "mover".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("cube".into()),
                source_id: info.id.clone(),
                enabled: true,
                properties: Default::default(),
                state_defaults: Default::default(),
                commands: Default::default(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: 0.1,
        ..Default::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let start = runtime.component_transforms().unwrap()[0].translation[0];
    engine.step(&mut runtime).unwrap();
    let moved = runtime.component_transforms().unwrap()[0].translation[0] - start;
    assert!((moved - 0.2).abs() < 1e-4, "{moved}");
}

#[test]
fn index_is_offered_only_inside_a_repeat() {
    let ctx = egui::Context::default();
    let source = r#"{ "events": [{ "on": "start", "actions": [
        { "do": "repeat", "times": 3, "actions": [{ "do": "log", "message": "x" }] }
    ] }] }"#;
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(source.into()),
    );
    frame(&ctx, &mut editor, Vec::new());
    let message = "events[0].actions[0].actions[0].message";
    click(&ctx, &mut editor, &format!("{message}~"));
    click(&ctx, &mut editor, &format!("{message}~Index"));
    // The Repeat's own Times is outside it, so its menu has no Index.
    click(&ctx, &mut editor, "events[0].actions[0].times~");
    let offered = ctx.data(|data| {
        data.get_temp::<egui::Id>(
            egui::Id::unique("visual-script-test").with("events[0].actions[0].times~Index"),
        )
    });
    assert_eq!(offered, None);
    click(&ctx, &mut editor, "events[0].actions[0].times~");
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("a Repeat logging its Index compiles");
    };
    assert!(
        text.contains(r#"{ "do": "log", "message": { "get": "index" } }"#),
        "{text}"
    );
}

#[test]
fn a_calculation_is_built_from_the_value_menu_and_reads_as_a_sentence() {
    let ctx = egui::Context::default();
    let source = r#"{ "variables": [{ "name": "speed", "value": 2 }, { "name": "total", "value": 0 }],
        "events": [{ "on": "start", "actions": [{ "do": "set", "var": "total", "value": 0 }] }] }"#;
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(source.into()),
    );
    frame(&ctx, &mut editor, Vec::new());
    let value = "events[0].actions[0].value";
    let pick = |ctx: &egui::Context, editor: &mut Editor, path: &str, submenu: &str, item: &str| {
        click(ctx, editor, &format!("{path}~"));
        click(ctx, editor, &format!("{path}~{submenu}"));
        click(ctx, editor, &format!("{path}~{item}"));
    };
    // total = speed × 2 + 1, made with the ⌄ menus and typed numbers.
    pick(&ctx, &mut editor, value, "Calculate", "calc:add");
    let first = format!("{value}.args[0]");
    pick(&ctx, &mut editor, &first, "Calculate", "calc:multiply");
    pick(
        &ctx,
        &mut editor,
        &format!("{first}.args[0]"),
        "Variable",
        "var:speed",
    );
    type_into(&ctx, &mut editor, &format!("{first}.args[1]"), "2");
    type_into(&ctx, &mut editor, &format!("{value}.args[1]"), "1");
    let read = |editor: &Editor| {
        let Some(Arg::Actions(actions)) = draft(editor).events[0].arg("actions") else {
            panic!("actions");
        };
        let Some(Arg::Value(expr)) = actions[0].arg("value") else {
            panic!("value");
        };
        rot_assets::visual_script::sentence(expr)
    };
    assert_eq!(read(&editor), "speed × 2 + 1");
    // The operation is changed in place and keeps its operands.
    click(&ctx, &mut editor, &format!("{value}.calc"));
    click(&ctx, &mut editor, &format!("{value}.calc=subtract"));
    assert_eq!(read(&editor), "speed × 2 − 1");
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("the calculation compiles");
    };
    assert!(
        text.contains(r#"{ "do": "set", "var": "total", "value": { "calc": "subtract", "args": [{ "calc": "multiply", "args": [{ "var": "speed" }, 2] }, 1] } }"#),
        "{text}"
    );
}

/// Whether the control recorded under `name` was drawn in the last frame.
fn drawn(ctx: &egui::Context, name: &str) -> bool {
    ctx.data(|data| data.get_temp::<egui::Id>(egui::Id::unique("visual-script-test").with(name)))
        .is_some_and(|id| ctx.read_response(id).is_some())
}

#[test]
fn set_component_property_and_its_value_come_from_the_list_and_warn_when_the_object_lacks_it() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "counter".into(),
        "Assets/Counter.vscript".into(),
        Ok(r#"{ "events": [] }"#.into()),
    );
    editor.owners = vec![Owner {
        name: "Counter".into(),
        components: vec!["mesh_renderer", "script"],
    }];
    frame(&ctx, &mut editor, Vec::new());
    click(&ctx, &mut editor, "add-event");
    click(&ctx, &mut editor, "add-event:start");
    click(&ctx, &mut editor, "events[0].actions+");
    click(
        &ctx,
        &mut editor,
        "events[0].actions+set_component_property",
    );
    let action = "events[0].actions[0]";
    // The new action sets a Light's Intensity to a number, and the object
    // the script is on has no Light.
    assert!(draft(&editor).to_json().contains(
        r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 0 }"#
    ));
    frame(&ctx, &mut editor, Vec::new());
    assert!(
        drawn(&ctx, &format!("{action}.component!")),
        "warning shown"
    );
    // Choosing a field retypes the value: Color is a vector.
    click(&ctx, &mut editor, &format!("{action}.field"));
    click(&ctx, &mut editor, &format!("{action}.field=color"));
    assert!(draft(&editor)
        .to_json()
        .contains(r#""component": "light", "field": "color", "value": [0, 0, 0]"#));
    // Choosing the Mesh Renderer chooses its Tint, a vector too, so the
    // value stays; the object has one, so the warning goes.
    type_into(&ctx, &mut editor, &format!("{action}.value[1]"), "1");
    click(&ctx, &mut editor, &format!("{action}.component"));
    click(
        &ctx,
        &mut editor,
        &format!("{action}.component=mesh_renderer"),
    );
    frame(&ctx, &mut editor, Vec::new());
    assert!(!drawn(&ctx, &format!("{action}.component!")), "no warning");
    // A Log reads a component property through the value's menu.
    click(&ctx, &mut editor, "events[0].actions+");
    click(&ctx, &mut editor, "events[0].actions+log");
    let message = "events[0].actions[1].message";
    click(&ctx, &mut editor, &format!("{message}~"));
    click(&ctx, &mut editor, &format!("{message}~Component Property"));
    click(
        &ctx,
        &mut editor,
        &format!("{message}~component:audio_source"),
    );
    click(
        &ctx,
        &mut editor,
        &format!("{message}~property:audio_source.volume"),
    );
    frame(&ctx, &mut editor, Vec::new());
    assert!(drawn(&ctx, &format!("{message}!")), "the value warns too");
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("the script compiles: {:?}", editor.checked);
    };
    assert!(
        text.contains(
            r#"{ "do": "set_component_property", "component": "mesh_renderer", "field": "tint", "value": [0, 1, 0] }"#
        ),
        "{text}"
    );
    assert!(
        text.contains(
            r#"{ "do": "log", "message": { "component": "audio_source", "field": "volume" } }"#
        ),
        "{text}"
    );
    assert_eq!(component_warning("mesh_renderer", &editor.owners), None);
    assert_eq!(
        component_warning("audio_source", &editor.owners).as_deref(),
        Some("Counter has no Audio Source component.")
    );
}

/// The actions of event `index` in the draft.
fn event_actions(editor: &Editor, index: usize) -> &[Node] {
    match draft(editor).events[index].arg("actions") {
        Some(Arg::Actions(actions)) => actions,
        _ => panic!("event {index} has actions"),
    }
}

#[test]
fn a_function_is_added_and_run_from_two_events_and_reopens_equal() {
    let ctx = egui::Context::default();
    let source =
        r#"{ "events": [{ "on": "start", "actions": [] }, { "on": "click", "actions": [] }] }"#;
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(source.into()),
    );
    frame(&ctx, &mut editor, Vec::new());
    click(&ctx, &mut editor, "add-function");
    assert_eq!(draft(&editor).functions[0].name, "function1");
    type_into(&ctx, &mut editor, "functions[0].name", "bump");
    click(&ctx, &mut editor, "functions[0].inputs+");
    type_into(&ctx, &mut editor, "functions[0].inputs[0].name", "by");
    click(&ctx, &mut editor, "functions[0].actions+");
    click(&ctx, &mut editor, "functions[0].actions+move");
    // The Function Input menu is offered inside the function.
    let x = "functions[0].actions[0].by[0]";
    click(&ctx, &mut editor, &format!("{x}~"));
    click(&ctx, &mut editor, &format!("{x}~Function Input"));
    click(&ctx, &mut editor, &format!("{x}~input:by"));
    // Run Function from both events, each with its own value.
    for (event, value) in [(0, "1"), (1, "3")] {
        click(&ctx, &mut editor, &format!("events[{event}].actions+"));
        click(
            &ctx,
            &mut editor,
            &format!("events[{event}].actions+run_function"),
        );
        let run = &event_actions(&editor, event)[0];
        assert_eq!(run.arg("function"), Some(&Arg::Name("bump".into())));
        type_into(
            &ctx,
            &mut editor,
            &format!("events[{event}].actions[0].inputs[0].value"),
            value,
        );
    }
    // An event has no Function Input in its menus.
    let value = "events[0].actions[0].inputs[0].value";
    click(&ctx, &mut editor, &format!("{value}~"));
    assert!(drawn(&ctx, &format!("{value}~Variable")));
    assert!(!drawn(&ctx, &format!("{value}~Function Input")));
    click(&ctx, &mut editor, &format!("{value}~"));
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("the function and its calls compile: {:?}", editor.check());
    };
    assert_eq!(
        text,
        r#"{
  "functions": [
    {
      "name": "bump",
      "inputs": [{ "name": "by", "type": "number" }],
      "actions": [
        { "do": "move", "by": [{ "input": "by" }, 0, 0] }
      ]
    }
  ],
  "events": [
    {
      "on": "start",
      "actions": [
        { "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": 1 }] }
      ]
    },
    {
      "on": "click",
      "actions": [
        { "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": 3 }] }
      ]
    }
  ]
}
"#
    );
    assert!(compile(&text).is_ok());
    let mut reopened = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(text.clone()),
    );
    assert_eq!(reopened.check().unwrap(), (text.clone(), None));
    // Drawing the reopened file changes nothing.
    let other = egui::Context::default();
    frame(&other, &mut reopened, Vec::new());
    frame(&other, &mut reopened, Vec::new());
    assert_eq!(draft(&reopened).to_json(), text);
}

const CALLED: &str = r#"{ "functions": [{ "name": "bump", "inputs": [{ "name": "by", "type": "number" }],
        "actions": [{ "do": "move", "by": [{ "input": "by" }, 0, 0] }] }],
    "events": [
        { "on": "start", "actions": [{ "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": "three" }] }] },
        { "on": "click", "actions": [{ "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": 2 }] }] }
    ] }"#;

#[test]
fn a_wrong_input_type_or_a_deleted_function_disables_save_with_the_place_in_words() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(CALLED.into()),
    );
    frame(&ctx, &mut editor, Vec::new());
    let message = editor.check().unwrap().1.unwrap();
    assert_eq!(
        message,
        "On Start › Run Function › by: expected a number, found text"
    );
    assert_eq!(click(&ctx, &mut editor, "save"), None);
    assert!(!ctx.read_response(control(&ctx, "save")).unwrap().enabled());
    // A mistake inside the function is named by the function.
    let fixed = CALLED.replace(r#""value": "three""#, r#""value": 3"#);
    let inside = fixed.replace(
        r#""by": [{ "input": "by" }, 0, 0]"#,
        r#""by": [{ "input": "speed" }, 0, 0]"#,
    );
    let mut editor = Editor::open("door".into(), "Assets/Door.vscript".into(), Ok(inside));
    assert_eq!(
        editor.check().unwrap().1.unwrap(),
        "Function bump › Move › By: this function has no input \"speed\""
    );
    // Removing a function that is still run leaves a clear error.
    let mut editor = Editor::open("door".into(), "Assets/Door.vscript".into(), Ok(fixed));
    frame(&ctx, &mut editor, Vec::new());
    assert_eq!(editor.check().unwrap().1, None);
    editor.draft.as_mut().unwrap().functions.clear();
    frame(&ctx, &mut editor, Vec::new());
    let message = editor.check().unwrap().1.unwrap();
    assert!(
        message.starts_with("On Start › Run Function › Function: no function named \"bump\""),
        "{message}"
    );
    assert_eq!(click(&ctx, &mut editor, "save"), None);
    assert!(!ctx.read_response(control(&ctx, "save")).unwrap().enabled());
}

#[test]
fn renaming_a_function_or_an_input_updates_its_uses_in_one_undo_step() {
    let ctx = egui::Context::default();
    let source = CALLED.replace(r#""value": "three""#, r#""value": 1"#);
    let mut editor = Editor::open(
        "door".into(),
        "Assets/Door.vscript".into(),
        Ok(source.clone()),
    );
    let opened = draft(&editor).to_json();
    frame(&ctx, &mut editor, Vec::new());
    let calls = |editor: &Editor| {
        (0..2)
            .map(|event| {
                let run = &event_actions(editor, event)[0];
                let Some(Arg::Name(function)) = run.arg("function") else {
                    panic!("{run:?}");
                };
                let Some(Arg::Inputs(inputs)) = run.arg("inputs") else {
                    panic!("{run:?}");
                };
                format!("{function}({})", inputs[0].name)
            })
            .collect::<Vec<_>>()
    };
    type_into(&ctx, &mut editor, "functions[0].name", "push");
    assert_eq!(draft(&editor).functions[0].name, "push");
    assert_eq!(calls(&editor), ["push(by)", "push(by)"]);
    type_into(&ctx, &mut editor, "functions[0].inputs[0].name", "amount");
    assert_eq!(calls(&editor), ["push(amount)", "push(amount)"]);
    let renamed = draft(&editor).to_json();
    assert!(renamed.contains(r#"{ "input": "amount" }"#), "{renamed}");
    assert_eq!(
        editor.check().unwrap().1,
        None,
        "the renamed script compiles"
    );
    // One Undo undoes the input rename with its uses, the next the function's.
    let undo = |ctx: &egui::Context, editor: &mut Editor| {
        frame(ctx, editor, vec![key(egui::Key::Z, egui::Modifiers::CTRL)]);
    };
    undo(&ctx, &mut editor);
    assert_eq!(calls(&editor), ["push(by)", "push(by)"]);
    assert!(draft(&editor).to_json().contains(r#"{ "input": "by" }"#));
    undo(&ctx, &mut editor);
    assert_eq!(calls(&editor), ["bump(by)", "bump(by)"]);
    assert_eq!(draft(&editor).to_json(), opened);
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(calls(&editor), ["push(by)", "push(by)"]);
    // Adding an input gives each call a value for it.
    click(&ctx, &mut editor, "functions[0].inputs+");
    let Some(Arg::Inputs(inputs)) = event_actions(&editor, 1)[0].arg("inputs") else {
        panic!("inputs");
    };
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[1].name, "input1");
    assert_eq!(editor.check().unwrap().1, None);
}

#[path = "component_visual_script_tests/viewport.rs"]
mod viewport;

/// The Set Component Property list reaches the fields added from the runtime
/// field table: a Light's Enabled and a Slider's Value, each chosen as one
/// Undo step, save as the file names them.
#[test]
fn set_component_property_reaches_a_light_enabled_and_a_slider_value_one_undo_step_each() {
    let ctx = egui::Context::default();
    let mut editor = Editor::open(
        "panel".into(),
        "Assets/Panel.vscript".into(),
        Ok(r#"{ "events": [{ "on": "start", "actions": [] }] }"#.into()),
    );
    let undo = |ctx: &egui::Context, editor: &mut Editor| {
        frame(ctx, editor, vec![key(egui::Key::Z, egui::Modifiers::CTRL)]);
    };
    let redo = |ctx: &egui::Context, editor: &mut Editor| {
        frame(
            ctx,
            editor,
            vec![key(
                egui::Key::Z,
                egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
            )],
        );
    };
    let names = |editor: &Editor, index: usize| {
        let action = &event_actions(editor, 0)[index];
        (
            action.arg("component").cloned(),
            action.arg("field").cloned(),
            action.arg("value").cloned(),
        )
    };
    let name = |text: &str| Some(Arg::Name(text.into()));
    frame(&ctx, &mut editor, Vec::new());
    for _ in 0..2 {
        click(&ctx, &mut editor, "events[0].actions+");
        click(
            &ctx,
            &mut editor,
            "events[0].actions+set_component_property",
        );
    }
    // The Light's fields, in the catalog's order, include Enabled.
    let first = "events[0].actions[0]";
    click(&ctx, &mut editor, &format!("{first}.field"));
    for field in ["color", "enabled", "intensity"] {
        assert!(drawn(&ctx, &format!("{first}.field={field}")), "{field}");
    }
    click(&ctx, &mut editor, &format!("{first}.field=enabled"));
    assert_eq!(
        names(&editor, 0),
        (
            name("light"),
            name("enabled"),
            Some(Arg::Value(Expr::Bool(false)))
        )
    );
    undo(&ctx, &mut editor);
    assert_eq!(names(&editor, 0).1, name("intensity"), "one step back");
    redo(&ctx, &mut editor);
    assert_eq!(names(&editor, 0).1, name("enabled"));
    // Choosing the Slider keeps a number and chooses its Value.
    let second = "events[0].actions[1]";
    click(&ctx, &mut editor, &format!("{second}.component"));
    click(&ctx, &mut editor, &format!("{second}.component=ui_slider"));
    assert_eq!(
        names(&editor, 1),
        (
            name("ui_slider"),
            name("value"),
            Some(Arg::Value(Expr::Number(0.0)))
        )
    );
    undo(&ctx, &mut editor);
    assert_eq!(
        (names(&editor, 1).0, names(&editor, 1).1),
        (name("light"), name("intensity")),
        "one step back"
    );
    redo(&ctx, &mut editor);
    type_into(&ctx, &mut editor, &format!("{second}.value"), "0.5");
    let Some(Outcome::Save(text)) = click(&ctx, &mut editor, "save") else {
        panic!("the script compiles: {:?}", editor.checked);
    };
    for expected in [
        r#"{ "do": "set_component_property", "component": "light", "field": "enabled", "value": false }"#,
        r#"{ "do": "set_component_property", "component": "ui_slider", "field": "value", "value": 0.5 }"#,
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(compile(&text)
        .unwrap()
        .contains("\"UiSlider\", \"set_value\", 0.5, "));
}

#[path = "component_visual_script_tests/graph.rs"]
mod graph_view;

#[test]
fn visual_script_owns_escape_before_the_scene_inspector() {
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("level.scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut workspace =
        ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    workspace.workspace = Workspace::detached();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let draw = |workspace: &mut ComponentWorkspace, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    };
    for graph in [false, true] {
        for dirty in [false, true] {
            let mut editor = Editor::open(
                "door".into(),
                "Assets/Door.vscript".into(),
                Ok(r#"{"events":[{"on":"start","actions":[]}]}"#.into()),
            );
            editor.graph.active = graph;
            workspace.visual_script = Some(editor);
            draw(&mut workspace, vec![]);
            // Add a variable after opening, as the List button does. An
            // existing variable would focus its name on the first frame.
            let editor = workspace.visual_script.as_mut().unwrap();
            if dirty {
                editor.draft.as_mut().unwrap().variables.push(Variable {
                    name: "speed".into(),
                    value: VariableValue::Number(90.0),
                });
            }
            let before = draft(editor).to_json();
            draw(&mut workspace, vec![]);
            draw(&mut workspace, vec![press(egui::Key::Escape)]);
            if dirty {
                assert!(workspace.visual_script.as_ref().unwrap().confirm);
                draw(&mut workspace, vec![]);
                draw(&mut workspace, vec![press(egui::Key::Escape)]);
                let editor = workspace.visual_script.take().unwrap();
                assert!(!editor.confirm);
                assert_eq!(draft(&editor).to_json(), before);
            } else {
                assert!(workspace.visual_script.is_none(), "graph={graph}");
            }
            draw(&mut workspace, vec![]);
        }
    }
}
