//! Project mixer authoring shared between Project Settings and MCP.
use super::super::project_startup::ProjectDirectory;
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    audio_mixer::{
        AudioBus, AudioMixerSettings, AudioSnapshot, BusCompressor, BusDuck, BusEq, MASTER_BUS,
    },
    component_scene::ProjectPlayerEdit,
    SceneError,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AudioProfile {
    pub audio: AudioMixerSettings,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum AudioEdit {
    Add {
        bus_id: String,
        name: String,
    },
    Rename {
        bus_id: String,
        name: String,
    },
    Remove {
        bus_id: String,
    },
    SetVolume {
        bus_id: String,
        volume: f32,
    },
    /// A cutoff in hertz, or null for no filter. The field must be given:
    /// leaving it out is refused, not read as "clear".
    SetLowPass {
        bus_id: String,
        #[serde(deserialize_with = "given")]
        cutoff_hz: Option<f32>,
    },
    /// The same for the high-pass filter.
    SetHighPass {
        bus_id: String,
        #[serde(deserialize_with = "given")]
        cutoff_hz: Option<f32>,
    },
    /// The reverb: the share of the bus reverberated (0 to 1), its Size
    /// and its Damping. Fields left out keep their values.
    SetReverb {
        bus_id: String,
        #[serde(default)]
        amount: Option<f32>,
        #[serde(default)]
        size: Option<f32>,
        #[serde(default)]
        damping: Option<f32>,
    },
    /// The echo: the share of the bus echoed (0 to 1), its time and its
    /// feedback. Fields left out keep their values.
    SetEcho {
        bus_id: String,
        #[serde(default)]
        amount: Option<f32>,
        #[serde(default)]
        time_ms: Option<f32>,
        #[serde(default)]
        feedback_db: Option<f32>,
    },
    /// Some of the equaliser's fields, the rest kept (or the defaults for a
    /// bus without one); null removes it. The field must be given.
    SetEq {
        bus_id: String,
        #[serde(deserialize_with = "given")]
        eq: Option<EqPatch>,
    },
    /// The same for the compressor.
    SetCompressor {
        bus_id: String,
        #[serde(deserialize_with = "given")]
        compressor: Option<CompressorPatch>,
    },
    /// The same for the Duck; a new one needs `listen_to`.
    SetDuck {
        bus_id: String,
        #[serde(deserialize_with = "given")]
        duck: Option<DuckPatch>,
    },
    /// Store every bus's volume now under `name`, replacing a snapshot of
    /// that name, with every bus's effects if `effects` is true. Left out, a
    /// new snapshot holds volumes only and an existing one keeps its kind.
    CaptureSnapshot {
        name: String,
        #[serde(default)]
        effects: Option<bool>,
    },
    /// Set every bus the snapshot names to its volume there, and to its
    /// effects if the snapshot holds them.
    ApplySnapshot {
        name: String,
    },
    RenameSnapshot {
        name: String,
        new_name: String,
    },
    RemoveSnapshot {
        name: String,
    },
}

/// An optional value that must still appear in the request, as a value or null.
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

/// The most bytes of each list in the first page of `scene_inspect`, which
/// has the rest of the project to tell.
const SCENE_LIST_BYTES: usize = 12 * 1024;
/// The most bytes of each list in a page of `project_audio_inspect`, and of
/// any one row. Both lists fit in one reply of the bridge.
const LIST_BYTES: usize = 24 * 1024;

/// A row of the mixer's lists, as an AI app names it.
trait Row: Serialize {
    const NAME: &'static str;
    fn called(&self) -> &str;
}

impl Row for AudioBus {
    const NAME: &'static str = "id";
    fn called(&self) -> &str {
        &self.id
    }
}

impl Row for AudioSnapshot {
    const NAME: &'static str = "name";
    fn called(&self) -> &str {
        &self.name
    }
}

/// `row` as an AI app reads it. One over `bytes` is its place in the list
/// and its name, or the start of a name that is itself too long.
fn sendable<T: Row>(row: &T, index: usize, bytes: usize) -> serde_json::Value {
    const NAME_BYTES: usize = 128;
    let whole = serde_json::json!(row);
    // One byte for the comma after it.
    if whole.to_string().len() < bytes {
        return whole;
    }
    let mut short = serde_json::json!({"index": index, "too_large": true});
    let name = row.called();
    if name.len() <= NAME_BYTES {
        short[T::NAME] = name.into();
    } else {
        let end = name.floor_char_boundary(NAME_BYTES);
        short[format!("{}_start", T::NAME)] = name[..end].into();
    }
    short
}

/// The rows of `list` from `offset` that fit in `bytes`, and where the rest
/// begin.
fn rows_from<T: Row>(
    list: &[T],
    offset: usize,
    bytes: usize,
) -> Option<(Vec<serde_json::Value>, Option<String>)> {
    let mut left = bytes;
    let mut rows = Vec::new();
    for (index, row) in list.iter().enumerate().skip(offset) {
        let row = sendable(row, index, LIST_BYTES);
        let size = row.to_string().len() + 1;
        if size > left {
            return Some((rows, Some(index.to_string())));
        }
        left -= size;
        rows.push(row);
    }
    (offset <= list.len()).then_some((rows, None))
}

/// The mixer's fingerprint and list sizes, with the buses and the snapshots
/// from the offsets given, each list within `bytes`.
fn audio_page(
    settings: &AudioMixerSettings,
    [buses, snapshots]: [Option<usize>; 2],
    bytes: usize,
) -> Option<serde_json::Value> {
    let mut page = serde_json::json!({
        "fingerprint": fingerprint(settings),
        "bus_count": settings.buses.len(),
        "snapshot_count": settings.snapshots.len(),
    });
    if let Some(offset) = buses {
        let (rows, next) = rows_from(&settings.buses, offset, bytes)?;
        page["buses"] = rows.into();
        page["next_bus_offset"] = next.into();
    }
    if let Some(offset) = snapshots {
        let (rows, next) = rows_from(&settings.snapshots, offset, bytes)?;
        page["snapshots"] = rows.into();
        page["next_snapshot_offset"] = next.into();
    }
    Some(page)
}

/// Some of an equaliser's fields.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct EqPatch {
    low_hz: Option<f32>,
    low_db: Option<f32>,
    mid_hz: Option<f32>,
    mid_db: Option<f32>,
    mid_octaves: Option<f32>,
    high_hz: Option<f32>,
    high_db: Option<f32>,
}

impl EqPatch {
    fn over(self, eq: BusEq) -> BusEq {
        BusEq {
            low_hz: self.low_hz.unwrap_or(eq.low_hz),
            low_db: self.low_db.unwrap_or(eq.low_db),
            mid_hz: self.mid_hz.unwrap_or(eq.mid_hz),
            mid_db: self.mid_db.unwrap_or(eq.mid_db),
            mid_octaves: self.mid_octaves.unwrap_or(eq.mid_octaves),
            high_hz: self.high_hz.unwrap_or(eq.high_hz),
            high_db: self.high_db.unwrap_or(eq.high_db),
        }
    }

    pub(super) fn whole(eq: BusEq) -> Self {
        Self {
            low_hz: Some(eq.low_hz),
            low_db: Some(eq.low_db),
            mid_hz: Some(eq.mid_hz),
            mid_db: Some(eq.mid_db),
            mid_octaves: Some(eq.mid_octaves),
            high_hz: Some(eq.high_hz),
            high_db: Some(eq.high_db),
        }
    }
}

/// Some of a compressor's fields.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct CompressorPatch {
    threshold_db: Option<f32>,
    ratio: Option<f32>,
    attack_ms: Option<f32>,
    release_ms: Option<f32>,
    makeup_db: Option<f32>,
}

impl CompressorPatch {
    fn over(self, compressor: BusCompressor) -> BusCompressor {
        BusCompressor {
            threshold_db: self.threshold_db.unwrap_or(compressor.threshold_db),
            ratio: self.ratio.unwrap_or(compressor.ratio),
            attack_ms: self.attack_ms.unwrap_or(compressor.attack_ms),
            release_ms: self.release_ms.unwrap_or(compressor.release_ms),
            makeup_db: self.makeup_db.unwrap_or(compressor.makeup_db),
        }
    }

    pub(super) fn whole(compressor: BusCompressor) -> Self {
        Self {
            threshold_db: Some(compressor.threshold_db),
            ratio: Some(compressor.ratio),
            attack_ms: Some(compressor.attack_ms),
            release_ms: Some(compressor.release_ms),
            makeup_db: Some(compressor.makeup_db),
        }
    }
}

/// Some of a Duck's fields.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct DuckPatch {
    listen_to: Option<String>,
    threshold_db: Option<f32>,
    amount_db: Option<f32>,
    attack_ms: Option<f32>,
    release_ms: Option<f32>,
}

impl DuckPatch {
    fn over(self, duck: Option<BusDuck>) -> Result<BusDuck, SceneError> {
        let duck = match (duck, self.listen_to) {
            (duck, Some(listen_to)) => BusDuck {
                listen_to,
                ..duck.unwrap_or_else(|| BusDuck::under(""))
            },
            (Some(duck), None) => duck,
            (None, None) => {
                return Err(SceneError::Invalid(
                    "Give listen_to, the bus to duck under, for a new Duck.".into(),
                ))
            }
        };
        Ok(BusDuck {
            threshold_db: self.threshold_db.unwrap_or(duck.threshold_db),
            amount_db: self.amount_db.unwrap_or(duck.amount_db),
            attack_ms: self.attack_ms.unwrap_or(duck.attack_ms),
            release_ms: self.release_ms.unwrap_or(duck.release_ms),
            ..duck
        })
    }

    pub(super) fn whole(duck: BusDuck) -> Self {
        Self {
            listen_to: Some(duck.listen_to),
            threshold_db: Some(duck.threshold_db),
            amount_db: Some(duck.amount_db),
            attack_ms: Some(duck.attack_ms),
            release_ms: Some(duck.release_ms),
        }
    }
}

impl AudioEdit {
    /// The bus this changes, or none for a snapshot's edit.
    fn bus_id(&self) -> Option<&str> {
        match self {
            Self::Add { bus_id, .. }
            | Self::Rename { bus_id, .. }
            | Self::Remove { bus_id }
            | Self::SetVolume { bus_id, .. }
            | Self::SetLowPass { bus_id, .. }
            | Self::SetHighPass { bus_id, .. }
            | Self::SetReverb { bus_id, .. }
            | Self::SetEcho { bus_id, .. }
            | Self::SetEq { bus_id, .. }
            | Self::SetCompressor { bus_id, .. }
            | Self::SetDuck { bus_id, .. } => Some(bus_id),
            Self::CaptureSnapshot { .. }
            | Self::ApplySnapshot { .. }
            | Self::RenameSnapshot { .. }
            | Self::RemoveSnapshot { .. } => None,
        }
    }

    fn apply(self, settings: &mut AudioMixerSettings) -> Result<(), SceneError> {
        let snapshot = |settings: &AudioMixerSettings, name: &str| {
            settings
                .snapshots
                .iter()
                .position(|snapshot| snapshot.name == name)
                .ok_or_else(|| {
                    SceneError::Invalid(format!("Audio snapshot {name:?} no longer exists."))
                })
        };
        match self {
            Self::CaptureSnapshot { name, effects } => {
                let name = name.trim().to_owned();
                let existing = settings.snapshots.iter().position(|s| s.name == name);
                let with_effects = effects.unwrap_or_else(|| {
                    existing.is_some_and(|index| settings.snapshots[index].holds_effects())
                });
                let buses = &settings.buses;
                let captured = AudioSnapshot {
                    name,
                    volumes: buses
                        .iter()
                        .map(|bus| (bus.id.clone(), bus.volume))
                        .collect(),
                    effects: buses
                        .iter()
                        .filter(|_| with_effects)
                        .map(|bus| (bus.id.clone(), bus.effects()))
                        .collect(),
                };
                match existing {
                    Some(index) => settings.snapshots[index] = captured,
                    None => settings.snapshots.push(captured),
                }
                return settings.validate();
            }
            Self::ApplySnapshot { name } => {
                let index = snapshot(settings, &name)?;
                let AudioMixerSettings { buses, snapshots } = settings;
                let snapshot = &snapshots[index];
                for bus in buses {
                    if let Some(volume) = snapshot.volumes.get(&bus.id) {
                        bus.volume = *volume;
                    }
                    if let Some(effects) = snapshot.effects.get(&bus.id) {
                        bus.set_effects(*effects);
                    }
                }
                return settings.validate();
            }
            Self::RenameSnapshot { name, new_name } => {
                let index = snapshot(settings, &name)?;
                settings.snapshots[index].name = new_name.trim().into();
                return settings.validate();
            }
            Self::RemoveSnapshot { name } => {
                let index = snapshot(settings, &name)?;
                settings.snapshots.remove(index);
                return settings.validate();
            }
            _ => {}
        }
        let id = self.bus_id().expect("handled above").to_owned();
        let index = settings.buses.iter().position(|bus| bus.id == id);
        let missing = || SceneError::Invalid(format!("Audio bus {id:?} no longer exists."));
        let nothing = |fields: &str| SceneError::Invalid(format!("Give at least one of {fields}."));
        match self {
            Self::SetReverb {
                amount: None,
                size: None,
                damping: None,
                ..
            } => return Err(nothing("amount, size or damping")),
            Self::SetEcho {
                amount: None,
                time_ms: None,
                feedback_db: None,
                ..
            } => return Err(nothing("amount, time_ms or feedback_db")),
            _ => {}
        }
        match self {
            Self::Add { bus_id, name } => {
                if bus_id.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    return Err(SceneError::Invalid(
                        "Audio bus IDs use lowercase letters.".into(),
                    ));
                }
                settings.buses.push(AudioBus::new(bus_id, name.trim()));
            }
            Self::Rename { ref name, .. } => {
                settings.buses[index.ok_or_else(missing)?].name = name.trim().into()
            }
            Self::Remove { ref bus_id } => {
                settings.buses.remove(index.ok_or_else(missing)?);
                // Snapshots drop the removed bus's values with it.
                for snapshot in &mut settings.snapshots {
                    snapshot.volumes.remove(bus_id);
                    snapshot.effects.remove(bus_id);
                }
            }
            Self::SetVolume { volume, .. } => {
                settings.buses[index.ok_or_else(missing)?].volume = volume
            }
            Self::SetLowPass { cutoff_hz, .. } => {
                settings.buses[index.ok_or_else(missing)?].low_pass_hz = cutoff_hz
            }
            Self::SetHighPass { cutoff_hz, .. } => {
                settings.buses[index.ok_or_else(missing)?].high_pass_hz = cutoff_hz
            }
            Self::SetReverb {
                amount,
                size,
                damping,
                ..
            } => {
                let bus = &mut settings.buses[index.ok_or_else(missing)?];
                bus.reverb = amount.unwrap_or(bus.reverb);
                bus.reverb_size = size.unwrap_or(bus.reverb_size);
                bus.reverb_damping = damping.unwrap_or(bus.reverb_damping);
            }
            Self::SetEcho {
                amount,
                time_ms,
                feedback_db,
                ..
            } => {
                let bus = &mut settings.buses[index.ok_or_else(missing)?];
                bus.echo = amount.unwrap_or(bus.echo);
                bus.echo_ms = time_ms.unwrap_or(bus.echo_ms);
                bus.echo_feedback_db = feedback_db.unwrap_or(bus.echo_feedback_db);
            }
            Self::SetEq { eq, .. } => {
                let bus = &mut settings.buses[index.ok_or_else(missing)?];
                bus.eq = eq.map(|patch| patch.over(bus.eq.unwrap_or_default()));
            }
            Self::SetCompressor { compressor, .. } => {
                let bus = &mut settings.buses[index.ok_or_else(missing)?];
                bus.compressor =
                    compressor.map(|patch| patch.over(bus.compressor.unwrap_or_default()));
            }
            Self::SetDuck { duck, .. } => {
                let bus = &mut settings.buses[index.ok_or_else(missing)?];
                bus.duck = duck.map(|patch| patch.over(bus.duck.take())).transpose()?;
            }
            Self::CaptureSnapshot { .. }
            | Self::ApplySnapshot { .. }
            | Self::RenameSnapshot { .. }
            | Self::RemoveSnapshot { .. } => unreachable!("handled above"),
        }
        settings.validate()
    }
}

/// How far a bus's effects line is set in from its name.
const EFFECTS_INDENT: f32 = 16.0;

fn fingerprint(settings: &AudioMixerSettings) -> String {
    let bytes = serde_json::to_vec(settings).expect("validated audio settings serialize");
    format!("{:x}", Sha256::digest(bytes))
}

impl ComponentWorkspace {
    pub(super) fn observed_audio(
        &self,
    ) -> Result<super::super::project_startup::Observation, SceneError> {
        self.startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
            .map_err(SceneError::Invalid)
    }

    pub(super) fn refresh_audio_settings(&mut self) {
        if let Ok(settings) = self
            .observed_audio()
            .and_then(|observed| observed.audio_settings().map_err(SceneError::Invalid))
        {
            self.runtime.set_audio_settings(settings.clone());
            self.audio_settings = settings;
        }
    }

    /// The start of the mixer's lists, for the first page of the scene.
    pub(super) fn inspect_project_audio(&self) -> serde_json::Value {
        match self
            .observed_audio()
            .and_then(|observed| observed.audio_settings().map_err(SceneError::Invalid))
        {
            Ok(settings) => {
                audio_page(&settings, [Some(0); 2], SCENE_LIST_BYTES).expect("a list has a start")
            }
            Err(error) => serde_json::json!({"error": error.to_string()}),
        }
    }

    /// `project_audio_inspect`: a page of the buses, of the snapshots or,
    /// with no offset, the first of each. None for an offset past the end.
    pub(super) fn inspect_project_audio_from(
        &self,
        [buses, snapshots]: [Option<usize>; 2],
    ) -> Result<Option<serde_json::Value>, (&'static str, String)> {
        let settings = self
            .observed_audio()
            .and_then(|observed| observed.audio_settings().map_err(SceneError::Invalid))
            .map_err(|failure| ("audio_settings_unavailable", failure.to_string()))?;
        let from = if buses.is_none() && snapshots.is_none() {
            [Some(0); 2]
        } else {
            [buses, snapshots]
        };
        Ok(audio_page(&settings, from, LIST_BYTES))
    }

    pub(super) fn edit_project_audio(
        &mut self,
        expected: &str,
        edit: AudioEdit,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        if !self.input_action_editable() {
            return Err(("play_active", Text::AudioStopPlay.plain().into()));
        }
        let current = self
            .observed_audio()
            .and_then(|observed| observed.audio_settings().map_err(SceneError::Invalid))
            .map_err(|failure| ("audio_settings_unavailable", failure.to_string()))?;
        if fingerprint(&current) != expected {
            return Err((
                "stale_audio_profile",
                "Inspect the current project audio settings again.".into(),
            ));
        }
        let bus_id = edit.bus_id().map(str::to_owned);
        let after = self
            .publish_audio_edit(&current, edit)
            .map_err(|failure| ("audio_edit_failed", failure.to_string()))?;
        // The mixer as it is now, as far as a reply holds it: the edit is
        // made by now, so its reply must always be one that can be sent. A
        // changed bus that is further down comes by itself.
        let mut reply = audio_page(&after, [Some(0); 2], LIST_BYTES).expect("a list has a start");
        let changed = after
            .buses
            .iter()
            .enumerate()
            .skip(reply["buses"].as_array().map_or(0, Vec::len))
            .find(|(_, bus)| Some(&bus.id) == bus_id.as_ref());
        if let Some((index, bus)) = changed {
            reply["bus"] = sendable(bus, index, SCENE_LIST_BYTES);
        }
        Ok(reply)
    }

    pub(super) fn publish_audio_edit(
        &mut self,
        before: &AudioMixerSettings,
        edit: AudioEdit,
    ) -> Result<AudioMixerSettings, SceneError> {
        let mut after = before.clone();
        edit.apply(&mut after)?;
        if &after == before {
            return Ok(after);
        }
        let observed = self.observed_audio()?;
        let encode = |audio: &AudioMixerSettings| {
            serde_json::to_vec(&AudioProfile {
                audio: audio.clone(),
            })
            .map(Into::into)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        let history = ProjectPlayerEdit {
            before: encode(before)?,
            after: encode(&after)?,
        };
        self.session.edit_project_player(
            self.session.revision(),
            Text::AudioPage.plain(),
            history,
            || {
                observed
                    .replace_audio_settings(before, after.clone())
                    .map_err(SceneError::Invalid)
            },
        )?;
        self.runtime.set_audio_settings(after.clone());
        self.audio_settings = after.clone();
        self.observe_runtime();
        Ok(after)
    }

    pub(super) fn show_audio_settings(&mut self, ui: &mut egui::Ui, editable: bool) {
        if let Some(error) = &self.error {
            ui_kit::status_warning(ui, error);
        }
        if !editable {
            ui.weak(Text::AudioStopPlay.plain());
        }
        let mut edit = None;
        ui.add_enabled_ui(editable, |ui| {
            for bus in &self.audio_settings.buses {
                ui.push_id(&bus.id, |ui| {
                    ui.horizontal(|ui| {
                        if bus.id == MASTER_BUS {
                            ui.add_sized(
                                [115.0, 24.0],
                                egui::Label::new(&bus.name).halign(egui::Align::Min),
                            );
                        } else {
                            let mut name = bus.name.clone();
                            component_field::text(ui, &mut name, |text| {
                                text.desired_width(115.0)
                                    .hint_text(Text::AudioBusName.plain())
                            });
                            if name != bus.name {
                                edit = Some(AudioEdit::Rename {
                                    bus_id: bus.id.clone(),
                                    name,
                                });
                            }
                        }
                        if let Some(volume) = bus_volume(ui, &bus.name, bus.volume) {
                            edit = Some(AudioEdit::SetVolume {
                                bus_id: bus.id.clone(),
                                volume,
                            });
                        }
                        if bus.id != MASTER_BUS && ui.button(Text::AudioRemoveBus.plain()).clicked()
                        {
                            edit = Some(AudioEdit::Remove {
                                bus_id: bus.id.clone(),
                            });
                        }
                    });
                    // Every bus, Master too, may have an equaliser and a
                    // compressor, each on its own lines.
                    edit = eq_controls(ui, bus, false).or(edit.take());
                    edit = compressor_controls(ui, bus, false).or(edit.take());
                    if bus.id == MASTER_BUS {
                        return;
                    }
                    edit = duck_controls(ui, bus, &self.audio_settings.buses).or(edit.take());
                    // The bus's effects, on their own line under its name.
                    ui.horizontal(|ui| {
                        ui.add_space(EFFECTS_INDENT);
                        for found in [
                            filter_toggle(ui, bus, Filter::LowPass),
                            effect_amount(ui, bus, Effect::Reverb),
                            effect_amount(ui, bus, Effect::Echo),
                            filter_cutoff(ui, bus, Filter::LowPass),
                        ] {
                            edit = found.or(edit.take());
                        }
                    });
                    // The high-pass has a line of its own, so the row above
                    // stays inside the window with both cutoffs showing.
                    ui.horizontal(|ui| {
                        ui.add_space(EFFECTS_INDENT);
                        for found in [
                            filter_toggle(ui, bus, Filter::HighPass),
                            filter_cutoff(ui, bus, Filter::HighPass),
                        ] {
                            edit = found.or(edit.take());
                        }
                    });
                    // Reverb and echo tuning, while each is heard.
                    edit = reverb_tuning(ui, bus, false).or(edit.take());
                    edit = echo_tuning(ui, bus, false).or(edit.take());
                });
            }
            if ui.button(Text::AudioAddBus.plain()).clicked() {
                use std::hash::{BuildHasher, RandomState};
                let bus_id = format!("bus-{:016x}", RandomState::new().hash_one("audio-bus"));
                let name = (1..)
                    .map(|suffix| format!("Bus {suffix}"))
                    .find(|name| {
                        !self
                            .audio_settings
                            .buses
                            .iter()
                            .any(|bus| bus.name.eq_ignore_ascii_case(name))
                    })
                    .expect("finite mixer");
                edit = Some(AudioEdit::Add { bus_id, name });
            }
        });
        if let Some(edit) = edit {
            let before = self.audio_settings.clone();
            self.error = self
                .publish_audio_edit(&before, edit)
                .err()
                .map(|failure| failure.to_string());
        }
    }
}

fn bus_volume(ui: &mut egui::Ui, name: &str, volume: f32) -> Option<f32> {
    ui.spacing_mut().slider_width = (ui.available_width() - 135.0).clamp(45.0, 160.0);
    let released = volume_fader(ui, name, volume, false).0;
    volume_number(ui, volume).or(released)
}

/// A bus's volume as a number field; a typed value commits on Enter.
pub(super) fn volume_number(ui: &mut egui::Ui, volume: f32) -> Option<f32> {
    let mut typed = volume;
    let response = component_field::number(ui, &mut typed, Text::AudioVolume, 0.01, 0.0..=1.0);
    response.on_hover_text(Text::AudioVolume.plain());
    (typed != volume).then_some(typed)
}

/// A bus's volume slider, `ui.spacing().slider_width` long. Dragging shows
/// the new value and releasing commits it as one edit; Escape while the
/// button is held puts it back. Returns the value to commit, if any.
pub(super) fn volume_fader(
    ui: &mut egui::Ui,
    name: &str,
    volume: f32,
    vertical: bool,
) -> (Option<f32>, egui::Response) {
    let id = ui.make_persistent_id("bus-volume-slider");
    let held = ui
        .data_mut(|data| data.remove_temp::<(f32, f32, bool)>(id))
        .filter(|(baseline, _, _)| *baseline == volume);
    let (baseline, mut shown, mut cancelled) = held.unwrap_or((volume, volume, false));
    let slider = egui::Slider::new(&mut shown, 0.0..=1.0)
        .show_value(false)
        .step_by(0.01)
        .text("");
    let response = ui.add(if vertical { slider.vertical() } else { slider });
    response.widget_info(|| {
        egui::WidgetInfo::slider(
            response.enabled(),
            f64::from(shown),
            format!("{name} {}", Text::AudioVolume.plain()),
        )
    });
    component_field::remember_input(&response);
    let pointer = response.is_pointer_button_down_on();
    // egui ends a drag when Escape is pressed, so a fader held on the last
    // frame counts as held for Escape on this one.
    if (pointer || held.is_some())
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        cancelled = true;
    }
    if pointer {
        ui.data_mut(|data| {
            data.insert_temp(
                id,
                (
                    baseline,
                    if cancelled { baseline } else { shown },
                    cancelled,
                ),
            )
        });
    }
    let commit = (!pointer && !cancelled && shown != volume).then_some(shown);
    (commit, response)
}

#[derive(Clone, Copy)]
pub(super) enum Filter {
    LowPass,
    HighPass,
}

impl Filter {
    fn cutoff(self, bus: &AudioBus) -> Option<f32> {
        match self {
            Self::LowPass => bus.low_pass_hz,
            Self::HighPass => bus.high_pass_hz,
        }
    }

    fn edit(self, bus: &AudioBus, cutoff_hz: Option<f32>) -> AudioEdit {
        let bus_id = bus.id.clone();
        match self {
            Self::LowPass => AudioEdit::SetLowPass { bus_id, cutoff_hz },
            Self::HighPass => AudioEdit::SetHighPass { bus_id, cutoff_hz },
        }
    }

    fn text(self) -> (Text, Text) {
        match self {
            Self::LowPass => (Text::AudioLowPass, Text::AudioLowPassHelp),
            Self::HighPass => (Text::AudioHighPass, Text::AudioHighPassHelp),
        }
    }
}

/// A filter's on and off box. A new filter starts at a cutoff that is
/// clearly heard.
pub(super) fn filter_toggle(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    filter: Filter,
) -> Option<AudioEdit> {
    let (label, help) = filter.text();
    let mut filtered = filter.cutoff(bus).is_some();
    let start = match filter {
        Filter::LowPass => 1_000.0,
        Filter::HighPass => 300.0,
    };
    ui.checkbox(&mut filtered, label.plain())
        .on_hover_text(help.plain())
        .changed()
        .then(|| filter.edit(bus, filtered.then_some(start)))
}

/// A filter's cutoff in hertz, drawn only while the filter is on.
pub(super) fn filter_cutoff(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    filter: Filter,
) -> Option<AudioEdit> {
    let current = filter.cutoff(bus)?;
    let mut cutoff = current;
    component_field::number_with_suffix(
        ui,
        &mut cutoff,
        filter.text().0,
        10.0,
        rot_scene::audio_mixer::LOW_PASS_RANGE,
        " Hz",
    );
    (cutoff != current).then(|| filter.edit(bus, Some(cutoff)))
}

#[derive(Clone, Copy)]
pub(super) enum Effect {
    Reverb,
    Echo,
}

/// An effect's amount from 0 to 1, with its label.
pub(super) fn effect_amount(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    effect: Effect,
) -> Option<AudioEdit> {
    let (label, help, current) = match effect {
        Effect::Reverb => (Text::AudioReverb, Text::AudioReverbHelp, bus.reverb),
        Effect::Echo => (Text::AudioEcho, Text::AudioEchoHelp, bus.echo),
    };
    ui.label(label.plain()).on_hover_text(help.plain());
    let mut amount = current;
    component_field::number(ui, &mut amount, label, 0.01, 0.0..=1.0);
    (amount != current).then(|| {
        let bus_id = bus.id.clone();
        let amount = Some(amount);
        match effect {
            Effect::Reverb => AudioEdit::SetReverb {
                bus_id,
                amount,
                size: None,
                damping: None,
            },
            Effect::Echo => AudioEdit::SetEcho {
                bus_id,
                amount,
                time_ms: None,
                feedback_db: None,
            },
        }
    })
}

#[path = "component_audio_effects.rs"]
mod effects;
pub(super) use effects::{
    compressor_controls, duck_controls, echo_tuning, eq_controls, reverb_tuning,
};
