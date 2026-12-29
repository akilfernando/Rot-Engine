//! Editable music scores and their deterministic WAV and MIDI interchange.
mod output;
mod synth;

pub(crate) use output::rendered_beat;
pub use output::{
    inspect_export, list_scores, load_score, publish_export, publish_export_if, save_score,
    save_score_if, ExportKind, ExportReceipt, ScoreDocument, CANCELLED, MISSING_SCORE,
    SCORE_EXISTS, STALE_OUTPUT, STALE_SCORE,
};

use crate::audio::MAX_SOUND_SECONDS;
use crate::SoundBeat;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const STEPS_PER_BAR: u8 = 16;
pub const SAMPLE_RATE: u32 = 48_000;
pub const MIDI_PPQN: u16 = 480;
const STEPS_PER_QUARTER: u64 = 4;
const MAX_COMPILED_NOTES: usize = 262_144;
const MAX_TEMPO_MICROSECONDS: u32 = 0x00ff_ffff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    #[default]
    Pulse,
    Saw,
}

impl Instrument {
    /// Zero-based General MIDI Lead 1 (square) and Lead 2 (sawtooth).
    pub const fn midi_program(self) -> u8 {
        match self {
            Self::Pulse => 80,
            Self::Saw => 81,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub pitch: u8,
    pub start: u8,
    pub duration: u8,
    pub velocity: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    pub id: String,
    pub name: String,
    pub notes: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Score {
    pub tempo_bpm: f64,
    pub instrument: Instrument,
    pub patterns: Vec<Pattern>,
    pub arrangement: Vec<String>,
}

impl Default for Score {
    fn default() -> Self {
        Self {
            tempo_bpm: 120.0,
            instrument: Instrument::Pulse,
            patterns: vec![Pattern {
                id: "a".into(),
                name: "A".into(),
                notes: Vec::new(),
            }],
            arrangement: vec!["a".into()],
        }
    }
}

/// A zero duration denotes note-off. Offs sort before ons at the same step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteEvent {
    pub step: u32,
    pub pitch: u8,
    pub duration: u8,
    pub velocity: u8,
}

#[derive(Debug)]
pub struct CompiledScore {
    events: Vec<NoteEvent>,
    tempo_us: u32,
    total_steps: u32,
    frame_count: usize,
    peak_velocity: u16,
    instrument: Instrument,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn validate_pattern(pattern: &Pattern) -> Result<(), String> {
    if !valid_id(&pattern.id) || pattern.name.trim().is_empty() || pattern.name.len() > 256 {
        return Err("Pattern requires an ID and a name (up to 256 bytes).".into());
    }
    let mut occupied = [0u32; 128];
    for note in &pattern.notes {
        let duration = u32::from(note.duration);
        let start = u32::from(note.start);
        if note.pitch > 127
            || !(1..=127).contains(&note.velocity)
            || duration == 0
            || start + duration > u32::from(STEPS_PER_BAR)
        {
            return Err(format!("Invalid note in pattern {:?}.", pattern.id));
        }
        let mask = ((1u32 << duration) - 1) << start;
        let pitches = &mut occupied[usize::from(note.pitch)];
        if *pitches & mask != 0 {
            return Err(format!(
                "Overlapping notes on pitch {} in pattern {:?}.",
                note.pitch, pattern.id
            ));
        }
        *pitches |= mask;
    }
    Ok(())
}

impl Score {
    /// Check every pattern, each reference and the expanded duration before rendering.
    pub fn compile(&self) -> Result<CompiledScore, String> {
        let duration = (60_000_000.0 / self.tempo_bpm).round();
        let min_us = (STEPS_PER_QUARTER * 1_000_000).div_ceil(u64::from(SAMPLE_RATE));
        if !self.tempo_bpm.is_finite()
            || self.tempo_bpm <= 0.0
            || !(min_us as f64..=f64::from(MAX_TEMPO_MICROSECONDS)).contains(&duration)
        {
            return Err(
                "Tempo must be positive and have a representable MIDI tempo and grid.".into(),
            );
        }
        let tempo_us = duration as u32;
        let total_steps = u32::try_from(self.arrangement.len())
            .ok()
            .and_then(|count| count.checked_mul(u32::from(STEPS_PER_BAR)))
            .ok_or("Arrangement is too long.")?;
        let max_frames = u64::from(MAX_SOUND_SECONDS) * u64::from(SAMPLE_RATE);
        let frames = step_frame(total_steps, tempo_us);
        if frames > max_frames || u64::from(total_steps) * ticks_per_step() > 0x0fff_ffff {
            return Err(format!(
                "Arrangement exceeds {MAX_SOUND_SECONDS} seconds or the MIDI tick limit."
            ));
        }
        let mut patterns = HashMap::new();
        for pattern in &self.patterns {
            validate_pattern(pattern)?;
            if patterns.insert(pattern.id.as_str(), pattern).is_some() {
                return Err(format!("Duplicate pattern ID {:?}.", pattern.id));
            }
        }
        let mut note_count = 0usize;
        for id in &self.arrangement {
            let pattern = patterns
                .get(id.as_str())
                .ok_or_else(|| format!("Arrangement refers to missing pattern {id:?}."))?;
            note_count = note_count.saturating_add(pattern.notes.len());
            if note_count > MAX_COMPILED_NOTES {
                return Err(format!(
                    "Arrangement exceeds {MAX_COMPILED_NOTES} note occurrences."
                ));
            }
        }

        let mut events = Vec::with_capacity(note_count * 2);
        for (bar, id) in (0..)
            .step_by(usize::from(STEPS_PER_BAR))
            .zip(&self.arrangement)
        {
            for note in &patterns[id.as_str()].notes {
                let step = bar + u32::from(note.start);
                events.push(NoteEvent {
                    step,
                    pitch: note.pitch,
                    duration: note.duration,
                    velocity: note.velocity,
                });
                events.push(NoteEvent {
                    step: step + u32::from(note.duration),
                    pitch: note.pitch,
                    duration: 0,
                    velocity: 0,
                });
            }
        }
        events.sort_unstable_by_key(|event| (event.step, event.duration != 0, event.pitch));
        let mut held = [0u8; 128];
        let mut velocity = 0u16;
        let mut peak_velocity = 0u16;
        for event in &events {
            let slot = &mut held[usize::from(event.pitch)];
            velocity = velocity - u16::from(*slot) + u16::from(event.velocity);
            *slot = event.velocity;
            peak_velocity = peak_velocity.max(velocity);
        }
        Ok(CompiledScore {
            events,
            tempo_us,
            total_steps,
            frame_count: frames as usize,
            peak_velocity,
            instrument: self.instrument,
        })
    }
}

impl CompiledScore {
    /// The beat its rendered sound keeps: four beats in a bar, from the
    /// first sample. None for a tempo outside what a sound can have.
    pub fn beat(&self) -> Option<SoundBeat> {
        let beat = SoundBeat::new(60_000_000.0 / f64::from(self.tempo_us));
        beat.validate().is_ok().then_some(beat)
    }
}

fn ticks_per_step() -> u64 {
    u64::from(MIDI_PPQN) / STEPS_PER_QUARTER
}

fn step_frame(step: u32, tempo_us: u32) -> u64 {
    let divisor = STEPS_PER_QUARTER * 1_000_000;
    // Accepted arrangements are checked before multiplying by the sample rate.
    let microsteps = u64::from(step) * u64::from(tempo_us);
    let whole = microsteps / divisor;
    let remainder = microsteps % divisor;
    whole * u64::from(SAMPLE_RATE) + (remainder * u64::from(SAMPLE_RATE) + divisor / 2) / divisor
}

impl CompiledScore {
    pub fn events(&self) -> &[NoteEvent] {
        &self.events
    }

    pub fn total_steps(&self) -> u32 {
        self.total_steps
    }

    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    pub fn midi(&self) -> Result<Vec<u8>, String> {
        let mut track = Vec::with_capacity(self.events.len() * 6 + 24);
        track.extend_from_slice(&[0, 0xff, 0x51, 3]);
        track.extend_from_slice(&self.tempo_us.to_be_bytes()[1..]);
        track.extend_from_slice(&[0, 0xff, 0x58, 4, 4, 2, 24, 8]);
        track.extend_from_slice(&[0, 0xc0, self.instrument.midi_program()]);
        let mut step = 0;
        for event in &self.events {
            write_delta(&mut track, event.step - step);
            let status = if event.duration == 0 { 0x80 } else { 0x90 };
            track.extend_from_slice(&[status, event.pitch, event.velocity]);
            step = event.step;
        }
        write_delta(&mut track, self.total_steps - step);
        track.extend_from_slice(&[0xff, 0x2f, 0]);
        let mut file = Vec::with_capacity(22 + track.len());
        file.extend_from_slice(b"MThd\0\0\0\x06\0\0\0\x01");
        file.extend_from_slice(&MIDI_PPQN.to_be_bytes());
        file.extend_from_slice(b"MTrk");
        file.extend_from_slice(&(track.len() as u32).to_be_bytes());
        file.extend_from_slice(&track);
        Ok(file)
    }
}

fn write_delta(track: &mut Vec<u8>, delta_steps: u32) {
    write_vlq(track, u64::from(delta_steps) * ticks_per_step());
}

fn write_vlq(track: &mut Vec<u8>, mut value: u64) {
    let mut bytes = [0u8; 4];
    let mut position = 3;
    bytes[position] = (value & 0x7f) as u8;
    while value > 0x7f {
        value >>= 7;
        position -= 1;
        bytes[position] = (value & 0x7f) as u8 | 0x80;
    }
    track.extend_from_slice(&bytes[position..]);
}
