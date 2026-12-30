//! The right-to-left sample in a player: its list of languages turns the
//! menu round, and its strings keep a Latin name and a number in order.
use super::PlayerApp;
use rot_app::{egui, Application};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path, path::PathBuf, sync::Arc};

/// The Canvas is 720 units high.
const SCALE: f32 = 1.5;
const SCREEN: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::pos2(1280.0 * SCALE, 720.0 * SCALE),
};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/right-to-left")
}

fn start() -> rot_app::Runtime<PlayerApp> {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for name in ["menu.lua", "menu.lua.rotmeta"] {
        fs::copy(
            example().join("Assets").join(name),
            temp.path().join("Assets").join(name),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example().join("menu.scene.json")).unwrap();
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
    let mut app = PlayerApp::from_component_scene(
        "Right to Left".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let strings = fs::read(example().join("strings.csv")).unwrap();
    app.set_string_table(Arc::new(
        rot_scene::localization::StringTable::parse_bytes(&strings).unwrap(),
    ));
    // The project's own settings, and its own fonts.
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(example().join(".rot-project.json")).unwrap()).unwrap();
    let settings: rot_scene::localization::LocalizationSettings =
        serde_json::from_value(project["player"]["localization"].clone()).unwrap();
    let loaded = rot_app::game_fonts::load(&settings.fonts, |path, _| {
        fs::read(example().join(path)).map_err(|error| error.to_string())
    });
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    app.set_game_fonts(loaded.fonts);
    app.set_localization(settings, Default::default());
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

/// Each text the menu draws, without the invisible marks round its values,
/// and the left and right edges of its letters in Canvas units.
fn drawn(
    context: &egui::Context,
    runtime: &mut rot_app::Runtime<PlayerApp>,
) -> Vec<(String, [f32; 2])> {
    let mut shapes = Vec::new();
    // The fonts are there from the second pass on.
    for _ in 0..3 {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            },
            |ui| {
                runtime
                    .app_mut()
                    .viewport_game_ui(ui, SCREEN, true, true, None)
                    .unwrap();
                runtime
                    .app_mut()
                    .viewport_overlay(ui.painter(), SCREEN)
                    .unwrap();
            },
        );
        output.textures_delta.clear();
        shapes = output.shapes;
    }
    shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => {
                let edges = text.galley.rect.translate(text.pos.to_vec2());
                let plain = text.galley.text().replace(['\u{2068}', '\u{2069}'], "");
                Some((plain, [edges.left() / SCALE, edges.right() / SCALE]))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn right_to_left_sample_turns_its_menu_round_in_arabic_and_hebrew() {
    let mut runtime = start();
    let context = egui::Context::default();
    let choose = |runtime: &mut rot_app::Runtime<PlayerApp>, index: f32| {
        let chosen = rot_scene::game_ui::UiInput::ValueChanged("language".into(), index);
        runtime
            .app_mut()
            .dispatch_game_ui(chosen, Default::default())
            .unwrap();
    };
    let edges = |drawn: &[(String, [f32; 2])], text: &str| {
        drawn
            .iter()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text} is not in {drawn:?}"))
            .1
    };
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1.0, "{a} is not {b}");
    let english = drawn(&context, &mut runtime);
    // The panel is 40 units from the left and pads its rows by 28.
    near(edges(&english, "Main Menu")[0], 68.0);
    near(edges(&english, "Play")[0], 86.0);
    near(edges(&english, "Welcome, Ali")[0], 500.0);
    assert!(edges(&english, "Coins: 1,250")[0] > 900.0);
    for (index, title, play, welcome, coins) in [
        (1.0, "القائمة الرئيسية", "العب", "مرحبا Ali", "عملات: 1,250"),
        (2.0, "תפריט ראשי", "שחק", "שלום Ali", "מטבעות: 1,250"),
    ] {
        choose(&mut runtime, index);
        let shown = drawn(&context, &mut runtime);
        near(edges(&shown, title)[1], 1280.0 - 68.0);
        near(edges(&shown, play)[1], 1280.0 - 86.0);
        near(edges(&shown, welcome)[1], 1280.0 - 500.0);
        assert!(edges(&shown, coins)[1] < 380.0);
    }
    choose(&mut runtime, 0.0);
    assert_eq!(drawn(&context, &mut runtime), english);
}
