//! Simulate on GPU: what the game itself keeps of such a system. It counts
//! births and ends by its own clock and writes down each tick; the renderer
//! moves the particles. A game without a graphics device runs the same.
use super::{Emitter, Moment, NoiseField, WindField};
use glam::{Mat4, Vec3};
use rot_scene::{
    component_scene::ComponentScene,
    particles::{gpu::gpu_warnings, SimulationSpace},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Particles that Simulate on GPU a scene can have at once: 176 MiB of
/// graphics memory with a look each.
pub(super) const MAX_GPU_PARTICLES: usize = 2_000_000;

impl Emitter {
    /// One tick of a system that Simulates on GPU. `clock` is how long its
    /// noise had scrolled before it.
    pub(super) fn integrate_on_gpu(
        &mut self,
        dt: f64,
        clock: f64,
        (gravity, air): (Vec3, Option<&WindField>),
        pose: Mat4,
    ) {
        if dt == 0.0 {
            return;
        }
        let acceleration = self.acceleration(gravity, pose);
        let local = self.authored.simulation_space == SimulationSpace::Local;
        let moment = Moment {
            dt,
            pose,
            acceleration,
            noise: NoiseField::new(self.authored.noise, clock),
            air: air.filter(|air| {
                self.authored.wind > 0.0 && !air.is_calm() && (!local || pose.inverse().is_finite())
            }),
        };
        if let Some(gpu) = &mut self.gpu {
            gpu.step(moment);
        }
    }

    pub(super) fn emit_on_gpu(&mut self, count: u32, available: usize, pose: Mat4) -> usize {
        let world = self.authored.simulation_space == SimulationSpace::World;
        let Some(gpu) = self.gpu.as_mut().filter(|_| !world || pose.is_finite()) else {
            return 0;
        };
        let count = count.min(u32::try_from(available).unwrap_or(u32::MAX));
        gpu.emit(count, pose) as usize
    }
}

/// The Console warning for a scene that reached the limit, once.
#[derive(Clone, Debug, Default)]
pub(super) struct LimitWarning {
    pub(super) reached: bool,
    warned: bool,
}

impl LimitWarning {
    pub(super) fn take(&mut self) -> Option<String> {
        (self.reached && !self.warned).then(|| {
            self.warned = true;
            format!(
                "{MAX_GPU_PARTICLES} particles simulate on the GPU, the most a scene can have \
                 at once; no more are emitted until some end."
            )
        })
    }
}

/// The Console lines about settings Simulate on GPU leaves out, each once a
/// Play and one a tick.
#[derive(Clone, Debug, Default)]
pub(super) struct LeftOut {
    named: BTreeSet<String>,
    waiting: VecDeque<String>,
}

impl LeftOut {
    pub(super) fn sync(&mut self, scene: &ComponentScene, emitters: &BTreeMap<String, Emitter>) {
        if !(emitters.values()).any(|emitter| emitter.authored.simulate_on_gpu) {
            return;
        }
        for (component, line) in gpu_warnings(scene) {
            // One that is not playing, as its object is off, waits its turn.
            if emitters.contains_key(component) && self.named.insert(line.clone()) {
                self.waiting.push_back(line);
            }
        }
    }

    pub(super) fn take(&mut self) -> Option<String> {
        self.waiting.pop_front()
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
