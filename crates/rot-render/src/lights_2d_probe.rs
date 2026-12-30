//! Light 2Ds and Lit sprites through the Game entry point: every kind of
//! light, overlaps, Sorting Order limits, tilemaps, see-through edges, both
//! displays, both sample counts, both cameras, split screen, a render
//! texture, a lower Render Scale, and what they cost.
use super::tests::{global, level, light, node, sprite};
use super::*;
use crate::particle_probe::Harness;
use rot_scene::camera_output::{CameraOutput, RenderTextureFormat, RenderTextureName};
use rot_scene::component_scene::{
    CameraClip, CameraView, Component, ComponentScene, ObjectNode, OrthographicClip,
    TransformCameraPose, TransformLens, TransformOrthographic, TransformProjection,
};
use rot_scene::sprite::SpriteRenderer;
use rot_scene::tilemap::Tilemap;

pub(super) const SIZE: [u32; 2] = [256, 192];
pub(super) const FLAT: TransformProjection =
    TransformProjection::Orthographic { vertical_size: 3.0 };
const HDR: rot_scene::DisplayProfile = rot_scene::DisplayProfile::SurfaceHdr {
    exposure_stops: 0.0,
};

/// A 4 by 4 picture: opaque red, green and blue quarters and one that is
/// half see-through white.
fn picture() -> Arc<rot_assets::Texture> {
    let mut bytes = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            bytes.extend(match (x < 2, y < 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 255, 128],
            });
        }
    }
    let mip = |edge: u32, bytes: Vec<u8>| rot_assets::TextureMip {
        width: edge,
        height: edge,
        bytes,
    };
    let texture = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 4,
        height: 4,
        mips: vec![mip(4, bytes), mip(2, vec![128; 16]), mip(1, vec![128; 4])],
    };
    rot_assets::validate_texture(&texture).unwrap();
    Arc::new(texture)
}

pub(super) fn pose(projection: TransformProjection) -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection,
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

#[derive(Clone)]
pub(super) struct Shot {
    /// None draws the scene's own cameras.
    pub(super) camera: Option<TransformCameraPose>,
    pub(super) render_scale: f64,
    pub(super) shading: ShadingMode,
    pub(super) receipt: Option<profiler::Receipt>,
    pub(super) atlases: Option<Arc<rot_assets::AtlasMap>>,
    pub(super) meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
}

pub(super) fn shot() -> Shot {
    Shot {
        camera: Some(pose(FLAT)),
        render_scale: 1.0,
        shading: ShadingMode::Lit,
        receipt: None,
        atlases: None,
        meshes: BTreeMap::new(),
    }
}

/// Draw the Game view until it paints, and return its pixels.
fn draw(harness: &Harness, scene: &ComponentScene, shot: &Shot) -> Vec<u8> {
    scene.validate().unwrap();
    let frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    let textures = [("picture".to_owned(), picture())].into();
    draw_frame(harness, &frame, &textures, shot)
}

pub(super) fn draw_frame(
    harness: &Harness,
    frame: &rot_scene::SceneDrawFrame,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    shot: &Shot,
) -> Vec<u8> {
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(shot.receipt.is_none(), |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    shading_mode: shot.shading,
                    profiler: shot.receipt.clone(),
                    atlases: shot.atlases.clone(),
                    ..Default::default()
                };
                if shot.render_scale != 1.0 {
                    navigation.quality = rot_scene::quality::ResolvedQuality {
                        render_scale: rot_scene::quality::RenderScale::new(shot.render_scale)
                            .unwrap(),
                        ..navigation.quality
                    };
                }
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                receipt = if let Some(camera) = shot.camera {
                    surface.set_transform_camera(Some(camera));
                    render_viewport_draw_frame(
                        ui,
                        frame,
                        &[],
                        &shot.meshes,
                        textures,
                        &mut navigation,
                        surface,
                    )
                } else {
                    render_game_draw_frame(
                        ui,
                        frame,
                        &[],
                        &shot.meshes,
                        textures,
                        &mut navigation,
                        surface,
                    )
                }
                .receipt;
            });
        });
        let waited = harness
            .render
            .renderer
            .write()
            .callback_resources
            .get_mut::<Resources>()
            .is_some_and(|resources| resources.surface_banks.finish_pending());
        if receipt.is_fresh_painted() && !waited {
            return pixels;
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

/// The light at a point of the sprites' plane, 0 to 1 a channel.
fn seen(harness: &Harness, pixels: &[u8], at: [f32; 2]) -> [f32; 3] {
    harness.pixel(pixels, at[0], at[1]).map(|channel| {
        let value = channel as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

#[track_caller]
fn near(found: [f32; 3], expected: [f32; 3]) {
    let off = (found.iter().zip(expected)).map(|(found, expected)| (found - expected).abs());
    assert!(off.fold(0.0, f32::max) < 0.02, "{found:?} for {expected:?}");
}

pub(super) fn metrics(harness: &Harness) -> Metrics {
    view_metrics(&harness.render, ViewKey::Game)
        .unwrap()
        .lock()
        .unwrap()
        .clone()
}

/// A white plane over the whole view.
fn wall(lit: bool) -> ObjectNode {
    sprite(
        "wall",
        [0.0; 3],
        SpriteRenderer {
            size: [8.0, 8.0],
            sorting_order: -10,
            lit,
            ..SpriteRenderer::default()
        },
    )
}

fn painted(lit: bool) -> Tilemap {
    let mut map = Tilemap {
        texture: Some("picture".into()),
        columns: 2,
        rows: 2,
        cell_size: 0.5,
        width: 2,
        height: 2,
        lit,
        ..Tilemap::default()
    };
    let cells = [(0, 0, 1), (1, 0, 2), (0, 1, 3), (1, 1, 4)];
    map.layers[0].cells = map.painted(0, cells).unwrap();
    map
}

/// Sprites and tiles that use everything a picture may: a tint, a flip, a
/// sheet cell, a turned and stretched parent, see-through parts over others.
fn gallery(lit: bool) -> Vec<ObjectNode> {
    let look = |sprite: SpriteRenderer| SpriteRenderer {
        texture: Some("picture".into()),
        lit,
        ..sprite
    };
    let mut turned = node("turned", [0.9, 0.6, 0.0], Component::Tilemap(painted(lit)));
    turned.transform.rotation = [0.0, 0.0, 0.6];
    turned.transform.scale = [1.4, 0.8, 1.0];
    let mut child = sprite(
        "child",
        [0.4, -0.9, 0.0],
        look(SpriteRenderer {
            flip_x: true,
            sorting_order: 2,
            ..SpriteRenderer::default()
        }),
    );
    child.parent = Some("turned".into());
    vec![
        wall(lit),
        sprite(
            "tinted",
            [-0.9, 0.5, 0.0],
            look(SpriteRenderer {
                color: [1.0, 0.6, 0.3, 0.7],
                sorting_order: 1,
                ..SpriteRenderer::default()
            }),
        ),
        sprite(
            "cell",
            [-0.6, -0.6, 0.2],
            look(SpriteRenderer {
                columns: 2,
                rows: 2,
                frame: 3,
                flip_y: true,
                ..SpriteRenderer::default()
            }),
        ),
        turned,
        child,
    ]
}

/// Under plain white light a Lit picture is the unlit one, pixel for pixel.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_lit_sprite_under_white_light_is_the_unlit_one_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for display in [rot_scene::DisplayProfile::LegacySdr, HDR] {
            let shown = |lit: bool, shot: &Shot| {
                let mut objects = gallery(lit);
                objects.push(light("day", [0.0; 3], global([1.0; 3])));
                let mut scene = level(objects);
                scene.display = display;
                scene.fog = Some(rot_scene::Fog {
                    color: [0.2, 0.3, 0.6],
                    ..Default::default()
                });
                let pixels = draw(&harness, &scene, shot);
                (pixels, metrics(&harness).draw_calls)
            };
            for projection in [
                FLAT,
                TransformProjection::Perspective {
                    vertical_fov_degrees: 40.0,
                },
            ] {
                let mut camera = pose(projection);
                if projection != FLAT {
                    camera.eye = [1.5, 0.5, 4.0];
                    let forward = Vec3::new(-0.3, -0.1, -0.9).normalize();
                    camera.forward = forward.to_array();
                    let side = forward.cross(Vec3::Y).normalize();
                    camera.up = side.cross(forward).to_array();
                }
                let shot = Shot {
                    camera: Some(camera),
                    ..shot()
                };
                let (unlit, unlit_calls) = shown(false, &shot);
                let (lit, lit_calls) = shown(true, &shot);
                let most = (unlit.iter().zip(&lit)).map(|(a, b)| a.abs_diff(*b)).max();
                eprintln!(
                    "GPU probe: {samples}x {display:?} {projection:?}: largest difference \
                     {most:?}, {unlit_calls} draws unlit, {lit_calls} lit"
                );
                assert!(most.unwrap() <= 1);
                assert_eq!(unlit_calls, lit_calls);
                assert!(unlit.iter().any(|channel| *channel > 100));
            }
        }
        // Other shading modes show the pictures without light.
        let flat = |lit: bool| {
            let shot = Shot {
                shading: ShadingMode::Unlit,
                ..shot()
            };
            draw(&harness, &level(gallery(lit)), &shot)
        };
        assert!(flat(true) == flat(false));
    }
}

/// Each kind of light where it is full, half, faded out and outside its
/// cone, with what two that overlap add up to.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn point_cone_and_global_lights_fall_where_they_say_gpu_probe() {
    let torch = |color: [f32; 3]| Light2d {
        color,
        intensity: 0.5,
        inner_radius: 0.4,
        outer_radius: 1.2,
        ..Light2d::default()
    };
    for (samples, render_scale) in [(1, 1.0), (4, 1.0), (1, 0.5)] {
        let harness = Harness::new(SIZE, samples);
        let shot = Shot {
            render_scale,
            ..shot()
        };
        let lit = |lights: Vec<ObjectNode>| {
            let mut objects = vec![wall(true)];
            objects.extend(lights);
            let pixels = draw(&harness, &level(objects), &shot);
            move |harness: &Harness, x: f32, y: f32| seen(harness, &pixels, [x, y])
        };
        let dark = lit(vec![]);
        near(dark(&harness, 0.0, 0.0), [0.0; 3]);
        let day = lit(vec![light("day", [0.0; 3], global([0.25, 0.5, 0.75]))]);
        near(day(&harness, -1.5, 1.2), [0.25, 0.5, 0.75]);
        let one = lit(vec![light("torch", [0.0; 3], torch([1.0; 3]))]);
        near(one(&harness, 0.0, 0.0), [0.5; 3]);
        near(one(&harness, 0.3, 0.0), [0.5; 3]);
        near(one(&harness, 0.0, 0.8), [0.25; 3]);
        near(one(&harness, -0.8, 0.0), [0.25; 3]);
        near(one(&harness, 1.0, 1.0), [0.0; 3]);
        // Red and green overlap, over a dim blue everywhere.
        let mix = lit(vec![
            light("red", [-0.5, 0.0, 0.0], torch([1.0, 0.0, 0.0])),
            light("green", [0.5, 0.0, 0.0], torch([0.0, 1.0, 0.0])),
            light("night", [0.0; 3], global([0.0, 0.0, 0.2])),
        ]);
        let between = mix(&harness, 0.0, 0.0);
        assert!((between[0] - between[1]).abs() < 0.02 && between[0] > 0.4);
        near(mix(&harness, -1.3, 0.0), [0.25, 0.0, 0.2]);
        near(mix(&harness, 0.0, 1.4), [0.0, 0.0, 0.2]);
        // A quarter cone turned to the left with its object.
        let mut beam = light(
            "beam",
            [0.5, 0.0, 0.0],
            Light2d {
                angle: 90.0,
                inner_radius: 1.5,
                outer_radius: 1.5,
                ..torch([1.0; 3])
            },
        );
        beam.transform.rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
        beam.transform.scale = [2.0, 3.0, 1.0];
        let beam = lit(vec![beam]);
        near(beam(&harness, -0.5, 0.0), [0.5; 3]);
        near(beam(&harness, -0.5, 0.4), [0.5; 3]);
        near(beam(&harness, -0.5, 1.2), [0.0; 3]);
        near(beam(&harness, 0.5, 0.8), [0.0; 3]);
        near(beam(&harness, 1.2, 0.0), [0.0; 3]);
        near(beam(&harness, -1.2, 0.0), [0.0; 3]);
    }
    // At a glance on: a perspective camera sees the disc where it lies.
    let harness = Harness::new(SIZE, 1);
    let mut camera = pose(TransformProjection::Perspective {
        vertical_fov_degrees: 2.0 * (1.5_f32 / 5.0).atan().to_degrees(),
    });
    let shot = Shot {
        camera: Some(camera),
        ..shot()
    };
    let scene = level(vec![
        wall(true),
        light("torch", [0.6, 0.0, 0.0], torch([1.0; 3])),
    ]);
    let pixels = draw(&harness, &scene, &shot);
    near(seen(&harness, &pixels, [0.6, 0.0]), [0.5; 3]);
    near(seen(&harness, &pixels, [0.6, 0.8]), [0.25; 3]);
    near(seen(&harness, &pixels, [-0.9, 0.0]), [0.0; 3]);
    // From behind, the picture and the light are mirrored together.
    camera.eye = [0.0, 0.0, -5.0];
    camera.forward = [0.0, 0.0, 1.0];
    let behind = Shot {
        camera: Some(camera),
        ..shot.clone()
    };
    let pixels = draw(&harness, &scene, &behind);
    near(seen(&harness, &pixels, [-0.6, 0.0]), [0.5; 3]);
}

/// A light reaches the Sorting Orders it names, sprites and tilemap layers
/// alike, in front of it or behind, covered or not; and leaves see-through
/// parts see-through.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_light_reaches_only_its_sorting_orders_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let square = |id: &str, at: [f32; 3], sorting_order, alpha| {
        sprite(
            id,
            at,
            SpriteRenderer {
                color: [1.0, 1.0, 1.0, alpha],
                sorting_order,
                lit: true,
                ..SpriteRenderer::default()
            },
        )
    };
    let mut tiles = Tilemap {
        cell_size: 1.0,
        width: 2,
        height: 1,
        sorting_order: 3,
        lit: true,
        ..Tilemap::default()
    };
    tiles.layers[0].cells = tiles.painted(0, [(0, 0, 1)]).unwrap();
    let mut front = rot_scene::tilemap::TileLayer::new("Front");
    front.order = 2;
    tiles.layers.push(front);
    tiles.layers[1].cells = tiles.painted(1, [(1, 0, 1)]).unwrap();
    let reach = |min_order, max_order, color| Light2d {
        min_order,
        max_order,
        ..global(color)
    };
    let scene = level(vec![
        // Nearer the camera than the light, farther, and at its depth.
        square("back", [-1.3, 0.7, -2.0], 0, 1.0),
        square("near", [0.0, 0.7, 2.0], 5, 1.0),
        square("half", [1.3, 0.7, 0.0], 0, 0.5),
        node("tiles", [-1.0, -1.2, 0.0], Component::Tilemap(tiles)),
        light("low", [0.0; 3], reach(-5, 3, [0.5, 0.0, 0.0])),
        light("high", [0.0; 3], reach(3, 5, [0.0, 0.0, 0.5])),
    ]);
    let mut scene = scene;
    scene.background = Some(rot_scene::BackgroundColor::new([0.0, 1.0, 0.0]).unwrap());
    let pixels = draw(&harness, &scene, &shot());
    let at = |x, y| seen(&harness, &pixels, [x, y]);
    near(at(-1.3, 0.7), [0.5, 0.0, 0.0]);
    near(at(0.0, 0.7), [0.0, 0.0, 0.5]);
    near(at(1.3, 0.7), [0.25, 0.5, 0.0]);
    near(at(-0.5, -0.7), [0.5, 0.0, 0.5]);
    near(at(0.5, -0.7), [0.0, 0.0, 0.5]);
    near(at(1.3, -0.7), [0.0, 1.0, 0.0]);
}

/// Scenes without a Lit sprite in view make nothing for light, and draw the
/// very pixels they drew before with a Light 2D in them.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_view_without_a_lit_sprite_costs_nothing_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let held = || {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        let view = resources.views[ViewKey::Game.index()].as_ref();
        (
            resources.shared.lights_2d.is_some(),
            view.is_some_and(|view| view.lights_2d.is_some()),
        )
    };
    let plain = draw(&harness, &level(gallery(false)), &shot());
    let plain_calls = metrics(&harness).draw_calls;
    let mut objects = gallery(false);
    objects.push(light("torch", [0.0; 3], Light2d::default()));
    let with_light = draw(&harness, &level(objects), &shot());
    assert!(plain == with_light);
    assert_eq!(metrics(&harness).draw_calls, plain_calls);
    assert_eq!(held(), (false, false));
    let mut objects = gallery(true);
    objects.push(light("torch", [0.0; 3], Light2d::default()));
    draw(&harness, &level(objects), &shot());
    assert_eq!(metrics(&harness).draw_calls, plain_calls + 1);
    assert_eq!(held(), (true, true));
    // And the view gives its texture back.
    assert!(draw(&harness, &level(gallery(false)), &shot()) == plain);
    assert_eq!(held(), (true, false));
}

/// Lit and unlit sprites, a mesh and particles' own lighting take turns in
/// one frame without reading each other's.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn three_d_lights_and_two_d_lights_keep_apart_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let cube = |id: &str, x: f32, z: f32| {
        let mut cube = node(
            id,
            [x, -0.6, z],
            Component::MeshRenderer {
                geometry: rot_scene::component_scene::Geometry::Cube,
                material: Some("glass".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                tint: [1.0; 4],
                cast_shadows: Default::default(),
                is_static: false,
            },
        );
        cube.transform.scale = [0.5; 3];
        cube
    };
    let picture = |id: &str, x: f32, z: f32, lit| {
        sprite(
            id,
            [x, 0.6, z],
            SpriteRenderer {
                size: [0.8, 0.8],
                lit,
                ..SpriteRenderer::default()
            },
        )
    };
    let sun = |intensity| {
        node(
            "sun",
            [0.0; 3],
            Component::Light {
                light_shafts: false,
                color: [1.0; 3],
                intensity,
                kind: rot_scene::LightKind::Directional {
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
            },
        )
    };
    let shown = |sun_intensity: f32, lamp: [f32; 3]| {
        let mut scene = level(vec![
            // Back to front: lit, mesh, unlit, lit, mesh.
            picture("a", -1.2, -0.4, true),
            cube("one", -0.6, -0.2),
            picture("b", 0.0, 0.0, false),
            picture("c", 1.2, 0.2, true),
            cube("two", 0.6, 0.4),
            sun(sun_intensity),
            light("day", [0.0; 3], global(lamp)),
        ]);
        scene.display = HDR;
        scene.materials.insert(
            "glass".into(),
            rot_scene::OpaqueMaterial {
                alpha_mode: rot_scene::AlphaMode::Blend,
                ..Default::default()
            },
        );
        let pixels = draw(&harness, &scene, &shot());
        [
            [-1.2, 0.6],
            [0.0, 0.6],
            [1.2, 0.6],
            [-0.6, -0.6],
            [0.6, -0.6],
        ]
        .map(|at| seen(&harness, &pixels, at)[0])
    };
    let [a, b, c, one, two] = shown(1.0, [0.25; 3]);
    assert!((a - c).abs() < 0.01 && a < b && one > 0.05 && (one - two).abs() < 0.01);
    let brighter = shown(3.0, [0.25; 3]);
    assert_eq!(brighter[..3], [a, b, c], "a sun changes no sprite");
    assert!(brighter[3] > one);
    let lamp = shown(1.0, [0.5; 3]);
    assert_eq!(lamp[3..], [one, two], "a Light 2D changes no mesh");
    assert!(lamp[0] > a && lamp[1] == b);
}

/// Both halves of a split screen and a camera's texture light their own
/// view.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn every_camera_adds_light_up_for_its_own_view_gpu_probe() {
    let harness = Harness::new([256, 128], 1);
    let camera = |id: &str, x: f32, output| {
        node(
            id,
            [x, 0.0, 5.0],
            Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(
                    TransformOrthographic::new(
                        2.0,
                        None,
                        OrthographicClip {
                            near: 0.1,
                            far: 100.0,
                        },
                    ),
                )),
                priority: 0,
                output: Some(output),
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        )
    };
    let half = |x, primary| CameraOutput::Viewport {
        rect: [x, 0.0, 0.5, 1.0],
        primary,
        order: 0,
    };
    let feed = RenderTextureName("feed".into());
    let mut floor = wall(true);
    floor.components[0].kind = Component::SpriteRenderer(SpriteRenderer {
        size: [40.0, 8.0],
        lit: true,
        ..SpriteRenderer::default()
    });
    let torch = |id: &str, x: f32, color| {
        light(
            id,
            [x, 0.0, 0.0],
            Light2d {
                color,
                intensity: 0.5,
                inner_radius: 0.5,
                outer_radius: 0.8,
                ..Light2d::default()
            },
        )
    };
    let mut scene = level(vec![
        floor,
        camera("left", -10.0, half(0.0, true)),
        camera("right", 10.0, half(0.5, false)),
        camera(
            "feed-camera",
            0.0,
            CameraOutput::Texture {
                name: feed.clone(),
                size: [64, 64],
                format: RenderTextureFormat::Rgba8Srgb,
                excluded_objects: vec!["monitor".into()],
            },
        ),
        torch("red", -10.0, [1.0, 0.0, 0.0]),
        torch("blue", 10.0, [0.0, 0.0, 1.0]),
        torch("green", 0.0, [0.0, 1.0, 0.0]),
    ]);
    let mut monitor = node(
        "monitor",
        [-10.0, 0.7, 1.0],
        Component::MeshRenderer {
            geometry: rot_scene::component_scene::Geometry::Cube,
            material: Some("monitor".into()),
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            tint: [1.0; 4],
            cast_shadows: Default::default(),
            is_static: false,
        },
    );
    monitor.transform.scale = [0.5, 0.5, 0.1];
    scene.objects.push(monitor);
    scene.materials.insert(
        "monitor".into(),
        rot_scene::OpaqueMaterial {
            response: rot_scene::MaterialResponse::Unlit,
            base_color_render_texture: Some(feed),
            ..Default::default()
        },
    );
    let shot = Shot {
        camera: None,
        ..shot()
    };
    // The texture is a frame behind the first view that shows it.
    draw(&harness, &scene, &shot);
    let pixels = draw(&harness, &scene, &shot);
    let at = |x: usize, y: usize| {
        let index = (y * 256 + x) * 4;
        [0, 1, 2].map(|channel| i32::from(pixels[index + channel]))
    };
    let lit = 188;
    let close = |found: [i32; 3], expected: [i32; 3]| {
        assert!(
            found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 8),
            "{found:?} for {expected:?}"
        );
    };
    close(at(64, 64), [lit, 0, 0]);
    close(at(192, 64), [0, 0, lit]);
    close(at(4, 64), [0; 3]);
    close(at(252, 64), [0; 3]);
    // The monitor shows the light around the third camera, and none there.
    close(at(64, 19), [0, lit, 0]);
}

/// Frame time and draw calls of 2,000 sprites in a 1080p view with none, 1,
/// 16 and 64 lights, and of the same sprites unlit.
#[test]
#[ignore = "benchmark: 2D lights at 1920x1080 on a GPU"]
fn light_2d_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    eprintln!(
        "{:?} {} ({}), 1920x1080, 1x, {} build; load {}",
        info.backend,
        info.name,
        info.driver_info,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim()
    );
    let median = |values: &[f64]| {
        let mut values = values.to_vec();
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
    };
    for (lit, count) in [(false, 0), (true, 0), (true, 1), (true, 16), (true, 64)] {
        let mut objects: Vec<_> = (0..2000)
            .map(|index| {
                let (column, row) = (index % 50, index / 50);
                sprite(
                    &format!("s{index:04}"),
                    [column as f32 * 0.1 - 2.5, row as f32 * 0.07 - 1.4, 0.0],
                    SpriteRenderer {
                        texture: Some("picture".into()),
                        size: [0.2, 0.2],
                        lit,
                        ..SpriteRenderer::default()
                    },
                )
            })
            .collect();
        for index in 0..count {
            let turn = index as f32 * 0.7;
            objects.push(light(
                &format!("l{index:02}"),
                [turn.cos() * 1.8, turn.sin(), 0.0],
                Light2d {
                    outer_radius: 0.8,
                    ..Light2d::default()
                },
            ));
        }
        let scene = level(objects);
        let plan = Instant::now();
        let frame =
            rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default())
                .unwrap();
        let planned = plan.elapsed().as_secs_f64() * 1e6;
        let textures = [("picture".to_owned(), picture())].into();
        let (mut lights, mut span, mut whole) = (Vec::new(), Vec::new(), Vec::new());
        for step in 0..50 {
            let receipt = profiler::Receipt::default();
            let shot = Shot {
                receipt: Some(receipt.clone()),
                ..shot()
            };
            let start = Instant::now();
            draw_frame(&harness, &frame, &textures, &shot);
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            if step < 10 {
                continue;
            }
            whole.push(start.elapsed().as_secs_f64() * 1e6);
            let passes = receipt.sample().passes;
            lights.extend(passes.get(GpuPass::Lights2d));
            span.extend(passes.span_us);
        }
        eprintln!(
            "lit {lit}, {count:>2} lights: {} draw calls, light passes {:.0} us, all passes \
             {:.0} us, frame to idle {:.0} us (scene plan {planned:.0} us)",
            metrics(&harness).draw_calls,
            median(&lights),
            median(&span),
            median(&whole)
        );
    }
}
