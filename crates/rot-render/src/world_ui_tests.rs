use super::*;
use crate::particle_probe::Harness;
use crate::{maintain_assets, render_viewport_draw_frame, NavigationOptions, Resources};
use rot_scene::component_scene::{
    CameraClip, Component, ComponentInstance, ComponentScene, ObjectNode, TransformCameraPose,
    TransformProjection,
};
use rot_scene::game_ui::{
    world::{UiFaceCamera, UiWorldCanvas},
    UiCanvas,
};
use rot_scene::{particles, BackgroundColor, Object, Scene, SceneDrawFrame, Session, Transform};
use std::collections::BTreeMap;

type Content = Box<dyn Fn(&egui::Painter, egui::Rect, &str) + Send>;

/// Paints canvases by their object's ID, and counts how often.
struct Painter {
    context: egui::Context,
    revision: u64,
    asked: Vec<usize>,
    painted: Vec<String>,
    content: Content,
}

impl Painter {
    fn new(
        content: impl Fn(&egui::Painter, egui::Rect, &str) + Send + 'static,
    ) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            context: egui::Context::default(),
            revision: 0,
            asked: Vec::new(),
            painted: Vec::new(),
            content: Box::new(content),
        }))
    }
}

impl WorldUiPainter for Painter {
    fn revision(&mut self, _: &UiWorldFrame, canvas: usize, _: [u32; 2]) -> u64 {
        self.asked.push(canvas);
        self.revision
    }

    fn paint(&mut self, frame: &UiWorldFrame, cells: &[WorldUiCell]) -> WorldUiMeshes {
        let mut output = self.context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(4096.0, 4096.0),
                )),
                ..Default::default()
            },
            |ui| {
                for cell in cells {
                    let object = &frame.plan.canvases[cell.canvas].object;
                    (self.content)(&ui.painter().with_clip_rect(cell.rect), cell.rect, object);
                    self.painted.push(object.clone());
                }
            },
        );
        WorldUiMeshes {
            primitives: self
                .context
                .tessellate(std::mem::take(&mut output.shapes), 1.0),
            textures: std::mem::take(&mut output.textures_delta),
        }
    }
}

fn node(id: &str, parent: Option<&str>, transform: Transform, kinds: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        transform,
        enabled: true,
        components: kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

fn pose(transform: Transform, id: &str, canvas: UiWorldCanvas, sort_order: i32) -> ObjectNode {
    node(
        id,
        None,
        transform,
        vec![Component::UiCanvas(UiCanvas {
            sort_order,
            world: Some(canvas),
            ..Default::default()
        })],
    )
}

fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform {
        translation: [x, y, z],
        ..Default::default()
    }
}

fn sized(width: f32, height: f32) -> UiWorldCanvas {
    UiWorldCanvas {
        size: [width, height],
        pixels_per_metre: 64.0,
        ..Default::default()
    }
}

fn frame(source: Scene, canvases: Vec<ObjectNode>) -> SceneDrawFrame {
    let look = (source.background, source.post_process.clone(), source.fog);
    let mut scene = ComponentScene::from_legacy(&Session::new(source).unwrap()).unwrap();
    (scene.background, scene.post_process, scene.fog) = look;
    // A canvas with nothing on it is not drawn. The painter decides what
    // these show.
    for canvas in canvases {
        let label = node(
            &format!("{}-label", canvas.id),
            Some(&canvas.id),
            Default::default(),
            vec![
                Component::UiRect(Default::default()),
                Component::UiText(Default::default()),
            ],
        );
        scene.objects.extend([canvas, label]);
    }
    scene.validate().unwrap();
    rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

fn scene(hdr: bool, background: [f64; 3]) -> Scene {
    let mut scene = Scene::empty("world-canvas");
    scene.background = Some(BackgroundColor::new(background).unwrap());
    if hdr {
        scene.display = rot_scene::DisplayProfile::SurfaceHdr {
            exposure_stops: 0.0,
        };
    }
    scene
}

fn cube(scene: &mut Scene, id: &str, at: [f32; 3], scale: [f32; 3], color: [f32; 4]) {
    let mut cube = Object::cube(id, None);
    cube.transform.translation = at;
    cube.transform.scale = scale;
    cube.color = color;
    if color[3] < 1.0 {
        cube.color[3] = 1.0;
        cube.material = Some("glass".into());
        scene.materials.insert(
            "glass".into(),
            rot_scene::OpaqueMaterial {
                alpha_mode: rot_scene::AlphaMode::Blend,
                opacity: color[3],
                ..Default::default()
            },
        );
    }
    scene.objects.push(cube);
}

/// The view of `Harness::draw`: 3 metres tall, from 5 metres away.
fn camera(projection: TransformProjection) -> TransformCameraPose {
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

const FLAT: TransformProjection = TransformProjection::Orthographic { vertical_size: 3.0 };

fn draw(
    harness: &Harness,
    frame: &SceneDrawFrame,
    painter: &Arc<Mutex<Painter>>,
    pose: TransformCameraPose,
) -> Vec<u8> {
    maintain_assets(&harness.render, &harness.context).unwrap();
    let painter: Arc<Mutex<dyn WorldUiPainter>> = painter.clone();
    let mut navigation = NavigationOptions {
        show_controls: false,
        player_view: true,
        // Lit, with exposure and tone mapping, when no mesh needs a light.
        shading_mode: if frame.scene().objects.is_empty() {
            crate::ShadingMode::Lit
        } else {
            crate::ShadingMode::Unlit
        },
        world_ui: Some(WorldUi::new(painter)),
        ..Default::default()
    };
    harness.composite(true, |ui| {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let mut surface = crate::allocate_viewport(ui, frame.scene(), &[], &mut navigation);
            surface.allow_solid_sdr();
            surface.set_transform_camera(Some(pose));
            render_viewport_draw_frame(
                ui,
                frame,
                &[],
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut navigation,
                surface,
            );
        });
    })
}

fn stats(harness: &Harness) -> WorldUiStats {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    resources.shared.world_ui.as_ref().unwrap().stats()
}

fn fill(color: egui::Color32) -> impl Fn(&egui::Painter, egui::Rect, &str) + Send {
    move |painter, rect, _| {
        painter.rect_filled(rect, 0.0, color);
    }
}

fn near(found: [i32; 3], expected: [i32; 3], error: i32) -> bool {
    found
        .iter()
        .zip(expected)
        .all(|(found, expected)| (found - expected).abs() <= error)
}

#[test]
fn every_canvas_gets_its_own_aligned_cell() {
    let sizes: Vec<[u32; 2]> = (0..90)
        .map(|index| [40 + (index * 37) % 300, 8 + (index * 53) % 190])
        .chain([
            [2048, 2048],
            [2048, 1],
            [1, 700],
            [2048, 2048],
            [2048, 2048],
        ])
        .collect();
    let mut dirty: Vec<_> = sizes.iter().copied().enumerate().collect();
    let mut seen = vec![false; sizes.len()];
    let mut batches = 0;
    while !dirty.is_empty() {
        let (cells, [width, height]) = pack(&mut dirty);
        assert!(!cells.is_empty(), "each picture takes at least one canvas");
        assert!(width <= MAX_SCRATCH && height <= MAX_SCRATCH);
        for (index, cell) in cells.iter().enumerate() {
            assert!(!std::mem::replace(&mut seen[cell.canvas], true));
            let size = sizes[cell.canvas];
            assert_eq!(cell.rect.size(), egui::vec2(size[0] as f32, size[1] as f32));
            assert!(cell.rect.max.x <= width as f32 && cell.rect.max.y <= height as f32);
            // Down to its smallest level, no texel is shared.
            let step = 1u32 << (level_count(size) - 1);
            for side in [cell.rect.min.x, cell.rect.min.y] {
                assert_eq!(side as u32 % step, 0, "{size:?} at {:?}", cell.rect);
            }
            for other in &cells[index + 1..] {
                let overlap = cell.rect.intersect(other.rect);
                assert!(!overlap.is_positive(), "{:?} {:?}", cell.rect, other.rect);
            }
        }
        batches += 1;
    }
    assert!(seen.iter().all(|seen| *seen));
    assert!(batches <= 3, "{batches}");
}

#[test]
fn levels_stop_at_one_pixel_and_their_bytes_add_up() {
    assert_eq!(level_count([640, 360]), 8);
    assert_eq!(level_count([100, 1]), 1);
    assert_eq!(level_count([64, 5]), 3);
    assert_eq!(picture_bytes([4, 4], 3), (16 + 4 + 1) * 4);
}

#[test]
fn a_view_draws_only_the_canvases_it_can_see_and_farthest_first() {
    let canvases = vec![
        pose(at(0.0, 0.0, 2.0), "near", sized(1.0, 1.0), 0),
        pose(at(0.0, 0.0, -2.0), "far", sized(1.0, 1.0), 0),
        pose(at(40.0, 0.0, 0.0), "beside", sized(1.0, 1.0), 0),
        pose(at(0.0, 0.0, 9.0), "behind", sized(1.0, 1.0), 0),
        pose(
            Transform {
                rotation: [0.0, std::f32::consts::PI, 0.0],
                ..at(0.5, 0.0, 0.0)
            },
            "turned",
            sized(1.0, 1.0),
            0,
        ),
    ];
    let frame = frame(scene(false, [0.0; 3]), canvases);
    let painter: Arc<Mutex<dyn WorldUiPainter>> = Painter::new(fill(egui::Color32::RED));
    let painter = WorldUi::new(painter);
    let projection = Mat4::perspective_rh(1.0, 1.0, 0.1, 100.0);
    let view = Mat4::look_to_rh(Vec3::new(0.0, 0.0, 5.0), -Vec3::Z, Vec3::Y);
    let shown = |skip: &str| {
        let draws = draws(
            frame.ui_world(),
            Some(&painter),
            projection * view,
            [0.0, 0.0, 5.0, 1.0],
            |owner| owner == skip,
            |world| world.distance_squared(Vec3::new(0.0, 0.0, 5.0)),
        )
        .unwrap();
        (0..draws.draws.len())
            .map(|draw| draws.object(draw).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(""), ["far", "near"]);
    // As a camera leaves out a layer.
    assert_eq!(shown("far"), ["near"]);
}

#[test]
fn the_scene_view_selects_frames_and_outlines_a_canvas() {
    let turned = Transform {
        rotation: [0.0, std::f32::consts::PI, 0.0],
        ..at(3.0, 0.0, 0.0)
    };
    let canvases = vec![
        pose(at(0.0, 1.0, 0.0), "sign", sized(2.0, 1.0), 0),
        pose(at(0.0, 1.0, -1.0), "hidden", sized(2.0, 1.0), 0),
        pose(turned, "back", sized(1.0, 1.0), 0),
    ];
    let frame = frame(scene(false, [0.0; 3]), canvases);
    let meshes = BTreeMap::new();
    let projection = Mat4::perspective_rh(1.0, 1.0, 0.1, 100.0);
    let view = Mat4::look_to_rh(Vec3::new(0.0, 0.0, 8.0), -Vec3::Z, Vec3::Y);
    let view_projection = projection * view;
    let pick = |at: Vec3| {
        let ndc = view_projection.project_point3(at);
        let draw = crate::DrawScene::from_frame(&frame);
        crate::pick(draw, &meshes, view_projection, ndc.x, ndc.y)
    };
    assert_eq!(pick(Vec3::new(0.9, 1.4, 0.0)).as_deref(), Some("sign"));
    assert_eq!(pick(Vec3::new(1.1, 1.4, 0.0)), None);
    assert_eq!(
        pick(Vec3::new(3.0, 0.0, 0.0)),
        None,
        "its back shows nothing"
    );

    let framed = |id: &str| {
        let ids = [id].into();
        crate::component_preview::framed_camera_in_frame(
            &frame,
            &ids,
            std::iter::empty(),
            &meshes,
            1.0,
            None,
        )
    };
    let target = framed("sign").unwrap().target;
    assert!((target[1] - 1.0).abs() < 1e-3, "{target:?}");
    assert!(framed("nothing").is_none());

    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0));
    let world = frame.ui_world().unwrap();
    let lines = edges(world, view_projection, rect, |id| id == "sign");
    assert_eq!(lines.len(), 4);
    let corner = view_projection.project_point3(Vec3::new(-1.0, 0.5, 0.0));
    let corner = egui::pos2(corner.x + 1.0, 1.0 - corner.y) * 50.0;
    assert!(lines[0][0].distance(corner) < 0.01, "{lines:?}");
}

#[test]
#[ignore = "offscreen Vulkan readback of canvases in the world"]
fn world_canvas_gpu_probe() {
    let red = [255, 0, 0];
    for samples in [1, 4] {
        let harness = Harness::new([256, 192], samples);
        let painter = Painter::new(fill(egui::Color32::RED));

        // A wall in front of the left half, and one behind.
        let mut walls = scene(false, [0.0, 0.25, 0.0]);
        cube(
            &mut walls,
            "wall",
            [-1.0, 0.0, 1.0],
            [1.0, 2.0, 0.1],
            [0.0, 0.0, 1.0, 1.0],
        );
        cube(
            &mut walls,
            "back",
            [0.0, 0.0, -1.0],
            [3.0, 2.0, 0.1],
            [1.0; 4],
        );
        let half = frame(
            walls,
            vec![pose(at(0.0, 0.0, 0.0), "panel", sized(2.0, 1.0), 0)],
        );
        let image = draw(&harness, &half, &painter, camera(FLAT));
        assert_eq!(
            harness.pixel(&image, -0.75, 0.0),
            [0, 0, 255],
            "the wall hides it"
        );
        assert_eq!(harness.pixel(&image, -0.4, 0.0), red);
        assert_eq!(harness.pixel(&image, 0.9, 0.4), red);
        assert_eq!(
            harness.pixel(&image, 1.1, 0.0),
            [255; 3],
            "its right side is at 1 metre"
        );
        assert_eq!(
            harness.pixel(&image, 0.5, 0.6),
            [255; 3],
            "its top is at half a metre"
        );
        assert_eq!(stats(&harness).painted, 1);

        // Turned 60 degrees it is half as wide, and from behind it shows
        // nothing unless it is double sided, and then mirrored.
        let halves = Painter::new(|painter, rect, _| {
            let left = rect.with_max_x(rect.center().x);
            painter.rect_filled(rect, 0.0, egui::Color32::BLUE);
            painter.rect_filled(left, 0.0, egui::Color32::RED);
        });
        let turned = |degrees: f32, double_sided| {
            frame(
                scene(false, [0.0, 1.0, 0.0]),
                vec![pose(
                    Transform {
                        rotation: [0.0, degrees.to_radians(), 0.0],
                        ..Default::default()
                    },
                    "panel",
                    UiWorldCanvas {
                        double_sided,
                        ..sized(2.0, 1.0)
                    },
                    0,
                )],
            )
        };
        let image = draw(&harness, &turned(60.0, false), &halves, camera(FLAT));
        let green = [0, 255, 0];
        assert_eq!(harness.pixel(&image, -0.3, 0.0), red);
        assert_eq!(harness.pixel(&image, 0.3, 0.0), [0, 0, 255]);
        assert_eq!(harness.pixel(&image, 0.6, 0.0), green);
        let image = draw(&harness, &turned(180.0, false), &halves, camera(FLAT));
        assert_eq!(harness.pixel(&image, 0.5, 0.0), green);
        let image = draw(&harness, &turned(180.0, true), &halves, camera(FLAT));
        assert_eq!(harness.pixel(&image, 0.5, 0.0), red);
        assert_eq!(harness.pixel(&image, -0.5, 0.0), [0, 0, 255]);

        // The nearer end of a turned canvas is taller in perspective.
        let eye = camera(TransformProjection::Perspective {
            vertical_fov_degrees: 33.4,
        });
        let image = draw(&harness, &turned(60.0, false), &halves, eye);
        let height = |x: f32| {
            (-88..88)
                .filter(|y| harness.pixel(&image, x, *y as f32 / 60.0) != green)
                .count()
        };
        assert!(
            height(-0.45) > height(0.4) + 6,
            "{} {}",
            height(-0.45),
            height(0.4)
        );

        // Face Camera turns it to this camera whatever its object does.
        let facing = frame(
            scene(false, [0.0, 1.0, 0.0]),
            vec![pose(
                Transform {
                    rotation: [0.0, 75f32.to_radians(), 0.0],
                    ..Default::default()
                },
                "panel",
                UiWorldCanvas {
                    face_camera: UiFaceCamera::Full,
                    ..sized(2.0, 1.0)
                },
                0,
            )],
        );
        let image = draw(&harness, &facing, &halves, camera(FLAT));
        assert_eq!(harness.pixel(&image, -0.95, 0.45), red);
        assert_eq!(harness.pixel(&image, 0.95, -0.45), [0, 0, 255]);
    }
}

fn smoke(z: f32) -> Arc<particles::ParticleFrame> {
    let position = [0.6, 0.0, z];
    Arc::new(particles::ParticleFrame {
        particles: vec![particles::DrawParticle {
            position,
            size: 0.5,
            color: [0.0, 0.0, 1.0, 0.5],
        }],
        systems: vec![particles::DrawParticleSystem {
            count: 1,
            center: position,
            ..Default::default()
        }],
        ..Default::default()
    })
}

#[test]
#[ignore = "offscreen Vulkan order of canvases among transparent draws"]
fn world_canvas_order_gpu_probe() {
    let harness = Harness::new([256, 192], 4);
    let painter = Painter::new(fill(egui::Color32::RED));
    // Green glass on the left and blue smoke on the right of a red canvas.
    let shot = |glass: f32, particle: f32, order: i32| {
        let mut source = scene(true, [0.0; 3]);
        cube(
            &mut source,
            "pane",
            [-0.6, 0.0, glass],
            [0.6, 0.6, 0.02],
            [0.0, 1.0, 0.0, 0.5],
        );
        let mut frame = frame(
            source,
            vec![pose(at(0.0, 0.0, 0.0), "panel", sized(2.0, 1.0), order)],
        );
        frame.set_particles(Some(smoke(particle)));
        let image = draw(&harness, &frame, &painter, camera(FLAT));
        (
            harness.pixel(&image, -0.6, 0.0),
            harness.pixel(&image, 0.6, 0.0),
        )
    };
    let (glass, smoke) = shot(1.0, 1.0, 0);
    eprintln!("in front: glass {glass:?} smoke {smoke:?}");
    assert!(glass[1] > 100 && smoke[2] > 100, "both cover the canvas");
    let (glass, smoke) = shot(-1.0, -1.0, 0);
    eprintln!("behind: glass {glass:?} smoke {smoke:?}");
    assert!(glass[1] < 12 && smoke[2] < 12, "the canvas covers both");
    let (glass, smoke) = shot(1.0, 1.0, 1);
    assert!(
        glass[1] < 12 && smoke[2] < 12,
        "a higher Sort Order is on top"
    );
    let (glass, smoke) = shot(-1.0, -1.0, -1);
    assert!(glass[1] > 100 && smoke[2] > 100, "a lower one is under");
}

const WORDS: &str = "Open the door\nPress E or click";

fn words(painter: &egui::Painter, rect: egui::Rect) {
    painter.text(
        rect.min + egui::vec2(20.0, 30.0),
        egui::Align2::LEFT_TOP,
        WORDS,
        egui::FontId::proportional(22.0),
        egui::Color32::WHITE,
    );
}

#[test]
#[ignore = "offscreen Vulkan comparison of canvas text with the screen's"]
fn world_canvas_text_gpu_probe() {
    // Four by three metres at 64 pixels a metre is one texel per pixel.
    let size = [256, 192];
    for (hdr, tonemapper, white) in [
        (false, None, 255),
        (true, Some(rot_scene::Tonemapper::None), 255),
        (true, None, 240),
    ] {
        for panel in [Some(egui::Color32::from_rgb(30, 60, 90)), None] {
            // As a window: Game UI blends in gamma space there.
            let harness = Harness::with_format(size, 1, PAINTED);
            let mut source = scene(hdr, [0.2, 0.05, 0.4]);
            if hdr {
                let tonemapper = tonemapper.unwrap_or_default();
                source.post_process = Some(rot_scene::PostProcess {
                    grading: rot_scene::ColorGradingSettings {
                        tonemapper,
                        ..Default::default()
                    },
                    anti_aliasing: rot_scene::AntiAliasing::Off,
                    ..Default::default()
                });
            }
            let content = move |painter: &egui::Painter, rect: egui::Rect| {
                if let Some(panel) = panel {
                    painter.rect_filled(rect, 0.0, panel);
                }
                words(painter, rect);
            };
            let painter = Painter::new(move |painter, rect, _| content(painter, rect));
            let world = frame(
                source.clone(),
                vec![pose(at(0.0, 0.0, 0.0), "panel", sized(4.0, 3.0), 0)],
            );
            let world = draw(&harness, &world, &painter, camera(FLAT));
            let empty = frame(source, Vec::new());
            let mut navigation = NavigationOptions {
                show_controls: false,
                player_view: true,
                ..Default::default()
            };
            let screen = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut surface =
                        crate::allocate_viewport(ui, empty.scene(), &[], &mut navigation);
                    surface.set_transform_camera(Some(camera(FLAT)));
                    let rect = ui.max_rect();
                    render_viewport_draw_frame(
                        ui,
                        &empty,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut navigation,
                        surface,
                    );
                    content(ui.painter(), rect);
                });
            });
            let errors: Vec<i32> = world
                .iter()
                .zip(&screen)
                .map(|(world, screen)| (i32::from(*world) - i32::from(*screen)).abs())
                .collect();
            let most = *errors.iter().max().unwrap();
            let mean = errors.iter().sum::<i32>() as f64 / errors.len() as f64;
            let brightest = i32::from(*world.iter().step_by(4).max().unwrap());
            eprintln!(
                "hdr {hdr} tonemapper {tonemapper:?} panel {}: most {most} mean {mean:.3} \
                 white {brightest}",
                panel.is_some()
            );
            assert!((brightest - white).abs() <= 2, "white is {brightest}");
            if white == 255 {
                assert!(most <= if panel.is_some() { 2 } else { 60 }, "{most}");
            }
        }
    }
}

#[test]
#[ignore = "offscreen Vulkan check of what an unchanged canvas costs"]
fn world_canvas_unchanged_gpu_probe() {
    let harness = Harness::new([256, 192], 1);
    let painter = Painter::new(fill(egui::Color32::RED));
    let bars = |count: usize| {
        frame(
            scene(false, [0.0; 3]),
            (0..count)
                .map(|index| {
                    let x = (index % 10) as f32 * 0.3 - 1.35;
                    let y = (index / 10) as f32 * 0.25 - 1.0;
                    pose(at(x, y, 0.0), &format!("bar-{index}"), sized(0.25, 0.1), 0)
                })
                .collect(),
        )
    };
    let twenty = bars(20);
    draw(&harness, &twenty, &painter, camera(FLAT));
    let first = stats(&harness);
    assert_eq!((first.painted, first.batches, first.pictures), (20, 1, 20));
    for _ in 0..3 {
        draw(&harness, &twenty, &painter, camera(FLAT));
    }
    assert_eq!(stats(&harness), first, "still canvases paint nothing");
    painter.lock().unwrap().revision += 1;
    draw(&harness, &twenty, &painter, camera(FLAT));
    let second = stats(&harness);
    assert_eq!((second.painted, second.batches), (40, 2));
    // Out of view a canvas is not asked, and loses its picture in time.
    painter.lock().unwrap().asked.clear();
    let mut away = camera(FLAT);
    away.eye[0] = 50.0;
    draw(&harness, &twenty, &painter, away);
    assert!(painter.lock().unwrap().asked.is_empty());
    assert_eq!(stats(&harness).pictures, 20);
    for _ in 0..KEEP_FRAMES {
        draw(&harness, &twenty, &painter, away);
    }
    let gone = stats(&harness);
    assert_eq!((gone.pictures, gone.bytes), (0, 0));
    // A removed one goes the same way while the others stay.
    draw(&harness, &twenty, &painter, camera(FLAT));
    for _ in 0..KEEP_FRAMES {
        draw(&harness, &bars(5), &painter, camera(FLAT));
    }
    assert_eq!(stats(&harness).pictures, 5);
    // A painter that is gone takes its pictures along.
    drop(painter);
    let other = Painter::new(fill(egui::Color32::BLUE));
    draw(&harness, &bars(1), &other, camera(FLAT));
    draw(&harness, &bars(1), &other, camera(FLAT));
    assert_eq!(stats(&harness).pictures, 1);
    assert!(near(
        harness.pixel(&draw(&harness, &bars(1), &other, camera(FLAT)), -1.35, -1.0),
        [0, 0, 255],
        1
    ));
}

#[test]
#[ignore = "offscreen Vulkan check of fog in front of a canvas"]
fn world_canvas_fog_gpu_probe() {
    let harness = Harness::new([256, 192], 1);
    // White on the left half, nothing on the right.
    let painter = Painter::new(|painter, rect, _| {
        let left = rect.with_max_x(rect.center().x);
        painter.rect_filled(left, 0.0, egui::Color32::WHITE);
    });
    let shot = |canvas: bool| {
        let mut source = scene(true, [0.0; 3]);
        source.fog = Some(rot_scene::Fog {
            mode: rot_scene::FogMode::Linear,
            color: [0.0, 0.0, 1.0],
            start: 0.0,
            end: 10.0,
            max_opacity: 1.0,
            ..Default::default()
        });
        source.post_process = Some(rot_scene::PostProcess {
            grading: rot_scene::ColorGradingSettings {
                tonemapper: rot_scene::Tonemapper::None,
                ..Default::default()
            },
            ..Default::default()
        });
        cube(
            &mut source,
            "back",
            [0.0, 0.0, -1.0],
            [3.0, 2.0, 0.1],
            [1.0, 0.0, 0.0, 1.0],
        );
        let panel = pose(at(0.0, 0.0, 0.0), "panel", sized(2.0, 1.0), 0);
        let frame = frame(source, canvas.then_some(panel).into_iter().collect());
        draw(&harness, &frame, &painter, camera(FLAT))
    };
    let (with, without) = (shot(true), shot(false));
    let found = harness.pixel(&with, -0.5, 0.0);
    // Five of ten metres: half white light, half the fog's blue.
    assert!(near(found, [188, 188, 255], 2), "{found:?}");
    let clear = harness.pixel(&with, 0.5, 0.0);
    assert_eq!(
        clear,
        harness.pixel(&without, 0.5, 0.0),
        "fog adds nothing where it is clear"
    );
}
