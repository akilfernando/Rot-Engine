//! Freeze Position and Freeze Rotation rows for a multi-selection of bodies.
use super::{egui, ui_kit, Field, Text};

#[derive(Clone)]
pub(super) struct Locks {
    translation: [Field<bool>; 3],
    pub(super) rotation: [Field<bool>; 3],
}

impl Locks {
    pub(super) fn new(translation: [bool; 3], rotation: [bool; 3]) -> Self {
        Self {
            translation: translation.map(Field::new),
            rotation: rotation.map(Field::new),
        }
    }

    pub(super) fn observe(&mut self, translation: [bool; 3], rotation: [bool; 3]) {
        for (field, value) in self.translation.iter_mut().zip(&translation) {
            field.observe(value);
        }
        for (field, value) in self.rotation.iter_mut().zip(&rotation) {
            field.observe(value);
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.translation
            .iter()
            .chain(&self.rotation)
            .any(|field| field.edit.is_some())
    }

    pub(super) fn write(&self, translation: &mut [bool; 3], rotation: &mut [bool; 3]) {
        for (field, value) in self.translation.iter().zip(translation) {
            field.write(value);
        }
        for (field, value) in self.rotation.iter().zip(rotation) {
            field.write(value);
        }
    }

    pub(super) fn constrain_to_2d(&mut self) {
        self.translation[2].set(true);
        self.rotation[0].set(true);
        self.rotation[1].set(true);
    }

    /// Both rows and the Constrain to 2D button; true when something changed.
    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        for (label, fields) in [
            (Text::ComponentFreezePosition, &mut self.translation),
            (Text::ComponentFreezeRotation, &mut self.rotation),
        ] {
            ui_kit::property_row(ui, label.plain(), |ui| {
                ui.horizontal(|ui| {
                    for (axis, field) in fields.iter_mut().enumerate() {
                        let axis_label = [
                            Text::ComponentAxisX,
                            Text::ComponentAxisY,
                            Text::ComponentAxisZ,
                        ][axis]
                            .plain();
                        changed |= field.checkbox(ui, axis_label).changed();
                    }
                });
            });
        }
        if ui.button(Text::ComponentConstrainTo2d.plain()).clicked() {
            self.constrain_to_2d();
            changed = true;
        }
        changed
    }
}
