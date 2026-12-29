//! A Pixel Size through the Game entry point: a checker of single pixels
//! drawn at 320 × 180 and shown in whole-number steps in larger windows.
use super::{particle_probe::Harness, *};
use rot_assets::{TextureRole, TextureSourceFormat};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    quality::{RenderScale, ResolvedQuality},
    AlphaMode, MaterialResponse, OpaqueMaterial, PostProcess, SceneDrawFrame, TextureAddress,
    TextureFilter,
};

const SIZE: [u32; 2] = [320, 180];
/// Two colours far from the black bars and from each other.
const TEXELS: [[u8; 3]; 2] = [[230, 40, 40], [240, 240, 240]];

/// A quad exactly as large as the view, one texel per drawn pixel.
fn checker() -> (
    SceneDrawFrame,
    BTreeMap<String, Arc<rot_assets::Mesh>>,
    TextureMap,
) {
    let [width, height] = SIZE;
    // Uncompressed 32-bit TGA with a top-left origin.
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    tga.extend((width as u16).to_le_bytes());
    tga.extend((height as u16).to_le_bytes());
    tga.extend([32, 0x28]);
    for y in 0..height {
        for x in 0..width {
            let [r, g, b] = TEXELS[((x + y) % 2) as usize];
            tga.extend([b, g, r, 255]);
        }
    }
    let texture = Arc::new(
        rot_assets::decode_texture_source(TextureSourceFormat::Tga, &tga, TextureRole::BaseColor)
            .unwrap(),
    );
    let mesh = Arc::new(rot_assets::parse_obj(
        b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    ).unwrap());
    let mut scene = Scene::empty("pixel-size");
    scene.display = rot_scene::DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    let mut quad = Object::cube("checker", None);
    quad.mesh = Some("plane".into());
    quad.material = Some("checker".into());
    quad.transform.scale = [width as f32 * 0.5, height as f32 * 0.5, 1.0];
    scene.objects.push(quad);
    scene.materials.insert(
        "checker".into(),
        OpaqueMaterial {
            response: MaterialResponse::Unlit,
            tint: [1.0; 3],
            base_color_texture: Some("checker".into()),
            alpha_mode: AlphaMode::Opaque,
            filter: TextureFilter::Nearest,
            address: TextureAddress::Clamp,
            ..Default::default()
        },
    );
    (
        SceneDrawFrame::new(scene, None),
        BTreeMap::from([("plane".into(), mesh)]),
        BTreeMap::from([("checker".into(), texture)]),
    )
}

type TextureMap = BTreeMap<String, Arc<rot_assets::Texture>>;

fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Orthographic {
            vertical_size: SIZE[1] as f32,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

struct Drawn {
    pixels: Vec<u8>,
    layout: PixelSizeLayout,
    metrics: Metrics,
}

/// Draw the checker through a Pixel Size into `harness`'s window, as the
/// player does, until a fresh image is painted.
fn draw(harness: &Harness, quality: ResolvedQuality, fxaa: bool) -> Drawn {
    let (mut frame, meshes, textures) = checker();
    if fxaa {
        let mut scene = frame.scene().clone();
        scene.post_process = Some(PostProcess {
            anti_aliasing: rot_scene::AntiAliasing::Fxaa,
            ..Default::default()
        });
        frame = SceneDrawFrame::new(scene, None);
    }
    maintain_assets(&harness.render, &harness.context).unwrap();
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let mut layout = None;
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let window = ui.max_rect();
                ui.painter().rect_filled(window, 0.0, egui::Color32::BLACK);
                let fitted = pixel_size_layout(window, ui.ctx().pixels_per_point(), SIZE).unwrap();
                layout = Some(fitted);
                let mut child =
                    ui.new_child(egui::UiBuilder::new().id_salt("game").max_rect(fitted.rect));
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    fixed_resolution: Some(SIZE),
                    pixel_perfect: true,
                    quality,
                    ..Default::default()
                };
                let mut surface =
                    allocate_viewport(&mut child, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(camera()));
                receipt = render_game_draw_frame(
                    &mut child,
                    &frame,
                    &[],
                    &meshes,
                    &textures,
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
            return Drawn {
                pixels,
                layout: layout.unwrap(),
                metrics,
            };
        }
    }
    panic!("the Pixel Size view never painted a fresh image");
}

fn at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let index = ((y * width + x) * 4) as usize;
    [pixels[index], pixels[index + 1], pixels[index + 2]]
}

/// Every drawn pixel of `source` is a block of exactly its colour in
/// `shown`, `scale` pixels on a side at `origin`, and everything outside the
/// picture is black. Returns the number of bar pixels.
fn assert_blocks(
    source: &[u8],
    shown: &Drawn,
    window: [u32; 2],
    origin: [u32; 2],
    scale: u32,
) -> u64 {
    let mut bars = 0;
    for y in 0..window[1] {
        for x in 0..window[0] {
            let colour = at(&shown.pixels, window[0], x, y);
            let inside = (origin[0]..origin[0] + SIZE[0] * scale).contains(&x)
                && (origin[1]..origin[1] + SIZE[1] * scale).contains(&y);
            if inside {
                let (sx, sy) = ((x - origin[0]) / scale, (y - origin[1]) / scale);
                let expected = at(source, SIZE[0], sx, sy);
                assert_eq!(
                    colour, expected,
                    "{window:?}: window pixel ({x}, {y}) is not drawn pixel ({sx}, {sy})"
                );
            } else {
                assert_eq!(
                    colour, [0; 3],
                    "{window:?}: bar pixel ({x}, {y}) is not black"
                );
                bars += 1;
            }
        }
    }
    bars
}

#[test]
#[ignore = "offscreen Vulkan: a Pixel Size checker in whole-number steps"]
fn pixel_size_gpu_probe() {
    let quality = ResolvedQuality::default();
    // One times: the source the larger windows must repeat exactly.
    let native = Harness::new(SIZE, 4);
    let source = draw(&native, quality, false);
    assert_eq!(source.metrics.target_size, SIZE);
    assert_eq!(source.layout.scale, Some(1));
    // The source is itself a checker of the two texel colours, so blur in the
    // scene pass cannot hide behind the comparison.
    let first = at(&source.pixels, SIZE[0], 0, 0);
    let second = at(&source.pixels, SIZE[0], 1, 0);
    assert_ne!(first, second, "the checker has two colours");
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let expected = if (x + y) % 2 == 0 { first } else { second };
            assert_eq!(
                at(&source.pixels, SIZE[0], x, y),
                expected,
                "source ({x}, {y})"
            );
        }
    }
    let fxaa_source = draw(&native, quality, true);
    drop(native);

    let mut report = Vec::new();
    for (window, origin, scale, bar_pixels) in [
        ([1280, 720], [0, 0], 4, 0),
        ([1920, 1080], [0, 0], 6, 0),
        // Three times is 960 x 540: bars of 20 at each side and 80 above and below.
        ([1000, 700], [20, 80], 3, 1000 * 700 - 960 * 540),
    ] {
        let harness = Harness::new(window, 4);
        let shown = draw(&harness, quality, false);
        assert_eq!(shown.layout.scale, Some(scale), "{window:?}");
        assert_eq!(shown.metrics.target_size, SIZE, "{window:?}");
        let bars = assert_blocks(&source.pixels, &shown, window, origin, scale);
        assert_eq!(bars, bar_pixels, "{window:?}");
        // Render Scale is not used with a Pixel Size.
        let half = draw(
            &harness,
            ResolvedQuality {
                render_scale: RenderScale::new(0.5).unwrap(),
                ..quality
            },
            false,
        );
        assert_eq!(half.metrics.target_size, SIZE, "{window:?} at half scale");
        assert_blocks(&source.pixels, &half, window, origin, scale);
        // FXAA works on drawn pixels: each block is its pixel's FXAA colour.
        let fxaa = draw(&harness, quality, true);
        assert_blocks(&fxaa_source.pixels, &fxaa, window, origin, scale);
        report.push(format!("{window:?} x{scale} bars {bars}"));
    }
    eprintln!(
        "GPU probe: pixel_size_gpu_probe passed ({SIZE:?} checker {first:?}/{second:?}; {}; \
         render scale 0.5 kept {SIZE:?}; FXAA blocks match)",
        report.join(", ")
    );
}

/// A component scene: an orthographic camera at `x`, 18 units high (0.1 a
/// pixel at 320 × 180), with Snap to Pixels when `snap`, over a red square
/// whose left edge is 0.6 of a pixel right of a pixel edge.
fn snapping_frame(x: f32, snap: bool) -> SceneDrawFrame {
    use rot_scene::component_scene::{
        CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        OrthographicClip, TransformLens, TransformOrthographic,
    };
    let object = |id: &str, translation: [f32; 3], scale: [f32; 3], kind| ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: rot_scene::Transform {
            translation,
            scale,
            ..Default::default()
        },
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: vec![ComponentInstance {
            id: format!("{id}-part"),
            enabled: true,
            kind,
        }],
    };
    let mut lens = TransformOrthographic::new(
        SIZE[1] as f32 * 0.1,
        None,
        OrthographicClip {
            near: 0.1,
            far: 100.,
        },
    );
    lens.snap_to_pixels = snap;
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("pixel-snap")).unwrap())
            .unwrap();
    scene.materials.insert(
        "red".into(),
        OpaqueMaterial {
            response: MaterialResponse::Unlit,
            tint: [0.9, 0.1, 0.05],
            ..Default::default()
        },
    );
    scene.objects.push(object(
        "camera",
        [x, 0.0, 5.0],
        [1.0; 3],
        Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    ));
    scene.objects.push(object(
        "square",
        [0.26, 0.2, 0.0],
        [0.4, 0.4, 0.2],
        Component::MeshRenderer {
            geometry: Geometry::Cube,
            material: Some("red".into()),
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            tint: [1.; 4],
            cast_shadows: Default::default(),
            is_static: false,
        },
    ));
    scene.gameplay_camera = Some("camera-part".into());
    let frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    assert!(
        frame.transform_camera().is_some(),
        "the camera is the game's"
    );
    frame
}

/// Draw `frame` through the Pixel Size path from its own camera.
fn draw_frame(harness: &Harness, frame: &SceneDrawFrame) -> Vec<u8> {
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let window = ui.max_rect();
                let fitted = pixel_size_layout(window, ui.ctx().pixels_per_point(), SIZE).unwrap();
                let mut child =
                    ui.new_child(egui::UiBuilder::new().id_salt("game").max_rect(fitted.rect));
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    fixed_resolution: Some(SIZE),
                    pixel_perfect: true,
                    ..Default::default()
                };
                let mut surface =
                    allocate_viewport(&mut child, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(frame.transform_camera());
                receipt = render_game_draw_frame(
                    &mut child,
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
            return pixels;
        }
    }
    panic!("the snapped view never painted");
}

/// The left edge of the red square, in window pixels, on its middle row.
fn square_left(pixels: &[u8], window: [u32; 2]) -> u32 {
    let y = window[1] / 2 - 4;
    (0..window[0])
        .find(|&x| {
            let [r, g, _] = at(pixels, window[0], x, y);
            r > 200 && g < 150
        })
        .unwrap_or_else(|| panic!("no red on row {y}"))
}

#[test]
#[ignore = "offscreen Vulkan: Snap to Pixels moves the drawn view in whole pixels"]
fn pixel_snap_gpu_probe() {
    // Two times: one drawn pixel is two window pixels.
    let window = [640, 360];
    let harness = Harness::new(window, 1);
    let still = draw_frame(&harness, &snapping_frame(0.0, true));
    let left = square_left(&still, window);
    let mut steps = Vec::new();
    // A camera moved by a fifth of a pixel at a time.
    for step in 1..=10 {
        let x = step as f32 * 0.02;
        let frame = snapping_frame(x, true);
        let image = draw_frame(&harness, &frame);
        // What scripts read is where the camera is, not where it is drawn.
        assert_eq!(frame.transform_camera().unwrap().eye[0], x);
        // The view moves a whole drawn pixel at the half-pixel mark and
        // otherwise not at all: the image is the still one, or shifted by
        // exactly one drawn pixel.
        let pixels = (x / 0.1).round() as u32;
        assert_eq!(
            square_left(&image, window),
            left - 2 * pixels,
            "camera at {x}"
        );
        if pixels == 0 {
            assert!(
                image == still,
                "a fraction of a pixel changed the image at {x}"
            );
        } else {
            let row = (window[0] * 4) as usize;
            let shift = (2 * pixels * 4) as usize;
            for (shown, before) in image.chunks(row).zip(still.chunks(row)) {
                assert!(
                    shown[..row - shift] == before[shift..],
                    "camera at {x}: not the still image moved {pixels} pixels"
                );
            }
        }
        steps.push(pixels);
    }
    // Without Snap to Pixels a fifth of a pixel already moves the square's
    // edge across a pixel centre: the image changes where the snapped one
    // did not.
    assert!(
        draw_frame(&harness, &snapping_frame(0.0, false)) == still,
        "at a whole pixel both draw the same"
    );
    assert!(
        draw_frame(&harness, &snapping_frame(0.02, false)) != still,
        "the probe would pass without Snap to Pixels"
    );
    eprintln!(
        "GPU probe: pixel_snap_gpu_probe passed (square left edge {left} at x 0; \
         snapped pixel steps {steps:?}; unsnapped sub-pixel moves change the image)"
    );
}
