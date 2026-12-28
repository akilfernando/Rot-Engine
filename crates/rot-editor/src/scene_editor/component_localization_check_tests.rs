//! The Check list on copies of the localization sample.
use super::super::super::ProjectPage;
use super::*;
use crate::scene_editor::component_field;
use rot_scene::component_scene::ComponentSession;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Only stops a hung test; nothing here is timed.
const HANG_GUARD: Duration = Duration::from_secs(600);

const SAMPLE_FILES: [&str; 4] = [
    "menu.scene.json",
    "strings.csv",
    "Assets/languages.lua",
    "Assets/languages.lua.rotmeta",
];

fn sample() -> (tempfile::TempDir, PathBuf) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("localization-check-")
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

fn check(editor: &mut ComponentWorkspace, offset: u64, limit: u64) -> Value {
    let reply = editor.ai_command(
        "session",
        "project_localization_inspect",
        &json!({"check": offset, "limit": limit}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"]["check"].clone()
}

/// Page through the whole list, waiting until Scenes in Build are read.
fn all_rows(editor: &mut ComponentWorkspace, limit: u64) -> Vec<Value> {
    let deadline = Instant::now() + HANG_GUARD;
    while check(editor, 0, 1)["complete"] != true {
        assert!(Instant::now() < deadline, "the scenes were not read");
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut rows = Vec::new();
    let mut offset = 0;
    loop {
        let page = check(editor, offset, limit);
        rows.extend(page["rows"].as_array().unwrap().iter().cloned());
        assert!(page["rows"].as_array().unwrap().len() as u64 <= limit);
        match page["next_check"].as_u64() {
            Some(next) => offset = next,
            None => {
                assert_eq!(page["total"], rows.len());
                return rows;
            }
        }
    }
}

/// Every file under a folder with its bytes.
fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn the_open_scene_and_the_table_rows_and_a_scene_with_none() {
    let (dir, path) = sample();
    let strings = dir.path().join("strings.csv");
    let table = fs::read_to_string(&strings).unwrap();
    fs::write(&strings, table.replace("Quit,Quitter,", "Quit,,")).unwrap();
    let mut editor = open(&path);
    let rows = all_rows(&mut editor, 1);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["kind"], "no_key");
    assert_eq!(rows[0]["object_id"], "title");
    assert_eq!(rows[0]["text"], "Rot Yard");
    assert_eq!(rows[0]["scene"], "menu.scene.json");
    assert_eq!(rows[0]["open"], true);
    assert_eq!(
        rows[1],
        json!({"kind": "untranslated", "key": "menu.quit", "language": "fr"})
    );
    // An unsaved key typo in the open scene shows at once.
    let observed = editor.ai_command("session", "scene_inspect", &json!({}));
    let mut text = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == "play")
        .unwrap()
        .components
        .iter()
        .find(|component| component.id == "play-text")
        .unwrap()
        .clone();
    if let rot_scene::component_scene::Component::UiText(value) = &mut text.kind {
        value.key = "menu.plya".into();
    }
    let edited = editor.ai_command(
        "session",
        "scene_components_edit",
        &json!({
            "expected_session_token": observed["result"]["session_token"],
            "expected_revision": observed["result"]["revision"],
            "edits": [{"operation": "replace", "object_id": "play", "component": text}],
        }),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    let rows = all_rows(&mut editor, 64);
    assert!(rows
        .iter()
        .any(|row| row["kind"] == "missing_key" && row["key"] == "menu.plya"));

    // A scene with nothing to translate and no table: no rows.
    let (empty, _) = sample();
    let path = empty.path().join("empty.scene.json");
    let scene = rot_scene::component_scene::ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("empty")).unwrap(),
    )
    .unwrap();
    scene.save_new(&path).unwrap();
    for file in SAMPLE_FILES {
        fs::remove_file(empty.path().join(file)).unwrap();
    }
    let mut editor = open(&path);
    assert!(all_rows(&mut editor, 64).is_empty());
    // Check may not be combined with a key.
    let reply = editor.ai_command(
        "session",
        "project_localization_inspect",
        &json!({"check": 0, "key": "menu.play"}),
    );
    assert_eq!(reply["error"]["code"], "invalid_arguments");
}

#[test]
fn scenes_in_build_are_read_from_disk_without_changing_a_file() {
    let (dir, path) = sample();
    let root = dir.path();
    let menu = fs::read_to_string(&path).unwrap();
    let other = menu
        .replace("\"id\": \"localization\"", "\"id\": \"other\"")
        .replace("\"key\": \"menu.play\"", "\"key\": \"menu.plya\"");
    assert_ne!(other, menu);
    fs::write(root.join("other.scene.json"), other).unwrap();
    fs::write(root.join("broken.scene.json"), b"{ not a scene").unwrap();
    fs::write(
        root.join(".rot-project.json"),
        serde_json::to_vec(&json!({"scenes_in_build": [
            {"file": "menu.scene.json", "scene_id": "localization"},
            {"file": "other.scene.json", "scene_id": "other"},
            {"file": "broken.scene.json", "scene_id": "broken"},
        ]}))
        .unwrap(),
    )
    .unwrap();
    let before = tree(root);
    let mut editor = open(&path);
    // Opening the scene takes a lock file; compare from here.
    let opened = tree(root);
    let rows = all_rows(&mut editor, 2);
    let summary: Vec<_> = rows
        .iter()
        .map(|row| {
            format!(
                "{} {} {}",
                row["scene"].as_str().unwrap_or("-"),
                row["kind"].as_str().unwrap(),
                row["object_id"].as_str().unwrap_or("")
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            "menu.scene.json no_key title",
            "other.scene.json no_key title",
            "other.scene.json missing_key play",
            "broken.scene.json unreadable_scene ",
        ],
        "{rows:?}"
    );
    assert_eq!(rows[1]["open"], false);
    assert!(rows[3]["problem"]
        .as_str()
        .unwrap()
        .contains("broken.scene.json"));
    let page = check(&mut editor, 0, 64);
    assert_eq!(page["scenes_read"], 2);
    assert_eq!(page["scenes_total"], 2);
    assert_eq!(tree(root), opened);
    drop(editor);
    // Nothing the check wrote is left behind either.
    let after: Vec<_> = tree(root)
        .into_iter()
        .filter(|(file, _)| before.iter().any(|(known, _)| known == file))
        .collect();
    assert_eq!(after, before);
}

/// The Localization page in Check mode: a row selects its object, and a
/// table row shows its key.
#[test]
fn choosing_a_row_selects_the_object_or_the_key() {
    let (dir, path) = sample();
    let strings = dir.path().join("strings.csv");
    let table = fs::read_to_string(&strings).unwrap();
    fs::write(&strings, table.replace("Quit,Quitter,", "Quit,,")).unwrap();
    let menu = fs::read_to_string(&path).unwrap();
    let other = menu.replace("\"id\": \"localization\"", "\"id\": \"other\"");
    fs::write(dir.path().join("other.scene.json"), other).unwrap();
    fs::write(
        dir.path().join(".rot-project.json"),
        serde_json::to_vec(&json!({"scenes_in_build": [
            {"file": "menu.scene.json", "scene_id": "localization"},
            {"file": "other.scene.json", "scene_id": "other"},
        ]}))
        .unwrap(),
    )
    .unwrap();
    let mut editor = open(&path);
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let time = std::cell::Cell::new(0.0);
    let picked = std::cell::RefCell::new(None);
    let frame = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
        time.set(time.get() + 0.02);
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1080.0),
                )),
                time: Some(time.get()),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(crate::scene_editor::OpenedScene::Picked(pin, _)) =
                    editor.show_workspace(ui, false)
                {
                    *picked.borrow_mut() = Some((
                        pin.filename().to_owned(),
                        pin.search_selection().map(str::to_owned),
                    ));
                }
            },
        );
        output.textures_delta.clear();
    };
    let enter = || {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect::<Vec<_>>()
    };
    let activate = |editor: &mut ComponentWorkspace, label: Text| {
        let id = component_field::test_field(&ctx, label).unwrap_or_else(|| panic!("{label:?}"));
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(editor, vec![]);
        frame(editor, enter());
        frame(editor, vec![]);
    };
    editor.project_settings = Some(ProjectPage::Localization);
    frame(&mut editor, vec![]);
    frame(&mut editor, vec![]);
    activate(&mut editor, Text::LocalizationCheck);
    assert!(editor.localization_settings.as_ref().unwrap().checking);
    activate(&mut editor, Text::LocalizationCheckSelect);
    assert_eq!(
        editor.selection,
        std::collections::HashSet::from(["title".to_owned()]),
        "the row selects its object"
    );
    activate(&mut editor, Text::LocalizationCheckShowKey);
    let page = editor.localization_settings.as_ref().unwrap();
    assert!(!page.checking);
    assert_eq!(page.selected.as_deref(), Some("menu.quit"));
    // The French cell has focus.
    frame(&mut editor, vec![]);
    assert!(ctx.memory(|memory| memory.focused().is_some()));

    // A row in another scene goes through the ordinary scene switch, which
    // asks about unsaved changes; this scene stays open until then.
    activate(&mut editor, Text::LocalizationCheck);
    activate(&mut editor, Text::LocalizationCheckBuild);
    let deadline = Instant::now() + HANG_GUARD;
    while component_field::test_field(&ctx, Text::LocalizationCheckOpen).is_none() {
        assert!(Instant::now() < deadline, "the other scene was not read");
        std::thread::sleep(Duration::from_millis(5));
        frame(&mut editor, vec![]);
    }
    // Unsaved changes: the switch waits on the usual question.
    let observed = editor.ai_command("session", "scene_inspect", &json!({}));
    let renamed = editor.ai_command(
        "session",
        "scene_rename",
        &json!({
            "expected_session_token": observed["result"]["session_token"],
            "expected_revision": observed["result"]["revision"],
            "object_id": "title",
            "name": "Title",
        }),
    );
    assert_eq!(renamed["ok"], true, "{renamed}");
    activate(&mut editor, Text::LocalizationCheckOpen);
    assert!(picked.borrow().is_none());
    assert!(
        editor.scene_picker.is_some(),
        "the unsaved-changes question waits"
    );
    assert_eq!(editor.path, path);
    editor.scene_picker = None;
    assert!(editor.save());
    // The question's modal closes on the next frame.
    frame(&mut editor, vec![]);
    // Saved: the other scene opens with the row's object selected.
    let id = component_field::test_field(&ctx, Text::LocalizationCheckOpen).unwrap();
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(&mut editor, vec![]);
    frame(&mut editor, enter());
    let deadline = Instant::now() + HANG_GUARD;
    while picked.borrow().is_none() {
        assert!(
            Instant::now() < deadline,
            "nothing opened: {:?}",
            editor.error
        );
        std::thread::sleep(Duration::from_millis(5));
        frame(&mut editor, vec![]);
    }
    assert_eq!(
        picked.borrow().clone(),
        Some(("other.scene.json".to_owned(), Some("title".to_owned())))
    );
}

/// A prompt place that names no Input Action is listed for a Text and for a
/// string in the table; one that does is not.
#[test]
fn a_prompt_place_with_an_unknown_action_is_listed() {
    let (dir, path) = sample();
    let strings = dir.path().join("strings.csv");
    let table = fs::read_to_string(&strings).unwrap();
    assert!(table.contains("Quit,Quitter,"));
    fs::write(
        &strings,
        table.replace("Quit,Quitter,", "Quit,{action:jump} {action:quitter},"),
    )
    .unwrap();
    let scene = fs::read_to_string(&path).unwrap();
    assert!(scene.contains("\"Rot Yard\""));
    let title = "\"{action:jump} or {action:jmup}\"";
    fs::write(&path, scene.replace("\"Rot Yard\"", title)).unwrap();
    let mut editor = open(&path);
    let jump = json!({"kind": {"type": "button", "keys": ["space"]}});
    let set = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token": "session", "expected_revision": "0",
            "action_id": "jump", "definition": jump}),
    );
    assert_eq!(set["ok"], true, "{set}");
    let rows = all_rows(&mut editor, 10);
    let unknown: Vec<_> = rows
        .iter()
        .filter(|row| row["kind"] == "unknown_action")
        .map(|row| {
            (
                row["object_id"].clone(),
                row["key"].clone(),
                row["action"].clone(),
            )
        })
        .collect();
    assert_eq!(
        unknown,
        [
            (json!("title"), json!(""), json!("jmup")),
            (Value::Null, json!("menu.quit"), json!("quitter")),
        ]
    );
}
