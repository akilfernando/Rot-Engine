//! Ducking: one bus drops while another is loud.
//!
//! The listened bus's track has a [`LevelFollower`] after its volume. Each
//! audio block it writes that block's peak into a slot of the device's
//! [`DuckLevels`]. The ducked bus's track has a [`Duck`] after its effects
//! and before its volume, which reads the slot at the start of its own
//! block, so it hears the listened bus at most one block late. Neither side
//! locks or allocates: a slot is one atomic word, and the slot a follower
//! writes or a duck reads is sent as a plain number.
//!
//! Nothing here is game state. The duck changes only samples, and what it
//! holds down is read back only for the Audio Mixer pane.
use super::meter::Peak;
use kira::{
    command::{command_writer_and_reader, CommandReader, CommandWriter},
    effect::{Effect, EffectBuilder},
    info::Info,
    Frame,
};
use rot_scene::audio_mixer::BusDuck;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

/// How many buses can be listened to at once. A slot is taken by a bus ID
/// the first time a Duck listens to it and kept for the device's life.
pub(super) const DUCK_SLOTS: usize = 256;

/// How many of its own blocks a duck waits for a listened bus's next level
/// before it counts the bus as silent: a bus whose track was removed, or
/// that is paused, writes no more.
const STALE_BLOCKS: u32 = 8;

/// The latest block peak of each listened bus: the level's f32 bits in the
/// low half of the word and a count of the blocks written in the high half.
pub(super) struct DuckLevels(Box<[AtomicU64]>);

impl DuckLevels {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self((0..DUCK_SLOTS).map(|_| AtomicU64::new(0)).collect()))
    }

    fn write(&self, slot: u32, level: f32) {
        if let Some(word) = self.0.get(slot as usize) {
            let count = (word.load(Ordering::Relaxed) >> 32).wrapping_add(1);
            word.store(
                (count << 32) | u64::from(level.to_bits()),
                Ordering::Release,
            );
        }
    }

    /// The level and the count of blocks written.
    fn read(&self, slot: u32) -> (f32, u32) {
        let word = self
            .0
            .get(slot as usize)
            .map_or(0, |word| word.load(Ordering::Acquire));
        (f32::from_bits(word as u32), (word >> 32) as u32)
    }
}

// ---------------------------------------------------------------------------
// Follower

/// Writes its track's block peak into a slot, while it has one. It passes
/// every sample through unchanged.
pub(super) struct LevelFollower {
    levels: Arc<DuckLevels>,
    slot: Option<u32>,
    reader: CommandReader<Option<u32>>,
}

pub(super) struct LevelFollowerBuilder {
    pub(super) levels: Arc<DuckLevels>,
    pub(super) slot: Option<u32>,
}

/// Changes the slot a follower writes, or stops it writing.
pub(super) struct LevelFollowerHandle {
    writer: CommandWriter<Option<u32>>,
    slot: Option<u32>,
}

impl LevelFollowerHandle {
    pub(super) fn set(&mut self, slot: Option<u32>) {
        if self.slot != slot {
            self.slot = slot;
            self.writer.write(slot);
        }
    }
}

impl EffectBuilder for LevelFollowerBuilder {
    type Handle = LevelFollowerHandle;

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let (writer, reader) = command_writer_and_reader();
        (
            Box::new(LevelFollower {
                levels: self.levels,
                slot: self.slot,
                reader,
            }),
            LevelFollowerHandle {
                writer,
                slot: self.slot,
            },
        )
    }
}

impl Effect for LevelFollower {
    fn on_start_processing(&mut self) {
        if let Some(slot) = self.reader.read() {
            self.slot = slot;
        }
    }

    fn process(&mut self, input: &mut [Frame], _: f64, _: &Info) {
        let Some(slot) = self.slot else { return };
        let peak = input.iter().fold(0.0_f32, |peak, frame| {
            peak.max(frame.left.abs()).max(frame.right.abs())
        });
        self.levels
            .write(slot, if peak.is_finite() { peak } else { 0.0 });
    }
}

// ---------------------------------------------------------------------------
// Duck

/// A duck's settings on the audio thread: the slot it reads, the threshold
/// as a level, and the amount in decibels with the rates it moves at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DuckSettings {
    pub(super) slot: u32,
    threshold: f32,
    amount_db: f32,
    attack_seconds: f32,
    release_seconds: f32,
}

impl DuckSettings {
    pub(super) fn new(slot: u32, duck: &BusDuck) -> Self {
        Self {
            slot,
            threshold: 10f32.powf(duck.threshold_db / 20.0),
            amount_db: duck.amount_db.max(0.0),
            attack_seconds: duck.attack_ms.max(0.001) / 1000.0,
            release_seconds: duck.release_ms.max(0.001) / 1000.0,
        }
    }
}

/// Lowers its track by `amount_db` while the listened bus's last block
/// peaked above the threshold. The drop moves at a steady number of
/// decibels a second, so it reaches the whole amount in the attack time
/// and comes all the way back in the release time. While nothing is held
/// down it leaves every sample as it came in.
pub(super) struct Duck {
    levels: Arc<DuckLevels>,
    settings: Option<DuckSettings>,
    reader: CommandReader<Option<DuckSettings>>,
    /// The drop now, in decibels.
    reduction: f32,
    /// What the follower had written when last read, and how many of this
    /// duck's blocks it has stayed so.
    last_count: u32,
    unchanged: u32,
    /// The rate the drop last returned at, kept while turned off.
    release_rate: f32,
    held: Arc<Peak>,
}

pub(super) struct DuckBuilder {
    pub(super) levels: Arc<DuckLevels>,
    pub(super) settings: Option<DuckSettings>,
    /// The largest drop since the last read, in decibels.
    pub(super) held: Arc<Peak>,
}

pub(super) struct DuckHandle {
    writer: CommandWriter<Option<DuckSettings>>,
    settings: Option<DuckSettings>,
}

impl DuckHandle {
    /// New settings, or `None` to let the bus back up and stop.
    pub(super) fn set(&mut self, settings: Option<DuckSettings>) {
        if self.settings != settings {
            self.settings = settings;
            self.writer.write(settings);
        }
    }
}

impl EffectBuilder for DuckBuilder {
    type Handle = DuckHandle;

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let (writer, reader) = command_writer_and_reader();
        (
            Box::new(Duck {
                levels: self.levels,
                settings: self.settings,
                reader,
                reduction: 0.0,
                last_count: 0,
                unchanged: STALE_BLOCKS,
                release_rate: 0.0,
                held: self.held,
            }),
            DuckHandle {
                writer,
                settings: self.settings,
            },
        )
    }
}

impl Duck {
    /// Whether the listened bus is louder than the threshold now.
    fn loud(&mut self, settings: &DuckSettings) -> bool {
        let (level, count) = self.levels.read(settings.slot);
        if count != self.last_count {
            self.last_count = count;
            self.unchanged = 0;
        } else {
            self.unchanged = self.unchanged.saturating_add(1);
        }
        self.unchanged < STALE_BLOCKS && level > settings.threshold
    }
}

impl Effect for Duck {
    fn on_start_processing(&mut self) {
        if let Some(settings) = self.reader.read() {
            self.settings = settings;
        }
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, _: &Info) {
        let settings = self.settings;
        let (target, attack_rate) = match settings {
            Some(settings) => {
                self.release_rate = settings.amount_db / settings.release_seconds;
                let target = if self.loud(&settings) {
                    settings.amount_db
                } else {
                    0.0
                };
                (target, settings.amount_db / settings.attack_seconds)
            }
            None => (0.0, 0.0),
        };
        if self.reduction == 0.0 && target == 0.0 {
            return;
        }
        let dt = dt as f32;
        let mut most = 0.0_f32;
        for frame in input.iter_mut() {
            self.reduction = if target > self.reduction {
                (self.reduction + attack_rate * dt).min(target)
            } else {
                (self.reduction - self.release_rate * dt).max(target)
            };
            most = most.max(self.reduction);
            *frame *= 10f32.powf(-self.reduction / 20.0);
        }
        self.held.record(most);
    }
}

#[cfg(test)]
#[path = "duck_tests.rs"]
mod tests;
