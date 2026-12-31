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

/// The bits of every drawn point and the ranges and centres of the systems.
fn drawn_digest(frame: &ParticleFrame) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for system in &frame.systems {
        let trail = system.trail.clone().unwrap();
        hash.update((trail.start as u64).to_le_bytes());
        hash.update((trail.end as u64).to_le_bytes());
        for value in system.center {
            hash.update(value.to_le_bytes());
        }
    }
    for point in &frame.trail_points {
        let DrawTrailPoint {
            position,
            half_width,
            tangent,
            fade,
            color,
        } = *point;
        let values = position.into_iter().chain([half_width]);
        for value in values.chain(tangent).chain([fade]).chain(color) {
            hash.update(value.to_le_bytes());
        }
    }
    format!("{:x}", hash.finalize())
}

/// Lines with none of the later options, among them the ribbons sample's beam
/// as it was when they were added. The digests are from the code before them.
#[test]
fn lines_without_options_save_and_draw_as_before() {
    const SAVED_LINES: &str = concat!(
        r#"[{"id":"beam","enabled":true,"type":"line_renderer","#,
        r#""points":[[-4.0,2.0,-2.0],[4.0,2.0,-2.0]],"use_world_space":true,"#,
        r#""start_width":0.15,"end_width":0.05,"start_color":[0.3,0.85,1.0,1.0],"#,
        r#""end_color":[0.6,0.4,1.0,1.0],"blend":"additive"},"#,
        r#"{"id":"plain","enabled":true,"type":"line_renderer"},"#,
        r#"{"id":"back","enabled":true,"type":"line_renderer","#,
        r#""points":[[0.0,0.0,0.0],[2.0,0.0,0.0],[2.0,0.0,0.0],[1.0,0.0,0.0],[1.0,3.0,0.5]],"#,
        r#""start_width":0.0,"end_width":0.7,"end_color":[0.2,0.4,0.6,0.1]}]"#,
    );
    let mut scene = scene_with(serde_json::from_str(SAVED_LINES).unwrap());
    scene.objects[0].transform.translation = [1.5, -2.25, 0.1];
    scene.objects[0].transform.scale = [1.0, 2.0, 0.3];
    // Written as they were read: no field is added.
    assert_eq!(
        serde_json::to_string(&scene.objects[0].components).unwrap(),
        SAVED_LINES
    );
    assert_eq!(
        drawn_digest(&authored_lines(&scene).unwrap()),
        "df947043eb83e3797980e59b6b02e997f9ced0e93dfbd02a1122ecadf7724a99"
    );
}

/// Every scene in `examples/` with a line or a trail: what it saves and draws.
#[test]
fn example_scenes_with_ribbons_save_and_draw_as_recorded() {
    use sha2::{Digest, Sha256};
    fn scenes(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scenes(&path, found);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "json")
                && std::fs::read_to_string(&path).is_ok_and(|text| {
                    text.contains("\"line_renderer\"") || text.contains("\"trail_renderer\"")
                })
            {
                found.push(path);
            }
        }
    }
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut found = Vec::new();
    scenes(&examples, &mut found);
    found.sort();
    let recorded: Vec<_> = found
        .iter()
        .map(|path| {
            let scene = ComponentScene::read_project_scene(path).unwrap();
            let mut saved = Vec::new();
            scene.write_json(&mut saved).unwrap();
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                format!("{:x}", Sha256::digest(&saved)),
                drawn_digest(&authored_lines(&scene).unwrap()),
            )
        })
        .collect();
    assert_eq!(
        recorded,
        [(
            "ribbons.scene.json".to_owned(),
            "f101885c9602017320d88716ddb7284d4d2b11cd0f99d9f3f90b1c8a4efacfeb".to_owned(),
            "3095c78e15687b920df66c4253acf8b94f43a1a4d085e22ce3aafe196b62dbd2".to_owned()
        )]
    );
}
