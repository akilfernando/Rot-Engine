use super::super::ComponentWorkspace;
use crate::console::Level;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentScene, ComponentSession, HistoryOrigin};
use rot_scene::{Scene, Session};
use std::path::Path;

const THREE_EDITS: &str = r#"
return {
    name = "Rename Copy Move",
    run = function(editor)
        local id = editor.selection()[1]
        print("working on", id)
        editor.call("scene_rename", { object_id = id, name = "Original" })
        local copy = editor.call("scene_duplicate", { object_ids = { id } })
        local new_id = copy.root_ids[1]
        editor.call("scene_transform", {
            object_id = new_id,
            transform = { translation = { 3, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } },
        })
        editor.select({ new_id })
    end,
}
"#;

const TWO_THEN_FAIL: &str = r#"
return {
    name = "Two Then Fail",
    run = function(editor)
        local id = editor.selection()[1]
        editor.call("scene_rename", { object_id = id, name = "First" })
        local copy = editor.call("scene_duplicate", { object_ids = { id } })
        editor.select({ copy.root_ids[1] })
        error("stopped on purpose")
    end,
}
"#;

fn project(scripts: &[(&str, &str)]) -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    let editor_folder = folder.path().join("Editor");
    std::fs::create_dir(&editor_folder).unwrap();
    for (file, text) in scripts {
        std::fs::write(editor_folder.join(file), text).unwrap();
    }
    let path = folder.path().join("scene.scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    (folder, editor)
}

fn scene_bytes(editor: &ComponentWorkspace) -> Vec<u8> {
    serde_json::to_vec(editor.session.scene()).unwrap()
}

fn errors(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Error)
        .map(|entry| entry.text.clone())
        .collect()
}

fn index_of(editor: &ComponentWorkspace, name: &str) -> usize {
    editor
        .editor_scripts
        .names()
        .iter()
        .position(|listed| listed == name)
        .unwrap()
}

#[test]
fn a_run_of_three_edits_is_one_script_undo_step_and_not_an_ai_edit() {
    let (_folder, mut editor) = project(&[("rename_copy_move.lua", THREE_EDITS)]);
    let before = scene_bytes(&editor);
    let objects = editor.session.scene().objects.len();
    let (cursor, total) = editor.session.history_position();
    assert_eq!((cursor, total), (0, 0));

    editor.run_editor_script(index_of(&editor, "Rename Copy Move"));

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let after = scene_bytes(&editor);
    assert_eq!(editor.session.scene().objects.len(), objects + 1);
    assert_eq!(editor.session.history_position(), (1, 1));
    let action = editor.session.history_action(0).unwrap();
    assert_eq!(action.label, Some("Rename Copy Move"));
    assert_eq!(action.origin, HistoryOrigin::Script);
    #[cfg(target_os = "linux")]
    assert!(editor.recent_ai_asset_edit().is_none());
    // The script's selection stays, and print reached the Console.
    let copy = editor.selection.iter().next().cloned().unwrap();
    assert_eq!(editor.selection.len(), 1);
    assert_eq!(editor.selection_anchor.as_deref(), Some(copy.as_str()));
    assert!(editor
        .console
        .entries()
        .any(|entry| entry.level == Level::Info
            && entry.source == "Editor Script"
            && entry.text.starts_with("working on\t")));

    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 1));
    assert!(!editor.selection.contains(&copy));
    editor.command(Action::Redo);
    assert_eq!(scene_bytes(&editor), after);
    assert_eq!(editor.session.history_position(), (1, 1));
}

#[test]
fn a_failed_run_leaves_the_scene_history_and_selection_as_they_were() {
    let (_folder, mut editor) = project(&[
        ("rename_copy_move.lua", THREE_EDITS),
        ("two_then_fail.lua", TWO_THEN_FAIL),
    ]);
    // One earlier step and one pending Redo must survive the failed run.
    editor.run_editor_script(index_of(&editor, "Rename Copy Move"));
    editor.command(Action::Undo);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    let selection = editor.selection.clone();
    let anchor = editor.selection_anchor.clone();
    let history = editor.session.history_position();
    assert_eq!(history, (0, 1));

    editor.run_editor_script(index_of(&editor, "Two Then Fail"));

    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.selection, selection);
    assert_eq!(editor.selection_anchor, anchor);
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("Two Then Fail stopped and changed nothing."));
    assert!(errors[0].contains("stopped on purpose"), "{}", errors[0]);
    // The run made two edits, which cleared Redo; nothing comes back.
    assert_eq!(editor.session.history_position(), (0, 0));
    assert!(!editor.session.is_dirty());
}

#[test]
fn a_failed_run_with_no_pending_redo_keeps_the_earlier_history() {
    let (_folder, mut editor) = project(&[
        ("rename_copy_move.lua", THREE_EDITS),
        ("two_then_fail.lua", TWO_THEN_FAIL),
    ]);
    editor.run_editor_script(index_of(&editor, "Rename Copy Move"));
    let before = scene_bytes(&editor);
    editor.run_editor_script(index_of(&editor, "Two Then Fail"));
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Rename Copy Move"));
}

#[test]
fn refused_operations_and_endless_loops_end_with_a_console_error() {
    let refused = r#"return { name = "Save It", run = function(editor)
        local id = editor.selection()[1]
        editor.call("scene_rename", { object_id = id, name = "Changed" })
        editor.call("scene_save", {})
    end }"#;
    let endless = r#"return { name = "Spin", run = function(editor)
        local id = editor.selection()[1]
        editor.call("scene_rename", { object_id = id, name = "Changed" })
        while true do end
    end }"#;
    let (_folder, mut editor) = project(&[("refused.lua", refused), ("spin.lua", endless)]);
    let before = scene_bytes(&editor);

    editor.run_editor_script(index_of(&editor, "Save It"));
    let errors_after_refusal = errors(&editor);
    assert_eq!(errors_after_refusal.len(), 1);
    assert!(
        errors_after_refusal[0].contains("scene_save is not available to editor scripts"),
        "{}",
        errors_after_refusal[0]
    );
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));

    editor.run_editor_script(index_of(&editor, "Spin"));
    let errors = errors(&editor);
    assert_eq!(errors.len(), 2);
    assert!(
        errors[1].contains("instruction budget exhausted"),
        "{}",
        errors[1]
    );
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));
    assert!(!editor.session.is_dirty());
}

#[test]
fn the_folder_lists_lua_files_by_name_and_reports_what_it_skips() {
    let (folder, mut editor) = project(&[
        ("b.lua", r#"return { name = "Beta", run = function() end }"#),
        (
            "a.lua",
            r#"return { name = "Alpha", run = function() end }"#,
        ),
        ("broken.lua", "return {"),
        ("notes.txt", "not a script"),
    ]);
    let big = format!(
        "return {{ name = \"Big\", run = function() end }}\n--{}",
        "x".repeat(70 * 1024)
    );
    std::fs::write(folder.path().join("Editor/big.lua"), big).unwrap();
    editor.reload_editor_scripts();
    assert_eq!(editor.editor_scripts.names(), ["Alpha", "Beta"]);
    let warnings: Vec<_> = editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Warning)
        .map(|entry| entry.text.as_str())
        .collect();
    assert!(warnings
        .iter()
        .any(|text| text.starts_with("Editor/big.lua is over 64 KiB")));
    assert!(warnings
        .iter()
        .any(|text| text.starts_with("Editor/broken.lua was not loaded.")));

    // Unchanged files are not evaluated again: no repeated warning.
    let count = editor.console.count(Level::Warning);
    editor.load_editor_scripts();
    assert_eq!(editor.console.count(Level::Warning), count);

    // An edited file is read again.
    std::fs::write(
        folder.path().join("Editor/b.lua"),
        r#"return { name = "Gamma", run = function() end }"#,
    )
    .unwrap();
    editor.load_editor_scripts();
    assert_eq!(editor.editor_scripts.names(), ["Alpha", "Gamma"]);
}

#[test]
fn a_project_without_an_editor_folder_lists_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scene.scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    assert!(editor.editor_scripts.names().is_empty());
    assert_eq!(editor.console.count(Level::Warning), 0);
    let before = scene_bytes(&editor);
    editor.run_editor_script(0);
    assert_eq!(scene_bytes(&editor), before);
    assert!(Path::new(&folder.path().join("Editor"))
        .symlink_metadata()
        .is_err());
}

#[test]
fn the_guide_example_raises_the_selection() {
    let guide = include_str!("../../../../docs/guide/editor-scripts.md");
    let start = guide.find("```lua\n").unwrap() + "```lua\n".len();
    let example = &guide[start..start + guide[start..].find("```").unwrap()];
    let (_folder, mut editor) = project(&[("raise.lua", example)]);
    let id = editor.session.scene().objects[0].id.clone();
    let y = editor.session.scene().objects[0].transform.translation[1];
    editor.select(Some(id));
    editor.run_editor_script(index_of(&editor, "Raise Selection"));
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(
        editor.session.scene().objects[0].transform.translation[1],
        y + 1.0
    );
    assert_eq!(editor.session.history_label(true), Some("Raise Selection"));
}

#[test]
fn the_sample_scatter_copies_places_twenty_copies_in_one_step() {
    let sample = include_str!("../../../../examples/rot-yard/Editor/scatter_copies.lua");
    let (_folder, mut editor) = project(&[("scatter_copies.lua", sample)]);
    let source = editor.session.scene().objects[0].clone();
    editor.select(Some(source.id.clone()));
    let before = scene_bytes(&editor);
    let count = editor.session.scene().objects.len();
    let subtree = 1 + editor
        .session
        .scene()
        .objects
        .iter()
        .filter(|object| object.parent.as_deref() == Some(source.id.as_str()))
        .count();

    editor.run_editor_script(index_of(&editor, "Scatter Copies"));

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let objects = &editor.session.scene().objects;
    assert!(subtree >= 1);
    assert_eq!(objects.len(), count + 20 * subtree);
    assert_eq!(editor.selection.len(), 20);
    let mut distances: Vec<f32> = objects
        .iter()
        .filter(|object| editor.selection.contains(&object.id))
        .map(|copy| {
            let dx = copy.transform.translation[0] - source.transform.translation[0];
            let dz = copy.transform.translation[2] - source.transform.translation[2];
            assert_eq!(
                copy.transform.translation[1],
                source.transform.translation[1]
            );
            (dx * dx + dz * dz).sqrt()
        })
        .collect();
    distances.sort_by(f32::total_cmp);
    assert!((distances[0] - 4.0).abs() < 1e-3, "{distances:?}");
    assert!((distances[19] - 5.5).abs() < 1e-3, "{distances:?}");
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Scatter Copies"));
    assert!(editor
        .console
        .entries()
        .any(|entry| entry.text == "Placed 20 copies."));
    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
}
