use super::*;
use crate::behavior_worker::{Frame, RunKey};
use crate::workspace::Workspace;
use rot_scene::component_scene::{
    ComponentInstance, ComponentScene, ComponentSession, Geometry, ObjectNode,
};
use rot_scene::{PlayerAnchor, PlayerView, Scene, Session};
use serde_json::json;
use std::time::{Duration, Instant};

/// Looks down at the top of the floor (y = 2) at (3, 2, -1).
const VIEW: CameraState = CameraState {
    target: [3.0, 2.0, -1.0],
    yaw: 0.4,
    pitch: 0.9,
    distance: 12.0,
    orthographic: false,
};

/// The controller's feet are 0.7 below its origin: offset 0.2, height 1.8.
const FEET: f64 = 0.2 - 0.9;

fn node(id: &str, translation: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: Transform {
            translation,
            ..Transform::default()
        },
        components,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

fn cube(id: &str) -> ComponentInstance {
    ComponentInstance {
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
    }
}

fn component(value: serde_json::Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

/// A cube 20 wide whose top is at y = 2, with a box collider.
fn floor() -> ObjectNode {
    let mut floor = node(
        "floor",
        [0.0, 1.5, 0.0],
        vec![
            cube("floor"),
            component(
                json!({"id": "floor-collider", "enabled": true, "type": "collider",
                "role": "blocker", "offset": [0.0, 0.0, 0.0],
                "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}}),
            ),
        ],
    );
    floor.transform.scale = [20.0, 1.0, 20.0];
    floor
}

/// A cube with a Character Controller; its feet are at `FEET`.
fn hero(id: &str, at: [f32; 3]) -> ObjectNode {
    node(
        id,
        at,
        vec![
            cube(id),
            component(json!({"id": format!("{id}-cc"), "enabled": true,
                "type": "character_controller", "radius": 0.3, "height": 1.8,
                "offset": [0.0, 0.2, 0.0], "slope_limit_degrees": 45.0, "step_height": 0.3,
                "skin_width": 0.02, "snap_to_ground": 0.0})),
        ],
    )
}

fn camera(view: CameraView) -> ObjectNode {
    node(
        "camera",
        [0.0, 4.0, 10.0],
        vec![ComponentInstance {
            id: "camera-view".into(),
            enabled: true,
            kind: Component::Camera {
                view,
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        }],
    )
}

fn orbit(anchor: PlayerAnchor) -> CameraView {
    CameraView::Orbit(PlayerView {
        anchor,
        yaw: 0.0,
        pitch: 0.3,
        distance: 6.0,
        vertical_fov_degrees: 50.0,
        confine: None,
    })
}

struct Rig {
    folder: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new(objects: Vec<ObjectNode>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("level.scene.json");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        scene.gameplay_camera = None;
        scene.objects = objects;
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor.refresh();
        editor.view.navigation.camera = Some(VIEW);
        editor.view.aspect = Some(1.5);
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        Self {
            folder,
            editor,
            ctx,
            time: 0.0,
        }
    }

    fn saved_bytes(&self) -> Vec<u8> {
        std::fs::read(self.folder.path().join("level.scene.json")).unwrap()
    }

    fn frame(&mut self) {
        self.time += 1.0 / 60.0;
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(self.time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
    }

    /// The first current Play frame of a run other than `after`.
    fn first_frame(&mut self, after: Option<RunKey>) -> Frame {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.frame();
            if let Some(frame) = self.editor.live_inspector_frame().filter(|frame| {
                Some(frame.key) != after && frame.component_world_matrices.is_some()
            }) {
                if self.editor.runtime.in_play_mode() && self.editor.runtime.is_playing() {
                    return frame.clone();
                }
            }
            assert!(
                Instant::now() < deadline,
                "{} {:?}",
                self.editor.runtime.status,
                self.editor.error
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn stop(&mut self) {
        self.editor.command(Action::Play);
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.editor.runtime.in_play_mode() {
            self.frame();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frame();
    }
}

fn position(frame: &Frame, id: &str) -> DVec3 {
    let scene = frame.component_scene.as_ref().unwrap();
    let index = scene.objects.iter().position(|o| o.id == id).unwrap();
    frame.component_world_matrices.as_ref().unwrap()[index]
        .w_axis
        .truncate()
}

fn near(a: DVec3, b: [f64; 3]) -> bool {
    (a - DVec3::from_array(b)).length() < 1e-3
}

#[test]
fn the_controller_starts_on_the_surface_under_the_view_and_the_scene_is_unchanged() {
    // The player stands under the view centre, so its own cube would be
    // the first surface if it were not ignored.
    let mut rig = Rig::new(vec![floor(), hero("hero", [3.0, 2.7, -1.0])]);
    rig.editor.view.navigation.camera = Some(VIEW);
    let saved = rig.saved_bytes();
    rig.editor.command(Action::PlayFromSceneView);
    assert_eq!(rig.editor.error, None);
    let frame = rig.first_frame(None);
    let start = position(&frame, "hero");
    assert!(near(start, [3.0, 2.0 - FEET, -1.0]), "{start:?}");
    assert_eq!(
        rig.editor.play_from_view_refusal(),
        Some(Text::PlayFromViewStopPlay)
    );

    rig.stop();
    assert_eq!(rig.editor.session.revision(), 0);
    assert!(!rig.editor.session.is_dirty());
    assert_eq!(rig.saved_bytes(), saved);

    // Plain Play starts where the scene puts the player.
    rig.editor.command(Action::Play);
    let plain = rig.first_frame(Some(frame.key));
    let start = position(&plain, "hero");
    assert!(near(start, [3.0, 2.7, -1.0]), "{start:?}");
    rig.stop();
    assert_eq!(rig.saved_bytes(), saved);
}

#[test]
fn the_followed_object_moves_restarts_keep_the_start_and_apply_keeps_the_saved_one() {
    let mut rig = Rig::new(vec![
        floor(),
        hero("hero", [-6.0, 2.9, -6.0]),
        hero("sidekick", [6.0, 2.9, 6.0]),
        camera(orbit(PlayerAnchor::Follow {
            target_id: "sidekick".into(),
            offset: [0.0; 3],
        })),
    ]);
    rig.editor.command(Action::PlayFromSceneView);
    assert_eq!(rig.editor.error, None);
    let frame = rig.first_frame(None);
    assert!(near(position(&frame, "sidekick"), [3.0, 2.0 - FEET, -1.0]));
    assert!(near(position(&frame, "hero"), [-6.0, 2.9, -6.0]));

    // A structural edit during Play restarts it at the same start.
    rig.editor.command(Action::CreateCube);
    let restarted = rig.first_frame(Some(frame.key));
    assert_eq!(restarted.component_scene.as_ref().unwrap().objects.len(), 5);
    assert!(near(
        position(&restarted, "sidekick"),
        [3.0, 2.0 - FEET, -1.0]
    ));

    // Apply to Scene copies other Play values but not the moved start.
    let index = 2;
    let saved = rig.editor.session.scene().objects[index].clone();
    assert_eq!(saved.id, "sidekick");
    let live = super::super::component_live::effective_live_object(&restarted, index).unwrap();
    let merged = super::super::component_live::merge_live_into_authored(&saved, &live);
    assert_ne!(merged.transform, saved.transform);
    let warnings = rig.editor.console.count(crate::console::Level::Warning);
    rig.editor.apply_play_values(vec![merged]);
    assert_eq!(rig.editor.session.scene().objects[index], saved);
    assert_eq!(
        rig.editor.console.count(crate::console::Level::Warning),
        warnings + 1
    );
    rig.stop();
}

#[test]
fn with_no_controller_the_first_game_frame_has_the_scene_view_pose() {
    let fixed = orbit(PlayerAnchor::Fixed { position: [0.0; 3] });
    let mut rig = Rig::new(vec![floor(), camera(fixed.clone())]);
    let saved = rig.saved_bytes();
    rig.editor.command(Action::PlayFromSceneView);
    assert_eq!(rig.editor.error, None);
    let frame = rig.first_frame(None);
    let pose = frame.transform_camera().expect("a Transform camera pose");
    let (eye, rotation, _) = view_pose(VIEW).unwrap();
    let forward = rotation * -DVec3::Z;
    assert!(
        near(DVec3::from_array(pose.eye.map(f64::from)), eye.to_array()),
        "{pose:?} {eye:?}"
    );
    assert!(
        near(
            DVec3::from_array(pose.forward.map(f64::from)),
            forward.to_array()
        ),
        "{pose:?} {forward:?}"
    );
    rig.stop();
    assert_eq!(rig.saved_bytes(), saved);
    let Component::Camera { view, .. } = &rig.editor.session.scene().objects[1].components[0].kind
    else {
        panic!("camera");
    };
    assert_eq!(view, &fixed);
}

#[test]
fn several_controllers_and_no_target_move_the_camera_with_a_warning() {
    let mut rig = Rig::new(vec![
        floor(),
        hero("hero", [-6.0, 2.9, -6.0]),
        hero("sidekick", [6.0, 2.9, 6.0]),
        camera(CameraView::transform_perspective(60.0)),
    ]);
    let start = rig.editor.play_start_from_view().unwrap();
    assert_eq!(start.note, Some(Text::PlayFromViewWhichPlayer.plain()));
    assert_eq!(start.transforms.len(), 1);
    assert_eq!(start.transforms[0].0, "camera");
    let Some((id, CameraView::Transform(TransformLens::Perspective(lens)))) = &start.camera else {
        panic!("{start:?}");
    };
    assert_eq!(id, "camera-view");
    assert_eq!(lens.vertical_fov_degrees, 60.0, "the camera's lens is kept");

    rig.editor.command(Action::PlayFromSceneView);
    let frame = rig.first_frame(None);
    assert!(near(position(&frame, "hero"), [-6.0, 2.9, -6.0]));
    assert!(
        rig.editor
            .console
            .entries()
            .any(|entry| entry.text.contains(Text::PlayFromViewWhichPlayer.plain())),
        "{:?}",
        rig.editor
            .console
            .entries()
            .map(|entry| &entry.text)
            .collect::<Vec<_>>()
    );
    rig.stop();
}

#[test]
fn in_2d_the_player_takes_the_pivot_x_and_y_and_keeps_its_z() {
    let mut rig = Rig::new(vec![hero("hero", [0.0, 0.0, -2.0])]);
    rig.editor.view.navigation.flat_view = true;
    rig.editor.view.navigation.camera = Some(CameraState {
        target: [5.0, 3.0, 0.0],
        yaw: 0.0,
        pitch: 0.0,
        distance: 10.0,
        orthographic: true,
    });
    rig.editor.command(Action::PlayFromSceneView);
    assert_eq!(rig.editor.error, None);
    let frame = rig.first_frame(None);
    let start = position(&frame, "hero");
    assert!(near(start, [5.0, 3.0, -2.0]), "{start:?}");
    rig.stop();
}

#[test]
fn an_armed_recording_or_a_missing_scene_view_refuses() {
    let mut rig = Rig::new(vec![floor(), hero("hero", [0.0, 2.7, 0.0])]);
    rig.editor
        .runtime
        .arm_input_recording(crate::behavior_ui::RecordingArm {
            path: rig.folder.path().join("level.scene.json"),
            revision: 0,
            assets: None,
            case_bytes: 0,
            expected_physics: Default::default(),
        })
        .unwrap();
    rig.editor.command(Action::PlayFromSceneView);
    assert_eq!(
        rig.editor.error.as_deref(),
        Some(Text::PlayFromViewRecording.plain())
    );
    for _ in 0..3 {
        rig.frame();
    }
    assert!(!rig.editor.runtime.in_play_mode());

    rig.editor.runtime.cancel_recording_arm();
    rig.editor.view.navigation.camera = None;
    assert_eq!(
        rig.editor.play_from_view_refusal(),
        Some(Text::ViewMoveOpenScene)
    );
}
