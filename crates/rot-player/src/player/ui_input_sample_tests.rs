//! The Input Field samples through the player's own Game UI pass.
use super::PlayerApp;
use rot_app::{egui, Application};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

fn start(scene_name: &str) -> rot_app::Runtime<PlayerApp> {
    play(load_sample(scene_name))
}

fn load_sample(scene_name: &str) -> ComponentScene {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-input");
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example.join(scene_name)).unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    scene
}

fn play(scene: ComponentScene) -> rot_app::Runtime<PlayerApp> {
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Input".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn game_ui_pass(
    runtime: &mut rot_app::Runtime<PlayerApp>,
    context: &egui::Context,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        },
        |ui| {
            runtime
                .app_mut()
                .viewport_game_ui(ui, screen, true, true, None)
                .unwrap();
        },
    );
    output.textures_delta.clear();
    output
}

#[test]
fn input_sample_takes_a_letter_fixed_in_the_middle_of_the_name() {
    let mut runtime = start("name-entry.scene.json");
    let context = egui::Context::default();
    let pass = |runtime: &mut rot_app::Runtime<PlayerApp>, events| {
        game_ui_pass(runtime, &context, events);
    };
    let key = |key| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let shown = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        let greeting = ui
            .overrides
            .get("greeting-text")
            .and_then(|entry| entry.text.as_deref())
            .unwrap_or_default()
            .to_owned();
        let (entry, _) = ui.input_field("name").unwrap();
        (greeting, ui.input_text(entry).unwrap().to_owned())
    };
    // The box has focus as the first control. A player types Ana, moves
    // back one, removes the n and types d in its place.
    pass(&mut runtime, vec![egui::Event::Text("Ana".into())]);
    assert_eq!(shown(&runtime), ("Hello, Ana".into(), "Ana".into()));
    pass(&mut runtime, vec![key(egui::Key::ArrowLeft)]);
    pass(&mut runtime, vec![key(egui::Key::Backspace)]);
    assert_eq!(shown(&runtime), ("Hello, Aa".into(), "Aa".into()));
    pass(&mut runtime, vec![egui::Event::Text("d".into())]);
    assert_eq!(shown(&runtime), ("Hello, Ada".into(), "Ada".into()));
    // Select all and paste a name longer than the box: it is cut to fit.
    let select_all = egui::Event::Key {
        key: egui::Key::A,
        physical_key: Some(egui::Key::A),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    };
    pass(
        &mut runtime,
        vec![select_all, egui::Event::Paste("Ada\nByron King".into())],
    );
    assert_eq!(
        shown(&runtime),
        ("Hello, AdaByron Kin".into(), "AdaByron Kin".into())
    );
    pass(&mut runtime, vec![key(egui::Key::Enter)]);
    assert_eq!(shown(&runtime).0, "Welcome, AdaByron Kin!");
}

#[test]
fn input_sample_edits_and_submits_a_note_and_a_password() {
    let mut runtime = start("notes-and-password.scene.json");
    let context = egui::Context::default();
    let pass =
        |runtime: &mut rot_app::Runtime<PlayerApp>, events| game_ui_pass(runtime, &context, events);
    let key = |key, modifiers, pressed| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    };
    let check = |runtime: &rot_app::Runtime<PlayerApp>, note, password, status| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        for (object, expected) in [("note", note), ("password", password)] {
            let (entry, _) = ui.input_field(object).unwrap();
            assert_eq!(ui.input_text(entry), Some(expected), "{object}");
        }
        assert_eq!(ui.overrides["status-text"].text.as_deref(), Some(status));
        assert_eq!(game.tick(), 0);
    };
    let none = egui::Modifiers::NONE;
    let shift = egui::Modifiers::SHIFT;
    pass(
        &mut runtime,
        vec![
            egui::Event::Text("Two lines".into()),
            key(egui::Key::Enter, shift, true),
            key(egui::Key::Enter, shift, false),
            egui::Event::Paste("bring rope\r\nbring water".into()),
        ],
    );
    let note = "Two lines\nbring rope\nbring water";
    check(&runtime, note, "", "Note changed");
    pass(
        &mut runtime,
        vec![
            key(egui::Key::Enter, none, true),
            key(egui::Key::Enter, none, false),
        ],
    );
    check(&runtime, note, "", "Note submitted");

    let password = "e\u{301}👩‍🚀سلام";
    pass(
        &mut runtime,
        vec![
            key(egui::Key::Tab, none, true),
            egui::Event::Text(password.into()),
        ],
    );
    check(&runtime, note, password, "Password changed");
    let command = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    let copied = pass(
        &mut runtime,
        vec![
            key(egui::Key::A, command, true),
            egui::Event::Copy,
            egui::Event::Cut,
        ],
    );
    assert!(!copied
        .platform_output
        .commands
        .iter()
        .any(|command| matches!(command, egui::OutputCommand::CopyText(_))));
    check(&runtime, note, password, "Password changed");
    pass(&mut runtime, vec![key(egui::Key::Enter, none, true)]);
    check(&runtime, note, password, "Password submitted");
}

#[test]
fn input_sample_lua_set_text_replaces_the_multiline_draft_during_typing() {
    let mut scene = load_sample("notes-and-password.scene.json");
    assert_eq!(scene.script_files.len(), 1);
    scene.script_files.values_mut().next().unwrap().text = r#"
        return { on_value_changed = function(_, _, host)
            local field = host.self:component("UiInputField")
            if field.text == "draft\nlin!" or field.text == "kept\nrow?" then
                field:set_text("kept\nrow")
            end
        end }
    "#
    .into();
    let mut runtime = play(scene);
    let context = egui::Context::default();
    let check = |runtime: &rot_app::Runtime<PlayerApp>, expected| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        let (note, _) = ui.input_field("note").unwrap();
        assert_eq!(ui.input_text(note), Some(expected));
        assert_eq!(game.tick(), 0);
    };

    game_ui_pass(
        &mut runtime,
        &context,
        vec![egui::Event::Paste("draft\nline".into())],
    );
    check(&runtime, "draft\nline");
    game_ui_pass(
        &mut runtime,
        &context,
        vec![
            egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: Some(egui::Key::ArrowLeft),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Event::Text("!".into()),
        ],
    );
    check(&runtime, "kept\nrow");

    // The first correction clears the selection and places the caret at the
    // end. The second restores the same value the view already received.
    game_ui_pass(&mut runtime, &context, vec![egui::Event::Text("?".into())]);
    check(&runtime, "kept\nrow");
    game_ui_pass(&mut runtime, &context, vec![egui::Event::Text(".".into())]);
    check(&runtime, "kept\nrow.");
}
