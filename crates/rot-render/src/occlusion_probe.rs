//! Paired production frame comparison. Any sample exposed by erroneous
//! culling must survive the multisample resolve and final composite.
use super::*;
use rot_scene::{AlphaMode, Ambient, Light, Lighting, OpaqueMaterial, SunShadow};

struct Step {
    label: &'static str,
    eye: Vec3,
    wall: Wall,
    size: [u32; 2],
    witness: Option<&'static str>,
    culls: bool,
}

#[derive(Clone, Copy)]
enum Wall {
    Closed,
    Rotated,
    DenseBatch,
    Move,
    Remove,
    Mask,
    Blend,
    Gap,
    Near,
    Coplanar,
}

fn object(id: &str, translation: [f32; 3], scale: [f32; 3], color: [f32; 4]) -> Object {
    let mut object = Object::cube(id, None);
    object.transform.translation = translation;
    object.transform.scale = scale;
    object.color = color;
    object
}

fn scene(wall: Wall) -> Scene {
    let mut scene = Scene::empty("occlusion probe");
    // One ordinary prop shares a batch with both visible cubes. The sphere
    // has its own indexed draw so the same scene also exercises a full cull.
    let mut sphere = object(
        "hidden-sphere",
        [-0.8, 0., -8.],
        [0.6; 3],
        [0.8, 0.1, 0.1, 1.],
    );
    sphere.primitive = Some(rot_scene::Primitive::Sphere);
    scene.objects = vec![
        object(
            "near-witness",
            [-1.6, -0.65, -3.],
            [0.22; 3],
            [0.1, 0.1, 1., 1.],
        ),
        object("secret", [0., 0., -8.], [1.0; 3], [0.03, 1., 0.03, 1.]),
        sphere,
        object("selected", [2.6, 0.6, -8.], [1.8; 3], [0.05, 0.15, 1., 1.]),
        object(
            "edge-witness",
            [3.4, -1.4, -7.],
            [0.6; 3],
            [1., 0.9, 0.1, 1.],
        ),
    ];
    let wall_color = [0.22, 0.16, 0.28, 1.];
    let mut divider = object("wall", [0., 0., -4.], [3., 3., 0.2], wall_color);
    match wall {
        Wall::Closed => {}
        Wall::DenseBatch => {
            // Append the wall last, outside the fixed stratified discovery
            // samples for this batch. Its hint must find it among small props.
            for index in 0..128 {
                scene.objects.push(object(
                    &format!("tiny-{index}"),
                    [
                        -1.7 + 0.05 * (index % 16) as f32,
                        0.8 + 0.05 * (index / 16) as f32,
                        -8.,
                    ],
                    [0.04; 3],
                    [0.1, 0.1, 0.2, 1.],
                ));
            }
        }
        Wall::Rotated => divider.transform.rotation[2] = std::f32::consts::FRAC_PI_4,
        Wall::Move => divider.transform.translation[0] = 8.,
        Wall::Remove => return scene,
        Wall::Mask | Wall::Blend => {
            let (alpha_mode, opacity) = if matches!(wall, Wall::Mask) {
                (AlphaMode::Mask, 0.)
            } else {
                (AlphaMode::Blend, 0.3)
            };
            scene.materials.insert(
                "wall".into(),
                OpaqueMaterial {
                    alpha_mode,
                    opacity,
                    ..Default::default()
                },
            );
            divider.material = Some("wall".into());
        }
        Wall::Gap => {
            divider.transform.translation[0] = -0.775;
            divider.transform.scale[0] = 1.45;
            let mut right = divider.clone();
            right.id = "right-wall".into();
            right.transform.translation[0] = 0.775;
            scene.objects.push(right);
        }
        Wall::Near => {
            divider.transform.translation = [0., 0., -0.12];
            divider.transform.scale = [0.14, 0.14, 0.09];
        }
        Wall::Coplanar => {
            let witness = &mut scene.objects[1];
            // In front of the wall by less than a comparison margin.
            witness.transform.translation[2] = -4.3999;
        }
    }
    scene.objects.push(divider);
    scene
}

fn renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    enabled: bool,
) -> egui_wgpu::CallbackResources {
    let mut resources = egui_wgpu::CallbackResources::default();
    let mut r = Resources::new(device, queue, COLOR, 4);
    r.occlusion_enabled = enabled;
    resources.insert(r);
    resources
}

fn frame(
    gpu: (&wgpu::Device, &wgpu::Queue),
    resources: &mut egui_wgpu::CallbackResources,
    context: &egui::Context,
    step: &Step,
    scene: &Scene,
    view: Mat4,
    projection: Mat4,
) -> (Vec<u8>, Metrics) {
    let meshes = BTreeMap::new();
    frame_with(
        gpu,
        resources,
        context,
        step,
        (scene, &meshes),
        view,
        projection,
    )
}

fn frame_with(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    resources: &mut egui_wgpu::CallbackResources,
    context: &egui::Context,
    step: &Step,
    (scene, meshes): (&Scene, &BTreeMap<String, Arc<rot_assets::Mesh>>),
    view: Mat4,
    projection: Mat4,
) -> (Vec<u8>, Metrics) {
    let eye = step.eye.extend(1.).to_array();
    let vp = projection * view;
    material_probe::complete_submitted_assets(device, queue, context, resources);
    let PreparedDraws {
        groups,
        culled_objects,
        ..
    } = build_draw_groups::<false>(
        &DrawScene::from(scene),
        scene,
        meshes,
        &BTreeMap::new(),
        &["selected"],
        true,
        vp,
        eye,
        true,
    );
    let callback = SceneCallback {
        motion: None,
        flares: None,
        underwater: None,
        velocity: None,
        fixed_size: None,
        receipt: FrameReceipt::scene_callback(ViewKey::Scene, None, None),
        groups,
        particles: None,
        skin_matrices: Vec::new(),
        camera: vp.to_cols_array(),
        inv_camera: vp.inverse().to_cols_array(),
        cluster_camera: ClusterCamera::default(),
        camera_view: view.to_cols_array(),
        camera_projection: projection.to_cols_array(),
        show_editor_grid: false,
        camera_eye_mode: eye,
        display: rot_scene::DisplayProfile::LegacySdr,
        background: None,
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
        lighting: PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient::default(),
            lights: BTreeMap::from([("sun".into(), Light::directional(None))]),
        })
        .unwrap(),
        size: egui::vec2(step.size[0] as f32, step.size[1] as f32),
        cpu_us: 0.,
        culled_objects,
        shadow: Some(SunShadow {
            enabled: true,
            ..Default::default()
        }),
        context: context.clone(),
        prepared: std::sync::atomic::AtomicBool::new(false),
        debug_lines: None,
        quality: Default::default(),
        shadow_distance: None,
        wind: [0.0; 4],
    };
    let pixels =
        selection_probe::render_sized(device, queue, resources, &callback, COLOR, step.size);
    assert!(
        callback.receipt.is_fresh_painted(),
        "{} retained a stale frame",
        step.label
    );
    let metrics = resources.get::<Resources>().unwrap().metrics[ViewKey::Scene.index()]
        .lock()
        .unwrap()
        .clone();
    (pixels, metrics)
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn conservative_occlusion_gpu_probe() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter))).unwrap();
    assert_eq!(supported_samples(&adapter, &device, 4), 4);
    let context = egui::Context::default();
    let mut on = renderer(&device, &queue, true);
    let mut off = renderer(&device, &queue, false);
    let size = [320, 240];
    let start = Step {
        label: "closed",
        eye: Vec3::ZERO,
        wall: Wall::Closed,
        size,
        witness: Some("wall"),
        culls: true,
    };
    let steps = [
        Step { ..start },
        Step {
            label: "glide left",
            eye: Vec3::new(-0.35, 0., 0.),
            ..start
        },
        Step {
            label: "glide right",
            eye: Vec3::new(0.35, 0., 0.),
            ..start
        },
        Step {
            label: "camera cut",
            eye: Vec3::new(0., 0., -5.),
            witness: Some("secret"),
            culls: false,
            ..start
        },
        Step {
            label: "return",
            ..start
        },
        Step {
            label: "wall moved",
            wall: Wall::Move,
            witness: Some("secret"),
            culls: false,
            ..start
        },
        Step {
            label: "wall removed",
            wall: Wall::Remove,
            witness: Some("secret"),
            culls: false,
            ..start
        },
        Step {
            label: "wall replaced by mask",
            wall: Wall::Mask,
            witness: Some("secret"),
            culls: false,
            ..start
        },
        Step {
            label: "wall replaced by blend",
            wall: Wall::Blend,
            witness: None,
            culls: false,
            ..start
        },
        Step {
            label: "narrow gap",
            wall: Wall::Gap,
            witness: Some("secret"),
            culls: false,
            ..start
        },
        Step {
            label: "near-plane intersection",
            wall: Wall::Near,
            witness: None,
            culls: false,
            ..start
        },
        Step {
            label: "coplanar",
            wall: Wall::Coplanar,
            witness: Some("secret"),
            culls: true,
            ..start
        },
        Step {
            label: "rotated wall silhouette",
            wall: Wall::Rotated,
            ..start
        },
        Step {
            label: "wall in dense same-binding batch",
            wall: Wall::DenseBatch,
            ..start
        },
        Step {
            label: "odd resize",
            size: [327, 237],
            ..start
        },
    ];
    for step in steps {
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let scene = scene(step.wall);
        let view = Mat4::look_to_rh(step.eye, -Vec3::Z, Vec3::Y);
        let projection = Mat4::perspective_rh(
            60_f32.to_radians(),
            step.size[0] as f32 / step.size[1] as f32,
            0.1,
            50.,
        );
        let pick_center = || pick(&scene, &BTreeMap::new(), projection * view, 0., 0.);
        let pick_before = pick_center();
        let draw = |resources| {
            frame(
                (&device, &queue),
                resources,
                &context,
                &step,
                &scene,
                view,
                projection,
            )
        };
        let (actual, with) = draw(&mut on);
        let (reference, without) = draw(&mut off);
        let differing = actual
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference.as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(*b).any(|(&a, &b)| a.abs_diff(b) > 1))
            .count();
        assert_eq!(
            differing, 0,
            "{}: RGBA8 pixels beyond one channel value",
            step.label
        );
        assert_eq!(with.target_size, step.size);
        assert_eq!(with.sample_count, 4);
        assert_eq!(without.occlusion_culled, 0);
        assert_eq!(with.shadow_draw_calls, without.shadow_draw_calls);
        assert!(
            with.shadow_draw_calls > 0,
            "{} lacked shadow casters",
            step.label
        );
        assert_eq!(
            with.occlusion_culled > 0,
            step.culls,
            "{}: occlusion count {}",
            step.label,
            with.occlusion_culled
        );
        assert_eq!(without.objects, with.objects);
        assert_eq!(
            without.color_submitted_instances - with.color_submitted_instances,
            with.occlusion_culled
        );
        assert_eq!(
            with.color_submitted_indices < without.color_submitted_indices,
            step.culls,
            "{}",
            step.label
        );
        if matches!(step.wall, Wall::Closed) && step.culls {
            assert_eq!(
                with.occlusion_culled, 2,
                "{}: both hidden props",
                step.label
            );
            assert!(
                with.draw_calls < without.draw_calls,
                "{}: sphere draw should disappear",
                step.label
            );
        }
        if step.label == "closed" {
            let outline_pixels = actual
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|[r, g, b, _]| r.saturating_sub(*g) > 100 && r.saturating_sub(*b) > 100)
                .count();
            assert!(
                outline_pixels > 0,
                "partially hidden selection contour disappeared"
            );
        }
        let picked = pick_center();
        assert_eq!(
            pick_before, picked,
            "{}: color culling changed picking",
            step.label
        );
        if let Some(witness) = step.witness {
            let geometry = if matches!(step.wall, Wall::Mask) {
                "wall"
            } else {
                witness
            };
            assert_eq!(picked.as_deref(), Some(geometry), "{}", step.label);
            let [w, h] = step.size.map(|v| v as usize);
            let pixel = (h / 2 * w + w / 2) * 4;
            let [r, g, b] = actual[pixel..pixel + 3].try_into().unwrap();
            assert_eq!(
                g > r.max(b).saturating_add(30),
                witness == "secret",
                "{}: RGB {:?}",
                step.label,
                [r, g, b]
            );
        }
    }
}

/// A unit box as an imported wall piece: 12 triangles, counter-clockwise
/// seen from outside.
const WALL_PIECE: &[u8] = b"v -.5 -.5 -.5\nv .5 -.5 -.5\nv -.5 .5 -.5\nv .5 .5 -.5\nv -.5 -.5 .5\nv .5 -.5 .5\nv -.5 .5 .5\nv .5 .5 .5\nf 5 6 8\nf 5 8 7\nf 1 3 4\nf 1 4 2\nf 2 4 8\nf 2 8 6\nf 1 5 7\nf 1 7 3\nf 3 7 8\nf 3 8 4\nf 1 2 6\nf 1 6 5\n";
/// A one-sided unit square facing +Z: two triangles.
const PANEL: &[u8] = b"v -.5 -.5 0\nv .5 -.5 0\nv .5 .5 0\nv -.5 .5 0\nf 1 2 3\nf 1 3 4\n";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Imported {
    Closed,
    Rotated,
    Doorway,
    Cutout,
    Blended,
    PanelFromBehind,
    TwoSidedPanelFromBehind,
}

/// Imported wall pieces between the camera and two cubes: `secret` in the
/// middle of the view and `behind-left` behind where a doorway's left
/// piece stands.
fn imported_scene(arrangement: Imported) -> Scene {
    let mut scene = Scene::empty("imported occlusion probe");
    scene.objects = vec![
        object("secret", [0., 0., -8.], [0.6; 3], [0.03, 1., 0.03, 1.]),
        object(
            "behind-left",
            [-1.4, 0., -8.],
            [0.6; 3],
            [0.9, 0.1, 0.1, 1.],
        ),
        object(
            "edge-witness",
            [3.4, -1.4, -7.],
            [0.6; 3],
            [1., 0.9, 0.1, 1.],
        ),
    ];
    let mut wall = object("wall", [0., 0., -4.], [3., 3., 0.2], [0.22, 0.16, 0.28, 1.]);
    wall.mesh = Some("wall-piece".into());
    let material = |scene: &mut Scene, wall: &mut Object, material: OpaqueMaterial| {
        scene.materials.insert("wall".into(), material);
        wall.material = Some("wall".into());
    };
    match arrangement {
        Imported::Closed => {}
        Imported::Rotated => wall.transform.rotation = [0., 0.35, std::f32::consts::FRAC_PI_4],
        Imported::Doorway => {
            wall.transform.translation[0] = -1.;
            wall.transform.scale[0] = 1.4;
            let mut right = wall.clone();
            right.id = "right-wall".into();
            right.transform.translation[0] = 1.;
            scene.objects.push(right);
        }
        Imported::Cutout | Imported::Blended => {
            let (alpha_mode, opacity) = if arrangement == Imported::Cutout {
                (AlphaMode::Mask, 0.)
            } else {
                (AlphaMode::Blend, 0.3)
            };
            let wall_material = OpaqueMaterial {
                alpha_mode,
                opacity,
                ..Default::default()
            };
            material(&mut scene, &mut wall, wall_material);
        }
        Imported::PanelFromBehind | Imported::TwoSidedPanelFromBehind => {
            wall.mesh = Some("panel".into());
            // Turned away from the camera: only its back face is in view.
            wall.transform.rotation[1] = std::f32::consts::PI;
            let double_sided = arrangement == Imported::TwoSidedPanelFromBehind;
            let wall_material = OpaqueMaterial {
                double_sided,
                ..Default::default()
            };
            material(&mut scene, &mut wall, wall_material);
        }
    }
    scene.objects.push(wall);
    scene
}

/// Walls of imported meshes: with occlusion on, each frame equals the one
/// with it off; a wall hides what is behind it and a doorway does not.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn imported_wall_occlusion_gpu_probe() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter))).unwrap();
    let context = egui::Context::default();
    let mut on = renderer(&device, &queue, true);
    let mut off = renderer(&device, &queue, false);
    let meshes = BTreeMap::from([
        (
            "wall-piece".to_owned(),
            Arc::new(rot_assets::parse_obj(WALL_PIECE).unwrap()),
        ),
        (
            "panel".to_owned(),
            Arc::new(rot_assets::parse_obj(PANEL).unwrap()),
        ),
    ]);
    let size = [320, 240];
    // Arrangement, objects the stage should hide (None: any number), and
    // whether the middle of the frame shows `secret`.
    let steps = [
        (Imported::Closed, Some(2), false),
        (Imported::Rotated, None, false),
        (Imported::Doorway, Some(1), true),
        (Imported::Cutout, Some(0), true),
        (Imported::Blended, Some(0), true),
        (Imported::PanelFromBehind, Some(0), true),
        (Imported::TwoSidedPanelFromBehind, Some(2), false),
    ];
    let view = Mat4::look_to_rh(Vec3::ZERO, -Vec3::Z, Vec3::Y);
    let projection = Mat4::perspective_rh(
        60_f32.to_radians(),
        size[0] as f32 / size[1] as f32,
        0.1,
        50.,
    );
    let step = Step {
        label: "imported",
        eye: Vec3::ZERO,
        wall: Wall::Closed,
        size,
        witness: None,
        culls: false,
    };
    for (arrangement, hidden, secret_seen) in steps {
        let label = format!("{arrangement:?}");
        let scene = imported_scene(arrangement);
        let draw = |resources: &mut _| {
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            frame_with(
                (&device, &queue),
                resources,
                &context,
                &step,
                (&scene, &meshes),
                view,
                projection,
            )
        };
        // The first frame after a mesh arrives may still be uploading it.
        draw(&mut on);
        draw(&mut off);
        let (actual, with) = draw(&mut on);
        let (reference, without) = draw(&mut off);
        let differing = actual
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference.as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(*b).any(|(&a, &b)| a.abs_diff(b) > 1))
            .count();
        assert_eq!(
            differing, 0,
            "arrangement {label}: RGBA8 pixels beyond one channel value"
        );
        assert_eq!(without.occlusion_culled, 0);
        assert_eq!(without.objects, with.objects);
        assert_eq!(
            without.color_submitted_instances - with.color_submitted_instances,
            with.occlusion_culled
        );
        if let Some(hidden) = hidden {
            assert_eq!(with.occlusion_culled, hidden, "arrangement {label}");
        }
        let [w, h] = size.map(|v| v as usize);
        let pixel = (h / 2 * w + w / 2) * 4;
        let [r, g, b] = actual[pixel..pixel + 3].try_into().unwrap();
        assert_eq!(
            g > r.max(b).saturating_add(30),
            secret_seen,
            "arrangement {label}: RGB {:?}",
            [r, g, b]
        );
    }
}
