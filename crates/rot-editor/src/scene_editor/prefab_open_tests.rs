//! A prefab edited in one scene reaches the next scene opened in the same
//! editor session (P5B-118).

use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
use std::{fs, path::Path};

const COIN: &str = "coin-prefab";
const GOLD: [f32; 4] = [0.9, 0.2, 0.1, 1.0];

fn temporary(prefix: &str) -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&root).unwrap();
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(root.canonicalize().unwrap())
        .unwrap()
}

/// The prefabs and level scenes of `examples/rot-platformer`.
fn platformer(root: &Path) {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    fs::create_dir(root.join("Assets")).unwrap();
    for entry in fs::read_dir(sample.join("Assets")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".prefab") || name.ends_with(".prefab.rotmeta") {
            fs::copy(&path, root.join("Assets").join(&name)).unwrap();
        }
    }
    for level in ["level-1", "level-2", "level-3"] {
        let name = format!("{level}.scene.json");
        fs::copy(sample.join(&name), root.join(&name)).unwrap();
    }
}

fn load_prefabs(editor: &mut ComponentWorkspace) {
    let root = project_directory(&editor.path).to_path_buf();
    let (files, issues) = rot_assets::AssetStore::open(root)
        .unwrap()
        .read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in files {
        editor.prefab_files.insert(file.id.clone(), file);
    }
}

/// The same call the File menu makes to switch scenes.
fn open(path: std::path::PathBuf, prior: &mut ComponentWorkspace) -> ComponentWorkspace {
    let session = ComponentSession::open(&path).unwrap();
    ComponentWorkspace::open_in_project(path, session, Some(prior))
}

fn tint(scene: &ComponentScene, object: &str, component: &str) -> [f32; 4] {
    let object = scene.objects.iter().find(|o| o.id == object).unwrap();
    let component = object.components.iter().find(|c| c.id == component);
    match &component.unwrap().kind {
        Component::MeshRenderer { tint, .. } => *tint,
        other => panic!("not a Mesh Renderer: {other:?}"),
    }
}

/// Each coin instance: its source hash and its Coin Mesh tint.
fn coins(scene: &ComponentScene) -> Vec<(String, [f32; 4])> {
    scene
        .prefabs
        .values()
        .filter(|instance| instance.asset == COIN)
        .map(|instance| {
            let part = &instance.parts["coin-visual"];
            let renderer = &part.components["coin-renderer"];
            (
                instance.source_hash.clone(),
                tint(scene, &part.object, renderer),
            )
        })
        .collect()
}

/// Change a renderer's tint inside Prefab Mode and save the prefab.
fn edit_in_prefab_mode(
    editor: &mut ComponentWorkspace,
    asset: &str,
    object: &str,
    color: [f32; 4],
) {
    editor.open_prefab_stage(asset).unwrap();
    // Prefab Mode selects the root; its Inspector draft would apply on Save.
    editor.select(None);
    let mut node = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|node| node.id == object)
        .unwrap()
        .clone();
    for component in &mut node.components {
        if let Component::MeshRenderer { tint, .. } = &mut component.kind {
            *tint = color;
        }
    }
    editor
        .session
        .put_object(editor.session.revision(), node)
        .unwrap();
    assert!(
        editor.save(),
        "{:?}",
        editor.prefab_feedback.as_ref().map(|f| f.detail())
    );
    editor.leave_prefab_stage().unwrap();
}

#[test]
fn a_coin_edited_in_level_1_shows_in_level_2_on_open() {
    let folder = temporary("prefab-open-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let level_2 = root.join("level-2.scene.json");
    let before = fs::read(&level_2).unwrap();
    let stale = coins(ComponentSession::open(&level_2).unwrap().scene());
    assert!(!stale.is_empty());
    assert!(stale.iter().all(|(_, color)| *color != GOLD));

    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    let current = editor.prefab_library().resolve(COIN).unwrap().hash;
    assert!(coins(editor.session.scene())
        .iter()
        .all(|coin| coin == &(current.clone(), GOLD)));

    let opened = open(level_2.clone(), &mut editor);
    let coins_2 = coins(opened.session.scene());
    assert_eq!(coins_2.len(), stale.len());
    for coin in &coins_2 {
        assert_eq!(coin, &(current.clone(), GOLD), "every coin is current");
    }
    assert!(
        !opened.session.is_dirty(),
        "opening does not modify the scene"
    );
    assert_eq!(opened.session.history_position(), (0, 0), "no Undo step");
    assert_eq!(fs::read(&level_2).unwrap(), before, "the file is untouched");
}

#[test]
fn a_saved_prefab_edited_in_another_scene_updates_the_original() {
    let folder = temporary("prefab-return-");
    let root = folder.path();
    let a = root.join("a.scene.json");
    let b = root.join("b.scene.json");
    for (path, id) in [(&a, "scene-a"), (&b, "scene-b")] {
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::empty(id)).unwrap())
            .unwrap()
            .save_new(path)
            .unwrap();
    }
    let mut scene_a = ComponentWorkspace::new(a.clone(), ComponentSession::open(&a).unwrap());
    scene_a.command(Action::CreateCube);
    let original = scene_a.selection_anchor.clone().unwrap();
    let asset = scene_a.save_prefab(&original, None).unwrap();
    assert!(scene_a.save());
    let renderer = scene_a
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == original)
        .and_then(|object| {
            object
                .components
                .iter()
                .find(|c| matches!(c.kind, Component::MeshRenderer { .. }))
        })
        .unwrap()
        .id
        .clone();
    assert_ne!(tint(scene_a.session.scene(), &original, &renderer), GOLD);

    let mut scene_b = open(b.clone(), &mut scene_a);
    let placed = scene_b
        .place_prefab(&asset, None, Transform::default(), None)
        .unwrap();
    let linked = scene_b.session.scene().prefabs[&placed].source_hash.clone();
    let source_root = scene_b.session.scene().prefabs[&placed].source_root.clone();
    edit_in_prefab_mode(&mut scene_b, &asset, &source_root, GOLD);
    assert!(scene_b.save());
    let current = scene_b.prefab_library().resolve(&asset).unwrap().hash;
    assert_ne!(current, linked, "the prefab changed");
    let part = &scene_b.session.scene().prefabs[&placed].parts[&source_root];
    let placed_renderer = &part.components[&renderer];
    assert_eq!(
        tint(scene_b.session.scene(), &part.object, placed_renderer),
        GOLD
    );

    let back = open(a.clone(), &mut scene_b);
    let scene = back.session.scene();
    assert_eq!(scene.prefabs[&original].source_hash, current);
    assert_eq!(tint(scene, &original, &renderer), GOLD);
    assert!(!back.session.is_dirty());
    assert_eq!(back.session.history_position(), (0, 0));
}

/// Wall-clock time of a scene switch on the Canopy levels, for P5B-118's
/// before and after comparison. Run with `--ignored --nocapture`.
#[test]
#[ignore = "timing"]
fn time_scene_switch_on_canopy_levels() {
    let folder = temporary("prefab-timing-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let level_2 = root.join("level-2.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let switch = |editor: &mut ComponentWorkspace, path: &std::path::PathBuf| {
        let session = ComponentSession::open(path).unwrap();
        let started = std::time::Instant::now();
        let next = ComponentWorkspace::open_in_project(path.clone(), session, Some(editor));
        let elapsed = started.elapsed();
        *editor = next;
        elapsed
    };
    let mut unchanged = Vec::new();
    for round in 0..10 {
        let path = if round % 2 == 0 { &level_2 } else { &level_1 };
        unchanged.push(switch(&mut editor, path).as_secs_f64() * 1000.0);
    }
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    let changed = switch(&mut editor, &level_2).as_secs_f64() * 1000.0;
    eprintln!("open_in_project, prefab unchanged (ms): {unchanged:.1?}");
    eprintln!("open_in_project, after a coin edit (ms): {changed:.1}");
}

#[test]
fn prefab_mode_and_opening_a_scene_unlock_the_inspector() {
    let folder = temporary("inspector-lock-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first.clone()));
    assert!(editor.set_inspector_lock(true));

    editor.open_prefab_stage(COIN).unwrap();
    assert!(!editor.inspector_locked(), "entering Prefab Mode unlocks");
    assert!(editor.set_inspector_lock(true));
    editor.select(None);
    editor.leave_prefab_stage().unwrap();
    assert!(!editor.inspector_locked(), "leaving Prefab Mode unlocks");
    assert_eq!(editor.draft.as_ref().map(|draft| &draft.id), Some(&first));

    assert!(editor.set_inspector_lock(true));
    let opened = open(root.join("level-2.scene.json"), &mut editor);
    assert!(!opened.inspector_locked(), "another scene opens unlocked");
}
