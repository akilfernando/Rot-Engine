//! Authored project mixer settings and stable routing identities.
use crate::{validate_id, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
}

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
