//! A Script's declared properties across objects that run the same script.
//! Each object shows its own value, or the script's default where it has
//! none; an edit is written to every object as one object's edit is.
use super::super::component_workspace::component_declared_properties::{
    shared_reference_field, Metadata, ReferenceKind, References,
};
use super::{component_field, Number, SceneError, Text, TransformEdit};
use crate::ui_kit;
use eframe::egui;
use rot_behavior::{fitted_property, PropertyHint, ScriptProperties};
use rot_scene::component_scene::ScriptSourceKind;
use rot_scene::{BehaviorBinding, PropertyValue};
use std::collections::BTreeMap;

/// What the script declares for one property, kept with its edit so the
/// edit can be written without the script at hand.
#[derive(Clone, PartialEq)]
struct Declared {
    default: PropertyValue,
    hint: Option<PropertyHint>,
}

impl Declared {
    /// The value an object's script reads: its saved value, or the default.
    fn value(&self, saved: &BTreeMap<String, PropertyValue>, name: &str) -> PropertyValue {
        fitted_property(saved.get(name), &self.default, self.hint.as_ref())
            .map_or_else(|| self.default.clone(), std::borrow::Cow::into_owned)
    }

    /// Store `value` as one object's edit does: a default is not saved.
    fn store(&self, saved: &mut BTreeMap<String, PropertyValue>, name: &str, value: PropertyValue) {
        if value == self.default {
            saved.remove(name);
        } else {
            saved.insert(name.to_owned(), value);
        }
    }
}

#[derive(Clone)]
enum Edit {
    /// A number, or the three axes of a vector, as typed or scrubbed.
    Numbers(Vec<Number>),
    /// A whole value chosen for every object.
    Value(PropertyValue),
}

#[derive(Clone)]
pub(super) struct Fields {
    /// The script asset while every selected Script runs the same file.
    pub(super) source: Option<String>,
    /// Each selected object's saved values.
    saved: Vec<BTreeMap<String, PropertyValue>>,
    edits: BTreeMap<String, (Declared, Edit)>,
}

impl Fields {
    pub(super) fn new(binding: &BehaviorBinding, kind: Option<ScriptSourceKind>) -> Self {
        Self {
            source: (kind == Some(ScriptSourceKind::Asset)).then(|| binding.source_id.clone()),
            saved: vec![binding.properties.clone()],
            edits: BTreeMap::new(),
        }
    }

    pub(super) fn observe(&mut self, binding: &BehaviorBinding, kind: Option<ScriptSourceKind>) {
        if kind != Some(ScriptSourceKind::Asset)
            || self.source.as_deref() != Some(binding.source_id.as_str())
        {
            self.source = None;
        }
        self.saved.push(binding.properties.clone());
    }

    pub(super) fn dirty(&self) -> bool {
        self.edits.values().any(|(_, edit)| match edit {
            Edit::Numbers(numbers) => numbers.iter().any(Number::dirty),
            Edit::Value(_) => true,
        })
    }

    /// The value every object shows, or `None` when they differ.
    fn common(&self, declared: &Declared, name: &str) -> Option<PropertyValue> {
        let mut values = self.saved.iter().map(|saved| declared.value(saved, name));
        let first = values.next()?;
        values.all(|value| value == first).then_some(first)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        scripts: &BTreeMap<String, Metadata>,
        references: Option<&References<'_>>,
    ) -> TransformEdit {
        let mut edit = TransformEdit::default();
        let Some(source) = &self.source else {
            return edit;
        };
        let Some(Ok(Some(declared))) = scripts.get(source).map(|metadata| metadata.as_ref()) else {
            return edit;
        };
        for (field, row) in declared.rows() {
            // A row shows only where its condition holds on every object.
            if row.is_some_and(|row| !self.saved.iter().all(|saved| declared.shown(row, saved))) {
                continue;
            }
            let tip = row.and_then(|row| row.tip.as_deref());
            let name = declared.fields[field].0.clone();
            ui.push_id(("shared-property", &name), |ui| {
                ui.add_enabled_ui(!declared.read_only(field), |ui| {
                    ui_kit::with_row_tip(ui, tip, |ui| {
                        edit.merge(self.field(ui, declared, &name, tip, references));
                    });
                });
            });
        }
        edit
    }

    fn field(
        &mut self,
        ui: &mut egui::Ui,
        script: &ScriptProperties,
        name: &str,
        tip: Option<&str>,
        references: Option<&References<'_>>,
    ) -> TransformEdit {
        let mut edit = TransformEdit::default();
        let Some((_, default)) = script.fields.iter().find(|(field, _)| field == name) else {
            return edit;
        };
        let declared = Declared {
            default: default.clone(),
            hint: script.hint(name).cloned(),
        };
        // The script changed since the edit began: start again.
        if self
            .edits
            .get(name)
            .is_some_and(|(kept, _)| *kept != declared)
        {
            self.edits.remove(name);
        }
        let tip = tip.unwrap_or(name);
        match (&declared.default, &declared.hint) {
            (PropertyValue::Number(_), hint) => {
                let numbers = self.numbers(name, &declared, |value| match value {
                    PropertyValue::Number(number) => vec![*number],
                    _ => Vec::new(),
                });
                let number = &mut numbers[0];
                if let Some(PropertyHint::Range { min, max }) = hint {
                    number.range = Some(*min..=*max);
                }
                ui_kit::property_row_scrub(ui, name, tip, 0.1, |ui, caption, scrub| {
                    number.scrub(scrub.delta, None);
                    edit.dragging = scrub.dragging;
                    edit.released = scrub.released;
                    let (submit, response) = number.show_named(
                        ui,
                        name,
                        Text::ScriptPropertyValue,
                        ui.available_width(),
                    );
                    response.labelled_by(caption).on_hover_text(tip);
                    edit.submit = submit;
                });
                if edit.released {
                    component_field::note(ui, Text::ScriptPropertyValue);
                }
            }
            (PropertyValue::Vec3(_), _) => {
                let numbers = self.numbers(name, &declared, |value| match value {
                    PropertyValue::Vec3(axes) => axes.to_vec(),
                    _ => Vec::new(),
                });
                ui_kit::vector_row(ui, name, |ui, axis, width| {
                    let letter = ["X", "Y", "Z"][axis];
                    let scrub = ui_kit::scrub_label(ui, letter, ui_kit::colors(ui).axis[axis], 0.1);
                    numbers[axis].scrub(scrub.delta, None);
                    edit.dragging |= scrub.dragging;
                    edit.released |= scrub.released;
                    let (submit, response) = numbers[axis].show_named(
                        ui,
                        &format!("{name} {letter}"),
                        Text::ScriptPropertyValue,
                        width,
                    );
                    response.on_hover_text(tip);
                    edit.submit |= submit;
                });
                if edit.released {
                    component_field::note(ui, Text::ScriptPropertyValue);
                }
            }
            (PropertyValue::Bool(_), _) => {
                let current = self
                    .current(name, || self.common(&declared, name))
                    .and_then(|value| match value {
                        PropertyValue::Bool(value) => Some(value),
                        _ => None,
                    });
                ui_kit::property_row_with_label(ui, name, |ui, label| {
                    let mut checked = current.unwrap_or(false);
                    let response = ui
                        .add(egui::Checkbox::new(&mut checked, "").indeterminate(current.is_none()))
                        .labelled_by(label)
                        .on_hover_text(tip);
                    if response.changed() {
                        self.choose(name, declared, PropertyValue::Bool(checked));
                        component_field::note(ui, Text::ScriptPropertyValue);
                    }
                });
            }
            (PropertyValue::Text(_), Some(PropertyHint::Options(options))) => {
                let current = self
                    .current(name, || self.common(&declared, name))
                    .and_then(|value| match value {
                        PropertyValue::Text(value) => Some(value),
                        _ => None,
                    });
                let mut chosen = None;
                ui_kit::property_row_with_label(ui, name, |ui, label| {
                    let shown = current
                        .clone()
                        .unwrap_or_else(|| Text::ComponentMixed.plain().to_owned());
                    egui::ComboBox::from_id_salt("shared-choice")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(&shown)
                        .show_ui(ui, |ui| {
                            for option in options {
                                if ui
                                    .selectable_label(current.as_ref() == Some(option), option)
                                    .clicked()
                                {
                                    chosen = Some(option.clone());
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .labelled_by(label)
                        .on_hover_text(tip);
                });
                if let Some(option) = chosen.filter(|option| current.as_ref() != Some(option)) {
                    self.choose(name, declared, PropertyValue::Text(option));
                    component_field::note(ui, Text::ScriptPropertyValue);
                }
            }
            (PropertyValue::Text(_), _) => {
                let current = self
                    .current(name, || self.common(&declared, name))
                    .and_then(|value| match value {
                        PropertyValue::Text(value) => Some(value),
                        _ => None,
                    });
                let mut text = current.clone().unwrap_or_default();
                let changed = ui_kit::property_row_with_label(ui, name, |ui, label| {
                    let width = ui.available_width();
                    let response = component_field::text(ui, &mut text, |field| {
                        field
                            .char_limit(rot_scene::MAX_PROPERTY_TEXT_BYTES)
                            .desired_width(width)
                            .hint_text(if current.is_none() {
                                Text::ComponentMixed.plain()
                            } else {
                                ""
                            })
                    })
                    .labelled_by(label)
                    .on_hover_text(tip);
                    response.changed()
                });
                if changed && current.as_ref() != Some(&text) {
                    self.choose(name, declared, PropertyValue::Text(text));
                    component_field::note(ui, Text::ScriptPropertyValue);
                    edit.submit = true;
                }
            }
            (value, _) if ReferenceKind::from_value(value).is_some() => {
                let Some(references) = references else {
                    return edit;
                };
                let current = self.current(name, || self.common(&declared, name));
                let kind = ReferenceKind::from_value(value).map(|(kind, _)| kind);
                let shown = current
                    .as_ref()
                    .map(|value| ReferenceKind::from_value(value).and_then(|(_, id)| id));
                let chosen = ui_kit::property_row_with_label(ui, name, |ui, label| {
                    shared_reference_field(ui, (name, label), kind?, shown, references)
                });
                if let (Some(id), Some(kind)) = (chosen, kind) {
                    // A sound keeps each object's own gain and playback.
                    let value = kind.value(id, current.as_ref());
                    self.choose(name, declared, value);
                    component_field::note(ui, Text::ScriptPropertyValue);
                }
            }
            (PropertyValue::SensorRef(_), _) => {}
            // Lists, curves and groups.
            _ => {
                ui_kit::property_row(ui, name, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new(Text::ScriptEditOneAtATime.plain()).weak(),
                    ))
                    .on_hover_text(Text::ScriptEditOneAtATimeHint.plain());
                });
            }
        }
        edit
    }

    /// The value shown: the edit, else the value every object shares.
    fn current(
        &self,
        name: &str,
        common: impl FnOnce() -> Option<PropertyValue>,
    ) -> Option<PropertyValue> {
        match self.edits.get(name) {
            Some((_, Edit::Value(value))) => Some(value.clone()),
            _ => common(),
        }
    }

    fn choose(&mut self, name: &str, declared: Declared, value: PropertyValue) {
        self.edits
            .insert(name.to_owned(), (declared, Edit::Value(value)));
    }

    /// The number fields of `name`, made from the shared value on first use.
    fn numbers(
        &mut self,
        name: &str,
        declared: &Declared,
        parts: impl Fn(&PropertyValue) -> Vec<f64>,
    ) -> &mut Vec<Number> {
        let entry = self.edits.entry(name.to_owned()).or_insert_with(|| {
            let mut values = self
                .saved
                .iter()
                .map(|saved| parts(&declared.value(saved, name)));
            let first = values.next().unwrap_or_default();
            let mut numbers: Vec<Number> = first.into_iter().map(Number::new_f64).collect();
            for other in values {
                for (number, value) in numbers.iter_mut().zip(other) {
                    number.observe_f64(value);
                }
            }
            (declared.clone(), Edit::Numbers(numbers))
        });
        match &mut entry.1 {
            Edit::Numbers(numbers) => numbers,
            Edit::Value(_) => unreachable!("number properties keep number edits"),
        }
    }

    /// Write every edit into one object's saved values.
    pub(super) fn write(&self, binding: &mut BehaviorBinding) -> Result<(), SceneError> {
        for (name, (declared, edit)) in &self.edits {
            let value = match (edit, declared.value(&binding.properties, name)) {
                (Edit::Value(value), current) => {
                    match (value, current) {
                        // A sound keeps this object's own gain and playback.
                        (PropertyValue::SoundRef(chosen), PropertyValue::SoundRef(mut own)) => {
                            own.asset_id.clone_from(&chosen.asset_id);
                            PropertyValue::SoundRef(own)
                        }
                        (value, _) => value.clone(),
                    }
                }
                (Edit::Numbers(numbers), _) if !numbers.iter().any(Number::dirty) => continue,
                (Edit::Numbers(numbers), PropertyValue::Number(current)) => {
                    PropertyValue::Number(numbers[0].write_named(current, name)?)
                }
                (Edit::Numbers(numbers), PropertyValue::Vec3(mut axes)) => {
                    for (axis, number) in axes.iter_mut().zip(numbers) {
                        *axis = number.write_named(*axis, name)?;
                    }
                    PropertyValue::Vec3(axes)
                }
                _ => continue,
            };
            declared.store(&mut binding.properties, name, value);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "component_multi_script_tests.rs"]
mod tests;
