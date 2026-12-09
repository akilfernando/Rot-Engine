//! Project mixer authoring shared between Project Settings and MCP.
use super::super::project_startup::ProjectDirectory;
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    audio_mixer::{AudioBus, AudioMixerSettings, MASTER_BUS},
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
    /// The share of the bus that is reverberated, 0 to 1.
    SetReverb {
        bus_id: String,
        amount: f32,
    },
    /// The share of the bus that is echoed, 0 to 1.
    SetEcho {
        bus_id: String,
        amount: f32,
    },
}

/// An optional value that must still appear in the request, as a value or null.
fn given<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<f32>, D::Error> {
    Option::deserialize(deserializer)
}

impl AudioEdit {
    fn apply(self, settings: &mut AudioMixerSettings) -> Result<(), SceneError> {
        let id = match &self {
            Self::Add { bus_id, .. }
            | Self::Rename { bus_id, .. }
            | Self::Remove { bus_id }
            | Self::SetVolume { bus_id, .. }
            | Self::SetLowPass { bus_id, .. }
            | Self::SetHighPass { bus_id, .. }
            | Self::SetReverb { bus_id, .. }
            | Self::SetEcho { bus_id, .. } => bus_id,
        };
        let index = settings.buses.iter().position(|bus| &bus.id == id);
        let missing = || SceneError::Invalid(format!("Audio bus {id:?} no longer exists."));
        match self {
            Self::Add { bus_id, name } => {
                if bus_id.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    return Err(SceneError::Invalid(
                        "Audio bus IDs use lowercase letters.".into(),
                    ));
                }
                settings.buses.push(AudioBus {
                    id: bus_id,
                    name: name.trim().into(),
                    volume: 1.0,
                    low_pass_hz: None,
                    high_pass_hz: None,
                    reverb: 0.0,
                    echo: 0.0,
                });
            }
            Self::Rename { ref name, .. } => {
                settings.buses[index.ok_or_else(missing)?].name = name.trim().into()
            }
            Self::Remove { .. } => {
                settings.buses.remove(index.ok_or_else(missing)?);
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
            Self::SetReverb { amount, .. } => {
                settings.buses[index.ok_or_else(missing)?].reverb = amount
            }
            Self::SetEcho { amount, .. } => {
                settings.buses[index.ok_or_else(missing)?].echo = amount
            }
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
    fn observed_audio(&self) -> Result<super::super::project_startup::Observation, SceneError> {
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

    pub(super) fn inspect_project_audio(&self) -> serde_json::Value {
        match self
            .observed_audio()
            .and_then(|observed| observed.audio_settings().map_err(SceneError::Invalid))
        {
            Ok(settings) => {
                serde_json::json!({"buses": settings.buses, "fingerprint": fingerprint(&settings)})
            }
            Err(error) => serde_json::json!({"error": error.to_string()}),
        }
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
        self.publish_audio_edit(&current, edit)
            .map_err(|failure| ("audio_edit_failed", failure.to_string()))?;
        Ok(self.inspect_project_audio())
    }

    pub(super) fn publish_audio_edit(
        &mut self,
        before: &AudioMixerSettings,
        edit: AudioEdit,
    ) -> Result<(), SceneError> {
        let mut after = before.clone();
        edit.apply(&mut after)?;
        if &after == before {
            return Ok(());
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
        self.audio_settings = after;
        self.observe_runtime();
        Ok(())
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
                    if bus.id == MASTER_BUS {
                        return;
                    }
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
        match effect {
            Effect::Reverb => AudioEdit::SetReverb { bus_id, amount },
            Effect::Echo => AudioEdit::SetEcho { bus_id, amount },
        }
    })
}
