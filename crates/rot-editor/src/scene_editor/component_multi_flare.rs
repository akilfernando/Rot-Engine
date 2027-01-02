//! What several Lens Flares share: everything but their elements.
use super::{component_field, egui, ui_kit, Field, Number, SceneError, Text, TransformEdit};
use rot_scene::lens_flare::LensFlare;
use std::ops::RangeInclusive;

#[derive(Clone)]
pub(super) struct Fields {
    pub(super) intensity: Number,
    color: Field<[f32; 3]>,
    size: Number,
    source_radius: Number,
}

impl Fields {
    pub(super) fn new(flare: &LensFlare) -> Self {
        let number = |value: f32, range: RangeInclusive<f32>| Number::new(value).within(range);
        Self {
            intensity: number(flare.intensity, LensFlare::INTENSITY),
            color: Field::new(flare.color),
            size: number(flare.size, LensFlare::SIZE),
            source_radius: number(flare.source_radius, LensFlare::SOURCE_RADIUS),
        }
    }

    pub(super) fn observe(&mut self, flare: &LensFlare) {
        self.intensity.observe(flare.intensity);
        self.color.observe(&flare.color);
        self.size.observe(flare.size);
        self.source_radius.observe(flare.source_radius);
    }

    pub(super) fn dirty(&self) -> bool {
        self.color.edit.is_some()
            || [&self.intensity, &self.size, &self.source_radius]
                .into_iter()
                .any(Number::dirty)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        let mut edit = self
            .intensity
            .row(ui, Text::Intensity, Text::FlareIntensityHint, 0.02);
        ui_kit::property_row_with_label(ui, Text::UiColor.plain(), |ui, row| {
            let mut color = self.color.current().copied().unwrap_or([1.0; 3]);
            let picker = ui
                .color_edit_button_rgb(&mut color)
                .labelled_by(row)
                .on_hover_text(Text::FlareColorHint.plain());
            if picker.changed() {
                self.color.set(color.map(|channel| channel.clamp(0.0, 1.0)));
                component_field::note(ui, Text::UiColor);
            }
        });
        edit.merge(
            self.size
                .row(ui, Text::ComponentSize, Text::FlareSizeHint, 0.01),
        );
        edit.merge(self.source_radius.row(
            ui,
            Text::FlareSourceRadius,
            Text::FlareSourceRadiusHint,
            0.01,
        ));
        ui.weak(Text::FlareElementsOneAtATime.plain());
        edit
    }

    pub(super) fn write(&self, flare: &mut LensFlare) -> Result<(), SceneError> {
        flare.intensity = self.intensity.write(flare.intensity, Text::Intensity)?;
        self.color.write(&mut flare.color);
        flare.size = self.size.write(flare.size, Text::ComponentSize)?;
        flare.source_radius = self
            .source_radius
            .write(flare.source_radius, Text::FlareSourceRadius)?;
        Ok(())
    }
}
