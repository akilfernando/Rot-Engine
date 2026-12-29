//! What mesh particles look like through the runtime viewport: light, shadow
//! and order against glass, and what a frame of them costs.
use super::tests::{look, particle, particles};
use super::*;
use crate::shadow_controls_probe::{
    at, floor, harness, node, renderer, scene, shoot_frame, sun, Shot, View,
};
use crate::*;
use rot_scene::component_scene::{ComponentScene, Geometry, ObjectNode};
use rot_scene::{AlphaMode, CastShadows, OpaqueMaterial, SceneDrawFrame, SunShadow};

const RED: [f32; 4] = [1.0, 0.15, 0.15, 1.0];

fn frame(scene: &ComponentScene, meshes: Arc<ParticleFrame>) -> SceneDrawFrame {
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    frame.set_particles(Some(meshes));
    frame
}

fn view() -> View {
    View {
        eye: Vec3::new(0.0, 0.5 + 7.0 * 0.35_f32.sin(), 7.0 * 0.35_f32.cos()),
        target: Vec3::new(0.0, 0.5, 0.0),
    }
}

fn shadow(enabled: bool) -> SunShadow {
    SunShadow {
        enabled,
        ..SunShadow::default()
    }
}

/// How far two images are apart at their most different channel.
fn apart(left: &Shot, right: &Shot) -> u8 {
    left.image
        .iter()
        .zip(&right.image)
        .map(|(left, right)| left.abs_diff(*right))
        .max()
        .unwrap()
}

/// A red cube particle on a sunlit floor is, to the pixel, the red cube an
/// object there is: lit by the sun, darker away from it, and casting a
/// shadow that its switch turns off.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_mesh_particle_is_lit_and_casts_like_an_object_gpu_probe() {
    let harness = harness();
    let beside = Vec3::new(-0.62, 0.0, 0.0);
    let room = |shadows: bool| scene(vec![sun(shadow(shadows)), floor([40.0, 40.0], [0.0; 2])]);
    let rock = |shadows: bool, cast_shadows: bool| {
        let mut rock = particle(0, [0.0, 0.5, 0.0], 1.0);
        rock.color = RED;
        let look = rot_scene::particles::DrawMesh {
            cast_shadows,
            ..look(None, None)
        };
        let frame = frame(&room(shadows), particles(vec![("blast", look, vec![rock])]));
        shoot_frame(&harness, &frame, view())
    };
    let object = {
        let mut scene = room(true);
        scene.objects.push(node(
            "cube",
            at([0.0, 0.5, 0.0], [1.0; 3]),
            vec![renderer("cube-mesh", Geometry::Cube, RED, CastShadows::On)],
        ));
        let empty = frame(&scene, Arc::default());
        shoot_frame(&harness, &empty, view())
    };
    let (on, off, unshadowed) = (rock(true, true), rock(true, false), rock(false, true));
    // The sun is up, to the right and in front.
    let top = on.brightness(Vec3::new(0.0, 1.0, 0.1));
    let front = on.brightness(Vec3::new(0.0, 0.5, 0.5));
    let [dark, off_floor, lit] = [&on, &off, &unshadowed].map(|shot| shot.brightness(beside));
    eprintln!(
        "GPU probe: mesh particle top {top}, front {front}; floor beside it: casting {dark}, \
         not casting {off_floor}, no shadows {lit}; most apart from an object {}",
        apart(&on, &object)
    );
    assert_eq!(apart(&on, &object), 0, "a particle and an object differ");
    assert!(top - front >= 20, "lit by the sun: {top} vs {front}");
    assert!(lit - dark >= 40, "it shades the floor: {lit} vs {dark}");
    assert!((off_floor - lit).abs() <= 6, "{off_floor} vs {lit}");
}

/// A blended particle in front of a glass pane covers it, one behind it is
/// covered, and a solid one behind it shows through.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn mesh_particles_order_against_glass_gpu_probe() {
    let harness = harness();
    let view = View {
        eye: Vec3::new(0.0, 0.5, 6.0),
        target: Vec3::new(0.0, 0.5, 0.0),
    };
    let glass = |tint: [f32; 3], opacity: f32| OpaqueMaterial {
        response: rot_scene::MaterialResponse::Unlit,
        alpha_mode: AlphaMode::Blend,
        tint,
        opacity,
        ..Default::default()
    };
    let shot = |material: Option<&str>, z: f32, alpha: f32| {
        let mut scene = scene(vec![sun(shadow(false)), floor([40.0, 40.0], [0.0; 2])]);
        scene
            .materials
            .insert("green".into(), glass([0.0, 1.0, 0.0], 0.5));
        scene
            .materials
            .insert("blue".into(), glass([0.0, 0.0, 1.0], 0.9));
        let mut pane: ObjectNode = node(
            "pane",
            at([0.0, 0.5, 0.0], [2.0, 2.0, 0.02]),
            vec![renderer(
                "pane-mesh",
                Geometry::Cube,
                [1.0; 4],
                CastShadows::On,
            )],
        );
        if let rot_scene::component_scene::Component::MeshRenderer { material, .. } =
            &mut pane.components[0].kind
        {
            *material = Some("green".into());
        }
        scene.objects.push(pane);
        let mut shard = particle(0, [0.0, 0.5, z], 0.5);
        shard.color = [1.0, 1.0, 1.0, alpha];
        if material.is_none() {
            shard.color = [1.0, 0.0, 0.0, 1.0];
        }
        let frame = frame(
            &scene,
            particles(vec![("blast", look(None, material), vec![shard])]),
        );
        let shot = shoot_frame(&harness, &frame, view);
        shot.rgb_at(view.pixel_of(Vec3::new(0.0, 0.5, 0.0)).unwrap())
    };
    let in_front = shot(Some("blue"), 1.0, 1.0);
    let behind = shot(Some("blue"), -1.0, 1.0);
    let faded = shot(Some("blue"), 1.0, 0.0);
    let solid = shot(None, -1.0, 1.0);
    eprintln!(
        "GPU probe: glass over the middle: blue particle in front {in_front:?}, behind \
         {behind:?}, in front at alpha 0 {faded:?}, solid red behind {solid:?}"
    );
    assert!(
        in_front[2] > in_front[1] + 60,
        "blue covers green: {in_front:?}"
    );
    assert!(
        behind[1] > in_front[1] + 40,
        "green covers blue: {behind:?}"
    );
    assert!(faded[2] < in_front[2] - 60, "alpha 0 is gone: {faded:?}");
    assert!(
        solid[0] > faded[0] - 5 && solid[1] > 60,
        "seen through: {solid:?}"
    );
}

/// Frame time with no particles and with 1,000 and 10,000 mesh particles:
/// building the frame's instances, the GPU's shadow and scene passes, and the
/// whole frame until the GPU is idle.
#[ignore = "benchmark: mesh particles in view at 1920x1080 on a GPU"]
#[test]
fn bench_mesh_particles_gpu_probe() {
    const WARMUP: usize = 20;
    const SAMPLES: usize = 60;
    let adapter = {
        let harness = particle_probe::Harness::new([64, 64], 1);
        harness.render.adapter.get_info()
    };
    eprintln!(
        "{:?} {} ({}), 1920x1080, 1x, sun shadows, {SAMPLES} samples; load {}",
        adapter.backend,
        adapter.name,
        adapter.driver_info,
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim()
    );
    for (name, count, imported) in [
        ("none", 0, false),
        ("cubes", 1_000, false),
        ("cubes", 10_000, false),
        ("cubes", 20_000, false),
        ("spheres", 10_000, true),
    ] {
        let harness = particle_probe::Harness::new([1920, 1080], 1);
        let scene = scene(vec![sun(shadow(true)), floor([40.0, 40.0], [0.0; 2])]);
        let primitive = imported.then_some(rot_scene::Primitive::Sphere);
        let pose = rot_scene::component_scene::TransformCameraPose {
            eye: [0.0, 6.0, 12.0],
            forward: Vec3::new(0.0, -0.4, -1.0).normalize().to_array(),
            up: Vec3::new(0.0, 1.0, -0.4).normalize().to_array(),
            projection: rot_scene::component_scene::TransformProjection::Perspective {
                vertical_fov_degrees: 60.0,
            },
            aspect_ratio: None,
            clip: Some(rot_scene::component_scene::CameraClip {
                near: 0.1,
                far: Some(200.0),
            }),
        };
        let camera = Mat4::perspective_rh(60_f32.to_radians(), 16.0 / 9.0, 0.1, 200.0)
            * Mat4::look_to_rh(
                Vec3::from_array(pose.eye),
                Vec3::from_array(pose.forward),
                Vec3::from_array(pose.up),
            );
        let textures = BTreeMap::new();
        let (mut build, mut wall) = (Vec::new(), Vec::new());
        for step in 0..WARMUP + SAMPLES {
            // The first frames wait for their shaders.
            while harness
                .render
                .renderer
                .write()
                .callback_resources
                .get_mut::<crate::Resources>()
                .is_some_and(|resources| resources.surface_banks.finish_pending())
            {}
            // Every particle moves every frame, as a burst's do.
            let list = (0..count)
                .map(|id| {
                    let turn = id as f32 * 2.399 + step as f32 * 0.01;
                    let out = 6.0 * ((id as f32 + 0.5) / count as f32).sqrt();
                    let mut rock = particle(
                        id,
                        [
                            turn.cos() * out,
                            0.2 + (id % 40) as f32 * 0.1,
                            turn.sin() * out,
                        ],
                        0.12,
                    );
                    rock.rotation = Quat::from_rotation_y(turn).to_array();
                    rock
                })
                .collect();
            let frame = frame(
                &scene,
                particles(vec![("blast", look(primitive, None), list)]),
            );
            let start = Instant::now();
            crate::build_draw_groups::<false>(
                &DrawScene::from_frame(&frame),
                frame.scene(),
                &BTreeMap::new(),
                &textures,
                &[],
                false,
                camera,
                [0.0, 0.0, 1.0, 0.0],
                true,
            );
            let grouped = start.elapsed().as_secs_f64() * 1e3;
            let start = Instant::now();
            harness.draw_from(&frame, &textures, false, ShadingMode::Lit, pose);
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            if step >= WARMUP {
                build.push(grouped);
                wall.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        let metrics = crate::view_metrics(&harness.render, ViewKey::Scene).unwrap();
        let metrics = metrics.lock().unwrap();
        let median = |values: &mut Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values.get(values.len() / 2).copied().unwrap_or(0.0)
        };
        let mut gpu = metrics.gpu_scene_us.clone();
        eprintln!(
            "{count:>6} {name:<8} building draws {:.3} ms, GPU shadows and scene {:.3} ms, frame to \
             idle {:.3} ms, draw calls {}, triangles {}",
            median(&mut build),
            median(&mut gpu) / 1000.0,
            median(&mut wall),
            metrics.draw_calls,
            metrics.color_submitted_indices / 3,
        );
    }
}
