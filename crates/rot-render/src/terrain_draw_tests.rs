use super::*;
use crate::{build_draw_groups, terrain_chunks::STEPS, DrawScene, PreparedDraws};
use glam::Vec3;
use rot_assets::Terrain;
use rot_scene::{
    component_scene::{Geometry, MeshLodLevel},
    AlphaMode, MeshLodRows, Object, Primitive, Scene,
};
use std::collections::{BTreeMap, BTreeSet};

const PIXELS: [f32; 2] = [1280.0, 720.0];

type Meshes = BTreeMap<String, Arc<Mesh>>;

/// Gentle hills, 256 units a side.
fn hills() -> Meshes {
    let samples = 257;
    let mut terrain = Terrain::flat([256.0, 256.0], 60.0, samples, samples).unwrap();
    for (index, height) in terrain.heights.iter_mut().enumerate() {
        let (x, z) = ((index % samples) as f32, (index / samples) as f32);
        *height = (((x * 0.04).sin() + (z * 0.05).cos()) * 6_000.0 + 20_000.0) as u16;
    }
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    BTreeMap::from([("hills".to_string(), mesh)])
}

fn terrain(id: &str, x: f32) -> Object {
    let mut object = Object::cube(id, None);
    object.mesh = Some("hills".into());
    object.transform.translation = [x, 0.0, 0.0];
    object
}

fn scene(objects: impl IntoIterator<Item = Object>) -> Scene {
    let mut scene = Scene::empty("terrain");
    scene.objects.extend(objects);
    scene
}

fn build(
    draw: DrawScene<'_>,
    meshes: &Meshes,
    eye: Vec3,
    to: Vec3,
    shadows: bool,
) -> PreparedDraws {
    let camera = Mat4::perspective_rh(1.0, PIXELS[0] / PIXELS[1], 0.1, 4000.0)
        * Mat4::look_at_rh(eye, to, Vec3::Y);
    build_draw_groups::<false>(
        &draw,
        draw.scene,
        meshes,
        &BTreeMap::new(),
        &[],
        false,
        camera,
        eye.extend(1.0).to_array(),
        shadows,
    )
}

fn in_pixels(scene: &Scene) -> DrawScene<'_> {
    DrawScene {
        pixels: PIXELS,
        ..DrawScene::from(scene)
    }
}

fn drawn(prepared: &PreparedDraws) -> Vec<&TerrainDraw> {
    (prepared.groups.iter())
        .filter_map(|group| group.terrain.as_ref())
        .collect()
}

#[test]
fn two_objects_of_one_mesh_choose_apart() {
    let meshes = hills();
    let scene = scene([terrain("near", 0.0), terrain("far", 1500.0)]);
    let eye = Vec3::new(-150.0, 40.0, 0.0);
    let prepared = build(in_pixels(&scene), &meshes, eye, Vec3::X * 1500.0, false);
    assert_eq!(prepared.groups.len(), 2);
    let [near, far] = drawn(&prepared)[..] else {
        panic!("a group for each terrain");
    };
    assert_ne!(near.steps, far.steps);
    let sum = |draw: &TerrainDraw| draw.steps.iter().sum::<usize>();
    assert!(sum(near) < sum(far));
    for (group, x) in prepared.groups.iter().zip([0.0, 1500.0]) {
        assert_eq!(group.instances.len(), 1);
        assert_eq!(group.instances[0].model[3][0], x);
    }
    // One instance after the other in the buffer all groups share.
    assert_eq!(prepared.groups[0].range, 0..1);
    assert_eq!(prepared.groups[1].range, 1..2);
}

#[test]
fn the_ranges_hold_the_triangles_of_the_chunks_in_view_and_the_count_is_true() {
    let meshes = hills();
    let scene = scene([terrain("ground", 0.0)]);
    let eye = Vec3::new(0.0, 40.0, 0.0);
    let to = Vec3::new(100.0, 20.0, 30.0);
    let prepared = build(in_pixels(&scene), &meshes, eye, to, false);
    let [draw] = drawn(&prepared)[..] else {
        panic!("one terrain");
    };
    assert!(draw.steps.iter().collect::<BTreeSet<_>>().len() > 1);
    let mut indices = Vec::new();
    draw.write_indices(&mut indices);
    let shown: usize = draw.in_view.iter().map(|range| range.len()).sum();
    assert_eq!(prepared.triangles, shown as u64 / 3);
    assert!(shown < indices.len(), "ground behind the camera is skipped");
    assert!(prepared.triangles < meshes["hills"].indices.len() as u64 / 3 / 3);
    // Each chunk is drawn or not as a whole, and by where it is.
    let camera = Mat4::perspective_rh(1.0, PIXELS[0] / PIXELS[1], 0.1, 4000.0)
        * Mat4::look_at_rh(eye, to, Vec3::Y);
    let vertices = &meshes["hills"].vertices;
    for chunk in 0..draw.steps.len() {
        let range = draw.starts[chunk]..draw.starts[chunk + 1];
        let mut own = Vec::new();
        draw.detail.chunks.triangles(chunk, &draw.steps, &mut own);
        assert_eq!(indices[range.start as usize..range.end as usize], own);
        let is_drawn =
            (draw.in_view.iter()).any(|drawn| drawn.start <= range.start && range.end <= drawn.end);
        let on_screen = own.iter().any(|&index| {
            let at = camera * Vec3::from(vertices[index as usize].position).extend(1.0);
            at.w > 0.1 && at.x.abs() < at.w && at.y.abs() < at.w
        });
        assert!(is_drawn || !on_screen, "chunk {chunk} is missing");
    }
    // Every joined range ends where a gap begins.
    assert!(draw
        .in_view
        .windows(2)
        .all(|pair| pair[0].end < pair[1].start));
}

/// What a light draws of the first group once its indices are on the card,
/// by the choice shadow passes make.
fn in_light(prepared: &PreparedDraws, light: Option<&Frustum>) -> Vec<Range<u32>> {
    let group = &prepared.groups[0];
    assert!(group.terrain.is_some());
    match group.select_in_light(group.terrain.as_ref(), 7, light) {
        Parts::Chunks(ranges) => ranges,
        Parts::Whole(_) => panic!("a prepared terrain is drawn in chunks"),
    }
}

/// A light straight above `at` that sees 40 by 40 units.
fn lamp(at: f32) -> Option<Frustum> {
    let (eye, to) = (Vec3::new(at, 200.0, 0.0), Vec3::new(at, 0.0, 0.0));
    Frustum::from_view_projection(
        Mat4::orthographic_rh(-20.0, 20.0, -20.0, 20.0, 0.1, 500.0)
            * Mat4::look_at_rh(eye, to, Vec3::Z),
    )
}

#[test]
fn shadows_use_the_steps_of_the_camera() {
    let meshes = hills();
    let scene = scene([terrain("ground", 0.0)]);
    let eye = Vec3::new(0.0, 40.0, 0.0);
    let prepared = build(in_pixels(&scene), &meshes, eye, Vec3::X * 100.0, true);
    let [draw] = drawn(&prepared)[..] else {
        panic!("one terrain");
    };
    let end = *draw.starts.last().unwrap();
    // A light that sees everything draws every chunk, also those behind the
    // camera, from the same indices.
    let all = in_light(&prepared, None);
    assert!(matches!(&all[..], [one] if *one == (0..end)));
    assert!(count(&draw.in_view) < end);
    // One that sees a part draws that part, wherever the camera looks.
    let light = lamp(-100.0);
    let part = in_light(&prepared, light.as_ref());
    assert!(!part.is_empty() && count(&part) < end);
    let seen = |ranges: &[Range<u32>], at: u32| ranges.iter().any(|range| range.contains(&at));
    assert!(part.iter().all(|range| !seen(&draw.in_view, range.start)));

    // All of it behind the camera: nothing in view, and a light there still
    // draws its chunks, at the steps the camera chose.
    let away = build(
        in_pixels(&scene),
        &meshes,
        Vec3::X * 300.0,
        Vec3::X * 900.0,
        true,
    );
    let [draw] = drawn(&away)[..] else {
        panic!("it still casts");
    };
    assert!(draw.in_view.is_empty() && away.groups[0].visible_range.is_empty());
    assert_eq!(away.triangles, 0);
    assert!(draw.steps.iter().any(|&step| step > 1));
    let mut indices = Vec::new();
    draw.write_indices(&mut indices);
    let all = in_light(&away, None);
    assert!(matches!(&all[..], [one] if *one == (0..indices.len() as u32)));
    let part = in_light(&away, light.as_ref());
    assert!(!part.is_empty() && count(&part) < indices.len() as u32);
    let mut wanted = Vec::new();
    for (chunk, start) in draw.starts[..draw.steps.len()].iter().enumerate() {
        if seen(&part, *start) {
            (draw.detail.chunks).triangles(chunk, &draw.steps, &mut wanted);
        }
    }
    let drawn: Vec<u32> = (part.iter())
        .flat_map(|range| &indices[range.start as usize..range.end as usize])
        .copied()
        .collect();
    assert_eq!(drawn, wanted);
    // Until its indices are there, the whole mesh stands in.
    let group = &away.groups[0];
    assert_eq!(group.select_in_light(None, 7, None), Parts::Whole(7));
}

#[test]
fn whole_terrains_and_other_scenes_are_drawn_as_before() {
    let meshes = hills();
    let eye = Vec3::new(-150.0, 40.0, 0.0);
    let look = |prepared: &PreparedDraws| -> Vec<_> {
        (prepared.groups.iter())
            .map(|group| {
                (
                    group.key.clone(),
                    group.range.clone(),
                    group.visible_range.clone(),
                    bytemuck::cast_slice::<_, u8>(&group.instances).to_vec(),
                )
            })
            .collect()
    };
    let same_as_before = |scene: &Scene, meshes: &Meshes| {
        let now = build(in_pixels(scene), meshes, eye, Vec3::ZERO, true);
        let before = build(DrawScene::from(scene), meshes, eye, Vec3::ZERO, true);
        assert!(drawn(&now).is_empty() && drawn(&before).is_empty());
        assert_eq!(look(&now), look(&before));
        assert_eq!(now.triangles, before.triangles);
    };
    // No terrain: imported and built-in meshes.
    let mut objects = Vec::new();
    for index in 0..6 {
        let mut object = Object::cube(format!("prop-{index}"), None);
        object.transform.translation[0] = index as f32 * 3.0;
        if index % 2 == 0 {
            object.mesh = Some("model".into());
        }
        objects.push(object);
    }
    let model = Arc::new(rot_scene::builtin_mesh(Primitive::Sphere).as_ref().clone());
    same_as_before(
        &scene(objects),
        &BTreeMap::from([("model".to_string(), model)]),
    );
    // A terrain a camera sees through, or whose material moves its vertices.
    for change in [
        |material: &mut rot_scene::OpaqueMaterial| material.alpha_mode = AlphaMode::Blend,
        |material: &mut rot_scene::OpaqueMaterial| {
            material.surface_shader = Some(
                "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.0, uv.x, 0.0); }"
                    .into(),
            );
        },
    ] {
        let mut ground = terrain("ground", 0.0);
        ground.material = Some("ground".into());
        let mut scene = scene([ground]);
        let mut material = rot_scene::OpaqueMaterial::default();
        change(&mut material);
        scene.materials.insert("ground".into(), material);
        same_as_before(&scene, &meshes);
    }
}

#[test]
fn a_terrain_with_baked_light_is_drawn_whole() {
    let meshes = hills();
    let scene = scene([terrain("ground", 0.0)]);
    let vertices = meshes["hills"].vertices.len() as u32;
    let baked = rot_scene::BakedLighting {
        texture: "light".into(),
        inputs: "0".repeat(64),
        renderers: vec![rot_scene::BakedRenderer {
            component: "baked".into(),
            mesh: "0123456789abcdef".into(),
            vertices,
            offset: 0,
            lightmap: None,
        }],
        layout: 0,
    };
    let light = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::Rgba16Float,
        width: vertices,
        height: 1,
        mips: vec![rot_assets::TextureMip {
            width: vertices,
            height: 1,
            bytes: vec![0; vertices as usize * 8],
        }],
    };
    let textures = BTreeMap::from([("light".to_string(), Arc::new(light))]);
    let eye = Vec3::new(-150.0, 40.0, 0.0);
    let camera = Mat4::perspective_rh(1.0, PIXELS[0] / PIXELS[1], 0.1, 4000.0)
        * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
    let all = meshes["hills"].indices.len() as u64 / 3;
    // The same static renderer with its entry in the bake, and without one.
    for (component, whole) in [("baked", true), ("other", false)] {
        let mut rows = rot_scene::StaticRowsBuilder::new(Some(&baked));
        rows.set(0, component);
        let rows = rows.finish();
        let draw = DrawScene {
            static_rows: Some(&rows),
            ..in_pixels(&scene)
        };
        let prepared = build_draw_groups::<false>(
            &draw,
            &scene,
            &meshes,
            &textures,
            &[],
            false,
            camera,
            eye.extend(1.0).to_array(),
            false,
        );
        assert_eq!(drawn(&prepared).is_empty(), whole, "{component}");
        assert_eq!(prepared.triangles == all, whole, "{component}");
    }
}

#[test]
fn an_authored_lod_list_wins() {
    let meshes = hills();
    let scene = scene([terrain("ground", 0.0)]);
    let rows = MeshLodRows::new(vec![Some(rot_scene::MeshLods::new(&[MeshLodLevel {
        screen_height: 0.001,
        geometry: Geometry::Cube,
    }]))]);
    let draw = DrawScene {
        lod_rows: Some(&rows),
        ..in_pixels(&scene)
    };
    let eye = Vec3::new(-150.0, 40.0, 0.0);
    let prepared = build(draw, &meshes, eye, Vec3::ZERO, false);
    assert!(drawn(&prepared).is_empty());
    assert_eq!(prepared.triangles, meshes["hills"].indices.len() as u64 / 3);
}

#[test]
fn a_baked_picture_and_a_low_lod_bias_reach_the_choice() {
    let meshes = hills();
    let scene = scene([terrain("ground", 0.0)]);
    let steps = |pixels: [f32; 2], lod_bias: f32| {
        let draw = DrawScene {
            pixels,
            lod_bias,
            ..DrawScene::from(&scene)
        };
        let eye = Vec3::new(-300.0, 60.0, 0.0);
        let prepared = build(draw, &meshes, eye, Vec3::ZERO, false);
        drawn(&prepared)[0].steps.clone()
    };
    // Reflection captures ask for the full ground.
    assert!(steps([f32::INFINITY; 2], 1.0).iter().all(|&step| step == 1));
    let sum = |steps: Vec<usize>| steps.iter().sum::<usize>();
    assert!(sum(steps(PIXELS, 0.25)) > sum(steps(PIXELS, 1.0)));
    assert!(sum(steps(PIXELS.map(|side| side * 4.0), 1.0)) < sum(steps(PIXELS, 1.0)));
    assert!(steps(PIXELS, 1.0).iter().all(|step| STEPS.contains(step)));
}
