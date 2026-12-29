use super::{
    component_declared_properties::{reference_field, ReferenceKind, References, Reveal},
    component_sound_audition::{Preview, SoundAudition},
};
use crate::{
    scene_editor::{combo_focus::ComboFocus, component_field},
    strings::Text,
    ui_kit,
};
use eframe::egui;
use rot_scene::{
    audio_mixer::AudioMixerSettings,
    audio_mixer::MASTER_BUS,
    audio_zone::{AudioReverbZone, ZoneShape},
    component_audio::{AudioSource, Rolloff, MAX_AUDIO_CLIPS, MAX_DOPPLER},
};

pub(in crate::scene_editor) fn source_fields(
    ui: &mut egui::Ui,
    id: &str,
    source: &mut AudioSource,
    references: &References<'_>,
    audition: &mut SoundAudition,
    allow_preview: bool,
    layers: &rot_scene::physics_settings::PhysicsSettings,
) -> Option<Reveal> {
    let (chosen, reveal, _) =
        ui_kit::property_row_with_label(ui, Text::AudioClip.plain(), |ui, label| {
            reference_field(
                ui,
                (Text::AudioClip.plain(), label),
                ReferenceKind::Sound,
                source.clip.as_deref(),
                references,
                false,
            )
        });
    if let Some(clip) = chosen {
        source.clip = clip;
        component_field::note(ui, Text::AudioClip);
    }
    let reveal = clips_field(ui, source, references).or(reveal);
    bus_field(ui, "source-bus", &mut source.bus, references.audio, true);
    values(ui, source);
    motion_fields(ui, source, layers);
    audition.controls(
        ui,
        Preview::Source {
            gain: f64::from(source.volume),
            pitch: source.pitch,
        },
        source.clip.as_deref(),
        references.assets,
        !allow_preview,
        Some(id),
    );
    reveal
}

/// The extra clips a play picks from: a row per clip with Remove Clip, then
/// Add Clip. An emptied row is removed.
fn clips_field(
    ui: &mut egui::Ui,
    source: &mut AudioSource,
    references: &References<'_>,
) -> Option<Reveal> {
    let mut reveal = None;
    let mut change: Option<(usize, Option<String>)> = None;
    for (index, clip) in source.clips.iter().enumerate() {
        let title = Text::AudioClipEntry
            .plain()
            .replace("{n}", &(index + 1).to_string());
        ui.push_id(("audio-clips", index), |ui| {
            ui_kit::property_row_with_label(ui, &title, |ui, label| {
                let remove = ui
                    .add(egui::Button::new("\u{00d7}").small())
                    .on_hover_text(Text::AudioRemoveClip.plain());
                remove.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        Text::AudioRemoveClip.plain(),
                    )
                });
                if remove.clicked() {
                    change = Some((index, None));
                }
                let (chosen, shown, _) = reference_field(
                    ui,
                    (&title, label),
                    ReferenceKind::Sound,
                    Some(clip.as_str()),
                    references,
                    false,
                );
                if let Some(chosen) = chosen {
                    change = Some((index, chosen));
                }
                reveal = reveal.take().or(shown);
            });
        });
    }
    match &change {
        Some((index, Some(clip))) => source.clips[*index].clone_from(clip),
        Some((index, None)) => {
            source.clips.remove(*index);
        }
        None => {}
    }
    // The Clips row adds: choosing or dropping a sound appends it.
    let room = source.clip.is_some() && source.clips.len() < MAX_AUDIO_CLIPS;
    let mut added = None;
    ui.push_id("audio-clips-add", |ui| {
        ui_kit::property_row_with_label(ui, Text::AudioClips.plain(), |ui, label| {
            let hint = if room {
                Text::AudioAddClipHint
            } else {
                Text::AudioAddClipNeedsClip
            };
            ui.add_enabled_ui(room, |ui| {
                let (chosen, _, _) = reference_field(
                    ui,
                    (Text::AudioAddClip.plain(), label),
                    ReferenceKind::Sound,
                    None,
                    references,
                    false,
                );
                added = chosen.flatten();
            })
            .response
            .on_hover_text(hint.plain());
        });
    });
    if let Some(clip) = added.filter(|clip| !source.clip_ids().any(|used| used == clip)) {
        source.clips.push(clip);
        change = Some((usize::MAX, None));
    }
    if change.is_some() {
        component_field::note(ui, Text::AudioClips);
    }
    reveal
}

pub(in crate::scene_editor) fn bus_name<'a>(audio: &'a AudioMixerSettings, id: &str) -> &'a str {
    audio
        .buses
        .iter()
        .find(|bus| bus.id == id)
        .map_or(Text::AudioMissingBus.plain(), |bus| bus.name.as_str())
}

fn bus_field(
    ui: &mut egui::Ui,
    salt: &str,
    current: &mut String,
    audio: &AudioMixerSettings,
    master: bool,
) {
    let label = Text::AudioBus;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(bus_name(audio, current))
            .show_ui(ui, |ui| {
                for bus in audio
                    .buses
                    .iter()
                    .filter(|bus| master || bus.id != MASTER_BUS)
                {
                    if ui.selectable_label(*current == bus.id, &bus.name).clicked() {
                        chosen = *current != bus.id;
                        current.clone_from(&bus.id);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id);
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, label);
        }
    });
}

pub(in crate::scene_editor) fn values(ui: &mut egui::Ui, source: &mut AudioSource) {
    for (label, value, speed, range) in [
        (Text::AudioVolume, &mut source.volume, 0.01, 0.0..=1.0),
        (Text::AudioPitch, &mut source.pitch, 0.01, 0.1..=3.0),
    ] {
        number(ui, label, value, speed, range);
    }
    for (label, hint, value) in [
        (
            Text::AudioPitchVariation,
            Text::AudioPitchVariationHint,
            &mut source.pitch_variation,
        ),
        (
            Text::AudioVolumeVariation,
            Text::AudioVolumeVariationHint,
            &mut source.volume_variation,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, value, label, 0.01, 0.0..=1.0)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    }
    for (label, value) in [
        (Text::AudioLoop, &mut source.looping),
        (Text::AudioPlayOnStart, &mut source.play_on_start),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
            if ui.checkbox(value, "").labelled_by(label_id).changed() {
                component_field::note(ui, label);
            }
        });
    }
    number(
        ui,
        Text::AudioSpatialBlend,
        &mut source.spatial_blend,
        0.01,
        0.0..=1.0,
    );
    number(
        ui,
        Text::AudioMinDistance,
        &mut source.min_distance,
        0.1,
        0.001..=source.max_distance,
    );
    number(
        ui,
        Text::AudioMaxDistance,
        &mut source.max_distance,
        0.1,
        source.min_distance..=1e6,
    );
    ui_kit::property_row_with_label(ui, Text::AudioRolloff.plain(), |ui, label_id| {
        let salt = "audio-rolloff";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(rolloff_label(source.rolloff).plain())
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for value in [Rolloff::Logarithmic, Rolloff::Linear] {
                    if ui
                        .selectable_value(&mut source.rolloff, value, rolloff_label(value).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id);
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, Text::AudioRolloff);
        }
    });
}

/// Doppler, how far motion shifts the pitch, and Occlusion, how much a
/// wall muffles it, with the layers whose colliders count as walls. Then
/// Sets Beat. On the edit card only; Play Values keep to the values a
/// script reads back.
fn motion_fields(
    ui: &mut egui::Ui,
    source: &mut AudioSource,
    layers: &rot_scene::physics_settings::PhysicsSettings,
) {
    for (label, hint, value, speed, max) in [
        (
            Text::AudioDoppler,
            Text::AudioDopplerHint,
            &mut source.doppler,
            0.05,
            MAX_DOPPLER,
        ),
        (
            Text::AudioOcclusion,
            Text::AudioOcclusionHint,
            &mut source.occlusion,
            0.01,
            1.0,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, value, label, speed, 0.0..=max)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    }
    blocking_layers(
        ui,
        &mut source.occlusion_layers,
        layers,
        Text::AudioBlockingLayersHint,
    );
    let label = Text::AudioSetsBeat;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let tick = ui
            .checkbox(&mut source.sets_beat, "")
            .labelled_by(label_id)
            .on_hover_text(Text::AudioSetsBeatHint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, label, tick.id);
        if tick.changed() {
            component_field::note(ui, label);
        }
    });
}

#[cfg(test)]
fn blocking_tick_id(layer: u8) -> egui::Id {
    egui::Id::unique("audio-blocking-tick").with(layer)
}

/// The id of a layer's Blocking Layers tick in the last frame, for tests.
#[cfg(test)]
pub(in crate::scene_editor) fn blocking_tick(ctx: &egui::Context, layer: u8) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(blocking_tick_id(layer)))
}

/// Blocking Layers: one tick for each named project layer, ticked while
/// its colliders muffle this source or hide a Can See target, as Culling
/// Layers are on a Camera.
pub(in crate::scene_editor) fn blocking_layers(
    ui: &mut egui::Ui,
    blocking: &mut u32,
    settings: &rot_scene::physics_settings::PhysicsSettings,
    hint: Text,
) {
    let before = *blocking;
    let text = Text::AudioBlockingLayers;
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        ui.vertical(|ui| {
            for layer in 0..rot_scene::physics_settings::LAYER_COUNT as u8 {
                let Some(name) = settings.name(layer) else {
                    continue;
                };
                let bit = 1u32 << layer;
                let mut blocks = *blocking & bit != 0;
                let tick = ui
                    .push_id(("audio-blocking", layer), |ui| {
                        ui.checkbox(&mut blocks, name)
                    })
                    .inner
                    .labelled_by(label)
                    .on_hover_text(hint.plain());
                #[cfg(test)]
                ui.data_mut(|data| data.insert_temp(blocking_tick_id(layer), tick.id));
                if tick.changed() {
                    *blocking ^= bit;
                }
            }
        });
    });
    if *blocking != before {
        component_field::note(ui, text);
    }
}

pub(in crate::scene_editor) fn rolloff_label(rolloff: Rolloff) -> Text {
    match rolloff {
        Rolloff::Logarithmic => Text::AudioLogarithmic,
        Rolloff::Linear => Text::AudioLinear,
    }
}

fn number(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(label.plain());
    });
}

/// An Audio Reverb Zone: its shape and size, the bus it sets, and how.
pub(in crate::scene_editor) fn zone_fields(
    ui: &mut egui::Ui,
    zone: &mut AudioReverbZone,
    audio: &AudioMixerSettings,
) {
    use crate::scene_editor::component_inspector::vector;
    ui_kit::property_row_with_label(ui, Text::ComponentColliderShape.plain(), |ui, label_id| {
        let salt = "reverb-zone-shape";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let name = |shape| match shape {
            ZoneShape::Box => Text::ComponentBox,
            ZoneShape::Sphere => Text::ComponentSphere,
        };
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(name(zone.shape).plain())
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for shape in [ZoneShape::Box, ZoneShape::Sphere] {
                    if ui
                        .selectable_value(&mut zone.shape, shape, name(shape).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id);
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, Text::ComponentColliderShape);
        }
    });
    match zone.shape {
        ZoneShape::Box => {
            vector(
                ui,
                Text::ComponentSize,
                &mut zone.size,
                0.05,
                0.01..=AudioReverbZone::MAX_SIZE,
            );
        }
        ZoneShape::Sphere => number(
            ui,
            Text::ComponentRadius,
            &mut zone.radius,
            0.05,
            0.01..=AudioReverbZone::MAX_SIZE,
        ),
    }
    bus_field(ui, "reverb-zone-bus", &mut zone.bus, audio, false);
    for (label, hint, value, speed, range) in [
        (
            Text::AudioReverb,
            Text::AudioZoneReverbHint,
            &mut zone.reverb,
            0.01,
            0.0..=1.0,
        ),
        (
            Text::ReflectionProbeBlend,
            Text::AudioZoneBlendHint,
            &mut zone.blend_distance,
            0.05,
            0.0..=AudioReverbZone::MAX_BLEND,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, value, label, speed, range)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    }
    ui_kit::property_row_with_label(ui, Text::CameraPriority.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut zone.priority,
            Text::CameraPriority,
            1.0,
            AudioReverbZone::PRIORITY,
        )
        .labelled_by(id)
        .on_hover_text(Text::AudioZonePriorityHint.plain());
    });
}
