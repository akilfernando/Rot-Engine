//! A scan of Assets that finishes after the editor wrote or restored a file
//! must not bring the older bytes back.
use super::super::ComponentWorkspace;
use super::Snapshot;
use crate::workspace::{Action, Workspace};
use rot_scene::animation_clip::AnimationClip;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::path::Path;
use std::time::{Duration, Instant};

const FILE: &str = "Assets/Bob.anim.json";
const BOB: &str =
    r#"{"duration": 2.0, "keys": [{"time": 0.0}, {"time": 1.0, "translation": [0.0, 1.0, 0.0]}]}"#;

fn open(root: &Path) -> (ComponentWorkspace, String) {
    std::fs::create_dir(root.join("Assets")).unwrap();
    std::fs::write(root.join(FILE), BOB).unwrap();
    let path = root.join("scene.scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::empty("clips")).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
    until(&mut editor, |editor| {
        !editor.animation_clip_files.is_empty()
    });
    let id = editor.animation_clip_files.keys().next().unwrap().clone();
    (editor, id)
}

#[track_caller]
fn until(editor: &mut ComponentWorkspace, done: impl Fn(&ComponentWorkspace) -> bool) {
    let ctx = eframe::egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(editor) {
        assert!(Instant::now() < deadline, "it never came");
        editor.poll_assets(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The next scan the worker sends, held back from the editor.
#[track_caller]
fn next_scan(editor: &ComponentWorkspace) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(update) = editor.asset_watcher.as_ref().unwrap().take_update() {
            return update.unwrap();
        }
        assert!(Instant::now() < deadline, "no scan came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shown(editor: &ComponentWorkspace, id: &str) -> Vec<u8> {
    editor.animation_clip_files[id].bytes.to_vec()
}

#[test]
fn a_scan_from_before_an_undo_does_not_bring_the_edit_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (mut editor, id) = open(&root);
    let mut clip = AnimationClip::read_json(BOB.as_bytes()).unwrap();
    clip.duration = 3.0;
    editor.edit_animation_clip(&id, &clip).unwrap();
    let edited = shown(&editor, &id);
    assert_ne!(edited, BOB.as_bytes());
    let late = next_scan(&editor);
    editor.command(Action::Undo);
    assert_eq!(shown(&editor, &id), BOB.as_bytes());

    editor.adopt_assets(late);
    assert_eq!(shown(&editor, &id), BOB.as_bytes(), "the late scan won");
    assert!(editor.own_files.ask_again, "another scan is asked for");

    // The scan that was asked for says the same, and nothing is held after.
    until(&mut editor, |editor| {
        !editor.own_files.ask_again && editor.own_files.written.is_empty()
    });
    assert_eq!(shown(&editor, &id), BOB.as_bytes());
}

/// Another program that writes the file at that same moment is not hidden.
#[test]
fn a_change_from_outside_shows_with_the_next_scan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (mut editor, id) = open(&root);
    let outside = BOB.replace("2.0", "5.0");
    std::fs::write(root.join(FILE), &outside).unwrap();
    let mut scan = next_scan(&editor);
    // As if the editor had written its own bytes while this scan read.
    editor.own_files.wrote(&id);
    scan.read_at = Instant::now() - Duration::from_secs(1);
    editor.adopt_assets(scan);
    assert_eq!(shown(&editor, &id), BOB.as_bytes());
    until(&mut editor, |editor| {
        *editor.animation_clip_files[&id].bytes == *outside.as_bytes()
    });
}
