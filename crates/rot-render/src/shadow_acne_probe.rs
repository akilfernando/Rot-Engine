//! Opt-in Vulkan readback: a sun's shadow with the stock settings must not
//! stripe flat ground and must stay attached to the object that casts it.
use super::*;
use crate::lighting_gpu::PackedLighting;
use crate::material_gpu::BindingKey;
use glam::Quat;
use rot_scene::{AlphaMode, BackgroundColor, DisplayProfile, Lighting, ShadowQuality, SunShadow};
use std::sync::atomic::AtomicBool;

const SIZE: [u32; 2] = [640, 400];

/// Largest change on sunlit ground, and how much the ground beside the
/// cube's base darkens, when the shadow is turned on.
fn measure(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut egui_wgpu::CallbackResources,
    context: &egui::Context,
    shadow: SunShadow,
) -> (i32, i32) {
    // The Basic 3D template: a 20-unit slab, a unit cube and the default sun.
    let instance = |scale: Vec3, position: Vec3| Instance {
        model: Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, position)
            .to_cols_array_2d(),
        normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
        color: [1.; 4],
        base_color: [1., 1., 1., 0.],
        response: [1., 0.9, 0., 0.],
        emission_color: [0.; 4],
        uv_transform: [1., 1., 0., 0.],
        pbr_params: [0., 1., 1., 1.],
        pbr_maps: [0., 0., 0., -1.0],
    };
    let groups = || {
        vec![DrawGroup {
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            key: None,
            primitive: None,
            binding: BindingKey::default(),
            texture: None,
            roughness: None,
            metallic: None,
            normal: None,
            emissive: None,
            occlusion: None,
            mesh: None,
            range: 0..2,
            visible_range: 0..2,
            lod_bounds: None,
            occluder_hint: Default::default(),
            instances: vec![
                instance(Vec3::new(20.0, 0.1, 20.0), Vec3::new(0.0, -0.05, 0.0)),
                instance(Vec3::ONE, Vec3::new(0.0, 0.5, 0.0)),
            ],
        }]
    };
    let packed = PackedLighting::try_pack(&Lighting::authored_default("sun")).unwrap();
    let eye = Vec3::new(0.0, 0.5 + 7.0 * 0.35_f32.sin(), 7.0 * 0.35_f32.cos());
    let view = Mat4::look_at_rh(eye, Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
    let proj = Mat4::perspective_rh(
        60.0_f32.to_radians(),
        SIZE[0] as f32 / SIZE[1] as f32,
        0.1,
        200.0,
    );
    let mut render = |sun_shadow: Option<SunShadow>| {
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let callback = SceneCallback {
            particles: None,
            background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
            skin_matrices: Vec::new(),
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            shading_mode: ShadingMode::Lit,
            screen_color: None,
            camera: (proj * view).to_cols_array(),
            inv_camera: (proj * view).inverse().to_cols_array(),
            cluster_camera: ClusterCamera::from_matrices(view, proj),
            camera_view: view.to_cols_array(),
            camera_projection: proj.to_cols_array(),
            show_editor_grid: false,
            camera_eye_mode: eye.extend(1.0).to_array(),
            display: DisplayProfile::SurfaceHdr { exposure_stops: 0. },
            lighting: packed.clone(),
            groups: groups(),
            size: egui::vec2(SIZE[0] as f32, SIZE[1] as f32),
            cpu_us: 0.,
            culled_objects: 0,
            shadow: sun_shadow,
            context: context.clone(),
            receipt: FrameReceipt::default(),
            prepared: AtomicBool::new(false),
        };
        selection_probe::render_sized(device, queue, resources, &callback, COLOR, SIZE)
    };
    let plain = render(None);
    let shadowed = render(Some(shadow));
    let pixel = |bytes: &[u8], world: Vec3| -> Option<i32> {
        let clip = (proj * view) * world.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        if ndc.x.abs() > 0.97 || ndc.y.abs() > 0.97 || !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        let x = ((ndc.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
        let y = ((0.5 - ndc.y * 0.5) * SIZE[1] as f32) as usize;
        let at = (y * SIZE[0] as usize + x) * 4;
        Some(
            bytes[at..at + 3]
                .iter()
                .map(|value| i32::from(*value))
                .sum(),
        )
    };
    // Sunlit ground: a half-unit grid, clear of the cube and its shadow.
    let mut worst = 0;
    let mut sampled = 0;
    for step_x in -18..=18 {
        for step_z in -18..=10 {
            let point = Vec3::new(step_x as f32 * 0.5, 0.0, step_z as f32 * 0.5);
            if point.length() < 3.0 {
                continue;
            }
            if let (Some(before), Some(after)) = (pixel(&plain, point), pixel(&shadowed, point)) {
                assert!(
                    before > 150,
                    "the ground must be lit: {before} at {point:?}"
                );
                worst = worst.max((before - after).abs());
                sampled += 1;
            }
        }
    }
    assert!(sampled > 400, "only {sampled} ground points were in view");
    // Just left of the cube's base, inside the shadow it casts toward -X and -Z.
    let beside = Vec3::new(-0.62, 0.0, 0.0);
    let attached = pixel(&plain, beside).unwrap() - pixel(&shadowed, beside).unwrap();
    (worst, attached)
}

fn devices() -> (wgpu::Device, wgpu::Queue) {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("Vulkan adapter");
    pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
        .expect("Vulkan device")
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn sun_shadow_default_bias_gpu_probe() {
    let (device, queue) = devices();
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, 1);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let mut check = |shadow: SunShadow| measure(&device, &queue, &mut resources, &context, shadow);

    for quality in [ShadowQuality::Standard, ShadowQuality::High] {
        let stock = SunShadow {
            enabled: true,
            quality,
            ..SunShadow::default()
        };
        let (worst, attached) = check(stock);
        assert!(
            worst <= 6,
            "{quality:?}: stock biases changed sunlit ground by {worst}"
        );
        assert!(
            attached >= 40,
            "{quality:?}: the shadow must reach the cube's base, darkening by {attached}"
        );
        eprintln!("GPU probe: sun shadow stock bias {quality:?}: sunlit change {worst}, base darkening {attached}");
    }
    // The values this replaced must still show the defect, or the probe checks nothing.
    let (old_worst, _) = check(SunShadow {
        enabled: true,
        quality: ShadowQuality::Standard,
        depth_bias_texels: 0.15,
        normal_bias_texels: 0.0,
    });
    assert!(
        old_worst > 40,
        "the earlier 0.15 and 0 biases should stripe the ground: {old_worst}"
    );
}
