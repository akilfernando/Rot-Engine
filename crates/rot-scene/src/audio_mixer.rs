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
    /// How long the reverb rings, 0 (a small room) to 1 (a long hall).
    #[serde(
        default = "default_reverb_size",
        skip_serializing_if = "is_default_reverb_size"
    )]
    pub reverb_size: f32,
    /// How quickly the reverb's tail loses its highs, 0 to 1.
    #[serde(
        default = "default_reverb_damping",
        skip_serializing_if = "is_default_reverb_damping"
    )]
    pub reverb_damping: f32,
    /// Share of the bus that is echoed, 0 to 1. 0 is no echo.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub echo: f32,
    /// Time from a sound to its first repeat and between repeats, in ms.
    #[serde(
        default = "default_echo_ms",
        skip_serializing_if = "is_default_echo_ms"
    )]
    pub echo_ms: f32,
    /// How much quieter each repeat is than the one before, in dB.
    #[serde(
        default = "default_echo_feedback_db",
        skip_serializing_if = "is_default_echo_feedback_db"
    )]
    pub echo_feedback_db: f32,
    /// A three-band equaliser. `None` is none. Master may have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq: Option<BusEq>,
    /// A compressor. `None` is none. Master may have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compressor: Option<BusCompressor>,
    /// Lowers this bus while another bus is loud. `None` is none. Master
    /// may not have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<BusDuck>,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// A bus's reverb Size and Damping, and echo time and feedback, when its
/// file leaves them out: the reverb and echo every bus had before they
/// could be tuned.
pub const DEFAULT_REVERB_SIZE: f32 = 0.5;
pub const DEFAULT_REVERB_DAMPING: f32 = 0.1;
pub const DEFAULT_ECHO_MS: f32 = 330.0;
pub const DEFAULT_ECHO_FEEDBACK_DB: f32 = -7.0;
/// Reverb Size and Damping.
pub const REVERB_TUNING_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
/// Echo times, in milliseconds.
pub const ECHO_TIME_RANGE: std::ops::RangeInclusive<f32> = 20.0..=1_000.0;
/// Echo feedback, in decibels: each repeat at least 1 dB quieter.
pub const ECHO_FEEDBACK_RANGE: std::ops::RangeInclusive<f32> = -40.0..=-1.0;

fn default_reverb_size() -> f32 {
    DEFAULT_REVERB_SIZE
}
fn is_default_reverb_size(value: &f32) -> bool {
    *value == DEFAULT_REVERB_SIZE
}
fn default_reverb_damping() -> f32 {
    DEFAULT_REVERB_DAMPING
}
fn is_default_reverb_damping(value: &f32) -> bool {
    *value == DEFAULT_REVERB_DAMPING
}
fn default_echo_ms() -> f32 {
    DEFAULT_ECHO_MS
}
fn is_default_echo_ms(value: &f32) -> bool {
    *value == DEFAULT_ECHO_MS
}
fn default_echo_feedback_db() -> f32 {
    DEFAULT_ECHO_FEEDBACK_DB
}
fn is_default_echo_feedback_db(value: &f32) -> bool {
    *value == DEFAULT_ECHO_FEEDBACK_DB
}

impl AudioBus {
    /// A bus at full volume with no effects.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            volume: 1.0,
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
            duck: None,
        }
    }

    /// Why this bus's reverb and echo tuning is refused, without the bus
    /// name or a full stop. Master's is checked by the mixer settings.
    pub fn validate_tuning(&self) -> Result<(), String> {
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

    /// Whether the reverb or the echo differs from the defaults: an amount,
    /// a Size or Damping, or an echo time or feedback. Master may have none.
    fn tuned(&self) -> (bool, bool) {
        (
            self.reverb != 0.0
                || self.reverb_size != DEFAULT_REVERB_SIZE
                || self.reverb_damping != DEFAULT_REVERB_DAMPING,
            self.echo != 0.0
                || self.echo_ms != DEFAULT_ECHO_MS
                || self.echo_feedback_db != DEFAULT_ECHO_FEEDBACK_DB,
        )
    }
}

/// The cutoffs a bus's low-pass and high-pass filters accept, in hertz.
pub const LOW_PASS_RANGE: std::ops::RangeInclusive<f32> = 20.0..=20_000.0;
/// The frequencies an equaliser band accepts, in hertz.
pub const EQ_FREQUENCY_RANGE: std::ops::RangeInclusive<f32> = LOW_PASS_RANGE;
/// The gains an equaliser band accepts, in decibels.
pub const EQ_GAIN_RANGE: std::ops::RangeInclusive<f32> = -24.0..=24.0;
/// The widths the middle band accepts, in octaves.
pub const EQ_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 0.1..=4.0;
/// Compressor thresholds, in decibels below full scale.
pub const COMPRESSOR_THRESHOLD_RANGE: std::ops::RangeInclusive<f32> = -60.0..=0.0;
/// Compressor ratios: how many decibels over the threshold go in for each
/// that comes out.
pub const COMPRESSOR_RATIO_RANGE: std::ops::RangeInclusive<f32> = 1.0..=20.0;
pub const COMPRESSOR_ATTACK_RANGE: std::ops::RangeInclusive<f32> = 0.1..=500.0;
pub const COMPRESSOR_RELEASE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=5_000.0;
pub const COMPRESSOR_MAKEUP_RANGE: std::ops::RangeInclusive<f32> = 0.0..=24.0;

/// A three-band equaliser: a low shelf, a middle bell and a high shelf.
/// A band at 0 dB changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BusEq {
    /// Where the low shelf turns, in hertz.
    pub low_hz: f32,
    /// How much the low shelf raises or lowers what is below it, in dB.
    pub low_db: f32,
    /// The centre of the middle band, in hertz.
    pub mid_hz: f32,
    pub mid_db: f32,
    /// The width of the middle band, in octaves.
    pub mid_octaves: f32,
    /// Where the high shelf turns, in hertz.
    pub high_hz: f32,
    pub high_db: f32,
}

impl Default for BusEq {
    fn default() -> Self {
        Self {
            low_hz: 200.0,
            low_db: 0.0,
            mid_hz: 1_000.0,
            mid_db: 0.0,
            mid_octaves: 1.0,
            high_hz: 5_000.0,
            high_db: 0.0,
        }
    }
}

/// Why `value` is refused, if it is outside `range`; `name` and `unit` say
/// what it is, as in "EQ low gain must be between -24 and 24 dB".
fn check(
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    name: &str,
    unit: &str,
) -> Result<(), String> {
    if range.contains(&value) {
        Ok(())
    } else {
        Err(format!(
            "{name} must be between {} and {}{unit}",
            range.start(),
            range.end()
        ))
    }
}

impl BusEq {
    /// Why this equaliser is refused, without the bus name or a full stop.
    pub fn validate(&self) -> Result<(), String> {
        check(self.low_hz, EQ_FREQUENCY_RANGE, "EQ low frequency", " Hz")?;
        check(self.low_db, EQ_GAIN_RANGE, "EQ low gain", " dB")?;
        check(self.mid_hz, EQ_FREQUENCY_RANGE, "EQ mid frequency", " Hz")?;
        check(self.mid_db, EQ_GAIN_RANGE, "EQ mid gain", " dB")?;
        check(self.mid_octaves, EQ_WIDTH_RANGE, "EQ mid width", " octaves")?;
        check(self.high_hz, EQ_FREQUENCY_RANGE, "EQ high frequency", " Hz")?;
        check(self.high_db, EQ_GAIN_RANGE, "EQ high gain", " dB")
    }
}

/// A compressor: above the threshold, the level rises by one decibel for
/// each `ratio` decibels that go in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BusCompressor {
    pub threshold_db: f32,
    pub ratio: f32,
    /// How quickly it pulls the level down, in milliseconds.
    pub attack_ms: f32,
    /// How quickly it lets the level back up, in milliseconds.
    pub release_ms: f32,
    /// Gain added after compressing, in decibels.
    pub makeup_db: f32,
}

impl Default for BusCompressor {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 150.0,
            makeup_db: 0.0,
        }
    }
}

impl BusCompressor {
    /// Why this compressor is refused, without the bus name or a full stop.
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.threshold_db,
            COMPRESSOR_THRESHOLD_RANGE,
            "compressor threshold",
            " dB",
        )?;
        check(self.ratio, COMPRESSOR_RATIO_RANGE, "compressor ratio", "")?;
        check(
            self.attack_ms,
            COMPRESSOR_ATTACK_RANGE,
            "compressor attack",
            " ms",
        )?;
        check(
            self.release_ms,
            COMPRESSOR_RELEASE_RANGE,
            "compressor release",
            " ms",
        )?;
        check(
            self.makeup_db,
            COMPRESSOR_MAKEUP_RANGE,
            "compressor makeup gain",
            " dB",
        )
    }
}

/// Duck thresholds, in decibels below full scale.
pub const DUCK_THRESHOLD_RANGE: std::ops::RangeInclusive<f32> = -60.0..=0.0;
/// How far a duck may lower its bus, in decibels.
pub const DUCK_AMOUNT_RANGE: std::ops::RangeInclusive<f32> = 0.0..=40.0;
pub const DUCK_ATTACK_RANGE: std::ops::RangeInclusive<f32> = 1.0..=2_000.0;
pub const DUCK_RELEASE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=10_000.0;

/// Lowers a bus while another bus is louder than a threshold, as for music
/// under a voice line, and lets it back up afterwards. It changes only what
/// is heard: nothing a script or a save reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusDuck {
    /// The ID of the bus listened to.
    pub listen_to: String,
    /// The listened bus's level above which this bus drops, in dB.
    #[serde(default = "default_duck_threshold")]
    pub threshold_db: f32,
    /// How far this bus drops, in decibels.
    #[serde(default = "default_duck_amount")]
    pub amount_db: f32,
    /// How long the drop takes, in milliseconds.
    #[serde(default = "default_duck_attack")]
    pub attack_ms: f32,
    /// How long the return takes once the listened bus is quiet, in ms.
    #[serde(default = "default_duck_release")]
    pub release_ms: f32,
}

pub const DEFAULT_DUCK_THRESHOLD_DB: f32 = -30.0;
pub const DEFAULT_DUCK_AMOUNT_DB: f32 = 10.0;
pub const DEFAULT_DUCK_ATTACK_MS: f32 = 50.0;
pub const DEFAULT_DUCK_RELEASE_MS: f32 = 500.0;

fn default_duck_threshold() -> f32 {
    DEFAULT_DUCK_THRESHOLD_DB
}
fn default_duck_amount() -> f32 {
    DEFAULT_DUCK_AMOUNT_DB
}
fn default_duck_attack() -> f32 {
    DEFAULT_DUCK_ATTACK_MS
}
fn default_duck_release() -> f32 {
    DEFAULT_DUCK_RELEASE_MS
}

impl BusDuck {
    /// A duck under `listen_to` with the default settings.
    pub fn under(listen_to: impl Into<String>) -> Self {
        Self {
            listen_to: listen_to.into(),
            threshold_db: DEFAULT_DUCK_THRESHOLD_DB,
            amount_db: DEFAULT_DUCK_AMOUNT_DB,
            attack_ms: DEFAULT_DUCK_ATTACK_MS,
            release_ms: DEFAULT_DUCK_RELEASE_MS,
        }
    }

    /// Why these settings are refused, without the bus name or a full stop.
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.threshold_db,
            DUCK_THRESHOLD_RANGE,
            "duck threshold",
            " dB",
        )?;
        check(self.amount_db, DUCK_AMOUNT_RANGE, "duck amount", " dB")?;
        check(self.attack_ms, DUCK_ATTACK_RANGE, "duck attack", " ms")?;
        check(self.release_ms, DUCK_RELEASE_RANGE, "duck release", " ms")
    }
}

/// A named mix: a volume for each bus, by bus ID. A bus added after the
/// snapshot was made is not in it and keeps its volume when the snapshot is
/// applied; a bus it names that has since been removed is passed over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioSnapshot {
    pub name: String,
    pub volumes: BTreeMap<String, f32>,
}

impl AudioSnapshot {
    /// The volumes of the buses `settings` has, by bus ID.
    pub fn volumes_in<'a>(
        &'a self,
        settings: &'a AudioMixerSettings,
    ) -> impl Iterator<Item = (&'a str, f32)> + 'a {
        settings.buses.iter().filter_map(|bus| {
            self.volumes
                .get(&bus.id)
                .map(|volume| (bus.id.as_str(), *volume))
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioMixerSettings {
    pub buses: Vec<AudioBus>,
    /// Named mixes, in the order they were made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots: Vec<AudioSnapshot>,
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
        .map(|(id, name)| AudioBus::new(id, name))
        .collect();
        Self {
            buses,
            snapshots: Vec::new(),
        }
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
            if bus.tuned().0 && bus.id == MASTER_BUS {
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
            if bus.tuned().1 && bus.id == MASTER_BUS {
                return Err(SceneError::Invalid(
                    "Master cannot have an echo; add it to the other buses.".into(),
                ));
            }
            if bus.duck.is_some() && bus.id == MASTER_BUS {
                return Err(SceneError::Invalid(
                    "Master cannot duck; duck the other buses.".into(),
                ));
            }
            for problem in [
                Some(bus.validate_tuning()),
                bus.eq.as_ref().map(BusEq::validate),
                bus.compressor.as_ref().map(BusCompressor::validate),
                bus.duck.as_ref().map(BusDuck::validate),
            ]
            .into_iter()
            .flatten()
            {
                problem.map_err(|problem| {
                    SceneError::Invalid(format!("Audio bus {:?} {problem}.", bus.name))
                })?;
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
        self.validate_ducks()?;
        self.validate_snapshots()
    }

    /// The snapshot called `name`.
    pub fn snapshot(&self, name: &str) -> Option<&AudioSnapshot> {
        self.snapshots.iter().find(|snapshot| snapshot.name == name)
    }

    /// Snapshot names are trimmed, nonempty and unique, and each volume is
    /// from 0 to 1. A volume for a bus that no longer exists is allowed.
    fn validate_snapshots(&self) -> Result<(), SceneError> {
        let mut names = BTreeSet::new();
        for snapshot in &self.snapshots {
            let name = snapshot.name.trim();
            if name.is_empty() || name != snapshot.name || !names.insert(name.to_lowercase()) {
                return Err(SceneError::Invalid(
                    "Audio snapshot names must be trimmed, nonempty and unique.".into(),
                ));
            }
            if snapshot
                .volumes
                .values()
                .any(|volume| !(0.0..=1.0).contains(volume))
            {
                return Err(SceneError::Invalid(format!(
                    "Audio snapshot {name:?} volumes must be between 0 and 1."
                )));
            }
        }
        Ok(())
    }

    /// The bus a bus ducks under, by ID.
    fn ducked_under(&self, id: &str) -> Option<&AudioBus> {
        let listened = &self
            .buses
            .iter()
            .find(|bus| bus.id == id)?
            .duck
            .as_ref()?
            .listen_to;
        self.buses.iter().find(|bus| &bus.id == listened)
    }

    /// Each Duck listens to another bus that exists and is not Master, and
    /// no buses duck under each other in a ring.
    fn validate_ducks(&self) -> Result<(), SceneError> {
        for bus in &self.buses {
            let Some(duck) = &bus.duck else { continue };
            let name = &bus.name;
            if duck.listen_to == bus.id {
                return Err(SceneError::Invalid(format!(
                    "Audio bus {name:?} cannot duck under itself."
                )));
            }
            if duck.listen_to == MASTER_BUS {
                return Err(SceneError::Invalid(format!(
                    "Audio bus {name:?} cannot duck under Master, which carries it."
                )));
            }
            if !self.buses.iter().any(|other| other.id == duck.listen_to) {
                return Err(SceneError::Invalid(format!(
                    "Audio bus {name:?} ducks under {:?}, which does not exist.",
                    duck.listen_to
                )));
            }
            // Each bus ducks under at most one other, so following the
            // chain either ends or comes back round.
            let mut ring = vec![name.as_str()];
            let mut next = self.ducked_under(&bus.id);
            while let Some(listened) = next {
                if listened.id == bus.id {
                    let last = ring.pop().unwrap_or_default();
                    let names = ring
                        .iter()
                        .map(|name| format!("{name:?}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(SceneError::Invalid(format!(
                        "Audio buses {names} and {last:?} duck under each other in a ring."
                    )));
                }
                if ring.len() > self.buses.len() {
                    // A ring further along the chain; it is reported from
                    // one of its own buses.
                    break;
                }
                ring.push(&listened.name);
                next = self.ducked_under(&listened.id);
            }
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
    fn a_file_without_the_new_fields_saves_the_same_bytes() {
        let old = r#"{"buses":[{"id":"master","name":"Master","volume":0.9},{"id":"music","name":"Music","volume":1.0,"low_pass_hz":3000.0,"reverb":0.25,"echo":0.5},{"id":"sfx","name":"SFX","volume":0.5,"high_pass_hz":120.0}]}"#;
        let read: AudioMixerSettings = serde_json::from_str(old).unwrap();
        read.validate().unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), old);
        let music = &read.buses[1];
        assert_eq!(
            (music.eq, music.compressor),
            (None, None),
            "no equaliser or compressor"
        );
        assert_eq!(
            [
                music.reverb_size,
                music.reverb_damping,
                music.echo_ms,
                music.echo_feedback_db
            ],
            [
                DEFAULT_REVERB_SIZE,
                DEFAULT_REVERB_DAMPING,
                DEFAULT_ECHO_MS,
                DEFAULT_ECHO_FEEDBACK_DB
            ]
        );
    }

    /// The default mixer with a Voice bus, `change` applied and validated.
    fn with_voice(change: impl FnOnce(&mut AudioMixerSettings)) -> Result<(), String> {
        let mut settings = AudioMixerSettings::default();
        settings.buses.push(AudioBus::new("voice", "Voice"));
        change(&mut settings);
        settings.validate().map_err(|error| error.to_string())
    }

    fn duck(settings: &mut AudioMixerSettings, bus: &str, under: &str) {
        let bus = settings.buses.iter_mut().find(|b| b.id == bus).unwrap();
        bus.duck = Some(BusDuck::under(under));
    }

    #[test]
    fn a_duck_is_optional_ranged_and_saved_with_its_settings() {
        let mut settings = AudioMixerSettings::default();
        settings.buses.push(AudioBus::new("voice", "Voice"));
        duck(&mut settings, MUSIC_BUS, "voice");
        settings.validate().unwrap();
        let text = serde_json::to_string(&settings).unwrap();
        assert!(
            text.contains(
                r#""duck":{"listen_to":"voice","threshold_db":-30.0,"amount_db":10.0,"attack_ms":50.0,"release_ms":500.0}"#
            ),
            "{text}"
        );
        assert_eq!(
            serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
            settings
        );
        // A file may give only the bus; the rest are the defaults.
        let partial: BusDuck = serde_json::from_str(r#"{"listen_to":"voice"}"#).unwrap();
        assert_eq!(partial, BusDuck::under("voice"));
        assert!(serde_json::from_str::<BusDuck>(r#"{"threshold_db":-20}"#).is_err());
        assert!(serde_json::from_str::<BusDuck>(r#"{"listen_to":"v","ratio":2}"#).is_err());
        let out_of_range: [fn(&mut BusDuck); 6] = [
            |duck| duck.threshold_db = 1.0,
            |duck| duck.amount_db = -1.0,
            |duck| duck.amount_db = 41.0,
            |duck| duck.attack_ms = 0.0,
            |duck| duck.release_ms = 10_001.0,
            |duck| duck.release_ms = f32::NAN,
        ];
        for change in out_of_range {
            let error = with_voice(|settings| {
                duck(settings, MUSIC_BUS, "voice");
                change(settings.buses[1].duck.as_mut().unwrap());
            })
            .unwrap_err();
            assert!(error.contains("Audio bus \"Music\" duck "), "{error}");
        }
    }

    #[test]
    fn a_duck_under_itself_master_a_ring_or_a_missing_bus_is_refused() {
        let refused = |change: fn(&mut AudioMixerSettings)| with_voice(change).unwrap_err();
        assert_eq!(
            refused(|settings| duck(settings, MUSIC_BUS, MUSIC_BUS)),
            "invalid scene: Audio bus \"Music\" cannot duck under itself."
        );
        assert_eq!(
            refused(|settings| duck(settings, MUSIC_BUS, MASTER_BUS)),
            "invalid scene: Audio bus \"Music\" cannot duck under Master, which carries it."
        );
        assert_eq!(
            refused(|settings| duck(settings, MASTER_BUS, "voice")),
            "invalid scene: Master cannot duck; duck the other buses."
        );
        assert_eq!(
            refused(|settings| {
                duck(settings, MUSIC_BUS, "voice");
                duck(settings, "voice", MUSIC_BUS);
            }),
            "invalid scene: Audio buses \"Music\" and \"Voice\" duck under each other in a ring."
        );
        assert_eq!(
            refused(|settings| {
                duck(settings, MUSIC_BUS, "voice");
                duck(settings, "voice", SFX_BUS);
                duck(settings, SFX_BUS, MUSIC_BUS);
            }),
            "invalid scene: Audio buses \"Music\", \"Voice\" and \"SFX\" duck under each other in a ring."
        );
        // Removing the listened bus leaves a Duck under nothing: refused, so
        // the bus cannot be removed while another ducks under it.
        assert_eq!(
            refused(|settings| {
                duck(settings, MUSIC_BUS, "voice");
                settings.buses.retain(|bus| bus.id != "voice");
            }),
            "invalid scene: Audio bus \"Music\" ducks under \"voice\", which does not exist."
        );
        // A chain is not a ring, and renaming the listened bus keeps it.
        with_voice(|settings| {
            duck(settings, MUSIC_BUS, "voice");
            duck(settings, SFX_BUS, MUSIC_BUS);
            settings.buses[4].name = "Dialogue".into();
        })
        .unwrap();
    }

    #[test]
    fn snapshots_are_left_out_when_none_and_named_uniquely_with_volumes_in_range() {
        let defaults = AudioMixerSettings::default();
        assert!(!serde_json::to_string(&defaults)
            .unwrap()
            .contains("snapshots"));
        let mut settings = defaults.clone();
        settings.snapshots.push(AudioSnapshot {
            name: "Calm".into(),
            volumes: [("music".into(), 0.4), ("gone".into(), 1.0)].into(),
        });
        settings.validate().unwrap();
        let text = serde_json::to_string(&settings).unwrap();
        assert!(
            text.ends_with(r#""snapshots":[{"name":"Calm","volumes":{"gone":1.0,"music":0.4}}]}"#),
            "{text}"
        );
        assert_eq!(
            serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
            settings
        );
        // A removed bus is passed over; a bus added since is not named.
        let calm = settings.snapshot("Calm").unwrap();
        assert_eq!(
            calm.volumes_in(&settings).collect::<Vec<_>>(),
            [("music", 0.4)]
        );
        for (name, volume) in [(" Calm", 0.5), ("", 0.5), ("Busy", 1.5), ("Busy", f32::NAN)] {
            let mut bad = settings.clone();
            bad.snapshots.push(AudioSnapshot {
                name: name.into(),
                volumes: [("music".into(), volume)].into(),
            });
            assert!(bad.validate().is_err(), "{name:?} {volume}");
        }
        let mut twice = settings.clone();
        twice.snapshots.push(AudioSnapshot {
            name: "calm".into(),
            volumes: BTreeMap::new(),
        });
        assert!(twice.validate().is_err());
    }

    #[test]
    fn an_equaliser_is_optional_ranged_and_allowed_on_master() {
        let with = |bus: usize, eq: BusEq| {
            let mut settings = AudioMixerSettings::default();
            settings.buses[bus].eq = Some(eq);
            settings
        };
        for bus in [0, 1] {
            let settings = with(
                bus,
                BusEq {
                    low_db: -12.0,
                    mid_octaves: 4.0,
                    high_hz: 20_000.0,
                    ..BusEq::default()
                },
            );
            settings.validate().unwrap();
            let text = serde_json::to_string(&settings).unwrap();
            assert!(
                text.contains(r#""eq":{"low_hz":200.0,"low_db":-12.0"#),
                "{text}"
            );
            assert_eq!(
                serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
                settings
            );
        }
        // A file may give only some bands; the rest are flat.
        let partial: BusEq = serde_json::from_str(r#"{"mid_db":3.0}"#).unwrap();
        assert_eq!(
            partial,
            BusEq {
                mid_db: 3.0,
                ..BusEq::default()
            }
        );
        assert!(serde_json::from_str::<BusEq>(r#"{"bass_db":3.0}"#).is_err());
        let bad = [
            BusEq {
                low_db: 24.5,
                ..BusEq::default()
            },
            BusEq {
                high_db: -25.0,
                ..BusEq::default()
            },
            BusEq {
                mid_hz: 19.0,
                ..BusEq::default()
            },
            BusEq {
                low_hz: f32::NAN,
                ..BusEq::default()
            },
            BusEq {
                mid_octaves: 0.05,
                ..BusEq::default()
            },
            BusEq {
                mid_db: f32::INFINITY,
                ..BusEq::default()
            },
        ];
        for eq in bad {
            let error = with(1, eq).validate().unwrap_err().to_string();
            assert!(error.contains(": Audio bus \"Music\" EQ"), "{error}");
        }
        assert_eq!(
            with(1, bad[0]).validate().unwrap_err().to_string(),
            "invalid scene: Audio bus \"Music\" EQ low gain must be between -24 and 24 dB."
        );
    }

    #[test]
    fn a_compressor_is_optional_ranged_and_allowed_on_master() {
        let with = |bus: usize, compressor: BusCompressor| {
            let mut settings = AudioMixerSettings::default();
            settings.buses[bus].compressor = Some(compressor);
            settings
        };
        for bus in [0, 2] {
            let settings = with(bus, BusCompressor::default());
            settings.validate().unwrap();
            let text = serde_json::to_string(&settings).unwrap();
            assert!(text.contains(
                r#""compressor":{"threshold_db":-18.0,"ratio":4.0,"attack_ms":10.0,"release_ms":150.0,"makeup_db":0.0}"#
            ), "{text}");
        }
        let bad = [
            BusCompressor {
                threshold_db: 1.0,
                ..BusCompressor::default()
            },
            BusCompressor {
                ratio: 0.5,
                ..BusCompressor::default()
            },
            BusCompressor {
                ratio: 21.0,
                ..BusCompressor::default()
            },
            BusCompressor {
                attack_ms: 0.0,
                ..BusCompressor::default()
            },
            BusCompressor {
                release_ms: 6_000.0,
                ..BusCompressor::default()
            },
            BusCompressor {
                makeup_db: -1.0,
                ..BusCompressor::default()
            },
            BusCompressor {
                makeup_db: f32::NAN,
                ..BusCompressor::default()
            },
        ];
        for compressor in bad {
            let error = with(0, compressor).validate().unwrap_err().to_string();
            assert!(
                error.contains(": Audio bus \"Master\" compressor"),
                "{error}"
            );
        }
    }

    #[test]
    fn reverb_and_echo_tuning_is_ranged_left_out_at_default_and_not_for_master() {
        let with = |bus: usize, change: fn(&mut AudioBus)| {
            let mut settings = AudioMixerSettings::default();
            change(&mut settings.buses[bus]);
            settings
        };
        let tuned = with(1, |bus| {
            bus.reverb_size = 0.9;
            bus.reverb_damping = 0.6;
            bus.echo_ms = 120.0;
            bus.echo_feedback_db = -2.0;
        });
        tuned.validate().unwrap();
        let text = serde_json::to_string(&tuned).unwrap();
        assert!(
            text.contains(
                r#""reverb_size":0.9,"reverb_damping":0.6,"echo_ms":120.0,"echo_feedback_db":-2.0"#
            ),
            "{text}"
        );
        assert_eq!(
            serde_json::from_str::<AudioMixerSettings>(&text).unwrap(),
            tuned
        );
        let out_of_range: [fn(&mut AudioBus); 8] = [
            |bus| bus.reverb_size = 1.1,
            |bus| bus.reverb_size = -0.1,
            |bus| bus.reverb_damping = 1.5,
            |bus| bus.echo_ms = 19.0,
            |bus| bus.echo_ms = 1_001.0,
            |bus| bus.echo_feedback_db = 0.0,
            |bus| bus.echo_feedback_db = -41.0,
            |bus| bus.echo_ms = f32::NAN,
        ];
        for change in out_of_range {
            assert!(with(1, change).validate().is_err());
        }
        // Master has no reverb or echo, so it takes no tuning either.
        let error = with(0, |bus| bus.reverb_size = 0.8).validate().unwrap_err();
        assert!(error.to_string().contains("Master cannot have reverb"));
        let error = with(0, |bus| bus.echo_ms = 100.0).validate().unwrap_err();
        assert!(error.to_string().contains("Master cannot have an echo"));
    }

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
