use super::*;
use crate::{build_draw_groups, build_draw_groups_for_capture, frustum};
use rot_scene::foliage::{Foliage, Placement, Placements};

fn sample(placements: Vec<Placement>, geometry: Geometry) -> ComponentScene {
    let mut scene = ComponentScene::read_json(
        &include_bytes!("../../../examples/content/foliage/foxglove-ridge.scene.json")[..],
    )
    .unwrap();
    let Component::Foliage(foliage) = &mut scene.objects[3].components[0].kind else {
        panic!()
    };
    *foliage = Foliage {
        geometry,
        material: foliage.material.clone(),
        placements: Placements::new(placements).unwrap(),
        draw_distance: None,
        wind_response: 0.0,
    };
    scene
}

#[test]
fn foliage_draw_and_capture_keep_one_selectable_owner_and_stable_rows() {
    let placements = [
        Placement::new([0., 1., 0.], 0.8, 1.0).unwrap(),
        Placement::new([3., 1., 0.], 0.2, 0.5).unwrap(),
        Placement::new([120., 1., 0.], 1.3, 0.9).unwrap(),
    ];
    let mut scene = sample(placements.to_vec(), Geometry::Cube);
    scene.objects[2].transform.translation = [-3., 1.7, 2.1];
    scene.objects[2].transform.rotation = [0.17, 0.36, 0.12];
    scene.objects[2].transform.scale = [1.3, 0.8, 1.2];
    scene.objects[3].transform.translation = [0.5, 0.2, -1.2];
    scene.objects[3].transform.rotation = [0.12, -0.41, 0.0];
    scene.objects[3].transform.scale = [0.9, 1.1, 0.8];
    scene
        .materials
        .get_mut("bayberry-leaves")
        .unwrap()
        .alpha_mode = rot_scene::AlphaMode::Mask;
    let preview = project(&scene).unwrap();
    let runtime =
        rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let editor = preview.draw_scene();
    let game = DrawScene::from_frame(&runtime);
    assert_eq!(editor.scene.objects.len(), 2);
    assert_eq!(editor.scene.objects[0].id, "ridge");
    assert_eq!(editor.scene.objects[1].id, "bayberry");
    assert_eq!(editor.foliage[0], game.foliage[0]);
    assert!(std::ptr::eq(
        editor.foliage[0].placements.as_slice(),
        game.foliage[0].placements.as_slice()
    ));
    let editor_instances: Vec<_> = editor
        .instanced_objects()
        .map(|(row, (_, matrix))| (row, matrix))
        .collect();
    let runtime_instances: Vec<_> = game
        .instanced_objects()
        .map(|(row, (_, matrix))| (row, matrix))
        .collect();
    assert_eq!(editor_instances, runtime_instances);
    assert_eq!(
        editor_instances
            .iter()
            .map(|(row, _)| *row)
            .collect::<Vec<_>>(),
        [0, 1, 1, 1]
    );
    let at = editor_instances[1].1.w_axis.truncate();
    let view = Mat4::look_at_rh(at + Vec3::Z * 12., at, Vec3::Y);
    let projection = Mat4::orthographic_rh(-9., 9., -4., 4., 0.1, 40.);
    let vp = projection * view;
    let meshes = BTreeMap::new();
    let textures = BTreeMap::new();
    let draws = build_draw_groups_for_capture(
        &editor,
        editor.scene,
        &meshes,
        &textures,
        &[],
        false,
        vp,
        [0., 0., 1., 0.],
        true,
    );
    let masked = draws
        .groups
        .iter()
        .find(|group| group.alpha_mode == rot_scene::AlphaMode::Mask)
        .unwrap();
    assert_eq!(
        masked.instances.len(),
        3,
        "far instance remains a shadow caster"
    );
    assert_eq!(
        masked.visible_range.len(),
        2,
        "far instance is culled in color"
    );
    let sources = draws.debug_sources.unwrap();
    assert!(
        sources[masked.range.start as usize..masked.range.end as usize]
            .iter()
            .all(|source| source.object.as_ref() == "bayberry"
                && source.material.as_deref() == Some("bayberry-leaves"))
    );
    let hit = crate::surface_pick::capture_pick(editor, &meshes, None, vp, [0., 0.]).unwrap();
    assert_eq!(hit.0, "bayberry");
    assert!(hit.1.is_some());
    let fits = preview
        .framed_camera(&["bayberry"].into(), &meshes, 1.5, None, None)
        .unwrap();
    let min_max = editor_instances[1..].iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(lo, hi), (_, matrix)| {
            let (center, extents) = frustum::world_aabb(*matrix, Vec3::ZERO, Vec3::splat(0.5));
            (lo.min(center - extents), hi.max(center + extents))
        },
    );
    assert!((Vec3::from_array(fits.target) - (min_max.0 + min_max.1) * 0.5).length() < 1e-4);

    for state in ["component", "terrain", "empty"] {
        let mut disabled = scene.clone();
        match state {
            "component" => disabled.objects[3].components[0].enabled = false,
            "terrain" => disabled.objects[2].enabled = false,
            _ => {
                let Component::Foliage(foliage) = &mut disabled.objects[3].components[0].kind
                else {
                    panic!()
                };
                foliage.placements = Placements::default();
            }
        }
        assert!(project(&disabled)
            .unwrap()
            .foliage_rows
            .as_slice()
            .is_empty());
        let frame =
            rot_scene::ComponentDrawPlan::build_initial_frame(&disabled, 0, &Default::default())
                .unwrap();
        assert!(frame.hierarchy().unwrap().foliage_rows().is_empty());
    }
}

#[test]
#[ignore = "release CPU draw preparation benchmark"]
fn bench_foliage_50k_draw_preparation() {
    const COUNT: usize = 50_000;
    let placements = (0..COUNT)
        .map(|i| {
            let x = (i % 250) as f32 * 0.5 - 62.5;
            let z = (i / 250) as f32 * 0.5 - 50.;
            Placement::new(
                [x, (x * 0.08).cos() * 4. + (z * 0.07).sin() * 3., z],
                (i % 63) as f32 * 0.1,
                0.8,
            )
            .unwrap()
        })
        .collect();
    let mut scene = sample(
        placements,
        Geometry::Imported {
            asset: "bayberry".into(),
        },
    );
    scene.objects.remove(2);
    scene.objects[2].parent = None;
    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    assert_eq!(draw.scene.objects.len(), 1);
    let mesh = rot_assets::parse_obj(include_bytes!(
        "../../../examples/content/foliage/Assets/Bayberry.obj"
    ))
    .unwrap();
    let meshes = BTreeMap::from([("bayberry".to_owned(), Arc::new(mesh))]);
    let textures = BTreeMap::new();
    let vp = Mat4::orthographic_rh(-80., 80., -65., 65., 0.5, 300.)
        * Mat4::look_at_rh(Vec3::new(0., 150., 0.), Vec3::ZERO, Vec3::NEG_Z);
    let mut samples = Vec::new();
    for frame in 0..130 {
        let start = std::time::Instant::now();
        let draws = build_draw_groups::<false>(
            &draw,
            draw.scene,
            &meshes,
            &textures,
            &[],
            false,
            vp,
            [0., 1., 0., 0.],
            true,
        );
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        if frame >= 10 {
            samples.push(elapsed);
        }
        assert_eq!(draws.groups.len(), 1);
        assert_eq!(draws.groups[0].visible_range.len(), COUNT);
        assert_eq!(draws.groups[0].instances.len(), COUNT);
        std::hint::black_box(draws);
    }
    samples.sort_by(f64::total_cmp);
    println!("Foliage preparation for {COUNT} instances, one draw: p50 {:.3} ms, p95 {:.3} ms ({} samples)",
        samples[59], samples[113], samples.len());
}

/// A square field of `side` by `side` cube plants one metre apart around
/// the origin, with `extra` applied to the Foliage.
fn field(side: usize, extra: impl FnOnce(&mut Foliage)) -> ComponentScene {
    let half = side as f32 * 0.5;
    let placements = (0..side * side)
        .map(|i| {
            let x = (i % side) as f32 - half;
            let z = (i / side) as f32 - half;
            Placement::new(
                [x, 0.0, z],
                (i % 7) as f32 * 0.3,
                0.8 + (i % 3) as f32 * 0.1,
            )
            .unwrap()
        })
        .collect();
    let mut scene = sample(placements, Geometry::Cube);
    let Component::Foliage(foliage) = &mut scene.objects[3].components[0].kind else {
        panic!()
    };
    extra(foliage);
    // No ridge: the group alone, at the origin.
    scene.objects.remove(2);
    scene.objects[2].parent = None;
    scene
}

fn view_from(eye: Vec3) -> (Mat4, [f32; 4]) {
    let projection = Mat4::perspective_rh(1.0, 1.5, 0.1, 1000.0);
    let view = Mat4::look_at_rh(eye, Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
    (projection * view, [eye.x, eye.y, eye.z, 1.0])
}

/// World positions of the plant bases of the only foliage group.
fn bases(draw: DrawScene<'_>) -> Vec<Vec3> {
    let ((_, world), row) = draw.foliage_groups().next().unwrap();
    row.placements
        .as_slice()
        .iter()
        .map(|placement| (world * placement.matrix()).w_axis.truncate())
        .collect()
}

#[test]
fn draw_distance_cells_agree_with_a_brute_force_check_from_several_cameras() {
    const DISTANCE: f32 = 20.0;
    let scene = field(80, |foliage| foliage.draw_distance = Some(DISTANCE));
    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    let bases = bases(draw);
    let cells = draw.foliage[0].placements.cells();
    assert!(cells.cells.len() > 50, "{} cells", cells.cells.len());
    // The widest cell, in world units: a plant can be drawn up to this far
    // beyond the distance when it shares a cell with one inside it.
    let diagonal = cells
        .cells
        .iter()
        .map(|cell| (Vec3::from(cell.hi) - Vec3::from(cell.lo)).length())
        .fold(0f32, f32::max);
    let meshes = BTreeMap::new();
    for eye in [
        Vec3::new(0.0, 3.0, 0.0),
        Vec3::new(25.0, 2.0, -10.0),
        Vec3::new(-55.0, 8.0, 30.0),
        Vec3::new(41.0, 1.0, 41.0),
        Vec3::new(200.0, 5.0, 0.0),
    ] {
        let (vp, eye_mode) = view_from(eye);
        let view = crate::foliage_cull::FoliageView::new(vp, eye_mode, true, 1.0);
        let chosen = draw.foliage_selections(&meshes, &view);
        let chosen = chosen[0].as_ref().unwrap();
        let mut drawn = vec![false; bases.len()];
        let mut full = vec![false; bases.len()];
        for &(index, scale) in chosen {
            assert!(scale > 0.0 && scale <= 1.0);
            full[index as usize] = scale == 1.0;
            assert!(
                !std::mem::replace(&mut drawn[index as usize], true),
                "drawn twice"
            );
        }
        // Before the fade every plant is drawn at its own size.
        let fade_start = DISTANCE * (1.0 - rot_scene::foliage::FADE_FRACTION);
        for ((base, drawn), full) in bases.iter().zip(&drawn).zip(&full) {
            let distance = base.distance(eye);
            if distance < fade_start {
                assert!(*full, "a plant {distance} m away is drawn whole from {eye}");
            }
            if *drawn {
                assert!(
                    distance < DISTANCE + diagonal,
                    "{distance} m drawn from {eye}"
                );
            }
        }
        // The draw itself: every chosen plant is submitted, inside or
        // outside the view (outside ones only cast shadows), and nothing
        // else is.
        let draws = build_draw_groups::<false>(
            &draw,
            draw.scene,
            &meshes,
            &BTreeMap::new(),
            &[],
            false,
            vp,
            eye_mode,
            true,
        );
        let submitted: usize = draws
            .groups
            .iter()
            .filter(|group| group.key.is_none())
            .map(|group| group.instances.len())
            .sum();
        assert_eq!(submitted, chosen.len(), "every chosen plant from {eye}");
    }
}

#[test]
fn drawn_and_shadow_plants_fall_as_the_camera_moves_away() {
    let scene = field(60, |foliage| foliage.draw_distance = Some(25.0));
    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    let meshes = BTreeMap::new();
    let counts: Vec<(usize, usize)> = [0.0, 10.0, 20.0, 35.0, 50.0, 70.0]
        .into_iter()
        .map(|away: f32| {
            let eye = Vec3::new(30.0 + away, 4.0, 0.0);
            let (vp, eye_mode) = view_from(eye);
            let draws = build_draw_groups::<false>(
                &draw,
                draw.scene,
                &meshes,
                &BTreeMap::new(),
                &[],
                false,
                vp,
                eye_mode,
                true,
            );
            draws
                .groups
                .iter()
                .filter(|group| group.key.is_none())
                .fold((0, 0), |(drawn, cast), group| {
                    (
                        drawn + group.visible_range.len(),
                        cast + group.instances.len(),
                    )
                })
        })
        .collect();
    assert!(counts[0].1 > counts[2].1, "{counts:?}");
    assert!(
        counts.windows(2).all(|pair| pair[1].1 <= pair[0].1),
        "{counts:?}"
    );
    assert!(
        counts.windows(2).all(|pair| pair[1].0 <= pair[0].0),
        "{counts:?}"
    );
    // 70 m beyond the field's edge nothing is drawn or casts.
    assert_eq!(*counts.last().unwrap(), (0, 0), "{counts:?}");
}

#[test]
fn groups_without_a_draw_distance_submit_every_plant_in_order() {
    let scene = field(30, |_| {});
    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    let (vp, eye_mode) = view_from(Vec3::new(0.0, 30.0, 40.0));
    let draws = build_draw_groups::<false>(
        &draw,
        draw.scene,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &[],
        false,
        vp,
        eye_mode,
        true,
    );
    let submitted: Vec<[[f32; 4]; 4]> = draws
        .groups
        .iter()
        .filter(|group| group.key.is_none())
        .flat_map(|group| group.instances.iter().map(|instance| instance.model))
        .collect();
    // Each plant in placement order: the iteration the renderer used
    // before Draw Distance existed.
    let expected: Vec<[[f32; 4]; 4]> = draw
        .instanced_objects()
        .map(|(_, (_, matrix))| matrix.to_cols_array_2d())
        .collect();
    assert_eq!(expected.len(), 900);
    let mut visible_then_shadow = submitted.clone();
    visible_then_shadow.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut sorted = expected.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(visible_then_shadow, sorted);
    // Drawn plants come first, in placement order, then shadow-only ones.
    let group = draws
        .groups
        .iter()
        .find(|group| group.key.is_none())
        .unwrap();
    let drawn =
        &group.instances[group.visible_range.start as usize..group.visible_range.end as usize];
    let positions: Vec<usize> = drawn
        .iter()
        .map(|instance| {
            expected
                .iter()
                .position(|model| *model == instance.model)
                .unwrap()
        })
        .collect();
    assert!(!positions.is_empty());
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
}

/// The scale each plant is drawn at from `eye`, 0 when it is not drawn.
fn scales_from(draw: DrawScene<'_>, eye: Vec3) -> Vec<f32> {
    let (vp, eye_mode) = view_from(eye);
    let view = crate::foliage_cull::FoliageView::new(vp, eye_mode, true, 1.0);
    let chosen = draw.foliage_selections(&BTreeMap::new(), &view);
    let mut scales = vec![0.0; draw.foliage[0].placements.len()];
    for &(index, scale) in chosen[0].as_ref().unwrap() {
        scales[index as usize] = scale;
    }
    scales
}

#[test]
fn plants_fade_by_fixed_thresholds_without_flicker() {
    let scene = field(60, |foliage| foliage.draw_distance = Some(30.0));
    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    // Back away in small steps: a plant only ever shrinks, and once gone
    // it does not come back.
    let mut before = scales_from(draw, Vec3::new(30.0, 2.0, 0.0));
    let mut thinning = 0;
    for step in 1..=200 {
        let eye = Vec3::new(30.0 + step as f32 * 0.25, 2.0, 0.0);
        let now = scales_from(draw, eye);
        for (plant, (was, is)) in before.iter().zip(&now).enumerate() {
            assert!(is <= was, "plant {plant} grew from {was} to {is} at {eye}");
        }
        thinning += now.iter().filter(|s| **s > 0.0 && **s < 1.0).count();
        before = now;
    }
    assert!(thinning > 0, "some plants were drawn shrinking");
    // Moving the camera back and forth gives the same plants at the same
    // place: nothing depends on the path or on time.
    let here = Vec3::new(42.0, 2.0, 3.0);
    let first = scales_from(draw, here);
    let _ = scales_from(draw, Vec3::new(-20.0, 5.0, 9.0));
    assert_eq!(scales_from(draw, here), first);
    // Within the fade the share drawn falls with distance, and the plants
    // that stay are those with the lowest thresholds of their cell.
    let cells = draw.foliage[0].placements.cells();
    for cell in &cells.cells {
        let range = cell.start as usize..cell.end as usize;
        let drawn: Vec<bool> = cells.order[range]
            .iter()
            .map(|&index| first[index as usize] > 0.0)
            .collect();
        assert!(
            drawn.windows(2).all(|pair| pair[0] || !pair[1]),
            "a cell draws a prefix"
        );
    }
}

#[test]
fn fade_and_shrink_follow_the_stated_rule() {
    use crate::foliage_cull::{fade, plant_scale};
    assert_eq!(fade(10.0, 40.0), 1.0);
    assert_eq!(fade(30.0, 40.0), 1.0, "the fade starts at three quarters");
    assert!((fade(35.0, 40.0) - 0.5).abs() < 1e-6);
    assert_eq!(fade(40.0, 40.0), 0.0);
    // Full fade: every plant below the density at its own size.
    assert_eq!(plant_scale(0.99, 1.0, 1.0), 1.0);
    assert_eq!(plant_scale(0.5, 1.0, 0.5), 0.0, "thinned by density");
    // Half way: low thresholds whole, middle ones shrinking, high ones gone.
    assert_eq!(plant_scale(0.2, 0.5, 1.0), 1.0);
    let shrinking = plant_scale(0.5, 0.5, 1.0);
    assert!(shrinking > 0.0 && shrinking < 1.0, "{shrinking}");
    assert_eq!(plant_scale(0.7, 0.5, 1.0), 0.0);
    assert_eq!(plant_scale(0.0, 0.0, 1.0), 0.0);
}

#[test]
fn quality_levels_scale_distance_and_density_by_their_lod_bias() {
    use rot_scene::quality::PlayerQuality;
    let scene = field(60, |foliage| foliage.draw_distance = Some(30.0));
    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    let eye = Vec3::new(0.0, 2.0, 0.0);
    let (vp, eye_mode) = view_from(eye);
    let drawn = |level: PlayerQuality| {
        let bias = level.defaults().lod_bias.unwrap_or_default().get();
        let view = crate::foliage_cull::FoliageView::new(vp, eye_mode, true, bias);
        let chosen = draw.foliage_selections(&BTreeMap::new(), &view);
        let mut set: Vec<u32> = chosen[0].as_ref().unwrap().iter().map(|c| c.0).collect();
        set.sort_unstable();
        set
    };
    let [default, low, medium, high] = PlayerQuality::ALL.map(drawn);
    assert_eq!(default, high, "Default and High draw alike");
    assert_eq!(
        high,
        scales_from(draw, eye)
            .iter()
            .enumerate()
            .filter(|(_, s)| **s > 0.0)
            .map(|(i, _)| i as u32)
            .collect::<Vec<_>>()
    );
    assert!(low.len() < medium.len() && medium.len() < high.len());
    // Thinned by the same thresholds: each lower level draws a subset.
    assert!(low.iter().all(|plant| medium.contains(plant)));
    assert!(medium.iter().all(|plant| high.contains(plant)));
    // Near the camera Low keeps about half the plants (LOD Bias 0.5).
    let cells = draw.foliage[0].placements.cells();
    let near: Vec<u32> = (0..cells.order.len())
        .filter(|&at| {
            let index = cells.order[at] as usize;
            let [x, _, z] = draw.foliage[0].placements.as_slice()[index].position();
            x.hypot(z) < 5.0
        })
        .map(|at| cells.order[at])
        .collect();
    let kept = near.iter().filter(|plant| low.contains(plant)).count();
    assert!(
        kept * 10 > near.len() * 3 && kept * 10 < near.len() * 7,
        "{kept} of {}",
        near.len()
    );
    // A group without a Draw Distance ignores the level.
    let plain = field(20, |_| {});
    let preview = project(&plain).unwrap();
    let view = crate::foliage_cull::FoliageView::new(vp, eye_mode, true, 0.5);
    assert!(preview
        .draw_scene()
        .foliage_selections(&BTreeMap::new(), &view)[0]
        .is_none());
}

#[test]
fn wind_tags_only_swaying_groups_and_leaves_other_instances_alone() {
    let instances = |response: f32, wind: Option<rot_scene::wind::Wind>| {
        let mut scene = field(12, |foliage| foliage.wind_response = response);
        scene.wind = wind;
        let preview = project(&scene).unwrap();
        let draw = preview.draw_scene();
        let (vp, eye_mode) = view_from(Vec3::new(0.0, 20.0, 30.0));
        build_draw_groups::<false>(
            &draw,
            draw.scene,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &[],
            false,
            vp,
            eye_mode,
            true,
        )
        .groups
        .into_iter()
        .flat_map(|group| group.instances)
        .collect::<Vec<_>>()
    };
    let breeze = rot_scene::wind::Wind {
        direction: 30.0,
        strength: 0.4,
        speed: 1.0,
    };
    let plain = instances(0.0, None);
    assert_eq!(plain.len(), 144);
    // A scene wind alone moves nothing: the instances are byte for byte the same.
    assert!(
        bytemuck::cast_slice::<_, u8>(&instances(0.0, Some(breeze)))
            == bytemuck::cast_slice::<_, u8>(&plain)
    );
    let swaying = instances(0.5, Some(breeze));
    assert_eq!(swaying.len(), plain.len());
    for (before, after) in plain.iter().zip(&swaying) {
        assert_ne!(before.color[3], crate::foliage_wind::TAG);
        // The built-in cube's lowest point is at y = -0.5.
        assert_eq!(
            after.color,
            crate::foliage_wind::tag(0.5, -0.5, &Default::default())
        );
        let mut untagged = *after;
        untagged.color = before.color;
        assert!(bytemuck::bytes_of(&untagged) == bytemuck::bytes_of(before));
    }
    // The tag does not change with the wind or the time, so a swaying field
    // uploads nothing new from frame to frame.
    let gusty = instances(
        0.5,
        Some(rot_scene::wind::Wind {
            strength: 0.9,
            ..breeze
        }),
    );
    assert!(bytemuck::cast_slice::<_, u8>(&gusty) == bytemuck::cast_slice::<_, u8>(&swaying));
}

/// Two Wind Zones, one of them switched off with its object: only what a
/// view's plants read is sent, and nothing in a scene without them.
#[test]
fn wind_zones_follow_the_bones_and_the_tag_says_where() {
    use rot_scene::component_scene::ComponentInstance;
    use rot_scene::wind_zone::WindZone;
    let built = |response: f32, zones: &[bool]| {
        let mut scene = field(4, |foliage| foliage.wind_response = response);
        for (index, on) in zones.iter().enumerate() {
            let mut object = scene.objects[0].clone();
            object.id = format!("fan{index}");
            object.enabled = *on;
            object.transform = Default::default();
            object.transform.translation = [index as f32, 1.0, 0.0];
            object.components = vec![ComponentInstance {
                id: format!("fan{index}-zone"),
                enabled: true,
                kind: Component::WindZone(WindZone::default()),
            }];
            scene.objects.push(object);
        }
        scene.validate().unwrap();
        let preview = project(&scene).unwrap();
        // The editor's preview and a running game's frame.
        let frame =
            rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default())
                .unwrap();
        let of = |draw: DrawScene<'_>| {
            let (vp, eye_mode) = view_from(Vec3::new(0.0, 20.0, 30.0));
            let (meshes, materials) = (BTreeMap::new(), BTreeMap::new());
            let groups = build_draw_groups::<false>(
                &draw,
                draw.scene,
                &meshes,
                &materials,
                &[],
                false,
                vp,
                eye_mode,
                true,
            );
            let tags: Vec<_> = (groups.groups.iter())
                .flat_map(|group| group.instances.iter().map(|instance| instance.color))
                .collect();
            (tags, groups.shapes.clone())
        };
        let editor = of(preview.draw_scene());
        assert_eq!(editor, of(DrawScene::from_frame(&frame)));
        editor
    };
    let (tags, rows) = built(0.5, &[true, false, true]);
    assert_eq!(tags.len(), 16);
    assert!(tags.iter().all(|tag| *tag == [0.5, -0.5, 1.0, -1.0]));
    assert_eq!(rows.len(), 4, "two zones, two matrices each");
    assert_eq!(rows[0].col(3).truncate(), Vec3::new(0.0, 1.0, 0.0));
    assert_eq!(rows[2].col(3).truncate(), Vec3::new(2.0, 1.0, 0.0));
    assert_eq!(
        [rows[1].col(1).y, rows[3].col(1).y],
        [1.0, 0.0],
        "how many follow"
    );
    // Off, with no plant to move, or with no zone, nothing is sent.
    for (response, zones) in [(0.5, &[false][..]), (0.0, &[true]), (0.5, &[])] {
        let (tags, rows) = built(response, zones);
        assert!(rows.is_empty() && tags.iter().all(|tag| tag[2] != 1.0 || tag[3] != -1.0));
    }
}
