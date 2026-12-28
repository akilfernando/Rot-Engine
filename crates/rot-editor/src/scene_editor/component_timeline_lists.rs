//! Inspector lists under a Timeline's Events: objects switched on for a
//! stretch of time, sounds played, camera cuts, Animator states started,
//! model clips played, screen fades, Particle Systems played and other
//! Timelines played, each with Add and Remove.
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::timeline::{
    Timeline, TimelineActivation, TimelineAnimation, TimelineAudio, TimelineCameraCut,
    TimelineClip, TimelineEase, MAX_TIMELINE_CLIP_SPEED, MAX_TIMELINE_DURATION,
    MAX_TIMELINE_ENTRIES,
};
use rot_scene::timeline_cues::{FadeDirection, TimelineEffect, TimelineFade, TimelineNested};
use rot_scene::{AnimatorStateMachine, MAX_TRANSITION_DURATION_SECS};

/// What a picker offers: an ID and the name shown for it.
type Choice = (String, String);

/// Objects an activation may switch: all but the Timeline's own object and
/// its parents, whose switching would stop the Timeline itself.
fn switchable(objects: &[ObjectNode], component_id: &str) -> Vec<Choice> {
    let mut holders = Vec::new();
    let mut at = objects.iter().find(|object| {
        object
            .components
            .iter()
            .any(|component| component.id == component_id)
    });
    while let Some(object) = at {
        holders.push(object.id.as_str());
        at = object
            .parent
            .as_deref()
            .and_then(|parent| objects.iter().find(|object| object.id == parent));
    }
    objects
        .iter()
        .filter(|object| !holders.contains(&object.id.as_str()))
        .map(|object| (object.id.clone(), object.name.clone()))
        .collect()
}

/// The components of one kind, each named by its object, with a number when
/// an object has more than one.
fn components_of(objects: &[ObjectNode], kind: impl Fn(&Component) -> bool) -> Vec<Choice> {
    let mut choices = Vec::new();
    for object in objects {
        let found: Vec<_> = object
            .components
            .iter()
            .filter(|component| kind(&component.kind))
            .collect();
        for (number, component) in found.iter().enumerate() {
            let name = if found.len() > 1 {
                format!("{} ({})", object.name, number + 1)
            } else {
                object.name.clone()
            };
            choices.push((component.id.clone(), name));
        }
    }
    choices
}

/// The state machine of the Animator component with this ID.
fn machine<'a>(objects: &'a [ObjectNode], animator: &str) -> Option<&'a AnimatorStateMachine> {
    objects
        .iter()
        .flat_map(|object| &object.components)
        .find(|component| component.id == animator)
        .and_then(|component| match &component.kind {
            Component::Animator { state_machine, .. } => state_machine.as_ref(),
            _ => None,
        })
}

fn picker(ui: &mut egui::Ui, label: Text, salt: String, choices: &[Choice], value: &mut String) {
    picker_or_missing(ui, label, salt, choices, value, None, None);
}

/// A picker with a hover tip.
fn tipped_picker(
    ui: &mut egui::Ui,
    (label, tip): (Text, Text),
    salt: String,
    choices: &[Choice],
    value: &mut String,
) {
    picker_or_missing(ui, label, salt, choices, value, None, Some(tip));
}

/// A picker whose value, when `missing` names why, shows in the warning
/// colour with that reason as its tooltip; otherwise `tip` is.
fn picker_or_missing(
    ui: &mut egui::Ui,
    label: Text,
    salt: String,
    choices: &[Choice],
    value: &mut String,
    missing: Option<String>,
    tip: Option<Text>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = choices
            .iter()
            .find(|(id, _)| id == value)
            .map_or(value.as_str(), |(_, name)| name.as_str());
        let mut shown = egui::RichText::new(shown);
        if missing.is_some() {
            shown = shown.color(ui.visuals().warn_fg_color);
        }
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (id, name) in choices {
                    if ui.selectable_label(id == value, name).clicked() {
                        id.clone_into(value);
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        let response = response.response.labelled_by(label);
        if let Some(reason) = missing {
            response.on_hover_text(reason);
        } else if let Some(tip) = tip {
            response.on_hover_text(tip.plain());
        }
    });
}

/// The clips of an Animator's model that its bones can play: name, asset
/// ID and seconds long, as the state machine's clip picker lists them.
fn model_clips(
    objects: &[ObjectNode],
    animator: &str,
    assets: Option<&rot_assets::AssetStore>,
) -> Vec<(String, String, f32)> {
    let binding = objects
        .iter()
        .flat_map(|object| &object.components)
        .find(|component| component.id == animator)
        .and_then(|component| match &component.kind {
            Component::Animator { binding, .. } => Some(binding),
            _ => None,
        });
    let Some((binding, (model, _))) =
        binding.and_then(|binding| Some((binding, assets?.clip_owner(&binding.clip)?)))
    else {
        return Vec::new();
    };
    model
        .clips
        .iter()
        .filter(|(_, clip)| {
            clip.targets
                .iter()
                .all(|target| binding.targets.contains_key(&target.node))
        })
        .map(|(name, clip)| (name.clone(), clip.id.clone(), clip.duration))
        .collect()
}

fn seconds(ui: &mut egui::Ui, label: Text, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number_with_suffix(ui, value, label, 0.05, range, " s").labelled_by(id);
    });
}

/// One collapsing list: its rows, then an Add button that is off when the
/// list is full or there is nothing to name.
#[allow(clippy::too_many_arguments)]
fn list<T>(
    ui: &mut egui::Ui,
    title: Text,
    salt: String,
    items: &mut Vec<T>,
    add: (Text, Text, Text),
    remove: Text,
    new: Option<T>,
    mut row: impl FnMut(&mut egui::Ui, usize, &mut T),
) {
    egui::CollapsingHeader::new(title.plain())
        .id_salt(salt)
        .default_open(!items.is_empty())
        .show(ui, |ui| {
            let mut gone = None;
            for (index, item) in items.iter_mut().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                row(ui, index, item);
                if ui.button(remove.plain()).clicked() {
                    gone = Some(index);
                }
            }
            if let Some(index) = gone {
                items.remove(index);
            }
            let (label, help, unavailable) = add;
            let full = items.len() >= MAX_TIMELINE_ENTRIES;
            let response = ui
                .add_enabled(!full && new.is_some(), egui::Button::new(label.plain()))
                .on_hover_text(help.plain())
                .on_disabled_hover_text(if full { help } else { unavailable }.plain());
            if response.clicked() {
                items.extend(new);
            }
        });
}

pub(super) fn timeline_lists(
    ui: &mut egui::Ui,
    component_id: &str,
    value: &mut Timeline,
    objects: &[ObjectNode],
    assets: Option<&rot_assets::AssetStore>,
) {
    let duration = value.duration;
    let targets = switchable(objects, component_id);
    let new_range = targets.first().map(|(id, _)| TimelineActivation {
        target: id.clone(),
        start: 0.0,
        end: duration,
    });
    list(
        ui,
        Text::TimelineActivations,
        format!("timeline_activations_{component_id}"),
        &mut value.activations,
        (
            Text::TimelineAddActivation,
            Text::TimelineAddActivationHelp,
            Text::TimelineAddActivationNone,
        ),
        Text::TimelineRemoveActivation,
        new_range,
        |ui, index, range| {
            let salt = format!("timeline_activation_{component_id}_{index}");
            picker(
                ui,
                Text::TimelineActivationTarget,
                salt,
                &targets,
                &mut range.target,
            );
            // Start stays before End, so the range is never empty.
            let end = range.end;
            seconds(
                ui,
                Text::TimelineActivationStart,
                &mut range.start,
                0.0..=(end - 0.01).max(0.0),
            );
            let start = range.start;
            seconds(
                ui,
                Text::TimelineActivationEnd,
                &mut range.end,
                (start + 0.01).min(duration)..=duration,
            );
        },
    );

    let sources = components_of(objects, |kind| matches!(kind, Component::AudioSource(_)));
    let new_cue = sources
        .first()
        .map(|(id, _)| TimelineAudio::one_shot(0.0, id.clone(), 1.0));
    list(
        ui,
        Text::TimelineAudio,
        format!("timeline_audio_{component_id}"),
        &mut value.audio,
        (
            Text::TimelineAddAudio,
            Text::TimelineAddAudioHelp,
            Text::TimelineAddAudioNone,
        ),
        Text::TimelineRemoveAudio,
        new_cue,
        |ui, index, cue| {
            let salt = format!("timeline_audio_{component_id}_{index}");
            picker(
                ui,
                Text::TimelineAudioSource,
                salt,
                &sources,
                &mut cue.source,
            );
            let length = cue.length.unwrap_or(0.0);
            seconds(
                ui,
                Text::TimelineCueTime,
                &mut cue.time,
                0.0..=(duration - length).max(0.0),
            );
            ui_kit::property_row_with_label(ui, Text::TimelineAudioVolume.plain(), |ui, id| {
                component_field::number(
                    ui,
                    &mut cue.volume,
                    Text::TimelineAudioVolume,
                    0.01,
                    0.0..=1.0,
                )
                .labelled_by(id);
            });
            sound_clip_fields(ui, cue, duration);
        },
    );

    let cameras = components_of(objects, |kind| matches!(kind, Component::Camera { .. }));
    let new_cut = cameras.first().map(|(id, _)| TimelineCameraCut {
        time: 0.0,
        camera: id.clone(),
        blend: 0.0,
    });
    list(
        ui,
        Text::TimelineCameraCuts,
        format!("timeline_cuts_{component_id}"),
        &mut value.camera_cuts,
        (
            Text::TimelineAddCut,
            Text::TimelineAddCutHelp,
            Text::TimelineAddCutNone,
        ),
        Text::TimelineRemoveCut,
        new_cut,
        |ui, index, cut| {
            let salt = format!("timeline_cut_{component_id}_{index}");
            picker(ui, Text::TimelineCutCamera, salt, &cameras, &mut cut.camera);
            seconds(ui, Text::TimelineCueTime, &mut cut.time, 0.0..=duration);
            seconds(
                ui,
                Text::TimelineCutBlend,
                &mut cut.blend,
                0.0..=MAX_TIMELINE_DURATION,
            );
        },
    );

    let animators = components_of(objects, |kind| {
        matches!(
            kind,
            Component::Animator {
                state_machine: Some(_),
                ..
            }
        )
    });
    let new_animation = animators.first().and_then(|(id, _)| {
        Some(TimelineAnimation {
            time: 0.0,
            animator: id.clone(),
            state: machine(objects, id)?.entry_state.clone(),
            crossfade: 0.0,
        })
    });
    list(
        ui,
        Text::TimelineAnimations,
        format!("timeline_animations_{component_id}"),
        &mut value.animations,
        (
            Text::TimelineAddAnimation,
            Text::TimelineAddAnimationHelp,
            Text::TimelineAddAnimationNone,
        ),
        Text::TimelineRemoveAnimation,
        new_animation,
        |ui, index, entry| {
            let salt = format!("timeline_animation_{component_id}_{index}");
            let before = entry.animator.clone();
            picker(
                ui,
                Text::TimelineAnimationAnimator,
                format!("{salt}_animator"),
                &animators,
                &mut entry.animator,
            );
            let states = machine(objects, &entry.animator);
            let known =
                |name: &str| states.is_some_and(|m| m.states.iter().any(|s| s.name == name));
            // Another Animator: keep the state when it has one by that name.
            if entry.animator != before && !known(&entry.state) {
                if let Some(states) = states {
                    entry.state.clone_from(&states.entry_state);
                }
            }
            let choices: Vec<Choice> = states
                .into_iter()
                .flat_map(|m| &m.states)
                .map(|state| (state.name.clone(), state.name.clone()))
                .collect();
            let missing = (!known(&entry.state)).then(|| {
                Text::TimelineAnimationStateMissing
                    .plain()
                    .replace("{name}", &entry.state)
            });
            picker_or_missing(
                ui,
                Text::TimelineAnimationState,
                format!("{salt}_state"),
                &choices,
                &mut entry.state,
                missing,
                None,
            );
            seconds(ui, Text::TimelineCueTime, &mut entry.time, 0.0..=duration);
            seconds(
                ui,
                Text::TimelineAnimationCrossfade,
                &mut entry.crossfade,
                0.0..=MAX_TRANSITION_DURATION_SECS,
            );
        },
    );

    clip_list(ui, component_id, value, objects, assets);
    cue_lists(ui, component_id, value, objects);
}

/// A sound's Trim: off plays it once in full; on gives it a Length, a Clip
/// In and fades, which always fit within the Length.
fn sound_clip_fields(ui: &mut egui::Ui, cue: &mut TimelineAudio, duration: f32) {
    let mut trimmed = cue.length.is_some();
    ui_kit::property_row_with_label(ui, Text::TimelineAudioTrim.plain(), |ui, id| {
        let response = ui
            .checkbox(&mut trimmed, "")
            .on_hover_text(Text::TimelineAudioTrimHelp.plain());
        if response.changed() {
            if trimmed {
                // A new clip runs to the end, but at least its shortest.
                cue.time = cue.time.min(duration - 0.01).max(0.0);
                cue.length = Some((duration - cue.time).max(0.01));
            } else {
                (cue.length, cue.offset, cue.fade_in, cue.fade_out) = (None, None, None, None);
            }
        }
        response.labelled_by(id);
    });
    let Some(length) = cue.length.as_mut() else {
        return;
    };
    let longest = (duration - cue.time).max(0.01);
    seconds(ui, Text::TimelineClipLength, length, 0.01..=longest);
    let length = *length;
    let optional = |ui: &mut egui::Ui, label, value: &mut Option<f32>, most: f32| {
        let mut set = value.unwrap_or(0.0);
        seconds(ui, label, &mut set, 0.0..=most.max(0.0));
        *value = (set > 0.0).then_some(set);
    };
    optional(
        ui,
        Text::TimelineClipIn,
        &mut cue.offset,
        MAX_TIMELINE_DURATION,
    );
    // Shortening the Length shortens the fades with it.
    let fade_out = cue.fade_out.unwrap_or(0.0).min(length);
    cue.fade_out = (fade_out > 0.0).then_some(fade_out);
    optional(
        ui,
        Text::TimelineFadeIn,
        &mut cue.fade_in,
        length - fade_out,
    );
    let fade_in = cue.fade_in.unwrap_or(0.0);
    optional(
        ui,
        Text::TimelineFadeOut,
        &mut cue.fade_out,
        length - fade_in,
    );
}

/// The Clips list: a model clip on an Animator, which needs no states.
fn clip_list(
    ui: &mut egui::Ui,
    component_id: &str,
    value: &mut Timeline,
    objects: &[ObjectNode],
    assets: Option<&rot_assets::AssetStore>,
) {
    let duration = value.duration;
    let animators = components_of(objects, |kind| matches!(kind, Component::Animator { .. }));
    // The first Animator whose model has a clip, from the start to the
    // clip's end or the Timeline's.
    let new_clip = animators.iter().find_map(|(id, _)| {
        let (_, clip, seconds) = model_clips(objects, id, assets).into_iter().next()?;
        Some(TimelineClip {
            time: 0.0,
            length: seconds.clamp(0.01, duration.max(0.01)),
            animator: id.clone(),
            clip,
            offset: 0.0,
            speed: 1.0,
        })
    });
    list(
        ui,
        Text::TimelineClips,
        format!("timeline_clips_{component_id}"),
        &mut value.clips,
        (
            Text::TimelineAddClip,
            Text::TimelineAddClipHelp,
            Text::TimelineAddClipNone,
        ),
        Text::TimelineRemoveClip,
        new_clip,
        |ui, index, entry| {
            let salt = format!("timeline_clip_{component_id}_{index}");
            let before = entry.animator.clone();
            picker(
                ui,
                Text::TimelineAnimationAnimator,
                format!("{salt}_animator"),
                &animators,
                &mut entry.animator,
            );
            let clips = model_clips(objects, &entry.animator, assets);
            let known = |id: &str| clips.iter().any(|(_, clip, _)| clip == id);
            // Another Animator: keep the clip when its model has it too.
            if entry.animator != before && !known(&entry.clip) {
                if let Some((_, clip, _)) = clips.first() {
                    entry.clip.clone_from(clip);
                }
            }
            let choices: Vec<Choice> = clips
                .iter()
                .map(|(name, id, _)| (id.clone(), name.clone()))
                .collect();
            // Without the project's assets a clip cannot be checked.
            let missing = (assets.is_some() && !known(&entry.clip)).then(|| {
                Text::TimelineClipMissing
                    .plain()
                    .replace("{name}", &entry.clip)
            });
            picker_or_missing(
                ui,
                Text::TimelineClipClip,
                format!("{salt}_clip"),
                &choices,
                &mut entry.clip,
                missing,
                None,
            );
            seconds(
                ui,
                Text::TimelineCueTime,
                &mut entry.time,
                0.0..=(duration - entry.length).max(0.0),
            );
            seconds(
                ui,
                Text::TimelineClipLength,
                &mut entry.length,
                0.01..=(duration - entry.time).max(0.01),
            );
            seconds(
                ui,
                Text::TimelineClipIn,
                &mut entry.offset,
                0.0..=MAX_TIMELINE_DURATION,
            );
            ui_kit::property_row_with_label(ui, Text::TimelineClipSpeed.plain(), |ui, id| {
                component_field::number(
                    ui,
                    &mut entry.speed,
                    Text::TimelineClipSpeed,
                    0.01,
                    0.01..=MAX_TIMELINE_CLIP_SPEED,
                )
                .labelled_by(id);
            });
        },
    );
}

/// A seconds field with a hover tip.
fn timed(
    ui: &mut egui::Ui,
    label: Text,
    tip: Text,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number_with_suffix(ui, value, label, 0.05, range, " s")
            .labelled_by(id)
            .on_hover_text(tip.plain());
    });
}

/// Start and an optional End: off runs to the Timeline's end. End stays
/// after Start, and Start before the Timeline's end.
fn start_and_end(
    ui: &mut egui::Ui,
    (start, end): (&mut f32, &mut Option<f32>),
    duration: f32,
    end_help: Text,
) {
    let latest = end.unwrap_or(duration);
    timed(
        ui,
        Text::TimelineActivationStart,
        Text::TimelineEntryStartHelp,
        start,
        0.0..=(latest - 0.01).max(0.0),
    );
    let mut ends = end.is_some();
    ui_kit::property_row_with_label(ui, Text::TimelineSetEnd.plain(), |ui, id| {
        let response = ui.checkbox(&mut ends, "").on_hover_text(end_help.plain());
        if response.changed() {
            *end = ends.then_some(duration);
        }
        response.labelled_by(id);
    });
    if let Some(end) = end.as_mut() {
        let soonest = (*start + 0.01).min(duration);
        timed(
            ui,
            Text::TimelineActivationEnd,
            end_help,
            end,
            soonest..=duration,
        );
    }
}

/// A choice among fixed values, each with its label.
fn choose<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    (label, tip): (Text, Text),
    salt: String,
    options: &[(T, Text)],
    value: &mut T,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = options
            .iter()
            .find(|(each, _)| each == value)
            .map_or("", |(_, text)| text.plain());
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (each, text) in options {
                    if ui.selectable_label(each == value, text.plain()).clicked() {
                        *value = *each;
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(id).on_hover_text(tip.plain());
    });
}

/// The Fades, Effects and Timelines lists.
fn cue_lists(ui: &mut egui::Ui, component_id: &str, value: &mut Timeline, objects: &[ObjectNode]) {
    let duration = value.duration;
    // A new fade fades out over the first second, or the whole Timeline.
    let new_fade =
        (duration > 0.0).then(|| TimelineFade::black(0.0, duration.min(1.0), FadeDirection::Out));
    list(
        ui,
        Text::TimelineFades,
        format!("timeline_fades_{component_id}"),
        &mut value.fades,
        (
            Text::TimelineAddFade,
            Text::TimelineAddFadeHelp,
            Text::TimelineAddFadeHelp,
        ),
        Text::TimelineRemoveFade,
        new_fade,
        |ui, index, fade| {
            let salt = format!("timeline_fade_{component_id}_{index}");
            choose(
                ui,
                (Text::TimelineFadeDirection, Text::TimelineFadeDirectionHelp),
                format!("{salt}_direction"),
                &[
                    (FadeDirection::Out, Text::TimelineFadeDirectionOut),
                    (FadeDirection::In, Text::TimelineFadeDirectionIn),
                ],
                &mut fade.direction,
            );
            let end = fade.end;
            timed(
                ui,
                Text::TimelineActivationStart,
                Text::TimelineEntryStartHelp,
                &mut fade.start,
                0.0..=(end - 0.01).max(0.0),
            );
            let start = fade.start;
            timed(
                ui,
                Text::TimelineActivationEnd,
                Text::TimelineFadeEndHelp,
                &mut fade.end,
                (start + 0.01).min(duration)..=duration,
            );
            ui_kit::property_row_with_label(ui, Text::TimelineFadeColor.plain(), |ui, id| {
                ui.color_edit_button_rgb(&mut fade.color)
                    .labelled_by(id)
                    .on_hover_text(Text::TimelineFadeColorHelp.plain());
            });
            choose(
                ui,
                (Text::TimelineEase, Text::TimelineFadeEaseHelp),
                format!("{salt}_ease"),
                &[
                    (TimelineEase::Linear, Text::TimelineEaseLinear),
                    (TimelineEase::Smooth, Text::TimelineEaseSmooth),
                    (TimelineEase::EaseIn, Text::CurveEaseIn),
                    (TimelineEase::EaseOut, Text::CurveEaseOut),
                    (TimelineEase::Step, Text::TimelineEaseStep),
                ],
                &mut fade.ease,
            );
        },
    );

    let systems = components_of(objects, |kind| matches!(kind, Component::ParticleSystem(_)));
    let new_effect = systems.first().map(|(id, _)| TimelineEffect {
        system: id.clone(),
        start: 0.0,
        end: None,
    });
    list(
        ui,
        Text::TimelineEffects,
        format!("timeline_effects_{component_id}"),
        &mut value.effects,
        (
            Text::TimelineAddEffect,
            Text::TimelineAddEffectHelp,
            Text::TimelineAddEffectNone,
        ),
        Text::TimelineRemoveEffect,
        new_effect,
        |ui, index, effect| {
            let salt = format!("timeline_effect_{component_id}_{index}");
            tipped_picker(
                ui,
                (Text::TimelineEffectSystem, Text::TimelineEffectSystemHelp),
                salt,
                &systems,
                &mut effect.system,
            );
            start_and_end(
                ui,
                (&mut effect.start, &mut effect.end),
                duration,
                Text::TimelineEffectEndHelp,
            );
        },
    );

    let others: Vec<Choice> = components_of(objects, |kind| matches!(kind, Component::Timeline(_)))
        .into_iter()
        .filter(|(id, _)| id != component_id)
        .collect();
    let new_nested = others.first().map(|(id, _)| TimelineNested {
        timeline: id.clone(),
        start: 0.0,
        end: None,
    });
    list(
        ui,
        Text::TimelineNested,
        format!("timeline_nested_{component_id}"),
        &mut value.timelines,
        (
            Text::TimelineAddNested,
            Text::TimelineAddNestedHelp,
            Text::TimelineAddNestedNone,
        ),
        Text::TimelineRemoveNested,
        new_nested,
        |ui, index, entry| {
            let salt = format!("timeline_nested_{component_id}_{index}");
            tipped_picker(
                ui,
                (
                    Text::TimelineNestedTimeline,
                    Text::TimelineNestedTimelineHelp,
                ),
                salt,
                &others,
                &mut entry.timeline,
            );
            start_and_end(
                ui,
                (&mut entry.start, &mut entry.end),
                duration,
                Text::TimelineNestedEndHelp,
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::ComponentInstance;

    fn object(id: &str, parent: Option<&str>, components: Vec<ComponentInstance>) -> ObjectNode {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id.to_uppercase(), "enabled": true, "parent": parent,
            "transform": {"translation":[0,0,0], "rotation":[0,0,0], "scale":[1,1,1]},
            "components": components,
        }))
        .unwrap()
    }

    #[test]
    fn the_clip_picker_lists_the_clips_of_the_animators_model() {
        use crate::scene_editor::component_workspace::ComponentWorkspace;
        use rot_assets::fixtures::{animated_glb, AnimatedFixture};
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("clips")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        std::fs::write(
            folder.path().join("rig.glb"),
            animated_glb(AnimatedFixture {
                second_clip_name: Some("Raise"),
                ..Default::default()
            }),
        )
        .unwrap();
        let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
        let rig = assets.import_glb_at(0, "rig", "rig.glb").unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.meshes = assets.mesh_snapshots();
        editor.assets = Some(assets.project_snapshot());
        let owner = editor.place_model("rig", None, None).unwrap();
        let objects = &editor.session.scene().objects;
        let animator = objects
            .iter()
            .find(|object| object.id == owner)
            .unwrap()
            .components
            .iter()
            .find(|component| matches!(component.kind, Component::Animator { .. }))
            .unwrap()
            .id
            .clone();
        let store = editor.assets.as_ref();
        let listed = model_clips(objects, &animator, store);
        let names: Vec<&str> = listed.iter().map(|(name, _, _)| name.as_str()).collect();
        assert_eq!(names, ["Raise", "Swing"]);
        let (_, id, seconds) = &listed[1];
        assert_eq!(*id, rig.clips["Swing"].id);
        assert_eq!(*seconds, rig.clips["Swing"].duration);
        // Nothing to list without the project's assets or the Animator.
        assert!(model_clips(objects, &animator, None).is_empty());
        assert!(model_clips(objects, "missing", store).is_empty());
    }

    #[test]
    fn pickers_leave_out_the_timeline_holders_and_number_repeated_components() {
        let timeline = ComponentInstance {
            id: "t".into(),
            enabled: true,
            kind: Component::Timeline(Timeline::default()),
        };
        let audio = |id: &str| -> ComponentInstance {
            serde_json::from_value(serde_json::json!({
                "id": id, "enabled": true, "type": "audio_source", "clip": "c"}))
            .unwrap()
        };
        let objects = [
            object("stage", None, Vec::new()),
            object("director", Some("stage"), vec![timeline]),
            object("lamp", Some("stage"), Vec::new()),
            object("bells", None, vec![audio("a"), audio("b")]),
        ];
        let ids: Vec<String> = switchable(&objects, "t")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids, ["lamp", "bells"]);
        let sources = components_of(&objects, |kind| matches!(kind, Component::AudioSource(_)));
        assert_eq!(
            sources,
            [
                ("a".to_owned(), "BELLS (1)".to_owned()),
                ("b".to_owned(), "BELLS (2)".to_owned())
            ]
        );
    }

    #[test]
    fn mcp_edits_each_list_with_one_undo_and_deleting_drops_entries() {
        use crate::scene_editor::component_workspace::ComponentWorkspace;
        use crate::workspace::Action;
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};
        use serde_json::json;

        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("cutscene")).unwrap()).unwrap();
        // A dancer with a two-state Animator, written into the file: adding
        // one through MCP needs its clips imported.
        let animator = serde_json::from_value(json!({"id":"dancer-animator", "enabled":true,
            "type":"animator", "binding":{"clip":"idle", "looping":true, "targets":{"Arm":"arm"}},
            "state_machine":{"entry_state":"Idle", "states":[
                {"name":"Idle", "clip":"idle"}, {"name":"Wave", "clip":"wave"}]}}))
        .unwrap();
        scene.objects.extend([
            object("dancer", None, vec![animator]),
            object("arm", Some("dancer"), Vec::new()),
        ]);
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let call = |editor: &mut ComponentWorkspace, op: &str, mut args: serde_json::Value| {
            args["expected_session_token"] = json!("session");
            args["expected_revision"] = json!(editor.session.revision().to_string());
            let reply = editor.ai_command("session", op, &args);
            if reply["ok"] != true {
                eprintln!("{op}: {reply}");
            }
            reply["ok"] == true
        };
        for id in ["lamp", "bell", "close", "director"] {
            assert!(call(
                &mut editor,
                "scene_create",
                json!({"object_id":id, "name":id})
            ));
        }
        for (object, component) in [
            (
                "bell",
                json!({"id":"bell-audio", "enabled":true, "type":"audio_source"}),
            ),
            (
                "close",
                json!({"id":"close-camera", "enabled":true, "type":"camera",
                "view":{"type":"transform_perspective", "vertical_fov_degrees":40.0}}),
            ),
            (
                "director",
                json!({"id":"director-timeline", "enabled":true, "type":"timeline", "duration":2}),
            ),
        ] {
            assert!(call(
                &mut editor,
                "scene_components_edit",
                json!({"edits":[{"operation":"add", "object_id":object, "component":component}]}),
            ));
        }
        let stored = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::Timeline(timeline) => Some(timeline.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let replace = |lists: serde_json::Value| {
            let mut component =
                json!({"id":"director-timeline", "enabled":true, "type":"timeline", "duration":2});
            component
                .as_object_mut()
                .unwrap()
                .extend(lists.as_object().unwrap().clone());
            json!({"edits":[{"operation":"replace", "object_id":"director", "component":component}]})
        };
        let mut lists = json!({});
        for (list, entry) in [
            (
                "activations",
                json!({"target":"lamp", "start":0.5, "end":1.5}),
            ),
            ("audio", json!({"time":1, "source":"bell-audio"})),
            (
                "camera_cuts",
                json!({"time":2, "camera":"close-camera", "blend":0.5}),
            ),
            (
                "animations",
                json!({"time":1.5, "animator":"dancer-animator", "state":"Wave"}),
            ),
        ] {
            let before = editor.session.scene().clone();
            lists[list] = json!([entry]);
            assert!(
                call(&mut editor, "scene_components_edit", replace(lists.clone())),
                "{list}"
            );
            assert_ne!(editor.session.scene(), &before);
            editor.command(Action::Undo);
            assert_eq!(editor.session.scene(), &before, "{list}: one Undo step");
            editor.command(Action::Redo);
        }
        let made = stored(&editor);
        assert_eq!(made.activations[0].end, 1.5);
        assert_eq!(made.audio[0].volume, 1.0, "volume defaults to one");
        assert_eq!(made.camera_cuts[0].blend, 0.5);
        assert_eq!(
            made.animations[0].crossfade, 0.0,
            "cross-fade defaults to none"
        );

        let revision = editor.session.revision();
        for invalid in [
            json!({"activations":[{"target":"director", "start":0, "end":1}]}),
            json!({"activations":[{"target":"lamp", "start":1, "end":1}]}),
            json!({"audio":[{"time":1, "source":"close-camera"}]}),
            json!({"camera_cuts":[{"time":3, "camera":"close-camera"}]}),
            json!({"animations":[{"time":1, "animator":"close-camera", "state":"Idle"}]}),
            json!({"animations":[{"time":1, "animator":"dancer-animator", "state":"Wave", "crossfade":11}]}),
        ] {
            assert!(
                !call(
                    &mut editor,
                    "scene_components_edit",
                    replace(invalid.clone())
                ),
                "{invalid}"
            );
        }
        assert_eq!(editor.session.revision(), revision);

        // Deleting the bell takes its audio entry, as one Undo step.
        let whole = editor.session.scene().clone();
        assert!(call(
            &mut editor,
            "scene_delete",
            json!({"object_id":"bell"})
        ));
        let left = stored(&editor);
        assert!(left.audio.is_empty());
        assert_eq!((left.activations.len(), left.camera_cuts.len()), (1, 1));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &whole, "one Undo step");
        // Deleting the dancer takes its animation entry, as one Undo step.
        assert!(call(
            &mut editor,
            "scene_delete",
            json!({"object_id":"dancer"})
        ));
        assert!(stored(&editor).animations.is_empty());
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &whole, "one Undo step");
        editor.command(Action::Redo);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn mcp_edits_fades_effects_and_timelines_and_refuses_a_loop() {
        use crate::scene_editor::component_workspace::ComponentWorkspace;
        use crate::workspace::Action;
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};
        use serde_json::json;

        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("cues")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let call = |editor: &mut ComponentWorkspace, op: &str, mut args: serde_json::Value| {
            args["expected_session_token"] = json!("session");
            args["expected_revision"] = json!(editor.session.revision().to_string());
            let reply = editor.ai_command("session", op, &args);
            if reply["ok"] != true {
                eprintln!("{op}: {reply}");
            }
            reply["ok"] == true
        };
        let timeline = |id: &str, lists: serde_json::Value| {
            let mut component = json!({"id":id, "enabled":true, "type":"timeline", "duration":4});
            component
                .as_object_mut()
                .unwrap()
                .extend(lists.as_object().unwrap().clone());
            component
        };
        for id in ["director", "sparks", "inner"] {
            assert!(call(
                &mut editor,
                "scene_create",
                json!({"object_id":id, "name":id})
            ));
        }
        for (object, component) in [
            (
                "sparks",
                json!({"id":"sparks-system", "enabled":true, "type":"particle_system"}),
            ),
            ("inner", timeline("inner-timeline", json!({}))),
            ("director", timeline("director-timeline", json!({}))),
        ] {
            assert!(call(
                &mut editor,
                "scene_components_edit",
                json!({"edits":[{"operation":"add", "object_id":object, "component":component}]}),
            ));
        }
        let replace = |object: &str, id: &str, lists: serde_json::Value| {
            json!({"edits":[{"operation":"replace", "object_id":object,
                "component":timeline(id, lists)}]})
        };
        let stored = |editor: &ComponentWorkspace, id: &str| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::Timeline(timeline) if component.id == id => Some(timeline.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let mut lists = json!({});
        for (list, entry) in [
            (
                "fades",
                json!({"start":1, "end":2, "direction":"out", "color":[1, 1, 1]}),
            ),
            ("effects", json!({"system":"sparks-system", "start":0.5})),
            (
                "timelines",
                json!({"timeline":"inner-timeline", "start":1, "end":3}),
            ),
        ] {
            let before = editor.session.scene().clone();
            lists[list] = json!([entry]);
            assert!(
                call(
                    &mut editor,
                    "scene_components_edit",
                    replace("director", "director-timeline", lists.clone())
                ),
                "{list}"
            );
            assert_ne!(editor.session.scene(), &before);
            editor.command(Action::Undo);
            assert_eq!(editor.session.scene(), &before, "{list}: one Undo step");
            editor.command(Action::Redo);
        }
        let made = stored(&editor, "director-timeline");
        assert_eq!(made.fades[0].color, [1.0; 3]);
        assert_eq!(made.effects[0].end, None, "an effect runs to the end");
        assert_eq!(made.timelines[0].end, Some(3.0));

        // The inner Timeline cannot play the director back, nor a Timeline
        // itself; a fade with a Curve and a missing system are refused.
        let revision = editor.session.revision();
        let back = json!({"timelines":[{"timeline":"director-timeline", "start":0}]});
        assert!(!call(
            &mut editor,
            "scene_components_edit",
            replace("inner", "inner-timeline", back)
        ));
        let itself = json!({"timelines":[{"timeline":"inner-timeline", "start":0}]});
        assert!(!call(
            &mut editor,
            "scene_components_edit",
            replace("inner", "inner-timeline", itself)
        ));
        for invalid in [
            json!({"fades":[{"start":1, "end":2, "ease":"curve"}]}),
            json!({"fades":[{"start":2, "end":2}]}),
            json!({"effects":[{"system":"inner-timeline", "start":0}]}),
            json!({"effects":[{"system":"sparks-system", "start":4}]}),
        ] {
            assert!(
                !call(
                    &mut editor,
                    "scene_components_edit",
                    replace("director", "director-timeline", invalid.clone())
                ),
                "{invalid}"
            );
        }
        assert_eq!(editor.session.revision(), revision);

        // Deleting the sparks takes the effect, as one Undo step.
        let whole = editor.session.scene().clone();
        assert!(call(
            &mut editor,
            "scene_delete",
            json!({"object_id":"sparks"})
        ));
        let left = stored(&editor, "director-timeline");
        assert!(left.effects.is_empty());
        assert_eq!((left.fades.len(), left.timelines.len()), (1, 1));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &whole, "one Undo step");
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }
}
