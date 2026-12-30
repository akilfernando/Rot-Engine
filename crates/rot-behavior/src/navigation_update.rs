//! One update of the ground, made by a worker while the game goes on.
//!
//! The tick that puts new ground in place is a fixed number of ticks after
//! the one that found the change, worked out from the level alone. A worker
//! that is not done by then is waited for, so a slow or busy machine gives
//! a longer tick, never another game.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;

use super::survey::{cost, update, NavSolid, NewGround, Rect, Survey};
use super::{Arc, AreaBox, GridKey, NavGrid};

/// Ticks an update takes at least.
const FEWEST_TICKS: u32 = 2;
/// Ticks an update takes at most, half a second of the game.
const MOST_TICKS: u32 = 30;
/// The work, as [`cost`] counts it, each further tick is given.
const WORK_PER_TICK: u64 = 8_000_000;

/// What an update starts from.
#[derive(Debug)]
pub(super) struct Before {
    /// The physics state `solids` were read from.
    pub(super) version: u64,
    pub(super) solids: Arc<[NavSolid]>,
    /// Where they differ from the solids `survey` was made from.
    pub(super) changes: Vec<Rect>,
    pub(super) survey: Option<Arc<Survey>>,
    pub(super) grids: Vec<Arc<NavGrid>>,
    pub(super) areas: Arc<[AreaBox]>,
}

impl Before {
    /// The number of ticks the update is given, the same on every machine.
    pub(super) fn ticks(&self) -> u32 {
        let work = cost(
            self.survey.as_ref(),
            &self.grids,
            &self.solids,
            &self.changes,
        );
        let more = u32::try_from(work / WORK_PER_TICK).unwrap_or(MOST_TICKS);
        FEWEST_TICKS.saturating_add(more).min(MOST_TICKS)
    }

    /// The place of an agent size among the grids.
    pub(super) fn place(&self, key: GridKey) -> Option<usize> {
        self.grids.iter().position(|grid| grid.key == key)
    }

    fn make(&self, cancel: Option<&AtomicBool>) -> Option<NewGround> {
        update(
            self.survey.as_ref(),
            &self.grids,
            &self.solids,
            &self.changes,
            &self.areas,
            cancel,
        )
    }
}

/// An update on its way. Dropping it stops the worker.
#[derive(Debug)]
pub(super) struct Update {
    pub(super) before: Arc<Before>,
    made: OnceLock<NewGround>,
    worker: Mutex<Option<JoinHandle<Option<NewGround>>>>,
    cancel: Arc<AtomicBool>,
    /// Holds a late worker until the tick that waits for it.
    #[cfg(test)]
    gate: Arc<Gate>,
}

impl Update {
    pub(super) fn start(before: Before) -> Arc<Self> {
        let before = Arc::new(before);
        let cancel = Arc::new(AtomicBool::new(false));
        #[cfg(test)]
        let gate = Gate::for_pace();
        let worker = {
            let (before, cancel) = (Arc::clone(&before), Arc::clone(&cancel));
            #[cfg(test)]
            let gate = Arc::clone(&gate);
            std::thread::Builder::new()
                .name("rot-navigation".into())
                .spawn(move || {
                    #[cfg(test)]
                    gate.wait();
                    before.make(Some(&cancel))
                })
        };
        let update = Self {
            before,
            made: OnceLock::new(),
            // Without a thread the update is made in the tick that needs it.
            worker: Mutex::new(worker.ok()),
            cancel,
            #[cfg(test)]
            gate,
        };
        #[cfg(test)]
        if PACE.get() == Pace::AtOnce {
            update.finish();
        }
        Arc::new(update)
    }

    /// The new ground, waiting for the worker when it is not done.
    pub(super) fn finish(&self) -> &NewGround {
        self.made.get_or_init(|| {
            #[cfg(test)]
            self.gate.open();
            let worker = self
                .worker
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            worker
                .and_then(|worker| worker.join().ok())
                .flatten()
                .unwrap_or_else(|| {
                    self.before
                        .make(None)
                        .expect("an update without a cancel flag runs to the end")
                })
        })
    }
}

impl Drop for Update {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
        #[cfg(test)]
        self.gate.open();
    }
}

/// How fast a test lets the workers it starts be.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pace {
    AsItComes,
    /// Done before the tick that starts it goes on.
    AtOnce,
    /// Begins only when a tick already waits for it.
    Late,
}

#[cfg(test)]
thread_local! {
    pub(crate) static PACE: std::cell::Cell<Pace> = const { std::cell::Cell::new(Pace::AsItComes) };
}

#[cfg(test)]
#[derive(Debug)]
struct Gate(Mutex<bool>, std::sync::Condvar);

#[cfg(test)]
impl Gate {
    fn for_pace() -> Arc<Self> {
        Arc::new(Self(
            Mutex::new(PACE.get() != Pace::Late),
            std::sync::Condvar::new(),
        ))
    }

    fn wait(&self) {
        let open = self.0.lock().unwrap();
        drop(self.1.wait_while(open, |open| !*open).unwrap());
    }

    fn open(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::super::survey::{differences, NavSolid};
    use super::*;
    use rapier3d_f64::geometry::SharedShape;
    use rapier3d_f64::math::{Pose, Rotation, Vector};
    use rot_scene::navigation::NavAgent;

    fn block(at: [f64; 3], half: [f64; 3]) -> NavSolid {
        let pose = Pose::from_parts(Vector::from_array(at), Rotation::IDENTITY);
        let [x, y, z] = half;
        NavSolid::new(SharedShape::cuboid(x, y, z), pose).unwrap()
    }

    /// A square floor with rows of crates.
    fn yard(half: f64, side: usize) -> Vec<NavSolid> {
        let gap = 2.0 * half / side as f64;
        let mut solids = vec![block([0.0, -0.5, 0.0], [half, 0.5, half])];
        for index in 0..side * side {
            let at = |cell: usize| -half + gap * (cell as f64 + 0.5);
            let place = [at(index % side), 0.75, at(index / side)];
            solids.push(block(place, [0.75; 3]));
        }
        solids
    }

    /// The tick of the new ground follows from the level. These numbers are
    /// part of how a game plays: a change to them changes every recording.
    #[test]
    fn the_ticks_an_update_takes_follow_from_the_level() {
        let ticks = |half: f64, side: usize, sizes: usize, edit: &dyn Fn(&mut Vec<NavSolid>)| {
            let solids = yard(half, side);
            let survey = Survey::of(&solids, None).map(Arc::new);
            let grids = (0..sizes)
                .map(|size| {
                    let key = GridKey::new(&NavAgent {
                        radius: 0.3 + size as f32 * 0.1,
                        ..NavAgent::default()
                    });
                    Arc::new(survey.as_ref().unwrap().grid(key, &[]))
                })
                .collect();
            let mut next = solids.clone();
            edit(&mut next);
            let before = Before {
                version: 0,
                changes: differences(&solids, &next),
                solids: next.into(),
                survey,
                grids,
                areas: Arc::default(),
            };
            before.ticks()
        };
        let one_wall = |solids: &mut Vec<NavSolid>| {
            solids[1] = block([-3.0, 1.0, 2.0], [2.0, 1.0, 0.2]);
        };
        let new_bounds = |solids: &mut Vec<NavSolid>| {
            solids[1] = block([-60.0, 1.0, 2.0], [2.0, 1.0, 0.2]);
        };
        let found = [
            ticks(10.0, 3, 1, &one_wall),
            ticks(10.0, 3, 4, &new_bounds),
            ticks(51.2, 20, 1, &one_wall),
            ticks(51.2, 20, 4, &one_wall),
            ticks(51.2, 20, 1, &new_bounds),
            ticks(51.2, 20, 4, &new_bounds),
        ];
        assert_eq!(found, [2, 3, 2, 4, 4, 11]);
    }
}
