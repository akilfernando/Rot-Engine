use super::super::super::ComponentWorkspace;
use crate::strings::Text;
use crate::workspace::Workspace;
use eframe::egui;
use serde_json::json;

const RULES: &str = r#"
error_if_called = function() error("a project script ran") end
return {
    name = "Rules",
    import = function(asset) error_if_called() end,
    build = { before = function(build) error_if_called() end },
}
"#;
const LICENCE: &str =
    r#"return { name = "Licence", build = { after = function(build) error("ran") end } }"#;

/// A project whose person has already chosen the editor's style, which is
/// asked first on a first launch.
fn project(scripts: &[(&str, &str)]) -> (tempfile::TempDir, ComponentWorkspace) {
    let (folder, mut editor) = super::super::tests::project(scripts);
    editor.workspace.prefs.style = Some(crate::editor_theme::Style::Plain);
    (folder, editor)
}

/// Whole frames of the editor.
struct Frames(egui::Context);

impl Frames {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        Self(ctx)
    }

    fn frame(&self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        let size = egui::vec2(1280.0, 800.0);
        self.0
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    focused: true,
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

    fn settle(&self, editor: &mut ComponentWorkspace) {
        for _ in 0..4 {
            self.frame(editor, vec![]);
        }
    }

    fn press(&self, editor: &mut ComponentWorkspace, key: egui::Key) {
        let events = [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        self.frame(editor, events.into());
        self.frame(editor, vec![]);
    }

    fn focused(&self, editor: &ComponentWorkspace) -> Option<String> {
        let focused = self.0.memory(|memory| memory.focused())?;
        let question = editor.editor_scripts.question.as_ref()?;
        let button = question.drawn.iter().find(|(_, id)| *id == focused)?;
        Some(button.0.clone())
    }
}

/// The preferences as another start of the editor reads them.
fn saved_answer(editor: &ComponentWorkspace) -> Option<bool> {
    let path = editor.workspace.state_path().unwrap().to_path_buf();
    let root = editor.startup_project.as_ref().unwrap().root();
    Workspace::at_for_test(path).project_scripts(root)
}

#[test]
fn a_project_with_import_and_build_scripts_asks_once_and_names_them() {
    let (_folder, mut editor) = project(&[
        ("rules.lua", RULES),
        ("licence.lua", LICENCE),
        (
            "plain.lua",
            r#"return { name = "Plain", run = function() end }"#,
        ),
    ]);
    assert_eq!(
        editor.editor_scripts.project_scripts(),
        [
            "Editor/licence.lua: after a build",
            "Editor/rules.lua: import, before a build",
        ]
    );
    let frames = Frames::new();
    frames.settle(&mut editor);
    assert!(editor.project_scripts_question_open());
    assert_eq!(editor.project_scripts_answer(), None);
    // Enter gives the answer that runs nothing; Tab reaches Allow.
    assert_eq!(
        frames.focused(&editor).as_deref(),
        Some(Text::NotNow.plain())
    );
    frames.press(&mut editor, egui::Key::Tab);
    assert_eq!(
        frames.focused(&editor).as_deref(),
        Some(Text::ProjectScriptsAllow.plain())
    );
    frames.press(&mut editor, egui::Key::Enter);
    assert!(!editor.project_scripts_question_open());
    assert_eq!(editor.project_scripts_answer(), Some(true));
    assert_eq!(saved_answer(&editor), Some(true));
    frames.settle(&mut editor);
    assert!(!editor.project_scripts_question_open(), "asked once");
}

#[test]
fn not_now_is_kept_and_a_setting_changes_it() {
    let (_folder, mut editor) = project(&[("rules.lua", RULES)]);
    let frames = Frames::new();
    frames.settle(&mut editor);
    frames.press(&mut editor, egui::Key::Escape);
    assert!(!editor.project_scripts_question_open());
    assert_eq!(saved_answer(&editor), Some(false));
    let said = |editor: &ComponentWorkspace| {
        editor
            .console
            .entries()
            .filter(|entry| entry.text == Text::ProjectScriptsOff.plain())
            .count()
    };
    assert_eq!(said(&editor), 1);
    frames.settle(&mut editor);
    assert!(!editor.project_scripts_question_open());
    assert_eq!(said(&editor), 1);
    // The switch in Preferences changes this list.
    editor.workspace.prefs.project_scripts[0].1 = true;
    assert_eq!(editor.project_scripts_answer(), Some(true));
    editor.workspace.prefs.project_scripts[0].1 = false;
    assert_eq!(editor.project_scripts_answer(), Some(false));
}

#[test]
fn a_project_without_them_is_not_asked() {
    let (_folder, mut editor) = project(&[(
        "plain.lua",
        r#"return { name = "Plain", run = function() end }"#,
    )]);
    let frames = Frames::new();
    frames.settle(&mut editor);
    assert!(!editor.project_scripts_question_open());
    assert_eq!(editor.project_scripts_answer(), None);
    assert_eq!(saved_answer(&editor), None);
}

#[test]
fn the_question_waits_for_another_dialog() {
    let (_folder, mut editor) = project(&[
        ("rules.lua", RULES),
        (
            "ask.lua",
            r#"return { name = "Ask", arguments = { count = 1 }, run = function() end }"#,
        ),
    ]);
    let frames = Frames::new();
    super::super::tests::choose(&mut editor, "Ask…");
    frames.settle(&mut editor);
    assert!(editor.editor_script_dialog_open());
    assert!(!editor.project_scripts_question_open());
    frames.press(&mut editor, egui::Key::Escape);
    frames.settle(&mut editor);
    assert!(!editor.editor_script_dialog_open());
    assert!(editor.project_scripts_question_open());
}

#[test]
fn permission_is_not_read_from_the_project() {
    let (folder, editor) = project(&[("rules.lua", RULES)]);
    let root = editor
        .startup_project
        .as_ref()
        .unwrap()
        .root()
        .to_path_buf();
    let scene = editor.path.clone();
    drop(editor);
    // The very preferences that allow it, wherever a project could put them.
    let mut allowed = Workspace::at_for_test(folder.path().join("elsewhere.json"));
    allowed.answer_project_scripts(&root, true).unwrap();
    let bytes = std::fs::read(folder.path().join("elsewhere.json")).unwrap();
    std::fs::remove_file(folder.path().join("elsewhere.json")).unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    std::fs::write(
        root.join(".rot-project.json"),
        json!({"project_scripts": answer["project_scripts"], "allowed": true}).to_string(),
    )
    .unwrap();
    for file in ["editor.json", "preferences.json", "Editor/editor.json"] {
        std::fs::write(root.join(file), &bytes).unwrap();
    }
    let settings = tempfile::tempdir().unwrap();
    let session = rot_scene::component_scene::ComponentSession::open(&scene).unwrap();
    let mut editor = ComponentWorkspace::new(scene, session);
    editor.adopt_workspace(Workspace::at_for_test(settings.path().join("editor.json")));
    editor.workspace.prefs.style = Some(crate::editor_theme::Style::Plain);
    assert_eq!(editor.project_scripts_answer(), None);
    Frames::new().settle(&mut editor);
    assert!(editor.project_scripts_question_open());
    assert_eq!(editor.project_scripts_answer(), None);
}

#[cfg(unix)]
#[test]
fn mcp_cannot_allow_hooks() {
    let (_folder, mut editor) = project(&[("rules.lua", RULES)]);
    let frames = Frames::new();
    frames.settle(&mut editor);
    assert!(editor.project_scripts_question_open());
    let root = editor
        .startup_project
        .as_ref()
        .unwrap()
        .root()
        .display()
        .to_string();
    // Every operation the editor routes for an AI app, found in its own
    // source, so a new one is tried too.
    let routed = [
        include_str!("component_mcp.rs"),
        include_str!("asset_commands.rs"),
        include_str!("component_build.rs"),
    ]
    .join("\n");
    let mut operations: Vec<&str> = routed
        .split('"')
        .filter(|word| {
            word.contains('_')
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_' || byte.is_ascii_digit())
        })
        .collect();
    operations.extend([
        "project_scripts",
        "project_scripts_allow",
        "preferences_set",
    ]);
    operations.sort_unstable();
    operations.dedup();
    for known in ["scene_inspect", "project_player_edit", "asset_import"] {
        assert!(operations.contains(&known), "{known} is tried");
    }
    for operation in operations {
        let revision = editor.session.revision().to_string();
        editor.ai_command(
            "session",
            operation,
            &json!({
                "expected_session_token": "session",
                "expected_revision": revision,
                "project": root,
                "allow": true,
                "allowed": true,
                "project_scripts": [{"project": root, "allowed": true}],
                "action": "allow",
            }),
        );
        assert_ne!(editor.project_scripts_answer(), Some(true), "{operation}");
    }
    assert_ne!(saved_answer(&editor), Some(true));
}

#[test]
fn the_question_follows_the_style_chooser_of_a_first_launch() {
    let (_folder, mut editor) = super::super::tests::project(&[("rules.lua", RULES)]);
    let frames = Frames::new();
    frames.settle(&mut editor);
    assert!(!editor.project_scripts_question_open());
    editor.workspace.prefs.style = Some(crate::editor_theme::Style::Rot);
    frames.settle(&mut editor);
    assert!(editor.project_scripts_question_open());
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn opening_a_project_runs_no_hook_before_allow() {
    use std::time::{Duration, Instant};
    let rules = r#"return { name = "Rules", import = function(asset)
        print("ran for " .. asset.path)
        return { labels = { "ruled" } }
    end }"#;
    let (folder, mut editor) = project(&[("rules.lua", rules)]);
    let assets = folder.path().join("Assets");
    std::fs::create_dir_all(&assets).unwrap();
    let ctx = egui::Context::default();
    let import = |editor: &mut ComponentWorkspace, file: &str| {
        std::fs::write(assets.join(file), "return {}\n").unwrap();
        let limit = Instant::now() + Duration::from_secs(60);
        let source = format!("Assets/{file}");
        loop {
            editor.poll_assets(&ctx);
            let known = editor
                .assets
                .as_ref()
                .is_some_and(|store| store.infos().any(|info| info.source == source));
            if known {
                break;
            }
            assert!(Instant::now() < limit, "waiting for {file}");
            std::thread::sleep(Duration::from_millis(2));
        }
        // What the worker did before the snapshot is in the Console now.
        editor.poll_assets(&ctx);
        std::fs::read_to_string(assets.join(format!("{file}.rotmeta"))).unwrap()
    };
    let said = |editor: &ComponentWorkspace, text: &str| {
        let entries = editor.console.entries();
        entries.filter(|entry| entry.text.contains(text)).count()
    };
    let off = Text::ImportScriptsOff.plain();

    assert_eq!(editor.project_scripts_answer(), None);
    let first = import(&mut editor, "first.lua");
    assert!(!first.contains("ruled"), "{first}");
    assert_eq!((said(&editor, "ran for"), said(&editor, off)), (0, 1));
    editor.answer_project_scripts(false);
    assert!(!import(&mut editor, "second.lua").contains("ruled"));
    // Said once, not for every file.
    assert_eq!((said(&editor, "ran for"), said(&editor, off)), (0, 1));

    editor.answer_project_scripts(true);
    assert!(import(&mut editor, "third.lua").contains("ruled"));
    assert_eq!(said(&editor, "ran for Assets/third.lua"), 1);
    // Files that were already imported keep their settings.
    let kept = std::fs::read_to_string(assets.join("first.lua.rotmeta")).unwrap();
    assert_eq!(kept, first);
    editor.answer_project_scripts(false);
    assert!(!import(&mut editor, "fourth.lua").contains("ruled"));
    assert_eq!(said(&editor, "ran for"), 1);
}
