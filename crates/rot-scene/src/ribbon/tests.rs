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
    line.ribbon(&line.points, world, &[], &mut points);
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
    world_space.ribbon(&line.points, world, &[], &mut points);
    assert_eq!(points[0].position, Vec3::ZERO);

    let mut drawn = Vec::new();
    push_ribbon(&points, &mut drawn);
    assert_eq!(drawn.len(), 3);
    assert_eq!(drawn[0].half_width, -0.5);
    assert_eq!(drawn[0].tangent, [-1.0, 0.0, 0.0]);
    assert_eq!(drawn[2].tangent, [0.0, -1.0, 0.0]);

    // All points at one place draw nothing.
    line.ribbon(&[[2.0; 3]; 4], world, &[], &mut points);
    assert!(points.is_empty());
}

#[test]
fn a_ribbon_is_a_system_of_its_own_without_particles() {
    let line = LineRenderer::default();
    let mut points = Vec::new();
    line.ribbon(&line.points, Mat4::IDENTITY, &[], &mut points);
    let mut frame = ParticleFrame::default();
    assert!(push_ribbon_system(
        &mut frame,
        Some("beam".into()),
        ParticleBlend::Additive,
        None,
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
        None,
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

fn curve(keys: &[(f64, f64, CurveEase)]) -> Option<Curve> {
    Some(Curve {
        keys: keys
            .iter()
            .map(|&(time, value, ease)| crate::CurveKey::new(time, value, ease))
            .collect(),
    })
}

fn placed(line: &LineRenderer) -> Vec<RibbonPoint> {
    let mut points = Vec::new();
    line.ribbon(&line.points, Mat4::IDENTITY, &line.cuts(), &mut points);
    points
}

#[test]
fn a_two_point_line_shows_every_key_and_stop() {
    let line = LineRenderer {
        points: vec![[0.0; 3], [10.0, 0.0, 0.0]],
        start_width: 2.0,
        end_width: 7.0,
        width_curve: curve(&[
            (0.0, 0.0, CurveEase::Linear),
            (0.5, 1.0, CurveEase::Linear),
            (1.0, 0.25, CurveEase::Linear),
        ]),
        gradient: Some(Gradient {
            colors: [
                (0.0, [1.0, 0.0, 0.0]),
                (0.25, [0.0, 1.0, 0.0]),
                (1.0, [0.0; 3]),
            ]
            .map(|(time, color)| crate::ColorStop { time, color })
            .to_vec(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let points = placed(&line);
    let seen: Vec<_> = points
        .iter()
        .map(|point| (point.position.x, point.half_width, point.color))
        .collect();
    let third = 1.0 - (0.5_f32 - 0.25) / 0.75;
    assert_eq!(
        seen,
        [
            (0.0, 0.0, [1.0, 0.0, 0.0, 1.0]),
            (2.5, 0.5, [0.0, 1.0, 0.0, 1.0]),
            (5.0, 1.0, [0.0, third, 0.0, 1.0]),
            (10.0, 0.25, [0.0, 0.0, 0.0, 1.0]),
        ]
    );
    // Either on its own leaves the other to the start and end values.
    let widths_only = LineRenderer {
        gradient: None,
        end_color: [0.0; 4],
        ..line.clone()
    };
    assert_eq!(placed(&widths_only)[1].color, [0.5; 4]);
    let colors_only = LineRenderer {
        width_curve: None,
        ..line
    };
    assert_eq!(placed(&colors_only)[1].half_width, 1.625);
}

#[test]
fn a_step_jumps_and_an_ease_bends_between_two_points() {
    let line = |ease, time| LineRenderer {
        start_width: 2.0,
        width_curve: curve(&[(0.0, 1.0, ease), (time, 0.0, CurveEase::Linear)]),
        ..Default::default()
    };
    // 0.7 has no f32 of its own: the jump must not slip to the next point.
    for time in [0.5, 0.7, 1.0] {
        let points = placed(&line(CurveEase::Step, time));
        let jump = points
            .iter()
            .position(|point| point.half_width == 0.0)
            .unwrap();
        assert!((points[jump].position.z - time as f32).abs() < 1e-6);
        assert_eq!(points[jump - 1].half_width, 1.0);
        let gap = points[jump].position.z - points[jump - 1].position.z;
        assert!(gap > 0.0 && gap < 0.0011, "{gap}");
    }
    let points = placed(&line(CurveEase::EaseIn, 1.0));
    assert_eq!(points.len(), 2 + EASE_POINTS);
    assert_eq!(points[4].position.z, 0.5);
    assert_eq!(points[4].half_width, 0.75);
}

#[test]
fn added_points_keep_the_corners_and_the_centre() {
    let plain = LineRenderer {
        points: vec![[0.0; 3], [4.0, 0.0, 0.0], [4.0, 1.0, 0.0]],
        start_width: 0.5,
        end_width: 0.5,
        ..Default::default()
    };
    let detailed = LineRenderer {
        // Ends just before the corner, which must not turn the ribbon there.
        gradient: Some(Gradient {
            colors: [0.0, 0.79, 0.81]
                .map(|time| crate::ColorStop {
                    time,
                    color: [1.0; 3],
                })
                .to_vec(),
            ..Default::default()
        }),
        ..plain.clone()
    };
    let draw = |line: &LineRenderer| {
        let mut frame = ParticleFrame::default();
        push_ribbon_system(&mut frame, None, ParticleBlend::Alpha, None, &placed(line));
        frame
    };
    let (plain, detailed) = (draw(&plain), draw(&detailed));
    assert_eq!(detailed.trail_points.len(), 5);
    assert_eq!(plain.systems[0].center, detailed.systems[0].center);
    let own = [0, 2, 4].map(|index| detailed.trail_points[index]);
    assert_eq!(own.as_slice(), plain.trail_points);
    for point in &detailed.trail_points {
        let length = Vec3::from_array(point.tangent).length();
        assert!((length - 1.0).abs() < 1e-5, "{point:?}");
    }
}

#[test]
fn the_most_keys_and_stops_stay_within_the_added_points() {
    for ease in CurveEase::ALL {
        let keys: Vec<_> = (0..crate::MAX_CURVE_KEYS)
            .map(|key| (key as f64 / 63.0, (key % 2) as f64, ease))
            .collect();
        let stop = |index: usize, shift: f32| index as f32 / 8.0 + shift;
        let line = LineRenderer {
            points: (0..256).map(|x| [x as f32, 0.0, 0.0]).collect(),
            width_curve: curve(&keys),
            gradient: Some(Gradient {
                colors: (0..8)
                    .map(|index| crate::ColorStop {
                        time: stop(index, 0.01),
                        color: [1.0; 3],
                    })
                    .collect(),
                alphas: (0..8)
                    .map(|index| crate::AlphaStop {
                        time: stop(index, 0.02),
                        alpha: 1.0,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        line.validate("line").unwrap();
        let cuts = line.cuts();
        assert!(cuts.len() <= MAX_ADDED_POINTS, "{ease:?}: {}", cuts.len());
        assert!(cuts.is_sorted());
        for (time, ..) in &keys[1..63] {
            assert!(cuts.iter().any(|cut| (f64::from(*cut) - time).abs() < 1e-6));
        }
        if ease != CurveEase::Linear {
            assert!(cuts.len() >= 62 + 63 + 16, "{ease:?}: {}", cuts.len());
        }
        assert!(placed(&line).len() <= 256 + MAX_ADDED_POINTS);
    }
}

#[test]
fn a_trail_follows_its_curve_and_gradient_by_age() {
    let trail = TrailRenderer {
        time: 2.0,
        start_width: 1.0,
        width_curve: curve(&[
            (0.0, 1.0, CurveEase::Linear),
            (0.75, 3.0, CurveEase::Linear),
        ]),
        gradient: Some(Gradient::between([1.0; 4], [0.0; 4])),
        ..Default::default()
    };
    let mut points = Vec::new();
    // A second old at its tail: half of the way along.
    let place = |x: f32, age| TrailPlace {
        position: Vec3::new(x, 0.0, 0.0),
        age,
        travelled: 0.0,
    };
    let places = [place(0.0, 0.0), place(4.0, 1.0)];
    trail.ribbon(places, &trail.cuts(), &mut points);
    assert_eq!(points.len(), 2, "the key at 1.5 seconds is past the tail");
    assert_eq!(points[1].color, [0.5; 4]);
    trail.ribbon([places[0], place(8.0, 2.0)], &trail.cuts(), &mut points);
    assert_eq!(points.len(), 3);
    assert_eq!(points[1].position.x, 6.0);
    assert_eq!(points[1].half_width, 1.5);
}

#[test]
fn curves_and_gradients_out_of_range_are_refused_and_kept_ones_save() {
    let refused = |line: LineRenderer, field: &str| {
        let error = line.validate("line").unwrap_err().to_string();
        assert!(error.contains(field), "{error}");
    };
    for keys in [
        &[][..],
        &[(0.0, -1.0, CurveEase::Linear)],
        &[(0.0, 1001.0, CurveEase::Linear)],
        &[(1.5, 1.0, CurveEase::Linear)],
    ] {
        let width_curve = curve(keys);
        refused(
            LineRenderer {
                width_curve,
                ..Default::default()
            },
            "width curve",
        );
    }
    let mut gradient = Gradient::default();
    gradient.colors.truncate(1);
    refused(
        LineRenderer {
            gradient: Some(gradient.clone()),
            ..Default::default()
        },
        "2 to 8 color stops",
    );
    let trail = TrailRenderer {
        gradient: Some(gradient),
        ..Default::default()
    };
    assert!(trail.validate("trail").is_err());

    let wire = json!({
        "width_curve": {"keys": [{"time": 0.0, "value": 1.0, "ease": "step"}, {"time": 1.0, "value": 0.5}]},
        "gradient": {"alphas": [{"time": 0.0, "alpha": 1.0}, {"time": 1.0, "alpha": 0.0}]},
    });
    let line: LineRenderer = serde_json::from_value(wire.clone()).unwrap();
    line.validate("line").unwrap();
    assert_eq!(serde_json::to_value(&line).unwrap(), wire);
    let trail: TrailRenderer = serde_json::from_value(wire.clone()).unwrap();
    trail.validate("trail").unwrap();
    assert_eq!(serde_json::to_value(&trail).unwrap(), wire);
}

fn alongs(points: &[RibbonPoint]) -> Vec<f32> {
    points.iter().map(|point| point.along).collect()
}

fn tiled() -> LineRenderer {
    LineRenderer {
        points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 4.0, 0.0], [3.0, 4.0, 0.0]],
        texture: Some("rope".into()),
        texture_mode: TextureMode::Tile,
        tile_length: 2.0,
        ..Default::default()
    }
}

#[test]
fn a_texture_lies_by_distance_over_uneven_points() {
    let tile = tiled();
    assert_eq!(alongs(&placed(&tile)), [0.0, 0.5, 2.5, 3.5]);
    let stretch = LineRenderer {
        texture_mode: TextureMode::Stretch,
        ..tile.clone()
    };
    assert_eq!(alongs(&placed(&stretch)), [0.0, 1.0 / 7.0, 5.0 / 7.0, 1.0]);
    // Points added for a gradient lie on the same texture.
    let detailed = LineRenderer {
        gradient: Some(Gradient {
            colors: [0.0, 3.0 / 7.0, 1.0]
                .map(|time| crate::ColorStop {
                    time,
                    color: [1.0; 3],
                })
                .to_vec(),
            ..Default::default()
        }),
        ..tile
    };
    let points = placed(&detailed);
    assert_eq!(points.len(), 5);
    assert!((points[2].along - 1.5).abs() < 1e-5, "{points:?}");
}

#[test]
fn a_trail_lays_its_texture_from_where_it_began() {
    let mut trail = TrailRenderer {
        texture: Some("rope".into()),
        texture_mode: TextureMode::Tile,
        tile_length: 2.0,
        ..Default::default()
    };
    let place = |travelled: f64| TrailPlace {
        position: Vec3::new(travelled as f32, 0.0, 0.0),
        age: 0.0,
        travelled,
    };
    let mut points = Vec::new();
    trail.ribbon([7.0, 6.0, 3.0].map(place), &[], &mut points);
    // 3.5 copies from the start: half of one is left at the head.
    assert_eq!(alongs(&points), [0.5, 1.0, 2.5]);
    trail.texture_mode = TextureMode::Stretch;
    trail.ribbon([7.0, 6.0, 3.0].map(place), &[], &mut points);
    assert_eq!(alongs(&points), [0.0, 0.25, 1.0]);
}

#[test]
fn only_a_textured_ribbon_carries_where_its_texture_is() {
    let line = tiled();
    let points = placed(&line);
    let mut frame = ParticleFrame::default();
    let blend = ParticleBlend::Alpha;
    assert!(push_ribbon_system(&mut frame, None, blend, None, &points));
    assert!(frame.trail_alongs.is_empty());
    assert_eq!(frame.systems[0].trail_picture, None);
    let picture = line.picture().unwrap();
    // A quarter on: what was at the start is now a quarter along.
    let shown = Some((&picture, 0.25));
    assert!(push_ribbon_system(&mut frame, None, blend, shown, &points));
    assert_eq!(frame.trail_alongs, [0.75, 1.25, 3.25, 4.25]);
    let system = &frame.systems[1];
    assert_eq!(system.texture.as_deref(), Some("rope"));
    let expected = TrailPicture {
        first: 0,
        repeats: true,
    };
    assert_eq!(system.trail_picture, Some(expected));

    // Merged behind another frame, it still finds its own.
    let frame = Arc::new(frame);
    let both = merged(&frame, &frame);
    assert_eq!(both.trail_alongs.len(), 8);
    assert_eq!(both.systems[1].trail_picture, Some(expected));
    assert_eq!(both.systems[3].trail_picture.unwrap().first, 4);

    // Once over the length and still, it ends where the ribbon does.
    let still = LineRenderer {
        texture_mode: TextureMode::Stretch,
        ..line
    };
    assert!(!still.picture().unwrap().repeats);
    let moving = LineRenderer {
        scroll: -0.5,
        ..still
    };
    assert!(moving.picture().unwrap().repeats);
}

#[test]
fn texture_settings_are_checked_and_saved() {
    let refused = |change: fn(&mut LineRenderer, &mut TrailRenderer), field: &str| {
        let (mut line, mut trail) = (LineRenderer::default(), TrailRenderer::default());
        change(&mut line, &mut trail);
        for kind in [
            Component::LineRenderer(line),
            Component::TrailRenderer(trail),
        ] {
            let scene = scene_with(vec![instance("ribbon", kind)]);
            let error = scene.validate().unwrap_err().to_string();
            assert!(error.contains(field), "{error}");
        }
    };
    for length in [0.0, -1.0, f32::NAN, 1e6] {
        let mut line = tiled();
        line.tile_length = length;
        let error = line.validate("line").unwrap_err().to_string();
        assert!(error.contains("tile length"), "{error}");
    }
    refused(
        |line, trail| (line.tile_length, trail.tile_length) = (0.0, 0.0),
        "tile length",
    );
    refused(
        |line, trail| (line.scroll, trail.scroll) = (f32::INFINITY, 1e4),
        "scroll",
    );
    refused(
        |line, trail| (line.texture, trail.texture) = (Some("".into()), Some("".into())),
        "id",
    );
    let line = LineRenderer {
        scroll: -2.0,
        ..tiled()
    };
    let saved = serde_json::to_value(&line).unwrap();
    assert_eq!(saved["texture"], "rope");
    assert_eq!(saved["texture_mode"], "tile");
    assert_eq!(saved["tile_length"], 2.0);
    assert_eq!(saved["scroll"], -2.0);
    let read: LineRenderer = serde_json::from_value(saved).unwrap();
    assert_eq!(read, line);
}
