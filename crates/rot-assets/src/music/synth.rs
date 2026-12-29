use super::{step_frame, CompiledScore, Instrument, NoteEvent, CANCELLED, SAMPLE_RATE};
use crate::{AudioClip, ResolvedSound};
use std::io::Cursor;
use std::sync::{Arc, OnceLock};

const TABLE_BITS: u32 = 11;
const TABLE_LENGTH: usize = 1 << TABLE_BITS;
const TABLE_MASK: usize = TABLE_LENGTH - 1;
const ENVELOPE: u32 = 1 << 12;
const HARMONIC_LIMIT: usize = 32;
const BLOCK_FRAMES: usize = 4_096;

type WaveTable = [i16; TABLE_LENGTH];
type TableCache = [OnceLock<Box<WaveTable>>; HARMONIC_LIMIT];
static PULSE: TableCache = [const { OnceLock::new() }; HARMONIC_LIMIT];
static SAW: TableCache = [const { OnceLock::new() }; HARMONIC_LIMIT];
static SINE: OnceLock<Box<[f64; TABLE_LENGTH]>> = OnceLock::new();

fn midi_frequency(pitch: u8) -> f64 {
    const SEMITONES: [f64; 12] = [
        1.0,
        1.0594630943592953,
        1.122462048309373,
        1.189207115002721,
        1.2599210498948732,
        1.3348398541700344,
        std::f64::consts::SQRT_2,
        1.4983070768766815,
        1.5874010519681994,
        1.681792830507429,
        1.7817974362806785,
        1.8877486253633868,
    ];
    let relative = i32::from(pitch) - 69;
    let octave = relative.div_euclid(12);
    let power = f64::from(1u32 << octave.unsigned_abs());
    let a = if octave < 0 {
        440.0 / power
    } else {
        440.0 * power
    };
    a * SEMITONES[relative.rem_euclid(12) as usize]
}

fn wave_table(instrument: Instrument, frequency: f64) -> &'static WaveTable {
    // Keep partials below Nyquist and leave margin for interpolation error.
    let harmonics = (f64::from(SAMPLE_RATE) * 0.45 / frequency) as usize;
    let harmonics = harmonics.clamp(1, HARMONIC_LIMIT);
    let table = match instrument {
        Instrument::Pulse => &PULSE[harmonics - 1],
        Instrument::Saw => &SAW[harmonics - 1],
    };
    table.get_or_init(|| {
        let sine = SINE.get_or_init(|| {
            Box::new(std::array::from_fn(|i| {
                (std::f64::consts::TAU * (i as f64 / TABLE_LENGTH as f64)).sin()
            }))
        });
        let harmonics: Vec<_> = (1..=harmonics)
            .filter(|n| instrument == Instrument::Saw || n % 2 != 0)
            .map(|n| {
                let sign = if instrument == Instrument::Saw && n % 2 == 0 {
                    -1.0
                } else {
                    1.0
                };
                (n, sign / n as f64)
            })
            .collect();
        let wave = Box::new(std::array::from_fn::<_, TABLE_LENGTH, _>(|i| {
            harmonics
                .iter()
                .map(|(n, gain)| sine[(i * n) & TABLE_MASK] * gain)
                .sum::<f64>()
        }));
        let peak = wave.iter().map(|value| value.abs()).fold(0.0_f64, f64::max);
        Box::new(std::array::from_fn(|i| {
            (wave[i] * (f64::from(i16::MAX) / peak)).round() as i16
        }))
    })
}

struct Voice {
    pitch: u8,
    velocity: i32,
    table: &'static WaveTable,
    phase: u32,
    phase_step: u32,
    start: usize,
    end: usize,
    attack: usize,
    release: usize,
}

impl Voice {
    fn new(event: NoteEvent, tempo_us: u32, instrument: Instrument) -> Self {
        let start = step_frame(event.step, tempo_us) as usize;
        let end = step_frame(event.step + u32::from(event.duration), tempo_us) as usize;
        let frequency = midi_frequency(event.pitch);
        // Limiting ramps to half the note keeps fast rhythms inside their cells.
        let half = ((end - start) / 2).max(1);
        Self {
            pitch: event.pitch,
            velocity: i32::from(event.velocity),
            table: wave_table(instrument, frequency),
            phase: 0,
            phase_step: (frequency * (4294967296.0 / f64::from(SAMPLE_RATE))).round() as u32,
            start,
            end,
            attack: half.min((SAMPLE_RATE / 1000 * 3) as usize),
            release: half.min((SAMPLE_RATE / 1000 * 7) as usize),
        }
    }

    fn mix(&mut self, offset: usize, buffer: &mut [i32]) {
        for (i, out) in buffer.iter_mut().enumerate() {
            let at = offset + i;
            let from_start = at - self.start;
            let from_end = self.end - at - 1;
            let envelope = if from_start < self.attack {
                (from_start * ENVELOPE as usize / self.attack) as i32
            } else if from_end < self.release {
                (from_end * ENVELOPE as usize / self.release) as i32
            } else {
                ENVELOPE as i32
            };

            let index = (self.phase >> (32 - TABLE_BITS)) as usize;
            let fraction = ((self.phase >> (32 - TABLE_BITS - 12)) & (ENVELOPE - 1)) as i32;
            let first = i32::from(self.table[index]);
            let next = i32::from(self.table[(index + 1) & TABLE_MASK]);
            let sample = first + ((next - first) * fraction) / ENVELOPE as i32;
            self.phase = self.phase.wrapping_add(self.phase_step);
            *out += (sample * self.velocity / 127) * envelope / ENVELOPE as i32;
        }
    }
}

impl CompiledScore {
    /// Produce bounded mono PCM. The callback runs at block boundaries and
    /// before allocation so obsolete worker jobs can stop without publishing.
    pub fn render_pcm(&self, keep_running: impl Fn() -> bool) -> Result<Vec<i16>, String> {
        if !keep_running() {
            return Err(CANCELLED.into());
        }
        if self.frame_count == 0 {
            return Err("Add at least one pattern to the arrangement before rendering.".into());
        }
        let mut pcm = vec![0; self.frame_count];
        let mut voices = Vec::<Voice>::new();
        let mut events = self.events.iter().copied().peekable();
        let mut cursor = 0;
        let mut mix = [0; BLOCK_FRAMES];
        // The summed peak velocity determines one gain for the cue. Chords
        // have headroom and successive notes keep their relative levels.
        let gain = 60_000 * 127 / i64::from(self.peak_velocity.max(254));
        while cursor < pcm.len() {
            if !keep_running() {
                return Err(CANCELLED.into());
            }
            while let Some(next) = events.peek() {
                if step_frame(next.step, self.tempo_us) as usize != cursor {
                    break;
                }
                let event = events.next().expect("peeked event");
                if event.duration == 0 {
                    voices.retain(|voice| voice.pitch != event.pitch);
                } else {
                    voices.push(Voice::new(event, self.tempo_us, self.instrument));
                }
            }
            let next_event = events.peek().map_or(self.frame_count, |event| {
                step_frame(event.step, self.tempo_us) as usize
            });
            let end = if voices.is_empty() {
                next_event
            } else {
                next_event.min(cursor + BLOCK_FRAMES)
            };
            let block = &mut mix[..if voices.is_empty() { 0 } else { end - cursor }];
            block.fill(0);
            for voice in &mut voices {
                voice.mix(cursor, block);
            }
            for (out, sample) in pcm[cursor..end].iter_mut().zip(block) {
                *out = (i64::from(*sample) * gain / 65_536) as i16;
            }
            cursor = end;
        }
        Ok(pcm)
    }

    /// Encode the same PCM the device audition receives.
    pub fn wav(&self, keep_running: impl Fn() -> bool) -> Result<Vec<u8>, String> {
        let samples = self.render_pcm(&keep_running)?;
        let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
        let mut writer = hound::WavWriter::new(
            Cursor::new(&mut bytes),
            hound::WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .map_err(|error| error.to_string())?;
        for block in samples.chunks(BLOCK_FRAMES) {
            if !keep_running() {
                return Err(CANCELLED.into());
            }
            for sample in block {
                writer
                    .write_sample(*sample)
                    .map_err(|error| error.to_string())?;
            }
        }
        writer.finalize().map_err(|error| error.to_string())?;
        Ok(bytes)
    }

    pub fn audition(&self, keep_running: impl Fn() -> bool) -> Result<Arc<ResolvedSound>, String> {
        let pcm = self.render_pcm(&keep_running)?;
        if !keep_running() {
            return Err(CANCELLED.into());
        }
        let frames = pcm
            .into_iter()
            .map(|sample| [f32::from(sample) / 32768.0; 2])
            .collect();
        Ok(Arc::new(ResolvedSound::Decoded(Arc::new(AudioClip {
            sample_rate: SAMPLE_RATE,
            channels: 1,
            frames,
            beat: None,
        }))))
    }
}
