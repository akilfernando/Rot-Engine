//! Authored project mixer settings and stable routing identities.
use crate::{validate_id, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MASTER_BUS: &str = "master";
pub const MUSIC_BUS: &str = "music";
pub const SFX_BUS: &str = "sfx";
pub const UI_BUS: &str = "ui";
const MASTER_NAME: &str = "Master";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioBus {
    pub id: String,
    pub name: String,
    pub volume: f32,
    /// Cutoff of a low-pass filter on the bus, in hertz. `None` is no filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_pass_hz: Option<f32>,
    /// Cutoff of a high-pass filter on the bus, in hertz. `None` is no filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_pass_hz: Option<f32>,
    /// Share of the bus that is reverberated, 0 to 1. 0 is no reverb.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reverb: f32,
    /// Share of the bus that is echoed, 0 to 1. 0 is no echo.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub echo: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// The cutoffs a bus's low-pass and high-pass filters accept, in hertz.
pub const LOW_PASS_RANGE: std::ops::RangeInclusive<f32> = 20.0..=20_000.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioMixerSettings {
    pub buses: Vec<AudioBus>,
}

/// Committed mixer state for one running game session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioMixerState {
    pub settings: AudioMixerSettings,
    pub paused: bool,
    /// Bus fades in progress, by bus ID. The bus's `volume` already holds
    /// where each ends, so a save keeps the target, not a level on the way.
    pub fades: BTreeMap<String, BusFade>,
    /// The serial of the last fade begun.
    pub fade_serial: u64,
}

/// A bus moving to its volume over time, counted on unscaled time that waits
/// while the bus is paused. The mixer makes the same ramp sample by sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BusFade {
    /// The level when the fade began.
    pub from: f32,
    pub seconds: f32,
    pub elapsed: f32,
    /// A new number for each fade, so the mixer starts each one once.
    pub serial: u64,
}

impl BusFade {
    /// The level reached on the way to `to`.
    pub fn level(&self, to: f32) -> f32 {
        if self.seconds <= 0.0 {
            return to;
        }
        let t = (self.elapsed / self.seconds).clamp(0.0, 1.0);
        self.from + (to - self.from) * t
    }
}

impl AudioMixerState {
    /// A bus's level now: its volume, or how far a fade has brought it.
    pub fn level(&self, id: &str) -> f32 {
        let volume = self
            .settings
            .buses
            .iter()
            .find(|bus| bus.id == id)
            .map_or(1.0, |bus| bus.volume);
        self.fades.get(id).map_or(volume, |fade| fade.level(volume))
    }
}

impl Default for AudioMixerSettings {
    fn default() -> Self {
        let buses = [
            (MASTER_BUS, MASTER_NAME),
            (MUSIC_BUS, "Music"),
            (SFX_BUS, "SFX"),
            (UI_BUS, "UI"),
        ]
        .into_iter()
        .map(|(id, name)| AudioBus {
            id: id.into(),
            name: name.into(),
            volume: 1.0,
            low_pass_hz: None,
            high_pass_hz: None,
            reverb: 0.0,
            echo: 0.0,
        })
        .collect();
        Self { buses }
    }
}

impl AudioMixerSettings {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for bus in &self.buses {
            validate_id(&bus.id)?;
            if !ids.insert(bus.id.as_str()) {
                return Err(SceneError::Invalid(format!(
                    "Duplicate audio bus ID {:?}.",
                    bus.id
                )));
            }
            let name = bus.name.trim();
            if name.is_empty() || name != bus.name || !names.insert(name.to_lowercase()) {
                return Err(SceneError::Invalid(
                    "Audio bus names must be trimmed, nonempty and unique.".into(),
                ));
            }
            if bus.id == MASTER_BUS && name != MASTER_NAME {
                return Err(SceneError::Invalid("Master cannot be renamed.".into()));
            }
            if let Some(cutoff) = bus.low_pass_hz {
                if bus.id == MASTER_BUS {
                    return Err(SceneError::Invalid(
                        "Master cannot have a low-pass filter; filter the other buses.".into(),
                    ));
                }
                if !LOW_PASS_RANGE.contains(&cutoff) {
                    return Err(SceneError::Invalid(format!(
                        "Audio bus {:?} low-pass cutoff must be between 20 and 20000 Hz.",
                        bus.name
                    )));
                }
            }
            if !(0.0..=1.0).contains(&bus.reverb) {
                return Err(SceneError::Invalid(format!(
                    "Audio bus {:?} reverb must be between 0 and 1.",
                    bus.name
                )));
            }
            if let Some(cutoff) = bus.high_pass_hz {
                if bus.id == MASTER_BUS {
                    return Err(SceneError::Invalid(
                        "Master cannot have a high-pass filter; filter the other buses.".into(),
                    ));
                }
                if !LOW_PASS_RANGE.contains(&cutoff) {
                    return Err(SceneError::Invalid(format!(
                        "Audio bus {:?} high-pass cutoff must be between 20 and 20000 Hz.",
                        bus.name
                    )));
                }
            }
            if bus.reverb > 0.0 && bus.id == MASTER_BUS {
                return Err(SceneError::Invalid(
                    "Master cannot have reverb; add it to the other buses.".into(),
                ));
            }
            if !(0.0..=1.0).contains(&bus.echo) {
                return Err(SceneError::Invalid(format!(
                    "Audio bus {:?} echo must be between 0 and 1.",
                    bus.name
                )));
            }
            if bus.echo > 0.0 && bus.id == MASTER_BUS {
                return Err(SceneError::Invalid(
                    "Master cannot have an echo; add it to the other buses.".into(),
                ));
            }
            if !(0.0..=1.0).contains(&bus.volume) {
                return Err(SceneError::Invalid(format!(
                    "Audio bus {:?} volume must be between 0 and 1.",
                    bus.name
                )));
            }
        }
        if !ids.contains(MASTER_BUS) {
            return Err(SceneError::Invalid(
                "The audio mixer requires Master.".into(),
            ));
        }
        Ok(())
    }

    pub fn route<'a>(&self, id: &'a str) -> &'a str {
        if self.buses.iter().any(|bus| bus.id == id) {
            id
        } else {
            MASTER_BUS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_is_left_out_at_zero_ranged_and_not_for_master() {
        let defaults = AudioMixerSettings::default();
        assert!(!serde_json::to_string(&defaults).unwrap().contains("echo"));
        // A file from before the echo existed reads as none.
        let old = r#"{"buses":[{"id":"master","name":"Master","volume":1.0},
            {"id":"sfx","name":"SFX","volume":0.5,"reverb":0.25}]}"#;
        let read: AudioMixerSettings = serde_json::from_str(old).unwrap();
        assert_eq!((read.buses[1].echo, read.buses[1].reverb), (0.0, 0.25));
        let with = |bus: usize, amount| {
            let mut settings = defaults.clone();
            settings.buses[bus].echo = amount;
            settings
        };
        for amount in [0.0, 0.35, 1.0] {
            let settings = with(1, amount);
            settings.validate().unwrap();
            let text = serde_json::to_string(&settings).unwrap();
            assert_eq!(text.contains("echo"), amount > 0.0);
            assert_eq!(
                serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
                settings
            );
        }
        for amount in [-0.1, 1.01, f32::NAN, f32::INFINITY] {
            assert!(with(1, amount).validate().is_err(), "{amount}");
        }
        assert!(with(0, 0.5)
            .validate()
            .unwrap_err()
            .to_string()
            .contains("Master cannot have an echo"));
    }

    #[test]
    fn reverb_is_left_out_at_zero_ranged_and_not_for_master() {
        let defaults = AudioMixerSettings::default();
        assert!(!serde_json::to_string(&defaults).unwrap().contains("reverb"));
        let with = |bus: usize, amount| {
            let mut settings = defaults.clone();
            settings.buses[bus].reverb = amount;
            settings
        };
        for amount in [0.0, 0.35, 1.0] {
            let settings = with(1, amount);
            settings.validate().unwrap();
            let text = serde_json::to_string(&settings).unwrap();
            assert_eq!(text.contains("reverb"), amount > 0.0);
            assert_eq!(
                serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
                settings
            );
        }
        for amount in [-0.1, 1.01, f32::NAN, f32::INFINITY] {
            assert!(with(1, amount).validate().is_err(), "{amount}");
        }
        assert!(with(0, 0.5)
            .validate()
            .unwrap_err()
            .to_string()
            .contains("Master"));
        with(0, 0.0).validate().unwrap();
    }

    #[test]
    fn high_pass_is_optional_ranged_and_not_for_master() {
        let defaults = AudioMixerSettings::default();
        assert!(!serde_json::to_string(&defaults)
            .unwrap()
            .contains("high_pass_hz"));
        let with = |bus: usize, cutoff: f32| {
            let mut settings = defaults.clone();
            settings.buses[bus].high_pass_hz = Some(cutoff);
            settings
        };
        for cutoff in [20.0, 300.0, 20_000.0] {
            let settings = with(1, cutoff);
            settings.validate().unwrap();
            let text = serde_json::to_string(&settings).unwrap();
            assert!(text.contains("high_pass_hz") && !text.contains("low_pass_hz"));
            assert_eq!(
                serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
                settings
            );
        }
        for cutoff in [19.9, 20_000.1, f32::NAN, f32::INFINITY, -300.0] {
            assert!(with(1, cutoff).validate().is_err(), "{cutoff}");
        }
        assert!(with(0, 300.0)
            .validate()
            .unwrap_err()
            .to_string()
            .contains("Master cannot have a high-pass"));
        // A bus may have both filters.
        let mut both = with(1, 300.0);
        both.buses[1].low_pass_hz = Some(3_000.0);
        both.validate().unwrap();
    }

    #[test]
    fn low_pass_is_optional_ranged_and_not_for_master() {
        let defaults = AudioMixerSettings::default();
        let text = serde_json::to_string(&defaults).unwrap();
        assert!(
            !text.contains("low_pass_hz"),
            "files without one are unchanged"
        );
        assert_eq!(
            serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
            defaults
        );

        let with = |bus: usize, cutoff| {
            let mut settings = defaults.clone();
            settings.buses[bus].low_pass_hz = Some(cutoff);
            settings
        };
        for cutoff in [20.0, 440.0, 20_000.0] {
            let settings = with(1, cutoff);
            settings.validate().unwrap();
            let text = serde_json::to_string(&settings).unwrap();
            assert_eq!(
                serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
                settings
            );
        }
        for cutoff in [19.9, 20_000.5, 0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(with(1, cutoff).validate().is_err(), "{cutoff}");
        }
        let error = with(0, 440.0).validate().unwrap_err().to_string();
        assert!(error.contains("Master"), "{error}");
    }

    #[test]
    fn validates_default_routes_and_rejects_invalid_buses() {
        let defaults = AudioMixerSettings::default();
        defaults.validate().unwrap();
        assert_eq!(defaults.route(UI_BUS), UI_BUS);
        assert_eq!(defaults.route("deleted"), MASTER_BUS);
        assert!(defaults.buses.iter().all(|bus| bus.volume == 1.0));

        let mut removed = defaults.clone();
        removed.buses.retain(|bus| bus.id != UI_BUS);
        removed.validate().unwrap();
        assert_eq!(removed.route(UI_BUS), MASTER_BUS);
        removed.buses.retain(|bus| bus.id != MASTER_BUS);
        assert!(removed.validate().is_err());

        let mut renamed = defaults.clone();
        renamed.buses[0].name = "Main".into();
        assert!(renamed.validate().is_err());

        let mut invalid = defaults.clone();
        invalid.buses[1].id = SFX_BUS.into();
        assert!(invalid.validate().is_err());
        invalid.buses[1].id = MUSIC_BUS.into();
        invalid.buses[1].name = "sfx".into();
        assert!(invalid.validate().is_err());
        invalid.buses[1].name = " Music ".into();
        assert!(invalid.validate().is_err());
        invalid.buses[1].name = "Music".into();
        invalid.buses[1].volume = f32::NAN;
        assert!(invalid.validate().is_err());
    }
}
