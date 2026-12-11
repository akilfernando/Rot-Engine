//! Motion blur from the camera through the Game entry point, the lens
//! passes and the composite, at 1x and 4x MSAA.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    post_effects::{MotionBlurQuality, MotionBlurSettings},
    quality::{RenderScale, ResolvedQuality},
    Ambient, DisplayProfile, Lighting, OpaqueMaterial, PostProcess, SceneDrawFrame,
};

const SIZE: [u32; 2] = [320, 180];
const TICK: f32 = 1.0 / 60.0;
/// Degrees the camera turns left in one tick: about eight pixels at the
/// centre of a 180-pixel view with a 60 degree field of view.
const TURN: f32 = 3.0;

/// A thin, bright upright bar in front of a dark wall.
fn scene(strength: f32) -> Scene {
    let mut scene = Scene::empty("motion-blur");
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [1.0; 3],
            intensity: 0.3,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        motion_blur: MotionBlurSettings {
            strength,
            quality: MotionBlurQuality::High,
        },
        ..Default::default()
    });
    scene.materials.insert(
        "bar".into(),
        OpaqueMaterial {
            tint: [1.0; 3],
            emission_color: [1.0; 3],
            emission_intensity: 12.0,
            ..Default::default()
        },
    );
    scene.materials.insert(
        "wall".into(),
        OpaqueMaterial {
            tint: [0.05; 3],
            ..Default::default()
        },
    );
    let mut bar = Object::cube("bar", None);
    bar.transform.translation = [0.0, 0.0, -5.0];
    bar.transform.scale = [0.1, 8.0, 0.1];
    bar.material = Some("bar".into());
    scene.objects.push(bar);
    let mut wall = Object::cube("wall", None);
    wall.transform.translation = [0.0, 0.0, -12.0];
    wall.transform.scale = [80.0, 40.0, 0.2];
    wall.material = Some("wall".into());
    scene.objects.push(wall);
    scene
}

/// The game camera at the origin, turned `yaw` degrees to the left.
fn pose(yaw: f32) -> TransformCameraPose {
    let yaw = yaw.to_radians();
    TransformCameraPose {
        eye: [0.0, 0.0, 0.0],
        forward: [-yaw.sin(), 0.0, -yaw.cos()],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 60.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

#[derive(Clone)]
struct Shot {
    key: ViewKey,
    /// Seconds of Play.
    time: f32,
    /// Degrees turned left.
    yaw: f32,
    /// The host's switch: on only while Play runs unpaused.
    motion_blur: bool,
    /// The camera the view draws, by component ID.
    camera: Option<&'static str>,
    quality: Option<ResolvedQuality>,
    debugger: Option<frame_debugger::Request>,
}

fn game(time: f32, yaw: f32) -> Shot {
    Shot {
        key: ViewKey::Game,
        time,
        yaw,
        motion_blur: true,
        camera: None,
        quality: None,
        debugger: None,
    }
}

/// Draw one view of `scene` until it paints, and return its pixels.
fn draw(harness: &Harness, scene: &Scene, shot: Shot) -> Vec<u8> {
    let mut frame = SceneDrawFrame::new(scene.clone(), None);
    frame.set_shader_time(shot.time);
    maintain_assets(&harness.render, &harness.context).unwrap();
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let game = shot.key == ViewKey::Game;
                let mut navigation = NavigationOptions {
                    view_key: shot.key,
                    show_controls: false,
                    player_view: game,
                    // As the editor's Scene view draws: sharp and steady.
                    lens_effects: game,
                    motion_blur: shot.motion_blur,
                    camera: (!game).then_some(CameraState {
                        target: [0.0, 0.0, -5.0],
                        yaw: shot.yaw.to_radians(),
                        pitch: 0.0,
                        distance: 5.0,
                        orthographic: false,
                    }),
                    frame_debugger: shot.debugger.clone(),
                    ..Default::default()
                };
                if let Some(quality) = shot.quality {
                    navigation.quality = quality;
                }
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(pose(shot.yaw)));
                surface.set_view_camera(shot.camera);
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
        if receipt.is_fresh_painted() {
            return pixels;
        }
    }
    panic!("the view never painted a fresh scene image");
}

fn metrics(harness: &Harness, key: ViewKey) -> Metrics {
    view_metrics(&harness.render, key)
        .unwrap()
        .lock()
        .unwrap()
        .clone()
}

/// Whether the view holds motion blur images.
fn allocated(harness: &Harness, key: ViewKey) -> bool {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    resources.views[key.index()]
        .as_ref()
        .is_some_and(|view| view.post.motion_allocated())
}

fn luma(pixels: &[u8], x: u32, y: u32) -> f32 {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    0.2126 * f32::from(pixels[at])
        + 0.7152 * f32::from(pixels[at + 1])
        + 0.0722 * f32::from(pixels[at + 2])
}

/// How many pixels of the middle row the bar lights, and the brightest.
fn bar_width(pixels: &[u8]) -> (u32, f32) {
    let y = SIZE[1] / 2;
    let row: Vec<f32> = (0..SIZE[0]).map(|x| luma(pixels, x, y)).collect();
    let lit = row.iter().filter(|&&value| value > 60.0).count() as u32;
    (lit, row.iter().copied().fold(0.0, f32::max))
}

/// The first column of the middle row with the bar on it.
fn bar_left_edge(pixels: &[u8]) -> u32 {
    let y = SIZE[1] / 2;
    (0..SIZE[0])
        .find(|&x| luma(pixels, x, y) > 60.0)
        .expect("the bar is in view")
}

/// Write the image as a PPM when `ROT_MOTION_BLUR_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_MOTION_BLUR_DUMP") else {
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
#[ignore = "offscreen Vulkan motion blur through the Game view at 1x and 4x MSAA"]
fn motion_blur_gpu_probe() {
    let (on, off) = (scene(1.0), scene(0.0));
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let name = |what: &str| format!("{samples}x-{what}");

        // Blur off: the two frames of a turn, sharp. Strength 0 makes no
        // image and runs no pass.
        let sharp_a = draw(&harness, &off, game(1.0, 0.0));
        let sharp_b = draw(&harness, &off, game(1.0 + TICK, TURN));
        assert_eq!(metrics(&harness, ViewKey::Game).sample_count, samples);
        assert!(
            !allocated(&harness, ViewKey::Game),
            "{samples}x: strength 0 allocates nothing"
        );
        dump(&name("sharp"), &sharp_b);

        // Blur on: the first frame of a view is sharp; the turn smears the
        // bar sideways by about eight pixels.
        let first = draw(&harness, &on, game(1.0, 0.0));
        assert!(first == sharp_a, "{samples}x: the first frame is sharp");
        let request = frame_debugger::Request::default();
        let blurred = draw(
            &harness,
            &on,
            Shot {
                debugger: Some(request.clone()),
                ..game(1.0 + TICK, TURN)
            },
        );
        dump(&name("blurred"), &blurred);
        assert!(allocated(&harness, ViewKey::Game));
        let (sharp_width, sharp_peak) = bar_width(&sharp_b);
        let (blur_width, blur_peak) = bar_width(&blurred);
        assert!(
            blur_width >= sharp_width + 5,
            "{samples}x: the bar should smear sideways: {sharp_width} -> {blur_width}"
        );
        assert!(
            blur_width <= sharp_width + 12,
            "{samples}x: smeared by more than one tick's turn: {sharp_width} -> {blur_width}"
        );
        assert!(blur_peak <= sharp_peak, "{sharp_peak} -> {blur_peak}");
        // Centred on the bar: it reaches past both of the bar's edges.
        assert!(bar_left_edge(&blurred) + 2 < bar_left_edge(&sharp_b));
        // The pass is in the Frame Debugger after the scene and before
        // the composite.
        let capture = request
            .take()
            .expect("the capture finished")
            .expect("the capture succeeded");
        let passes: Vec<_> = capture.events.iter().map(|event| event.pass).collect();
        let at = |pass| passes.iter().position(|p| *p == pass);
        let motion = at(frame_debugger::Pass::MotionBlur).expect("a Motion Blur pass");
        assert!(at(frame_debugger::Pass::Color).unwrap() < motion);
        assert!(motion < at(frame_debugger::Pass::Composite).unwrap());

        // The same tick drawn again, and the same pair of frames drawn
        // again, give the same pixels.
        let redraw = draw(&harness, &on, game(1.0 + TICK, TURN));
        assert!(
            redraw == blurred,
            "{samples}x: a redraw of the tick changed"
        );
        let replay_a = draw(&harness, &on, game(1.0, 0.0));
        assert!(replay_a == sharp_a, "{samples}x: time going back is a cut");
        let replay_b = draw(&harness, &on, game(1.0 + TICK, TURN));
        assert!(replay_b == blurred, "{samples}x: the replayed pair changed");

        // Paused on that tick, the host turns blur off: sharp.
        let paused = draw(
            &harness,
            &on,
            Shot {
                motion_blur: false,
                ..game(1.0 + TICK, TURN)
            },
        );
        assert!(paused == sharp_b, "{samples}x: a paused frame is sharp");
        assert!(!allocated(&harness, ViewKey::Game));

        // A switch to another camera is a cut: its first frame is sharp.
        draw(
            &harness,
            &on,
            Shot {
                camera: Some("left-camera"),
                ..game(2.0, 0.0)
            },
        );
        let cut = draw(
            &harness,
            &on,
            Shot {
                camera: Some("right-camera"),
                ..game(2.0 + TICK, TURN)
            },
        );
        assert!(cut == sharp_b, "{samples}x: a camera switch is sharp");

        // The Scene view stays sharp while its camera turns.
        let scene_view = |time, yaw| Shot {
            key: ViewKey::Scene,
            motion_blur: false,
            ..game(time, yaw)
        };
        draw(&harness, &off, scene_view(1.0, 0.0));
        let scene_sharp = draw(&harness, &off, scene_view(1.0 + TICK, TURN));
        draw(&harness, &on, scene_view(1.0, 0.0));
        let scene_on = draw(&harness, &on, scene_view(1.0 + TICK, TURN));
        assert!(
            scene_on == scene_sharp,
            "{samples}x: the Scene view blurred"
        );
        assert!(!allocated(&harness, ViewKey::Scene));

        // At render scale 0.5 the blur covers the same share of the view.
        let half = |time, yaw| Shot {
            quality: Some(ResolvedQuality {
                render_scale: RenderScale::new(0.5).unwrap(),
                ..Default::default()
            }),
            ..game(time, yaw)
        };
        draw(&harness, &off, half(3.0, 0.0));
        let half_sharp = draw(&harness, &off, half(3.0 + TICK, TURN));
        draw(&harness, &on, half(3.0, 0.0));
        let half_blurred = draw(&harness, &on, half(3.0 + TICK, TURN));
        dump(&name("half-blurred"), &half_blurred);
        assert_eq!(metrics(&harness, ViewKey::Game).target_size, [160, 90]);
        let full_smear = blur_width as i32 - sharp_width as i32;
        let half_smear = bar_width(&half_blurred).0 as i32 - bar_width(&half_sharp).0 as i32;
        assert!(
            (full_smear - half_smear).abs() <= 2,
            "{samples}x: {full_smear} pixels at full scale, {half_smear} at half"
        );
    }
}
