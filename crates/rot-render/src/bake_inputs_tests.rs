use super::*;
use rot_scene::{component_scene::ComponentScene, ComponentDrawPlan};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize};

fn renderer(id: &str, translation: [f32; 3], scale: [f32; 3], is_static: bool) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": translation, "rotation": [0, 0, 0], "scale": scale},
        "components": [{"id": format!("{id}-mesh"), "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "cube"}, "tint": [1, 1, 1, 1], "material": "stone",
            "static": is_static}]})
}

fn yard() -> Value {
    json!({"id": "yard", "objects": [
        {"id": "sun", "name": "Sun", "enabled": true, "parent": null,
            "transform": {"translation": [0, 0, 0], "rotation": [-0.9, 0.4, 0], "scale": [1, 1, 1]},
            "components": [{"id": "sun-light", "enabled": true, "type": "light",
                "color": [1, 0.9, 0.8], "intensity": 2.0,
                "kind": {"type": "directional", "shadow": {"enabled": true, "quality": "standard",
                    "depth_bias_texels": 0.8, "normal_bias_texels": 0.7}}}]},
        renderer("floor", [0.0, -0.5, 0.0], [8.0, 1.0, 8.0], true),
        renderer("wall", [3.0, 1.0, 0.0], [0.5, 3.0, 4.0], true),
        renderer("crate", [0.0, 0.5, 0.0], [1.0, 1.0, 1.0], false)],
        "materials": {"stone": {"tint": [0.6, 0.5, 0.4],
            "response": {"type": "dielectric", "roughness": 0.8}, "metallic": 0,
            "filter": "linear", "address": "repeat"}},
        "ambient": {"color": [1, 1, 1], "intensity": 0.2},
        "sky": {"zenith": [0.11, 0.28, 0.63], "horizon": [0.45, 0.69, 0.9],
            "ground": [0.08, 0.12, 0.18], "intensity": 0.95, "show_backdrop": true}})
}

fn frame(scene: &Value) -> SceneDrawFrame {
    let file = json!({"format": "rot-scene", "format_version": 23, "scene": scene});
    let scene = ComponentScene::read_json(file.to_string().as_bytes()).unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap()
}

fn inputs(scene: &Value) -> String {
    inputs_at(scene, 8)
}

fn inputs_at(scene: &Value, texels_per_metre: u32) -> String {
    let frame = frame(scene);
    let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
    collect(
        &frame,
        &meshes,
        &textures,
        &|_| false,
        &mut MeshDigests::default(),
        texels_per_metre,
    )
    .inputs()
    .to_owned()
}

#[test]
fn baked_lighting_inputs_follow_static_scenery_lights_and_sky() {
    let base = yard();
    let hash = inputs(&base);
    assert_eq!(hash.len(), 64);
    assert_eq!(inputs(&base), hash, "the same scene hashes the same");

    let mut moved_crate = base.clone();
    moved_crate["objects"][3]["transform"]["translation"] = json!([1.0, 0.5, 1.0]);
    assert_eq!(inputs(&moved_crate), hash, "a moving object is not read");

    let mut changes = Vec::new();
    let mut moved_wall = base.clone();
    moved_wall["objects"][2]["transform"]["translation"] = json!([2.5, 1.0, 0.0]);
    changes.push(("static transform", moved_wall));
    let mut tint = base.clone();
    tint["materials"]["stone"]["tint"] = json!([0.6, 0.5, 0.5]);
    changes.push(("material", tint));
    let mut coat = base.clone();
    coat["materials"]["stone"]["coat"] = json!(1.0);
    changes.push(("coat", coat));
    let mut light = base.clone();
    light["objects"][0]["components"][0]["intensity"] = json!(2.5);
    changes.push(("light", light));
    let mut sky = base.clone();
    sky["sky"]["intensity"] = json!(0.5);
    changes.push(("sky", sky));
    let mut not_static = base.clone();
    not_static["objects"][2]["components"][0]["static"] = json!(false);
    changes.push(("Static", not_static));
    for (what, scene) in changes {
        assert_ne!(inputs(&scene), hash, "{what} changes the inputs");
    }
    assert_ne!(
        inputs_at(&base, 16),
        hash,
        "Texels per Metre changes the inputs"
    );
}

#[test]
fn baked_lighting_bake_lists_each_static_renderer_in_texture_order() {
    let frame = frame(&yard());
    let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
    let collected = collect(
        &frame,
        &meshes,
        &textures,
        &|_| false,
        &mut MeshDigests::default(),
        8,
    );
    assert_eq!(collected.receiving_vertices(), 48);
    let baked = collected
        .bake(
            collected.lightmaps(),
            NonZeroUsize::new(2).unwrap(),
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
        )
        .unwrap();
    let cube = mesh_digest(rot_scene::builtin_cube());
    let lightmaps: Vec<_> = baked
        .renderers
        .iter()
        .map(|renderer| renderer.lightmap.expect("a cube has flat charts"))
        .collect();
    assert_eq!(
        baked.renderers,
        [
            BakedRenderer {
                component: "floor-mesh".into(),
                mesh: cube.clone(),
                vertices: 24,
                offset: 0,
                lightmap: Some(lightmaps[0]),
            },
            BakedRenderer {
                component: "wall-mesh".into(),
                mesh: cube,
                vertices: 24,
                offset: 24,
                lightmap: Some(lightmaps[1]),
            },
        ]
    );
    // The lightmaps follow the vertices, one after the other, laid out for
    // each piece's size: 8 by 1 by 8 metres, and 0.5 by 3 by 4.
    assert_eq!(lightmaps[0].offset, 48);
    assert_eq!(lightmaps[0].density, [64.0, 8.0, 64.0]);
    assert_eq!(lightmaps[1].density, [4.0, 24.0, 32.0]);
    let size = |map: &rot_scene::BakedLightmap| u64::from(map.width) * u64::from(map.height);
    assert_eq!(u64::from(lightmaps[1].offset), 48 + size(&lightmaps[0]));
    assert_eq!(baked.texels, size(&lightmaps[0]) + size(&lightmaps[1]));
    assert_eq!((baked.per_vertex, baked.texels_per_metre), (0, 8));
    assert_eq!(baked.inputs, collected.inputs());
    assert_eq!(baked.vertices, 48);
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Hdr,
        &baked.hdr,
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    let total = 48 + baked.texels as usize;
    assert_eq!(
        (texture.mips[0].width, texture.mips[0].height),
        (TEXTURE_WIDTH as u32, total.div_ceil(TEXTURE_WIDTH) as u32)
    );
    // The floor's top face sees the sky; every vertex has some light.
    let light = |texel: usize| {
        let bytes = &texture.mips[0].bytes[texel * 8..texel * 8 + 6];
        Vec3::new(
            half::f16::from_le_bytes([bytes[0], bytes[1]]).to_f32(),
            half::f16::from_le_bytes([bytes[2], bytes[3]]).to_f32(),
            half::f16::from_le_bytes([bytes[4], bytes[5]]).to_f32(),
        )
    };
    assert!((0..48).any(|texel| light(texel).max_element() > 0.05));
    // So does the middle of the floor's lightmap: every texel of a chart
    // that a triangle touches was traced or filled from its neighbours.
    let floor = lightmaps[0];
    let charted = (0..size(&floor) as usize)
        .filter(|&texel| light(floor.offset as usize + texel).max_element() > 0.05)
        .count();
    assert!(charted * 2 > size(&floor) as usize, "{charted} lit texels");

    // An entry whose mesh changed its vertex count is reported.
    let mut stored = rot_scene::BakedLighting {
        texture: "light".into(),
        inputs: baked.inputs.clone(),
        renderers: baked.renderers.clone(),
        layout: 0,
    };
    assert!(collected.mismatched(&stored).is_empty());
    stored.renderers[1].vertices = 8;
    stored.renderers[0].component = "gone-mesh".into();
    assert_eq!(collected.mismatched(&stored), ["wall-mesh"]);
}

#[test]
fn baked_lighting_texture_round_trips_through_the_hdr_importer() {
    let values: Vec<[f32; 3]> = (0..TEXTURE_WIDTH + 5)
        .map(|index| {
            let t = index as f32 / 97.0;
            [
                0.01 + t.sin().abs() * 3.0,
                0.5 * (t * 0.3).cos().abs(),
                if index % 7 == 0 {
                    0.0
                } else {
                    40.0 * t.fract()
                },
            ]
        })
        .collect();
    let bytes = encode_hdr(&values);
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Hdr,
        &bytes,
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    let mip = &texture.mips[0];
    assert_eq!((mip.width, mip.height), (TEXTURE_WIDTH as u32, 2));
    for (index, value) in values.iter().enumerate() {
        let at = index * 8;
        let peak = value.iter().copied().fold(0.0, f32::max);
        for (channel, &expected) in value.iter().enumerate() {
            let read = half::f16::from_le_bytes([
                mip.bytes[at + 2 * channel],
                mip.bytes[at + 2 * channel + 1],
            ])
            .to_f32();
            assert!(
                (read - expected).abs() <= peak * 0.01,
                "texel {index} channel {channel}: {read} for {expected}"
            );
        }
    }
    let unused = &mip.bytes[values.len() * 8..];
    assert!(unused
        .as_chunks::<8>()
        .0
        .iter()
        .all(|texel| texel[..6] == [0; 6]));
    assert_eq!(texture_size(0), (1, 1));
    assert_eq!(texture_size(TEXTURE_WIDTH), (TEXTURE_WIDTH, 1));
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Release bake times of two samples, with every core but one as the
/// editor uses: `cargo test --release -p rot-render --lib -- --ignored
/// baked_lighting_sample_bake_times --nocapture`.
#[test]
#[ignore = "release timing of the Beacon Workshop and Modular Kit bakes"]
fn baked_lighting_sample_bake_times() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let threads = std::thread::available_parallelism()
        .map_or(1, |cores| cores.get().saturating_sub(1))
        .try_into()
        .unwrap_or(NonZeroUsize::MIN);
    for (folder, file) in [
        ("beacon-workshop", "workshop.scene.json"),
        ("modular-kit", "kit.scene.json"),
    ] {
        let example = root.join("examples/content").join(folder);
        let scratch = root.join("target/tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        // Opening a project registers its assets, so read a copy.
        let project = tempfile::Builder::new()
            .prefix("bake-times-")
            .tempdir_in(scratch)
            .unwrap();
        copy_dir(&example.join("Assets"), &project.path().join("Assets"));
        let (assets, _) = rot_assets::AssetStore::open_project(project.path()).unwrap();
        let (meshes, textures) = (assets.mesh_snapshots(), assets.texture_snapshots());
        let scene = ComponentScene::read_project_scene(&example.join(file)).unwrap();
        let start = std::time::Instant::now();
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
        let collected = collect(
            &frame,
            &meshes,
            &textures,
            &|_| false,
            &mut MeshDigests::default(),
            scene.texels_per_metre(),
        );
        let baked = collected
            .bake(
                collected.lightmaps(),
                threads,
                &AtomicBool::new(false),
                &AtomicUsize::new(0),
            )
            .unwrap();
        eprintln!(
            "{folder}: {} renderers, {} vertices ({} moved out, {} filled), {threads} threads, {:.3} s",
            baked.renderers.len(),
            baked.vertices,
            baked.nudged,
            baked.rejected,
            start.elapsed().as_secs_f64()
        );
        assert!(baked.vertices > 0);
    }
}

/// The Light Shapes room's wall over its window and the two walls under it
/// meet along one line, and the light a bake gives them runs on across it.
/// Those two were once laid out along their own normals, so each held one
/// value for its whole side.
#[test]
fn baked_lightmaps_run_on_from_wall_to_wall() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/light-shapes/light-shapes.scene.json");
    let scene = ComponentScene::read_project_scene(&file).unwrap();
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
    let collected = collect(
        &frame,
        &meshes,
        &textures,
        &|_| false,
        &mut MeshDigests::default(),
        scene.texels_per_metre(),
    );
    let layouts = collected.lightmaps().layouts;
    let input = Input {
        surfaces: collected.pieces.iter().map(surface).collect(),
        lights: collected.lights.clone(),
        cookies: collected.cookies.clone(),
        sky: collected.sky,
    };
    let traced = bake_lighting::trace_with_lightmaps(
        &input,
        &layouts,
        NonZeroUsize::new(4).unwrap(),
        &AtomicBool::new(false),
        &AtomicUsize::new(0),
    )
    .unwrap();
    // The green light at a point of a wall's side toward the room.
    let light = |wall: &str, y: f32, z: f32| {
        let index = collected
            .pieces
            .iter()
            .position(|piece| *piece.component == *wall)
            .unwrap();
        let (wall, layout) = (&input.surfaces[index], layouts[index].as_ref().unwrap());
        let start = traced.maps.iter().find(|map| map.0 == index).unwrap().1;
        let corners = wall
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|corners| corners.map(|corner| corner as usize))
            .find(|corners| wall.normals[corners[0]].x > 0.9)
            .unwrap();
        let [a, b, c] = corners.map(|corner| {
            let at = wall.positions[corner];
            glam::Vec2::new(at.y, at.z)
        });
        let [u, v, w] = corners.map(|corner| glam::Vec2::from(layout.coords[corner].unwrap()));
        let to_texels =
            glam::Mat2::from_cols(v - u, w - u) * glam::Mat2::from_cols(b - a, c - a).inverse();
        let texel = (u + to_texels * (glam::Vec2::new(y, z) - a)).as_uvec2();
        traced.values[start + (texel.y * layout.width + texel.x) as usize][1]
    };
    for (wall, from, to) in [
        ("wall-beside-window-mesh", -3.9, -2.6),
        ("wall-near-window-mesh", -0.4, 3.9),
    ] {
        let (mut darkest, mut brightest) = (f32::INFINITY, 0.0_f32);
        for step in 0..=10 {
            let z = from + (to - from) * step as f32 / 10.0;
            let (over, under) = (
                light("wall-over-window-mesh", 2.35, z),
                light(wall, 2.25, z),
            );
            assert!(
                (over - under).abs() < 0.35 * over,
                "{wall} at z {z}: {under} under the line, {over} over it"
            );
            darkest = darkest.min(under);
            brightest = brightest.max(under);
        }
        assert!(
            brightest > 1.8 * darkest,
            "{wall} is lit unevenly: {darkest} to {brightest}"
        );
    }
}
