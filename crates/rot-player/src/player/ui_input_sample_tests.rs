//! The Input Field sample in a player: keys reach its name box through the
//! player's own Game UI pass, and a letter fixed in the middle of the name
//! reaches the script.
use super::PlayerApp;
use rot_app::{egui, Application};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

fn start() -> rot_app::Runtime<PlayerApp> {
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
    let mut scene =
        ComponentScene::read_project_scene(&example.join("name-entry.scene.json")).unwrap();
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

#[test]
fn input_sample_takes_a_letter_fixed_in_the_middle_of_the_name() {
    let mut runtime = start();
    let context = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
    let mut pass = |runtime: &mut rot_app::Runtime<PlayerApp>, events| {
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
