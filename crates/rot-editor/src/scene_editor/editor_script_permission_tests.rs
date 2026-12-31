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

/// A project ready to build, with the Build dialog open on `destination`.
#[cfg(any(target_os = "linux", windows))]
fn open_build(editor: &mut ComponentWorkspace, destination: &std::path::Path) {
    use crate::scene_editor::component_workspace::Action;
    let folder = destination.parent().unwrap();
    let player = folder.join("player");
    std::fs::write(&player, b"fixture player").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&player, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    editor.open_build(Action::Export);
    editor
        .build_ui_for_test()
        .build_to_for_test(destination, &player);
}

/// Submit the dialog, as Enter in the destination field does.
#[cfg(any(target_os = "linux", windows))]
fn submit_build(frames: &Frames, editor: &mut ComponentWorkspace) {
    frames.settle(editor);
    frames.press(editor, egui::Key::Enter);
    frames.settle(editor);
}

#[cfg(any(target_os = "linux", windows))]
fn finished_build(frames: &Frames, editor: &mut ComponentWorkspace) -> serde_json::Value {
    loop {
        editor.poll_build();
        let build = editor.build_ui_for_test().inspect();
        match build["state"].as_str().unwrap() {
            "building" | "preparing" => frames.frame(editor, vec![]),
            _ => return build,
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn the_build_dialog_asks_before_build_scripts_run() {
    use crate::scene_editor::project_startup::{GameIdentity, Observation};
    let (folder, mut editor) = project(&[(
        "stamp.lua",
        r#"return { name = "Stamp", build = {
            before = function(build) print("before " .. build.configuration) end,
            after = function(build) build.write_file("stamp.txt", build.format) end } }"#,
    )]);
    Observation::read(folder.path())
        .unwrap()
        .set_game_identity(GameIdentity::LegacyName("Stamp".into()))
        .unwrap();
    let output = tempfile::tempdir().unwrap();
    let frames = Frames::new();
    frames.settle(&mut editor);
    frames.press(&mut editor, egui::Key::Escape);
    assert_eq!(editor.project_scripts_answer(), Some(false));

    // Cancel goes back to the dialog and builds nothing.
    let without = output.path().join("without");
    open_build(&mut editor, &without);
    submit_build(&frames, &mut editor);
    let asked = |editor: &mut ComponentWorkspace| {
        editor
            .build_ui_for_test()
            .scripts_question()
            .map(<[String]>::to_vec)
    };
    assert_eq!(asked(&mut editor), Some(vec!["stamp.lua".to_owned()]));
    frames.press(&mut editor, egui::Key::Escape);
    frames.settle(&mut editor);
    assert_eq!(asked(&mut editor), None);
    assert!(editor.build_ui_for_test().is_open());
    assert_eq!(editor.build_ui_for_test().inspect()["state"], "idle");

    // Not Now builds without the scripts and says so.
    submit_build(&frames, &mut editor);
    frames.press(&mut editor, egui::Key::Tab);
    frames.press(&mut editor, egui::Key::Enter);
    frames.settle(&mut editor);
    let build = finished_build(&frames, &mut editor);
    assert_eq!(build["state"], "built", "{build}");
    assert_eq!(build["warnings"], json!([Text::BuildScriptsOff.plain()]));
    assert!(without.join("LICENSE-MIT").is_file());
    assert!(!without.join("stamp.txt").exists());
    assert_eq!(editor.project_scripts_answer(), Some(false));

    // Allow runs them, and is the answer for the project.
    let with = output.path().join("with");
    open_build(&mut editor, &with);
    submit_build(&frames, &mut editor);
    frames.press(&mut editor, egui::Key::Tab);
    frames.press(&mut editor, egui::Key::Tab);
    frames.press(&mut editor, egui::Key::Enter);
    frames.settle(&mut editor);
    let build = finished_build(&frames, &mut editor);
    assert_eq!(build["state"], "built", "{build}");
    assert_eq!(build["warnings"], serde_json::Value::Null);
    assert_eq!(std::fs::read(with.join("stamp.txt")).unwrap(), b"folder");
    assert_eq!(saved_answer(&editor), Some(true));
    assert!(editor
        .console
        .entries()
        .any(|entry| entry.text == "Editor/stamp.lua: before Default"));

    // Allowed once, a build starts at once; the script's message is shown.
    let script = folder.path().join("Editor/stamp.lua");
    std::fs::write(
        script,
        r#"return { name = "Stamp", build = { before = function(build) build.stop("no licence") end } }"#,
    )
    .unwrap();
    let stopped = output.path().join("stopped");
    open_build(&mut editor, &stopped);
    submit_build(&frames, &mut editor);
    assert_eq!(asked(&mut editor), None);
    let build = finished_build(&frames, &mut editor);
    assert_eq!(build["state"], "failed", "{build}");
    assert_eq!(build["failure"]["code"], "build_script");
    assert_eq!(build["failure"]["detail"], "Editor/stamp.lua:1: no licence");
    let (_, line) = editor.build_ui_for_test().status().unwrap();
    assert_eq!(line, "Editor/stamp.lua:1: no licence");
    assert!(!stopped.exists());
}

/// The review of P5B-312: an allowed script that has not loaded since the
/// project was opened must not let new files in with default settings.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn an_allowed_import_script_that_does_not_load_keeps_new_files_out() {
    use std::time::{Duration, Instant};
    let large = format!("local M = {{}}\nM.import = 1\n{}", "-".repeat(64 * 1024));
    let unloadable: [(&str, Vec<u8>); 5] = [
        (
            "a syntax error",
            b"return { name = 'R', import = function( }".to_vec(),
        ),
        (
            "module style",
            b"local M = {}\nfunction M.import(asset) if end\nreturn M".to_vec(),
        ),
        (
            "a wrong value",
            b"return { name = 'R', import = 4 }".to_vec(),
        ),
        ("over the size limit", large.into_bytes()),
        (
            "not UTF-8",
            b"-- caf\xe9\nreturn { name = 'R', import = function() end }".to_vec(),
        ),
    ];
    let good =
        r#"return { name = "Good", import = function() return { labels = { "ruled" } } end }"#;
    for (case, text) in unloadable {
        let (folder, mut editor) = project(&[("good.lua", good)]);
        let script = folder.path().join("Editor/rules.lua");
        std::fs::write(&script, text).unwrap();
        editor.load_editor_scripts();
        assert!(
            editor.editor_scripts.project_scripts().len() == 2,
            "{case}: the question names both files"
        );
        editor.answer_project_scripts(true);
        let assets = folder.path().join("Assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("new.lua"), "return {}\n").unwrap();
        let sidecar = assets.join("new.lua.rotmeta");
        let ctx = egui::Context::default();
        let limit = Instant::now() + Duration::from_secs(60);
        let until = |editor: &mut ComponentWorkspace,
                     done: &dyn Fn(&ComponentWorkspace) -> bool| {
            while !done(editor) {
                editor.poll_assets(&ctx);
                assert!(Instant::now() < limit, "{case}: waiting for the import");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let issue = |editor: &ComponentWorkspace| {
            let issues = &editor.asset_browser.issues;
            issues
                .get("Assets/new.lua")
                .map(|issue| issue.diagnostic.as_deref().unwrap_or_default().to_owned())
        };
        until(&mut editor, &|editor| {
            issue(editor).is_some() || sidecar.exists()
        });
        assert!(!sidecar.exists(), "{case}: imported without its script");
        let message = issue(&editor).unwrap();
        assert!(message.contains("Editor/rules.lua"), "{case}: {message}");

        // The mended script is asked about the same file.
        std::fs::write(&script, good).unwrap();
        editor.load_editor_scripts();
        until(&mut editor, &|_| sidecar.exists());
        let kept = std::fs::read_to_string(&sidecar).unwrap();
        assert!(kept.contains("ruled"), "{case}: {kept}");
    }
}

/// A tool that loaded before and gains an `import` that does not load keeps
/// its command, and its new rule counts from that save on.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn an_import_added_to_a_loaded_tool_counts_before_it_loads() {
    let (folder, mut editor) =
        project(&[("tool.lua", "return { name = 'T', run = function() end }")]);
    assert!(!editor.has_import_scripts());
    let broken = "return { name = 'T', run = function() end, import = function( }";
    let script = folder.path().join("Editor/tool.lua");
    std::fs::write(&script, broken).unwrap();
    // Read twice: the second time the file is known.
    for _ in 0..2 {
        editor.load_editor_scripts();
        assert_eq!(
            editor.editor_scripts.import_scripts(),
            [("tool.lua", broken)]
        );
        assert_eq!(editor.editor_scripts.names(), ["T"]);
    }
    std::fs::write(&script, "return { name = 'T', run = function() end }").unwrap();
    editor.load_editor_scripts();
    assert!(!editor.has_import_scripts());
}

/// A file nobody could read may hold a check: the finished build names it.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_build_from_the_editor_names_scripts_it_could_not_read() {
    use crate::scene_editor::project_startup::{GameIdentity, Observation};
    let large = "-".repeat(64 * 1024 + 1);
    let (folder, mut editor) = project(&[("large.lua", &large)]);
    Observation::read(folder.path())
        .unwrap()
        .set_game_identity(GameIdentity::LegacyName("Unread".into()))
        .unwrap();
    let output = tempfile::tempdir().unwrap();
    let frames = Frames::new();
    frames.settle(&mut editor);
    open_build(&mut editor, &output.path().join("built"));
    submit_build(&frames, &mut editor);
    let build = finished_build(&frames, &mut editor);
    assert_eq!(build["state"], "built", "{build}");
    let expected = Text::EditorScriptTooLarge
        .plain()
        .replace("{file}", "Editor/large.lua");
    assert_eq!(build["warnings"], json!([expected]));
}

#[cfg(any(target_os = "linux", windows))]
fn wait_for(
    editor: &mut ComponentWorkspace,
    what: &str,
    done: impl Fn(&ComponentWorkspace) -> bool,
) {
    let ctx = egui::Context::default();
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !done(editor) {
        editor.poll_assets(&ctx);
        assert!(std::time::Instant::now() < limit, "waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// A scene being replaced has handed its preferences on, with the answer in
/// them. An import that ends then must not turn the allowed scripts off.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn allowed_import_scripts_stay_on_while_a_scene_is_replaced() {
    let refusing = r#"return { name = "R", import = function(asset) asset.refuse("no") end }"#;
    let (folder, mut editor) = project(&[("rules.lua", refusing)]);
    editor.answer_project_scripts(true);
    let assets = folder.path().join("Assets");
    std::fs::create_dir_all(&assets).unwrap();
    let seen = |name: &'static str| {
        let sidecar = assets.join(format!("{name}.rotmeta"));
        move |editor: &ComponentWorkspace| {
            let issues = &editor.asset_browser.issues;
            sidecar.exists() || issues.contains_key(&format!("Assets/{name}"))
        }
    };
    std::fs::write(assets.join("first.lua"), "return {}").unwrap();
    wait_for(&mut editor, "the first file", seen("first.lua"));

    let workspace = editor.take_workspace();
    editor.poll_assets(&egui::Context::default());
    std::fs::write(assets.join("second.lua"), "return {}").unwrap();
    wait_for(&mut editor, "the second file", seen("second.lua"));
    assert!(!assets.join("first.lua.rotmeta").exists());
    assert!(!assets.join("second.lua.rotmeta").exists());

    // The scene stays when the other one cannot be opened: the answer counts
    // again, also a new one.
    editor.adopt_workspace(workspace);
    editor.answer_project_scripts(false);
    wait_for(&mut editor, "the defaults", |_| {
        assets.join("first.lua.rotmeta").exists()
    });
}

/// Nobody knows what a file the system refuses to read declares. Once the
/// project's scripts are allowed, it keeps new files out as a broken import
/// script does; before that it asks nothing.
#[cfg(target_os = "linux")]
#[test]
fn an_allowed_project_keeps_new_files_out_while_a_script_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let good = r#"return { name = "G", import = function() return { labels = { "ruled" } } end }"#;
    let (folder, mut editor) = project(&[("locked.lua", good)]);
    let script = folder.path().join("Editor/locked.lua");
    let set = |mode| std::fs::set_permissions(&script, PermissionsExt::from_mode(mode)).unwrap();
    set(0o000);
    assert!(
        std::fs::read(&script).is_err(),
        "this test needs a user the file system can refuse"
    );
    editor.editor_scripts = Default::default();
    editor.load_editor_scripts();
    assert!(!editor.editor_scripts.has_project_scripts());
    assert!(!editor.has_import_scripts());

    editor.answer_project_scripts(true);
    let assets = folder.path().join("Assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("new.lua"), "return {}").unwrap();
    let sidecar = assets.join("new.lua.rotmeta");
    wait_for(&mut editor, "the file", |editor| {
        sidecar.exists() || editor.asset_browser.issues.contains_key("Assets/new.lua")
    });
    assert!(!sidecar.exists(), "imported without its script");
    let issue = &editor.asset_browser.issues["Assets/new.lua"];
    let message = issue.diagnostic.as_deref().unwrap_or_default();
    assert!(message.contains("Editor/locked.lua"), "{message}");

    set(0o644);
    editor.load_editor_scripts();
    wait_for(&mut editor, "the import", |_| sidecar.exists());
    let kept = std::fs::read_to_string(&sidecar).unwrap();
    assert!(kept.contains("ruled"), "{kept}");
}
