//! Peak meters for the Audio Mixer pane: the audio thread keeps the largest
//! sample a track played since the last read, and reading it starts over.
//!
//! Kira skips a paused track's effects, so a meter on one is not written;
//! because a read resets it, a paused or silent bus reads 0 instead of the
//! last level it had.
use kira::{
    effect::{Effect, EffectBuilder},
    info::Info,
    Frame,
};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

/// The largest absolute sample since the last [`Peak::take`], as f32 bits.
/// Bits of non-negative floats order as the floats do, so `fetch_max` on
/// them keeps the larger level without a lock.
#[derive(Debug, Default)]
pub(super) struct Peak(AtomicU32);

impl Peak {
    pub(super) fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Keep `level` if it is the largest since the last read.
    pub(super) fn record(&self, level: f32) {
        if level > 0.0 && level.is_finite() {
            self.0.fetch_max(level.to_bits(), Ordering::AcqRel);
        }
    }

    /// The peak since the last read, and 0 for the next.
    pub(super) fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::AcqRel))
    }
}

/// A meter effect. It passes its input through unchanged.
pub(super) struct BusMeter(Arc<Peak>);

pub(super) struct BusMeterBuilder(pub(super) Arc<Peak>);

impl EffectBuilder for BusMeterBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        (Box::new(BusMeter(self.0)), ())
    }
}

impl Effect for BusMeter {
    fn process(&mut self, input: &mut [Frame], _: f64, _: &Info) {
        let peak = input.iter().fold(0.0_f32, |peak, frame| {
            peak.max(frame.left.abs()).max(frame.right.abs())
        });
        self.0.record(peak);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_keeps_the_largest_level_until_read() {
        let peak = Peak::new();
        for level in [0.25_f32, 0.5, 0.125] {
            peak.0.fetch_max(level.to_bits(), Ordering::AcqRel);
        }
        assert_eq!(peak.take(), 0.5);
        assert_eq!(peak.take(), 0.0);
    }
}
