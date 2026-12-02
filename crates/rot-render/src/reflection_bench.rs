//! Same viewport, camera and instances with zero or eight local reflection probes.
use super::{particle_probe::Harness, reflection_probe_tests, *};
use rot_scene::{AntiAliasing, DisplayProfile, PostProcess, Primitive, SceneDrawFrame, Sky};

const SIZE: [u32; 2] = [1920, 1080];
const COUNT: usize = 256;
const WARMUP: usize = 60;
const SAMPLES: usize = 300;

fn scene() -> Scene {
    let mut scene = Scene::empty("local-reflection-benchmark");
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    scene.sky = Some(Sky {
        zenith: [0.3, 0.45, 0.7],
        horizon: [0.4, 0.45, 0.5],
        ground: [0.22, 0.20, 0.18],
        intensity: 1.0,
        show_backdrop: true,
    });
    scene
        .materials
        .insert("chrome".into(), reflection_probe_tests::metal());
    let side = COUNT.isqrt();
    let center = (side - 1) as f32 / 2.0;
    for index in 0..COUNT {
        let mut object =
            Object::procedural(format!("surface-{index}"), None, Some(Primitive::Plane));
        let x = (index % side) as f32 - center;
        let z = (index / side) as f32 - center;
        object.transform.translation = [x * 1.7, 0.0, z];
        object.transform.scale = [0.15, 1.0, 0.08];
        object.color = [1.0; 4];
        object.material = Some("chrome".into());
        scene.objects.push(object);
    }
    scene
}

fn p95_us(times: &[f64]) -> f64 {
    assert_eq!(times.len(), SAMPLES);
    let mut values = times.to_vec();
    values.sort_by(f64::total_cmp);
    values[(SAMPLES * 95).div_ceil(100) - 1]
}

#[test]
#[ignore = "release benchmark: 256 visible PBR surfaces, 1080p offscreen Vulkan"]
fn bench_local_reflections_256_instances() {
    let harness = Harness::new(SIZE, 1);
    let metrics = view_metrics(&harness.render, ViewKey::Scene).unwrap();
    assert!(metrics.lock().unwrap().timestamp_enabled);
    let adapter = harness.render.adapter.get_info();
    assert_eq!(adapter.backend, wgpu::Backend::Vulkan);
    let camera = reflection_probe_tests::camera(16.4);
    let textures = BTreeMap::from([
        (
            "warm".into(),
            reflection_probe_tests::panorama([0.85, 0.22, 0.06]),
        ),
        (
            "cool".into(),
            reflection_probe_tests::panorama([0.08, 0.38, 0.81]),
        ),
    ]);
    let zero = scene();
    let mut eight = zero.clone();
    for i in 0..8 {
        let asset = if i % 2 == 0 { "warm" } else { "cool" };
        let center = [
            i as f32 * 3.5 - 12.25,
            0.0,
            if i % 2 == 0 { -3.0 } else { 3.0 },
        ];
        let mut probe = reflection_probe_tests::probe(&format!("local-{i}"), asset, center);
        probe.probe.radius = 15.0;
        probe.probe.blend_distance = 7.0;
        eight.reflection_probes.push(probe);
    }
    let draw = |frame: &SceneDrawFrame| {
        harness.draw_from(frame, &textures, false, ShadingMode::Lit, camera);
    };
    let frames = [zero, eight.clone()].map(|scene| {
        let poses = scene.validate_with_poses().unwrap();
        let hierarchy = Arc::new(rot_scene::HierarchyDraw::resolved(&scene, &poses, None));
        SceneDrawFrame::new(scene, Some(hierarchy))
    });

    draw(&frames[0]); // Warm shared renderer, global sky and target first.
    assert_eq!(reflection_probe_tests::local_pipeline_variants(&harness), 0);
    let started = Instant::now();
    draw(&frames[1]);
    let cold = started.elapsed();
    let started = Instant::now();
    draw(&frames[1]);
    let warm = started.elapsed();
    let cube_bytes = metrics.lock().unwrap().reflection_cube_bytes;
    assert_eq!(reflection_probe_tests::local_pipeline_variants(&harness), 1);
    assert!(cube_bytes > 0 && cube_bytes <= 9 * 1024 * 1024);
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 2);
    eprintln!(
        "{:?} {} ({}) · 1080p HDR 1× · two local maps · cube allocation {cube_bytes} bytes · cold frame incl. both prefilters {:.3} ms, first retained frame {:.3} ms",
        adapter.backend, adapter.name, adapter.driver_info, cold.as_secs_f64() * 1e3, warm.as_secs_f64() * 1e3,
    );

    let names = ["zero", "eight"];
    let mut cpu = [[0.0; 3]; 2];
    let mut gpu = [[0.0; 3]; 2];
    for (trial, first) in [0, 1, 0].into_iter().enumerate() {
        for case in [first, 1 - first] {
            for _ in 0..WARMUP {
                draw(&frames[case]);
            }
            let (cpu_start, gpu_start) = {
                let m = metrics.lock().unwrap();
                (m.cpu_prepare_us.len(), m.gpu_color_us.len())
            };
            for _ in 0..SAMPLES {
                draw(&frames[case]);
            }
            let m = metrics.lock().unwrap();
            assert_eq!(m.display_status, DisplayStatus::SurfaceHdr);
            assert_eq!(m.target_size, SIZE);
            assert_eq!(m.sample_count, 1);
            assert_eq!(m.color_submitted_instances, COUNT);
            assert_eq!(m.color_submitted_indices, COUNT as u64 * 6);
            assert_eq!(m.draw_calls, 1, "local reflections preserve instancing");
            assert_eq!(m.reflection_unavailable, 0);
            assert_eq!(m.reflection_bakes, 2, "two content maps filter only once");
            assert_eq!(m.last_frame_instance_upload_bytes, 0);
            cpu[case][trial] = p95_us(&m.cpu_prepare_us[cpu_start..]);
            gpu[case][trial] = p95_us(&m.gpu_color_us[gpu_start..]);
            eprintln!(
                "Pair {} {}: CPU {:.2} µs, GPU {:.2} µs",
                trial + 1,
                names[case],
                cpu[case][trial],
                gpu[case][trial]
            );
        }
    }
    for (name, mut cases) in [("CPU preparation", cpu), ("GPU surface", gpu)] {
        for values in &mut cases {
            values.sort_by(f64::total_cmp);
        }
        let [zero, eight] = cases.map(|case| case[1]);
        eprintln!(
            "{name} median run p95: zero {zero:.2} µs, eight {eight:.2} µs, delta {:+.2} µs",
            eight - zero
        );
    }
    eight.objects[0].transform.translation[0] += 0.125;
    eight.reflection_probes[0].center[0] += 1.0;
    eight.reflection_probes[0].probe.yaw_degrees = 90.0;
    draw(&SceneDrawFrame::new(eight, None));
    assert_eq!(metrics.lock().unwrap().reflection_bakes, 2);
    assert_eq!(metrics.lock().unwrap().draw_calls, 1);
    let local_variants = reflection_probe_tests::local_pipeline_variants(&harness);
    assert_eq!(
        local_variants, 1,
        "moving a probe or surface warms no new variant"
    );
    eprintln!("Local surface variants: zero on initial zero-probe frame, {local_variants} warmed with probes, unchanged on movement");
}
