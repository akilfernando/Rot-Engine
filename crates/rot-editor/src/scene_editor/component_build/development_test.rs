//! Development Builds: what differs from a normal build, and what the Build
//! dialog remembers for a project.
use super::super::project_startup::{BuildFormat, BuildPreferences, ProjectDirectory};
use super::tests::executable_fixture;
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

fn build(project: &Path, destination: &Path, development: bool, player: &Path) -> ProjectBuild {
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
fn a_development_build_differs_from_a_normal_build_only_in_the_root_app_json() {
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
fn the_command_line_builds_a_normal_game_whatever_the_project_remembers() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    fs::write(
        project.join(".rot-project.json"),
        br#"{"build":{"development":true}}"#,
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
