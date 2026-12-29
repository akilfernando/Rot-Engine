//! P5B-136: editor scripts that write and read files under Assets, run
//! through the Tools command path.
use super::super::ComponentWorkspace;
use super::tests::{choose, errors, scene_bytes};
use crate::console::Level;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::fs;
use std::path::{Path, PathBuf};

/// A project under the checkout's `target/tmp` with `scripts` in
/// `Editor/` and the demo scene open, its first object selected. Returns
/// the temporary folder and the project root inside it.
pub(super) fn project(
    scripts: &[(&str, &str)],
) -> (tempfile::TempDir, PathBuf, ComponentWorkspace) {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("script-write-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir_all(root.join("Editor")).unwrap();
    for (file, text) in scripts {
        fs::write(root.join("Editor").join(file), text).unwrap();
    }
    let path = root.join("scene.scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    (folder, root, editor)
}

fn infos(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Info && entry.source == "Editor Script")
        .map(|entry| entry.text.clone())
        .collect()
}

/// Every file and folder under `root`, as sorted relative paths.
pub(super) fn tree(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            found.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            if path.symlink_metadata().unwrap().is_dir() {
                pending.push(path);
            }
        }
    }
    found.sort();
    found
}

const GENERATE: &str = r#"
return {
    name = "Generate Levels",
    run = function(editor)
        local id = editor.selection()[1]
        editor.call("scene_rename", { object_id = id, name = "Level Root" })
        local lines = { "return {" }
        for index = 1, 3 do
            lines[#lines + 1] = string.format("    { name = %q, enemies = %d },", "Level " .. index, index * 2)
        end
        lines[#lines + 1] = "}"
        editor.write_asset("Data/levels.lua", table.concat(lines, "\n") .. "\n")
        editor.write_asset("Data/levels.csv", "name,enemies\nLevel 1,2\n")
        print(editor.read_asset("Data/levels.csv"))
    end,
}
"#;

const LEVELS: &str = "return {\n    { name = \"Level 1\", enemies = 2 },\n    { name = \"Level 2\", enemies = 4 },\n    { name = \"Level 3\", enemies = 6 },\n}\n";

#[test]
fn a_run_writes_its_files_says_so_and_undo_leaves_them() {
    let (_folder, root, mut editor) = project(&[("generate.lua", GENERATE)]);
    let before = scene_bytes(&editor);

    choose(&mut editor, "Generate Levels");

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(
        fs::read_to_string(root.join("Assets/Data/levels.lua")).unwrap(),
        LEVELS
    );
    assert_eq!(
        fs::read_to_string(root.join("Assets/Data/levels.csv")).unwrap(),
        "name,enemies\nLevel 1,2\n"
    );
    assert_eq!(
        tree(&root.join("Assets")),
        ["Data", "Data/levels.csv", "Data/levels.lua"],
        "no hidden file is left behind"
    );
    let infos = infos(&editor);
    assert_eq!(
        infos.last().map(String::as_str),
        Some(
            "Generate Levels wrote Assets/Data/levels.lua, Assets/Data/levels.csv. \
             Undo does not change files."
        ),
        "{infos:?}"
    );
    assert!(
        infos.iter().any(|line| line.starts_with("name,enemies")),
        "the run read back what it wrote: {infos:?}"
    );
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Generate Levels"));

    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(
        fs::read_to_string(root.join("Assets/Data/levels.lua")).unwrap(),
        LEVELS,
        "Undo leaves the file"
    );
}

const WRITE_THEN_FAIL: &str = r##"
return {
    name = "Write Then Fail",
    run = function(editor)
        local id = editor.selection()[1]
        editor.call("scene_rename", { object_id = id, name = "Partial" })
        editor.write_asset("Generated/Deep/new.lua", "return 1\n")
        editor.write_asset("Data/table.csv", "replaced\n", { overwrite = true })
        editor.write_asset("notes.md", "# Notes\n")
        error("stopped on purpose")
    end,
}
"##;

#[test]
fn a_failed_run_leaves_assets_exactly_as_they_were() {
    let (_folder, root, mut editor) = project(&[("fail.lua", WRITE_THEN_FAIL)]);
    let original = b"a,b\r\n1,2\xe2\x80\xa6".to_vec();
    fs::create_dir_all(root.join("Assets/Data")).unwrap();
    fs::write(root.join("Assets/Data/table.csv"), &original).unwrap();
    let files_before = tree(&root.join("Assets"));
    let before = scene_bytes(&editor);

    choose(&mut editor, "Write Then Fail");

    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));
    assert_eq!(
        fs::read(root.join("Assets/Data/table.csv")).unwrap(),
        original
    );
    assert_eq!(tree(&root.join("Assets")), files_before);
    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("Write Then Fail stopped and changed nothing."),
        "{}",
        errors[0]
    );
    assert!(errors[0].contains("stopped on purpose"), "{}", errors[0]);
    assert!(infos(&editor).iter().all(|line| !line.contains("wrote")));
}

/// A run whose scene steps cannot be joined is undone; the files it had
/// already named are put back too.
#[test]
#[cfg(unix)]
fn a_run_undone_after_its_files_were_named_puts_them_back() {
    use serde_json::json;
    let (_folder, root, mut editor) = project(&[]);
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(root.join("Assets/kept.txt"), "kept").unwrap();
    let before = scene_bytes(&editor);
    let selection = (editor.selection.clone(), editor.selection_anchor.clone());
    let (start, _) = editor.session.history_position();
    editor.session.hold_redo();
    let mut files = super::files::RunFiles::default();
    files.write(&root, "kept.txt", b"new", true).unwrap();
    files.write(&root, "Made/new.txt", b"new", false).unwrap();
    // A step that also writes a project file cannot be joined.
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
    let result = files.commit();
    assert_eq!(
        fs::read_to_string(root.join("Assets/kept.txt")).unwrap(),
        "new"
    );
    let outcome = editor.finish_editor_script(start, "Mixed", selection, result);
    assert!(outcome.is_some());
    editor.finish_editor_script_files("Mixed", &mut files, false);

    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(
        fs::read_to_string(root.join("Assets/kept.txt")).unwrap(),
        "kept"
    );
    assert_eq!(tree(&root.join("Assets")), ["kept.txt"]);
}

#[test]
fn replacing_a_file_the_run_did_not_create_needs_overwrite() {
    let script = r#"return { name = "Replace", run = function(editor)
        editor.write_asset("notes.txt", "script text")
    end }"#;
    let (_folder, root, mut editor) = project(&[("replace.lua", script)]);
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(root.join("Assets/notes.txt"), "creator text").unwrap();

    choose(&mut editor, "Replace");

    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].ends_with(
            "editor.write_asset: \"notes.txt\" exists; pass { overwrite = true } to replace it"
        ),
        "{}",
        errors[0]
    );
    assert_eq!(
        fs::read_to_string(root.join("Assets/notes.txt")).unwrap(),
        "creator text"
    );
}

/// A script reaches neither the project's own files nor anything beside
/// the project, by any path.
#[test]
fn a_script_cannot_read_or_write_outside_assets() {
    let escapes = [
        "../scene.scene.json",
        "../Editor/escape.lua",
        "../../outside.txt",
        "/etc/hostname.txt",
        "Data/../../outside.txt",
        "..\\outside.txt",
        "C:/outside.txt",
        "Assets/../outside.txt",
    ];
    let mut scripts = Vec::new();
    for (index, path) in escapes.iter().enumerate() {
        scripts.push((
            format!("w{index}.lua"),
            format!(
                "return {{ name = \"Write {index}\", run = function(editor) \
                 editor.write_asset({path:?}, \"x\", {{ overwrite = true }}) end }}"
            ),
        ));
        scripts.push((
            format!("r{index}.lua"),
            format!(
                "return {{ name = \"Read {index}\", run = function(editor) \
                 print(editor.read_asset({path:?})) end }}"
            ),
        ));
    }
    let scripts: Vec<(&str, &str)> = scripts
        .iter()
        .map(|(file, text)| (file.as_str(), text.as_str()))
        .collect();
    let (folder, root, mut editor) = project(&scripts);
    fs::write(folder.path().join("outside.txt"), "outside").unwrap();
    let project_before = tree(&root);
    let scene = fs::read(root.join("scene.scene.json")).unwrap();

    for index in 0..escapes.len() {
        for name in [format!("Write {index}"), format!("Read {index}")] {
            let count = errors(&editor).len();
            choose(&mut editor, &name);
            let errors = errors(&editor);
            assert_eq!(errors.len(), count + 1, "{name}: {errors:?}");
            assert!(
                errors[count].contains("editor.write_asset: \"")
                    || errors[count].contains("editor.read_asset: \""),
                "{name}: {}",
                errors[count]
            );
        }
    }
    assert!(
        infos(&editor).iter().all(|line| line != "outside"),
        "nothing outside was read"
    );
    assert_eq!(tree(&root), project_before);
    assert_eq!(fs::read(root.join("scene.scene.json")).unwrap(), scene);
    assert_eq!(
        fs::read_to_string(folder.path().join("outside.txt")).unwrap(),
        "outside"
    );
}

/// The asset database picks up a script's file as it picks up a file
/// saved from a text editor: through the Assets watcher.
#[test]
#[cfg(target_os = "linux")]
fn a_written_lua_file_is_imported_as_a_script_asset() {
    use crate::scene_editor::project_assets::ProjectAssets;
    use std::time::{Duration, Instant};
    let script = r#"return { name = "Generate", run = function(editor)
        editor.write_asset("Generated/levels.lua", "return { count = 3 }\n")
    end }"#;
    let (_folder, root, mut editor) = project(&[("generate.lua", script)]);
    fs::create_dir_all(root.join("Assets")).unwrap();
    let worker = ProjectAssets::start(root.clone(), &eframe::egui::Context::default()).unwrap();
    let wait =
        |what: &str, matches: &dyn Fn(&crate::scene_editor::project_assets::Snapshot) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(update) = worker.take_update() {
                    if matches(&update.unwrap()) {
                        return;
                    }
                }
                assert!(Instant::now() < deadline, "{what} timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
    wait("the first scan", &|_| true);

    choose(&mut editor, "Generate");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));

    wait("the import", &|snapshot| {
        snapshot.store.infos().any(|info| {
            info.source == "Assets/Generated/levels.lua"
                && info.kind == rot_assets::AssetKind::Script
                && info.status == rot_assets::AssetStatus::Ready
        })
    });
    assert!(root.join("Assets/Generated/levels.lua.rotmeta").is_file());
}
