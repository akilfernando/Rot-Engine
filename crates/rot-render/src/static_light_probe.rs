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
    );
    let start = std::time::Instant::now();
    let baked = collected
        .bake(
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
    scene.baked_lighting = Some(BakedLighting {
        texture: "light".into(),
        inputs: baked.inputs.clone(),
        renderers: baked.renderers.clone(),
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
