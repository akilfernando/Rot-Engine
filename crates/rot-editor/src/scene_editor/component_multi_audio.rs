use super::{egui, ui_kit, Field, Number, SceneError, Text};
use crate::scene_editor::component_workspace::component_audio::{bus_name, rolloff_label};
use rot_scene::{
    audio_mixer::AudioMixerSettings,
    component_audio::{AudioSource, Rolloff},
};

pub(super) struct Fields {
    bus: Field<String>,
    volume: Number,
    pitch: Number,
    looping: Field<bool>,
    play_on_start: Field<bool>,
    blend: Number,
    min_distance: Number,
    max_distance: Number,
    rolloff: Field<Rolloff>,
}

impl Fields {
    pub(super) fn new(source: &AudioSource) -> Self {
        Self {
            bus: Field::new(source.bus.clone()),
            volume: Number::new(source.volume).within(0.0..=1.0),
            pitch: Number::new(source.pitch).within(0.1..=3.0),
            looping: Field::new(source.looping),
            play_on_start: Field::new(source.play_on_start),
            blend: Number::new(source.spatial_blend).within(0.0..=1.0),
            // Each source's minimum stays below its maximum; the scene checks that.
            min_distance: Number::new(source.min_distance).within(0.001..=1e6),
            max_distance: Number::new(source.max_distance).within(0.001..=1e6),
            rolloff: Field::new(source.rolloff),
        }
    }

    pub(super) fn observe(&mut self, source: &AudioSource) {
        self.bus.observe(&source.bus);
        self.volume.observe(source.volume);
        self.pitch.observe(source.pitch);
        self.looping.observe(&source.looping);
        self.play_on_start.observe(&source.play_on_start);
        self.blend.observe(source.spatial_blend);
        self.min_distance.observe(source.min_distance);
        self.max_distance.observe(source.max_distance);
        self.rolloff.observe(&source.rolloff);
    }

    pub(super) fn dirty(&self) -> bool {
        self.bus.edit.is_some()
            || self.volume.dirty()
            || self.pitch.dirty()
            || self.looping.edit.is_some()
            || self.play_on_start.edit.is_some()
            || self.blend.dirty()
            || self.min_distance.dirty()
            || self.max_distance.dirty()
            || self.rolloff.edit.is_some()
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, audio: &AudioMixerSettings) -> bool {
        self.bus.combo(
            ui,
            Text::AudioBus,
            |id| bus_name(audio, id).to_owned(),
            audio.buses.iter().map(|bus| bus.id.clone()),
        );
        let mut edit = false;
        for (value, label) in [
            (&mut self.volume, Text::AudioVolume),
            (&mut self.pitch, Text::AudioPitch),
        ] {
            edit |= ui_kit::property_row(ui, label.plain(), |ui| {
                value.show(ui, label, ui.available_width())
            });
        }
        self.looping.checkbox(ui, Text::AudioLoop.plain());
        self.play_on_start
            .checkbox(ui, Text::AudioPlayOnStart.plain());
        for (value, label) in [
            (&mut self.blend, Text::AudioSpatialBlend),
            (&mut self.min_distance, Text::AudioMinDistance),
            (&mut self.max_distance, Text::AudioMaxDistance),
        ] {
            edit |= ui_kit::property_row(ui, label.plain(), |ui| {
                value.show(ui, label, ui.available_width())
            });
        }
        self.rolloff.combo(
            ui,
            Text::AudioRolloff,
            |value| rolloff_label(*value).plain().to_owned(),
            [Rolloff::Logarithmic, Rolloff::Linear],
        );
        edit
    }

    pub(super) fn write(&self, source: &mut AudioSource) -> Result<(), SceneError> {
        self.bus.write(&mut source.bus);
        source.volume = self.volume.write(source.volume, Text::AudioVolume)?;
        source.pitch = self.pitch.write(source.pitch, Text::AudioPitch)?;
        self.looping.write(&mut source.looping);
        self.play_on_start.write(&mut source.play_on_start);
        source.spatial_blend = self
            .blend
            .write(source.spatial_blend, Text::AudioSpatialBlend)?;
        source.min_distance = self
            .min_distance
            .write(source.min_distance, Text::AudioMinDistance)?;
        source.max_distance = self
            .max_distance
            .write(source.max_distance, Text::AudioMaxDistance)?;
        self.rolloff.write(&mut source.rolloff);
        Ok(())
    }
}
