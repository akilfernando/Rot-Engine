//! The engine's own bus effects: a low-pass or high-pass filter, a three-band
//! equaliser, a compressor that reports how far it pulls the level down, and
//! an echo whose time can change during Play.
//!
//! Each setting moves through a Kira [`Parameter`], so a change glides over
//! the tween it is sent with instead of stepping. An equaliser band at 0 dB
//! and a compressor that is off skip their work and leave every sample as it
//! came in. Nothing here allocates on the audio thread: the echo's line is
//! made when the track is built, long enough for the longest time.
use super::meter::Peak;
use kira::{
    command::{command_writer_and_reader, CommandReader, CommandWriter, ValueChangeCommand},
    effect::{Effect, EffectBuilder},
    info::Info,
    Decibels, Frame, Mix, Parameter, Tween, Tweenable, Value,
};
use rot_scene::audio_mixer::{BusCompressor, BusEq, FilterMix, LOW_PASS_RANGE};
use std::{f64::consts::PI, sync::Arc, time::Duration};

/// One setting on the audio thread: its parameter and the commands for it.
struct Setting<T: Tweenable + Send> {
    value: Parameter<T>,
    reader: CommandReader<ValueChangeCommand<T>>,
}

/// The main thread's side of one setting.
struct Control<T: Send + Copy>(CommandWriter<ValueChangeCommand<T>>);

impl<T: Send + Copy> Control<T> {
    fn set(&mut self, target: T, tween: Tween) {
        self.0.write(ValueChangeCommand {
            target: Value::Fixed(target),
            tween,
        });
    }
}

fn setting<T: Tweenable + Send>(initial: T) -> (Setting<T>, Control<T>) {
    let (writer, reader) = command_writer_and_reader();
    (
        Setting {
            value: Parameter::new(Value::Fixed(initial), initial),
            reader,
        },
        Control(writer),
    )
}

impl<T: Tweenable + Send + PartialEq> Setting<T> {
    fn poll(&mut self) {
        self.value.read_command(&mut self.reader);
    }

    /// Take a value sent at once, without its glide.
    fn poll_jump(&mut self) {
        if let Some(command) = self.reader.read() {
            // A new parameter: a set one would still slide over the block.
            self.value = Parameter::new(command.target, self.value.value());
        }
    }

    fn update(&mut self, seconds: f64, info: &Info) {
        self.value.update(seconds, info);
    }

    /// Whether the value changed during the block just updated.
    fn moving(&self) -> bool {
        self.value.previous_value() != self.value.value()
    }

    fn at(&self, amount: f64) -> T {
        self.value.interpolated_value(amount)
    }
}

// ---------------------------------------------------------------------------
// Filter

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pass {
    Low,
    High,
}

/// How a filter's sound is blended with the sound it takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Blend {
    /// As Kira's filter does, keeping the power of two unlike sounds: for a
    /// filter turned on or off by itself.
    Power,
    /// In even shares: for one a snapshot moves. It comes and goes nearly
    /// open, where it gives nearly the sound it takes, and the other blend
    /// would swell by 3 dB on the way.
    Even,
}

/// A bus's low-pass or high-pass. It renders the same samples as Kira's
/// filter except while a snapshot blends it in or out.
pub(super) struct BusFilter {
    pass: Pass,
    cutoff: Setting<f64>,
    wet: Setting<Mix>,
    blend: Blend,
    /// The blend last asked for. It is taken up once the filter is all in or
    /// all out, where the two give the same samples.
    next_blend: Blend,
    blends: CommandReader<Blend>,
    ic1: Frame,
    ic2: Frame,
}

pub(super) struct BusFilterBuilder {
    pub(super) pass: Pass,
    pub(super) cutoff: Option<f32>,
    pub(super) mix: FilterMix,
}

pub(super) struct BusFilterHandle {
    cutoff: Control<f64>,
    wet: Control<Mix>,
    blend: CommandWriter<Blend>,
    /// What was last sent.
    sent: (Option<f32>, FilterMix),
}

fn blend(moving: bool) -> Blend {
    if moving {
        Blend::Even
    } else {
        Blend::Power
    }
}

impl EffectBuilder for BusFilterBuilder {
    type Handle = BusFilterHandle;

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let open = match self.pass {
            Pass::Low => *LOW_PASS_RANGE.end(),
            Pass::High => *LOW_PASS_RANGE.start(),
        };
        let (cutoff, cutoff_control) = setting(f64::from(self.cutoff.unwrap_or(open)));
        let (wet, wet_control) = setting(Mix(self.mix.wet));
        let (blend_writer, blends) = command_writer_and_reader();
        let blend = blend(self.mix.moving);
        (
            Box::new(BusFilter {
                pass: self.pass,
                cutoff,
                wet,
                blend,
                next_blend: blend,
                blends,
                ic1: Frame::ZERO,
                ic2: Frame::ZERO,
            }),
            BusFilterHandle {
                cutoff: cutoff_control,
                wet: wet_control,
                blend: blend_writer,
                sent: (self.cutoff, self.mix),
            },
        )
    }
}

impl BusFilterHandle {
    /// Glide to `cutoff` and `mix` over `tween`. One turned off fades out
    /// where it is.
    pub(super) fn set(&mut self, cutoff: Option<f32>, mix: FilterMix, tween: Tween) {
        let (was, was_mix) = self.sent;
        if (was, was_mix) == (cutoff, mix) {
            return;
        }
        self.sent = (cutoff, mix);
        // The last step of a snapshot's move is still part of it.
        let by_snapshot = mix.moving || was_mix.moving;
        self.blend.write(blend(by_snapshot));
        if let Some(cutoff) = cutoff.filter(|_| was != cutoff) {
            // One that was off is there at once, unheard.
            let duration = if was.is_some() {
                tween.duration
            } else {
                Duration::ZERO
            };
            self.cutoff
                .set(f64::from(cutoff), Tween { duration, ..tween });
        }
        // A plain change sends it again, as it always has, so one made while
        // the filter fades in starts that fade over.
        if !by_snapshot || mix.wet != was_mix.wet {
            self.wet.set(Mix(mix.wet), tween);
        }
    }
}

impl Effect for BusFilter {
    fn on_start_processing(&mut self) {
        if let Some(blend) = self.blends.read() {
            self.next_blend = blend;
        }
        let wet = self.wet.value.value().0;
        if wet == 0.0 || wet == 1.0 {
            self.blend = self.next_blend;
        }
        // While a snapshot has it unheard it takes a cutoff at once, so it
        // never comes in on the way from the one it was last turned off at.
        if self.blend == Blend::Even && wet == 0.0 {
            self.cutoff.poll_jump();
        } else {
            self.cutoff.poll();
        }
        self.wet.poll();
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, info: &Info) {
        let seconds = dt * input.len() as f64;
        self.cutoff.update(seconds, info);
        self.wet.update(seconds, info);
        let coefficients = |cutoff: f64| {
            let g = (PI * (cutoff / (1.0 / dt)).clamp(0.0001, 0.5)).tan();
            let a1 = 1.0 / (1.0 + g * (g + 2.0));
            let a2 = g * a1;
            (a1 as f32, a2 as f32, (g * a2) as f32)
        };
        let moving = self.cutoff.moving();
        let (mut a1, mut a2, mut a3) = coefficients(self.cutoff.at(1.0));
        let frames = input.len() as f64;
        // An unheard filter still follows the sound, so it fades in clean.
        for (index, frame) in input.iter_mut().enumerate() {
            let amount = (index + 1) as f64 / frames;
            if moving {
                (a1, a2, a3) = coefficients(self.cutoff.at(amount));
            }
            let v3 = *frame - self.ic2;
            let v1 = self.ic1 * a1 + v3 * a2;
            let v2 = self.ic2 + self.ic1 * a2 + v3 * a3;
            self.ic1 = v1 * 2.0 - self.ic1;
            self.ic2 = v2 * 2.0 - self.ic2;
            let output = match self.pass {
                Pass::Low => v2,
                Pass::High => *frame - v1 * 2.0 - v2,
            };
            let wet = self.wet.at(amount).0.clamp(0.0, 1.0);
            let (wet, dry) = match self.blend {
                Blend::Power => (wet.sqrt(), (1.0 - wet).sqrt()),
                Blend::Even => (wet, 1.0 - wet),
            };
            *frame = output * wet + *frame * dry;
        }
    }
}

// ---------------------------------------------------------------------------
// Equaliser

#[derive(Clone, Copy)]
enum Shape {
    LowShelf,
    Bell,
    HighShelf,
}

/// The width of a shelf's turn: a Butterworth slope with no overshoot.
const SHELF_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// The Q of a bell `octaves` wide.
pub(super) fn bell_q(octaves: f32) -> f64 {
    let span = 2f64.powf(f64::from(octaves));
    span.sqrt() / (span - 1.0)
}

/// A state-variable filter's coefficients (Simper's form, as Kira's EQ
/// filter uses), kept as the f32 the samples are multiplied by.
#[derive(Clone, Copy, Default)]
struct Coefficients {
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

impl Coefficients {
    fn new(shape: Shape, frequency: f64, gain_db: f64, q: f64, dt: f64) -> Self {
        // Below the Nyquist frequency, where the tangent is finite.
        let relative = (frequency * dt).clamp(0.0001, 0.49);
        let a = 10f64.powf(gain_db / 40.0);
        let g = (PI * relative).tan();
        let q = q.max(0.01);
        let (g, k) = match shape {
            Shape::Bell => (g, 1.0 / (q * a)),
            Shape::LowShelf => (g / a.sqrt(), 1.0 / q),
            Shape::HighShelf => (g * a.sqrt(), 1.0 / q),
        };
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let (m0, m1, m2) = match shape {
            Shape::Bell => (1.0, k * (a * a - 1.0), 0.0),
            Shape::LowShelf => (1.0, k * (a - 1.0), a * a - 1.0),
            Shape::HighShelf => (a * a, k * (1.0 - a) * a, 1.0 - a * a),
        };
        Self {
            a1: a1 as f32,
            a2: a2 as f32,
            a3: a3 as f32,
            m0: m0 as f32,
            m1: m1 as f32,
            m2: m2 as f32,
        }
    }
}

struct Band {
    shape: Shape,
    frequency: Setting<f64>,
    gain: Setting<f64>,
    q: Setting<f64>,
    ic1: Frame,
    ic2: Frame,
}

struct BandControl {
    frequency: Control<f64>,
    gain: Control<f64>,
    q: Control<f64>,
}

/// One band's frequency, gain and Q from an equaliser; with none, the
/// default band, flat.
fn band_values(eq: Option<&BusEq>, shape: Shape) -> (f64, f64, f64) {
    let eq = eq.copied().unwrap_or_default();
    match shape {
        Shape::LowShelf => (f64::from(eq.low_hz), f64::from(eq.low_db), SHELF_Q),
        Shape::Bell => (
            f64::from(eq.mid_hz),
            f64::from(eq.mid_db),
            bell_q(eq.mid_octaves),
        ),
        Shape::HighShelf => (f64::from(eq.high_hz), f64::from(eq.high_db), SHELF_Q),
    }
}

fn band(eq: Option<&BusEq>, shape: Shape) -> (Band, BandControl) {
    let (frequency, gain, q) = band_values(eq, shape);
    let (frequency, frequency_control) = setting(frequency);
    let (gain, gain_control) = setting(gain);
    let (q, q_control) = setting(q);
    (
        Band {
            shape,
            frequency,
            gain,
            q,
            ic1: Frame::ZERO,
            ic2: Frame::ZERO,
        },
        BandControl {
            frequency: frequency_control,
            gain: gain_control,
            q: q_control,
        },
    )
}

impl Band {
    fn poll(&mut self) {
        self.frequency.poll();
        self.gain.poll();
        self.q.poll();
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, info: &Info) {
        let seconds = dt * input.len() as f64;
        self.frequency.update(seconds, info);
        self.gain.update(seconds, info);
        self.q.update(seconds, info);
        // A flat band passes every sample through untouched.
        if self.gain.value.previous_value() == 0.0 && self.gain.value.value() == 0.0 {
            self.ic1 = Frame::ZERO;
            self.ic2 = Frame::ZERO;
            return;
        }
        let moving = self.frequency.moving() || self.gain.moving() || self.q.moving();
        let at = |amount: f64| {
            Coefficients::new(
                self.shape,
                self.frequency.at(amount),
                self.gain.at(amount),
                self.q.at(amount),
                dt,
            )
        };
        let mut coefficients = at(1.0);
        let frames = input.len() as f64;
        for (index, frame) in input.iter_mut().enumerate() {
            if moving {
                coefficients = at((index + 1) as f64 / frames);
            }
            let Coefficients {
                a1,
                a2,
                a3,
                m0,
                m1,
                m2,
            } = coefficients;
            let v3 = *frame - self.ic2;
            let v1 = self.ic1 * a1 + v3 * a2;
            let v2 = self.ic2 + self.ic1 * a2 + v3 * a3;
            self.ic1 = v1 * 2.0 - self.ic1;
            self.ic2 = v2 * 2.0 - self.ic2;
            *frame = *frame * m0 + v1 * m1 + v2 * m2;
        }
    }
}

const SHAPES: [Shape; 3] = [Shape::LowShelf, Shape::Bell, Shape::HighShelf];

/// A three-band equaliser: a low shelf, a middle bell and a high shelf.
pub(super) struct BusEqualizer([Band; 3]);

pub(super) struct BusEqBuilder(pub(super) Option<BusEq>);

/// Moves an equaliser's bands. Clearing it brings every gain to 0 dB, after
/// which it costs nothing.
pub(super) struct BusEqHandle([BandControl; 3]);

impl EffectBuilder for BusEqBuilder {
    type Handle = BusEqHandle;

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let [(low, low_control), (mid, mid_control), (high, high_control)] =
            SHAPES.map(|shape| band(self.0.as_ref(), shape));
        (
            Box::new(BusEqualizer([low, mid, high])),
            BusEqHandle([low_control, mid_control, high_control]),
        )
    }
}

impl BusEqHandle {
    /// Glide to `eq` over `tween`. Turning the equaliser on (`was_on`
    /// false) moves each band to its frequency at once, while it is still
    /// flat, and then glides the gain; turning it off glides every gain to
    /// 0 dB and leaves the frequencies where they are.
    pub(super) fn set(&mut self, eq: Option<&BusEq>, was_on: bool, tween: Tween) {
        let now = Tween {
            duration: std::time::Duration::ZERO,
            ..tween
        };
        for (control, shape) in self.0.iter_mut().zip(SHAPES) {
            let (frequency, gain, q) = band_values(eq, shape);
            if eq.is_none() {
                control.gain.set(0.0, tween);
                continue;
            }
            let shape_tween = if was_on { tween } else { now };
            control.frequency.set(frequency, shape_tween);
            control.q.set(q, shape_tween);
            control.gain.set(gain, tween);
        }
    }
}

impl Effect for BusEqualizer {
    fn on_start_processing(&mut self) {
        for band in &mut self.0 {
            band.poll();
        }
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, info: &Info) {
        for band in &mut self.0 {
            band.process(input, dt, info);
        }
    }
}

// ---------------------------------------------------------------------------
// Compressor

/// A compressor linked across both channels: it follows the louder one in
/// decibels, pulls the level down by what is over the threshold less one
/// part in `ratio`, and records the largest reduction since the last read.
pub(super) struct Compressor {
    threshold: Setting<f64>,
    ratio: Setting<f64>,
    attack: Setting<f64>,
    release: Setting<f64>,
    makeup: Setting<f64>,
    /// 1 while the compressor is on and 0 while off, faded between.
    on: Setting<f64>,
    /// The reduction reached, in decibels.
    envelope: f32,
    reduction: Arc<Peak>,
}

pub(super) struct CompressorBuilder {
    pub(super) compressor: Option<BusCompressor>,
    pub(super) reduction: Arc<Peak>,
}

pub(super) struct CompressorHandle {
    threshold: Control<f64>,
    ratio: Control<f64>,
    attack: Control<f64>,
    release: Control<f64>,
    makeup: Control<f64>,
    on: Control<f64>,
}

/// The values a compressor runs with, in decibels and seconds; an absent
/// compressor keeps the defaults and is off.
fn compressor_values(compressor: Option<&BusCompressor>) -> [f64; 6] {
    let settings = compressor.copied().unwrap_or_default();
    [
        f64::from(settings.threshold_db),
        f64::from(settings.ratio),
        f64::from(settings.attack_ms) / 1000.0,
        f64::from(settings.release_ms) / 1000.0,
        f64::from(settings.makeup_db),
        if compressor.is_some() { 1.0 } else { 0.0 },
    ]
}

impl EffectBuilder for CompressorBuilder {
    type Handle = CompressorHandle;

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let [threshold, ratio, attack, release, makeup, on] =
            compressor_values(self.compressor.as_ref()).map(setting);
        (
            Box::new(Compressor {
                threshold: threshold.0,
                ratio: ratio.0,
                attack: attack.0,
                release: release.0,
                makeup: makeup.0,
                on: on.0,
                envelope: 0.0,
                reduction: self.reduction,
            }),
            CompressorHandle {
                threshold: threshold.1,
                ratio: ratio.1,
                attack: attack.1,
                release: release.1,
                makeup: makeup.1,
                on: on.1,
            },
        )
    }
}

impl CompressorHandle {
    /// Change the settings. Threshold, ratio and times take effect at once,
    /// smoothed by the attack and release, or glide with a snapshot
    /// (`moving`); makeup and turning it on or off glide over `tween`. A
    /// compressor turned off keeps its settings.
    pub(super) fn set(&mut self, compressor: Option<&BusCompressor>, moving: bool, tween: Tween) {
        let [threshold, ratio, attack, release, makeup, on] = compressor_values(compressor);
        let now = if moving {
            tween
        } else {
            Tween {
                duration: Duration::ZERO,
                ..tween
            }
        };
        if compressor.is_some() {
            self.threshold.set(threshold, now);
            self.ratio.set(ratio, now);
            self.attack.set(attack, now);
            self.release.set(release, now);
            self.makeup.set(makeup, tween);
        }
        self.on.set(on, tween);
    }
}

impl Effect for Compressor {
    fn on_start_processing(&mut self) {
        self.threshold.poll();
        self.ratio.poll();
        self.attack.poll();
        self.release.poll();
        self.makeup.poll();
        self.on.poll();
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, info: &Info) {
        let seconds = dt * input.len() as f64;
        for setting in [
            &mut self.threshold,
            &mut self.ratio,
            &mut self.attack,
            &mut self.release,
            &mut self.makeup,
            &mut self.on,
        ] {
            setting.update(seconds, info);
        }
        if self.on.value.previous_value() == 0.0 && self.on.value.value() == 0.0 {
            self.envelope = 0.0;
            return;
        }
        let threshold = self.threshold.value.value() as f32;
        let slope = 1.0 - 1.0 / self.ratio.value.value().max(1.0) as f32;
        let attack = (-dt / self.attack.value.value().max(1e-5)).exp() as f32;
        let release = (-dt / self.release.value.value().max(1e-5)).exp() as f32;
        let frames = input.len() as f64;
        let mut most = 0.0_f32;
        for (index, frame) in input.iter_mut().enumerate() {
            let amount = (index + 1) as f64 / frames;
            let on = self.on.at(amount) as f32;
            let makeup = self.makeup.at(amount) as f32;
            let level = frame.left.abs().max(frame.right.abs());
            let over = if level > 0.0 {
                (20.0 * level.log10() - threshold).max(0.0)
            } else {
                0.0
            };
            let target = over * slope;
            let coefficient = if target > self.envelope {
                attack
            } else {
                release
            };
            self.envelope = target + coefficient * (self.envelope - target);
            let reduction = self.envelope * on;
            most = most.max(reduction);
            let gain = 10f32.powf((makeup * on - reduction) / 20.0);
            *frame *= gain;
        }
        self.reduction.record(most);
    }
}

// ---------------------------------------------------------------------------
// Echo

/// The longest echo time, which sets the length of the line.
pub(super) const MAX_ECHO_SECONDS: f64 = 1.0;
/// How long a change of echo time takes: the repeats cross over from the
/// old time to the new one, so the change does not click.
const ECHO_CROSSFADE_SECONDS: f64 = 0.05;

/// An echo: each repeat comes `time` after the one before it, `feedback`
/// quieter. With a fixed time it renders the same samples as Kira's delay.
/// A new time crosses over from the old one in [`ECHO_CROSSFADE_SECONDS`];
/// a time sent during a crossover waits for it to finish.
pub(super) struct Echo {
    feedback: Setting<Decibels>,
    mix: Setting<Mix>,
    time: CommandReader<f64>,
    seconds: f64,
    pending: Option<f64>,
    sample_rate: u32,
    line: Vec<Frame>,
    write: usize,
    delay: usize,
    old_delay: usize,
    fade_left: usize,
    fade_length: usize,
}

pub(super) struct EchoBuilder {
    pub(super) seconds: f64,
    pub(super) feedback: Decibels,
    pub(super) mix: Mix,
}

pub(super) struct EchoHandle {
    feedback: Control<Decibels>,
    mix: Control<Mix>,
    time: CommandWriter<f64>,
}

impl EffectBuilder for EchoBuilder {
    type Handle = EchoHandle;

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let (feedback, feedback_control) = setting(self.feedback);
        let (mix, mix_control) = setting(self.mix);
        let (time_writer, time) = command_writer_and_reader();
        (
            Box::new(Echo {
                feedback,
                mix,
                time,
                seconds: self.seconds.clamp(0.0, MAX_ECHO_SECONDS),
                pending: None,
                sample_rate: 1,
                line: Vec::new(),
                write: 0,
                delay: 1,
                old_delay: 1,
                fade_left: 0,
                fade_length: 1,
            }),
            EchoHandle {
                feedback: feedback_control,
                mix: mix_control,
                time: time_writer,
            },
        )
    }
}

impl EchoHandle {
    pub(super) fn set_feedback(&mut self, feedback: Decibels, tween: Tween) {
        self.feedback.set(feedback, tween);
    }

    pub(super) fn set_mix(&mut self, mix: Mix, tween: Tween) {
        self.mix.set(mix, tween);
    }

    pub(super) fn set_time(&mut self, seconds: f64) {
        self.time.write(seconds.clamp(0.0, MAX_ECHO_SECONDS));
    }
}

impl Echo {
    fn resize(&mut self, sample_rate: u32) {
        let length = (MAX_ECHO_SECONDS * f64::from(sample_rate)) as usize + 1;
        self.sample_rate = sample_rate;
        self.line = vec![Frame::ZERO; length];
        self.write = 0;
        self.delay = self.frames(self.seconds);
        self.old_delay = self.delay;
        self.fade_left = 0;
        self.fade_length = ((ECHO_CROSSFADE_SECONDS * f64::from(sample_rate)) as usize).max(1);
    }

    /// Frames in `seconds`, rounded as Kira's delay rounds them.
    fn frames(&self, seconds: f64) -> usize {
        ((seconds * f64::from(self.sample_rate)) as usize).clamp(1, self.line.len().max(2) - 1)
    }
}

impl Effect for Echo {
    fn init(&mut self, sample_rate: u32, _: usize) {
        self.resize(sample_rate);
    }

    fn on_change_sample_rate(&mut self, sample_rate: u32) {
        self.resize(sample_rate);
    }

    fn on_start_processing(&mut self) {
        self.feedback.poll();
        self.mix.poll();
        if let Some(seconds) = self.time.read() {
            self.pending = Some(seconds);
        }
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, info: &Info) {
        let seconds = dt * input.len() as f64;
        self.feedback.update(seconds, info);
        self.mix.update(seconds, info);
        if self.fade_left == 0 {
            if let Some(seconds) = self.pending.take() {
                let delay = self.frames(seconds);
                self.seconds = seconds;
                if delay != self.delay {
                    self.old_delay = self.delay;
                    self.delay = delay;
                    self.fade_left = self.fade_length;
                }
            }
        }
        let length = self.line.len();
        if length < 2 {
            return;
        }
        let frames = input.len() as f64;
        for (index, frame) in input.iter_mut().enumerate() {
            let amount = (index + 1) as f64 / frames;
            let mut read = self.line[(self.write + length - self.delay) % length];
            if self.fade_left > 0 {
                let old = self.line[(self.write + length - self.old_delay) % length];
                self.fade_left -= 1;
                let toward = 1.0 - self.fade_left as f32 / self.fade_length as f32;
                read = old + (read - old) * toward;
            }
            // The same operations as Kira's delay, in the same order.
            read *= self.feedback.at(amount).as_amplitude();
            self.line[self.write] = *frame + read;
            self.write = (self.write + 1) % length;
            let mix = self.mix.at(amount).0.clamp(0.0, 1.0);
            *frame = read * mix.sqrt() + *frame * (1.0 - mix).sqrt();
        }
    }
}

#[cfg(test)]
#[path = "bus_effects_tests.rs"]
mod tests;
