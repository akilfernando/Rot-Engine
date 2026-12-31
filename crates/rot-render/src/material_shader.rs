//! Per-material WGSL surface functions: a creator's function computes a
//! material's base colour, under the same contract rules as the screen
//! colour function, and is called from a hook in the surface shader.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use wgpu::naga::{Span, VectorSize};

use crate::scene_pipeline::{scene_pipeline_lazy, ScenePipelines, WarmKey};
use crate::screen_color::{
    located, on_compiler_stack, validated_set_with, Argument, Builtin, Checked, Contract, Extras,
};
use crate::shader_variant::{self, ShaderSwitch, Variant};
use crate::surface_layers::{COAT_FUNCTION, COAT_HOOK};
use crate::{surface_shader, HDR_COLOR};

pub use rot_scene::MAX_SURFACE_SHADER_BYTES;

/// Where the surface shader calls the function. `albedo` is in scope.
const HOOK: &str = "// Material surface hook";
/// Where it calls the emission function. `emission` is in scope.
const EMISSION_HOOK: &str = "// Material emission hook";
/// Where it calls the roughness and metallic functions.
const ROUGHNESS_HOOK: &str = "// Material roughness hook";
const METALLIC_HOOK: &str = "// Material metallic hook";
/// Where it calls the normal function. `n`, the unit world-space shading
/// normal after the normal map, is in scope.
const NORMAL_HOOK: &str = "// Material normal hook";
/// Where it calls the position function, before any other: the point the
/// rest of the shading lights, and the `world` the other functions see.
const POSITION_HOOK: &str = "// Material position hook";
/// Where it calls the alpha function, for Blend materials only. `out_alpha`,
/// the coverage after Opacity and the Base Color texture, is in scope.
const ALPHA_HOOK: &str = "// Material alpha hook";
/// How messages refer to a material's source.
const LABEL: &str = "surface shader";
/// Distinct sources kept per sample count before the oldest are dropped.
const MAX_BANKS: usize = 64;

/// The argument lists both functions accept: without and with the seconds of Play.
const ARGUMENTS: &[&[Argument]] = &[
    &[
        Argument::Vector(VectorSize::Tri),
        Argument::Vector(VectorSize::Bi),
        Argument::Vector(VectorSize::Tri),
    ],
    &[
        Argument::Vector(VectorSize::Tri),
        Argument::Vector(VectorSize::Bi),
        Argument::Vector(VectorSize::Tri),
        Argument::Scalar,
    ],
];

/// The same for the functions of one number.
const SCALAR_ARGUMENTS: &[&[Argument]] = &[
    &[
        Argument::Scalar,
        Argument::Vector(VectorSize::Bi),
        Argument::Vector(VectorSize::Tri),
    ],
    &[
        Argument::Scalar,
        Argument::Vector(VectorSize::Bi),
        Argument::Vector(VectorSize::Tri),
        Argument::Scalar,
    ],
];

/// What a material's source may declare: any of these, at least one.
const CONTRACTS: [Contract; 9] = [
    // The base colour, from the texture colour times the tint.
    Contract {
        name: "surface",
        emitted: "rot_material_surface",
        label: LABEL,
        signature:
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
        result: Argument::Vector(VectorSize::Tri),
        engine_calls: true,
    },
    // The light given off, from the material's own emission.
    Contract {
        name: "emission",
        emitted: "rot_material_emission",
        label: LABEL,
        signature:
            "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
        result: Argument::Vector(VectorSize::Tri),
        engine_calls: true,
    },
    // How rough the surface is, from the material's roughness and its texture.
    Contract {
        name: "roughness",
        emitted: "rot_material_roughness",
        label: LABEL,
        signature:
            "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> f32",
        arguments: SCALAR_ARGUMENTS,
        result: Argument::Scalar,
        engine_calls: true,
    },
    // How metallic it is, from the material's metallic and its texture.
    Contract {
        name: "metallic",
        emitted: "rot_material_metallic",
        label: LABEL,
        signature: "fn metallic(base: f32, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> f32",
        arguments: SCALAR_ARGUMENTS,
        result: Argument::Scalar,
        engine_calls: true,
    },
    // The direction the surface is lit as facing, from the shading normal
    // in world space after the normal map.
    Contract {
        name: "normal",
        emitted: "rot_material_normal",
        label: LABEL,
        signature:
            "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
        result: Argument::Vector(VectorSize::Tri),
        engine_calls: true,
    },
    // How opaque a Blend material is, from its Opacity times the Base Color
    // texture's alpha. Other alpha modes ignore it.
    Contract {
        name: "alpha",
        emitted: "rot_material_alpha",
        label: LABEL,
        signature: "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> f32",
        arguments: SCALAR_ARGUMENTS,
        result: Argument::Scalar,
        engine_calls: true,
    },
    // The world point the surface is lit at, from the drawn point. The
    // other functions receive the result as `world`; a decal returns the
    // opaque surface behind its box.
    Contract {
        name: "position",
        emitted: "rot_material_position",
        label: LABEL,
        signature:
            "fn position(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
        result: Argument::Vector(VectorSize::Tri),
        engine_calls: true,
    },
    // How far each vertex moves, in metres in world space, from its place
    // in the mesh's own space (`base`) and in the scene (`world`). It runs
    // per vertex in the main and shadow passes, so it calls no engine
    // function but the noise; each axis is held within [`MAX_VERTEX_OFFSET`].
    Contract {
        name: "vertex_offset",
        emitted: "rot_material_vertex_offset",
        label: LABEL,
        signature:
            "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
        result: Argument::Vector(VectorSize::Tri),
        engine_calls: false,
    },
    // How strong the clear coat is, from the material's Coat and its
    // texture. Declaring it gives the material a coat.
    Contract {
        name: COAT_FUNCTION,
        emitted: "rot_material_coat",
        label: LABEL,
        signature:
            "fn clear_coat(base: f32, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> f32",
        arguments: SCALAR_ARGUMENTS,
        result: Argument::Scalar,
        engine_calls: true,
    },
];

/// The index of the `clear_coat` contract.
const COAT_CONTRACT: usize = 8;

/// The index of the `vertex_offset` contract.
const VERTEX_CONTRACT: usize = 7;
/// The most a vertex moves along each world axis, in metres. Culling pads
/// a moving draw's bounds by this much.
pub const MAX_VERTEX_OFFSET: f32 = 1.0;

/// The builtin that reads the opaque scene's depth.
pub const SCENE_DEPTH: &str = "scene_depth";
/// The builtin that reads the opaque scene's positions, from its depth.
pub const SCENE_POSITION: &str = "scene_position";
/// The builtin that reads `texture_a` with explicit UV gradients.
const TEXTURE_A_GRAD: &str = "texture_a_grad";
/// The builtin that reads `texture_b` with explicit UV gradients, as a
/// decal's normal map is read. Checked only for a source that mentions it,
/// so other sources check and emit as they did before it existed.
pub const TEXTURE_B_GRAD: &str = "texture_b_grad";
const GRADIENT_BUILTINS: [Builtin; 1] = [Builtin {
    name: TEXTURE_B_GRAD,
    emitted: "rot_texture_b_grad",
    stub: "fn texture_b_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, dx.x, dy.y); }",
    pure: false,
}];
/// The builtins that read the direction to the camera. They come last in
/// [`BUILTINS`], and a source that does not mention them is checked with
/// the others only, so it emits the same text as before they existed.
pub const VIEW_DIRECTION: &str = "view_direction";
pub const FRESNEL: &str = "fresnel";
/// How many of [`BUILTINS`] come before the view builtins.
const PLAIN_BUILTINS: usize = 12;

/// The material's maps, read at any UV, the shader's own two textures and
/// the depth of the opaque scene behind a point. `surface.wgsl` defines
/// each emitted function; the stubs only give the checker their shapes.
const BUILTINS: [Builtin; 14] = [
    // Base Color.
    Builtin {
        name: "base_texture",
        emitted: "rot_base_texture",
        stub: "fn base_texture(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    Builtin {
        name: "roughness_texture",
        emitted: "rot_roughness_texture",
        stub:
            "fn roughness_texture(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    Builtin {
        name: "metallic_texture",
        emitted: "rot_metallic_texture",
        stub: "fn metallic_texture(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    // The tangent-space normal, decoded as the Normal map is.
    Builtin {
        name: "normal_texture",
        emitted: "rot_normal_texture",
        stub: "fn normal_texture(uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(uv, 1.0); }",
        pure: false,
    },
    Builtin {
        name: "emissive_texture",
        emitted: "rot_emissive_texture",
        stub: "fn emissive_texture(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    Builtin {
        name: "occlusion_texture",
        emitted: "rot_occlusion_texture",
        stub:
            "fn occlusion_texture(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    // The material's `shader_textures`, in order. They share material
    // bindings 7 and 8 with terrain layers, which a material cannot also have.
    Builtin {
        name: rot_scene::SHADER_TEXTURE_NAMES[0],
        emitted: "rot_texture_a",
        stub: "fn texture_a(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    Builtin {
        name: rot_scene::SHADER_TEXTURE_NAMES[1],
        emitted: "rot_texture_b",
        stub: "fn texture_b(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
        pure: false,
    },
    // Metres from `world` to the opaque surface behind it along the view
    // ray: at least 0, and 1,000 when nothing is behind or the depth is
    // not bound. Only Blend draws see the scene; others read 1,000.
    Builtin {
        name: SCENE_DEPTH,
        emitted: "rot_scene_depth",
        stub: "fn scene_depth(world: vec3<f32>) -> f32 { return world.x; }",
        pure: false,
    },
    // The world position of the opaque surface seen through the pixel
    // `offset` whole pixels from where `world` falls on screen (+x right,
    // +y down); a point 1,000 metres along that pixel's ray when nothing
    // opaque is there. Reads the same depth as `scene_depth`.
    Builtin {
        name: SCENE_POSITION,
        emitted: "rot_scene_position",
        stub: "fn scene_position(world: vec3<f32>, offset: vec2<f32>) -> vec3<f32> { return world + vec3<f32>(offset, 0.0); }",
        pure: false,
    },
    // `world` in the drawn mesh's own space, before its object's transform.
    Builtin {
        name: "object_position",
        emitted: "rot_object_position",
        stub: "fn object_position(world: vec3<f32>) -> vec3<f32> { return world; }",
        pure: false,
    },
    // `texture_a` at a UV with its screen gradients given, for a UV the
    // mesh does not carry, so the texture keeps the right mip.
    Builtin {
        name: TEXTURE_A_GRAD,
        emitted: "rot_texture_a_grad",
        stub: "fn texture_a_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, dx.x, dy.y); }",
        pure: false,
    },
    // The unit vector from `world` to the camera; for an orthographic view
    // its backward axis. In a shadow pass, toward the light.
    Builtin {
        name: VIEW_DIRECTION,
        emitted: "rot_view_direction",
        stub: "fn view_direction(world: vec3<f32>) -> vec3<f32> { return world; }",
        pure: false,
    },
    // 0 where the shading normal faces the camera, 1 edge-on, to `power`.
    Builtin {
        name: FRESNEL,
        emitted: "rot_fresnel",
        stub: "fn fresnel(world: vec3<f32>, power: f32) -> f32 { return world.x * power; }",
        pure: false,
    },
];

/// The noise builtins, which any function may call, `vertex_offset` too:
/// arithmetic on the point alone. `material_noise.wgsl` defines them, and
/// rot-scene's `material_noise` computes the same values on the CPU.
pub const GRADIENT_NOISE: &str = "gradient_noise";
pub const CELL_NOISE: &str = "cell_noise";
const NOISE_BUILTINS: [Builtin; 2] = [
    // Smooth noise from 0 to 1, features about one unit across.
    Builtin {
        name: GRADIENT_NOISE,
        emitted: "rot_gradient_noise",
        stub: "fn gradient_noise(p: vec2<f32>) -> f32 { return p.x; }",
        pure: true,
    },
    // The distance to the nearest of points scattered one to a unit cell,
    // at most 1.
    Builtin {
        name: CELL_NOISE,
        emitted: "rot_cell_noise",
        stub: "fn cell_noise(p: vec2<f32>) -> f32 { return p.y; }",
        pure: true,
    },
];
const NOISE_FUNCTIONS: &str = include_str!("material_noise.wgsl");

/// The tangent-frame builtins. `tangent_to_world` turns a tangent-space
/// vector, such as a decoded normal map texel, into world space around
/// `normal` with the mesh's tangent, as the Normal map is applied.
/// `surface_point` moves a world point `offset` metres along the surface:
/// x toward +U and y toward +V of the material's UV.
pub const TANGENT_TO_WORLD: &str = "tangent_to_world";
pub const SURFACE_POINT: &str = "surface_point";
const TANGENT_BUILTINS: [Builtin; 2] = [
    Builtin {
        name: TANGENT_TO_WORLD,
        emitted: "rot_tangent_to_world",
        stub: "fn tangent_to_world(normal: vec3<f32>, tangent_space: vec3<f32>) -> vec3<f32> { return normal + tangent_space; }",
        pure: false,
    },
    Builtin {
        name: SURFACE_POINT,
        emitted: "rot_surface_point",
        stub: "fn surface_point(world: vec3<f32>, offset: vec2<f32>) -> vec3<f32> { return world + vec3<f32>(offset, 0.0); }",
        pure: false,
    },
];
/// Each frame is built by Gram-Schmidt, as the Normal map path builds it
/// around the mesh normal; where the tangent is missing or lies along the
/// normal there is no frame and the input comes back unchanged. The
/// bitangent points along the mesh's own V, which the material's UV flips,
/// so `surface_point` steps against it for +V.
const TANGENT_FUNCTIONS: &str = "
var<private> material_tangent: vec4<f32>;
var<private> material_surface_normal: vec3<f32>;
fn rot_tangent_to_world(normal: vec3<f32>, tangent_space: vec3<f32>) -> vec3<f32> {
    let n = safe_unit(normal);
    let ortho_t = material_tangent.xyz - n * dot(material_tangent.xyz, n);
    if dot(ortho_t, ortho_t) <= 1e-12 {
        return normal;
    }
    let t = safe_unit(ortho_t);
    let b = cross(n, t) * material_tangent.w;
    return t * tangent_space.x + b * tangent_space.y + n * tangent_space.z;
}
fn rot_surface_point(world: vec3<f32>, offset: vec2<f32>) -> vec3<f32> {
    let n = material_surface_normal;
    let ortho_t = material_tangent.xyz - n * dot(material_tangent.xyz, n);
    if dot(ortho_t, ortho_t) <= 1e-12 {
        return world;
    }
    let t = safe_unit(ortho_t);
    let b = cross(n, t) * material_tangent.w;
    return world + t * offset.x - b * offset.y;
}
";
/// The shadow pass draws no normals and has no tangent: the frame is
/// missing there.
const TANGENT_SHADOW_FUNCTIONS: &str = "
fn rot_tangent_to_world(normal: vec3<f32>, tangent_space: vec3<f32>) -> vec3<f32> {
    return normal;
}
fn rot_surface_point(world: vec3<f32>, offset: vec2<f32>) -> vec3<f32> {
    return world;
}
";
/// Where the shader keeps the vertex tangent and the mesh normal for the
/// tangent-frame builtins: before the first material function runs.
const TANGENT_ANCHOR: &str = "    material_instance = v.instance;\n";

/// Named parameters one material shader may declare: one uniform lane each.
pub const MAX_SHADER_PARAMETERS: usize = 4;

/// The builtins a material source may call: the plain ones, then each
/// later group only when the source mentions one of its names, so a source
/// that mentions none checks and emits exactly as it did before that group
/// existed (each stub adds blank lines where Naga writes it).
fn builtins(source: &str) -> Vec<Builtin> {
    let (plain, view) = BUILTINS.split_at(PLAIN_BUILTINS);
    let mut builtins = plain.to_vec();
    for group in [view, &NOISE_BUILTINS, &TANGENT_BUILTINS, &GRADIENT_BUILTINS] {
        if group.iter().any(|builtin| source.contains(builtin.name)) {
            builtins.extend_from_slice(group);
        }
    }
    builtins
}

/// The signature and use of each later builtin, added to a refusal that
/// names it, so the message says how to call it.
const USAGE: [(&str, &str); 6] = [
    (
        FRESNEL,
        "fresnel takes (world: vec3<f32>, power: f32) and returns f32: pass the point and a number, such as fresnel(world, 3.0)",
    ),
    (
        VIEW_DIRECTION,
        "view_direction takes (world: vec3<f32>) and returns vec3<f32>: pass the point, such as view_direction(world)",
    ),
    (
        GRADIENT_NOISE,
        "gradient_noise takes (p: vec2<f32>) and returns f32 from 0 to 1, such as gradient_noise(uv * 8.0)",
    ),
    (
        CELL_NOISE,
        "cell_noise takes (p: vec2<f32>) and returns f32 from 0 to 1, such as cell_noise(uv * 8.0)",
    ),
    (
        TANGENT_TO_WORLD,
        "tangent_to_world takes (normal: vec3<f32>, tangent_space: vec3<f32>) and returns vec3<f32>, such as tangent_to_world(base, vec3(0.2, 0.0, 1.0))",
    ),
    (
        SURFACE_POINT,
        "surface_point takes (world: vec3<f32>, offset: vec2<f32>) and returns vec3<f32>, such as surface_point(world, vec2(0.01, 0.0))",
    ),
];

/// The type of a material shader's named parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderParameterKind {
    Float,
    Vec2,
    Vec3,
    Vec4,
}

impl ShaderParameterKind {
    fn of(argument: Argument) -> Self {
        match argument {
            Argument::Scalar => Self::Float,
            Argument::Vector(VectorSize::Bi) => Self::Vec2,
            Argument::Vector(VectorSize::Tri) => Self::Vec3,
            Argument::Vector(VectorSize::Quad) => Self::Vec4,
        }
    }

    /// How WGSL spells it.
    pub fn wgsl(self) -> &'static str {
        match self {
            Self::Float => "f32",
            Self::Vec2 => "vec2<f32>",
            Self::Vec3 => "vec3<f32>",
            Self::Vec4 => "vec4<f32>",
        }
    }

    /// How many of a stored value's four numbers it uses.
    pub fn lanes(self) -> usize {
        match self {
            Self::Float => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 => 4,
        }
    }

    /// How the uniform lane is read as this type.
    fn swizzle(self) -> &'static str {
        match self {
            Self::Float => ".x",
            Self::Vec2 => ".xy",
            Self::Vec3 => ".xyz",
            Self::Vec4 => "",
        }
    }
}

/// One named parameter a material shader declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderParameter {
    pub name: String,
    pub kind: ShaderParameterKind,
}

/// The parameters a material shader declares, in declaration order, after
/// checking the whole source.
pub fn surface_shader_parameters(source: &str) -> Result<Vec<ShaderParameter>, String> {
    checked(source).map(|checked| parameters_of(&checked))
}

/// The engine functions a material shader calls, by name (`base_texture`,
/// `texture_a` and so on), after checking the whole source.
pub fn surface_shader_builtins(source: &str) -> Result<Vec<&'static str>, String> {
    checked(source).map(|checked| checked.named)
}

/// The switches a material shader declares, in source order, after
/// checking the whole source.
pub fn surface_shader_switches(source: &str) -> Result<Vec<ShaderSwitch>, String> {
    checked(source)?;
    Ok(variant(source)?.map_or_else(Vec::new, |variant| {
        variant
            .switches
            .into_iter()
            .map(|(switch, _)| switch)
            .collect()
    }))
}

/// Whether a shader reads the opaque scene's depth with `scene_depth` or
/// `scene_position`, with its switches as they are set. A source that
/// fails its check does not.
pub fn surface_shader_reads_depth(source: &str) -> bool {
    checked(source).is_ok_and(|checked| {
        checked.called.contains(&SCENE_DEPTH) || checked.called.contains(&SCENE_POSITION)
    })
}

/// Whether a shader declares a `position` function, which moves the point
/// lit away from the drawn mesh. A blended draw with one shades each pixel
/// inside the mesh's outline once, from its back faces, with no depth
/// test: the function decides what shows. A source that fails its check
/// declares none.
pub fn surface_shader_moves_position(source: &str) -> bool {
    checked(source).is_ok_and(|checked| checked.forms[POSITION_CONTRACT].is_some())
}

/// The index of the `position` contract.
const POSITION_CONTRACT: usize = 6;

/// Whether a shader declares a `vertex_offset` function, which moves the
/// vertices of what it is drawn on. A source that fails its check does not.
pub fn surface_shader_moves_vertices(source: &str) -> bool {
    // Checking a source costs a parse; one that never names the function
    // cannot declare it.
    source.contains(CONTRACTS[VERTEX_CONTRACT].name)
        && checked(source).is_ok_and(|checked| checked.forms[VERTEX_CONTRACT].is_some())
}

/// Which of the material's own textures, `texture_a` then `texture_b`, a
/// shader reads. A source that fails its check reads none.
pub fn surface_shader_texture_uses(source: Option<&str>) -> [bool; rot_scene::MAX_SHADER_TEXTURES] {
    let called = source
        .and_then(|source| surface_shader_builtins(source).ok())
        .unwrap_or_default();
    rot_scene::SHADER_TEXTURE_NAMES.map(|name| {
        called.contains(&name)
            || (name == "texture_a" && called.contains(&TEXTURE_A_GRAD))
            || (name == "texture_b" && called.contains(&TEXTURE_B_GRAD))
    })
}

fn parameters_of(checked: &Checked) -> Vec<ShaderParameter> {
    checked
        .parameters
        .iter()
        .map(|(name, kind)| ShaderParameter {
            name: name.clone(),
            kind: ShaderParameterKind::of(*kind),
        })
        .collect()
}

/// The Shader Values and switches a source names, if it names any.
fn variant(source: &str) -> Result<Option<Variant>, String> {
    let engine: Vec<_> = CONTRACTS
        .iter()
        .map(|contract| contract.name)
        .chain(
            BUILTINS
                .iter()
                .chain(&NOISE_BUILTINS)
                .chain(&TANGENT_BUILTINS)
                .chain(&GRADIENT_BUILTINS)
                .map(|builtin| builtin.name),
        )
        .collect();
    Variant::read(source, &engine).map_err(|(range, error)| {
        let span = Span::new(range.start as u32, range.end as u32);
        located(
            LABEL,
            shader_variant::authored_surface_shader(source),
            span,
            &error,
        )
    })
}

fn checked(source: &str) -> Result<Checked, String> {
    let authored = shader_variant::authored_surface_shader(source);
    if authored.is_empty() && authored.len() != source.len() {
        // A height map or a coat on a material without a shader.
        return Ok(Checked::nothing(CONTRACTS.len()));
    }
    rot_scene::validate_surface_shader_size(authored).map_err(|error| error.to_string())?;
    let variant = variant(source)?;
    let extras = Extras {
        builtins: &builtins(authored),
        max_parameters: MAX_SHADER_PARAMETERS,
        structured: true,
        variant: variant.as_ref(),
    };
    on_compiler_stack(|| validated_set_with(authored, LABEL, &CONTRACTS, &extras)).map_err(
        |mut error| {
            if let Some(variant) = &variant {
                error = variant.as_written(error);
            }
            for (name, usage) in USAGE {
                if error.contains(name) {
                    error.push('\n');
                    error.push_str(usage);
                }
            }
            error
        },
    )
}

/// The uniform the emitted functions read Shader Values from, for a
/// source whose switches leave it one to read.
fn shared_uniform(checked: &Checked, group: u32, binding: u32) -> String {
    let uniform = shader_variant::UNIFORM;
    if !checked.functions.contains(&format!("{uniform}[")) {
        return String::new();
    }
    format!(
        "@group({group}) @binding({binding}) var<uniform> {uniform}: array<vec4<f32>, {}>;\n",
        rot_scene::shader_values::MAX_SHADER_VALUES
    )
}

/// Whether a checked source calls one of `group`.
fn calls_any(checked: &Checked, group: &[Builtin]) -> bool {
    checked
        .called
        .iter()
        .any(|name| group.iter().any(|builtin| builtin.name == *name))
}

fn calls_noise(checked: &Checked) -> bool {
    calls_any(checked, &NOISE_BUILTINS)
}

/// What happens to a function's result before the shader uses it.
#[derive(Clone, Copy)]
enum Keep {
    /// Held within a range.
    Within(&'static str, &'static str),
    /// Made unit length. A result too short to have a direction is dropped.
    Direction,
    /// Taken as it is.
    Point,
}

/// Where each contract's function is called: its hook, the value it
/// replaces, and what is kept of the result.
const HOOKS: [(&str, &str, Keep); 7] = [
    (
        HOOK,
        "albedo",
        Keep::Within("vec3<f32>(0.0)", "vec3<f32>(1.0)"),
    ),
    // The same safety limit as Emission Intensity.
    (
        EMISSION_HOOK,
        "emission",
        Keep::Within("vec3<f32>(0.0)", "vec3<f32>(1000.0)"),
    ),
    // The ranges the shader already keeps these values in.
    (ROUGHNESS_HOOK, "response.y", Keep::Within("0.08", "1.0")),
    (METALLIC_HOOK, "metallic", Keep::Within("0.0", "1.0")),
    (NORMAL_HOOK, "n", Keep::Direction),
    (ALPHA_HOOK, "out_alpha", Keep::Within("0.0", "1.0")),
    (POSITION_HOOK, "v.world_position", Keep::Point),
];

/// Check a surface function without a renderer.
pub fn validate_surface_shader(source: &str) -> Result<(), String> {
    composed(source).map(drop)
}

/// The surface shader with the checked functions appended and called.
fn composed(source: &str) -> Result<String, String> {
    composed_with_surface(source, surface_shader())
}

#[cfg(test)]
pub(crate) fn composed_for_tests(source: &str) -> Result<String, String> {
    composed(source)
}

pub(super) fn composed_with_surface(source: &str, surface: &str) -> Result<String, String> {
    let checked = checked(source)?;
    let mut layers = shader_variant::surface_layers(source);
    layers.coat |= checked.forms[COAT_CONTRACT].is_some();
    let surface = &*layers.apply(surface);
    // Each hook becomes a call to the function the source declares for it,
    // or nothing. The renderer keeps the seconds of Play in the ambient
    // colour's spare lane, and the parameters in the material's uniform.
    let calls = contract_calls(&checked, "lighting.ambient.w");
    let fresnel = checked.called.contains(&FRESNEL);
    let views = fresnel || checked.called.contains(&VIEW_DIRECTION);
    // The shading normal as the surface shader computes it, for fresnel in
    // functions called before that point. Taken from the surface itself so
    // the two cannot drift apart.
    let mapped_normal = fresnel.then(|| {
        let start = surface
            .find(MAPPED_NORMAL_START)
            .expect("the surface shader computes the shading normal");
        let end = surface[start..]
            .find(NORMAL_HOOK)
            .expect("the normal hook follows the normal map");
        format!(
            "fn rot_mapped_normal(v: Output, normal: vec3<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> vec3<f32> {{\n{}    return n;\n}}\n",
            &surface[start..start + end]
        )
    });
    let mut shader = surface.to_owned();
    if let Some(call) = vertex_call(
        &checked,
        source,
        "v.position, vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw, world_pos",
        "lighting.ambient.w",
    ) {
        // After skinning and foliage wind, before the clip transform.
        assert!(shader.contains(VERTEX_ANCHOR), "the surface shader has the anchor");
        shader = shader.replacen(
            VERTEX_ANCHOR,
            &format!("    world_pos += {call};\n{VERTEX_ANCHOR}"),
            1,
        );
    }
    for (index, (hook, value, keep)) in HOOKS.into_iter().enumerate() {
        let mut call = calls[index]
            .as_ref()
            .map_or_else(String::new, |result| match keep {
                Keep::Within(low, high) => format!("{value} = clamp({result}, {low}, {high});"),
                Keep::Direction => format!(
                    "let authored_{value} = {result}; \
                 if dot(authored_{value}, authored_{value}) > 1e-12 \
                 {{ {value} = safe_unit(authored_{value}); }}"
                ),
                Keep::Point => format!("{value} = {result};"),
            });
        if fresnel && hook == POSITION_HOOK {
            // Before the normal map is read, fresnel sees the mesh's normal.
            call.insert_str(0, "material_shading_normal = safe_unit(normal); ");
        }
        if fresnel && hook == NORMAL_HOOK {
            // Already computed, with the normal function, before any other
            // function ran: the same normal for every function.
            call = "n = material_shading_normal;".into();
        }
        assert!(shader.contains(hook), "the surface shader has every hook");
        shader = shader.replacen(hook, &call, 1);
    }
    if layers.coat {
        let coat = call(
            &checked,
            COAT_CONTRACT,
            "coat, v.uv, v.world_position",
            "lighting.ambient.w",
        )
        .map_or_else(String::new, |call| {
            format!("coat = clamp({call}, 0.0, 1.0);")
        });
        shader = shader.replacen(COAT_HOOK, &coat, 1);
    }
    if fresnel {
        let mut normal = String::from(
            "    material_shading_normal = rot_mapped_normal(v, normal, uv_dx, uv_dy);\n",
        );
        if let Some(result) = &calls[NORMAL_CONTRACT] {
            // Inside `normal`, fresnel reads the normal before it.
            let result = result.replacen("(n,", "(material_shading_normal,", 1);
            normal.push_str(&format!(
                "    let authored_shading = {result};\n    if dot(authored_shading, authored_shading) > 1e-12 {{ material_shading_normal = safe_unit(authored_shading); }}\n"
            ));
        }
        insert_after(&mut shader, SHADING_ANCHOR, &normal);
    }
    let tangents = calls_any(&checked, &TANGENT_BUILTINS);
    if tangents {
        insert_after(
            &mut shader,
            TANGENT_ANCHOR,
            "    material_tangent = v.tangent;\n    material_surface_normal = safe_unit(normal);\n",
        );
    }
    if let Some(result) = &calls[ALPHA_CONTRACT] {
        // Mask tests the alpha function's result against Alpha Cutoff,
        // given the same coverage the Blend call gets.
        let result = result.replacen("(out_alpha,", "(alpha,", 1);
        assert!(shader.contains(MASK_ANCHOR), "the surface shader masks");
        shader = shader.replacen(
            MASK_ANCHOR,
            &format!(
                "    var masked_alpha = alpha;\n    if v.pbr_maps.w >= 0.0 {{\n        masked_alpha = clamp({result}, 0.0, 1.0);\n    }}\n    if v.pbr_maps.w >= 0.0 && masked_alpha < v.pbr_maps.w {{\n"
            ),
            1,
        );
    }
    shader.push('\n');
    shader.push_str(&shared_uniform(
        &checked,
        2,
        crate::lighting_gpu::SHARED_BINDING,
    ));
    shader.push_str(&checked.functions);
    if views {
        shader.push_str(VIEW_FUNCTIONS);
    }
    if let Some(mapped_normal) = mapped_normal {
        shader.push_str(FRESNEL_FUNCTIONS);
        shader.push_str(&mapped_normal);
    }
    if calls_noise(&checked) {
        shader.push_str(NOISE_FUNCTIONS);
    }
    if tangents {
        shader.push_str(TANGENT_FUNCTIONS);
    }
    Ok(shader)
}

/// Each contract's call with its arguments, or `None` where the source does
/// not declare it; `time` is the expression for the seconds of Play.
fn contract_calls(checked: &Checked, time: &str) -> Vec<Option<String>> {
    HOOKS
        .iter()
        .enumerate()
        .map(|(index, &(_, value, _))| {
            call(
                checked,
                index,
                &format!("{value}, v.uv, v.world_position"),
                time,
            )
        })
        .collect()
}

/// One contract's call: `head` is its own first three arguments, then the
/// seconds of Play if it takes them and its parameters' lanes.
fn call(checked: &Checked, index: usize, head: &str, time: &str) -> Option<String> {
    let parameters = parameters_of(checked);
    checked.forms[index].map(|form| {
        let time = if form == 1 {
            format!(", {time}")
        } else {
            String::new()
        };
        let lanes: String = checked.slots[index]
            .iter()
            .map(|&slot| {
                format!(
                    ", material_parameters[{slot}]{}",
                    parameters[slot].kind.swizzle()
                )
            })
            .collect();
        format!("{}({head}{time}{lanes})", CONTRACTS[index].emitted)
    })
}

/// The offset a vertex moves by, held within [`vertex_bound`] on each
/// axis, or `None` for a source without `vertex_offset`.
fn vertex_call(checked: &Checked, source: &str, head: &str, time: &str) -> Option<String> {
    let bound = vertex_bound(source);
    call(checked, VERTEX_CONTRACT, head, time)
        .map(|call| format!("clamp({call}, vec3<f32>(-{bound:.1}), vec3<f32>({bound:.1}))"))
}

/// The most a source's `vertex_offset` may move a vertex on each axis:
/// [`MAX_VERTEX_OFFSET`], or the tallest Wave Height for the engine's
/// water, whose waves lift its surface by up to their height.
fn vertex_bound(source: &str) -> f32 {
    if rot_scene::water::is_water_shader(shader_variant::authored_surface_shader(source)) {
        rot_scene::water::Water::MAX_WAVE_HEIGHT
    } else {
        MAX_VERTEX_OFFSET
    }
}

/// How far a material moves its draw's vertices on each axis, the room
/// its bounds need when culled: none for a material that does not move
/// them, the Wave Height for the engine's water, else
/// [`MAX_VERTEX_OFFSET`].
pub(crate) fn vertex_reach(material: &rot_scene::OpaqueMaterial) -> f32 {
    let Some(source) = material.surface_shader.as_deref() else {
        return 0.0;
    };
    if rot_scene::water::is_water_shader(shader_variant::authored_surface_shader(source)) {
        let waves = material.shader_parameters.get("waves");
        return waves.map_or(0.0, |waves| waves[0].clamp(0.0, vertex_bound(source)));
    }
    if moves_vertices(source) {
        MAX_VERTEX_OFFSET
    } else {
        0.0
    }
}

fn insert_after(shader: &mut String, anchor: &str, text: &str) {
    let at = shader
        .find(anchor)
        .expect("the surface shader has the anchor")
        + anchor.len();
    shader.insert_str(at, text);
}

/// The indexes of the `normal` and `alpha` contracts.
const NORMAL_CONTRACT: usize = 4;
const ALPHA_CONTRACT: usize = 5;
/// Lines of the surface shader that view builtins and Mask alpha extend.
/// Each is code, not a hook, so a material that uses neither composes to
/// the same text as before they existed.
const SHADING_ANCHOR: &str = "    material_normal_map = v.pbr_maps.y;\n";
const MASK_ANCHOR: &str = "    if v.pbr_maps.w >= 0.0 && alpha < v.pbr_maps.w {\n";
const MAPPED_NORMAL_START: &str = "    var n = safe_unit(normal);\n";
/// The clip transform in `emit_vertex`: `vertex_offset` moves `world_pos`
/// just before it. Code, not a hook, so a source without the function
/// composes to the same text as before it existed.
const VERTEX_ANCHOR: &str =
    "    o.position = camera.view_projection * vec4<f32>(world_pos, 1.0);\n";

/// `view_direction`, as the shader's own `view` is computed: `eye_mode.w`
/// is 1 with the eye position in xyz, or 0 with the orthographic
/// direction to the camera.
const VIEW_FUNCTIONS: &str = "
fn rot_view_direction(world: vec3<f32>) -> vec3<f32> {
    return safe_unit(camera.eye_mode.xyz - world * camera.eye_mode.w);
}
";

/// `fresnel` reads the shading normal the shader sets before any material
/// function runs.
const FRESNEL_FUNCTIONS: &str = "
var<private> material_shading_normal: vec3<f32>;
fn rot_fresnel(world: vec3<f32>, power: f32) -> f32 {
    let facing = clamp(dot(material_shading_normal, rot_view_direction(world)), 0.0, 1.0);
    return pow(1.0 - facing, select(0.001, power, power > 0.001));
}
";

/// The shadow pass of a material whose shader declares `alpha` or
/// `vertex_offset`. For a Mask material the cutoff tests the alpha
/// function, as the surface does, or the texture's alpha without one; an
/// Opaque or Mask caster's vertices move as they do in the main pass.
/// `None` for a source with neither, which casts with the stock pipelines,
/// or that fails.
pub(crate) fn shadow_mask_shader(source: &str) -> Option<String> {
    let checked = checked(source).ok()?;
    let alpha = contract_calls(&checked, "shadow_time")[ALPHA_CONTRACT]
        .take()
        .map(|call| call.replace("(out_alpha,", "(alpha,"));
    let vertex = vertex_call(
        &checked,
        source,
        "v.position, vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw, world",
        "sun_shadow.parameters.w",
    );
    if alpha.is_none() && vertex.is_none() {
        return None;
    }
    let template = include_str!("shadow_material_mask.wgsl");
    assert!(template.contains(SHADOW_ALPHA_HOOK) && template.contains(SHADOW_VERTEX_HOOK));
    let cutoff = alpha.as_deref().map_or_else(
        || "alpha".to_owned(),
        |call| format!("clamp({call}, 0.0, 1.0)"),
    );
    let mut shader = template
        .replacen(
            SHADOW_ALPHA_HOOK,
            &format!(
                "if v.alpha_params.y >= 0.0 && {cutoff} < v.alpha_params.y {{\n        discard;\n    }}"
            ),
            1,
        )
        .replacen(
            SHADOW_VERTEX_HOOK,
            &vertex.map_or_else(String::new, |call| format!("world += {call};")),
            1,
        );
    shader.push('\n');
    shader.push_str(&shared_uniform(
        &checked,
        0,
        crate::shadow_gpu::SHARED_BINDING,
    ));
    shader.push_str(&checked.functions);
    if calls_noise(&checked) {
        shader.push_str(NOISE_FUNCTIONS);
    }
    if calls_any(&checked, &TANGENT_BUILTINS) {
        shader.push_str(TANGENT_SHADOW_FUNCTIONS);
    }
    Some(shader)
}

const SHADOW_ALPHA_HOOK: &str = "// Material shadow alpha hook";
const SHADOW_VERTEX_HOOK: &str = "// Material shadow vertex hook";

/// What a draw needs to know of a source, found once by checking it.
#[derive(Clone)]
struct Facts {
    parameters: Arc<[ShaderParameter]>,
    moves_vertices: bool,
}

/// Sources whose facts were looked up for a draw, so a frame checks each
/// source once. A failed source declares nothing.
static DECLARED: Mutex<BTreeMap<Arc<str>, Facts>> = Mutex::new(BTreeMap::new());

fn facts(source: &Arc<str>) -> Facts {
    let mut declared = DECLARED.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(known) = declared.get(source) {
        return known.clone();
    }
    let checked = checked(source).ok();
    let facts = Facts {
        parameters: checked
            .as_ref()
            .map(parameters_of)
            .unwrap_or_default()
            .into(),
        moves_vertices: checked
            .as_ref()
            .is_some_and(|checked| checked.forms[VERTEX_CONTRACT].is_some()),
    };
    if declared.len() >= MAX_BANKS {
        declared.clear();
    }
    declared.insert(Arc::clone(source), facts.clone());
    facts
}

/// Whether a draw's material source moves vertices, so its bounds need
/// [`MAX_VERTEX_OFFSET`] of room and its shadow the material's pipeline.
/// Cached per source; a source that never names the function is answered
/// without the cache.
pub(crate) fn moves_vertices(source: &str) -> bool {
    if !source.contains(CONTRACTS[VERTEX_CONTRACT].name) {
        return false;
    }
    {
        let declared = DECLARED.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(known) = declared.get(source) {
            return known.moves_vertices;
        }
    }
    facts(&Arc::from(source)).moves_vertices
}

/// A material's parameter values as the uniform holds them, by bit pattern:
/// lane `i` is the shader's `i`-th declared parameter. Missing values use
/// the published Float default for graphs and zero for hand-written WGSL.
pub(crate) fn parameter_bits(material: &rot_scene::OpaqueMaterial) -> [u32; 16] {
    let mut bits = [0; 16];
    let Some(source) = &material.surface_shader else {
        return bits;
    };
    if let Some(graph) = material
        .material_graph
        .as_ref()
        .filter(|graph| Arc::ptr_eq(source, graph.source()))
    {
        // Validation already produced the parameter layout when this source
        // was published: one slot per parameter, by name. Bypass the
        // source-keyed cache per draw.
        for (slot, (name, parameter)) in bits
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(graph.parameters())
        {
            let value = material
                .shader_parameters
                .get(name)
                .unwrap_or(&parameter.default);
            for (lane, value) in slot.iter_mut().zip(value).take(parameter.lanes()) {
                *lane = value.to_bits();
            }
        }
        return bits;
    }
    if material.shader_parameters.is_empty() {
        return bits;
    }
    let declared = facts(source).parameters;
    for (slot, parameter) in declared.iter().enumerate() {
        if let Some(value) = material.shader_parameters.get(&parameter.name) {
            for lane in 0..parameter.kind.lanes() {
                bits[slot * 4 + lane] = value[lane].to_bits();
            }
        }
    }
    bits
}

/// Whether a material surface function is still compiling, so a view drawn
/// now may show its material without it. A capture can wait on this.
pub fn surface_shaders_pending(render: &eframe::egui_wgpu::RenderState) -> bool {
    render
        .renderer
        .read()
        .callback_resources
        .get::<crate::Resources>()
        .is_some_and(|resources| resources.shared.surface_banks.pending())
}

/// The seconds a view's material shaders see: the caller's own clock when
/// it sets one, otherwise the frame's Play clock.
pub(crate) fn view_time(view: Option<f32>, frame: f32) -> f32 {
    view.unwrap_or(frame)
}

/// Give one view's packet its material shader clock and Shader Values. Every camera path
/// calls this: the main viewport, each Game camera region and each camera
/// render texture, so they all show the same moment.
pub(crate) fn set_view_values(
    lighting: &mut crate::lighting_gpu::PackedLighting,
    groups: &[crate::DrawGroup],
    navigation: &crate::NavigationOptions,
    draw: &crate::DrawScene<'_>,
) {
    set_time(
        lighting,
        groups,
        view_time(navigation.shader_time, draw.shader_time),
    );
    set_shared(lighting, groups, draw.shader_values);
}

/// Give the frame's surface functions the project's Shader Values. A frame
/// that draws no function reading one is left alone, so a value a script
/// changes uploads nothing and does not disturb a still view there.
pub(crate) fn set_shared(
    lighting: &mut crate::lighting_gpu::PackedLighting,
    groups: &[crate::DrawGroup],
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) {
    let Some(shared) = shared.filter(|shared| !shared.is_empty()) else {
        return;
    };
    if groups.iter().any(|group| {
        let source = group.binding.surface.as_deref();
        source.is_some_and(shader_variant::reads_shared)
    }) {
        lighting.shared_values = *shared.rows();
    }
}

/// Give the frame's surface functions the seconds of Play, in the ambient
/// colour's spare lane. A frame without one is left alone, so its lighting
/// is not uploaded again as time passes.
pub(crate) fn set_time(
    lighting: &mut crate::lighting_gpu::PackedLighting,
    groups: &[crate::DrawGroup],
    seconds: f32,
) {
    if groups.iter().any(|group| {
        let source = group.binding.surface.as_deref();
        source.is_some_and(|source| !shader_variant::authored_surface_shader(source).is_empty())
    }) {
        lighting.uniform.ambient[3] = seconds;
    }
}

/// A source's bank: still compiling on its worker, or settled. `None`
/// marks a source that failed, which draws as built in.
enum Slot {
    /// The worker fills the cell and drops its handle to it.
    Pending(Arc<OnceLock<Option<ScenePipelines>>>),
    Ready(Option<ScenePipelines>),
}

/// Pipelines for materials that carry a surface function, per sample count
/// and source. A new source compiles on a worker thread, so the frame that
/// first uses it is not held up; until it is ready the material draws as
/// built in.
pub(crate) struct SurfaceBanks {
    slots: BTreeMap<(u32, crate::LocalVariant), BTreeMap<String, Slot>>,
    pub(super) workers: crate::GpuWorkers,
    compile: Compile,
}

/// Makes the pipelines of one source on a worker thread.
type Compile = fn(
    &wgpu::Device,
    &wgpu::PipelineLayout,
    (u32, crate::LocalVariant),
    &str,
    &[WarmKey],
) -> Option<ScenePipelines>;

impl Default for SurfaceBanks {
    /// The scene pass's own.
    fn default() -> Self {
        Self::with(compile)
    }
}

/// Validate, compose and compile a source, with the pipelines it needs first.
fn compile(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    target: (u32, crate::LocalVariant),
    source: &str,
    warm: &[WarmKey],
) -> Option<ScenePipelines> {
    let (samples, variant) = target;
    let surface = crate::surface_shader_variant(variant);
    match composed_with_surface(source, surface) {
        Ok(shader) => {
            let reads_depth = surface_shader_reads_depth(source);
            let volume = surface_shader_moves_position(source);
            let bank = scene_pipeline_lazy(
                device,
                layout,
                &shader,
                samples,
                HDR_COLOR,
                reads_depth,
                volume,
            );
            for &key in warm {
                bank.warm(key);
            }
            Some(bank)
        }
        Err(error) => {
            log::warn!("{error}");
            None
        }
    }
}

impl SurfaceBanks {
    /// A store whose pipelines another pass makes.
    pub(crate) fn with(compile: Compile) -> Self {
        Self {
            slots: BTreeMap::new(),
            workers: Default::default(),
            compile,
        }
    }

    /// Start compiling a source if it is new, and collect one that finished.
    /// `warm` lists the pipelines this frame draws with it. The worker asks
    /// `repaint` for a frame when it is done.
    /// Whether this draw will still use a fallback while the bank is pending.
    /// The worker can publish its result without changing the slot until the
    /// next call, so slot readiness and worker completion are distinct.
    pub(crate) fn ensure(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        target: (u32, crate::LocalVariant),
        source: &str,
        warm: Vec<WarmKey>,
        repaint: &eframe::egui::Context,
    ) -> bool {
        let banks = self.slots.entry(target).or_default();
        if let Some(slot) = banks.get_mut(source) {
            if let Slot::Pending(cell) = slot {
                if let Some(bank) = cell.get() {
                    *slot = Slot::Ready(bank.clone());
                } else if Arc::strong_count(cell) == 1 {
                    // The worker ended without a result: draw as built in.
                    *slot = Slot::Ready(None);
                }
            }
            return matches!(slot, Slot::Pending(_));
        }
        if banks.len() >= MAX_BANKS {
            banks.clear();
        }
        let compile = self.compile;
        let cell = Arc::new(OnceLock::new());
        let worker = {
            let cell = Arc::clone(&cell);
            let (device, layout) = (device.clone(), layout.clone());
            let (source, warm, repaint) = (source.to_owned(), warm.clone(), repaint.clone());
            std::thread::Builder::new()
                .name("rot-surface-shader".into())
                .spawn(move || {
                    let bank = compile(&device, &layout, target, &source, &warm);
                    // The store may have dropped this source meanwhile.
                    let _ = cell.set(bank);
                    drop(cell);
                    repaint.request_repaint();
                })
        };
        let slot = match worker {
            Ok(worker) => {
                self.workers.track(worker);
                match cell.get() {
                    Some(bank) => Slot::Ready(bank.clone()),
                    None => Slot::Pending(cell),
                }
            }
            // No thread to spare: compile here, as before.
            Err(_) => Slot::Ready(compile(device, layout, target, source, &warm)),
        };
        let pending = matches!(slot, Slot::Pending(_));
        banks.insert(source.to_owned(), slot);
        pending
    }

    /// The bank for a source, once it has compiled.
    pub(crate) fn get(&self, samples: u32, source: &str) -> Option<&ScenePipelines> {
        self.get_for((samples, crate::LocalVariant::default()), source)
    }

    pub(crate) fn get_for(
        &self,
        target: (u32, crate::LocalVariant),
        source: &str,
    ) -> Option<&ScenePipelines> {
        match self.slots.get(&target)?.get(source)? {
            Slot::Ready(bank) => bank.as_ref(),
            Slot::Pending(_) => None,
        }
    }

    /// While `source` compiles, the bank of the same shader with the
    /// nearest other switches.
    pub(crate) fn stand_in(
        &self,
        target: (u32, crate::LocalVariant),
        source: &str,
    ) -> Option<&ScenePipelines> {
        let banks = self.slots.get(&target)?;
        if !matches!(banks.get(source)?, Slot::Pending(_)) {
            return None;
        }
        shader_variant::nearest(
            source,
            banks.iter().filter_map(|(known, slot)| match slot {
                Slot::Ready(Some(bank)) => Some((known.as_str(), bank)),
                _ => None,
            }),
        )
    }

    /// Whether any source is still compiling.
    pub(crate) fn pending(&self) -> bool {
        self.slots.values().flat_map(BTreeMap::values).any(|slot| {
            matches!(slot, Slot::Pending(cell)
                if cell.get().is_none() && Arc::strong_count(cell) > 1)
        })
    }

    /// How many sources the store holds, over every sample count.
    #[cfg(test)]
    pub(crate) fn sources(&self) -> usize {
        self.slots.values().map(BTreeMap::len).sum()
    }

    /// How many sources have finished compiling.
    #[cfg(test)]
    pub(crate) fn ready(&self) -> usize {
        let slots = self.slots.values().flat_map(BTreeMap::values);
        slots.filter(|slot| matches!(slot, Slot::Ready(_))).count()
    }

    /// Promote all outstanding results. Workers may still be cleaning up.
    /// Returns whether any source was still compiling.
    #[cfg(test)]
    pub(crate) fn finish_pending(&mut self) -> bool {
        let mut waited = false;
        for slot in self.slots.values_mut().flat_map(BTreeMap::values_mut) {
            if let Slot::Pending(cell) = slot {
                while cell.get().is_none() && Arc::strong_count(cell) > 1 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                *slot = Slot::Ready(cell.get().cloned().flatten());
                waited = true;
            }
        }
        waited
    }
}

#[cfg(test)]
#[path = "material_view_tests.rs"]
mod view_tests;

#[cfg(test)]
#[path = "material_vertex_tests.rs"]
mod vertex_tests;

#[cfg(test)]
#[path = "material_noise_tests.rs"]
mod noise_tests;

#[cfg(test)]
#[path = "material_normal_tests.rs"]
mod normal_tests;

#[cfg(test)]
#[path = "shader_reemit_tests.rs"]
mod reemit_tests;

#[cfg(test)]
#[path = "shader_variant_tests.rs"]
mod variant_tests;

#[cfg(test)]
#[path = "shader_structure_tests.rs"]
mod structure_tests;

/// What a source costs a pixel, as the checker counts it, for timing.
#[cfg(test)]
pub(crate) fn cost_for_tests(source: &str) -> u64 {
    checked(source).map_or(0, |checked| checked.cost)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNATURE: &str =
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32>";
    const SAMPLE: &str = include_str!("../../../examples/content/material-shader/stripes.wgsl");

    #[test]
    fn surface_accepts_the_sample_and_composes_under_an_engine_name() {
        for source in [
            SAMPLE.to_owned(),
            format!("// tint by height\n{SIGNATURE} {{ return base * fract(world.y); }}"),
            format!(
                "{SIGNATURE} {{ let band = step(0.5, fract(uv.x * 8.0)); return vec3(band); }}"
            ),
        ] {
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            assert!(shader.contains("fn rot_material_surface("), "renamed");
            assert!(
                !shader.contains(EMISSION_HOOK),
                "the emission hook is gone too"
            );
            assert_eq!(
                shader.contains("rot_material_emission"),
                source.contains("fn emission("),
                "emission is called only when the source declares it"
            );
            assert!(!shader.contains("fn surface("), "the authored name is gone");
            assert!(!shader.contains(HOOK), "the hook is replaced by the call");
            assert!(!shader.contains("tint by height"), "authored text is gone");
            // The whole module still parses.
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
    }

    #[test]
    fn the_sample_scene_carries_a_function_that_passes_the_contract() {
        let scene = rot_scene::component_scene::ComponentScene::read_json(
            &include_bytes!("../../../examples/content/material-shader/crates.scene.json")[..],
        )
        .unwrap();
        let sources: Vec<_> = scene
            .materials
            .values()
            .filter_map(|material| material.surface_shader.as_deref())
            .collect();
        assert_eq!(
            sources.len(),
            9,
            "five crates, the ball, the flag and two rocks are shaded"
        );
        use rot_scene::shader_values::{ShaderValue, ShaderValueKind, ShaderValues};
        // The rocks read the sample project's one Shader Value.
        let shared = ShaderValues::new(&[ShaderValue {
            name: "wetness".into(),
            kind: ShaderValueKind::Number,
            default: [0.0; 4],
        }]);
        let compiled = |id: &str| {
            shader_variant::resolve_material_shader(&scene.materials[id], Some(&shared)).unwrap()
        };
        for id in scene.materials.keys() {
            if scene.materials[id].surface_shader.is_some() {
                validate_surface_shader(&compiled(id)).unwrap();
            }
        }
        // They share one shader; the clean one has no moss in it.
        let [mossy, clean] = ["mossy-rock-paint", "clean-rock-paint"].map(|id| {
            assert!(shader_variant::reads_shared(&compiled(id)), "{id}");
            checked(&compiled(id)).unwrap().functions
        });
        assert!(mossy.contains("cell_noise(") && !clean.contains("cell_noise("));
        // The flag moves its vertices; nothing else does.
        let flag = &scene.materials["flag-paint"];
        assert_eq!(
            flag.surface_shader.as_deref(),
            Some(include_str!(
                "../../../examples/content/material-shader/sway.wgsl"
            ))
        );
        for (id, material) in &scene.materials {
            assert_eq!(
                material
                    .surface_shader
                    .as_deref()
                    .is_some_and(surface_shader_moves_vertices),
                id == "flag-paint",
                "{id}"
            );
        }
        // The dissolving crate reads a noise texture of its own as data.
        let dissolve = &scene.materials["dissolve-paint"];
        assert_eq!(
            dissolve.surface_shader.as_deref(),
            Some(include_str!(
                "../../../examples/content/material-shader/dissolve.wgsl"
            ))
        );
        assert!(dissolve.shader_textures[0].linear);
        // It burns through by time: Mask cuts where its alpha is 0, and the
        // shadow pass calls the same function.
        assert_eq!(dissolve.alpha_mode, rot_scene::AlphaMode::Mask);
        assert!(dissolve.double_sided);
        let source = dissolve.surface_shader.as_deref().unwrap();
        assert!(composed(source)
            .unwrap()
            .contains("masked_alpha = clamp(rot_material_alpha(alpha,"));
        assert!(shadow_mask_shader(source).is_some());
        // The ball's rim comes from fresnel.
        let rim = &scene.materials["rim-paint"];
        assert_eq!(
            rim.surface_shader.as_deref(),
            Some(include_str!(
                "../../../examples/content/material-shader/rim.wgsl"
            ))
        );
        assert_eq!(
            surface_shader_builtins(rim.surface_shader.as_deref().unwrap()).unwrap(),
            [FRESNEL]
        );
        assert_eq!(
            surface_shader_texture_uses(dissolve.surface_shader.as_deref()),
            [true, false]
        );
        let noise = dissolve.shader_textures[0].texture.as_deref().unwrap();
        assert!(
            include_str!("../../../examples/content/material-shader/Assets/Noise.png.rotmeta")
                .contains(noise),
            "the noise texture ships beside the scene"
        );
        // Two crates share one shader file and differ only by their values.
        let painted =
            include_str!("../../../examples/content/material-shader/painted-stripes.wgsl");
        let [red, blue] =
            ["red-stripes-paint", "blue-stripes-paint"].map(|id| &scene.materials[id]);
        assert_eq!(red.surface_shader.as_deref(), Some(painted));
        assert_eq!(blue.surface_shader.as_deref(), Some(painted));
        let declared: Vec<_> = surface_shader_parameters(painted)
            .unwrap()
            .into_iter()
            .map(|parameter| parameter.name)
            .collect();
        assert_eq!(declared, ["stripe", "bands"]);
        assert_ne!(parameter_bits(red), parameter_bits(blue));
        assert_ne!(parameter_bits(red), [0; 16]);
        assert!(matches!(
            scene.display,
            rot_scene::DisplayProfile::SurfaceHdr { .. }
        ));
        // The worn crate's shader branches, loops and calls a helper.
        let worn = &scene.materials["worn-paint"];
        let source = include_str!("../../../examples/content/material-shader/worn-paint.wgsl");
        assert_eq!(worn.surface_shader.as_deref(), Some(source));
        for form in ["if ", "for (var i = 0; i < 4; i++)", "fn layered_noise("] {
            assert!(source.contains(form), "{form}");
        }
        let declared: Vec<_> = surface_shader_parameters(source)
            .unwrap()
            .into_iter()
            .map(|parameter| parameter.name)
            .collect();
        assert_eq!(declared, ["rust", "wear"]);
        assert!(worn.shader_parameters.contains_key("rust"));
        assert!(worn.shader_parameters.contains_key("wear"));
    }

    #[test]
    fn surface_may_take_time_and_only_then_is_it_passed() {
        let timed = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base * fract(time); }";
        validate_surface_shader(timed).unwrap();
        let shader = composed(timed).unwrap();
        assert!(shader.contains("v.world_position, lighting.ambient.w)"));
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        let plain = composed(&format!("{SIGNATURE} {{ return base; }}")).unwrap();
        assert!(plain.contains("v.world_position)"));
        assert!(!plain.contains("lighting.ambient.w)"));
        for refused in [
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: vec3<f32>) -> vec3<f32> { return base; }",
            "fn shade(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base; }",
        ] {
            let error = validate_surface_shader(refused).unwrap_err();
            assert!(error.contains("[, time: f32]"), "{error}");
        }
    }

    #[test]
    fn a_source_may_declare_emission_alone_or_with_surface() {
        let surface = format!("{SIGNATURE} {{ return base * 0.5; }}");
        let glow = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base + vec3(4.0, 0.0, 0.0); }";
        let timed_glow = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return vec3(fract(time)); }";
        let surface_call = "albedo = clamp(rot_material_surface(albedo, v.uv, v.world_position)";
        let glow_call = "emission = clamp(rot_material_emission(emission, v.uv, v.world_position)";
        let timed_call =
            "emission = clamp(rot_material_emission(emission, v.uv, v.world_position, lighting.ambient.w), vec3<f32>(0.0), vec3<f32>(1000.0))";
        for (source, calls, absent) in [
            (glow.to_owned(), vec![glow_call], vec![surface_call]),
            (
                format!("{surface}\n// then the glow\n{glow}"),
                vec![surface_call, glow_call],
                vec![],
            ),
            (
                format!("{glow}\n{surface}"),
                vec![surface_call, glow_call],
                vec![],
            ),
            (
                format!("{surface}\n{timed_glow}"),
                vec![surface_call, timed_call],
                vec![glow_call],
            ),
        ] {
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            for call in calls {
                assert!(shader.contains(call), "{source}: missing {call}");
            }
            for call in absent {
                assert!(!shader.contains(call), "{source}: unexpected {call}");
            }
            assert!(!shader.contains("fn emission(") && !shader.contains("then the glow"));
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
        for (source, expected) in [
            (format!("{surface}\n{surface}"), "error"),
            (
                format!("{surface}\n{glow}\nfn extra() {{}}"),
                "surface shader at 3:1: expected fn surface(",
            ),
            (
                format!("{surface}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return surface(base, uv, world); }}"),
                "surface shader at 2:",
            ),
            (
                format!("{surface}\nfn emission(base: vec3<f32>) -> vec3<f32> {{ return base; }}"),
                "surface shader at 2:1: expected fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32])",
            ),
            (
                format!("{surface}\nconst K = 1.0;\n{glow}"),
                "no other declarations",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }
    }

    #[test]
    fn a_source_may_declare_roughness_and_metallic() {
        let rough = "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return mix(base, 0.1, step(0.5, uv.x)); }";
        let metal = "fn metallic(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32) -> f32 { return fract(time); }";
        let rough_call = "response.y = clamp(rot_material_roughness(response.y, v.uv, v.world_position), 0.08, 1.0);";
        let metal_call = "metallic = clamp(rot_material_metallic(metallic, v.uv, v.world_position, lighting.ambient.w), 0.0, 1.0);";
        let all = format!(
            "{SIGNATURE} {{ return base; }}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base; }}\n{rough}\n{metal}"
        );
        for (source, calls) in [
            (rough.to_owned(), vec![rough_call]),
            (metal.to_owned(), vec![metal_call]),
            (
                all,
                vec![
                    rough_call,
                    metal_call,
                    "rot_material_surface(albedo",
                    "rot_material_emission(emission",
                ],
            ),
        ] {
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            for call in calls {
                assert!(shader.contains(call), "{source}: missing {call}");
            }
            for hook in [
                HOOK,
                EMISSION_HOOK,
                ROUGHNESS_HOOK,
                METALLIC_HOOK,
                NORMAL_HOOK,
            ] {
                assert!(!shader.contains(hook));
            }
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
        for (source, expected) in [
            (
                "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3(base); }".to_owned(),
                "surface shader at 1:1: expected fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> f32",
            ),
            (
                "fn metallic(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base.x; }".to_owned(),
                "expected fn metallic(base: f32,",
            ),
            (
                format!("{rough}\n{metal}\n{SIGNATURE} {{ return base; }}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base; }}\nfn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base; }}\nfn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 {{ return base; }}\nfn position(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base; }}\nfn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base; }}\nfn ninth() {{}}"),
                "surface shader at 9:1: expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32> or fn emission(",
            ),
            (
                format!("{rough}\nfn ninth() {{}}"),
                "or a helper that takes and returns f32, bool or their vectors",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }
    }

    #[test]
    fn the_flow_sample_passes_the_contract() {
        let source = include_str!("../../../examples/content/material-shader/flow.wgsl");
        validate_surface_shader(source).unwrap();
        let shader = composed(source).unwrap();
        assert!(shader
            .contains("rot_material_surface(albedo, v.uv, v.world_position, lighting.ambient.w)"));
        assert_eq!(shader.matches("rot_base_texture(").count(), 2);
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
    }

    #[test]
    fn the_ripples_sample_passes_the_contract() {
        let source = include_str!("../../../examples/content/material-shader/ripples.wgsl");
        validate_surface_shader(source).unwrap();
        let shader = composed(source).unwrap();
        assert!(
            shader.contains("rot_material_normal(n, v.uv, v.world_position, lighting.ambient.w)")
        );
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
    }

    #[test]
    fn a_function_may_read_the_materials_texture_and_call_nothing_else() {
        let scroll = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base_texture(uv + vec2<f32>(time * 0.1, 0.0)).rgb; }";
        let blend = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { let near = base_texture(uv * 2.0); let far = base_texture(uv * 0.5); return mix(near.rgb, far.rgb, far.a); }";
        let bump = "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { let height = base_texture(uv).r; return base + vec3<f32>(height - 0.5, 0.0, 0.0); }";
        for (source, calls) in [(scroll, 1), (blend, 2), (bump, 1)] {
            validate_surface_shader(source).unwrap();
            let shader = composed(source).unwrap();
            // The engine's own definition is the only one, and the authored
            // functions call it.
            assert_eq!(
                shader.matches("fn rot_base_texture(").count(),
                1,
                "{source}"
            );
            assert_eq!(
                shader.matches("rot_base_texture(").count(),
                calls + 1,
                "{source}"
            );
            assert!(!shader.contains("fn base_texture"), "{source}");
            assert!(shader.contains("material_uv_dx = uv_dx;"));
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
        // A source that reads no texture composes as before.
        let plain = composed(&format!("{SIGNATURE} {{ return base; }}")).unwrap();
        assert_eq!(plain.matches("rot_base_texture(").count(), 1);
        for (source, expected) in [
            (
                // Its own function of that name.
                format!("{SIGNATURE} {{ return base; }}\nfn base_texture(uv: vec2<f32>) -> vec4<f32> {{ return vec4<f32>(0.0); }}"),
                "redefinition",
            ),
            (
                // A call of a function the source does not declare.
                format!("{SIGNATURE} {{ return base * helper(0.5); }}"),
                "helper",
            ),
            (
                // The engine's emitted name is not callable from a source.
                format!("{SIGNATURE} {{ return rot_base_texture(uv).rgb; }}"),
                "rot_base_texture",
            ),
            (
                // A wrong argument is naga's type error.
                format!("{SIGNATURE} {{ return base_texture(base).rgb; }}"),
                "base_texture",
            ),
            (
                // The built-in alone is no function at all.
                "// nothing here".to_owned(),
                "must declare only",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(
                error.to_lowercase().contains(&expected.to_lowercase()),
                "expected {expected:?}: {error}"
            );
        }
    }

    #[test]
    fn a_source_may_declare_a_normal() {
        let ripple = "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base + vec3<f32>(sin(world.x * 8.0 + time), 0.0, 0.0) * 0.2; }";
        let still = "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }";
        // The result is made unit length, and one with no direction is dropped.
        let call = |arguments: &str| {
            format!(
                "let authored_n = rot_material_normal({arguments}); \
                 if dot(authored_n, authored_n) > 1e-12 {{ n = safe_unit(authored_n); }}"
            )
        };
        let all = format!(
            "{SIGNATURE} {{ return base; }}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base; }}\nfn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 {{ return base; }}\nfn metallic(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 {{ return base; }}\n{still}"
        );
        for (source, expected) in [
            (
                ripple.to_owned(),
                call("n, v.uv, v.world_position, lighting.ambient.w"),
            ),
            (still.to_owned(), call("n, v.uv, v.world_position")),
            (all, call("n, v.uv, v.world_position")),
        ] {
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            assert!(shader.contains(&expected), "{source}: missing {expected}");
            assert!(!shader.contains(NORMAL_HOOK));
            // The call comes after the normal map has been applied.
            assert!(
                shader.find("scaled_n.z);").unwrap() < shader.find("authored_n").unwrap(),
                "{source}"
            );
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
        // A source without it leaves the normal alone.
        let plain = composed(&format!("{SIGNATURE} {{ return base; }}")).unwrap();
        assert!(!plain.contains("authored_n") && !plain.contains(NORMAL_HOOK));
        for (source, expected) in [
            (
                "fn normal(base: f32, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3(base); }",
                "surface shader at 1:1: expected fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
            ),
            (
                "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base.x; }",
                "expected fn normal(base: vec3<f32>,",
            ),
            (
                "fn normals(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }",
                "-> f32 or fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
            ),
        ] {
            let error = validate_surface_shader(source).expect_err(source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }
    }

    #[test]
    fn a_view_clock_replaces_the_frame_clock_only_when_set() {
        assert_eq!(view_time(None, 12.5), 12.5, "the Play clock by default");
        assert_eq!(
            view_time(Some(3.0), 12.5),
            3.0,
            "an editor's own clock wins"
        );
        assert_eq!(view_time(Some(0.0), 12.5), 0.0, "also at zero");
    }

    #[test]
    fn surface_rejects_out_of_contract_source_with_a_located_message() {
        for (source, expected) in [
            ("fn surface(".to_owned(), "error"),
            (
                "fn surface(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return base; }".into(),
                "surface shader at 1:1: expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32])",
            ),
            (
                "fn screen_color(a: vec3<f32>, b: vec2<f32>, c: vec3<f32>) -> vec3<f32> { return a; }"
                    .into(),
                "expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32> or fn emission(",
            ),
            (
                format!("fn other() {{}}\n{SIGNATURE} {{ return base; }}"),
                "surface shader at 1:1: expected fn surface(",
            ),
            (
                format!("{SIGNATURE} {{ loop {{ break; }} return base; }}"),
                "surface shader at 1:77: loop is not allowed: use a for loop",
            ),
            (
                format!("{SIGNATURE} {{ var c = 0; c = 2; return base * f32(c); }}"),
                "surface shader at 1:77: integers may only count a for loop",
            ),
            (
                format!(
                    "@group(0) @binding(0) var image: texture_2d<f32>;\n{SIGNATURE} {{ return base; }}"
                ),
                "only",
            ),
            (
                format!("{SIGNATURE} {{ return vec3(dpdx(uv.x)); }}"),
                "floating-point",
            ),
            (
                format!(
                    "{SIGNATURE} {{ return base; }}//{}",
                    " ".repeat(MAX_SURFACE_SHADER_BYTES)
                ),
                "8 KiB",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }
    }

    /// The composed module passes Naga's whole-module checks, so a call
    /// with the wrong argument types would fail here, not on the GPU.
    fn assert_valid_module(shader: &str) {
        let module = wgpu::naga::front::wgsl::parse_str(shader).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }

    #[test]
    fn every_maths_node_composes_into_a_valid_module_as_float_and_colour() {
        use rot_scene::MaterialNodeKind as K;
        let id = |id: &str| Some(id.to_owned());
        let pair = |a: &str, b: &str| (id(a), id(b));
        let (a, b) = pair("x", "y");
        let xy = K::Subtract { a, b };
        let (a, b) = pair("xy", "zero");
        let by_zero = K::Divide { a, b };
        let (a, b) = pair("left", "z");
        let deep = K::Add { a, b };
        let (a, b) = pair("dim", "black");
        let split = K::Divide { a, b };
        let (a, b) = pair("split", "tint");
        let cut = K::Subtract { a, b };
        let (a, b) = pair("held", "tint");
        let mixed = K::Multiply { a, b };
        let nodes = [
            ("u", K::UvU),
            (
                "zero",
                K::Float {
                    value: 0.0,
                    parameter: None,
                },
            ),
            (
                "tint",
                K::Color {
                    value: [0.2, 0.6, 1.0],
                    parameter: None,
                },
            ),
            (
                "black",
                K::Color {
                    value: [0.0; 3],
                    parameter: None,
                },
            ),
            ("x", K::WorldX),
            ("y", K::WorldY),
            ("z", K::WorldZ),
            ("xy", xy),
            ("by-zero", by_zero),
            (
                "wave",
                K::Sine {
                    value: id("by-zero"),
                },
            ),
            (
                "curve",
                K::Power {
                    value: id("wave"),
                    exponent: 2.0,
                },
            ),
            (
                "band",
                K::Smoothstep {
                    value: id("curve"),
                    edge0: 1.0,
                    edge1: -1.0,
                },
            ),
            (
                "kept",
                K::Clamp {
                    value: id("band"),
                    min: 0.1,
                    max: 0.9,
                },
            ),
            ("left", K::OneMinus { value: id("kept") }),
            ("deep", deep),
            ("dim", K::OneMinus { value: id("tint") }),
            ("split", split),
            ("cut", cut),
            (
                "held",
                K::Clamp {
                    value: id("cut"),
                    min: 0.0,
                    max: 1.0,
                },
            ),
            ("mixed", mixed),
            (
                "out",
                K::Output {
                    color: id("mixed"),
                    emission: None,
                    roughness: id("deep"),
                    metallic: id("u"),
                    opacity: None,
                    vertex_offset: None,
                    coat: None,
                    normal: None,
                },
            ),
        ];
        let graph = rot_scene::MaterialGraph {
            nodes: nodes
                .into_iter()
                .map(|(id, kind)| rot_scene::MaterialNode {
                    id: id.into(),
                    position: [0.0; 2],
                    kind,
                })
                .collect(),
        };
        let mut material = rot_scene::OpaqueMaterial::default();
        material.set_material_graph(graph).unwrap();
        let source = material.surface_shader.clone().unwrap();
        validate_surface_shader(&source).unwrap();
        assert_valid_module(&composed(&source).unwrap());
    }

    #[test]
    fn a_shader_reads_its_own_two_textures_and_reports_what_it_calls() {
        let dissolve = include_str!("../../../examples/content/material-shader/dissolve.wgsl");
        let both = format!(
            "{SIGNATURE} {{ let a = texture_a(uv); return mix(a.rgb, texture_b(uv * 2.0).rgb, 0.5); }}"
        );
        let only_b = format!("{SIGNATURE} {{ return texture_b(uv).rgb * base_texture(uv).rgb; }}");
        let plain = format!("{SIGNATURE} {{ return base; }}");
        for (source, called, uses) in [
            (both.as_str(), vec!["texture_a", "texture_b"], [true, true]),
            (
                only_b.as_str(),
                vec!["base_texture", "texture_b"],
                [false, true],
            ),
            (plain.as_str(), vec![], [false, false]),
            (dissolve, vec!["texture_a"], [true, false]),
        ] {
            assert_eq!(surface_shader_builtins(source).unwrap(), called, "{source}");
            assert_eq!(surface_shader_texture_uses(Some(source)), uses, "{source}");
            let shader = composed(source).unwrap();
            for name in rot_scene::SHADER_TEXTURE_NAMES {
                let emitted = format!("rot_{name}(");
                assert_eq!(
                    shader.matches(&format!("fn {emitted}")).count(),
                    1,
                    "{source}: only the engine defines {name}"
                );
                assert_eq!(
                    shader.matches(&emitted).count() > 1,
                    called.contains(&name),
                    "{source}: {name} is called only when the source calls it"
                );
            }
            assert!(!shader.contains("fn texture_a("), "{source}");
            assert_valid_module(&shader);
        }
        // Each reads its own binding with the surface's gradients.
        let shader = composed(&both).unwrap();
        assert!(shader.contains("textureSampleGrad(terrain_layer1, base_color_sampler, uv"));
        assert!(shader.contains("textureSampleGrad(terrain_layer2, base_color_sampler, uv"));
        // A function in more than one contract is reported once.
        let twice = format!(
            "{SIGNATURE} {{ return texture_a(uv).rgb; }}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return texture_a(uv).rgb; }}"
        );
        assert_eq!(surface_shader_builtins(&twice).unwrap(), ["texture_a"]);
        // A source that fails reads nothing; none reads nothing.
        assert_eq!(surface_shader_texture_uses(Some("fn surface(")), [false; 2]);
        assert_eq!(surface_shader_texture_uses(None), [false; 2]);
        for (source, expected) in [
            (
                format!("{SIGNATURE} {{ return texture_c(uv).rgb; }}"),
                "texture_c",
            ),
            (
                format!("{SIGNATURE} {{ return texture_a(base).rgb; }}"),
                "texture_a",
            ),
            (
                format!("{SIGNATURE} {{ return rot_texture_b(uv).rgb; }}"),
                "rot_texture_b",
            ),
            (
                format!("{SIGNATURE} {{ return base; }}\nfn texture_a(uv: vec2<f32>) -> vec4<f32> {{ return vec4<f32>(0.0); }}"),
                "redefinition",
            ),
            (
                "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, texture_b: f32) -> vec3<f32> { return base; }".to_owned(),
                "texture_b is reserved",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(
                error.to_lowercase().contains(&expected.to_lowercase()),
                "expected {expected:?}: {error}"
            );
        }
    }

    #[test]
    fn every_map_reads_through_the_engine_function_of_its_name() {
        for (name, read) in [
            ("base_texture", "base_texture(uv).rgb"),
            ("roughness_texture", "vec3(roughness_texture(uv).r)"),
            ("metallic_texture", "vec3(metallic_texture(uv * 2.0).r)"),
            ("emissive_texture", "emissive_texture(uv).rgb"),
            ("occlusion_texture", "base * occlusion_texture(uv).r"),
            ("normal_texture", "normal_texture(uv) * 0.5 + vec3(0.5)"),
        ] {
            let source = format!("{SIGNATURE} {{ return {read}; }}");
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            let emitted = format!("rot_{name}(");
            assert_eq!(
                shader.matches(&format!("fn {emitted}")).count(),
                1,
                "{source}: only the engine defines it"
            );
            assert!(
                shader.matches(&emitted).count() >= 2,
                "{source}: the authored function calls it"
            );
            assert!(!shader.contains(&format!("fn {name}(")), "{source}");
            assert_valid_module(&shader);
        }
        // The normal map decodes with the built-in path's own function,
        // which knows the two-channel (BC5) case.
        let shader = composed(&format!("{SIGNATURE} {{ return normal_texture(uv); }}")).unwrap();
        assert!(shader.contains("material_normal_map > 1.5"));
        assert!(shader.contains("material_normal_map = v.pbr_maps.y;"));
        for (source, expected) in [
            (
                format!("{SIGNATURE} {{ return roughness_texture(base).rgb; }}"),
                "roughness_texture",
            ),
            // The decoded normal is a vec3: it has no fourth lane.
            (
                format!("{SIGNATURE} {{ return vec3(normal_texture(uv).w); }}"),
                "error",
            ),
            (
                format!("{SIGNATURE} {{ return base; }}\nfn occlusion_texture(uv: vec2<f32>) -> vec4<f32> {{ return vec4<f32>(1.0); }}"),
                "redefinition",
            ),
            (
                format!("{SIGNATURE} {{ return rot_emissive_texture(uv).rgb; }}"),
                "rot_emissive_texture",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(
                error.to_lowercase().contains(&expected.to_lowercase()),
                "expected {expected:?}: {error}"
            );
        }
    }

    #[test]
    fn named_parameters_follow_world_and_time_and_reach_each_call() {
        let source = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, stripe: vec3<f32>, speed: f32) -> vec3<f32> {
    return mix(base, stripe, step(0.5, fract(uv.x * 4.0 + time * speed)));
}
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, speed: f32, glow: vec4<f32>, offset: vec2<f32>) -> vec3<f32> {
    return glow.rgb * speed + vec3(offset, 0.0);
}";
        let declared = surface_shader_parameters(source).unwrap();
        let named: Vec<_> = declared
            .iter()
            .map(|parameter| (parameter.name.as_str(), parameter.kind))
            .collect();
        assert_eq!(
            named,
            [
                ("stripe", ShaderParameterKind::Vec3),
                ("speed", ShaderParameterKind::Float),
                ("glow", ShaderParameterKind::Vec4),
                ("offset", ShaderParameterKind::Vec2),
            ],
            "in declaration order, a shared name once"
        );
        let shader = composed(source).unwrap();
        assert!(shader.contains(
            "rot_material_surface(albedo, v.uv, v.world_position, lighting.ambient.w, material_parameters[0].xyz, material_parameters[1].x)"
        ));
        assert!(shader.contains(
            "rot_material_emission(emission, v.uv, v.world_position, material_parameters[1].x, material_parameters[2], material_parameters[3].xy)"
        ));
        assert_valid_module(&shader);
        // Without parameters nothing is passed and nothing is declared.
        let plain = format!("{SIGNATURE} {{ return base; }}");
        assert!(surface_shader_parameters(&plain).unwrap().is_empty());
        // (Only the terrain layers' tiling lane is read, as without a shader.)
        assert_eq!(
            composed(&plain)
                .unwrap()
                .matches("material_parameters[")
                .count(),
            surface_shader().matches("material_parameters[").count()
        );
        // Only an argument named time is the seconds of Play.
        let renamed = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, t: f32) -> vec3<f32> { return base * t; }";
        assert_eq!(
            surface_shader_parameters(renamed).unwrap(),
            [ShaderParameter {
                name: "t".into(),
                kind: ShaderParameterKind::Float
            }]
        );
        assert!(composed(renamed)
            .unwrap()
            .contains("v.world_position, material_parameters[0].x)"));
    }

    #[test]
    fn parameters_refuse_clashes_reserved_names_other_types_and_a_fifth() {
        let head = "base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>";
        for (source, expected) in [
            (
                format!("fn surface({head}, speed: f32) -> vec3<f32> {{ return base; }}\nfn emission({head}, speed: vec2<f32>) -> vec3<f32> {{ return base; }}"),
                "surface shader at 2:1: parameter speed is vec2<f32> here and f32 in an earlier function",
            ),
            (
                format!("fn surface({head}, a: f32, b: f32, c: f32, d: f32, e: f32) -> vec3<f32> {{ return base; }}"),
                "surface shader at 1:1: surface shader may declare at most 4 parameters",
            ),
            (
                format!("fn surface({head}, a: f32, b: f32) -> vec3<f32> {{ return base; }}\nfn emission({head}, c: f32, d: vec2<f32>, e: f32) -> vec3<f32> {{ return base; }}"),
                "at most 4 parameters",
            ),
            (
                format!("fn surface({head}, speed: f32, time: f32) -> vec3<f32> {{ return base; }}"),
                "time is reserved and cannot name a parameter",
            ),
            (
                format!("fn surface({head}, base_texture: f32) -> vec3<f32> {{ return base; }}"),
                "base_texture is reserved",
            ),
            (
                format!("fn surface({head}, normal_texture: vec3<f32>) -> vec3<f32> {{ return base; }}"),
                "normal_texture is reserved",
            ),
            (
                format!("fn surface({head}, on: bool) -> vec3<f32> {{ return base; }}"),
                "parameter on must be f32, vec2<f32>, vec3<f32> or vec4<f32>",
            ),
            (
                format!("fn surface({head}, m: mat2x2<f32>) -> vec3<f32> {{ return base; }}"),
                "parameter m must be f32",
            ),
            (
                "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, grain: vec3<i32>) -> f32 { return base; }".to_owned(),
                "parameter grain must be f32",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }
        // Four across functions, one shared, is within the limit.
        validate_surface_shader(&format!(
            "fn surface({head}, a: f32, b: f32) -> vec3<f32> {{ return base * a * b; }}\nfn emission({head}, b: f32, c: vec2<f32>, d: vec4<f32>) -> vec3<f32> {{ return d.rgb * b + vec3(c, 0.0); }}"
        ))
        .unwrap();
    }

    #[test]
    fn parameter_values_fill_the_declared_lanes_by_bit_pattern() {
        let source: Arc<str> = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, stripe: vec3<f32>, speed: f32) -> vec3<f32> { return stripe * speed; }".into();
        let material = rot_scene::OpaqueMaterial {
            surface_shader: Some(Arc::clone(&source)),
            shader_parameters: BTreeMap::from([
                ("speed".into(), [2.0, 9.0, 9.0, 9.0]),
                ("stripe".into(), [1.0, 0.5, 0.25, 7.0]),
                ("unused".into(), [5.0; 4]),
            ]),
            ..Default::default()
        };
        let mut expected = [0_u32; 16];
        for (lane, value) in [(0, 1.0_f32), (1, 0.5), (2, 0.25), (4, 2.0)] {
            expected[lane] = value.to_bits();
        }
        assert_eq!(
            parameter_bits(&material),
            expected,
            "lanes past a type's own are zero"
        );
        // A declared name without a value reads 0.
        let partial = rot_scene::OpaqueMaterial {
            shader_parameters: BTreeMap::from([("speed".into(), [2.0, 0.0, 0.0, 0.0])]),
            ..material.clone()
        };
        let mut speed_only = [0_u32; 16];
        speed_only[4] = 2.0_f32.to_bits();
        assert_eq!(parameter_bits(&partial), speed_only);
        // No values, no shader, or a failing shader: the shared empty block.
        for empty in [
            rot_scene::OpaqueMaterial {
                shader_parameters: BTreeMap::new(),
                ..material.clone()
            },
            rot_scene::OpaqueMaterial {
                surface_shader: None,
                ..material.clone()
            },
            rot_scene::OpaqueMaterial {
                surface_shader: Some("fn surface(".into()),
                ..material.clone()
            },
        ] {
            assert_eq!(parameter_bits(&empty), [0; 16]);
        }
    }

    #[test]
    fn published_graph_packs_four_scalar_parameters_in_the_emitted_order() {
        let [mut material, _] = crate::material_shader_probe::belt_materials();
        // The belt's scrolling nodes are in its function; expanded, they
        // are plain nodes under the Function node's ID.
        let authored = material.material_graph.as_ref().unwrap().authored();
        let mut graph = authored.expanded().unwrap().graph;
        for (id, name, value) in [
            ("phase.uv", "tail", 0.25),
            ("phase.bands", "bands", 4.0),
            ("edge", "edge", 0.5),
        ] {
            graph
                .nodes
                .iter_mut()
                .find(|node| node.id == id)
                .unwrap()
                .kind = rot_scene::MaterialNodeKind::Float {
                value,
                parameter: Some(name.into()),
            };
        }
        material.set_material_graph(graph).unwrap();
        material
            .shader_parameters
            .insert("speed".into(), [-2.0, 9.0, 9.0, 9.0]);
        material.shader_parameters.insert("unused".into(), [7.0; 4]);
        let mut expected = [0; 16];
        for (lane, value) in expected
            .iter_mut()
            .step_by(4)
            .zip([4.0_f32, 0.5, -2.0, 0.25])
        {
            *lane = value.to_bits();
        }
        assert_eq!(parameter_bits(&material), expected);
        let mut raw = material.clone();
        raw.set_surface_shader(raw.surface_shader.clone()).unwrap();
        assert_eq!(parameter_bits(&raw), expected);
        material.shader_parameters.remove("edge");
        assert_eq!(
            parameter_bits(&material),
            expected,
            "missing overrides use the graph default"
        );
    }

    #[test]
    fn a_graph_driving_every_output_calls_each_hook_with_the_same_lanes() {
        let [mut material, _] = crate::material_shader_probe::belt_materials();
        let mut graph = material.material_graph.as_ref().unwrap().authored().clone();
        let id = |id: &str| Some(id.to_owned());
        graph.nodes.push(rot_scene::MaterialNode {
            id: "fade".into(),
            position: [0.0; 2],
            kind: rot_scene::MaterialNodeKind::Float {
                value: 0.5,
                parameter: Some("fade".into()),
            },
        });
        let output = graph
            .nodes
            .iter_mut()
            .find(|node| matches!(node.kind, rot_scene::MaterialNodeKind::Output { .. }))
            .unwrap();
        let color = output
            .kind
            .input(rot_scene::MaterialPort::Color)
            .map(str::to_owned);
        output.kind = rot_scene::MaterialNodeKind::Output {
            emission: color.clone(),
            color,
            roughness: id("fade"),
            metallic: id("fade"),
            opacity: id("fade"),
            vertex_offset: None,
            coat: None,
            normal: None,
        };
        material.set_material_graph(graph).unwrap();
        let source = material.surface_shader.clone().unwrap();
        let shader = composed(&source).unwrap();
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        // `fade` sorts before `speed`, so it takes lane 0 in every call.
        let lanes = "lighting.ambient.w, material_parameters[0].x, material_parameters[1].x)";
        for call in [
            "albedo = clamp(rot_material_surface(albedo, v.uv, v.world_position, ",
            "emission = clamp(rot_material_emission(emission, v.uv, v.world_position, ",
            "response.y = clamp(rot_material_roughness(response.y, v.uv, v.world_position, ",
            "metallic = clamp(rot_material_metallic(metallic, v.uv, v.world_position, ",
            "out_alpha = clamp(rot_material_alpha(out_alpha, v.uv, v.world_position, ",
        ] {
            assert!(
                shader.contains(&format!("{call}{lanes}")),
                "{call}\n{shader}"
            );
        }
        assert!(!shader.contains("rot_material_normal("));
        let mut expected = [0; 16];
        expected[0] = 0.5_f32.to_bits();
        expected[4] = 1.0_f32.to_bits();
        assert_eq!(parameter_bits(&material), expected);
    }

    #[test]
    fn scene_depth_is_reported_and_called_by_its_engine_name() {
        let deep = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { let d = scene_depth(world); return base * clamp(d, 0.0, 1.0); }";
        validate_surface_shader(deep).unwrap();
        assert_eq!(surface_shader_builtins(deep).unwrap(), [SCENE_DEPTH]);
        assert!(surface_shader_reads_depth(deep));
        let shader = composed(deep).unwrap();
        assert_eq!(
            shader.matches("rot_scene_depth(").count(),
            2,
            "the engine's definition and the authored call"
        );
        assert_eq!(shader.matches("fn rot_scene_depth(").count(), 1);
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        let plain = format!("{SIGNATURE} {{ return base; }}");
        assert!(!surface_shader_reads_depth(&plain));
        assert!(!surface_shader_reads_depth("not wgsl"));
        // Its argument is a world position, and it returns one number.
        for refused in [
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * scene_depth(uv); }",
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return scene_depth(world); }",
        ] {
            assert!(validate_surface_shader(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn alpha_is_called_only_for_blend_and_kept_within_zero_and_one() {
        let fade = "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * scene_depth(world); }";
        validate_surface_shader(fade).unwrap();
        let shader = composed(fade).unwrap();
        let call =
            "out_alpha = clamp(rot_material_alpha(out_alpha, v.uv, v.world_position), 0.0, 1.0);";
        assert!(shader.contains(call), "{shader}");
        // The call sits inside the Blend-only branch.
        let branch = shader.find("if v.pbr_maps.w < -1.5 {").unwrap();
        let at = shader.find(call).unwrap();
        assert!(at > branch && !shader[branch..at].contains('}'));
        assert!(!shader.contains(ALPHA_HOOK));
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        // Time and parameters follow, as for the other functions.
        let timed = "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, edge: f32) -> f32 { return base * fract(time) * edge; }";
        let shader = composed(timed).unwrap();
        assert!(shader.contains(
            "rot_material_alpha(out_alpha, v.uv, v.world_position, lighting.ambient.w, material_parameters[0].x)"
        ));
        // Without one the shader leaves alpha alone.
        let plain = composed(&format!("{SIGNATURE} {{ return base; }}")).unwrap();
        assert!(!plain.contains("rot_material_alpha"));
        for refused in [
            "fn alpha(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> f32 { return 1.0; }",
            "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3(base); }",
        ] {
            let error = validate_surface_shader(refused).unwrap_err();
            assert!(error.contains("fn alpha(base: f32"), "{error}");
        }
    }

    #[test]
    fn the_screen_colour_shader_refuses_scene_depth_and_alpha() {
        let depth = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb * scene_depth(vec3<f32>(uv, 0.0)); }";
        assert!(crate::validate_screen_color(depth).is_err());
        let alpha = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb; }\nfn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base; }";
        assert!(crate::validate_screen_color(alpha).is_err());
        // The same functions pass the surface contract.
        validate_surface_shader(
            "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * scene_depth(world); }",
        )
        .unwrap();
    }
}
