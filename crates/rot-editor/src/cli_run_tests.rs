//! `rot-editor --run` in-process, and once through the built binary.
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::collections::BTreeMap;
use std::fs;

/// Edits the scene, writes a file and prints.
const TIDY: &str = r#"
return {
    name = "Tidy",
    arguments = { prefix = "Crate", count = { 1, min = 1, max = 3 }, offset = { 0, 0, 0 } },
    run = function(editor, args)
        local objects = editor.call("scene_inspect").objects
        print("objects", #objects)
        for index = 1, args.count do
            editor.call("scene_rename", {
                object_id = objects[index].id, name = args.prefix .. " " .. index,
            })
        end
        editor.write_asset("Data/names.txt", args.prefix)
    end,
}
"#;

/// Edits, saves a prefab and writes a file, then stops.
const HALF_WAY: &str = r#"
return {
    name = "Half Way",
    run = function(editor)
        local objects = editor.call("scene_inspect").objects
        editor.call("scene_rename", { object_id = objects[1].id, name = "Half" })
        editor.call("scene_prefab", {
            action = "save", object_id = objects[1].id, source = "Assets/Made/Half.prefab",
        })
        editor.write_asset("Made/half.txt", "half")
        error("stopped on purpose")
    end,
}
"#;

const SELECTION: &str = r#"
return { name = "Selection", run = function(editor) print(#editor.selection()) end }
"#;

const SELECT_FIRST: &str = r#"
return {
    name = "Select First",
    run = function(editor)
        editor.select({ editor.call("scene_inspect").objects[1].id })
        print("selected", #editor.selection())
    end,
}
"#;

const LOOP: &str = r#"
return { name = "Loop", run = function() while true do end end }
"#;

const PANEL_ONLY: &str = r#"
return {
    name = "Only A Panel",
    panel = { buttons = { "Go" } },
    run = function() end,
}
"#;

const TRIP_NAME: &str = "aaa_trip.lua";
/// Leaves a mark if anything ever runs it.
const TRIP: &str = r#"
return {
    name = "Trip",
    run = function(editor)
        editor.write_asset("tripped.txt", "ran", { overwrite = true })
    end,
}
"#;

struct Fixture {
    _folder: tempfile::TempDir,
    project: PathBuf,
    records: PathBuf,
}

fn fixture() -> Fixture {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("script-run-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let project = folder.path().join("Game");
    let records = folder.path().join("records");
    fs::create_dir_all(project.join("Editor")).unwrap();
    fs::create_dir(project.join("Assets")).unwrap();
    for (file, text) in [
        ("tidy.lua", TIDY),
        ("half_way.lua", HALF_WAY),
        ("selection.lua", SELECTION),
        ("select_first.lua", SELECT_FIRST),
        ("loop.lua", LOOP),
        ("only_panel.lua", PANEL_ONLY),
        ("broken.lua", "return {"),
        (TRIP_NAME, TRIP),
    ] {
        fs::write(project.join("Editor").join(file), text).unwrap();
    }
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(project.join("scene.json")).unwrap();
    scene.save_new(project.join("other.scene.json")).unwrap();
    Fixture {
        _folder: folder,
        project,
        records,
    }
}

/// The empty lock files every command that opens a project leaves beside
/// what it guards.
pub(crate) fn is_lock(path: &Path) -> bool {
    let lock = path.to_string_lossy();
    (lock.ends_with(".rot-lock") || lock.ends_with(".rot-assets.lock"))
        && path.metadata().is_ok_and(|file| file.len() == 0)
}

/// Every file of the project with its bytes, and every folder.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if is_lock(&path) {
                continue;
            }
            let bytes = path.is_file().then(|| fs::read(&path).unwrap());
            if bytes.is_none() {
                pending.push(path.clone());
            }
            found.insert(path.strip_prefix(root).unwrap().to_owned(), bytes);
        }
    }
    found
}

/// The files an import may add to any project it loads are not a script's.
fn first_load(fixture: &Fixture) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let (code, _, err) = run_in(fixture, &["--script", "select_first"]);
    assert_eq!(code, 0, "{err}");
    tree(&fixture.project)
}

fn run_in(fixture: &Fixture, rest: &[&str]) -> (u8, String, String) {
    run_cancelled(fixture, rest, false)
}

fn run_cancelled(fixture: &Fixture, rest: &[&str], cancel: bool) -> (u8, String, String) {
    let mut args = vec!["--run".to_owned(), fixture.project.display().to_string()];
    args.extend(rest.iter().map(|arg| (*arg).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let cancel = Arc::new(AtomicBool::new(cancel));
    let code = run_with(&args, &cancel, &fixture.records, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn names(fixture: &Fixture, scene: &str) -> Vec<String> {
    let session = ComponentSession::open(fixture.project.join(scene)).unwrap();
    let objects = &session.scene().objects;
    objects.iter().map(|object| object.name.clone()).collect()
}

fn one_object(out: &str) -> serde_json::Value {
    assert_eq!(out.lines().count(), 1, "{out}");
    serde_json::from_str(out).unwrap()
}

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn run_arguments_parse_the_documented_forms() {
    assert!(requested(&args("--json --run p")));
    assert!(!requested(&args("--build p")));
    let parsed = parse(&args(
        "--run game --script tidy --scene a.scene.json --arg a=1 --arg b=x=y --arg c= --save --json",
    ))
    .unwrap();
    assert!(parsed.json);
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    assert_eq!(
        parsed.request,
        ScriptRequest {
            project: "game".into(),
            script: "tidy".into(),
            scene: Some("a.scene.json".into()),
            arguments: vec![pair("a", "1"), pair("b", "x=y"), pair("c", "")],
            save: true,
        }
    );
    let error = |line: &str| parse(&args(line)).unwrap_err();
    assert_eq!(error("--run"), "--run needs a value");
    assert_eq!(error("--run p"), "--script is required");
    assert_eq!(error("--script s"), "--run needs a project folder");
    assert_eq!(error("--run p --script s --arg a"), "--arg needs KEY=VALUE");
    assert_eq!(
        error("--run p --script s --arg =1"),
        "--arg needs KEY=VALUE"
    );
    assert_eq!(
        error("--run p --script s --arg a=1 --arg a=2"),
        "--arg a is repeated"
    );
    assert_eq!(
        error("--run p --script s --save --save"),
        "--save is repeated"
    );
    assert_eq!(
        error("--run p --script s --out x"),
        "unknown argument: --out"
    );
    assert_eq!(
        error("--run p --script ../s.lua"),
        "--script names a file in the project's Editor folder, not a path: ../s.lua"
    );
    assert_eq!(
        error("--run p --script s --scene a/b.json"),
        "--scene names a file in the project folder, not a path: a/b.json"
    );
}

#[test]
fn a_run_without_save_lists_its_changes_and_leaves_every_file() {
    let fixture = fixture();
    let before = first_load(&fixture);
    let (code, out, err) = run_in(&fixture, &["--script", "tidy.lua", "--arg", "count=2"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("objects"), "{err}");
    assert_eq!(
        out,
        "Ran Editor/tidy.lua (Tidy) on scene.json\n  \
         Scene    2 objects changed\n  \
         Wrote    Assets/Data/names.txt\n\
         Nothing was saved. Add --save to keep these changes.\n"
    );
    assert_eq!(tree(&fixture.project), before);
}

#[test]
fn a_saved_run_keeps_the_scene_and_its_files() {
    let fixture = fixture();
    let before = first_load(&fixture);
    let line = [
        "--script",
        "tidy",
        "--arg",
        "prefix=Box",
        "--scene",
        "other.scene.json",
        "--save",
        "--json",
    ];
    let (code, out, err) = run_in(&fixture, &line);
    assert_eq!(code, 0, "{err}");
    let mut report = one_object(&out);
    assert!(report["seconds"].is_number());
    report.as_object_mut().unwrap().remove("seconds");
    let log = report["log"].take();
    assert_eq!(log.as_array().unwrap().len(), 1, "{log}");
    assert_eq!(
        report,
        json!({
            "script": "Editor/tidy.lua", "name": "Tidy", "scene": "other.scene.json",
            "saved": true, "scene_changed": true, "log": null,
            "objects": {"added": 0, "removed": 0, "changed": 1},
            "files": {
                "written": ["Assets/Data/names.txt"], "created": [], "copied": [],
                "moved": [], "deleted": [], "prefabs": [],
            },
        })
    );
    assert_eq!(names(&fixture, "other.scene.json")[0], "Box 1");
    let mut after = tree(&fixture.project);
    assert_eq!(
        after.remove(Path::new("Assets/Data/names.txt")),
        Some(Some(b"Box".to_vec()))
    );
    after.remove(Path::new("Assets/Data"));
    let scene = PathBuf::from("other.scene.json");
    assert_ne!(after[&scene], before[&scene]);
    after.insert(scene.clone(), before[&scene].clone());
    // Nothing else: the other scene, the settings and the scripts stay.
    assert_eq!(after, before);
}

#[test]
fn a_script_that_fails_half_way_leaves_every_file_even_with_save() {
    let fixture = fixture();
    let before = first_load(&fixture);
    for save in [
        &["--script", "half_way", "--json"][..],
        &["--script", "half_way", "--json", "--save"],
    ] {
        let (code, out, err) = run_in(&fixture, save);
        assert_eq!(code, 1, "{err}");
        let error = one_object(&out)["error"].take();
        assert_eq!(error["code"], "script_failed");
        assert_eq!(error["exit"], 1);
        assert!(
            err.contains("Half Way stopped and changed nothing."),
            "{err}"
        );
        assert!(err.contains("stopped on purpose"), "{err}");
        assert_eq!(tree(&fixture.project), before);
    }
    // A script that never ends stops at the limit Tools uses.
    let (code, _, err) = run_in(&fixture, &["--script", "loop", "--save"]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(tree(&fixture.project), before);
}

#[test]
fn a_script_has_no_selection_until_it_selects() {
    let fixture = fixture();
    let (code, _, err) = run_in(&fixture, &["--script", "selection"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("editor.selection: there is no selection"),
        "{err}"
    );
    let (code, out, err) = run_in(&fixture, &["--script", "select_first"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("selected"), "{err}");
    assert!(
        out.ends_with("  Scene    no change\nNothing changed.\n"),
        "{out}"
    );
}

#[test]
fn wrong_names_and_values_exit_2_and_name_the_choices() {
    let fixture = fixture();
    let before = tree(&fixture.project);
    let bad = |rest: &[&str], expected: &str| {
        let (code, out, err) = run_in(&fixture, rest);
        assert_eq!(code, 2, "{rest:?} {err}");
        assert!(err.contains(expected), "{rest:?} {err}");
        assert!(out.is_empty(), "{out}");
    };
    bad(&["--bogus"], "unknown argument: --bogus");
    bad(
        &["--script", "tydi"],
        "There is no script tydi. Editor/ has: aaa_trip.lua, broken.lua,",
    );
    bad(&["--script", "only_panel"], "Editor/only_panel.lua");
    let tidy = |given| ["--script", "tidy", "--arg", given];
    bad(&tidy("size=2"), "--arg size: the script takes ");
    bad(&tidy("count=two"), "--arg count needs a number.");
    bad(&tidy("count=9"), "count needs");
    bad(
        &tidy("offset=1,2"),
        "--arg offset needs three numbers such as 1,0,2.5.",
    );
    assert_eq!(tree(&fixture.project), before);
}

#[test]
fn an_unreadable_project_scene_or_script_exits_3() {
    let fixture = fixture();
    let (code, out, _) = run_in(&fixture, &["--script", "broken", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(one_object(&out)["error"]["code"], "script_unreadable");
    let (code, out, _) = run_in(
        &fixture,
        &["--script", "tidy", "--scene", "no.json", "--json"],
    );
    assert_eq!(code, 3);
    assert_eq!(one_object(&out)["error"]["code"], "project_unavailable");
    let mut gone = args("--script tidy --run");
    gone.push(fixture.project.join("gone").display().to_string());
    let cancel = Arc::new(AtomicBool::new(false));
    let mut sink = Vec::new();
    let code = run_with(&gone, &cancel, &fixture.records, &mut Vec::new(), &mut sink);
    assert_eq!(code, 3, "{}", String::from_utf8_lossy(&sink));
}

#[test]
fn an_interrupted_run_keeps_nothing() {
    let fixture = fixture();
    let before = first_load(&fixture);
    let (code, _, err) = run_cancelled(&fixture, &["--script", "tidy", "--save"], true);
    assert_eq!(code, 130, "{err}");
    assert_eq!(tree(&fixture.project), before);
}

/// Records, as a listening editor does, that this process has `project` open.
#[cfg(target_os = "linux")]
fn open_in_an_editor(fixture: &Fixture) -> crate::bridge::Bridge {
    crate::bridge::Bridge::start_discoverable(
        eframe::egui::Context::default(),
        "i".into(),
        "g".into(),
        &fixture.records,
        Some(&fixture.project.join("scene.json")),
        None,
    )
    .unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn an_open_project_refuses_save_and_prefabs_but_not_a_look() {
    let fixture = fixture();
    let before = first_load(&fixture);
    let _bridge = open_in_an_editor(&fixture);
    let (code, out, err) = run_in(&fixture, &["--script", "tidy", "--save", "--json"]);
    assert_eq!(code, 4, "{err}");
    assert_eq!(one_object(&out)["error"]["code"], "project_open");
    assert!(err.contains(&std::process::id().to_string()), "{err}");
    let (code, _, err) = run_in(&fixture, &["--script", "tidy"]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = run_in(&fixture, &["--script", "half_way"]);
    assert_eq!(code, 1);
    assert!(err.contains("prefabs can't change while"), "{err}");
    assert_eq!(tree(&fixture.project), before);
}

/// Building and testing a project never run its scripts, and neither does
/// running another script of the project.
#[test]
fn no_other_command_runs_a_script() {
    let fixture = fixture();
    let mark = fixture.project.join("Assets/tripped.txt");
    // A new file is imported without asking `import`.
    fs::write(
        fixture.project.join("Editor/tidy.lua"),
        TIDY.replacen(
            "return {",
            "return { import = function(asset) asset.refuse('imported') end,
                build = { before = function(build) build.stop('built') end },",
            1,
        ),
    )
    .unwrap();
    fs::write(fixture.project.join("Assets/new.lua"), "return {}").unwrap();
    let (code, _, err) = run_in(&fixture, &["--script", "tidy", "--save"]);
    assert_eq!(code, 0, "{err}");
    assert!(!mark.exists());
    assert!(fixture.project.join("Assets/new.lua.rotmeta").is_file());
    let suite = crate::scene_editor::play_check_suite::run_project(
        &fixture.project,
        None,
        Some(fixture._folder.path()),
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    );
    assert!(suite.is_ok());
    assert!(!mark.exists());
    // The mark does appear when a person's command names the script.
    let (code, _, err) = run_in(&fixture, &["--script", TRIP_NAME, "--save"]);
    assert_eq!(code, 0, "{err}");
    assert!(mark.exists());
}

/// `--test` imports into a copy, where a refusal would be a warning.
#[test]
fn a_play_check_run_asks_no_import_script() {
    let project = crate::scene_editor::play_check_suite::tests::three_scenes();
    fs::create_dir_all(project.root.join("Editor")).unwrap();
    fs::write(
        project.root.join("Editor/rules.lua"),
        "return { name = 'Rules', import = function(asset) asset.refuse('asked') end }",
    )
    .unwrap();
    fs::create_dir_all(project.root.join("Assets")).unwrap();
    fs::write(project.root.join("Assets/new.lua"), "return {}").unwrap();
    let scratch = crate::scene_editor::play_check_suite::tests::scratch();
    let suite = crate::scene_editor::play_check_suite::run_project(
        &project.root,
        None,
        Some(scratch.path()),
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert!(!suite.scenes.is_empty());
    assert_eq!(suite.warnings, Vec::<String>::new());
}

/// Runs the built binary with no display. Build it first:
/// `cargo build -p rot-editor`, then
/// `cargo test -p rot-editor real_binary_runs -- --ignored`.
#[test]
#[ignore = "runs target/<profile>/rot-editor; build it first"]
fn real_binary_runs_a_script_with_each_exit_code() {
    let exe = std::env::current_exe().unwrap();
    let exe = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join(format!("rot-editor{}", std::env::consts::EXE_SUFFIX));
    assert!(exe.is_file(), "build {} first", exe.display());
    let fixture = fixture();
    let runtime = fixture._folder.path().join("runtime");
    fs::create_dir(&runtime).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let run = |rest: &[&str]| {
        let output = std::process::Command::new(&exe)
            .arg("--run")
            .arg(&fixture.project)
            .args(rest)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("XDG_RUNTIME_DIR", &runtime)
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (code, _, err) = run(&["--script", "select_first"]);
    assert_eq!(code, Some(0), "{err}");
    let before = tree(&fixture.project);
    let (code, out, err) = run(&["--script", "tidy"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Nothing was saved."), "{out}");
    let (code, out, err) = run(&["--script", "half_way", "--save", "--json"]);
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(one_object(&out)["error"]["code"], "script_failed");
    assert_eq!(run(&["--script", "absent"]).0, Some(2));
    assert_eq!(run(&["--script", "broken"]).0, Some(3));
    #[cfg(target_os = "linux")]
    {
        // The binary looks in its own runtime folder.
        let open = Fixture {
            _folder: tempfile::tempdir().unwrap(),
            project: fixture.project.clone(),
            records: runtime.join("rot"),
        };
        let mut bridge = open_in_an_editor(&open);
        let (code, out, err) = run(&["--script", "tidy", "--save", "--json"]);
        assert_eq!(code, Some(4), "{err}");
        assert_eq!(one_object(&out)["error"]["code"], "project_open");
        bridge.disconnect();
        while !bridge.poll_retired() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    assert_eq!(tree(&fixture.project), before);
    let (code, out, err) = run(&["--script", "tidy", "--save", "--json"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(one_object(&out)["saved"], true);
    assert_eq!(names(&fixture, "scene.json")[0], "Crate 1");
}
