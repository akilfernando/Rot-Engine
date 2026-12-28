use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::path::{Path, PathBuf};

const CAMERA: CameraState = CameraState {
    target: [3.0, 2.0, 1.0],
    yaw: 0.7,
    pitch: 0.3,
    distance: 6.0,
    orthographic: false,
};

fn scene_file(folder: &Path) -> PathBuf {
    let path = folder.join("scene.scene.json");
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(&path).unwrap();
    path
}

/// The scene at `path` opened with the editor settings in `folder`.
fn open(folder: &Path, path: &Path) -> ComponentWorkspace {
    let mut editor =
        ComponentWorkspace::new(path.to_owned(), ComponentSession::open(path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.join("editor.json")));
    editor
}

fn stored(folder: &Path, path: &Path) -> SceneViewState {
    Workspace::at_for_test(folder.join("editor.json"))
        .scene_view(path)
        .unwrap()
}

fn scene_view_file(folder: &Path) -> PathBuf {
    let files: Vec<_> = std::fs::read_dir(folder.join("scene-views"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    files[0].clone()
}

fn frame_at(ctx: &egui::Context, editor: &mut ComponentWorkspace, time: f64, held: bool) {
    let events = vec![egui::Event::PointerButton {
        pos: egui::pos2(10.0, 10.0),
        button: egui::PointerButton::Primary,
        pressed: held,
        modifiers: egui::Modifiers::NONE,
    }];
    let mut output = ctx.run_ui(
        egui::RawInput {
            time: Some(time),
            events,
            ..Default::default()
        },
        |ui| editor.settle_view_camera(ui.ctx()),
    );
    output.textures_delta.clear();
}

#[test]
fn a_reopened_scene_starts_with_the_camera_it_was_closed_with() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    let bytes = std::fs::read(&path).unwrap();
    let mut editor = open(folder.path(), &path);
    assert_eq!(editor.navigation.camera, None, "a new scene is fitted");
    editor.navigation.camera = Some(CAMERA);
    // Closing the scene (another scene, the Project Hub) takes the workspace.
    let workspace = editor.take_workspace();
    assert!(!editor.session.is_dirty());
    assert_eq!(editor.session.revision(), 0);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "the scene file is untouched"
    );
    assert_eq!(stored(folder.path(), &path).camera, Some(CAMERA));

    let mut reopened =
        ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    reopened.adopt_workspace(workspace);
    assert_eq!(reopened.navigation.camera, Some(CAMERA));
    assert!(!reopened.session.is_dirty());
    assert_eq!(reopened.session.history_position().0, 0, "no Undo step");

    // Exiting the editor writes the camera too.
    let moved = CameraState {
        distance: 9.0,
        ..CAMERA
    };
    reopened.navigation.camera = Some(moved);
    reopened.approve_exit();
    assert_eq!(stored(folder.path(), &path).camera, Some(moved));
    assert_eq!(open(folder.path(), &path).navigation.camera, Some(moved));
}

#[test]
fn a_scene_never_opened_starts_with_the_default_view() {
    let folder = tempfile::tempdir().unwrap();
    let first = scene_file(folder.path());
    let mut editor = open(folder.path(), &first);
    editor.navigation.camera = Some(CAMERA);
    drop(editor.take_workspace());
    let other_folder = folder.path().join("other");
    std::fs::create_dir(&other_folder).unwrap();
    let second = scene_file(&other_folder);
    let fresh = open(folder.path(), &second);
    assert_eq!(fresh.navigation.camera, None, "fitted on its first frame");
    assert_eq!(fresh.scene_view.camera, None);
}

#[test]
fn old_and_damaged_scene_view_files_load_and_an_invalid_camera_is_ignored() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    // Write the file once so its hashed name exists.
    let mut editor = open(folder.path(), &path);
    editor.navigation.camera = Some(CAMERA);
    drop(editor.take_workspace());
    let file = scene_view_file(folder.path());
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let keys: Vec<_> = written.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["camera", "hidden", "locked"], "no saved views yet");
    assert_eq!(written["camera"]["distance"], 6.0);
    assert_eq!(
        written["camera"]["target"],
        serde_json::json!([3.0, 2.0, 1.0])
    );

    // A file from before P5B-259 has no camera: the scene starts fitted.
    std::fs::write(&file, br#"{"hidden":[],"locked":["ghost"]}"#).unwrap();
    let old = open(folder.path(), &path);
    assert_eq!(old.navigation.camera, None);
    assert!(old.scene_view.locked.contains("ghost"));
    assert!(old.error.is_none());

    // An invalid or unreadable camera is not applied; other fields and
    // keys a later editor may add still load.
    for camera in [
        r#"{"target":[0,0,0],"yaw":0,"pitch":0,"distance":-1,"orthographic":false}"#,
        r#"{"target":[0,0,0],"yaw":0,"pitch":3,"distance":5,"orthographic":false}"#,
        r#""far away""#,
    ] {
        std::fs::write(
            &file,
            format!(r#"{{"hidden":["ghost"],"locked":[],"camera":{camera},"later":1}}"#),
        )
        .unwrap();
        let damaged = open(folder.path(), &path);
        assert_eq!(damaged.navigation.camera, None, "{camera}");
        assert!(damaged.scene_view.hidden.contains("ghost"));
        assert!(damaged.error.is_none(), "{:?}", damaged.error);
    }
}

#[test]
fn the_camera_is_written_once_the_view_stays_still() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    let mut editor = open(folder.path(), &path);
    let ctx = egui::Context::default();
    let mut time = 0.0;
    // Every frame of an orbit moves the camera: nothing is written.
    for step in 0..30 {
        editor.navigation.camera = Some(CameraState {
            yaw: CAMERA.yaw + step as f32 * 0.05,
            ..CAMERA
        });
        frame_at(&ctx, &mut editor, time, false);
        time += 0.1;
    }
    assert!(!folder.path().join("scene-views").exists());
    let last = editor.navigation.camera;
    // Holding a button keeps it waiting, however long.
    let held_until = time + 3.0;
    while time < held_until {
        frame_at(&ctx, &mut editor, time, true);
        time += 0.25;
    }
    assert!(!folder.path().join("scene-views").exists());
    // Still and released: written after the pause, once.
    while stored(folder.path(), &path).camera != last {
        assert!(time < held_until + 10.0, "the camera was never written");
        frame_at(&ctx, &mut editor, time, false);
        time += 0.25;
    }
    assert_eq!(editor.scene_view.camera, last);
    // Nothing new to write while it stays where it is.
    std::fs::remove_dir_all(folder.path().join("scene-views")).unwrap();
    for _ in 0..8 {
        frame_at(&ctx, &mut editor, time, false);
        time += 0.5;
    }
    assert!(!folder.path().join("scene-views").exists());
    assert!(!editor.session.is_dirty());
}
