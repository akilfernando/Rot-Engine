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
    component_audio::{AudioSource, Rolloff},
};

pub(in crate::scene_editor) fn source_fields(
    ui: &mut egui::Ui,
    id: &str,
    source: &mut AudioSource,
    references: &References<'_>,
    audition: &mut SoundAudition,
    allow_preview: bool,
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
    bus_field(ui, &mut source.bus, references.audio);
    values(ui, source);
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

pub(in crate::scene_editor) fn bus_name<'a>(audio: &'a AudioMixerSettings, id: &str) -> &'a str {
    audio
        .buses
        .iter()
        .find(|bus| bus.id == id)
        .map_or(Text::AudioMissingBus.plain(), |bus| bus.name.as_str())
}

fn bus_field(ui: &mut egui::Ui, current: &mut String, audio: &AudioMixerSettings) {
    let label = Text::AudioBus;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let salt = "source-bus";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(bus_name(audio, current))
            .show_ui(ui, |ui| {
                for bus in &audio.buses {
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
