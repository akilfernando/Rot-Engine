use super::*;
use serde_json::{json, Value};
use std::{ffi::OsStr, process::Command, time::Duration};

fn copy_directory(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination = target.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if entry.file_name() != ".rot-cache" {
                copy_directory(&entry.path(), &destination)?;
            }
        } else if kind.is_file() {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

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

#[test]
#[ignore = "set ROT_CANOPY_PLAYER to the native rot-player executable"]
fn relocated_canopy_build_persists_unlock() {
    let player = PathBuf::from(std::env::var_os("ROT_CANOPY_PLAYER").expect("ROT_CANOPY_PLAYER"))
        .canonicalize()
        .unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("Canopy Crossing");
    copy_directory(&sample, &project).unwrap();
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

    let output = scratch.path().join("Original Build");
    {
        let title = project.join("title.scene.json");
        let session = ComponentSession::open(&title).unwrap();
        let (assets, issues) = AssetStore::open_project(&project).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let observation = super::super::project_startup::ProjectDirectory::capture(&project)
            .unwrap()
            .observe();
        let mut ui = BuildUi::default();
        ui.open(&title, &session.scene().id, observation);
        if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
            ui.startup = Some(StartupSelection::Ready(
                result.recv_timeout(Duration::from_secs(30)).unwrap(),
            ));
        }
        ui.capture_project_request(&session, Some(&assets))
            .unwrap()
            .publish(&output, &player, &AtomicBool::new(false))
            .unwrap();
    }

    fs::remove_dir_all(&project).unwrap();
    let package = scratch.path().join("Relocated Canopy");
    fs::rename(output, &package).unwrap();
    let executable = package.join(APPLICATION);
    let title = play(
        &executable,
        &cwd,
        &profile,
        &["--ticks".as_ref(), "1".as_ref()],
    );
    assert_eq!(title["scene_id"], "canopy-title");

    let root = rot_app::ResourceRoot::new(&package).unwrap();
    let catalog = SceneCatalog::load(&root, "canopy-title").unwrap().unwrap();
    assert_eq!(catalog.scenes.len(), 4);
    let level = catalog
        .scenes
        .iter()
        .find(|entry| entry.file == "level-1.scene.json")
        .unwrap();
    let descriptor = package.join(&level.manifest);
    let finish_course = |ticks: usize| {
        let result = play(
            &executable,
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
    finish_course(frames.len());

    let save = profile.join("Canopy Crossing").join("saves/default.json");
    let read_save = || -> Value { serde_json::from_slice(&fs::read(&save).unwrap()).unwrap() };
    let state = read_save();
    assert_eq!(state["data"]["highest_unlocked"].as_f64(), Some(2.0));
    assert!(
        state["data"]["best_times"]["level-1.scene.json"]
            .as_f64()
            .unwrap()
            > 0.0
    );

    let title = play(
        &executable,
        &cwd,
        &profile,
        &["--ticks".as_ref(), "1".as_ref()],
    );
    assert_eq!(title["scene_id"], "canopy-title");
    assert_eq!(read_save(), state);

    // A slower finish in a new process must keep the record loaded from disk.
    let mut slower = vec![json!({}); 60];
    slower.extend_from_slice(frames);
    fs::write(&replay, serde_json::to_vec(&slower).unwrap()).unwrap();
    finish_course(slower.len());
    assert_eq!(read_save(), state);
}
