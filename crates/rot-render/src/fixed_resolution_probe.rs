//! A Game view's fixed resolution through the Game entry point, the scene
//! pass and the composite into a smaller view.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    quality::{RenderScale, ResolvedQuality},
    Ambient, DisplayProfile, Lighting, OpaqueMaterial, Primitive, SceneDrawFrame,
};

/// The view on screen, 16:9 and much smaller than the resolutions drawn.
const VIEW: [u32; 2] = [320, 180];

fn scene() -> Scene {
    let mut scene = Scene::empty("fixed-resolution");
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

/// Draw the Game view at `fixed` until its scene image is painted.
fn draw(
    harness: &Harness,
    frame: &SceneDrawFrame,
    fixed: Option<[u32; 2]>,
    quality: Option<ResolvedQuality>,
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
                    ..Default::default()
                };
                navigation.fixed_resolution = fixed;
                if let Some(quality) = quality {
                    navigation.quality = quality;
                }
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(camera()));
                receipt = render_game_draw_frame(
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

fn mean(pixels: &[u8]) -> [f64; 3] {
    let mut sum = [0_i64; 3];
    let chunks = pixels.as_chunks::<4>().0;
    for pixel in chunks {
        for channel in 0..3 {
            sum[channel] += i64::from(pixel[channel]);
        }
    }
    sum.map(|total| total as f64 / chunks.len().max(1) as f64)
}

/// Write the image as a PPM when `ROT_FIXED_RESOLUTION_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_FIXED_RESOLUTION_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", VIEW[0], VIEW[1]).into_bytes();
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

#[test]
#[ignore = "offscreen Vulkan: a fixed Game resolution drawn into a smaller view"]
fn fixed_resolution_gpu_probe() {
    let harness = Harness::new(VIEW, 4);
    let frame = SceneDrawFrame::new(scene(), None);
    let free = draw(&harness, &frame, None, None);
    let native = draw(&harness, &frame, Some(VIEW), None);
    let hd = draw(&harness, &frame, Some([1280, 720]), None);
    let half = draw(
        &harness,
        &frame,
        Some([1280, 720]),
        Some(ResolvedQuality {
            render_scale: RenderScale::new(0.5).unwrap(),
            ..Default::default()
        }),
    );
    let huge = draw(&harness, &frame, Some([4096, 4096]), None);
    let back = draw(&harness, &frame, None, None);
    dump("free", &free.pixels);
    dump("1280x720", &hd.pixels);

    // No fixed size draws the view's own pixels, and a fixed size equal to
    // the view's pixels is that same image.
    assert_eq!(free.metrics.target_size, VIEW);
    assert!(!free.metrics.target_resolution_limited);
    assert_eq!(native.metrics.target_size, VIEW);
    assert!(
        native.pixels == free.pixels,
        "the view's own size changed the image"
    );

    // 1280 x 720 in a 320 x 180 view: the scene target is exactly that size,
    // with the same passes and draws, scaled down to fit.
    assert_eq!(hd.metrics.target_size, [1280, 720]);
    assert_eq!(hd.metrics.target_requested_size, [1280, 720]);
    assert_eq!(hd.metrics.target_output_size, [1280, 720]);
    assert!(!hd.metrics.target_resolution_limited);
    assert_eq!(hd.metrics.scene_passes, free.metrics.scene_passes);
    assert_eq!(hd.metrics.draw_calls, free.metrics.draw_calls);
    let changed = free
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(hd.pixels.as_chunks::<4>().0)
        .filter(|(a, b)| {
            (0..3).any(|channel| (i32::from(a[channel]) - i32::from(b[channel])).abs() > 8)
        })
        .count();
    assert!(changed > 20, "only {changed} pixels changed at 1280 x 720");
    let (a, b) = (mean(&free.pixels), mean(&hd.pixels));
    assert!(
        (0..3).all(|channel| (a[channel] - b[channel]).abs() < 8.0),
        "the fixed image moved or darkened: {a:?} {b:?}"
    );

    // Render scale applies on top, as in a built game.
    assert_eq!(half.metrics.target_size, [640, 360]);
    assert_eq!(half.metrics.target_requested_size, [1280, 720]);

    // A size over the target limit falls back to the largest that fits at
    // the same ratio, and says so.
    assert_eq!(huge.metrics.target_requested_size, [4096, 4096]);
    let fitted = huge.metrics.target_output_size;
    let limited = huge.metrics.target_resolution_limited;
    if limited {
        assert!(
            fitted[0] < 4096 && fitted[0].abs_diff(fitted[1]) <= 1,
            "{fitted:?}"
        );
    } else {
        assert_eq!(fitted, [4096, 4096]);
    }
    assert!(huge.metrics.target_bytes <= MAX_TARGET_BYTES);

    // Clearing the size returns to the view's own image.
    assert_eq!(back.metrics.target_size, VIEW);
    assert!(
        back.pixels == free.pixels,
        "clearing the size kept the old image"
    );

    eprintln!(
        "GPU probe: fixed_resolution_gpu_probe passed (view {VIEW:?}; free target {:?}; \
         1280x720 target {:?} with {changed} of {} pixels changed, mean free {a:.1?} \
         fixed {b:.1?}; 0.5 scale target {:?}; 4096x4096 samples {} output {fitted:?} \
         limited {limited}; passes {}; draws {})",
        free.metrics.target_size,
        hd.metrics.target_size,
        VIEW[0] * VIEW[1],
        half.metrics.target_size,
        huge.metrics.sample_count,
        hd.metrics.scene_passes,
        hd.metrics.draw_calls,
    );
}
