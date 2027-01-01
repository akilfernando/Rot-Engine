use super::super::ComponentWorkspace;
use crate::console::Level;
use crate::workspace::{Action, Workspace};
use eframe::egui;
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

pub(super) fn project(scripts: &[(&str, &str)]) -> (tempfile::TempDir, ComponentWorkspace) {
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

/// A file from the Rot Yard sample's `Editor/` folder, read at run time.
pub(super) fn sample_script(file: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/rot-yard/Editor")
        .canonicalize()
        .unwrap();
    std::fs::read_to_string(folder.join(file)).unwrap()
}

pub(super) fn scene_bytes(editor: &ComponentWorkspace) -> Vec<u8> {
    serde_json::to_vec(editor.session.scene()).unwrap()
}

pub(super) fn errors(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Error)
        .map(|entry| entry.text.clone())
        .collect()
}

pub(super) fn index_of(editor: &ComponentWorkspace, name: &str) -> usize {
    editor
        .editor_scripts
        .names()
        .iter()
        .position(|listed| listed == name)
        .unwrap()
}

/// Choose a command as the Tools menu does, then start the next frame.
pub(super) fn choose(editor: &mut ComponentWorkspace, name: &str) {
    editor.choose_editor_script(index_of(editor, name), &egui::Context::default());
    editor.run_queued_editor_script();
}

#[test]
fn a_run_of_three_edits_is_one_script_undo_step_and_not_an_ai_edit() {
    let (_folder, mut editor) = project(&[("rename_copy_move.lua", THREE_EDITS)]);
    let before = scene_bytes(&editor);
    let objects = editor.session.scene().objects.len();
    let (cursor, total) = editor.session.history_position();
    assert_eq!((cursor, total), (0, 0));

    choose(&mut editor, "Rename Copy Move");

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

const EDIT_THEN_INVALID: &str = r#"
return {
    name = "Edit Then Invalid",
    run = function(editor)
        local id = editor.selection()[1]
        editor.call("scene_rename", { object_id = id, name = "Partial" })
        editor.call("scene_delete", { object_id = "no-such-object" })
    end,
}
"#;

/// Rename the first object as the Hierarchy does: an ordinary, labelled
/// creator edit. Returns the scene bytes after it.
fn human_rename(editor: &mut ComponentWorkspace, name: &str) -> Vec<u8> {
    let revision = editor.session.revision();
    let mut object = editor.session.scene().objects[0].clone();
    object.name = name.into();
    editor.session.put_object(revision, object).unwrap();
    editor.session.label_edit(revision, "Rename");
    scene_bytes(editor)
}

#[test]
fn redo_after_a_failed_run_restores_the_creators_undone_edit() {
    let (_folder, mut editor) = project(&[("two_then_fail.lua", TWO_THEN_FAIL)]);
    let edited = human_rename(&mut editor, "Hand Edited");
    editor.command(Action::Undo);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    let selection = editor.selection.clone();
    let anchor = editor.selection_anchor.clone();
    assert_eq!(editor.session.history_position(), (0, 1));

    // A runtime error after two committed edits.
    choose(&mut editor, "Two Then Fail");

    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.selection, selection);
    assert_eq!(editor.selection_anchor, anchor);
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("Two Then Fail stopped and changed nothing."));
    assert!(errors[0].contains("stopped on purpose"), "{}", errors[0]);
    assert!(!editor.session.is_dirty());
    assert_eq!(editor.session.history_position(), (0, 1));
    assert_eq!(editor.session.history_label(false), Some("Rename"));

    editor.command(Action::Redo);
    assert_eq!(scene_bytes(&editor), edited);
    assert_eq!(editor.session.history_position(), (1, 1));
    let action = editor.session.history_action(0).unwrap();
    assert_eq!(action.label, Some("Rename"));
    assert_eq!(action.origin, HistoryOrigin::Editor);
    assert!(editor.session.is_dirty());

    // An ordinary edit after the failed run still invalidates Redo.
    editor.command(Action::Undo);
    choose(&mut editor, "Two Then Fail");
    assert_eq!(editor.session.history_position(), (0, 1));
    human_rename(&mut editor, "Diverged");
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(false), None);
}

#[test]
#[cfg(unix)]
fn redo_after_a_failed_run_restores_an_undone_ai_edit_with_its_author() {
    use serde_json::json;
    let (_folder, mut editor) = project(&[("edit_then_invalid.lua", EDIT_THEN_INVALID)]);
    let first = editor.session.scene().objects[0].id.clone();
    let revision = editor.session.revision();
    let reply = editor.ai_command(
        "session",
        "scene_rename",
        &json!({
            "expected_session_token": "session",
            "expected_revision": revision.to_string(),
            "object_id": first.clone(),
            "name": "AI Named",
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let edited = scene_bytes(&editor);
    let made = editor.session.history_action(0).unwrap();
    assert_eq!(made.origin, HistoryOrigin::Ai);
    let (label, created) = (made.label.map(str::to_owned), made.creation_revision);
    assert!(label.is_some());
    editor.command(Action::Undo);
    editor.select(Some(first));
    let before = scene_bytes(&editor);

    // An operation the editor refuses, after one committed edit.
    choose(&mut editor, "Edit Then Invalid");

    assert_eq!(scene_bytes(&editor), before);
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("scene_delete"), "{}", errors[0]);
    assert_eq!(editor.session.history_position(), (0, 1));

    editor.command(Action::Redo);
    assert_eq!(scene_bytes(&editor), edited);
    let action = editor.session.history_action(0).unwrap();
    assert_eq!(action.origin, HistoryOrigin::Ai);
    assert_eq!(action.label, label.as_deref());
    assert_eq!(action.creation_revision, created);
}

#[test]
fn a_successful_run_after_undo_is_one_step_and_replaces_the_pending_redo() {
    let (_folder, mut editor) = project(&[("rename_copy_move.lua", THREE_EDITS)]);
    human_rename(&mut editor, "Hand Edited");
    editor.command(Action::Undo);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    assert_eq!(editor.session.history_position(), (0, 1));

    choose(&mut editor, "Rename Copy Move");

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Rename Copy Move"));
    assert_eq!(editor.session.history_label(false), None);
    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(
        editor.session.history_label(false),
        Some("Rename Copy Move")
    );
}

#[test]
fn a_failed_run_with_no_pending_redo_keeps_the_earlier_history() {
    let (_folder, mut editor) = project(&[
        ("rename_copy_move.lua", THREE_EDITS),
        ("two_then_fail.lua", TWO_THEN_FAIL),
    ]);
    choose(&mut editor, "Rename Copy Move");
    let before = scene_bytes(&editor);
    choose(&mut editor, "Two Then Fail");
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

    choose(&mut editor, "Save It");
    let errors_after_refusal = errors(&editor);
    assert_eq!(errors_after_refusal.len(), 1);
    assert!(
        errors_after_refusal[0].contains("scene_save is not available to editor scripts"),
        "{}",
        errors_after_refusal[0]
    );
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));

    choose(&mut editor, "Spin");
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
fn an_editor_script_with_a_curve_argument_is_skipped_with_a_plain_warning() {
    let (_folder, mut editor) = project(&[
        (
            "shape.lua",
            r#"return { name = "Shape", arguments = { fall = { curve = "ease_in" } }, run = function() end }"#,
        ),
        (
            "ok.lua",
            r#"return { name = "Fine", run = function() end }"#,
        ),
    ]);
    editor.reload_editor_scripts();
    assert_eq!(editor.editor_scripts.names(), ["Fine"]);
    let warning = editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Warning)
        .map(|entry| entry.text.as_str())
        .find(|text| text.starts_with("Editor/shape.lua was not loaded."))
        .expect("a warning for the file");
    assert!(
        warning.contains("argument \"fall\" is a curve; editor script arguments cannot be curves"),
        "{warning}"
    );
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
    editor.choose_editor_script(0, &egui::Context::default());
    editor.run_queued_editor_script();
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
    choose(&mut editor, "Raise Selection");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(
        editor.session.scene().objects[0].transform.translation[1],
        y + 1.0
    );
    assert_eq!(editor.session.history_label(true), Some("Raise Selection"));
}

#[test]
fn the_sample_scatter_copies_places_twenty_copies_in_one_step() {
    let sample = sample_script("scatter_copies.lua");
    let (_folder, mut editor) = project(&[("scatter_copies.lua", &sample)]);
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

    // The command asks for its count and radius; Enter accepts the defaults.
    let dialog = Frames::new();
    choose(&mut editor, "Scatter Copies…");
    dialog.settle(&mut editor);
    dialog.frame(&mut editor, key(egui::Key::Enter));
    dialog.frame(&mut editor, vec![]);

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

/// Frames of the arguments dialog alone, as `show_workspace` draws it. A
/// queued run starts the next frame, as it does in the editor.
struct Frames {
    ctx: egui::Context,
    size: egui::Vec2,
}

impl Frames {
    fn new() -> Self {
        Self::sized(egui::vec2(960.0, 640.0), 1.0)
    }

    /// `size` in pixels at UI scale `scale`.
    fn sized(size: egui::Vec2, scale: f32) -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        ctx.set_pixels_per_point(scale);
        Self {
            ctx,
            size: size / scale,
        }
    }

    fn frame(&self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        editor.run_queued_editor_script();
        self.ctx
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| editor.show_editor_script_dialog(ui.ctx()),
            )
            .textures_delta
            .clear();
    }

    /// Let the dialog open and move focus to its first field.
    fn settle(&self, editor: &mut ComponentWorkspace) {
        for _ in 0..3 {
            self.frame(editor, vec![]);
        }
    }

    fn focused(&self) -> Option<egui::Id> {
        self.ctx.memory(|memory| memory.focused())
    }
}

fn key(key: egui::Key) -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        })
        .into()
}

fn typed(text: &str) -> Vec<egui::Event> {
    vec![egui::Event::Text(text.into())]
}

const MAKE_COPIES: &str = r#"
return {
    name = "Make Copies",
    arguments = { count = 2, offset = 1.5, label = "Copy" },
    run = function(editor, args, context)
        assert(context.object == nil and context.button == nil)
        local id = editor.selection()[1]
        for n = 1, args.count do
            local copy = editor.call("scene_duplicate", { object_ids = { id } })
            editor.call("scene_rename", { object_id = copy.root_ids[1], name = args.label .. " " .. n })
        end
        print("offset", args.offset)
    end,
}
"#;

fn renamed(editor: &ComponentWorkspace, prefix: &str) -> usize {
    editor
        .session
        .scene()
        .objects
        .iter()
        .filter(|object| object.name.starts_with(prefix))
        .count()
}

#[test]
fn enter_in_the_arguments_dialog_runs_the_typed_values_as_one_undo_step() {
    let (_folder, mut editor) = project(&[
        ("make_copies.lua", MAKE_COPIES),
        ("rename_copy_move.lua", THREE_EDITS),
    ]);
    assert_eq!(
        editor.editor_scripts.names(),
        ["Make Copies…", "Rename Copy Move"]
    );
    // An earlier run, undone: Redo is pending when the dialog runs.
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first.clone()));
    choose(&mut editor, "Rename Copy Move");
    editor.command(Action::Undo);
    assert_eq!(editor.session.history_position(), (0, 1));
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    let count = editor.session.scene().objects.len();

    let dialog = Frames::new();
    choose(&mut editor, "Make Copies…");
    assert_eq!(scene_bytes(&editor), before, "choosing only asks");
    assert!(
        editor.surface_edit_pending(),
        "shortcuts wait for the dialog"
    );
    dialog.settle(&mut editor);
    assert!(dialog.ctx.text_edit_focused(), "focus starts in Count");
    dialog.frame(&mut editor, typed("4"));
    dialog.frame(&mut editor, key(egui::Key::Enter));
    assert!(!editor.editor_script_dialog_open());
    dialog.frame(&mut editor, vec![]);

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(editor.session.scene().objects.len(), count + 4);
    assert_eq!(renamed(&editor, "Copy "), 4);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Make Copies"));
    assert!(editor
        .console
        .entries()
        .any(|entry| entry.text == "offset\t1.5"));
    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
}

#[test]
fn escape_runs_nothing_and_the_dialog_remembers_the_last_run_values() {
    let (_folder, mut editor) = project(&[("make_copies.lua", MAKE_COPIES)]);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let dialog = Frames::new();

    choose(&mut editor, "Make Copies…");
    dialog.settle(&mut editor);
    dialog.frame(&mut editor, typed("3"));
    dialog.frame(&mut editor, key(egui::Key::Enter));
    dialog.frame(&mut editor, vec![]);
    assert_eq!(renamed(&editor, "Copy "), 3);
    let after = scene_bytes(&editor);
    let history = editor.session.history_position();

    choose(&mut editor, "Make Copies…");
    dialog.settle(&mut editor);
    assert_eq!(
        editor.editor_script_dialog_values().unwrap()[0],
        ("count".to_owned(), rot_scene::PropertyValue::Number(3.0))
    );
    dialog.frame(&mut editor, typed("9"));
    dialog.frame(&mut editor, key(egui::Key::Escape));
    assert!(!editor.editor_script_dialog_open());
    dialog.frame(&mut editor, vec![]);
    dialog.frame(&mut editor, vec![]);
    assert_eq!(scene_bytes(&editor), after);
    assert_eq!(editor.session.history_position(), history);
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
}

#[test]
fn tab_reaches_every_field_then_cancel_then_run_at_960_pixels_and_scale_one_and_a_half() {
    let script = r#"return {
        name = "Every Kind",
        arguments = {
            count = 1, offset = { 0, 0, 0 }, snap = false, around = "object", label = "x",
        },
        run = function() end,
    }"#;
    let (_folder, mut editor) = project(&[("every_kind.lua", script)]);
    let dialog = Frames::sized(egui::vec2(960.0, 1080.0), 1.5);
    choose(&mut editor, "Every Kind…");
    dialog.settle(&mut editor);
    let (cancel, run) = editor.editor_script_dialog_buttons().unwrap();
    let mut stops = vec![dialog.focused().unwrap()];
    for _ in 0..20 {
        dialog.frame(&mut editor, key(egui::Key::Tab));
        let Some(focused) = dialog.focused() else {
            break;
        };
        if focused == stops[0] {
            break;
        }
        stops.push(focused);
    }
    let at = |id| stops.iter().position(|stop| *stop == id).unwrap();
    // Count, X, Y, Z, Snap, the object and its picker, Label.
    assert!(at(cancel) >= 8, "{} stops before Cancel", at(cancel));
    assert_eq!(at(run), at(cancel) + 1, "Cancel, then Run");
    assert_eq!(at(run), stops.len() - 1, "Run is the last stop");
    // Both buttons are on screen, Cancel left of Run.
    let screen = dialog.ctx.content_rect();
    let cancel = dialog.ctx.read_response(cancel).unwrap().rect;
    let run = dialog.ctx.read_response(run).unwrap().rect;
    assert!(screen.contains_rect(cancel) && screen.contains_rect(run));
    assert!(cancel.right() <= run.left());
    // Enter on Cancel cancels.
    while dialog.focused() != Some(editor.editor_script_dialog_buttons().unwrap().0) {
        dialog.frame(&mut editor, key(egui::Key::Tab));
    }
    dialog.frame(&mut editor, key(egui::Key::Enter));
    assert!(!editor.editor_script_dialog_open());
    assert!(editor.editor_scripts.queued.is_none());
}

#[test]
fn a_changed_file_is_read_again_and_not_run() {
    let (folder, mut editor) = project(&[("rename_copy_move.lua", THREE_EDITS)]);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    editor.choose_editor_script(
        index_of(&editor, "Rename Copy Move"),
        &egui::Context::default(),
    );
    std::fs::write(
        folder.path().join("Editor/rename_copy_move.lua"),
        THREE_EDITS.replace("Rename Copy Move", "Renamed Command"),
    )
    .unwrap();
    editor.run_queued_editor_script();
    assert_eq!(scene_bytes(&editor), before);
    assert!(editor
        .console
        .entries()
        .any(|entry| entry.level == Level::Warning
            && entry.text == "Rename Copy Move changed on disk and was read again. Run it again."));
    assert_eq!(editor.editor_scripts.names(), ["Renamed Command"]);
    choose(&mut editor, "Renamed Command");
    assert_eq!(editor.session.history_label(true), Some("Renamed Command"));
}

#[test]
#[cfg(unix)]
fn a_run_whose_steps_cannot_be_joined_is_undone_with_a_console_error() {
    use serde_json::json;
    let (_folder, mut editor) = project(&[]);
    let edited = human_rename(&mut editor, "Hand Edited");
    editor.command(Action::Undo);
    let before = scene_bytes(&editor);
    let selection = (editor.selection.clone(), editor.selection_anchor.clone());
    let (start, _) = editor.session.history_position();
    // As a run starts.
    editor.session.hold_redo();
    // A scene edit, then one that also writes a project file (scripts cannot
    // reach that operation; it stands in for any step with a file).
    let mut object = editor.session.scene().objects[0].clone();
    object.name = "Changed".into();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
    let reply = editor.ai_command(
        "session",
        "project_player_edit",
        &json!({
            "expected_session_token": "session",
            "expected_revision": observed["revision"],
            "expected_player_fingerprint": observed["project_player"]["fingerprint"],
            "profile": {"title": "Mixed"},
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(editor.session.history_position(), (start + 2, start + 2));

    editor.finish_editor_script(start, "Mixed", selection, Ok(()));

    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (start, start + 1));
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("Mixed stopped and changed nothing."),
        "{}",
        errors[0]
    );
    editor.command(Action::Redo);
    assert_eq!(scene_bytes(&editor), edited);
    assert_eq!(editor.session.history_label(true), Some("Rename"));
}

const DOOR_TOOLS: &str = r#"
return {
    name = "Door",
    arguments = { lift = 2 },
    inspector = { script = "door.lua", buttons = { "Open", "Close" } },
    run = function(editor, args, context)
        local id = context.object
        local found = editor.call("scene_inspect", { search = id })
        for _, object in ipairs(found.objects) do
            if object.id == id then
                local t = object.transform
                t.translation[2] = t.translation[2] + args.lift
                editor.call("scene_transform", { object_id = id, transform = t })
                editor.call("scene_rename", { object_id = id, name = "Door " .. context.button })
            end
        end
    end,
}
"#;

/// A project whose first object has a Script using `door.lua`; the
/// second has none.
fn door_project() -> (tempfile::TempDir, ComponentWorkspace, String) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Editor")).unwrap();
    std::fs::write(folder.path().join("Editor/door_tools.lua"), DOOR_TOOLS).unwrap();
    std::fs::write(
        folder.path().join("door.lua"),
        "return { on_update = function() end }",
    )
    .unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let door = scene.objects[0].id.clone();
    scene.objects[0].components.push(
        serde_json::from_value(serde_json::json!({
            "id":"door-script","enabled":true,"type":"script","source_kind":"asset",
            "binding":{"object_id":door,"enabled":true,"source_id":"door","properties":{}}
        }))
        .unwrap(),
    );
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
    store.import("door", "door.lua").unwrap();
    editor.assets = Some(store);
    (folder, editor, door)
}

pub(super) struct TallWorkspace {
    ctx: egui::Context,
    time: f64,
}

impl TallWorkspace {
    pub(super) fn new() -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        Self { ctx, time: 0.0 }
    }

    pub(super) fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        self.ctx
            .run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 1600.0),
                    )),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, false);
                },
            )
            .textures_delta
            .clear();
    }

    /// The first Inspector button the last frame drew.
    fn button(&self) -> Option<egui::Response> {
        let id = super::super::component_field::test_field(
            &self.ctx,
            crate::strings::Text::EditorScriptButtonTip,
        )?;
        self.ctx.read_response(id)
    }

    fn click(&mut self, editor: &mut ComponentWorkspace, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(editor, vec![egui::Event::PointerMoved(pos)]);
        self.frame(editor, vec![button(true)]);
        self.frame(editor, vec![button(false)]);
    }
}

#[test]
fn an_inspector_button_runs_with_its_object_as_one_undo_step() {
    let (_folder, mut editor, door) = door_project();
    let mut workspace = TallWorkspace::new();
    // Another object has no Script using door.lua: no buttons.
    let other = editor.session.scene().objects[1].id.clone();
    editor.select(Some(other));
    workspace.frame(&mut editor, vec![]);
    workspace.frame(&mut editor, vec![]);
    assert!(workspace.button().is_none());

    editor.select(Some(door.clone()));
    workspace.frame(&mut editor, vec![]);
    workspace.frame(&mut editor, vec![]);
    let open = workspace.button().expect("the Open button");
    assert!(open.enabled());
    let before = scene_bytes(&editor);
    let y = editor.session.scene().objects[0].transform.translation[1];

    workspace.click(&mut editor, open.rect.center());
    workspace.frame(&mut editor, vec![]);

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let object = &editor.session.scene().objects[0];
    assert_eq!(object.name, "Door Open");
    assert_eq!(object.transform.translation[1], y + 2.0);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Door"));
    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
}

#[test]
fn inspector_buttons_are_disabled_in_play() {
    let (_folder, mut editor, door) = door_project();
    let mut workspace = TallWorkspace::new();
    editor.select(Some(door));
    // Keep the Inspector beside the Game view.
    editor.workspace.prefs.switch_to_game_on_play = false;
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !editor.runtime.in_play_mode() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        workspace.frame(&mut editor, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // Play Values shows no buttons; Scene Values shows them disabled.
    editor.edit_scene_during_play = true;
    workspace.frame(&mut editor, vec![]);
    workspace.frame(&mut editor, vec![]);
    assert_eq!(
        editor.editor_script_block(),
        Some(crate::strings::Text::EditorScriptStopPlay.plain())
    );
    let open = workspace.button().expect("the Open button");
    assert!(!open.enabled());
    let before = scene_bytes(&editor);
    workspace.click(&mut editor, open.rect.center());
    workspace.frame(&mut editor, vec![]);
    assert!(editor.editor_scripts.queued.is_none());
    assert_eq!(scene_bytes(&editor), before);
}

pub(super) const RIVERSIDE: &str = "prefab-18ea72b6abf728b3";
pub(super) const RIVERSIDE_SOURCE: &str = "Assets/Riverside.prefab";
pub(super) const RIVERSIDE_BYTES: &[u8] =
    include_bytes!("../../../../examples/rot-yard/Assets/Riverside.prefab");

/// A project under `target/tmp` holding the Riverside prefab and `scripts`
/// in `Editor/`, with the demo scene open.
pub(super) fn prefab_project(scripts: &[(&str, &str)]) -> (tempfile::TempDir, ComponentWorkspace) {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&temporary).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("script-prefab-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    std::fs::create_dir_all(root.join("Editor")).unwrap();
    for (file, text) in scripts {
        std::fs::write(root.join("Editor").join(file), text).unwrap();
    }
    rot_assets::publish_project_prefab(
        &root,
        RIVERSIDE_SOURCE,
        RIVERSIDE,
        None,
        Some(RIVERSIDE_BYTES),
    )
    .unwrap();
    let path = root.join("Scene.scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.prefab_files.insert(
        RIVERSIDE.into(),
        rot_assets::PrefabFile::from_bytes(
            RIVERSIDE.into(),
            RIVERSIDE_SOURCE.into(),
            RIVERSIDE_BYTES.into(),
        ),
    );
    (folder, editor)
}

/// P5B-129: a prefab source refresh that arrives while a run holds Redo
/// starts history over, so the run's rollback brings back no Redo from
/// before it. The run's own step after the refresh is undone and the scene
/// is the refreshed one, as if the run never happened.
#[test]
#[cfg(any(target_os = "linux", windows))]
fn a_prefab_refresh_inside_a_rolled_back_run_leaves_no_trace() {
    let (folder, mut editor) = prefab_project(&[]);
    let root = folder.path().join("Project");
    // A linked cottage, saved, then opened again with no history.
    editor
        .place_prefab(RIVERSIDE, None, rot_scene::Transform::default(), None)
        .unwrap();
    assert!(editor.save());
    let path = editor.path.clone();
    let prefab = editor.prefab_files[RIVERSIDE].clone();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.prefab_files.insert(RIVERSIDE.into(), prefab);
    // A creator's edit, undone: Redo is pending as the run starts.
    human_rename(&mut editor, "Hand Edited");
    editor.command(Action::Undo);
    assert_eq!(editor.session.history_position(), (0, 1));
    let selection = (editor.selection.clone(), editor.selection_anchor.clone());
    let (start, _) = editor.session.history_position();
    editor.session.hold_redo();

    // The prefab file changes and the editor refreshes the cottage.
    let mut changed: serde_json::Value = serde_json::from_slice(RIVERSIDE_BYTES).unwrap();
    let objects = changed["scene"]["objects"].as_array_mut().unwrap();
    let chimney = objects.iter_mut().find(|o| o["id"] == "chimney").unwrap();
    chimney["transform"]["scale"][1] = serde_json::json!(1.5);
    let changed = serde_json::to_vec_pretty(&changed).unwrap();
    rot_assets::publish_project_prefab(
        &root,
        RIVERSIDE_SOURCE,
        RIVERSIDE,
        Some(RIVERSIDE_BYTES),
        Some(&changed),
    )
    .unwrap();
    editor.prefab_files.insert(
        RIVERSIDE.into(),
        rot_assets::PrefabFile::from_bytes(
            RIVERSIDE.into(),
            RIVERSIDE_SOURCE.into(),
            changed.into(),
        ),
    );
    editor.prefab_refresh_pending = true;
    editor.reconcile_prefabs();
    assert!(editor
        .session
        .scene()
        .objects
        .iter()
        .any(|object| object.transform.scale == [0.35, 1.5, 0.37]));
    let refreshed = scene_bytes(&editor);
    assert_eq!(editor.session.history_position(), (0, 0));

    // The run edits once more, then fails.
    let mut object = editor.session.scene().objects[0].clone();
    object.name = "Run".into();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.finish_editor_script(
        start,
        "Refresh",
        selection,
        Err("stopped on purpose".into()),
    );

    assert_eq!(scene_bytes(&editor), refreshed, "only the refresh remains");
    assert_eq!(
        editor.session.history_position(),
        (0, 0),
        "no Redo from before the new source comes back"
    );
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("Refresh stopped and changed nothing."));
    editor.command(Action::Redo);
    assert_eq!(scene_bytes(&editor), refreshed);
}

/// P5B-129: when the rollback's own Undo fails (a file the run wrote was
/// changed on disk), the Console says the changes stay, not that nothing
/// changed, and the scene, history and Redo stay consistent with what is
/// applied.
#[test]
#[cfg(unix)]
fn a_rollback_whose_undo_fails_reports_it_and_keeps_history_consistent() {
    use serde_json::json;
    let (folder, mut editor) = project(&[]);
    human_rename(&mut editor, "Hand Edited");
    editor.command(Action::Undo);
    let selection = (editor.selection.clone(), editor.selection_anchor.clone());
    let (start, _) = editor.session.history_position();
    editor.session.hold_redo();
    let mut object = editor.session.scene().objects[0].clone();
    object.name = "Changed".into();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
    let reply = editor.ai_command(
        "session",
        "project_player_edit",
        &json!({
            "expected_session_token": "session",
            "expected_revision": observed["revision"],
            "expected_player_fingerprint": observed["project_player"]["fingerprint"],
            "profile": {"title": "Mixed"},
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let applied = scene_bytes(&editor);
    let label = editor.session.history_label(true).map(str::to_owned);
    // Someone edits the project file the run wrote.
    let settings = folder.path().join(".rot-project.json");
    let text = std::fs::read_to_string(&settings).unwrap();
    assert!(text.contains("\"Mixed\""), "{text}");
    std::fs::write(&settings, text.replace("\"Mixed\"", "\"Elsewhere\"")).unwrap();

    editor.finish_editor_script(start, "Mixed", selection, Err("stopped on purpose".into()));

    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        !errors[0].contains("changed nothing"),
        "the Console says nothing changed, but the run's changes stay: {}",
        errors[0]
    );
    assert!(errors[0].contains("could not be undone"), "{}", errors[0]);
    assert!(errors[0].contains("stopped on purpose"), "{}", errors[0]);
    assert_eq!(scene_bytes(&editor), applied, "what is applied stays");
    assert_eq!(
        editor.session.history_position(),
        (start + 2, start + 2),
        "both steps stay in Undo; the held Redo no longer fits and is gone"
    );
    assert_eq!(editor.session.history_label(true), label.as_deref());
    // Once the file is put back, the creator can undo both steps.
    std::fs::write(&settings, text).unwrap();
    editor.command(Action::Undo);
    editor.command(Action::Undo);
    assert_eq!(editor.session.history_position(), (start, start + 2));
}

/// P5B-129: a failed run in Prefab Mode is rolled back in the prefab, keeps
/// the Redo the prefab had, and leaves the scene behind it and the prefab
/// file alone.
#[test]
#[cfg(any(target_os = "linux", windows))]
fn a_failed_run_in_prefab_mode_is_rolled_back_in_the_prefab() {
    let (folder, mut editor) = prefab_project(&[("two_then_fail.lua", TWO_THEN_FAIL)]);
    let source = folder.path().join("Project").join(RIVERSIDE_SOURCE);
    let host = scene_bytes(&editor);
    editor.open_prefab_stage(RIVERSIDE).unwrap();
    let edited = human_rename(&mut editor, "Hand Edited");
    editor.command(Action::Undo);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    let selection = editor.selection.clone();
    assert_eq!(editor.session.history_position(), (0, 1));

    choose(&mut editor, "Two Then Fail");

    assert_eq!(scene_bytes(&editor), before, "the prefab is as it was");
    assert_eq!(editor.selection, selection);
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("Two Then Fail stopped and changed nothing."));
    assert_eq!(editor.session.history_position(), (0, 1));
    editor.command(Action::Redo);
    assert_eq!(scene_bytes(&editor), edited, "the prefab's Redo survives");
    assert_eq!(std::fs::read(&source).unwrap(), RIVERSIDE_BYTES);
    editor.command(Action::Undo);
    editor.leave_prefab_stage().unwrap();
    assert_eq!(scene_bytes(&editor), host, "the scene is untouched");
}

const RANGED: &str = r#"
return {
    name = "Ranged Copies",
    arguments = {
        count = { 2, min = 1, max = 5 },
        mode = { "copy", options = { "copy", "move" } },
    },
    run = function(editor, args)
        local id = editor.selection()[1]
        for n = 1, args.count do
            local copy = editor.call("scene_duplicate", { object_ids = { id } })
            editor.call("scene_rename", { object_id = copy.root_ids[1], name = args.mode .. " " .. n })
        end
    end,
}
"#;

#[test]
fn an_argument_with_a_range_or_options_refuses_a_value_outside_it() {
    use super::super::component_field::test_field;
    use crate::strings::Text;
    use rot_scene::PropertyValue;

    let (_folder, mut editor) = project(&[("ranged.lua", RANGED)]);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);

    // The dialog draws the range as a slider and the options as a dropdown.
    let dialog = Frames::new();
    choose(&mut editor, "Ranged Copies…");
    dialog.settle(&mut editor);
    assert!(test_field(&dialog.ctx, Text::ScriptRangeSlider).is_some());
    assert!(test_field(&dialog.ctx, Text::ScriptChoice).is_some());
    dialog.frame(&mut editor, key(egui::Key::Escape));
    assert!(!editor.editor_script_dialog_open());

    // A run with a value outside the range or options changes nothing and
    // says what the argument needs.
    for (arguments, needs) in [
        (
            vec![
                ("count".to_owned(), PropertyValue::Number(9.0)),
                ("mode".to_owned(), PropertyValue::Text("copy".into())),
            ],
            "argument count needs a number from 1 to 5",
        ),
        (
            vec![
                ("count".to_owned(), PropertyValue::Number(1.0)),
                ("mode".to_owned(), PropertyValue::Text("swim".into())),
            ],
            r#"argument mode needs one of "copy", "move""#,
        ),
    ] {
        editor.editor_scripts.queued = Some(super::Run {
            file: "ranged.lua".into(),
            arguments,
            context: Default::default(),
            panel: false,
            handle: None,
        });
        editor.run_queued_editor_script();
        assert_eq!(scene_bytes(&editor), before);
        assert!(
            errors(&editor).iter().any(|error| error.contains(needs)),
            "{needs}: {:?}",
            errors(&editor)
        );
    }

    // Values remembered from before the range changed come back clamped,
    // or as the default when they are no longer an option.
    editor.editor_scripts.remembered.insert(
        "ranged.lua".into(),
        vec![
            ("count".to_owned(), PropertyValue::Number(9.0)),
            ("mode".to_owned(), PropertyValue::Text("swim".into())),
        ],
    );
    choose(&mut editor, "Ranged Copies…");
    dialog.settle(&mut editor);
    assert_eq!(
        editor.editor_script_dialog_values().unwrap(),
        &vec![
            ("count".to_owned(), PropertyValue::Number(5.0)),
            ("mode".to_owned(), PropertyValue::Text("copy".into())),
        ]
    );
    dialog.frame(&mut editor, key(egui::Key::Enter));
    dialog.frame(&mut editor, vec![]);
    assert_eq!(renamed(&editor, "copy "), 5);
    assert_eq!(editor.session.history_label(true), Some("Ranged Copies"));
}
