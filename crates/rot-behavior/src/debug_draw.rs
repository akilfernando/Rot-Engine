//! The shapes `host.debug` draws: a side queue the game never reads back.
//! Calls stage shapes for the callback pass; a successful pass commits
//! them with the rest of the scene's writes, and each advancing tick drops
//! the one-tick shapes and those whose game time is up. Nothing here
//! changes the simulation, so a run is the same with and without them.
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use rot_scene::debug_draw::{DebugShape, DebugShapes, MAX_SHAPES};
use rot_scene::SceneDrawFrame;

/// A committed shape and when it goes.
#[derive(Clone, Debug)]
struct Entry {
    shape: DebugShape,
    /// Shown until the next advancing tick.
    once: bool,
    /// Game time it is gone at, for a shape with a duration.
    expires: f64,
}

/// Warnings given once per Play session. Shared by every scene of the
/// session and never rolled back: they are messages, not game state.
#[derive(Debug, Default)]
pub(super) struct Warned {
    cap: Cell<bool>,
    scripts: RefCell<BTreeSet<String>>,
}

impl Warned {
    /// Whether this is the first cap warning of the session.
    pub(super) fn first_cap(&self) -> bool {
        !self.cap.replace(true)
    }

    /// Whether this is the first bad-value warning for `script`.
    pub(super) fn first_for(&self, script: &str) -> bool {
        self.scripts.borrow_mut().insert(script.to_owned())
    }
}

/// The committed shapes of one scene.
#[derive(Clone, Debug, Default)]
pub(super) struct DebugDraw {
    /// Whether calls queue anything: on in the editor, off in a built game
    /// unless it was started with debug drawing.
    enabled: bool,
    entries: Rc<Vec<Entry>>,
    published: Option<Arc<DebugShapes>>,
    warned: Rc<Warned>,
}

/// What a callback pass sees: `None` while debug drawing is off.
#[derive(Debug)]
pub(super) struct DebugView {
    /// Shapes from earlier ticks that are still showing this tick.
    pub(super) kept: usize,
    pub(super) warned: Rc<Warned>,
}

/// A shape staged by a call, with its duration in seconds (0: one tick).
#[derive(Debug)]
pub(super) struct Staged {
    pub(super) shape: DebugShape,
    pub(super) seconds: f64,
}

impl DebugDraw {
    pub(super) fn new(enabled: bool, warned: Rc<Warned>) -> Self {
        Self {
            enabled,
            entries: Rc::default(),
            published: None,
            warned,
        }
    }

    /// The view for a callback pass at game time `time`.
    pub(super) fn view(&self, time: f64) -> Option<DebugView> {
        self.enabled.then(|| DebugView {
            kept: self
                .entries
                .iter()
                .filter(|entry| !entry.once && !expired(entry, time))
                .count(),
            warned: Rc::clone(&self.warned),
        })
    }

    /// Add the shapes a successful pass drew at game time `time`.
    pub(super) fn commit(&mut self, staged: Vec<Staged>, time: f64) {
        if staged.is_empty() {
            return;
        }
        let entries = Rc::make_mut(&mut self.entries);
        for Staged { shape, seconds } in staged {
            if entries.len() >= MAX_SHAPES {
                break;
            }
            entries.push(Entry {
                shape,
                once: seconds <= 0.0,
                expires: time + seconds,
            });
        }
        self.published = None;
    }

    /// An advancing tick reached game time `time`: drop one-tick shapes
    /// and those whose time is up.
    pub(super) fn advance(&mut self, time: f64) {
        if self.entries.is_empty() {
            return;
        }
        let before = self.entries.len();
        Rc::make_mut(&mut self.entries).retain(|entry| !entry.once && !expired(entry, time));
        if self.entries.len() != before {
            self.published = None;
        }
    }

    /// Give the frame the shapes showing now; none when there are none.
    pub(super) fn publish(&mut self, frame: &mut SceneDrawFrame) {
        if self.entries.is_empty() {
            if frame.debug_shapes().is_some() {
                frame.set_debug_shapes(None);
            }
            return;
        }
        let shapes = self.published.get_or_insert_with(|| {
            Arc::new(DebugShapes {
                shapes: self
                    .entries
                    .iter()
                    .map(|entry| entry.shape.clone())
                    .collect(),
            })
        });
        if frame
            .debug_shapes()
            .is_none_or(|drawn| !Arc::ptr_eq(drawn, shapes))
        {
            frame.set_debug_shapes(Some(Arc::clone(shapes)));
        }
    }
}

/// Game time is summed tick by tick, so allow for rounding: a one-second
/// shape at 60 ticks a second shows for 60 ticks.
fn expired(entry: &Entry, time: f64) -> bool {
    time >= entry.expires - 1e-9
}
