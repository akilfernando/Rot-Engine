//! The Game view's Language preview on a copy of the localization sample.
use super::*;
use rot_scene::component_scene::ComponentSession;
use rot_scene::game_ui::{UiElement, UiFrame};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SAMPLE_FILES: [&str; 4] = [
    "menu.scene.json",
    "strings.csv",
    "Assets/languages.lua",
    "Assets/languages.lua.rotmeta",
];

/// A copy of `examples/content/localization` under `target/tmp`.
fn sample() -> (tempfile::TempDir, PathBuf) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("game-language-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/localization");
    fs::create_dir_all(dir.path().join("Assets")).unwrap();
    for file in SAMPLE_FILES {
        fs::copy(from.join(file), dir.path().join(file)).unwrap();
    }
    let path = dir.path().join("menu.scene.json");
    (dir, path)
}

fn open(path: &Path) -> ComponentWorkspace {
    ComponentWorkspace::new(path.to_owned(), ComponentSession::open(path).unwrap())
}

const SHOWN: [&str; 3] = ["play-text", "welcome-text", "coins-text"];
const AUTHORED: [&str; 3] = ["Play", "Welcome", "Coins"];

/// What a Canvas shows for each Text named in `ids`.
fn texts(ui: &UiFrame, ids: &[&str]) -> Vec<String> {
    ids.iter()
        .map(|wanted| {
            ui.plan
                .layers
                .iter()
                .flat_map(|layer| &layer.rows)
                .flat_map(|row| &row.elements)
                .find_map(|element| match element {
                    UiElement::Text { id, value } if id == wanted => {
                        Some(ui.text(id, value).into_owned())
                    }
                    _ => None,
                })
                .unwrap()
        })
        .collect()
}

/// The stopped Game view's Canvas as a capture takes it.
fn stopped_canvas(editor: &mut ComponentWorkspace) -> UiFrame {
    let settings = editor.physics_settings.clone();
    editor
        .game_view
        .prepare_preview(&editor.session, &settings, None, true);
    let frame = editor
        .game_capture_frame(&egui::Context::default(), [512, 512])
        .unwrap();
    frame.draw.ui().unwrap().clone()
}

fn stopped(editor: &mut ComponentWorkspace) -> Vec<String> {
    texts(&stopped_canvas(editor), &SHOWN)
}

fn guarded(observed: &Value) -> Value {
    json!({
        "expected_session_token": observed["result"]["session_token"],
        "expected_revision": observed["result"]["revision"]
    })
}

#[test]
fn the_stopped_game_view_shows_the_chosen_language_and_project_start_the_authored_text() {
    let (_dir, path) = sample();
    let mut editor = open(&path);
    assert_eq!(editor.preview_languages(), ["en", "fr", "ja"]);
    assert_eq!(editor.preview_language(), None);
    let authored = stopped_canvas(&mut editor);
    assert_eq!(texts(&authored, &SHOWN), AUTHORED);

    editor.set_preview_language(Some("fr".into()));
    // Placeholders and plural forms show as written, as Play shows a string
    // that has no values.
    let french = [
        "Jouer",
        "Bienvenue, {name}",
        "{count, plural, =0 {Aucune pièce} one {{count, number} pièce} other {{count, number} pièces}}",
    ];
    assert_eq!(stopped(&mut editor), french);
    // The strings the Game view gives its own Canvas, which Edit Canvas
    // also draws.
    let (strings, language, right_to_left) = editor.preview_strings().unwrap();
    let mut canvas = authored.clone();
    assert!(!right_to_left);
    canvas.show_language(&strings, &language, right_to_left);
    assert_eq!(texts(&canvas, &SHOWN), french);
    assert_eq!(&*canvas.language, "fr");

    editor.set_preview_language(None);
    assert_eq!(stopped(&mut editor), AUTHORED);
    assert!(editor.preview_strings().is_none());
}

#[test]
fn table_edits_refresh_and_undo_update_the_stopped_view_and_a_removed_column_falls_back() {
    let (dir, path) = sample();
    let strings = dir.path().join("strings.csv");
    let mut editor = open(&path);
    editor.set_preview_language(Some("fr".into()));
    assert_eq!(stopped(&mut editor)[0], "Jouer");

    // A cell edited through the shared table edit, then undone.
    let observed = editor.ai_command("session", "project_localization_inspect", &json!({}));
    let mut args = guarded(&observed);
    args["expected_table_identity"] = observed["result"]["table_identity"].clone();
    args["edit"] = json!({
        "action": "set_translation", "key": "menu.play", "language": "fr", "text": "Lancer"
    });
    let edited = editor.ai_command("session", "project_localization_edit", &args);
    assert_eq!(edited["ok"], true, "{edited}");
    assert_eq!(stopped(&mut editor)[0], "Lancer");
    let observed = editor.ai_command("session", "project_localization_inspect", &json!({}));
    let undo = editor.ai_command("session", "scene_undo", &guarded(&observed));
    assert_eq!(undo["ok"], true, "{undo}");
    assert_eq!(stopped(&mut editor)[0], "Jouer");

    // A change made outside the editor shows after Refresh Table.
    let table = fs::read_to_string(&strings).unwrap();
    fs::write(&strings, table.replace("Jouer", "Démarrer")).unwrap();
    assert_eq!(stopped(&mut editor)[0], "Jouer");
    editor.refresh_localization_settings();
    assert_eq!(stopped(&mut editor)[0], "Démarrer");

    // The French column is removed: the choice returns to Project Start.
    fs::write(&strings, "key,en,ja\nmenu.play,Start,プレイ\n").unwrap();
    editor.refresh_localization_settings();
    assert_eq!(stopped(&mut editor), AUTHORED);
    assert_eq!(editor.preview_language(), None);
    assert_eq!(editor.preview_languages(), ["en", "ja"]);
}

#[test]
fn a_project_without_a_table_shows_no_language_menu() {
    let (dir, path) = sample();
    fs::remove_file(dir.path().join("strings.csv")).unwrap();
    let mut editor = open(&path);
    assert!(editor.preview_languages().is_empty());
    assert_eq!(stopped(&mut editor), AUTHORED);

    let ctx = egui::Context::default();
    let mut drawn = Vec::new();
    for languages in [Vec::new(), vec!["en".to_owned()]] {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let before = ui.next_widget_position();
            assert_eq!(super::menu(ui, None, &languages, true), None);
            drawn.push(ui.next_widget_position() != before);
        });
        output.textures_delta.clear();
    }
    assert_eq!(drawn, [false, true]);
}

/// Every file the preview must leave alone, with its bytes.
fn project_bytes(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    ["strings.csv", "menu.scene.json", ".rot-project.json"]
        .iter()
        .map(|name| root.join(name))
        .chain(std::iter::once(
            root.join(".rot-cache/play-saves/default.json"),
        ))
        .map(|path| {
            let bytes = fs::read(&path).ok();
            (path, bytes)
        })
        .collect()
}

#[test]
fn play_starts_in_the_preview_language_over_the_saved_choice_and_saves_nothing() {
    let (dir, path) = sample();
    let root = dir.path().canonicalize().unwrap();
    let store = rot_support::save_data::SaveStore::for_editor(&root).unwrap();
    let mut saved = rot_support::save_data::SaveMap::new();
    saved.insert("rot.settings".into(), json!({"language": "en"}));
    store
        .write("default", &store.load("default").unwrap().revision, &saved)
        .unwrap();

    let mut editor = open(&path);
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.assets_loading() {
        assert!(Instant::now() < deadline, "project assets did not load");
        editor.poll_runtime(&ctx);
        std::thread::sleep(Duration::from_millis(2));
    }
    let frame = |editor: &mut ComponentWorkspace| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_workspace(ui, false);
        });
        output.textures_delta.clear();
    };
    // A new Play's language and what its keyed Play Text shows once it has
    // drawn a tick; then Stop.
    let inspect = |editor: &mut ComponentWorkspace| {
        editor.ai_command("scene", "behavior_runtime_inspect", &json!({}))["result"].clone()
    };
    let mut last_epoch = 0;
    let mut play = |editor: &mut ComponentWorkspace| {
        editor.command(Action::Play);
        let deadline = Instant::now() + Duration::from_secs(20);
        let (epoch, shown) = loop {
            frame(editor);
            let shown = editor
                .runtime
                .displayed_frame()
                .filter(|frame| frame.tick > 0 && frame.key.reset_epoch > last_epoch)
                .and_then(|frame| {
                    let ui = frame.draw_frame.as_ref()?.ui()?;
                    Some((
                        frame.key.reset_epoch,
                        (ui.language.to_string(), texts(ui, &["play-text"]).remove(0)),
                    ))
                });
            if let Some(shown) = shown {
                break shown;
            }
            assert!(Instant::now() < deadline, "Play did not start");
            std::thread::sleep(Duration::from_millis(2));
        };
        last_epoch = epoch;
        editor.command(Action::Play);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            frame(editor);
            let report = inspect(editor);
            if report["visible"] == false && report["busy"] == false {
                break;
            }
            assert!(Instant::now() < deadline, "Play did not stop: {report}");
            std::thread::sleep(Duration::from_millis(2));
        }
        shown
    };

    // Project Start: the saved English.
    assert_eq!(play(&mut editor), ("en".into(), "Play".into()));
    let before = project_bytes(&root);
    assert!(before.iter().any(|(_, bytes)| bytes.is_some()));
    editor.set_preview_language(Some("fr".into()));
    assert_eq!(play(&mut editor), ("fr".into(), "Jouer".into()));
    assert_eq!(project_bytes(&root), before);
    assert_eq!(
        store.load("default").unwrap().data["rot.settings"]["language"],
        "en"
    );
}

const LONG: [&str; 3] = [
    "[Pĺåý~~]",
    "[Ŵéĺćömé,~~~~ {name}]",
    "[{count, plural, =0 {Ńö ćöîńš ýéť~~~~~} one {{count, number} ćöîń~~} other {{count, number} ćöîńš~~~}}]",
];

#[test]
fn test_long_text_lengthens_the_base_language_and_adds_no_column() {
    let (dir, path) = sample();
    let root = dir.path().canonicalize().unwrap();
    let before = project_bytes(&root);
    let mut editor = open(&path);
    editor.set_preview_choice(PreviewChoice::LongText);
    assert_eq!(editor.preview_languages(), ["en", "fr", "ja"]);
    assert_eq!(editor.preview_language(), None);
    // No fallback is set: the first column, which a run with no system
    // languages starts in. Places and plural forms are kept.
    assert_eq!(stopped(&mut editor), LONG);
    assert_eq!(&*editor.preview_strings().unwrap().1, "en");
    let inspected = editor.ai_command("session", "project_localization_inspect", &json!({}));
    assert_eq!(inspected["result"]["languages"], json!(["en", "fr", "ja"]));
    assert_eq!(inspected["result"]["preview_language"], Value::Null);
    assert_eq!(inspected["result"]["preview_long_text"], true);
    editor.set_preview_choice(PreviewChoice::ProjectStart);
    assert_eq!(stopped(&mut editor), AUTHORED);
    assert_eq!(project_bytes(&root), before);

    // With a Fallback Language, that language is lengthened.
    fs::write(
        root.join(".rot-project.json"),
        br#"{"player":{"title":"Menu","localization":{"fallback_language":"fr"}}}"#,
    )
    .unwrap();
    let mut editor = open(&path);
    editor.set_preview_choice(PreviewChoice::LongText);
    assert_eq!(stopped(&mut editor)[0], "[Ĵöûéŕ~~]");
    assert_eq!(&*editor.preview_strings().unwrap().1, "fr");
}

#[test]
fn the_built_in_font_draws_every_letter_the_test_language_adds() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.label("x");
    });
    output.textures_delta.clear();
    let added: String = rot_scene::localization::pseudo::added_characters().collect();
    assert!(added.chars().count() > 30);
    for c in added.chars() {
        let drawn = ctx.fonts_mut(|fonts| fonts.has_glyph(&egui::FontId::proportional(14.0), c));
        assert!(drawn, "the built-in font lacks {c:?}");
    }
    // The check can fail: the font has no white square brackets.
    let bracket =
        ctx.fonts_mut(|fonts| fonts.has_glyph(&egui::FontId::proportional(14.0), '\u{27e6}'));
    assert!(!bracket);
}

/// Start Play, wait for its first drawn tick, read the language and the
/// shown Texts, then Stop.
fn play_once(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    last_epoch: &mut u64,
) -> (String, Vec<String>) {
    let frame = |editor: &mut ComponentWorkspace| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_workspace(ui, false);
        });
        output.textures_delta.clear();
    };
    editor.command(Action::Play);
    let deadline = Instant::now() + Duration::from_secs(20);
    let (epoch, shown) = loop {
        frame(editor);
        let shown = editor
            .runtime
            .displayed_frame()
            .filter(|frame| frame.tick > 0 && frame.key.reset_epoch > *last_epoch)
            .and_then(|frame| {
                let ui = frame.draw_frame.as_ref()?.ui()?;
                let texts = texts(ui, &SHOWN);
                // Values from the script's first callback are drawn.
                (!texts[1].contains("{name}"))
                    .then(|| (frame.key.reset_epoch, (ui.language.to_string(), texts)))
            });
        if let Some(shown) = shown {
            break shown;
        }
        assert!(Instant::now() < deadline, "Play did not start");
        std::thread::sleep(Duration::from_millis(2));
    };
    *last_epoch = epoch;
    editor.command(Action::Play);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        frame(editor);
        let report =
            editor.ai_command("scene", "behavior_runtime_inspect", &json!({}))["result"].clone();
        if report["visible"] == false && report["busy"] == false {
            break;
        }
        assert!(Instant::now() < deadline, "Play did not stop: {report}");
        std::thread::sleep(Duration::from_millis(2));
    }
    shown
}

#[test]
fn play_in_test_long_text_fills_values_reports_the_base_language_and_saves_nothing() {
    let (dir, path) = sample();
    let root = dir.path().canonicalize().unwrap();
    let store = rot_support::save_data::SaveStore::for_editor(&root).unwrap();
    let mut saved = rot_support::save_data::SaveMap::new();
    saved.insert("rot.settings".into(), json!({"language": "en"}));
    store
        .write("default", &store.load("default").unwrap().revision, &saved)
        .unwrap();
    let before = project_bytes(&root);

    let mut editor = open(&path);
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.assets_loading() {
        assert!(Instant::now() < deadline, "project assets did not load");
        editor.poll_runtime(&ctx);
        std::thread::sleep(Duration::from_millis(2));
    }
    editor.set_preview_choice(PreviewChoice::LongText);
    let mut epoch = 0;
    let (language, shown) = play_once(&mut editor, &ctx, &mut epoch);
    assert_eq!(language, "en");
    assert_eq!(
        shown,
        ["[Pĺåý~~]", "[Ŵéĺćömé,~~~~ Ada]", "[1,250 ćöîńš~~~]"]
    );
    // The script read the base language and its lengthened string.
    assert!(
        editor
            .console
            .entries()
            .any(|entry| entry.text.ends_with("language en: [Pĺåý~~]")),
        "{:?}",
        editor
            .console
            .entries()
            .map(|entry| &entry.text)
            .collect::<Vec<_>>()
    );
    assert_eq!(project_bytes(&root), before);
    assert!(!fs::read_to_string(root.join("strings.csv"))
        .unwrap()
        .contains('['));

    // Project Start plays the table as it is again.
    editor.set_preview_choice(PreviewChoice::ProjectStart);
    let (language, shown) = play_once(&mut editor, &ctx, &mut epoch);
    assert_eq!(language, "en");
    assert_eq!(shown, ["Play", "Welcome, Ada", "1,250 coins"]);
    assert_eq!(project_bytes(&root), before);
}

/// P5B-265: a stopped Canvas shows a prompt as Play starts, on the keyboard,
/// in the chosen language and with the authored binding.
#[test]
fn the_stopped_game_view_shows_prompts_for_the_keyboard() {
    let (dir, path) = sample();
    let strings = dir.path().join("strings.csv");
    let table = fs::read_to_string(&strings).unwrap();
    assert!(table.contains("Jouer"));
    let table = table.replace("Jouer", "Jouer ({action:jump})");
    fs::write(&strings, table + "input.key.space,,Espace,\n").unwrap();
    let mut editor = open(&path);
    let action = json!({"kind": {"type": "button", "keys": ["space"],
        "gamepad_buttons": ["south"]}});
    let mut args = guarded(&editor.ai_command("session", "scene_inspect", &json!({})));
    args["action_id"] = json!("jump");
    args["definition"] = action;
    let set = editor.ai_command("session", "behavior_action_set", &args);
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(stopped(&mut editor), AUTHORED);
    editor.set_preview_language(Some("fr".into()));
    assert_eq!(stopped(&mut editor)[0], "Jouer (Espace)");
}

/// Pictures by language: the stopped Game view draws the previewed one, and
/// Project Start the originals.
#[test]
fn the_stopped_game_view_draws_the_previewed_languages_pictures() {
    let (dir, path) = sample();
    let table = dir.path().join("localized-assets.csv");
    fs::write(&table, "asset,en,fr,ja\nsign,,sign-fr,\n").unwrap();
    let mut editor = open(&path);
    let sign = |editor: &mut ComponentWorkspace| {
        let settings = editor.physics_settings.clone();
        editor
            .game_view
            .prepare_preview(&editor.session, &settings, None, true);
        let frame = editor
            .game_capture_frame(&egui::Context::default(), [512, 512])
            .unwrap();
        let choices = frame.draw.language_assets();
        choices.map_or("sign".to_owned(), |choices| {
            choices.pick("sign", |_| true).to_owned()
        })
    };
    assert_eq!(sign(&mut editor), "sign");
    editor.set_preview_language(Some("fr".into()));
    assert_eq!(sign(&mut editor), "sign-fr");
    editor.set_preview_language(Some("en".into()));
    assert_eq!(sign(&mut editor), "sign");
    // An edit of the table shows once the Game view reads it again.
    editor.set_preview_language(Some("fr".into()));
    fs::write(&table, "asset,en,fr,ja\nsign,,other,\n").unwrap();
    editor.game_view.forget_language_table();
    assert_eq!(sign(&mut editor), "other");
}
