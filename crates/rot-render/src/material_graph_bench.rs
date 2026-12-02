//! Release comparison through the shared viewport's offscreen scene pass.
use super::{material_shader_probe::belt_materials, particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    AntiAliasing, DisplayProfile, HierarchyDraw, OpaqueMaterial, PostProcess, Primitive,
    SceneDrawFrame,
};

const SIZE: [u32; 2] = [1920, 1080];
const COUNT: usize = 256;
const WARMUP: usize = 60;
const SAMPLES: usize = 300;

fn belt_frame(material: OpaqueMaterial) -> SceneDrawFrame {
    let mut scene = Scene::empty("material-graph-benchmark");
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    let mut reverse = material.clone();
    reverse
        .shader_parameters
        .insert("speed".into(), [-1.0, 0.0, 0.0, 0.0]);
    scene.materials = [("forward".into(), material), ("reverse".into(), reverse)].into();
    let side = COUNT.isqrt();
    let center = (side - 1) as f32 / 2.0;
    for index in 0..COUNT {
        let mut belt = Object::procedural(format!("belt-{index}"), None, Some(Primitive::Plane));
        let x = (index % side) as f32 - center;
        let z = (index / side) as f32 - center;
        belt.transform.translation = [x * 1.7, 0.0, z];
        belt.transform.scale = [0.15, 1.0, 0.08];
        belt.color = [1.0; 4];
        belt.material = Some(
            if index.is_multiple_of(2) {
                "forward"
            } else {
                "reverse"
            }
            .into(),
        );
        scene.objects.push(belt);
    }
    let poses = scene.validate_with_poses().unwrap();
    let hierarchy = Arc::new(HierarchyDraw::resolved(&scene, &poses, None));
    SceneDrawFrame::new(scene, Some(hierarchy))
}

fn surface_bank(harness: &Harness, source: &str) -> ScenePipelines {
    harness
        .render
        .renderer
        .read()
        .callback_resources
        .get::<Resources>()
        .unwrap()
        .surface_banks
        .get(1, source)
        .expect("a compiled 1× HDR pipeline for the surface")
        .clone()
}

fn settle_compilation(harness: &Harness) -> bool {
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

fn p95_us(samples: &[f64]) -> f64 {
    assert_eq!(samples.len(), SAMPLES);
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(SAMPLES * 95).div_ceil(100) - 1]
}

#[test]
#[ignore = "release benchmark: matched 256-belt Surface HDR scenes on a quiet Vulkan GPU"]
fn bench_material_graph_256_belts() {
    let harness = Harness::new(SIZE, 1);
    let metrics = view_metrics(&harness.render, ViewKey::Scene).unwrap();
    assert!(metrics.lock().unwrap().timestamp_enabled);
    let adapter = harness.render.adapter.get_info();
    assert_eq!(adapter.backend, wgpu::Backend::Vulkan);
    let camera = TransformCameraPose {
        eye: [0.0, 8.0, 0.0],
        forward: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, -1.0],
        projection: TransformProjection::Orthographic {
            vertical_size: 16.4,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(50.0),
        }),
    };
    let no_textures = BTreeMap::new();
    let draw = |frame: &mut SceneDrawFrame, tick: usize| {
        frame.set_shader_time(tick as f32 / 60.0);
        harness.draw_from(frame, &no_textures, false, ShadingMode::Lit, camera);
    };

    let materials = belt_materials();
    assert!(materials[0].material_graph.is_some() && materials[1].material_graph.is_none());
    assert_eq!(
        material_shader::parameter_bits(&materials[0]),
        material_shader::parameter_bits(&materials[1]),
    );
    let sources = materials
        .each_ref()
        .map(|material| material.surface_shader.clone().unwrap());
    assert_ne!(sources[0], sources[1], "use independently authored WGSL");
    let mut frames = materials
        .each_ref()
        .map(|material| belt_frame(material.clone()));
    for frame in &mut frames {
        draw(frame, 0);
    }
    settle_compilation(&harness);
    let banks = sources
        .each_ref()
        .map(|source| surface_bank(&harness, source));
    let built_variants = banks.each_ref().map(|bank| bank.built_variant_count());

    eprintln!(
        "{:?} {} ({}) · {}×{} · Surface HDR 1× MSAA · {COUNT} belts · {SAMPLES} frames after {WARMUP} warmups per trial",
        adapter.backend, adapter.name, adapter.driver_info, SIZE[0], SIZE[1],
    );
    let names = ["Graph", "WGSL"];
    let mut cpu = [[0.0; 3]; 2];
    let mut gpu = [[0.0; 3]; 2];
    for (trial, first) in [0, 1, 0].into_iter().enumerate() {
        for case in [first, 1 - first] {
            let frame = &mut frames[case];
            for tick in 0..WARMUP {
                draw(frame, tick);
            }
            let (cpu_start, gpu_start) = {
                let m = metrics.lock().unwrap();
                (m.cpu_prepare_us.len(), m.gpu_scene_us.len())
            };
            for tick in WARMUP..WARMUP + SAMPLES {
                draw(frame, tick);
            }
            let m = metrics.lock().unwrap();
            assert_eq!(m.display_status, DisplayStatus::SurfaceHdr);
            assert_eq!(m.target_size, SIZE);
            assert_eq!(m.sample_count, 1);
            assert_eq!(m.culled_objects, 0);
            assert_eq!(m.color_submitted_instances, COUNT);
            assert_eq!(m.color_submitted_indices, COUNT as u64 * 6);
            assert_eq!(m.draw_calls, 2, "one group per speed uniform");
            assert_eq!(m.shadow_passes, 0);
            cpu[case][trial] = p95_us(&m.cpu_prepare_us[cpu_start..]);
            gpu[case][trial] = p95_us(&m.gpu_scene_us[gpu_start..]);
            eprintln!(
                "Pair {} {}: p95 CPU {:.2} µs, p95 GPU {:.2} µs",
                trial + 1,
                names[case],
                cpu[case][trial],
                gpu[case][trial],
            );
        }
    }
    for (label, mut runs) in [("CPU prepare", cpu), ("GPU color pass", gpu)] {
        let paired_delta =
            std::array::from_fn::<_, 3, _>(|i| 100.0 * (runs[0][i] / runs[1][i] - 1.0));
        for samples in &mut runs {
            samples.sort_by(f64::total_cmp);
        }
        let [graph, wgsl] = runs.map(|samples| samples[1]);
        let delta = 100.0 * (graph / wgsl - 1.0);
        eprintln!(
            "{label} median run p95: Graph {graph:.2} µs, WGSL {wgsl:.2} µs ({delta:+.2}%; paired deltas {paired_delta:+.2?}%)"
        );
    }
    assert!(!settle_compilation(&harness));
    for case in 0..2 {
        let bank = surface_bank(&harness, &sources[case]);
        assert!(bank.same(&banks[case]));
        assert_eq!(bank.built_variant_count(), built_variants[case]);
    }

    let [mut edited, _] = materials;
    let mut layout = edited.material_graph.as_ref().unwrap().authored().clone();
    layout.nodes[0].position[0] += 50.0;
    edited.set_material_graph(layout).unwrap();
    assert_eq!(edited.surface_shader.as_ref(), Some(&sources[0]));
    draw(&mut belt_frame(edited.clone()), 0);
    assert!(
        !settle_compilation(&harness),
        "moving a node starts no compile"
    );
    let before = material_shader::parameter_bits(&edited);
    edited
        .shader_parameters
        .insert("speed".into(), [0.75, 0.0, 0.0, 0.0]);
    assert_ne!(material_shader::parameter_bits(&edited), before);
    draw(&mut belt_frame(edited), 0);
    assert!(
        !settle_compilation(&harness),
        "editing speed starts no compile"
    );
    let bank = surface_bank(&harness, &sources[0]);
    assert!(bank.same(&banks[0]));
    assert_eq!(bank.built_variant_count(), built_variants[0]);
    eprintln!("Warmed layout-only and speed edits each compiled zero new pipeline variants");
}
