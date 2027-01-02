use super::{component_field, egui, ui_kit, Field, Number, SceneError, Text, TransformEdit};
use rot_scene::{AreaShape, LightKind, AREA_RADIUS, AREA_SIZE};

#[derive(Clone)]
struct Cone {
    inner: Number,
    outer: Number,
}

/// The sizes the selected Area Lights share: a rectangle's, a disc's, or
/// neither when the shapes differ.
#[derive(Clone)]
struct Area {
    rectangle: Option<[Number; 2]>,
    disc: Option<Number>,
    two_sided: Field<bool>,
}

impl Area {
    fn new(shape: &AreaShape, two_sided: bool) -> Self {
        let size = |value: f32, (low, high): (f32, f32)| Number::new(value).within(low..=high);
        let (rectangle, disc) = match *shape {
            AreaShape::Rectangle { width, height } => (
                Some([size(width, AREA_SIZE), size(height, AREA_SIZE)]),
                None,
            ),
            AreaShape::Disc { radius } => (None, Some(size(radius, AREA_RADIUS))),
        };
        Self {
            rectangle,
            disc,
            two_sided: Field::new(two_sided),
        }
    }

    fn observe(&mut self, shape: &AreaShape, two_sided: bool) {
        self.two_sided.observe(&two_sided);
        match *shape {
            AreaShape::Rectangle { width, height } => {
                self.disc = None;
                if let Some([wide, high]) = &mut self.rectangle {
                    wide.observe(width);
                    high.observe(height);
                }
            }
            AreaShape::Disc { radius } => {
                self.rectangle = None;
                if let Some(disc) = &mut self.disc {
                    disc.observe(radius);
                }
            }
        }
    }

    fn dirty(&self) -> bool {
        self.two_sided.edit.is_some()
            || self.disc.as_ref().is_some_and(Number::dirty)
            || self.rectangle.iter().flatten().any(Number::dirty)
    }

    fn show(&mut self, ui: &mut egui::Ui, edit: &mut TransformEdit) {
        let mut size = |ui: &mut egui::Ui, label: Text, value: &mut Number| {
            number(ui, edit, label, value, Text::AreaSizeTip, 0.01);
        };
        if let Some([width, height]) = &mut self.rectangle {
            size(ui, Text::UiWidth, width);
            size(ui, Text::UiHeight, height);
        }
        if let Some(radius) = &mut self.disc {
            size(ui, Text::ComponentRadius, radius);
        }
        let sides = self
            .two_sided
            .checkbox(ui, Text::AreaTwoSided.plain())
            .on_hover_text(Text::AreaTwoSidedTip.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::AreaTwoSided, sides.id);
        if sides.changed() {
            component_field::note(ui, Text::AreaTwoSided);
        }
    }

    fn write(&self, shape: &mut AreaShape, two_sided: &mut bool) -> Result<(), SceneError> {
        self.two_sided.write(two_sided);
        match shape {
            AreaShape::Rectangle { width, height } => {
                if let Some([wide, high]) = &self.rectangle {
                    *width = wide.write(*width, Text::UiWidth)?;
                    *height = high.write(*height, Text::UiHeight)?;
                }
            }
            AreaShape::Disc { radius } => {
                if let Some(disc) = &self.disc {
                    *radius = disc.write(*radius, Text::ComponentRadius)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Fields {
    color: Field<[f32; 3]>,
    intensity: Number,
    range: Number,
    cone: Option<Cone>,
    area: Option<Area>,
    shadows: Field<bool>,
    depth_bias: Number,
    normal_offset: Number,
}

impl Fields {
    pub(super) fn new(color: [f32; 3], intensity: f32, kind: &LightKind) -> Option<Self> {
        let area = match kind {
            LightKind::Area {
                shape, two_sided, ..
            } => Some(Area::new(shape, *two_sided)),
            _ => None,
        };
        let (range, shadow, cone) = match kind {
            LightKind::Point { range, shadow } | LightKind::Area { range, shadow, .. } => {
                (range, shadow, None)
            }
            LightKind::Spot {
                range,
                inner_degrees,
                outer_degrees,
                shadow,
            } => (
                range,
                shadow,
                Some(Cone {
                    inner: Number::new(*inner_degrees).within(0.0..=90.0),
                    outer: Number::new(*outer_degrees).within(0.0..=90.0),
                }),
            ),
            LightKind::Directional { .. } => return None,
        };
        Some(Self {
            color: Field::new(color),
            intensity: Number::new(intensity).within(0.0..=16.0),
            range: Number::new(*range).within(0.1..=10_000.0),
            cone,
            area,
            shadows: Field::new(shadow.enabled),
            depth_bias: Number::new(shadow.depth_bias_texels).within(0.0..=4.0),
            normal_offset: Number::new(shadow.normal_bias_texels).within(0.0..=4.0),
        })
    }

    pub(super) fn observe(&mut self, color: [f32; 3], intensity: f32, kind: &LightKind) {
        let (range, shadow) = match kind {
            LightKind::Point { range, shadow } => (range, shadow),
            LightKind::Area {
                shape,
                range,
                two_sided,
                shadow,
            } => {
                if let Some(area) = &mut self.area {
                    area.observe(shape, *two_sided);
                }
                (range, shadow)
            }
            LightKind::Spot {
                range,
                inner_degrees,
                outer_degrees,
                shadow,
            } => {
                if let Some(cone) = &mut self.cone {
                    cone.inner.observe(*inner_degrees);
                    cone.outer.observe(*outer_degrees);
                }
                (range, shadow)
            }
            LightKind::Directional { .. } => return,
        };
        self.color.observe(&color);
        self.intensity.observe(intensity);
        self.range.observe(*range);
        self.shadows.observe(&shadow.enabled);
        self.depth_bias.observe(shadow.depth_bias_texels);
        self.normal_offset.observe(shadow.normal_bias_texels);
    }

    pub(super) fn dirty(&self) -> bool {
        self.color.edit.is_some()
            || self.intensity.dirty()
            || self.range.dirty()
            || self
                .cone
                .as_ref()
                .is_some_and(|cone| cone.inner.dirty() || cone.outer.dirty())
            || self.area.as_ref().is_some_and(Area::dirty)
            || self.shadows.edit.is_some()
            || self.depth_bias.dirty()
            || self.normal_offset.dirty()
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        let mut edit = TransformEdit::default();
        ui_kit::property_row_with_label(ui, Text::Color.plain(), |ui, label| {
            let mut color = self.color.current().copied().unwrap_or([1.0; 3]);
            let picker = ui
                .color_edit_button_rgb(&mut color)
                .labelled_by(label)
                .on_hover_text(Text::Color.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::Color, picker.id);
            if picker.changed() {
                self.color.set(color);
                component_field::note(ui, Text::Color);
            }
            if self.color.current().is_none() {
                ui.label(Text::ComponentMixed.plain());
            }
        });
        let (label, hint) = (Text::Intensity, Text::DiffuseIntensity0To16);
        number(ui, &mut edit, label, &mut self.intensity, hint, 0.01);
        if let Some(area) = &mut self.area {
            area.show(ui, &mut edit);
        }
        let hint = Text::LightingUiSmoothInfluenceDistanceFrom;
        number(ui, &mut edit, Text::Range, &mut self.range, hint, 0.1);
        if let Some(Cone { inner, outer }) = &mut self.cone {
            for (label, angle) in [(Text::SpotInnerAngle, inner), (Text::SpotOuterAngle, outer)] {
                number(ui, &mut edit, label, angle, Text::SpotConeHint, 0.25);
            }
        }
        let shadows = self
            .shadows
            .checkbox(ui, Text::Shadows.plain())
            .on_hover_text(Text::LightingUiLocalLightCastsShadows.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::Shadows, shadows.id);
        if shadows.changed() {
            component_field::note(ui, Text::Shadows);
        }
        let advanced = egui::CollapsingHeader::new(Text::ComponentAdvancedShadows.plain())
            .id_salt("local_advanced_shadows")
            .show(ui, |ui| {
                for (label, value) in [
                    (Text::ComponentShadowDepthBias, &mut self.depth_bias),
                    (Text::ComponentShadowNormalOffset, &mut self.normal_offset),
                ] {
                    number(
                        ui,
                        &mut edit,
                        label,
                        value,
                        Text::ComponentShadowTexels,
                        0.01,
                    );
                }
            });
        #[cfg(test)]
        component_field::remember_test_field(
            ui,
            Text::ComponentAdvancedShadows,
            advanced.header_response.id,
        );
        let _ = advanced;
        edit
    }

    pub(super) fn write(
        &self,
        color: &mut [f32; 3],
        intensity: &mut f32,
        kind: &mut LightKind,
    ) -> Result<(), SceneError> {
        let (range, shadow) = match kind {
            LightKind::Point { range, shadow } => (range, shadow),
            LightKind::Area {
                shape,
                range,
                two_sided,
                shadow,
            } => {
                if let Some(area) = &self.area {
                    area.write(shape, two_sided)?;
                }
                (range, shadow)
            }
            LightKind::Spot {
                range,
                inner_degrees,
                outer_degrees,
                shadow,
            } => {
                if let Some(cone) = &self.cone {
                    *inner_degrees = cone.inner.write(*inner_degrees, Text::SpotInnerAngle)?;
                    *outer_degrees = cone.outer.write(*outer_degrees, Text::SpotOuterAngle)?;
                }
                (range, shadow)
            }
            LightKind::Directional { .. } => return Ok(()),
        };
        self.color.write(color);
        *intensity = self.intensity.write(*intensity, Text::Intensity)?;
        *range = self.range.write(*range, Text::Range)?;
        self.shadows.write(&mut shadow.enabled);
        shadow.depth_bias_texels = self
            .depth_bias
            .write(shadow.depth_bias_texels, Text::ComponentShadowDepthBias)?;
        shadow.normal_bias_texels = self
            .normal_offset
            .write(shadow.normal_bias_texels, Text::ComponentShadowNormalOffset)?;
        Ok(())
    }
}

/// A row whose label scrubs the value.
fn number(
    ui: &mut egui::Ui,
    edit: &mut TransformEdit,
    label: Text,
    value: &mut Number,
    hint: Text,
    step: f64,
) {
    edit.merge(value.row(ui, label, hint, step));
}
