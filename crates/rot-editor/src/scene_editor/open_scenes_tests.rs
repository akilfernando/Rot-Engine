use super::*;
use rot_scene::{Scene, Session};
use std::fs;

/// A project with `files`, each the demo scene with one more object named
/// after the file. All of them use the same object IDs.
pub(in super::super) fn project(files: &[&str]) -> (tempfile::TempDir, ComponentWorkspace) {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let temporary = temporary.canonicalize().unwrap();
    let folder = tempfile::Builder::new()
        .prefix("open-scenes-")
        .tempdir_in(temporary)
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir(&root).unwrap();
    for file in files {
        write(&root.join(file), file, 0.0);
    }
    let path = root.join(files[0]);
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    (folder, editor)
}

pub(in super::super) fn write(path: &Path, name: &str, x: f32) {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.id = format!("scene-{name}");
    let mut object = scene.objects[0].clone();
    object.id = "own".into();
    object.name = format!("Object of {name}");
    object.parent = None;
    object.transform.translation[0] = x;
    for component in &mut object.components {
        component.id = format!("own-{}", component.id);
    }
    scene.objects.push(object);
    let _ = fs::remove_file(path);
    scene.save_new(path).unwrap();
}

pub(in super::super) fn beside(editor: &mut ComponentWorkspace, file: &str) {
    let path = editor.path.with_file_name(file);
    editor
        .open_beside(path.clone(), ComponentSession::open(path).unwrap())
        .unwrap();
}

/// What the Hierarchy says, read as a screen reader does.
pub(in super::super) fn hierarchy(editor: &mut ComponentWorkspace) -> Vec<String> {
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut said = Vec::new();
    for frame in 0..2 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 1200.0),
                )),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            },
            |ui| {
                editor.hierarchy_panel(
                    ui,
                    component_dock::PaneEnv {
                        blocked: false,
                        transform_active: false,
                        popup_was_open: false,
                        build_open: false,
                        asset_dialog: false,
                        escape_pressed: false,
                    },
                );
            },
        );
        output.textures_delta.clear();
        said = output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        node.label().or_else(|| node.value()).map(str::to_owned)
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    said
}

fn drawn(editor: &ComponentWorkspace) -> &Scene {
    editor.preview.as_ref().unwrap().scene()
}

#[test]
fn a_scene_opened_beside_is_drawn_and_listed_and_changes_nothing() {
    let (_folder, mut editor) = project(&["town.scene.json", "park.scene.json"]);
    let scene = editor.session.scene().clone();
    let alone = drawn(&editor).clone();
    let labels = hierarchy(&mut editor);
    assert!(labels.iter().any(|label| label == "Scene Root"));
    beside(&mut editor, "park.scene.json");

    assert_eq!(editor.open_scenes.not_drawn, None);
    assert_eq!(drawn(&editor).objects.len(), 2 * alone.objects.len());
    assert_eq!(drawn(&editor).objects[..alone.objects.len()], alone.objects);
    assert_eq!(drawn(&editor).lighting, alone.lighting);
    assert_eq!(drawn(&editor).sky, alone.sky);
    assert_eq!(editor.preview_world.len(), scene.objects.len());
    let labels = hierarchy(&mut editor);
    for expected in [
        "town.scene.json (active)",
        "park.scene.json",
        "Object of park.scene.json",
        "Lights and sky: town.scene.json",
        "Close park.scene.json",
    ] {
        assert!(
            labels.iter().any(|label| label == expected),
            "{expected}: {labels:?}"
        );
    }

    assert_eq!(editor.session.scene(), &scene);
    assert_eq!(editor.session.revision(), 0);
    assert!(!editor.session.is_dirty());
    assert!(editor.session.history_label(true).is_none());

    // An edit of the active scene keeps the other drawn after it.
    editor.command(Action::CreateCube);
    assert_eq!(drawn(&editor).objects.len(), 2 * alone.objects.len() + 1);
    editor.close_beside(0);
    assert_eq!(drawn(&editor).objects.len(), alone.objects.len() + 1);
    assert!(editor.open_scenes.is_empty());
    assert!(editor.open_scenes.view.is_none());
}

#[test]
fn a_scene_is_open_once_and_only_scenes_of_the_project_open() {
    let (folder, mut editor) = project(&["town.scene.json", "park.scene.json"]);
    let open = |editor: &mut ComponentWorkspace, path: PathBuf| {
        editor.open_beside(path.clone(), ComponentSession::open(path).unwrap())
    };
    let town = editor.path.clone();
    assert_eq!(
        open(&mut editor, town.clone()).unwrap_err(),
        "town.scene.json is already open."
    );
    beside(&mut editor, "park.scene.json");
    let again = town.with_file_name(".").join("park.scene.json");
    assert_eq!(
        open(&mut editor, again).unwrap_err(),
        "park.scene.json is already open."
    );
    let outside = folder.path().join("other.scene.json");
    write(&outside, "other", 0.0);
    assert_eq!(
        open(&mut editor, outside).unwrap_err(),
        Text::OpenScenesOtherProject.plain()
    );
    for number in 0..MAX_OPEN_SCENES - 2 {
        let path = town.with_file_name(format!("{number}.scene.json"));
        write(&path, "more", 0.0);
        open(&mut editor, path).unwrap();
    }
    let path = town.with_file_name("last.scene.json");
    write(&path, "last", 0.0);
    assert_eq!(
        open(&mut editor, path).unwrap_err(),
        Text::OpenScenesLimit.plain()
    );
}

#[test]
fn the_open_scenes_come_back_with_the_project_and_end_with_another_scene() {
    let (folder, mut editor) = project(&["town.scene.json", "park.scene.json", "mine.scene.json"]);
    beside(&mut editor, "park.scene.json");
    let town = editor.path.clone();
    let start = |file: &str| {
        let path = town.with_file_name(file);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor
    };
    let files = |editor: &ComponentWorkspace| -> Vec<String> {
        editor
            .open_scenes
            .others
            .iter()
            .map(|scene| scene.file().to_owned())
            .collect()
    };
    assert_eq!(files(&start("town.scene.json")), ["park.scene.json"]);
    assert_eq!(files(&start("park.scene.json")), ["town.scene.json"]);
    // A scene that is gone is named in the Console and left out.
    fs::remove_file(town.with_file_name("park.scene.json")).unwrap();
    assert!(files(&start("town.scene.json")).is_empty());
    write(&town.with_file_name("park.scene.json"), "park", 0.0);
    beside(&mut editor, "mine.scene.json");
    // Another scene chosen by itself ends the set.
    write(&town.with_file_name("new.scene.json"), "new", 0.0);
    assert!(files(&start("new.scene.json")).is_empty());
    assert!(files(&start("town.scene.json")).is_empty());
}

#[test]
fn a_file_changed_or_deleted_on_disk_refreshes_or_marks_the_scene() {
    let (_folder, mut editor) = project(&["town.scene.json", "park.scene.json"]);
    beside(&mut editor, "park.scene.json");
    let path = editor.path.with_file_name("park.scene.json");
    let place = |editor: &ComponentWorkspace| {
        let scene = editor.open_scenes.others[0].document.session.scene();
        scene.objects.last().unwrap().transform.translation[0]
    };
    editor.look_at_open_files();
    assert_eq!(place(&editor), 0.0);
    let world = drawn(&editor).objects.last().unwrap().transform.clone();

    write(&path, "park", 7.0);
    editor.look_at_open_files();
    assert_eq!(place(&editor), 7.0);
    assert_eq!(editor.open_scenes.others[0].on_disk, OnDisk::Same);
    assert_ne!(drawn(&editor).objects.last().unwrap().transform, world);

    // A file that does not open keeps what was shown.
    fs::write(&path, "{").unwrap();
    editor.look_at_open_files();
    assert_eq!(place(&editor), 7.0);
    assert!(matches!(
        editor.open_scenes.others[0].on_disk,
        OnDisk::Changed(Some(_))
    ));
    fs::remove_file(&path).unwrap();
    editor.look_at_open_files();
    assert_eq!(editor.open_scenes.others[0].on_disk, OnDisk::Missing);
    assert_eq!(place(&editor), 7.0);
    write(&path, "park", 9.0);
    editor.look_at_open_files();
    assert_eq!(place(&editor), 9.0);
    assert_eq!(editor.open_scenes.others[0].on_disk, OnDisk::Same);
}

#[test]
fn a_world_part_opens_its_scene_beside_the_active_one() {
    let (_folder, mut editor) = project(&["town.scene.json", "park.scene.json"]);
    editor.open_part_beside("park.scene.json");
    assert_eq!(editor.error, None);
    assert_eq!(editor.open_scenes.others[0].file(), "park.scene.json");
    assert_eq!(editor.active_file(), "town.scene.json");
    for refused in ["park.scene.json", "gone.scene.json"] {
        editor.error = None;
        editor.open_part_beside(refused);
        assert!(editor.error.is_some(), "{refused}");
    }
    assert_eq!(editor.open_scenes.others.len(), 1);
}
