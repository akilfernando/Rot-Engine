//! A project with no Startup Scene builds its one scene whatever the file is
//! called, and the build's startup check runs it with its Game Variables.
use super::cli_build_test::{headless, player_fixture, small_project, tree};
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ScriptSourceKind};
use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session};

/// A start script that insists on the project's default for `lives`.
fn start_script(variable: &str) -> String {
    format!(
        r#"return {{
    on_start = function(_, _, host)
        local lives = host.vars.get("{variable}")
        assert(lives == 3, "lives should be 3")
        host.log(string.format("Started with %d lives", lives))
    end,
}}
"#
    )
}

fn demo(id: &str) -> ComponentScene {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.id = id.into();
    scene
}

/// A project whose only scene, `file`, runs `script` and whose Game Variable
/// `lives` is 3. It has no Startup Scene and no Scenes in Build.
fn lives_project(scratch: &Path, file: &str, script: &str) -> PathBuf {
    let project = scratch.join("Lives");
    fs::create_dir_all(project.join("Assets")).unwrap();
    fs::write(project.join("Assets/start.lua"), script).unwrap();
    let mut assets = AssetStore::open(&project).unwrap();
    assets.import("start", "Assets/start.lua").unwrap();
    let mut scene = demo("level");
    let object = &mut scene.objects[0];
    let binding = BehaviorBinding {
        target: BindingTarget::Object(object.id.clone()),
        source_id: "start".into(),
        enabled: true,
        properties: Default::default(),
        state_defaults: Default::default(),
        commands: Default::default(),
    };
    object.components.push(ComponentInstance {
        id: "start-script".into(),
        enabled: true,
        kind: Component::Script {
            source_kind: Some(ScriptSourceKind::Asset),
            binding,
            movement: Default::default(),
        },
    });
    scene.save_new(project.join(file)).unwrap();
    fs::write(
        project.join(".rot-project.json"),
        br#"{"game_identity":{"legacy_name":"Lives"},"variables":[{"name":"lives","type":"number","default":3}]}"#,
    )
    .unwrap();
    project
}

/// `small_project` with its scene under another name, or none.
fn renamed_project(scratch: &Path, file: Option<&str>) -> PathBuf {
    let project = small_project(scratch);
    let scene = project.join("scene.json");
    match file {
        Some(file) => fs::rename(scene, project.join(file)).unwrap(),
        None => fs::remove_file(scene).unwrap(),
    }
    project
}

/// An asset the project has not imported: importing it would write files.
fn add_new_asset(project: &Path) {
    fs::write(
        project.join("Assets/Triangle.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
}

/// The project's files without the locks that opening a scene leaves.
fn authored(project: &Path) -> BTreeMap<PathBuf, (Vec<u8>, bool)> {
    let mut files = tree(project);
    files.retain(|path, _| path.extension().is_none_or(|end| end != "rot-lock"));
    files
}

/// The build stops with exit code 3, having written nothing of its own.
fn refused(project: &Path, scratch: &Path) -> String {
    let player = player_fixture(scratch);
    let before = authored(project);
    let destination = scratch.join("Refused");
    let error = headless(project, &destination, false, &player).unwrap_err();
    assert_eq!((error.code, error.exit), ("project_unavailable", 3));
    assert!(!destination.exists());
    assert!(authored(project) == before, "the project was written to");
    error.message
}

#[test]
fn a_sole_scene_with_its_own_name_builds_without_a_startup_scene() {
    let scratch = tempfile::tempdir().unwrap();
    let project = renamed_project(scratch.path(), Some("level.scene.json"));
    // Neither a folder nor a link with a scene's name is a scene to build.
    fs::create_dir(project.join("old.scene.json")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        project.join("level.scene.json"),
        project.join("linked.scene.json"),
    )
    .unwrap();
    let player = player_fixture(scratch.path());
    let destination = scratch.path().join("Out");
    let built = headless(&project, &destination, false, &player).unwrap();
    assert_eq!(built.scenes, 1);
    assert_eq!(built.left_out, Vec::<String>::new());
    let scene = ComponentScene::open(project.join("level.scene.json")).unwrap();
    assert_eq!(*super::tests::built_scene(&destination), scene);
}

#[test]
fn the_startup_check_gives_scripts_the_projects_game_variables() {
    let scratch = tempfile::tempdir().unwrap();
    let project = lives_project(scratch.path(), "scene.json", &start_script("lives"));
    let player = player_fixture(scratch.path());
    let destination = scratch.path().join("Out");
    headless(&project, &destination, false, &player).unwrap();
    let resources = rot_app::ResourceRoot::new(&destination).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    assert_eq!(manifest.game_variables.len(), 1);
}

/// The Build dialog opened over the scene at `path`, its settings read.
fn build_dialog(project: &Path, path: &Path, session: &ComponentSession) -> BuildUi {
    let mut ui = BuildUi::default();
    let observed = super::super::project_startup::ProjectDirectory::capture(project)
        .unwrap()
        .observe();
    ui.open(path, &session.scene().id, observed);
    if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
        let ready = result.recv().unwrap();
        ui.startup = Some(StartupSelection::Ready(ready));
    }
    ui
}

#[test]
fn the_dialog_and_the_command_line_build_a_renamed_scene_alike() {
    let scratch = tempfile::tempdir().unwrap();
    let project = lives_project(scratch.path(), "level.scene.json", &start_script("lives"));
    let player = player_fixture(scratch.path());
    let path = project.join("level.scene.json");
    let session = ComponentSession::open(&path).unwrap();
    let (assets, issues) = AssetStore::open_project(&project).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let ui = build_dialog(&project, &path, &session);
    let dialog = scratch.path().join("Dialog");
    ui.capture_project_request(&session, Some(&assets))
        .unwrap()
        .publish(&dialog, &player, &AtomicBool::new(false))
        .unwrap();
    let command_line = scratch.path().join("Command Line");
    headless(&project, &command_line, false, &player).unwrap();
    assert!(tree(&dialog) == tree(&command_line), "the builds differ");
}

/// Build and Run with Development Build on starts the new game's own player
/// in its own folder, beside a manifest that says so. The player here is a
/// stand-in that writes its folder and that manifest to a fixed place, so a
/// start in the wrong folder is reported too; no window opens.
#[cfg(target_os = "linux")]
#[test]
fn development_build_and_run_starts_the_built_game() {
    let scratch = tempfile::tempdir().unwrap();
    let project = lives_project(scratch.path(), "level.scene.json", &start_script("lives"));
    let player = player_fixture(scratch.path());
    let started = scratch.path().join("started");
    let report = started.display();
    let script = format!(
        "#!/bin/sh\n{{ pwd -P; cat app.json; }} >'{report}.tmp' 2>&1\nmv '{report}.tmp' '{report}'\n"
    );
    fs::write(&player, script).unwrap();
    let path = project.join("level.scene.json");
    let session = ComponentSession::open(&path).unwrap();
    let (assets, _) = AssetStore::open_project(&project).unwrap();
    let mut ui = build_dialog(&project, &path, &session);
    ui.development = true;
    ui.test_player = Some(player);
    let game = scratch.path().join("Game");
    let submitted = Submitted {
        run: true,
        scripts: Vec::new(),
        unread: Vec::new(),
    };
    let worker = ui.start(
        &egui::Context::default(),
        &session,
        Some(&assets),
        game.clone(),
        submitted,
        false,
    );
    ui.worker = Some(worker.unwrap());
    while ui.outcome.is_none() {
        ui.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    // A process another test starts at that moment can hold the copied file
    // open for an instant, and Linux then refuses to run it.
    let mut tries = 0;
    while let Some(BuildOutcome::LaunchFailed(failure)) = &ui.outcome {
        let busy = failure.diagnostic.contains("os error 26");
        assert!(busy && tries < 1000, "after {tries} tries: {failure:?}");
        tries += 1;
        std::thread::sleep(Duration::from_millis(1));
        let folder = &ui.folder.as_ref().unwrap().directory;
        ui.outcome = Some(BuildUi::launch(folder, &game.join(APPLICATION)));
    }
    assert!(matches!(ui.outcome, Some(BuildOutcome::Launched)));
    while !started.exists() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let report = fs::read_to_string(started).unwrap();
    let (folder, manifest) = report.split_once('\n').unwrap();
    assert_eq!(
        Path::new(folder),
        game.canonicalize().unwrap(),
        "the built game did not start in its own folder"
    );
    let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
    assert_eq!(manifest["development"], true);
    assert_eq!(manifest["game_variables"][0]["name"], "lives");
}

#[test]
fn a_failing_start_script_leaves_nothing_at_the_destination() {
    for (script, expected) in [
        (
            start_script("livse"),
            r#"Game Variable "livse" does not exist"#,
        ),
        (
            start_script("lives").replace("== 3", "== 4"),
            "lives should be 3",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let project = lives_project(scratch.path(), "level.scene.json", &script);
        let player = player_fixture(scratch.path());
        let releases = scratch.path().join("Releases");
        fs::create_dir(&releases).unwrap();
        let error = headless(&project, &releases.join("Game"), false, &player).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
        assert!(
            error.message.contains("Assets/start.lua:"),
            "{}",
            error.message
        );
        assert!(!error.message.contains("file-lua"), "{}", error.message);
        assert_eq!(fs::read_dir(&releases).unwrap().count(), 0);
    }
}

#[test]
fn a_project_without_a_scene_is_told_to_save_one_and_keeps_its_files() {
    let scratch = tempfile::tempdir().unwrap();
    let project = renamed_project(scratch.path(), None);
    fs::create_dir(project.join("old.scene.json")).unwrap();
    add_new_asset(&project);
    let message = refused(&project, scratch.path());
    assert!(message.contains(Text::BuildSceneNone.plain()), "{message}");
}

#[test]
fn several_scenes_and_no_startup_scene_are_named_and_nothing_is_written() {
    let scratch = tempfile::tempdir().unwrap();
    let project = renamed_project(scratch.path(), Some("Room 1.scene.json"));
    for n in 2..=7 {
        demo(&format!("room-{n}"))
            .save_new(project.join(format!("Room {n}.scene.json")))
            .unwrap();
    }
    add_new_asset(&project);
    let message = refused(&project, scratch.path());
    let named = "Room 1.scene.json, Room 2.scene.json, Room 3.scene.json, \
                 Room 4.scene.json, Room 5.scene.json and 2 more.";
    assert!(message.contains(named), "{message}");
    assert!(
        message.contains("Project Settings → Build → Scenes in Build"),
        "{message}"
    );
}

/// A scene that cannot be read still counts: building the other one in its
/// place would be a guess.
#[test]
fn a_broken_scene_is_reported_and_never_passed_over() {
    let scratch = tempfile::tempdir().unwrap();
    let project = renamed_project(scratch.path(), Some("level.scene.json"));
    fs::write(project.join("level.scene.json"), b"{ \"broken\": ").unwrap();
    let message = refused(&project, scratch.path());
    assert!(message.contains("level.scene.json"), "{message}");

    demo("other")
        .save_new(project.join("other.scene.json"))
        .unwrap();
    let message = refused(&project, scratch.path());
    assert!(
        message.contains("level.scene.json, other.scene.json."),
        "{message}"
    );

    fs::write(project.join("scene.json"), b"{ \"broken\": ").unwrap();
    let message = refused(&project, scratch.path());
    assert!(message.contains("scene.json: "), "{message}");
    assert!(!message.contains("other.scene.json"), "{message}");
}

#[test]
fn scene_json_wins_over_other_scenes_and_a_startup_scene_wins_over_it() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    demo("other")
        .save_new(project.join("other.scene.json"))
        .unwrap();
    let player = player_fixture(scratch.path());
    let first = scratch.path().join("First");
    let built = headless(&project, &first, false, &player).unwrap();
    assert_eq!(built.left_out, ["other.scene.json"]);
    let scene = ComponentScene::open(project.join("scene.json")).unwrap();
    assert_eq!(*super::tests::built_scene(&first), scene);

    fs::write(
        project.join(".rot-project.json"),
        br#"{"game_identity":{"legacy_name":"Small Game"},"startup_scene":{"file":"other.scene.json","scene_id":"other"}}"#,
    )
    .unwrap();
    let second = scratch.path().join("Second");
    let built = headless(&project, &second, false, &player).unwrap();
    assert_eq!(built.left_out, ["scene.json"]);
    assert_eq!(super::tests::built_scene(&second).id, "other");
}

/// The real editor builds the project, and the real player starts the moved
/// folder and the unpacked Development archive with the project gone.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "set ROT_BUILD_EDITOR to a rot-editor executable with rot-player beside it"]
fn moved_linux_builds_start_with_their_game_variables() {
    use std::process::Command;
    let editor = PathBuf::from(std::env::var_os("ROT_BUILD_EDITOR").expect("ROT_BUILD_EDITOR"))
        .canonicalize()
        .unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let project = lives_project(scratch.path(), "level.scene.json", &start_script("lives"));
    let build = |out: &Path, options: &[&str]| {
        let built = Command::new(&editor)
            .args(["--build".as_ref(), project.as_os_str()])
            .args(["--out".as_ref(), out.as_os_str()])
            .args(options)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{}: {stderr}", built.status);
    };
    let folder = scratch.path().join("Folder");
    let archive = scratch.path().join("lives-dev.tar.gz");
    build(&folder, &[]);
    build(&archive, &["--format", "archive", "--development"]);
    fs::remove_dir_all(&project).unwrap();

    let elsewhere = scratch.path().join("Elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("Moved");
    fs::rename(&folder, &moved).unwrap();
    let file = fs::File::open(&archive).unwrap();
    tar::Archive::new(flate2::read::GzDecoder::new(file))
        .unpack(&elsewhere)
        .unwrap();
    fs::remove_file(&archive).unwrap();

    for (game, development) in [(moved, false), (elsewhere.join("lives-dev"), true)] {
        let resources = rot_app::ResourceRoot::new(&game).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        assert_eq!(manifest.development, development);
        let run = Command::new(game.join(APPLICATION))
            .args(["--headless", "--ticks", "1"])
            .current_dir(scratch.path())
            .env("XDG_DATA_HOME", scratch.path().join("Profile"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{}: {stderr}", run.status);
        assert!(stderr.contains("Started with 3 lives"), "{stderr}");
        let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(report["scene_id"], "level");
    }
}
