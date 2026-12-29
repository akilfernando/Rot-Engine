//! Pictures and Sounds: each change is one Undo step, the Check lists what
//! the game would pass over, and Find Uses counts the entries.
use super::super::super::ProjectPage;
use super::*;
use rot_scene::component_scene::ComponentSession;
use serde_json::{json, Value};
use std::fs;

const TONE: &[u8] = include_bytes!("../../../rot-assets/tests/fixtures/audio/tone.ogg");

fn png(size: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![90; (size * size * 3) as usize])
        .unwrap();
    writer.finish().unwrap();
    bytes
}

/// A project with a picture and a sound, a French one of each, and a table
/// of two languages.
fn project() -> (tempfile::TempDir, ComponentWorkspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("Assets")).unwrap();
    for (id, name, bytes) in [
        ("sign", "sign.png", png(8)),
        ("sign-fr", "sign-fr.png", png(16)),
        ("voice", "voice.ogg", TONE.to_vec()),
        ("voice-fr", "voice-fr.ogg", TONE.to_vec()),
    ] {
        fs::write(root.join("Assets").join(name), bytes).unwrap();
        fs::write(
            root.join("Assets").join(format!("{name}.rotmeta")),
            format!(r#"{{"id":"{id}"}}"#),
        )
        .unwrap();
    }
    fs::write(root.join("strings.csv"), "key,en,fr\nplay,Play,Jouer\n").unwrap();
    let scene = rot_scene::component_scene::ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("signs")).unwrap(),
    )
    .unwrap();
    let path = root.join("signs.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    if editor.assets.is_none() {
        let (assets, issues) = AssetStore::open_project(&root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        editor.assets = Some(assets);
    }
    (dir, editor)
}

fn publish(editor: &mut ComponentWorkspace, edit: LanguageAssetsEdit) {
    let file = editor
        .localization_project()
        .unwrap()
        .read_language_assets()
        .unwrap();
    let languages = ["en".to_owned(), "fr".to_owned()];
    editor
        .publish_language_assets(file.as_ref(), edit, &languages)
        .unwrap();
}

fn set(asset: &str, language: &str, replacement: &str) -> LanguageAssetsEdit {
    LanguageAssetsEdit::SetReplacement {
        asset: asset.into(),
        language: language.into(),
        replacement: replacement.into(),
    }
}

fn add(asset: &str) -> LanguageAssetsEdit {
    LanguageAssetsEdit::AddAsset {
        asset: asset.into(),
    }
}

fn command(editor: &mut ComponentWorkspace, name: &str, mut args: Value) -> Value {
    let observed = editor.ai_command("session", "scene_inspect", &json!({}));
    args["expected_session_token"] = observed["result"]["session_token"].clone();
    args["expected_revision"] = observed["result"]["revision"].clone();
    let reply = editor.ai_command("session", name, &args);
    assert_eq!(reply["ok"], true, "{name}: {reply}");
    reply
}

fn check_rows(editor: &mut ComponentWorkspace) -> Vec<Value> {
    let reply = editor.ai_command(
        "session",
        "project_localization_inspect",
        &json!({"check": 0, "limit": 64}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let rows = reply["result"]["check"]["rows"].as_array().unwrap();
    rows.iter()
        .filter(|row| row.get("asset").is_some())
        .cloned()
        .collect()
}

#[test]
fn each_change_to_the_table_is_one_undo_step() {
    let (dir, mut editor) = project();
    let path = dir.path().join(ASSETS_FILE);
    let mut versions: Vec<Option<Vec<u8>>> = vec![None];
    for edit in [
        add("sign"),
        set("sign", "fr", "sign-fr"),
        set("sign", "fr", ""),
        LanguageAssetsEdit::RemoveAsset {
            asset: "sign".into(),
        },
    ] {
        publish(&mut editor, edit);
        versions.push(Some(fs::read(&path).unwrap()));
    }
    assert_eq!(
        versions[2].as_deref(),
        Some(b"asset,en,fr\nsign,,sign-fr\n".as_slice())
    );
    assert!(!editor.session.is_dirty(), "the scene did not change");
    let read = || fs::read(&path).ok();
    for version in versions.iter().rev().skip(1) {
        command(&mut editor, "scene_undo", json!({}));
        assert_eq!(&read(), version);
    }
    for version in versions.iter().skip(1) {
        command(&mut editor, "scene_redo", json!({}));
        assert_eq!(&read(), version);
    }
    // A change made elsewhere is not overwritten.
    fs::write(&path, "asset,en,fr\nvoice,,voice-fr\n").unwrap();
    let stale = (
        Arc::from(versions[1].clone().unwrap()),
        Arc::new(LanguageAssets::default()),
    );
    let refused = editor.publish_language_assets(
        Some(&stale),
        add("sign"),
        &["en".to_owned(), "fr".to_owned()],
    );
    assert!(refused.unwrap_err().contains(ASSETS_CHANGED));
    assert_eq!(read().unwrap(), b"asset,en,fr\nvoice,,voice-fr\n");
}

#[test]
fn check_lists_a_missing_asset_a_different_kind_and_an_unknown_language() {
    let (dir, mut editor) = project();
    let path = dir.path().join(ASSETS_FILE);
    fs::write(&path, "asset,en,fr\nsign,,sign-fr\nvoice,,voice-fr\n").unwrap();
    assert!(check_rows(&mut editor).is_empty());
    fs::write(
        &path,
        "asset,en,fr,de\nsign,voice,gone,sign-fr\nlost,,sign-fr,\n",
    )
    .unwrap();
    let rows = check_rows(&mut editor);
    let kinds: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row["kind"].as_str().unwrap(),
                row["asset"].as_str().unwrap_or(""),
                row["replacement"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert!(
        kinds.contains(&("different_asset_kind", "sign", "voice")),
        "{rows:?}"
    );
    assert!(
        kinds.contains(&("missing_asset", "sign", "gone")),
        "{rows:?}"
    );
    assert!(
        kinds.contains(&("missing_asset", "lost", "lost")),
        "{rows:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|(kind, ..)| *kind == "unknown_asset_language"),
        "{rows:?}"
    );
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn find_uses_counts_the_rows_and_cells_that_name_an_asset() {
    use crate::scene_editor::component_workspace::project_uses_scan::{find, FileKind, Query};
    let (dir, editor) = project();
    let path = dir.path().join(ASSETS_FILE);
    fs::write(&path, "asset,en,fr\nsign,sign,sign-fr\n").unwrap();
    let store = editor.assets.as_ref().unwrap();
    let uses = |id: &str| {
        let source = &store.infos().find(|info| info.id == id).unwrap().source;
        find(dir.path(), &Query { id, source }, &|| false)
    };
    for (id, count) in [("sign", Some(2)), ("sign-fr", Some(1)), ("voice", None)] {
        let found = uses(id);
        assert!(found.unreadable.is_empty(), "{found:?}");
        let table = found
            .uses
            .iter()
            .find(|row| row.kind == FileKind::LocalizedAssets);
        assert_eq!(table.map(|row| row.count), count, "{id}: {found:?}");
        assert!(table.is_none_or(|row| row.file == ASSETS_FILE));
    }
    // A table that cannot be read is a gap, not "no uses".
    fs::write(&path, "asset,en\nsign,a,b\n").unwrap();
    let found = uses("sign");
    assert_eq!(found.unreadable.len(), 1, "{found:?}");
    assert_eq!(found.unreadable[0].0, ASSETS_FILE);
}

/// The page itself: the toggle shows it, and Remove Asset is one step.
#[test]
fn the_page_shows_the_table_and_removes_an_asset() {
    let (dir, mut editor) = project();
    let path = dir.path().join(ASSETS_FILE);
    let table = b"asset,en,fr\nsign,,sign-fr\n";
    fs::write(&path, table).unwrap();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut frame = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
        time += 0.02;
        let input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            editor.show_workspace(ui, false);
        });
        output.textures_delta.clear();
    };
    let enter = [true, false].map(|pressed| egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    editor.project_settings = Some(ProjectPage::Localization);
    frame(&mut editor, vec![]);
    frame(&mut editor, vec![]);
    for label in [Text::LocalizedAssets, Text::LocalizedAssetsRemove] {
        let id = component_field::test_field(&ctx, label).unwrap_or_else(|| panic!("{label:?}"));
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&mut editor, vec![]);
        frame(&mut editor, enter.to_vec());
        frame(&mut editor, vec![]);
    }
    assert_eq!(fs::read(&path).unwrap(), b"asset,en,fr\n");
    command(&mut editor, "scene_undo", json!({}));
    assert_eq!(fs::read(&path).unwrap(), table);
}
