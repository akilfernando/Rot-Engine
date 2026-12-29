use super::tests::executable_fixture;
use super::*;
use rot_scene::component_scene::Component;

/// The Walker's jump plays only on the Timeline sample's Clips row, with no
/// Animator state naming it; a built player still carries it, and leaves out
/// the clip nothing plays.
#[test]
fn a_built_player_includes_a_clip_only_a_timeline_plays() {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/timeline")
        .canonicalize()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    copy_dir(&example, &root);
    let (assets, errors) = AssetStore::open_project(&root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let walker = assets
        .models()
        .find(|model| model.source == "Assets/Walker.glb")
        .unwrap()
        .clone();
    let clip = |name: &str| walker.clips[name].id.clone();
    let session = ComponentSession::open(root.join("lift-and-door.scene.json")).unwrap();
    // No state plays the jump; the Timeline's Clips row does.
    let scene = session.scene();
    let states: Vec<&str> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Animator {
                state_machine: Some(machine),
                ..
            } => Some(machine),
            _ => None,
        })
        .flat_map(|machine| machine.states.iter().map(|state| state.clip.as_str()))
        .collect();
    assert!(!states.contains(&clip("jump").as_str()));
    let player = directory.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let build = directory.path().join("build");
    BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish(&build, &player, &AtomicBool::new(false))
        .unwrap();
    let packaged = rot_app::ResourceRoot::new(&build).unwrap();
    let manifest = CreationManifest::load(&packaged).unwrap();
    let animations = manifest.animations.unwrap();
    for name in ["idle", "walk", "jump"] {
        assert!(animations.contains_key(&clip(name)), "{name}");
    }
    assert!(
        !animations.contains_key(&clip("static")),
        "nothing plays it"
    );
}

pub(super) fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
