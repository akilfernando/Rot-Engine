//! Opt-in Vulkan readback for a material's WGSL surface function.
use super::*;
use rot_scene::{
    AntiAliasing, BackgroundColor, ColorGradingSettings, DisplayProfile, Lighting,
    MaterialResponse, OpaqueMaterial, PostProcess, Tonemapper,
};

const TINT: [f32; 3] = [0.8, 0.2, 0.2];
const HALF_WIDTH: f32 = 0.45;
const CENTER: f32 = 0.54;
const SIZE: [u32; 2] = [256, 192];
/// Green on the left half of the UVs and blue on the right, whatever the base.
const HALVES: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return mix(vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0), step(0.5, uv.x));
}";
/// The base colour where the world is right of the origin, black elsewhere.
const BY_WORLD: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base * step(0.54, world.x);
}";

/// Red follows the fraction of the seconds of Play.
const BY_TIME: &str =
    "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    return vec3(fract(time), 0.25, 0.0);
}";

/// Half green light, whatever the material's own emission.
const GLOW: &str = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return vec3(0.0, 0.5, 0.0);
}";
/// Light of 1 and of 4 in every channel.
const GLOW_ONE: &str =
    "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return vec3(1.0);
}";
const GLOW_FOUR: &str =
    "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return vec3(4.0);
}";
/// Both functions: a black base where the UVs are right of the middle, and the glow.
const BOTH: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base * step(uv.x, 0.5);
}
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return vec3(0.0, 0.5, 0.0);
}";

/// A plain Unlit plane on the left and one with `source` on the right.
fn draws(source: Option<&str>) -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    draws_with(source, MaterialResponse::Unlit)
}

fn draws_with(
    source: Option<&str>,
    response: MaterialResponse,
) -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    draws_pair(source, (response, 0.), (response, 0.))
}

/// What the right-hand material carries besides its function.
#[derive(Clone, Default)]
struct Extra {
    /// A Roughness map, sampled nearest.
    roughness: Option<Arc<rot_assets::Texture>>,
    /// A Normal map, sampled nearest; the only extra a PBR pair carries.
    normal: Option<Arc<rot_assets::Texture>>,
    parameters: BTreeMap<String, [f32; 4]>,
    /// The shader's own textures, sampled nearest; a Data texture is linear.
    shader_textures: Vec<Option<Arc<rot_assets::Texture>>>,
    /// Terrain layers instead.
    terrain_layers: Vec<Arc<rot_assets::Texture>>,
    alpha_mode: rot_scene::AlphaMode,
    /// Whole materials for the left and right planes instead.
    materials: Option<[OpaqueMaterial; 2]>,
}

/// A two-texel row and its one-texel mip, as an imported texture has.
fn row_texture(role: rot_assets::TextureRole, texels: [[u8; 4]; 2]) -> Arc<rot_assets::Texture> {
    let mip = |width: u32, bytes: Vec<u8>| rot_assets::TextureMip {
        width,
        height: 1,
        bytes,
    };
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role,
        format: rot_assets::TextureFormat::for_role(role),
        width: 2,
        height: 1,
        mips: vec![mip(2, texels.concat()), mip(1, texels[0].to_vec())],
    })
}

/// The two planes with their own response and metallic value; `source`
/// goes on the right one.
fn draws_pair(
    source: Option<&str>,
    plain: (MaterialResponse, f32),
    shaded: (MaterialResponse, f32),
) -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    draws_extra(source, plain, shaded, &Extra::default())
}

/// [`draws_pair`], with maps and parameter values on the right one.
fn draws_extra(
    source: Option<&str>,
    plain: (MaterialResponse, f32),
    shaded: (MaterialResponse, f32),
    extra: &Extra,
) -> (Vec<DrawGroup>, Camera, Mat4, Mat4) {
    let mesh = Arc::new(rot_assets::parse_obj(
        b"v -1 -1 0.5\nv 1 -1 0.5\nv 1 1 0.5\nv -1 1 0.5\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    ).unwrap());
    let mut scene = Scene::empty("material-shader");
    for (id, x, surface_shader, (response, metallic)) in [
        ("plain", -CENTER, None, plain),
        ("shaded", CENTER, source, shaded),
    ] {
        let mut object = Object::cube(id, None);
        object.mesh = Some("plane".into());
        object.material = Some(id.into());
        object.color = [1.; 4];
        object.transform.translation = [x, 0., 0.];
        object.transform.scale = [HALF_WIDTH, HALF_WIDTH, 1.];
        scene.objects.push(object);
        let mut material = OpaqueMaterial {
            response,
            metallic,
            tint: TINT,
            surface_shader: surface_shader.map(Into::into),
            ..Default::default()
        };
        if id == "shaded" {
            if extra.roughness.is_some() {
                material.roughness_texture = Some("rough".into());
                material.filter = rot_scene::TextureFilter::Nearest;
            }
            if extra.normal.is_some() {
                material.normal_texture = Some("normal".into());
                material.filter = rot_scene::TextureFilter::Nearest;
            }
            material.shader_parameters = extra.parameters.clone();
            material.alpha_mode = extra.alpha_mode;
            material.shader_textures = extra
                .shader_textures
                .iter()
                .enumerate()
                .map(|(index, texture)| rot_scene::ShaderTexture {
                    texture: texture.as_ref().map(|_| format!("shader{index}")),
                    linear: texture
                        .as_ref()
                        .is_some_and(|texture| texture.role == rot_assets::TextureRole::Data),
                })
                .collect();
            material.terrain_layers = (0..extra.terrain_layers.len())
                .map(|index| format!("layer{index}"))
                .collect();
            if !material.shader_textures.is_empty() {
                material.filter = rot_scene::TextureFilter::Nearest;
            }
        }
        if let Some(materials) = &extra.materials {
            material = materials[usize::from(id == "shaded")].clone();
        }
        scene.materials.insert(id.into(), material);
    }
    let textures: BTreeMap<String, Arc<rot_assets::Texture>> = extra
        .roughness
        .iter()
        .map(|map| ("rough".into(), Arc::clone(map)))
        .chain(
            extra
                .normal
                .iter()
                .map(|map| ("normal".into(), Arc::clone(map))),
        )
        .chain(
            extra
                .shader_textures
                .iter()
                .enumerate()
                .filter_map(|(index, texture)| Some((format!("shader{index}"), texture.clone()?))),
        )
        .chain(
            extra
                .terrain_layers
                .iter()
                .enumerate()
                .map(|(index, texture)| (format!("layer{index}"), Arc::clone(texture))),
        )
        .collect();
    let mut camera = Camera {
        distance: 2.25,
        ..Default::default()
    };
    camera.set_preset(ViewPreset::Front);
    let (view, projection, _) = camera.matrices(SIZE[0] as f32 / SIZE[1] as f32);
    let groups = build_draw_groups::<false>(
        &DrawScene::from(&scene),
        &scene,
        &BTreeMap::from([("plane".into(), mesh)]),
        &textures,
        &[],
        false,
        projection * view,
        camera.eye_mode(),
        false,
    )
    .groups;
    (groups, camera, view, projection)
}

#[test]
fn a_surface_function_keeps_its_material_in_its_own_draw_group() {
    let (plain, _, _, _) = draws(None);
    assert_eq!(plain.len(), 1, "identical materials share a group");
    let (shaded, _, _, _) = draws(Some(HALVES));
    assert_eq!(shaded.len(), 2);
    let sources: Vec<_> = shaded
        .iter()
        .map(|group| group.binding.surface.as_deref())
        .collect();
    assert!(sources.contains(&None) && sources.contains(&Some(HALVES)));
}

#[test]
fn time_reaches_only_frames_that_have_a_surface_function() {
    let pack = || PackedLighting::try_pack(&Lighting::default()).unwrap();
    let (plain, _, _, _) = draws(None);
    let mut lighting = pack();
    material_shader::set_time(&mut lighting, &plain, 12.5);
    assert_eq!(
        bytemuck::bytes_of(&lighting.uniform),
        bytemuck::bytes_of(&pack().uniform),
        "no function: the lighting bytes do not change, so nothing is uploaded"
    );
    let (shaded, _, _, _) = draws(Some(BY_TIME));
    material_shader::set_time(&mut lighting, &shaded, 12.5);
    assert_eq!(lighting.uniform.ambient[3], 12.5);
}

/// Belt materials for matched pixel and timing checks. The control is independently
/// authored WGSL. The graph is read through the same scene format as a game.
pub(super) fn belt_materials() -> [OpaqueMaterial; 2] {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/belt-crossing/loading-bay.scene.json");
    let scene = rot_scene::component_scene::ComponentScene::open(path).unwrap();
    let graph = scene.materials["belt-west"].clone();
    assert!(graph.material_graph.is_some());
    let control = OpaqueMaterial {
        surface_shader: Some(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, speed: f32) -> vec3<f32> {
                let stripe = step(0.5, fract(uv.x * 4.0 + time * speed));
                return mix(vec3(0.03, 0.05, 0.055), vec3(0.92, 0.43, 0.045), stripe);
            }".into(),
        ),
        material_graph: None,
        ..graph.clone()
    };
    [graph, control]
}

/// The WGSL a graph of `(id, kind)` nodes compiles to.
fn graph_source(nodes: Vec<(&str, rot_scene::MaterialNodeKind)>) -> String {
    let graph = rot_scene::MaterialGraph {
        nodes: nodes
            .into_iter()
            .enumerate()
            .map(|(index, (id, kind))| rot_scene::MaterialNode {
                id: id.into(),
                position: [index as f32 * 200.0, 0.0],
                kind,
            })
            .collect(),
    };
    graph.emit_wgsl().unwrap()
}

type GraphCase = (
    Vec<(&'static str, rot_scene::MaterialNodeKind)>,
    &'static str,
    Vec<Option<Arc<rot_assets::Texture>>>,
    [[u8; 3]; 2],
);

/// Sample Texture graphs, the WGSL each must match, the slots and the
/// expected left and right readings. `halves` is dark at U 0.25 and light
/// at U 0.75; `[low, high]` are their display values.
fn graph_sample_cases(
    halves: &Arc<rot_assets::Texture>,
    [low, high]: [[u8; 3]; 2],
) -> [GraphCase; 4] {
    use rot_scene::{MaterialNodeKind as K, MaterialTextureChannel as C, MaterialTextureSlot as S};
    let sample = |slot, channel, u: Option<&str>, v: Option<&str>| K::SampleTexture {
        slot,
        channel,
        u: u.map(Into::into),
        v: v.map(Into::into),
    };
    let output = |color: &str| K::Output {
        color: Some(color.into()),
        emission: None,
        roughness: None,
        metallic: None,
        opacity: None,
        vertex_offset: None,
        coat: None,
        normal: None,
    };
    // Green is light on the left and dark on the right, red the other way,
    // so reading the wrong channel fails.
    let channels = rot_assets::TextureRole::Data;
    let crossed = row_texture(channels, [[51, 204, 0, 255], [204, 51, 0, 255]]);
    [
        (
            vec![("a", sample(S::A, C::Color, None, None)), ("out", output("a"))],
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_a(uv).rgb; }",
            vec![Some(Arc::clone(halves))],
            [low, high],
        ),
        (
            vec![("b", sample(S::B, C::Color, None, None)), ("out", output("b"))],
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_b(uv).rgb; }",
            vec![None, Some(Arc::clone(halves))],
            [low, high],
        ),
        // Half a turn along U with Repeat swaps the halves.
        (
            vec![
                ("u", K::UvU),
                ("v", K::UvV),
                ("half", K::Float { value: 0.5, parameter: None }),
                ("moved", K::Add { a: Some("u".into()), b: Some("half".into()) }),
                ("a", sample(S::A, C::Color, Some("moved"), Some("v"))),
                ("out", output("a")),
            ],
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_a(vec2<f32>(uv.x + 0.5, uv.y)).rgb; }",
            vec![Some(Arc::clone(halves))],
            [high, low],
        ),
        // One channel weights a black-to-white Mix.
        (
            vec![
                ("g", sample(S::A, C::G, None, None)),
                ("black", K::Color { value: [0.0; 3], parameter: None }),
                ("white", K::Color { value: [1.0; 3], parameter: None }),
                ("grey", K::Mix { a: Some("black".into()), b: Some("white".into()), weight: Some("g".into()) }),
                ("out", output("grey")),
            ],
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return mix(vec3<f32>(0.0), vec3<f32>(1.0), texture_a(uv).g); }",
            vec![Some(crossed)],
            [high, low],
        ),
    ]
}

/// Graphs that drive the Output's Emission, Roughness and Metallic, and
/// Opacity inputs, each with the hand-written WGSL it must draw like. Each
/// changes at U 0.5, so the left and right readings differ.
fn graph_output_cases() -> [(
    Vec<(&'static str, rot_scene::MaterialNodeKind)>,
    &'static str,
); 3] {
    use rot_scene::MaterialNodeKind as K;
    let id = |id: &str| Some(id.to_owned());
    let band = || {
        vec![
            ("u", K::UvU),
            (
                "half",
                K::Float {
                    value: 0.5,
                    parameter: None,
                },
            ),
            (
                "band",
                K::Step {
                    edge: id("half"),
                    value: id("u"),
                },
            ),
            ("base", K::BaseColor),
        ]
    };
    let output = |emission, roughness, metallic, opacity| K::Output {
        color: id("base"),
        emission,
        roughness,
        metallic,
        opacity,
        vertex_offset: None,
        coat: None,
        normal: None,
    };
    let mut glow = band();
    glow.extend([
        (
            "black",
            K::Color {
                value: [0.0; 3],
                parameter: None,
            },
        ),
        (
            "green",
            K::Color {
                value: [0.0, 0.5, 0.0],
                parameter: None,
            },
        ),
        (
            "glow",
            K::Mix {
                a: id("black"),
                b: id("green"),
                weight: id("band"),
            },
        ),
        ("out", output(id("glow"), None, None, None)),
    ]);
    let mut metal = band();
    metal.extend([
        (
            "rough",
            K::Float {
                value: 0.9,
                parameter: None,
            },
        ),
        ("out", output(None, id("rough"), id("band"), None)),
    ]);
    let mut fade = band();
    fade.extend([
        (
            "fade",
            K::Multiply {
                a: id("band"),
                b: id("half"),
            },
        ),
        ("out", output(None, None, None, id("fade"))),
    ]);
    [
        (
            glow,
            "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return mix(vec3(0.0), vec3(0.0, 0.5, 0.0), step(0.5, uv.x)); }",
        ),
        (
            metal,
            "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return 0.9; }
fn metallic(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return step(0.5, uv.x); }",
        ),
        (
            fade,
            "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return step(0.5, uv.x) * 0.5; }",
        ),
    ]
}

/// One maths graph on the right plane: its nodes, the hand-written WGSL it
/// must draw like, the seconds of Play, the V of the two samples (U 0.25
/// and 0.75, or 0.5 for both when the V differ) and the expected linear
/// colours there.
struct MathsCase {
    name: &'static str,
    nodes: Vec<(&'static str, rot_scene::MaterialNodeKind)>,
    wgsl: &'static str,
    time: f32,
    uvs: [[f32; 2]; 2],
    expected: [[f32; 3]; 2],
}

/// Sine of time at two times, Smoothstep and Clamp across U, Divide by 0,
/// One Minus of a colour and World Y. Each Float result weights a black to
/// white Mix.
fn graph_maths_cases() -> Vec<MathsCase> {
    use rot_scene::MaterialNodeKind as K;
    let id = |id: &str| Some(id.to_owned());
    let float = |value| K::Float {
        value,
        parameter: None,
    };
    let output = |color: &str| K::Output {
        color: id(color),
        emission: None,
        roughness: None,
        metallic: None,
        opacity: None,
        vertex_offset: None,
        coat: None,
        normal: None,
    };
    // `nodes` ending in Float node "w", mixing black to white by it.
    let grey = |mut nodes: Vec<(&'static str, K)>| {
        nodes.extend([
            (
                "black",
                K::Color {
                    value: [0.0; 3],
                    parameter: None,
                },
            ),
            (
                "white",
                K::Color {
                    value: [1.0; 3],
                    parameter: None,
                },
            ),
            (
                "grey",
                K::Mix {
                    a: id("black"),
                    b: id("white"),
                    weight: id("w"),
                },
            ),
            ("out", output("grey")),
        ]);
        nodes
    };
    let pulse = || {
        grey(vec![
            ("time", K::Time),
            ("half", float(0.5)),
            ("wave", K::Sine { value: id("time") }),
            (
                "scaled",
                K::Multiply {
                    a: id("wave"),
                    b: id("half"),
                },
            ),
            (
                "w",
                K::Add {
                    a: id("scaled"),
                    b: id("half"),
                },
            ),
        ])
    };
    const PULSE: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return mix(vec3(0.0), vec3(1.0), sin(time * 6.2831855) * 0.5 + 0.5); }";
    let across_u = [[0.25, 0.5], [0.75, 0.5]];
    let grey_at = |values: [f32; 2]| values.map(|value| [value; 3]);
    let wave = |time: f32| (time * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    let smooth = |u: f32| {
        let t = ((u - 0.2) / 0.6).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    vec![
        MathsCase {
            name: "Sine of time 0.0625 s",
            nodes: pulse(),
            wgsl: PULSE,
            time: 0.0625,
            uvs: across_u,
            expected: grey_at([wave(0.0625); 2]),
        },
        MathsCase {
            name: "Sine of time 0.75 s",
            nodes: pulse(),
            wgsl: PULSE,
            time: 0.75,
            uvs: across_u,
            expected: grey_at([wave(0.75); 2]),
        },
        MathsCase {
            name: "Smoothstep 0.2 to 0.8 across U",
            nodes: grey(vec![
                ("u", K::UvU),
                (
                    "w",
                    K::Smoothstep {
                        value: id("u"),
                        edge0: 0.2,
                        edge1: 0.8,
                    },
                ),
            ]),
            wgsl: "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return mix(vec3(0.0), vec3(1.0), smoothstep(0.2, 0.8, uv.x)); }",
            time: 0.0,
            uvs: across_u,
            expected: grey_at([smooth(0.25), smooth(0.75)]),
        },
        MathsCase {
            name: "Clamp 0.3 to 0.6 across U",
            nodes: grey(vec![
                ("u", K::UvU),
                (
                    "w",
                    K::Clamp {
                        value: id("u"),
                        min: 0.3,
                        max: 0.6,
                    },
                ),
            ]),
            wgsl: "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return mix(vec3(0.0), vec3(1.0), min(max(uv.x, 0.3), 0.6)); }",
            time: 0.0,
            uvs: across_u,
            expected: grey_at([0.3, 0.6]),
        },
        // Left of U 0.5 the divisor is 0 and the result reads 0.
        MathsCase {
            name: "Divide U by 0 then 1",
            nodes: grey(vec![
                ("u", K::UvU),
                ("half", float(0.5)),
                (
                    "right",
                    K::Step {
                        edge: id("half"),
                        value: id("u"),
                    },
                ),
                (
                    "w",
                    K::Divide {
                        a: id("u"),
                        b: id("right"),
                    },
                ),
            ]),
            wgsl: "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return mix(vec3(0.0), vec3(1.0), uv.x * step(0.5, uv.x)); }",
            time: 0.0,
            uvs: across_u,
            expected: grey_at([0.0, 0.75]),
        },
        MathsCase {
            name: "One Minus of a colour",
            nodes: vec![
                (
                    "tint",
                    K::Color {
                        value: [0.2, 0.6, 1.0],
                        parameter: None,
                    },
                ),
                ("rest", K::OneMinus { value: id("tint") }),
                ("out", output("rest")),
            ],
            wgsl: "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3(0.8, 0.4, 0.0); }",
            time: 0.0,
            uvs: across_u,
            expected: [[0.8, 0.4, 0.0]; 2],
        },
        // Half a metre up the plane's height, below and above its middle.
        MathsCase {
            name: "World Y up the plane",
            nodes: grey(vec![
                ("y", K::WorldY),
                ("half", float(0.5)),
                (
                    "w",
                    K::Add {
                        a: id("y"),
                        b: id("half"),
                    },
                ),
            ]),
            wgsl: "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return mix(vec3(0.0), vec3(1.0), world.y + 0.5); }",
            time: 0.0,
            uvs: [[0.5, 0.25], [0.5, 0.75]],
            expected: grey_at([0.5 - HALF_WIDTH / 2.0, 0.5 + HALF_WIDTH / 2.0]),
        },
    ]
}

/// How the probe's two planes are drawn: PBR under a sun with the left
/// plane's roughness and metallic, else Lit or Unlit; what the right plane
/// carries; and the U and V of its two readings.
struct PlaneCase<'a> {
    pbr: Option<[f32; 2]>,
    lit: bool,
    extra: &'a Extra,
    sample_uvs: [f32; 2],
    sample_vs: [f32; 2],
}

/// The left plane's centre and the right plane's two readings with
/// `source`, waiting for its compile; the time the first frame took, the
/// pipeline variants built and the reading before the compile finished.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn render_planes(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    context: &egui::Context,
    resources: &mut egui_wgpu::CallbackResources,
    hdr_samples: u32,
    display: DisplayProfile,
    source: Option<&str>,
    seconds: f32,
    case: PlaneCase,
) -> (
    [u8; 3],
    [u8; 3],
    [u8; 3],
    std::time::Duration,
    Option<usize>,
    Option<[u8; 3]>,
) {
    let (groups, camera, view, projection) = if let Some([roughness, metallic]) = case.pbr {
        draws_extra(
            source,
            (MaterialResponse::Dielectric { roughness }, metallic),
            (MaterialResponse::Dielectric { roughness: 0.5 }, 0.),
            &Extra {
                normal: case.extra.normal.clone(),
                ..Default::default()
            },
        )
    } else {
        let response = if case.lit {
            MaterialResponse::LegacyDiffuse
        } else {
            MaterialResponse::Unlit
        };
        draws_extra(source, (response, 0.), (response, 0.), case.extra)
    };
    let groups_for_time = groups.clone();
    // One frame of the scene, with the time it took.
    let frame = |resources: &mut egui_wgpu::CallbackResources| {
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        material_probe::complete_submitted_assets(device, queue, context, resources);
        let callback = SceneCallback {
            motion: None,
            flares: None,
            underwater: None,
            velocity: None,
            fixed_size: None,
            particles: None,
            background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
            skin_matrices: Vec::new(),
            sky: None,
            sky_image: None,
            reflection_probes: Default::default(),
            light_probes: Default::default(),
            baked_lighting: Default::default(),
            fog: None,
            post_process: Some(PostProcess {
                grading: ColorGradingSettings {
                    tonemapper: Tonemapper::None,
                    ..Default::default()
                },
                anti_aliasing: AntiAliasing::Off,
                ..Default::default()
            }),
            post_extras: Default::default(),
            shading_mode: ShadingMode::Lit,
            screen_color: None,
            inv_camera: (projection * view).inverse().to_cols_array(),
            show_editor_grid: false,
            groups: groups.clone(),
            camera: (projection * view).to_cols_array(),
            cluster_camera: ClusterCamera::from_matrices(view, projection),
            camera_view: view.to_cols_array(),
            camera_projection: projection.to_cols_array(),
            camera_eye_mode: camera.eye_mode(),
            display,
            lighting: {
                let authored = if case.pbr.is_some() {
                    let mut sun = rot_scene::Light::directional(None);
                    sun.transform = rot_scene::Transform::default();
                    sun.intensity = 1.;
                    Lighting::Authored {
                        ambient: rot_scene::Ambient {
                            color: [1.; 3],
                            intensity: 0.05,
                        },
                        lights: BTreeMap::from([("sun".into(), sun)]),
                    }
                } else {
                    Lighting::default()
                };
                let mut lighting = PackedLighting::try_pack(&authored).unwrap();
                material_shader::set_time(&mut lighting, &groups_for_time, seconds);
                lighting
            },
            size: egui::vec2(SIZE[0] as f32, SIZE[1] as f32),
            cpu_us: 0.,
            culled_objects: 0,
            shadow: None,
            context: context.clone(),
            receipt: FrameReceipt::default(),
            prepared: std::sync::atomic::AtomicBool::new(false),
            debug_lines: None,
            quality: Default::default(),
            shadow_distance: None,
            wind: [0.0; 4],
        };
        let started = std::time::Instant::now();
        let pixels = selection_probe::render(device, queue, resources, &callback, COLOR);
        (pixels, started.elapsed())
    };
    let (mut pixels, took) = frame(resources);
    let at_uv = |pixels: &[u8], center: f32, u: f32, v: f32| {
        let world = Vec3::new(
            center + (2. * u - 1.) * HALF_WIDTH,
            (2. * v - 1.) * HALF_WIDTH,
            0.5,
        );
        let ndc = (projection * view).project_point3(world);
        let x = ((ndc.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
        let y = ((0.5 - ndc.y * 0.5) * SIZE[1] as f32) as usize;
        let offset = (y * SIZE[0] as usize + x) * 4;
        <[u8; 3]>::try_from(&pixels[offset..offset + 3]).unwrap()
    };
    let at = |pixels: &[u8], center: f32, u: f32| at_uv(pixels, center, u, 0.5);
    let [v0, v1] = case.sample_vs;
    // A new function compiles on a worker: that frame draws the plain
    // material. Wait for the worker, then draw the frame that shows it.
    let early = at(&pixels, CENTER, 0.25);
    let waited = resources
        .get_mut::<Resources>()
        .unwrap()
        .surface_banks
        .finish_pending();
    if waited {
        pixels = frame(resources).0;
    }
    // How many pipeline variants this function's bank has compiled.
    let built = source.and_then(|source| {
        resources
            .get::<Resources>()
            .unwrap()
            .surface_banks
            .get(hdr_samples, source)
            .map(ScenePipelines::built_variant_count)
    });
    (
        at(&pixels, -CENTER, 0.5),
        at_uv(&pixels, CENTER, case.sample_uvs[0], v0),
        at_uv(&pixels, CENTER, case.sample_uvs[1], v1),
        took,
        built,
        waited.then_some(early),
    )
}

pub(super) fn verify(device: &wgpu::Device, queue: &wgpu::Queue, hdr_samples: u32) {
    let mut r = Resources::new(device, queue, COLOR, 1);
    r.enable_hdr(device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let hdr = DisplayProfile::SurfaceHdr { exposure_stops: 0. };

    // Left plane at u 0.5; right plane at u 0.25 and 0.75; with the time taken.
    let mut seconds = 0.0_f32;
    // Lit planes for the emission cases; Unlit ignores emission.
    let lit = std::cell::Cell::new(false);
    // PBR planes under a sun: the left one authored with this roughness and
    // metallic, the right one with 0.5 and 0 and the function under test.
    let pbr = std::cell::Cell::new(None::<[f32; 2]>);
    // Maps and parameter values on the right plane.
    let extra = std::cell::RefCell::new(Extra::default());
    let sample_uvs = std::cell::Cell::new([0.25_f32, 0.75]);
    // The V of each right-plane sample; 0.5 is world height 0.
    let sample_vs = std::cell::Cell::new([0.5_f32, 0.5]);
    let mut render_at = |display, source: Option<&str>, seconds: f32| {
        render_planes(
            device,
            queue,
            &context,
            &mut resources,
            hdr_samples,
            display,
            source,
            seconds,
            PlaneCase {
                pbr: pbr.get(),
                lit: lit.get(),
                extra: &extra.borrow(),
                sample_uvs: sample_uvs.get(),
                sample_vs: sample_vs.get(),
            },
        )
    };
    let mut render = |display, source: Option<&str>| render_at(display, source, 0.0);
    let close = |actual: [u8; 3], expected: [u8; 3]| {
        actual
            .iter()
            .zip(expected)
            .all(|(&a, e)| a.abs_diff(e) <= 3)
    };
    let tint = TINT.map(egui::ecolor::gamma_u8_from_linear_f32);

    let (plain, left, right, _, _, _) = render(hdr, None);
    assert!(
        close(plain, tint) && close(left, tint) && close(right, tint),
        "without a function both planes show the tint {tint:?}: {plain:?} {left:?} {right:?}"
    );
    let (plain, left, right, first, built, early) = render(hdr, Some(HALVES));
    assert!(
        early.is_some_and(|early| close(early, tint)),
        "the frame that starts a compile draws the plain material: {early:?}"
    );
    assert!(
        close(plain, tint),
        "the plain plane is untouched: {plain:?}"
    );
    assert!(
        close(left, [0, 255, 0]) && close(right, [0, 0, 255]),
        "the function colours its plane by UV: {left:?} {right:?}"
    );
    assert_eq!(built, Some(1), "one variant compiled, not the whole bank");
    let (_, again_left, again_right, second, built, _) = render(hdr, Some(HALVES));
    assert_eq!((again_left, again_right), (left, right));
    assert_eq!(built, Some(1), "and it is reused");

    // The base colour and the world position reach the function.
    let (plain, left, right, _, _, _) = render(hdr, Some(BY_WORLD));
    assert!(close(plain, tint));
    assert!(
        close(left, [0; 3]) && close(right, tint),
        "base times a world-space step: {left:?} {right:?}"
    );

    // A source that fails the contract draws as the plain material.
    let invalid = "fn surface(base: vec3<f32>) -> vec3<f32> { return base; }";
    let (plain, left, right, _, built, _) = render(hdr, Some(invalid));
    assert!(
        close(plain, tint) && close(left, tint) && close(right, tint),
        "an invalid function falls back: {left:?} {right:?}"
    );
    assert_eq!(built, None);

    // A function that takes time follows the seconds of Play.
    drop(render);
    let gamma = egui::ecolor::gamma_u8_from_linear_f32;
    for at in [0.25_f32, 1.5, 7.75] {
        seconds = at;
        let (plain, left, right, _, _, _) = render_at(hdr, Some(BY_TIME), seconds);
        let expected = [gamma(at.fract()), gamma(0.25), 0];
        assert!(
            close(plain, tint),
            "the plain plane ignores time: {plain:?}"
        );
        assert!(
            close(left, expected) && close(right, expected),
            "at {at} s expected {expected:?}: {left:?} {right:?}"
        );
    }
    // Use known UVs away from stripe edges and unlit output so the expected
    // display codes follow directly from the two authored linear colors.
    let dark = [0.03, 0.05, 0.055].map(gamma);
    let amber = [0.92, 0.43, 0.045].map(gamma);
    let [graph, control] = belt_materials();
    for (uvs, time, speed, expected) in [
        ([1. / 16., 3. / 16.], 0., 1., [dark, amber]),
        ([1. / 16., 3. / 16.], 0.5, 1., [amber, dark]),
        ([1. / 32., 1. / 32.], 0.25, 1., [dark, dark]),
        ([1. / 32., 1. / 32.], 0.25, -1., [amber, amber]),
    ] {
        sample_uvs.set(uvs);
        extra
            .borrow_mut()
            .parameters
            .insert("speed".into(), [speed, 0., 0., 0.]);
        let pair = [&graph, &control].map(|material| {
            let (_, a, b, _, variants, _) =
                render_at(hdr, material.surface_shader.as_deref(), time);
            assert_eq!(variants, Some(1));
            [a, b]
        });
        for (i, reference) in expected.iter().enumerate() {
            for (channel, &wanted) in reference.iter().enumerate() {
                let g = pair[0][i][channel];
                let c = pair[1][i][channel];
                assert!(g.abs_diff(c) <= 2 && g.abs_diff(wanted) <= 2,
                    "belt U={:?} time={time} speed={speed}: graph={:?} control={:?} expected={expected:?}", uvs[i], pair[0], pair[1]);
            }
        }
    }
    sample_uvs.set([0.25, 0.75]);
    extra.borrow_mut().parameters.clear();
    let mut render = |display, source: Option<&str>| render_at(display, source, seconds);

    // Legacy SDR does not run surface functions.
    let (_, left, right, _, _, _) = render(DisplayProfile::LegacySdr, Some(HALVES));
    assert!(
        close(left, tint) && close(right, tint),
        "Legacy SDR draws the plain material: {left:?} {right:?}"
    );
    // Emission functions, on lit planes.
    lit.set(true);
    let linear = |pixel: [u8; 3]| pixel.map(egui::ecolor::linear_f32_from_gamma_u8);
    let (plain, left, _, _, _, _) = render(hdr, None);
    assert!(
        close(plain, left),
        "both lit planes match: {plain:?} {left:?}"
    );
    let (plain_now, glowing, _, _, _, _) = render(hdr, Some(GLOW));
    assert!(close(plain_now, plain), "the plain plane does not glow");
    let expected = {
        let base = linear(plain);
        [base[0], base[1] + 0.5, base[2]].map(|value| gamma(value.min(1.0)))
    };
    assert!(
        close(glowing, expected),
        "half green light is added to the lit colour {plain:?}: expected {expected:?}, got {glowing:?}"
    );
    // Above 1 is brighter than 1 where the exposure leaves room to see it.
    let dim = DisplayProfile::SurfaceHdr {
        exposure_stops: -3.,
    };
    let (_, one, _, _, _, _) = render(dim, Some(GLOW_ONE));
    let (_, four, _, _, _, _) = render(dim, Some(GLOW_FOUR));
    assert!(
        (0..3).all(|i| i16::from(four[i]) - i16::from(one[i]) >= 60)
            && four.iter().all(|&v| v < 250),
        "emission 4 must exceed 1 below the clamp: {one:?} -> {four:?}"
    );
    // Both functions in one source: the base goes black right of the middle,
    // the glow covers the whole plane.
    let (_, lit_half, dark_half, _, _, _) = render(hdr, Some(BOTH));
    assert!(
        close(lit_half, expected),
        "left of the middle: lit colour plus glow {expected:?}, got {lit_half:?}"
    );
    assert!(
        close(dark_half, [0, gamma(0.5), 0]),
        "right of the middle: only the glow, got {dark_half:?}"
    );
    // Unlit keeps ignoring emission.
    lit.set(false);
    let (_, unlit_glow, _, _, _, _) = render(hdr, Some(GLOW));
    assert!(
        close(unlit_glow, tint),
        "Unlit ignores emission: {unlit_glow:?}"
    );
    // Roughness and metallic functions: a function returning a value must
    // look like a material authored with that value.
    let far = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).any(|(&a, b)| a.abs_diff(b) >= 12);
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= 6);
    let metal =
        "fn metallic(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base + 1.0; }";
    let rough =
        "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base + 0.4; }";
    pbr.set(Some([0.5, 1.0]));
    let (metal_authored, plain_right, _, _, _, _) = render(hdr, None);
    assert!(
        far(metal_authored, plain_right),
        "metallic 1 and 0 must look different to be a test: {metal_authored:?} {plain_right:?}"
    );
    let (metal_authored, metal_function, _, _, _, _) = render(hdr, Some(metal));
    assert!(
        near(metal_authored, metal_function),
        "a metallic function returning 1 matches metallic 1: {metal_authored:?} {metal_function:?}"
    );
    pbr.set(Some([0.9, 0.0]));
    let (rough_authored, plain_right, _, _, _, _) = render(hdr, None);
    let (_, rough_function, _, _, _, _) = render(hdr, Some(rough));
    assert!(
        near(rough_authored, rough_function),
        "a roughness function returning 0.9 matches roughness 0.9: {rough_authored:?} {rough_function:?}"
    );
    let rough_differs = far(rough_authored, plain_right);
    // A normal function, on the right-hand plane under the sun: returning the normal it was given changes nothing,
    // tilting it changes the lighting, and a result with no direction is
    // dropped instead of blackening the surface.
    let same =
        "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }";
    let tilted = "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base + vec3<f32>(3.0, 0.0, 1.0); }";
    let none = "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * 0.0; }";
    pbr.set(Some([0.5, 0.0]));
    let (_, flat, _, _, _, _) = render(hdr, None);
    let (_, same_normal, _, _, _, _) = render(hdr, Some(same));
    let (_, tilted_normal, _, _, _, _) = render(hdr, Some(tilted));
    let (_, no_normal, _, _, _, _) = render(hdr, Some(none));
    pbr.set(None);
    assert!(
        near(flat, same_normal),
        "returning the given normal changes nothing: {flat:?} {same_normal:?}"
    );
    assert!(
        far(flat, tilted_normal),
        "a tilted normal is lit differently: {flat:?} {tilted_normal:?}"
    );
    assert!(
        near(flat, no_normal),
        "a result with no direction keeps the surface's own normal: {flat:?} {no_normal:?}"
    );
    // A graph's Normal output under the same sun: (0.5, 0.5, 1) is the flat
    // tangent-space normal and draws as no normal; a constant tilt draws as
    // a Normal map texel that stores the same vector.
    let normal_graph = |value: [f32; 3]| {
        use rot_scene::MaterialNodeKind as K;
        graph_source(vec![
            ("base", K::BaseColor),
            (
                "tilt",
                K::Color {
                    value,
                    parameter: None,
                },
            ),
            (
                "out",
                K::Output {
                    color: Some("base".into()),
                    emission: None,
                    roughness: None,
                    metallic: None,
                    opacity: None,
                    vertex_offset: None,
                    coat: None,
                    normal: Some("tilt".into()),
                },
            ),
        ])
    };
    let texel = [217_u8, 140, 222, 255];
    let stored = [texel[0], texel[1], texel[2]].map(|byte| f32::from(byte) / 255.0);
    pbr.set(Some([0.5, 0.0]));
    let (_, graph_flat, _, _, _, _) = render(hdr, Some(&normal_graph([0.5, 0.5, 1.0])));
    let (_, graph_tilt, _, _, _, _) = render(hdr, Some(&normal_graph(stored)));
    extra.borrow_mut().normal = Some(row_texture(rot_assets::TextureRole::Normal, [texel; 2]));
    let (_, mapped_tilt, _, _, _, _) = render(hdr, None);
    extra.borrow_mut().normal = None;
    pbr.set(None);
    let within =
        |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).map(|(&a, b)| a.abs_diff(b)).max().unwrap();
    assert!(
        within(flat, graph_flat) <= 3,
        "a Normal of (0.5, 0.5, 1) draws as no normal: {flat:?} {graph_flat:?}"
    );
    assert!(
        far(flat, graph_tilt),
        "a tilted Normal is lit differently: {flat:?} {graph_tilt:?}"
    );
    assert!(
        within(mapped_tilt, graph_tilt) <= 3,
        "a tilted Normal matches a Normal map texel of the same vector: {mapped_tilt:?} {graph_tilt:?}"
    );
    eprintln!(
        "GPU probe: graph Normal output passed; flat {flat:?} = (0.5, 0.5, 1) {graph_flat:?}, Normal map texel {texel:?} {mapped_tilt:?} = graph {graph_tilt:?}"
    );
    // A function that reads the material's texture compiles into the real
    // pipeline and samples what is bound: without a texture, the white
    // fallback, at any UV, in place of the tint.
    let texel = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base_texture(uv).rgb; }";
    let moved = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base_texture(uv * 3.0 + vec2<f32>(time, 0.25)).rgb; }";
    let (_, plain_tint, _, _, _, _) = render(hdr, None);
    let (_, read, _, _, _, _) = render(hdr, Some(texel));
    let (_, read_moved, _, _, _, _) = render(hdr, Some(moved));
    assert!(
        close(plain_tint, tint),
        "the plain material: {plain_tint:?}"
    );
    for (name, pixel) in [("at its own UV", read), ("at a moved UV", read_moved)] {
        assert!(
            pixel.iter().all(|&channel| channel >= 250),
            "the fallback texture is white {name}: {pixel:?}"
        );
    }
    assert!(
        far(read, plain_tint),
        "{read:?} against the tint {plain_tint:?}"
    );
    // The material's other maps: a function returning roughness_texture(uv).r
    // reads each half of a 2 × 1 Roughness map, sampled nearest.
    let reads_roughness = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3(roughness_texture(uv).r); }";
    *extra.borrow_mut() = Extra {
        roughness: Some(Arc::new(rot_assets::Texture {
            sampling: Default::default(),
            role: rot_assets::TextureRole::Roughness,
            format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::Roughness),
            width: 2,
            height: 1,
            // A complete mip chain, as an imported map has.
            mips: vec![
                rot_assets::TextureMip {
                    width: 2,
                    height: 1,
                    bytes: vec![51, 204],
                },
                rot_assets::TextureMip {
                    width: 1,
                    height: 1,
                    bytes: vec![128],
                },
            ],
        })),
        ..Default::default()
    };
    // The first frame compiles the function and uploads the map.
    render(hdr, Some(reads_roughness));
    let (plain_rough, low, high, _, _, _) = render(hdr, Some(reads_roughness));
    let (low_expected, high_expected) = ([gamma(0.2); 3], [gamma(0.8); 3]);
    assert!(close(plain_rough, tint), "the plain plane: {plain_rough:?}");
    assert!(
        close(low, low_expected) && close(high, high_expected),
        "roughness_texture reads 0.2 left and 0.8 right: expected {low_expected:?} {high_expected:?}, got {low:?} {high:?}"
    );
    // Without the map the same function reads the white fallback.
    *extra.borrow_mut() = Extra::default();
    let (_, unmapped, _, _, _, _) = render(hdr, Some(reads_roughness));
    assert!(
        unmapped.iter().all(|&channel| channel >= 250),
        "an empty Roughness slot reads white: {unmapped:?}"
    );

    // A named parameter: one function, values changed between frames.
    let by_parameter = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, stripe: vec3<f32>) -> vec3<f32> { return stripe; }";
    let stripe = |value: [f32; 4]| Extra {
        parameters: BTreeMap::from([("stripe".into(), value)]),
        ..Default::default()
    };
    *extra.borrow_mut() = stripe([1., 0., 0., 0.]);
    let (_, _, _, _, _, compiled) = render(hdr, Some(by_parameter));
    assert!(compiled.is_some(), "a new function compiles once");
    let (plain_red, red, _, _, red_built, red_compiled) = render(hdr, Some(by_parameter));
    assert!(close(plain_red, tint), "the plain plane: {plain_red:?}");
    assert!(close(red, [255, 0, 0]), "stripe red: {red:?}");
    assert!(red_compiled.is_none());
    let mut readings = vec![red];
    for (value, expected) in [
        ([0., 1., 0., 0.], [0, 255, 0]),
        ([0., 0., 1., 9.], [0, 0, 255]),
    ] {
        *extra.borrow_mut() = stripe(value);
        let (_, left, right, _, built, compiled) = render(hdr, Some(by_parameter));
        assert!(
            close(left, expected) && close(right, expected),
            "stripe {value:?}: expected {expected:?}, got {left:?} {right:?}"
        );
        assert!(
            compiled.is_none(),
            "a new value starts no compile: {value:?}"
        );
        assert_eq!(built, red_built, "and builds no pipeline: {value:?}");
        readings.push(right);
    }
    // Two material instances of one shader parent: each plane draws its
    // own override of the parent's value, and no pipeline is added.
    let parent = OpaqueMaterial {
        name: Some("Stripe".into()),
        tint: TINT,
        response: MaterialResponse::Unlit,
        surface_shader: Some(by_parameter.into()),
        shader_parameters: BTreeMap::from([("stripe".into(), [0.5, 0.5, 0.5, 0.])]),
        ..Default::default()
    };
    let mut library = rot_scene::MaterialLibrary::default();
    let parent_bytes = rot_scene::MaterialSource::new(parent)
        .unwrap()
        .write_json()
        .unwrap();
    library.insert("stripe", "stripe", &parent_bytes, None);
    let instances = [("red", [1., 0., 0., 0.]), ("blue", [0., 0., 1., 0.])].map(|(id, value)| {
        let overrides = rot_scene::MaterialOverrides {
            shader_parameters: BTreeMap::from([("stripe".into(), value)]),
            ..Default::default()
        };
        let bytes = rot_scene::MaterialInstance::new(None, "stripe", overrides)
            .unwrap()
            .write_json()
            .unwrap();
        library.insert(id, id, &bytes, None);
        library.resolve(id).unwrap().material
    });
    assert_eq!(instances[0].surface_shader, instances[1].surface_shader);
    *extra.borrow_mut() = Extra {
        materials: Some(instances),
        ..Default::default()
    };
    let (red_instance, _, blue_instance, _, built, compiled) = render(hdr, Some(by_parameter));
    assert!(
        close(red_instance, [255, 0, 0]) && close(blue_instance, [0, 0, 255]),
        "each instance draws its own stripe: {red_instance:?} {blue_instance:?}"
    );
    assert!(compiled.is_none(), "the instances start no compile");
    assert_eq!(built, red_built, "and share the parent's pipeline");
    // A declared parameter without a value reads zero.
    *extra.borrow_mut() = Extra::default();
    let (_, unset, _, _, built, compiled) = render(hdr, Some(by_parameter));
    assert!(close(unset, [0; 3]), "an unset parameter is 0: {unset:?}");
    assert!(compiled.is_none() && built == red_built);
    // The shader's own textures: texture_a and texture_b read their slots
    // at bindings 7 and 8, an empty slot reads white, and the tick decides
    // the colour space.
    use rot_assets::TextureRole::{BaseColor, Data};
    let (dark, light) = ([51, 51, 51, 255], [204, 204, 204, 255]);
    let read_a = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_a(uv).rgb; }";
    let read_b = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_b(uv).rgb; }";
    let halves = row_texture(Data, [dark, light]);
    let flipped = row_texture(Data, [light, dark]);
    let shader = |textures: Vec<Option<Arc<rot_assets::Texture>>>| Extra {
        shader_textures: textures,
        ..Default::default()
    };
    let (low_expected, high_expected) = ([gamma(0.2); 3], [gamma(0.8); 3]);
    let mut texture_reads = Vec::new();
    for (source, slots, expected) in [
        (
            read_a,
            vec![Some(Arc::clone(&halves))],
            [low_expected, high_expected],
        ),
        (
            read_b,
            vec![None, Some(Arc::clone(&halves))],
            [low_expected, high_expected],
        ),
        (
            read_a,
            vec![Some(Arc::clone(&flipped)), Some(Arc::clone(&halves))],
            [high_expected, low_expected],
        ),
        (
            read_b,
            vec![Some(Arc::clone(&halves)), Some(Arc::clone(&flipped))],
            [high_expected, low_expected],
        ),
        // Unset slots read the white fallback.
        (read_a, vec![], [[255; 3]; 2]),
        (read_b, vec![Some(Arc::clone(&halves))], [[255; 3]; 2]),
    ] {
        *extra.borrow_mut() = shader(slots.clone());
        // The first frame may compile the function and upload the textures.
        render(hdr, Some(source));
        let (plain_now, left, right, _, _, _) = render(hdr, Some(source));
        assert!(close(plain_now, tint), "the plain plane: {plain_now:?}");
        assert!(
            close(left, expected[0]) && close(right, expected[1]),
            "{source} with {} slot(s): expected {expected:?}, got {left:?} {right:?}",
            slots.len()
        );
        texture_reads.push([left, right]);
    }
    // A graph Sample Texture node draws what the same hand-written read
    // draws, pixel for pixel: each slot, a connected coordinate, one channel.
    let graph_reads = graph_sample_cases(&halves, [low_expected, high_expected]).map(
        |(nodes, wgsl, slots, expected)| {
            let source = graph_source(nodes);
            *extra.borrow_mut() = shader(slots);
            let pixels = [&source as &str, wgsl].map(|source| {
                render(hdr, Some(source));
                let (_, left, right, _, _, _) = render(hdr, Some(source));
                [left, right]
            });
            assert_eq!(pixels[0], pixels[1], "graph {source} differs from {wgsl}");
            assert!(
                close(pixels[0][0], expected[0]) && close(pixels[0][1], expected[1]),
                "{source}: expected {expected:?}, got {:?}",
                pixels[0]
            );
            pixels[0]
        },
    );
    // The Output's other inputs draw what the same hand-written functions
    // draw, pixel for pixel: the plain plane, then U 0.25 and 0.75.
    *extra.borrow_mut() = Extra::default();
    let mut matched = |nodes, wgsl: &str| {
        let source = graph_source(nodes);
        let pixels = [&source as &str, wgsl].map(|source| {
            render(hdr, Some(source));
            let (plain, left, right, _, _, _) = render(hdr, Some(source));
            [plain, left, right]
        });
        assert_eq!(pixels[0], pixels[1], "graph {source} differs from {wgsl}");
        pixels[0]
    };
    let [glow_case, metal_case, fade_case] = graph_output_cases();
    lit.set(true);
    let [lit_plain, unlit_half, glow_half] = matched(glow_case.0, glow_case.1);
    let glow_expected = {
        let base = linear(lit_plain);
        [base[0], base[1] + 0.5, base[2]].map(|value| gamma(value.min(1.0)))
    };
    assert!(
        close(unlit_half, lit_plain) && close(glow_half, glow_expected),
        "graph emission glows right of U 0.5 only: {lit_plain:?} -> {unlit_half:?} {glow_half:?}, expected {glow_expected:?}"
    );
    lit.set(false);
    // The left plane is authored with roughness 0.9 and metallic 1.
    pbr.set(Some([0.9, 1.0]));
    let [metal_authored_09, dielectric_half, metal_half] = matched(metal_case.0, metal_case.1);
    pbr.set(None);
    assert!(
        near(metal_half, metal_authored_09) && far(dielectric_half, metal_half),
        "graph roughness 0.9 and metallic 0 then 1: {dielectric_half:?} {metal_half:?}, authored {metal_authored_09:?}"
    );
    extra.borrow_mut().alpha_mode = rot_scene::AlphaMode::Blend;
    let [_, clear_half, fade_half] = matched(fade_case.0.clone(), fade_case.1);
    let fade_expected = TINT.map(|channel| gamma(channel * 0.5));
    assert!(
        close(clear_half, [0; 3]) && close(fade_half, fade_expected),
        "graph opacity 0 then 0.5 over black: {clear_half:?} {fade_half:?}, expected {fade_expected:?}"
    );
    // Other alpha modes ignore it.
    extra.borrow_mut().alpha_mode = rot_scene::AlphaMode::Opaque;
    let opaque_fade = matched(fade_case.0, fade_case.1);
    assert!(
        opaque_fade.iter().all(|&pixel| close(pixel, tint)),
        "Opacity has no effect on an Opaque material: {opaque_fade:?}"
    );
    *extra.borrow_mut() = Extra::default();
    // One mid-grey image as Linear data reads 0.5; as colour it is decoded
    // from sRGB and reads about 0.22. A test only if they differ.
    let grey = [128, 128, 128, 255];
    *extra.borrow_mut() = shader(vec![Some(row_texture(Data, [grey, grey]))]);
    render(hdr, Some(read_a));
    let (_, linear_grey, _, _, data_built, _) = render(hdr, Some(read_a));
    *extra.borrow_mut() = shader(vec![Some(row_texture(BaseColor, [grey, grey]))]);
    let (_, srgb_grey, _, _, colour_built, compiled) = render(hdr, Some(read_a));
    assert!(
        close(linear_grey, [gamma(128. / 255.); 3])
            && close(srgb_grey, [128; 3])
            && far(linear_grey, srgb_grey),
        "linear and sRGB copies of mid grey read differently: {linear_grey:?} {srgb_grey:?}"
    );
    // Swapping the texture is a new binding, never a new pipeline.
    assert!(compiled.is_none(), "a new texture starts no compile");
    assert_eq!(data_built, colour_built, "and builds no pipeline");
    // A terrain-layer material draws as before: on a mesh without vertex
    // colours it is all its base, whatever its layer holds.
    *extra.borrow_mut() = Extra {
        terrain_layers: vec![row_texture(BaseColor, [[0, 0, 255, 255]; 2])],
        ..Default::default()
    };
    render(hdr, None);
    let (_, layered_left, layered_right, _, _, _) = render(hdr, None);
    let (groups, ..) = draws_extra(
        None,
        (MaterialResponse::Unlit, 0.),
        (MaterialResponse::Unlit, 0.),
        &extra.borrow(),
    );
    assert!(
        groups
            .iter()
            .any(|group| group.binding.layers[0] == Some("layer0".into())),
        "the layer still binds at 7"
    );
    assert!(
        close(layered_left, tint) && close(layered_right, tint),
        "a terrain-layer plane without colours is all base: {layered_left:?} {layered_right:?}"
    );
    *extra.borrow_mut() = Extra::default();
    // Maths nodes and World Y draw what the same hand-written WGSL draws,
    // pixel for pixel, and near the values worked out here.
    let mut maths_reads = Vec::new();
    for case in graph_maths_cases() {
        let source = graph_source(case.nodes);
        sample_uvs.set(case.uvs.map(|[u, _]| u));
        sample_vs.set(case.uvs.map(|[_, v]| v));
        let pixels = [&source as &str, case.wgsl].map(|source| {
            render_at(hdr, Some(source), case.time);
            let (plain, left, right, _, _, _) = render_at(hdr, Some(source), case.time);
            assert!(
                close(plain, tint),
                "{}: the plain plane {plain:?}",
                case.name
            );
            [left, right]
        });
        let expected = case.expected.map(|colour| colour.map(gamma));
        assert_eq!(
            pixels[0], pixels[1],
            "{}: graph {source} differs from {}",
            case.name, case.wgsl
        );
        assert!(
            close(pixels[0][0], expected[0]) && close(pixels[0][1], expected[1]),
            "{}: expected {expected:?}, got {:?}",
            case.name,
            pixels[0]
        );
        maths_reads.push((case.name, pixels[0]));
    }
    sample_uvs.set([0.25, 0.75]);
    sample_vs.set([0.5, 0.5]);
    eprintln!("GPU probe: graph maths nodes matched WGSL pixel for pixel {maths_reads:?}");
    eprintln!("GPU probe: graph Sample Texture matched WGSL pixel for pixel {graph_reads:?}");
    eprintln!(
        "GPU probe: graph Output inputs matched WGSL pixel for pixel; emission {lit_plain:?} -> {unlit_half:?} {glow_half:?}, metallic 0 then 1 at roughness 0.9 {dielectric_half:?} {metal_half:?} (authored {metal_authored_09:?}), Blend opacity 0 then 0.5 {clear_half:?} {fade_half:?}, Opaque ignores it {opaque_fade:?}"
    );
    eprintln!(
        "GPU probe: shader textures passed; texture_a/texture_b halves {texture_reads:?}, mid grey linear {linear_grey:?} vs sRGB {srgb_grey:?}, {data_built:?} pipeline variant(s) across the swap, terrain layer plane {layered_left:?}"
    );
    eprintln!(
        "GPU probe: material maps and parameters passed; roughness halves {low:?} {high:?}, empty {unmapped:?}; stripe red, green, blue {readings:?}, unset {unset:?}, {red_built:?} pipeline variant(s) throughout"
    );
    eprintln!(
        "GPU probe: material texture read passed; tint {plain_tint:?}, base_texture {read:?} and moved {read_moved:?}"
    );
    eprintln!(
        "GPU probe: material normal function passed; flat {flat:?} = same {same_normal:?} = zero {no_normal:?}, tilted {tilted_normal:?}"
    );
    eprintln!(
        "GPU probe: material roughness and metallic functions passed; metallic 1 {metal_authored:?} = {metal_function:?}, roughness 0.9 {rough_authored:?} = {rough_function:?} (0.5 reads {plain_right:?}, distinguishable: {rough_differs})"
    );
    eprintln!(
        "GPU probe: material emission function passed; lit {plain:?} + glow -> {glowing:?}, 1 -> 4 at -3 stops {one:?} -> {four:?}"
    );
    eprintln!(
        "GPU probe: material surface function passed; the frame that starts a new function's compile {:.1} ms, a later frame {:.1} ms",
        first.as_secs_f64() * 1e3,
        second.as_secs_f64() * 1e3
    );
}

/// Each of `uvs` on the right plane moved to the centre of the pixel it
/// falls in, where the shader runs, so a value that changes quickly across
/// the plane is predicted where it is drawn. The plane faces the camera, so
/// the centre at the point's own depth lies on it.
fn pixel_centres(uvs: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
    let mut camera = Camera {
        distance: 2.25,
        ..Default::default()
    };
    camera.set_preset(ViewPreset::Front);
    let (view, projection, _) = camera.matrices(SIZE[0] as f32 / SIZE[1] as f32);
    let clip = projection * view;
    let inverse = clip.inverse();
    let size = [SIZE[0] as f32, SIZE[1] as f32];
    uvs.map(|[u, v]| {
        let world = Vec3::new(
            CENTER + (2. * u - 1.) * HALF_WIDTH,
            (2. * v - 1.) * HALF_WIDTH,
            0.5,
        );
        let ndc = clip.project_point3(world);
        let x = ((ndc.x * 0.5 + 0.5) * size[0]).floor() + 0.5;
        let y = ((0.5 - ndc.y * 0.5) * size[1]).floor() + 0.5;
        let centre = inverse.project_point3(Vec3::new(
            x / size[0] * 2. - 1.,
            1. - y / size[1] * 2.,
            ndc.z,
        ));
        assert!((centre.z - 0.5).abs() < 1e-4, "{centre}");
        [
            ((centre.x - CENTER) / HALF_WIDTH + 1.) / 2.,
            (centre.y / HALF_WIDTH + 1.) / 2.,
        ]
    })
}

/// A named graph and the seconds of Play it is drawn at.
type TimedGraph = (
    &'static str,
    Vec<(&'static str, rot_scene::MaterialNodeKind)>,
    f32,
);

/// Gradient Noise and Voronoi graphs, each weighting a black to white Mix,
/// with the seconds of Play each is drawn at: at the mesh UV, at a wired U,
/// and scrolled by Time.
fn graph_noise_cases() -> Vec<TimedGraph> {
    use rot_scene::MaterialNodeKind as K;
    let id = |id: &str| Some(id.to_owned());
    let grey = |mut nodes: Vec<(&'static str, K)>| {
        nodes.extend([
            (
                "black",
                K::Color {
                    value: [0.0; 3],
                    parameter: None,
                },
            ),
            (
                "white",
                K::Color {
                    value: [1.0; 3],
                    parameter: None,
                },
            ),
            (
                "grey",
                K::Mix {
                    a: id("black"),
                    b: id("white"),
                    weight: id("w"),
                },
            ),
            (
                "out",
                K::Output {
                    color: id("grey"),
                    emission: None,
                    roughness: None,
                    metallic: None,
                    opacity: None,
                    vertex_offset: None,
                    coat: None,
                    normal: None,
                },
            ),
        ]);
        nodes
    };
    vec![
        (
            "gradient noise at the mesh UV",
            grey(vec![(
                "w",
                K::GradientNoise {
                    u: None,
                    v: None,
                    scale: 8.0,
                },
            )]),
            0.0,
        ),
        (
            "voronoi at the mesh UV",
            grey(vec![(
                "w",
                K::Voronoi {
                    u: None,
                    v: None,
                    scale: 6.0,
                },
            )]),
            0.0,
        ),
        (
            "gradient noise across world Y",
            grey(vec![
                ("y", K::WorldY),
                (
                    "w",
                    K::GradientNoise {
                        u: id("y"),
                        v: None,
                        scale: 5.0,
                    },
                ),
            ]),
            0.0,
        ),
        (
            "voronoi scrolled by time",
            grey(vec![
                ("u", K::UvU),
                ("time", K::Time),
                (
                    "scrolled",
                    K::Add {
                        a: id("u"),
                        b: id("time"),
                    },
                ),
                (
                    "w",
                    K::Voronoi {
                        u: id("scrolled"),
                        v: None,
                        scale: 4.0,
                    },
                ),
            ]),
            0.75,
        ),
    ]
}

/// Normal From Height graphs drawn as their colour, the normal stored 0 to
/// 1, with the seconds of Play each is drawn at: over noise at the mesh UV,
/// over Voronoi, and over noise read at World X scrolled by Time, which
/// steps the world point along the plane.
fn graph_height_cases() -> Vec<TimedGraph> {
    use rot_scene::MaterialNodeKind as K;
    let id = |id: &str| Some(id.to_owned());
    let shown = |mut nodes: Vec<(&'static str, K)>, strength: f32| {
        nodes.extend([
            (
                "bump",
                K::NormalFromHeight {
                    height: id("h"),
                    strength: None,
                    default_strength: strength,
                },
            ),
            (
                "out",
                K::Output {
                    color: id("bump"),
                    emission: None,
                    roughness: None,
                    metallic: None,
                    opacity: None,
                    vertex_offset: None,
                    coat: None,
                    normal: None,
                },
            ),
        ]);
        nodes
    };
    vec![
        (
            "normal from height of gradient noise at the mesh UV",
            shown(
                vec![(
                    "h",
                    K::GradientNoise {
                        u: None,
                        v: None,
                        scale: 8.0,
                    },
                )],
                0.1,
            ),
            0.0,
        ),
        (
            "normal from height of voronoi at the mesh UV",
            shown(
                vec![(
                    "h",
                    K::Voronoi {
                        u: None,
                        v: None,
                        scale: 6.0,
                    },
                )],
                0.05,
            ),
            0.0,
        ),
        (
            "normal from height of noise across the world, scrolled by time",
            shown(
                vec![
                    ("x", K::WorldX),
                    ("y", K::WorldY),
                    ("time", K::Time),
                    (
                        "scrolled",
                        K::Add {
                            a: id("x"),
                            b: id("time"),
                        },
                    ),
                    (
                        "h",
                        K::GradientNoise {
                            u: id("scrolled"),
                            v: id("y"),
                            scale: 5.0,
                        },
                    ),
                ],
                0.2,
            ),
            0.75,
        ),
    ]
}

/// The editor's Node Preview evaluator agrees with the shader: each maths
/// case and each Sample Texture case, read back at its two samples on the
/// right plane, matches the value the CPU evaluator gives the node feeding
/// Output's Color at the same UV, world position and time. Readings and
/// predictions are sRGB bytes; they agree within 3 of 255 in each channel.
/// No sample sits on a Step or Fract edge. The noise and Normal From Height
/// cases are read at eight points each.
#[test]
#[ignore = "requires a Vulkan device; root runs for rendering changes"]
fn material_graph_preview_gpu_probe() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("Vulkan adapter");
    let descriptor = wgpu::DeviceDescriptor {
        required_features: adapter.features()
            & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::POLYGON_MODE_LINE),
        ..Default::default()
    };
    let (device, queue) =
        pollster::block_on(adapter.request_device(&descriptor)).expect("Vulkan device");
    let Some(hdr_samples) = supported_hdr_samples(&adapter, &device, 1) else {
        eprintln!("GPU probe: HDR format unavailable; graph preview cases skipped");
        return;
    };
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let hdr = DisplayProfile::SurfaceHdr { exposure_stops: 0. };
    // Both readings of `source` on the right plane at `uvs` (U, and V up
    // the plane), after the frame that may compile it and upload textures.
    let mut read = |source: &str, seconds: f32, extra: &Extra, uvs: [[f32; 2]; 2]| {
        let mut draw = || {
            render_planes(
                &device,
                &queue,
                &context,
                &mut resources,
                hdr_samples,
                hdr,
                Some(source),
                seconds,
                PlaneCase {
                    pbr: None,
                    lit: false,
                    extra,
                    sample_uvs: uvs.map(|[u, _]| u),
                    sample_vs: uvs.map(|[_, v]| v),
                },
            )
        };
        draw();
        let (_, left, right, _, _, _) = draw();
        [left, right]
    };
    // What the evaluator gives at the same samples. The graph's UV has V
    // flipped from the mesh's, as `surface.wgsl` passes it; the plane is
    // at z 0.5 and its world X and Y follow the samples as `at_uv` reads.
    let predict =
        |nodes: &[(&'static str, rot_scene::MaterialNodeKind)],
         seconds: f32,
         uvs: [[f32; 2]; 2],
         sample: &dyn Fn(rot_scene::MaterialTextureSlot, [f32; 2]) -> [f32; 4]| {
            let graph = rot_scene::MaterialGraph {
                nodes: nodes
                    .iter()
                    .map(|(id, kind)| rot_scene::MaterialNode {
                        id: (*id).into(),
                        position: [0.0; 2],
                        kind: kind.clone(),
                    })
                    .collect(),
            };
            let colour = graph
                .nodes
                .iter()
                .find_map(|node| node.kind.input(rot_scene::MaterialPort::Color))
                .expect("the Output's Color is connected");
            let index = graph
                .nodes
                .iter()
                .position(|node| node.id == colour)
                .unwrap();
            let evaluator = graph.node_evaluator(index).unwrap();
            let parameters = BTreeMap::new();
            let inputs = rot_scene::MaterialInputs {
                base: TINT,
                parameters: &parameters,
                switches: &BTreeMap::new(),
                shared: None,
                sample,
            };
            uvs.map(|[u, v]| {
                let at = rot_scene::MaterialPoint {
                    uv: [u, 1.0 - v],
                    world: [
                        CENTER + (2. * u - 1.) * HALF_WIDTH,
                        (2. * v - 1.) * HALF_WIDTH,
                        0.5,
                    ],
                    time: seconds,
                    facing: 1.0,
                };
                let value = evaluator.evaluate(&at, &inputs, &mut Vec::new());
                let channels = value.channels();
                std::array::from_fn(|channel| {
                    let linear = channels[channel.min(channels.len() - 1)];
                    egui::ecolor::gamma_u8_from_linear_f32(linear.clamp(0.0, 1.0))
                })
            })
        };
    let difference = |a: [[u8; 3]; 2], b: [[u8; 3]; 2]| {
        a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0)
    };
    let white = |_: rot_scene::MaterialTextureSlot, _: [f32; 2]| [1.0_f32; 4];
    let mut worst = 0;
    let mut reads = Vec::new();
    for case in graph_maths_cases() {
        let source = graph_source(case.nodes.clone());
        let gpu = read(&source, case.time, &Extra::default(), case.uvs);
        let cpu = predict(&case.nodes, case.time, case.uvs, &white);
        let off = difference(gpu, cpu);
        assert!(off <= 3, "{}: GPU {gpu:?}, CPU {cpu:?}", case.name);
        worst = worst.max(off);
        reads.push((case.name, gpu));
    }
    // Noise across the plane, at points away from its edges.
    let mut noise_worst = 0;
    for (name, nodes, seconds) in graph_noise_cases() {
        let source = graph_source(nodes.clone());
        for uvs in [
            [[0.13, 0.21], [0.62, 0.77]],
            [[0.37, 0.55], [0.88, 0.12]],
            [[0.21, 0.91], [0.71, 0.33]],
            [[0.49, 0.08], [0.94, 0.64]],
        ] {
            let uvs = pixel_centres(uvs);
            let gpu = read(&source, seconds, &Extra::default(), uvs);
            let cpu = predict(&nodes, seconds, uvs, &white);
            let off = difference(gpu, cpu);
            assert!(off <= 3, "{name} at {uvs:?}: GPU {gpu:?}, CPU {cpu:?}");
            noise_worst = noise_worst.max(off);
            reads.push((name, gpu));
        }
    }
    eprintln!("GPU probe: graph noise matched Node Preview within {noise_worst} of 255 (limit 3)");
    worst = worst.max(noise_worst);
    // Normal From Height's stepped copies, at the same points.
    let mut height_worst = 0;
    for (name, nodes, seconds) in graph_height_cases() {
        let source = graph_source(nodes.clone());
        for uvs in [
            [[0.13, 0.21], [0.62, 0.77]],
            [[0.37, 0.55], [0.88, 0.12]],
            [[0.21, 0.91], [0.71, 0.33]],
            [[0.49, 0.08], [0.94, 0.64]],
        ] {
            let uvs = pixel_centres(uvs);
            let gpu = read(&source, seconds, &Extra::default(), uvs);
            let cpu = predict(&nodes, seconds, uvs, &white);
            let off = difference(gpu, cpu);
            assert!(off <= 3, "{name} at {uvs:?}: GPU {gpu:?}, CPU {cpu:?}");
            height_worst = height_worst.max(off);
            reads.push((name, gpu));
        }
    }
    eprintln!(
        "GPU probe: Normal From Height matched Node Preview within {height_worst} of 255 (limit 3)"
    );
    worst = worst.max(height_worst);
    // The Sample Texture cases on a two-texel Data row sampled nearest
    // with Repeat: the CPU side reads the same texels.
    use rot_assets::TextureRole::Data;
    let halves = row_texture(Data, [[51, 51, 51, 255], [204, 204, 204, 255]]);
    let gamma = egui::ecolor::gamma_u8_from_linear_f32;
    let uvs = [[0.25, 0.5], [0.75, 0.5]];
    for (nodes, _, slots, _) in graph_sample_cases(&halves, [[gamma(0.2); 3], [gamma(0.8); 3]]) {
        let source = graph_source(nodes.clone());
        let extra = Extra {
            shader_textures: slots.clone(),
            ..Default::default()
        };
        let gpu = read(&source, 0.0, &extra, uvs);
        let sample = |slot: rot_scene::MaterialTextureSlot, [u, v]: [f32; 2]| {
            let Some(texture) = slots.get(slot.index()).cloned().flatten() else {
                return [1.0; 4];
            };
            assert_eq!(texture.role, Data, "the sampler reads linear bytes");
            let mip = &texture.mips[0];
            let (width, height) = (mip.width as i64, mip.height as i64);
            let x = ((u * width as f32).floor() as i64).rem_euclid(width);
            let y = ((v * height as f32).floor() as i64).rem_euclid(height);
            let at = ((y * width + x) * 4) as usize;
            std::array::from_fn(|channel| f32::from(mip.bytes[at + channel]) / 255.0)
        };
        let cpu = predict(&nodes, 0.0, uvs, &sample);
        let off = difference(gpu, cpu);
        assert!(off <= 3, "{source}: GPU {gpu:?}, CPU {cpu:?}");
        worst = worst.max(off);
        reads.push(("sample texture", gpu));
    }
    eprintln!(
        "GPU probe: graph node preview matched the shader within {worst} of 255 (limit 3) over {} cases: {reads:?}",
        reads.len()
    );
}

/// Belt Crossing's westbound belt as it was before its scrolling nodes
/// moved into `Belt Scroll.matfn.json`: every node inline.
fn belt_west_inline() -> rot_scene::MaterialGraph {
    use rot_scene::MaterialNodeKind as K;
    let id = |id: &str| Some(id.to_owned());
    let nodes = [
        ("uv", K::UvU),
        (
            "bands",
            K::Float {
                value: 4.0,
                parameter: None,
            },
        ),
        ("clock", K::Time),
        (
            "speed",
            K::Float {
                value: 1.0,
                parameter: id("speed"),
            },
        ),
        (
            "repeat",
            K::Multiply {
                a: id("uv"),
                b: id("bands"),
            },
        ),
        (
            "scroll",
            K::Multiply {
                a: id("clock"),
                b: id("speed"),
            },
        ),
        (
            "phase",
            K::Add {
                a: id("repeat"),
                b: id("scroll"),
            },
        ),
        ("wrap", K::Fract { value: id("phase") }),
        (
            "edge",
            K::Float {
                value: 0.5,
                parameter: None,
            },
        ),
        (
            "mask",
            K::Step {
                edge: id("edge"),
                value: id("wrap"),
            },
        ),
        (
            "dark",
            K::Color {
                value: [0.03, 0.05, 0.055],
                parameter: None,
            },
        ),
        (
            "amber",
            K::Color {
                value: [0.92, 0.43, 0.045],
                parameter: None,
            },
        ),
        (
            "stripes",
            K::Mix {
                a: id("dark"),
                b: id("amber"),
                weight: id("mask"),
            },
        ),
        (
            "surface",
            K::Output {
                color: id("stripes"),
                emission: None,
                roughness: None,
                metallic: None,
                opacity: None,
                vertex_offset: None,
                coat: None,
                normal: None,
            },
        ),
    ];
    rot_scene::MaterialGraph {
        nodes: nodes
            .into_iter()
            .map(|(id, kind)| rot_scene::MaterialNode {
                id: id.into(),
                position: [0.0; 2],
                kind,
            })
            .collect(),
    }
}

/// A Function node draws the pixels its nodes draw inline: the westbound
/// belt as the sample saves it, with its scrolling nodes in a function,
/// and the same belt with every node inline give the same bytes at each
/// reading, at two times and both speeds.
#[test]
#[ignore = "requires a Vulkan device; root runs for rendering changes"]
fn material_function_gpu_probe() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("Vulkan adapter");
    let descriptor = wgpu::DeviceDescriptor {
        required_features: adapter.features()
            & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::POLYGON_MODE_LINE),
        ..Default::default()
    };
    let (device, queue) =
        pollster::block_on(adapter.request_device(&descriptor)).expect("Vulkan device");
    let Some(hdr_samples) = supported_hdr_samples(&adapter, &device, 1) else {
        eprintln!("GPU probe: HDR format unavailable; material function cases skipped");
        return;
    };
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let hdr = DisplayProfile::SurfaceHdr { exposure_stops: 0. };

    let [function, _] = belt_materials();
    let authored = function.material_graph.as_ref().unwrap().authored();
    assert!(
        authored
            .nodes
            .iter()
            .any(|node| matches!(node.kind, rot_scene::MaterialNodeKind::Function { .. })),
        "the sample's belt places its function"
    );
    let mut inline = function.clone();
    inline.set_material_graph(belt_west_inline()).unwrap();
    // The same belt with Fract moved into an outer function that places
    // Belt Scroll: a function inside a function.
    let mut nested = function.clone();
    nested
        .set_material_graph(belt_west_nested(authored))
        .unwrap();
    let sources =
        [&function, &inline, &nested].map(|material| material.surface_shader.clone().unwrap());

    let gamma = egui::ecolor::gamma_u8_from_linear_f32;
    let dark = [0.03, 0.05, 0.055].map(gamma);
    let amber = [0.92, 0.43, 0.045].map(gamma);
    let mut reads = Vec::new();
    for (uvs, time, speed) in [
        ([1. / 16., 3. / 16.], 0., 1.),
        ([1. / 16., 3. / 16.], 0.5, 1.),
        ([1. / 32., 1. / 32.], 0.25, 1.),
        ([1. / 32., 1. / 32.], 0.25, -1.),
    ] {
        let mut extra = Extra::default();
        extra.parameters.insert("speed".into(), [speed, 0., 0., 0.]);
        let [placed, written, inner] = sources.each_ref().map(|source| {
            let mut draw = || {
                render_planes(
                    &device,
                    &queue,
                    &context,
                    &mut resources,
                    hdr_samples,
                    hdr,
                    Some(source),
                    time,
                    PlaneCase {
                        pbr: None,
                        lit: false,
                        extra: &extra,
                        sample_uvs: uvs,
                        sample_vs: [0.5, 0.5],
                    },
                )
            };
            draw();
            let (_, left, right, _, _, _) = draw();
            [left, right]
        });
        assert_eq!(
            placed, written,
            "U {uvs:?} at {time} s, speed {speed}: function {placed:?}, inline {written:?}"
        );
        assert_eq!(
            inner, placed,
            "U {uvs:?} at {time} s, speed {speed}: nested {inner:?}, function {placed:?}"
        );
        for reading in placed {
            let near =
                |colour: [u8; 3]| reading.iter().zip(colour).all(|(&a, b)| a.abs_diff(b) <= 2);
            assert!(near(dark) || near(amber), "a stripe colour: {reading:?}");
        }
        reads.push(placed);
    }
    eprintln!(
        "GPU probe: material function and nested function drew the inline belt's bytes at {} readings: {reads:?}; WGSL identical: {}",
        reads.len() * 2,
        sources[0] == sources[1]
    );
}

/// The sample's westbound belt with its Belt Scroll node and the Fract
/// after it replaced by one outer function that places Belt Scroll.
fn belt_west_nested(authored: &rot_scene::MaterialGraph) -> rot_scene::MaterialGraph {
    let phase = authored
        .nodes
        .iter()
        .find(|node| node.id == "phase")
        .expect("the belt's Belt Scroll node");
    let outer = serde_json::json!({
        "inputs": [{"name": "Speed", "type": "float"}],
        "nodes": [
            {"id": "speed", "position": [0.0, 0.0],
             "kind": {"type": "function_input", "name": "Speed", "value_type": "float"}},
            {"id": "phase", "position": [200.0, 0.0], "kind": phase.kind},
            {"id": "wrap", "position": [400.0, 0.0], "kind": {"type": "fract", "value": "phase"}},
        ],
        "output": {"type": "float", "source": "wrap"},
    });
    let mut graph = authored.clone();
    graph.nodes.retain(|node| node.id != "phase");
    let wrap = graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "wrap")
        .unwrap();
    wrap.kind = serde_json::from_value(serde_json::json!({
        "type": "function", "function": "matfn-probe-wrapped-scroll",
        "inputs": {"Speed": "speed"}, "digest": "probe", "body": outer,
    }))
    .unwrap();
    graph
}

/// A Vulkan device with HDR scene targets, or `None` without the format.
fn probe_device() -> Option<(wgpu::Device, wgpu::Queue, u32)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("Vulkan adapter");
    let descriptor = wgpu::DeviceDescriptor {
        required_features: adapter.features()
            & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::POLYGON_MODE_LINE),
        ..Default::default()
    };
    let (device, queue) =
        pollster::block_on(adapter.request_device(&descriptor)).expect("Vulkan device");
    let hdr_samples = supported_hdr_samples(&adapter, &device, 1)?;
    Some((device, queue, hdr_samples))
}

/// One graph with a Color parameter gives two Material Instances that draw
/// their own colours with the parent's one shader.
#[test]
#[ignore = "requires a Vulkan device; root runs for rendering changes"]
fn material_graph_color_parameter_gpu_probe() {
    use rot_scene::MaterialNodeKind as K;
    let Some((device, queue, hdr_samples)) = probe_device() else {
        eprintln!("GPU probe: HDR format unavailable; Color parameter cases skipped");
        return;
    };
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let hdr = DisplayProfile::SurfaceHdr { exposure_stops: 0. };

    let node = |id: &str, kind| rot_scene::MaterialNode {
        id: id.into(),
        position: [0.0; 2],
        kind,
    };
    let graph = rot_scene::MaterialGraph {
        nodes: vec![
            node(
                "paint",
                K::Color {
                    value: [0.5, 0.5, 0.5],
                    parameter: Some("paint".into()),
                },
            ),
            node(
                "out",
                K::Output {
                    color: Some("paint".into()),
                    emission: None,
                    roughness: None,
                    metallic: None,
                    opacity: None,
                    vertex_offset: None,
                    coat: None,
                    normal: None,
                },
            ),
        ],
    };
    let mut parent = OpaqueMaterial {
        name: Some("Paint".into()),
        tint: TINT,
        response: MaterialResponse::Unlit,
        ..Default::default()
    };
    parent.set_material_graph(graph).unwrap();
    let source = parent.surface_shader.clone().unwrap();
    assert!(source.contains("paint: vec3<f32>"), "{source}");
    let mut library = rot_scene::MaterialLibrary::default();
    let parent_bytes = rot_scene::MaterialSource::new(parent)
        .unwrap()
        .write_json()
        .unwrap();
    library.insert("paint", "paint", &parent_bytes, None);
    let instances = [("red", [1., 0., 0., 0.]), ("blue", [0., 0., 1., 0.])].map(|(id, value)| {
        let overrides = rot_scene::MaterialOverrides {
            shader_parameters: BTreeMap::from([("paint".into(), value)]),
            ..Default::default()
        };
        let bytes = rot_scene::MaterialInstance::new(None, "paint", overrides)
            .unwrap()
            .write_json()
            .unwrap();
        library.insert(id, id, &bytes, None);
        library.resolve(id).unwrap().material
    });
    assert_eq!(instances[0].surface_shader, instances[1].surface_shader);
    assert!(
        instances[0].material_graph.is_some(),
        "an instance keeps the graph"
    );
    let extra = Extra {
        materials: Some(instances),
        ..Default::default()
    };
    let mut draw = || {
        render_planes(
            &device,
            &queue,
            &context,
            &mut resources,
            hdr_samples,
            hdr,
            Some(&source),
            0.0,
            PlaneCase {
                pbr: None,
                lit: false,
                extra: &extra,
                sample_uvs: [0.25, 0.75],
                sample_vs: [0.5, 0.5],
            },
        )
    };
    draw();
    let (red, _, blue, _, _, compiled) = draw();
    let near = |actual: [u8; 3], expected: [u8; 3]| {
        actual
            .iter()
            .zip(expected)
            .all(|(&a, b)| (i32::from(a) - i32::from(b)).abs() <= 3)
    };
    assert!(compiled.is_none(), "the second frame starts no compile");
    assert!(
        near(red, [255, 0, 0]) && near(blue, [0, 0, 255]),
        "each instance draws its own Color parameter: {red:?} {blue:?}"
    );
    eprintln!("GPU probe: one graph's Color parameter drew {red:?} and {blue:?} in two instances");
}

/// The worn paint sample: a helper sums four layers of noise in a loop,
/// and a branch draws rust where the sum is below `wear`. A pixel on each
/// side of the branch, found from the engine's CPU noise, draws its side.
#[test]
#[ignore = "requires a Vulkan device; root runs for rendering changes"]
fn worn_paint_sample_gpu_probe() {
    let Some((device, queue, hdr_samples)) = probe_device() else {
        eprintln!("GPU probe: HDR format unavailable; worn paint skipped");
        return;
    };
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, hdr_samples);
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(r);
    let context = egui::Context::default();
    let hdr = DisplayProfile::SurfaceHdr { exposure_stops: 0. };
    // The sample scene's own material, source and values.
    let scene = rot_scene::component_scene::ComponentScene::read_json(
        &include_bytes!("../../../examples/content/material-shader/crates.scene.json")[..],
    )
    .unwrap();
    let worn = &scene.materials["worn-paint"];
    let source = worn.surface_shader.as_deref().unwrap();
    let rust = worn.shader_parameters["rust"];
    let wear = worn.shader_parameters["wear"][0];
    // The helper's sum at a UV, on the CPU.
    let layered = |u: f32, v: f32| {
        let (mut total, mut scale, mut weight) = (0.0, 1.0, 0.5);
        for _ in 0..4 {
            total += rot_scene::material_noise::gradient_noise([u * 5.0 * scale, v * 5.0 * scale])
                * weight;
            scale *= 2.0;
            weight *= 0.5;
        }
        total / 0.9375
    };
    // A point well inside each side of the branch whichever way V runs:
    // the noise at V and at 1 - V agree to within 0.01 there.
    let find = |wanted: &dyn Fn(f32) -> bool| {
        (5..95)
            .flat_map(|v| (5..95).map(move |u| (u as f32 / 100.0, v as f32 / 100.0)))
            .find(|&(u, v)| {
                let (a, b) = (layered(u, v), layered(u, 1.0 - v));
                wanted(a) && wanted(b) && (a - b).abs() < 0.01
            })
            .expect("the sample shows both sides")
    };
    let rusty = find(&|n| n < wear - 0.05);
    let painted = find(&|n| n > wear + 0.05);
    let extra = Extra {
        parameters: worn.shader_parameters.clone(),
        ..Default::default()
    };
    let (plain, rust_pixel, paint_pixel, _, built, _) = render_planes(
        &device,
        &queue,
        &context,
        &mut resources,
        hdr_samples,
        hdr,
        Some(source),
        0.0,
        PlaneCase {
            pbr: None,
            lit: false,
            extra: &extra,
            sample_uvs: [rusty.0, painted.0],
            sample_vs: [rusty.1, painted.1],
        },
    );
    assert_eq!(built, Some(1), "the sample compiled");
    let gamma = egui::ecolor::gamma_u8_from_linear_f32;
    let n = layered(rusty.0, rusty.1);
    let expected_rust = [0, 1, 2].map(|channel| gamma(rust[channel] * (0.5 + 0.5 * n / wear)));
    let tint = TINT.map(gamma);
    let near = |actual: [u8; 3], expected: [u8; 3], within: i32| {
        actual
            .iter()
            .zip(expected)
            .all(|(&a, e)| (i32::from(a) - i32::from(e)).abs() <= within)
    };
    assert!(near(plain, tint, 3), "the plain plane: {plain:?}");
    assert!(
        near(rust_pixel, expected_rust, 4),
        "rust at UV {rusty:?} (noise {n:.3}): expected {expected_rust:?}, got {rust_pixel:?}"
    );
    assert!(
        near(paint_pixel, tint, 3),
        "paint at UV {painted:?} (noise {:.3}): expected {tint:?}, got {paint_pixel:?}",
        layered(painted.0, painted.1)
    );
    eprintln!(
        "GPU probe: worn paint drew rust {rust_pixel:?} at UV {rusty:?} and paint {paint_pixel:?} at UV {painted:?}"
    );
}
