use super::*;
use crate::workspace::Workspace;
use eframe::egui;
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
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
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
    editor.view.navigation.camera = Some(CAMERA);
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
    assert!((world(&editor, "lamp").w_axis - world(&editor, "child").w_axis - gap).length() < 1e-5);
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
        assert_eq!(editor.view_move_refusal(action), Some(Text::ViewMoveSelect));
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

const RUNNER: &str = r#"return {
    on_update = function(transform, _, _, host)
        transform.translation[1] = 40
        host.self:set_transform(transform)
    end,
}"#;

/// Frame Selected during Play fits the object where the running game has
/// it this frame, not where the scene file puts it; framing from a preset
/// direction and both move commands still wait for Stop.
#[test]
fn frame_selected_in_play_frames_the_running_pose() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("runner.lua"), RUNNER).unwrap();
    let path = folder.path().join("play.scene.json");
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("play")).unwrap()).unwrap();
    let mut runner = object("runner", None, Transform::default());
    runner.components.push(
        serde_json::from_value(serde_json::json!({
            "id":"runner-script","enabled":true,"type":"script","source_kind":"asset",
            "binding":{"object_id":"runner","enabled":true,"source_id":"runner","properties":{}}
        }))
        .unwrap(),
    );
    scene.objects = vec![runner, object("still", None, Transform::default())];
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
    store.import("runner", "runner.lua").unwrap();
    editor.assets = Some(store);
    editor.view.aspect = Some(1.5);
    editor.selection = ["runner".to_owned()].into_iter().collect();
    let authored = editor.frame_objects(None, None).unwrap();
    assert!(authored.target[0].abs() < 1.0, "{authored:?}");

    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |editor: &mut ComponentWorkspace| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
    };
    editor.command(Action::Play);
    frame(&mut editor);
    // The running game advances while the Game view is drawn.
    editor.show_pane(super::super::Pane::Game, false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let running = loop {
        frame(&mut editor);
        // No Scene view is drawn here; give framing its shape.
        editor.view.aspect = Some(1.5);
        let shown = editor
            .runtime
            .displayed_frame()
            .is_some_and(|shown| shown.draw_frame.is_some());
        if let Some(camera) = shown
            .then(|| editor.frame_objects(None, None).ok())
            .flatten()
            .filter(|camera| camera.target[0] > 39.0)
        {
            break camera;
        }
        let attempt = editor.frame_objects(None, None);
        assert!(
            std::time::Instant::now() < deadline,
            "{} {attempt:?}",
            editor.runtime.status
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert!(editor.runtime.in_play_mode());
    assert!((running.target[0] - 40.0).abs() < 1.0, "{running:?}");
    assert_eq!(editor.view.navigation.camera, Some(running));
    // The scene file is untouched by the running pose and by framing.
    assert_eq!(editor.session.revision(), 0);
    assert_eq!(
        editor.session.scene().objects[0].transform.translation,
        [0.0; 3]
    );
    assert_eq!(
        editor.frame_objects(None, Some(rot_render::ViewPreset::Top)),
        Err("Stop Play to frame scene objects.")
    );
    assert_eq!(
        editor.view_move_refusal(Action::MoveToView),
        Some(Text::ViewMoveStopPlay)
    );
    editor.command(Action::Play);
    frame(&mut editor);
}
