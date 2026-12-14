//! GPU time per render pass through the Game view: the graded-look sample
//! with its sun shadows, plus ambient occlusion, bloom and TAA, under a
//! camera that moves each frame. Every pass the Frame Debugger lists for a
//! frame is timed in the next one, in the same order, inside its span.
use super::{particle_probe::Harness, *};
use profiler::{Gpu, GpuPass, Receipt, Sample};
use rot_scene::{component_scene::ComponentScene, AntiAliasing};

const SIZE: [u32; 2] = [640, 360];

/// The graded-look hall with ambient occlusion, bloom and TAA turned on.
fn scene() -> ComponentScene {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/graded-look/graded.scene.json")
        .canonicalize()
        .expect("the graded-look sample");
    let mut scene = ComponentScene::open(path).expect("open graded.scene.json");
    let post = scene.post_process.get_or_insert_with(Default::default);
    post.ssao.enabled = true;
    post.bloom.enabled = true;
    post.anti_aliasing = AntiAliasing::Taa;
    scene
}

/// Draw one Game view frame, the sample's lens camera moved `x` metres to
/// the side, until it paints and return its profile once the GPU readback
/// has landed.
fn frame(
    harness: &Harness,
    scene: &ComponentScene,
    x: f32,
    debugger: Option<frame_debugger::Request>,
) -> Sample {
    let mut scene = scene.clone();
    let camera = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "camera");
    camera.expect("the lens camera").transform.translation[0] = x;
    let preview = component_preview::project(&scene).expect("project graded-look");
    for _ in 0..8 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let profile = Receipt::default();
        let mut receipt = FrameReceipt::default();
        harness.composite(false, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    lens_effects: true,
                    temporal_aa: true,
                    frame_debugger: debugger.clone(),
                    profiler: Some(profile.clone()),
                    ..Default::default()
                };
                let surface = allocate_viewport(ui, preview.scene(), &[], &mut navigation);
                receipt = preview
                    .render(
                        ui,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut navigation,
                        surface,
                    )
                    .receipt;
            });
        });
        if receipt.is_fresh_painted() {
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            return profile.sample();
        }
    }
    panic!("the Game view never painted a fresh frame");
}

/// The Frame Debugger's passes as the timed groups they belong to, with a
/// group's consecutive passes as one.
fn debugger_groups(request: frame_debugger::Request) -> Vec<GpuPass> {
    let capture = request
        .take()
        .expect("the capture finished")
        .expect("the capture succeeded");
    let mut groups: Vec<GpuPass> = Vec::new();
    for pass in capture
        .events
        .iter()
        .filter_map(|event| GpuPass::of(event.pass))
    {
        if groups.last() != Some(&pass) {
            groups.push(pass);
        }
    }
    groups
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|text| {
            text.split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|_| "unavailable".into())
}

#[test]
#[ignore = "offscreen Vulkan GPU pass times through the Game view: shadows, SSAO, bloom, TAA"]
fn gpu_pass_times_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let info = harness.render.adapter.get_info();
    eprintln!("GPU pass times adapter: {} ({:?})", info.name, info.driver);
    let scene = scene();
    let step = |index: u32| -0.5 + 0.02 * index as f32;
    // TAA needs a history, and the first frames bake the environment.
    for index in 0..6 {
        frame(&harness, &scene, step(index), None);
    }
    let timestamps = harness
        .render
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY);
    if !timestamps {
        let sample = frame(&harness, &scene, step(6), None);
        eprintln!("GPU pass times: this adapter has no timestamp queries");
        assert_eq!(sample.gpu, Gpu::Unsupported);
        assert!(sample.passes.is_empty());
        return;
    }

    // A captured frame is not timed; the next frame, moved the same step,
    // runs the same passes.
    let request = frame_debugger::Request::default();
    let captured = frame(&harness, &scene, step(6), Some(request.clone()));
    assert_eq!(captured.gpu, Gpu::Captured);
    assert!(captured.passes.is_empty());
    let listed = debugger_groups(request);
    let timed = frame(&harness, &scene, step(7), None);
    let Gpu::MeasuredUs(scene_us) = timed.gpu else {
        panic!("the frame after a capture is timed: {:?}", timed.gpu);
    };
    let order: Vec<GpuPass> = timed.passes.iter().map(|(pass, _)| pass).collect();
    let span = timed.passes.span_us.expect("a span over the timed passes");
    let sum: f64 = timed.passes.iter().map(|(_, us)| us).sum();
    eprintln!(
        "GPU pass times (load average {}): span {span:.1} us, sum {sum:.1} us, GPU Scene {scene_us:.1} us",
        load_average()
    );
    for (pass, us) in timed.passes.iter() {
        eprintln!("  {:<18} {us:>9.1} us", pass.label());
    }
    assert_eq!(order, listed, "every listed pass is timed, in its order");
    for pass in [
        GpuPass::Shadows,
        GpuPass::Scene,
        GpuPass::TemporalAa,
        GpuPass::Occlusion,
        GpuPass::Bloom,
    ] {
        assert!(order.contains(&pass), "{} ran and was timed", pass.label());
    }
    for pass in [
        GpuPass::DepthOfField,
        GpuPass::MotionBlur,
        GpuPass::Selection,
    ] {
        assert!(!order.contains(&pass), "{} did not run", pass.label());
    }
    assert!(
        sum <= span * 1.05,
        "the passes fit inside the frame's span: {sum} > {span}"
    );
    // GPU Scene stays from the shadows' start through the scene's end.
    let shadows = timed.passes.get(GpuPass::Shadows).unwrap();
    let color = timed.passes.get(GpuPass::Scene).unwrap();
    assert!(scene_us >= shadows + color - 1.0e-6 && scene_us <= span + 1.0e-6);

    // Frames keep being timed while earlier readbacks are in flight.
    for index in 8..12 {
        let sample = frame(&harness, &scene, step(index), None);
        assert!(matches!(sample.gpu, Gpu::MeasuredUs(_)), "{:?}", sample.gpu);
        let order: Vec<GpuPass> = sample.passes.iter().map(|(pass, _)| pass).collect();
        assert_eq!(order, listed);
    }
}
