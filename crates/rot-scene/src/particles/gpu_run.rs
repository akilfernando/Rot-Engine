//! A Simulate on GPU system as the game keeps it: how many particles it has
//! and what happened to them, never where they are.
//!
//! Particles are numbered from 0 as they are born. Births are counted here,
//! by the game's clock, and a particle is held until the longest lifetime it
//! could have has passed, so the numbers alive are always one range and
//! nothing is read back from the graphics card. Every fixed tick is written
//! down as a [`GpuStep`] and kept for as long as a particle born in it may
//! live. Whoever draws the system runs the steps it has not run yet; one
//! that has none of the particles, as after a lost device, runs them all and
//! has the same particles.
use super::{noise::NoiseField, ParticleSystem};
use crate::wind_zone::WindField;
use glam::{Mat4, Vec3};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

/// Particle ages are counted in whole steps of this many a second, so an
/// age never drifts from the game's clock however many ticks make it up.
pub const AGE_UNITS: f32 = 65_536.0;
/// A particle this many units short of its lifetime has reached it: two
/// clock readings are each rounded to a unit.
pub const AGE_SLACK: f32 = 2.0;

/// Whether a particle of this age, in [`AGE_UNITS`], has lived its lifetime.
pub fn ended(age: u32, lifetime: f32) -> bool {
    // Not a number is no lifetime at all.
    let alive = age as f32 + AGE_SLACK < lifetime * AGE_UNITS;
    !alive
}

fn units(clock: f64) -> u64 {
    (clock * f64::from(AGE_UNITS)).round() as u64
}

/// One system for as long as it plays. Whoever holds particles for it keeps
/// a weak reference, and lets them go when it ends.
#[derive(Debug)]
pub struct GpuRun;

/// What one fixed tick did to a system's particles: those born before it
/// moved, then more were born.
#[derive(Clone, Debug)]
pub struct GpuStep {
    pub settings: Arc<ParticleSystem>,
    /// Seconds the older particles move for, and how much they age.
    pub dt: f32,
    pub units: u32,
    /// The object's pose, where particles are born.
    pub pose: Mat4,
    /// Gravity and Force together, in the simulation space.
    pub acceleration: Vec3,
    pub noise: Option<NoiseField>,
    pub air: Option<Arc<WindField>>,
    /// The number of the first particle born, and how many are.
    pub first: u64,
    pub count: u32,
    /// Unlike any other step's in this process, and the step's before it.
    /// They say whether particles that ran one history can go on with
    /// another. Nothing a game can see depends on them.
    pub stamp: u64,
    pub before: u64,
}

const BLOCK: usize = 32;
/// Steps kept: a little over a minute at 60 ticks a second, and as many at a
/// time scale of 0.1, where they are a tenth as much of a particle's life.
/// A system whose particles live longer loses the older ones with a lost
/// graphics device, and when no view draws it for more steps than this.
pub const MAX_STEPS: u64 = 4_096;

/// A system's steps, oldest first. Cloning shares them, and a clone never
/// changes.
#[derive(Clone, Debug, Default)]
pub struct StepLog {
    /// Every block but the last is full.
    blocks: VecDeque<Arc<Vec<GpuStep>>>,
    first: u64,
    end: u64,
}

impl StepLog {
    /// The indices of the steps kept. A step keeps its index for good.
    pub fn range(&self) -> Range<u64> {
        self.first..self.end
    }

    pub fn get(&self, index: u64) -> Option<&GpuStep> {
        let at = index.checked_sub(self.first)? as usize;
        self.blocks.get(at / BLOCK)?.get(at % BLOCK)
    }

    pub fn iter(&self, range: Range<u64>) -> impl Iterator<Item = &GpuStep> {
        range.filter_map(|index| self.get(index))
    }

    fn push(&mut self, step: GpuStep) {
        match self.blocks.back_mut() {
            Some(block) if block.len() < BLOCK => Arc::make_mut(block).push(step),
            _ => self.blocks.push_back(Arc::new(vec![step])),
        }
        self.end += 1;
        self.forget_before(self.end.saturating_sub(MAX_STEPS));
    }

    fn last_mut(&mut self) -> Option<&mut GpuStep> {
        Arc::make_mut(self.blocks.back_mut()?).last_mut()
    }

    /// Lets go of whole blocks of steps before `index`.
    fn forget_before(&mut self, index: u64) {
        while self.blocks.len() > 1 && self.first + BLOCK as u64 <= index {
            self.blocks.pop_front();
            self.first += BLOCK as u64;
        }
    }

    fn clear(&mut self) {
        self.blocks.clear();
        self.first = self.end;
    }
}

/// Particles born in one step, and when the last of them must have ended.
#[derive(Clone, Copy, Debug)]
struct Births {
    /// The system's clock, in [`AGE_UNITS`].
    born: u64,
    longest: f32,
    /// One past the last one's number.
    end: u64,
    step: u64,
}

/// What moves a system's particles for one tick.
#[derive(Clone, Copy, Debug)]
pub struct Moment<'a> {
    pub dt: f64,
    pub pose: Mat4,
    pub acceleration: Vec3,
    pub noise: Option<NoiseField>,
    pub air: Option<&'a WindField>,
}

/// The game's side of one Simulate on GPU system.
#[derive(Clone, Debug)]
pub struct GpuSystem {
    run: Arc<GpuRun>,
    seed: u64,
    settings: Arc<ParticleSystem>,
    /// Seconds played, for the ages of particles.
    clock: f64,
    /// The numbers held are `tail..head`.
    tail: u64,
    head: u64,
    births: VecDeque<Births>,
    steps: StepLog,
    stamp: u64,
    /// The last step belongs to the tick being worked out.
    open: bool,
}

impl GpuSystem {
    pub fn new(seed: u64, settings: &ParticleSystem) -> Self {
        Self {
            run: Arc::new(GpuRun),
            seed,
            settings: Arc::new(settings.clone()),
            clock: 0.0,
            tail: 0,
            head: 0,
            births: VecDeque::new(),
            steps: StepLog::default(),
            stamp: 0,
            open: false,
        }
    }

    /// Uses new settings from the next step on.
    pub fn set(&mut self, settings: &ParticleSystem) {
        if *self.settings != *settings {
            self.settings = Arc::new(settings.clone());
        }
    }

    /// How many particles count as alive.
    pub fn held(&self) -> u32 {
        (self.head - self.tail) as u32
    }

    #[cfg(test)]
    pub(super) fn steps_kept(&self) -> u64 {
        self.steps.end - self.steps.first
    }

    /// Starts a tick: what is born from now on is born after its step.
    pub fn begin(&mut self) {
        self.open = false;
    }

    /// Moves and ages every particle by a tick.
    pub fn step(&mut self, moment: Moment<'_>) {
        let before = units(self.clock);
        self.clock += moment.dt;
        let now = units(self.clock);
        while let Some(births) = self.births.front() {
            let age = u32::try_from(now.saturating_sub(births.born)).unwrap_or(u32::MAX);
            if !ended(age, births.longest) {
                break;
            }
            self.tail = births.end;
            self.births.pop_front();
        }
        let Some(oldest) = self.births.front() else {
            // Nobody is left to move, so there is nothing to write down.
            self.steps.clear();
            return;
        };
        self.steps.forget_before(oldest.step);
        self.push(GpuStep {
            settings: Arc::clone(&self.settings),
            dt: moment.dt.min(f64::from(f32::MAX)) as f32,
            units: u32::try_from(now - before).unwrap_or(u32::MAX),
            pose: moment.pose,
            acceleration: moment.acceleration,
            noise: moment.noise,
            air: moment.air.map(|air| Arc::new(air.clone())),
            first: self.head,
            count: 0,
            stamp: 0,
            before: 0,
        });
    }

    fn push(&mut self, step: GpuStep) {
        static STAMP: AtomicU64 = AtomicU64::new(1);
        let stamp = STAMP.fetch_add(1, Ordering::Relaxed);
        let before = std::mem::replace(&mut self.stamp, stamp);
        self.steps.push(GpuStep {
            stamp,
            before,
            ..step
        });
        self.open = true;
    }

    /// Adds up to `count` particles at a pose and returns how many.
    pub fn emit(&mut self, count: u32, pose: Mat4) -> u32 {
        let room = self.settings.max_particles.saturating_sub(self.held());
        let count = count.min(room);
        if count == 0 {
            return 0;
        }
        if !self.open {
            self.push(GpuStep {
                settings: Arc::clone(&self.settings),
                dt: 0.0,
                units: 0,
                pose,
                acceleration: Vec3::ZERO,
                noise: None,
                air: None,
                first: self.head,
                count: 0,
                stamp: 0,
                before: 0,
            });
        }
        let step = self.steps.last_mut().expect("a step was just written");
        step.count += count;
        self.head += u64::from(count);
        let births = Births {
            born: units(self.clock),
            longest: self.settings.start_lifetime[1],
            end: self.head,
            step: self.steps.end - 1,
        };
        match self.births.back_mut() {
            Some(last) if last.step == births.step => *last = births,
            _ => self.births.push_back(births),
        }
        count
    }

    /// Ends every particle at once. Numbers go on, so what is born next has
    /// new random values, as on the CPU.
    pub fn clear(&mut self) {
        self.tail = self.head;
        self.births.clear();
        self.steps.clear();
        self.open = false;
    }

    /// Starts over with the first particle, for the editor's preview.
    pub fn restart(&mut self) {
        self.clear();
        (self.tail, self.head) = (0, 0);
        self.clock = 0.0;
    }

    /// What a renderer needs to draw the system where its object is now.
    /// None without a particle, or where a pose places nothing.
    pub fn frame(
        &self,
        owner_id: Option<Arc<str>>,
        texture: Option<Arc<str>>,
        pose: Mat4,
    ) -> Option<DrawGpuSystem> {
        let local = self.settings.simulation_space == super::SimulationSpace::Local;
        let center = pose.w_axis.truncate();
        if self.held() == 0 || !center.is_finite() || local && !pose.is_finite() {
            return None;
        }
        Some(DrawGpuSystem {
            run: Arc::clone(&self.run),
            owner_id,
            settings: Arc::clone(&self.settings),
            texture,
            seed: self.seed,
            pose: if local { pose } else { Mat4::IDENTITY },
            center: center.to_array(),
            tail: self.tail,
            head: self.head,
            steps: self.steps.clone(),
        })
    }
}

/// One Simulate on GPU system in a [`super::ParticleFrame`].
#[derive(Clone, Debug)]
pub struct DrawGpuSystem {
    pub run: Arc<GpuRun>,
    pub owner_id: Option<Arc<str>>,
    /// The settings now, for how particles look.
    pub settings: Arc<ParticleSystem>,
    pub texture: Option<Arc<str>>,
    pub seed: u64,
    /// Takes the simulation space to the world.
    pub pose: Mat4,
    pub center: [f32; 3],
    /// The numbers of the particles held are `tail..head`.
    pub tail: u64,
    pub head: u64,
    pub steps: StepLog,
}

impl DrawGpuSystem {
    pub fn held(&self) -> u32 {
        (self.head - self.tail) as u32
    }

    /// The first particle whose whole life is in [`Self::steps`].
    pub fn first_known(&self) -> u64 {
        let first = self.steps.get(self.steps.range().start);
        first.map_or(self.head, |step| step.first.max(self.tail))
    }
}
