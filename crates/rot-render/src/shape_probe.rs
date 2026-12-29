//! Blend shapes on the GPU against the same vertices worked out on the CPU:
//! the colour, the shadow and the motion vectors of one shape, two shapes
//! and a skinned mesh, in every kind of scene pipeline.
use super::{particle_probe::Harness, *};
use rot_assets::MeshShape;
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    post_effects::{MotionBlurQuality, MotionBlurSettings},
    AlphaMode, AntiAliasing, CastShadows, DisplayProfile, Light, LightKind, Lighting,
    OpaqueMaterial, PostProcess, ShadowCastRows, ShapeRows, ShapeWeights, SunShadow,
};

const SIZE: [u32; 2] = [256, 192];
const TICK: f32 = 1.0 / 60.0;
/// Quads along one side of the patch, enough for several words of the lists
/// that say which vertices a shape moves.
const SIDE: usize = 12;

const HDR: DisplayProfile = DisplayProfile::SurfaceHdr {
    exposure_stops: 0.0,
};

/// What a shape adds to the position and normal at a point, if it moves it.
type Change = dyn Fn([f32; 3]) -> Option<([f32; 3], [f32; 3])>;

/// A 2 m patch facing +Z whose shapes bulge half of it, push its top out and
/// slide all of it. The first two move only some of the vertices and turn
/// their normals; between them they move some twice.
fn patch() -> rot_assets::Mesh {
    patch_of(SIDE)
}

/// The patch with this many quads along a side.
fn patch_of(side: usize) -> rot_assets::Mesh {
    let point = |at: usize| at as f32 / side as f32 * 2.0 - 1.0;
    let mut text = String::new();
    for y in 0..=side {
        for x in 0..=side {
            text += &format!("v {} {} 0\n", point(x), point(y));
        }
    }
    let row = side + 1;
    for y in 0..side {
        for x in 0..side {
            let corner = y * row + x + 1;
            text += &format!(
                "f {corner} {} {}\nf {corner} {} {}\n",
                corner + 1,
                corner + row + 1,
                corner + row + 1,
                corner + row
            );
        }
    }
    let mut mesh = rot_assets::parse_obj(text.as_bytes()).unwrap();
    let shape = |name: &str, change: &Change| {
        let mut shape = MeshShape {
            name: name.into(),
            vertices: Vec::new(),
            positions: Vec::new(),
            normals: Vec::new(),
        };
        for (index, vertex) in mesh.vertices.iter().enumerate() {
            if let Some((position, normal)) = change(vertex.position) {
                shape.vertices.push(index as u32);
                shape.positions.push(position);
                shape.normals.push(normal);
            }
        }
        shape
    };
    let shapes = vec![
        shape("Bulge", &|[x, y, _]| {
            (x > 0.1).then_some(([0.3 * x, 0.4 * y, 0.5 * x], [0.8 * x, 0.3 * y, 0.0]))
        }),
        shape("Raise", &|[_, y, _]| {
            (y > 0.4).then(|| ([-0.2, 0.7 * y, 0.2], [0.0, 0.9, 0.0]))
        }),
        shape("Slide", &|_| Some(([3.0, 0.0, 0.0], [0.0; 3]))),
        shape("Lift", &|_| Some(([0.0, 2.0, 0.0], [0.0; 3]))),
    ];
    mesh.shapes = shapes;
    mesh
}

/// `mesh` with its shapes played by hand: rest + weight x change, summed.
fn by_hand(mesh: &rot_assets::Mesh, weights: &[(&str, f32)]) -> rot_assets::Mesh {
    let mut posed = mesh.clone();
    posed.shapes.clear();
    for (index, vertex) in posed.vertices.iter_mut().enumerate() {
        let mut position = Vec3::from(vertex.position);
        let mut normal = Vec3::from(vertex.normal);
        for (name, weight) in weights {
            let shape = mesh.shape(name).unwrap();
            if let Ok(row) = shape.vertices.binary_search(&(index as u32)) {
                position += Vec3::from(shape.positions[row]) * *weight;
                normal += Vec3::from(shape.normals[row]) * *weight;
            }
        }
        vertex.position = position.into();
        vertex.normal = normal.normalize().into();
    }
    posed
}

/// Give every vertex two joints: the left side follows joint 1, the right
/// side joint 2, with a blend between.
fn skinned(mut mesh: rot_assets::Mesh) -> rot_assets::Mesh {
    mesh.skin_joints = Some(vec![[1, 2, 0, 0]; mesh.vertices.len()]);
    mesh.skin_weights = Some(
        mesh.vertices
            .iter()
            .map(|vertex| {
                let right = (vertex.position[0] + 1.0) * 0.5;
                [1.0 - right, right, 0.0, 0.0]
            })
            .collect(),
    );
    mesh
}

fn weights(weights: &[(&str, f32)]) -> ShapeWeights {
    weights.iter().copied().collect()
}

#[derive(Clone)]
struct Stage {
    scene: Scene,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    shapes: Vec<ShapeWeights>,
    casts: ShadowCastRows,
    bones: Vec<Mat4>,
    ranges: Vec<(u32, u32)>,
    selected: bool,
}

impl Stage {
    /// Patches in front of a wall, lit from the left by a sun with shadows.
    fn new(display: DisplayProfile, material: OpaqueMaterial, post: PostProcess) -> Self {
        let mut scene = Scene::empty("shape-probe");
        let light = Light {
            kind: LightKind::Directional {
                shadow: SunShadow {
                    enabled: true,
                    depth_bias_texels: 4.0,
                    normal_bias_texels: 4.0,
                    ..Default::default()
                },
            },
            ..Light::directional(None)
        };
        scene.lighting = Lighting::Authored {
            ambient: rot_scene::Ambient {
                color: [1.0; 3],
                intensity: 0.2,
            },
            lights: BTreeMap::from([("sun".to_owned(), light)]),
        };
        scene.display = display;
        scene.post_process = Some(post);
        scene.materials.insert("paint".into(), material);
        scene.materials.insert(
            "wall".into(),
            OpaqueMaterial {
                tint: [0.7; 3],
                ..Default::default()
            },
        );
        Self {
            scene,
            meshes: BTreeMap::new(),
            shapes: Vec::new(),
            casts: ShadowCastRows::default(),
            bones: Vec::new(),
            ranges: Vec::new(),
            selected: false,
        }
    }

    fn patch(
        mut self,
        mesh: impl Into<Arc<rot_assets::Mesh>>,
        at: [f32; 3],
        played: &[(&str, f32)],
    ) -> Self {
        self.object(&mesh.into(), at, played);
        self
    }

    fn object(&mut self, mesh: &Arc<rot_assets::Mesh>, at: [f32; 3], played: &[(&str, f32)]) {
        let row = self.scene.objects.len();
        let known = self
            .meshes
            .iter()
            .find(|(_, held)| Arc::ptr_eq(held, mesh))
            .map(|(id, _)| id.clone());
        let id = known.unwrap_or_else(|| format!("mesh-{row}"));
        self.meshes.insert(id.clone(), Arc::clone(mesh));
        let mut object = Object::cube(format!("patch-{row}"), None);
        object.mesh = Some(id);
        object.material = Some("paint".into());
        object.transform.translation = at;
        self.scene.objects.push(object);
        self.shapes.push(weights(played));
    }

    fn wall(mut self) -> Self {
        let mut wall = Object::cube("wall", None);
        wall.transform.translation = [0.0, 0.0, -1.2];
        wall.transform.scale = [14.0, 14.0, 0.2];
        wall.material = Some("wall".into());
        self.scene.objects.push(wall);
        self
    }

    /// The patches cast shadows and are not drawn themselves.
    fn shadows_only(mut self) -> Self {
        let mut rows = Vec::new();
        for row in 0..self.shapes.len() {
            ShadowCastRows::set_row(&mut rows, row, CastShadows::ShadowsOnly);
        }
        self.casts = ShadowCastRows::new(rows);
        self
    }

    /// The first patch follows two joints of its own.
    fn bones(mut self, bones: [Mat4; 2]) -> Self {
        self.bones = vec![Mat4::IDENTITY, bones[0], bones[1]];
        self.ranges = vec![(0, 3)];
        self.ranges.resize(self.scene.objects.len(), (0, 0));
        self
    }
}

/// One settled frame of the stage at a game time.
fn draw(harness: &Harness, stage: &Stage, time: f32) -> Vec<u8> {
    let mut rows = Vec::new();
    for (row, weights) in stage.shapes.iter().enumerate() {
        ShapeRows::set_row(&mut rows, row, weights);
    }
    let rows = ShapeRows::new(rows);
    let mut ranges = stage.ranges.clone();
    if !ranges.is_empty() {
        ranges.resize(stage.scene.objects.len(), (0, 0));
    }
    let key = if stage.selected {
        ViewKey::Scene
    } else {
        ViewKey::Game
    };
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: key,
                    show_controls: false,
                    player_view: !stage.selected,
                    lens_effects: true,
                    motion_blur: true,
                    temporal_aa: true,
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, &stage.scene, &[], &mut navigation);
                surface.set_transform_camera(Some(TransformCameraPose {
                    eye: [0.0, 0.0, 5.0],
                    forward: [0.0, 0.0, -1.0],
                    up: [0.0, 1.0, 0.0],
                    projection: TransformProjection::Perspective {
                        vertical_fov_degrees: 60.0,
                    },
                    aspect_ratio: None,
                    clip: Some(CameraClip {
                        near: 0.1,
                        far: Some(100.0),
                    }),
                }));
                let draw = DrawScene {
                    transform_camera: surface.transform_camera,
                    shader_time: time,
                    shape_rows: Some(&rows),
                    shadow_rows: Some(&stage.casts),
                    skin_matrices: &stage.bones,
                    skin_ranges: &ranges,
                    ..(&stage.scene).into()
                };
                let selected: &[&str] = if stage.selected { &["patch-0"] } else { &[] };
                receipt = render_draw_scene(
                    ui,
                    draw,
                    selected,
                    &stage.meshes,
                    &BTreeMap::new(),
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        resources.lod_fades.finish();
        if receipt.is_fresh_painted() && !resources.surface_banks.finish_pending() {
            return pixels;
        }
    }
    panic!("the view never painted a fresh image");
}

fn metrics(harness: &Harness) -> Metrics {
    view_metrics(&harness.render, ViewKey::Game)
        .unwrap()
        .lock()
        .unwrap()
        .clone()
}

fn shape_bytes(harness: &Harness) -> u64 {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    resources.shapes.bytes()
}

/// How many objects drew motion vectors in the last frame.
fn drawn_vectors(harness: &Harness) -> usize {
    let mut renderer = harness.render.renderer.write();
    let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
    let view = resources.views[ViewKey::Game.index()].as_mut().unwrap();
    view.velocity.drawn()
}

/// How many pixels of two images differ by more than `level` in a channel.
fn different(a: &[u8], b: &[u8], level: u8) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).any(|at| a[at].abs_diff(b[at]) > level))
        .count()
}

/// The GPU and the CPU round a sum of floats in their own order, so an edge
/// may fall on the other side of a pixel's centre now and then.
fn assert_same(name: &str, gpu: &[u8], cpu: &[u8], rest: &[u8]) {
    dump(&format!("{name}-gpu"), gpu);
    dump(&format!("{name}-cpu"), cpu);
    let (off, moved) = (different(gpu, cpu, 3), different(gpu, rest, 12));
    eprintln!("{name}: {off} pixels off the CPU's, {moved} moved from rest");
    assert!(moved > 150, "{name}: the shapes moved nothing");
    assert!(off <= 6, "{name}: {off} pixels differ from the CPU");
}

/// Write the image as a PPM when `ROT_SHAPE_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_SHAPE_DUMP") else {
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
    let file = format!("{}.ppm", name.replace(' ', "-"));
    std::fs::write(std::path::Path::new(&folder).join(file), bytes).unwrap();
}

const ONE: &[(&str, f32)] = &[("Bulge", 0.8)];
const TWO: &[(&str, f32)] = &[("Bulge", 0.6), ("Raise", 0.9)];

fn bend() -> [Mat4; 2] {
    [
        Mat4::from_translation(Vec3::new(-0.3, 0.1, 0.0)) * Mat4::from_rotation_z(0.2),
        Mat4::from_translation(Vec3::new(0.2, -0.2, 0.3)) * Mat4::from_rotation_y(-0.4),
    ]
}

#[test]
#[ignore = "offscreen Vulkan blend shapes against the CPU: colour, shadow, selection, batching"]
fn shape_gpu_probe() {
    let mask = OpaqueMaterial {
        alpha_mode: AlphaMode::Mask,
        double_sided: true,
        ..Default::default()
    };
    let shader = OpaqueMaterial {
        surface_shader: Some(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * (0.6 + 0.4 * step(0.0, world.y)); }"
                .into(),
        ),
        ..Default::default()
    };
    let cutout = OpaqueMaterial {
        surface_shader: Some(
            "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return step(0.0, sin(world.y * 9.0)); }"
                .into(),
        ),
        ..mask.clone()
    };
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        if samples == 1 {
            eprintln!("adapter: {}", harness.render.adapter.get_info().name);
        }
        for (kind, display, material) in [
            ("sdr", DisplayProfile::LegacySdr, OpaqueMaterial::default()),
            ("hdr", HDR, OpaqueMaterial::default()),
            ("mask", HDR, mask.clone()),
            ("shader", HDR, shader.clone()),
            ("cutout shader", HDR, cutout.clone()),
        ] {
            let stage = || Stage::new(display, material.clone(), PostProcess::default());
            for (count, played) in [("one shape", ONE), ("two shapes", TWO)] {
                for bones in [None, Some(bend())] {
                    let what = if bones.is_some() { "skinned " } else { "" };
                    let name = format!("{kind} {what}{count} {samples}x");
                    let build = |mesh: rot_assets::Mesh, played: &[(&str, f32)]| {
                        let stage = stage().patch(mesh, [0.0; 3], played).wall();
                        match bones {
                            Some(bones) => stage.bones(bones),
                            None => stage,
                        }
                    };
                    let mesh = match bones {
                        Some(_) => skinned(patch()),
                        None => patch(),
                    };
                    let gpu = build(mesh.clone(), played);
                    let cpu = build(by_hand(&mesh, played), &[]);
                    let rest = build(mesh, &[]);
                    let shot = |stage: &Stage| draw(&harness, stage, 1.0);
                    assert_same(&name, &shot(&gpu), &shot(&cpu), &shot(&rest));
                    // The shadow alone.
                    let shot = |stage: Stage| draw(&harness, &stage.shadows_only(), 1.0);
                    assert_same(
                        &format!("{name} shadow"),
                        &shot(gpu),
                        &shot(cpu),
                        &shot(rest),
                    );
                }
            }
        }
    }

    let harness = Harness::new(SIZE, 1);
    let stage = || Stage::new(HDR, OpaqueMaterial::default(), PostProcess::default());

    // A mesh whose shapes rest draws as one without shapes does, and puts
    // nothing in the shapes' buffer.
    let mut plain = patch();
    plain.shapes.clear();
    let plain = draw(&harness, &stage().patch(plain, [0.0; 3], &[]).wall(), 1.0);
    let plain_calls = metrics(&harness).draw_calls;
    let rest = draw(&harness, &stage().patch(patch(), [0.0; 3], &[]).wall(), 1.0);
    assert!(plain == rest, "a resting mesh changed the image");
    assert_eq!(metrics(&harness).draw_calls, plain_calls);
    assert_eq!(shape_bytes(&harness), 16, "resting shapes hold no memory");

    // Two objects with one mesh keep their own faces in one batch.
    let mesh = Arc::new(patch());
    let faces: [&[(&str, f32)]; 2] = [&[("Bulge", 1.0)], &[("Raise", 1.0)]];
    let pair = |rest: bool| {
        let mut stage = stage();
        for (x, played) in [-1.4, 1.4].into_iter().zip(faces) {
            stage.object(&mesh, [x, 0.0, 0.0], if rest { &[] } else { played });
        }
        stage.wall()
    };
    let rest = draw(&harness, &pair(true), 1.0);
    let rest_calls = metrics(&harness).draw_calls;
    let gpu = draw(&harness, &pair(false), 1.0);
    assert_eq!(
        metrics(&harness).draw_calls,
        rest_calls,
        "faces batch as resting objects do"
    );
    let mut cpu = stage();
    for (x, played) in [-1.4, 1.4].into_iter().zip(faces) {
        cpu.object(&Arc::new(by_hand(&mesh, played)), [x, 0.0, 0.0], &[]);
    }
    assert_same("two faces", &gpu, &draw(&harness, &cpu.wall(), 1.0), &rest);
    assert!(shape_bytes(&harness) > 16);

    // A mesh outside the view is drawn once a shape moves it inside.
    let away = [-7.0, 0.0, 0.0];
    let slid: &[(&str, f32)] = &[("Slide", 1.0)];
    let shot = |mesh, played| draw(&harness, &stage().patch(mesh, away, played).wall(), 1.0);
    let rest = shot(patch(), &[]);
    let gpu = shot(patch(), slid);
    assert_same(
        "moved into view",
        &gpu,
        &shot(by_hand(&patch(), slid), &[]),
        &rest,
    );

    // The selection outline follows the shape.
    let outlined = |mesh, played| {
        let mut stage = stage().patch(mesh, [0.0; 3], played).wall();
        stage.selected = true;
        draw(&harness, &stage, 1.0)
    };
    let rest = outlined(patch(), &[]);
    let gpu = outlined(patch(), TWO);
    let cpu = outlined(by_hand(&patch(), TWO), &[]);
    assert_same("selection", &gpu, &cpu, &rest);
    assert!(
        different(
            &gpu,
            &draw(&harness, &stage().patch(patch(), [0.0; 3], TWO).wall(), 1.0),
            12
        ) > 50,
        "the outline is drawn"
    );
}

/// The same movement by shapes and by bones: the joints of `bones` after the
/// shapes' changes, which move every vertex alike.
#[test]
#[ignore = "offscreen Vulkan motion vectors of blend shapes, with blur and TAA"]
fn shape_velocity_gpu_probe() {
    let blur = || PostProcess {
        motion_blur: MotionBlurSettings {
            strength: 1.0,
            quality: MotionBlurQuality::High,
        },
        ..Default::default()
    };
    let taa = || PostProcess {
        anti_aliasing: AntiAliasing::Taa,
        ..Default::default()
    };
    let slide = |weights: &[(&str, f32)]| {
        weights.iter().fold(Vec3::ZERO, |sum, (name, weight)| {
            sum + weight
                * match *name {
                    "Slide" => Vec3::new(3.0, 0.0, 0.0),
                    _ => Vec3::new(0.0, 2.0, 0.0),
                }
        })
    };
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        if samples == 1 {
            eprintln!("adapter: {}", harness.render.adapter.get_info().name);
        }
        let mut start = 0.0;
        for (effect, post) in [("blur", blur()), ("taa", taa())] {
            for (count, steps) in [
                (
                    "one shape",
                    [
                        [("Slide", 0.1), ("Lift", 0.0)],
                        [("Slide", 0.18), ("Lift", 0.0)],
                    ],
                ),
                (
                    "two shapes",
                    [
                        [("Slide", 0.1), ("Lift", 0.2)],
                        [("Slide", 0.02), ("Lift", 0.3)],
                    ],
                ),
                (
                    "from rest",
                    [
                        [("Slide", 0.0), ("Lift", 0.0)],
                        [("Slide", 0.08), ("Lift", 0.0)],
                    ],
                ),
                (
                    "to rest",
                    [
                        [("Slide", 0.08), ("Lift", 0.0)],
                        [("Slide", 0.0), ("Lift", 0.0)],
                    ],
                ),
            ] {
                for bones in [[Mat4::IDENTITY; 2], bend()] {
                    let what = if bones == bend() { "skinned " } else { "" };
                    let name = format!("{effect} {what}{count} {samples}x");
                    let unskinned = bones != bend();
                    let (rigid, boned_mesh) = (Arc::new(patch()), Arc::new(skinned(patch())));
                    // By shapes: rigid, or with still bones.
                    let shaped = |step: usize| {
                        let stage = Stage::new(HDR, OpaqueMaterial::default(), post.clone());
                        if unskinned {
                            stage.patch(rigid.clone(), [0.0; 3], &steps[step]).wall()
                        } else {
                            stage
                                .patch(boned_mesh.clone(), [0.0; 3], &steps[step])
                                .wall()
                                .bones(bones)
                        }
                    };
                    // By bones that take the shapes' change first.
                    let boned = |step: usize| {
                        let moved = Mat4::from_translation(slide(&steps[step]));
                        Stage::new(HDR, OpaqueMaterial::default(), post.clone())
                            .patch(boned_mesh.clone(), [0.0; 3], &[])
                            .wall()
                            .bones(bones.map(|bone| bone * moved))
                    };
                    // Each run starts far from the last in time, so that the
                    // motion vectors and TAA begin again.
                    let mut run = |stage: &dyn Fn(usize) -> Stage| {
                        start += 100.0;
                        let first = draw(&harness, &stage(0), start);
                        (first, draw(&harness, &stage(1), start + TICK))
                    };
                    let (still, gpu) = run(&shaped);
                    assert_eq!(drawn_vectors(&harness), 1, "{name}: only the patch moved");
                    let (_, cpu) = run(&boned);
                    assert_same(&name, &gpu, &cpu, &still);
                    // Without vectors for the shapes the frame is another.
                    let sharp = {
                        start += 100.0;
                        draw(&harness, &shaped(1), start)
                    };
                    if effect == "blur" {
                        let smeared = different(&gpu, &sharp, 4);
                        assert!(smeared > 150, "{name}: no blur, {smeared} pixels");
                    }
                }
            }
        }
    }
}

/// What 20 faces of about 5,000 vertices cost at rest, with four shapes
/// each held still, and with four that change every frame, at 1080p with a
/// sun shadow. Two of the four move every vertex. Prints the medians and
/// the memory; it asserts nothing about them:
/// `cargo test -p rot-render --lib shape_cost_timing -- --ignored --nocapture`.
#[test]
#[ignore = "GPU timing of twenty faces at 1080p"]
fn shape_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    let mesh = Arc::new(patch_of(29));
    let load = super::decal_sample_probe::load_average;
    eprintln!(
        "shape cost: {} faces of {} vertices, {} ({:?}), debug assertions {}, load {}",
        20,
        mesh.vertices.len(),
        info.name,
        info.driver,
        cfg!(debug_assertions),
        load()
    );
    let stage = |weight: f32| {
        let mut stage = Stage::new(HDR, OpaqueMaterial::default(), PostProcess::default());
        for at in 0..20 {
            let weight = weight * (1.0 + at as f32 * 0.01);
            let place = [
                (at % 5) as f32 * 2.4 - 4.8,
                (at / 5) as f32 * 2.4 - 3.6,
                -9.0,
            ];
            let played = ["Bulge", "Raise", "Slide", "Lift"].map(|name| (name, weight));
            stage.object(&mesh, place, if weight > 0.0 { &played } else { &[] });
        }
        stage
    };
    let mut results: BTreeMap<&str, [Vec<f64>; 3]> = BTreeMap::new();
    let mut time = 0.0;
    // Interleave the cases so a change in the machine's load reaches each.
    for _ in 0..5 {
        for (case, moving) in [
            ("at rest", None),
            ("held still", Some(0.0)),
            ("changing", Some(0.002)),
        ] {
            let weight = |frame: i32| moving.map_or(0.0, |step: f32| 0.1 + step * frame as f32);
            for frame in 0..5 {
                time += TICK;
                draw(&harness, &stage(weight(frame)), time);
            }
            let start = metrics(&harness);
            for frame in 5..25 {
                time += TICK;
                draw(&harness, &stage(weight(frame)), time);
            }
            let end = metrics(&harness);
            let held = results.entry(case).or_default();
            held[0].extend(&end.cpu_prepare_us[start.cpu_prepare_us.len()..]);
            held[1].extend(&end.gpu_color_us[start.gpu_color_us.len()..]);
            held[2].extend(
                end.gpu_shadow_us[start.gpu_shadow_us.len()..]
                    .iter()
                    .flatten(),
            );
            if held[0].len() <= 20 {
                eprintln!(
                    "  {case}: {} draw calls, {} shadow draw calls, shapes {} bytes, instances {} bytes, meshes {} bytes",
                    end.draw_calls,
                    end.shadow_draw_calls,
                    shape_bytes(&harness),
                    end.instance_capacity_bytes,
                    end.asset_live_mesh_bytes
                );
            }
        }
    }
    for (case, times) in &mut results {
        let [cpu, colour, shadow] = times.each_mut().map(|times| {
            times.sort_by(f64::total_cmp);
            times.get(times.len() / 2).copied().unwrap_or(f64::NAN)
        });
        eprintln!("  {case:<10} CPU prepare {cpu:>7.0} us, GPU colour {colour:>7.0} us, GPU shadow {shadow:>7.0} us (medians)");
    }
    eprintln!("  load {}", load());
}
