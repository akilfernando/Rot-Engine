//! A water surface: a grid whose vertices rise and fall with its waves,
//! with ripples, colour and glint in its shading. The waves are three
//! directional sines built from one length, speed and direction;
//! [`Water::height_at`] evaluates the same waves for buoyancy and for
//! scripts that float objects on them.
use crate::component_scene::{Component, ComponentInstance};
use crate::{AlphaMode, MaterialResponse, OpaqueMaterial, SceneError};
use glam::{DMat4, DVec3};
use rot_assets::{Mesh, Vertex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

/// Draws a water surface over the object's XZ plane, centred on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Water {
    /// Width along X and depth along Z in scene units, before the object's scale.
    pub size: [f32; 2],
    /// The colour of shallow water, linear RGB.
    pub color: [f32; 3],
    /// The colour where the ground is far below, which troughs lean
    /// toward, linear RGB.
    pub deep_color: [f32; 3],
    /// Metres of depth at which the colour reaches Deep Color.
    pub clarity: f32,
    /// Metres of depth over which the edge fades in at the shore; 0 is a
    /// hard edge.
    pub shore_fade: f32,
    /// 0 is invisible, 1 hides what is below.
    pub opacity: f32,
    /// 1 is a mirror-like surface with a small, sharp sun glint.
    pub smoothness: f32,
    /// How far the waves rise and fall from the surface, in scene units.
    pub wave_height: f32,
    /// Crest to crest of the longest wave, in scene units.
    pub wave_length: f32,
    /// How fast the longest wave travels, in scene units per second.
    pub wave_speed: f32,
    /// Which way the waves travel, in degrees: 0 is +X, 90 is +Z.
    pub direction: f32,
    /// How strongly the water lifts Dynamic bodies whose centre is over
    /// it: 1 floats any body half submerged, below 0.5 a body sinks, 0
    /// leaves bodies alone.
    #[serde(skip_serializing_if = "is_zero")]
    pub buoyancy: f32,
    /// How quickly a body in the water loses speed and spin, per second
    /// at full submersion.
    #[serde(skip_serializing_if = "is_default_drag")]
    pub drag: f32,
    /// Metres of depth the foam line covers where the water meets the
    /// ground and anything standing in it; 0 is none.
    #[serde(skip_serializing_if = "is_zero")]
    pub foam: f32,
    /// The colour of the shore foam and the whitecaps, linear RGB.
    #[serde(skip_serializing_if = "is_white")]
    pub foam_color: [f32; 3],
    /// The top fraction of the waves' rise that foams, 0 to 1; 0 is none.
    #[serde(skip_serializing_if = "is_zero")]
    pub whitecaps: f32,
    /// Metres of water below the surface, before the object's scale. A
    /// point lower than this is not under water.
    #[serde(skip_serializing_if = "is_default_depth")]
    pub depth: f32,
    /// A camera under the surface sees through the water: fog of the
    /// colour below, a waterline, and the surface from beneath.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underwater: bool,
    /// What the view fades to under water, linear RGB.
    #[serde(skip_serializing_if = "is_default_underwater_color")]
    pub underwater_color: [f32; 3],
    /// Metres of water through which 5% of the view is left.
    #[serde(skip_serializing_if = "is_default_visibility")]
    pub underwater_visibility: f32,
    /// How much the view bends and wavers under water, 0 to 1.
    #[serde(skip_serializing_if = "is_default_distortion")]
    pub underwater_distortion: f32,
}

fn is_default_depth(value: &f32) -> bool {
    *value == Water::DEFAULT_DEPTH
}

fn is_default_underwater_color(value: &[f32; 3]) -> bool {
    *value == Water::DEFAULT_UNDERWATER_COLOR
}

fn is_default_visibility(value: &f32) -> bool {
    *value == Water::DEFAULT_VISIBILITY
}

fn is_default_distortion(value: &f32) -> bool {
    *value == Water::DEFAULT_DISTORTION
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_white(value: &[f32; 3]) -> bool {
    *value == [1.0; 3]
}

fn is_default_drag(value: &f32) -> bool {
    *value == Water::DEFAULT_DRAG
}

impl Default for Water {
    fn default() -> Self {
        Self {
            size: [20.0, 20.0],
            color: [0.06, 0.30, 0.36],
            deep_color: [0.01, 0.06, 0.12],
            clarity: 2.0,
            shore_fade: 0.3,
            opacity: 0.8,
            smoothness: 0.9,
            wave_height: 0.15,
            wave_length: 4.0,
            wave_speed: 1.0,
            direction: 0.0,
            buoyancy: 0.0,
            drag: Self::DEFAULT_DRAG,
            foam: 0.0,
            foam_color: [1.0; 3],
            whitecaps: 0.0,
            depth: Self::DEFAULT_DEPTH,
            underwater: false,
            underwater_color: Self::DEFAULT_UNDERWATER_COLOR,
            underwater_visibility: Self::DEFAULT_VISIBILITY,
            underwater_distortion: Self::DEFAULT_DISTORTION,
        }
    }
}

/// One of the three waves, relative to the authored length, height,
/// speed and direction. The WGSL source below spells the same numbers.
pub(crate) struct Wave {
    /// Radians added to the direction.
    turn: f32,
    /// Fraction of the wave length.
    pub(crate) length: f32,
    /// Fraction of the wave height. The three sum to 1, so the surface
    /// stays within the wave height of its rest level.
    pub(crate) height: f32,
    /// Fraction of the wave speed. Shorter waves travel slower, as on
    /// deep water, where speed goes with the square root of the length.
    speed: f32,
    /// Radians, so the crests do not all line up at the origin.
    phase: f32,
}

pub(crate) const WAVES: [Wave; 3] = [
    Wave {
        turn: 0.0,
        length: 1.0,
        height: 0.5,
        speed: 1.0,
        phase: 0.0,
    },
    Wave {
        turn: 0.6,
        length: 0.61,
        height: 0.3,
        speed: 0.78,
        phase: 1.3,
    },
    Wave {
        turn: -0.9,
        length: 0.37,
        height: 0.2,
        speed: 0.61,
        phase: 4.1,
    },
];

/// The shortest wave length the shader divides by.
pub(crate) const MIN_WAVE_LENGTH: f32 = 0.001;

/// The engine's own material shader for every water surface. Values come
/// from four parameters: `deep`, the deep colour; `waves`: height,
/// length, speed and direction in radians; `shore`: clarity, shore fade
/// and foam in metres, then whitecaps; and `foam`, the foam colour. It is
/// checked by the same rules as a creator's shader, in `rot-render`'s
/// water tests. With foam and whitecaps 0 each function returns what it
/// did before foam, bit for bit. `vertex_offset` lifts each vertex by the
/// same waves; at Wave Height 0 it lifts nothing.
pub const WATER_SHADER: &str = "// Rot Engine water: three directional sine waves from one length, speed and direction.
// waves: x height, y length, z speed, w direction in radians.
// shore: x metres of depth to reach the deep colour, y metres the edge takes to fade in,
// z metres of depth the shore foam covers, w the top fraction of the waves' rise that foams.
// The colour goes from the base to the deep colour with the depth below; troughs lean deeper.
// Foam takes the foam colour, is rough and opaque. A lace pattern from the wave phases
// moves the edge of the shore band and breaks up the whitecaps.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, deep: vec3<f32>, waves: vec4<f32>, shore: vec4<f32>, foam: vec3<f32>) -> vec3<f32> {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    let height = dot(waves.x * vec3<f32>(0.5, 0.3, 0.2), sin(phase));
    let trough = clamp(0.5 - 0.5 * height / max(waves.x, 0.0001), 0.0, 1.0);
    let below = scene_depth(world);
    let depth = clamp(below / max(shore.x, 0.05), 0.0, 1.0);
    let water = mix(base, deep, depth * mix(0.7, 1.0, trough));
    let lace = 0.5 + 0.25 * (sin(phase.x * 5.0 + phase.y * 3.0) + sin(phase.z * 4.0 - phase.x * 2.0));
    let reach = shore.z * mix(0.5, 1.0, lace);
    let band = select(0.0, 1.0 - smoothstep(0.35 * reach, reach, below), shore.z > 0.0);
    let cap = select(0.0, smoothstep(1.0 - shore.w, 1.0 - 0.4 * shore.w, 1.0 - trough) * mix(0.5, 1.0, lace), min(shore.w, waves.x) > 0.0);
    let white = max(band, cap);
    return select(water, mix(water, foam, white), white > 0.0);
}
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, waves: vec4<f32>, shore: vec4<f32>) -> f32 {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    let height = dot(waves.x * vec3<f32>(0.5, 0.3, 0.2), sin(phase));
    let trough = clamp(0.5 - 0.5 * height / max(waves.x, 0.0001), 0.0, 1.0);
    let below = scene_depth(world);
    let edge = clamp(below / max(shore.y, 0.0001), 0.0, 1.0);
    let faded = base * edge * edge * (3.0 - 2.0 * edge);
    let lace = 0.5 + 0.25 * (sin(phase.x * 5.0 + phase.y * 3.0) + sin(phase.z * 4.0 - phase.x * 2.0));
    let reach = shore.z * mix(0.5, 1.0, lace);
    let band = select(0.0, 1.0 - smoothstep(0.35 * reach, reach, below), shore.z > 0.0);
    let cap = select(0.0, smoothstep(1.0 - shore.w, 1.0 - 0.4 * shore.w, 1.0 - trough) * mix(0.5, 1.0, lace), min(shore.w, waves.x) > 0.0);
    let white = max(band, cap);
    return select(faded, mix(faded, 1.0, white), white > 0.0);
}
fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, waves: vec4<f32>, shore: vec4<f32>) -> f32 {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    let height = dot(waves.x * vec3<f32>(0.5, 0.3, 0.2), sin(phase));
    let trough = clamp(0.5 - 0.5 * height / max(waves.x, 0.0001), 0.0, 1.0);
    let below = scene_depth(world);
    let lace = 0.5 + 0.25 * (sin(phase.x * 5.0 + phase.y * 3.0) + sin(phase.z * 4.0 - phase.x * 2.0));
    let reach = shore.z * mix(0.5, 1.0, lace);
    let band = select(0.0, 1.0 - smoothstep(0.35 * reach, reach, below), shore.z > 0.0);
    let cap = select(0.0, smoothstep(1.0 - shore.w, 1.0 - 0.4 * shore.w, 1.0 - trough) * mix(0.5, 1.0, lace), min(shore.w, waves.x) > 0.0);
    let white = max(band, cap);
    return select(base, mix(base, 1.0, white), white > 0.0);
}
fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, waves: vec4<f32>) -> vec3<f32> {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    let slope = waves.x * vec3<f32>(0.5, 0.3, 0.2) * k * cos(phase);
    let rise = d0 * slope.x + d1 * slope.y + d2 * slope.z;
    return base - vec3<f32>(rise.x, 0.0, rise.y);
}
fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, waves: vec4<f32>) -> vec3<f32> {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    return vec3<f32>(0.0, dot(waves.x * vec3<f32>(0.5, 0.3, 0.2), sin(phase)), 0.0);
}
";

/// One shared source, so every water surface compiles one shader.
static SHADER: LazyLock<Arc<str>> = LazyLock::new(|| Arc::from(WATER_SHADER));

/// [`WATER_SHADER`] for a Water with Underwater on, whose surface shows from
/// both sides. From above it is the same. From below there is no ground to
/// see: it is clear overhead, takes the shallow colour toward the horizon,
/// and its ripples lean the other way with the turned normal.
static TWO_SIDED_SHADER: LazyLock<Arc<str>> = LazyLock::new(|| {
    let mut source = WATER_SHADER.to_owned();
    for (from, to) in [
        (
            "    return select(water, mix(water, foam, white), white > 0.0);",
            "    let seen = select(water, base, view_direction(world).y < 0.0);
    return select(seen, mix(seen, foam, white), white > 0.0);",
        ),
        (
            "    let faded = base * edge * edge * (3.0 - 2.0 * edge);",
            "    let toward = view_direction(world).y;
    let clear = select(1.0, 1.0 - 0.85 * smoothstep(0.35, 0.8, -toward), toward < 0.0);
    let faded = base * clear * edge * edge * (3.0 - 2.0 * edge);",
        ),
        (
            "    return base - vec3<f32>(rise.x, 0.0, rise.y);",
            "    return base - select(1.0, -1.0, base.y < 0.0) * vec3<f32>(rise.x, 0.0, rise.y);",
        ),
    ] {
        assert_eq!(source.matches(from).count(), 1, "{from}");
        source = source.replace(from, to);
    }
    Arc::from(source)
});

/// Whether `source` is the engine's water, for either side.
pub fn is_water_shader(source: &str) -> bool {
    source == WATER_SHADER || source == &**TWO_SIDED_SHADER
}

/// The three waves as [`Water::height_at`] adds them up at one moment, a
/// column for each wave: the sum of `height * sin(x * by_x + z * by_z + phase)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveSum {
    pub height: [f32; 3],
    pub by_x: [f32; 3],
    pub by_z: [f32; 3],
    pub phase: [f32; 3],
}

/// Grid cells across the shortest of the three waves, along each side.
const CELLS_PER_WAVE: f32 = 4.0;

/// Surface grids by their cell counts, shared by every water of that grid.
static GRIDS: Mutex<Vec<([u32; 2], Arc<Mesh>)>> = Mutex::new(Vec::new());
/// Grids kept at most; the oldest goes first.
const KEPT_GRIDS: usize = 16;

/// The built-in Plane's square, 10 by 10 in XZ, cut into `cells`, with the
/// Plane's normal, UVs and winding.
fn grid(cells: [u32; 2]) -> Mesh {
    let [across, down] = cells;
    let mut vertices = Vec::with_capacity(((across + 1) * (down + 1)) as usize);
    let mut texcoords = Vec::with_capacity(vertices.capacity());
    for row in 0..=down {
        // The Plane's v runs from 0 at z 5 to 1 at z -5.
        let v = row as f32 / down as f32;
        for column in 0..=across {
            let u = column as f32 / across as f32;
            vertices.push(Vertex {
                position: [u * 10.0 - 5.0, 0.0, 5.0 - v * 10.0],
                normal: [0.0, 1.0, 0.0],
            });
            texcoords.push([u, v]);
        }
    }
    let mut indices = Vec::with_capacity((across * down * 6) as usize);
    for row in 0..down {
        for column in 0..across {
            // As the Plane: its (-5, 5), (5, 5), (5, -5), (-5, -5) corners.
            let first = row * (across + 1) + column;
            let (a, b) = (first, first + 1);
            let (c, d) = (b + across + 1, first + across + 1);
            indices.extend([a, b, c, a, c, d]);
        }
    }
    let tangents = rot_assets::compute_mesh_tangents(&vertices, &indices, &texcoords);
    Mesh {
        vertices,
        indices,
        texcoords: Some(texcoords),
        tangents: Some(tangents),
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    }
}

impl Water {
    /// Largest side of a water surface, in scene units.
    pub const MAX_SIZE: f32 = 100_000.0;
    pub const MAX_WAVE_HEIGHT: f32 = 100.0;
    pub const MIN_WAVE_LENGTH: f32 = 0.1;
    pub const MAX_WAVE_LENGTH: f32 = 10_000.0;
    pub const MAX_WAVE_SPEED: f32 = 1_000.0;
    pub const MAX_DIRECTION: f32 = 360.0;
    pub const MIN_CLARITY: f32 = 0.05;
    pub const MAX_CLARITY: f32 = 100.0;
    pub const MAX_SHORE_FADE: f32 = 10.0;
    pub const MAX_BUOYANCY: f32 = 10.0;
    pub const MAX_DRAG: f32 = 20.0;
    pub const DEFAULT_DRAG: f32 = 1.0;
    pub const MAX_FOAM: f32 = 10.0;
    pub const MIN_DEPTH: f32 = 0.01;
    pub const MAX_DEPTH: f32 = 100_000.0;
    pub const DEFAULT_DEPTH: f32 = 10.0;
    pub const DEFAULT_UNDERWATER_COLOR: [f32; 3] = [0.02, 0.17, 0.22];
    pub const MIN_VISIBILITY: f32 = 0.1;
    pub const MAX_VISIBILITY: f32 = 10_000.0;
    pub const DEFAULT_VISIBILITY: f32 = 15.0;
    pub const DEFAULT_DISTORTION: f32 = 0.3;
    /// Most grid cells along each side of a moving surface: 128 by 128
    /// cells, 32,768 triangles, whatever the size.
    pub const MAX_GRID_CELLS: u32 = 128;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| SceneError::Invalid(format!("Water {id} has invalid {field}."));
        let unit = |value: &f32| (0.0..=1.0).contains(value);
        if !self
            .size
            .iter()
            .all(|side| *side > 0.0 && *side <= Self::MAX_SIZE)
        {
            return Err(invalid("size"));
        }
        if !self.color.iter().all(unit) {
            return Err(invalid("color"));
        }
        if !self.deep_color.iter().all(unit) {
            return Err(invalid("deep_color"));
        }
        if !(Self::MIN_CLARITY..=Self::MAX_CLARITY).contains(&self.clarity) {
            return Err(invalid("clarity"));
        }
        if !(0.0..=Self::MAX_SHORE_FADE).contains(&self.shore_fade) {
            return Err(invalid("shore_fade"));
        }
        if !unit(&self.opacity) {
            return Err(invalid("opacity"));
        }
        if !unit(&self.smoothness) {
            return Err(invalid("smoothness"));
        }
        if !(0.0..=Self::MAX_WAVE_HEIGHT).contains(&self.wave_height) {
            return Err(invalid("wave_height"));
        }
        if !(Self::MIN_WAVE_LENGTH..=Self::MAX_WAVE_LENGTH).contains(&self.wave_length) {
            return Err(invalid("wave_length"));
        }
        if !(0.0..=Self::MAX_WAVE_SPEED).contains(&self.wave_speed) {
            return Err(invalid("wave_speed"));
        }
        if !(-Self::MAX_DIRECTION..=Self::MAX_DIRECTION).contains(&self.direction) {
            return Err(invalid("direction"));
        }
        if !(0.0..=Self::MAX_BUOYANCY).contains(&self.buoyancy) {
            return Err(invalid("buoyancy"));
        }
        if !(0.0..=Self::MAX_DRAG).contains(&self.drag) {
            return Err(invalid("drag"));
        }
        if !(0.0..=Self::MAX_FOAM).contains(&self.foam) {
            return Err(invalid("foam"));
        }
        if !self.foam_color.iter().all(unit) {
            return Err(invalid("foam_color"));
        }
        if !unit(&self.whitecaps) {
            return Err(invalid("whitecaps"));
        }
        if !(Self::MIN_DEPTH..=Self::MAX_DEPTH).contains(&self.depth) {
            return Err(invalid("depth"));
        }
        if !self.underwater_color.iter().all(unit) {
            return Err(invalid("underwater_color"));
        }
        if !(Self::MIN_VISIBILITY..=Self::MAX_VISIBILITY).contains(&self.underwater_visibility) {
            return Err(invalid("underwater_visibility"));
        }
        if !unit(&self.underwater_distortion) {
            return Err(invalid("underwater_distortion"));
        }
        Ok(())
    }

    /// The ID its material takes in a draw plan.
    pub fn material_id(component_id: &str) -> String {
        format!("water.{component_id}")
    }

    /// The `waves` parameter: height, length, speed, direction in radians.
    pub fn wave_parameter(&self) -> [f32; 4] {
        [
            self.wave_height,
            self.wave_length,
            self.wave_speed,
            self.direction.to_radians(),
        ]
    }

    /// Lit and blended, smooth, with the shared water shader. Every value
    /// travels as a parameter, so changing one does not recompile.
    pub fn material(&self) -> OpaqueMaterial {
        let [r, g, b] = self.deep_color;
        let [foam_r, foam_g, foam_b] = self.foam_color;
        OpaqueMaterial {
            tint: self.color,
            opacity: self.opacity,
            alpha_mode: AlphaMode::Blend,
            response: MaterialResponse::Dielectric {
                roughness: (1.0 - self.smoothness).clamp(0.08, 1.0),
            },
            surface_shader: Some(Arc::clone(if self.underwater {
                &TWO_SIDED_SHADER
            } else {
                &SHADER
            })),
            double_sided: self.underwater,
            material_graph: None,
            shader_parameters: BTreeMap::from([
                ("deep".to_owned(), [r, g, b, 0.0]),
                ("waves".to_owned(), self.wave_parameter()),
                (
                    "shore".to_owned(),
                    [self.clarity, self.shore_fade, self.foam, self.whitecaps],
                ),
                ("foam".to_owned(), [foam_r, foam_g, foam_b, 0.0]),
            ]),
            ..OpaqueMaterial::default()
        }
    }

    /// Takes the built-in Plane, 10 by 10 in XZ, to this surface's size.
    pub fn plane_matrix(&self) -> DMat4 {
        let [width, depth] = self.size.map(|side| f64::from(side) / 10.0);
        DMat4::from_scale(DVec3::new(width, 1.0, depth))
    }

    /// Grid cells along X and Z for a surface whose waves move it: four
    /// across the shortest wave, at most [`Self::MAX_GRID_CELLS`] a side.
    /// `None` at Wave Height 0, which draws the built-in Plane.
    pub fn grid_cells(&self) -> Option<[u32; 2]> {
        if self.wave_height <= 0.0 {
            return None;
        }
        let shortest = self.wave_length * WAVES[2].length;
        let cell = (shortest / CELLS_PER_WAVE).max(f32::MIN_POSITIVE);
        Some(
            self.size
                .map(|side| ((side / cell).ceil() as u32).clamp(1, Self::MAX_GRID_CELLS)),
        )
    }

    /// The grid this surface draws on, in the built-in Plane's 10 by 10
    /// square, taken to its size by [`Self::plane_matrix`]; `None` at Wave
    /// Height 0, which draws the Plane itself.
    pub fn surface_mesh(&self) -> Option<Arc<Mesh>> {
        let cells = self.grid_cells()?;
        let mut grids = GRIDS.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some((_, mesh)) = grids.iter().find(|(kept, _)| *kept == cells) {
            return Some(Arc::clone(mesh));
        }
        let mesh = Arc::new(grid(cells));
        if grids.len() >= KEPT_GRIDS {
            grids.remove(0);
        }
        grids.push((cells, Arc::clone(&mesh)));
        Some(mesh)
    }

    /// How far the waves lift the surface above its rest level at world
    /// `x`, `z` after `time` seconds of Play: within `±wave_height`. The
    /// shader draws the same waves.
    pub fn height_at(&self, x: f32, z: f32, time: f32) -> f32 {
        let [height, length, speed, direction] = self.wave_parameter();
        let mut sum = 0.0;
        for wave in &WAVES {
            let (sin, cos) = (direction + wave.turn).sin_cos();
            let k = std::f32::consts::TAU / (length * wave.length).max(MIN_WAVE_LENGTH);
            let along = cos * x + sin * z;
            let phase = k * (along - speed * wave.speed * time) + wave.phase;
            sum += height * wave.height * phase.sin();
        }
        sum
    }

    /// The waves of [`Self::height_at`] at `time`, for a shader to add up.
    pub fn wave_sum(&self, time: f32) -> WaveSum {
        let [height, length, speed, direction] = self.wave_parameter();
        let k = WAVES
            .each_ref()
            .map(|wave| std::f32::consts::TAU / (length * wave.length).max(MIN_WAVE_LENGTH));
        let turn = WAVES
            .each_ref()
            .map(|wave| (direction + wave.turn).sin_cos());
        WaveSum {
            height: WAVES.each_ref().map(|wave| height * wave.height),
            by_x: std::array::from_fn(|i| k[i] * turn[i].1),
            by_z: std::array::from_fn(|i| k[i] * turn[i].0),
            // One turn is enough of it, and keeps its digits.
            phase: std::array::from_fn(|i| {
                (WAVES[i].phase - k[i] * speed * WAVES[i].speed * time) % std::f32::consts::TAU
            }),
        }
    }
}

/// One Water per object, and not beside a Mesh Renderer or a Sprite
/// Renderer, which would draw in the same place.
pub(crate) fn validate_water(
    object_id: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut count = 0;
    for component in components {
        if let Component::Water(water) = &component.kind {
            water.validate(&component.id)?;
            count += 1;
        }
    }
    if count == 0 {
        return Ok(());
    }
    if count > 1 {
        return Err(SceneError::Invalid(format!(
            "object {object_id} cannot have more than one Water component"
        )));
    }
    if components.iter().any(|component| {
        matches!(
            component.kind,
            Component::MeshRenderer { .. } | Component::SpriteRenderer(_)
        )
    }) {
        return Err(SceneError::Invalid(format!(
            "object {object_id} cannot combine Water with a Mesh Renderer or Sprite Renderer"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_round_trips_and_is_bounded() {
        let water = Water {
            size: [8.0, 30.0],
            color: [0.1, 0.4, 0.5],
            deep_color: [0.0, 0.1, 0.2],
            clarity: 4.5,
            shore_fade: 0.0,
            opacity: 0.6,
            smoothness: 0.7,
            wave_height: 0.3,
            wave_length: 6.0,
            wave_speed: 2.0,
            direction: 45.0,
            buoyancy: 1.5,
            drag: 3.0,
            foam: 0.25,
            foam_color: [0.9, 0.95, 0.5],
            whitecaps: 0.5,
            depth: 4.0,
            underwater: true,
            underwater_color: [0.1, 0.2, 0.25],
            underwater_visibility: 7.0,
            underwater_distortion: 0.75,
        };
        water.validate("w").unwrap();
        let wire = serde_json::to_value(&water).unwrap();
        assert_eq!(wire["clarity"], 4.5);
        assert_eq!(wire["shore_fade"], 0.0);
        assert_eq!(
            (wire["buoyancy"].clone(), wire["drag"].clone()),
            (1.5.into(), 3.0.into())
        );
        assert_eq!(
            (wire["foam"].clone(), wire["whitecaps"].clone()),
            (0.25.into(), 0.5.into())
        );
        assert_eq!(wire["foam_color"][2].as_f64().unwrap() as f32, 0.5);
        assert_eq!(serde_json::from_value::<Water>(wire).unwrap(), water);
        // At their defaults these are left out, so a scene saved before
        // buoyancy, foam or Underwater re-saves to the same bytes.
        let plain = serde_json::to_value(Water::default()).unwrap();
        for field in [
            "buoyancy",
            "drag",
            "foam",
            "foam_color",
            "whitecaps",
            "depth",
            "underwater",
            "underwater_color",
            "underwater_visibility",
            "underwater_distortion",
        ] {
            assert!(plain.get(field).is_none(), "{field}");
        }
        let saved = r#"{"size":[14.0,14.0],"color":[0.1,0.2,0.3],"deep_color":[0.0,0.1,0.2],"clarity":2.0,"shore_fade":0.3,"opacity":0.5,"smoothness":0.9,"wave_height":0.15,"wave_length":4.0,"wave_speed":1.0,"direction":0.0,"buoyancy":1.0}"#;
        let reread: Water = serde_json::from_str(saved).unwrap();
        assert_eq!(
            (reread.foam, reread.foam_color, reread.whitecaps),
            (0.0, [1.0; 3], 0.0)
        );
        assert_eq!(serde_json::to_string(&reread).unwrap(), saved, "same bytes");
        let empty: Water = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Water::default());
        assert_eq!((empty.clarity, empty.shore_fade), (2.0, 0.3));
        empty.validate("w").unwrap();
        // A water saved before depth and shore loads with their defaults.
        let older: Water =
            serde_json::from_str(r#"{"size":[6,6],"color":[0.1,0.2,0.3],"opacity":0.5}"#).unwrap();
        assert_eq!((older.clarity, older.shore_fade), (2.0, 0.3));
        assert!(serde_json::from_str::<Water>(r#"{"spray":1}"#).is_err());
        let reject = |field: &str, change: fn(&mut Water)| {
            let mut water = Water::default();
            change(&mut water);
            let error = water.validate("pond-water").unwrap_err().to_string();
            assert!(
                error.contains(&format!("pond-water has invalid {field}.")),
                "{field}: {error}"
            );
        };
        reject("size", |w| w.size = [0.0, 1.0]);
        reject("size", |w| w.size = [1.0, 100_001.0]);
        reject("size", |w| w.size = [f32::NAN, 1.0]);
        reject("color", |w| w.color[1] = 1.5);
        reject("deep_color", |w| w.deep_color[2] = -0.1);
        reject("clarity", |w| w.clarity = 0.01);
        reject("clarity", |w| w.clarity = 101.0);
        reject("shore_fade", |w| w.shore_fade = -0.1);
        reject("shore_fade", |w| w.shore_fade = f32::NAN);
        reject("shore_fade", |w| w.shore_fade = 11.0);
        reject("opacity", |w| w.opacity = f32::NAN);
        reject("smoothness", |w| w.smoothness = 2.0);
        reject("wave_height", |w| w.wave_height = -0.1);
        reject("wave_length", |w| w.wave_length = 0.0);
        reject("wave_speed", |w| w.wave_speed = f32::INFINITY);
        reject("direction", |w| w.direction = 400.0);
        reject("buoyancy", |w| w.buoyancy = -0.1);
        reject("buoyancy", |w| w.buoyancy = 10.5);
        reject("buoyancy", |w| w.buoyancy = f32::NAN);
        reject("drag", |w| w.drag = -1.0);
        reject("drag", |w| w.drag = 21.0);
        reject("foam", |w| w.foam = -0.1);
        reject("foam", |w| w.foam = 10.5);
        reject("foam", |w| w.foam = f32::NAN);
        reject("foam_color", |w| w.foam_color[0] = 1.2);
        reject("whitecaps", |w| w.whitecaps = 1.1);
        reject("whitecaps", |w| w.whitecaps = -0.5);
        reject("depth", |w| w.depth = 0.0);
        reject("depth", |w| w.depth = f32::NAN);
        reject("underwater_color", |w| w.underwater_color[2] = 1.5);
        reject("underwater_visibility", |w| w.underwater_visibility = 0.0);
        reject("underwater_visibility", |w| {
            w.underwater_visibility = 20_000.0
        });
        reject("underwater_distortion", |w| w.underwater_distortion = 1.1);
    }

    #[test]
    fn its_material_is_lit_blended_and_shares_one_shader() {
        let water = Water {
            opacity: 0.6,
            smoothness: 0.75,
            direction: 90.0,
            ..Water::default()
        };
        let material = water.material();
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert_eq!(material.opacity, 0.6);
        assert_eq!(material.tint, water.color);
        assert_eq!(
            material.response,
            MaterialResponse::Dielectric { roughness: 0.25 }
        );
        let mirror = Water {
            smoothness: 1.0,
            ..Water::default()
        };
        assert_eq!(
            mirror.material().response,
            MaterialResponse::Dielectric { roughness: 0.08 },
            "the shader's roughness floor"
        );
        let waves = material.shader_parameters["waves"];
        assert_eq!(waves[..3], [0.15, 4.0, 1.0]);
        assert!((waves[3] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(material.shader_parameters["deep"], [0.01, 0.06, 0.12, 0.0]);
        assert_eq!(material.shader_parameters["shore"], [2.0, 0.3, 0.0, 0.0]);
        assert_eq!(material.shader_parameters["foam"], [1.0, 1.0, 1.0, 0.0]);
        let foamy = Water {
            foam: 0.4,
            foam_color: [0.9, 0.8, 0.7],
            whitecaps: 0.25,
            ..Water::default()
        }
        .material();
        assert_eq!(foamy.shader_parameters["shore"], [2.0, 0.3, 0.4, 0.25]);
        assert_eq!(foamy.shader_parameters["foam"], [0.9, 0.8, 0.7, 0.0]);
        assert_eq!(foamy.shader_parameters.len(), 4, "the parameter limit");
        let other = Water::default().material();
        assert!(
            Arc::ptr_eq(
                material.surface_shader.as_ref().unwrap(),
                other.surface_shader.as_ref().unwrap()
            ),
            "one source for every water"
        );
        assert!(WATER_SHADER.len() <= crate::MAX_SURFACE_SHADER_BYTES);
        assert_eq!(Water::material_id("pond-water"), "water.pond-water");
    }

    #[test]
    fn the_shader_spells_the_wave_table() {
        // Guards the numbers; `rot-render` evaluates the WGSL itself
        // against `height_at`.
        let vector = |values: [f32; 3]| {
            let [a, b, c] = values.map(|value| format!("{value:?}"));
            format!("vec3<f32>({a}, {b}, {c})")
        };
        for (what, values) in [
            ("length", WAVES.map(|wave| wave.length)),
            ("height", WAVES.map(|wave| wave.height)),
            ("speed", WAVES.map(|wave| wave.speed)),
            ("phase", WAVES.map(|wave| wave.phase)),
        ] {
            let spelled = vector(values);
            assert!(WATER_SHADER.contains(&spelled), "{what}: {spelled}");
        }
        assert!(WATER_SHADER.contains("waves.w + 0.6") && WATER_SHADER.contains("waves.w - 0.9"));
        assert_eq!(WAVES.map(|wave| wave.turn), [0.0, 0.6, -0.9]);
        assert!(WATER_SHADER.contains(&format!("{MIN_WAVE_LENGTH:?}")));
        let total: f32 = WAVES.iter().map(|wave| wave.height).sum();
        assert!((total - 1.0).abs() < 1e-6);
    }

    #[test]
    fn height_at_stays_within_the_wave_height_and_moves() {
        let water = Water {
            direction: 30.0,
            ..Water::default()
        };
        let mut highest = f32::MIN;
        let mut lowest = f32::MAX;
        for step in 0..2_000 {
            let t = step as f32 * 0.05;
            let h = water.height_at(1.5, -2.0, t);
            assert!(h.abs() <= water.wave_height + 1e-6, "{h} at {t}");
            highest = highest.max(h);
            lowest = lowest.min(h);
        }
        assert!(highest - lowest > water.wave_height, "it rises and falls");
        let calm = Water {
            wave_height: 0.0,
            ..water
        };
        assert_eq!(calm.height_at(1.5, -2.0, 3.0), 0.0);
        let still = Water {
            wave_speed: 0.0,
            ..Water::default()
        };
        assert_eq!(
            still.height_at(3.0, 4.0, 0.0),
            still.height_at(3.0, 4.0, 9.0)
        );
    }

    #[test]
    fn the_plane_takes_the_size_in_xz() {
        let water = Water {
            size: [8.0, 30.0],
            ..Water::default()
        };
        let corner = water
            .plane_matrix()
            .transform_point3(DVec3::new(5.0, 0.0, 5.0));
        assert!((corner - DVec3::new(4.0, 0.0, 15.0)).length() < 1e-12);
        assert!(water.plane_matrix().determinant() > 0.0);
    }

    #[test]
    fn the_surface_grid_shows_the_shortest_wave_and_is_bounded() {
        // A 20 by 20 pond whose shortest wave is 0.37 of 4: four cells
        // across it is 0.37 a cell, 55 cells a side.
        let water = Water::default();
        assert_eq!(water.grid_cells(), Some([55, 55]));
        let mesh = water.surface_mesh().unwrap();
        assert_eq!(mesh.vertices.len(), 56 * 56);
        assert_eq!(mesh.indices.len(), 55 * 55 * 6);
        let shortest = water.wave_length * 0.37;
        let cell = water.size[0] / 55.0;
        assert!(shortest / cell >= 4.0, "{} cells a wave", shortest / cell);
        // Shared by every water of that grid.
        assert!(Arc::ptr_eq(
            &mesh,
            &Water {
                color: [0.2; 3],
                ..Water::default()
            }
            .surface_mesh()
            .unwrap()
        ));
        // Bounded whatever the size, and at least one cell.
        let ocean = Water {
            size: [Water::MAX_SIZE, 3.0],
            wave_length: Water::MIN_WAVE_LENGTH,
            ..Water::default()
        };
        assert_eq!(ocean.grid_cells(), Some([128, 128]));
        let huge = ocean.surface_mesh().unwrap();
        assert_eq!(huge.indices.len() / 3, 32_768);
        let puddle = Water {
            size: [0.01, 0.01],
            wave_length: Water::MAX_WAVE_LENGTH,
            ..Water::default()
        };
        assert_eq!(puddle.grid_cells(), Some([1, 1]));
        // Calm water draws the built-in Plane, as before waves moved it.
        let calm = Water {
            wave_height: 0.0,
            ..Water::default()
        };
        assert!(calm.grid_cells().is_none() && calm.surface_mesh().is_none());
        // The grid covers the Plane's square with its UVs, normal and
        // winding.
        let plane = crate::primitives::builtin_mesh(crate::Primitive::Plane);
        let one = grid([1, 1]);
        assert_eq!(one.vertices.len(), 4);
        let corner = |mesh: &rot_assets::Mesh, index: u32| {
            let at = index as usize;
            (
                mesh.vertices[at].position,
                mesh.texcoords.as_ref().unwrap()[at],
            )
        };
        let triangles = |mesh: &rot_assets::Mesh| {
            let mut triangles: Vec<_> = mesh
                .indices
                .chunks(3)
                .map(|t| {
                    t.iter()
                        .map(|&i| format!("{:?}", corner(mesh, i)))
                        .collect::<Vec<_>>()
                })
                .collect();
            for triangle in &mut triangles {
                // Same winding: start each at its smallest corner.
                let first = (0..3).min_by_key(|&i| triangle[i].clone()).unwrap();
                triangle.rotate_left(first);
            }
            triangles.sort();
            triangles
        };
        assert_eq!(triangles(&one), triangles(plane));
        assert!(one.vertices.iter().all(|v| v.normal == [0.0, 1.0, 0.0]));
        assert_eq!(one.tangents, plane.tangents);
    }

    #[test]
    fn one_water_per_object_and_not_beside_a_renderer() {
        let instance = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let water = || instance("w", Component::Water(Water::default()));
        validate_water("pond", &[water()]).unwrap();
        let two = validate_water(
            "pond",
            &[water(), instance("w2", Component::Water(Water::default()))],
        );
        assert!(two.unwrap_err().to_string().contains("more than one Water"));
        let sprite = validate_water(
            "pond",
            &[
                water(),
                instance("s", Component::SpriteRenderer(Default::default())),
            ],
        );
        assert!(sprite.unwrap_err().to_string().contains("cannot combine"));
        let bad = Water {
            opacity: 3.0,
            ..Water::default()
        };
        assert!(validate_water("pond", &[instance("w", Component::Water(bad))]).is_err());
    }
}
