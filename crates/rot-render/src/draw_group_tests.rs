//! CPU draw preparation parity between empty and populated material libraries.
use super::{
    build_draw_groups, build_draw_groups_for_capture, model, BindingKey, DrawScene, Mat4,
    PreparedDraws, Vec3,
};
use rot_assets::{Mesh, Texture, TextureFormat, TextureMip, TextureRole};
use rot_scene::{AlphaMode, CastShadows, Object, OpaqueMaterial, Primitive, Scene, ShadowCastRows};
use std::{collections::BTreeMap, sync::Arc};

fn prepare(
    draw: &DrawScene<'_>,
    meshes: &BTreeMap<String, Arc<Mesh>>,
    textures: &BTreeMap<String, Arc<Texture>>,
    capture: bool,
) -> PreparedDraws {
    let view = Mat4::look_at_rh(Vec3::Z * 10., Vec3::ZERO, Vec3::Y);
    let projection = Mat4::orthographic_rh(-10., 10., -5., 5., 0.1, 30.);
    let build = if capture {
        build_draw_groups_for_capture
    } else {
        build_draw_groups::<false>
    };
    build(
        draw,
        draw.scene,
        meshes,
        textures,
        &[],
        false,
        projection * view,
        [0., 0., 1., 0.],
        true,
    )
}

fn assert_same_groups(left: &PreparedDraws, right: &PreparedDraws) {
    assert_eq!(left.culled_objects, right.culled_objects);
    assert_eq!(left.triangles, right.triangles);
    assert_eq!(left.groups.len(), right.groups.len());
    for (left, right) in left.groups.iter().zip(&right.groups) {
        assert_eq!(left.key, right.key);
        assert_eq!(left.primitive, right.primitive);
        assert_eq!(left.binding, right.binding);
        assert_eq!(left.double_sided, right.double_sided);
        assert_eq!(left.alpha_mode, right.alpha_mode);
        assert_eq!(left.casts_shadows, right.casts_shadows);
        assert_eq!(left.mesh, right.mesh);
        assert_eq!(left.range, right.range);
        assert_eq!(left.visible_range, right.visible_range);
        assert!(
            bytemuck::cast_slice::<_, u8>(&left.instances)
                == bytemuck::cast_slice::<_, u8>(&right.instances),
            "instance bytes differ for the group at {:?}",
            left.range,
        );
    }
}

fn assert_sources(draws: &PreparedDraws, objects: &[Object], order: &[usize]) {
    let sources = draws.debug_sources.as_ref().unwrap();
    assert_eq!(sources.len(), order.len());
    for (source, &row) in sources.iter().zip(order) {
        assert_eq!(source.object.as_ref(), objects[row].id);
        assert_eq!(source.material.as_deref(), objects[row].material.as_deref());
    }
}

#[test]
fn empty_library_preserves_draw_groups_and_capture_order() {
    use CastShadows::{Off, On, ShadowsOnly};
    let input = [
        ("z-mesh", Some("z"), None, On),
        ("cube-first", None, None, On),
        ("shadow-only", None, None, ShadowsOnly),
        ("capsule", None, Some(Primitive::Capsule), On),
        ("non-casting", None, None, Off),
        ("a-mesh", Some("a"), None, On),
        ("cube-last", None, None, On),
        ("sphere", None, Some(Primitive::Sphere), On),
    ];
    let mut scene = Scene::empty("draw-groups");
    scene.objects = input
        .iter()
        .enumerate()
        .map(|(row, &(id, mesh, primitive, _))| {
            let mut object = Object::cube(id, None);
            object.mesh = mesh.map(str::to_owned);
            object.primitive = primitive;
            let n = row as f32;
            object.transform.translation = [n - 3.5, n * 0.125, 0.];
            object.transform.rotation = [0., n * 0.125, 0.];
            object.transform.scale = [1., 0.5 + n * 0.125, 1.];
            object.color = [n * 0.125, 0.25, 0.5, 1.];
            object
        })
        .collect();
    scene.objects[6].material = Some("unknown".into());
    let shadow_rows = ShadowCastRows::new(input.iter().map(|row| row.3).collect());
    let meshes = BTreeMap::from([
        (
            "a".into(),
            Arc::new(rot_assets::parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap()),
        ),
        (
            "z".into(),
            Arc::new(rot_assets::parse_obj(b"v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n").unwrap()),
        ),
    ]);
    let textures = BTreeMap::new();
    let run = |scene: &Scene, capture| {
        let draw = DrawScene {
            shadow_rows: Some(&shadow_rows),
            ..scene.into()
        };
        prepare(&draw, &meshes, &textures, capture)
    };
    let empty = run(&scene, false);
    let empty_capture = run(&scene, true);
    scene.materials.insert(
        "unused".into(),
        OpaqueMaterial {
            double_sided: true,
            alpha_mode: AlphaMode::Mask,
            ..Default::default()
        },
    );
    let unused = run(&scene, false);
    let unused_capture = run(&scene, true);
    assert_same_groups(&empty, &unused);
    assert_same_groups(&empty, &empty_capture);
    assert_same_groups(&empty, &unused_capture);
    assert!(empty.debug_sources.is_none() && unused.debug_sources.is_none());

    // Keep the binding and ordered geometry/casting key as well as the contiguous
    // ranges. In the casting cube group, the shadow-only row follows both color rows.
    let expected_groups = [
        (None, None, false, 0..1, 0..1),
        (None, None, true, 1..4, 1..3),
        (None, Some(Primitive::Sphere), true, 4..5, 4..5),
        (None, Some(Primitive::Capsule), true, 5..6, 5..6),
        (Some("a"), None, true, 6..7, 6..7),
        (Some("z"), None, true, 7..8, 7..8),
    ];
    assert_eq!(empty.groups.len(), expected_groups.len());
    for (group, (key, primitive, casts, range, visible_range)) in
        empty.groups.iter().zip(expected_groups)
    {
        assert_eq!(group.key.as_deref(), key);
        assert_eq!(group.primitive, primitive);
        assert_eq!(group.casts_shadows, casts);
        assert_eq!(group.range, range);
        assert_eq!(group.visible_range, visible_range);
        assert_eq!(group.alpha_mode, AlphaMode::Opaque);
        assert!(!group.double_sided);
        assert_eq!(
            group.binding,
            BindingKey {
                sampling: 1,
                ..Default::default()
            }
        );
        if let Some(key) = key {
            assert!(Arc::ptr_eq(group.mesh.as_ref().unwrap(), &meshes[key]));
        }
    }
    let order = [4, 1, 6, 2, 7, 3, 5, 0];
    let instances = empty.groups.iter().flat_map(|group| &group.instances);
    for (instance, row) in instances.zip(order) {
        let object = &scene.objects[row];
        assert_eq!(instance.model, model(object).to_cols_array_2d());
        assert_eq!(instance.color, object.color);
    }
    assert_sources(&empty_capture, &scene.objects, &order);
    assert_sources(&unused_capture, &scene.objects, &order);
}

#[test]
fn used_materials_split_matching_geometry_by_binding_alpha_and_sidedness() {
    use rot_scene::{TextureAddress, TextureFilter};
    let mut scene = Scene::empty("material-draw-groups");
    let mask = OpaqueMaterial {
        tint: [0.5, 0.75, 1.0],
        filter: TextureFilter::Nearest,
        address: TextureAddress::Clamp,
        base_color_texture: Some("ink".into()),
        alpha_mode: AlphaMode::Mask,
        alpha_cutoff: 0.25,
        double_sided: true,
        ..Default::default()
    };
    let one_sided = OpaqueMaterial {
        double_sided: false,
        ..mask.clone()
    };
    let opaque = OpaqueMaterial {
        alpha_mode: AlphaMode::Opaque,
        ..mask.clone()
    };
    let untextured = OpaqueMaterial {
        base_color_texture: None,
        ..mask.clone()
    };
    scene.materials = BTreeMap::from([
        ("mask".into(), mask),
        ("one-sided".into(), one_sided),
        ("opaque".into(), opaque),
        ("untextured".into(), untextured),
    ]);
    for id in ["mask", "fallback", "one-sided", "untextured", "opaque"] {
        let mut object = Object::cube(id, None);
        object.material = (id != "fallback").then(|| id.into());
        object.color = [0.5, 0.5, 0.5, 1.0];
        scene.objects.push(object);
    }
    let ink = Arc::new(Texture {
        role: TextureRole::BaseColor,
        format: TextureFormat::Rgba8Srgb,
        width: 1,
        height: 1,
        mips: vec![TextureMip {
            width: 1,
            height: 1,
            bytes: vec![10, 20, 30, 255],
        }],
        sampling: Default::default(),
    });
    let textures = BTreeMap::from([("ink".into(), ink.clone())]);
    let draw = DrawScene::from(&scene);
    let ordinary = prepare(&draw, &BTreeMap::new(), &textures, false);
    let capture = prepare(&draw, &BTreeMap::new(), &textures, true);
    assert_same_groups(&ordinary, &capture);
    assert_sources(&capture, &scene.objects, &[1, 3, 2, 4, 0]);

    let expected = [
        (false, 1, false, AlphaMode::Opaque),
        (false, 2, true, AlphaMode::Mask),
        (true, 2, false, AlphaMode::Mask),
        (true, 2, true, AlphaMode::Opaque),
        (true, 2, true, AlphaMode::Mask),
    ];
    assert_eq!(ordinary.groups.len(), expected.len());
    for (group, (textured, sampling, double_sided, alpha_mode)) in
        ordinary.groups.iter().zip(expected)
    {
        assert_eq!(
            group.binding,
            BindingKey {
                texture: textured.then(|| "ink".into()),
                sampling,
                ..Default::default()
            }
        );
        assert_eq!(group.texture.is_some(), textured);
        if let Some(texture) = &group.texture {
            assert!(Arc::ptr_eq(texture, &ink));
        }
        assert_eq!(group.double_sided, double_sided);
        assert_eq!(group.alpha_mode, alpha_mode);
        let [instance] = group.instances.as_slice() else {
            panic!("each material variant must keep its own instance");
        };
        let cutoff = if alpha_mode == AlphaMode::Mask {
            0.25
        } else {
            -1.0
        };
        assert_eq!(instance.pbr_maps[3], cutoff);
        let tinted = if sampling == 2 {
            [0.25, 0.375, 0.5, 0.]
        } else {
            [0.5, 0.5, 0.5, 0.]
        };
        assert_eq!(instance.base_color, tinted);
    }
}

#[test]
fn motion_vector_rows_follow_each_instance_to_its_key() {
    use crate::post_velocity::Key;
    let mut scene = Scene::empty("motion-rows");
    let row = |id: &str, x: f32| {
        let mut object = Object::cube(id, None);
        object.transform.translation = [x, 0., 0.];
        object
    };
    // Two rows of one object stand for two draw components on it.
    scene.objects = vec![
        row("crate", -3.),
        row("crate", -2.),
        row("glass", -1.),
        row("hidden", 0.),
        row("lamp", 1.),
        row("far", 50.),
    ];
    scene.objects[2].material = Some("glass".into());
    scene.materials.insert(
        "glass".into(),
        OpaqueMaterial {
            alpha_mode: AlphaMode::Blend,
            ..Default::default()
        },
    );
    let excluded = ["hidden".to_owned()];
    let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
    let plain = DrawScene {
        excluded_objects: &excluded,
        ..(&scene).into()
    };
    let keyed = DrawScene {
        motion_vectors: true,
        ..plain
    };
    let without = prepare(&plain, &meshes, &textures, false);
    let with = prepare(&keyed, &meshes, &textures, false);
    // Keys change nothing that is drawn.
    assert_same_groups(&without, &with);
    assert!(without.velocity.is_none());
    let rows = with.velocity.as_ref().unwrap();
    // Each opaque row has a key, culled ones too, so a row coming into
    // view knows where it was; blended and excluded rows have none.
    assert_eq!(
        rows.keys(),
        [
            Key::of("crate", 0),
            Key::of("crate", 1),
            Key::of("lamp", 0),
            Key::of("far", 0),
        ]
    );
    let instances: Vec<_> = with
        .groups
        .iter()
        .flat_map(|group| &group.instances)
        .collect();
    let keys = rows.instance_keys();
    assert_eq!(keys.len(), instances.len());
    for (instance, key) in instances.iter().zip(keys) {
        let expected = match instance.model[3][0] {
            -3.0 => Some(Key::of("crate", 0)),
            -2.0 => Some(Key::of("crate", 1)),
            1.0 => Some(Key::of("lamp", 0)),
            50.0 => Some(Key::of("far", 0)),
            _ => None,
        };
        assert_eq!(key, expected, "instance at {:?}", instance.model[3]);
    }
}
