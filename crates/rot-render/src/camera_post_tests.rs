//! A Camera's own Post-processing in each place a view is resolved: a
//! split-screen region, a camera feed, the single Game view, Camera
//! Preview and the Scene view, which never takes it.
use crate::*;
use rot_scene::camera_output::{CameraOutput, RenderTextureFormat, RenderTextureName};
use rot_scene::camera_post::CameraPostProcessing;
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
    OrthographicClip, TransformLens, TransformOrthographic,
};
use rot_scene::{ComponentDrawPlan, OpaqueMaterial, Session, Transform};

fn object(id: &str, x: f32, z: f32, scale: [f32; 3], kind: Component) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: Transform {
            translation: [x, 0., z],
            scale,
            ..Default::default()
        },
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: vec![ComponentInstance {
            id: format!("{id}-camera"),
            enabled: true,
            kind,
        }],
    }
}

/// An orthographic camera at `x, 0, 5` looking down -Z at the panel there.
fn camera(
    id: &str,
    x: f32,
    output: Option<CameraOutput>,
    post: CameraPostProcessing,
) -> ObjectNode {
    object(
        id,
        x,
        5.,
        [1.; 3],
        Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(TransformOrthographic::new(
                2.,
                None,
                OrthographicClip {
                    near: 0.1,
                    far: 100.,
                },
            ))),
            priority: 0,
            output,
            post_processing: post,
            hidden_layers: 0,
        },
    )
}

fn panel(id: &str, x: f32, material: &str) -> ObjectNode {
    object(
        id,
        x,
        0.,
        [8., 8., 0.2],
        Component::MeshRenderer {
            geometry: Geometry::Cube,
            material: Some(material.into()),
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            tint: [1.; 4],
            cast_shadows: Default::default(),
            is_static: false,
        },
    )
}

fn grey() -> CameraPostProcessing {
    CameraPostProcessing::Own(crate::camera_texture::tests::saturation_volume(1., 0.).overrides)
}

fn viewport(x: f32, primary: bool) -> Option<CameraOutput> {
    Some(CameraOutput::Viewport {
        rect: [x, 0., 0.5, 1.],
        primary,
        order: 0,
    })
}

fn feed() -> Option<CameraOutput> {
    Some(CameraOutput::Texture {
        name: RenderTextureName("feed".into()),
        size: [64, 64],
        format: RenderTextureFormat::Rgba8Srgb,
        excluded_objects: vec!["monitor".into()],
    })
}

/// A Surface HDR scene with an unlit red material and an unlit monitor
/// material that shows the `feed` render texture.
fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("looks")).unwrap()).unwrap();
    scene.display = rot_scene::DisplayProfile::SurfaceHdr { exposure_stops: 0. };
    scene.materials.insert(
        "red".into(),
        OpaqueMaterial {
            response: rot_scene::MaterialResponse::Unlit,
            tint: [0.9, 0.1, 0.05],
            ..Default::default()
        },
    );
    let monitor = objects.iter().any(|object| object.id == "monitor");
    scene.materials.insert(
        if monitor { "monitor" } else { "unused" }.into(),
        OpaqueMaterial {
            response: rot_scene::MaterialResponse::Unlit,
            tint: [1.; 3],
            base_color_render_texture: monitor.then(|| RenderTextureName("feed".into())),
            ..Default::default()
        },
    );
    scene.objects.extend(objects);
    scene
}

fn graded() -> Option<rot_scene::PostProcess> {
    Some(rot_scene::PostProcess {
        grading: rot_scene::ColorGradingSettings {
            contrast: 1.2,
            ..Default::default()
        },
        ..Default::default()
    })
}

fn packet(draw: DrawScene<'_>, x: f32) -> SceneCallback {
    let view = Mat4::look_at_rh(Vec3::new(x, 0., 5.), Vec3::new(x, 0., 0.), Vec3::Y);
    let projection = Mat4::orthographic_rh(-2., 2., -2., 2., 0.1, 100.);
    camera_presentation::scene_packet(
        draw,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &NavigationOptions {
            view_key: ViewKey::Game,
            ..Default::default()
        },
        &egui::Context::default(),
        egui::vec2(64., 64.),
        (view, projection, projection),
        [0., 0., 1., 0.],
        Instant::now(),
    )
}

#[test]
fn a_feed_and_a_split_view_take_their_own_cameras_look() {
    let mut looks = scene(vec![
        camera("feed", -8., feed(), grey()),
        camera("left", 8., viewport(0., true), CameraPostProcessing::Scene),
        camera(
            "right",
            16.,
            viewport(0.5, false),
            CameraPostProcessing::Off,
        ),
        panel("monitor", 30., "monitor"),
    ]);
    looks.post_process = graded();
    let frame = ComponentDrawPlan::build_initial_frame(&looks, 1, &Default::default()).unwrap();
    let draw = DrawScene::from_frame(&frame);
    assert_eq!(draw.camera_looks.len(), 2, "Scene cameras are not listed");
    // A view with no camera, and a Scene camera, keep the scene's settings.
    assert_eq!(packet(draw, 30.).post_process, looks.post_process);
    assert_eq!(
        packet(draw.for_camera(Some("left-camera")), 8.).post_process,
        looks.post_process
    );
    // Off: defaults, the scene's anti-aliasing.
    assert_eq!(
        packet(draw.for_camera(Some("right-camera")), 16.).post_process,
        Some(rot_scene::PostProcess::default())
    );
    // The feed camera's Own saturation applies to its producer only.
    let producers = camera_texture::TexturePackets::build(
        draw,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &NavigationOptions {
            view_key: ViewKey::Game,
            ..Default::default()
        },
        &egui::Context::default(),
        true,
    )
    .unwrap();
    let feeds: Vec<_> = producers.scenes().collect();
    assert_eq!(feeds.len(), 1);
    let feed = feeds[0].post_process.as_ref().unwrap();
    assert_eq!(feed.grading.saturation, 0.0);
    assert_eq!(
        feed.grading.contrast, 1.2,
        "unticked values are the scene's"
    );
    assert_eq!(frame.post_process(), looks.post_process.as_ref());
}

#[test]
fn the_scene_views_packet_is_unchanged_by_an_active_camera_on_own() {
    let mut looks = scene(vec![
        camera("game", 0., None, grey()),
        panel("red", 0., "red"),
    ]);
    looks.post_process = graded();
    let frame = ComponentDrawPlan::build_initial_frame(&looks, 1, &Default::default()).unwrap();
    let active = frame.active_camera().expect("the camera is active");
    assert_eq!(&*active.component_id, "game-camera");
    // As `DrawScene::for_viewport` builds it for every single view.
    let draw = DrawScene::from_frame(&frame).for_camera(Some(&active.component_id));
    assert!(draw.camera_post.is_some());
    let view = Mat4::look_at_rh(Vec3::new(3., 2., 9.), Vec3::ZERO, Vec3::Y);
    let scene_view = NavigationOptions {
        view_key: ViewKey::Scene,
        player_view: false,
        lens_effects: false,
        ..Default::default()
    };
    assert_eq!(
        post_volumes::for_single_view(draw, &scene_view, view),
        None,
        "the Scene view keeps the scene's own settings"
    );
    let game = NavigationOptions {
        view_key: ViewKey::Game,
        player_view: true,
        ..Default::default()
    };
    let post = post_volumes::for_single_view(draw, &game, view).unwrap();
    assert_eq!(post.grading.saturation, 0.0);
    assert_eq!(post.grading.contrast, 1.2);
}

/// Draw one view and return its pixels, retrying until it paints.
fn draw(
    harness: &crate::particle_probe::Harness,
    view: impl Fn(&mut egui::Ui, &mut NavigationOptions) -> FrameReceipt,
    key: ViewKey,
    player_view: bool,
) -> Vec<u8> {
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: key,
                    player_view,
                    show_controls: false,
                    lens_effects: player_view,
                    ..Default::default()
                };
                receipt = view(ui, &mut navigation);
            });
        });
        if receipt.is_fresh_painted() {
            return pixels;
        }
    }
    panic!("the view never painted");
}

fn game(
    frame: &rot_scene::SceneDrawFrame,
) -> impl Fn(&mut egui::Ui, &mut NavigationOptions) -> FrameReceipt + '_ {
    move |ui, navigation| {
        let surface = allocate_viewport(ui, frame.scene(), &[], navigation);
        render_game_draw_frame(
            ui,
            frame,
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            navigation,
            surface,
        )
        .receipt
    }
}

fn at(pixels: &[u8], x: usize, y: usize) -> [i32; 3] {
    let i = 4 * (y * 96 + x);
    [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
}

fn is_red([r, g, b]: [i32; 3]) -> bool {
    r > g + 60 && r > b + 60
}

fn is_grey([r, g, b]: [i32; 3]) -> bool {
    (r - g).abs() <= 3 && (g - b).abs() <= 3 && r > 10
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn camera_post_processing_gpu_probe() {
    let harness = crate::particle_probe::Harness::new([96, 64], 1);
    let build = |scene: &ComponentScene| {
        ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap()
    };

    // Split screen: the left camera follows the scene, the right one is
    // Own with Saturation 0. Both look at red panels.
    let split = build(&scene(vec![
        camera("left", 0., viewport(0., true), CameraPostProcessing::Scene),
        camera("right", 20., viewport(0.5, false), grey()),
        panel("red-left", 0., "red"),
        panel("red-right", 20., "red"),
    ]));
    let pixels = draw(&harness, game(&split), ViewKey::Game, true);
    let (left, right) = (at(&pixels, 24, 32), at(&pixels, 72, 32));
    eprintln!("GPU probe: camera post: split left {left:?}, right {right:?}");
    assert!(is_red(left), "the Scene camera draws red: {left:?}");
    assert!(is_grey(right), "the Own camera draws grey: {right:?}");

    // A camera feed: the Game camera looks at a monitor showing the feed
    // camera's red panel. Its look follows the feed camera's choice.
    let monitor = |post| {
        build(&scene(vec![
            camera("game", -20., None, CameraPostProcessing::Scene),
            camera("feed", 0., feed(), post),
            panel("monitor", -20., "monitor"),
            panel("red", 0., "red"),
        ]))
    };
    let scene_feed = monitor(CameraPostProcessing::Scene);
    let own_feed = monitor(grey());
    let plain = at(
        &draw(&harness, game(&scene_feed), ViewKey::Game, true),
        48,
        32,
    );
    let own = at(
        &draw(&harness, game(&own_feed), ViewKey::Game, true),
        48,
        32,
    );
    eprintln!("GPU probe: camera post: feed on Scene {plain:?}, on Own {own:?}");
    assert!(is_red(plain), "a Scene feed shows red: {plain:?}");
    assert!(is_grey(own), "an Own feed shows grey: {own:?}");

    // Off against a scene graded to grey with a strong vignette.
    let strong = |post| {
        let mut scene = scene(vec![
            camera("game", 0., None, post),
            panel("red", 0., "red"),
        ]);
        scene.post_process = Some(rot_scene::PostProcess {
            grading: rot_scene::ColorGradingSettings {
                saturation: 0.0,
                vignette: 1.0,
                ..Default::default()
            },
            ..Default::default()
        });
        build(&scene)
    };
    let graded = strong(CameraPostProcessing::Scene);
    let off = strong(CameraPostProcessing::Off);
    let graded_pixels = draw(&harness, game(&graded), ViewKey::Game, true);
    let off_pixels = draw(&harness, game(&off), ViewKey::Game, true);
    let (graded_centre, off_centre) = (at(&graded_pixels, 48, 32), at(&off_pixels, 48, 32));
    let (graded_corner, off_corner) = (at(&graded_pixels, 2, 2), at(&off_pixels, 2, 2));
    eprintln!(
        "GPU probe: camera post: graded {graded_centre:?} corner {graded_corner:?}, \
         Off {off_centre:?} corner {off_corner:?}"
    );
    assert!(
        is_grey(graded_centre),
        "the scene's grade: {graded_centre:?}"
    );
    assert!(is_red(off_centre), "Off drops the grade: {off_centre:?}");
    assert!(
        off_corner[0] > graded_corner[0] + 30,
        "Off drops the vignette: {off_corner:?} against {graded_corner:?}"
    );

    // One camera on Own, active: the Game view is grey; the same frame in
    // a Scene view (not a player view), and the authored Scene view, stay
    // red. Camera Preview of a Scene camera stays red, of the Own one grey.
    let mut both = scene(vec![
        camera("game", 0., None, grey()),
        camera("other", 0., None, CameraPostProcessing::Scene),
        panel("red", 0., "red"),
    ]);
    if let Component::Camera { priority, .. } = &mut both.objects[0].components[0].kind {
        *priority = 1;
    }
    let active = build(&both);
    let game_view = at(&draw(&harness, game(&active), ViewKey::Game, true), 48, 32);
    let as_scene_view = at(
        &draw(&harness, game(&active), ViewKey::Scene, false),
        48,
        32,
    );
    let authored = component_preview::project(&both).unwrap();
    let authored_view = at(
        &draw(
            &harness,
            |ui, navigation| {
                let surface = allocate_viewport(ui, authored.scene(), &[], navigation);
                authored
                    .render(
                        ui,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        navigation,
                        surface,
                    )
                    .receipt
            },
            ViewKey::Scene,
            false,
        ),
        48,
        32,
    );
    let preview = |id: &'static str| {
        let frame = &active;
        at(
            &draw(
                &harness,
                move |ui, navigation| {
                    let mut surface = allocate_viewport(ui, frame.scene(), &[], navigation);
                    surface.input_owned = true;
                    surface.set_view_camera(Some(id));
                    render_viewport_draw_frame(
                        ui,
                        frame,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        navigation,
                        surface,
                    )
                    .receipt
                },
                ViewKey::CameraPreview,
                true,
            ),
            48,
            32,
        )
    };
    let (preview_own, preview_scene) = (preview("game-camera"), preview("other-camera"));
    eprintln!(
        "GPU probe: camera post: Game {game_view:?}, Scene view {as_scene_view:?}, \
         authored Scene view {authored_view:?}, preview Own {preview_own:?}, \
         preview Scene {preview_scene:?}"
    );
    assert!(is_grey(game_view), "the Game view takes Own: {game_view:?}");
    assert!(
        is_red(as_scene_view),
        "a Scene view never does: {as_scene_view:?}"
    );
    assert!(
        is_red(authored_view),
        "nor the authored Scene view: {authored_view:?}"
    );
    assert!(
        is_grey(preview_own),
        "Camera Preview of the Own camera: {preview_own:?}"
    );
    assert!(
        is_red(preview_scene),
        "Camera Preview of a Scene camera: {preview_scene:?}"
    );
}

/// Blue from the red channel: the left camera's own shader.
const BLUE: &str =
    "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0, 0.0, rgb.r); }";
/// Yellow from the red channel: the right camera's own shader.
const YELLOW: &str =
    "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(rgb.r, rgb.r, 0.0); }";
/// Green from the red channel: the scene's shader.
const GREEN: &str =
    "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0, rgb.r, 0.0); }";

fn own_shader(source: &str) -> CameraPostProcessing {
    let mut own = rot_scene::post_volume::PostOverrides::default();
    own.set_screen_color(Some(source.into()));
    CameraPostProcessing::Own(own)
}

/// [`draw`] with the scene's shader and each camera's and volume's ready.
fn draw_effects(
    harness: &crate::particle_probe::Harness,
    frame: &rot_scene::SceneDrawFrame,
    view: impl Fn(&mut egui::Ui, &mut NavigationOptions) -> FrameReceipt,
    key: ViewKey,
) -> Vec<u8> {
    let scene = frame
        .scene()
        .screen_color
        .as_ref()
        .map(|source| prepare_screen_color(&harness.render, source).unwrap());
    let ready = frame_screen_colors(frame)
        .into_iter()
        .map(|source| {
            let effect = prepare_screen_color(&harness.render, &source).unwrap();
            (source, effect)
        })
        .collect();
    let set = ScreenColorSet::new(ready);
    draw(
        harness,
        |ui, navigation| {
            navigation.screen_color = scene.clone();
            navigation.screen_colors = set.clone();
            view(ui, navigation)
        },
        key,
        true,
    )
}

fn is_blue([r, g, b]: [i32; 3]) -> bool {
    b > r + 60 && b > g + 60
}

fn is_yellow([r, g, b]: [i32; 3]) -> bool {
    r > b + 60 && g > b + 60 && (r - g).abs() <= 3
}

fn is_green([r, g, b]: [i32; 3]) -> bool {
    g > r + 60 && g > b + 60
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn camera_screen_color_gpu_probe() {
    let harness = crate::particle_probe::Harness::new([96, 64], 1);
    let build = |objects: Vec<ObjectNode>| {
        let mut scene = scene(objects);
        scene.screen_color = Some(GREEN.into());
        ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
    };

    // Two regions, each with its own shader.
    let own = build(vec![
        camera("left", 0., viewport(0., true), own_shader(BLUE)),
        camera("right", 20., viewport(0.5, false), own_shader(YELLOW)),
        panel("red-left", 0., "red"),
        panel("red-right", 20., "red"),
    ]);
    let pixels = draw_effects(&harness, &own, game(&own), ViewKey::Game);
    let (left, right) = (at(&pixels, 24, 32), at(&pixels, 72, 32));
    eprintln!("GPU probe: camera shaders: left {left:?}, right {right:?}");
    assert!(is_blue(left), "the left camera's own shader: {left:?}");
    assert!(is_yellow(right), "the right camera's own shader: {right:?}");

    // One follows the scene's shader; one is Off and draws none.
    let off = build(vec![
        camera("left", 0., viewport(0., true), CameraPostProcessing::Scene),
        camera(
            "right",
            20.,
            viewport(0.5, false),
            CameraPostProcessing::Off,
        ),
        panel("red-left", 0., "red"),
        panel("red-right", 20., "red"),
    ]);
    let pixels = draw_effects(&harness, &off, game(&off), ViewKey::Game);
    let (left, right) = (at(&pixels, 24, 32), at(&pixels, 72, 32));
    eprintln!("GPU probe: camera shaders: Scene {left:?}, Off {right:?}");
    assert!(is_green(left), "a Scene camera draws the scene's: {left:?}");
    assert!(is_red(right), "an Off camera draws none: {right:?}");

    // Camera Preview draws the previewed camera's own shader.
    let preview = |frame: &rot_scene::SceneDrawFrame, id: &'static str| {
        at(
            &draw_effects(
                &harness,
                frame,
                move |ui, navigation| {
                    let mut surface = allocate_viewport(ui, frame.scene(), &[], navigation);
                    surface.input_owned = true;
                    surface.set_view_camera(Some(id));
                    render_viewport_draw_frame(
                        ui,
                        frame,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        navigation,
                        surface,
                    )
                    .receipt
                },
                ViewKey::CameraPreview,
            ),
            48,
            32,
        )
    };
    let single = build(vec![
        camera("game", 0., None, own_shader(YELLOW)),
        camera("other", 0., None, CameraPostProcessing::Scene),
        panel("red", 0., "red"),
    ]);
    let (own_preview, scene_preview) = (
        preview(&single, "game-camera"),
        preview(&single, "other-camera"),
    );
    eprintln!("GPU probe: camera shaders: preview Own {own_preview:?}, Scene {scene_preview:?}");
    assert!(is_yellow(own_preview), "{own_preview:?}");
    assert!(is_green(scene_preview), "{scene_preview:?}");

    // A Global Post Process Volume's shader replaces the scene's for a
    // camera that follows the scene.
    let mut volume = rot_scene::post_volume::PostProcessVolume {
        global: true,
        ..Default::default()
    };
    volume.overrides.set_screen_color(Some(BLUE.into()));
    let volumed = build(vec![
        camera("game", 0., None, CameraPostProcessing::Scene),
        panel("red", 0., "red"),
        object(
            "cellar",
            0.,
            0.,
            [1.; 3],
            Component::PostProcessVolume(volume),
        ),
    ]);
    let inside = at(
        &draw_effects(&harness, &volumed, game(&volumed), ViewKey::Game),
        48,
        32,
    );
    eprintln!("GPU probe: camera shaders: in a volume {inside:?}");
    assert!(is_blue(inside), "the volume's shader: {inside:?}");
}
