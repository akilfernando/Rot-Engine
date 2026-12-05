use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, Geometry, ObjectNode,
};
use rot_scene::{Scene, Session, Transform};

fn object(id: &str, parent: Option<&str>, transform: Transform) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform,
        components: vec![ComponentInstance {
            id: format!("{id}-mesh"),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cast_shadows: Default::default(),
            },
        }],
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

const CAMERA: CameraState = CameraState {
    target: [3.0, 2.0, 1.0],
    yaw: 0.7,
    pitch: 0.3,
    distance: 6.0,
    orthographic: false,
};

fn editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
    let path = folder.path().join("scene.scene.json");
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("view")).unwrap()).unwrap();
    scene.objects = vec![
        object(
            "rig",
            None,
            Transform {
                translation: [4.0, 1.0, -2.0],
                rotation: [-0.4, 0.5, 0.2],
                scale: [2.0, 2.0, 2.0],
            },
        ),
        object(
            "child",
            Some("rig"),
            Transform {
                translation: [1.0, 0.5, 0.0],
                rotation: [0.3, 0.0, 0.0],
                scale: [0.5, 1.0, 1.5],
            },
        ),
        object(
            "lamp",
            None,
            Transform {
                translation: [0.0, 0.0, 5.0],
                ..Transform::default()
            },
        ),
    ];
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path, ComponentSession::new(scene).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.navigation.camera = Some(CAMERA);
    editor
}

fn world(editor: &ComponentWorkspace, id: &str) -> DMat4 {
    let index = editor
        .session
        .scene()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap();
    editor.preview_world[index]
}

fn select(editor: &mut ComponentWorkspace, ids: &[&str]) {
    editor.selection = ids.iter().map(|id| (*id).to_owned()).collect();
}

#[test]
fn move_to_view_puts_a_rotated_and_scaled_parents_child_at_the_pivot_in_one_step() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (_, _, pivot) = view_pose(CAMERA).unwrap();
    let before = editor.session.scene().clone();
    let child_rotation = world(&editor, "child").to_scale_rotation_translation();
    select(&mut editor, &["child"]);
    editor.command(Action::MoveToView);
    assert_eq!(editor.error, None);
    let moved = world(&editor, "child");
    assert!((moved.w_axis.truncate() - pivot).length() < 1e-5, "{moved}");
    // Only the position changed: the world rotation and scale are kept.
    let after = moved.to_scale_rotation_translation();
    assert!((after.0 - child_rotation.0).length() < 1e-5);
    assert!(after.1.abs_diff_eq(child_rotation.1, 1e-5));
    assert_eq!(editor.session.revision(), 1);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::MoveToView.plain())
    );
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before);
}

#[test]
fn move_to_view_keeps_a_group_together_around_its_centre() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (_, _, pivot) = view_pose(CAMERA).unwrap();
    let gap = world(&editor, "lamp").w_axis - world(&editor, "child").w_axis;
    // The rig carries its child, so the child counts once, under the rig.
    select(&mut editor, &["rig", "child", "lamp"]);
    let rig = world(&editor, "rig").w_axis.truncate();
    let lamp = world(&editor, "lamp").w_axis.truncate();
    editor.command(Action::MoveToView);
    assert_eq!(editor.error, None);
    let centre =
        (world(&editor, "rig").w_axis.truncate() + world(&editor, "lamp").w_axis.truncate()) / 2.0;
    assert!((centre - pivot).length() < 1e-5);
    assert!(
        (world(&editor, "lamp").w_axis - world(&editor, "child").w_axis - gap).length() < 1e-5
    );
    assert!(
        ((world(&editor, "lamp").w_axis.truncate() - lamp)
            - (world(&editor, "rig").w_axis.truncate() - rig))
            .length()
            < 1e-5
    );
    assert_eq!(editor.session.revision(), 1);
}

#[test]
fn align_with_view_gives_a_child_the_views_position_and_rotation() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    // A uniformly scaled, rotated parent keeps directions exact.
    let (eye, rotation, _) = view_pose(CAMERA).unwrap();
    select(&mut editor, &["child"]);
    editor.command(Action::AlignWithView);
    assert_eq!(editor.error, None);
    let aligned = world(&editor, "child");
    assert!((aligned.w_axis.truncate() - eye).length() < 1e-5);
    let (_, world_rotation, _) = aligned.to_scale_rotation_translation();
    assert!(
        world_rotation.abs_diff_eq(rotation, 1e-5) || world_rotation.abs_diff_eq(-rotation, 1e-5),
        "{world_rotation} {rotation}"
    );
    // The object looks where the view looks.
    let (view, _) = CAMERA.matrices(1.0).unwrap();
    let forward = -Mat4::from_cols_array_2d(&view)
        .inverse()
        .z_axis
        .truncate()
        .as_dvec3();
    let looks = -aligned.z_axis.truncate().normalize();
    assert!((looks - forward.normalize()).length() < 1e-5);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::AlignWithView.plain())
    );
    let aligned_scene = editor.session.scene().clone();
    editor.command(Action::Undo);
    editor.command(Action::Redo);
    assert_eq!(editor.session.scene(), &aligned_scene);
    assert_eq!(editor.session.history_position(), (1, 1));
}

#[test]
fn both_commands_refuse_with_a_reason() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let before = editor.session.scene().clone();
    select(&mut editor, &[]);
    for action in [Action::MoveToView, Action::AlignWithView] {
        assert_eq!(
            editor.view_move_refusal(action),
            Some(Text::ViewMoveSelect)
        );
        editor.command(action);
        assert_eq!(editor.error.as_deref(), Some(Text::ViewMoveSelect.plain()));
    }
    select(&mut editor, &["rig", "lamp"]);
    assert_eq!(editor.view_move_refusal(Action::MoveToView), None);
    editor.command(Action::AlignWithView);
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::AlignWithViewOne.plain())
    );
    assert_eq!(editor.session.scene(), &before);
    assert_eq!(editor.session.revision(), 0);
}
