//! What several Light 2Ds share: everything but their Sorting Layers.
use super::{component_field, egui, ui_kit, Field, Number, SceneError, Text, TransformEdit};
use crate::scene_editor::component_workspace::component_light_2d::KINDS;
use rot_scene::light_2d::{Light2d, Light2dKind};
use std::ops::RangeInclusive;

#[derive(Clone)]
pub(super) struct Fields {
    kind: Field<Light2dKind>,
    color: Field<[f32; 3]>,
    pub(super) intensity: Number,
    inner_radius: Number,
    outer_radius: Number,
    angle: Number,
    min_order: Number,
    max_order: Number,
}

impl Fields {
    pub(super) fn new(light: &Light2d) -> Self {
        let number = |value: f32, range: RangeInclusive<f32>| Number::new(value).within(range);
        Self {
            kind: Field::new(light.kind),
            color: Field::new(light.color),
            intensity: number(light.intensity, Light2d::INTENSITY),
            inner_radius: number(light.inner_radius, 0.0..=Light2d::MAX_RADIUS),
            outer_radius: number(light.outer_radius, Light2d::OUTER_RADIUS),
            angle: number(light.angle, Light2d::ANGLE),
            min_order: Number::new_whole(light.min_order, Light2d::ORDER),
            max_order: Number::new_whole(light.max_order, Light2d::ORDER),
        }
    }

    pub(super) fn observe(&mut self, light: &Light2d) {
        self.kind.observe(&light.kind);
        self.color.observe(&light.color);
        self.intensity.observe(light.intensity);
        self.inner_radius.observe(light.inner_radius);
        self.outer_radius.observe(light.outer_radius);
        self.angle.observe(light.angle);
        self.min_order.observe_f64(f64::from(light.min_order));
        self.max_order.observe_f64(f64::from(light.max_order));
    }

    pub(super) fn dirty(&self) -> bool {
        self.kind.edit.is_some()
            || self.color.edit.is_some()
            || [
                &self.intensity,
                &self.inner_radius,
                &self.outer_radius,
                &self.angle,
                &self.min_order,
                &self.max_order,
            ]
            .into_iter()
            .any(Number::dirty)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        self.kind.combo_hint(
            ui,
            Text::Light2dKind,
            Text::Light2dKindHint,
            |kind| {
                let name = KINDS.iter().find(|(known, _)| known == kind);
                name.map_or("", |(_, name)| name.plain()).to_owned()
            },
            KINDS.map(|(kind, _)| kind),
        );
        ui_kit::property_row_with_label(ui, Text::UiColor.plain(), |ui, row| {
            let mut color = self.color.current().copied().unwrap_or([1.0; 3]);
            let picker = ui
                .color_edit_button_rgb(&mut color)
                .labelled_by(row)
                .on_hover_text(Text::Light2dColorHint.plain());
            if picker.changed() {
                self.color.set(color.map(|channel| channel.clamp(0.0, 1.0)));
                component_field::note(ui, Text::UiColor);
            }
        });
        let mut edit = TransformEdit::default();
        for (number, label, hint, step) in [
            (
                &mut self.intensity,
                Text::Intensity,
                Text::Light2dIntensityHint,
                0.02,
            ),
            (
                &mut self.inner_radius,
                Text::Light2dInnerRadius,
                Text::Light2dInnerRadiusHint,
                0.02,
            ),
            (
                &mut self.outer_radius,
                Text::Light2dOuterRadius,
                Text::Light2dOuterRadiusHint,
                0.02,
            ),
            (
                &mut self.angle,
                Text::Light2dAngle,
                Text::Light2dAngleHint,
                0.5,
            ),
            (
                &mut self.min_order,
                Text::Light2dMinOrder,
                Text::Light2dOrderHint,
                0.05,
            ),
            (
                &mut self.max_order,
                Text::Light2dMaxOrder,
                Text::Light2dOrderHint,
                0.05,
            ),
        ] {
            edit.merge(number.row(ui, label, hint, step));
        }
        ui.weak(Text::Light2dLayersOneAtATime.plain());
        edit
    }

    pub(super) fn write(&self, light: &mut Light2d) -> Result<(), SceneError> {
        self.kind.write(&mut light.kind);
        self.color.write(&mut light.color);
        light.intensity = self.intensity.write(light.intensity, Text::Intensity)?;
        light.inner_radius = self
            .inner_radius
            .write(light.inner_radius, Text::Light2dInnerRadius)?;
        light.outer_radius = self
            .outer_radius
            .write(light.outer_radius, Text::Light2dOuterRadius)?;
        light.angle = self.angle.write(light.angle, Text::Light2dAngle)?;
        light.min_order = self
            .min_order
            .write_whole(light.min_order, Text::Light2dMinOrder.plain())?;
        light.max_order = self
            .max_order
            .write_whole(light.max_order, Text::Light2dMaxOrder.plain())?;
        Ok(())
    }
}
