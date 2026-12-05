//! `host.debug` lines through the Game view: a line on top shows through a
//! cube and a depth-tested one is hidden behind it, at full and half Render
//! Scale with anti-aliasing on; a frame without shapes adds nothing.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    debug_draw::{DebugShape, DebugShapeKind, DebugShapes},
    quality::{RenderScale, ResolvedQuality},
    Ambient, DisplayProfile, Lighting, OpaqueMaterial, SceneDrawFrame,
};

const SIZE: [u32; 2] = [160, 96];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

fn scene() -> Scene {
    let mut scene = Scene::empty("debug-lines");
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
    scene.materials.insert(
        "blue".into(),
        OpaqueMaterial {
            tint: [0.1, 0.1, 0.9],
            emission_color: [0.1, 0.1, 0.9],
            emission_intensity: 1.0,
            ..Default::default()
        },
    );
    let mut cube = Object::cube("cube", None);
    cube.transform.scale = [1.6, 1.6, 1.6];
    cube.material = Some("blue".into());
    scene.objects.push(cube);
    scene
}

fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 40.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

/// Two lines across the whole view behind the cube: red on top above the
/// middle, green hidden by depth below it, and a label.
fn shapes(green_depth_test: bool) -> Arc<DebugShapes> {
    let line = |y: f32, color, depth_test| DebugShape {
        kind: DebugShapeKind::Line {
            from: [-10.0, y, -1.0],
            to: [10.0, y, -1.0],
        },
        color,
        depth_test,
    };
    Arc::new(DebugShapes {
        shapes: vec![line(0.25, RED, false), line(-0.25, GREEN, green_depth_test)],
    })
}

fn draw(
    harness: &Harness,
    frame: &SceneDrawFrame,
    quality: Option<ResolvedQuality>,
) -> (Vec<u8>, Metrics) {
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
            });
        });
        if receipt.is_fresh_painted() {
            let metrics = view_metrics(&harness.render, ViewKey::Game)
                .unwrap()
                .lock()
                .unwrap()
                .clone();
            return (pixels, metrics);
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [i32; 3] {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    [0, 1, 2].map(|channel| i32::from(pixels[at + channel]))
}

/// Rows in column `x` where `channel` rose by more than `by` over the
/// frame drawn without shapes.
fn rows_raised(pixels: &[u8], before: &[u8], x: u32, channel: usize, by: i32) -> Vec<u32> {
    (0..SIZE[1])
        .filter(|&y| pixel(pixels, x, y)[channel] > pixel(before, x, y)[channel] + by)
        .collect()
}

fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_DEBUG_LINES_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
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
#[ignore = "offscreen Vulkan debug lines through the Game view"]
fn debug_lines_depth_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    let plain = SceneDrawFrame::new(scene(), None);
    let (before, plain_metrics) = draw(&harness, &plain, None);
    {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        assert!(
            resources.shared.debug_lines.is_none(),
            "made before a shape"
        );
    }
    assert_eq!(plain_metrics.debug_line_pieces, 0);
    let centre = SIZE[0] / 2;
    let edge = 6;
    let cube = pixel(&before, centre, SIZE[1] / 2);
    assert!(cube[2] > cube[0] + 80, "the cube is blue: {cube:?}");

    for (name, quality) in [
        ("scale-1.0", None),
        (
            "scale-0.5",
            Some(ResolvedQuality {
                render_scale: RenderScale::new(0.5).unwrap(),
                ..Default::default()
            }),
        ),
    ] {
        let mut frame = plain.clone();
        frame.set_debug_shapes(Some(shapes(true)));
        let (pixels, metrics) = draw(&harness, &frame, quality);
        dump(name, &pixels);
        assert!(metrics.sample_count > 1, "anti-aliasing is on");
        // Through the cube: red on top shows, green behind it does not.
        let red = rows_raised(&pixels, &before, centre, 0, 80);
        let green = rows_raised(&pixels, &before, centre, 1, 40);
        assert!(!red.is_empty(), "{name}: on top is hidden");
        assert!(green.is_empty(), "{name}: depth-tested shows: {green:?}");
        // Beside the cube both lines show, red above green.
        let red_edge = rows_raised(&pixels, &before, edge, 0, 80);
        let green_edge = rows_raised(&pixels, &before, edge, 1, 80);
        assert!(!red_edge.is_empty() && !green_edge.is_empty(), "{name}");
        assert!(red_edge.iter().max() < green_edge.iter().min(), "{name}");
        // About two output pixels wide at either scale: the rows the red
        // reaches into, counting partly covered edge rows.
        let touched = rows_raised(&pixels, &before, centre, 0, 40).len();
        assert!((2..=6).contains(&touched), "{name}: {touched} rows");
        eprintln!(
            "{name}: {touched} rows touched; centre red rows {red:?} {:?}, \
             edge green rows {green_edge:?} {:?}, cube {:?}",
            pixel(&pixels, centre, red[0]),
            pixel(&pixels, edge, green_edge[0]),
            pixel(&pixels, centre, SIZE[1] / 2 + 12),
        );
        // No pass is added; two draws are, one for each depth mode.
        assert_eq!(metrics.scene_passes, plain_metrics.scene_passes, "{name}");
        assert_eq!(metrics.draw_calls, plain_metrics.draw_calls + 2, "{name}");
        assert_eq!(metrics.debug_line_pieces, 2);
    }

    // The same green line on top shows through the cube.
    let mut frame = plain.clone();
    frame.set_debug_shapes(Some(shapes(false)));
    let (pixels, _) = draw(&harness, &frame, None);
    dump("both-on-top", &pixels);
    assert!(!rows_raised(&pixels, &before, centre, 1, 80).is_empty());

    // Without shapes again the frame is byte for byte the first one.
    let (after, metrics) = draw(&harness, &plain, None);
    assert!(after == before, "a frame without shapes changed");
    assert_eq!(metrics.draw_calls, plain_metrics.draw_calls);
    assert_eq!(metrics.debug_line_pieces, 0);
}
