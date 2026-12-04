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
        editor.foliage[0].as_slice(),
        game.foliage[0].as_slice()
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
    let hit = crate::surface_pick::capture_pick(editor, &meshes, vp, [0., 0.]).unwrap();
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
