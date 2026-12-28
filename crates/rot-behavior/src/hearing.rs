//! Noises scripts make with `host.ai.noise`, and what Heard Noise nodes
//! remember of them.
//!
//! Noises are listed in the order scripts made them. The trees of a tick
//! hear every noise made before they run, all from the same list, so the
//! order of objects does not matter. A noise made after that, by a Script
//! Task or Script Check, or outside a simulated tick, by `on_start` or a
//! menu while the game is paused, waits for the next simulated tick. Either
//! way each noise reaches every tree in exactly one tick and is then gone.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use glam::DVec3;

/// Noises one tick takes; further calls are dropped with one warning.
pub(crate) const MAX_NOISES: usize = 256;
/// The largest radius a noise can have.
pub(crate) const MAX_RADIUS: f64 = 1_000_000.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Noise {
    pub(crate) position: DVec3,
    pub(crate) radius: f64,
    pub(crate) tag: Option<Arc<str>>,
}

/// The noises waiting for the next simulated tick.
#[derive(Clone, Debug, Default)]
pub(crate) struct Noises {
    waiting: Arc<Vec<Noise>>,
    /// Whether a dropped noise has shown its warning. A message, not game
    /// state, so it is never rolled back.
    warned: Rc<Cell<bool>>,
}

/// What a callback pass needs to count noises against the limit.
#[derive(Clone, Debug, Default)]
pub(crate) struct NoiseRoom {
    waiting: usize,
    warned: Rc<Cell<bool>>,
}

impl NoiseRoom {
    /// Whether another noise fits after `made` in this pass.
    pub(crate) fn fits(&self, made: usize) -> bool {
        self.waiting + made < MAX_NOISES
    }

    /// Whether this is the first dropped noise.
    pub(crate) fn first_dropped(&self) -> bool {
        !self.warned.replace(true)
    }
}

impl Noises {
    pub(crate) fn room(&self) -> NoiseRoom {
        NoiseRoom {
            waiting: self.waiting.len(),
            warned: Rc::clone(&self.warned),
        }
    }

    /// What the trees of a tick hear: the noises that waited, then those
    /// made so far this tick.
    pub(crate) fn heard<'a>(&'a self, made: &'a [Noise]) -> impl Iterator<Item = &'a Noise> {
        self.waiting.iter().chain(made)
    }

    /// Keep noises made outside a simulated tick for the next one.
    pub(crate) fn wait(&mut self, made: &[Noise]) {
        if !made.is_empty() {
            Arc::make_mut(&mut self.waiting).extend_from_slice(made);
        }
    }

    /// A simulated tick whose trees heard the first `heard` noises of
    /// `made` committed.
    pub(crate) fn advance(&mut self, made: &[Noise], heard: usize) {
        if !self.waiting.is_empty() {
            self.waiting = Arc::default();
        }
        self.wait(&made[heard.min(made.len())..]);
    }
}

/// The noise a Heard Noise node remembers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Heard {
    pub(crate) position: DVec3,
    /// Game time of the tick it was heard in.
    pub(crate) at: f64,
}

/// The nearest noise that reaches `origin` in a straight line; at the same
/// distance, the one made first.
pub(crate) fn nearest<'a>(
    origin: DVec3,
    tag: Option<&str>,
    noises: impl Iterator<Item = &'a Noise>,
) -> Option<DVec3> {
    let mut nearest: Option<(DVec3, f64)> = None;
    for noise in noises {
        if tag.is_some_and(|tag| noise.tag.as_deref() != Some(tag)) {
            continue;
        }
        let distance = origin.distance(noise.position);
        if distance <= noise.radius && nearest.is_none_or(|(_, best)| distance < best) {
            nearest = Some((noise.position, distance));
        }
    }
    nearest.map(|(position, _)| position)
}
