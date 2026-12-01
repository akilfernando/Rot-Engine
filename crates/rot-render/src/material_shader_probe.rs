//! Opt-in Vulkan readback for a material's WGSL surface function.
use super::*;
use rot_scene::{
    AntiAliasing, BackgroundColor, ColorGradingSettings, DisplayProfile, Lighting,
    MaterialResponse, OpaqueMaterial, PostProcess, Tonemapper,
};

const TINT: [f32; 3] = [0.8, 0.2, 0.2];
const HALF_WIDTH: f32 = 0.45;
const CENTER: f32 = 0.54;
const SIZE: [u32; 2] = [256, 192];
/// Green on the left half of the UVs and blue on the right, whatever the base.
const HALVES: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return mix(vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0), step(0.5, uv.x));
}";
/// The base colour where the world is right of the origin, black elsewhere.
const BY_WORLD: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base * step(0.54, world.x);
}";

/// Red follows the fraction of the seconds of Play.
const BY_TIME: &str =
    "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    return vec3(fract(time), 0.25, 0.0);
}";

/// A plain Unlit plane on the left and one with `source` on the right.
fn draws(source: Option<&str>) -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    let mesh = Arc::new(rot_assets::parse_obj(
        b"v -1 -1 0.5\nv 1 -1 0.5\nv 1 1 0.5\nv -1 1 0.5\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    ).unwrap());
    let mut scene = Scene::empty("material-shader");
    for (id, x, surface_shader) in [("plain", -CENTER, None), ("shaded", CENTER, source)] {
        let mut object = Object::cube(id, None);
        object.mesh = Some("plane".into());
        object.material = Some(id.into());
        object.color = [1.; 4];
        object.transform.translation = [x, 0., 0.];
        object.transform.scale = [HALF_WIDTH, HALF_WIDTH, 1.];
        scene.objects.push(object);
        scene.materials.insert(
            id.into(),
            OpaqueMaterial {
                response: MaterialResponse::Unlit,
                tint: TINT,
                surface_shader: surface_shader.map(Into::into),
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
        &BTreeMap::new(),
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
fn a_surface_function_keeps_its_material_in_its_own_draw_group() {
    let (plain, _, _, _) = draws(None);
    assert_eq!(plain.len(), 1, "identical materials share a group");
    let (shaded, _, _, _) = draws(Some(HALVES));
    assert_eq!(shaded.len(), 2);
    let sources: Vec<_> = shaded
        .iter()
        .map(|group| group.binding.surface.as_deref())
        .collect();
    assert!(sources.contains(&None) && sources.contains(&Some(HALVES)));
}

#[test]
fn time_reaches_only_frames_that_have_a_surface_function() {
    let pack = || PackedLighting::try_pack(&Lighting::default()).unwrap();
    let (plain, _, _, _) = draws(None);
    let mut lighting = pack();
    material_shader::set_time(&mut lighting, &plain, 12.5);
    assert_eq!(
        bytemuck::bytes_of(&lighting.uniform),
        bytemuck::bytes_of(&pack().uniform),
        "no function: the lighting bytes do not change, so nothing is uploaded"
    );
    let (shaded, _, _, _) = draws(Some(BY_TIME));
    material_shader::set_time(&mut lighting, &shaded, 12.5);
    assert_eq!(lighting.uniform.ambient[3], 12.5);
}

pub(super) fn verify(device: &wgpu::Device, queue: &wgpu::Queue, hdr_samples: u32) {
    let mut r = Resources::new(device, queue, COLOR, 1);
    r.enable_hdr(device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let hdr = DisplayProfile::SurfaceHdr { exposure_stops: 0. };

    // Left plane at u 0.5; right plane at u 0.25 and 0.75; with the time taken.
    let mut seconds = 0.0_f32;
    let mut render_at = |display, source: Option<&str>, seconds: f32| {
        let (groups, camera, view, projection) = draws(source);
        let groups_for_time = groups.clone();
        // One frame of the scene, with the time it took.
        let mut frame = |resources: &mut egui_wgpu::CallbackResources| {
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            material_probe::complete_submitted_assets(device, queue, &context, resources);
            let callback = SceneCallback {
                particles: None,
                background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
                skin_matrices: Vec::new(),
                sky: None,
                sky_image: None,
                fog: None,
                post_process: Some(PostProcess {
                    grading: ColorGradingSettings {
                        tonemapper: Tonemapper::None,
                        ..Default::default()
                    },
                    anti_aliasing: AntiAliasing::Off,
                    ..Default::default()
                }),
                shading_mode: ShadingMode::Lit,
                screen_color: None,
                inv_camera: (projection * view).inverse().to_cols_array(),
                show_editor_grid: false,
                groups: groups.clone(),
                camera: (projection * view).to_cols_array(),
                cluster_camera: ClusterCamera::from_matrices(view, projection),
                camera_view: view.to_cols_array(),
                camera_projection: projection.to_cols_array(),
                camera_eye_mode: camera.eye_mode(),
                display,
                lighting: {
                    let mut lighting = PackedLighting::try_pack(&Lighting::default()).unwrap();
                    material_shader::set_time(&mut lighting, &groups_for_time, seconds);
                    lighting
                },
                size: egui::vec2(SIZE[0] as f32, SIZE[1] as f32),
                cpu_us: 0.,
                culled_objects: 0,
                shadow: None,
                context: context.clone(),
                receipt: FrameReceipt::default(),
                prepared: std::sync::atomic::AtomicBool::new(false),
            };
            let started = std::time::Instant::now();
            let pixels = selection_probe::render(device, queue, resources, &callback, COLOR);
            (pixels, started.elapsed())
        };
        let (mut pixels, took) = frame(&mut resources);
        let at = |pixels: &[u8], center: f32, u: f32| {
            let world = Vec3::new(center + (2. * u - 1.) * HALF_WIDTH, 0., 0.5);
            let ndc = (projection * view).project_point3(world);
            let x = ((ndc.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
            let y = ((0.5 - ndc.y * 0.5) * SIZE[1] as f32) as usize;
            let offset = (y * SIZE[0] as usize + x) * 4;
            <[u8; 3]>::try_from(&pixels[offset..offset + 3]).unwrap()
        };
        // A new function compiles on a worker: that frame draws the plain
        // material. Wait for the worker, then draw the frame that shows it.
        let early = at(&pixels, CENTER, 0.25);
        let waited = resources
            .get_mut::<Resources>()
            .unwrap()
            .surface_banks
            .finish_pending();
        if waited {
            pixels = frame(&mut resources).0;
        }
        let pixel = |center: f32, u: f32| {
            let world = Vec3::new(center + (2. * u - 1.) * HALF_WIDTH, 0., 0.5);
            let ndc = (projection * view).project_point3(world);
            let x = ((ndc.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
            let y = ((0.5 - ndc.y * 0.5) * SIZE[1] as f32) as usize;
            let offset = (y * SIZE[0] as usize + x) * 4;
            <[u8; 3]>::try_from(&pixels[offset..offset + 3]).unwrap()
        };
        // How many pipeline variants this function's bank has compiled.
        let built = source.and_then(|source| {
            resources
                .get::<Resources>()
                .unwrap()
                .surface_banks
                .get(hdr_samples, source)
                .map(ScenePipelines::built_variant_count)
        });
        (
            pixel(-CENTER, 0.5),
            pixel(CENTER, 0.25),
            pixel(CENTER, 0.75),
            took,
            built,
            waited.then_some(early),
        )
    };
    let mut render = |display, source: Option<&str>| render_at(display, source, 0.0);
    let close = |actual: [u8; 3], expected: [u8; 3]| {
        actual
            .iter()
            .zip(expected)
            .all(|(&a, e)| a.abs_diff(e) <= 3)
    };
    let tint = TINT.map(egui::ecolor::gamma_u8_from_linear_f32);

    let (plain, left, right, _, _, _) = render(hdr, None);
    assert!(
        close(plain, tint) && close(left, tint) && close(right, tint),
        "without a function both planes show the tint {tint:?}: {plain:?} {left:?} {right:?}"
    );
    let (plain, left, right, first, built, early) = render(hdr, Some(HALVES));
    assert!(
        early.is_some_and(|early| close(early, tint)),
        "the frame that starts a compile draws the plain material: {early:?}"
    );
    assert!(
        close(plain, tint),
        "the plain plane is untouched: {plain:?}"
    );
    assert!(
        close(left, [0, 255, 0]) && close(right, [0, 0, 255]),
        "the function colours its plane by UV: {left:?} {right:?}"
    );
    assert_eq!(built, Some(1), "one variant compiled, not the whole bank");
    let (_, again_left, again_right, second, built, _) = render(hdr, Some(HALVES));
    assert_eq!((again_left, again_right), (left, right));
    assert_eq!(built, Some(1), "and it is reused");

    // The base colour and the world position reach the function.
    let (plain, left, right, _, _, _) = render(hdr, Some(BY_WORLD));
    assert!(close(plain, tint));
    assert!(
        close(left, [0; 3]) && close(right, tint),
        "base times a world-space step: {left:?} {right:?}"
    );

    // A source that fails the contract draws as the plain material.
    let invalid = "fn surface(base: vec3<f32>) -> vec3<f32> { return base; }";
    let (plain, left, right, _, built, _) = render(hdr, Some(invalid));
    assert!(
        close(plain, tint) && close(left, tint) && close(right, tint),
        "an invalid function falls back: {left:?} {right:?}"
    );
    assert_eq!(built, None);

    // A function that takes time follows the seconds of Play.
    drop(render);
    let gamma = egui::ecolor::gamma_u8_from_linear_f32;
    for at in [0.25_f32, 1.5, 7.75] {
        seconds = at;
        let (plain, left, right, _, _, _) = render_at(hdr, Some(BY_TIME), seconds);
        let expected = [gamma(at.fract()), gamma(0.25), 0];
        assert!(
            close(plain, tint),
            "the plain plane ignores time: {plain:?}"
        );
        assert!(
            close(left, expected) && close(right, expected),
            "at {at} s expected {expected:?}: {left:?} {right:?}"
        );
    }
    let mut render = |display, source: Option<&str>| render_at(display, source, seconds);

    // Legacy SDR does not run surface functions.
    let (_, left, right, _, _, _) = render(DisplayProfile::LegacySdr, Some(HALVES));
    assert!(
        close(left, tint) && close(right, tint),
        "Legacy SDR draws the plain material: {left:?} {right:?}"
    );
    eprintln!(
        "GPU probe: material surface function passed; the frame that starts a new function's compile {:.1} ms, a later frame {:.1} ms",
        first.as_secs_f64() * 1e3,
        second.as_secs_f64() * 1e3
    );
}
