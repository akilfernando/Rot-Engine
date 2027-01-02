//! Opt-in Vulkan readback: a light's shadow with the stock settings must not
//! stripe flat ground and must stay attached to the object that casts it.
use super::*;
use crate::lighting_gpu::PackedLighting;
use crate::material_gpu::BindingKey;
use glam::Quat;
use rot_scene::{
    AlphaMode, Ambient, BackgroundColor, DisplayProfile, Light, LightKind, Lighting, LocalShadow,
    ShadowQuality, SunShadow,
};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

const SIZE: [u32; 2] = [640, 400];

/// One light over a 20-unit slab and a unit cube at the origin.
struct Case {
    plain: PackedLighting,
    shadowed: PackedLighting,
    sun_shadow: Option<SunShadow>,
    eye: Vec3,
    /// Ground points the light reaches that the cube cannot shade.
    lit: fn(Vec3) -> bool,
    /// A ground point beside the cube's base, inside its shadow.
    beside: Vec3,
}

/// Largest change on lit ground, and how much the ground beside the cube's
/// base darkens, when the shadow is turned on.
fn measure(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut egui_wgpu::CallbackResources,
    context: &egui::Context,
    case: &Case,
) -> (i32, i32) {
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
            layers: Default::default(),
            layer_normals: Default::default(),
            mesh: None,
            range: 0..2,
            visible_range: 0..2,
            lod_bounds: None,
            occluder_hint: Default::default(),
            instances: vec![
                instance(Vec3::new(20.0, 0.1, 20.0), Vec3::new(0.0, -0.05, 0.0)),
                instance(Vec3::ONE, Vec3::new(0.0, 0.5, 0.0)),
            ],
            casts_shadows: true,
            fade: Default::default(),
            terrain: None,
        }]
    };
    let eye = case.eye;
    let view = Mat4::look_at_rh(eye, Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
    let proj = Mat4::perspective_rh(
        60.0_f32.to_radians(),
        SIZE[0] as f32 / SIZE[1] as f32,
        0.1,
        200.0,
    );
    let mut render = |lighting: &PackedLighting, sun_shadow: Option<SunShadow>| {
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let callback = SceneCallback {
            motion: None,
            flares: None,
            underwater: None,
            velocity: None,
            particles: None,
            background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
            skin_matrices: Vec::new(),
            sky: None,
            sky_image: None,
            reflection_probes: Default::default(),
            light_probes: Default::default(),
            baked_lighting: Default::default(),
            fog: None,
            post_process: None,
            post_extras: Default::default(),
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
            lighting: lighting.clone(),
            groups: groups(),
            size: egui::vec2(SIZE[0] as f32, SIZE[1] as f32),
            cpu_us: 0.,
            culled_objects: 0,
            shadow: sun_shadow,
            context: context.clone(),
            receipt: FrameReceipt::default(),
            prepared: AtomicBool::new(false),
            debug_lines: None,
            quality: Default::default(),
            fixed_size: None,
            shadow_distance: None,
            wind: [0.0; 4],
        };
        selection_probe::render_sized(device, queue, resources, &callback, COLOR, SIZE)
    };
    let plain = render(&case.plain, None);
    let shadowed = render(&case.shadowed, case.sun_shadow);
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
    let mut worst = 0;
    let mut sampled = 0;
    for step_x in -36..=36 {
        for step_z in -36..=20 {
            let point = Vec3::new(step_x as f32 * 0.25, 0.0, step_z as f32 * 0.25);
            if !(case.lit)(point) {
                continue;
            }
            if let (Some(before), Some(after)) = (pixel(&plain, point), pixel(&shadowed, point)) {
                // Skip the dim rim of a cone or range.
                if before <= 90 {
                    continue;
                }
                worst = worst.max((before - after).abs());
                sampled += 1;
            }
        }
    }
    assert!(
        sampled > 60,
        "only {sampled} lit ground points were in view"
    );
    let attached = pixel(&plain, case.beside).unwrap() - pixel(&shadowed, case.beside).unwrap();
    (worst, attached)
}

fn sun_case(shadow: SunShadow) -> Case {
    // The Basic 3D template's sun and Game camera.
    let lighting = PackedLighting::try_pack(&Lighting::authored_default("sun")).unwrap();
    Case {
        plain: lighting.clone(),
        shadowed: lighting,
        sun_shadow: Some(shadow),
        eye: Vec3::new(0.0, 0.5 + 7.0 * 0.35_f32.sin(), 7.0 * 0.35_f32.cos()),
        lit: |point| point.length() >= 3.0,
        // Left of the cube: the sun casts toward -X and -Z.
        beside: Vec3::new(-0.62, 0.0, 0.0),
    }
}

/// A lamp up and to the front right, lighting the ground at a slant.
fn local_case(spot: bool, shadow: LocalShadow) -> Case {
    let pack = |shadow: LocalShadow| {
        let mut light = if spot {
            Light::spot(None)
        } else {
            Light::point(None)
        };
        light.transform.translation = [2.5, 3.0, 2.5];
        // Aim the spot at the origin: 40.3 degrees down, turned 45 degrees.
        light.transform.rotation = [-0.7036, std::f32::consts::FRAC_PI_4, 0.0];
        light.intensity = 6.0;
        light.kind = if spot {
            LightKind::Spot {
                range: 14.0,
                inner_degrees: 30.0,
                outer_degrees: 50.0,
                shadow,
            }
        } else {
            LightKind::Point {
                range: 14.0,
                shadow,
            }
        };
        PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [1.0; 3],
                intensity: 0.02,
            },
            lights: BTreeMap::from([("lamp".into(), light)]),
        })
        .unwrap()
    };
    Case {
        plain: pack(LocalShadow {
            enabled: false,
            ..shadow
        }),
        shadowed: pack(shadow),
        sun_shadow: None,
        eye: Vec3::new(0.0, 5.0, 6.5),
        // Between the cube and the lamp, where the cube's shadow cannot fall.
        lit: |point| point.x + point.z > 1.6 && point.length() < 3.4,
        // Left of the cube, behind it as seen from the lamp.
        beside: Vec3::new(-0.65, 0.0, -0.2),
    }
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
    let mut check =
        |shadow: SunShadow| measure(&device, &queue, &mut resources, &context, &sun_case(shadow));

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
        softness: 0.0,
    });
    assert!(
        old_worst > 40,
        "the earlier 0.15 and 0 biases should stripe the ground: {old_worst}"
    );
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn local_shadow_default_bias_gpu_probe() {
    let (device, queue) = devices();
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, 1);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let mut check = |spot: bool, shadow: LocalShadow| {
        measure(
            &device,
            &queue,
            &mut resources,
            &context,
            &local_case(spot, shadow),
        )
    };
    for (spot, name) in [(true, "Spot"), (false, "Point")] {
        let stock = LocalShadow {
            enabled: true,
            ..LocalShadow::default()
        };
        let (worst, attached) = check(spot, stock);
        assert!(
            worst <= 6,
            "{name}: stock biases changed lit ground by {worst}"
        );
        assert!(
            attached >= 40,
            "{name}: the shadow must reach the cube's base, darkening by {attached}"
        );
        eprintln!(
            "GPU probe: {name} shadow stock bias: lit change {worst}, base darkening {attached}"
        );
    }
}

/// Softness 1 keeps the stock biases: no acne on lit ground, and the shadow
/// still meets the cube's base without light leaking in.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn soft_shadow_contact_gpu_probe() {
    let (device, queue) = devices();
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, 1);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    for quality in [ShadowQuality::Standard, ShadowQuality::High] {
        let soft = SunShadow {
            enabled: true,
            quality,
            softness: 1.0,
            ..SunShadow::default()
        };
        let (worst, attached) = measure(&device, &queue, &mut resources, &context, &sun_case(soft));
        eprintln!("GPU probe: soft sun shadow {quality:?}: sunlit change {worst}, base darkening {attached}");
        assert!(
            worst <= 6,
            "{quality:?}: Softness 1 changed sunlit ground by {worst}"
        );
        assert!(
            attached >= 40,
            "{quality:?}: Softness 1 leaks light at the base: {attached}"
        );
    }
    for (spot, name) in [(true, "Spot"), (false, "Point")] {
        let soft = LocalShadow {
            enabled: true,
            softness: 1.0,
            ..LocalShadow::default()
        };
        let (worst, attached) = measure(
            &device,
            &queue,
            &mut resources,
            &context,
            &local_case(spot, soft),
        );
        eprintln!("GPU probe: soft {name} shadow: lit change {worst}, base darkening {attached}");
        assert!(
            worst <= 6,
            "{name}: Softness 1 changed lit ground by {worst}"
        );
        assert!(
            attached >= 40,
            "{name}: Softness 1 leaks light at the base: {attached}"
        );
    }
}
