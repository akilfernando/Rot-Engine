use super::*;
use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use crate::{Scene, Session, Transform};
use serde_json::json;

fn scene_with(components: Vec<ComponentInstance>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("ribbons")).unwrap()).unwrap();
    scene.objects.push(ObjectNode {
        id: "beam".into(),
        name: "Beam".into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components,
    });
    scene
}

fn instance(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

#[test]
fn defaults_write_nothing_and_read_back() {
    let line = instance("line", Component::LineRenderer(LineRenderer::default()));
    let trail = instance("trail", Component::TrailRenderer(TrailRenderer::default()));
    assert_eq!(
        serde_json::to_value(&line).unwrap(),
        json!({"id": "line", "enabled": true, "type": "line_renderer"})
    );
    assert_eq!(
        serde_json::to_value(&trail).unwrap(),
        json!({"id": "trail", "enabled": true, "type": "trail_renderer"})
    );
    let read: ComponentInstance =
        serde_json::from_value(json!({"id": "line", "enabled": true, "type": "line_renderer"}))
            .unwrap();
    assert_eq!(read, line);
    assert!(serde_json::from_value::<ComponentInstance>(
        json!({"id": "line", "enabled": true, "type": "line_renderer", "loop": true})
    )
    .is_err());
}

#[test]
fn a_scene_with_both_saves_and_loads_the_same() {
    let scene = scene_with(vec![
        instance(
            "line",
            Component::LineRenderer(LineRenderer {
                points: vec![[0.0; 3], [0.0, 2.0, 0.0], [3.0, 2.0, 0.0]],
                end_width: 0.1,
                ..Default::default()
            }),
        ),
        instance(
            "trail",
            Component::TrailRenderer(TrailRenderer {
                time: 0.5,
                emitting: false,
                ..Default::default()
            }),
        ),
    ]);
    scene.validate().unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    let read = ComponentScene::read_json(saved.as_slice()).unwrap();
    assert_eq!(read, scene);
    let mut again = Vec::new();
    read.write_json(&mut again).unwrap();
    assert_eq!(saved, again);
}

#[test]
fn out_of_range_values_are_refused_by_name() {
    let refused = |kind: Component, field: &str| {
        let error = scene_with(vec![instance("ribbon", kind)])
            .validate()
            .unwrap_err()
            .to_string();
        assert!(error.contains(field), "{error}");
    };
    let line = LineRenderer::default;
    refused(
        Component::LineRenderer(LineRenderer {
            points: vec![[0.0; 3]],
            ..line()
        }),
        "invalid points",
    );
    refused(
        Component::LineRenderer(LineRenderer {
            points: vec![[0.0; 3]; 257],
            ..line()
        }),
        "invalid points",
    );
    refused(
        Component::LineRenderer(LineRenderer {
            points: vec![[0.0; 3], [f32::NAN, 0.0, 0.0]],
            ..line()
        }),
        "invalid points",
    );
    refused(
        Component::LineRenderer(LineRenderer {
            start_width: -1.0,
            ..line()
        }),
        "invalid start width",
    );
    refused(
        Component::LineRenderer(LineRenderer {
            end_color: [1.0, 1.0, 1.0, 2.0],
            ..line()
        }),
        "invalid end color",
    );
    let trail = TrailRenderer::default;
    refused(
        Component::TrailRenderer(TrailRenderer {
            time: 0.01,
            ..trail()
        }),
        "invalid time",
    );
    refused(
        Component::TrailRenderer(TrailRenderer {
            time: 31.0,
            ..trail()
        }),
        "invalid time",
    );
    refused(
        Component::TrailRenderer(TrailRenderer {
            end_width: 1001.0,
            ..trail()
        }),
        "invalid end width",
    );
    scene_with(vec![instance(
        "ribbon",
        Component::LineRenderer(LineRenderer {
            points: vec![[0.0; 3]; 256],
            ..line()
        }),
    )])
    .validate()
    .unwrap();
}

#[test]
fn a_line_follows_its_points_and_mixes_its_style_by_distance() {
    let line = LineRenderer {
        points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 3.0, 0.0]],
        start_width: 1.0,
        end_width: 0.0,
        start_color: [1.0, 0.0, 0.0, 1.0],
        end_color: [0.0, 0.0, 1.0, 0.0],
        ..Default::default()
    };
    let mut points = Vec::new();
    let world = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0));
    line.ribbon(&line.points, world, &mut points);
    // The repeated point is skipped.
    assert_eq!(points.len(), 3);
    assert_eq!(points[0].position, Vec3::new(10.0, 0.0, 0.0));
    assert_eq!(points[2].position, Vec3::new(11.0, 3.0, 0.0));
    // A quarter of the way along at the corner.
    assert_eq!(points[1].half_width, 0.375);
    assert_eq!(points[1].color, [0.75, 0.0, 0.25, 0.75]);
    assert_eq!(points[2].half_width, 0.0);

    let world_space = LineRenderer {
        use_world_space: true,
        ..line.clone()
    };
    world_space.ribbon(&line.points, world, &mut points);
    assert_eq!(points[0].position, Vec3::ZERO);

    let mut drawn = Vec::new();
    push_ribbon(&points, &mut drawn);
    assert_eq!(drawn.len(), 3);
    assert_eq!(drawn[0].half_width, -0.5);
    assert_eq!(drawn[0].tangent, [-1.0, 0.0, 0.0]);
    assert_eq!(drawn[2].tangent, [0.0, -1.0, 0.0]);

    // All points at one place draw nothing.
    line.ribbon(&[[2.0; 3]; 4], world, &mut points);
    assert!(points.is_empty());
}

#[test]
fn a_ribbon_is_a_system_of_its_own_without_particles() {
    let line = LineRenderer::default();
    let mut points = Vec::new();
    line.ribbon(&line.points, Mat4::IDENTITY, &mut points);
    let mut frame = ParticleFrame::default();
    assert!(push_ribbon_system(
        &mut frame,
        Some("beam".into()),
        ParticleBlend::Additive,
        &points
    ));
    assert!(frame.particles.is_empty());
    let system = &frame.systems[0];
    assert_eq!(system.count, 0);
    assert_eq!(system.trail, Some(0..2));
    assert_eq!(system.center, [0.0, 0.0, 0.5]);
    assert_eq!(system.blend, ParticleBlend::Additive);
    assert!(!push_ribbon_system(
        &mut frame,
        None,
        ParticleBlend::Alpha,
        &points[..1]
    ));
    assert_eq!(frame.systems.len(), 1);
}

#[test]
fn a_trail_mixes_its_style_by_age() {
    let trail = TrailRenderer::default();
    assert_eq!(trail.style_at(0.0), (0.5, [1.0; 4]));
    assert_eq!(trail.style_at(0.5), (0.25, [1.0, 1.0, 1.0, 0.5]));
    assert_eq!(trail.style_at(9.0), (0.0, [1.0, 1.0, 1.0, 0.0]));
    assert_eq!(trail.spacing(), 1.0 / 62.0);
}

#[test]
fn edit_lines_show_enabled_lines_at_their_poses() {
    let mut scene = scene_with(vec![
        instance("line", Component::LineRenderer(LineRenderer::default())),
        instance("trail", Component::TrailRenderer(TrailRenderer::default())),
    ]);
    scene.objects[0].transform.translation = [2.0, 0.0, 0.0];
    let frame = authored_lines(&scene).unwrap();
    // The line only: trails draw in Play.
    assert_eq!(frame.systems.len(), 1);
    assert_eq!(frame.trail_points[0].position, [2.0, 0.0, 0.0]);
    assert_eq!(frame.systems[0].owner_id.as_deref(), Some("beam"));
    scene.objects[0].enabled = false;
    assert!(authored_lines(&scene).is_none());
    scene.objects[0].enabled = true;
    scene.objects[0].components[0].enabled = false;
    assert!(authored_lines(&scene).is_none());

    // Merged after another frame, its ranges move past that frame's.
    let lines = edit_lines(
        &scene_with(vec![instance(
            "line",
            Component::LineRenderer(LineRenderer::default()),
        )]),
        |_| true,
        |_| DMat4::IDENTITY,
    )
    .unwrap();
    let both = merged(&lines, &lines);
    assert_eq!(both.systems.len(), 2);
    assert_eq!(both.systems[1].trail, Some(2..4));
    assert_eq!(both.trail_points.len(), 4);
}
