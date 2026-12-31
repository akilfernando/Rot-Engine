//! Development Builds: what differs from a normal build, and what the Build
//! dialog remembers for a project.
#[cfg(target_os = "linux")]
use super::super::project_startup::BuildFormat;
use super::super::project_startup::{BuildPreferences, ProjectDirectory};
use super::tests::{executable_fixture, EXPECTED_GAME_NOTICES};
use super::*;
use rot_scene::{component_scene::ComponentScene, Scene, Session};

fn player_fixture(folder: &Path) -> PathBuf {
    let player = folder.join(PLAYER);
    fs::write(&player, b"fixture player").unwrap();
    executable_fixture(&player, 0o755);
    player
}

fn small_project(scratch: &Path) -> PathBuf {
    let project = scratch.join("Small Game");
    fs::create_dir_all(project.join("Assets")).unwrap();
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(project.join("scene.json")).unwrap();
    project
}

pub(super) fn build(
    project: &Path,
    destination: &Path,
    development: bool,
    player: &Path,
) -> ProjectBuild {
    build_project_with(
        project,
        destination,
        false,
        development,
        player,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
}

/// Every file under `root` by relative path, with its bytes.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                files.insert(
                    relative.to_string_lossy().replace('\\', "/"),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}

#[test]
fn without_a_startup_check_development_and_normal_builds_differ_only_in_root_app_json() {
    let scratch = tempfile::tempdir().unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let project = scratch.path().join("Canopy Crossing");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    let player = player_fixture(scratch.path());

    let normal = scratch.path().join("Normal");
    let development = scratch.path().join("Development");
    assert!(!build(&project, &normal, false, &player).development);
    assert!(build(&project, &development, true, &player).development);

    let normal = tree(&normal);
    let development = tree(&development);
    for (name, bytes) in EXPECTED_GAME_NOTICES {
        let actual = development
            .get(name)
            .unwrap_or_else(|| panic!("missing {name} at the game root"));
        assert!(actual == bytes, "{name} differs from its source");
    }
    assert_eq!(
        normal.keys().collect::<Vec<_>>(),
        development.keys().collect::<Vec<_>>()
    );
    // Startup target and Scenes in Build descriptors are unchanged; the cook
    // identity does not include the flag, so the cooked scenes match too.
    assert!(
        normal
            .keys()
            .filter(|path| path.ends_with(DESCRIPTOR_NAME))
            .count()
            > 1
    );
    let differing = normal
        .iter()
        .filter(|(path, bytes)| development[*path] != **bytes)
        .map(|(path, _)| path.as_str())
        .collect::<Vec<_>>();
    assert_eq!(differing, [DESCRIPTOR_NAME]);

    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!text(&normal[DESCRIPTOR_NAME]).contains("development"));
    let mut descriptor: serde_json::Value =
        serde_json::from_slice(&development[DESCRIPTOR_NAME]).unwrap();
    assert_eq!(
        descriptor.as_object_mut().unwrap().remove("development"),
        Some(serde_json::Value::Bool(true))
    );
    assert_eq!(
        descriptor,
        serde_json::from_slice::<serde_json::Value>(&normal[DESCRIPTOR_NAME]).unwrap()
    );
}

#[test]
fn development_packages_the_exact_current_startup_check_and_warns_when_stale() {
    use super::super::play_checks::component_check_assets;
    use rot_app::creation::component_play_check::STAMP_PATH;
    use rot_behavior::play_check::{self, Comparison, Expectation, PlayCheck, Selection};
    use rot_scene::StateValue;

    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    super::tests::keep_previous_saves(&project, "Small Game");
    let player = player_fixture(scratch.path());
    let scene = project.join("scene.json");
    let session = ComponentSession::open(&scene).unwrap();
    let saved = session.saved_pin().unwrap();
    let (identity, _) = component_check_assets(saved.scene(), None)
        .unwrap()
        .identity(&saved, &Default::default())
        .unwrap();
    let case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "One fixed tick".into(),
        identity,
        frames: vec![Default::default()],
        expectations: vec![Expectation {
            select: Selection::Tick,
            comparison: Comparison::Equals {
                expected: StateValue::Number(1.0),
                tolerance: None,
            },
        }],
        scene_load: None,
    };
    let case_bytes = serde_json::to_vec_pretty(&case).unwrap();
    let sidecar = play_check::sidecar_path(&scene);
    fs::write(&sidecar, &case_bytes).unwrap();
    let development = scratch.path().join("Development Check");
    let built = build(&project, &development, true, &player);
    assert!(built.warnings().is_empty(), "{:?}", built.warnings());
    assert_eq!(
        fs::read(development.join(play_check::PACKAGED_PATH)).unwrap(),
        case_bytes
    );
    assert!(development.join(STAMP_PATH).is_file());

    let release = scratch.path().join("Ordinary Build");
    let normal = build(&project, &release, false, &player);
    assert!(normal.warnings().is_empty());
    assert!(!release.join(play_check::PACKAGED_PATH).exists());
    assert!(!release.join(STAMP_PATH).exists());
    assert_eq!(
        fs::read(release.join(COOKED_SCENE_NAME)).unwrap(),
        fs::read(development.join(COOKED_SCENE_NAME)).unwrap()
    );

    let mut saved_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&scene).unwrap()).unwrap();
    saved_json["scene"]["objects"][0]["name"] = "Changed before the second build".into();
    fs::write(&scene, serde_json::to_vec(&saved_json).unwrap()).unwrap();
    let stale = scratch.path().join("Stale Check Build");
    let built = build(&project, &stale, true, &player);
    assert!(
        built
            .warnings()
            .iter()
            .any(|line| line.contains("scene.play-check.json")
                && line.contains("Changed scene/source")),
        "{:?}",
        built.warnings()
    );
    assert!(!stale.join(play_check::PACKAGED_PATH).exists());
    assert!(!stale.join(STAMP_PATH).exists());
    assert_eq!(fs::read(sidecar).unwrap(), case_bytes);
}

#[test]
fn the_command_line_builds_a_normal_game_whatever_the_project_remembers() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    fs::write(
        project.join(".rot-project.json"),
        br#"{"game_identity":{"legacy_name":"Small Game"},"build":{"development":true}}"#,
    )
    .unwrap();
    let player = player_fixture(scratch.path());
    let destination = scratch.path().join("Out");
    let built = build(&project, &destination, false, &player);
    assert!(!built.development);
    let resources = rot_app::ResourceRoot::new(&destination).unwrap();
    assert!(!CreationManifest::load(&resources).unwrap().development);
}

#[test]
fn the_dialog_remembers_format_and_development_but_not_the_destination() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let scene = project.join("scene.json");
    let session = ComponentSession::open(&scene).unwrap();
    let observe = || ProjectDirectory::capture(&project).unwrap().observe();

    let mut ui = BuildUi::default();
    ui.open(&scene, &session.scene().id, observe());
    assert_eq!(ui.format, OutputFormat::Folder);
    assert!(!ui.development);
    let default_path = ui.path.clone().unwrap();

    ui.development = true;
    #[cfg(target_os = "linux")]
    {
        ui.format = OutputFormat::LinuxArchive;
    }
    ui.path = Some(scratch.path().join("Elsewhere").display().to_string());
    ui.remember();
    let remembered = observe().unwrap().build_preferences().unwrap();
    assert!(remembered.development);
    #[cfg(target_os = "linux")]
    assert_eq!(remembered.format, BuildFormat::LinuxArchive);

    let mut reopened = BuildUi::default();
    reopened.open(&scene, &session.scene().id, observe());
    assert!(reopened.development);
    #[cfg(target_os = "linux")]
    {
        assert_eq!(reopened.format, OutputFormat::LinuxArchive);
        assert_eq!(reopened.path, Some(format!("{default_path}.tar.gz")));
    }
    #[cfg(not(target_os = "linux"))]
    assert_eq!(reopened.path, Some(default_path));

    // Back to the defaults, the project file goes away again.
    reopened.development = false;
    reopened.format = OutputFormat::Folder;
    reopened.remember();
    assert_eq!(
        observe().unwrap().build_preferences().unwrap(),
        BuildPreferences::default()
    );
    assert!(!project.join(".rot-project.json").exists());
}
