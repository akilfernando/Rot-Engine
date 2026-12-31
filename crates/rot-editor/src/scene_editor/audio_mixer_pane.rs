//! Window → Audio Mixer: the Snapshots list, then one strip per project audio
//! bus, Master first.
//!
//! Stopped, a strip's fader and effects make the Audio page's edits with the
//! Audio page's controls. In Play they show the game's live values, read
//! only, with the settings a snapshot moves that are otherwise on the Audio
//! page alone, and a peak meter; Mute and Solo change only what is heard (see
//! `rot_app::audio::BusMonitor`). The pane never asks for a repaint: Play
//! repaints for each frame it publishes, and the meter falls once per frame.
use super::component_audio_settings::{
    compressor_controls, duck_controls, echo_tuning, effect_amount, eq_controls, filter_cutoff,
    filter_toggle, reverb_tuning, volume_fader, volume_number, AudioEdit, Effect, Filter,
};
use super::component_field;
use super::ComponentWorkspace;
use crate::{behavior_worker::AudioMix, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::audio_mixer::{AudioBus, MASTER_BUS};
use std::{collections::BTreeMap, sync::Arc};

/// How far a meter falls for each Play frame received, of full scale.
const METER_FALL: f32 = 0.04;
const STRIP_WIDTH: f32 = 150.0;
/// The fader's length range; it takes the pane's height so the name, fader,
/// volume and Mute and Solo show without scrolling where they fit.
const FADER_LENGTH: std::ops::RangeInclusive<f32> = 60.0..=160.0;
const METER_WIDTH: f32 = 8.0;
/// How far a compressor's reduction reading falls for each Play frame
/// received, in decibels, and the reduction a full bar shows.
const REDUCTION_FALL: f32 = 0.5;
const REDUCTION_FULL_SCALE: f32 = 24.0;
const REDUCTION_HEIGHT: f32 = 6.0;

#[derive(Default)]
pub(in crate::scene_editor) struct MixerPane {
    /// The Play frame's mix the meters last took a step for.
    seen: Option<Arc<AudioMix>>,
    /// Each bus's meter level, falling from its last peak.
    meters: BTreeMap<String, f32>,
    /// Each compressor's reduction in decibels, falling from its last
    /// reading.
    reductions: BTreeMap<String, f32>,
    /// How far each Duck holds its bus down, in decibels, falling as the
    /// reductions do.
    ducks: BTreeMap<String, f32>,
    /// The name typed for the next Capture.
    snapshot_name: String,
    /// The Effects box for the next Capture once it is clicked. Until then it
    /// shows what the snapshot of the typed name holds, or off for a new one.
    snapshot_effects: Option<bool>,
    /// The bar, beat and tempo the last frame showed.
    #[cfg(test)]
    pub(in crate::scene_editor) beat: Option<(i64, i64, f64)>,
    /// What the last frame drew per bus.
    #[cfg(test)]
    pub(in crate::scene_editor) drawn: BTreeMap<String, Drawn>,
    /// The Snapshots list as the last frame drew it.
    #[cfg(test)]
    pub(in crate::scene_editor) snapshots_drawn: DrawnSnapshots,
}

/// The Snapshots list's controls, by snapshot name.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(in crate::scene_editor) struct DrawnSnapshots {
    pub capture: Option<egui::Id>,
    /// The Effects box and whether it is ticked.
    pub effects: Option<(egui::Id, bool)>,
    /// The snapshots marked as holding effects.
    pub marked: Vec<String>,
    /// Apply and Remove for each snapshot.
    pub rows: BTreeMap<String, (egui::Id, egui::Id)>,
}

/// One strip as the last frame drew it.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(in crate::scene_editor) struct Drawn {
    pub fader: egui::Id,
    pub mute: egui::Id,
    pub solo: Option<egui::Id>,
    pub volume: f32,
    pub meter: f32,
    /// The compressor's reduction shown, for a bus with a compressor.
    pub reduction: Option<f32>,
    /// How far its Duck holds it down, for a bus with a Duck.
    pub ducked: Option<f32>,
    pub effects: rot_scene::audio_mixer::BusEffects,
}

impl MixerPane {
    /// Take one meter step for a new Play frame; clear the meters without one.
    fn observe(&mut self, mix: Option<&Arc<AudioMix>>) {
        let Some(mix) = mix else {
            self.seen = None;
            self.meters.clear();
            self.reductions.clear();
            self.ducks.clear();
            return;
        };
        if self
            .seen
            .as_ref()
            .is_some_and(|seen| Arc::ptr_eq(seen, mix))
        {
            return;
        }
        self.seen = Some(Arc::clone(mix));
        for level in self.meters.values_mut() {
            *level = (*level - METER_FALL).max(0.0);
        }
        for (bus, peak) in &mix.peaks {
            let level = self.meters.entry(bus.clone()).or_default();
            *level = level.max(peak.clamp(0.0, 1.0));
        }
        self.meters.retain(|_, level| *level > 0.0);
        for reduction in self.reductions.values_mut() {
            *reduction = (*reduction - REDUCTION_FALL).max(0.0);
        }
        for (bus, reading) in &mix.reductions {
            let shown = self.reductions.entry(bus.clone()).or_default();
            *shown = shown.max(reading.clamp(0.0, REDUCTION_FULL_SCALE));
        }
        self.reductions.retain(|_, reduction| *reduction > 0.0);
        for held in self.ducks.values_mut() {
            *held = (*held - REDUCTION_FALL).max(0.0);
        }
        for (bus, reading) in &mix.ducks {
            let shown = self.ducks.entry(bus.clone()).or_default();
            *shown = shown.max(reading.clamp(0.0, REDUCTION_FULL_SCALE));
        }
        self.ducks.retain(|_, held| *held > 0.0);
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn audio_mixer_pane(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let live = self
            .runtime
            .in_play_mode()
            .then(|| self.live_inspector_frame()?.audio_mix.clone())
            .flatten();
        self.audio_mixer.observe(live.as_ref());
        #[cfg(test)]
        {
            self.audio_mixer.drawn.clear();
            self.audio_mixer.beat = live.as_ref().and_then(|mix| mix.beat);
        }
        let editable = !blocked && self.input_action_editable();
        if let Some((bar, beat, tempo)) = live.as_ref().and_then(|mix| mix.beat) {
            let place = Text::AudioBeatClockPlace
                .plain()
                .replace("{bar}", &bar.to_string())
                .replace("{beat}", &beat.to_string())
                .replace("{tempo}", &format!("{tempo:.1}"));
            ui.horizontal(|ui| {
                ui.strong(Text::AudioBeatClock.plain());
                ui.label(place)
            })
            .response
            .on_hover_text(Text::AudioBeatClockHelp.plain());
        }
        let length =
            (ui.available_height() - 120.0).clamp(*FADER_LENGTH.start(), *FADER_LENGTH.end());
        if let Some(error) = &self.error {
            ui_kit::status_warning(ui, error);
        }
        // Master first, then the buses in their project order.
        let mut buses: Vec<AudioBus> = match &live {
            Some(mix) => {
                // The effects reached, while a snapshot moves them.
                let mut buses = mix.mixer.settings.buses.clone();
                for bus in &mut buses {
                    bus.set_effects(mix.mixer.effects(&bus.id));
                }
                buses
            }
            None => self.audio_settings.buses.clone(),
        };
        let all = buses.clone();
        buses.sort_by_key(|bus| bus.id != MASTER_BUS);
        let snapshots = self.audio_settings.snapshots.clone();
        let mut edit = None;
        let mut monitor = self.runtime.bus_monitor().clone();
        let mut mute_audio = self.workspace.prefs.mute_game_audio;
        ui_kit::visible_scrollbar(
            ui,
            egui::ScrollArea::both().auto_shrink([false, false]),
            |ui| {
                ui.horizontal_top(|ui| {
                    // Snapshots first, at the left, as Unity's Audio Mixer
                    // lists them beside its groups.
                    edit = self.snapshot_list(ui, &snapshots, editable);
                    for bus in &buses {
                        // The live level, with any fade, in Play.
                        let volume = live
                            .as_ref()
                            .map_or(bus.volume, |mix| mix.mixer.level(&bus.id));
                        let meter = self.audio_mixer.meters.get(&bus.id).copied();
                        // A bus with a compressor shows its reduction, 0
                        // while stopped.
                        let reduction = bus.compressor.is_some().then(|| {
                            self.audio_mixer
                                .reductions
                                .get(&bus.id)
                                .copied()
                                .unwrap_or(0.0)
                        });
                        let ducked = bus
                            .duck
                            .is_some()
                            .then(|| self.audio_mixer.ducks.get(&bus.id).copied().unwrap_or(0.0));
                        ui.push_id(&bus.id, |ui| {
                            ui_kit::section_card(ui).show(ui, |ui| {
                                ui.set_width(STRIP_WIDTH);
                                ui.vertical(|ui| {
                                    let found = strip(
                                        ui,
                                        bus,
                                        (volume, meter.unwrap_or(0.0), [reduction, ducked]),
                                        (editable, live.is_some(), &all),
                                        &mut monitor,
                                        &mut mute_audio,
                                        length,
                                    );
                                    #[cfg(test)]
                                    self.audio_mixer.drawn.insert(
                                        bus.id.clone(),
                                        Drawn {
                                            fader: found.1,
                                            mute: found.2,
                                            solo: found.3,
                                            volume,
                                            meter: meter.unwrap_or(0.0),
                                            reduction,
                                            ducked,
                                            effects: bus.effects(),
                                        },
                                    );
                                    if found.0.is_some() {
                                        edit = found.0;
                                    }
                                });
                            });
                        });
                    }
                });
            },
        );
        self.runtime.set_bus_monitor(monitor);
        if mute_audio != self.workspace.prefs.mute_game_audio {
            self.toggle_mute_game_audio();
        }
        if let Some(edit) = edit.filter(|_| editable) {
            let before = self.audio_settings.clone();
            let captured = matches!(edit, AudioEdit::CaptureSnapshot { .. });
            self.error = self
                .publish_audio_edit(&before, edit)
                .err()
                .map(|failure| failure.to_string());
            if captured && self.error.is_none() {
                self.audio_mixer.snapshot_name.clear();
                self.audio_mixer.snapshot_effects = None;
            }
        }
    }

    /// The Snapshots list: a name, Capture and Effects, then each snapshot
    /// with its name to rename it, Apply, Remove and a mark if it holds
    /// effects. Read only in Play.
    fn snapshot_list(
        &mut self,
        ui: &mut egui::Ui,
        snapshots: &[rot_scene::audio_mixer::AudioSnapshot],
        editable: bool,
    ) -> Option<AudioEdit> {
        let mut edit = None;
        #[cfg(test)]
        {
            self.audio_mixer.snapshots_drawn = DrawnSnapshots::default();
        }
        ui_kit::section_card(ui).show(ui, |ui| {
            ui.set_width(STRIP_WIDTH * 1.6);
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(Text::AudioSnapshots.plain()).strong())
                    .on_hover_text(Text::AudioSnapshotsHelp.plain());
                ui.add_enabled_ui(editable, |ui| {
                    let name = &mut self.audio_mixer.snapshot_name;
                    component_field::text(ui, name, |text| {
                        text.desired_width(STRIP_WIDTH * 1.4)
                            .hint_text(Text::AudioSnapshotName.plain())
                    })
                    .on_hover_text(Text::AudioSnapshotName.plain());
                    // Capturing an existing name keeps its kind unless the
                    // box is clicked, so the box shows that kind.
                    let chosen = &mut self.audio_mixer.snapshot_effects;
                    let mut effects = chosen.unwrap_or_else(|| {
                        snapshots
                            .iter()
                            .any(|s| s.name == name.trim() && s.holds_effects())
                    });
                    ui.horizontal(|ui| {
                        let capture = ui
                            .button(Text::AudioSnapshotCapture.plain())
                            .on_hover_text(Text::AudioSnapshotCaptureHelp.plain());
                        let capture = stopped_hint(capture, editable);
                        #[cfg(test)]
                        {
                            self.audio_mixer.snapshots_drawn.capture = Some(capture.id);
                        }
                        let tick = ui
                            .checkbox(&mut effects, Text::AudioSnapshotEffects.plain())
                            .on_hover_text(Text::AudioSnapshotEffectsHelp.plain());
                        let tick = stopped_hint(tick, editable);
                        if tick.changed() {
                            *chosen = Some(effects);
                        }
                        #[cfg(test)]
                        {
                            self.audio_mixer.snapshots_drawn.effects = Some((tick.id, effects));
                        }
                        if capture.clicked() {
                            let typed = name.trim();
                            let name = if typed.is_empty() {
                                (1..)
                                    .map(|n| format!("Snapshot {n}"))
                                    .find(|n| {
                                        !snapshots.iter().any(|s| s.name.eq_ignore_ascii_case(n))
                                    })
                                    .expect("finite snapshots")
                            } else {
                                typed.to_owned()
                            };
                            edit = Some(AudioEdit::CaptureSnapshot {
                                name,
                                effects: Some(effects),
                            });
                        }
                    });
                    for snapshot in snapshots {
                        ui.push_id(&snapshot.name, |ui| {
                            ui.horizontal(|ui| {
                                let mut name = snapshot.name.clone();
                                component_field::text(ui, &mut name, |text| {
                                    text.desired_width(STRIP_WIDTH * 0.6)
                                        .hint_text(Text::AudioSnapshotName.plain())
                                })
                                .on_hover_text(Text::AudioSnapshotRenameHelp.plain());
                                if name != snapshot.name {
                                    edit = Some(AudioEdit::RenameSnapshot {
                                        name: snapshot.name.clone(),
                                        new_name: name,
                                    });
                                }
                                let apply = ui
                                    .button(Text::AudioSnapshotApply.plain())
                                    .on_hover_text(Text::AudioSnapshotApplyHelp.plain());
                                let apply = stopped_hint(apply, editable);
                                let remove = ui
                                    .button(Text::AudioSnapshotRemove.plain())
                                    .on_hover_text(Text::AudioSnapshotRemoveHelp.plain());
                                let remove = stopped_hint(remove, editable);
                                if snapshot.holds_effects() {
                                    ui.weak(Text::AudioSnapshotHasEffects.plain())
                                        .on_hover_text(Text::AudioSnapshotHasEffectsHelp.plain());
                                    #[cfg(test)]
                                    self.audio_mixer
                                        .snapshots_drawn
                                        .marked
                                        .push(snapshot.name.clone());
                                }
                                #[cfg(test)]
                                self.audio_mixer
                                    .snapshots_drawn
                                    .rows
                                    .insert(snapshot.name.clone(), (apply.id, remove.id));
                                if apply.clicked() {
                                    edit = Some(AudioEdit::ApplySnapshot {
                                        name: snapshot.name.clone(),
                                    });
                                }
                                if remove.clicked() {
                                    edit = Some(AudioEdit::RemoveSnapshot {
                                        name: snapshot.name.clone(),
                                    });
                                }
                            });
                        });
                    }
                });
            });
        });
        edit
    }
}

/// One bus's strip, showing its volume and meter level. Returns the edit
/// asked for and the IDs of the fader, Mute and Solo.
fn strip(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    (volume, meter, [reduction, ducked]): (f32, f32, [Option<f32>; 2]),
    (editable, live, buses): (bool, bool, &[AudioBus]),
    monitor: &mut rot_app::audio::BusMonitor,
    mute_audio: &mut bool,
    length: f32,
) -> (Option<AudioEdit>, egui::Id, egui::Id, Option<egui::Id>) {
    let mut edit = None;
    ui.label(egui::RichText::new(&bus.name).strong());
    let fader = ui
        .horizontal(|ui| {
            meter_bar(ui, &bus.name, meter, length);
            ui.spacing_mut().slider_width = length;
            ui.add_enabled_ui(editable, |ui| {
                let (released, response) = volume_fader(ui, &bus.name, volume, true);
                if let Some(volume) = released {
                    edit = Some(volume);
                }
                stopped_hint(response, editable).id
            })
            .inner
        })
        .inner;
    if let Some(reduction) = reduction {
        reduction_bar(ui, &bus.name, reduction, Held::Compressor);
    }
    if let Some(ducked) = ducked {
        reduction_bar(ui, &bus.name, ducked, Held::Duck);
    }
    ui.add_enabled_ui(editable, |ui| {
        if let Some(volume) = volume_number(ui, volume) {
            edit = Some(volume);
        }
    });
    let mut edit = edit.map(|volume| AudioEdit::SetVolume {
        bus_id: bus.id.clone(),
        volume,
    });
    let (mute, solo) = ui
        .horizontal(|ui| {
            if bus.id == MASTER_BUS {
                // Master's Mute is Mute Audio.
                let mute = ui
                    .toggle_value(mute_audio, Text::AudioMixerMute.plain())
                    .on_hover_text(Text::MuteAudioHint.plain());
                return (mute.id, None);
            }
            let mut muted = monitor.muted.contains(&bus.id);
            let mute = ui
                .toggle_value(&mut muted, Text::AudioMixerMute.plain())
                .on_hover_text(Text::AudioMixerMuteHint.plain());
            if mute.changed() {
                toggle(&mut monitor.muted, &bus.id, muted);
            }
            let mut soloed = monitor.soloed.contains(&bus.id);
            let solo = ui
                .toggle_value(&mut soloed, Text::AudioMixerSolo.plain())
                .on_hover_text(Text::AudioMixerSoloHint.plain());
            if solo.changed() {
                toggle(&mut monitor.soloed, &bus.id, soloed);
            }
            (mute.id, Some(solo.id))
        })
        .inner;
    if bus.id != MASTER_BUS {
        ui.add_enabled_ui(editable, |ui| {
            for filter in [Filter::LowPass, Filter::HighPass] {
                ui.horizontal(|ui| {
                    for found in [
                        filter_toggle(ui, bus, filter),
                        filter_cutoff(ui, bus, filter),
                    ] {
                        edit = found.or(edit.take());
                    }
                });
            }
            for effect in [Effect::Reverb, Effect::Echo] {
                ui.horizontal(|ui| {
                    edit = effect_amount(ui, bus, effect).or(edit.take());
                });
            }
            edit = duck_controls(ui, bus, buses).or(edit.take());
        });
    }
    if live {
        live_effects(ui, bus);
    }
    (edit, fader, mute, solo)
}

/// The settings a script or a snapshot moves in Play, with the Audio page's
/// controls. Read only: they are edited there, while Play is stopped.
fn live_effects(ui: &mut egui::Ui, bus: &AudioBus) {
    ui.add_enabled_ui(false, |ui| {
        if bus.eq.is_some() {
            eq_controls(ui, bus, true);
        }
        if bus.compressor.is_some() {
            compressor_controls(ui, bus, true);
        }
        reverb_tuning(ui, bus, true);
        echo_tuning(ui, bus, true);
    });
}

fn toggle(set: &mut std::collections::BTreeSet<String>, id: &str, on: bool) {
    if on {
        set.insert(id.to_owned());
    } else {
        set.remove(id);
    }
}

/// While Play runs, a disabled control says why it cannot be edited.
fn stopped_hint(response: egui::Response, editable: bool) -> egui::Response {
    if editable {
        response
    } else {
        response.on_disabled_hover_text(Text::AudioStopPlay.plain())
    }
}

/// A vertical peak meter beside the fader, filled from the bottom.
fn meter_bar(ui: &mut egui::Ui, name: &str, level: f32, length: f32) {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(METER_WIDTH, length), egui::Sense::hover());
    let palette = crate::editor_theme::palette(ui.ctx());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, palette.field);
    let level = level.clamp(0.0, 1.0);
    if level > 0.0 {
        let mut filled = rect;
        filled.set_top(rect.bottom() - rect.height() * level);
        painter.rect_filled(filled, 2.0, palette.success);
    }
    painter.rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, palette.divider),
        egui::StrokeKind::Inside,
    );
    let label = Text::AudioMixerPeak.plain().replace("{name}", name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Meter, true, &label));
    response.on_hover_text(format!("{label}: {level:.2}"));
}

/// What a held-down bar shows.
#[derive(Clone, Copy)]
enum Held {
    Compressor,
    Duck,
}

/// How far the bus's compressor or Duck is turning it down, as a bar that
/// grows from the right and the number of decibels.
fn reduction_bar(ui: &mut egui::Ui, name: &str, reduction: f32, held: Held) {
    let (label, hint) = match held {
        Held::Compressor => (Text::AudioMixerReduction, Text::AudioMixerReductionHint),
        Held::Duck => (Text::AudioMixerDucked, Text::AudioMixerDuckedHint),
    };
    let label = label.plain().replace("{name}", name);
    let response = ui
        .horizontal(|ui| {
            let width = (ui.available_width() - 56.0).max(24.0);
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, REDUCTION_HEIGHT), egui::Sense::hover());
            let palette = crate::editor_theme::palette(ui.ctx());
            let painter = ui.painter();
            painter.rect_filled(rect, 2.0, palette.field);
            let share = (reduction / REDUCTION_FULL_SCALE).clamp(0.0, 1.0);
            if share > 0.0 {
                let mut filled = rect;
                filled.set_left(rect.right() - rect.width() * share);
                painter.rect_filled(filled, 2.0, palette.warning);
            }
            painter.rect_stroke(
                rect,
                2.0,
                egui::Stroke::new(1.0, palette.divider),
                egui::StrokeKind::Inside,
            );
            ui.weak(format!("-{reduction:.1} dB"));
            response
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Meter, true, &label));
    response.on_hover_text(format!("{label}: {reduction:.1} dB. {}", hint.plain()));
}

#[cfg(test)]
#[path = "audio_mixer_pane_tests.rs"]
mod tests;
