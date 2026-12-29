use super::*;
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, ObjectNode,
};
use rot_scene::{ComponentDrawPlan, Scene, SceneDrawFrame, Session, Transform};

fn camera(id: &str, output: Option<CameraOutput>, aspect: Option<f32>) -> ObjectNode {
    let view = CameraView::transform_perspective_with_lens(50.0, aspect, None);
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: None,
        enabled: true,
        transform: Transform::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: vec![ComponentInstance {
            id: format!("{id}-camera"),
            enabled: true,
            kind: Component::Camera {
                view,
                priority: i32::from(id == "main"),
                output,
                post_processing: Default::default(),
                hidden_layers: u32::from(id == "inset"),
            },
        }],
    }
}

fn draw(objects: Vec<ObjectNode>) -> SceneDrawFrame {
    let session = Session::new(Scene::empty("views")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = objects;
    ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap()
}

fn viewport(rect: [f32; 4], primary: bool, order: i32) -> Option<CameraOutput> {
    Some(CameraOutput::Viewport {
        rect,
        primary,
        order,
    })
}

const SCREEN: egui::Rect = egui::Rect {
    min: egui::pos2(10.0, 20.0),
    max: egui::pos2(810.0, 420.0),
};

#[test]
fn one_camera_has_the_picture_inside_its_bars() {
    let frame = draw(vec![camera("main", None, Some(1.0))]);
    let views = game_ui_views(&frame, SCREEN, 1.0, frame.camera_pose());
    let [view] = &views[..] else {
        panic!("{views:?}")
    };
    assert!(view.primary && !view.hides("anything"));
    assert_eq!(view.rect.min, egui::pos2(210.0, 20.0));
    assert_eq!(view.rect.size(), egui::vec2(400.0, 400.0));
    assert_eq!(view.screen().aspect, 1.0);
}

#[test]
fn views_come_as_they_are_drawn_with_the_layers_each_hides() {
    let frame = draw(vec![
        camera("main", viewport([0.0, 0.0, 1.0, 1.0], true, 0), None),
        camera(
            "inset",
            viewport([0.75, 0.5, 0.25, 0.5], false, 2),
            Some(1.0),
        ),
        camera("under", viewport([0.0, 0.0, 0.5, 0.5], false, -1), None),
    ]);
    let views = game_ui_views(&frame, SCREEN, 1.0, frame.camera_pose());
    let cameras: Vec<_> = views.iter().map(|view| view.camera.as_deref()).collect();
    assert_eq!(
        cameras,
        [
            Some("under-camera"),
            Some("main-camera"),
            Some("inset-camera")
        ]
    );
    // Top right in the picture, whose viewport is measured from the bottom.
    assert_eq!(views[2].rect.min, egui::pos2(610.0, 20.0));
    assert_eq!(views[2].rect.size(), egui::vec2(200.0, 200.0));
    assert!(views[2].hides("anything") && !views[1].hides("anything"));
}
