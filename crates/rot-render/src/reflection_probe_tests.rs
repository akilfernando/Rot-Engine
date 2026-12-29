//! Verify local specular against scene-linear sky and surface controls.
use super::{particle_probe::Harness, *};
use half::f16;
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    Ambient, AntiAliasing, DisplayProfile, Lighting, MaterialResponse, OpaqueMaterial, PostProcess,
    Primitive, ReflectionProbe, ResolvedReflectionProbe, SceneDrawFrame, Sky,
};

const COOL: [f32; 3] = [0.05, 0.28, 0.72];
const WARM: [f32; 3] = [0.83, 0.19, 0.06];

pub(super) fn panorama(rgb: [f32; 3]) -> Arc<rot_assets::Texture> {
    panorama_with(4, 2, |_| rgb)
}

fn panorama_with(
    width: u32,
    height: u32,
    sample: impl Fn(f32) -> [f32; 3],
) -> Arc<rot_assets::Texture> {
    let mips = (0..=width.ilog2())
        .map(|level| {
            let width = (width >> level).max(1);
            let height = (height >> level).max(1);
            let row = (0..width)
                .flat_map(|x| {
                    let [r, g, b] = sample((x as f32 + 0.5) / width as f32);
                    [r, g, b, 1.0]
                        .into_iter()
                        .flat_map(|channel| f16::from_f32(channel).to_le_bytes())
                })
                .collect::<Vec<_>>();
            rot_assets::TextureMip {
                width,
                height,
                bytes: row.repeat(height as usize),
            }
        })
        .collect();
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::Rgba16Float,
        width,
        height,
        mips,
    })
}

pub(super) fn probe(id: &str, asset: &str, center: [f32; 3]) -> ResolvedReflectionProbe {
    ResolvedReflectionProbe {
        id: id.into(),
        center,
        probe: ReflectionProbe {
            panorama: Some(asset.into()),
            radius: 3.0,
            blend_distance: 2.0,
            ..Default::default()
        },
    }
}

pub(super) fn metal() -> OpaqueMaterial {
    OpaqueMaterial {
        response: MaterialResponse::Dielectric { roughness: 0.08 },
        metallic: 1.0,
        ..Default::default()
    }
}

fn floor(id: &str, material: &str, x: f32, scale: f32) -> Object {
    let mut object = Object::procedural(id, None, Some(Primitive::Plane));
    object.transform.translation = [x, 0.0, 0.0];
    object.transform.scale = [scale, 1.0, scale];
    object.color = [1.0; 4];
    object.material = Some(material.into());
    object
}

pub(super) fn camera(vertical_size: f32) -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 8.0, 0.0],
        forward: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, -1.0],
        projection: TransformProjection::Orthographic { vertical_size },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(50.0),
        }),
    }
}

fn fixture() -> Scene {
    let mut scene = Scene::empty("reflection-blend");
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    scene.sky = Some(Sky {
        zenith: COOL,
        horizon: COOL,
        ground: COOL,
        intensity: 1.0,
        show_backdrop: true,
    });
    scene.materials.insert("chrome".into(), metal());
    scene.materials.insert(
        "unlit".into(),
        OpaqueMaterial {
            tint: [0.25, 0.5, 0.75],
            response: MaterialResponse::Unlit,
            ..Default::default()
        },
    );
    scene.objects = vec![
        floor("center", "chrome", 0.0, 0.09),
        floor("side", "unlit", 1.0, 0.04),
    ];
    scene
}

fn linear_at(harness: &Harness, key: ViewKey, uv: [f32; 2]) -> [f32; 3] {
    let render = &harness.render;
    let texture = {
        let renderer = render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        let target = resources.views[key.index()]
            .as_ref()
            .unwrap()
            .target
            .as_ref()
            .unwrap();
        assert_eq!(target.format, HDR_COLOR);
        target.color.texture().clone()
    };
    let [x, y] = [
        (uv[0] * texture.width() as f32) as usize,
        (uv[1] * texture.height() as f32) as usize,
    ];
    let bytes = matched_sdr::read_texture(&render.device, &render.queue, &texture);
    let pixel = (y * texture.width() as usize + x) * 8;
    std::array::from_fn(|channel| {
        let at = pixel + channel * 2;
        f16::from_le_bytes([bytes[at], bytes[at + 1]]).to_f32()
    })
}

fn center(harness: &Harness, key: ViewKey) -> Vec3 {
    Vec3::from_array(linear_at(harness, key, [0.5, 0.5]))
}

pub(super) fn local_pipeline_variants(harness: &Harness) -> usize {
    let renderer = harness.render.renderer.read();
    renderer
        .callback_resources
        .get::<Resources>()
        .unwrap()
        .local_pipelines
        .values()
        .map(|bank| bank.built_variant_count() + bank.painted_variant_count())
        .sum()
}

fn finish_material_shaders(harness: &Harness) -> bool {
    harness
        .render
        .renderer
        .write()
        .callback_resources
        .get_mut::<Resources>()
        .unwrap()
        .surface_banks
        .finish_pending()
}

#[test]
#[ignore = "offscreen Vulkan scene-linear local specular, asset sharing and view isolation"]
fn local_reflection_gpu_probe() {
    let harness = Harness::new([192, 192], 1);
    let texture = panorama(WARM);
    let textures = BTreeMap::from([
        ("warm".into(), Arc::clone(&texture)),
        ("warm-copy".into(), Arc::new(texture.as_ref().clone())),
        ("cool".into(), panorama(COOL)),
    ]);
    let metrics = view_metrics(&harness.render, ViewKey::Scene).unwrap();
    let camera = camera(3.0);
    let draw = |scene: &Scene, read| {
        let frame = SceneDrawFrame::new(scene.clone(), None);
        harness.draw_from(&frame, &textures, read, ShadingMode::Lit, camera)
    };
    let mut scene = fixture();
    let control = draw(&scene, true);
    let global = center(&harness, ViewKey::Scene);
    assert_eq!(metrics.lock().unwrap().reflection_cube_bytes, 0);
    assert_eq!(local_pipeline_variants(&harness), 0);

    scene.reflection_probes = vec![probe("warm", "warm", [0.0; 3])];
    let full = draw(&scene, true);
    let warm = center(&harness, ViewKey::Scene);
    assert_eq!(local_pipeline_variants(&harness), 1);
    let separation = (warm - global).abs();
    assert!(
        separation.max_element() >= 0.2,
        "independent samples {warm} and {global}"
    );
    for [x, y] in [[160, 96], [12, 12]] {
        let offset = (y * harness.size[0] as usize + x) * 4;
        for channel in 0..3 {
            assert!(
                control[offset + channel].abs_diff(full[offset + channel]) <= 1,
                "unlit material and backdrop should not change"
            );
        }
    }

    // Radius 3, blend 2 and a center distance of 2 imply smoothstep(0.5).
    scene.reflection_probes[0].center[0] = 2.0;
    draw(&scene, false);
    let midpoint = center(&harness, ViewKey::Scene);
    assert!(
        (midpoint - ((warm + global) * 0.5))
            .abs()
            .cmple(separation * 0.03)
            .all(),
        "half weight {midpoint}, endpoints {warm} and {global}"
    );

    scene.sky = None;
    scene.reflection_probes[0].center[0] = 0.0;
    scene.reflection_probes[0].probe.yaw_degrees = 123.0;
    draw(&scene, false);
    let no_sky = center(&harness, ViewKey::Scene);
    assert!(
        no_sky.abs_diff_eq(warm, 0.005),
        "local works without a sky: {no_sky} vs {warm}"
    );
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 1);

    scene.reflection_probes[0].probe.intensity = 0.5;
    draw(&scene, false);
    assert!(center(&harness, ViewKey::Scene).abs_diff_eq(warm * 0.5, 0.005));
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 1);
    scene.reflection_probes[0].probe.intensity = 1.0;

    let mut cool_scene = scene.clone();
    cool_scene.reflection_probes = vec![probe("cool", "cool", [0.0; 3])];
    draw(&cool_scene, false);
    let cool = center(&harness, ViewKey::Scene);
    scene
        .reflection_probes
        .push(probe("cool", "cool", [0.0; 3]));
    // Another equally strong probe cannot displace the two earlier IDs.
    scene
        .reflection_probes
        .insert(0, probe("zz_alias", "warm-copy", [0.0; 3]));
    draw(&scene, false);
    let overlap = center(&harness, ViewKey::Scene);
    assert!(
        overlap.abs_diff_eq((warm + cool) * 0.5, 0.005),
        "normalized overlap {overlap}"
    );
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 2);

    // Both viewport prepare callbacks run in the same encoder submission.
    scene.reflection_probes = vec![probe("warm", "warm-copy", [0.0; 3])];
    let zero_scene = fixture();
    harness.composite(false, |ui| {
        egui::CentralPanel::no_frame().show(ui, |parent| {
            let rect = parent.available_rect_before_wrap();
            for (key, scene) in [
                (ViewKey::Scene, &scene),
                (ViewKey::Game, &cool_scene),
                (ViewKey::CameraPreview, &zero_scene),
            ] {
                let mut ui =
                    parent.new_child(egui::UiBuilder::new().id_salt(key.index()).max_rect(rect));
                let mut nav = NavigationOptions {
                    view_key: key,
                    show_controls: false,
                    player_view: true,
                    ..Default::default()
                };
                let mut surface = allocate_viewport(&mut ui, scene, &[], &mut nav);
                surface.set_transform_camera(Some(camera));
                render_viewport_with_materials(
                    &mut ui,
                    scene,
                    &[],
                    &BTreeMap::new(),
                    &textures,
                    &mut nav,
                    surface,
                );
            }
        });
    });
    assert!(center(&harness, ViewKey::Scene).abs_diff_eq(warm, 0.005));
    assert!(center(&harness, ViewKey::Game).abs_diff_eq(cool, 0.005));
    assert!(center(&harness, ViewKey::CameraPreview).abs_diff_eq(global, 0.005));
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 2);
    assert_eq!(local_pipeline_variants(&harness), 1);

    // Reimport a panorama in place: a new snapshot uses the new content.
    let mut reimported = textures;
    reimported.insert("cool".into(), panorama([0.1, 0.8, 0.15]));
    let frame = SceneDrawFrame::new(cool_scene, None);
    harness.draw_from(&frame, &reimported, false, ShadingMode::Lit, camera);
    let changed = center(&harness, ViewKey::Scene);
    assert!((changed - cool).abs().max_element() >= 0.2);
    let stats = metrics.lock().unwrap();
    assert_eq!(stats.reflection_bakes, 3);
    assert_eq!(stats.reflection_unavailable, 0);
    eprintln!("local reflection GPU: global={global}, warm={warm}, midpoint={midpoint}, cool={cool}, overlap={overlap}, reimported={changed}; {} cube bytes", stats.reflection_cube_bytes);

    // Tilt the mirror so its normal is (0.5, sqrt(0.5), 0.5).
    // From above, the reflected direction is at +45° across a cube seam.
    drop(stats);
    let mut seam = fixture();
    seam.sky = None;
    seam.objects[0].transform.rotation = [
        std::f32::consts::FRAC_PI_6,
        0.0,
        -(1.0 / 3.0_f32.sqrt()).asin(),
    ];
    seam.reflection_probes = vec![probe("seam", "gradient", [0.0; 3])];
    let gradient = BTreeMap::from([("gradient".into(), panorama_with(32, 16, |u| [u, 0.0, 0.0]))]);
    for (yaw, longitude) in [(0.0, 0.625), (90.0, 0.875)] {
        seam.reflection_probes[0].probe.yaw_degrees = yaw;
        harness.draw_from(
            &SceneDrawFrame::new(seam.clone(), None),
            &gradient,
            false,
            ShadingMode::Lit,
            camera,
        );
        let red = center(&harness, ViewKey::Scene).x;
        assert!(
            (red - longitude).abs() <= 0.012,
            "reflected longitude {red} vs {longitude}, yaw {yaw}"
        );
    }
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 4);
}

#[test]
#[ignore = "offscreen Vulkan lazy local variant and authored material shader transitions"]
fn reflection_shader_specialization_gpu_probe() {
    let harness = Harness::new([128, 128], 1);
    let textures = BTreeMap::from([("warm".into(), panorama(WARM))]);
    let mut scene = fixture();
    let chrome = scene.materials.get_mut("chrome").unwrap();
    let mut graph = rot_scene::MaterialGraph::default();
    graph.nodes[0].kind = rot_scene::MaterialNodeKind::Color {
        value: [0.35, 0.7, 0.8],
        parameter: None,
    };
    chrome.set_material_graph(graph).unwrap();
    let source = chrome.surface_shader.clone().unwrap();
    let draw = |scene: &Scene| {
        harness.draw_from(
            &SceneDrawFrame::new(scene.clone(), None),
            &textures,
            false,
            ShadingMode::Lit,
            camera(3.0),
        );
    };
    let shader_counts = || {
        let renderer = harness.render.renderer.read();
        let banks = &renderer
            .callback_resources
            .get::<Resources>()
            .unwrap()
            .surface_banks;
        [false, true].map(|local| {
            banks
                .get_for((1, crate::LocalVariant::new(local, false, false)), &source)
                .map_or(0, |bank| bank.built_variant_count())
        })
    };

    draw(&scene);
    assert!(finish_material_shaders(&harness));
    draw(&scene);
    assert_eq!(
        shader_counts(),
        [1, 0],
        "zero probes warm only the ordinary shader"
    );
    assert_eq!(local_pipeline_variants(&harness), 0);
    let ordinary = center(&harness, ViewKey::Scene);

    scene.reflection_probes = vec![probe("warm", "warm", [0.0; 3])];
    draw(&scene);
    assert!(
        center(&harness, ViewKey::Scene).abs_diff_eq(ordinary, 0.005),
        "the warmed graph stays active while its local variant compiles"
    );
    assert!(finish_material_shaders(&harness));
    draw(&scene);
    let local = center(&harness, ViewKey::Scene);
    assert!(
        local.x > ordinary.x + 0.15 && local.x < WARM[0] * 0.75,
        "the local shader uses the authored graph, {ordinary} to {local}"
    );
    assert_eq!(shader_counts(), [1, 1]);
    assert_eq!(local_pipeline_variants(&harness), 1);

    scene.reflection_probes.clear();
    draw(&scene);
    assert!(center(&harness, ViewKey::Scene).abs_diff_eq(ordinary, 0.005));
    assert!(!finish_material_shaders(&harness));
    assert_eq!(shader_counts(), [1, 1], "both warmed variants are retained");
}

#[test]
#[ignore = "offscreen Vulkan local atlas capacity across views and successive frames"]
fn local_reflection_capacity_gpu_probe() {
    let harness = Harness::new([64, 64], 1);
    let device = &harness.render.device;
    let capacity = (device.limits().max_texture_array_layers / 6).min(32);
    let view_a: Vec<_> = (0..capacity)
        .map(|index| panorama([index as f32 / 64.0, 0.0, 0.0]))
        .collect();
    let view_b = [panorama([1.0, 0.0, 0.0])];
    let mut cache = local_reflections::Cache::default();
    // No pixels are sampled here. Record only which maps ask to prefilter.
    let admit = |cache: &mut local_reflections::Cache, frame, images: &[_]| {
        cache.admit(device, frame, images, |_, _, _, _| true)
    };
    for frame in 1..=2 {
        assert!(admit(&mut cache, frame, &view_a)
            .iter()
            .all(Option::is_some));
        assert_eq!(admit(&mut cache, frame, &view_b), [None]);
        assert_eq!(
            cache.bakes,
            u64::from(capacity),
            "view B must not evict view A"
        );
    }
    // Only view B is visible this frame.
    assert!(admit(&mut cache, 3, &view_b)[0].is_some());
    assert!(admit(&mut cache, 4, &view_b)[0].is_some());
    assert_eq!(cache.bakes, u64::from(capacity) + 1);
}
