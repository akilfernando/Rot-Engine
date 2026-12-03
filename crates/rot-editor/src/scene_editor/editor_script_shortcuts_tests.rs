use super::{resolve, ComponentWorkspace, Holder, Keys, Pane};
use crate::console::Level;
use crate::strings::Text;
use crate::workspace::{Action, Binding, Preferences, Workspace};
use eframe::egui;
use rot_behavior::EditorScriptShortcut;
use rot_scene::component_scene::{ComponentScene, ComponentSession, HistoryOrigin};
use rot_scene::{Scene, Session};

const RENAME: &str = r#"
return {
    name = "Rename Selected",
    shortcut = "Ctrl+Alt+J",
    run = function(editor)
        editor.call("scene_rename", { object_id = editor.selection()[1], name = "Shortcut Ran" })
        editor.call("scene_duplicate", { object_ids = { editor.selection()[1] } })
    end,
}
"#;

const ASKS: &str = r#"
return {
    name = "Asks",
    arguments = { count = 2 },
    shortcut = "ctrl+alt+k",
    run = function(editor, args) end,
}
"#;

/// Loses Ctrl+Alt+J to rename.lua, the earlier file.
const SAME_KEYS: &str = r#"
return { name = "Same Keys", shortcut = "Alt+Ctrl+J", run = function(editor) end }
"#;

/// Loses Ctrl+Shift+S to Save As.
const SAVE_KEYS: &str = r#"
return { name = "Save Keys", shortcut = "Ctrl+Shift+S", run = function(editor) end }
"#;

const PANEL_ONLY: &str = r#"
return {
    name = "Panel Tool",
    panel = { buttons = { "Go" } },
    shortcut = "Ctrl+Alt+L",
    run = function(editor) end,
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
    // Preferences live in the test folder, never the creator's.
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    (folder, editor)
}

fn every_script() -> (tempfile::TempDir, ComponentWorkspace) {
    project(&[
        ("asks.lua", ASKS),
        ("panel.lua", PANEL_ONLY),
        ("rename.lua", RENAME),
        ("same_keys.lua", SAME_KEYS),
        ("save_keys.lua", SAVE_KEYS),
    ])
}

fn scene_bytes(editor: &ComponentWorkspace) -> Vec<u8> {
    serde_json::to_vec(editor.session.scene()).unwrap()
}

fn console(editor: &ComponentWorkspace, level: Level) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == level)
        .map(|entry| entry.text.clone())
        .collect()
}

const CTRL_ALT: egui::Modifiers = egui::Modifiers {
    alt: true,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

fn press(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        })
        .into()
}

/// Whole editor frames in a focused window.
struct Frames {
    ctx: egui::Context,
    time: f64,
}

impl Frames {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        Self { ctx, time: 0.0 }
    }

    /// One frame; returns the text it painted.
    fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> Vec<String> {
        self.time += 1.0 / 60.0;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 900.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        texts(&output.shapes)
    }

    fn settle(&mut self, editor: &mut ComponentWorkspace) {
        for _ in 0..3 {
            self.frame(editor, vec![]);
        }
    }
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn every_shortcut_key_is_an_editor_key_written_as_the_shortcuts_page_writes_it() {
    for name in EditorScriptShortcut::keys() {
        let shortcut = EditorScriptShortcut::parse(&format!("Ctrl+Alt+Shift+{name}")).unwrap();
        let keys = Keys::of(shortcut).unwrap_or_else(|| panic!("{name} is not an egui key"));
        let binding = Binding {
            action: Action::New,
            key: Some(keys.key),
            ctrl: keys.ctrl,
            shift: keys.shift,
            alt: keys.alt,
        };
        assert_eq!(binding.text(), shortcut.to_string(), "{name}");
    }
}

#[test]
fn a_built_in_binding_wins_then_the_first_file_and_rebinding_takes_and_frees_the_keys() {
    let ctrl_alt = |key| Keys {
        key,
        ctrl: true,
        alt: true,
        shift: false,
    };
    let save_as = Keys {
        key: egui::Key::S,
        ctrl: true,
        alt: false,
        shift: true,
    };
    let scripts = [
        save_as,
        ctrl_alt(egui::Key::J),
        ctrl_alt(egui::Key::J),
        ctrl_alt(egui::Key::K),
    ];
    let mut bindings = Preferences::default().bindings;
    assert_eq!(
        resolve(&bindings, &scripts),
        [
            Some(Holder::Command(Action::SaveAs)),
            None,
            Some(Holder::Script(1)),
            None
        ]
    );
    // Rebinding Rename onto the fourth script's keys takes them.
    let rename = bindings
        .iter()
        .position(|binding| binding.action == Action::Rename)
        .unwrap();
    bindings[rename] = Binding {
        key: Some(egui::Key::K),
        ctrl: true,
        alt: true,
        ..bindings[rename]
    };
    assert_eq!(
        resolve(&bindings, &scripts)[3],
        Some(Holder::Command(Action::Rename))
    );
    // Moving it away frees them again.
    bindings[rename] = Preferences::default().bindings[rename];
    assert_eq!(resolve(&bindings, &scripts)[3], None);
}

#[test]
fn the_keys_run_the_script_as_one_undo_step_and_open_the_dialog_for_arguments() {
    let (_folder, mut editor) = every_script();
    let mut frames = Frames::new();
    frames.settle(&mut editor);
    let warnings = console(&editor, Level::Warning);
    // One warning per losing file, naming what holds its keys.
    assert_eq!(
        warnings,
        [
            "Editor/same_keys.lua: Ctrl+Alt+J is taken by Rename Selected (Editor/rename.lua). Run Same Keys from Tools.",
            // The menu label's ellipsis is dropped before the full stop.
            "Editor/save_keys.lua: Ctrl+Shift+S is taken by Save As. Run Save Keys from Tools.",
        ],
    );
    let before = scene_bytes(&editor);
    let objects = editor.session.scene().objects.len();

    frames.frame(&mut editor, press(egui::Key::J, CTRL_ALT));
    frames.frame(&mut editor, vec![]);

    assert!(console(&editor, Level::Error).is_empty());
    assert_eq!(editor.session.scene().objects.len(), objects + 1);
    assert_eq!(editor.session.history_position(), (1, 1));
    let action = editor.session.history_action(0).unwrap();
    assert_eq!(action.label, Some("Rename Selected"));
    assert_eq!(action.origin, HistoryOrigin::Script);
    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
    // Rescans and further frames do not repeat the warnings.
    editor.load_editor_scripts();
    frames.settle(&mut editor);
    assert_eq!(console(&editor, Level::Warning), warnings);

    // A command with arguments asks first, as from Tools.
    frames.frame(&mut editor, press(egui::Key::K, CTRL_ALT));
    assert!(editor.editor_scripts.dialog.is_some());
    assert!(editor.editor_scripts.queued.is_none());
    assert_eq!(scene_bytes(&editor), before);
}

#[test]
fn a_panel_script_shortcut_opens_script_panels_on_it() {
    let (_folder, mut editor) = every_script();
    let mut frames = Frames::new();
    frames.settle(&mut editor);
    assert!(!editor.pane_visible(Pane::ScriptPanels));
    frames.frame(&mut editor, press(egui::Key::L, CTRL_ALT));
    frames.settle(&mut editor);
    assert!(editor.pane_visible(Pane::ScriptPanels));
    assert_eq!(editor.editor_scripts.panel.choice(), Some("panel.lua"));
    assert!(editor.editor_scripts.queued.is_none());
}

#[test]
fn rebinding_a_built_in_onto_a_script_shortcut_takes_it_and_moving_it_frees_it() {
    let (_folder, mut editor) = every_script();
    let mut frames = Frames::new();
    frames.settle(&mut editor);
    let rename = editor
        .workspace
        .prefs
        .bindings
        .iter()
        .position(|binding| binding.action == Action::Rename)
        .unwrap();
    let original = editor.workspace.prefs.bindings[rename];
    editor.workspace.prefs.bindings[rename] = Binding {
        key: Some(egui::Key::J),
        ctrl: true,
        alt: true,
        ..original
    };
    frames.frame(&mut editor, vec![]);
    assert_eq!(
        editor.editor_scripts.tool_shortcuts(),
        ["Ctrl+Alt+K", "", "", ""]
    );
    let row = |editor: &ComponentWorkspace| {
        editor
            .workspace
            .script_shortcuts
            .iter()
            .find(|row| row.file == "rename.lua")
            .unwrap()
            .holder
            .clone()
    };
    assert_eq!(row(&editor), Some(Action::Rename.label().to_owned()));
    assert!(console(&editor, Level::Warning)
        .iter()
        .any(|warning| warning.starts_with("Editor/rename.lua: Ctrl+Alt+J is taken by")));

    editor.workspace.prefs.bindings[rename] = original;
    frames.frame(&mut editor, vec![]);
    assert_eq!(row(&editor), None);
    assert_eq!(
        editor.editor_scripts.tool_shortcuts(),
        ["Ctrl+Alt+K", "Ctrl+Alt+J", "", ""]
    );
}

#[test]
fn nothing_runs_while_a_text_field_has_focus_or_in_play_and_play_says_why() {
    let (_folder, mut editor) = every_script();
    let mut frames = Frames::new();
    frames.settle(&mut editor);
    let before = scene_bytes(&editor);

    editor.command(Action::FindObjects);
    frames.settle(&mut editor);
    assert!(
        frames.ctx.text_edit_focused(),
        "the Hierarchy search has focus"
    );
    frames.frame(&mut editor, press(egui::Key::J, CTRL_ALT));
    frames.frame(&mut editor, vec![]);
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));
    frames.ctx.memory_mut(|memory| memory.stop_text_input());
    frames.settle(&mut editor);

    editor.workspace.prefs.switch_to_game_on_play = false;
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !editor.runtime.in_play_mode() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        frames.frame(&mut editor, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    frames.settle(&mut editor);
    frames.frame(&mut editor, press(egui::Key::J, CTRL_ALT));
    frames.frame(&mut editor, vec![]);
    assert!(editor.editor_scripts.queued.is_none());
    assert_eq!(editor.session.history_position(), (0, 0));
    assert!(console(&editor, Level::Warning)
        .iter()
        .any(|warning| warning == Text::EditorScriptStopPlay.plain()));
}

#[test]
fn the_tools_menu_and_the_palette_show_the_keys() {
    let (_folder, mut editor) = every_script();
    let mut frames = Frames::new();
    frames.settle(&mut editor);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.editor_scripts_menu(ui, false);
    });
    output.textures_delta.clear();
    let menu = texts(&output.shapes);
    for text in [
        "Asks…",
        "Ctrl+Alt+K",
        "Rename Selected",
        "Ctrl+Alt+J",
        "Same Keys",
    ] {
        assert!(menu.iter().any(|shown| shown == text), "{text}: {menu:?}");
    }
    // The losing scripts show no keys.
    assert!(!menu.iter().any(|shown| shown == "Ctrl+Shift+S"));
    assert_eq!(
        menu.iter().filter(|shown| *shown == "Ctrl+Alt+J").count(),
        1
    );

    let names = editor.editor_scripts.names();
    let shortcuts = editor.editor_scripts.tool_shortcuts();
    let mut palette = crate::scene_editor::palette::Palette::default();
    // The palette's area is sized in its first frame and painted in the next.
    let mut rows = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 900.0),
                )),
                ..Default::default()
            },
            |ui| {
                palette.show(
                    ui.ctx(),
                    &editor.workspace,
                    crate::scene_editor::palette::Tools {
                        names: &names,
                        shortcuts: &shortcuts,
                    },
                    true,
                    |_| false,
                    |_| true,
                );
            },
        );
        output.textures_delta.clear();
        rows = texts(&output.shapes);
    }
    for text in ["Tools: Rename Selected", "Ctrl+Alt+J", "Ctrl+Alt+K"] {
        assert!(rows.iter().any(|shown| shown == text), "{text}: {rows:?}");
    }
}

#[test]
fn the_sample_scatter_copies_runs_from_its_shortcut() {
    let sample = include_str!("../../../../examples/rot-yard/Editor/scatter_copies.lua");
    let (_folder, mut editor) = project(&[("scatter_copies.lua", sample)]);
    let shortcut = "Ctrl+Alt+S";
    let mut frames = Frames::new();
    frames.settle(&mut editor);
    // No default binding uses the sample's keys.
    assert_eq!(editor.editor_scripts.tool_shortcuts(), [shortcut]);
    let source = editor.session.scene().objects[0].id.clone();
    editor.select(Some(source));
    let count = editor.session.scene().objects.len();

    frames.frame(&mut editor, press(egui::Key::S, CTRL_ALT));
    assert!(editor.editor_scripts.dialog.is_some(), "the dialog asks");
    frames.settle(&mut editor);
    frames.frame(&mut editor, press(egui::Key::Enter, egui::Modifiers::NONE));
    frames.frame(&mut editor, vec![]);

    assert!(console(&editor, Level::Error).is_empty());
    assert!(editor.session.scene().objects.len() >= count + 20);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Scatter Copies"));
}
