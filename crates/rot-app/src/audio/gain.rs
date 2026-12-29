//! Levels the mixer changes sample by sample: a voice's volume and fades, and
//! a bus's volume and fades.
//!
//! The main thread writes one packed command to an atomic; the audio thread
//! reads it at the start of each block and ramps from the level it has
//! reached. The latest command wins. Nothing here allocates on the audio
//! thread, and a ramp costs the same for every sample.
use super::beat::{ending_ramp, CueReader, Ending};
use super::mixer::db;
use kira::{
    effect::{Effect, EffectBuilder},
    info::Info,
    sound::Sound,
    Frame, Panning,
};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Arc,
};

/// The ramp a plain volume change takes so that it does not click.
pub(super) const DECLICK_SECONDS: f32 = 0.01;
/// The longest ramp a command can carry; longer requests are clamped.
const MAX_MILLIS: u32 = (1 << 22) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Curve {
    /// Straight from one level to the other.
    Linear,
    /// A quarter sine up or a quarter cosine down, so two crossing voices
    /// keep their summed power.
    EqualPower,
}

/// Commands for one level, shared by the main thread and the audio thread.
#[derive(Debug)]
pub(super) struct LevelControl {
    /// Target bits (32), milliseconds (22), curve (1), start (1),
    /// sequence (8).
    command: AtomicU64,
    /// Where a command with the start bit begins, as f32 bits.
    start: AtomicU32,
    sequence: AtomicU32,
    /// While set the ramp waits where it is.
    hold: AtomicBool,
    /// The level the first reader has reached, as f32 bits.
    reached: AtomicU32,
}

impl LevelControl {
    pub(super) fn new(level: f32) -> Arc<Self> {
        Arc::new(Self {
            command: AtomicU64::new(0),
            start: AtomicU32::new(0),
            sequence: AtomicU32::new(0),
            hold: AtomicBool::new(false),
            reached: AtomicU32::new(level.to_bits()),
        })
    }

    /// Move to `target` over `seconds` from wherever the level is when the
    /// audio thread reads this. 0 seconds uses the short de-click ramp.
    pub(super) fn ramp(&self, target: f32, seconds: f32, curve: Curve) {
        self.send(None, target, seconds, curve);
    }

    /// The same from a given level, for a reader that has not heard this
    /// level's earlier commands, such as a mixer opened in a fade.
    pub(super) fn ramp_from(&self, start: f32, target: f32, seconds: f32, curve: Curve) {
        self.send(Some(start), target, seconds, curve);
    }

    fn send(&self, start: Option<f32>, target: f32, seconds: f32, curve: Curve) {
        if let Some(start) = start {
            self.start.store(start.to_bits(), Ordering::Release);
        }
        let seconds = if seconds > 0.0 {
            seconds
        } else {
            DECLICK_SECONDS
        };
        let millis = ((seconds * 1000.0).round() as u32).clamp(1, MAX_MILLIS);
        // Sequence 1..=255, never 0, so no command packs to the initial 0.
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed) % 255 + 1;
        let packed = u64::from(target.max(0.0).to_bits()) << 32
            | u64::from(millis) << 10
            | u64::from(curve == Curve::EqualPower) << 9
            | u64::from(start.is_some()) << 8
            | u64::from(sequence);
        self.command.store(packed, Ordering::Release);
    }

    pub(super) fn hold(&self, hold: bool) {
        self.hold.store(hold, Ordering::Release);
    }

    pub(super) fn reached(&self) -> f32 {
        f32::from_bits(self.reached.load(Ordering::Acquire))
    }
}

/// The audio thread's side of one level.
#[derive(Debug)]
pub(super) struct Ramp {
    level: f32,
    from: f32,
    to: f32,
    done: u32,
    length: u32,
    curve: Curve,
    seen: u64,
}

impl Ramp {
    pub(super) fn new(level: f32) -> Self {
        Self {
            level,
            from: level,
            to: level,
            done: 0,
            length: 0,
            curve: Curve::Linear,
            seen: 0,
        }
    }

    /// A new reader starts at the level reached and takes the latest
    /// command from there. A path that joins during a ramp therefore runs
    /// that ramp's full length again from where the level is.
    fn join(control: &LevelControl) -> Self {
        Self::new(control.reached())
    }

    /// Take a new command, if there is one, at the start of a block.
    pub(super) fn poll(&mut self, control: &LevelControl, dt: f64) {
        let packed = control.command.load(Ordering::Acquire);
        if packed == self.seen {
            return;
        }
        self.seen = packed;
        let millis = (packed >> 10) as u32 & MAX_MILLIS;
        if packed >> 8 & 1 == 1 {
            self.level = f32::from_bits(control.start.load(Ordering::Acquire));
        }
        self.from = self.level;
        self.to = f32::from_bits((packed >> 32) as u32);
        self.curve = if packed >> 9 & 1 == 1 {
            Curve::EqualPower
        } else {
            Curve::Linear
        };
        self.done = 0;
        self.length = ((f64::from(millis) / 1000.0 / dt).round() as u32).max(1);
    }

    /// Move to `to` over `length` samples from here on.
    fn begin(&mut self, to: f32, length: usize, curve: Curve) {
        self.from = self.level;
        self.to = to;
        self.curve = curve;
        self.done = 0;
        self.length = (length as u32).max(1);
    }

    /// Take a plain change at once, for a sound that has not begun. A fade
    /// keeps its length for when it does.
    fn settle(&mut self, control: &LevelControl, dt: f64) {
        self.poll(control, dt);
        if f64::from(self.length) * dt <= f64::from(DECLICK_SECONDS) * 1.5 {
            self.done = self.length;
            self.level = self.to;
        }
    }

    pub(super) fn idle(&self) -> bool {
        self.done >= self.length
    }

    pub(super) fn level(&self) -> f32 {
        self.level
    }

    /// Advance one sample and return the level for it.
    pub(super) fn next(&mut self) -> f32 {
        if self.done < self.length {
            self.done += 1;
            self.level = if self.done == self.length {
                self.to
            } else {
                let t = self.done as f32 / self.length as f32;
                shape(self.from, self.to, t, self.curve)
            };
        }
        self.level
    }
}

/// The level a ramp from `from` to `to` has at `t` from 0 to 1.
pub(super) fn shape(from: f32, to: f32, t: f32, curve: Curve) -> f32 {
    rot_scene::component_audio::fade_level(from, to, t, curve == Curve::EqualPower)
}

/// A voice's sound with its volume applied here instead of by the sound:
/// `level` is the source's volume and fades, shared by the dry and spatial
/// paths, and `factor` is this path's share (spatial blend and falloff).
/// When neither moves the gain is the same amplitude the sound's own volume
/// gave before, so voices without fades render the same samples.
pub(super) struct GainSound {
    pub(super) inner: Box<dyn Sound>,
    pub(super) level_control: Arc<LevelControl>,
    pub(super) factor_control: Arc<LevelControl>,
    pub(super) level: Ramp,
    pub(super) factor: Ramp,
    pub(super) pan: Panning,
    /// Whether this path reports the level it reaches.
    pub(super) publish: bool,
    steady: (f32, f32, f32),
    /// What it does on the beats of the clock.
    cue: CueReader,
    /// Seconds a frame, once the first block has told it.
    dt: f64,
    /// Stopping on a beat: later levels do not bring it back.
    stopping: bool,
}

impl GainSound {
    pub(super) fn new(
        inner: Box<dyn Sound>,
        level_control: Arc<LevelControl>,
        factor_control: Arc<LevelControl>,
        pan: Panning,
        publish: bool,
        cue: CueReader,
    ) -> Self {
        let level = Ramp::join(&level_control);
        let factor = Ramp::join(&factor_control);
        Self {
            inner,
            level_control,
            factor_control,
            level,
            factor,
            pan,
            publish,
            steady: (f32::NAN, f32::NAN, 0.0),
            cue,
            dt: 1.0 / 48_000.0,
            stopping: false,
        }
    }

    fn steady_gain(&mut self) -> f32 {
        let key = (self.level.level(), self.factor.level());
        if (self.steady.0, self.steady.1) != key {
            self.steady = (key.0, key.1, db(key.0 * key.1).as_amplitude());
        }
        self.steady.2
    }

    /// Sound for `out`, its rate scaled by `rate`.
    fn sound(&mut self, out: &mut [Frame], dt: f64, rate: f64, info: &Info) {
        if out.is_empty() {
            return;
        }
        self.inner.process(out, dt * rate, info);
        if !self.stopping {
            self.level.poll(&self.level_control, dt);
        }
        self.factor.poll(&self.factor_control, dt);
        let hold = self.level_control.hold.load(Ordering::Acquire) && !self.stopping;
        if (self.level.idle() || hold) && self.factor.idle() {
            let gain = self.steady_gain();
            if gain != 1.0 || self.pan != Panning::CENTER {
                for frame in out.iter_mut() {
                    *frame = (*frame * gain).panned(self.pan);
                }
            }
        } else {
            for frame in out.iter_mut() {
                let level = if hold {
                    self.level.level()
                } else {
                    self.level.next()
                };
                let gain = level * self.factor.next();
                *frame = (*frame * gain).panned(self.pan);
            }
        }
        if self.cue.freezing(dt) {
            self.cue.shade(out, dt);
        }
    }

    /// Silence, with commands taken and nothing moved on.
    fn rest(&mut self, out: &mut [Frame], dt: f64, info: &Info) {
        if out.is_empty() {
            return;
        }
        // No time passes, so the sound stays where it is.
        self.inner.process(&mut [Frame::ZERO], 0.0, info);
        self.level.settle(&self.level_control, dt);
        self.factor.settle(&self.factor_control, dt);
        out.fill(Frame::ZERO);
    }

    fn run(&mut self, out: &mut [Frame], dt: f64, rate: f64, info: &Info) {
        let run = self.cue.run(out.len());
        let (sounds, still) = out.split_at_mut(run);
        self.sound(sounds, dt, rate, info);
        if !still.is_empty() {
            self.inner.process(&mut [Frame::ZERO], 0.0, info);
            still.fill(Frame::ZERO);
        }
    }

    fn end(&mut self, ending: Ending, dt: f64) {
        let (seconds, curve) = ending_ramp(ending);
        self.stopping |= ending == Ending::Stop;
        let length = (f64::from(seconds) / dt).round() as usize;
        self.level.begin(0.0, length, curve);
    }
}

impl Sound for GainSound {
    fn on_start_processing(&mut self) {
        self.inner.on_start_processing();
        self.cue.poll(self.dt);
    }

    fn process(&mut self, out: &mut [Frame], dt: f64, info: &Info) {
        self.dt = dt;
        let plan = self.cue.plan(out.len(), dt);
        let (silent, rest) = out.split_at_mut(plan.silent);
        self.rest(silent, dt, info);
        if let Some((frame, ending)) = plan.end {
            let (before, after) = rest.split_at_mut(frame - plan.silent);
            self.run(before, dt, plan.rate, info);
            self.end(ending, dt);
            self.run(after, dt, plan.rate, info);
        } else {
            self.run(rest, dt, plan.rate, info);
        }
        if self.stopping && (self.level.idle() || self.cue.frozen()) {
            self.cue.end();
        }
        if self.publish {
            self.level_control
                .reached
                .store(self.level.level().to_bits(), Ordering::Release);
        }
    }

    fn finished(&self) -> bool {
        self.inner.finished() || self.cue.ended()
    }
}

/// A bus's volume and fades, the last effect on its track. A plain change
/// ramps over 50 ms; a fade over its seconds. It waits while its track is
/// paused, and Master's waits while `hold` is set.
pub(super) struct BusGain {
    control: Arc<LevelControl>,
    ramp: Ramp,
    steady: (f32, f32),
}

pub(super) struct BusGainBuilder(pub(super) Arc<LevelControl>);

impl EffectBuilder for BusGainBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let ramp = Ramp::join(&self.0);
        (
            Box::new(BusGain {
                control: self.0,
                ramp,
                steady: (f32::NAN, 1.0),
            }),
            (),
        )
    }
}

impl Effect for BusGain {
    fn process(&mut self, input: &mut [Frame], dt: f64, _: &Info) {
        self.ramp.poll(&self.control, dt);
        let hold = self.control.hold.load(Ordering::Acquire);
        if self.ramp.idle() || hold {
            let level = self.ramp.level();
            if self.steady.0 != level {
                self.steady = (level, db(level).as_amplitude());
            }
            if self.steady.1 != 1.0 {
                for frame in input.iter_mut() {
                    *frame *= self.steady.1;
                }
            }
        } else {
            for frame in input.iter_mut() {
                *frame *= self.ramp.next();
            }
        }
        self.control
            .reached
            .store(self.ramp.level().to_bits(), Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_reaches_its_target_with_bounded_steps_and_restarts_from_where_it_is() {
        let control = LevelControl::new(1.0);
        let mut ramp = Ramp::new(1.0);
        let dt = 1.0 / 48_000.0;
        control.ramp(0.0, 1.0, Curve::Linear);
        ramp.poll(&control, dt);
        let mut previous = ramp.level();
        let mut largest = 0.0_f32;
        for _ in 0..24_000 {
            let level = ramp.next();
            largest = largest.max((level - previous).abs());
            previous = level;
        }
        assert!((previous - 0.5).abs() < 1e-4, "{previous}");
        assert!(largest <= 1.0 / 48_000.0 + 1e-6, "{largest}");
        // A new command starts from the level reached, not from 0 or 1.
        control.ramp(1.0, 0.5, Curve::EqualPower);
        ramp.poll(&control, dt);
        assert!(ramp.next() > 0.5);
        for _ in 0..24_000 {
            ramp.next();
        }
        assert_eq!(ramp.level(), 1.0);
        // The same command twice is still two commands.
        control.ramp(0.0, 0.0, Curve::Linear);
        ramp.poll(&control, dt);
        for _ in 0..1_000 {
            ramp.next();
        }
        assert_eq!(ramp.level(), 0.0);
        ramp.next();
        control.ramp(0.0, 0.0, Curve::Linear);
        ramp.poll(&control, dt);
        assert!(!ramp.idle());
    }

    #[test]
    fn equal_power_curves_keep_summed_power() {
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            let out = shape(1.0, 0.0, t, Curve::EqualPower);
            let into = shape(0.0, 1.0, t, Curve::EqualPower);
            assert!((out * out + into * into - 1.0).abs() < 1e-5, "{t}");
        }
    }
}
