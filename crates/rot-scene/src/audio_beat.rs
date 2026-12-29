//! The beat clock: the arithmetic the game's ticks and the mixer's samples
//! share, and the clock a scene has as its ticks count it.
//!
//! Beats are numbered from 0 inside the engine: beat 0 is beat 1 of bar 1.
//! Scripts read them from 1.
use serde::Serialize;

/// A sound asked for closer than this to a beat takes the one after, so the
/// request always reaches the mixer before its beat. In seconds, so it is
/// the same at any tick rate and tempo.
pub const BEAT_MARGIN_SECONDS: f64 = 0.06;
/// How long after `host.audio.start_clock` beat 1 is, so sounds asked for
/// in the same tick can start on it.
pub const START_LEAD_SECONDS: f64 = 0.1;
/// The beats a minute and the beats in a bar a clock can have.
pub const TEMPO_RANGE: std::ops::RangeInclusive<f64> = 20.0..=400.0;
pub const BEATS_IN_BAR_RANGE: std::ops::RangeInclusive<u32> = 1..=16;
/// A position this close before a beat has reached it, in beats. Ticks add
/// up to a beat with rounding.
const EPSILON: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BeatUnit {
    Beat,
    Bar,
}

/// A tempo or beats in a bar that begins at a beat still to come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatChange {
    pub beat: i64,
    pub tempo: f64,
    /// Set to start a new bar at the beat, with this many beats in it.
    pub beats_in_bar: Option<u32>,
}

/// A place in a count of beats, and how it goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatCount {
    /// Beats since beat 0; negative before it.
    pub position: f64,
    /// Beats a minute.
    pub tempo: f64,
    pub beats_in_bar: u32,
    /// The beat the tempo began at.
    pub since: i64,
    /// The beat the bars are counted from, and that bar's number from 0.
    pub meter_beat: i64,
    pub meter_bar: i64,
    pub change: Option<BeatChange>,
}

impl BeatCount {
    pub fn new(position: f64, tempo: f64, beats_in_bar: u32) -> Self {
        Self {
            position,
            tempo,
            beats_in_bar: beats_in_bar.max(1),
            since: i64::MIN,
            meter_beat: 0,
            meter_bar: 0,
            change: None,
        }
    }

    /// The last beat reached.
    pub fn index(&self) -> i64 {
        (self.position + EPSILON).floor() as i64
    }

    /// A beat's bar and place in it, both from 0, in the bars counted now.
    pub fn bar_of(&self, beat: i64) -> (i64, i64) {
        let from = beat - self.meter_beat;
        let bar = i64::from(self.beats_in_bar);
        (self.meter_bar + from.div_euclid(bar), from.rem_euclid(bar))
    }

    /// Seconds until `beat`, through a change on the way. Negative once it
    /// has passed.
    pub fn seconds_to(&self, beat: f64) -> f64 {
        if let Some(change) = &self.change {
            let at = change.beat as f64;
            if at < beat && at > self.position {
                return (at - self.position) * 60.0 / self.tempo
                    + (beat - at) * 60.0 / change.tempo;
            }
        }
        (beat - self.position) * 60.0 / self.tempo
    }

    /// The change, if `seconds` more reach it as [`Self::index`] counts.
    fn change_within(&self, seconds: f64) -> Option<BeatChange> {
        let reached = seconds + EPSILON * 60.0 / self.tempo;
        self.change
            .filter(|change| reached >= self.seconds_to(change.beat as f64))
    }

    /// Count `seconds` more.
    pub fn advance(&mut self, mut seconds: f64) {
        if let Some(change) = self.change_within(seconds) {
            seconds -= self.seconds_to(change.beat as f64).max(0.0);
            seconds = seconds.max(0.0);
            self.position = self.position.max(change.beat as f64);
            self.apply(change);
        }
        self.position += seconds * self.tempo / 60.0;
    }

    fn apply(&mut self, change: BeatChange) {
        if let Some(beats) = change.beats_in_bar {
            let (bar, beat) = self.bar_of(change.beat);
            self.meter_bar = bar + i64::from(beat > 0);
            self.meter_beat = change.beat;
            self.beats_in_bar = beats.max(1);
        }
        self.tempo = change.tempo;
        self.since = change.beat;
        self.change = None;
    }

    /// The first beat, or first beat of a bar, at or after `beat`.
    pub fn first_from(&self, on: BeatUnit, beat: i64) -> i64 {
        let change = self.change.filter(|change| change.beats_in_bar.is_some());
        if on == BeatUnit::Beat {
            return beat;
        }
        if let Some(change) = change.filter(|change| change.beat <= beat) {
            let mut after = *self;
            after.apply(change);
            return after.first_from(on, beat);
        }
        let place = self.bar_of(beat).1;
        let next = if place == 0 {
            beat
        } else {
            beat + i64::from(self.beats_in_bar) - place
        };
        change.map_or(next, |change| next.min(change.beat))
    }

    /// The beat or bar a request made now is for: the next one at least
    /// [`BEAT_MARGIN_SECONDS`] away.
    pub fn next(&self, on: BeatUnit) -> i64 {
        let mut then = *self;
        then.advance(BEAT_MARGIN_SECONDS);
        self.first_from(on, then.index() + 1)
    }

    /// The first beat or bar no more than `early` seconds behind.
    pub fn upcoming(&self, on: BeatUnit, early: f64) -> i64 {
        let from = self.position - early * self.tempo / 60.0;
        self.first_from(on, from.ceil() as i64)
    }

    /// Take the tempo, bars and changes of `other`, another count of the
    /// same beats, and keep this position. A tempo `other` has reached and
    /// this has not begins here on the same beat.
    pub fn follow(&mut self, other: &Self) {
        if other.since > self.since && self.position < other.since as f64 {
            self.change = Some(BeatChange {
                beat: other.since,
                tempo: other.tempo,
                beats_in_bar: (other.meter_beat == other.since).then_some(other.beats_in_bar),
            });
            return;
        }
        *self = Self {
            position: self.position,
            ..*other
        };
        self.advance(0.0);
    }
}

/// A scene's beat clock as its ticks count it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatClock {
    /// Goes up each time the clock starts, so a restart is told from a
    /// clock that goes on.
    pub run: u64,
    /// Where the count began.
    pub origin: f64,
    pub count: BeatCount,
    /// The Audio Source that sets the beat is paused.
    pub held: bool,
    /// The last beat scripts were told of.
    pub told: i64,
}

impl BeatClock {
    pub fn new(run: u64, origin: f64, tempo: f64, beats_in_bar: u32) -> Self {
        let count = BeatCount::new(origin, tempo, beats_in_bar);
        Self {
            run,
            origin,
            count,
            held: false,
            // A beat 0 at the start itself is still to be told.
            told: (origin - EPSILON).floor() as i64,
        }
    }

    /// The bar and beat reached, from 1, and how far to the next beat from
    /// 0 to 1. The bar is 0 or less before the first beat.
    pub fn place(&self) -> (i64, i64, f64) {
        let index = self.count.index();
        let (bar, beat) = self.count.bar_of(index);
        let part = (self.count.position - index as f64).clamp(0.0, 1.0);
        (bar + 1, beat + 1, part)
    }

    /// Count a tick, unless the clock is held. Returns each beat it
    /// reached, as its bar and beat from 1.
    pub fn tick(&mut self, seconds: f64) -> Vec<(i64, i64)> {
        if !self.held {
            // Told in two parts, so a beat before a change of bars is told
            // in the bars it was in.
            if let Some(change) = self.count.change_within(seconds) {
                let mut beats = self.tell(change.beat - 1);
                self.count.advance(seconds);
                beats.extend(self.tell(self.count.index()));
                return beats;
            }
            self.count.advance(seconds);
        }
        self.tell(self.count.index())
    }

    fn tell(&mut self, last: i64) -> Vec<(i64, i64)> {
        let first = (self.told + 1).max(0);
        self.told = self.told.max(last);
        (first..=last)
            .map(|beat| {
                let (bar, place) = self.count.bar_of(beat);
                (bar + 1, place + 1)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_of_any_length_reach_the_same_beats() {
        for rate in [20.0, 60.0, 144.0] {
            let mut clock = BeatClock::new(1, 0.0, 120.0, 4);
            let mut told = Vec::new();
            for _ in 0..(rate * 4.6) as u32 {
                told.extend(clock.tick(1.0 / rate));
            }
            let expected: Vec<_> = (0..10).map(|beat| (beat / 4 + 1, beat % 4 + 1)).collect();
            assert_eq!(told, expected, "{rate} ticks a second");
            let (bar, beat, part) = clock.place();
            assert_eq!((bar, beat), (3, 2));
            assert!((0.0..1.0).contains(&part), "{part}");
        }
    }

    #[test]
    fn the_first_beat_is_counted_down_to() {
        let mut clock = BeatClock::new(1, -0.5, 60.0, 4);
        assert_eq!(clock.place().0, 0);
        assert!(clock.tick(0.4).is_empty());
        assert_eq!(clock.tick(0.2), [(1, 1)]);
        assert_eq!((clock.place().0, clock.place().1), (1, 1));
    }

    #[test]
    fn a_request_takes_the_next_beat_past_the_margin() {
        // Half a second a beat, so the margin is 0.12 beats.
        let at = |position| BeatCount::new(position, 120.0, 4);
        assert_eq!(at(0.0).next(BeatUnit::Beat), 1, "on the beat itself");
        assert_eq!(at(0.87).next(BeatUnit::Beat), 1);
        assert_eq!(at(0.89).next(BeatUnit::Beat), 2);
        assert_eq!(at(0.0).next(BeatUnit::Bar), 4);
        assert_eq!(at(3.87).next(BeatUnit::Bar), 4);
        assert_eq!(at(3.89).next(BeatUnit::Bar), 8);
        assert_eq!(at(-0.2).next(BeatUnit::Bar), 0);
        assert_eq!(at(4.0).upcoming(BeatUnit::Bar, 0.0), 4);
        assert_eq!(at(4.01).upcoming(BeatUnit::Bar, 0.0), 8);
        assert_eq!(at(4.01).upcoming(BeatUnit::Bar, 0.01), 4);
    }

    #[test]
    fn a_change_begins_in_the_tick_that_reaches_its_beat() {
        // Ticks add up to a hair less than 8 beats.
        let mut count = BeatCount::new(7.95 - 1e-9, 60.0, 4);
        count.change = Some(BeatChange {
            beat: 8,
            tempo: 90.0,
            beats_in_bar: Some(3),
        });
        count.advance(0.05);
        assert_eq!((count.index(), count.position), (8, 8.0));
        assert_eq!((count.tempo, count.since), (90.0, 8));
    }

    #[test]
    fn a_change_keeps_the_beats_before_it_and_can_start_a_bar() {
        let mut count = BeatCount::new(0.0, 60.0, 4);
        count.change = Some(BeatChange {
            beat: 2,
            tempo: 120.0,
            beats_in_bar: Some(3),
        });
        assert_eq!(count.seconds_to(1.0), 1.0);
        assert_eq!(count.seconds_to(4.0), 3.0);
        assert_eq!(count.next(BeatUnit::Bar), 2);
        // A second count behind the first takes the change on its beat.
        let mut behind = count;
        count.advance(2.5);
        assert_eq!((count.position, count.tempo), (3.0, 120.0));
        assert_eq!((count.bar_of(2), count.bar_of(5)), ((1, 0), (2, 0)));
        assert_eq!(count.next(BeatUnit::Bar), 5);
        behind.change = None;
        behind.advance(1.5);
        behind.follow(&count);
        behind.advance(1.0);
        assert_eq!((behind.position, behind.bar_of(5)), (3.0, (2, 0)));
        let mut clock = BeatClock::new(1, 0.0, 60.0, 4);
        clock.count.change = Some(BeatChange {
            beat: 2,
            tempo: 60.0,
            beats_in_bar: Some(3),
        });
        assert_eq!(clock.tick(3.5), [(1, 1), (1, 2), (2, 1), (2, 2)]);
    }
}
