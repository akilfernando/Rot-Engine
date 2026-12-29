//! Network test conditions: a slow, uneven connection on one machine, like
//! Unity's Network Simulator or Unreal's network emulation.
//!
//! A game with conditions holds what it sends on each connection and
//! releases it, in the order it was sent, when it is due on the driver's
//! clock. Each frame waits the delay plus a random jitter up to its limit;
//! now and then one stalls for [`STALL_TIME`], as a lost TCP packet does
//! before it is sent again, and everything behind it waits too. Nothing is
//! reordered or dropped. The random choices come from the conditions' own
//! seed, one stream per connection, so the same seed gives the same
//! schedule and game randomness is untouched.
//!
//! The limits keep the longest wait each way, the largest delay, jitter
//! and stall together, at 1.3 s. A quiet connection pings every second,
//! so it is heard at least every 1.8 s, and a new one within 2.6 s, well
//! inside [`super::IDLE_TIMEOUT`]: no setting makes a game look gone.
use super::{Clock, MAX_QUEUED_BYTES};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The longest delay a frame is given.
pub const MAX_DELAY_MS: u32 = 500;
/// The largest random jitter added to the delay.
pub const MAX_JITTER_MS: u32 = 500;
/// The highest chance, per frame sent, of a stall.
pub const MAX_STALL_PERCENT: f32 = 10.0;
/// How long a stall holds a frame and everything sent after it: about a
/// TCP retransmission after a lost packet.
pub const STALL_TIME: Duration = Duration::from_millis(300);
/// Bytes one connection may hold on top of its send queue; past this the
/// peer is treated as not reading, as with the send queue's own limit.
const MAX_HELD_BYTES: usize = 8 * MAX_QUEUED_BYTES;

/// How slow and uneven a game's connections are made. All zero is off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NetConditions {
    /// Added to every frame sent, in milliseconds.
    pub delay_ms: u32,
    /// A random extra delay from 0 up to this, in milliseconds.
    pub jitter_ms: u32,
    /// The chance, from 0 to 10 per cent, that a frame stalls.
    pub stall_percent: f32,
    /// Where the random choices start.
    pub seed: u64,
}

impl NetConditions {
    /// Conditions within the limits, or why not.
    pub fn new(delay_ms: u32, jitter_ms: u32, stall_percent: f32) -> Result<Self, String> {
        if delay_ms > MAX_DELAY_MS {
            return Err(format!("The delay must be 0 to {MAX_DELAY_MS} ms."));
        }
        if jitter_ms > MAX_JITTER_MS {
            return Err(format!("The jitter must be 0 to {MAX_JITTER_MS} ms."));
        }
        if !(0.0..=MAX_STALL_PERCENT).contains(&stall_percent) {
            return Err(format!(
                "The stall chance must be 0 to {MAX_STALL_PERCENT} per cent."
            ));
        }
        Ok(Self {
            delay_ms,
            jitter_ms,
            stall_percent,
            seed: 0,
        })
    }

    /// The same conditions with their random choices starting at `seed`.
    pub fn with_seed(self, seed: u64) -> Self {
        Self { seed, ..self }
    }

    /// Whether these change nothing.
    pub fn is_off(&self) -> bool {
        self.delay_ms == 0 && self.jitter_ms == 0 && self.stall_percent <= 0.0
    }

    /// One line for a log: `delay 100 ms, jitter 20 ms, stalls 1%`.
    pub fn describe(&self) -> String {
        format!(
            "delay {} ms, jitter {} ms, stalls {}%",
            self.delay_ms, self.jitter_ms, self.stall_percent
        )
    }
}

/// What one connection holds back, with when each frame is due.
pub(super) struct Hold {
    conditions: NetConditions,
    clock: Clock,
    /// SplitMix64 state: small, fast and the same on every platform.
    random: u64,
    frames: VecDeque<(Instant, Vec<u8>)>,
    bytes: usize,
}

impl Hold {
    /// A hold for the connection numbered `stream` on this driver.
    pub(super) fn new(conditions: NetConditions, clock: Clock, stream: u64) -> Self {
        Self {
            conditions,
            clock,
            random: conditions.seed ^ stream.wrapping_mul(0xA076_1D64_78BD_642F),
            frames: VecDeque::new(),
            bytes: 0,
        }
    }

    fn next(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// When a frame sent now is due: never before the one sent before it.
    fn due(&mut self, now: Instant) -> Instant {
        let mut wait = Duration::from_millis(self.conditions.delay_ms.into());
        if self.conditions.jitter_ms > 0 {
            let range = u64::from(self.conditions.jitter_ms) * 1000 + 1;
            wait += Duration::from_micros(self.next() % range);
        }
        if self.conditions.stall_percent > 0.0 {
            let draw = (self.next() >> 11) as f64 / (1u64 << 53) as f64 * 100.0;
            if draw < f64::from(self.conditions.stall_percent) {
                wait += STALL_TIME;
            }
        }
        let due = now + wait;
        self.frames.back().map_or(due, |(last, _)| due.max(*last))
    }

    /// Holds `bytes` sent now; false past what a connection may hold.
    pub(super) fn push(&mut self, bytes: &[u8]) -> bool {
        if self.bytes + bytes.len() > MAX_HELD_BYTES {
            return false;
        }
        let due = self.due(self.clock.now());
        self.bytes += bytes.len();
        self.frames.push_back((due, bytes.to_vec()));
        true
    }

    /// Moves the frames that are due into `write`, oldest first, while it
    /// has room below the send queue's limit.
    pub(super) fn release(&mut self, write: &mut VecDeque<u8>) {
        let now = self.clock.now();
        while let Some((due, bytes)) = self.frames.front() {
            if *due > now || write.len() + bytes.len() > MAX_QUEUED_BYTES {
                break;
            }
            let (_, bytes) = self.frames.pop_front().expect("checked above");
            self.bytes -= bytes.len();
            write.extend(bytes);
        }
    }

    /// When each held frame is due, oldest first.
    #[cfg(test)]
    pub(super) fn schedule(&self) -> Vec<Instant> {
        self.frames.iter().map(|(due, _)| *due).collect()
    }
}
