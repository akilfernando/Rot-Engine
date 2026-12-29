//! The beat clock in samples. Kira's own clock moves a sound's start to the
//! edge of a 128 frame block, so the mixer counts beats itself: [`Line`] is
//! the count, moved on by an effect at the end of the main track, after
//! every voice of the block has read it. A voice that waits for a beat
//! ([`Cue`]) works out the frame it falls on and starts there.
//!
//! The game counts the same beats in ticks. Each commit tells the line
//! where the game is, and the line closes a difference by running the
//! sounds that go with it a little fast or slow, never by a jump in one.
use super::gain::{Curve, DECLICK_SECONDS};
use kira::{
    effect::{Effect, EffectBuilder},
    info::Info,
    Frame,
};
use rot_scene::audio_beat::{BeatCount, BeatUnit};
use std::sync::{
    atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering},
    Arc, Mutex, MutexGuard, TryLockError,
};

/// The game and the mixer may be this far apart, in seconds, before the
/// mixer closes the gap; a commit reaches it up to a frame and a buffer
/// late, so less than this is not a difference.
pub(super) const DRIFT_SECONDS: f64 = 0.03;
/// It goes on until this little is left.
const SETTLED_SECONDS: f64 = 0.005;
/// How much faster or slower sounds on the clock run meanwhile: a sixth of
/// a semitone.
pub(super) const DRIFT_RATE: f64 = 0.01;
/// The difference is averaged over about this long.
const DRIFT_AVERAGE_SECONDS: f64 = 0.25;

fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Longest wait for streamed sounds before a count starts without them.
const START_WAIT_SECONDS: f64 = 0.5;
/// A streamed sound with this many frames ahead of it starts in step.
const BUFFERED_FRAMES: usize = 2048;

/// How much of a streamed sound is ready to play. Kira plays silence, and
/// falls behind, while a stream has nothing yet.
#[derive(Debug)]
pub(super) struct Buffered {
    decoded: AtomicUsize,
    /// At least this many decoded frames are with the mixer.
    sent: AtomicUsize,
    left: usize,
}

impl Buffered {
    /// `left` frames are left to play from where it starts.
    pub(super) fn new(left: usize) -> Arc<Self> {
        Arc::new(Self {
            decoded: AtomicUsize::new(0),
            sent: AtomicUsize::new(0),
            left,
        })
    }

    /// The stream asks for more once all it had is with the mixer.
    pub(super) fn asked(&self) {
        let decoded = self.decoded.load(Ordering::Acquire);
        self.sent.store(decoded, Ordering::Release);
    }

    pub(super) fn decoded(&self, frames: usize) {
        self.decoded.fetch_add(frames, Ordering::AcqRel);
    }

    fn ready(&self) -> bool {
        self.sent.load(Ordering::Acquire) >= BUFFERED_FRAMES
            || self.decoded.load(Ordering::Acquire) >= self.left
    }
}

const OPEN: u8 = 0;
const COMMITTING: u8 = 1;
const READING: u8 = 2;

/// The count of beats shared by the main thread, which gives orders, and
/// the audio thread, which alone reads and moves it.
#[derive(Debug, Default)]
pub(super) struct Line {
    gate: AtomicU8,
    orders: Mutex<Orders>,
    live: Mutex<Live>,
    /// The last count that began to move.
    begun: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Orders {
    fresh: bool,
    clock: Option<ClockOrder>,
    /// Sound is paused: no voice moves.
    held: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ClockOrder {
    /// The count these beats are in; a new one starts the line again.
    pub(super) epoch: u64,
    /// The game's count at its last tick.
    pub(super) count: BeatCount,
    /// Where a new count starts.
    pub(super) start: f64,
    /// The source that sets the beat is paused.
    pub(super) held: bool,
}

/// While it lives, the audio thread reads no commands, so everything sent
/// meanwhile is read at one place in the sound.
pub(super) struct Gate(Arc<Line>);

impl Drop for Gate {
    fn drop(&mut self) {
        self.0.gate.store(OPEN, Ordering::Release);
    }
}

impl Line {
    /// Wait out a read, a few microseconds, and hold the next one off.
    pub(super) fn commit(self: &Arc<Self>) -> Gate {
        while self
            .gate
            .compare_exchange_weak(OPEN, COMMITTING, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::thread::yield_now();
        }
        Gate(Arc::clone(self))
    }

    /// Read commands on the audio thread, unless a commit is being written:
    /// then the next callback reads all of it.
    pub(super) fn read(&self, read: impl FnOnce()) {
        if self
            .gate
            .compare_exchange(OPEN, READING, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            read();
            self.gate.store(OPEN, Ordering::Release);
        }
    }

    /// The clock to follow, or none.
    pub(super) fn set_clock(&self, clock: Option<ClockOrder>) {
        let mut orders = lock(&self.orders);
        orders.clock = clock;
        orders.fresh = true;
    }

    pub(super) fn hold(&self, held: bool) {
        lock(&self.orders).held = held;
    }

    /// Whether a count has begun to move, so nothing starts with it now.
    pub(super) fn begun(&self, epoch: u64) -> bool {
        self.begun.load(Ordering::Acquire) == epoch
    }

    /// Beats counted since beat 0.
    pub(super) fn position(&self) -> f64 {
        lock(&self.live).count.position
    }

    /// How far the line is behind the game, in seconds, averaged.
    #[cfg(test)]
    pub(super) fn drift(&self) -> f64 {
        lock(&self.live).drift
    }
}

/// The audio thread's side.
#[derive(Clone, Copy, Debug)]
struct Live {
    /// 0 without a clock.
    epoch: u64,
    count: BeatCount,
    held: bool,
    /// A new count waits for the sounds that start with it, for this long
    /// yet, in seconds.
    gathering: Option<f64>,
    /// One of them was not ready this block.
    unready: bool,
    /// Frames until a clock held with its source stops: the source fades
    /// over them as it goes on.
    hold_in: Option<usize>,
    /// How fast it and its followers run: 1, or [`DRIFT_RATE`] off it.
    rate: f64,
    drift: f64,
    /// Seconds since the drift was last measured.
    unmeasured: f64,
    /// The tempo it had when its source's pitch changed: Kira moves a
    /// sound to its new pitch over one block, and so does the count.
    glide: Option<f64>,
    /// A voice on the clock sounded this block; and in the last.
    following: bool,
    followed: bool,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            epoch: 0,
            count: BeatCount::new(0.0, 120.0, 4),
            held: false,
            gathering: None,
            unready: false,
            hold_in: None,
            rate: 1.0,
            drift: 0.0,
            unmeasured: 0.0,
            glide: None,
            following: false,
            followed: false,
        }
    }
}

impl Live {
    fn take(&mut self, orders: &mut Orders, dt: f64) {
        self.held = orders.held;
        if !std::mem::take(&mut orders.fresh) {
            return;
        }
        let Some(order) = orders.clock else {
            *self = Self {
                held: self.held,
                ..Self::default()
            };
            return;
        };
        if self.epoch == order.epoch {
            let tempo = self.count.tempo;
            self.count.follow(&order.count);
            self.glide = (tempo != self.count.tempo).then_some(tempo);
            self.measure(&order.count);
        } else {
            *self = Self {
                epoch: order.epoch,
                count: BeatCount {
                    position: order.start,
                    ..order.count
                },
                held: self.held,
                gathering: Some(START_WAIT_SECONDS),
                ..Self::default()
            };
        }
        self.hold_in = match (order.held, self.hold_in) {
            (false, _) => None,
            (true, None) => Some(declick_frames(dt)),
            (true, left) => left,
        };
    }

    /// Compare with where the game is and settle how fast to run.
    fn measure(&mut self, game: &BeatCount) {
        let seconds = std::mem::take(&mut self.unmeasured);
        if self.held || self.hold_in.is_some() || self.gathering.is_some() {
            return;
        }
        let beat = 60.0 / self.count.tempo;
        let now = (game.position - self.count.position) * beat;
        self.drift += (1.0 - (-seconds / DRIFT_AVERAGE_SECONDS).exp()) * (now - self.drift);
        // Whole bars are only a matter of counting: the music is in step.
        let bar = f64::from(self.count.beats_in_bar) * beat;
        let bars = (self.drift / bar).round();
        self.drift -= bars * bar;
        self.count.position += bars * f64::from(self.count.beats_in_bar);
        let settled = if self.rate == 1.0 {
            DRIFT_SECONDS
        } else {
            SETTLED_SECONDS
        };
        if self.drift.abs() <= settled {
            self.rate = 1.0;
        } else if self.followed {
            self.rate = 1.0 + DRIFT_RATE * self.drift.signum();
        } else {
            // Nothing sounds on it, so nothing is heard to jump.
            self.count.position += self.drift / beat;
            self.drift = 0.0;
            self.rate = 1.0;
        }
    }

    /// The end of a block.
    fn advance(&mut self, frames: usize, dt: f64) {
        self.followed = std::mem::take(&mut self.following);
        let glide = self.glide.take();
        if self.held || self.epoch == 0 {
            return;
        }
        let unready = std::mem::take(&mut self.unready);
        if let Some(left) = &mut self.gathering {
            *left -= frames as f64 * dt;
            if !unready || *left <= 0.0 {
                self.gathering = None;
            }
            return;
        }
        let frames = match &mut self.hold_in {
            Some(left) => {
                let run = frames.min(*left);
                *left -= run;
                run
            }
            None => frames,
        };
        let seconds = frames as f64 * dt;
        self.unmeasured += seconds;
        let gliding = glide.map_or(1.0, |from| (1.0 + from / self.count.tempo) / 2.0);
        self.count.advance(seconds * self.rate * gliding);
        // What it gains on the game while it runs off its rate.
        self.drift -= seconds * (self.rate - 1.0);
    }

    /// Frames from the start of a block of `block` to a beat; none while it
    /// stands still.
    fn frames_to(&self, beat: i64, block: usize, dt: f64) -> Option<f64> {
        let mut frames = self.count.seconds_to(beat as f64) / self.rate / dt;
        if let Some(from) = self.glide.filter(|_| frames > 0.0) {
            // It runs at `from` of its tempo at first, and at all of it
            // after the block.
            let (from, block) = (from / self.count.tempo, block as f64);
            let (gained, bend) = ((1.0 + from) / 2.0 * block, (1.0 - from) / 2.0 / block);
            frames = if frames >= gained {
                block + frames - gained
            } else {
                2.0 * frames / (from + (from * from + 4.0 * bend * frames).sqrt())
            };
        }
        let still = self.held
            || self.gathering.is_some()
            || self.hold_in.is_some_and(|left| frames > left as f64);
        (!still).then_some(frames)
    }
}

/// Moves the line on, after every voice in the block.
struct LineEffect {
    line: Arc<Line>,
    dt: f64,
}

pub(super) struct LineBuilder(pub(super) Arc<Line>);

impl EffectBuilder for LineBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, ()) {
        (
            Box::new(LineEffect {
                line: self.0,
                dt: 1.0 / 48_000.0,
            }),
            (),
        )
    }
}

impl Effect for LineEffect {
    fn init(&mut self, sample_rate: u32, _: usize) {
        self.dt = 1.0 / f64::from(sample_rate);
    }

    fn on_change_sample_rate(&mut self, sample_rate: u32) {
        self.dt = 1.0 / f64::from(sample_rate);
    }

    fn on_start_processing(&mut self) {
        if let Some(mut orders) = try_lock(&self.line.orders) {
            lock(&self.line.live).take(&mut orders, self.dt);
        }
    }

    fn process(&mut self, input: &mut [Frame], dt: f64, _: &Info) {
        let mut live = lock(&self.line.live);
        live.advance(input.len(), dt);
        if live.gathering.is_none() {
            self.line.begun.store(live.epoch, Ordering::Release);
        }
    }
}

pub(super) fn declick_frames(dt: f64) -> usize {
    (f64::from(DECLICK_SECONDS) / dt).round() as usize
}

/// A beat to do something on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    /// The count the beat is in, 0 for one the game has left.
    pub(super) epoch: u64,
    pub(super) beat: i64,
    pub(super) on: BeatUnit,
}

/// When a voice starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Start {
    On(Target),
    /// Together with the count of this epoch.
    With(u64),
}

impl Target {
    /// Frames from the block's start to the beat. A beat in another count,
    /// or one that has passed, becomes the next, as the game counts it.
    fn frames(&mut self, live: &Live, block: usize, dt: f64) -> Option<f64> {
        if live.epoch == 0 {
            return None;
        }
        if self.epoch != live.epoch {
            self.epoch = live.epoch;
            self.beat = live.count.next(self.on);
        }
        let frames = live.frames_to(self.beat, block, dt)?;
        if frames >= -0.5 {
            return Some(frames.max(0.0));
        }
        self.beat = live.count.upcoming(self.on, 0.5 * dt);
        live.frames_to(self.beat, block, dt)
            .map(|frames| frames.max(0.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ending {
    /// Stop, over the short ramp that keeps it from clicking.
    Stop,
    FadeOut(f32),
}

/// What a voice does with the clock: the main thread's side.
#[derive(Debug)]
pub(super) struct Cue {
    line: Arc<Line>,
    orders: Mutex<CueOrders>,
    begun: AtomicBool,
    ended: AtomicBool,
    /// The `serial` of the last end that came.
    done: AtomicU32,
    /// The streams of its paths, which start as one.
    streams: Mutex<Vec<Arc<Buffered>>>,
    /// The beat they were not ready for.
    missed: AtomicI64,
}

#[derive(Clone, Copy, Debug, Default)]
struct CueOrders {
    end: Option<(Target, Ending)>,
    /// Goes up with each new `end`.
    serial: u32,
    /// Paused here instead of by Kira, frame for frame with the line.
    frozen: bool,
}

impl Cue {
    pub(super) fn voice(line: &Arc<Line>, start: Option<Start>, follows: bool) -> VoiceCue {
        VoiceCue {
            shared: Arc::new(Self {
                line: Arc::clone(line),
                orders: Mutex::default(),
                begun: AtomicBool::new(start.is_none()),
                ended: AtomicBool::new(false),
                done: AtomicU32::new(0),
                streams: Mutex::default(),
                missed: AtomicI64::new(i64::MIN),
            }),
            start,
            follows,
            end: None,
        }
    }
}

/// A voice's cue as the main thread keeps it.
pub(super) struct VoiceCue {
    shared: Arc<Cue>,
    pub(super) start: Option<Start>,
    /// It goes with the clock: drift moves it, and its pause is the line's.
    pub(super) follows: bool,
    end: Option<Target>,
}

impl VoiceCue {
    pub(super) fn waiting(&self) -> bool {
        !self.shared.begun.load(Ordering::Acquire)
    }

    /// It stopped on its beat; Kira does not know it is over.
    pub(super) fn ended(&self) -> bool {
        self.shared.ended.load(Ordering::Acquire)
    }

    pub(super) fn set_end(&mut self, end: Option<(Target, Ending)>) {
        if end.is_none() && self.end.is_none() {
            return;
        }
        self.end = end.map(|(target, _)| target);
        let mut orders = lock(&self.shared.orders);
        orders.end = end;
        orders.serial += 1;
    }

    /// Whether it already ends on an earlier beat than `target`.
    pub(super) fn ends_before(&self, target: Target) -> bool {
        self.end
            .is_some_and(|end| end.epoch == target.epoch && end.beat < target.beat)
    }

    pub(super) fn freeze(&self, frozen: bool) {
        lock(&self.shared.orders).frozen = frozen;
    }

    /// The audio thread's side, for one path of the voice.
    /// `stream` is how much of a streamed sound is ready.
    pub(super) fn reader(&self, stream: Option<Arc<Buffered>>) -> CueReader {
        let orders = *lock(&self.shared.orders);
        lock(&self.shared.streams).extend(stream);
        CueReader {
            start: self.start.filter(|_| self.waiting()),
            follows: self.follows,
            orders,
            ending: orders
                .end
                .filter(|_| orders.serial != self.shared.done.load(Ordering::Acquire)),
            frozen: orders.frozen,
            thaw: if orders.frozen { 0 } else { u32::MAX },
            running: 0,
            shared: Arc::clone(&self.shared),
        }
    }
}

/// How one path of a voice follows its cue.
pub(super) struct CueReader {
    shared: Arc<Cue>,
    start: Option<Start>,
    follows: bool,
    orders: CueOrders,
    /// The end still to come.
    ending: Option<(Target, Ending)>,
    frozen: bool,
    /// Frames of the ramp of a freeze that are up, 0 for silence.
    thaw: u32,
    /// Frames it still runs while frozen, as many as the line does.
    running: usize,
}

/// What a voice does in one block.
pub(super) struct Plan {
    /// Frames of silence before it sounds; the whole block while it waits
    /// or is frozen.
    pub(super) silent: usize,
    /// The frame an end falls on, and what it is.
    pub(super) end: Option<(usize, Ending)>,
    /// How much faster than its own rate it runs.
    pub(super) rate: f64,
}

impl Plan {
    const PLAIN: Self = Self {
        silent: 0,
        end: None,
        rate: 1.0,
    };
}

impl CueReader {
    /// Read orders, at the same place in the sound as Kira's commands.
    pub(super) fn poll(&mut self, dt: f64) {
        let Some(orders) = try_lock(&self.shared.orders) else {
            return;
        };
        if orders.serial != self.orders.serial {
            self.ending = orders.end;
        }
        self.orders = *orders;
        if orders.frozen && !self.frozen {
            self.running = declick_frames(dt);
        }
        self.frozen = orders.frozen;
    }

    /// What to do in a block of `frames`.
    pub(super) fn plan(&mut self, frames: usize, dt: f64) -> Plan {
        if self.start.is_none() && self.ending.is_none() && !self.follows && !self.freezing(dt) {
            return Plan::PLAIN;
        }
        let mut live = lock(&self.shared.line.live);
        let place = |target: &mut Target, live: &Live| {
            let frame = target.frames(live, frames, dt)?.round() as usize;
            (frame < frames).then_some(frame)
        };
        let mut plan = Plan {
            rate: if self.follows { live.rate } else { 1.0 },
            ..Plan::PLAIN
        };
        if let Some(start) = &mut self.start {
            // The first path of the block decides for both.
            let shared = &self.shared;
            let ready = || {
                shared.begun.load(Ordering::Acquire)
                    || lock(&shared.streams).iter().all(|stream| stream.ready())
            };
            let frame = match start {
                Start::On(target) => place(target, &live).filter(|_| {
                    let beat = target.beat;
                    let ready = shared.missed.load(Ordering::Acquire) != beat && ready();
                    if !ready {
                        // Too late for this one: it takes the next.
                        shared.missed.store(beat, Ordering::Release);
                        target.beat = live.count.first_from(target.on, beat + 1);
                    }
                    ready
                }),
                Start::With(epoch) => {
                    let gathering = live.epoch == *epoch && live.gathering.is_some();
                    live.unready |= gathering && !ready();
                    (!gathering).then_some(0)
                }
            };
            let Some(frame) = frame else {
                plan.silent = frames;
                return plan;
            };
            plan.silent = frame;
            self.start = None;
            self.shared.begun.store(true, Ordering::Release);
        }
        if let Some((target, ending)) = &mut self.ending {
            if let Some(frame) = place(target, &live) {
                plan.end = Some((frame.max(plan.silent), *ending));
                self.ending = None;
                self.shared
                    .done
                    .store(self.orders.serial, Ordering::Release);
            }
        }
        live.following |= self.follows && !self.frozen;
        plan
    }

    pub(super) fn frozen(&self) -> bool {
        self.frozen && self.running == 0
    }

    /// Whether a freeze holds or moves it.
    pub(super) fn freezing(&self, dt: f64) -> bool {
        self.frozen || (self.thaw as usize) < declick_frames(dt)
    }

    /// How many of `frames` it goes on for, all of them unless frozen.
    pub(super) fn run(&mut self, frames: usize) -> usize {
        if !self.frozen {
            return frames;
        }
        let run = frames.min(self.running);
        self.running -= run;
        run
    }

    /// Ramp a freeze in or out.
    pub(super) fn shade(&mut self, out: &mut [Frame], dt: f64) {
        let full = declick_frames(dt) as u32;
        self.thaw = self.thaw.min(full);
        for frame in out {
            if self.frozen {
                self.thaw = self.thaw.saturating_sub(1);
            } else {
                self.thaw = (self.thaw + 1).min(full);
            }
            *frame *= self.thaw as f32 / full as f32;
        }
    }

    pub(super) fn end(&self) {
        self.shared.ended.store(true, Ordering::Release);
    }

    pub(super) fn ended(&self) -> bool {
        self.shared.ended.load(Ordering::Acquire)
    }
}

/// The level a voice moves to at its end, over how many seconds.
pub(super) fn ending_ramp(ending: Ending) -> (f32, Curve) {
    match ending {
        Ending::Stop => (DECLICK_SECONDS, Curve::Linear),
        Ending::FadeOut(seconds) => (seconds, Curve::EqualPower),
    }
}

#[cfg(test)]
#[path = "beat_tests.rs"]
mod tests;
