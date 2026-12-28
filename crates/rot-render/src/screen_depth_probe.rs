//! A Screen Color Shader that reads `scene_depth` and `scene_position`,
//! drawn through the Game view at one sample, under MSAA, at half render
//! scale, with an orthographic camera and on Legacy SDR.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    quality::{RenderScale, ResolvedQuality},
    AntiAliasing, DisplayProfile, OpaqueMaterial, PostProcess, SceneDrawFrame,
};

const SIZE: [u32; 2] = [160, 96];
const EYE_Z: f32 = 10.0;
const FAR: f32 = 60.0;
/// The near panel's face is 4 m from the camera, the far one's 10 m.
const NEAR_FACE: f32 = 6.0;
const FAR_FACE: f32 = 0.0;

/// Red is the distance over 64 m, as linear light.
const DEPTH_EFFECT: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(scene_depth(uv) / 64.0, 0.0, 0.0);
}";

/// White within 0.3 m of a known point on the far panel's face.
const POSITION_EFFECT: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let p = scene_position(uv);
    let near = select(0.0, 1.0, distance(p, vec3<f32>(3.0, 0.5, 0.0)) < 0.3);
    return vec3<f32>(near, near, clamp(p.z * 0.1 + 0.5, 0.0, 1.0));
}";

/// A panel facing the camera whose front face is at `face` on Z.
fn panel(id: &str, x: f32, face: f32) -> Object {
    let mut panel = Object::cube(id, None);
    panel.transform.translation = [x, 0.0, face - 0.05];
    panel.transform.scale = [2.4, 2.4, 0.1];
    panel.material = Some("plain".into());
    panel
}

/// With `fringe`, chromatic aberration turns on the post effects
/// composite, whose bind group comes before the depth's; it moves only the
/// scene colour, which the depth effect does not draw.
fn scene(display: DisplayProfile, anti_aliasing: AntiAliasing, fringe: bool) -> SceneDrawFrame {
    let mut scene = Scene::empty("screen-depth");
    scene.display = display;
    let mut post = PostProcess {
        anti_aliasing,
        ..Default::default()
    };
    if fringe {
        post.chromatic_aberration.strength = 0.5;
    }
    scene.post_process = Some(post);
    scene.materials.insert(
        "plain".into(),
        OpaqueMaterial {
            response: rot_scene::MaterialResponse::Unlit,
            tint: [0.5; 3],
            ..Default::default()
        },
    );
    scene.objects.push(panel("near", -1.6, NEAR_FACE));
    scene.objects.push(panel("far", 3.0, FAR_FACE));
    SceneDrawFrame::new(scene, None)
}

fn camera(orthographic: bool) -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, EYE_Z],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: if orthographic {
            TransformProjection::Orthographic { vertical_size: 6.0 }
        } else {
            TransformProjection::Perspective {
                vertical_fov_degrees: 40.0,
            }
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(FAR),
        }),
    }
}

struct Drawn {
    pixels: Vec<u8>,
    metrics: Metrics,
}

fn draw(
    harness: &Harness,
    frame: &SceneDrawFrame,
    effect: &PreparedScreenColor,
    orthographic: bool,
    render_scale: f64,
) -> Drawn {
    maintain_assets(&harness.render, &harness.context).unwrap();
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    screen_color: Some(effect.clone()),
                    quality: ResolvedQuality {
                        render_scale: RenderScale::new(render_scale).unwrap(),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(camera(orthographic)));
                receipt = render_viewport_draw_frame(
                    ui,
                    frame,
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
            let metrics = view_metrics(&harness.render, ViewKey::Game)
                .unwrap()
                .lock()
                .unwrap()
                .clone();
            return Drawn { pixels, metrics };
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

fn linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

/// The distance the depth effect drew at a pixel.
fn depth_at(pixels: &[u8], x: u32, y: u32) -> f32 {
    linear(pixel(pixels, x, y)[0]) * 64.0
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn screen_depth_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    let depth = prepare_screen_color(&harness.render, DEPTH_EFFECT).unwrap();
    assert!(depth.uses_depth());
    let hdr = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    // Where each panel and the sky above them are drawn, by column.
    let (near_x, far_x, sky_y, middle_y) = (SIZE[0] / 4, SIZE[0] * 3 / 4, 2, SIZE[1] / 2);
    let mut report = Vec::new();
    for (name, display, anti_aliasing, orthographic, scale, samples, fringe) in [
        ("1x", hdr, AntiAliasing::Off, false, 1.0, 1, false),
        ("4x MSAA", hdr, AntiAliasing::Msaa4x, false, 1.0, 4, false),
        (
            "render scale 0.5",
            hdr,
            AntiAliasing::Off,
            false,
            0.5,
            1,
            false,
        ),
        (
            "4x MSAA at 0.5",
            hdr,
            AntiAliasing::Msaa4x,
            false,
            0.5,
            4,
            false,
        ),
        (
            "orthographic",
            hdr,
            AntiAliasing::Msaa4x,
            true,
            1.0,
            4,
            false,
        ),
        (
            "post effects 1x",
            hdr,
            AntiAliasing::Off,
            false,
            1.0,
            1,
            true,
        ),
        (
            "post effects 4x",
            hdr,
            AntiAliasing::Msaa4x,
            false,
            1.0,
            4,
            true,
        ),
        (
            "Legacy SDR",
            DisplayProfile::LegacySdr,
            AntiAliasing::Off,
            false,
            1.0,
            0,
            false,
        ),
    ] {
        let frame = scene(display, anti_aliasing, fringe);
        let drawn = draw(&harness, &frame, &depth, orthographic, scale);
        if samples > 0 {
            assert_eq!(drawn.metrics.sample_count, samples, "{name}");
        }
        if fringe {
            assert!(
                depth.extras(samples > 1).is_some(),
                "{name}: drawn by the post effects composite with depth"
            );
        }
        if scale < 1.0 {
            assert!(
                drawn.metrics.target_size[0] < SIZE[0] * 3 / 4,
                "{name}: the scene is drawn smaller: {:?}",
                drawn.metrics.target_size
            );
        }
        let (near, far, sky) = (
            depth_at(&drawn.pixels, near_x, middle_y),
            depth_at(&drawn.pixels, far_x, middle_y),
            depth_at(&drawn.pixels, SIZE[0] / 2, sky_y),
        );
        report.push(format!("{name}: near {near:.2} far {far:.2} sky {sky:.1}"));
        let tolerance = 0.25;
        assert!(
            (near - (EYE_Z - NEAR_FACE)).abs() < tolerance,
            "{name}: the near panel reads {near} m"
        );
        assert!(
            (far - (EYE_Z - FAR_FACE)).abs() < tolerance,
            "{name}: the far panel reads {far} m"
        );
        assert!(
            (sky - FAR).abs() < 1.0,
            "{name}: the sky reads the far distance: {sky} m"
        );
        // Every pixel is coloured by depth: nothing else changes red.
        assert!(drawn
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[1] == 0));
    }

    // scene_position: a white spot around a known world point, centred
    // where the camera projects it, on a face that reads z 0.
    let frame = scene(hdr, AntiAliasing::Msaa4x, false);
    let position = prepare_screen_color(&harness.render, POSITION_EFFECT).unwrap();
    let drawn = draw(&harness, &frame, &position, false, 1.0);
    let lit: Vec<(u32, u32)> = (0..SIZE[1])
        .flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&drawn.pixels, x, y)[0] > 200)
        .collect();
    assert!(lit.len() > 4, "the spot is drawn: {} pixels", lit.len());
    let centre = lit.iter().fold([0.0_f32; 2], |sum, &(x, y)| {
        [sum[0] + x as f32 + 0.5, sum[1] + y as f32 + 0.5]
    });
    let centre = centre.map(|sum| sum / lit.len() as f32);
    let aspect = SIZE[0] as f32 / SIZE[1] as f32;
    let projection = Mat4::perspective_rh(40_f32.to_radians(), aspect, 0.1, FAR);
    let view = Mat4::look_to_rh(Vec3::new(0.0, 0.0, EYE_Z), Vec3::NEG_Z, Vec3::Y);
    let clip = projection * view * glam::Vec4::new(3.0, 0.5, 0.0, 1.0);
    let expected = [
        (clip.x / clip.w * 0.5 + 0.5) * SIZE[0] as f32,
        (0.5 - clip.y / clip.w * 0.5) * SIZE[1] as f32,
    ];
    assert!(
        (centre[0] - expected[0]).abs() < 1.5 && (centre[1] - expected[1]).abs() < 1.5,
        "the spot is at {centre:?}, the point projects to {expected:?}"
    );
    let face_z = linear(pixel(&drawn.pixels, far_x, middle_y)[2]) * 10.0 - 5.0;
    assert!(face_z.abs() < 0.15, "the far face reads z {face_z}");
    // Only an effect that reads depth binds it: one that does not, and no
    // effect, leave the view as it was.
    let bound = || {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        resources.views[ViewKey::Game.index()]
            .as_ref()
            .is_some_and(|view| view.screen_depth.is_some())
    };
    assert!(bound(), "the position effect binds depth");
    let plain = prepare_screen_color(
        &harness.render,
        "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return scene_color(uv).bgr; }",
    )
    .unwrap();
    assert!(!plain.uses_depth());
    draw(&harness, &frame, &plain, false, 1.0);
    assert!(!bound(), "an effect that reads no depth binds none");
    eprintln!(
        "GPU probe: screen depth: {}; position spot at {centre:?} for {expected:?}, face z {face_z:.3}",
        report.join("; ")
    );
}

/// Frame time at 1920x1080 in the Game view with no Screen Color Shader,
/// with one that reads only `scene_color` and with one that reads depth
/// five times, at one sample and at 4x MSAA. Each frame is waited on, so a
/// figure is the CPU's encode plus the GPU's work. Prints each case's
/// median and range; asserts nothing about the times. Run it on the Intel
/// adapter:
/// `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json cargo test -p rot-render --lib screen_depth_cost_timing -- --ignored --nocapture`.
#[test]
#[ignore = "frame timing of a depth-reading Screen Color Shader at 1080p"]
fn screen_depth_cost_timing() {
    let size = [1920, 1080];
    let harness = Harness::new(size, 4);
    let info = harness.render.adapter.get_info();
    eprintln!(
        "screen depth cost adapter: {} ({:?}), {} build",
        info.name,
        info.driver,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    let colour = prepare_screen_color(
        &harness.render,
        "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return scene_color(uv).bgr; }",
    )
    .unwrap();
    let depth = prepare_screen_color(
        &harness.render,
        "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let s = vec2<f32>(0.002, 0.0);
    let t = vec2<f32>(0.0, 0.003);
    let d = scene_depth(uv);
    let jump = abs(scene_depth(uv - s) - d) + abs(scene_depth(uv + s) - d)
        + abs(scene_depth(uv - t) - d) + abs(scene_depth(uv + t) - d);
    return mix(rgb, vec3<f32>(0.6, 0.7, 0.8), clamp(d / 60.0 + jump, 0.0, 1.0));
}",
    )
    .unwrap();
    assert!(depth.uses_depth() && !colour.uses_depth());
    let hdr = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    let cases: Vec<(&str, AntiAliasing, Option<&PreparedScreenColor>)> = vec![
        ("1x none", AntiAliasing::Off, None),
        ("1x scene_color", AntiAliasing::Off, Some(&colour)),
        ("1x depth", AntiAliasing::Off, Some(&depth)),
        ("4x none", AntiAliasing::Msaa4x, None),
        ("4x scene_color", AntiAliasing::Msaa4x, Some(&colour)),
        ("4x depth", AntiAliasing::Msaa4x, Some(&depth)),
    ];
    let (runs, frames) = (5, 30);
    let mut results: Vec<Vec<f64>> = vec![Vec::new(); cases.len()];
    // Interleave the cases so a change in the machine's load reaches each.
    for _ in 0..runs {
        for (index, (_, anti_aliasing, effect)) in cases.iter().enumerate() {
            let frame = scene(hdr, *anti_aliasing, false);
            let draw_once = || {
                let mut receipt = FrameReceipt::default();
                let started = std::time::Instant::now();
                harness.composite(false, |ui| {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        let mut navigation = NavigationOptions {
                            view_key: ViewKey::Game,
                            show_controls: false,
                            player_view: true,
                            screen_color: effect.cloned(),
                            ..Default::default()
                        };
                        let mut surface =
                            allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                        surface.set_transform_camera(Some(camera(false)));
                        receipt = render_viewport_draw_frame(
                            ui,
                            &frame,
                            &[],
                            &BTreeMap::new(),
                            &BTreeMap::new(),
                            &mut navigation,
                            surface,
                        )
                        .receipt;
                    });
                });
                harness
                    .render
                    .device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .unwrap();
                (
                    receipt.is_fresh_painted(),
                    started.elapsed().as_secs_f64() * 1e6,
                )
            };
            // Until the view paints fresh images with this case's pipelines.
            let mut settled = 0;
            for _ in 0..200 {
                maintain_assets(&harness.render, &harness.context).unwrap();
                if draw_once().0 {
                    settled += 1;
                    if settled == 3 {
                        break;
                    }
                }
            }
            assert_eq!(settled, 3, "the Game view settled");
            let mut times: Vec<f64> = (0..frames)
                .filter_map(|_| {
                    let (fresh, us) = draw_once();
                    fresh.then_some(us)
                })
                .collect();
            times.sort_by(f64::total_cmp);
            if let Some(median) = times.get(times.len() / 2) {
                results[index].push(*median);
            }
        }
    }
    eprintln!(
        "screen depth cost, frame time at 1920x1080, median of {frames} frames per run, {runs} runs (load average {}):",
        super::decal_sample_probe::load_average()
    );
    for ((name, _, _), medians) in cases.iter().zip(&mut results) {
        medians.sort_by(f64::total_cmp);
        let middle = medians.get(medians.len() / 2).copied().unwrap_or(f64::NAN);
        eprintln!(
            "  {name:<16} median {middle:>9.1} us, runs {:.1}..{:.1} us",
            medians.first().copied().unwrap_or(f64::NAN),
            medians.last().copied().unwrap_or(f64::NAN)
        );
    }
}
