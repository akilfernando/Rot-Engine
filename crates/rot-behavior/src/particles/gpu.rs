//! Simulate on GPU: what the game itself keeps of such a system.
use super::Emitter;
use rot_scene::{component_scene::ComponentScene, particles::gpu::gpu_warnings};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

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
