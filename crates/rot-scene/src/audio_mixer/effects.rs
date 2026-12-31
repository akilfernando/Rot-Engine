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
        self.validate_tuning()?;
        self.eq.as_ref().map_or(Ok(()), BusEq::validate)?;
        self.compressor
            .as_ref()
            .map_or(Ok(()), BusCompressor::validate)
    }

    /// The reverb and echo tuning alone.
    pub(super) fn validate_tuning(&self) -> Result<(), String> {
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
        )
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
