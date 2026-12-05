//! Render scale through the Game entry point, the scene pass and the composite.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    quality::{RenderScale, ResolvedQuality},
    Ambient, BloomSettings, DisplayProfile, Lighting, OpaqueMaterial, PostProcess, Primitive,
    SceneDrawFrame, SsaoSettings,
};

const SIZE: [u32; 2] = [193, 97];
/// Large enough that depth of field blurs by whole texels at half scale.
const LENS_SIZE: [u32; 2] = [640, 360];
/// A Game UI label drawn over the scene, as Game UI and the HUD are.
const LABEL: egui::Rect = egui::Rect {
    min: egui::pos2(12.0, 10.0),
    max: egui::pos2(92.0, 34.0),
};

fn scene(post: Option<PostProcess>) -> Scene {
    let mut scene = Scene::empty("render-scale");
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [1.0; 3],
            intensity: 1.0,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = post;
    for (id, tint) in [("red", [0.9, 0.1, 0.1]), ("white", [0.9, 0.9, 0.9])] {
        scene.materials.insert(
            id.into(),
            OpaqueMaterial {
                tint,
                emission_color: tint,
                emission_intensity: 1.5,
                ..Default::default()
            },
        );
    }
    // Thin rotated bars: their edges move when the scene is drawn smaller.
    for (index, angle) in [0.3_f32, 0.9, 1.4].into_iter().enumerate() {
        let mut bar = Object::cube(format!("bar-{index}"), None);
        bar.transform.translation = [index as f32 * 1.2 - 1.2, 0.0, 0.0];
        bar.transform.rotation = [0.0, 0.0, angle];
        bar.transform.scale = [0.08, 2.6, 0.08];
        bar.material = Some("white".into());
        scene.objects.push(bar);
    }
    let mut ball = Object::procedural("ball", None, Some(Primitive::Sphere));
    ball.transform.translation = [1.6, 0.3, -0.5];
    ball.material = Some("red".into());
    scene.objects.push(ball);
    scene
}

fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Orthographic { vertical_size: 3.0 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

struct Drawn {
    pixels: Vec<u8>,
    metrics: Metrics,
}

/// Draw the Game view until its scene image is painted, then paint a
/// label over it the way the host paints Game UI after the scene.
fn draw(harness: &Harness, frame: &SceneDrawFrame, quality: Option<ResolvedQuality>) -> Drawn {
    maintain_assets(&harness.render, &harness.context).unwrap();
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    ..Default::default()
                };
                if let Some(quality) = quality {
                    navigation.quality = quality;
                }
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(camera()));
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
                let painter = ui.painter();
                painter.rect_filled(LABEL, 3.0, egui::Color32::from_rgb(24, 26, 30));
                painter.text(
                    LABEL.center(),
                    egui::Align2::CENTER_CENTER,
                    "Score 120",
                    egui::FontId::proportional(13.0),
                    egui::Color32::WHITE,
                );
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

fn scale(value: f64) -> Option<ResolvedQuality> {
    Some(ResolvedQuality {
        render_scale: RenderScale::new(value).unwrap(),
        ..Default::default()
    })
}

fn in_label(index: usize) -> bool {
    let (x, y) = (
        (index as u32 % SIZE[0]) as f32,
        (index as u32 / SIZE[0]) as f32,
    );
    LABEL.contains(egui::pos2(x + 0.5, y + 0.5))
}

/// The pixels inside the label and outside it.
fn split(pixels: &[u8]) -> (Vec<[u8; 4]>, Vec<[u8; 4]>) {
    let (mut label, mut scene) = (Vec::new(), Vec::new());
    for (index, &pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if in_label(index) {
            label.push(pixel);
        } else {
            scene.push(pixel);
        }
    }
    (label, scene)
}

/// Write the image as a PPM when `ROT_RENDER_SCALE_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    dump_sized(name, pixels, SIZE);
}

fn dump_sized(name: &str, pixels: &[u8], size: [u32; 2]) {
    let Some(folder) = std::env::var_os("ROT_RENDER_SCALE_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", size[0], size[1]).into_bytes();
    bytes.extend(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]),
    );
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

/// The summed brightness steps between neighbouring scene pixels: lower is
/// blurrier. The label rows are left out.
fn edges(pixels: &[u8], size: [u32; 2]) -> f64 {
    let luma = |x: u32, y: u32| {
        let at = ((y * size[0] + x) * 4) as usize;
        f64::from(pixels[at]) * 0.3
            + f64::from(pixels[at + 1]) * 0.6
            + f64::from(pixels[at + 2]) * 0.1
    };
    let mut total = 0.0;
    for y in (LABEL.max.y as u32 + 1)..size[1] - 1 {
        for x in 0..size[0] - 1 {
            total += (luma(x + 1, y) - luma(x, y)).abs() + (luma(x, y + 1) - luma(x, y)).abs();
        }
    }
    total
}

fn mean(pixels: &[[u8; 4]]) -> [f64; 3] {
    let mut sum = [0_i64; 3];
    for pixel in pixels {
        for channel in 0..3 {
            sum[channel] += i64::from(pixel[channel]);
        }
    }
    sum.map(|total| total as f64 / pixels.len().max(1) as f64)
}

#[test]
#[ignore = "offscreen Vulkan render scale through the Game view and composite"]
fn render_scale_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    let frame = SceneDrawFrame::new(scene(None), None);
    let unset = draw(&harness, &frame, None);
    let full = draw(&harness, &frame, scale(1.0));
    let half = draw(&harness, &frame, scale(0.5));
    let back = draw(&harness, &frame, scale(1.0));
    dump("scale-1.0", &full.pixels);
    dump("scale-0.5", &half.pixels);

    // At 1.0 the frame is the frame without a quality: every byte, the
    // same passes, the same single target and no new allocation.
    assert!(unset.pixels == full.pixels, "1.0 changed the image");
    assert_eq!(full.metrics.target_size, unset.metrics.target_size);
    assert_eq!(full.metrics.target_size, SIZE);
    assert_eq!(full.metrics.target_bytes, unset.metrics.target_bytes);
    assert_eq!(full.metrics.scene_passes, unset.metrics.scene_passes);
    assert_eq!(full.metrics.sample_count, unset.metrics.sample_count);
    assert_eq!(full.metrics.draw_calls, unset.metrics.draw_calls);
    assert_eq!(
        full.metrics.target_allocations,
        unset.metrics.target_allocations
    );

    // At 0.5 the scene renders into a quarter of the pixels with the same
    // passes and draws, replacing the target rather than adding one.
    assert_eq!(half.metrics.target_size, [97, 49]);
    assert_eq!(half.metrics.target_requested_size, SIZE);
    assert!(!half.metrics.target_resolution_limited);
    assert_eq!(half.metrics.scene_passes, full.metrics.scene_passes);
    assert_eq!(half.metrics.draw_calls, full.metrics.draw_calls);
    assert_eq!(half.metrics.sample_count, full.metrics.sample_count);
    assert_eq!(
        half.metrics.target_allocations,
        full.metrics.target_allocations + 1
    );
    let (full_label, full_scene) = split(&full.pixels);
    let (half_label, half_scene) = split(&half.pixels);
    assert!(
        full_label == half_label,
        "the label must stay at full resolution"
    );
    let changed = full_scene
        .iter()
        .zip(&half_scene)
        .filter(|(a, b)| {
            (0..3).any(|channel| (i32::from(a[channel]) - i32::from(b[channel])).abs() > 8)
        })
        .count();
    assert!(changed > 50, "only {changed} scene pixels changed at 0.5");
    // Upscaled, not shifted or darkened: the average colour moves only as
    // much as the thin bars widen under the bilinear filter.
    let (a, b) = (mean(&full_scene), mean(&half_scene));
    assert!(
        (0..3).all(|channel| (a[channel] - b[channel]).abs() < 8.0),
        "{a:?} {b:?}"
    );
    // Back at 1.0 the image is the full-scale image again.
    assert!(
        back.pixels == full.pixels,
        "returning to 1.0 kept the old image"
    );

    // Screen-space effects read the smaller depth and colour together.
    let post = PostProcess {
        ssao: SsaoSettings {
            enabled: true,
            ..Default::default()
        },
        bloom: BloomSettings {
            enabled: true,
            ..Default::default()
        },
        ..PostProcess::cinematic()
    };
    let frame = SceneDrawFrame::new(scene(Some(post.clone())), None);
    let post_full = draw(&harness, &frame, scale(1.0));
    let post_half = draw(&harness, &frame, scale(0.5));
    dump("post-1.0", &post_full.pixels);
    dump("post-0.5", &post_half.pixels);
    assert_eq!(post_half.metrics.target_size, [97, 49]);
    let (a, b) = (
        mean(&split(&post_full.pixels).1),
        mean(&split(&post_half.pixels).1),
    );
    assert!(
        (0..3).all(|channel| (a[channel] - b[channel]).abs() < 6.0),
        "post at 0.5 {b:?} against 1.0 {a:?}"
    );

    // Depth of field (focused far behind everything, so the whole view is
    // blurred), auto exposure and FXAA read the smaller colour and depth.
    let sharp = PostProcess {
        anti_aliasing: rot_scene::AntiAliasing::Fxaa,
        ..post.clone()
    };
    let lens = PostProcess {
        anti_aliasing: rot_scene::AntiAliasing::Fxaa,
        depth_of_field: rot_scene::DepthOfFieldSettings {
            enabled: true,
            focus_distance: 40.0,
            focus_range: 0.5,
            blur: 1.0,
        },
        auto_exposure: rot_scene::AutoExposureSettings {
            enabled: true,
            ..Default::default()
        },
        ..post
    };
    let lens_harness = Harness::new(LENS_SIZE, 4);
    let frame = SceneDrawFrame::new(scene(Some(lens)), None);
    let lens_full = draw(&lens_harness, &frame, scale(1.0));
    let lens_half = draw(&lens_harness, &frame, scale(0.5));
    dump_sized("lens-1.0", &lens_full.pixels, LENS_SIZE);
    dump_sized("lens-0.5", &lens_half.pixels, LENS_SIZE);
    assert_eq!(lens_half.metrics.target_size, [320, 180]);
    assert_eq!(lens_half.metrics.sample_count, 1, "FXAA draws one sample");
    // Thin bars widen by up to one target texel at half scale and bloom
    // spreads from them, so the mean moves more here than for the scene.
    let all = |pixels: &[u8]| mean(pixels.as_chunks::<4>().0);
    let (lens_a, lens_b) = (all(&lens_full.pixels), all(&lens_half.pixels));
    assert!(
        (0..3).all(|channel| (lens_a[channel] - lens_b[channel]).abs() < 14.0),
        "lens at 0.5 {lens_b:?} against 1.0 {lens_a:?}"
    );
    // The blur is a fraction of the view's height, so it softens the view
    // about as much at either scale.
    let sharp_full = draw(
        &lens_harness,
        &SceneDrawFrame::new(scene(Some(sharp)), None),
        scale(1.0),
    );
    let (edges_sharp, edges_full, edges_half) = (
        edges(&sharp_full.pixels, LENS_SIZE),
        edges(&lens_full.pixels, LENS_SIZE),
        edges(&lens_half.pixels, LENS_SIZE),
    );
    assert!(
        edges_full < edges_sharp * 0.85,
        "depth of field did not blur: {edges_full} against {edges_sharp}"
    );
    assert!(
        edges_half < edges_sharp * 0.85 && (0.5..2.0).contains(&(edges_half / edges_full)),
        "depth of field at 0.5: {edges_half} against {edges_full}"
    );

    // Quality levels: High draws as before levels; Low lowers the scale
    // and the anti-aliasing of the same view, without a restart.
    use rot_scene::quality::{PlayerQuality, QualityChoice, QualitySettings};
    let project = QualitySettings::default();
    let level = |level| {
        Some(project.resolve(QualityChoice {
            level,
            render_scale: None,
        }))
    };
    let frame = SceneDrawFrame::new(scene(None), None);
    let high = draw(&harness, &frame, level(PlayerQuality::High));
    let low = draw(&harness, &frame, level(PlayerQuality::Low));
    let medium = draw(&harness, &frame, level(PlayerQuality::Medium));
    let high_again = draw(&harness, &frame, level(PlayerQuality::High));
    dump("level-low", &low.pixels);
    assert!(high.pixels == full.pixels, "High changed the image");
    assert_eq!(high.metrics.sample_count, full.metrics.sample_count);
    assert_eq!(high.metrics.target_bytes, full.metrics.target_bytes);
    assert_eq!(low.metrics.target_size, [135, 68]);
    assert_eq!(low.metrics.sample_count, 1);
    assert_eq!(medium.metrics.target_size, [164, 82]);
    assert_eq!(
        medium.metrics.sample_count,
        2.min(full.metrics.sample_count)
    );
    assert!(high_again.pixels == full.pixels, "back to High kept Low");
    assert!(split(&low.pixels).0 == full_label, "Low changed the label");

    // Scene pixels shaded at each scale for the probe's 193x97 view.
    let counts: Vec<String> = [0.5, 0.6, 0.7, 0.75, 0.85, 1.0]
        .into_iter()
        .map(|value| {
            let size = draw(&harness, &frame, scale(value)).metrics.target_size;
            format!("{value}={}x{}={}", size[0], size[1], size[0] * size[1])
        })
        .collect();
    eprintln!(
        "GPU probe: render_scale levels (High samples={} target={:?}; Medium samples={} \
         target={:?}; Low samples={} target={:?}; shaded by scale {})",
        high.metrics.sample_count,
        high.metrics.target_size,
        medium.metrics.sample_count,
        medium.metrics.target_size,
        low.metrics.sample_count,
        low.metrics.target_size,
        counts.join(", "),
    );

    let pixel = |drawn: &Drawn, x: u32, y: u32| {
        let at = ((y * SIZE[0] + x) * 4) as usize;
        [drawn.pixels[at], drawn.pixels[at + 1], drawn.pixels[at + 2]]
    };
    let shaded = |drawn: &Drawn| drawn.metrics.target_size[0] * drawn.metrics.target_size[1];
    eprintln!(
        "GPU probe: render_scale_gpu_probe passed (scene pixels shaded 1.0={} 0.5={}; \
         scene pixels changed at 0.5={changed} of {}; label pixels identical={}; \
         pixel (96, 60) 1.0={:?} 0.5={:?}; label (20, 22) 1.0={:?} 0.5={:?}; \
         scene passes={}; samples={}; post mean 1.0={a:.1?} 0.5={b:.1?}; \
         depth of field, auto exposure and FXAA mean 1.0={lens_a:.1?} 0.5={lens_b:.1?}; \
         edge sum sharp={edges_sharp:.0} blurred 1.0={edges_full:.0} 0.5={edges_half:.0})",
        shaded(&full),
        shaded(&half),
        full_scene.len(),
        full_label.len(),
        pixel(&full, 96, 60),
        pixel(&half, 96, 60),
        pixel(&full, 20, 22),
        pixel(&half, 20, 22),
        full.metrics.scene_passes,
        full.metrics.sample_count,
    );
}

/// The centre of the red pixels, or `None` without enough of them.
fn red_centre(pixels: &[u8]) -> Option<[f64; 2]> {
    let (mut sum, mut count) = ([0.0_f64; 2], 0_u32);
    for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let [r, g, b, _] = pixel.map(i32::from);
        if r > 120 && r > g * 2 && r > b * 2 && !in_label(index) {
            sum[0] += f64::from(index as u32 % SIZE[0]) + 0.5;
            sum[1] += f64::from(index as u32 / SIZE[0]) + 0.5;
            count += 1;
        }
    }
    (count > 20).then(|| sum.map(|total| total / f64::from(count)))
}

#[test]
#[ignore = "offscreen Vulkan: Lua's screen conversions against the drawn image"]
fn screen_conversion_gpu_probe() {
    use rot_scene::camera_screen::{self, GameScreen, ScreenTarget, ScreenView};
    let harness = Harness::new(SIZE, 4);
    // The ball alone: the bars cross in front of it.
    let mut alone = scene(None);
    alone.objects.retain(|object| object.id == "ball");
    let frame = SceneDrawFrame::new(alone, None);
    let screen = GameScreen {
        size: SIZE,
        split: false,
        active_aspect: None,
        active_viewport: None,
    };
    let view = ScreenView::resolve(
        Some(&screen),
        ScreenTarget::Gameplay { viewport: None },
        None,
    )
    .unwrap();
    let ball = [1.6, 0.3, -0.5];
    let expected = camera_screen::world_to_screen(&camera(), &view, ball)
        .unwrap()
        .pixel
        .unwrap();
    // The ray through the predicted pixel passes through the ball's centre.
    let ray = camera_screen::screen_ray(&camera(), &view, expected).unwrap();
    let miss = {
        let offset = glam::DVec3::from_array(ball) - glam::DVec3::from_array(ray.origin);
        let direction = glam::DVec3::from_array(ray.direction);
        (offset - direction * offset.dot(direction)).length()
    };
    assert!(miss < 1e-9, "the ray missed the ball's centre by {miss}");
    let mut found = Vec::new();
    for value in [1.0, 0.75, 0.5] {
        let drawn = draw(&harness, &frame, scale(value));
        let centre = red_centre(&drawn.pixels).expect("the ball is drawn");
        let error = (centre[0] - expected[0]).hypot(centre[1] - expected[1]);
        // The ball is about 16 pixels across; its drawn centre lies within a
        // pixel of the conversion at every scale.
        assert!(
            error < 1.0,
            "render scale {value}: ball drawn at {centre:?}, conversion says {expected:?}"
        );
        found.push(format!("{value}: {centre:.2?} ({error:.2} px)"));
    }
    eprintln!(
        "GPU probe: screen conversions passed (expected {expected:.2?}; drawn {})",
        found.join(", ")
    );
}
