//! Inspector controls for a state's motion and event markers.
use super::{
    combo_focus::ComboFocus, component_field, component_inspector::sanitize_animator_name,
};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{AnimatorBlendChild, AnimatorBlendTree, AnimatorEvent, AnimatorState};

pub(super) type ClipChoice = (String, String, f32);

pub(super) fn picker(
    ui: &mut egui::Ui,
    salt: &str,
    label: Text,
    current: &str,
    draw: impl FnOnce(&mut egui::Ui) -> bool,
) {
    picker_with_hint(ui, salt, label, current, None, draw);
}

pub(super) fn picker_with_hint(
    ui: &mut egui::Ui,
    salt: &str,
    label: Text,
    current: &str,
    hint: Option<Text>,
    draw: impl FnOnce(&mut egui::Ui) -> bool,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, salt);
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(current)
            .truncate()
            .width(ui.available_width())
            .show_ui(ui, draw);
        focus.restore(ui, &response.response, response.inner.unwrap_or(false));
        let response = response.response.labelled_by(label);
        if let Some(hint) = hint {
            response.on_hover_ui(|ui| {
                ui.label(current);
                ui.label(hint.plain());
            });
        } else {
            response.on_hover_text(current);
        }
    });
}

pub(super) fn option(ui: &mut egui::Ui, selected: bool, name: impl Into<egui::WidgetText>) -> bool {
    if ui.selectable_label(selected, name).clicked() {
        ui.close();
        true
    } else {
        false
    }
}

fn clip_name<'a>(clips: &'a [ClipChoice], id: &'a str) -> &'a str {
    clips
        .iter()
        .find(|(_, clip, _)| clip == id)
        .map_or(id, |(name, _, _)| name)
}

pub(super) fn clip_picker<'a>(
    ui: &mut egui::Ui,
    id: &str,
    clips: &'a [ClipChoice],
) -> Option<&'a str> {
    let current = clips
        .iter()
        .find(|(_, clip, _)| clip == id)
        .map(|(name, _, duration)| format!("{name} ({duration:.2} s)"));
    let mut changed = None;
    picker(
        ui,
        "motion_clip",
        Text::Clip,
        current.as_deref().unwrap_or(id),
        |ui| {
            for (name, clip, duration) in clips {
                if option(ui, id == clip, format!("{name} ({duration:.2} s)")) {
                    changed = (id != clip).then_some(clip.as_str());
                    return true;
                }
            }
            false
        },
    );
    changed
}

pub(super) fn fields(
    ui: &mut egui::Ui,
    state: &mut AnimatorState,
    parameters: &[&str],
    parameter_defaults: &std::collections::BTreeMap<&str, f32>,
    clips: &[ClipChoice],
) -> bool {
    let tree = state.blend.is_some();
    let single_clip = tree.then(|| single_clip_motion(state)).flatten();
    let mut motion_change = None;
    picker(
        ui,
        "motion",
        Text::AnimatorMotion,
        if tree {
            Text::AnimatorBlendTree
        } else {
            Text::Clip
        }
        .plain(),
        |ui| {
            let clip = ui
                .add_enabled(
                    !tree || single_clip.is_some(),
                    egui::Button::selectable(!tree, Text::Clip.plain()),
                )
                .on_disabled_hover_text(Text::AnimatorClipConversionEvents.plain());
            if clip.clicked() {
                motion_change = tree.then_some(false);
                ui.close();
                return true;
            }
            let blocked = if tree {
                None
            } else if parameters.is_empty() {
                Some(Text::AnimatorBlendNeedsParameter)
            } else if clips.is_empty() {
                Some(Text::AnimatorBlendNeedsClips)
            } else {
                None
            };
            let response = ui.add_enabled(
                blocked.is_none(),
                egui::Button::selectable(tree, Text::AnimatorBlendTree.plain()),
            );
            if let Some(blocked) = blocked {
                response.on_disabled_hover_text(blocked.plain());
            } else if response.clicked() {
                motion_change = (!tree).then_some(true);
                ui.close();
                return true;
            }
            false
        },
    );

    let mut changed = motion_change.is_some();
    match motion_change {
        Some(true) => {
            let first = clips
                .iter()
                .find(|(_, id, _)| *id == state.clip)
                .unwrap_or(&clips[0]);
            let second = clips
                .iter()
                .find(|(_, id, _)| *id != first.1)
                .unwrap_or(first);
            state.blend = Some(AnimatorBlendTree {
                parameter: parameters[0].into(),
                parameter_y: None,
                children: vec![
                    AnimatorBlendChild {
                        clip: first.1.clone(),
                        threshold: 0.0,
                        threshold_y: 0.0,
                    },
                    AnimatorBlendChild {
                        clip: second.1.clone(),
                        threshold: 1.0,
                        threshold_y: 0.0,
                    },
                ],
            });
        }
        Some(false) => {
            state.clip = single_clip
                .expect("single-clip motion is available")
                .to_owned();
            state.blend = None;
        }
        None => {}
    }
    if let Some(blend) = &mut state.blend {
        changed |= blend_fields(ui, blend, &state.events, parameters, clips);
        if blend.parameter_y.is_some() {
            let default = |name: Option<&str>| {
                name.and_then(|name| parameter_defaults.get(name).copied())
                    .unwrap_or_default()
            };
            let defaults = [
                default(Some(&blend.parameter)),
                default(blend.parameter_y.as_deref()),
            ];
            super::component_animator_blend_pad::pad(ui, &state.name, blend, defaults, |id| {
                clip_name(clips, id).to_owned()
            });
        }
    } else if let Some(clip) = clip_picker(ui, &state.clip, clips) {
        replace_event_clip(&mut state.events, &state.clip, clip);
        state.clip = clip.into();
        changed = true;
    }
    event_fields(ui, state, clips);
    changed
}

fn single_clip_motion(state: &AnimatorState) -> Option<&str> {
    let blend = state.blend.as_ref()?;
    let mut event_clips = state
        .events
        .iter()
        .filter_map(|event| event.clip.as_deref());
    if let Some(clip) = event_clips.next() {
        return event_clips.all(|other| other == clip).then_some(clip);
    }
    blend
        .children
        .iter()
        .find(|child| child.clip == state.clip)
        .or_else(|| blend.children.first())
        .map(|child| child.clip.as_str())
}

fn replace_event_clip(events: &mut [AnimatorEvent], before: &str, clip: &str) {
    for event in events {
        if event.clip.as_deref() == Some(before) {
            event.clip = Some(clip.into());
        }
    }
}

fn blend_fields(
    ui: &mut egui::Ui,
    blend: &mut AnimatorBlendTree,
    events: &[AnimatorEvent],
    parameters: &[&str],
    clips: &[ClipChoice],
) -> bool {
    let mut parameter_change = None;
    picker(
        ui,
        "blend_parameter",
        Text::AnimatorBlendParameter,
        &blend.parameter,
        |ui| {
            for &name in parameters {
                if option(ui, blend.parameter == name, name) {
                    parameter_change = Some(name);
                    return true;
                }
            }
            false
        },
    );
    if let Some(parameter) = parameter_change {
        parameter.clone_into(&mut blend.parameter);
    }
    let mut changed = parameter_y_field(ui, blend, parameters);
    let two = blend.parameter_y.is_some();

    let mut remove = None;
    let mut clip_change = None;
    let mut threshold_change = None;
    let mut position_change = None;
    for (index, row) in blend.children.iter().enumerate() {
        ui.push_id(("blend_child", index), |ui| {
            ui.group(|ui| {
                let referenced = events
                    .iter()
                    .any(|event| event.clip.as_deref() == Some(&row.clip))
                    && !has_other_child(blend, index);
                let response =
                    ui.add_enabled_ui(!referenced, |ui| clip_picker(ui, &row.clip, clips));
                response
                    .response
                    .on_disabled_hover_text(Text::AnimatorBlendChildInUse.plain());
                if let Some(id) = response.inner {
                    clip_change = Some((index, id));
                }
                if two {
                    let blocked = removal_blocked(blend, referenced);
                    if let Some(position) = position_fields(ui, blend, index, blocked, &mut remove)
                    {
                        position_change = Some((index, position));
                    }
                    return;
                }
                let mut threshold = row.threshold;
                ui_kit::property_row_with_label(
                    ui,
                    Text::AnimatorBlendThreshold.plain(),
                    |ui, label| {
                        component_field::number(
                            ui,
                            &mut threshold,
                            Text::AnimatorBlendThreshold,
                            0.05,
                            threshold_bounds(&blend.children, index),
                        )
                        .labelled_by(label);
                        remove_button(ui, removal_blocked(blend, referenced), index, &mut remove);
                    },
                );
                if threshold != row.threshold {
                    threshold_change = Some((index, threshold));
                }
            });
        });
    }

    changed |= clip_change.is_some() || remove.is_some();
    if let Some((index, id)) = clip_change {
        blend.children[index].clip = id.into();
    }
    if let Some((index, threshold)) = threshold_change {
        blend.children[index].threshold = threshold;
    }
    if let Some((index, [x, y])) = position_change {
        blend.children[index].threshold = x;
        blend.children[index].threshold_y = y;
    }
    if let Some(index) = remove {
        blend.children.remove(index);
    }
    if two {
        if ui
            .add_enabled(
                !clips.is_empty(),
                egui::Button::new(Text::AnimatorBlendAddChild.plain()),
            )
            .clicked()
        {
            let choice = clips
                .iter()
                .find(|(_, id, _)| blend.children.iter().all(|child| child.clip != *id))
                .unwrap_or(&clips[0]);
            let [threshold, threshold_y] = spare_position(&blend.children);
            blend.children.push(AnimatorBlendChild {
                clip: choice.1.clone(),
                threshold,
                threshold_y,
            });
            changed = true;
        }
        return changed;
    }
    let next_threshold = spare_threshold(&blend.children);
    if ui
        .add_enabled(
            !clips.is_empty() && next_threshold.is_some(),
            egui::Button::new(Text::AnimatorBlendAddChild.plain()),
        )
        .clicked()
    {
        let choice = clips
            .iter()
            .find(|(_, id, _)| blend.children.iter().all(|child| child.clip != *id))
            .unwrap_or(&clips[0]);
        let threshold = next_threshold.expect("available threshold");
        let index = blend
            .children
            .partition_point(|child| child.threshold < threshold);
        blend.children.insert(
            index,
            AnimatorBlendChild {
                clip: choice.1.clone(),
                threshold,
                threshold_y: 0.0,
            },
        );
        changed = true;
    }

    changed
}

fn removal_blocked(blend: &AnimatorBlendTree, referenced: bool) -> Option<Text> {
    if blend.children.len() <= 2 {
        Some(Text::AnimatorBlendMinimumChildren)
    } else if referenced {
        Some(Text::AnimatorBlendChildInUse)
    } else {
        None
    }
}

fn remove_button(
    ui: &mut egui::Ui,
    blocked: Option<Text>,
    index: usize,
    remove: &mut Option<usize>,
) {
    let response = ui
        .add_enabled(blocked.is_none(), egui::Button::new("×"))
        .on_hover_text(Text::AnimatorBlendRemoveChild.plain());
    if let Some(blocked) = blocked {
        response.on_disabled_hover_text(blocked.plain());
    } else if response.clicked() {
        *remove = Some(index);
    }
}

/// **Parameter Y**: None keeps a one-parameter tree. Choosing a parameter
/// keeps each threshold as the clip's X position; choosing None again puts
/// the clips back in threshold order and drops their Y positions.
fn parameter_y_field(
    ui: &mut egui::Ui,
    blend: &mut AnimatorBlendTree,
    parameters: &[&str],
) -> bool {
    let none = Text::AnimatorBlendNoParameterY.plain();
    let current = blend.parameter_y.as_deref();
    let mut selection = None;
    picker_with_hint(
        ui,
        "blend_parameter_y",
        Text::AnimatorBlendParameterY,
        current.unwrap_or(none),
        Some(Text::AnimatorBlendParameterYTip),
        |ui| {
            if option(ui, current.is_none(), none) {
                selection = Some(None);
                return true;
            }
            for &name in parameters {
                if option(ui, current == Some(name), name) {
                    selection = Some(Some(name));
                    return true;
                }
            }
            false
        },
    );
    let Some(selection) = selection.filter(|selection| *selection != current) else {
        return false;
    };
    match selection {
        Some(name) => blend.parameter_y = Some(name.into()),
        None => {
            blend.parameter_y = None;
            blend
                .children
                .sort_by(|a, b| a.threshold.total_cmp(&b.threshold));
            let mut previous = f32::NEG_INFINITY;
            for child in &mut blend.children {
                child.threshold_y = 0.0;
                if child.threshold <= previous {
                    child.threshold = previous.next_up();
                }
                previous = child.threshold;
            }
        }
    }
    component_field::note(ui, Text::AnimatorBlendParameterY);
    true
}

/// **Position X** and **Position Y** of one clip in a two-parameter tree.
/// A position another clip has is not taken.
fn position_fields(
    ui: &mut egui::Ui,
    blend: &AnimatorBlendTree,
    index: usize,
    blocked: Option<Text>,
    remove: &mut Option<usize>,
) -> Option<[f32; 2]> {
    let row = &blend.children[index];
    let mut position = [row.threshold, row.threshold_y];
    for (axis, label) in [Text::AnimatorBlendPositionX, Text::AnimatorBlendPositionY]
        .into_iter()
        .enumerate()
    {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, text| {
            let response =
                component_field::number(ui, &mut position[axis], label, 0.05, f32::MIN..=f32::MAX)
                    .labelled_by(text);
            #[cfg(test)]
            component_field::remember_test_field(ui, label, response.id);
            #[cfg(not(test))]
            drop(response);
            if axis == 1 {
                remove_button(ui, blocked, index, remove);
            }
        });
    }
    let taken =
        blend.children.iter().enumerate().any(|(other, child)| {
            other != index && [child.threshold, child.threshold_y] == position
        });
    // A refused position keeps its note until the row's next accepted edit.
    let refused_id = ui.make_persistent_id("blend_position_refused");
    let changed = position != [row.threshold, row.threshold_y];
    if taken {
        ui.data_mut(|data| data.insert_temp(refused_id, true));
    } else if changed {
        ui.data_mut(|data| data.remove::<bool>(refused_id));
    }
    if ui.data(|data| data.get_temp::<bool>(refused_id).unwrap_or(false)) {
        ui.weak(Text::AnimatorBlendPositionTaken.plain());
    }
    (changed && !taken).then_some(position)
}

/// A free position for a new clip: the first of a ring around the origin
/// that no clip has, or past the clip furthest along X.
fn spare_position(children: &[AnimatorBlendChild]) -> [f32; 2] {
    let taken = |p: [f32; 2]| {
        children
            .iter()
            .any(|child| [child.threshold, child.threshold_y] == p)
    };
    [
        [0.0, 0.0],
        [0.0, 1.0],
        [0.0, -1.0],
        [-1.0, 0.0],
        [1.0, 0.0],
        [-1.0, 1.0],
        [1.0, 1.0],
        [-1.0, -1.0],
        [1.0, -1.0],
    ]
    .into_iter()
    .find(|p| !taken(*p))
    .unwrap_or_else(|| {
        let x = children
            .iter()
            .map(|child| child.threshold)
            .fold(0.0, f32::max);
        [x + 1.0, 0.0]
    })
}

fn has_other_child(blend: &AnimatorBlendTree, index: usize) -> bool {
    blend
        .children
        .iter()
        .enumerate()
        .any(|(other, child)| other != index && child.clip == blend.children[index].clip)
}

fn threshold_bounds(
    children: &[AnimatorBlendChild],
    index: usize,
) -> std::ops::RangeInclusive<f32> {
    let min = index
        .checked_sub(1)
        .map_or(f32::MIN, |previous| children[previous].threshold.next_up());
    let max = children
        .get(index + 1)
        .map_or(f32::MAX, |next| next.threshold.next_down());
    min..=max
}

fn spare_threshold(children: &[AnimatorBlendChild]) -> Option<f32> {
    let last = children.last()?.threshold;
    let next = (last + 1.0).max(last.next_up());
    if next.is_finite() {
        return Some(next);
    }
    let previous = children.first()?.threshold.next_down();
    if previous.is_finite() {
        return Some(previous);
    }
    children.windows(2).find_map(|pair| {
        let next = pair[0].threshold.next_up();
        (next < pair[1].threshold).then_some(next)
    })
}

fn event_fields(ui: &mut egui::Ui, state: &mut AnimatorState, clips: &[ClipChoice]) {
    let blend = state.blend.as_ref();
    egui::CollapsingHeader::new(format!(
        "{} ({})",
        Text::AnimatorEvents.plain(),
        state.events.len()
    ))
    .id_salt("motion_events")
    .show(ui, |ui| {
        let mut remove = None;
        for (index, event) in state.events.iter_mut().enumerate() {
            ui.push_id(("motion_event", index), |ui| {
                ui.group(|ui| {
                    ui_kit::property_row_with_label(
                        ui,
                        Text::AnimatorEventName.plain(),
                        |ui, label| {
                            let mut name = event.name.clone();
                            let width = (ui.available_width()
                                - ui_kit::tokens::MIN_HIT
                                - ui_kit::tokens::SPACE_XS
                                - ui.spacing().item_spacing.x)
                                .max(0.0);
                            let response = component_field::text(ui, &mut name, |edit| {
                                edit.desired_width(width).clip_text(true)
                            })
                            .labelled_by(label);
                            if name != event.name {
                                event.name = sanitize_animator_name(&name, &event.name);
                            }
                            if ui_kit::icon_button(
                                ui,
                                "×",
                                Text::AnimatorRemoveEvent.plain(),
                                None,
                                false,
                            )
                            .clicked()
                            {
                                remove = Some(index);
                            }
                            response
                        },
                    );
                    ui_kit::property_row_with_label(
                        ui,
                        Text::AnimatorEventTime.plain(),
                        |ui, label| {
                            component_field::number(
                                ui,
                                &mut event.time,
                                Text::AnimatorEventTime,
                                0.01,
                                0.0..=1.0,
                            )
                            .labelled_by(label)
                        },
                    );
                    if let Some(blend) = blend {
                        let any = Text::AnimatorEventAnyClip.plain();
                        let current = event.clip.as_deref();
                        let selected = current.map_or(any, |id| clip_name(clips, id));
                        let mut choice = None;
                        picker(ui, "event_clip", Text::Clip, selected, |ui| {
                            if option(ui, current.is_none(), any) {
                                choice = Some(None);
                                return true;
                            }
                            let mut shown = std::collections::BTreeSet::new();
                            for child in &blend.children {
                                if shown.insert(&child.clip)
                                    && option(
                                        ui,
                                        current == Some(&child.clip),
                                        clip_name(clips, &child.clip),
                                    )
                                {
                                    choice = Some(Some(child.clip.clone()));
                                    return true;
                                }
                            }
                            false
                        });
                        if let Some(clip) = choice {
                            event.clip = clip;
                        }
                    }
                });
            });
        }
        if let Some(index) = remove {
            state.events.remove(index);
        }
        if ui.button(Text::AnimatorAddEvent.plain()).clicked() {
            state.events.push(AnimatorEvent {
                name: Text::AnimatorDefaultEvent.plain().into(),
                time: 0.5,
                clip: None,
            });
        }
    });
}
