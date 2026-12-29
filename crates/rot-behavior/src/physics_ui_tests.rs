//! What a frame of Play says stands in front of its Canvases in the world.
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::game_ui::{world::UiWorldCanvas, UiButton, UiCanvas, UiRect};
use rot_scene::ColliderRole;

use super::super::tests::{base_scene, box_object};
use crate::{Engine, Limits};
use glam::DVec3;

/// A canvas at the origin seen from Z = 4, with a wall at Z = 2, a sensor at
/// Z = 3, a box the camera is in, and one farther than the Reach.
fn scene(reach: f32) -> ComponentScene {
    let part = |id: &str, kind| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    };
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    let mut panel = box_object("panel", [0.0; 3], [1.0; 3], None);
    panel.components = vec![part(
        "panel-canvas",
        Component::UiCanvas(UiCanvas {
            world: Some(UiWorldCanvas {
                reach,
                ..Default::default()
            }),
            ..Default::default()
        }),
    )];
    let mut open = box_object("open", [0.0; 3], [1.0; 3], None);
    open.parent = Some("panel".into());
    open.components = vec![
        part("open-rect", Component::UiRect(UiRect::default())),
        part("open-button", Component::UiButton(UiButton::default())),
    ];
    let mut glass = box_object("glass", [0.0, 0.0, 3.0], [5.0, 5.0, 0.1], None);
    if let Component::Collider { role, .. } = &mut glass.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    scene.objects.extend([
        panel,
        open,
        glass,
        box_object("wall", [2.0, 0.0, 2.0], [1.0, 5.0, 0.1], None),
        box_object("player", [0.0, 0.0, 4.0], [0.5; 3], None),
        box_object("far", [0.0, 0.0, -80.0], [5.0, 5.0, 0.1], None),
    ]);
    scene
}

#[test]
fn a_solid_collider_blocks_the_pointers_ray_and_a_sensor_or_the_player_does_not() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene(10.0), 0).unwrap();
    for _ in 0..2 {
        let frame = runtime.draw_frame().ui_world().unwrap().clone();
        let blocker = frame.blocker.as_ref().unwrap();
        let blocks = |x: f64, distance: f64, layers: u32| {
            blocker.blocks(DVec3::new(x, 0.0, 4.0), DVec3::NEG_Z, distance, layers)
        };
        assert!(blocks(2.0, 3.9, u32::MAX), "the wall");
        assert!(!blocks(2.0, 1.0, u32::MAX), "it is behind that");
        assert!(!blocks(2.0, 3.9, !1), "its layer is not one of these");
        assert!(!blocks(0.0, 3.9, u32::MAX), "the sensor, and from inside");
        assert!(!blocks(0.0, 200.0, u32::MAX), "too far to be asked about");
        engine.step(&mut runtime).unwrap();
    }
}

#[test]
fn a_canvas_out_of_reach_of_the_pointer_costs_no_colliders() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene(0.0), 0).unwrap();
    assert!(runtime.draw_frame().ui_world().unwrap().blocker.is_none());
}
