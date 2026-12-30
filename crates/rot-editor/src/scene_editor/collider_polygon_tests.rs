//! Edit Collider on a Polygon: drag a point, click an edge to add one.
use super::*;
use crate::workspace::Action;
use glam::{DMat4, DVec3};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ComponentSession};
use rot_scene::{ColliderRole, ColliderShape, Outline, Scene, Session};

fn points(editor: &ComponentWorkspace) -> Vec<[f32; 2]> {
    let component = &editor.session.scene().objects[0].components.last().unwrap();
    let Component::Collider {
        shape: ColliderShape::Polygon { points, .. },
        ..
    } = &component.kind
    else {
        panic!("a polygon");
    };
    points.points().to_vec()
}

#[test]
fn polygon_points_drag_and_edges_add_one_undo_step_each() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("polygon.scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let object = &mut scene.objects[0];
    object.transform.scale = [2.0, 1.0, 1.0];
    object.components.push(ComponentInstance {
        id: "ramp".into(),
        enabled: true,
        kind: Component::Collider {
            role: ColliderRole::Blocker,
            offset: [0.0; 3],
            shape: ColliderShape::Polygon {
                points: Outline::new(&[[-1.0, -0.5], [1.0, -0.5], [1.0, 0.5]]).unwrap(),
                depth: 1.0,
            },
            friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
            bounciness: 0.0,
            one_way: None,
            material: None,
        },
    });
    let object_id = object.id.clone();
    let center = DVec3::from_array(object.transform.translation.map(f64::from));
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.select(Some(object_id.clone()));
    editor.toggle_collider_mode("ramp".into());
    editor.view.navigation.camera = Some(rot_render::CameraState {
        target: center.as_vec3().to_array(),
        yaw: 0.2,
        pitch: 0.15,
        distance: 6.0,
        orthographic: true,
    });
    editor.view.navigation.reset = false;
    let ctx = egui::Context::default();
    let draw = |editor: &mut ComponentWorkspace, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
    };
    draw(&mut editor, vec![]);
    let view = editor.capture.scene.view.unwrap();
    let camera = DMat4::from_cols_array_2d(&view.matrices.0.map(|col| col.map(f64::from)));
    let projection = DMat4::from_cols_array_2d(&view.matrices.1.map(|col| col.map(f64::from)));
    let world = editor.preview_world[0];
    // A local point of the outline on the screen.
    let pos = |[x, y]: [f64; 2]| {
        let ndc =
            (projection * camera).project_point3(world.transform_point3(DVec3::new(x, y, 0.0)));
        view.viewport_rect.center()
            + egui::vec2(
                ndc.x as f32 * view.viewport_rect.width() * 0.5,
                -ndc.y as f32 * view.viewport_rect.height() * 0.5,
            )
    };
    let button = |point, pressed| egui::Event::PointerButton {
        pos: point,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let drag = |editor: &mut ComponentWorkspace, from: [f64; 2], to: [[f64; 2]; 2]| {
        draw(editor, vec![egui::Event::PointerMoved(pos(from))]);
        draw(editor, vec![button(pos(from), true)]);
        assert!(editor.collider_tool.active(), "grabbed {from:?}");
        for step in to {
            draw(editor, vec![egui::Event::PointerMoved(pos(step))]);
        }
        draw(editor, vec![button(pos(to[1]), false)]);
        assert!(!editor.collider_tool.active());
    };
    let near =
        |a: [f32; 2], b: [f64; 2]| (f64::from(a[0]) - b[0]).hypot(f64::from(a[1]) - b[1]) < 0.01;

    // The top point moves up in one Undo step, through a middle position.
    let revision = editor.session.revision();
    drag(&mut editor, [1.0, 0.5], [[1.0, 0.8], [1.0, 1.0]]);
    assert_eq!(editor.session.revision(), revision + 1);
    assert!(
        near(points(&editor)[2], [1.0, 1.0]),
        "{:?}",
        points(&editor)
    );
    assert_eq!(editor.collider_inspector_state().point, Some(2));
    editor.command(Action::Undo);
    assert!(near(points(&editor)[2], [1.0, 0.5]));

    // Pressing the bottom edge's middle adds a point there, dragged down.
    let revision = editor.session.revision();
    drag(&mut editor, [0.0, -0.5], [[0.0, -0.7], [0.0, -0.9]]);
    assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
    let added = points(&editor);
    assert_eq!(added.len(), 4);
    assert!(near(added[1], [0.0, -0.9]), "{added:?}");
    assert_eq!(editor.collider_inspector_state().point, Some(1));

    // Dragged so that edges would cross, the point stops where the outline
    // was last valid.
    drag(&mut editor, [0.0, -0.9], [[0.0, -0.2], [0.0, 1.0]]);
    let held = points(&editor);
    assert!(near(held[1], [0.0, -0.2]), "{held:?}");
    rot_scene::Outline::new(&held).unwrap().validate().unwrap();
    editor.command(Action::Undo);
    editor.command(Action::Undo);
    assert_eq!(points(&editor).len(), 3);
}
