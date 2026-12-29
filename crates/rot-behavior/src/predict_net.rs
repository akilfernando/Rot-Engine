//! **Host Decides**: what the host and the game that plays an object keep
//! for its `on_predict` steps. No Lua and no network in here.
//!
//! The playing game numbers its ticks and sends the input of the last few
//! again and again. The host runs each number once, in rising order, and
//! answers with the state and the last number it ran. The playing game
//! keeps its inputs and states until they are answered; where an answer
//! differs, it starts from the answer and runs the later inputs again.
//!
//! Nothing a client sends says where anything is. How fast its object may
//! go is decided by how many steps the host runs: one a tick on its own
//! clock, and up to [`ALLOWANCE`] more that were missed before.
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use glam::{DQuat, DVec3, EulerRot};

use crate::net::MAX_SYNC_TRANSLATION;
use crate::net_predict::{PredictInput, PredictState};

/// Steps the host can make up for after inputs arrived late.
pub(crate) const ALLOWANCE: u32 = 15;
/// Inputs waiting on the host for one object. Past this the oldest go.
pub(crate) const QUEUE: usize = 32;
/// With more than this waiting, the host runs two in a tick to catch up:
/// about two messages' worth, so an uneven connection runs evenly.
const WAITING: usize = 6;
/// Ticks the host may stay behind with no allowance left to catch up. Then
/// it passes over the oldest inputs, so a hitch adds no lasting delay.
const BEHIND: u32 = 60;
/// How far past the last input the host ran it takes one. A game that has
/// had no answer for [`HISTORY`] ticks stops, so an honest one stays below.
pub(crate) const AHEAD: u64 = 256;
/// Ticks without an answer the playing game keeps; then it stands still.
pub(crate) const HISTORY: usize = 120;
/// Ticks a correction takes to go out of sight: 0.15 seconds.
pub(crate) const GLIDE_TICKS: u32 = 9;
/// A correction longer than this many units jumps.
pub(crate) const JUMP: f64 = 3.0;
/// The longest between two messages about an object that is being played,
/// in ticks: 15 a second, also when its Send Rate is lower.
pub(crate) const MESSAGE_TICKS: u64 = 4;

/// An object's local position and Euler rotation.
pub(crate) type Place = ([f32; 3], [f32; 3]);

pub(crate) fn bits((translation, rotation): Place) -> [[u32; 3]; 2] {
    [translation, rotation].map(|vector| vector.map(f32::to_bits))
}

/// What moved an object other than its own steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Outside {
    shift: [f32; 3],
    turn: Option<[f32; 3]>,
}

impl Outside {
    pub(crate) fn between(before: Place, after: Place) -> Option<Self> {
        let [before_bits, after_bits] = [bits(before), bits(after)];
        (before_bits != after_bits).then(|| Self {
            shift: std::array::from_fn(|axis| after.0[axis] - before.0[axis]),
            turn: (before_bits[1] != after_bits[1]).then_some(after.1),
        })
    }

    /// Stays inside the world, where the object may be elsewhere by now.
    pub(crate) fn apply(self, state: &mut PredictState) {
        let end = MAX_SYNC_TRANSLATION;
        for (axis, shift) in self.shift.into_iter().enumerate() {
            state.translation[axis] = (state.translation[axis] + shift).clamp(-end, end);
        }
        if let Some(turn) = self.turn {
            state.rotation = turn;
        }
    }
}

/// On the host: the inputs of the peer that plays an object.
#[derive(Clone, Debug)]
pub(crate) struct Stream {
    pub(crate) peer: u32,
    /// The last number run, or passed over.
    last: Option<u64>,
    queue: BTreeMap<u64, Arc<PredictInput>>,
    allowance: u32,
    /// Ticks in a row that more than [`WAITING`] waited and nothing was left
    /// to catch up with.
    behind: u32,
    /// The host's tick, the number and the state of the last answer.
    answered: Option<(u64, u64, Arc<PredictState>)>,
    /// The last tick in which the host ran this peer's steps.
    played: u64,
}

impl Stream {
    pub(crate) fn new(peer: u32) -> Self {
        Self {
            peer,
            last: None,
            queue: BTreeMap::new(),
            allowance: 0,
            behind: 0,
            answered: None,
            played: 0,
        }
    }

    /// The host is about to run the peer's steps in its tick `now`. After a
    /// break, as when another peer or nobody played the object or the host
    /// was paused, what waited is old.
    pub(crate) fn play(&mut self, now: u64) {
        if self.played + 1 < now {
            self.queue.clear();
            self.answered = None;
        }
        self.played = now;
    }

    /// Takes the inputs numbered up to `newest`. One already run, already
    /// waiting or too far ahead is left out.
    pub(crate) fn take(&mut self, newest: u64, inputs: &[Arc<PredictInput>]) {
        let before = (inputs.len() as u64).saturating_sub(1);
        let Some(first) = newest.checked_sub(before) else {
            return;
        };
        for (number, input) in (first..=newest).zip(inputs) {
            let next = self
                .last
                .is_none_or(|last| number > last && number - last <= AHEAD);
            if number > 0 && next {
                self.queue
                    .entry(number)
                    .or_insert_with(|| Arc::clone(input));
            }
        }
        while self.queue.len() > QUEUE {
            self.queue.pop_first();
        }
    }

    /// The inputs to run in this tick of the host, called once in each.
    pub(crate) fn due(&mut self) -> Vec<Arc<PredictInput>> {
        self.allowance = (self.allowance + 1).min(ALLOWANCE);
        let count = if self.queue.len() > WAITING { 2 } else { 1 };
        let mut due = Vec::new();
        while due.len() < count && self.allowance > 0 {
            let Some((number, input)) = self.queue.pop_first() else {
                break;
            };
            self.last = Some(number);
            self.allowance -= 1;
            due.push(input);
        }
        self.behind = if self.allowance == 0 && self.queue.len() > WAITING {
            self.behind + 1
        } else {
            0
        };
        if self.behind >= BEHIND {
            self.behind = 0;
            while self.queue.len() > WAITING {
                self.last = self.queue.pop_first().map(|(number, _)| number);
            }
        }
        due
    }

    /// The last number run, 0 before the first.
    pub(crate) fn used(&self) -> u64 {
        self.last.unwrap_or(0)
    }

    /// Whether to answer now, `interval` ticks apart: when the state or the
    /// number moved on, at once for a new player, and once a second.
    pub(crate) fn answers(&mut self, now: u64, interval: u64, state: &Arc<PredictState>) -> bool {
        let used = self.used();
        let due = self.answered.as_ref().is_none_or(|(at, number, last)| {
            let age = now.saturating_sub(*at);
            age >= interval && (*number != used || last != state || age >= 60)
        });
        if due {
            self.answered = Some((now, used, Arc::clone(state)));
        }
        due
    }
}

/// The host's word on an object: its state after input `used`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Answer {
    /// The host's tick, so an older answer never replaces a newer one.
    pub(crate) tick: u64,
    pub(crate) used: u64,
    pub(crate) state: Arc<PredictState>,
}

/// One tick of the playing game.
#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub(crate) input: Arc<PredictInput>,
    /// What else moved the object just before.
    pub(crate) outside: Option<Outside>,
    /// The state after it.
    pub(crate) state: Arc<PredictState>,
}

/// In the game that plays an object: what it did that is not answered yet.
#[derive(Clone, Debug)]
pub(crate) struct Own {
    /// The state after number `answered`, where the records start.
    base: Arc<PredictState>,
    answered: u64,
    records: VecDeque<Record>,
    /// The host's tick of the newest answer taken.
    heard: u64,
    pub(crate) waiting: Option<Answer>,
    pub(crate) sent_at: Option<u64>,
}

impl Own {
    /// Starts after input `number`.
    pub(crate) fn new(state: Arc<PredictState>, number: u64) -> Self {
        Self {
            base: state,
            answered: number,
            records: VecDeque::new(),
            heard: 0,
            waiting: None,
            sent_at: None,
        }
    }

    /// The number of the newest input.
    pub(crate) fn newest(&self) -> u64 {
        self.answered.saturating_add(self.records.len() as u64)
    }

    pub(crate) fn state(&self) -> &Arc<PredictState> {
        self.records
            .back()
            .map_or(&self.base, |record| &record.state)
    }

    /// Whether another tick may run, or too many wait for an answer.
    pub(crate) fn has_room(&self) -> bool {
        self.records.len() < HISTORY
    }

    pub(crate) fn push(&mut self, record: Record) {
        self.records.push_back(record);
    }

    /// Keeps the newest answer for the next tick that runs.
    pub(crate) fn hear(&mut self, answer: Answer) {
        let newest = self.waiting.as_ref().map_or(self.heard, |last| last.tick);
        if answer.tick > newest {
            self.waiting = Some(answer);
        }
    }

    /// Takes the answer that waits: forgets what it covers and, when it
    /// differs from what happened here, returns the records to run again
    /// from its state, which is the new base.
    pub(crate) fn settle(&mut self) -> Option<Vec<Record>> {
        let answer = self.waiting.take()?;
        self.heard = answer.tick;
        if answer.used > self.newest() {
            // The host remembers inputs this game no longer knows of; lower
            // numbers would be old to it.
            self.records.clear();
            self.answered = answer.used;
            self.base = answer.state;
            return Some(Vec::new());
        }
        while self.answered < answer.used {
            let record = self.records.pop_front()?;
            self.base = record.state;
            self.answered += 1;
        }
        if self.base.close(&answer.state) {
            return None;
        }
        self.base = answer.state;
        Some(std::mem::take(&mut self.records).into())
    }

    /// The input of the newest ticks, oldest first, to send.
    pub(crate) fn tail(&self, count: usize) -> Vec<PredictInput> {
        let skip = self.records.len().saturating_sub(count);
        self.records
            .iter()
            .skip(skip)
            .map(|record| PredictInput::clone(&record.input))
            .collect()
    }
}

/// How far the picture still is from the true place after a correction.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    shift: DVec3,
    turn: DQuat,
    left: u32,
}

fn quat(euler: [f32; 3]) -> DQuat {
    let [x, y, z] = euler.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x).normalize()
}

impl Glide {
    /// The part of the way that is left now.
    fn now(&self) -> (DVec3, DQuat) {
        let part = f64::from(self.left) / f64::from(GLIDE_TICKS);
        (
            self.shift * part,
            DQuat::IDENTITY.slerp(self.turn, part).normalize(),
        )
    }

    /// The true place went from `before` to `after`; the picture stays and
    /// follows. `None` when it is too far and jumps.
    pub(crate) fn corrected(glide: Option<Self>, before: Place, after: Place) -> Option<Self> {
        let (shift, turn) = glide.map_or((DVec3::ZERO, DQuat::IDENTITY), |glide| glide.now());
        let place = |place: Place| DVec3::from_array(place.0.map(f64::from));
        let shift = shift + place(before) - place(after);
        let turn = (turn * quat(before.1) * quat(after.1).inverse()).normalize();
        (shift.length() <= JUMP).then_some(Self {
            shift,
            turn,
            left: GLIDE_TICKS,
        })
    }

    /// Where the picture shows an object that is at `place`, and what is
    /// left of the way after this tick.
    pub(crate) fn step(self, place: Place) -> (Place, Option<Self>) {
        let (shift, turn) = self.now();
        let translation = DVec3::from_array(place.0.map(f64::from)) + shift;
        let (z, y, x) = (turn * quat(place.1)).normalize().to_euler(EulerRot::ZYX);
        let rotation = if turn.angle_between(DQuat::IDENTITY) < 1.0e-6 {
            place.1
        } else {
            [x as f32, y as f32, z as f32]
        };
        let left = (self.left > 1).then(|| Self {
            left: self.left - 1,
            ..self
        });
        ((translation.as_vec3().to_array(), rotation), left)
    }
}

#[cfg(test)]
#[path = "predict_net_tests.rs"]
mod tests;
