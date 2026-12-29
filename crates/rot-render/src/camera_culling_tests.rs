//! Culling Layers in each place a camera's view is drawn: a split-screen
//! region, a camera feed and Camera Preview leave out the layers their
//! camera hides, with their shadows and particles; the Scene view and an
//! unculled camera draw every layer.
use crate::*;
use rot_scene::camera_output::{CameraOutput, RenderTextureFormat, RenderTextureName};
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
    OrthographicClip, TransformLens, TransformOrthographic,
};
use rot_scene::particles::{DrawParticle, DrawParticleSystem, ParticleFrame};
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::{ComponentDrawPlan, OpaqueMaterial, SceneDrawFrame, Session, Transform};

const WEAPON: u8 = 3;

fn settings() -> PhysicsSettings {
    let mut settings = PhysicsSettings::default();
    settings
        .set_layer_name(WEAPON, Some("Weapon".into()))
        .unwrap();
    settings
}

fn object(id: &str, x: f32, z: f32, layer: u8, kind: Component) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: Transform {
            translation: [x, 0., z],
            scale: if z == 0. { [3., 3., 0.2] } else { [1.; 3] },
            ..Default::default()
        },
        tags: Vec::new(),
        layer,
        layer_generation: 0,
        components: vec![ComponentInstance {
            id: format!("{id}-part"),
            enabled: true,
            kind,
        }],
    }
}

/// An orthographic camera at `x, 0, 5` looking down -Z.
fn camera(id: &str, x: f32, output: Option<CameraOutput>, hidden_layers: u32) -> ObjectNode {
    object(
        id,
        x,
        5.,
        0,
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
            post_processing: Default::default(),
            hidden_layers,
        },
    )
}

fn panel(id: &str, x: f32, layer: u8) -> ObjectNode {
    object(
        id,
        x,
        0.,
        layer,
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
    )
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
        excluded_objects: Vec::new(),
    })
}

fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("culling")).unwrap()).unwrap();
    scene.materials.insert(
        "red".into(),
        OpaqueMaterial {
            response: rot_scene::MaterialResponse::Unlit,
            tint: [0.9, 0.1, 0.05],
            ..Default::default()
        },
    );
    scene.objects.extend(objects);
    scene
}

/// Left and right split views and a feed, all over a sword on Weapon and a
/// shield on Default. The right camera and the feed hide Weapon.
fn split() -> ComponentScene {
    scene(vec![
        camera("left", 0., viewport(0., true), 0),
        camera("right", 0., viewport(0.5, false), 1 << WEAPON),
        camera("feed", 0., feed(), 1 << WEAPON),
        panel("sword", -1., WEAPON),
        panel("shield", 1., 0),
    ])
}

/// The split scene's frame as Play publishes it, with a particle system on
/// each panel.
fn frame(scene: &ComponentScene) -> SceneDrawFrame {
    let mut frame = ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    frame.set_object_layers(rot_scene::camera_culling::object_layers(
        scene,
        &settings(),
        None,
    ));
    let particle = DrawParticle {
        position: [0.0; 3],
        size: 1.0,
        color: [1.0; 4],
    };
    frame.set_particles(Some(Arc::new(ParticleFrame {
        particles: vec![particle; 2],
        systems: ["sword", "shield"]
            .iter()
            .enumerate()
            .map(|(start, owner)| DrawParticleSystem {
                owner_id: Some((*owner).into()),
                start,
                count: 1,
                ..Default::default()
            })
            .collect(),
        looks: Vec::new(),
        trail_points: Vec::new(),
    })));
    frame
}

fn navigation() -> NavigationOptions {
    NavigationOptions {
        view_key: ViewKey::Game,
        player_view: true,
        ..Default::default()
    }
}

fn packet(draw: DrawScene<'_>) -> SceneCallback {
    let view = Mat4::look_at_rh(Vec3::new(0., 0., 5.), Vec3::ZERO, Vec3::Y);
    let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.1, 100.);
    camera_presentation::scene_packet(
        draw,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &navigation(),
        &egui::Context::default(),
        egui::vec2(64., 64.),
        (view, projection, projection),
        [0., 0., 1., 0.],
        Instant::now(),
    )
}

/// Renderer instances in every draw group, which the shadow passes also
/// read, and particle systems drawn.
fn drawn(packet: &SceneCallback) -> (usize, usize) {
    let instances = packet
        .groups
        .iter()
        .map(|group| group.instances.len())
        .sum();
    let particles = packet
        .particles
        .as_ref()
        .map_or(0, |particles| particles.draws.len());
    (instances, particles)
}

#[test]
fn hidden_layers_leave_out_renderers_shadows_and_particles_in_culled_views_only() {
    let scene = split();
    let frame = frame(&scene);
    let draw = DrawScene::from_frame(&frame);
    let culling: Vec<_> = draw.camera_culling.iter().map(|c| &*c.camera).collect();
    assert_eq!(culling, ["feed-part", "right-part"]);
    // No camera named, the left camera: everything.
    assert_eq!(drawn(&packet(draw)), (2, 2));
    assert_eq!(drawn(&packet(draw.for_camera(Some("left-part")))), (2, 2));
    // The right split view: no sword, no sword shadow caster, no sword
    // particles. The shield and its particles remain.
    let right = draw.for_camera(Some("right-part"));
    assert_eq!(right.hidden_layers, 1 << WEAPON);
    assert_eq!(drawn(&packet(right)), (1, 1));
    // Camera Preview: a single view of the right camera, as for_viewport
    // builds it for a surface naming that camera.
    assert_eq!(drawn(&packet(draw.for_camera(Some("right-part")))), (1, 1));
    // The feed camera's producer leaves the sword out too.
    let producers = camera_texture::TexturePackets::build(
        draw,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &navigation(),
        &egui::Context::default(),
        true,
    )
    .unwrap();
    let feeds: Vec<_> = producers.scenes().collect();
    assert_eq!(feeds.len(), 1);
    assert_eq!(drawn(feeds[0]), (1, 1));
}

#[test]
fn the_scene_view_draws_every_layer_and_its_camera_feeds_still_cull() {
    let scene = split();
    let preview = component_preview::project(&scene)
        .unwrap()
        .with_object_layers(&scene, &settings());
    let draw = preview.draw_scene();
    assert_eq!(draw.hidden_layers, 0);
    assert_eq!(drawn(&packet(draw)).0, 2, "the Scene view shows the sword");
    let producers = camera_texture::TexturePackets::build(
        draw,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &NavigationOptions {
            view_key: ViewKey::Scene,
            ..Default::default()
        },
        &egui::Context::default(),
        true,
    )
    .unwrap();
    let feeds: Vec<_> = producers.scenes().collect();
    assert_eq!(drawn(feeds[0]).0, 1, "the feed it shows does not");
}

#[test]
fn a_deleted_layer_and_a_frame_without_layers_draw_their_objects() {
    let scene = split();
    let mut frame = frame(&scene);
    // The layer was deleted: its objects count as Default.
    let mut deleted = settings();
    deleted.set_layer_name(WEAPON, None).unwrap();
    frame.set_object_layers(rot_scene::camera_culling::object_layers(
        &scene, &deleted, None,
    ));
    let draw = DrawScene::from_frame(&frame).for_camera(Some("right-part"));
    assert_eq!(drawn(&packet(draw)), (2, 2));
    // Without resolved layers everything is on Default, which is not hidden.
    frame.set_object_layers(None);
    let draw = DrawScene::from_frame(&frame).for_camera(Some("right-part"));
    assert_eq!(drawn(&packet(draw)), (2, 2));
}

/// Draw one view and return its pixels, retrying until it paints.
fn pixels(harness: &crate::particle_probe::Harness, frame: &SceneDrawFrame) -> Vec<u8> {
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    show_controls: false,
                    ..navigation()
                };
                let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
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
            return pixels;
        }
    }
    panic!("the view never painted");
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn culling_layers_gpu_probe() {
    let harness = crate::particle_probe::Harness::new([96, 64], 1);
    // Each half of the split looks at its own sword on Weapon.
    let scene = scene(vec![
        camera("left", 0., viewport(0., true), 0),
        camera("right", 20., viewport(0.5, false), 1 << WEAPON),
        panel("sword-left", 0., WEAPON),
        panel("sword-right", 20., WEAPON),
    ]);
    let mut frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_object_layers(rot_scene::camera_culling::object_layers(
        &scene,
        &settings(),
        None,
    ));
    let image = pixels(&harness, &frame);
    let at = |x: usize, y: usize| {
        let i = 4 * (y * 96 + x);
        [image[i], image[i + 1], image[i + 2]].map(i32::from)
    };
    let is_red = |[r, g, b]: [i32; 3]| r > g + 60 && r > b + 60;
    let (left, right) = (at(24, 32), at(72, 32));
    eprintln!("GPU probe: culling layers: split left {left:?}, right {right:?}");
    assert!(is_red(left), "the left camera draws the sword: {left:?}");
    assert!(!is_red(right), "the right camera hides Weapon: {right:?}");
}
