//! Shared draw packing and opt-in Vulkan readback for per-material Unlit.
use super::*;
use rot_assets::{TextureRole, TextureSourceFormat};
use rot_scene::{
    AlphaMode, Ambient, AntiAliasing, BackgroundColor, ColorGradingSettings, DisplayProfile, Light,
    Lighting, MaterialResponse, OpaqueMaterial, PostProcess, TextureAddress, TextureFilter,
    Tonemapper, Transform,
};

const TEXELS: [[u8; 4]; 4] = [
    [232, 80, 159, 255],
    [70, 210, 196, 255],
    [251, 163, 80, 0],
    [125, 152, 70, 255],
];
const MATERIAL_TINT: [f32; 3] = [0.8, 0.55, 0.9];
const OBJECT_TINT: [f32; 4] = [0.65, 0.9, 0.7, 1.];
const HALF_WIDTH: f32 = 0.45;
const RIGHT_CENTER: f32 = 0.54;
const SIZE: [u32; 2] = [256, 192];

fn draws() -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    draws_with_emission([0.08, 0.04, 0.06], 1.)
}

fn draws_with_emission(
    emission_color: [f32; 3],
    emission_intensity: f32,
) -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    let mesh = Arc::new(rot_assets::parse_obj(
        b"v -1 -1 0.5\nv 1 -1 0.5\nv 1 1 0.5\nv -1 1 0.5\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    ).unwrap());
    // Uncompressed 4 × 1, 32-bit TGA with straight alpha and a top-left origin.
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 1, 0, 32, 0x28];
    for [r, g, b, a] in TEXELS {
        tga.extend([b, g, r, a]);
    }
    let texture = Arc::new(
        rot_assets::decode_texture_source(TextureSourceFormat::Tga, &tga, TextureRole::BaseColor)
            .expect("decode the probe texture with its full mip chain"),
    );
    rot_assets::validate_texture(&texture).expect("probe texture is valid for the renderer");
    let mut scene = Scene::empty("unlit-comparison");
    for (id, x, response) in [
        ("lit", -RIGHT_CENTER, MaterialResponse::LegacyDiffuse),
        ("unlit", RIGHT_CENTER, MaterialResponse::Unlit),
    ] {
        let mut object = Object::cube(id, None);
        object.mesh = Some("plane".into());
        object.material = Some(id.into());
        object.color = OBJECT_TINT;
        object.transform.translation = [x, 0., 0.];
        object.transform.scale = [HALF_WIDTH, HALF_WIDTH, 1.];
        scene.objects.push(object);
        scene.materials.insert(
            id.into(),
            OpaqueMaterial {
                response,
                tint: MATERIAL_TINT,
                base_color_texture: Some("colors".into()),
                alpha_mode: AlphaMode::Mask,
                filter: TextureFilter::Nearest,
                address: TextureAddress::Clamp,
                emission_color,
                emission_intensity,
                ..Default::default()
            },
        );
    }
    let mut camera = Camera {
        distance: 2.25,
        ..Default::default()
    };
    camera.set_preset(ViewPreset::Front);
    let (view, projection, _) = camera.matrices(SIZE[0] as f32 / SIZE[1] as f32);
    let groups = build_draw_groups::<false>(
        &DrawScene::from(&scene),
        &scene,
        &BTreeMap::from([("plane".into(), mesh)]),
        &BTreeMap::from([("colors".into(), texture)]),
        &[],
        false,
        projection * view,
        camera.eye_mode(),
        false,
    )
    .groups;
    (groups, camera, view, projection)
}

#[test]
fn unlit_packs_alongside_diffuse_with_shared_geometry_and_texture() {
    let (groups, _, _, _) = draws();
    assert_eq!(groups.len(), 1);
    let group = &groups[0];
    assert_eq!(group.visible_range, 0..2);
    assert_eq!(group.alpha_mode, AlphaMode::Mask);
    for (instance, response) in group.instances.iter().zip([0., 2.]) {
        assert_eq!(instance.response, [response, 0., 0., 0.]);
        assert_eq!(instance.pbr_maps[3], 0.5);
        let expected = std::array::from_fn::<_, 3, _>(|i| MATERIAL_TINT[i] * OBJECT_TINT[i]);
        assert_eq!(instance.base_color[..3], expected);
        assert_eq!(instance.emission_color, [0.08, 0.04, 0.06, 0.]);
    }
    let (bright, _, _, _) = draws_with_emission([1., 0.5, 0.25], 4.);
    assert_eq!(bright[0].instances[0].emission_color, [4., 2., 1., 0.]);
}

pub(super) fn verify(device: &wgpu::Device, queue: &wgpu::Queue, hdr_samples: u32) {
    let mut r = Resources::new(device, queue, COLOR, 1);
    r.enable_hdr(device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let (groups, camera, view, projection) = draws();
    assert_eq!(groups.len(), 1, "the lit and unlit surfaces must batch");
    let mut colored_groups = groups.clone();
    let mut colored_mesh = colored_groups[0].mesh.as_deref().unwrap().clone();
    colored_mesh.colors = Some(
        colored_mesh
            .vertices
            .iter()
            .map(|vertex| {
                let [x, y, _] = vertex.position;
                [
                    if x < 0. { u16::MAX } else { 0 },
                    if x > 0. { u16::MAX } else { 0 },
                    if y > 0. { u16::MAX } else { 0 },
                    u16::MAX,
                ]
            })
            .collect(),
    );
    colored_groups[0].mesh = Some(Arc::new(colored_mesh));
    let mut mixed_groups = [groups[0].clone(), colored_groups[0].clone()];
    mixed_groups[0].instances.truncate(1);
    mixed_groups[0].range = 0..1;
    mixed_groups[0].visible_range = 0..1;
    mixed_groups[1].instances.remove(0);
    mixed_groups[1].range = 1..2;
    mixed_groups[1].visible_range = 1..2;
    mixed_groups[1].key = Some("painted-plane".into());

    let mut render = |display, intensity, draws: &[DrawGroup], expected_painted_variants| {
        let mut sun = Light::directional(None);
        sun.transform = Transform::default();
        sun.intensity = intensity;
        let lighting = Lighting::Authored {
            ambient: Ambient {
                color: [1.; 3],
                intensity: 0.05,
            },
            lights: BTreeMap::from([("sun".into(), sun)]),
        };
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        material_probe::complete_submitted_assets(device, queue, &context, &mut resources);
        let callback = SceneCallback {
            motion: None,
            flares: None,
            underwater: None,
            velocity: None,
            fixed_size: None,
            particles: None,
            background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
            skin_matrices: Vec::new(),
            sky: None,
            sky_image: None,
            reflection_probes: Default::default(),
            light_probes: Default::default(),
            baked_lighting: Default::default(),
            fog: None,
            post_process: Some(PostProcess {
                grading: ColorGradingSettings {
                    tonemapper: Tonemapper::None,
                    ..Default::default()
                },
                anti_aliasing: AntiAliasing::Off,
                ..Default::default()
            }),
            post_extras: Default::default(),
            shading_mode: ShadingMode::Lit,
            screen_color: None,
            inv_camera: (projection * view).inverse().to_cols_array(),
            show_editor_grid: false,
            groups: draws.to_vec(),
            camera: (projection * view).to_cols_array(),
            cluster_camera: ClusterCamera::from_matrices(view, projection),
            camera_view: view.to_cols_array(),
            camera_projection: projection.to_cols_array(),
            camera_eye_mode: camera.eye_mode(),
            display,
            lighting: PackedLighting::try_pack(&lighting).unwrap(),
            size: egui::vec2(SIZE[0] as f32, SIZE[1] as f32),
            cpu_us: 0.,
            culled_objects: 0,
            shadow: None,
            context: context.clone(),
            receipt: FrameReceipt::default(),
            prepared: std::sync::atomic::AtomicBool::new(false),
            debug_lines: None,
            quality: Default::default(),
            shadow_distance: None,
            wind: [0.0; 4],
        };
        let pixels = selection_probe::render(device, queue, &mut resources, &callback, COLOR);
        let r = resources.get::<Resources>().unwrap();
        let metrics = r.metrics[ViewKey::Scene.index()].lock().unwrap();
        assert_eq!(metrics.draw_calls, draws.len());
        assert_eq!(metrics.color_submitted_instances, 2);
        let bank = match display {
            DisplayProfile::LegacySdr => {
                assert_eq!(
                    r.builtin_sdr.painted_variant_count(),
                    expected_painted_variants
                );
                &r.pipeline
            }
            DisplayProfile::SurfaceHdr { .. } => &r.hdr_pipelines[&hdr_samples],
        };
        assert_eq!(bank.painted_variant_count(), expected_painted_variants);
        let pixel = |center: f32, u: f32, v: f32| {
            let world = Vec3::new(
                center + (2. * u - 1.) * HALF_WIDTH,
                (2. * v - 1.) * HALF_WIDTH,
                0.5,
            );
            let ndc = (projection * view).project_point3(world);
            let x = ((ndc.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
            let y = ((0.5 - ndc.y * 0.5) * SIZE[1] as f32) as usize;
            let offset = (y * SIZE[0] as usize + x) * 4;
            <[u8; 3]>::try_from(&pixels[offset..offset + 3]).unwrap()
        };
        (
            pixel(-RIGHT_CENTER, 0.125, 0.5),
            [0.125, 0.375, 0.625].map(|u| pixel(RIGHT_CENTER, u, 0.5)),
            [(0.125, 0.125), (0.875, 0.875), (0.375, 0.5)].map(|(u, v)| pixel(RIGHT_CENTER, u, v)),
        )
    };

    for display in [
        DisplayProfile::LegacySdr,
        DisplayProfile::SurfaceHdr { exposure_stops: 0. },
    ] {
        let (off, unlit_off, _) = render(display, 0., &groups, 0);
        let (on, unlit_on, _) = render(display, 1., &groups, 0);
        assert!(
            i16::from(on[0]) - i16::from(off[0]) >= 60,
            "{display:?}: lit red did not brighten: {off:?} -> {on:?}"
        );
        for pixels in [unlit_off, unlit_on] {
            for (actual, texel) in pixels[..2].iter().zip(TEXELS) {
                let expected = std::array::from_fn::<_, 3, _>(|i| {
                    egui::ecolor::gamma_u8_from_linear_f32(
                        egui::ecolor::linear_f32_from_gamma_u8(texel[i])
                            * MATERIAL_TINT[i]
                            * OBJECT_TINT[i],
                    )
                });
                assert!(
                    actual
                        .iter()
                        .zip(expected)
                        .all(|(&a, e)| (i16::from(a) - i16::from(e)).abs() <= 3),
                    "{display:?}: unlit texel expected {expected:?}, got {actual:?}"
                );
            }
            assert_eq!(pixels[2], [0; 3], "{display:?}: masked hole");
        }
        let (mixed_lit, _, mixed_unlit) = render(display, 1., &mixed_groups, 1);
        assert_eq!(
            mixed_lit, on,
            "{display:?}: unpainted draw in a mixed scene"
        );
        let (colored_lit, _, colored_unlit) = render(display, 1., &colored_groups, 1);
        assert_eq!(
            mixed_unlit, colored_unlit,
            "{display:?}: cold painted draw in a mixed scene"
        );
        assert!(
            colored_lit[0].abs_diff(on[0]) < 22
                && u16::from(colored_lit[1]) + 10 < u16::from(on[1])
                && u16::from(colored_lit[2]) + 10 < u16::from(on[2]),
            "{display:?}: lit vertex paint must modulate the texture and tint: {on:?} vs {colored_lit:?}"
        );
        for ((actual, texel), color) in colored_unlit
            .into_iter()
            .zip([TEXELS[0], TEXELS[3], TEXELS[1]])
            .zip([
                [0.875, 0.125, 0.125],
                [0.125, 0.875, 0.875],
                [0.625, 0.375, 0.5],
            ])
        {
            let expected = std::array::from_fn::<_, 3, _>(|i| {
                egui::ecolor::gamma_u8_from_linear_f32(
                    egui::ecolor::linear_f32_from_gamma_u8(texel[i])
                        * MATERIAL_TINT[i]
                        * OBJECT_TINT[i]
                        * color[i],
                )
            });
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(&a, e)| a.abs_diff(e) <= 5),
                "{display:?}: interpolated Unlit expected {expected:?}, got {actual:?}"
            );
        }
        eprintln!("GPU probe: {display:?} mixed Unlit and Diffuse passed {off:?} -> {on:?}, unlit={unlit_on:?}, vertex colors={colored_unlit:?}");
    }

    // The painted pipeline variant created above stays cached.
    // Emission Intensity: white emission already fills the SDR range, and
    // three stops of headroom show the extra radiance in the HDR profile.
    let (one, _, _, _) = draws_with_emission([1.; 3], 1.);
    let (four, _, _, _) = draws_with_emission([1.; 3], 4.);
    let (sdr_one, _, _) = render(DisplayProfile::LegacySdr, 0., &one, 1);
    let (sdr_four, sdr_unlit, _) = render(DisplayProfile::LegacySdr, 0., &four, 1);
    assert_eq!(sdr_one, [255; 3], "SDR white emission");
    assert_eq!(sdr_four, sdr_one, "SDR clamps emission above white");
    let dim = DisplayProfile::SurfaceHdr {
        exposure_stops: -3.,
    };
    let (hdr_one, _, _) = render(dim, 0., &one, 1);
    let (hdr_four, hdr_unlit, _) = render(dim, 0., &four, 1);
    assert!(
        (0..3).all(|i| i16::from(hdr_four[i]) - i16::from(hdr_one[i]) >= 60),
        "HDR emission intensity 4 must exceed 1: {hdr_one:?} -> {hdr_four:?}"
    );
    assert!(
        hdr_four.iter().all(|&value| value < 250),
        "the brighter surface must stay below the clamp to be a comparison: {hdr_four:?}"
    );
    let (_, plain_unlit, _) = render(DisplayProfile::LegacySdr, 0., &groups, 1);
    assert_eq!(sdr_unlit, plain_unlit, "Unlit ignores emission");
    eprintln!("GPU probe: emission intensity passed SDR {sdr_one:?} = {sdr_four:?}, HDR {hdr_one:?} -> {hdr_four:?}, unlit {hdr_unlit:?}");
}
