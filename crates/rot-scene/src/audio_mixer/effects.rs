//! The effects of one bus as one value: what a snapshot stores beside a
//! bus's volume, and what the mixer plays.
use super::{
    check, AudioBus, BusCompressor, BusEq, DEFAULT_ECHO_FEEDBACK_DB, DEFAULT_ECHO_MS,
    DEFAULT_REVERB_DAMPING, DEFAULT_REVERB_SIZE, ECHO_FEEDBACK_RANGE, ECHO_TIME_RANGE,
    LOW_PASS_RANGE, REVERB_TUNING_RANGE,
};
use serde::{Deserialize, Serialize};

/// A bus's filters, equaliser, reverb, echo and compressor. Its Duck is not
/// among them. Every field is written, so a filter, equaliser or compressor
/// that is off is stored as null; one left out of a file is off too.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BusEffects {
    pub low_pass_hz: Option<f32>,
    pub high_pass_hz: Option<f32>,
    pub reverb: f32,
    pub reverb_size: f32,
    pub reverb_damping: f32,
    pub echo: f32,
    pub echo_ms: f32,
    pub echo_feedback_db: f32,
    pub eq: Option<BusEq>,
    pub compressor: Option<BusCompressor>,
}

/// No effects.
impl Default for BusEffects {
    fn default() -> Self {
        Self {
            low_pass_hz: None,
            high_pass_hz: None,
            reverb: 0.0,
            reverb_size: DEFAULT_REVERB_SIZE,
            reverb_damping: DEFAULT_REVERB_DAMPING,
            echo: 0.0,
            echo_ms: DEFAULT_ECHO_MS,
            echo_feedback_db: DEFAULT_ECHO_FEEDBACK_DB,
            eq: None,
            compressor: None,
        }
    }
}

impl BusEffects {
    /// Why a value is refused, without the bus name or a full stop.
    pub fn validate(&self) -> Result<(), String> {
        for (cutoff, name) in [
            (self.low_pass_hz, "low-pass cutoff"),
            (self.high_pass_hz, "high-pass cutoff"),
        ] {
            if let Some(cutoff) = cutoff {
                check(cutoff, LOW_PASS_RANGE, name, " Hz")?;
            }
        }
        check(self.reverb, 0.0..=1.0, "reverb", "")?;
        check(self.echo, 0.0..=1.0, "echo", "")?;
        check(self.reverb_size, REVERB_TUNING_RANGE, "reverb size", "")?;
        check(
            self.reverb_damping,
            REVERB_TUNING_RANGE,
            "reverb damping",
            "",
        )?;
        check(self.echo_ms, ECHO_TIME_RANGE, "echo time", " ms")?;
        check(
            self.echo_feedback_db,
            ECHO_FEEDBACK_RANGE,
            "echo feedback",
            " dB",
        )?;
        self.eq.as_ref().map_or(Ok(()), BusEq::validate)?;
        self.compressor
            .as_ref()
            .map_or(Ok(()), BusCompressor::validate)
    }

    /// How much of the sound goes through the low-pass and the high-pass
    /// while they stand still: all or none.
    pub fn filters_wet(&self) -> [f32; 2] {
        [self.low_pass_hz, self.high_pass_hz].map(|hz| if hz.is_some() { 1.0 } else { 0.0 })
    }

    /// Why Master may not have these effects, as a whole sentence: it takes
    /// an equaliser and a compressor only, and no reverb or echo tuning.
    pub fn refused_on_master(&self) -> Option<&'static str> {
        let none = Self::default();
        if self.low_pass_hz.is_some() {
            Some("Master cannot have a low-pass filter; filter the other buses.")
        } else if self.high_pass_hz.is_some() {
            Some("Master cannot have a high-pass filter; filter the other buses.")
        } else if (self.reverb, self.reverb_size, self.reverb_damping)
            != (none.reverb, none.reverb_size, none.reverb_damping)
        {
            Some("Master cannot have reverb; add it to the other buses.")
        } else if (self.echo, self.echo_ms, self.echo_feedback_db)
            != (none.echo, none.echo_ms, none.echo_feedback_db)
        {
            Some("Master cannot have an echo; add it to the other buses.")
        } else {
            None
        }
    }
}

/// `from` to `to` in even steps.
fn even(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// `from` to `to` by ratio, as pitch is heard.
fn by_ratio(from: f32, to: f32, t: f32) -> f32 {
    let value = f64::from(from) * f64::from(to / from).powf(f64::from(t));
    (value as f32).clamp(from.min(to), from.max(to))
}

/// A filter's cutoff on the way. One that is off is at `open`, the end of
/// the range where it lets the most through.
fn cutoff(from: Option<f32>, to: Option<f32>, open: f32, t: f32) -> Option<f32> {
    (from.is_some() || to.is_some()).then(|| by_ratio(from.unwrap_or(open), to.unwrap_or(open), t))
}

/// How much of a bus's sound goes through one of its filters. Even a filter
/// at the end of its range lowers the sounds there, so one that comes or goes
/// with a snapshot is blended with the sound it takes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilterMix {
    /// 0 for none of the sound, 1 for all of it.
    pub wet: f32,
    /// A snapshot is moving the filter or this blend.
    pub moving: bool,
}

/// The blend on the way. A filter that comes or goes does so while its
/// cutoff is within an octave of the open end, or over the whole move if
/// that is shorter.
fn wet(start: f32, cutoffs: (Option<f32>, Option<f32>), open: f32, t: f32) -> f32 {
    let (from, to) = cutoffs;
    let octaves = (to.unwrap_or(open) / from.unwrap_or(open)).log2().abs();
    let steepness = octaves.max(1.0);
    if to.is_some() {
        even(start, 1.0, (t * steepness).min(1.0))
    } else {
        start * ((1.0 - t) * steepness).min(1.0)
    }
}

/// An equaliser on the way. One that is off is the other with every band
/// at 0 dB.
fn eq(from: Option<BusEq>, to: Option<BusEq>, t: f32) -> Option<BusEq> {
    let flat = |eq: BusEq| BusEq {
        low_db: 0.0,
        mid_db: 0.0,
        high_db: 0.0,
        ..eq
    };
    let a = from.or(to.map(flat))?;
    let b = to.unwrap_or(flat(a));
    Some(BusEq {
        low_hz: by_ratio(a.low_hz, b.low_hz, t),
        low_db: even(a.low_db, b.low_db, t),
        mid_hz: by_ratio(a.mid_hz, b.mid_hz, t),
        mid_db: even(a.mid_db, b.mid_db, t),
        mid_octaves: even(a.mid_octaves, b.mid_octaves, t),
        high_hz: by_ratio(a.high_hz, b.high_hz, t),
        high_db: even(a.high_db, b.high_db, t),
    })
}

/// A compressor on the way. One that is off is the other at a ratio of 1
/// with no makeup gain.
fn compressor(
    from: Option<BusCompressor>,
    to: Option<BusCompressor>,
    t: f32,
) -> Option<BusCompressor> {
    let idle = |compressor: BusCompressor| BusCompressor {
        ratio: 1.0,
        makeup_db: 0.0,
        ..compressor
    };
    let a = from.or(to.map(idle))?;
    let b = to.unwrap_or(idle(a));
    Some(BusCompressor {
        threshold_db: even(a.threshold_db, b.threshold_db, t),
        ratio: even(a.ratio, b.ratio, t),
        attack_ms: even(a.attack_ms, b.attack_ms, t),
        release_ms: even(a.release_ms, b.release_ms, t),
        makeup_db: even(a.makeup_db, b.makeup_db, t),
    })
}

/// A bus's effects moving to what the bus holds, counted as a [`BusFade`] is.
/// An effect whose `from` is what the bus holds stands still.
///
/// [`BusFade`]: super::BusFade
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectFade {
    pub from: BusEffects,
    /// How much of the sound went through the low-pass and the high-pass
    /// when the move began.
    pub wet: [f32; 2],
    pub seconds: f32,
    pub elapsed: f32,
    /// The length of the last tick counted, or before the first of the one
    /// to come.
    pub step: f32,
}

impl EffectFade {
    /// The move as it will be one tick on. The mixer glides there during
    /// this tick, so it is at the end when the move is.
    pub fn ahead(self) -> Self {
        Self {
            elapsed: self.elapsed + self.step,
            ..self
        }
    }

    /// A move from `from`, its filters blended in by `wet`, to `to`, or none if it would change nothing over
    /// time. The echo time changes once, at the start: it crosses over and
    /// cannot follow a new value every tick.
    pub fn new(from: BusEffects, wet: [f32; 2], to: &BusEffects, seconds: f32) -> Option<Self> {
        let from = BusEffects {
            echo_ms: to.echo_ms,
            ..from
        };
        let fade = Self {
            from,
            wet,
            seconds,
            elapsed: 0.0,
            step: 0.0,
        };
        (seconds > 0.0 && fade.moves(to)).then_some(fade)
    }

    /// Whether anything changes on the way to `to`.
    pub fn moves(&self, to: &BusEffects) -> bool {
        self.from != *to || self.wet != to.filters_wet()
    }

    /// How far the low-pass and the high-pass are blended in on the way.
    pub fn filters(&self, to: &BusEffects) -> [FilterMix; 2] {
        let t = (self.elapsed / self.seconds).clamp(0.0, 1.0);
        let end = to.filters_wet();
        let mix = |index: usize, from: Option<f32>, to: Option<f32>, open: f32| FilterMix {
            wet: if t >= 1.0 {
                end[index]
            } else {
                wet(self.wet[index], (from, to), open, t)
            },
            moving: from != to || self.wet[index] != end[index],
        };
        let (from, range) = (&self.from, LOW_PASS_RANGE);
        [
            mix(0, from.low_pass_hz, to.low_pass_hz, *range.end()),
            mix(1, from.high_pass_hz, to.high_pass_hz, *range.start()),
        ]
    }

    /// The effects reached on the way to `to`.
    pub fn reached(&self, to: &BusEffects) -> BusEffects {
        let t = (self.elapsed / self.seconds).clamp(0.0, 1.0);
        if t >= 1.0 {
            return *to;
        }
        let from = &self.from;
        BusEffects {
            low_pass_hz: cutoff(from.low_pass_hz, to.low_pass_hz, *LOW_PASS_RANGE.end(), t),
            high_pass_hz: cutoff(
                from.high_pass_hz,
                to.high_pass_hz,
                *LOW_PASS_RANGE.start(),
                t,
            ),
            reverb: even(from.reverb, to.reverb, t),
            reverb_size: even(from.reverb_size, to.reverb_size, t),
            reverb_damping: even(from.reverb_damping, to.reverb_damping, t),
            echo: even(from.echo, to.echo, t),
            echo_ms: to.echo_ms,
            echo_feedback_db: even(from.echo_feedback_db, to.echo_feedback_db, t),
            eq: eq(from.eq, to.eq, t),
            compressor: compressor(from.compressor, to.compressor, t),
        }
    }
}

impl AudioBus {
    pub fn effects(&self) -> BusEffects {
        // Every field is named, so a new effect cannot be forgotten here.
        let Self {
            id: _,
            name: _,
            volume: _,
            low_pass_hz,
            high_pass_hz,
            reverb,
            reverb_size,
            reverb_damping,
            echo,
            echo_ms,
            echo_feedback_db,
            eq,
            compressor,
            duck: _,
        } = *self;
        BusEffects {
            low_pass_hz,
            high_pass_hz,
            reverb,
            reverb_size,
            reverb_damping,
            echo,
            echo_ms,
            echo_feedback_db,
            eq,
            compressor,
        }
    }

    /// Replace every effect; the name, volume and Duck stay.
    pub fn set_effects(&mut self, effects: BusEffects) {
        let BusEffects {
            low_pass_hz,
            high_pass_hz,
            reverb,
            reverb_size,
            reverb_damping,
            echo,
            echo_ms,
            echo_feedback_db,
            eq,
            compressor,
        } = effects;
        self.low_pass_hz = low_pass_hz;
        self.high_pass_hz = high_pass_hz;
        self.reverb = reverb;
        self.reverb_size = reverb_size;
        self.reverb_damping = reverb_damping;
        self.echo = echo;
        self.echo_ms = echo_ms;
        self.echo_feedback_db = echo_feedback_db;
        self.eq = eq;
        self.compressor = compressor;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AudioMixerSettings, AudioSnapshot, BusDuck, MASTER_BUS, MUSIC_BUS};
    use super::*;

    /// A change that must be refused, and what the message calls it.
    type Refused = (fn(&mut BusEffects), &'static str);

    /// Every effect set to something other than its default.
    fn full() -> BusEffects {
        BusEffects {
            low_pass_hz: Some(800.0),
            high_pass_hz: Some(60.0),
            reverb: 0.3,
            reverb_size: 0.8,
            reverb_damping: 0.4,
            echo: 0.2,
            echo_ms: 250.0,
            echo_feedback_db: -9.0,
            eq: Some(BusEq {
                high_db: -6.0,
                ..BusEq::default()
            }),
            compressor: Some(BusCompressor::default()),
        }
    }

    /// The default mixer with one snapshot, Muffled, holding `effects`.
    fn muffled(id: &str, effects: BusEffects) -> AudioMixerSettings {
        AudioMixerSettings {
            snapshots: vec![AudioSnapshot {
                name: "Muffled".into(),
                volumes: [(id.into(), 0.5)].into(),
                effects: [(id.into(), effects)].into(),
            }],
            ..AudioMixerSettings::default()
        }
    }

    #[test]
    fn a_bus_gives_and_takes_every_effect_and_keeps_its_name_volume_and_duck() {
        let mut bus = AudioBus::new(MUSIC_BUS, "Music");
        assert_eq!(bus.effects(), BusEffects::default());
        bus.volume = 0.4;
        bus.duck = Some(BusDuck::under("voice"));
        let before = bus.clone();
        bus.set_effects(full());
        assert_eq!(bus.effects(), full());
        assert_eq!(
            (&bus.id, &bus.name, bus.volume, &bus.duck),
            (&before.id, &before.name, before.volume, &before.duck)
        );
        // No effects takes them all away again.
        bus.set_effects(BusEffects::default());
        assert_eq!(bus, before);
    }

    #[test]
    fn effects_on_the_way_move_frequencies_by_ratio_and_the_rest_evenly() {
        let halfway = |from: BusEffects, to: BusEffects| {
            let mut fade = EffectFade::new(from, from.filters_wet(), &to, 2.0).unwrap();
            fade.elapsed = 1.0;
            fade.reached(&to)
        };
        let near = |a: f32, b: f32| (a / b - 1.0).abs() < 1e-5;
        let mut target = full();
        target.low_pass_hz = Some(200.0);
        target.reverb = 0.5;
        target.echo_ms = 100.0;
        target.eq.as_mut().unwrap().high_hz = 1_250.0;
        target.compressor.as_mut().unwrap().threshold_db = -30.0;
        let half = halfway(full(), target);
        half.validate().unwrap();
        // 800 to 200 Hz is two octaves, so half way is one octave down.
        assert!(near(half.low_pass_hz.unwrap(), 400.0), "{half:?}");
        assert!(near(half.eq.unwrap().high_hz, 2_500.0), "{half:?}");
        assert!(near(half.reverb, 0.4), "{half:?}");
        assert!(near(half.compressor.unwrap().threshold_db, -24.0));
        // The echo time is there from the start; what is the same stays.
        assert_eq!(half.echo_ms, 100.0);
        assert_eq!(half.high_pass_hz, full().high_pass_hz);
        assert_eq!(half.reverb_size, full().reverb_size);

        // Off starts, and ends, at a setting that changes nothing.
        let none = BusEffects::default();
        for (from, to) in [(none, full()), (full(), none)] {
            let half = halfway(from, to);
            half.validate().unwrap();
            assert!(near(half.low_pass_hz.unwrap(), 4_000.0), "{half:?}");
            assert!(near(half.high_pass_hz.unwrap(), 1_200f32.sqrt()));
            assert!(near(half.eq.unwrap().high_db, -3.0));
            assert_eq!(half.eq.unwrap().high_hz, 5_000.0);
            assert!(near(half.compressor.unwrap().ratio, 2.5));
            assert_eq!(half.compressor.unwrap().threshold_db, -18.0);
        }
        let start = EffectFade::new(none, [0.0; 2], &full(), 2.0).unwrap();
        let start = start.reached(&full());
        assert_eq!(start.low_pass_hz, Some(20_000.0));
        assert_eq!(start.high_pass_hz, Some(20.0));
        assert_eq!(start.eq.unwrap().high_db, 0.0);
        assert_eq!(start.compressor.unwrap().ratio, 1.0);
        // At the end it is the target itself: no filter left at 20,000 Hz.
        let mut end = EffectFade::new(full(), [1.0; 2], &none, 2.0).unwrap();
        end.elapsed = 2.0;
        assert_eq!(end.reached(&none), none);
        // No move is made where nothing would move.
        assert_eq!(EffectFade::new(full(), [1.0; 2], &full(), 2.0), None);
        assert_eq!(EffectFade::new(none, [0.0; 2], &full(), 0.0), None);
    }

    #[test]
    fn a_filter_blends_in_over_its_first_octave_and_out_over_its_last() {
        let at = |mut fade: EffectFade, to: &BusEffects, t: f32| {
            fade.elapsed = t * fade.seconds;
            fade.filters(to)
        };
        let low = |hz| BusEffects {
            low_pass_hz: hz,
            ..BusEffects::default()
        };
        // Four octaves under the open end.
        let (off, on) = (low(None), low(Some(1_250.0)));
        let coming = EffectFade::new(off, [0.0; 2], &on, 2.0).unwrap();
        let going = EffectFade::new(on, [1.0, 0.0], &off, 2.0).unwrap();
        for (t, wet) in [
            (0.0, 0.0),
            (0.125, 0.5),
            (0.25, 1.0),
            (0.6, 1.0),
            (1.0, 1.0),
        ] {
            let [low, high] = at(coming, &on, t);
            assert!((low.wet - wet).abs() < 1e-5 && low.moving, "{t}: {low:?}");
            // The filter that is off at both ends stays out of it.
            assert_eq!(high, FilterMix::default());
            let [back, _] = at(going, &off, 1.0 - t);
            assert!(
                (back.wet - wet).abs() < 1e-5 && back.moving,
                "{t}: {back:?}"
            );
        }
        // Turned round while half in: on from there, both ways, and to the
        // very cutoff it had reached.
        let half = low(Some(14_000.0));
        for to in [off, on, half] {
            let turned = EffectFade::new(half, [0.5, 0.0], &to, 2.0).unwrap();
            let start = at(turned, &to, 0.0)[0];
            assert!((start.wet - 0.5).abs() < 1e-5 && start.moving, "{start:?}");
            assert_eq!(at(turned, &to, 1.0)[0].wet, to.filters_wet()[0]);
        }
        // One that only the other effects move past.
        let louder = BusEffects { reverb: 0.5, ..on };
        let past = EffectFade::new(on, [1.0, 0.0], &louder, 2.0).unwrap();
        let still = FilterMix {
            wet: 1.0,
            moving: false,
        };
        assert_eq!(at(past, &louder, 0.5)[0], still);
    }

    #[test]
    fn a_snapshot_stores_an_effect_that_is_off_and_reads_back_the_same() {
        let mut settings = muffled(MUSIC_BUS, BusEffects::default());
        settings.snapshots[0]
            .effects
            .insert("removed".into(), full());
        settings.validate().unwrap();
        let text = serde_json::to_string(&settings).unwrap();
        assert!(
            text.contains(
                r#""effects":{"music":{"low_pass_hz":null,"high_pass_hz":null,"reverb":0.0,"reverb_size":0.5,"reverb_damping":0.1,"echo":0.0,"echo_ms":330.0,"echo_feedback_db":-7.0,"eq":null,"compressor":null},"removed":{"low_pass_hz":800.0"#
            ),
            "{text}"
        );
        assert_eq!(
            serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
            settings
        );
        // A removed bus is passed over; a bus the snapshot lacks is not named.
        let snapshot = &settings.snapshots[0];
        assert_eq!(
            snapshot.effects_in(&settings).collect::<Vec<_>>(),
            [(MUSIC_BUS, BusEffects::default())]
        );
        // One written by hand may name only what is on.
        let partial: BusEffects = serde_json::from_str(r#"{"low_pass_hz":500.0}"#).unwrap();
        assert_eq!(
            partial,
            BusEffects {
                low_pass_hz: Some(500.0),
                ..BusEffects::default()
            }
        );
        // A Duck is not part of a snapshot.
        assert!(serde_json::from_str::<BusEffects>(r#"{"duck":{"listen_to":"sfx"}}"#).is_err());
    }

    #[test]
    fn a_snapshot_effect_has_the_ranges_of_a_bus() {
        muffled(MUSIC_BUS, full()).validate().unwrap();
        let out_of_range: [Refused; 10] = [
            (|e| e.low_pass_hz = Some(19.0), "low-pass cutoff"),
            (|e| e.high_pass_hz = Some(f32::NAN), "high-pass cutoff"),
            (|e| e.reverb = 1.1, "reverb"),
            (|e| e.reverb_size = -0.1, "reverb size"),
            (|e| e.reverb_damping = 2.0, "reverb damping"),
            (|e| e.echo = f32::INFINITY, "echo"),
            (|e| e.echo_ms = 10.0, "echo time"),
            (|e| e.echo_feedback_db = 0.0, "echo feedback"),
            (|e| e.eq.as_mut().unwrap().low_db = 30.0, "EQ low gain"),
            (
                |e| e.compressor.as_mut().unwrap().ratio = 0.5,
                "compressor ratio",
            ),
        ];
        for (change, name) in out_of_range {
            let mut effects = full();
            change(&mut effects);
            let error = muffled(MUSIC_BUS, effects)
                .validate()
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&format!(
                    "Audio snapshot \"Muffled\" bus \"music\" {name} must be between "
                )),
                "{error}"
            );
            // The bus itself refuses the same value.
            let mut settings = AudioMixerSettings::default();
            settings.buses[1].set_effects(effects);
            let error = settings.validate().unwrap_err().to_string();
            assert!(
                error.contains(&format!("Audio bus \"Music\" {name} must be between ")),
                "{error}"
            );
        }
    }

    #[test]
    fn a_snapshot_gives_master_an_equaliser_and_compressor_only() {
        let allowed = BusEffects {
            eq: full().eq,
            compressor: full().compressor,
            ..BusEffects::default()
        };
        muffled(MASTER_BUS, allowed).validate().unwrap();
        let refused: [Refused; 8] = [
            (|e| e.low_pass_hz = Some(500.0), "a low-pass filter"),
            (|e| e.high_pass_hz = Some(500.0), "a high-pass filter"),
            (|e| e.reverb = 0.1, "reverb"),
            (|e| e.reverb_size = 0.9, "reverb"),
            (|e| e.reverb_damping = 0.9, "reverb"),
            (|e| e.echo = 0.1, "an echo"),
            (|e| e.echo_ms = 100.0, "an echo"),
            (|e| e.echo_feedback_db = -3.0, "an echo"),
        ];
        for (change, name) in refused {
            let mut effects = allowed;
            change(&mut effects);
            let error = muffled(MASTER_BUS, effects)
                .validate()
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&format!(
                    "Audio snapshot \"Muffled\": Master cannot have {name}"
                )),
                "{error}"
            );
        }
    }
}
