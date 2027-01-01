//! What `--run` does past a command line's own tests (`cli_run_tests.rs`):
//! guards that need a change between loading and saving, typed references,
//! and prefab files, which appear while a script runs.
use super::super::tests::{prefab_project, RIVERSIDE};
use super::*;
use std::fs;

const PLACE: &str = r#"
return {
    name = "Place",
    arguments = {
        around = "object", kit = "prefab", picture = "asset",
        names = { "a" }, big = false,
    },
    run = function(editor, args)
        local objects = editor.call("scene_inspect").objects
        editor.call("scene_rename", { object_id = objects[1].id, name = "Placed" })
        editor.call("scene_prefab", {
            action = "save", object_id = objects[1].id, source = "Assets/New/One.prefab",
        })
        editor.write_asset("New/list.txt", args.kit .. " " .. table.concat(args.names, "+"))
        editor.create_material("New/Paint.material.json")
    end,
}
"#;

fn request(root: &Path, save: bool, given: &[(&str, &str)]) -> ScriptRequest {
    ScriptRequest {
        project: root.to_owned(),
        script: "place".into(),
        scene: Some("Scene.scene.json".into()),
        arguments: given
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        save,
    }
}

fn open(request: &ScriptRequest) -> Result<LoadedScript, ScriptError> {
    let cancel = Arc::new(AtomicBool::new(false));
    let records = request.project.join("no-records");
    LoadedScript::open(request, &records, &cancel, &mut |_, _| {})
}

fn listing(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if crate::cli_run::tests::is_lock(&path) {
                continue;
            }
            if path.is_dir() {
                files.push((path.clone(), Vec::new()));
                pending.push(path);
            } else {
                files.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn a_look_lists_prefabs_and_materials_and_removes_them_again() {
    let (folder, editor) = prefab_project(&[("place.lua", PLACE)]);
    drop(editor);
    let root = folder.path().join("Project");
    let kit = [("kit", RIVERSIDE), ("names", r#"["x","y"]"#)];
    let loaded = open(&request(&root, false, &kit)).unwrap();
    let before = listing(&root);
    let report = loaded.run(&mut |_, _| {}).unwrap();
    assert!(!report.saved && report.scene_changed);
    assert_eq!(report.files.prefabs, ["Assets/New/One.prefab"]);
    assert_eq!(report.files.written, ["Assets/New/list.txt"]);
    assert_eq!(report.files.created, ["Assets/New/Paint.material.json"]);
    assert_eq!(listing(&root), before);

    let loaded = open(&request(&root, true, &kit)).unwrap();
    let report = loaded.run(&mut |_, _| {}).unwrap();
    assert!(report.saved);
    assert!(root.join("Assets/New/One.prefab").is_file());
    let list = fs::read_to_string(root.join("Assets/New/list.txt")).unwrap();
    assert_eq!(list, format!("{RIVERSIDE} x+y"));
    let saved = ComponentSession::open(root.join("Scene.scene.json")).unwrap();
    assert_eq!(saved.scene().objects[0].name, "Placed");
    assert_eq!(saved.scene().prefabs.len(), 1);
}

#[test]
fn a_scene_changed_on_disk_since_it_was_read_is_not_replaced() {
    let (folder, editor) = prefab_project(&[("place.lua", PLACE)]);
    drop(editor);
    let root = folder.path().join("Project");
    let loaded = open(&request(&root, true, &[])).unwrap();
    // Another program saves the scene after the run read it.
    let scene = root.join("Scene.scene.json");
    let mut other = fs::read(&scene).unwrap();
    other.push(b'\n');
    fs::write(&scene, &other).unwrap();
    let before = listing(&root);
    let error = loaded.run(&mut |_, _| {}).unwrap_err();
    assert_eq!((error.code, error.exit), ("not_saved", 4), "{error:?}");
    assert!(error.message.contains("was not saved"), "{error:?}");
    assert_eq!(listing(&root), before);
}

#[test]
fn references_are_checked_before_the_script_runs() {
    let (folder, editor) = prefab_project(&[("place.lua", PLACE)]);
    drop(editor);
    let root = folder.path().join("Project");
    for (name, value, needs) in [
        (
            "kit",
            "Assets/None.prefab",
            "a prefab's id or its Assets/ path",
        ),
        ("around", "nobody", "the id of an object in the scene"),
        (
            "picture",
            "Assets/none.png",
            "an asset's id or its Assets/ path",
        ),
        ("names", "x", r#"a JSON list such as ["a","b"]"#),
        ("big", "yes", "true or false"),
    ] {
        let error = open(&request(&root, false, &[(name, value)]))
            .err()
            .unwrap();
        assert_eq!(error.exit, 2);
        assert_eq!(error.message, format!("--arg {name} needs {needs}."));
    }
    let object = ComponentSession::open(root.join("Scene.scene.json")).unwrap();
    let object = object.scene().objects[0].id.clone();
    assert!(open(&request(&root, false, &[("around", &object)])).is_ok());
}

/// Opening a project, importing its assets, reading its scripts again and
/// drawing their names run none of them.
#[test]
fn opening_and_importing_run_no_script() {
    const TRIP: &str = r#"
return {
    name = "Trip",
    run = function(editor) editor.write_asset("tripped.txt", "ran", { overwrite = true }) end,
}
"#;
    let (folder, editor) = prefab_project(&[("trip.lua", TRIP)]);
    drop(editor);
    let root = folder.path().join("Project");
    fs::write(root.join("Assets/turn.lua"), "return {}").unwrap();
    let path = root.join("Scene.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
    editor
        .wait_for_assets(&AtomicBool::new(false))
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert!(root.join("Assets/turn.lua.rotmeta").is_file(), "imported");
    assert_eq!(editor.editor_scripts.names(), ["Trip"]);
    editor.reload_editor_scripts();
    editor.run_queued_editor_script();
    assert!(!root.join("Assets/tripped.txt").exists());
}

/// `--run` uses no import script, so a new file keeps the default settings.
/// That is said once, and only in a project with such a script.
#[test]
fn a_run_says_when_new_files_missed_the_import_scripts() {
    const RULES: &str = "return { name = 'Rules', import = function() error('ran') end }";
    let (folder, editor) = prefab_project(&[("place.lua", PLACE)]);
    drop(editor);
    let root = folder.path().join("Project");
    let warnings = || {
        let mut warnings = Vec::new();
        let cancel = Arc::new(AtomicBool::new(false));
        let records = root.join("no-records");
        LoadedScript::open(
            &request(&root, false, &[]),
            &records,
            &cancel,
            &mut |level, line| {
                if level == Level::Warning {
                    warnings.push(line.to_owned());
                }
            },
        )
        .unwrap_or_else(|error| panic!("{error:?}"));
        warnings
    };
    let expected = Text::ImportScriptsNotRun.plain();
    fs::write(root.join("Assets/one.lua"), "return {}").unwrap();
    assert!(!warnings().iter().any(|line| line == expected));
    assert!(root.join("Assets/one.lua.rotmeta").is_file());

    fs::write(root.join("Editor/rules.lua"), RULES).unwrap();
    assert!(
        !warnings().iter().any(|line| line == expected),
        "no new file"
    );
    fs::write(root.join("Assets/two.lua"), "return {}").unwrap();
    let said = warnings();
    assert_eq!(
        said.iter().filter(|line| *line == expected).count(),
        1,
        "{said:?}"
    );
    assert!(root.join("Assets/two.lua.rotmeta").is_file());
}
