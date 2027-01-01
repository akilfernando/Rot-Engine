//! Authored Particle System settings shared by scenes, prefabs and builds.
use crate::{validate_id, Curve, SceneError};
use serde::{Deserialize, Serialize};

pub mod gpu;
pub mod gpu_rule;
pub mod gpu_run;
mod mesh;
pub mod noise;
pub use mesh::{DrawMesh, DrawMeshParticle, DrawMeshSystem, ParticleMesh};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimulationSpace {
    #[default]
    Local,
    World,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleBlend {
    #[default]
    Alpha,
    Additive,
}

/// How a particle steps through the frames of a sprite sheet texture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetMode {
    /// Every frame once, spread evenly over the particle's lifetime.
    #[default]
    Lifetime,
    /// Frames in order at the sheet frame rate, starting again after the last.
    Loop,
    /// One frame chosen at random when the particle is emitted, held for life.
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParticleShape {
    Cone { angle_degrees: f32, radius: f32 },
    Sphere { radius: f32 },
    Box { size: [f32; 3] },
}

impl Default for ParticleShape {
    fn default() -> Self {
        Self::Cone {
            angle_degrees: 25.0,
            radius: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Burst {
    pub time: f32,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorKey {
    pub time: f32,
    pub color: [f32; 4],
}

const WHITE: [f32; 4] = [1.0; 4];
const NEUTRAL_COLOR_KEYS: [ColorKey; 2] = [
    ColorKey {
        time: 0.0,
        color: WHITE,
    },
    ColorKey {
        time: 1.0,
        color: WHITE,
    },
];
const MAX_COUNT: u32 = 1_000_000;
/// Most columns or rows in a particle sprite sheet, as for sprites.
pub const MAX_SHEET_CELLS: u32 = 256;
/// Sheet frame rates, in frames per second.
pub const SHEET_FRAME_RATE: std::ops::RangeInclusive<f32> = 0.01..=1_000.0;
/// Largest start rotation in degrees, and spin in degrees per second, either
/// way: a hundred turns.
pub const MAX_DEGREES: f32 = 36_000.0;
const MAX_SCALAR: f32 = 1_000_000.0;
const MIN_SECONDS: f32 = 0.001;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleSystem {
    #[serde(skip_serializing_if = "is_five")]
    pub duration: f32,
    #[serde(skip_serializing_if = "is_true")]
    pub looping: bool,
    #[serde(skip_serializing_if = "is_true")]
    pub play_on_start: bool,
    #[serde(skip_serializing_if = "is_thousand")]
    pub max_particles: u32,
    #[serde(skip_serializing_if = "is_five_pair")]
    pub start_lifetime: [f32; 2],
    #[serde(skip_serializing_if = "is_five_pair")]
    pub start_speed: [f32; 2],
    #[serde(skip_serializing_if = "is_one_pair")]
    pub start_size: [f32; 2],
    #[serde(skip_serializing_if = "is_white")]
    pub start_color: [f32; 4],
    #[serde(skip_serializing_if = "is_zero")]
    pub gravity_modifier: f32,
    /// How fast particles lose speed, per second. 0 keeps it for life.
    #[serde(skip_serializing_if = "is_zero")]
    pub drag: f32,
    /// A steady acceleration on every particle, in the simulation space.
    #[serde(skip_serializing_if = "is_no_force")]
    pub force: [f32; 3],
    /// How much the scene's Wind and Wind Zones push the particles: at 1,
    /// wind of strength 1 speeds them up by [`crate::wind_zone::PUSH`].
    #[serde(skip_serializing_if = "is_zero")]
    pub wind: f32,
    #[serde(skip_serializing_if = "is_local")]
    pub simulation_space: SimulationSpace,
    #[serde(skip_serializing_if = "is_ten")]
    pub emission_rate: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bursts: Vec<Burst>,
    #[serde(skip_serializing_if = "is_default_shape")]
    pub shape: ParticleShape,
    #[serde(skip_serializing_if = "is_neutral_color")]
    pub color_over_lifetime: Vec<ColorKey>,
    #[serde(skip_serializing_if = "is_one_pair")]
    pub size_over_lifetime: [f32; 2],
    /// Multiplies the start size over a particle's life, from 0 at birth to
    /// 1 at its end, in place of `size_over_lifetime`. Absent when off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_curve: Option<Curve>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    #[serde(skip_serializing_if = "is_alpha")]
    pub blend: ParticleBlend,
    /// Particles hit solid colliders in Play. Absent when off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision: Option<ParticleCollision>,
    /// The texture is a sprite sheet this many frames across. 1 shows it whole.
    #[serde(skip_serializing_if = "is_one")]
    pub sheet_columns: u32,
    /// And this many frames down, counted left to right, then top to bottom.
    #[serde(skip_serializing_if = "is_one")]
    pub sheet_rows: u32,
    #[serde(skip_serializing_if = "is_lifetime")]
    pub sheet_mode: SheetMode,
    /// Frames per second when the sheet loops.
    #[serde(skip_serializing_if = "is_ten")]
    pub sheet_frame_rate: f32,
    /// Ordered [min,max] angle each particle starts at, in degrees.
    /// Positive turns counter-clockwise as seen by the camera.
    #[serde(skip_serializing_if = "is_zero_pair")]
    pub start_rotation: [f32; 2],
    /// Ordered [min,max] turn rate each particle keeps, in degrees per second.
    #[serde(skip_serializing_if = "is_zero_pair")]
    pub spin: [f32; 2],
    /// Each particle spins the other way half of the time.
    #[serde(skip_serializing_if = "is_false")]
    pub random_spin_direction: bool,
    /// Each particle draws a ribbon behind it. Absent when off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trail: Option<ParticleTrail>,
    /// Particles drift through a moving noise field. Absent when off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise: Option<ParticleNoise>,
    /// Other systems that emit where a particle of this one dies or hits.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sub_emitters: Vec<SubEmitter>,
    /// Render As Mesh: each particle draws as a mesh. Absent for billboards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<ParticleMesh>,
    /// The graphics processor moves the particles. [`gpu::GPU_SETTINGS`] says
    /// what that leaves out.
    #[serde(skip_serializing_if = "is_false")]
    pub simulate_on_gpu: bool,
}

/// A drift through a smooth, swirling noise field that never converges, so
/// smoke curls and embers wander without bunching up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleNoise {
    /// How fast the field pushes particles, in scene units per second.
    pub strength: f32,
    /// How many swirls fit in one scene unit; higher is finer.
    pub frequency: f32,
    /// How fast the field itself moves, in swirls per second.
    pub scroll_speed: f32,
}

impl Default for ParticleNoise {
    fn default() -> Self {
        Self {
            strength: 1.0,
            frequency: 0.5,
            scroll_speed: 0.0,
        }
    }
}

impl ParticleNoise {
    /// Strengths, in scene units per second.
    pub const STRENGTH: std::ops::RangeInclusive<f32> = 0.0..=1_000.0;
    /// Frequencies, in swirls per scene unit.
    pub const FREQUENCY: std::ops::RangeInclusive<f32> = 0.001..=100.0;
    /// Scroll speeds, in swirls per second.
    pub const SCROLL_SPEED: std::ops::RangeInclusive<f32> = 0.0..=100.0;
}

/// When a sub emitter fires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubEmitterTrigger {
    /// Where a particle ends: its lifetime runs out or a hit ends it.
    #[default]
    Death,
    /// Where a particle hits a solid collider, in Play.
    Collision,
}

/// Another system emits `count` particles where a particle of this one dies
/// or hits. The target's own settings shape what it emits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubEmitter {
    #[serde(default)]
    pub trigger: SubEmitterTrigger,
    /// An object ID; its first enabled Particle System emits.
    pub target: String,
    #[serde(default = "one")]
    pub count: u32,
}

fn one() -> u32 {
    1
}

impl SubEmitter {
    /// Sub emitters one system can have.
    pub const MAX: usize = 4;
    /// Particles one event can emit.
    pub const COUNT: std::ops::RangeInclusive<u32> = 1..=MAX_COUNT;
}

/// A ribbon along where a particle has just been.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleTrail {
    /// How long the ribbon reaches back, in seconds.
    pub time: f32,
    /// Its width as a share of the particle's drawn size.
    pub width: f32,
    /// It fades from the particle to nothing at its tail.
    pub fade: bool,
}

impl Default for ParticleTrail {
    fn default() -> Self {
        Self {
            time: 0.25,
            width: 0.5,
            fade: true,
        }
    }
}

impl ParticleTrail {
    /// Trail times, in seconds.
    pub const TIME: std::ops::RangeInclusive<f32> = 0.01..=10.0;
    /// Trail widths, as a share of the particle's size.
    pub const WIDTH: std::ops::RangeInclusive<f32> = 0.01..=10.0;
    /// Points remembered behind each particle. The particle itself is one
    /// more, so a trail draws at most this many segments.
    pub const POINTS: usize = 16;
    /// Particles of one system that carry a trail at the same time. Others
    /// emitted while this many trails are live draw without one.
    pub const MAX_TRAILS: u32 = 4_096;
}

/// How a particle answers a hit on a solid collider.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleCollision {
    /// The share of its speed a particle keeps, reflected. 0 stops it.
    pub bounce: f32,
    /// The share of its lifetime each hit costs. 1 ends it there.
    pub lifetime_loss: f32,
    /// The share of a particle's drawn size that collides. 1 rests its edge
    /// on a surface; 0 rests its centre there.
    pub radius_scale: f32,
}

impl Default for ParticleCollision {
    fn default() -> Self {
        Self {
            bounce: 0.5,
            lifetime_loss: 0.0,
            radius_scale: 1.0,
        }
    }
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self {
            duration: 5.0,
            looping: true,
            play_on_start: true,
            max_particles: 1_000,
            start_lifetime: [5.0; 2],
            start_speed: [5.0; 2],
            start_size: [1.0; 2],
            start_color: WHITE,
            gravity_modifier: 0.0,
            drag: 0.0,
            force: [0.0; 3],
            wind: 0.0,
            simulation_space: SimulationSpace::Local,
            emission_rate: 10.0,
            bursts: Vec::new(),
            shape: ParticleShape::default(),
            color_over_lifetime: NEUTRAL_COLOR_KEYS.to_vec(),
            size_over_lifetime: [1.0; 2],
            size_curve: None,
            texture: None,
            blend: ParticleBlend::Alpha,
            collision: None,
            sheet_columns: 1,
            sheet_rows: 1,
            sheet_mode: SheetMode::Lifetime,
            sheet_frame_rate: 10.0,
            start_rotation: [0.0; 2],
            spin: [0.0; 2],
            random_spin_direction: false,
            trail: None,
            noise: None,
            sub_emitters: Vec::new(),
            mesh: None,
            simulate_on_gpu: false,
        }
    }
}

fn is_five(value: &f32) -> bool {
    *value == 5.0
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_thousand(value: &u32) -> bool {
    *value == 1_000
}
fn is_five_pair(value: &[f32; 2]) -> bool {
    *value == [5.0; 2]
}
fn is_one_pair(value: &[f32; 2]) -> bool {
    *value == [1.0; 2]
}
fn is_white(value: &[f32; 4]) -> bool {
    *value == WHITE
}
fn is_zero(value: &f32) -> bool {
    *value == 0.0
}
fn is_no_force(value: &[f32; 3]) -> bool {
    *value == [0.0; 3]
}
fn is_local(value: &SimulationSpace) -> bool {
    *value == SimulationSpace::Local
}
fn is_ten(value: &f32) -> bool {
    *value == 10.0
}
fn is_default_shape(value: &ParticleShape) -> bool {
    *value == ParticleShape::default()
}
fn is_neutral_color(value: &[ColorKey]) -> bool {
    value == NEUTRAL_COLOR_KEYS
}
fn is_alpha(value: &ParticleBlend) -> bool {
    *value == ParticleBlend::Alpha
}
fn is_one(value: &u32) -> bool {
    *value == 1
}
fn is_lifetime(value: &SheetMode) -> bool {
    *value == SheetMode::Lifetime
}
fn is_zero_pair(value: &[f32; 2]) -> bool {
    *value == [0.0; 2]
}
fn is_false(value: &bool) -> bool {
    !*value
}

impl ParticleSystem {
    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field| SceneError::Invalid(format!("Particle System {id} has invalid {field}."));
        let scalar = 0.0..=MAX_SCALAR;
        let normalized = 0.0..=1.0;
        if !(MIN_SECONDS..=MAX_SCALAR).contains(&self.duration) {
            return Err(invalid("duration"));
        }
        if !(1..=MAX_COUNT).contains(&self.max_particles) {
            return Err(invalid("max particles"));
        }
        for (field, [min, max], lower) in [
            ("start lifetime", self.start_lifetime, MIN_SECONDS),
            ("start speed", self.start_speed, 0.0),
            ("start size", self.start_size, 0.0),
        ] {
            if !(lower..=MAX_SCALAR).contains(&min) || !(min..=MAX_SCALAR).contains(&max) {
                return Err(invalid(field));
            }
        }
        if !self
            .start_color
            .iter()
            .all(|value| normalized.contains(value))
        {
            return Err(invalid("start color"));
        }
        if !(-100.0..=100.0).contains(&self.gravity_modifier) {
            return Err(invalid("gravity modifier"));
        }
        if !(0.0..=100.0).contains(&self.drag) {
            return Err(invalid("drag"));
        }
        if !self
            .force
            .iter()
            .all(|axis| (-1000.0..=1000.0).contains(axis))
        {
            return Err(invalid("force"));
        }
        if !crate::wind_zone::AMOUNT.contains(&self.wind) {
            return Err(invalid("wind"));
        }
        if !scalar.contains(&self.emission_rate) {
            return Err(invalid("emission rate"));
        }
        if self.bursts.iter().any(|burst| {
            !(0.0..=self.duration).contains(&burst.time) || !(1..=MAX_COUNT).contains(&burst.count)
        }) {
            return Err(invalid("bursts"));
        }
        let shape_valid = match self.shape {
            ParticleShape::Cone {
                angle_degrees,
                radius,
            } => (0.0..=90.0).contains(&angle_degrees) && scalar.contains(&radius),
            ParticleShape::Sphere { radius } => scalar.contains(&radius),
            ParticleShape::Box { size } => size.iter().all(|axis| scalar.contains(axis)),
        };
        if !shape_valid {
            return Err(invalid("shape"));
        }
        let keys = &self.color_over_lifetime;
        if !(2..=4).contains(&keys.len())
            || keys.iter().any(|key| {
                !normalized.contains(&key.time)
                    || !key.color.iter().all(|value| normalized.contains(value))
            })
            || keys.windows(2).any(|pair| pair[0].time >= pair[1].time)
        {
            return Err(invalid("color over lifetime"));
        }
        if !self
            .size_over_lifetime
            .iter()
            .all(|value| scalar.contains(value))
        {
            return Err(invalid("size over lifetime"));
        }
        if let Some(curve) = &self.size_curve {
            // Its times span a life and its values multiply the start size,
            // as size over lifetime's do.
            let in_range = curve.validate().is_ok()
                && curve.keys.iter().all(|key| {
                    (0.0..=1.0).contains(&key.time)
                        && (0.0..=f64::from(MAX_SCALAR)).contains(&key.value)
                });
            if !in_range {
                return Err(invalid("size curve"));
            }
        }
        if let Some(texture) = &self.texture {
            validate_id(texture)?;
        }
        if self.collision.is_some_and(|collision| {
            !normalized.contains(&collision.bounce)
                || !normalized.contains(&collision.lifetime_loss)
                || !normalized.contains(&collision.radius_scale)
        }) {
            return Err(invalid("collision"));
        }
        let grid = 1..=MAX_SHEET_CELLS;
        if !grid.contains(&self.sheet_columns) {
            return Err(invalid("sheet columns"));
        }
        if !grid.contains(&self.sheet_rows) {
            return Err(invalid("sheet rows"));
        }
        if self.sheet_columns * self.sheet_rows > MAX_SHEET_CELLS {
            return Err(invalid("sheet frames"));
        }
        if !SHEET_FRAME_RATE.contains(&self.sheet_frame_rate) {
            return Err(invalid("sheet frame rate"));
        }
        for (field, [min, max]) in [("start rotation", self.start_rotation), ("spin", self.spin)] {
            if !(-MAX_DEGREES..=MAX_DEGREES).contains(&min) || !(min..=MAX_DEGREES).contains(&max) {
                return Err(invalid(field));
            }
        }
        if let Some(trail) = self.trail {
            if !ParticleTrail::TIME.contains(&trail.time) {
                return Err(invalid("trail time"));
            }
            if !ParticleTrail::WIDTH.contains(&trail.width) {
                return Err(invalid("trail width"));
            }
        }
        if let Some(noise) = self.noise {
            if !ParticleNoise::STRENGTH.contains(&noise.strength) {
                return Err(invalid("noise strength"));
            }
            if !ParticleNoise::FREQUENCY.contains(&noise.frequency) {
                return Err(invalid("noise frequency"));
            }
            if !ParticleNoise::SCROLL_SPEED.contains(&noise.scroll_speed) {
                return Err(invalid("noise scroll speed"));
            }
        }
        if self.sub_emitters.len() > SubEmitter::MAX {
            return Err(invalid("sub emitters"));
        }
        for sub in &self.sub_emitters {
            if !SubEmitter::COUNT.contains(&sub.count) {
                return Err(invalid("sub emitter count"));
            }
            validate_id(&sub.target)?;
        }
        Ok(())
    }

    /// Particles turn: they start at an angle or spin.
    pub fn rotates(&self) -> bool {
        self.start_rotation != [0.0; 2] || self.spin != [0.0; 2]
    }

    /// Frames in the sprite sheet; 1 when the texture is shown whole.
    pub fn sheet_frames(&self) -> u32 {
        self.sheet_columns.clamp(1, MAX_SHEET_CELLS) * self.sheet_rows.clamp(1, MAX_SHEET_CELLS)
    }
}

/// Sub emitter targets name objects in the scene, and following them never
/// leads back to the system that started: a system cannot target itself,
/// directly or through others. A target names an object's first enabled
/// Particle System; an object without one is a target that emits nothing.
pub(crate) fn validate_sub_emitters(
    objects: &[crate::component_scene::ObjectNode],
    indices: &std::collections::HashMap<&str, usize>,
) -> Result<(), SceneError> {
    use crate::component_scene::Component;
    fn system(component: &crate::component_scene::ComponentInstance) -> Option<&ParticleSystem> {
        match &component.kind {
            Component::ParticleSystem(system) => Some(system),
            _ => None,
        }
    }
    // Each object's first enabled Particle System, by component ID.
    let first = |object: usize| {
        objects[object]
            .components
            .iter()
            .find(|component| component.enabled && system(component).is_some())
    };
    let mut any = false;
    for object in objects {
        for component in &object.components {
            let Some(system) = system(component) else {
                continue;
            };
            for sub in &system.sub_emitters {
                any = true;
                if !indices.contains_key(sub.target.as_str()) {
                    return Err(SceneError::Invalid(format!(
                        "Particle System {} sub emitter target {} is missing.",
                        component.id, sub.target
                    )));
                }
            }
        }
    }
    if !any {
        return Ok(());
    }
    // Follow targets from each system. At most four per system, so a walk
    // visits each system once per start.
    for object in objects {
        for start in &object.components {
            if system(start).is_none_or(|system| system.sub_emitters.is_empty()) {
                continue;
            }
            let mut stack = vec![start];
            let mut seen = std::collections::HashSet::new();
            while let Some(component) = stack.pop() {
                let Some(system) = system(component) else {
                    continue;
                };
                for sub in &system.sub_emitters {
                    let Some(target) = first(indices[sub.target.as_str()]) else {
                        continue;
                    };
                    if target.id == start.id {
                        return Err(SceneError::Invalid(if component.id == start.id {
                            format!(
                                "Particle System {} cannot be its own sub emitter.",
                                start.id
                            )
                        } else {
                            format!(
                                "Particle System {} sub emitters lead back to it through {}.",
                                start.id, component.id
                            )
                        }));
                    }
                    if seen.insert(target.id.as_str()) {
                        stack.push(target);
                    }
                }
            }
        }
    }
    Ok(())
}

/// One immutable render snapshot. Each system owns a contiguous particle range.
#[derive(Debug, Default)]
pub struct ParticleFrame {
    pub particles: Vec<DrawParticle>,
    pub systems: Vec<DrawParticleSystem>,
    /// Only for systems that spin or use a sheet; see [`DrawParticleSystem::looks`].
    pub looks: Vec<DrawLook>,
    /// Only for systems with trails; see [`DrawParticleSystem::trail`].
    pub trail_points: Vec<DrawTrailPoint>,
    /// Where the texture is at each point of the ribbons that show one, in its
    /// own lengths. Particle trails and plain ribbons have none here.
    pub trail_alongs: Vec<f32>,
    /// Only for systems that Render As Mesh; see [`DrawMeshSystem`]. Their
    /// particles are not in `particles`.
    pub meshes: Vec<DrawMeshParticle>,
    pub mesh_systems: Vec<DrawMeshSystem>,
    /// Only for systems that Simulate on GPU, whose particles are in none of
    /// the lists above.
    pub gpu: Vec<gpu_run::DrawGpuSystem>,
}

/// One point of a trail ribbon, in world space. A system's points are its
/// trails one after another, each from the particle back to the tail.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawTrailPoint {
    pub position: [f32; 3],
    /// Half the ribbon's width here. Negative on the first point of each
    /// trail, so no ribbon joins it to the trail before.
    pub half_width: f32,
    /// The unit direction along the ribbon, pointing towards the particle
    /// and never turning back on the point before, so the ribbon cannot twist.
    pub tangent: [f32; 3],
    /// Multiplies the colour's alpha: 1 at the particle, 0 at a faded tail.
    pub fade: f32,
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawParticle {
    pub position: [f32; 3],
    pub size: f32,
    pub color: [f32; 4],
}

/// Per-particle drawing beyond a plain billboard, for systems that need it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawLook {
    /// Radians, counter-clockwise as seen by the camera.
    pub rotation: f32,
    /// The sheet frame in the low 16 bits, columns - 1 in the next 8 and
    /// rows - 1 in the top 8.
    pub cell: u32,
}

impl DrawLook {
    pub fn cell(frame: u32, columns: u32, rows: u32) -> u32 {
        let columns = columns.clamp(1, MAX_SHEET_CELLS);
        let rows = rows.clamp(1, MAX_SHEET_CELLS);
        frame.min(columns * rows - 1) | (columns - 1) << 16 | (rows - 1) << 24
    }
}

#[derive(Clone, Debug, Default)]
pub struct DrawParticleSystem {
    pub owner_id: Option<std::sync::Arc<str>>,
    pub start: usize,
    pub count: usize,
    pub center: [f32; 3],
    pub texture: Option<std::sync::Arc<str>>,
    pub blend: ParticleBlend,
    /// Where this system's `count` looks start in [`ParticleFrame::looks`],
    /// for systems that rotate or use a sheet.
    /// None for plain billboards, which upload nothing more.
    pub looks: Option<usize>,
    /// The texture is cut into frames.
    pub sheet: bool,
    /// This system's points in [`ParticleFrame::trail_points`], drawn
    /// before its billboards. None without trails.
    pub trail: Option<std::ops::Range<usize>>,
    /// `trail` shows this system's texture. None for plain ribbons.
    pub trail_picture: Option<TrailPicture>,
    /// `trail` is a loop, whose edges stop where its corners meet in the view.
    pub looped: bool,
}

/// How a ribbon shows its system's texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrailPicture {
    /// Where the ribbon's points start in [`ParticleFrame::trail_alongs`].
    pub first: usize,
    /// The texture repeats along the ribbon rather than end with it.
    pub repeats: bool,
}

#[cfg(test)]
mod unchanged_tests;

#[cfg(test)]
mod sub_emitter_tests;

#[cfg(test)]
mod mesh_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
    use crate::{Scene, Session, Transform};
    use serde_json::json;

    pub(crate) fn non_default_system() -> ParticleSystem {
        ParticleSystem {
            duration: 2.0,
            looping: false,
            play_on_start: false,
            max_particles: 200,
            start_lifetime: [1.0, 3.0],
            start_speed: [2.0, 4.0],
            start_size: [0.5, 2.0],
            start_color: [0.5, 0.75, 1.0, 0.9],
            gravity_modifier: -1.0,
            drag: 1.5,
            force: [0.5, 2.0, -3.0],
            wind: 0.75,
            simulation_space: SimulationSpace::World,
            emission_rate: 20.0,
            bursts: vec![Burst {
                time: 0.5,
                count: 10,
            }],
            shape: ParticleShape::Sphere { radius: 2.0 },
            color_over_lifetime: vec![
                ColorKey {
                    time: 0.0,
                    color: [0.5, 1.0, 0.0, 1.0],
                },
                ColorKey {
                    time: 0.5,
                    color: [1.0, 1.0, 0.5, 0.75],
                },
                ColorKey {
                    time: 1.0,
                    color: [1.0, 0.0, 0.0, 0.0],
                },
            ],
            size_over_lifetime: [1.5, 0.2],
            size_curve: Some(crate::CurvePreset::EaseOut.curve()),
            texture: Some("spark".into()),
            blend: ParticleBlend::Additive,
            collision: Some(ParticleCollision {
                bounce: 0.25,
                lifetime_loss: 0.5,
                radius_scale: 0.75,
            }),
            sheet_columns: 4,
            sheet_rows: 2,
            sheet_mode: SheetMode::Loop,
            sheet_frame_rate: 12.0,
            start_rotation: [-45.0, 45.0],
            spin: [90.0, 180.0],
            random_spin_direction: true,
            trail: Some(ParticleTrail {
                time: 0.5,
                width: 0.25,
                fade: false,
            }),
            noise: Some(ParticleNoise {
                strength: 2.0,
                frequency: 1.5,
                scroll_speed: 0.25,
            }),
            // A target needs an object; see sub_emitter_tests.
            sub_emitters: Vec::new(),
            // A material needs a scene that holds it; see mesh_tests.
            mesh: Some(ParticleMesh {
                geometry: crate::component_scene::Geometry::Imported {
                    asset: "rock".into(),
                },
                material: None,
                cast_shadows: false,
                tumble: false,
            }),
            simulate_on_gpu: true,
        }
    }

    #[test]
    fn a_sprite_sheet_is_absent_from_files_until_set() {
        let system = ParticleSystem {
            sheet_columns: 4,
            sheet_rows: 2,
            sheet_mode: SheetMode::Random,
            sheet_frame_rate: 12.5,
            ..Default::default()
        };
        system.validate("flame").unwrap();
        let wire = serde_json::to_value(&system).unwrap();
        assert_eq!(wire["sheet_columns"], 4);
        assert_eq!(wire["sheet_rows"], 2);
        assert_eq!(wire["sheet_mode"], "random");
        assert_eq!(wire["sheet_frame_rate"], 12.5);
        assert_eq!(
            serde_json::from_value::<ParticleSystem>(wire).unwrap(),
            system
        );
        let plain = serde_json::to_value(ParticleSystem::default()).unwrap();
        assert_eq!(plain, json!({}));
        assert_eq!(system.sheet_frames(), 8);
        assert_eq!(ParticleSystem::default().sheet_frames(), 1);
        for mode in ["lifetime", "loop", "random"] {
            let read: ParticleSystem = serde_json::from_value(json!({"sheet_mode": mode})).unwrap();
            assert_eq!(serde_json::to_value(read.sheet_mode).unwrap(), mode);
        }
        assert!(
            serde_json::from_value::<ParticleSystem>(json!({"sheet_mode": "pingpong"})).is_err()
        );
        // Frame 5 of a 4 by 2 sheet, for the shader.
        assert_eq!(DrawLook::cell(5, 4, 2), 5 | 3 << 16 | 1 << 24);
        assert_eq!(DrawLook::cell(99, 4, 2), 7 | 3 << 16 | 1 << 24);
        assert_eq!(DrawLook::cell(65_535, 256, 256), 0xffff_ffff);
    }

    #[test]
    fn a_trail_is_off_in_old_files_and_fills_its_defaults() {
        let read = |wire| serde_json::from_value::<ParticleSystem>(wire).unwrap();
        assert_eq!(read(json!({})).trail, None);
        let on = read(json!({"trail": {}}));
        assert_eq!(on.trail, Some(ParticleTrail::default()));
        assert_eq!(
            serde_json::to_value(&on).unwrap(),
            json!({"trail": {"time": 0.25, "width": 0.5, "fade": true}})
        );
        let set = read(json!({"trail": {"time": 1.5, "fade": false}}));
        assert_eq!(
            set.trail,
            Some(ParticleTrail {
                time: 1.5,
                width: 0.5,
                fade: false
            })
        );
        set.validate("sparks").unwrap();
        assert!(
            serde_json::from_value::<ParticleSystem>(json!({"trail": {"length": 1.0}})).is_err()
        );
    }

    #[test]
    fn a_size_curve_is_absent_until_set_and_round_trips() {
        use crate::{CurveEase, CurveKey, CurvePreset};
        assert_eq!(ParticleSystem::default().size_curve, None);
        assert!(serde_json::to_value(ParticleSystem::default())
            .unwrap()
            .get("size_curve")
            .is_none());
        // A pop: swells to twice the start size, then shrinks away.
        let pop = Curve {
            keys: vec![
                CurveKey::new(0.0, 0.2, CurveEase::EaseOut),
                CurveKey::new(0.3, 2.0, CurveEase::Smooth),
                CurveKey::new(1.0, 0.0, CurveEase::Linear),
            ],
        };
        let system = ParticleSystem {
            size_curve: Some(pop),
            ..Default::default()
        };
        system.validate("pop").unwrap();
        let wire = serde_json::to_value(&system).unwrap();
        assert_eq!(
            wire,
            json!({"size_curve": {"keys": [
                {"time": 0.0, "value": 0.2, "ease": "ease_out"},
                {"time": 0.3, "value": 2.0, "ease": "smooth"},
                {"time": 1.0, "value": 0.0}
            ]}})
        );
        let read: ParticleSystem = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(read, system);
        assert_eq!(serde_json::to_value(&read).unwrap(), wire);
        // Every preset is a valid size curve.
        for preset in CurvePreset::ALL {
            ParticleSystem {
                size_curve: Some(preset.curve()),
                ..Default::default()
            }
            .validate("pop")
            .unwrap();
        }
        // Unknown key fields and eases are refused when read.
        for bad in [
            json!({"size_curve": {"keys": [{"time": 0, "value": 1, "tangent": 0}]}}),
            json!({"size_curve": {"keys": [{"time": 0, "value": 1, "ease": "bounce"}]}}),
            json!({"size_curve": [[0, 1]]}),
        ] {
            assert!(serde_json::from_value::<ParticleSystem>(bad).is_err());
        }
    }

    #[test]
    fn spin_is_absent_from_files_until_set() {
        let system = ParticleSystem {
            start_rotation: [-30.0, 30.0],
            spin: [90.0, 180.0],
            random_spin_direction: true,
            ..Default::default()
        };
        assert!(system.rotates() && !ParticleSystem::default().rotates());
        let wire = serde_json::to_value(&system).unwrap();
        assert_eq!(
            wire,
            json!({"start_rotation": [-30.0, 30.0], "spin": [90.0, 180.0],
                "random_spin_direction": true})
        );
        assert_eq!(
            serde_json::from_value::<ParticleSystem>(wire).unwrap(),
            system
        );
        // A spin direction without a spin draws nothing different.
        assert!(!ParticleSystem {
            random_spin_direction: true,
            ..Default::default()
        }
        .rotates());
    }

    #[test]
    fn particle_collision_is_off_in_old_files_and_fills_its_defaults() {
        let read = |wire| {
            let component = serde_json::from_value::<ComponentInstance>(wire).unwrap();
            let Component::ParticleSystem(system) = component.kind else {
                panic!("a Particle System");
            };
            system
        };
        let old = json!({"id": "sparks", "type": "particle_system", "enabled": true});
        assert_eq!(read(old).collision, None);
        let on =
            json!({"id": "sparks", "type": "particle_system", "enabled": true, "collision": {}});
        let system = read(on.clone());
        assert_eq!(
            system.collision,
            Some(ParticleCollision {
                bounce: 0.5,
                lifetime_loss: 0.0,
                radius_scale: 1.0
            })
        );
        // A file written before the radius existed collides with its whole size.
        let earlier = json!({"id": "sparks", "type": "particle_system", "enabled": true,
            "collision": {"bounce": 0.6, "lifetime_loss": 0.0}});
        assert_eq!(read(earlier).collision.unwrap().radius_scale, 1.0);
        let wire = serde_json::to_value(ComponentInstance {
            id: "sparks".into(),
            enabled: true,
            kind: Component::ParticleSystem(system),
        })
        .unwrap();
        assert_eq!(
            wire["collision"],
            json!({"bounce": 0.5, "lifetime_loss": 0.0, "radius_scale": 1.0})
        );
        let unknown = json!({"id": "sparks", "type": "particle_system", "enabled": true,
            "collision": {"radius": 1.0}});
        assert!(serde_json::from_value::<ComponentInstance>(unknown).is_err());
    }

    #[test]
    fn particle_system_wire_round_trips_defaults_and_authored_shapes() {
        let wire_defaults = json!({"id": "sparks", "type": "particle_system", "enabled": true});
        let mut component =
            serde_json::from_value::<ComponentInstance>(wire_defaults.clone()).unwrap();
        assert_eq!(
            component.kind,
            Component::ParticleSystem(ParticleSystem::default())
        );
        assert_eq!(serde_json::to_value(&component).unwrap(), wire_defaults);

        let shapes = [
            (
                "cone",
                ParticleShape::Cone {
                    angle_degrees: 45.0,
                    radius: 0.5,
                },
            ),
            ("sphere", ParticleShape::Sphere { radius: 2.0 }),
            (
                "box",
                ParticleShape::Box {
                    size: [1.0, 2.0, 3.0],
                },
            ),
        ];
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        scene.objects = vec![ObjectNode {
            id: "emitter".into(),
            name: "Emitter".into(),
            enabled: true,
            parent: None,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            transform: Transform::default(),
            components: vec![component.clone()],
        }];
        let catalog = crate::component_catalog::catalog();
        let shape_types = catalog["particle_system"]["shape"]["types"]
            .as_array()
            .unwrap();
        assert_eq!(shape_types.len(), shapes.len());
        for ((name, shape), advertised) in shapes.into_iter().zip(shape_types) {
            let system = ParticleSystem {
                shape,
                ..non_default_system()
            };
            system.validate("sparks").unwrap();
            component.kind = Component::ParticleSystem(system);
            let wire = serde_json::to_value(&component).unwrap();
            assert_eq!(wire["shape"]["type"], name);
            assert_eq!(advertised, name);
            scene.objects[0].components[0] = component.clone();
            let mut saved = Vec::new();
            scene.write_json(&mut saved).unwrap();
            assert_eq!(ComponentScene::read_json(saved.as_slice()).unwrap(), scene);
        }
        let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
            panic!("the object has a Particle System");
        };
        system.duration = 0.0;
        assert!(scene.write_json(Vec::new()).is_err());
    }

    #[test]
    fn particle_system_validation_rejects_bad_fields() {
        let reject = |field, mutate: fn(&mut ParticleSystem)| {
            let mut system = ParticleSystem::default();
            mutate(&mut system);
            let error = system.validate("sparks").unwrap_err().to_string();
            assert!(
                error.contains(&format!("sparks has invalid {field}")),
                "{error}"
            );
        };
        reject("duration", |s| s.duration = 0.0);
        reject("max particles", |s| s.max_particles = 0);
        reject("start lifetime", |s| s.start_lifetime = [0.0, 1.0]);
        reject("start speed", |s| s.start_speed = [2.0, 1.0]);
        reject("start size", |s| s.start_size = [f32::NAN, 1.0]);
        reject("start color", |s| s.start_color[1] = -0.1);
        reject("gravity modifier", |s| s.gravity_modifier = f32::INFINITY);
        reject("drag", |s| s.drag = -0.1);
        reject("drag", |s| s.drag = 100.5);
        reject("drag", |s| s.drag = f32::NAN);
        reject("force", |s| s.force = [0.0, 1000.5, 0.0]);
        reject("force", |s| s.force = [-1001.0, 0.0, 0.0]);
        reject("force", |s| s.force = [0.0, 0.0, f32::NAN]);
        reject("emission rate", |s| s.emission_rate = -1.0);
        fn collision(bounce: f32, lifetime_loss: f32) -> Option<ParticleCollision> {
            Some(ParticleCollision {
                bounce,
                lifetime_loss,
                ..Default::default()
            })
        }
        reject("collision", |s| {
            s.collision = Some(ParticleCollision {
                radius_scale: 1.5,
                ..Default::default()
            })
        });
        reject("collision", |s| {
            s.collision = Some(ParticleCollision {
                radius_scale: -0.5,
                ..Default::default()
            })
        });
        reject("collision", |s| s.collision = collision(1.1, 0.0));
        reject("collision", |s| s.collision = collision(-0.1, 0.0));
        reject("collision", |s| s.collision = collision(0.5, 1.5));
        reject("collision", |s| s.collision = collision(f32::NAN, 0.0));
        reject("bursts", |s| {
            s.bursts.push(Burst {
                time: 6.0,
                count: 1,
            })
        });
        reject("bursts", |s| {
            s.bursts.push(Burst {
                time: 0.0,
                count: 0,
            })
        });
        reject("shape", |s| {
            s.shape = ParticleShape::Cone {
                angle_degrees: 100.0,
                radius: 1.0,
            };
        });
        reject("shape", |s| {
            s.shape = ParticleShape::Sphere { radius: -1.0 }
        });
        reject("shape", |s| {
            s.shape = ParticleShape::Box {
                size: [1.0, f32::NAN, 1.0],
            }
        });
        reject("color over lifetime", |s| s.color_over_lifetime.truncate(1));
        reject("color over lifetime", |s| {
            s.color_over_lifetime.resize(5, NEUTRAL_COLOR_KEYS[1])
        });
        reject("color over lifetime", |s| {
            s.color_over_lifetime[1].time = 0.0
        });
        reject("color over lifetime", |s| {
            s.color_over_lifetime[1].time = f32::INFINITY
        });
        reject("color over lifetime", |s| {
            s.color_over_lifetime[1].color[0] = 1.01
        });
        reject("size over lifetime", |s| s.size_over_lifetime[1] = -1.0);
        fn keys(keys: &[(f64, f64)]) -> Option<Curve> {
            Some(Curve {
                keys: keys
                    .iter()
                    .map(|&(time, value)| {
                        crate::CurveKey::new(time, value, crate::CurveEase::Linear)
                    })
                    .collect(),
            })
        }
        reject("size curve", |s| s.size_curve = keys(&[]));
        reject("size curve", |s| s.size_curve = keys(&[(-0.1, 1.0)]));
        reject("size curve", |s| {
            s.size_curve = keys(&[(0.0, 1.0), (1.5, 1.0)])
        });
        reject("size curve", |s| s.size_curve = keys(&[(0.0, -0.5)]));
        reject("size curve", |s| s.size_curve = keys(&[(0.0, 2_000_000.0)]));
        reject("size curve", |s| s.size_curve = keys(&[(0.0, f64::NAN)]));
        reject("size curve", |s| {
            s.size_curve = keys(&[(0.5, 1.0), (0.5, 2.0)])
        });
        reject("size curve", |s| {
            s.size_curve = Some(Curve {
                keys: (0..=crate::MAX_CURVE_KEYS)
                    .map(|i| crate::CurveKey::new(i as f64 / 100.0, 1.0, crate::CurveEase::Linear))
                    .collect(),
            })
        });
        reject("sheet columns", |s| s.sheet_columns = 0);
        reject("sheet columns", |s| s.sheet_columns = 257);
        reject("sheet rows", |s| s.sheet_rows = 0);
        reject("sheet rows", |s| s.sheet_rows = 1_000);
        reject("sheet frames", |s| {
            s.sheet_columns = 32;
            s.sheet_rows = 16;
        });
        reject("sheet frame rate", |s| s.sheet_frame_rate = 0.0);
        reject("sheet frame rate", |s| s.sheet_frame_rate = -5.0);
        reject("sheet frame rate", |s| s.sheet_frame_rate = 1_000.5);
        reject("sheet frame rate", |s| s.sheet_frame_rate = f32::NAN);
        reject("start rotation", |s| s.start_rotation = [90.0, 0.0]);
        reject("start rotation", |s| s.start_rotation = [0.0, 36_001.0]);
        reject("start rotation", |s| s.start_rotation = [f32::NAN, 0.0]);
        reject("spin", |s| s.spin = [-36_001.0, 0.0]);
        reject("spin", |s| s.spin = [10.0, -10.0]);
        reject("spin", |s| s.spin = [0.0, f32::INFINITY]);
        fn trail(time: f32, width: f32) -> Option<ParticleTrail> {
            Some(ParticleTrail {
                time,
                width,
                fade: true,
            })
        }
        reject("trail time", |s| s.trail = trail(0.0, 0.5));
        reject("trail time", |s| s.trail = trail(10.5, 0.5));
        reject("trail time", |s| s.trail = trail(f32::NAN, 0.5));
        reject("trail width", |s| s.trail = trail(0.5, 0.0));
        reject("trail width", |s| s.trail = trail(0.5, -1.0));
        reject("trail width", |s| s.trail = trail(0.5, 11.0));
        ParticleSystem {
            start_rotation: [-180.0, 180.0],
            spin: [-36_000.0, 36_000.0],
            random_spin_direction: true,
            ..Default::default()
        }
        .validate("sparks")
        .unwrap();
        assert!(ParticleSystem {
            texture: Some("bad id".into()),
            ..Default::default()
        }
        .validate("sparks")
        .is_err());
    }
}
