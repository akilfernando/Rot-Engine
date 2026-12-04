//! The Build dialog's default destination sits beside the project, never in
//! it, and nothing is made on disk until Build is pressed.
use super::super::project_startup::ProjectDirectory;
use super::*;
use rot_scene::{component_scene::ComponentScene, Scene, Session};

/// Every path under `root`, sorted.
fn listing(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

#[test]
fn the_default_destination_is_beside_the_project_and_is_not_made_until_build() {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let scratch = tempfile::Builder::new()
        .prefix("build-destination-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let scratch_root = scratch.path().canonicalize().unwrap();
    let project = scratch_root.join("Harbor Game");
    fs::create_dir_all(project.join("Assets")).unwrap();
    fs::create_dir_all(project.join("Scenes")).unwrap();
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let scene_path = project.join("Scenes/level.scene.json");
    scene.save_new(&scene_path).unwrap();
    let session = ComponentSession::open(&scene_path).unwrap();
    let before = listing(&scratch_root);

    let mut ui = BuildUi::default();
    let observed = ProjectDirectory::capture(&project).unwrap().observe();
    ui.open(&scene_path, &session.scene().id, observed);
    let default = PathBuf::from(ui.path.clone().unwrap());
    assert_eq!(default, scratch_root.join("Harbor Game-build"));
    assert!(!default.starts_with(&project), "{}", default.display());
    assert_eq!(listing(&scratch_root), before, "opening made nothing");

    // A destination typed inside the project, outside Assets, is allowed.
    let inside = project.join("Builds").join("Harbor Game");
    project_request::refuse_destination_in_assets(&project, &inside).unwrap();
}

#[test]
fn the_rot_build_finished_line_keeps_the_functional_words() {
    let rot = Text::BuildFinished.rot().unwrap();
    assert!(rot.starts_with("Build finished in {seconds} s"), "{rot}");
}
