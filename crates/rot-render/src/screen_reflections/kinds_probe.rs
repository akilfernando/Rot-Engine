//! Every kind of thing the scene pass draws, lying on the ground in front of
//! a red wall and mirroring it. The pass that says what mirrors draws them
//! again and keeps what stands at the scene's depth: a kind it places
//! elsewhere would keep its green baked reflection and say nothing.
use super::{light, ready, save, waits, Harness, Vec3, BAKED, BOX, SIZE};
use crate::*;
use rot_scene::{
    component_scene::{
        CameraClip, Geometry, MeshLodLevel, TransformCameraPose, TransformProjection,
    },
    foliage::{FoliageRow, Placement, Placements},
    AlphaMode, AntiAliasing, BackgroundColor, DisplayProfile, MaterialNode, MaterialNodeKind,
    MaterialResponse, MeshLodRows, MeshLods, OpaqueMaterial, PostProcess, ShapeRows,
};
use std::collections::BTreeMap;

/// Where the middle of each thing lies.
const PLACE: Vec3 = Vec3::new(0.0, 0.0, -3.4);
const TICK: f32 = 1.0 / 60.0;
/// How far back the camera moves for the lower level of detail. The thing then
/// goes from 0.232 to 0.188 of the picture's height, past [`CHANGE`] by more
/// than the margin levels keep, and by less than counts as a jump.
const FAR: f32 = 0.4;
const CHANGE: f32 = 0.212;
/// The lower level of detail's share of the higher one's reflection.
const DIM: f32 = 0.9;

const KINDS: [&str; 13] = [
    "plain",
    "Normal map",
    "Roughness map",
    "alpha cut-out",
    "two-sided, from behind",
    "terrain layers",
    "surface function",
    "vertex offset",
    "Material Graph",
    "skinned",
    "blend shape",
    "wind",
    "LOD fade",
];

/// Two metres of ground with a ripple along X, so that a thing moved
/// sideways lies at another depth, `up` or down.
fn patch(up: bool) -> rot_assets::Mesh {
    const SIDE: usize = 24;
    let point = |at: usize| at as f32 / SIDE as f32 * 2.0 - 1.0;
    let corners = || (0..=SIDE).flat_map(move |z| (0..=SIDE).map(move |x| [point(x), point(z)]));
    let slope = |x: f32| 0.16 * (4.0 * x).cos();
    let turn = if up { 1.0 } else { -1.0 };
    let mut mesh = rot_assets::Mesh {
        vertices: corners()
            .map(|[x, z]| rot_assets::Vertex {
                position: [x, 0.04 * (4.0 * x).sin(), z],
                normal: (Vec3::new(-slope(x), 1.0, 0.0).normalize() * turn).into(),
            })
            .collect(),
        texcoords: Some(
            corners()
                .map(|[x, z]| [0.5 * x + 0.5, 0.5 * z + 0.5])
                .collect(),
        ),
        tangents: Some(
            corners()
                .map(|[x, _]| Vec3::new(1.0, slope(x), 0.0).normalize().extend(1.0).into())
                .collect(),
        ),
        indices: Vec::new(),
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    };
    for z in 0..SIDE {
        for x in 0..SIDE {
            let at = |dx: usize, dz: usize| ((z + dz) * (SIDE + 1) + x + dx) as u32;
            let quad = [at(0, 0), at(0, 1), at(1, 1), at(0, 0), at(1, 1), at(1, 0)];
            mesh.indices.extend(quad);
        }
    }
    if !up {
        mesh.indices.chunks_mut(3).for_each(|face| face.swap(1, 2));
    }
    mesh
}

/// A texture with every mip, each texel by its place and level.
fn texture(
    role: rot_assets::TextureRole,
    width: u32,
    texel: impl Fn(u32, u32) -> [u8; 4],
) -> Arc<rot_assets::Texture> {
    let format = rot_assets::TextureFormat::for_role(role);
    let mips = (0..=width.ilog2())
        .map(|level| {
            let width = width >> level;
            rot_assets::TextureMip {
                width,
                height: width,
                bytes: (0..width * width)
                    .flat_map(|index| {
                        let all = texel(index, level);
                        all.into_iter().take(format.bytes_per_pixel())
                    })
                    .collect(),
            }
        })
        .collect();
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role,
        format,
        width,
        height: width,
        mips,
    })
}

/// A Normal map whose texels lean `degrees` each its own way, at every mip:
/// ground that stays bumpy however far off it is.
pub(super) fn bumps(degrees: f32) -> Arc<rot_assets::Texture> {
    texture(rot_assets::TextureRole::Normal, 64, move |index, level| {
        let turn = (index + 7 * level) as f32 * 0.618_034 * std::f32::consts::TAU;
        let (side, up) = degrees.to_radians().sin_cos();
        let [x, y, z] = [side * turn.cos(), side * turn.sin(), up]
            .map(|part| ((0.5 * part + 0.5) * 255.0).round() as u8);
        [x, y, z, 255]
    })
}

fn textures() -> BTreeMap<String, Arc<rot_assets::Texture>> {
    use rot_assets::TextureRole::*;
    let solid = |role, texel: [u8; 4]| texture(role, 1, move |_, _| texel);
    [
        ("green", reflection_probe_tests::panorama([0.0, BAKED, 0.0])),
        ("bumps", bumps(3.0)),
        ("smooth", solid(Roughness, [21, 21, 21, 255])),
        ("white", solid(BaseColor, [255; 4])),
        ("yellow", solid(BaseColor, [255, 255, 0, 255])),
        // Half of the thing is holes, each a metre wide.
        (
            "holes",
            texture(BaseColor, 2, |index, level| {
                let width = 2 >> level;
                let hole = (index % width + index / width) % 2 == 1;
                [255, 255, 255, if hole { 0 } else { 255 }]
            }),
        ),
    ]
    .map(|(name, texture)| (name.to_owned(), texture))
    .into()
}

/// The wall and one kind of thing, moved or at rest.
struct Exhibit {
    scene: Scene,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    bones: Vec<Mat4>,
    ranges: Vec<(u32, u32)>,
    shapes: Option<ShapeRows>,
    foliage: Vec<FoliageRow>,
    levels: Option<MeshLodRows>,
}

fn exhibit(kind: &str, moved: bool) -> Exhibit {
    let mut scene = Scene::empty("mirror-kinds");
    scene.background = Some(BackgroundColor::new([0.0; 3]).unwrap());
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.lighting = rot_scene::Lighting::Authored {
        ambient: rot_scene::Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: BTreeMap::new(),
    };
    let mut post = PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    };
    post.grading.tonemapper = rot_scene::Tonemapper::None;
    post.bloom.enabled = false;
    post.ssao.enabled = false;
    post.screen_reflections.enabled = true;
    // One ray a pixel: a cross-fade dithers from pixel to pixel.
    post.screen_reflections.quality = rot_scene::ReflectionQuality::High;
    scene.post_process = Some(post);
    let mut probe = reflection_probe_tests::probe("probe", "green", [0.0; 3]);
    probe.probe.radius = 90.0;
    probe.probe.blend_distance = 0.0;
    scene.reflection_probes = vec![probe];
    scene.materials.insert(
        "red".into(),
        OpaqueMaterial {
            tint: [BOX, 0.0, 0.0],
            response: MaterialResponse::Unlit,
            ..Default::default()
        },
    );
    let mut wall = Object::cube("wall", None);
    wall.transform.translation = [0.0, 3.0, -6.1];
    wall.transform.scale = [30.0, 7.0, 0.2];
    wall.color = [1.0; 4];
    wall.material = Some("red".into());
    let mut thing = Object::cube("thing", None);
    thing.transform.translation = PLACE.into();
    thing.color = [1.0; 4];
    thing.mesh = Some("patch".into());
    thing.material = Some("thing".into());
    scene.objects = vec![wall, thing];

    let mut material = OpaqueMaterial {
        response: MaterialResponse::Dielectric { roughness: 0.08 },
        metallic: 1.0,
        tint: [1.0; 3],
        ..Default::default()
    };
    // Smooth by what the pass reads itself, not by the material's number.
    let rough = MaterialResponse::Dielectric { roughness: 0.9 };
    let mut mesh = patch(true);
    let mut made = Exhibit {
        scene,
        meshes: BTreeMap::new(),
        bones: Vec::new(),
        ranges: Vec::new(),
        shapes: None,
        foliage: Vec::new(),
        levels: None,
    };
    let lift = f32::from(u8::from(moved)) * 0.15;
    match kind {
        "plain" => {}
        "Normal map" => material.normal_texture = Some("bumps".into()),
        "Roughness map" => {
            material.response = MaterialResponse::Dielectric { roughness: 1.0 };
            material.roughness_texture = Some("smooth".into());
        }
        "alpha cut-out" => {
            material.alpha_mode = AlphaMode::Mask;
            material.base_color_texture = Some("holes".into());
            material.filter = rot_scene::TextureFilter::Nearest;
        }
        "two-sided, from behind" => {
            mesh = patch(false);
            material.double_sided = true;
        }
        "terrain layers" => {
            material.base_color_texture = Some("white".into());
            material.terrain_layers = vec!["yellow".into(), "white".into(), "white".into()];
            let shares = |vertex: &rot_assets::Vertex| {
                let share = (vertex.position[0] * 0.5 + 0.5) * f32::from(u16::MAX);
                [share as u16, 0, 0, u16::MAX]
            };
            mesh.colors = Some(mesh.vertices.iter().map(shares).collect());
        }
        "surface function" => {
            material.response = rough;
            material.surface_shader = Some(
                "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return 0.08; }"
                    .into(),
            );
        }
        "vertex offset" => {
            material.surface_shader = Some(
                "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, lift: f32) \
                 -> vec3<f32> { return vec3<f32>(0.0, lift * (1.0 + 0.2 * sin(world.x * 3.0)), 0.0); }"
                    .into(),
            );
            (material.shader_parameters).insert("lift".into(), [lift, 0.0, 0.0, 0.0]);
        }
        "Material Graph" => {
            material.response = rough;
            let id = |name: &str| Some(name.to_owned());
            let float = |value| MaterialNodeKind::Float {
                value,
                parameter: None,
            };
            let nodes = [
                (
                    "color",
                    MaterialNodeKind::Color {
                        value: [1.0; 3],
                        parameter: None,
                    },
                ),
                ("smooth", float(0.08)),
                ("metal", float(1.0)),
                (
                    "out",
                    MaterialNodeKind::Output {
                        color: id("color"),
                        emission: None,
                        roughness: id("smooth"),
                        metallic: id("metal"),
                        opacity: None,
                        vertex_offset: None,
                        coat: None,
                        normal: None,
                    },
                ),
            ];
            let nodes = nodes.map(|(id, kind)| MaterialNode {
                id: id.into(),
                position: [0.0; 2],
                kind,
            });
            let graph = rot_scene::MaterialGraph {
                nodes: nodes.into(),
            };
            material.set_material_graph(graph).unwrap();
        }
        "skinned" => {
            mesh.skin_joints = Some(vec![[1, 2, 0, 0]; mesh.vertices.len()]);
            let shares = |vertex: &rot_assets::Vertex| {
                let right = 0.5 * vertex.position[0] + 0.5;
                [1.0 - right, right, 0.0, 0.0]
            };
            mesh.skin_weights = Some(mesh.vertices.iter().map(shares).collect());
            // The joints place the vertices in the world.
            let joint = |lift: f32, turn: f32| {
                Mat4::from_translation(PLACE + Vec3::Y * lift) * Mat4::from_rotation_z(turn)
            };
            made.bones = vec![
                Mat4::IDENTITY,
                joint(lift, lift * 0.3),
                joint(0.5 * lift, 0.0),
            ];
            made.ranges = vec![(0, 0), (0, 3)];
        }
        "blend shape" => {
            let count = mesh.vertices.len();
            mesh.shapes = vec![rot_assets::MeshShape {
                name: "Raise".into(),
                vertices: (0..count as u32).collect(),
                positions: (mesh.vertices.iter())
                    .map(|vertex| [0.0, 0.15 + 0.05 * vertex.position[0], 0.0])
                    .collect(),
                normals: vec![[-0.05, 0.0, 0.0]; count],
            }];
            let mut rows = Vec::new();
            let played = [("Raise", 1.0_f32)];
            let weights = played.into_iter().filter(|_| moved).collect();
            ShapeRows::set_row(&mut rows, 1, &weights);
            made.shapes = Some(ShapeRows::new(rows));
        }
        "wind" => {
            // Wind leans a plant by the height over its lowest point: a
            // root a metre down, a speck that faces the ground.
            let first = mesh.vertices.len() as u32;
            let speck = [[0.0, -1.0, 0.0], [0.01, -1.0, 0.0], [0.0, -1.0, 0.01]];
            mesh.vertices
                .extend(speck.map(|position| rot_assets::Vertex {
                    position,
                    normal: [0.0, -1.0, 0.0],
                }));
            mesh.indices.extend([first, first + 1, first + 2]);
            mesh.texcoords.as_mut().unwrap().extend([[0.0; 2]; 3]);
            (mesh.tangents.as_mut().unwrap()).extend([[1.0, 0.0, 0.0, 1.0]; 3]);
            let plant = Placement::new([0.0; 3], 0.0, 1.0).unwrap();
            made.foliage = vec![FoliageRow {
                placements: Placements::new(vec![plant]).unwrap(),
                draw_distance: None,
                wind_response: 1.0,
            }];
            made.scene.wind = Some(rot_scene::wind::Wind {
                strength: if moved { 0.5 } else { 0.0 },
                ..Default::default()
            });
        }
        "LOD fade" => {
            // The lower level is a little darker, to tell it by.
            let mut low = patch(true);
            let dim = (DIM * f32::from(u16::MAX)) as u16;
            low.colors = Some(vec![[dim, dim, dim, u16::MAX]; low.vertices.len()]);
            made.meshes.insert("low".into(), Arc::new(low));
            let level = MeshLodLevel {
                screen_height: CHANGE,
                geometry: Geometry::Imported {
                    asset: "low".into(),
                },
            };
            made.levels = Some(MeshLodRows::new(vec![
                None,
                Some(MeshLods {
                    cross_fade: true,
                    ..MeshLods::new(&[level])
                }),
            ]));
        }
        other => panic!("{other}"),
    }
    made.scene.materials.insert("thing".into(), material);
    made.meshes.insert("patch".into(), Arc::new(mesh));
    made
}

/// One settled frame of the Game view, `reflections` on or off, at a game
/// time, the camera moved `back` by so many metres.
fn draw(
    (harness, samples): (&Harness, u32),
    exhibit: &Exhibit,
    reflections: bool,
    (time, back): (f32, f32),
) -> Vec<u8> {
    let textures = textures();
    let mut scene = exhibit.scene.clone();
    let post = scene.post_process.as_mut().unwrap();
    post.screen_reflections.enabled = reflections;
    if samples > 1 {
        post.anti_aliasing = AntiAliasing::Msaa4x;
    }
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let before = ready(harness);
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    lod_switching: LodSwitching::Play,
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, &scene, &[], &mut navigation);
                surface.set_transform_camera(Some(TransformCameraPose {
                    eye: [0.0, 1.5, back],
                    forward: [0.0, -(0.2_f32.sin()), -(0.2_f32.cos())],
                    up: [0.0, 0.2_f32.cos(), -(0.2_f32.sin())],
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
                    lod_rows: exhibit.levels.as_ref(),
                    shape_rows: exhibit.shapes.as_ref(),
                    skin_matrices: &exhibit.bones,
                    skin_ranges: &exhibit.ranges,
                    foliage: &exhibit.foliage,
                    ..(&scene).into()
                };
                receipt = render_draw_scene(
                    ui,
                    draw,
                    &[],
                    &exhibit.meshes,
                    &textures,
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        if !waits(harness, before) && receipt.is_fresh_painted() {
            return pixels;
        }
    }
    panic!("the view never painted a fresh image");
}

/// How many pixels the thing covers in `plain`, a little inside its edges,
/// and how many of them mirror the wall in `picture` in the place of the
/// green they had.
fn mirrored(picture: &[u8], plain: &[u8]) -> [usize; 2] {
    let baked = |x: u32, y: u32| light(plain, x, y)[1];
    let mut counts = [0; 2];
    for (x, y) in (2..SIZE[1] - 2).flat_map(|y| (2..SIZE[0] - 2).map(move |x| (x, y))) {
        let around = [(x, y), (x - 2, y), (x + 2, y), (x, y - 2), (x, y + 2)];
        if around.iter().any(|(x, y)| baked(*x, *y) < 0.5 * BAKED) {
            continue;
        }
        let whole = baked(x, y) / BAKED;
        let [red, green, _] = light(picture, x, y);
        counts[0] += 1;
        counts[1] += usize::from(red > 0.8 * BOX * whole && green < 0.2 * BAKED * whole);
    }
    counts
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn every_kind_of_thing_mirrors_gpu_probe() {
    let mut wrong = Vec::new();
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for kind in KINDS {
            let name = format!("{samples}x {kind}");
            let fades = kind == "LOD fade";
            let here = exhibit(kind, true);
            let see = |exhibit: &Exhibit, reflections: bool| {
                if fades {
                    // Both levels once, so that each has its pipeline; then
                    // from a frame long ago half way into a fade.
                    draw((&harness, samples), exhibit, reflections, (50.0, FAR));
                    draw((&harness, samples), exhibit, reflections, (90.0, 0.0));
                    draw((&harness, samples), exhibit, reflections, (1.0, 0.0));
                    for tick in 1..9 {
                        let time = 1.0 + tick as f32 * TICK;
                        draw((&harness, samples), exhibit, reflections, (time, FAR));
                    }
                }
                let time = 1.0 + 9.0 * TICK;
                draw(
                    (&harness, samples),
                    exhibit,
                    reflections,
                    (time, if fades { FAR } else { 0.0 }),
                )
            };
            let plain = see(&here, false);
            let picture = see(&here, true);
            save(&name, &picture);
            let [all, mirror] = mirrored(&picture, &plain);
            eprintln!("GPU probe: {name}: {mirror} of {all} pixels mirror the wall");
            if all < 1000 || mirror as f32 <= 0.95 * all as f32 {
                wrong.push(format!("{name}: {mirror} of {all}"));
            }
            if fades {
                // Both levels show, each on its own pixels.
                let shows = |share: f32| {
                    let near = |x, y| (light(&plain, x, y)[1] - share * BAKED).abs() < 0.015;
                    let all = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)));
                    all.filter(|(x, y)| near(*x, *y)).count()
                };
                let levels = [shows(1.0), shows(DIM)];
                if levels.iter().any(|count| count * 5 < all) {
                    wrong.push(format!("{name}: no fade, {levels:?}"));
                }
            }
            // What moves the vertices did move them.
            if ["vertex offset", "skinned", "blend shape", "wind"].contains(&kind) {
                let still = see(&exhibit(kind, false), false);
                let apart = still
                    .iter()
                    .zip(&plain)
                    .filter(|(a, b)| a.abs_diff(**b) > 8);
                let apart = apart.count();
                if apart < 200 {
                    wrong.push(format!("{name}: moved only {apart} values"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
