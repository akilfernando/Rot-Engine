//! Inspector fields for the Timeline component: its settings, then each
//! track's target and keys.
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::vector;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::timeline::{
    Timeline, TimelineEase, TimelineEvent, TimelineKey, TimelineTrack, MAX_TIMELINE_DURATION,
    MAX_TIMELINE_EVENTS, MAX_TIMELINE_EVENT_NAME, MAX_TIMELINE_KEYS, MAX_TIMELINE_SPEED,
    MAX_TIMELINE_TRACKS,
};

fn ease_label(ease: TimelineEase) -> Text {
    match ease {
        TimelineEase::Linear => Text::TimelineEaseLinear,
        TimelineEase::Smooth => Text::TimelineEaseSmooth,
        TimelineEase::Step => Text::TimelineEaseStep,
    }
}

fn name_of<'a>(objects: &'a [ObjectNode], id: &'a str) -> &'a str {
    objects
        .iter()
        .find(|object| object.id == id)
        .map_or(id, |object| object.name.as_str())
}

/// A key at `time` holding the target's present transform.
fn key_from_target(objects: &[ObjectNode], target: &str, time: f32) -> TimelineKey {
    let pose = objects
        .iter()
        .find(|object| object.id == target)
        .map(|object| object.transform.clone())
        .unwrap_or_default();
    TimelineKey::at(time, &pose)
}

pub(in crate::scene_editor) fn timeline_fields(
    ui: &mut egui::Ui,
    component_id: &str,
    value: &mut Timeline,
    objects: &[ObjectNode],
) {
    ui_kit::property_row_with_label(ui, Text::TimelineDuration.plain(), |ui, id| {
        component_field::number_with_suffix(
            ui,
            &mut value.duration,
            Text::TimelineDuration,
            0.05,
            0.01..=MAX_TIMELINE_DURATION,
            " s",
        )
        .labelled_by(id);
    });
    ui_kit::property_row_with_label(ui, Text::NavSpeed.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut value.speed,
            Text::NavSpeed,
            0.01,
            0.0..=MAX_TIMELINE_SPEED,
        )
        .labelled_by(id);
    });
    ui.checkbox(&mut value.play_on_start, Text::TimelinePlayOnStart.plain());
    ui.checkbox(&mut value.looping, Text::TimelineLoop.plain());

    let duration = value.duration;
    let mut remove_track = None;
    let taken: Vec<String> = value
        .tracks
        .iter()
        .map(|track| track.target.clone())
        .collect();
    for (index, track) in value.tracks.iter_mut().enumerate() {
        ui.separator();
        ui_kit::property_row_with_label(ui, Text::TimelineTrackTarget.plain(), |ui, label| {
            let salt = format!("timeline_target_{component_id}_{index}");
            let focus = ComboFocus::capture(ui, &salt);
            let mut selected = false;
            let response = egui::ComboBox::from_id_salt(&salt)
                .width(ui.available_width())
                .truncate()
                .selected_text(name_of(objects, &track.target))
                .show_ui(ui, |ui| {
                    for object in objects {
                        let current = object.id == track.target;
                        // One track per object.
                        if !current && taken.contains(&object.id) {
                            continue;
                        }
                        if ui.selectable_label(current, &object.name).clicked() {
                            track.target = object.id.clone();
                            selected = true;
                            ui.close();
                        }
                    }
                });
            focus.restore(ui, &response.response, selected);
            response.response.labelled_by(label);
        });
        let mut remove_key = None;
        let keys = track.keys.len();
        for (number, key) in track.keys.iter_mut().enumerate() {
            let title = format!("{} {:.2} s", Text::TimelineKey.plain(), key.time);
            egui::CollapsingHeader::new(title)
                .id_salt(format!("timeline_key_{component_id}_{index}_{number}"))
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
                    let _ = vector(
                        ui,
                        Text::ComponentPosition,
                        &mut key.translation,
                        0.05,
                        -10_000.0..=10_000.0,
                    );
                    // Shown in degrees, stored in radians like every transform.
                    let mut degrees = key.rotation.map(f32::to_degrees);
                    let before = degrees;
                    let _ = vector(
                        ui,
                        Text::ComponentRotation,
                        &mut degrees,
                        0.5,
                        -36_000.0..=36_000.0,
                    );
                    if degrees != before {
                        key.rotation = degrees.map(f32::to_radians);
                    }
                    let _ = vector(
                        ui,
                        Text::ComponentScale,
                        &mut key.scale,
                        0.01,
                        -1_000.0..=1_000.0,
                    );
                    ui_kit::property_row_with_label(ui, Text::TimelineEase.plain(), |ui, label| {
                        let salt = format!("timeline_ease_{component_id}_{index}_{number}");
                        let focus = ComboFocus::capture(ui, &salt);
                        let mut selected = false;
                        let response = egui::ComboBox::from_id_salt(&salt)
                            .width(ui.available_width())
                            .selected_text(ease_label(key.ease).plain())
                            .show_ui(ui, |ui| {
                                for ease in TimelineEase::ALL {
                                    if ui
                                        .selectable_label(
                                            key.ease == ease,
                                            ease_label(ease).plain(),
                                        )
                                        .clicked()
                                    {
                                        key.ease = ease;
                                        selected = true;
                                        ui.close();
                                    }
                                }
                            });
                        focus.restore(ui, &response.response, selected);
                        response.response.labelled_by(label);
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .button(Text::TimelineUseTargetPose.plain())
                            .on_hover_text(Text::TimelineUseTargetPoseHelp.plain())
                            .clicked()
                        {
                            let time = key.time;
                            let ease = key.ease;
                            *key = key_from_target(objects, &track.target, time);
                            key.ease = ease;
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
            // A new key goes one second after the last, or at the end.
            let last = track.keys.last().map_or(-1.0, |key| key.time);
            let time = (last + 1.0).min(duration);
            if ui
                .add_enabled(
                    time > last && track.keys.len() < MAX_TIMELINE_KEYS,
                    egui::Button::new(Text::TimelineAddKey.plain()),
                )
                .on_hover_text(Text::TimelineAddKeyHelp.plain())
                .on_disabled_hover_text(Text::TimelineAddKeyFull.plain())
                .clicked()
            {
                let key = key_from_target(objects, &track.target, time.max(0.0));
                track.keys.push(key);
            }
            if ui.button(Text::TimelineRemoveTrack.plain()).clicked() {
                remove_track = Some(index);
            }
        });
    }
    if let Some(index) = remove_track {
        value.tracks.remove(index);
    }
    ui.separator();
    let free = objects.iter().find(|object| !taken.contains(&object.id));
    if ui
        .add_enabled(
            free.is_some() && value.tracks.len() < MAX_TIMELINE_TRACKS,
            egui::Button::new(Text::TimelineAddTrack.plain()),
        )
        .on_hover_text(Text::TimelineAddTrackHelp.plain())
        .clicked()
    {
        if let Some(object) = free {
            value.tracks.push(TimelineTrack {
                target: object.id.clone(),
                keys: vec![key_from_target(objects, &object.id, 0.0)],
            });
        }
    }
    ui.separator();
    ui.label(Text::TimelineEvents.plain());
    let mut remove_event = None;
    for (index, event) in value.events.iter_mut().enumerate() {
        // Laid out like an Animator's events: a name row, then a time row.
        ui_kit::property_row_with_label(ui, Text::TimelineEventName.plain(), |ui, label| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut event.name)
                    .id_salt(format!("timeline_event_{component_id}_{index}"))
                    .char_limit(MAX_TIMELINE_EVENT_NAME)
                    .desired_width(ui.available_width()),
            );
            component_field::remember_input(&edit);
            edit.labelled_by(label);
        });
        ui_kit::property_row_with_label(ui, Text::TimelineEventTime.plain(), |ui, label| {
            component_field::number_with_suffix(
                ui,
                &mut event.time,
                Text::TimelineEventTime,
                0.05,
                0.0..=duration,
                " s",
            )
            .labelled_by(label);
        });
        if ui.button(Text::TimelineRemoveEvent.plain()).clicked() {
            remove_event = Some(index);
        }
    }
    if let Some(index) = remove_event {
        value.events.remove(index);
    }
    if ui
        .add_enabled(
            value.events.len() < MAX_TIMELINE_EVENTS,
            egui::Button::new(Text::TimelineAddEvent.plain()),
        )
        .on_hover_text(Text::TimelineAddEventHelp.plain())
        .clicked()
    {
        // Named so the timeline stays valid until the creator renames it.
        value.events.push(TimelineEvent {
            time: 0.0,
            name: format!("event_{}", value.events.len() + 1),
        });
    }
}

/// The settings a creator may change while playing: none of the keys.
pub(in crate::scene_editor) fn timeline_play_fields(ui: &mut egui::Ui, value: &Timeline) {
    ui_kit::property_row(ui, Text::TimelineDuration.plain(), |ui| {
        ui.label(format!("{:.2} s", value.duration));
    });
    ui_kit::property_row(ui, Text::TimelineTracks.plain(), |ui| {
        ui.label(value.tracks.len().to_string());
    });
}
