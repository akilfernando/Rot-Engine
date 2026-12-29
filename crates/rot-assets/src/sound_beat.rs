//! The beat of a Sound: its tempo, the beats in a bar and where its first
//! beat is. An import setting, kept in the sidecar; the audio is not read.
use super::{error, AssetError};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// Beats a minute a Sound, or the beat clock, can have.
pub const TEMPO_RANGE: RangeInclusive<f64> = 20.0..=400.0;
/// Beats in one bar.
pub const BEATS_IN_BAR_RANGE: RangeInclusive<u32> = 1..=16;
/// The latest a first beat can be, in seconds from the start of the file.
pub const MAX_FIRST_BEAT_SECONDS: f64 = 60.0;
/// How far a loop's length may be from a whole number of beats for the clock
/// to count that whole number in it, in seconds.
pub const LOOP_TOLERANCE_SECONDS: f64 = 0.005;

fn four() -> u32 {
    4
}
fn is_four(beats: &u32) -> bool {
    *beats == 4
}
fn is_zero(seconds: &f64) -> bool {
    *seconds == 0.0
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundBeat {
    /// Beats a minute.
    pub tempo: f64,
    #[serde(default = "four", skip_serializing_if = "is_four")]
    pub beats_in_bar: u32,
    /// Seconds from the start of the file to beat 1 of bar 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first_beat: f64,
}

// Validated values are finite.
impl Eq for SoundBeat {}

impl SoundBeat {
    /// `tempo` beats a minute, four beats in a bar, from the file's start.
    pub fn new(tempo: f64) -> Self {
        Self {
            tempo,
            beats_in_bar: 4,
            first_beat: 0.0,
        }
    }

    pub fn validate(&self) -> Result<(), AssetError> {
        let (low, high) = (TEMPO_RANGE.start(), TEMPO_RANGE.end());
        if !TEMPO_RANGE.contains(&self.tempo) {
            return Err(error(format!("Tempo must be between {low} and {high}.")));
        }
        let (low, high) = (BEATS_IN_BAR_RANGE.start(), BEATS_IN_BAR_RANGE.end());
        if !BEATS_IN_BAR_RANGE.contains(&self.beats_in_bar) {
            return Err(error(format!(
                "Beats in Bar must be between {low} and {high}."
            )));
        }
        if !(0.0..=MAX_FIRST_BEAT_SECONDS).contains(&self.first_beat) {
            return Err(error(format!(
                "First Beat must be between 0 and {MAX_FIRST_BEAT_SECONDS} seconds."
            )));
        }
        Ok(())
    }

    /// The tempo the clock keeps for a sound `duration` seconds long. A
    /// loop within [`LOOP_TOLERANCE_SECONDS`] of a whole number of beats
    /// gives the tempo that puts that number in it, so a rounded tempo or a
    /// loop cut to whole samples does not drift from the count.
    pub fn clock_tempo(&self, duration: Option<f64>, looping: bool) -> f64 {
        let Some(duration) = duration.filter(|duration| looping && *duration > 0.0) else {
            return self.tempo;
        };
        let beats = (duration * self.tempo / 60.0).round();
        if beats < 1.0 || (duration - beats * 60.0 / self.tempo).abs() > LOOP_TOLERANCE_SECONDS {
            return self.tempo;
        }
        beats * 60.0 / duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_leaves_out_defaults_and_refuses_values_out_of_range() {
        let beat: SoundBeat = serde_json::from_str(r#"{"tempo":120.0}"#).unwrap();
        assert_eq!(beat, SoundBeat::new(120.0));
        assert_eq!(serde_json::to_string(&beat).unwrap(), r#"{"tempo":120.0}"#);
        let full = SoundBeat {
            beats_in_bar: 3,
            first_beat: 0.25,
            ..beat
        };
        full.validate().unwrap();
        let text = serde_json::to_string(&full).unwrap();
        assert_eq!(serde_json::from_str::<SoundBeat>(&text).unwrap(), full);
        for bad in [
            SoundBeat::new(19.0),
            SoundBeat::new(401.0),
            SoundBeat::new(f64::NAN),
            SoundBeat {
                beats_in_bar: 0,
                ..beat
            },
            SoundBeat {
                beats_in_bar: 17,
                ..beat
            },
            SoundBeat {
                first_beat: -0.1,
                ..beat
            },
            SoundBeat {
                first_beat: 61.0,
                ..beat
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_loop_near_a_whole_number_of_beats_sets_the_tempo() {
        // Two bars at 133 BPM, cut to whole samples and typed rounded.
        let frames = 173_233.0;
        let duration = frames / 48_000.0;
        let tempo = SoundBeat::new(133.0).clock_tempo(Some(duration), true);
        assert!((tempo * duration / 60.0 - 8.0).abs() < 1e-12, "{tempo}");
        assert!((tempo - 133.0).abs() < 0.01);
        // A length far from whole beats, or no loop, keeps the tempo.
        let beat = SoundBeat::new(120.0);
        assert_eq!(beat.clock_tempo(Some(4.2), true), 120.0);
        assert_eq!(beat.clock_tempo(Some(4.001), false), 120.0);
        assert_eq!(beat.clock_tempo(None, true), 120.0);
        assert_eq!(beat.clock_tempo(Some(0.01), true), 120.0);
    }
}
