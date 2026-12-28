//! Baked lighting turns static scenery in a closed amber room amber, leaves
//! a moving object on real-time light, and leaves a scene without a usable
//! bake drawing exactly as before.
use super::{particle_probe::Harness, *};
use half::f16;
use rot_scene::{
    component_scene::{CameraClip, ComponentScene, TransformCameraPose, TransformProjection},
    Ambient, AntiAliasing, BakedLighting, ComponentDrawPlan, DisplayProfile, PostProcess,
    SceneDrawFrame, Sky,
};
use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicBool, AtomicUsize},
};

const BLUE: [f32; 3] = [0.08, 0.3, 0.9];
const AMBER: [f32; 3] = [1.0, 0.45, 0.08];
const GREY: f32 = 0.5;

fn wall(id: &str, center: [f32; 3], scale: [f32; 3]) -> String {
    renderer(id, center, scale, r#"{"type": "cube"}"#, "kiln", true)
}

fn renderer(
    id: &str,
    center: [f32; 3],
    scale: [f32; 3],
    geometry: &str,
    material: &str,
    is_static: bool,
) -> String {
    format!(
        r#"{{"id": "{id}", "name": "{id}", "enabled": true, "parent": null,
            "transform": {{"translation": {center:?}, "rotation": [0, 0, 0], "scale": {scale:?}}},
            "components": [{{"id": "{id}-mesh", "enabled": true, "type": "mesh_renderer",
                "geometry": {geometry}, "tint": [1, 1, 1, 1], "material": "{material}",
                "static": {is_static}}}]}}"#
    )
}

/// A static grey box and a moving grey sphere in a closed room whose walls
/// glow amber, under a blue sky.
fn room() -> ComponentScene {
    let objects = [
        wall("floor", [0.0, -2.0, 0.0], [4.2, 0.1, 4.2]),
        wall("ceiling", [0.0, 2.0, 0.0], [4.2, 0.1, 4.2]),
        wall("east", [2.0, 0.0, 0.0], [0.1, 4.2, 4.2]),
        wall("west", [-2.0, 0.0, 0.0], [0.1, 4.2, 4.2]),
        wall("north", [0.0, 0.0, -2.0], [4.2, 4.2, 0.1]),
        wall("south", [0.0, 0.0, 2.0], [4.2, 4.2, 0.1]),
        renderer(
            "box",
            [-0.6, -1.5, 0.0],
            [0.8, 1.0, 0.8],
            r#"{"type": "cube"}"#,
            "grey",
            true,
        ),
        renderer(
            "ball",
            [0.6, -1.4, 0.0],
            [0.8, 0.8, 0.8],
            r#"{"type": "primitive", "shape": "sphere"}"#,
            "grey",
            false,
        ),
    ]
    .join(",");
    let file = format!(
        r#"{{"format": "rot-scene", "format_version": 23, "scene": {{"id": "baked-room",
            "objects": [{objects}],
            "materials": {{
                "grey": {{"tint": [{GREY}, {GREY}, {GREY}],
                    "response": {{"type": "dielectric", "roughness": 1.0}}, "metallic": 0,
                    "filter": "linear", "address": "repeat"}},
                "kiln": {{"tint": [0.02, 0.02, 0.02], "emission_color": {AMBER:?},
                    "emission_intensity": 2.0, "filter": "linear", "address": "repeat"}}}}}}}}"#
    );
    let mut scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    scene.ambient = Some(Ambient {
        color: [0.0; 3],
        intensity: 0.0,
    });
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    scene.sky = Some(Sky {
        zenith: BLUE,
        horizon: BLUE,
        ground: BLUE,
        intensity: 1.0,
        show_backdrop: true,
    });
    scene
}

/// Straight down from under the ceiling: the box's top at the left
/// quarter, the ball's top at the right quarter.
fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 1.6, 0.0],
        forward: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, -1.0],
        projection: TransformProjection::Orthographic { vertical_size: 2.4 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.05,
            far: Some(4.0),
        }),
    }
}

fn frame_bytes(harness: &Harness) -> (Vec<u8>, u32) {
    let texture = {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        let target = resources.views[ViewKey::Scene.index()]
            .as_ref()
            .unwrap()
            .target
            .as_ref()
            .unwrap();
        assert_eq!(target.format, HDR_COLOR);
        target.color.texture().clone()
    };
    let bytes = matched_sdr::read_texture(&harness.render.device, &harness.render.queue, &texture);
    (bytes, texture.width())
}

fn pixel((bytes, width): &(Vec<u8>, u32), u: f32, v: f32) -> Vec3 {
    let height = bytes.len() as u32 / 8 / width;
    let x = (u * *width as f32) as u32;
    let y = (v * height as f32) as u32;
    let at = ((y * width + x) * 8) as usize;
    Vec3::from_array(std::array::from_fn(|channel| {
        let offset = at + channel * 2;
        f16::from_le_bytes([bytes[offset], bytes[offset + 1]]).to_f32()
    }))
}

/// The baked value at the middle of the cube's top face: the mean of the
/// two vertices on the diagonal its triangles share.
fn top_center(texture: &rot_assets::Texture, offset: u32) -> Vec3 {
    let cube = builtin_cube();
    let up = |index: u32| cube.vertices[index as usize].normal[1] > 0.99;
    let mut shared = Vec::new();
    let top: Vec<_> = cube
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|triangle| triangle.iter().all(|&index| up(index)))
        .collect();
    assert_eq!(top.len(), 2);
    for &index in top[0] {
        if top[1].contains(&index) {
            shared.push(index);
        }
    }
    assert_eq!(shared.len(), 2);
    let texel = |index: u32| {
        let at = ((offset + index) * 8) as usize;
        let bytes = &texture.mips[0].bytes;
        Vec3::from_array(std::array::from_fn(|channel| {
            let offset = at + channel * 2;
            f16::from_le_bytes([bytes[offset], bytes[offset + 1]]).to_f32()
        }))
    };
    (texel(shared[0]) + texel(shared[1])) * 0.5
}

#[test]
#[ignore = "offscreen Vulkan baked lighting on static scenery"]
fn baked_lighting_gpu_probe() {
    let harness = Harness::new([96, 96], 1);
    let mut textures = BTreeMap::new();
    let draw = |scene: &ComponentScene, textures: &BTreeMap<String, Arc<rot_assets::Texture>>| {
        let frame: SceneDrawFrame =
            ComponentDrawPlan::build_initial_frame(scene, 0, &Default::default()).unwrap();
        harness.draw_from(&frame, textures, false, ShadingMode::Lit, camera());
        frame_bytes(&harness)
    };
    let (box_top, ball_top) = ((0.25, 0.5), (0.75, 0.5));

    let mut scene = room();
    let plain = draw(&scene, &textures);
    let sky_box = pixel(&plain, box_top.0, box_top.1);
    let sky_ball = pixel(&plain, ball_top.0, ball_top.1);
    assert!(
        sky_box.z > sky_box.x * 2.0,
        "the sky lights the box {sky_box}"
    );
    assert_eq!(
        super::reflection_probe_tests::local_pipeline_variants(&harness),
        0,
        "a scene without a bake keeps the plain pipeline"
    );

    // Bake from the same frame the editor would.
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let meshes = BTreeMap::new();
    let collected = bake_inputs::collect(
        &frame,
        &meshes,
        &textures,
        &|_| false,
        &mut bake_inputs::MeshDigests::default(),
        scene.texels_per_metre(),
    );
    let start = std::time::Instant::now();
    let baked = collected
        .bake(
            collected.lightmaps(),
            NonZeroUsize::new(2).unwrap(),
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
        )
        .unwrap();
    eprintln!(
        "room bake: {} vertices in {:.1} ms",
        baked.vertices,
        start.elapsed().as_secs_f64() * 1000.0
    );
    let entry = baked
        .renderers
        .iter()
        .find(|renderer| renderer.component == "box-mesh")
        .unwrap()
        .clone();
    assert!(
        baked
            .renderers
            .iter()
            .all(|renderer| renderer.component != "ball-mesh"),
        "a moving renderer has no entry"
    );
    let texture = Arc::new(
        rot_assets::decode_texture_source(
            rot_assets::TextureSourceFormat::Hdr,
            &baked.hdr,
            rot_assets::TextureRole::BaseColor,
        )
        .unwrap(),
    );
    // As a bake from before lightmaps stored it: per-vertex values only.
    scene.baked_lighting = Some(BakedLighting {
        texture: "light".into(),
        inputs: baked.inputs.clone(),
        renderers: baked
            .renderers
            .iter()
            .map(|renderer| rot_scene::BakedRenderer {
                lightmap: None,
                ..renderer.clone()
            })
            .collect(),
        layout: 0,
    });

    // Until its texture is loaded, the bake changes nothing.
    let unloaded = draw(&scene, &textures);
    assert!(unloaded.0 == plain.0, "an unloaded bake draws as before");
    assert_eq!(
        super::reflection_probe_tests::local_pipeline_variants(&harness),
        0
    );

    textures.insert("light".to_string(), Arc::clone(&texture));
    let lit = draw(&scene, &textures);
    let baked_box = pixel(&lit, box_top.0, box_top.1);
    let baked_ball = pixel(&lit, ball_top.0, ball_top.1);
    eprintln!("box top: sky {sky_box}, baked {baked_box}; ball top: {sky_ball}, {baked_ball}");
    assert!(
        baked_box.x > baked_box.z * 2.0 && baked_box.x > sky_box.x * 2.0,
        "the static box turns amber {baked_box}, sky {sky_box}"
    );
    assert!(
        (baked_ball - sky_ball).abs().max_element() <= 2e-3,
        "the moving ball keeps its light {baked_ball}, before {sky_ball}"
    );
    assert!(
        super::reflection_probe_tests::local_pipeline_variants(&harness) >= 1,
        "the baked lighting variant drew the box"
    );

    // Diffuse light is about 0.96 of the albedo times the baked value.
    let expected = top_center(&texture, entry.offset) * (0.96 * GREY);
    eprintln!("box top red: drawn {}, baked {}", baked_box.x, expected.x);
    assert!(
        (baked_box.x - expected.x).abs() <= expected.x * 0.15,
        "drawn {baked_box}, baked {expected}"
    );

    // A Light Probe baked after lighting sees the baked box: the light
    // above it turns warmer than with the box lit by the sky.
    let mut baker =
        probe_capture::ProbeBaker::new(harness.render.device.clone(), harness.render.queue.clone());
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let mut probe = |textures: &BTreeMap<String, Arc<rot_assets::Texture>>| {
        let sh = baker
            .bake_irradiance(
                probe_capture::ProbeCaptureInputs {
                    frame: &frame,
                    meshes: &meshes,
                    textures,
                    position: [-0.6, -0.6, 0.0],
                },
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap();
        // The band-0 coefficient: the probe's mean light.
        Vec3::from_array(sh[0])
    };
    let before = probe(&BTreeMap::new());
    let after = probe(&textures);
    eprintln!("probe above the box: unbaked {before}, baked {after}");
    assert!(
        after.x / after.z > before.x / before.z * 1.01,
        "the probe sees the baked box: {after}, before {before}"
    );

    // Removing the bake restores the plain frame exactly.
    scene.baked_lighting = None;
    assert!(draw(&scene, &textures).0 == plain.0);
}

/// A material shader that keeps red and dims green and blue.
const REDDEN: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base * vec3(1.0, 0.25, 0.25);
}";

/// Two static grey floor pieces under a blue sky that meet at x = 4, and a
/// thin Shadows Only slab 2 cm over the west half of the first. The second
/// piece's material has its own shader.
fn ledge() -> ComponentScene {
    let slab = r#"{"id": "slab", "name": "slab", "enabled": true, "parent": null,
        "transform": {"translation": [-2.25, 0.03, 0], "rotation": [0, 0, 0], "scale": [4.5, 0.02, 9]},
        "components": [{"id": "slab-mesh", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "cube"}, "tint": [1, 1, 1, 1], "material": "grey",
            "static": true, "cast_shadows": "shadows_only"}]}"#;
    let objects = [
        renderer(
            "floor",
            [0.0, -0.05, 0.0],
            [8.0, 0.1, 8.0],
            r#"{"type": "cube"}"#,
            "grey",
            true,
        ),
        renderer(
            "annex",
            [6.0, -0.05, 0.0],
            [4.0, 0.1, 8.0],
            r#"{"type": "cube"}"#,
            "red",
            true,
        ),
        slab.to_owned(),
    ]
    .join(",");
    let grey = format!(
        r#"{{"tint": [{GREY}, {GREY}, {GREY}], "response": {{"type": "dielectric", "roughness": 1.0}},
            "metallic": 0, "filter": "linear", "address": "repeat"}}"#
    );
    let file = format!(
        r#"{{"format": "rot-scene", "format_version": 23, "scene": {{"id": "ledge",
            "objects": [{objects}], "materials": {{"grey": {grey}, "red": {grey}}}}}}}"#
    );
    let mut scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    scene.materials.get_mut("red").unwrap().surface_shader = Some(Arc::from(REDDEN));
    scene.ambient = Some(Ambient {
        color: [0.0; 3],
        intensity: 0.0,
    });
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    scene.sky = Some(Sky {
        zenith: [0.3, 0.45, 0.9],
        horizon: [0.6, 0.7, 0.9],
        ground: [0.2, 0.2, 0.2],
        intensity: 1.0,
        show_backdrop: true,
    });
    scene
}

/// Straight down over x from -4 to 8 and z from -3 to 3.
fn ledge_camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [2.0, 3.0, 0.0],
        forward: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, -1.0],
        projection: TransformProjection::Orthographic { vertical_size: 6.0 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.05,
            far: Some(6.0),
        }),
    }
}

#[test]
#[ignore = "offscreen Vulkan per-texel baked lighting on static scenery"]
fn baked_lightmap_gpu_probe() {
    let harness = Harness::new([192, 96], 1);
    let draw = |scene: &ComponentScene, textures: &BTreeMap<String, Arc<rot_assets::Texture>>| {
        let frame: SceneDrawFrame =
            ComponentDrawPlan::build_initial_frame(scene, 0, &Default::default()).unwrap();
        // The second frame draws with the material's shader compiled.
        for _ in 0..2 {
            harness.draw_from(&frame, textures, false, ShadingMode::Lit, ledge_camera());
            harness
                .render
                .renderer
                .write()
                .callback_resources
                .get_mut::<Resources>()
                .unwrap()
                .surface_banks
                .finish_pending();
        }
        harness.draw_from(&frame, textures, false, ShadingMode::Lit, ledge_camera());
        frame_bytes(&harness)
    };
    // World x along the middle row; 16 pixels a metre, 2 a texel.
    let at = |image: &(Vec<u8>, u32), x: f32| pixel(image, (x + 4.0) / 12.0, 0.5);

    let mut scene = ledge();
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let (meshes, mut textures) = (BTreeMap::new(), BTreeMap::new());
    let collected = bake_inputs::collect(
        &frame,
        &meshes,
        &textures,
        &|_| false,
        &mut bake_inputs::MeshDigests::default(),
        scene.texels_per_metre(),
    );
    let start = std::time::Instant::now();
    let baked = collected
        .bake(
            collected.lightmaps(),
            NonZeroUsize::new(2).unwrap(),
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
        )
        .unwrap();
    eprintln!(
        "ledge bake: {} vertices and {} texels in {:.1} ms",
        baked.vertices,
        baked.texels,
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(baked.per_vertex, 0);
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Hdr,
        &baked.hdr,
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    textures.insert("light".to_string(), Arc::new(texture));
    let lightmapped = BakedLighting {
        texture: "light".into(),
        inputs: baked.inputs.clone(),
        layout: lightmap_layout::LAYOUT_VERSION,
        renderers: baked.renderers.clone(),
    };
    // The same file read as a bake from before lightmaps: per-vertex only.
    let mut per_vertex = lightmapped.clone();
    per_vertex.layout = 0;
    for renderer in &mut per_vertex.renderers {
        renderer.lightmap = None;
    }

    scene.baked_lighting = Some(per_vertex);
    let vertex = draw(&scene, &textures);
    scene.baked_lighting = Some(lightmapped);
    let texel = draw(&scene, &textures);
    assert!(
        super::reflection_probe_tests::local_pipeline_variants(&harness) >= 1,
        "the baked lighting variant drew the floor"
    );

    // Red: the channel the second piece's shader keeps.
    let red = |image: &(Vec<u8>, u32), x: f32| at(image, x).x;
    let (open, under) = (red(&texel, 3.0), red(&texel, -3.0));
    eprintln!("per-texel: open {open}, under the slab {under}");
    assert!(
        under < open * 0.2,
        "the slab shades the floor: {under} {open}"
    );
    // The edge rises from 20% to 80% within two texels, a quarter metre.
    let level = |image: &(Vec<u8>, u32), x: f32| (red(image, x) - under) / (open - under);
    let xs: Vec<f32> = (-32..=32).map(|step| step as f32 / 32.0).collect();
    let rise = xs
        .iter()
        .copied()
        .find(|&x| level(&texel, x) > 0.2)
        .unwrap();
    let top = xs
        .iter()
        .copied()
        .find(|&x| level(&texel, x) > 0.8)
        .unwrap();
    eprintln!("per-texel edge: 20% at {rise} m, 80% at {top} m");
    assert!(
        top - rise <= 0.25 && rise > -0.25 && top < 0.25,
        "{rise}..{top}"
    );
    // The per-vertex bake of the same file has no edge: one gradient.
    let slope = level(&vertex, 0.25) - level(&vertex, -0.25);
    eprintln!("per-vertex across the edge: {slope}");
    assert!(
        slope.abs() < 0.1,
        "the per-vertex bake shows no edge {slope}"
    );

    // No dark line where the pieces meet at x = 4 or along a chart's edge:
    // every pixel of the open floors is near the open light.
    let height = texel.0.len() as u32 / 8 / texel.1;
    let mut darkest = f32::INFINITY;
    for column in 0..texel.1 {
        let x = (column as f32 + 0.5) / texel.1 as f32 * 12.0 - 4.0;
        if x < 1.0 {
            continue;
        }
        for row in 0..height {
            let value = pixel(&texel, (x + 4.0) / 12.0, (row as f32 + 0.5) / height as f32).x;
            darkest = darkest.min(value / open);
        }
    }
    eprintln!("darkest open pixel: {darkest} of the open light");
    assert!(darkest > 0.9, "a dark seam: {darkest}");

    // The second piece draws its own shader over the baked light.
    let annex = at(&texel, 6.0);
    assert!(
        annex.y < annex.x * 0.4 && (annex.x - open).abs() < open * 0.1,
        "the annex keeps its shader and the bake: {annex}, floor red {open}"
    );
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

/// The GPU time of one Game view frame of `preview`, once it is measured.
fn gpu_frame_us(
    harness: &Harness,
    preview: &component_preview::ComponentPreview,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
) -> Option<f64> {
    maintain_assets(&harness.render, &harness.context).unwrap();
    let profile = profiler::Receipt::default();
    harness.composite(false, |ui| {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let mut navigation = NavigationOptions {
                view_key: ViewKey::Game,
                show_controls: false,
                player_view: true,
                profiler: Some(profile.clone()),
                ..Default::default()
            };
            let surface = allocate_viewport(ui, preview.scene(), &[], &mut navigation);
            preview.render(ui, &[], meshes, textures, &mut navigation, surface);
        });
    });
    harness
        .render
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    match profile.sample().gpu {
        profiler::Gpu::MeasuredUs(us) => Some(us),
        _ => None,
    }
}

/// Bake time, file size and Game view GPU frame cost of Beacon Workshop at
/// its Texels per Metre, against its per-vertex bake and no bake:
/// `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json cargo test
/// --release -p rot-render --lib -- --ignored --nocapture
/// beacon_workshop_lightmap_cost`.
#[test]
#[ignore = "release timing of the Beacon Workshop lightmap bake and its frame cost"]
fn beacon_workshop_lightmap_cost() {
    let load = || {
        std::fs::read_to_string("/proc/loadavg")
            .map(|text| {
                text.split_whitespace()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_else(|_| "unavailable".into())
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let example = root.join("examples/content/beacon-workshop");
    let scratch = root.join("target/tmp");
    std::fs::create_dir_all(&scratch).unwrap();
    let project = tempfile::Builder::new()
        .prefix("lightmap-cost-")
        .tempdir_in(scratch)
        .unwrap();
    copy_dir(&example.join("Assets"), &project.path().join("Assets"));
    let (assets, _) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    let (meshes, mut textures) = (assets.mesh_snapshots(), assets.texture_snapshots());
    let mut scene =
        ComponentScene::read_project_scene(&example.join("workshop.scene.json")).unwrap();
    let threads = bake_lighting::default_threads();
    eprintln!("load before the bake: {}", load());
    let start = std::time::Instant::now();
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let collected = bake_inputs::collect(
        &frame,
        &meshes,
        &textures,
        &|_| false,
        &mut bake_inputs::MeshDigests::default(),
        scene.texels_per_metre(),
    );
    let lightmaps = collected.lightmaps();
    let baked = collected
        .bake(
            lightmaps,
            threads,
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
        )
        .unwrap();
    eprintln!(
        "Beacon Workshop at {} texels per metre: {} renderers ({} per vertex only), {} vertices, \
         {} lightmap texels, {} threads, {:.2} s, HDR {} bytes; load {}",
        baked.texels_per_metre,
        baked.renderers.len(),
        baked.per_vertex,
        baked.vertices,
        baked.texels,
        threads,
        start.elapsed().as_secs_f64(),
        baked.hdr.len(),
        load()
    );
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Hdr,
        &baked.hdr,
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    textures.insert("cost-light".into(), Arc::new(texture));
    let lightmapped = BakedLighting {
        texture: "cost-light".into(),
        inputs: baked.inputs.clone(),
        layout: lightmap_layout::LAYOUT_VERSION,
        renderers: baked.renderers.clone(),
    };
    let mut per_vertex = lightmapped.clone();
    per_vertex.layout = 0;
    let harness = Harness::new([1280, 720], 1);
    let info = harness.render.adapter.get_info();
    for (name, bake) in [
        ("no bake", None),
        ("per-vertex", Some(per_vertex)),
        ("lightmap", Some(lightmapped)),
    ] {
        scene.baked_lighting = bake;
        let preview = component_preview::project(&scene).unwrap();
        for _ in 0..12 {
            gpu_frame_us(&harness, &preview, &meshes, &textures);
        }
        let mut times: Vec<f64> = (0..60)
            .filter_map(|_| gpu_frame_us(&harness, &preview, &meshes, &textures))
            .collect();
        times.sort_by(f64::total_cmp);
        if times.is_empty() {
            eprintln!("{name}: this adapter reports no GPU time");
            continue;
        }
        eprintln!(
            "{name}: median GPU frame {:.3} ms over {} frames at 1280x720 on {} ({:?}); load {}",
            times[times.len() / 2] / 1000.0,
            times.len(),
            info.name,
            info.driver,
            load()
        );
    }
}
