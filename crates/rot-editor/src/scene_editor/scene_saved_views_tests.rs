use super::*;
use crate::workspace::{Action, Workspace};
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
    assert_eq!(editor.view.navigation.camera, None, "a new scene is fitted");
    editor.view.navigation.camera = Some(CAMERA);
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
    assert_eq!(reopened.view.navigation.camera, Some(CAMERA));
    assert!(!reopened.session.is_dirty());
    assert_eq!(reopened.session.history_position().0, 0, "no Undo step");

    // Exiting the editor writes the camera too.
    let moved = CameraState {
        distance: 9.0,
        ..CAMERA
    };
    reopened.view.navigation.camera = Some(moved);
    reopened.approve_exit();
    assert_eq!(stored(folder.path(), &path).camera, Some(moved));
    assert_eq!(
        open(folder.path(), &path).view.navigation.camera,
        Some(moved)
    );
}

#[test]
fn a_scene_never_opened_starts_with_the_default_view() {
    let folder = tempfile::tempdir().unwrap();
    let first = scene_file(folder.path());
    let mut editor = open(folder.path(), &first);
    editor.view.navigation.camera = Some(CAMERA);
    drop(editor.take_workspace());
    let other_folder = folder.path().join("other");
    std::fs::create_dir(&other_folder).unwrap();
    let second = scene_file(&other_folder);
    let fresh = open(folder.path(), &second);
    assert_eq!(
        fresh.view.navigation.camera, None,
        "fitted on its first frame"
    );
    assert_eq!(fresh.scene_view.camera, None);
}

#[test]
fn old_and_damaged_scene_view_files_load_and_an_invalid_camera_is_ignored() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    // Write the file once so its hashed name exists.
    let mut editor = open(folder.path(), &path);
    editor.view.navigation.camera = Some(CAMERA);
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
    assert_eq!(old.view.navigation.camera, None);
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
        assert_eq!(damaged.view.navigation.camera, None, "{camera}");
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
        editor.view.navigation.camera = Some(CameraState {
            yaw: CAMERA.yaw + step as f32 * 0.05,
            ..CAMERA
        });
        frame_at(&ctx, &mut editor, time, false);
        time += 0.1;
    }
    assert!(!folder.path().join("scene-views").exists());
    let last = editor.view.navigation.camera;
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

fn view(n: f32) -> CameraState {
    CameraState {
        target: [n, 0.5, -n],
        yaw: 0.1 * n,
        pitch: -0.2,
        distance: 4.0 + n,
        orthographic: n as u32 % 2 == 1,
    }
}

fn names(editor: &ComponentWorkspace) -> Vec<&str> {
    editor
        .scene_view
        .views
        .iter()
        .map(|view| view.name.as_str())
        .collect()
}

fn full_frame(ctx: &egui::Context, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, false);
        },
    );
    output.textures_delta.clear();
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn saved_views_save_go_to_rename_and_remove_without_touching_the_scene() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    let bytes = std::fs::read(&path).unwrap();
    let mut editor = open(folder.path(), &path);
    editor.view.navigation.camera = Some(view(1.0));
    // Save View… offers the next free name and saves the camera it had.
    editor.command(Action::SaveView);
    assert_eq!(editor.saved_views.dialog.as_ref().unwrap().name, "View 1");
    editor.view.navigation.camera = Some(view(9.0));
    let dialog = editor.saved_views.dialog.take().unwrap();
    editor.save_view(&dialog.name, dialog.camera).unwrap();
    editor.save_view("  Tower top ", view(2.0)).unwrap();
    assert_eq!(names(&editor), ["View 1", "Tower top"]);
    assert_eq!(
        editor.save_view("tower TOP", view(3.0)),
        Err(Text::ViewNameTaken.plain().into())
    );
    assert_eq!(
        editor.save_view("   ", view(3.0)),
        Err(Text::ViewNameEmpty.plain().into())
    );
    assert_eq!(
        editor.save_view(&"x".repeat(41), view(3.0)),
        Err(Text::ViewNameTooLong.plain().into())
    );

    // Going to a view moves the camera at once.
    assert_eq!(editor.go_to_view(0), Ok(view(1.0)));
    assert_eq!(editor.view.navigation.camera, Some(view(1.0)));
    editor.command(Action::GoToView2);
    assert_eq!(editor.view.navigation.camera, Some(view(2.0)));
    editor.command(Action::GoToView3);
    assert_eq!(editor.error.as_deref(), Some("There is no saved view 3."));
    assert_eq!(editor.view.navigation.camera, Some(view(2.0)));

    editor.rename_view(1, "Gate").unwrap();
    assert_eq!(
        editor.rename_view(0, "gate"),
        Err(Text::ViewNameTaken.plain().into())
    );
    editor.rename_view(1, "GATE").unwrap();
    assert_eq!(names(&editor), ["View 1", "GATE"]);
    editor.remove_view(0).unwrap();
    assert_eq!(names(&editor), ["GATE"]);
    assert_eq!(editor.go_to_view(0), Ok(view(2.0)));

    // None of it is a scene edit.
    assert!(!editor.session.is_dirty());
    assert_eq!(editor.session.revision(), 0);
    assert_eq!(editor.session.history_position(), (0, 0));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    // The views are in the scene's editor file and come back with it.
    let reopened = open(folder.path(), &path);
    assert_eq!(names(&reopened), ["GATE"]);
    assert_eq!(reopened.scene_view.views[0].camera, view(2.0));
}

#[test]
fn a_scene_keeps_ten_saved_views() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    let mut editor = open(folder.path(), &path);
    editor.view.navigation.camera = Some(view(0.0));
    for n in 0..10 {
        assert_eq!(editor.save_view_refusal(), None);
        editor.save_view(&format!("V{n}"), view(n as f32)).unwrap();
    }
    assert_eq!(editor.save_view_refusal(), Some(Text::ViewLimit));
    assert_eq!(
        editor.save_view("V10", view(10.0)),
        Err(Text::ViewLimit.plain().into())
    );
    editor.command(Action::SaveView);
    assert!(editor.saved_views.dialog.is_none());
    assert_eq!(editor.error.as_deref(), Some(Text::ViewLimit.plain()));
    assert_eq!(open(folder.path(), &path).scene_view.views.len(), 10);
    // A file with more than ten, or broken entries, keeps the first ten good ones.
    let file = scene_view_file(folder.path());
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let views = json["views"].as_array_mut().unwrap();
    let camera = views[0]["camera"].clone();
    views.insert(
        0,
        serde_json::json!({"name":"broken","camera":{"distance":0}}),
    );
    views.insert(2, serde_json::json!({"name":"v0","camera":camera}));
    views.push(serde_json::json!({"name":"Extra","camera":camera}));
    std::fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    let loaded = open(folder.path(), &path);
    let expected: Vec<String> = (0..10).map(|n| format!("V{n}")).collect();
    assert_eq!(names(&loaded), expected);
    editor.remove_view(3).unwrap();
    assert_eq!(editor.save_view_refusal(), None);
}

#[test]
fn go_to_view_shortcuts_move_the_scene_view_and_are_listed() {
    let defaults = Workspace::detached();
    for (action, text) in [
        (Action::GoToView1, "Shift+F1"),
        (Action::GoToView2, "Shift+F2"),
        (Action::GoToView3, "Shift+F3"),
        (Action::GoToView4, "Shift+F4"),
    ] {
        assert_eq!(defaults.shortcut_hint(action), text);
    }
    assert_eq!(defaults.shortcut_hint(Action::SaveView), "");

    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    let mut editor = open(folder.path(), &path);
    let ctx = egui::Context::default();
    full_frame(&ctx, &mut editor, Vec::new());
    for n in 1..=4 {
        editor
            .save_view(&format!("Spot {n}"), view(n as f32))
            .unwrap();
    }
    let shift = egui::Modifiers::SHIFT;
    for (n, key_name) in [(3, egui::Key::F3), (1, egui::Key::F1), (4, egui::Key::F4)] {
        full_frame(&ctx, &mut editor, vec![key(key_name, shift)]);
        // The next frame draws from it and keeps it.
        full_frame(&ctx, &mut editor, Vec::new());
        assert_eq!(
            editor.view.navigation.camera,
            Some(view(n as f32)),
            "Shift+F{n}"
        );
    }
    assert!(!editor.session.is_dirty());
    assert_eq!(editor.session.history_position(), (0, 0));
}

#[test]
fn save_view_dialog_saves_on_enter_and_cancels_on_escape() {
    let folder = tempfile::tempdir().unwrap();
    let path = scene_file(folder.path());
    let mut editor = open(folder.path(), &path);
    let ctx = egui::Context::default();
    full_frame(&ctx, &mut editor, Vec::new());
    editor.view.navigation.camera = Some(view(5.0));
    editor.command(Action::SaveView);
    // Escape closes it and saves nothing.
    full_frame(&ctx, &mut editor, Vec::new());
    assert!(editor.view_dialog_open());
    full_frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
    );
    assert!(!editor.view_dialog_open());
    assert!(editor.scene_view.views.is_empty());
    // Enter in the name field saves the view it was opened on.
    editor.command(Action::SaveView);
    full_frame(&ctx, &mut editor, Vec::new());
    full_frame(&ctx, &mut editor, vec![egui::Event::Text(" A".into())]);
    full_frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert!(!editor.view_dialog_open(), "{:?}", editor.error);
    assert_eq!(names(&editor), ["View 1 A"]);
    assert_eq!(editor.scene_view.views[0].camera, view(5.0));
    // Rename View opens on the name and keeps the camera.
    editor.begin_rename_view(0);
    full_frame(&ctx, &mut editor, Vec::new());
    full_frame(&ctx, &mut editor, vec![egui::Event::Text("!".into())]);
    full_frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert_eq!(names(&editor), ["View 1 A!"]);
    assert_eq!(editor.scene_view.views[0].camera, view(5.0));
    assert!(!editor.session.is_dirty());
}
