//! Whether the commands that moved a system's particles were submitted.
//!
//! A frame is encoded before its window has an image to show it in. While a
//! window is resized, covered or lost it may get none, and egui-wgpu then
//! drops the commands. The particles are where they were, so the record of
//! them goes back too and the next frame runs the same steps.
//!
//! Being painted would be the wrong sign: a view scrolled out of sight is
//! submitted and never painted.
use super::Cursor;
use glam::Mat4;
use rot_scene::particles::ParticleSystem;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

const WAITING: u8 = 0;
const DONE: u8 = 1;
const DROPPED: u8 = 2;

/// What became of one encoder's commands.
#[derive(Clone, Debug, Default)]
pub(super) struct Sent(Arc<AtomicU8>);

/// Goes with the commands, and says if they are dropped.
struct Word(Sent);

impl Drop for Word {
    fn drop(&mut self) {
        let _ = (self.0 .0).compare_exchange(WAITING, DROPPED, Ordering::AcqRel, Ordering::Acquire);
    }
}

impl Sent {
    /// For [`wgpu::CommandEncoder::on_submitted_work_done`]: wgpu calls it
    /// after the commands have run, and drops it with an encoder that is
    /// never submitted.
    pub(super) fn when_done(&self) -> impl FnOnce() + Send + 'static {
        let word = Word(self.clone());
        move || word.0 .0.store(DONE, Ordering::Release)
    }

    fn is(&self, state: u8) -> bool {
        self.0.load(Ordering::Acquire) == state
    }
}

/// What is known of a system's particles; `B` is what they are kept in.
#[derive(Clone)]
pub(super) struct State<B> {
    pub(super) cursor: Cursor,
    pub(super) buffers: Option<B>,
    /// The pose and settings the billboards were written with.
    pub(super) shown: Option<(Mat4, Arc<ParticleSystem>)>,
}

impl<B> Default for State<B> {
    fn default() -> Self {
        Self {
            cursor: Cursor::default(),
            buffers: None,
            shown: None,
        }
    }
}

/// The state now, if everything encoded is submitted, and the state before
/// each frame that may still be dropped, oldest first.
pub(super) struct Record<B> {
    pub(super) state: State<B>,
    waiting: VecDeque<(Sent, State<B>)>,
}

impl<B> Default for Record<B> {
    fn default() -> Self {
        Self {
            state: State::default(),
            waiting: VecDeque::new(),
        }
    }
}

impl<B: Clone> Record<B> {
    /// Notes that the state has gone on from `before` with these commands.
    pub(super) fn went_on(&mut self, sent: &Sent, before: State<B>) {
        self.waiting.push_back((sent.clone(), before));
    }

    /// Takes back what was dropped. Called before the state is read for the
    /// next frame.
    pub(super) fn settle(&mut self) {
        while (self.waiting.front()).is_some_and(|(sent, _)| sent.is(DONE)) {
            self.waiting.pop_front();
        }
        let Some(first) = (self.waiting.iter()).position(|(sent, _)| sent.is(DROPPED)) else {
            return;
        };
        let mut lost = self.waiting.split_off(first);
        if lost.iter().all(|(sent, _)| sent.is(DROPPED)) {
            // Nothing wrote to the particles since. If a larger set was made
            // for them, they are still in the one before it.
            (_, self.state) = lost.pop_front().expect("one was dropped");
        } else {
            // A frame encoded after the dropped one ran on particles that
            // had missed its steps: start from the oldest step.
            self.waiting.clear();
            (self.state.cursor, self.state.shown) = Default::default();
        }
    }

    /// Lets go of every buffer.
    pub(super) fn let_go(&mut self) {
        *self = Self::default();
    }
}
