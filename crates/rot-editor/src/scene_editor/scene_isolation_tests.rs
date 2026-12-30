use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, Geometry, ObjectNode,
};
use rot_scene::{LightKind, Scene, Session, Transform};

fn object(id: &str, parent: Option<&str>, x: f32, kind: Component) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform {
            translation: [x, 0.0, 0.0],
            ..Transform::default()
        },
        components: vec![ComponentInstance {
            id: format!("{id}-part"),
            enabled: true,
            kind,
        }],
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

fn cube() -> Component {
    Component::MeshRenderer {
        geometry: Geometry::Cube,
        tint: [1.0; 4],
        material: None,
        lod_levels: Vec::new(),
        cross_fade: false,
        shapes: Default::default(),
        cast_shadows: Default::default(),
        is_static: false,
    }
}

struct Fixture {
    _folder: tempfile::TempDir,
    path: std::path::PathBuf,
    editor: ComponentWorkspace,
}

fn fixture() -> Fixture {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scene.scene.json");
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("isolate")).unwrap()).unwrap();
    scene.objects = vec![
        object(
            "lamp",
            None,
            0.0,
            Component::Light {
                color: [1.0; 3],
                intensity: 2.0,
                kind: LightKind::Point {
                    range: 8.0,
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        ),
        object("floor", None, 10.0, cube()),
        object("box", Some("floor"), -10.0, cube()),
        object("lid", Some("box"), 1.0, cube()),
        object("far", None, 30.0, cube()),
    ];
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    Fixture {
        _folder: folder,
        path,
        editor,
    }
}

fn drawn(editor: &ComponentWorkspace) -> Vec<String> {
    let mut ids: Vec<_> = editor
        .preview
        .as_ref()
        .unwrap()
        .scene()
        .objects
        .iter()
        .map(|object| object.id.clone())
        .collect();
    ids.sort();
    ids
}

fn select(editor: &mut ComponentWorkspace, ids: &[&str]) {
    editor.selection = ids.iter().map(|id| (*id).to_owned()).collect();
}

/// The id picked at the middle of a view looking straight down at `x`.
fn pick_over(editor: &ComponentWorkspace, x: f32) -> Option<String> {
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
    let camera = rot_render::CameraState {
        target: [x, 0.0, 0.0],
        yaw: 0.0,
        pitch: 1.2,
        distance: 6.0,
        orthographic: false,
    };
    editor.preview.as_ref().unwrap().pick_at(
        &editor.meshes,
        camera.matrices(rect.aspect_ratio()).unwrap(),
        rect,
        rect.center(),
    )
}

#[test]
fn isolation_shows_the_selection_and_children_keeps_lights_and_blocks_picking() {
    let Fixture {
        _folder: _keep,
        mut editor,
        path,
    } = fixture();
    let saved = std::fs::read(&path).unwrap();
    assert_eq!(pick_over(&editor, 30.0).as_deref(), Some("far"));
    // A child whose parent is left out is still isolated with its children.
    select(&mut editor, &["box"]);
    editor.command(Action::IsolateSelection);
    assert!(editor.isolating());
    assert_eq!(drawn(&editor), ["box", "lid"]);
    // The lamp draws nothing but still lights the view.
    let lighting = &editor.preview.as_ref().unwrap().scene().lighting;
    assert!(lighting.light("lamp-part").is_some());
    assert_eq!(pick_over(&editor, 30.0), None);
    // Icons, outlines and tools read the same flags as Hide in Viewport, but
    // the Hierarchy's eye stays as it was.
    for (index, object) in editor.session.scene().objects.iter().enumerate() {
        let shown = matches!(object.id.as_str(), "box" | "lid");
        assert_eq!(editor.view_flags[index].hidden, !shown, "{}", object.id);
        assert!(!editor.view_flags[index].eye);
    }
    // Not a scene edit: no revision, no history, nothing saved changes.
    assert_eq!(editor.session.revision(), 0);
    assert_eq!(editor.session.history_position(), (0, 0));
    assert!(!editor.session.is_dirty());
    assert!(editor.save());
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    assert!(editor
        .workspace
        .scene_view(&path)
        .unwrap()
        .hidden
        .is_empty());

    editor.command(Action::ExitIsolation);
    assert!(!editor.isolating());
    assert_eq!(drawn(&editor), ["box", "far", "floor", "lid"]);
    assert_eq!(pick_over(&editor, 30.0).as_deref(), Some("far"));
}

#[test]
fn isolation_follows_new_objects_and_selection_undo_and_hide_in_viewport() {
    let Fixture {
        _folder: _keep,
        mut editor,
        ..
    } = fixture();
    select(&mut editor, &["far"]);
    editor.command(Action::IsolateSelection);
    // Changing the selection in the Hierarchy keeps the isolated set.
    select(&mut editor, &["floor"]);
    editor.refresh_view();
    assert_eq!(drawn(&editor), ["far"]);
    // An object created while isolated joins the isolated set.
    editor.command(Action::CreateCube);
    let created = editor.session.scene().objects.last().unwrap().id.clone();
    let mut expected = vec!["far".to_owned(), created.clone()];
    expected.sort();
    assert_eq!(drawn(&editor), expected);
    // Undo and Redo are scene history; isolation is not part of it.
    editor.command(Action::Undo);
    assert!(editor.isolating());
    assert_eq!(drawn(&editor), ["far"]);
    editor.command(Action::Redo);
    assert_eq!(drawn(&editor), expected);
    // Hide in Viewport still hides an isolated object.
    editor.set_view_flag(
        crate::scene_editor::component_view::Flag::Hidden,
        true,
        vec!["far".into()],
    );
    assert_eq!(drawn(&editor), std::slice::from_ref(&created));
    let far = editor
        .session
        .scene()
        .objects
        .iter()
        .position(|object| object.id == "far")
        .unwrap();
    assert!(editor.view_flags[far].eye && editor.view_flags[far].hidden);
    editor.set_view_flag(
        crate::scene_editor::component_view::Flag::Hidden,
        false,
        vec!["far".into()],
    );
    // Deleting the last isolated objects ends the isolation.
    select(&mut editor, &["far", &created]);
    editor.command(Action::Delete);
    assert!(!editor.isolating());
    assert_eq!(drawn(&editor), ["box", "floor", "lid"]);
}

#[test]
fn isolating_needs_a_selection_and_a_reopened_scene_starts_without_it() {
    let Fixture {
        _folder: _keep,
        mut editor,
        path,
    } = fixture();
    select(&mut editor, &[]);
    assert_eq!(editor.isolate_refusal(), Some(Text::IsolateSelectNothing));
    editor.command(Action::IsolateSelection);
    assert!(!editor.isolating());
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::IsolateSelectNothing.plain())
    );
    select(&mut editor, &["lid"]);
    editor.command(Action::IsolateSelection);
    assert!(editor.isolating());
    // Opening a scene makes a new workspace; nothing carries isolation over.
    let reopened = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    assert!(!reopened.isolating());
    assert_eq!(drawn(&reopened), ["box", "far", "floor", "lid"]);
}
