//! A Timeline's property tracks in the Inspector: each keys one number,
//! whole number, toggle or colour of one component. A track whose object,
//! component or field is gone shows why and does nothing in Play.
use super::{ease_label, name_of};
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::component_field;
use crate::scene_editor::component_help::heading;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{ComponentInstance, ObjectNode};
use rot_scene::timeline::{Timeline, TimelineEase, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS};
use rot_scene::timeline_property::{
    self as property, FieldKind, KeyableField, TimelinePropertyKey, TimelinePropertyTrack,
    TimelineValue,
};

/// The object and component a track names, when both are there.
fn component<'a>(
    objects: &'a [ObjectNode],
    target: &str,
    id: &str,
) -> Option<&'a ComponentInstance> {
    objects
        .iter()
        .find(|object| object.id == target)?
        .components
        .iter()
        .find(|part| part.id == id)
}

/// "Lamp · Point Light · intensity", or without the component when it is gone.
fn title(objects: &[ObjectNode], track: &TimelinePropertyTrack) -> String {
    let object = name_of(objects, &track.target);
    match component(objects, &track.target, &track.component) {
        Some(part) => format!(
            "{object} · {} · {}",
            heading(&part.kind).plain(),
            track.field
        ),
        None => format!("{object} · {}", track.field),
    }
}

/// The field's value on its component now, for a new key.
fn present(objects: &[ObjectNode], track: &TimelinePropertyTrack) -> Option<TimelineValue> {
    property::read_field(
        component(objects, &track.target, &track.component)?,
        &track.field,
    )
}

/// Edit a key's value as the field holds it, within the field's range.
fn value_editor(ui: &mut egui::Ui, value: &mut TimelineValue, field: Option<KeyableField>) {
    let range = field
        .and_then(|field| field.range)
        .unwrap_or((-1_000_000.0, 1_000_000.0));
    let whole = field.is_some_and(|field| field.kind == FieldKind::Whole);
    ui_kit::property_row_with_label(ui, Text::TimelinePropertyValue.plain(), |ui, label| {
        let response = match value {
            TimelineValue::Number(number) if whole => {
                let mut count = number.round() as i32;
                let response = component_field::number(
                    ui,
                    &mut count,
                    Text::TimelinePropertyValue,
                    0.1,
                    range.0 as i32..=range.1 as i32,
                );
                *number = count as f32;
                response
            }
            TimelineValue::Number(number) => component_field::number(
                ui,
                number,
                Text::TimelinePropertyValue,
                0.01,
                range.0..=range.1,
            ),
            TimelineValue::Toggle(on) => ui.checkbox(on, ""),
            TimelineValue::Rgb(color) => ui.color_edit_button_rgb(color),
            TimelineValue::Rgba(color) => ui.color_edit_button_rgba_unmultiplied(color),
        };
        response.labelled_by(label);
    });
}

fn ease_picker(ui: &mut egui::Ui, salt: &str, ease: &mut TimelineEase) {
    ui_kit::property_row_with_label(ui, Text::TimelineEase.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, salt);
        let mut selected = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .selected_text(ease_label(*ease).plain())
            .show_ui(ui, |ui| {
                for each in TimelineEase::ALL {
                    if ui
                        .selectable_label(*ease == each, ease_label(each).plain())
                        .clicked()
                    {
                        *ease = each;
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
}

/// Each property track with its keys, then the pickers that add one.
pub(super) fn property_tracks(
    ui: &mut egui::Ui,
    component_id: &str,
    value: &mut Timeline,
    objects: &[ObjectNode],
) {
    ui.separator();
    ui.label(Text::TimelinePropertyTracks.plain());
    let duration = value.duration;
    let mut remove_track = None;
    for (index, track) in value.property_tracks.iter_mut().enumerate() {
        ui.separator();
        ui.label(egui::RichText::new(title(objects, track)).strong());
        let found = track.resolve_in(objects);
        if let Err(problem) = &found {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                Text::TimelinePropertyBroken
                    .plain()
                    .replace("{reason}", &problem.to_string()),
            );
        }
        let field = found.as_ref().ok().map(|found| found.field);
        let steps =
            field.is_some_and(|field| matches!(field.kind, FieldKind::Toggle | FieldKind::Whole));
        let now = present(objects, track);
        let mut remove_key = None;
        let keys = track.keys.len();
        for (number, key) in track.keys.iter_mut().enumerate() {
            let heading = format!("{} {:.2} s", Text::TimelineKey.plain(), key.time);
            egui::CollapsingHeader::new(heading)
                .id_salt(format!(
                    "timeline_property_key_{component_id}_{index}_{number}"
                ))
                .show(ui, |ui| {
                    ui_kit::property_row_with_label(ui, Text::TimelineKeyTime.plain(), |ui, id| {
                        component_field::number_with_suffix(
                            ui,
                            &mut key.time,
                            Text::TimelineKeyTime,
                            0.05,
                            0.0..=duration,
                            " s",
                        )
                        .labelled_by(id);
                    });
                    value_editor(ui, &mut key.value, field);
                    if !steps {
                        let salt =
                            format!("timeline_property_ease_{component_id}_{index}_{number}");
                        ease_picker(ui, &salt, &mut key.ease);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                now.is_some(),
                                egui::Button::new(Text::TimelineUsePresentValue.plain()),
                            )
                            .on_hover_text(Text::TimelineUsePresentValueHelp.plain())
                            .clicked()
                        {
                            if let Some(now) = &now {
                                key.value = now.clone();
                            }
                        }
                        if ui
                            .add_enabled(
                                keys > 1,
                                egui::Button::new(Text::TimelineRemoveKey.plain()),
                            )
                            .clicked()
                        {
                            remove_key = Some(number);
                        }
                    });
                });
        }
        if let Some(number) = remove_key {
            track.keys.remove(number);
        }
        ui.horizontal(|ui| {
            // A new key goes one second after the last, or at the end, and
            // holds the field's present value.
            let last = track.keys.last().map_or(-1.0, |key| key.time);
            let time = (last + 1.0).min(duration);
            let value = now
                .clone()
                .or_else(|| track.keys.last().map(|key| key.value.clone()));
            if ui
                .add_enabled(
                    time > last && track.keys.len() < MAX_TIMELINE_KEYS && value.is_some(),
                    egui::Button::new(Text::TimelineAddKey.plain()),
                )
                .on_hover_text(Text::TimelineAddPropertyKeyHelp.plain())
                .on_disabled_hover_text(Text::TimelineAddKeyFull.plain())
                .clicked()
            {
                if let Some(value) = value {
                    track.keys.push(TimelinePropertyKey {
                        time: time.max(0.0),
                        value,
                        ease: TimelineEase::Linear,
                    });
                }
            }
            if ui.button(Text::TimelineRemoveTrack.plain()).clicked() {
                remove_track = Some(index);
            }
        });
    }
    if let Some(index) = remove_track {
        value.property_tracks.remove(index);
    }
    ui.separator();
    new_track(ui, component_id, value, objects);
}

/// The component and field chosen for a new track, kept between frames.
#[derive(Clone, Default)]
struct Choice {
    target: String,
    component: String,
    field: String,
}

fn new_track(ui: &mut egui::Ui, component_id: &str, value: &mut Timeline, objects: &[ObjectNode]) {
    let memory = egui::Id::unique(("timeline_property_choice", component_id));
    let mut choice: Choice = ui.data(|data| data.get_temp(memory)).unwrap_or_default();
    let chosen = component(objects, &choice.target, &choice.component);
    if chosen.is_none() {
        choice = Choice::default();
    }
    let kind = chosen.map(|part| property::component_type(&part.kind));
    ui_kit::property_row_with_label(ui, Text::TimelinePropertyComponent.plain(), |ui, label| {
        let salt = format!("timeline_property_component_{component_id}");
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = chosen.map_or(
            Text::TimelinePropertyChooseComponent.plain().to_owned(),
            |part| {
                format!(
                    "{} · {}",
                    name_of(objects, &choice.target),
                    heading(&part.kind).plain()
                )
            },
        );
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for object in objects {
                    for part in &object.components {
                        let kind = property::component_type(&part.kind);
                        if !property::fields(kind)
                            .iter()
                            .any(|(_, keyable)| keyable.is_ok())
                        {
                            continue;
                        }
                        let current = part.id == choice.component;
                        let label = format!("{} · {}", object.name, heading(&part.kind).plain());
                        if ui.selectable_label(current, label).clicked() {
                            choice = Choice {
                                target: object.id.clone(),
                                component: part.id.clone(),
                                field: String::new(),
                            };
                            selected = true;
                            ui.close();
                        }
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    let taken = |field: &str| {
        value
            .property_tracks
            .iter()
            .any(|track| track.component == choice.component && track.field == field)
    };
    ui_kit::property_row_with_label(ui, Text::TimelinePropertyField.plain(), |ui, label| {
        let salt = format!("timeline_property_field_{component_id}");
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = if choice.field.is_empty() {
            Text::TimelinePropertyChooseField.plain().to_owned()
        } else {
            choice.field.clone()
        };
        // Without a component the list is empty.
        let response = {
            {
                egui::ComboBox::from_id_salt(&salt)
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (name, keyable) in kind.map(property::fields).unwrap_or_default() {
                            let reason = match &keyable {
                                Err(reason) => Some(reason.to_string()),
                                Ok(_) if taken(&name) => {
                                    Some(Text::TimelinePropertyTaken.plain().to_owned())
                                }
                                Ok(_) => None,
                            };
                            let item = ui
                                .add_enabled(
                                    reason.is_none(),
                                    egui::Button::selectable(choice.field == name, &name),
                                )
                                .on_disabled_hover_text(reason.unwrap_or_default());
                            if item.clicked() {
                                choice.field = name;
                                selected = true;
                                ui.close();
                            }
                        }
                    })
            }
        };
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    let ready = chosen.is_some()
        && !choice.field.is_empty()
        && !taken(&choice.field)
        && value.property_tracks.len() < MAX_TIMELINE_TRACKS;
    if ui
        .add_enabled(
            ready,
            egui::Button::new(Text::TimelineAddPropertyTrack.plain()),
        )
        .on_hover_text(Text::TimelineAddPropertyTrackHelp.plain())
        .clicked()
    {
        let mut track = TimelinePropertyTrack {
            target: choice.target.clone(),
            component: choice.component.clone(),
            field: choice.field.clone(),
            keys: Vec::new(),
        };
        if let Some(now) = present(objects, &track) {
            track.keys.push(TimelinePropertyKey {
                time: 0.0,
                value: now,
                ease: TimelineEase::Linear,
            });
            value.property_tracks.push(track);
            choice.field.clear();
        }
    }
    ui.data_mut(|data| data.insert_temp(memory, choice));
}

#[cfg(test)]
#[path = "component_timeline_properties_tests.rs"]
mod tests;
