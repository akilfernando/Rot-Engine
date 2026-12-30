use super::*;
use serde_json::{json, Value};
use std::{ffi::OsStr, process::Command, time::Duration};

fn play(executable: &Path, cwd: &Path, profile: &Path, args: &[&OsStr]) -> Value {
    let mut child = Command::new(executable);
    child.current_dir(cwd).arg("--headless").args(args);
    #[cfg(windows)]
    child.env("APPDATA", profile).env(
        "PATH",
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32"),
    );
    #[cfg(target_os = "linux")]
    child.env("XDG_DATA_HOME", profile);
    let output = child.output().expect("launch bundled player");
    assert!(
        output.status.success(),
        "{}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("read headless player report")
}

/// The real `rot-editor --build` binary builds the sample without a display,
/// and the built player runs it.
#[test]
#[ignore = "set ROT_BUILD_EDITOR to a rot-editor executable with rot-player beside it"]
fn command_line_build_runs_headless() {
    let editor = PathBuf::from(std::env::var_os("ROT_BUILD_EDITOR").expect("ROT_BUILD_EDITOR"))
        .canonicalize()
        .unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("Canopy Crossing");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    let output = scratch.path().join("Canopy Build");
    let built = Command::new(&editor)
        .args(["--build".as_ref(), project.as_os_str()])
        .args(["--out".as_ref(), output.as_os_str()])
        .arg("--json")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .output()
        .expect("run rot-editor --build");
    assert!(
        built.status.success(),
        "{}: {}",
        built.status,
        String::from_utf8_lossy(&built.stderr)
    );
    let report: Value = serde_json::from_slice(&built.stdout).expect("one JSON report");
    assert_eq!(
        report["destination"],
        output.canonicalize().unwrap().display().to_string()
    );
    assert_eq!(report["format"], "folder");
    assert_eq!(report["scenes"], 4);
    assert!(report["files"].as_u64().unwrap() > 4);
    assert!(report["largest"].as_array().unwrap().len() == 5);

    let cwd = scratch.path().join("Working Folder");
    let profile = cwd.join("Profile Data");
    fs::create_dir_all(&profile).unwrap();
    let title = play(
        &output.join(APPLICATION),
        &cwd,
        &profile,
        &["--ticks".as_ref(), "10".as_ref()],
    );
    assert_eq!(title["scene_id"], "canopy-title");

    let again = Command::new(&editor)
        .args(["--build".as_ref(), project.as_os_str()])
        .args(["--out".as_ref(), output.as_os_str()])
        .output()
        .unwrap();
    assert_eq!(again.status.code(), Some(4));
    assert!(again.stdout.is_empty());
}

#[test]
#[ignore = "set ROT_CANOPY_PLAYER to the native rot-player executable"]
fn relocated_canopy_build_persists_unlock() {
    let player = PathBuf::from(std::env::var_os("ROT_CANOPY_PLAYER").expect("ROT_CANOPY_PLAYER"))
        .canonicalize()
        .unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("Canopy Crossing");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    let cwd = scratch.path().join("Working Folder");
    fs::create_dir(&cwd).unwrap();
    let profile = cwd.join("Profile Data");
    fs::create_dir(&profile).unwrap();

    let case: Value =
        serde_json::from_slice(&fs::read(project.join("level-1.scene.play-check.json")).unwrap())
            .unwrap();
    let frames = case["frames"].as_array().unwrap();
    assert!(!frames.is_empty());
    let replay = cwd.join("Recorded Input.json");
    fs::write(&replay, serde_json::to_vec(frames).unwrap()).unwrap();

    let authoring = super::super::project_startup::ProjectDirectory::capture(&project).unwrap();
    authoring
        .observe()
        .unwrap()
        .set_player_window(PlayerWindow::default())
        .unwrap();
    let build = |output: &Path| {
        let title = project.join("title.scene.json");
        let session = ComponentSession::open(&title).unwrap();
        let (assets, issues) = AssetStore::open_project(&project).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let observation = authoring.observe();
        let mut ui = BuildUi::default();
        ui.open(&title, &session.scene().id, observation);
        if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
            ui.startup = Some(StartupSelection::Ready(
                result.recv_timeout(Duration::from_secs(30)).unwrap(),
            ));
        }
        ui.capture_project_request(&session, Some(&assets))
            .unwrap()
            .publish(output, &player, &AtomicBool::new(false))
            .unwrap();
    };

    let finish_course = |package: &Path, ticks: usize| {
        let root = rot_app::ResourceRoot::new(package).unwrap();
        let catalog = SceneCatalog::load(&root, "canopy-title").unwrap().unwrap();
        assert_eq!(catalog.scenes.len(), 4);
        let level = catalog
            .scenes
            .iter()
            .find(|entry| entry.file == "level-1.scene.json")
            .unwrap();
        let descriptor = package.join(&level.manifest);
        let result = play(
            &package.join(APPLICATION),
            &cwd,
            &profile,
            &[
                "--creation".as_ref(),
                descriptor.as_os_str(),
                "--ticks".as_ref(),
                ticks.to_string().as_ref(),
                "--input-frames".as_ref(),
                replay.as_os_str(),
            ],
        );
        assert_eq!(result["scene_id"], "canopy-crossing");
        let complete = result["runtime_scene"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["id"] == "complete-canvas")
            .unwrap();
        assert_eq!(complete["enabled"], true);
    };
    let old = scratch.path().join("Original Build");
    build(&old);
    finish_course(&old, frames.len());

    let authored: Value =
        serde_json::from_slice(&fs::read(sample.join(".rot-project.json")).unwrap()).unwrap();
    let id = authored["game_identity"]["id"].as_str().unwrap();
    let raw = format!("rot/{id}");
    let folder = rot_support::save_data::game_directory_name(&raw);
    let save = profile.join(&folder).join("saves/default.json");
    let read_save = || -> Value { serde_json::from_slice(&fs::read(&save).unwrap()).unwrap() };
    let state = read_save();
    assert_eq!(state["data"]["highest_unlocked"].as_f64(), Some(2.0));
    assert!(
        state["data"]["best_times"]["level-1.scene.json"]
            .as_f64()
            .unwrap()
            > 0.0
    );

    let configured = PlayerWindow {
        title: Some("Canopy At Dusk".into()),
        product_version: Some("2.3.0".into()),
        icon: Some("Assets/Heart Strip.png".into()),
        initial_size: Some(rot_app::creation::PlayerWindowSize {
            width: 800,
            height: 620,
        }),
        mode: Some(rot_app::creation::PlayerWindowMode::Windowed),
        quality: Some(rot_app::creation::PlayerQuality::Medium),
        ..Default::default()
    };
    authoring
        .observe()
        .unwrap()
        .set_player_window(configured.clone())
        .unwrap();
    let icon = fs::read(project.join(configured.icon.as_ref().unwrap())).unwrap();
    let output = scratch.path().join("Configured Build");
    build(&output);
    fs::remove_dir_all(&project).unwrap();
    let package = scratch.path().join("Relocated Canopy");
    fs::rename(output, &package).unwrap();
    let root = rot_app::ResourceRoot::new(&package).unwrap();
    let catalog = SceneCatalog::load(&root, "canopy-title").unwrap().unwrap();
    let packaged = PlayerWindow {
        icon: Some(rot_app::creation::PACKAGED_PLAYER_ICON.into()),
        ..configured
    };
    for entry in &catalog.scenes {
        let directory = package.join(&entry.manifest);
        let resources = rot_app::ResourceRoot::new(directory.parent().unwrap()).unwrap();
        let descriptor = CreationManifest::load(&resources).unwrap();
        assert_eq!(descriptor.player, packaged);
        assert_eq!(
            descriptor.player.read_icon(&resources).unwrap().unwrap().0,
            icon
        );
        assert_eq!(descriptor.game_name.as_deref(), Some(raw.as_str()));
        assert_eq!(descriptor.save_game_name(), folder);
        assert_eq!(
            descriptor.meshes.contains_key("canopy-grass-lod"),
            entry.scene_id == "canopy-crossing",
        );
    }
    let title = play(
        &package.join(APPLICATION),
        &cwd,
        &profile,
        &["--ticks".as_ref(), "1".as_ref()],
    );
    assert_eq!(title["scene_id"], "canopy-title");
    assert_eq!(title["player_window"]["title"], "Canopy At Dusk");
    assert_eq!(title["player_window"]["product_version"], "2.3.0");
    assert_eq!(title["player_window"]["quality"], "medium");
    assert_eq!(read_save(), state);

    // A slower finish in a new process must keep the record loaded from disk.
    let mut slower = vec![json!({}); 60];
    slower.extend_from_slice(frames);
    fs::write(&replay, serde_json::to_vec(&slower).unwrap()).unwrap();
    finish_course(&package, slower.len());
    assert_eq!(read_save(), state);
}
