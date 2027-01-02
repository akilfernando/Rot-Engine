//! Opt-in Vulkan readback: a terrain drawn in chunks looks like the full
//! ground, with its shadow, and shows no background through its seams.
use super::*;
use crate::camera_presentation::scene_packet;
use rot_assets::Terrain;
use rot_scene::{Ambient, BackgroundColor, Light, LightKind, Lighting, Object, SunShadow};
use std::collections::BTreeMap;

const SIZE: [u32; 2] = [960, 540];

/// Two terrains side by side, one with a hole, under a low sun.
fn ground() -> (Scene, BTreeMap<String, Arc<rot_assets::Mesh>>) {
    let samples = 257;
    let mut scene = Scene::empty("terrain-chunks");
    let mut meshes = BTreeMap::new();
    for (index, id) in ["west", "east"].into_iter().enumerate() {
        let mut terrain = Terrain::flat([256.0, 256.0], 60.0, samples, samples).unwrap();
        for (at, height) in terrain.heights.iter_mut().enumerate() {
            let x = (at % samples + index * (samples - 1)) as f32;
            let z = (at / samples) as f32;
            *height = (((x * 0.045).sin() + (z * 0.06).cos()) * 7_000.0 + 20_000.0) as u16;
        }
        if index == 1 {
            let mut holes = vec![false; (samples - 1) * (samples - 1)];
            holes[100 * (samples - 1) + 60] = true;
            terrain.holes = Some(holes);
        }
        meshes.insert(id.to_string(), Arc::new(terrain.to_mesh().unwrap()));
        let mut object = Object::cube(id, None);
        object.mesh = Some(id.into());
        object.color = [0.5, 0.5, 0.5, 1.0];
        object.transform.translation = [index as f32 * 256.0 - 128.0, 0.0, 0.0];
        scene.objects.push(object);
    }
    let mut sun = Light::directional(None);
    sun.transform.rotation = [-0.5, 0.35, 0.0];
    if let LightKind::Directional { shadow } = &mut sun.kind {
        *shadow = SunShadow {
            enabled: true,
            ..Default::default()
        };
    }
    scene.lighting = Lighting::Authored {
        ambient: Ambient::default(),
        lights: BTreeMap::from([("sun".into(), sun)]),
    };
    // Nothing on the ground is this colour.
    scene.background = Some(BackgroundColor::new([1.0, 0.0, 1.0]).unwrap());
    (scene, meshes)
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn terrain_chunks_gpu_probe() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter))).unwrap();
    let context = egui::Context::default();
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(Resources::new(&device, &queue, COLOR, 1));
    let (scene, meshes) = ground();
    let mut render = |pixels: f32, eye: Vec3, to: Vec3| {
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let view = Mat4::look_at_rh(eye, to, Vec3::Y);
        let aspect = SIZE[0] as f32 / SIZE[1] as f32;
        let projection = Mat4::perspective_rh(1.0, aspect, 0.1, 2000.0);
        let packet = || {
            scene_packet(
                DrawScene {
                    pixels: [pixels; 2],
                    ..DrawScene::from(&scene)
                },
                &meshes,
                &BTreeMap::new(),
                &NavigationOptions::default(),
                &context,
                egui::vec2(SIZE[0] as f32, SIZE[1] as f32),
                (view, projection, projection),
                eye.extend(1.0).to_array(),
                Instant::now(),
            )
        };
        // Until the meshes are on the card a cube stands in for them.
        for _ in 0..1000 {
            let callback = packet();
            let picture = selection_probe::render_sized(
                &device,
                &queue,
                &mut resources,
                &callback,
                COLOR,
                SIZE,
            );
            material_probe::complete_submitted_assets(&device, &queue, &context, &mut resources);
            if callback.receipt.is_fresh_painted() {
                let metrics = resources.get::<Resources>().unwrap().metrics[ViewKey::Scene.index()]
                    .lock()
                    .unwrap()
                    .clone();
                return (picture, metrics);
            }
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
        }
        panic!("the terrain never drew");
    };
    let views = [
        (
            "standing",
            Vec3::new(-10.0, 32.0, 0.0),
            Vec3::new(120.0, 15.0, 60.0),
        ),
        (
            "along the join",
            Vec3::new(0.0, 50.0, 180.0),
            Vec3::new(0.0, 0.0, -100.0),
        ),
        // 510 to 760 away, and yet about 15% of the picture is ground.
        ("far", Vec3::new(-100.0, 480.0, 350.0), Vec3::ZERO),
        // 670 to 750 away; about 13% is ground.
        ("above", Vec3::new(1.0, 700.0, 0.0), Vec3::ZERO),
    ];
    for (label, eye, to) in views {
        let (full, all) = render(f32::INFINITY, eye, to);
        let (coarse, fewer) = render(0.0, eye, to);
        assert!(
            fewer.color_submitted_indices * 2 < all.color_submitted_indices,
            "{label}: {} of {}",
            fewer.color_submitted_indices,
            all.color_submitted_indices
        );
        let magenta = |pixel: &[u8]| pixel[0] > 200 && pixel[1] < 60 && pixel[2] > 200;
        let (full, coarse) = (full.as_chunks::<4>().0, coarse.as_chunks::<4>().0);
        let width = SIZE[0] as usize;
        let (mut through, mut changed, mut shown) = (0, 0, 0);
        for at in width + 1..full.len() - width - 1 {
            // Inside the ground: a pixel whose neighbors all show it. The
            // outline and the hole may move by a pixel.
            let around = [at, at - 1, at + 1, at - width, at + width];
            if around.iter().any(|&at| magenta(&full[at])) {
                continue;
            }
            shown += 1;
            through += usize::from(magenta(&coarse[at]));
            let most = (0..3)
                .map(|channel| {
                    (i32::from(full[at][channel]) - i32::from(coarse[at][channel])).abs()
                })
                .max()
                .unwrap();
            changed += usize::from(most > 24);
        }
        println!(
            "{label}: {} of {} indices, {} draws, {} shadow draws; {changed} of {shown} pixels changed",
            fewer.color_submitted_indices,
            all.color_submitted_indices,
            fewer.draw_calls,
            fewer.shadow_draw_calls,
        );
        assert!(shown > full.len() / 10, "{label}: the ground is in view");
        assert_eq!(through, 0, "{label}: background through the ground");
        // The edge of a shadow may move by a pixel; no stripe may appear.
        assert!(
            changed * 200 < shown,
            "{label}: {changed} of {shown} changed"
        );
    }
}
