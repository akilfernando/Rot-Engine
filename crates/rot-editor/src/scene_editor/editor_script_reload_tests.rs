//! P5B-136: editor scripts reload after they are saved outside Rot.
use super::super::tests::{choose, errors, TallWorkspace};
use super::super::write_tests::project;
use super::SETTLE;
use crate::console::Level;
use crate::workspace::Action;
use rot_scene::PropertyValue;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

const FIRST: &str = r#"return { name = "First Name", run = function(editor)
    editor.call("scene_rename", { object_id = editor.selection()[1], name = "Ran First" })
end }"#;

fn save(root: &Path, file: &str, text: &str) {
    fs::write(root.join("Editor").join(file), text).unwrap();
}

fn warnings(editor: &super::super::super::ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Warning)
        .map(|entry| entry.text.clone())
        .collect()
}

#[test]
fn a_saved_script_reloads_once_after_the_folder_is_quiet() {
    let (_folder, root, mut editor) = project(&[("tool.lua", FIRST)]);
    assert_eq!(editor.editor_scripts.names(), ["First Name"]);
    let start = Instant::now();
    // The first look only takes the count.
    editor.editor_scripts_changed(4, start);
    assert_eq!(editor.reload_settled_editor_scripts(start), None);

    // A burst of three events over 200 ms, as editors that write a
    // temporary file and rename it produce.
    save(&root, "tool.lua", &FIRST.replace("First Name", "Half"));
    editor.editor_scripts_changed(5, start);
    save(
        &root,
        "tool.lua",
        &FIRST.replace("First Name", "Second Name"),
    );
    editor.editor_scripts_changed(6, start + Duration::from_millis(100));
    editor.editor_scripts_changed(7, start + Duration::from_millis(200));
    let quiet = start + Duration::from_millis(200) + SETTLE;
    assert_eq!(
        editor.reload_settled_editor_scripts(quiet - Duration::from_millis(1)),
        Some(Duration::from_millis(1))
    );
    assert_eq!(editor.editor_scripts.names(), ["First Name"]);
    assert_eq!(editor.reload_settled_editor_scripts(quiet), None);
    assert_eq!(editor.editor_scripts.names(), ["Second Name"]);
    assert_eq!(editor.editor_scripts.save_reload.reloads, 1);
    // Nothing more happens until the next change.
    assert_eq!(editor.reload_settled_editor_scripts(quiet + SETTLE), None);
    assert_eq!(editor.editor_scripts.save_reload.reloads, 1);
    choose(&mut editor, "Second Name");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(editor.session.scene().objects[0].name, "Ran First");
}

#[test]
fn the_preference_turns_reload_on_save_off() {
    let (_folder, root, mut editor) = project(&[("tool.lua", FIRST)]);
    editor.workspace.prefs.reload_editor_scripts_on_save = false;
    let now = Instant::now();
    editor.editor_scripts_changed(0, now);
    save(
        &root,
        "tool.lua",
        &FIRST.replace("First Name", "Second Name"),
    );
    editor.editor_scripts_changed(1, now);
    assert_eq!(editor.reload_settled_editor_scripts(now + SETTLE), None);
    assert_eq!(editor.editor_scripts.names(), ["First Name"]);
    // Tools → Reload Editor Scripts still works.
    editor.reload_editor_scripts();
    assert_eq!(editor.editor_scripts.names(), ["Second Name"]);
}

#[test]
fn a_broken_save_keeps_the_last_version_working_and_is_reported_once() {
    let (_folder, root, mut editor) = project(&[("tool.lua", FIRST)]);
    let now = Instant::now();
    editor.editor_scripts_changed(0, now);
    let broken = format!("{}\nlocal x = = 1\n", FIRST.replace("First Name", "Broken"));
    save(&root, "tool.lua", &broken);
    editor.editor_scripts_changed(1, now);
    editor.reload_settled_editor_scripts(now + SETTLE);

    assert_eq!(editor.editor_scripts.names(), ["First Name"]);
    let reported = warnings(&editor);
    assert_eq!(reported.len(), 1, "{reported:?}");
    assert!(
        reported[0].starts_with("Editor/tool.lua was not loaded; its last loaded version stays. "),
        "{}",
        reported[0]
    );
    // The error names the file and its line.
    assert!(reported[0].contains(":4:"), "{}", reported[0]);
    // The old version runs, and reading the folder again does not repeat
    // the error.
    choose(&mut editor, "First Name");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(editor.session.scene().objects[0].name, "Ran First");
    editor.load_editor_scripts();
    editor.editor_scripts_changed(2, now);
    editor.reload_settled_editor_scripts(now + SETTLE + SETTLE);
    assert_eq!(warnings(&editor).len(), 1, "{:?}", warnings(&editor));

    // Fixed: the new version loads.
    save(&root, "tool.lua", &FIRST.replace("First Name", "Fixed"));
    editor.editor_scripts_changed(3, now + SETTLE * 3);
    editor.reload_settled_editor_scripts(now + SETTLE * 4);
    assert_eq!(editor.editor_scripts.names(), ["Fixed"]);
}

#[test]
fn a_reload_waits_for_a_chosen_run_and_an_open_dialog() {
    let asks = r#"return { name = "Asks", arguments = { count = 2 }, run = function() end }"#;
    let (_folder, root, mut editor) = project(&[("tool.lua", FIRST), ("asks.lua", asks)]);
    let now = Instant::now();
    editor.editor_scripts_changed(0, now);

    // A chosen run that has not started yet.
    let index = editor
        .editor_scripts
        .names()
        .iter()
        .position(|name| name == "First Name")
        .unwrap();
    editor.choose_editor_script(index, &eframe::egui::Context::default());
    assert!(editor.editor_scripts.queued.is_some());
    save(
        &root,
        "tool.lua",
        &FIRST.replace("First Name", "Second Name"),
    );
    editor.editor_scripts_changed(1, now);
    assert_eq!(
        editor.reload_settled_editor_scripts(now + SETTLE),
        Some(SETTLE)
    );
    assert!(editor
        .editor_scripts
        .names()
        .contains(&"First Name".to_owned()));
    // The run starts with the text it was chosen with: the changed file is
    // read again and not run, as before reload on save.
    editor.run_queued_editor_script();
    assert_eq!(editor.reload_settled_editor_scripts(now + SETTLE), None);
    assert!(editor
        .editor_scripts
        .names()
        .contains(&"Second Name".to_owned()));

    // An arguments dialog that is open.
    let index = editor
        .editor_scripts
        .names()
        .iter()
        .position(|name| name == "Asks…")
        .unwrap();
    editor.choose_editor_script(index, &eframe::egui::Context::default());
    assert!(editor.editor_script_dialog_open());
    save(
        &root,
        "tool.lua",
        &FIRST.replace("First Name", "Third Name"),
    );
    editor.editor_scripts_changed(2, now);
    assert_eq!(
        editor.reload_settled_editor_scripts(now + SETTLE),
        Some(SETTLE)
    );
    assert!(editor
        .editor_scripts
        .names()
        .contains(&"Second Name".to_owned()));
    editor.editor_scripts.dialog = None;
    assert_eq!(editor.reload_settled_editor_scripts(now + SETTLE), None);
    assert!(editor
        .editor_scripts
        .names()
        .contains(&"Third Name".to_owned()));
}

#[test]
fn a_reload_waits_for_play_to_stop() {
    let (_folder, root, mut editor) = project(&[("tool.lua", FIRST)]);
    let mut workspace = TallWorkspace::new();
    editor.workspace.prefs.switch_to_game_on_play = false;
    editor.command(Action::Play);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !editor.runtime.in_play_mode() {
        assert!(Instant::now() < deadline, "{}", editor.runtime.status);
        workspace.frame(&mut editor, vec![]);
        std::thread::sleep(Duration::from_millis(2));
    }
    let now = Instant::now();
    editor.editor_scripts_changed(0, now);
    save(
        &root,
        "tool.lua",
        &FIRST.replace("First Name", "Second Name"),
    );
    editor.editor_scripts_changed(1, now);
    assert_eq!(
        editor.reload_settled_editor_scripts(now + SETTLE),
        Some(SETTLE)
    );
    assert_eq!(editor.editor_scripts.names(), ["First Name"]);
    editor.command(Action::Play);
    while editor.runtime.in_play_mode() {
        assert!(Instant::now() < deadline, "{}", editor.runtime.status);
        workspace.frame(&mut editor, vec![]);
        std::thread::sleep(Duration::from_millis(2));
    }
    // Frames after Stop reload it (the editor's own frames ask with the
    // real time; the project's watcher may also have counted the save).
    while editor.editor_scripts.names() != ["Second Name"] {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            editor.editor_scripts.names()
        );
        workspace.frame(&mut editor, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(editor.editor_scripts.save_reload.reloads, 1);
}

/// A reload keeps what the creator set up for a script that still exists:
/// the Script Panels choice, the values in its fields (where the field
/// still exists with the same type) and its shortcut.
#[test]
fn a_reload_keeps_the_panel_its_field_values_and_the_shortcut() {
    let tool = r#"return {
        name = "Report",
        shortcut = "Ctrl+Alt+K",
        arguments = { count = 3, label = "a" },
        panel = { buttons = { "Refresh" } },
        menu = true,
        run = function() end,
    }"#;
    let (_folder, root, mut editor) = project(&[("tool.lua", tool), ("other.lua", FIRST)]);
    let mut workspace = TallWorkspace::new();
    workspace.frame(&mut editor, vec![]);
    editor.editor_scripts.panel.choose("tool.lua");
    editor.editor_scripts.remembered.insert(
        "tool.lua".into(),
        vec![
            ("count".into(), PropertyValue::Number(7.0)),
            ("label".into(), PropertyValue::Text("kept".into())),
        ],
    );
    let now = Instant::now();
    editor.editor_scripts_changed(0, now);
    // A new field, a field that changes type, and a new button label.
    save(
        &root,
        "tool.lua",
        &tool
            .replace("label = \"a\"", "label = 5, radius = 2")
            .replace("\"Refresh\"", "\"Refresh All\""),
    );
    editor.editor_scripts_changed(1, now);
    editor.reload_settled_editor_scripts(now + SETTLE);
    workspace.frame(&mut editor, vec![]);

    assert_eq!(editor.editor_scripts.panel.choice(), Some("tool.lua"));
    let (_, declaration) = editor.editor_scripts.by_file("tool.lua").unwrap();
    assert_eq!(declaration.panel.as_ref().unwrap().buttons, ["Refresh All"]);
    let arguments = editor.editor_scripts.arguments("tool.lua", declaration);
    assert_eq!(
        arguments,
        [
            ("count".to_owned(), PropertyValue::Number(7.0)),
            ("label".to_owned(), PropertyValue::Number(5.0)),
            ("radius".to_owned(), PropertyValue::Number(2.0)),
        ]
    );
    assert_eq!(editor.editor_scripts.tool_shortcuts()[1], "Ctrl+Alt+K");

    // A script that is gone takes its panel with it.
    fs::remove_file(root.join("Editor/tool.lua")).unwrap();
    editor.editor_scripts_changed(2, now);
    editor.reload_settled_editor_scripts(now + SETTLE);
    assert_eq!(editor.editor_scripts.panel.choice(), None);
    assert_eq!(editor.editor_scripts.names(), ["First Name"]);
}

/// The real Assets watcher reports saves in `Editor/`: in place, by a
/// rename from a temporary file, and a burst. Each save moves the count
/// within a second; files outside Editor/*.lua do not.
#[test]
#[cfg(target_os = "linux")]
fn the_assets_watcher_counts_saves_in_the_editor_folder() {
    use crate::scene_editor::project_assets::ProjectAssets;
    let (_folder, root, _editor) = project(&[("tool.lua", FIRST)]);
    fs::create_dir_all(root.join("Assets")).unwrap();
    let worker = ProjectAssets::start(root.clone(), &eframe::egui::Context::default()).unwrap();
    // The first scan.
    let deadline = Instant::now() + Duration::from_secs(10);
    while worker.take_update().is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let settled = |before: u64, what: &str| {
        let started = Instant::now();
        loop {
            let count = worker.editor_script_changes();
            if count > before {
                // Let the rest of the save arrive.
                std::thread::sleep(Duration::from_millis(400));
                let count = worker.editor_script_changes();
                eprintln!(
                    "{what}: {} watcher events, first after {:?}",
                    count - before,
                    started.elapsed()
                );
                return count;
            }
            assert!(
                started.elapsed() < Duration::from_secs(1),
                "{what}: no event"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let mut count = worker.editor_script_changes();
    assert_eq!(count, 0);

    save(&root, "tool.lua", &FIRST.replace("First Name", "In Place"));
    count = settled(count, "write in place");

    let temporary = root.join("Editor/tool.lua.tmp~");
    fs::write(&temporary, FIRST.replace("First Name", "Renamed")).unwrap();
    fs::rename(&temporary, root.join("Editor/tool.lua")).unwrap();
    count = settled(count, "write then rename");

    for index in 0..5 {
        save(
            &root,
            "tool.lua",
            &FIRST.replace("First Name", &format!("Burst {index}")),
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    count = settled(count, "burst of five");

    save(&root, "new.lua", FIRST);
    count = settled(count, "new script");

    // Not editor scripts: no change to the count.
    fs::write(root.join("Editor/notes.txt"), "notes").unwrap();
    fs::write(root.join("Editor/.hidden.lua"), "x").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(worker.editor_script_changes(), count);
}
