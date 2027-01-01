//! Fixed-step particle simulation. Published frames own compact world-space draws.
use glam::{DMat4, Mat4, Vec3};
use rot_scene::{
    component_scene::{Component, ComponentInstance, ComponentScene, ObjectHierarchy},
    particles::{
        gpu_run::{GpuSystem, Moment},
        noise::NoiseField,
        DrawLook, DrawParticle, DrawParticleSystem, ParticleFrame, ParticleShape, ParticleSystem,
        SheetMode, SimulationSpace, SubEmitterTrigger,
    },
    wind_zone::{WindField, PUSH},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    f32::consts::TAU,
    sync::{Arc, Weak},
};

mod gpu;
pub(crate) mod hits;
mod meshes;
mod ribbons;
mod sub_emitters;
mod trails;
use hits::HitLog;
use meshes::{Budget, LimitWarning, Meshes};
pub(super) use ribbons::RibbonStates;
use sub_emitters::{Recorder, SubEmitters};
use trails::Trails;

// An additional scene-wide safety ceiling for untrusted scenes with many emitters.
const MAX_LIVE_PARTICLES: usize = 1_000_000;
pub(super) const MAX_PARTICLE_COMMANDS: usize = 4_096;
pub(super) const MAX_EMIT_COUNT: u32 = 1_000_000;

#[derive(Clone, Debug)]
pub(super) enum Action {
    Play,
    Stop,
    /// Empty the system and play it from time zero: a Timeline effect's
    /// start.
    Restart,
    /// Stop it and empty it: a Timeline moved back before an effect.
    Clear,
    Emit(u32),
    /// A Line Renderer's points for the rest of Play.
    LinePoints(Vec<[f32; 3]>),
    /// One of them, by zero-based index.
    LinePoint(usize, [f32; 3]),
    /// Whether a Trail Renderer adds points, for the rest of Play.
    TrailEmitting(bool),
    /// How a script changes a ribbon's look, for the rest of Play.
    RibbonWidth(f32),
    RibbonColor([f32; 4]),
    RibbonOffset(f64),
    /// Drops a Trail Renderer's points.
    TrailClear,
}

#[derive(Debug)]
pub(super) struct Command {
    pub id: String,
    pub action: Action,
}

/// Lua 5.4's xoshiro256**, including the setseed mixing rounds in lmathlib.c.
#[derive(Clone, Debug)]
struct Random([u64; 4]);

impl Random {
    fn new(first: u64, second: u64) -> Self {
        let mut generator = Self([first, 0xff, second, 0]);
        for _ in 0..16 {
            generator.next();
        }
        generator
    }

    fn seed(id: &str) -> u64 {
        id.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
    }

    fn for_id(id: &str) -> Self {
        Self::new(Self::seed(id), 0)
    }

    /// A second stream from the same per-effect seed for how particles look:
    /// sheet frames, rotation and spin. Drawing from it never moves the
    /// values the emission stream gives positions, speeds, lifetimes and
    /// sizes, so an effect that turns these on keeps its motion.
    fn for_look(id: &str) -> Self {
        Self::new(Self::seed(id), 1)
    }

    fn next(&mut self) -> u64 {
        let [a, b, c, d] = self.0;
        let result = b.wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let c = c ^ a;
        let d = d ^ b;
        self.0 = [a ^ d, b ^ c, c ^ (b << 17), d.rotate_left(45)];
        result
    }

    fn fraction(&mut self) -> f32 {
        (self.next() >> 40) as f32 * (1.0 / 16_777_216.0)
    }

    fn range(&mut self, [min, max]: [f32; 2]) -> f32 {
        min + (max - min) * self.fraction()
    }

    fn disk(&mut self) -> (f32, f32, f32) {
        let (sin, cos) = (TAU * self.fraction()).sin_cos();
        (cos, sin, self.fraction().sqrt())
    }

    fn shape(&mut self, shape: ParticleShape) -> (Vec3, Vec3) {
        match shape {
            ParticleShape::Cone {
                angle_degrees,
                radius,
            } => {
                let (x, y, radial) = self.disk();
                let (sin, cos) = (angle_degrees.to_radians() * radial).sin_cos();
                (
                    Vec3::new(x, y, 0.0) * radial * radius,
                    Vec3::new(x * sin, y * sin, cos),
                )
            }
            ParticleShape::Sphere { radius } => {
                let (sin, cos) = (TAU * self.fraction()).sin_cos();
                let z = self.range([-1.0, 1.0]);
                let radial = (1.0 - z * z).sqrt();
                let direction = Vec3::new(cos * radial, sin * radial, z);
                (direction * radius * self.fraction().cbrt(), direction)
            }
            ParticleShape::Box { size } => (
                Vec3::new(
                    self.range([-0.5, 0.5]),
                    self.range([-0.5, 0.5]),
                    self.range([-0.5, 0.5]),
                ) * Vec3::from_array(size),
                Vec3::Z,
            ),
        }
    }
}

/// What a particle's step from one world point to another hits first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contact {
    pub(crate) point: Vec3,
    /// The surface normal there, in world space.
    pub(crate) normal: Vec3,
    /// The scene index of the object whose collider was hit.
    pub(crate) object: usize,
}

/// Finds what a particle's step from one world point to another hits first.
pub(crate) type Collide<'a> = &'a dyn Fn(Vec3, Vec3) -> Option<Contact>;

/// How a particle's size changes over its life: the one rule for its drawn
/// size and its collision radius, so Play, the preview and builds agree.
#[derive(Clone, Debug)]
enum SizeOverLife {
    /// From `start` to `start + delta`, as Size over Lifetime sets.
    Line { start: f32, delta: f32 },
    /// A Size Curve over the life from 0 to 1.
    Curve(rot_scene::Curve),
}

impl SizeOverLife {
    fn of(authored: &ParticleSystem) -> Self {
        match &authored.size_curve {
            Some(curve) => Self::Curve(curve.clone()),
            None => {
                let [start, end] = authored.size_over_lifetime;
                Self::Line {
                    start,
                    delta: end - start,
                }
            }
        }
    }

    /// The multiplier on a particle's start size at `progress` through its
    /// life, from 0 to 1.
    #[inline(always)]
    fn at(&self, progress: f32) -> f32 {
        match self {
            Self::Line { start, delta } => start + delta * progress,
            Self::Curve(curve) => curve.evaluate(f64::from(progress)) as f32,
        }
    }
}

/// What a particle did in a step that sub emitters or scripts may hear.
#[derive(Clone, Copy, Debug)]
enum Event {
    /// It ended here, in its system's space.
    Death(Vec3),
    /// It hit something: `at` is where it rests, in its system's space.
    Hit { at: Vec3, contact: Contact },
}

/// How far off a surface a particle rests after a hit, in scene units.
const SKIN: f32 = 0.002;

#[derive(Clone, Debug)]
struct Particle {
    position: Vec3,
    velocity: Vec3,
    age: f64,
    lifetime: f32,
    size: f32,
    /// The sheet frame held in Random mode.
    frame: u16,
    /// Degrees at emission, and degrees per second after it.
    rotation: f32,
    spin: f32,
    /// Its slot in the system's [`Trails`], or [`trails::NONE`].
    trail: u32,
}

#[derive(Clone, Debug)]
struct Emitter {
    owner: usize,
    owner_id: Option<Arc<str>>,
    authored: ParticleSystem,
    texture: Option<Arc<str>>,
    particles: Vec<Particle>,
    random: Random,
    look_random: Random,
    /// Sheet frames; 1 when the texture is shown whole.
    frames: u32,
    rotates: bool,
    /// Present while the system draws trails.
    trails: Option<Trails>,
    /// Present while the system Renders As Mesh.
    meshes: Option<Meshes>,
    playing: bool,
    start_pending: bool,
    time: f64,
    rate_remainder: f64,
    constant_color: Option<[f32; 4]>,
    size: SizeOverLife,
    /// Seconds the noise field has scrolled for. `time` wraps with the
    /// duration, so the field keeps a clock of its own.
    noise_clock: f64,
    /// The sub emitters' targets, resolved when the scene changes.
    subs: SubEmitters,
    /// Present while the system Simulates on GPU. It then has no
    /// `particles`: only how many there are is known here.
    gpu: Option<GpuSystem>,
}

impl Emitter {
    fn new(id: &str, owner: usize, authored: &ParticleSystem) -> Self {
        let mut emitter = Self {
            owner,
            owner_id: None,
            authored: authored.clone(),
            texture: None,
            particles: Vec::new(),
            random: Random::for_id(id),
            look_random: Random::for_look(id),
            frames: 1,
            rotates: false,
            trails: None,
            meshes: None,
            playing: false,
            start_pending: false,
            time: 0.0,
            rate_remainder: 0.0,
            constant_color: None,
            size: SizeOverLife::of(authored),
            noise_clock: 0.0,
            subs: SubEmitters::default(),
            gpu: None,
        };
        emitter.refresh_cached_fields(id);
        if authored.play_on_start {
            emitter.play();
        }
        emitter
    }

    fn refresh_cached_fields(&mut self, id: &str) {
        self.texture = self.authored.texture.as_deref().map(Arc::from);
        self.frames = self.authored.sheet_frames();
        self.rotates = self.authored.rotates();
        self.size = SizeOverLife::of(&self.authored);
        let keys = &self.authored.color_over_lifetime;
        self.constant_color = keys.first().and_then(|first| {
            keys.iter()
                .all(|key| key.color == first.color)
                .then(|| multiply_color(self.authored.start_color, first.color))
        });
        if self.authored.simulate_on_gpu {
            match &mut self.gpu {
                Some(gpu) => gpu.set(&self.authored),
                slot => *slot = Some(GpuSystem::new(Random::seed(id), &self.authored)),
            }
            // What it leaves out is kept in the scene and does nothing.
            self.particles.clear();
            (self.trails, self.meshes) = (None, None);
            return;
        }
        self.gpu = None;
        // A system turned to meshes in Play keeps what the limit allows.
        if self.authored.mesh.is_some() {
            self.particles
                .truncate(rot_scene::particles::ParticleMesh::MAX_LIVE);
        }
        self.sync_trails();
        self.meshes = Meshes::sync(self.meshes.take(), id, &self.authored, self.particles.len());
    }

    fn update_authored(&mut self, id: &str, owner: usize, authored: &ParticleSystem) {
        self.owner = owner;
        if &self.authored == authored {
            return;
        }
        if self.authored.simulation_space != authored.simulation_space {
            self.particles.clear();
            if let Some(gpu) = &mut self.gpu {
                gpu.clear();
            }
        }
        self.particles.truncate(authored.max_particles as usize);
        self.time = self.time.min(f64::from(authored.duration));
        self.authored.clone_from(authored);
        self.refresh_cached_fields(id);
    }

    /// Sizes trail storage for the authored settings once, and gives every
    /// living particle a fresh trail from where it is. Runs only when the
    /// authored system changes, never per frame.
    fn sync_trails(&mut self) {
        let Some(settings) = self.authored.trail else {
            self.trails = None;
            for particle in &mut self.particles {
                particle.trail = trails::NONE;
            }
            return;
        };
        let max_particles = self.authored.max_particles;
        let trails = match &mut self.trails {
            Some(trails) if trails.matches(settings, max_particles) => {
                trails.clear();
                trails
            }
            slot => slot.insert(Trails::new(settings, max_particles)),
        };
        for particle in &mut self.particles {
            particle.trail = trails.start(particle.position, particle.age);
        }
    }

    /// Empties the system, trails included.
    fn clear_particles(&mut self) {
        self.particles.clear();
        if let Some(trails) = &mut self.trails {
            trails.clear();
        }
        if let Some(meshes) = &mut self.meshes {
            meshes.clear();
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.clear();
        }
    }

    /// Particles that count as alive.
    fn live(&self) -> usize {
        self.gpu
            .as_ref()
            .map_or(self.particles.len(), |gpu| gpu.held() as usize)
    }

    /// Gravity and the system's own force on each particle, in its
    /// simulation space.
    fn acceleration(&self, gravity: Vec3, pose: Mat4) -> Vec3 {
        let gravity = gravity * self.authored.gravity_modifier;
        let gravity = match self.authored.simulation_space {
            SimulationSpace::Local if gravity != Vec3::ZERO => {
                let determinant = pose.determinant();
                if determinant.is_finite() && determinant != 0.0 {
                    let local = pose.inverse().transform_vector3(gravity);
                    if local.is_finite() {
                        local
                    } else {
                        Vec3::ZERO
                    }
                } else {
                    Vec3::ZERO
                }
            }
            SimulationSpace::Local | SimulationSpace::World => gravity,
        };
        // The system's own force is already in its simulation space.
        gravity + Vec3::from_array(self.authored.force)
    }

    fn play(&mut self) {
        if !self.playing {
            self.playing = true;
            self.start_pending = true;
            self.time = 0.0;
            self.rate_remainder = 0.0;
        }
    }

    fn stop(&mut self) {
        self.playing = false;
        self.start_pending = false;
    }

    /// Count crossed burst boundaries in constant work per authored burst,
    /// including the zero boundary of each loop. Large scaled steps can span
    /// many loops and counts saturate before reaching the live budget.
    fn automatic_count(&mut self, dt: f64) -> u32 {
        if !self.playing {
            return 0;
        }
        let duration = f64::from(self.authored.duration);
        let interval = if self.authored.looping {
            dt
        } else {
            dt.min(duration - self.time)
        };
        let epsilon = duration * (128.0 * f64::EPSILON);
        let end = self.time + interval;
        let (wraps, tail) = if self.authored.looping && end + epsilon >= duration {
            let wraps = ((end + epsilon) / duration).floor();
            let phase = end % duration;
            let tail = if phase + epsilon >= duration || phase <= epsilon {
                0.0
            } else {
                phase
            };
            (wraps, tail)
        } else {
            (0.0, end)
        };
        let start_pending = std::mem::take(&mut self.start_pending);
        let mut bursts = 0_u32;
        for burst in &self.authored.bursts {
            let time = f64::from(burst.time);
            let initial = start_pending && time == 0.0;
            let first = interval > 0.0
                && time > self.time + epsilon
                && (wraps > 0.0 || time <= tail + epsilon);
            let repeated = if wraps > 0.0 {
                ((wraps - 1.0) as u32).saturating_add(u32::from(time <= tail + epsilon))
            } else {
                0
            };
            let occurrences = repeated.saturating_add(u32::from(initial) + u32::from(first));
            bursts = bursts.saturating_add(occurrences.saturating_mul(burst.count));
        }
        self.time = tail;
        if !self.authored.looping && self.time + epsilon >= duration {
            self.stop();
        }

        if self.authored.emission_rate == 0.0 {
            return bursts;
        }
        let rate = self.rate_remainder + interval * f64::from(self.authored.emission_rate);
        let whole = (rate + 1e-10).floor();
        self.rate_remainder = if rate.is_finite() {
            (rate - whole).max(0.0)
        } else {
            0.0
        };
        bursts.saturating_add(whole as u32)
    }

    #[cfg(test)]
    fn integrate(&mut self, dt: f64, gravity: Vec3, pose: Mat4, collide: Option<Collide<'_>>) {
        self.integrate_recording(dt, (gravity, None), pose, collide, None, None);
    }

    /// Steps every particle. With a recorder, deaths and hits that fire one
    /// of this system's sub emitters are recorded in its space. With a hit
    /// log, every hit is logged for this system's object's scripts.
    fn integrate_recording(
        &mut self,
        dt: f64,
        (gravity, air): (Vec3, Option<&WindField>),
        pose: Mat4,
        collide: Option<Collide<'_>>,
        mut recorder: Option<&mut Recorder>,
        mut hits: Option<&mut HitLog>,
    ) {
        let clock = self.noise_clock;
        self.noise_clock += dt;
        if self.gpu.is_some() {
            self.integrate_on_gpu(dt, clock, (gravity, air), pose);
            return;
        }
        if self.particles.is_empty() || dt == 0.0 {
            return;
        }
        let noise = NoiseField::new(self.authored.noise, clock);
        let (watch_deaths, sub_hits) = match recorder {
            Some(_) => (self.subs.on_death, self.subs.on_hit),
            None => (false, false),
        };
        let watch_hits = sub_hits || hits.is_some();
        let owner = self.owner;
        let mut record = |event| match event {
            Event::Death(at) => {
                if let Some(recorder) = recorder.as_deref_mut() {
                    recorder.record(SubEmitterTrigger::Death, at);
                }
            }
            Event::Hit { at, contact } => {
                if sub_hits {
                    if let Some(recorder) = recorder.as_deref_mut() {
                        recorder.record(SubEmitterTrigger::Collision, at);
                    }
                }
                if let Some(hits) = hits.as_deref_mut() {
                    hits.record(owner, contact);
                }
            }
        };
        // A colliding system casts each particle's step against the world.
        // Local particles go to world space for the cast and back.
        let collision = self.authored.collision.zip(collide);
        let local = self.authored.simulation_space == SimulationSpace::Local;
        let to_local = (collision.is_some() && local)
            .then(|| pose.inverse())
            .filter(|inverse| inverse.is_finite());
        let motion_dt = dt.min(f64::from(f32::MAX)) as f32;
        let gravity = self.acceleration(gravity, pose);
        let velocity_delta = gravity * motion_dt;
        // With drag a tick is solved exactly, so an effect looks the same at
        // any tick rate: speed decays towards the fall speed gravity allows,
        // and the particle covers the ground that decaying speed covers.
        let drag = self.authored.drag;
        let dragged = (drag > 0.0).then(|| {
            let decay = (-drag * motion_dt).exp();
            (decay, (1.0 - decay) / drag, gravity / drag)
        });
        // Wind differs from place to place, so each particle adds its own.
        let wind = air
            .filter(|air| self.authored.wind > 0.0 && !air.is_calm())
            .and_then(|air| {
                let into = local.then(|| pose.inverse());
                into.is_none_or(|into| into.is_finite()).then(|| Blown {
                    air,
                    push: self.authored.wind * PUSH,
                    drag,
                    pose: into.map(|into| (pose, into)),
                })
            });
        let stepper = Stepper {
            wind,
            dt,
            motion_dt,
            dragged,
            velocity_delta,
            collision,
            to_local,
            local,
            pose,
            size: &self.size,
            watch_deaths,
            watch_hits,
        };
        // Without sub emitters to fire or scripts to tell, the step records
        // into nothing and compiles to the step it was before they existed.
        let (particles, trails) = (&mut self.particles, &mut self.trails);
        if let Some(meshes) = &mut self.meshes {
            particles.retain_mut(|particle| {
                let alive = stepper.step(particle, noise.as_ref(), &mut record);
                if let Some(trails) = trails {
                    follow_trail(trails, particle, alive);
                }
                meshes.keep(alive);
                alive
            });
            meshes.finish();
        } else if watch_deaths || watch_hits {
            retain_stepped(particles, trails, &stepper, noise.as_ref(), &mut record);
        } else {
            retain_stepped(particles, trails, &stepper, noise.as_ref(), &mut |_| {});
        }
    }

    fn emit(&mut self, count: u32, available: usize, pose: Mat4) -> usize {
        self.emit_at(count, available, pose, None)
    }

    /// Emits from the system's shape, placed at `at` (a world point) when
    /// given and at the system's object otherwise.
    fn emit_at(&mut self, count: u32, available: usize, pose: Mat4, at: Option<Vec3>) -> usize {
        if self.gpu.is_some() {
            // The scene check names a sub emitter that would fire this.
            return match at {
                None => self.emit_on_gpu(count, available, pose),
                Some(_) => 0,
            };
        }
        let count = (count as usize)
            .min(available)
            .min(self.authored.max_particles as usize - self.particles.len());
        let world = self.authored.simulation_space == SimulationSpace::World;
        if world && !pose.is_finite() {
            return 0;
        }
        // How far the shape moves from where the object would emit it, in
        // the system's space.
        let shift = match at {
            None => None,
            Some(at) if world => Some(at - pose.w_axis.truncate()),
            Some(at) => Some(pose.inverse().transform_point3(at)),
        };
        if shift.is_some_and(|shift| !shift.is_finite()) {
            return 0;
        }
        let random_frame = self.frames > 1 && self.authored.sheet_mode == SheetMode::Random;
        let before = self.particles.len();
        self.particles.reserve(count);
        for _ in 0..count {
            let (mut position, mut direction) = self.random.shape(self.authored.shape);
            if world {
                position = pose.transform_point3(position);
                if !position.is_finite() {
                    continue;
                }
                direction = pose.transform_vector3(direction).normalize_or_zero();
            }
            if let Some(shift) = shift {
                position += shift;
            }
            let mut particle = Particle {
                position,
                velocity: direction * self.random.range(self.authored.start_speed),
                age: 0.0,
                lifetime: self.random.range(self.authored.start_lifetime),
                size: self.random.range(self.authored.start_size),
                frame: 0,
                rotation: 0.0,
                spin: 0.0,
                trail: trails::NONE,
            };
            // Looks draw from their own stream, in this order, and only for
            // what the system uses.
            if random_frame {
                // At most 65,536 frames, so the index fits.
                particle.frame = ((self.look_random.fraction() * self.frames as f32) as u32)
                    .min(self.frames - 1) as u16;
            }
            if self.rotates {
                let authored = &self.authored;
                if authored.start_rotation != [0.0; 2] {
                    particle.rotation = self.look_random.range(authored.start_rotation);
                }
                if authored.spin != [0.0; 2] {
                    particle.spin = self.look_random.range(authored.spin);
                    if authored.random_spin_direction && self.look_random.fraction() < 0.5 {
                        particle.spin = -particle.spin;
                    }
                }
            }
            if let Some(trails) = &mut self.trails {
                particle.trail = trails.start(particle.position, 0.0);
            }
            self.particles.push(particle);
            if let Some(meshes) = &mut self.meshes {
                meshes.emitted();
            }
        }
        self.particles.len() - before
    }

    fn extract(&self, pose: Mat4, frame: &mut ParticleFrame) {
        if let Some(gpu) = &self.gpu {
            let (owner_id, texture) = (self.owner_id.clone(), self.texture.clone());
            frame.gpu.extend(gpu.frame(owner_id, texture, pose));
            return;
        }
        if self.particles.is_empty() {
            return;
        }
        let local = self.authored.simulation_space == SimulationSpace::Local;
        let center = pose.w_axis.truncate();
        if !center.is_finite() || local && !pose.is_finite() {
            return;
        }
        let start = frame.particles.len();
        let draw = |particle: &Particle| {
            let progress = particle.age as f32 / particle.lifetime;
            let position = if local {
                pose.transform_point3(particle.position)
            } else {
                particle.position
            };
            if local && !position.is_finite() {
                return None;
            }
            let color = self.constant_color.unwrap_or_else(|| {
                multiply_color(self.authored.start_color, self.color_at(progress))
            });
            Some(DrawParticle {
                position: position.to_array(),
                color,
                size: particle.size * self.size.at(progress),
            })
        };
        if let Some(meshes) = &self.meshes {
            self.extract_meshes(meshes, pose, local, draw, frame);
            return;
        }
        let sheet = self.frames > 1;
        let looks = (sheet || self.rotates).then_some(frame.looks.len());
        let trail_start = frame.trail_points.len();
        if looks.is_none() && self.trails.is_none() {
            // Plain billboards: no per-particle work or data beyond these.
            frame
                .particles
                .extend(self.particles.iter().filter_map(draw));
        } else {
            let to_world = local.then_some(pose);
            for particle in &self.particles {
                if let Some(drawn) = draw(particle) {
                    if let Some(trails) = &self.trails {
                        trails.draw(
                            particle.trail,
                            Vec3::from_array(drawn.position),
                            particle.age,
                            drawn.size,
                            drawn.color,
                            to_world,
                            &mut frame.trail_points,
                        );
                    }
                    frame.particles.push(drawn);
                    if looks.is_some() {
                        frame.looks.push(self.look(particle));
                    }
                }
            }
        }
        let trail = (frame.trail_points.len() - trail_start >= 2)
            .then_some(trail_start..frame.trail_points.len());
        let count = frame.particles.len() - start;
        if count != 0 {
            frame.systems.push(DrawParticleSystem {
                owner_id: self.owner_id.clone(),
                start,
                count,
                center: center.to_array(),
                texture: self.texture.clone(),
                blend: self.authored.blend,
                looks,
                sheet,
                trail,
                trail_picture: None,
                looped: false,
            });
        } else {
            frame.trail_points.truncate(trail_start);
        }
    }

    /// The sheet frame a particle shows now.
    fn frame(&self, particle: &Particle) -> u32 {
        let frames = self.frames;
        match self.authored.sheet_mode {
            SheetMode::Lifetime => {
                let progress = particle.age / f64::from(particle.lifetime);
                ((progress * f64::from(frames)) as u32).min(frames - 1)
            }
            SheetMode::Loop => {
                let played = particle.age * f64::from(self.authored.sheet_frame_rate);
                (played as u64 % u64::from(frames)) as u32
            }
            SheetMode::Random => u32::from(particle.frame).min(frames - 1),
        }
    }

    /// Degrees now, kept within one turn so the angle stays precise.
    fn rotation(particle: &Particle) -> f32 {
        let turned = f64::from(particle.rotation) + f64::from(particle.spin) * particle.age;
        turned.rem_euclid(360.0) as f32
    }

    fn look(&self, particle: &Particle) -> DrawLook {
        DrawLook {
            rotation: Self::rotation(particle).to_radians(),
            cell: DrawLook::cell(
                self.frame(particle),
                self.authored.sheet_columns,
                self.authored.sheet_rows,
            ),
        }
    }

    fn color_at(&self, progress: f32) -> [f32; 4] {
        let keys = &self.authored.color_over_lifetime;
        let upper = keys.partition_point(|key| key.time <= progress);
        if upper == 0 {
            return keys[0].color;
        }
        if upper == keys.len() {
            return keys[upper - 1].color;
        }
        let low = keys[upper - 1];
        let high = keys[upper];
        let fraction = (progress - low.time) / (high.time - low.time);
        std::array::from_fn(|channel| {
            low.color[channel] + (high.color[channel] - low.color[channel]) * fraction
        })
    }
}

/// Carries a particle's trail to where the step left it, or ends it.
#[inline(always)]
fn follow_trail(trails: &mut Trails, particle: &Particle, alive: bool) -> bool {
    if alive {
        trails.record(particle.trail, particle.position, particle.age);
    } else {
        trails.end(particle.trail);
    }
    alive
}

/// Steps a system's particles, keeping those still alive and their trails.
fn retain_stepped(
    particles: &mut Vec<Particle>,
    trails: &mut Option<Trails>,
    stepper: &Stepper<'_>,
    noise: Option<&NoiseField>,
    record: &mut impl FnMut(Event),
) {
    match (trails, noise) {
        (None, None) => particles.retain_mut(|particle| stepper.step(particle, None, record)),
        (None, Some(noise)) => {
            particles.retain_mut(|particle| stepper.step(particle, Some(noise), record))
        }
        (Some(trails), None) => particles.retain_mut(|particle| {
            let alive = stepper.step(particle, None, record);
            follow_trail(trails, particle, alive)
        }),
        (Some(trails), Some(noise)) => particles.retain_mut(|particle| {
            let alive = stepper.step(particle, Some(noise), record);
            follow_trail(trails, particle, alive)
        }),
    }
}

/// The wind on one system's particles.
struct Blown<'a> {
    air: &'a WindField,
    push: f32,
    drag: f32,
    /// A Local system's pose and its inverse.
    pose: Option<(Mat4, Mat4)>,
}

impl Blown<'_> {
    /// How the wind at a particle speeds it up, in its system's space.
    fn at(&self, position: Vec3) -> Vec3 {
        let at = |point: Vec3| Vec3::from_array(self.air.at(point.to_array())) * self.push;
        match &self.pose {
            Some((pose, into)) => into.transform_vector3(at(pose.transform_point3(position))),
            None => at(position),
        }
    }
}

/// One tick's settings for every particle of a system.
struct Stepper<'a> {
    wind: Option<Blown<'a>>,
    dt: f64,
    motion_dt: f32,
    dragged: Option<(f32, f32, Vec3)>,
    velocity_delta: Vec3,
    collision: Option<(rot_scene::particles::ParticleCollision, Collide<'a>)>,
    to_local: Option<Mat4>,
    local: bool,
    pose: Mat4,
    size: &'a SizeOverLife,
    watch_deaths: bool,
    watch_hits: bool,
}

impl Stepper<'_> {
    /// Steps one particle; false when it ends. `noise` is a separate
    /// argument so each caller inlines a step with or without it, and a
    /// system without noise pays nothing for it.
    #[inline(always)]
    fn step(
        &self,
        particle: &mut Particle,
        noise: Option<&NoiseField>,
        record: &mut impl FnMut(Event),
    ) -> bool {
        particle.age += self.dt;
        let lifetime = f64::from(particle.lifetime);
        if particle.age + lifetime * (128.0 * f64::EPSILON) >= lifetime {
            if self.watch_deaths {
                record(Event::Death(particle.position));
            }
            return false;
        }
        let from = particle.position;
        let (mut dragged, mut velocity_delta) = (self.dragged, self.velocity_delta);
        if let Some(wind) = &self.wind {
            let push = wind.at(from);
            velocity_delta += push * self.motion_dt;
            if let Some((_, _, terminal)) = &mut dragged {
                *terminal += push / wind.drag;
            }
        }
        match dragged {
            None => {
                particle.velocity += velocity_delta;
                particle.position += particle.velocity * self.motion_dt;
            }
            Some((decay, reach, terminal)) => {
                let excess = particle.velocity - terminal;
                particle.position += excess * reach + terminal * self.motion_dt;
                particle.velocity = excess * decay + terminal;
            }
        }
        // A drift through the field, before the cast so it cannot carry
        // a particle through a wall. Velocity is left alone.
        if let Some(noise) = noise {
            particle.position += noise.drift(from) * self.motion_dt;
        }
        if let Some((settings, collide)) = self.collision {
            let (start, end) = match self.to_local {
                Some(_) => (
                    self.pose.transform_point3(from),
                    self.pose.transform_point3(particle.position),
                ),
                None if self.local => return particle.position.is_finite(),
                None => (from, particle.position),
            };
            // The part of the drawn billboard that collides reaches this
            // far from the centre, so the cast runs that much further.
            let progress = (particle.age / lifetime) as f32;
            let radius = particle.size * self.size.at(progress) * 0.5 * settings.radius_scale;
            let step = end - start;
            let Some(direction) = step.try_normalize() else {
                return particle.position.is_finite();
            };
            if let Some(contact) = collide(start, end + direction * radius) {
                let Contact { point, normal, .. } = contact;
                // Rest where the edge meets the surface, just off it so the
                // next step starts outside: back along the step until the
                // centre is a radius from the surface, and never behind
                // where the step began.
                let facing = (-direction.dot(normal)).max(0.2);
                let back = ((radius + SKIN) / facing).min(point.distance(start));
                let rest = point - direction * back;
                let velocity = match self.to_local {
                    Some(_) => self.pose.transform_vector3(particle.velocity),
                    None => particle.velocity,
                };
                let bounced = (velocity - 2.0 * velocity.dot(normal) * normal) * settings.bounce;
                (particle.position, particle.velocity) = match self.to_local {
                    Some(inverse) => (
                        inverse.transform_point3(rest),
                        inverse.transform_vector3(bounced),
                    ),
                    None => (rest, bounced),
                };
                if self.watch_hits {
                    record(Event::Hit {
                        at: particle.position,
                        contact,
                    });
                }
                particle.age += lifetime * f64::from(settings.lifetime_loss);
                if particle.age + lifetime * (128.0 * f64::EPSILON) >= lifetime {
                    if self.watch_deaths {
                        record(Event::Death(particle.position));
                    }
                    return false;
                }
            }
        }
        particle.position.is_finite()
    }
}

fn multiply_color(first: [f32; 4], second: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|channel| first[channel] * second[channel])
}

/// Particle frames are shared across threads. Retain the high-water capacity
/// of a few frames and reuse only storage no consumer still holds.
const FRAME_POOL_SIZE: usize = 4;

#[derive(Clone, Debug, Default)]
pub(super) struct ParticleRuntime {
    emitters: BTreeMap<String, Emitter>,
    ribbons: ribbons::Ribbons,
    playing: Option<Arc<BTreeSet<String>>>,
    scene: Weak<ComponentScene>,
    poses: Weak<Vec<DMat4>>,
    frame: Option<Arc<ParticleFrame>>,
    frames: Vec<Arc<ParticleFrame>>,
    sub_events: Recorder,
    hits: HitLog,
    mesh_limit: LimitWarning,
    left_out: gpu::LeftOut,
    gpu_limit: gpu::LimitWarning,
}

impl ParticleRuntime {
    pub(super) fn new(scene: &Arc<ComponentScene>, hierarchy: &ObjectHierarchy) -> Self {
        let mut runtime = Self::default();
        runtime.sync(scene, hierarchy);
        runtime
    }

    pub(super) fn playing(&self) -> Option<Arc<BTreeSet<String>>> {
        self.playing.clone()
    }

    /// What scripts set on ribbons, for scripts to read back.
    pub(super) fn ribbon_states(&self) -> Option<Arc<RibbonStates>> {
        self.ribbons.states()
    }

    /// The Console warning for ribbons beyond the scene limit, once.
    pub(super) fn take_warning(&mut self) -> Option<String> {
        self.ribbons
            .take_warning()
            .or_else(|| self.sub_events.take_warning())
            .or_else(|| self.hits.take_warning())
            .or_else(|| self.mesh_limit.take())
            .or_else(|| self.left_out.take())
            .or_else(|| self.gpu_limit.take())
    }

    fn sync(&mut self, scene: &Arc<ComponentScene>, hierarchy: &ObjectHierarchy) -> bool {
        if std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene)) {
            return false;
        }
        self.scene = Arc::downgrade(scene);
        let mut previous = std::mem::take(&mut self.emitters);
        let mut ribbons = self.ribbons.begin_sync();
        for (owner, object) in scene.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] {
                continue;
            }
            for component in &object.components {
                if !component.enabled {
                    continue;
                }
                let authored = match &component.kind {
                    Component::ParticleSystem(authored) => authored,
                    Component::LineRenderer(line) => {
                        ribbons.line(&component.id, owner, object, line);
                        continue;
                    }
                    Component::TrailRenderer(trail) => {
                        ribbons.trail(&component.id, owner, object, trail);
                        continue;
                    }
                    _ => continue,
                };
                let mut emitter = if let Some(mut retained) = previous.remove(&component.id) {
                    retained.update_authored(&component.id, owner, authored);
                    retained
                } else {
                    Emitter::new(&component.id, owner, authored)
                };
                if emitter.owner_id.as_deref() != Some(object.id.as_str()) {
                    emitter.owner_id = Some(object.id.as_str().into());
                }
                set_playing(&mut self.playing, &component.id, emitter.playing);
                self.emitters.insert(component.id.clone(), emitter);
            }
        }
        for removed in previous.keys() {
            set_playing(&mut self.playing, removed, false);
        }
        self.ribbons.finish_sync(ribbons);
        sub_emitters::resolve(&mut self.emitters, scene, |index| {
            hierarchy.effectively_enabled[index]
        });
        self.left_out.sync(scene, &self.emitters);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn advance(
        &mut self,
        scene: &Arc<ComponentScene>,
        hierarchy: &ObjectHierarchy,
        poses: &Arc<Vec<DMat4>>,
        dt: f64,
        commands: &[Command],
        collide: Option<Collide<'_>>,
        air: Option<&WindField>,
        listeners: &[usize],
    ) -> Option<Arc<ParticleFrame>> {
        let scene_changed = self.sync(scene, hierarchy);
        let poses_changed = !std::ptr::eq(self.poses.as_ptr(), Arc::as_ptr(poses));
        if poses_changed {
            self.poses = Arc::downgrade(poses);
        }
        self.advance_emitters(
            poses,
            scene.gravity,
            dt,
            commands,
            scene_changed || poses_changed,
            collide,
            air,
            listeners,
        )
    }

    /// Lets go of the published frame. A frame nobody shows does not keep an
    /// ended system's particles on the graphics card either.
    fn drop_frame(&mut self) {
        self.frame = None;
        for frame in self.frames.iter_mut().filter_map(Arc::get_mut) {
            frame.gpu.clear();
        }
    }

    /// Whether a system the next [`Self::advance`] steps takes wind.
    pub(super) fn feels_wind(
        &mut self,
        scene: &Arc<ComponentScene>,
        hierarchy: &ObjectHierarchy,
    ) -> bool {
        self.sync(scene, hierarchy);
        self.blows()
    }

    fn blows(&self) -> bool {
        self.emitters
            .values()
            .any(|emitter| emitter.authored.wind > 0.0)
    }

    /// Some enabled system collides, so its hits may reach scripts.
    pub(super) fn collides(&self) -> bool {
        self.emitters
            .values()
            .any(|emitter| emitter.authored.collision.is_some() && emitter.gpu.is_none())
    }

    /// The hits scripts hear next, and how many were dropped this Play.
    pub(crate) fn hit_log(&self) -> &HitLog {
        &self.hits
    }

    /// `listeners` are the scene indices, in order, of objects whose scripts
    /// define `on_particle_hit`; only their colliding systems log hits.
    #[allow(clippy::too_many_arguments)]
    fn advance_emitters(
        &mut self,
        poses: &[DMat4],
        gravity: Option<[f32; 3]>,
        dt: f64,
        commands: &[Command],
        redraw: bool,
        collide: Option<Collide<'_>>,
        air: Option<&WindField>,
        listeners: &[usize],
    ) -> Option<Arc<ParticleFrame>> {
        if self.emitters.is_empty() && self.ribbons.is_empty() {
            self.drop_frame();
            return None;
        }
        let gravity = Vec3::from_array(gravity.unwrap_or([0.0, -9.81, 0.0]));
        let mut budget = Budget::default();
        self.sub_events.begin_tick();
        // Hits are kept until the next tick that steps, whose scripts hear them.
        if dt > 0.0 {
            self.hits.begin_tick();
        }
        for emitter in self.emitters.values_mut() {
            if let Some(gpu) = &mut emitter.gpu {
                gpu.begin();
            }
            if dt > 0.0 {
                let pose = poses[emitter.owner].as_mat4();
                let heard = emitter.gpu.is_none()
                    && collide.is_some()
                    && emitter.authored.collision.is_some()
                    && listeners.binary_search(&emitter.owner).is_ok();
                emitter.integrate_recording(
                    dt,
                    (gravity, air),
                    pose,
                    collide,
                    Some(&mut self.sub_events),
                    heard.then_some(&mut self.hits),
                );
                let local = emitter.authored.simulation_space == SimulationSpace::Local;
                self.sub_events
                    .finish_system(&emitter.subs, local.then_some(pose));
            }
            budget.add(emitter);
        }
        let mut emitted = false;
        // Sub emitters fire once every system has stepped, in a fixed order.
        for pending in self.sub_events.pending.drain(..) {
            let Some(target) = self.emitters.get_mut(&*pending.target) else {
                continue;
            };
            let room = budget.room(target, pending.count);
            let spawned = target.emit_at(
                pending.count,
                room,
                poses[target.owner].as_mat4(),
                Some(pending.at),
            );
            budget.spend(target, spawned);
            emitted |= spawned != 0;
        }
        // A script's ribbon change redraws even in a callback with no time step.
        let mut ribbons_changed = false;
        for command in commands {
            if let Some(changed) = self.ribbons.apply(command) {
                ribbons_changed |= changed;
                continue;
            }
            let Some(emitter) = self.emitters.get_mut(&command.id) else {
                continue;
            };
            match command.action {
                Action::Play => emitter.play(),
                Action::Stop => emitter.stop(),
                Action::Restart => {
                    emitter.stop();
                    emitter.clear_particles();
                    emitter.play();
                }
                Action::Clear => {
                    emitter.stop();
                    emitter.clear_particles();
                }
                Action::Emit(count) => {
                    let room = budget.room(emitter, count);
                    let spawned = emitter.emit(count, room, poses[emitter.owner].as_mat4());
                    budget.spend(emitter, spawned);
                    emitted |= spawned != 0;
                }
                Action::LinePoints(_)
                | Action::LinePoint(..)
                | Action::TrailEmitting(_)
                | Action::RibbonWidth(_)
                | Action::RibbonColor(_)
                | Action::RibbonOffset(_)
                | Action::TrailClear => {}
            }
            set_playing(&mut self.playing, &command.id, emitter.playing);
        }
        if ribbons_changed {
            self.ribbons.refresh_states();
        }
        let trailing = self.ribbons.trailing();
        self.ribbons.advance(dt, poses);
        for (id, emitter) in &mut self.emitters {
            let was_playing = emitter.playing;
            let count = emitter.automatic_count(dt);
            if count != 0 {
                let room = budget.room(emitter, count);
                let spawned = emitter.emit(count, room, poses[emitter.owner].as_mat4());
                budget.spend(emitter, spawned);
                emitted |= spawned != 0;
            }
            if was_playing != emitter.playing {
                set_playing(&mut self.playing, id, emitter.playing);
            }
        }

        self.mesh_limit.reached |= budget.full;
        self.gpu_limit.reached |= budget.gpu_full;
        if budget.live() == 0 && self.ribbons.is_empty() {
            self.drop_frame();
        } else if emitted || redraw || dt > 0.0 || ribbons_changed || trailing {
            self.drop_frame();
            let mut transient = None;
            let frame = spare_frame(&mut self.frames, &mut transient);
            let buffer = Arc::get_mut(frame).expect("frame is not shared");
            buffer.particles.reserve(budget.billboards());
            for emitter in self.emitters.values() {
                emitter.extract(poses[emitter.owner].as_mat4(), buffer);
            }
            self.ribbons.extract(poses, buffer);
            if !buffer.particles.is_empty()
                || !buffer.systems.is_empty()
                || !buffer.mesh_systems.is_empty()
                || !buffer.gpu.is_empty()
            {
                self.frame = Some(Arc::clone(frame));
            }
        }
        self.frame.clone()
    }
}

/// An empty frame to publish: one of `frames` that nobody shows any more, or
/// a new one, which goes into `transient` when the pool is full.
fn spare_frame<'a>(
    frames: &'a mut Vec<Arc<ParticleFrame>>,
    transient: &'a mut Option<Arc<ParticleFrame>>,
) -> &'a mut Arc<ParticleFrame> {
    let spare = (frames.iter_mut()).position(|frame| Arc::get_mut(frame).is_some());
    let Some(index) = spare else {
        if frames.len() < FRAME_POOL_SIZE {
            frames.push(Arc::default());
            return frames.last_mut().expect("just inserted a frame");
        }
        return transient.insert(Arc::default());
    };
    let frame = &mut frames[index];
    let buffer = Arc::get_mut(frame).expect("frame is not shared");
    // Every list is named, so a new one has to be emptied here.
    let ParticleFrame {
        particles,
        systems,
        looks,
        trail_points,
        trail_alongs,
        meshes,
        mesh_systems,
        gpu,
    } = buffer;
    particles.clear();
    systems.clear();
    looks.clear();
    trail_points.clear();
    trail_alongs.clear();
    meshes.clear();
    mesh_systems.clear();
    gpu.clear();
    frame
}

/// A disposable Scene-view simulation for one selected object's systems
/// and the systems their sub emitters target. This uses the same emitters
/// and frame publication as the game runtime.
pub struct ParticlePreview {
    runtime: ParticleRuntime,
    pose: Option<DMat4>,
    /// For [`Self::for_object`]: the scene index of each emitter owner, the
    /// selected object first, and the poses last drawn with.
    objects: Vec<usize>,
    poses: Vec<DMat4>,
}

/// The systems a preview of `object` simulates: its own enabled systems,
/// then those their sub emitters target, and theirs in turn, each once.
fn preview_plan<'a>(
    scene: &'a ComponentScene,
    object: usize,
    active: &impl Fn(usize) -> bool,
) -> Vec<(usize, &'a ComponentInstance)> {
    let Some(selected) = scene.objects.get(object) else {
        return Vec::new();
    };
    let mut plan: Vec<(usize, &ComponentInstance)> = selected
        .components
        .iter()
        .filter(|component| {
            component.enabled && matches!(component.kind, Component::ParticleSystem(_))
        })
        .map(|component| (object, component))
        .collect();
    if plan.iter().all(|(_, component)| {
        !matches!(&component.kind, Component::ParticleSystem(system) if !system.sub_emitters.is_empty())
    }) {
        return plan;
    }
    let systems = sub_emitters::first_systems(scene, active);
    let mut next = 0;
    while next < plan.len() {
        let Component::ParticleSystem(system) = &plan[next].1.kind else {
            unreachable!("the plan holds Particle Systems");
        };
        next += 1;
        for sub in &system.sub_emitters {
            let Some(&target) = systems.get(sub.target.as_str()) else {
                continue;
            };
            if plan.iter().any(|(_, component)| component.id == target) {
                continue;
            }
            let Some(index) = scene
                .objects
                .iter()
                .position(|object| object.id == sub.target)
            else {
                continue;
            };
            let component = scene.objects[index]
                .components
                .iter()
                .find(|component| component.id == target)
                .expect("the first system was found on this object");
            plan.push((index, component));
        }
    }
    plan
}

impl ParticlePreview {
    pub fn new(components: &[ComponentInstance]) -> Option<Self> {
        let mut runtime = ParticleRuntime::default();
        for component in components.iter().filter(|component| component.enabled) {
            if let Component::ParticleSystem(authored) = &component.kind {
                let mut emitter = Emitter::new(&component.id, 0, authored);
                emitter.play();
                set_playing(&mut runtime.playing, &component.id, true);
                runtime.emitters.insert(component.id.clone(), emitter);
            }
        }
        (!runtime.emitters.is_empty()).then_some(Self {
            runtime,
            pose: None,
            objects: Vec::new(),
            poses: Vec::new(),
        })
    }

    /// Previews the systems on `object` and the systems their sub emitters
    /// target, so a rocket and its burst play together. `active` says
    /// whether the object at a scene index is enabled with its parents.
    /// Advance it with [`Self::advance_objects`].
    pub fn for_object(
        scene: &ComponentScene,
        object: usize,
        active: impl Fn(usize) -> bool,
    ) -> Option<Self> {
        let plan = preview_plan(scene, object, &active);
        let mut runtime = ParticleRuntime::default();
        let mut objects = Vec::new();
        for (index, component) in plan {
            let Component::ParticleSystem(authored) = &component.kind else {
                continue;
            };
            let owner = objects
                .iter()
                .position(|&known| known == index)
                .unwrap_or_else(|| {
                    objects.push(index);
                    objects.len() - 1
                });
            let mut emitter = Emitter::new(&component.id, owner, authored);
            // The selected object's systems always play; targets play as
            // they would in Play.
            if owner == 0 {
                emitter.play();
            }
            set_playing(&mut runtime.playing, &component.id, emitter.playing);
            runtime.emitters.insert(component.id.clone(), emitter);
        }
        if runtime.emitters.is_empty() {
            return None;
        }
        sub_emitters::resolve(&mut runtime.emitters, scene, active);
        Some(Self {
            runtime,
            pose: None,
            objects,
            poses: Vec::new(),
        })
    }

    /// The scene indices whose world poses [`Self::advance_objects`] takes,
    /// in that order.
    pub fn objects(&self) -> &[usize] {
        &self.objects
    }

    /// The preview [`Self::for_object`] would build now is this one.
    pub fn matches_object(
        &self,
        scene: &ComponentScene,
        object: usize,
        active: impl Fn(usize) -> bool,
    ) -> bool {
        let plan = preview_plan(scene, object, &active);
        plan.len() == self.runtime.emitters.len()
            && plan.iter().all(|(index, component)| {
                let Component::ParticleSystem(authored) = &component.kind else {
                    return false;
                };
                self.runtime
                    .emitters
                    .get(&component.id)
                    .is_some_and(|emitter| {
                        &emitter.authored == authored
                            && self.objects.get(emitter.owner) == Some(index)
                    })
            })
    }

    pub fn matches(&self, components: &[ComponentInstance]) -> bool {
        let mut count = 0;
        for component in components.iter().filter(|component| component.enabled) {
            if let Component::ParticleSystem(authored) = &component.kind {
                count += 1;
                if !self
                    .runtime
                    .emitters
                    .get(&component.id)
                    .is_some_and(|emitter| &emitter.authored == authored)
                {
                    return false;
                }
            }
        }
        count == self.runtime.emitters.len()
    }

    pub fn active(&self) -> bool {
        self.runtime.frame.is_some()
            || self.runtime.emitters.values().any(|emitter| {
                emitter.playing
                    && (emitter.authored.emission_rate > 0.0 || !emitter.authored.bursts.is_empty())
            })
    }

    pub fn restart(&mut self) {
        for (id, emitter) in &mut self.runtime.emitters {
            emitter.clear_particles();
            emitter.random = Random::for_id(id);
            emitter.look_random = Random::for_look(id);
            emitter.noise_clock = 0.0;
            if let Some(meshes) = &mut emitter.meshes {
                meshes.restart();
            }
            if let Some(gpu) = &mut emitter.gpu {
                gpu.restart();
            }
            emitter.stop();
            if emitter.owner == 0 || emitter.authored.play_on_start {
                emitter.play();
            }
            set_playing(&mut self.runtime.playing, id, emitter.playing);
        }
        self.runtime.sub_events.reset();
        self.runtime.frame = None;
        self.pose = None;
        self.poses.clear();
    }

    pub fn advance(
        &mut self,
        pose: DMat4,
        gravity: Option<[f32; 3]>,
        dt: f64,
    ) -> Option<Arc<ParticleFrame>> {
        let pose_changed = self.pose.replace(pose) != Some(pose);
        self.runtime
            // Without a scene, there is nothing to hit.
            .advance_emitters(&[pose], gravity, dt, &[], pose_changed, None, None, &[])
    }

    /// Some previewed system takes wind, so the preview needs the scene's.
    pub fn feels_wind(&self) -> bool {
        self.runtime.blows()
    }

    /// Some previewed system collides, so the preview needs the scene's
    /// colliders: see [`PreviewColliders`].
    pub fn collides(&self) -> bool {
        self.runtime.collides()
    }

    /// Advances a preview from [`Self::for_object`]; `poses` are the world
    /// poses of [`Self::objects`], in order. Colliding systems hit the
    /// solid colliders in `colliders` and drift in `air`, as in Play.
    pub fn advance_objects(
        &mut self,
        poses: &[DMat4],
        gravity: Option<[f32; 3]>,
        dt: f64,
        colliders: Option<&PreviewColliders>,
        air: Option<&WindField>,
    ) -> Option<Arc<ParticleFrame>> {
        assert_eq!(poses.len(), self.objects.len().max(1), "a pose per object");
        let poses_changed = self.poses != poses;
        if poses_changed {
            self.poses.clear();
            self.poses.extend_from_slice(poses);
        }
        let physics = colliders.and_then(|colliders| colliders.physics.as_ref());
        let collide = |from: Vec3, to: Vec3| particle_contact(physics?, from, to);
        self.runtime.advance_emitters(
            poses,
            gravity,
            dt,
            &[],
            poses_changed,
            physics.is_some().then_some(&collide),
            air,
            &[],
        )
    }
}

/// A scene's colliders as authored, for the Scene view's particle preview:
/// bodies stay where the scene places them and nothing steps.
pub struct PreviewColliders {
    physics: Option<crate::physics::PhysicsState>,
}

impl PreviewColliders {
    /// Builds every enabled collider of `scene`. Rebuild it when a collider
    /// or a transform changes; it never changes by itself.
    pub fn build(scene: &ComponentScene, meshes: &crate::CollisionMeshes) -> Result<Self, String> {
        let authored = crate::nav_preview::authored(scene, meshes, &|| Ok(()))?;
        Ok(Self {
            physics: authored.physics,
        })
    }
}

/// What a particle's step from `from` to `to` hits first among solid
/// colliders, ignoring sensors: the one rule Play and the preview share.
pub(crate) fn particle_contact(
    physics: &crate::physics::PhysicsState,
    from: Vec3,
    to: Vec3,
) -> Option<Contact> {
    let step = to - from;
    let length = step.length();
    if !step.is_finite() || length <= 1e-6 || !from.is_finite() {
        return None;
    }
    let hit = physics
        .raycast(
            from.as_dvec3().to_array(),
            step.as_dvec3().to_array(),
            f64::from(length),
            crate::physics::PhysicsQueryFilter::default(),
            true,
        )
        .ok()??;
    (!hit.is_sensor).then(|| Contact {
        point: glam::DVec3::from_array(hit.point).as_vec3(),
        normal: glam::DVec3::from_array(hit.normal).as_vec3(),
        object: hit.owner_index,
    })
}

fn set_playing(states: &mut Option<Arc<BTreeSet<String>>>, id: &str, playing: bool) {
    if playing {
        let states = states.get_or_insert_with(Arc::default);
        if !states.contains(id) {
            Arc::make_mut(states).insert(id.to_owned());
        }
    } else if let Some(set) = states {
        if set.contains(id) {
            Arc::make_mut(set).remove(id);
            if set.is_empty() {
                *states = None;
            }
        }
    }
}

#[cfg(test)]
mod unchanged_tests;

#[cfg(test)]
mod look_tests;

#[cfg(test)]
mod trail_tests;

#[cfg(test)]
mod noise_sub_tests;

#[cfg(test)]
mod ribbon_tests;

#[cfg(test)]
mod hit_tests;

#[cfg(test)]
mod mesh_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Limits, LiveComponentPatch, Runtime};
    use rot_scene::{
        component_scene::{ComponentInstance, ObjectNode, RigidBodyType},
        particles::{Burst, ColorKey},
        ColliderRole, ColliderShape, Scene, Session, Transform,
    };
    use std::time::Instant;

    fn object(id: &str, components: Vec<ComponentInstance>) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            transform: Transform::default(),
            components,
        }
    }

    fn instance(id: &str, system: ParticleSystem) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::ParticleSystem(system),
        }
    }

    fn scene(systems: Vec<ComponentInstance>) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("particle-test")).unwrap())
                .unwrap();
        scene.objects.push(object("emitter", systems));
        scene
    }

    fn frame(runtime: &Runtime) -> &Arc<ParticleFrame> {
        runtime
            .draw_frame()
            .particles()
            .expect("particle frame exists")
    }

    fn burst(count: u32) -> ParticleSystem {
        ParticleSystem {
            bursts: vec![Burst { time: 0.0, count }],
            emission_rate: 0.0,
            shape: ParticleShape::Box { size: [0.0; 3] },
            start_speed: [0.0; 2],
            ..Default::default()
        }
    }

    #[test]
    fn particle_rng_matches_lua_random_and_seed() {
        let lua = mlua::Lua::new_with(mlua::StdLib::MATH, mlua::LuaOptions::default()).unwrap();
        let values: mlua::Function = lua.load(
            "math.randomseed(123, 456); return function() return math.random(0), math.random() end",
        ).eval().unwrap();
        let mut random = Random::new(123, 456);
        for _ in 0..32 {
            let (bits, fraction): (i64, f64) = values.call(()).unwrap();
            assert_eq!(bits as u64, random.next());
            assert_eq!(
                fraction,
                (random.next() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
            );
        }
    }

    #[test]
    fn particle_static_tick_emits_at_rate_and_replays_the_same_seed() {
        let system = ParticleSystem {
            duration: 2.0,
            looping: false,
            emission_rate: 20.0,
            ..Default::default()
        };
        let scene = scene(vec![instance("sparks", system)]);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut first = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..120 {
            engine.step(&mut first).unwrap();
        }
        let mut second = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..120 {
            engine.step(&mut second).unwrap();
        }
        assert_eq!(frame(&first).particles.len(), 40);
        assert_eq!(frame(&first).particles, frame(&second).particles);

        let held = Arc::clone(frame(&first));
        let original = held.particles[0];
        for _ in 0..2 {
            engine.step(&mut first).unwrap();
        }
        let allocations = |runtime: &Runtime| {
            runtime
                .component_world
                .as_ref()
                .unwrap()
                .particles
                .frames
                .iter()
                .map(|frame| frame.particles.as_ptr())
                .collect::<Vec<_>>()
        };
        let warmed = allocations(&first);
        for _ in 0..2 {
            engine.step(&mut first).unwrap();
        }
        assert_eq!(allocations(&first), warmed);
        assert_eq!(held.particles[0], original);
    }

    #[test]
    fn particle_bursts_cross_zero_and_wrap_boundaries_once() {
        let mut emitter = Emitter::new(
            "sparks",
            0,
            &ParticleSystem {
                duration: 1.0,
                emission_rate: 0.0,
                bursts: vec![
                    Burst {
                        time: 0.0,
                        count: 2,
                    },
                    Burst {
                        time: 0.75,
                        count: 3,
                    },
                    Burst {
                        time: 1.0,
                        count: 5,
                    },
                ],
                ..Default::default()
            },
        );
        assert_eq!(emitter.automatic_count(0.0), 2);
        assert_eq!(emitter.automatic_count(0.5), 0);
        assert_eq!(emitter.automatic_count(0.25), 3);
        assert_eq!(emitter.automatic_count(0.25), 7);
        assert_eq!(emitter.automatic_count(2.0), 20);
        assert_eq!(emitter.automatic_count(1e100), u32::MAX);
        assert!(emitter.time.is_finite());

        emitter.stop();
        emitter.authored.looping = false;
        emitter.play();
        assert_eq!(emitter.automatic_count(2.0), 10);
        assert_eq!(emitter.automatic_count(0.1), 0);
        assert!(!emitter.playing);
    }

    #[test]
    fn particle_capacity_lifetime_and_immutable_frames() {
        let scene = scene(vec![instance(
            "sparks",
            ParticleSystem {
                max_particles: 2,
                start_lifetime: [0.25; 2],
                color_over_lifetime: vec![
                    ColorKey {
                        time: 0.0,
                        color: [1.0; 4],
                    },
                    ColorKey {
                        time: 1.0,
                        color: [0.0; 4],
                    },
                ],
                size_over_lifetime: [1.0, 0.0],
                ..burst(MAX_EMIT_COUNT)
            },
        )]);
        let mut engine = Engine::new(Limits {
            fixed_dt: 0.1,
            ..Limits::default()
        })
        .unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let reset = Arc::clone(frame(&runtime));
        assert_eq!(reset.particles.len(), 2);
        engine.step(&mut runtime).unwrap();
        let stepped = frame(&runtime);
        assert_eq!(stepped.particles.len(), 2);
        assert!((stepped.particles[0].color[3] - 0.6).abs() < 1e-6);
        assert!((stepped.particles[0].size - 0.6).abs() < 1e-6);
        assert_eq!(reset.particles[0].size, 1.0);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut runtime).unwrap();
        assert!(runtime.draw_frame().particles().is_none());
    }

    #[test]
    fn particle_local_space_follows_parent_and_world_space_keeps_spawn_pose() {
        let mut scene = scene(vec![
            instance("local", burst(1)),
            instance(
                "world",
                ParticleSystem {
                    simulation_space: SimulationSpace::World,
                    ..burst(1)
                },
            ),
        ]);
        scene.objects[0].parent = Some("parent".into());
        scene.objects.push(object("parent", Vec::new()));
        scene.objects[1].transform.translation = [3.0, 0.0, 0.0];
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(frame(&runtime).particles[0].position, [3.0, 0.0, 0.0]);
        assert_eq!(frame(&runtime).particles[1].position, [3.0, 0.0, 0.0]);
        let patch = LiveComponentPatch {
            transforms: [(
                "parent".into(),
                Transform {
                    translation: [8.0, 0.0, 0.0],
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        };
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        assert_eq!(frame(&runtime).particles[0].position, [8.0, 0.0, 0.0]);
        assert_eq!(frame(&runtime).particles[1].position, [3.0, 0.0, 0.0]);
        assert_eq!(frame(&runtime).systems[1].start, 1);
        assert_eq!(frame(&runtime).systems[1].count, 1);
        assert_eq!(runtime.tick(), 0);

        let patch = LiveComponentPatch {
            object_enabled: [("parent".into(), false)].into(),
            ..Default::default()
        };
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        assert!(runtime.draw_frame().particles().is_none());
    }

    #[test]
    fn particle_physics_only_tick_advances_and_uses_the_committed_body_pose() {
        let mut scene = scene(vec![instance(
            "sparks",
            ParticleSystem {
                emission_rate: 60.0,
                ..burst(1)
            },
        )]);
        scene.objects[0].transform.translation = [0.0, 10.0, 0.0];
        scene.objects[0].components.extend([
            ComponentInstance {
                id: "body".into(),
                enabled: true,
                kind: Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                    gravity_scale: 1.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: false,
                    wind: 0.0,
                },
            },
            ComponentInstance {
                id: "collider".into(),
                enabled: true,
                kind: Component::Collider {
                    role: ColliderRole::Blocker,
                    offset: [0.0; 3],
                    shape: ColliderShape::Sphere { radius: 0.5 },
                    friction: 0.5,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            },
        ]);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(frame(&runtime).particles.len(), 1);
        engine.step(&mut runtime).unwrap();
        let frame = frame(&runtime);
        assert_eq!(frame.particles.len(), 2);
        assert!(frame.systems[0].center[1] < 10.0);
        assert_eq!(frame.particles[0].position, frame.systems[0].center);
    }

    /// One particle dropped from two units above a floor whose top is at 0.
    fn drop_scene(
        collision: Option<rot_scene::particles::ParticleCollision>,
        space: SimulationSpace,
        floor: ColliderRole,
    ) -> ComponentScene {
        let mut scene = scene(vec![instance(
            "sparks",
            ParticleSystem {
                gravity_modifier: 1.0,
                simulation_space: space,
                start_lifetime: [4.0; 2],
                collision,
                ..burst(1)
            },
        )]);
        scene.objects[0].transform.translation = [0.0, 2.0, 0.0];
        let mut ground = object(
            "floor",
            vec![ComponentInstance {
                id: "floor-collider".into(),
                enabled: true,
                kind: Component::Collider {
                    role: floor,
                    offset: [0.0; 3],
                    shape: ColliderShape::Box {
                        half_extents: [5.0, 0.5, 5.0],
                    },
                    friction: 0.5,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            }],
        );
        ground.transform.translation = [0.0, -0.5, 0.0];
        scene.objects.push(ground);
        scene
    }

    /// The particle's height after each of 120 ticks; `None` once it is gone.
    fn heights(scene: &ComponentScene) -> Vec<Option<f32>> {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        (0..120)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                runtime
                    .draw_frame()
                    .particles()
                    .and_then(|frame| frame.particles.first().map(|p| p.position[1]))
            })
            .collect()
    }

    fn collision(
        bounce: f32,
        lifetime_loss: f32,
    ) -> Option<rot_scene::particles::ParticleCollision> {
        Some(rot_scene::particles::ParticleCollision {
            bounce,
            lifetime_loss,
            // The centre collides, unless a test asks for a radius.
            radius_scale: 0.0,
        })
    }

    #[test]
    fn particles_without_collision_fall_through_a_floor() {
        let scene = drop_scene(None, SimulationSpace::World, ColliderRole::Blocker);
        assert!(heights(&scene)[119].unwrap() < -5.0);
    }

    #[test]
    fn colliding_particles_bounce_off_a_floor_and_never_pass_it() {
        let scene = drop_scene(
            collision(1.0, 0.0),
            SimulationSpace::World,
            ColliderRole::Blocker,
        );
        let heights: Vec<f32> = heights(&scene).into_iter().map(Option::unwrap).collect();
        assert!(heights.iter().all(|y| *y >= 0.0), "{heights:?}");
        let first_hit = heights
            .iter()
            .position(|y| *y < 0.01)
            .expect("it reached the floor");
        // With every bit of speed kept it climbs most of the way back.
        let after = heights[first_hit..first_hit + 45]
            .iter()
            .copied()
            .fold(0.0, f32::max);
        assert!(after > 1.5, "{after}");
    }

    #[test]
    fn colliding_particles_without_bounce_rest_on_the_floor() {
        let scene = drop_scene(
            collision(0.0, 0.0),
            SimulationSpace::World,
            ColliderRole::Blocker,
        );
        let heights = heights(&scene);
        for height in &heights[60..] {
            let height = height.unwrap();
            assert!((0.0..0.01).contains(&height), "{height}");
        }
    }

    #[test]
    fn a_hit_that_costs_the_whole_lifetime_ends_the_particle_there() {
        let scene = drop_scene(
            collision(0.5, 1.0),
            SimulationSpace::World,
            ColliderRole::Blocker,
        );
        let heights = heights(&scene);
        let gone = heights.iter().position(Option::is_none).expect("it ends");
        assert!((30..50).contains(&gone), "about 0.64 s of falling: {gone}");
        assert!(heights[gone - 1].unwrap() > 0.0);
        assert!(heights[gone..].iter().all(Option::is_none));
    }

    #[test]
    fn half_the_lifetime_per_hit_ends_the_particle_on_the_second_hit() {
        let free = heights(&drop_scene(
            collision(1.0, 0.0),
            SimulationSpace::World,
            ColliderRole::Blocker,
        ));
        let costly = heights(&drop_scene(
            collision(1.0, 0.5),
            SimulationSpace::World,
            ColliderRole::Blocker,
        ));
        assert!(free.iter().all(Option::is_some));
        let gone = costly.iter().position(Option::is_none).expect("it ends");
        assert!(gone > 60, "it outlives the first hit: {gone}");
        assert_eq!(costly[..gone], free[..gone]);
    }

    #[test]
    fn a_local_space_system_collides_like_a_world_space_one() {
        let world = drop_scene(
            collision(0.6, 0.0),
            SimulationSpace::World,
            ColliderRole::Blocker,
        );
        let mut local = drop_scene(
            collision(0.6, 0.0),
            SimulationSpace::Local,
            ColliderRole::Blocker,
        );
        // Turned and scaled, so the cast has to leave local space and return.
        local.objects[0].transform.rotation = [0.6, 0.3, -0.4];
        local.objects[0].transform.scale = [2.0; 3];
        let (world, local) = (heights(&world), heights(&local));
        for (tick, (world, local)) in world.iter().zip(&local).enumerate() {
            let (world, local) = (world.unwrap(), local.unwrap());
            assert!(local >= -1e-3, "tick {tick}: {local}");
            assert!((world - local).abs() < 0.02, "tick {tick}: {world} {local}");
        }
    }

    /// A drop scene whose particle is `size` wide and collides with this
    /// share of it.
    fn sized_drop(size: f32, radius_scale: f32, space: SimulationSpace) -> ComponentScene {
        let mut scene = drop_scene(
            Some(rot_scene::particles::ParticleCollision {
                bounce: 0.0,
                lifetime_loss: 0.0,
                radius_scale,
            }),
            space,
            ColliderRole::Blocker,
        );
        let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
            panic!("a Particle System");
        };
        system.start_size = [size; 2];
        scene
    }

    #[test]
    fn a_colliding_particle_rests_its_edge_on_the_floor() {
        let whole = heights(&sized_drop(0.4, 1.0, SimulationSpace::World));
        let half = heights(&sized_drop(0.4, 0.5, SimulationSpace::World));
        let centre = heights(&sized_drop(0.4, 0.0, SimulationSpace::World));
        for tick in 60..120 {
            let (whole, half, centre) = (
                whole[tick].unwrap(),
                half[tick].unwrap(),
                centre[tick].unwrap(),
            );
            assert!((whole - 0.2).abs() < 0.01, "tick {tick}: {whole}");
            assert!((half - 0.1).abs() < 0.01, "tick {tick}: {half}");
            assert!((0.0..0.01).contains(&centre), "tick {tick}: {centre}");
        }
        // It stops when the edge arrives, so sooner than the centre would.
        let landed = |heights: &[Option<f32>], rest: f32| {
            heights
                .iter()
                .position(|y| y.unwrap() < rest + 0.01)
                .unwrap()
        };
        assert!(landed(&whole, 0.2) < landed(&centre, 0.0));
    }

    #[test]
    fn a_shrinking_particle_stays_on_the_floor_as_its_radius_changes() {
        let mut scene = sized_drop(0.8, 1.0, SimulationSpace::World);
        let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
            panic!("a Particle System");
        };
        system.size_over_lifetime = [1.0, 0.5];
        let lifetime = system.start_lifetime[0];
        let heights = heights(&scene);
        for (tick, height) in heights.iter().enumerate().skip(60) {
            // The age shown is the one after this tick's step.
            let progress = (tick + 1) as f32 / 60.0 / lifetime;
            let radius = 0.8 * (1.0 - 0.5 * progress) * 0.5;
            let height = height.unwrap();
            assert!(
                height >= radius - 0.01,
                "tick {tick}: {height} under {radius}"
            );
            assert!(
                height <= radius + 0.03,
                "tick {tick}: {height} over {radius}"
            );
        }
    }

    #[test]
    fn a_local_space_particle_rests_its_edge_like_a_world_space_one() {
        let world = heights(&sized_drop(0.4, 1.0, SimulationSpace::World));
        let mut local = sized_drop(0.4, 1.0, SimulationSpace::Local);
        local.objects[0].transform.rotation = [0.6, 0.3, -0.4];
        local.objects[0].transform.scale = [2.0; 3];
        let local = heights(&local);
        for (tick, (world, local)) in world.iter().zip(&local).enumerate() {
            let (world, local) = (world.unwrap(), local.unwrap());
            assert!((world - local).abs() < 0.02, "tick {tick}: {world} {local}");
        }
        assert!((local[119].unwrap() - 0.2).abs() < 0.01);
    }

    /// One particle launched along +Z at speed 10: where it is and how fast
    /// it moved in the last tick, after `seconds` at `rate` ticks a second.
    fn launched(drag: f32, gravity: f32, rate: f64, seconds: f64) -> (Vec3, Vec3) {
        let scene = scene(vec![instance(
            "sparks",
            ParticleSystem {
                start_speed: [10.0; 2],
                start_lifetime: [60.0; 2],
                gravity_modifier: gravity,
                simulation_space: SimulationSpace::World,
                drag,
                ..burst(1)
            },
        )]);
        let limits = Limits {
            fixed_dt: 1.0 / rate,
            ..Limits::default()
        };
        let mut engine = Engine::new(limits).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut last = Vec3::ZERO;
        let mut now = Vec3::ZERO;
        for _ in 0..(seconds * rate).round() as usize {
            engine.step(&mut runtime).unwrap();
            last = now;
            now = Vec3::from_array(frame(&runtime).particles[0].position);
        }
        (now, (now - last) * rate as f32)
    }

    /// One particle at rest under a force for two seconds: where it is and
    /// how fast it moved in the last tick. The emitter is turned a quarter
    /// turn about Y.
    fn pushed(force: [f32; 3], drag: f32, space: SimulationSpace) -> (Vec3, Vec3) {
        let mut scene = scene(vec![instance(
            "smoke",
            ParticleSystem {
                start_lifetime: [60.0; 2],
                simulation_space: space,
                drag,
                force,
                ..burst(1)
            },
        )]);
        scene.objects[0].transform.rotation = [0.0, std::f32::consts::FRAC_PI_2, 0.0];
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut last = Vec3::ZERO;
        let mut now = Vec3::ZERO;
        for _ in 0..120 {
            engine.step(&mut runtime).unwrap();
            last = now;
            now = Vec3::from_array(frame(&runtime).particles[0].position);
        }
        (now, (now - last) * 60.0)
    }

    #[test]
    fn a_force_pushes_particles_in_the_simulation_space() {
        // From rest, 3 units per second squared covers 0.5 * 3 * 2^2 in 2 s.
        let (world, speed) = pushed([3.0, 0.0, 0.0], 0.0, SimulationSpace::World);
        assert!((world.x - 6.0).abs() < 0.12, "{world}");
        assert!(world.y.abs() < 1e-3 && world.z.abs() < 1e-3, "{world}");
        assert!((speed.x - 6.0).abs() < 0.1, "{speed}");
        // A local system's force turns with the object: X becomes Z.
        let (local, _) = pushed([3.0, 0.0, 0.0], 0.0, SimulationSpace::Local);
        assert!((local.z.abs() - 6.0).abs() < 0.12, "{local}");
        assert!(local.x.abs() < 1e-3 && local.y.abs() < 1e-3, "{local}");
        // Lift works the same in both, as Y is the axis it was turned about.
        for space in [SimulationSpace::World, SimulationSpace::Local] {
            let (up, _) = pushed([0.0, 3.0, 0.0], 0.0, space);
            assert!((up.y - 6.0).abs() < 0.12, "{space:?}: {up}");
        }
        // No force, no motion.
        let (still, _) = pushed([0.0; 3], 0.0, SimulationSpace::World);
        assert_eq!(still, Vec3::ZERO);
    }

    #[test]
    fn a_force_with_drag_settles_to_a_steady_drift() {
        // Force 3 against drag 2 ends at 3 / 2, having started from rest.
        let (_, speed) = pushed([3.0, 0.0, 0.0], 2.0, SimulationSpace::World);
        let settled = 1.5 * (1.0 - (-4.0f32).exp());
        assert!(
            (speed.x - settled).abs() < 0.015,
            "{speed} against {settled}"
        );
        // Gravity joins it: the fall speed and the drift are independent.
        let scene = scene(vec![instance(
            "smoke",
            ParticleSystem {
                start_lifetime: [60.0; 2],
                simulation_space: SimulationSpace::World,
                gravity_modifier: 1.0,
                drag: 2.0,
                force: [3.0, 0.0, 0.0],
                ..burst(1)
            },
        )]);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut positions = [Vec3::ZERO; 2];
        for _ in 0..300 {
            engine.step(&mut runtime).unwrap();
            positions = [
                positions[1],
                Vec3::from_array(frame(&runtime).particles[0].position),
            ];
        }
        let velocity = (positions[1] - positions[0]) * 60.0;
        assert!((velocity.x - 1.5).abs() < 0.015, "{velocity}");
        assert!((velocity.y + 4.905).abs() < 0.05, "{velocity}");
    }

    #[test]
    fn drag_slows_a_particle_the_same_at_any_tick_rate() {
        // Speed 10 decaying at 2 a second covers 10 / 2 * (1 - e^-4) in 2 s.
        let expected = 5.0 * (1.0 - (-4.0f32).exp());
        for rate in [30.0, 60.0, 120.0] {
            let (position, velocity) = launched(2.0, 0.0, rate, 2.0);
            assert!(
                (position.z - expected).abs() < expected * 0.005,
                "{rate} ticks a second: {} against {expected}",
                position.z
            );
            assert!(position.x.abs() < 1e-4 && position.y.abs() < 1e-4);
            assert!(
                velocity.z > 0.0 && velocity.z < 0.3,
                "nearly stopped: {velocity}"
            );
        }
        // Without drag it keeps its speed: 20 in 2 s.
        let (free, speed) = launched(0.0, 0.0, 60.0, 2.0);
        assert!((free.z - 20.0).abs() < 0.01 && (speed.z - 10.0).abs() < 0.01);
    }

    #[test]
    fn drag_with_gravity_settles_at_a_fall_speed() {
        // Scene gravity is 9.81 down: with drag 2 a particle ends up falling
        // at 9.81 / 2, however it was launched.
        let (_, velocity) = launched(2.0, 1.0, 60.0, 5.0);
        assert!(
            (velocity.y + 4.905).abs() < 4.905 * 0.01,
            "fall speed {velocity}"
        );
        assert!(
            velocity.z.abs() < 0.01,
            "the launch speed is spent: {velocity}"
        );
        // Without drag it would be falling at 49 by then.
        let (_, free) = launched(0.0, 1.0, 60.0, 5.0);
        assert!(free.y < -48.0, "{free}");
    }

    #[test]
    fn dragged_particles_still_land_on_a_floor() {
        let mut scene = drop_scene(
            collision(0.0, 0.0),
            SimulationSpace::World,
            ColliderRole::Blocker,
        );
        let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
            panic!("a Particle System");
        };
        system.drag = 3.0;
        let heights = heights(&scene);
        assert!(heights.iter().all(|y| y.unwrap() >= 0.0), "{heights:?}");
        // It falls more slowly than free fall, which lands by tick 40.
        assert!(heights[45].unwrap() > 0.2, "{:?}", heights[45]);
        assert!(heights[119].unwrap() < 0.01, "{:?}", heights[119]);
    }

    #[test]
    fn a_sensor_does_not_stop_colliding_particles() {
        let scene = drop_scene(
            collision(1.0, 0.0),
            SimulationSpace::World,
            ColliderRole::Sensor,
        );
        assert!(heights(&scene)[119].unwrap() < -5.0);
    }

    #[test]
    #[ignore = "release benchmark for 1,000 colliding particles over a floor"]
    fn bench_1k_colliding_particles() {
        let run = |collision| {
            let mut scene = drop_scene(collision, SimulationSpace::World, ColliderRole::Blocker);
            let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
                panic!("a Particle System");
            };
            *system = ParticleSystem {
                gravity_modifier: 1.0,
                simulation_space: SimulationSpace::World,
                start_lifetime: [60.0; 2],
                start_speed: [1.0, 4.0],
                shape: ParticleShape::Sphere { radius: 0.5 },
                collision,
                ..burst(1_000)
            };
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            let mut times = [0; 400];
            for sample in &mut times {
                let before = Instant::now();
                engine.step(&mut runtime).unwrap();
                *sample = before.elapsed().as_nanos();
            }
            let frame = frame(&runtime);
            assert_eq!(frame.particles.len(), 1_000);
            let below = frame
                .particles
                .iter()
                .filter(|p| p.position[1] < 0.0)
                .count();
            times.sort_unstable();
            (
                times[times.len() / 2] as f64 / 1e6,
                times[times.len() * 95 / 100] as f64 / 1e6,
                below,
            )
        };
        let (plain, plain_p95, fell) = run(None);
        let (hit, hit_p95, below) = run(collision(0.5, 0.0));
        assert!(fell > 0);
        eprintln!(
            "1,000 particles per tick: plain p50 {plain:.3} ms p95 {plain_p95:.3} ms; \
             colliding p50 {hit:.3} ms p95 {hit_p95:.3} ms; {below} below the floor"
        );
    }

    #[test]
    #[ignore = "release benchmark for 100,000 live particles including world-space extraction"]
    fn bench_100k_particle_step() {
        let scene = scene(vec![instance(
            "sparks",
            ParticleSystem {
                max_particles: 100_000,
                start_lifetime: [30.0; 2],
                start_speed: [2.0, 5.0],
                color_over_lifetime: vec![
                    ColorKey {
                        time: 0.0,
                        color: [1.0; 4],
                    },
                    ColorKey {
                        time: 1.0,
                        color: [0.4, 0.7, 1.0, 0.0],
                    },
                ],
                size_over_lifetime: [1.0, 0.0],
                ..burst(100_000)
            },
        )]);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(frame(&runtime).particles.len(), 100_000);
        for _ in 0..40 {
            engine.step(&mut runtime).unwrap();
        }
        let mut times = [0; 200];
        for sample in &mut times {
            let before = Instant::now();
            engine.step(&mut runtime).unwrap();
            *sample = before.elapsed().as_nanos();
            std::hint::black_box(frame(&runtime));
        }
        assert_eq!(frame(&runtime).particles.len(), 100_000);
        times.sort_unstable();
        eprintln!(
            "100,000 live particles + extraction: p50 {:.3} ms, p95 {:.3} ms",
            times[times.len() / 2] as f64 / 1e6,
            times[times.len() * 95 / 100] as f64 / 1e6,
        );
    }
}
