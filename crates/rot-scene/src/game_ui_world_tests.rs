use super::*;
use crate::component_scene::{Component, ComponentInstance, ObjectNode};
use crate::game_ui::{UiButton, UiRect, UiText};
use crate::Transform;
use glam::{DQuat, EulerRot};

fn part(id: String, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id,
        enabled: true,
        kind,
    }
}

fn node(id: &str, parent: Option<&str>, kinds: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        components: kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| part(format!("{id}-{index}"), kind))
            .collect(),
    }
}

fn canvas(world: Option<UiWorldCanvas>) -> Component {
    Component::UiCanvas(UiCanvas {
        world,
        ..UiCanvas::default()
    })
}

/// A HUD with a label, and a door whose panel has a button.
fn scene() -> ComponentScene {
    let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    let mut door = node("door", None, Vec::new());
    door.transform.translation = [3.0, 1.0, -2.0];
    door.transform.scale = [2.0, 1.0, 1.0];
    scene.objects = vec![
        node("hud", None, vec![canvas(None)]),
        node(
            "score",
            Some("hud"),
            vec![
                Component::UiRect(UiRect::default()),
                Component::UiText(UiText::default()),
            ],
        ),
        door,
        node(
            "panel",
            Some("door"),
            vec![canvas(Some(UiWorldCanvas::default()))],
        ),
        node(
            "open",
            Some("panel"),
            vec![
                Component::UiRect(UiRect::default()),
                Component::UiButton(UiButton::default()),
            ],
        ),
    ];
    scene
}

fn world_matrices(scene: &ComponentScene) -> Vec<DMat4> {
    let mut world: Vec<DMat4> = Vec::new();
    for object in &scene.objects {
        let own = &object.transform;
        let own = DMat4::from_scale_rotation_translation(
            glam::Vec3::from_array(own.scale).as_dvec3(),
            DQuat::IDENTITY,
            glam::Vec3::from_array(own.translation).as_dvec3(),
        );
        let parent = object.parent.as_ref().map(|parent| {
            let index = scene.objects.iter().position(|other| other.id == *parent);
            world[index.unwrap()]
        });
        world.push(parent.unwrap_or(DMat4::IDENTITY) * own);
    }
    world
}

fn looking(eye: DVec3, at: DVec3) -> UiWorldView {
    UiWorldView::new(eye, at - eye, DVec3::Y, true).unwrap()
}

#[test]
fn a_screen_canvas_saves_no_new_field_and_a_world_one_comes_back() {
    let screen = serde_json::to_value(UiCanvas::default()).unwrap();
    assert_eq!(
        screen,
        serde_json::json!({"sort_order": 0, "reference_height": 1080.0})
    );
    let world = UiCanvas {
        world: Some(UiWorldCanvas::default()),
        ..UiCanvas::default()
    };
    let saved = serde_json::to_value(&world).unwrap();
    // Only what differs from the plain surface is written.
    let fields: Vec<_> = saved["world"].as_object().unwrap().keys().collect();
    assert_eq!(fields, ["pixels_per_metre", "reach", "size"]);
    assert_eq!(serde_json::from_value::<UiCanvas>(saved).unwrap(), world);
    let turned = UiCanvas {
        world: Some(UiWorldCanvas {
            face_camera: UiFaceCamera::Upright,
            double_sided: true,
            blocked_by: 5,
            ..UiWorldCanvas::default()
        }),
        ..UiCanvas::default()
    };
    let saved = serde_json::to_value(&turned).unwrap();
    assert_eq!(saved["world"]["face_camera"], "upright");
    assert_eq!(serde_json::from_value::<UiCanvas>(saved).unwrap(), turned);
}

#[test]
fn sizes_out_of_range_are_refused() {
    let mut scene = scene();
    scene.validate().unwrap();
    let good = UiWorldCanvas::default();
    for bad in [
        UiWorldCanvas {
            size: [0.0, 1.0],
            ..good.clone()
        },
        UiWorldCanvas {
            size: [1.0, 101.0],
            ..good.clone()
        },
        UiWorldCanvas {
            pixels_per_metre: f32::NAN,
            ..good.clone()
        },
        UiWorldCanvas {
            reach: -1.0,
            ..good.clone()
        },
    ] {
        scene.objects[3].components[0].kind = canvas(Some(bad));
        let error = scene.validate().unwrap_err().to_string();
        assert!(error.contains("panel-0"), "{error}");
    }
}

#[test]
fn a_world_canvas_leaves_the_screen_plan_and_stands_at_its_object() {
    let scene = scene();
    let hierarchy = scene.validate().unwrap();
    let (screen, world) = UiDrawPlan::plans(&scene, &hierarchy);
    let screen = screen.unwrap();
    assert_eq!(screen.layers.len(), 1);
    assert_eq!(screen.layers[0].canvas, "hud");
    assert!(!screen.has_buttons, "the button is on the panel");
    let world = world.unwrap();
    assert_eq!(world.canvases.len(), 1);
    let panel = &world.canvases[0];
    assert_eq!((panel.object.as_str(), panel.owner_index), ("panel", 3));
    assert!(panel.plan.has_buttons && panel.takes_pointer());

    let matrices = world_matrices(&scene);
    let frame = world.frame(&matrices, None, &Arc::default());
    let (_, canvas, object) = frame.shown().next().unwrap();
    let eye = DVec3::new(3.0, 1.0, 4.0);
    let view = looking(eye, DVec3::new(3.0, 1.0, -2.0));
    let surface = canvas.settings.surface(object, &view).unwrap();
    assert!((surface.center - DVec3::new(3.0, 1.0, -2.0)).length() < 1e-9);
    // Twice as wide under the stretched door, and no taller.
    assert!((surface.right.length() - 1.6).abs() < 1e-6);
    assert!((surface.up.length() - 0.45).abs() < 1e-6);
    assert!(surface.faces(&view));

    // A disabled object shows nothing.
    let mut enabled = vec![true; scene.objects.len()];
    enabled[3] = false;
    let frame = world.frame(&matrices, Some(&enabled), &Arc::default());
    assert_eq!(frame.shown().count(), 0);
}

#[test]
fn a_scene_with_only_screen_canvases_has_no_world_frame() {
    let mut scene = scene();
    scene.objects[3].components[0].kind = canvas(None);
    let hierarchy = scene.validate().unwrap();
    let (screen, world) = UiDrawPlan::plans(&scene, &hierarchy);
    assert!(world.is_none());
    let screen = screen.unwrap();
    assert_eq!(screen.layers.len(), 2);
    assert!(screen.has_buttons);
}

#[test]
fn a_ray_finds_the_same_point_at_a_slant_and_under_a_stretched_parent() {
    let settings = UiWorldCanvas {
        size: [2.0, 1.0],
        ..UiWorldCanvas::default()
    };
    // A turned child of a stretched parent is a leaning parallelogram.
    let object = DMat4::from_scale(DVec3::new(3.0, 0.5, 1.5))
        * DMat4::from_rotation_translation(
            DQuat::from_euler(EulerRot::YXZ, 0.7, -0.3, 0.4),
            DVec3::new(1.0, 2.0, -4.0),
        );
    let eye = DVec3::new(0.5, 1.4, 3.0);
    let view = looking(eye, object.w_axis.truncate());
    let surface = settings.surface(&object, &view).unwrap();
    assert!(surface.right.dot(surface.up).abs() > 0.05, "it leans");
    for at in [[0.5, 0.5], [0.1, 0.2], [0.9, 0.95], [1.2, -0.1]] {
        let point =
            surface.center + surface.right * (at[0] * 2.0 - 1.0) + surface.up * (1.0 - at[1] * 2.0);
        // The same place the object's matrix gives for that local point.
        let local = object.transform_point3(DVec3::new(at[0] * 2.0 - 1.0, 0.5 - at[1], 0.0));
        assert!((point - local).length() < 1e-9);
        let direction = (point - eye).normalize();
        let hit = surface.meet(eye, direction).unwrap();
        assert!((hit.at[0] - at[0]).abs() < 1e-9 && (hit.at[1] - at[1]).abs() < 1e-9);
        assert!((hit.distance - (point - eye).length()).abs() < 1e-9);
        assert_eq!(hit.inside(), at[0] <= 1.0);
        assert_eq!(hit.front, surface.faces(&view));
    }
    // Away from the canvas, and along it, there is nothing to meet.
    let away = (eye - surface.center).normalize();
    assert!(surface.meet(eye, away).is_none());
    assert!(surface.meet(eye, surface.right.normalize()).is_none());
}

#[test]
fn the_back_is_mirrored_and_a_negative_scale_reads_from_the_other_side() {
    let settings = UiWorldCanvas {
        size: [2.0, 2.0],
        ..UiWorldCanvas::default()
    };
    let front = looking(DVec3::new(0.0, 0.0, 5.0), DVec3::ZERO);
    let back = looking(DVec3::new(0.0, 0.0, -5.0), DVec3::ZERO);
    let surface = settings.surface(&DMat4::IDENTITY, &front).unwrap();
    assert!(surface.faces(&front) && !surface.faces(&back));
    // A quarter across from the left in front; the same place on the canvas
    // is to the right of someone behind it.
    let hit = surface
        .meet(
            back.eye,
            (DVec3::new(-0.5, 0.0, 0.0) - back.eye).normalize(),
        )
        .unwrap();
    assert!(!hit.front);
    assert!((hit.at[0] - 0.25).abs() < 1e-9);
    assert!(DVec3::new(-0.5, 0.0, 0.0).dot(back.right) > 0.0);
    // Mirrored along X, text reads the right way round from behind.
    let mirrored = DMat4::from_scale(DVec3::new(-1.0, 1.0, 1.0));
    let surface = settings.surface(&mirrored, &back).unwrap();
    assert!(surface.faces(&back));
}

#[test]
fn facing_the_camera_follows_each_view_and_keeps_the_size() {
    let object = DMat4::from_scale_rotation_translation(
        DVec3::new(2.0, 1.0, 1.0),
        DQuat::from_rotation_y(1.1),
        DVec3::new(0.0, 1.0, 0.0),
    );
    let with = |face_camera| UiWorldCanvas {
        size: [1.0, 0.5],
        face_camera,
        ..UiWorldCanvas::default()
    };
    let high = looking(DVec3::new(4.0, 6.0, 4.0), DVec3::new(0.0, 1.0, 0.0));
    let left = looking(DVec3::new(-5.0, 1.0, 0.0), DVec3::new(0.0, 1.0, 0.0));
    for view in [high, left] {
        let full = with(UiFaceCamera::Full).surface(&object, &view).unwrap();
        assert!(full.normal().normalize().dot(-view.forward) > 1.0 - 1e-9);
        let upright = with(UiFaceCamera::Upright).surface(&object, &view).unwrap();
        assert!(upright.up.normalize().dot(DVec3::Y) > 1.0 - 1e-9);
        assert!(upright.right.y.abs() < 1e-9 && upright.faces(&view));
        for surface in [full, upright] {
            assert!((surface.right.length() - 1.0).abs() < 1e-9);
            assert!((surface.up.length() - 0.25).abs() < 1e-9);
        }
    }
    // Straight down there is no heading, and it still has an area.
    let down = UiWorldView::new(DVec3::new(0.0, 9.0, 0.0), -DVec3::Y, -DVec3::Z, true).unwrap();
    assert!(with(UiFaceCamera::Upright)
        .surface(&object, &down)
        .is_some());
}

#[test]
fn a_picture_over_the_limit_shrinks_as_a_whole() {
    let mut canvas = UiWorldCanvas::default();
    assert_eq!(canvas.pixels(), [640, 360]);
    assert!(!canvas.pixels_limited());
    canvas.size = [10.0, 2.5];
    canvas.pixels_per_metre = 1000.0;
    assert_eq!(canvas.pixels(), [2048, 512]);
    assert!(canvas.pixels_limited());
    canvas.size = [100.0, 0.01];
    canvas.pixels_per_metre = 1.0;
    assert_eq!(canvas.pixels(), [100, 1]);
}
