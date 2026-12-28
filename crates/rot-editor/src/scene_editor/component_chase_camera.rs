//! Author the viewpoint of a Camera without changing its priority or output.
use super::component_workspace::component_declared_properties::{ReferenceKind, References};
use super::{combo_focus::ComboFocus, component_field, component_inspector};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{CameraLookAt, CameraView, ThirdPersonFollowView};
use rot_scene::input::{ActionKind, ActionMap};

const MODE: &str = "camera-mode";
const TARGET: &str = "chase-camera-target";
const FRAMING: &str = "chase-camera-framing";

pub(super) fn view_fields(
    ui: &mut egui::Ui,
    view: &mut CameraView,
    references: &References<'_>,
    actions: &ActionMap,
) -> bool {
    // Until a valid target is picked, leave the committed Camera View intact.
    let id = ui.scope_id().with("chase-camera-setup");
    let frame = ui.ctx().cumulative_frame_nr();
    let stamp = (references.revision, frame);
    let mut choosing = ui.is_enabled()
        && ui
            .data_mut(|data| data.remove_temp::<(u64, u64)>(id))
            .is_some_and(|(revision, last)| revision == stamp.0 && frame <= last.saturating_add(1));
    let old_mode = mode(view);
    let (choice, mode_button) = mode_field(ui, old_mode, choosing);
    let mut changed = false;
    let begin =
        choice == Some(Text::CameraThirdPersonFollow) && old_mode != Text::CameraThirdPersonFollow;
    match choice {
        Some(Text::CameraThirdPersonFollow) => choosing = begin,
        Some(Text::CameraTransform) if old_mode != Text::CameraTransform => {
            let fov = match view {
                CameraView::Orbit(view) => view.vertical_fov_degrees,
                CameraView::ThirdPersonFollow(view) => view.vertical_fov_degrees,
                CameraView::Transform(_) => unreachable!(),
            };
            *view = CameraView::transform_perspective(fov);
            component_field::note(ui, Text::CameraMode);
            choosing = false;
            changed = true;
        }
        Some(_) => choosing = false,
        None => {}
    }
    let current = match view {
        CameraView::ThirdPersonFollow(view) => Some(view.target.as_str()),
        _ => None,
    };
    if choosing || current.is_some() {
        let escape = choosing
            && !ui.ctx().text_edit_focused()
            && ui.input(|input| input.key_pressed(egui::Key::Escape));
        let picked = target_field(
            ui,
            TargetRow {
                salt: TARGET,
                label: Text::CameraTarget,
                hint: None,
                none: false,
            },
            current,
            references,
            begin,
        );
        if let Some(target) = picked.chosen {
            if current != Some(target.as_str()) {
                if let CameraView::ThirdPersonFollow(view) = view {
                    view.target = target;
                    component_field::note(ui, Text::CameraTarget);
                } else {
                    *view = CameraView::ThirdPersonFollow(ThirdPersonFollowView::new(target));
                    component_field::note(ui, Text::CameraMode);
                }
                changed = true;
            }
            choosing = false;
        } else if choosing
            && (escape
                || picked.escaped
                || ui_kit::button(ui, Text::ComponentCancel.plain()).clicked())
        {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            choosing = false;
            mode_button.request_focus();
        }
    }
    if choosing {
        ui.data_mut(|data| data.insert_temp(id, stamp));
        return changed;
    }

    let fields_changed = match view {
        CameraView::Transform(_) => {
            let lens = component_inspector::transform_camera_fields(ui, view);
            let look = look_at_fields(ui, view, references);
            let follow = super::component_follow_2d::fields(ui, view, references);
            let path = super::component_path::camera_fields(ui, view, references);
            let confine = super::component_confine::fields(ui, view, references);
            look || follow || lens || path || confine
        }
        CameraView::ThirdPersonFollow(_) => {
            let confine = super::component_confine::fields(ui, view, references);
            let CameraView::ThirdPersonFollow(view) = view else {
                unreachable!()
            };
            let follow = follow_fields(ui, view);
            look_fields(ui, view, actions) || follow || confine
        }
        CameraView::Orbit(_) => {
            let confine = super::component_confine::fields(ui, view, references);
            let CameraView::Orbit(view) = view else {
                unreachable!()
            };
            if let rot_scene::PlayerAnchor::Fixed {
                position: [x, y, z],
            } = view.anchor
            {
                ui_kit::property_row(ui, Text::CameraWorldTarget.plain(), |ui| {
                    ui.label(format!("{x:.3}, {y:.3}, {z:.3}"));
                });
            }
            for (label, value) in [
                (Text::CameraYaw, format!("{:.2}°", view.yaw.to_degrees())),
                (
                    Text::CameraPitch,
                    format!("{:.2}°", view.pitch.to_degrees()),
                ),
                (Text::CameraDistance, format!("{:.3}", view.distance)),
                (
                    Text::CameraVerticalFov,
                    format!("{:.2}°", view.vertical_fov_degrees),
                ),
            ] {
                ui_kit::property_row(ui, label.plain(), |ui| {
                    ui.label(value);
                });
            }
            confine
        }
    };
    changed || fields_changed
}

fn mode(view: &CameraView) -> Text {
    match view {
        CameraView::Transform(_) => Text::CameraTransform,
        CameraView::ThirdPersonFollow(_) => Text::CameraThirdPersonFollow,
        CameraView::Orbit(view) if view.followed_target().is_some() => Text::CameraFollow,
        CameraView::Orbit(_) => Text::CameraFixed,
    }
}

fn mode_field(ui: &mut egui::Ui, current: Text, choosing: bool) -> (Option<Text>, egui::Response) {
    let mut result = None;
    let response = ui_kit::property_row_with_label(ui, Text::CameraMode.plain(), |ui, label| {
        let shown = if choosing {
            Text::CameraThirdPersonFollow
        } else {
            current
        };
        let focus = ComboFocus::capture(ui, MODE);
        let response = egui::ComboBox::from_id_salt(MODE)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(shown.plain())
            .show_ui(ui, |ui| {
                let existing_orbit =
                    matches!(current, Text::CameraFixed | Text::CameraFollow).then_some(current);
                for mode in existing_orbit
                    .into_iter()
                    .chain([Text::CameraTransform, Text::CameraThirdPersonFollow])
                {
                    let item = ui.selectable_label(shown == mode, mode.plain());
                    #[cfg(test)]
                    component_field::remember_test_field(ui, mode, item.id);
                    if item.clicked() {
                        result = Some(mode);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
        focus.restore(ui, &response, result.is_some());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::CameraMode, response.id);
        response
    });
    (result, response)
}

#[derive(Clone, Default)]
struct TargetSearch {
    query: String,
    revision: Option<u64>,
    rows: Vec<usize>,
}

pub(super) struct TargetPick {
    pub(super) chosen: Option<String>,
    escaped: bool,
    /// The None row was picked.
    pub(super) cleared: bool,
}

/// An object picker row: its id salt, label, hover text and whether it
/// offers None.
#[derive(Clone, Copy)]
pub(super) struct TargetRow {
    pub(super) salt: &'static str,
    pub(super) label: Text,
    pub(super) hint: Option<Text>,
    pub(super) none: bool,
}

pub(super) fn target_field(
    ui: &mut egui::Ui,
    row: TargetRow,
    current: Option<&str>,
    references: &References<'_>,
    begin: bool,
) -> TargetPick {
    let mut picked = TargetPick {
        chosen: None,
        escaped: false,
        cleared: false,
    };
    ui_kit::property_row_with_label(ui, row.label.plain(), |ui, label| {
        let title = current
            .map(|id| references.label(ReferenceKind::Object, id).unwrap_or(id))
            .unwrap_or_else(|| {
                if row.none {
                    Text::CameraLookNone.plain()
                } else {
                    Text::CameraChooseTarget.plain()
                }
            });
        let trigger = ui.make_persistent_id(egui::IdSalt::new(row.salt));
        let open = egui::ComboBox::is_open(ui.ctx(), trigger);
        picked.escaped = open && ui.input(|input| input.key_pressed(egui::Key::Escape));
        let focus = ComboFocus::capture(ui, row.salt);
        let response = egui::ComboBox::from_id_salt(row.salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .selected_text(title)
            .show_ui(ui, |ui| {
                let state = trigger.with("search-state");
                let mut search = ui
                    .data_mut(|data| data.remove_temp::<TargetSearch>(state))
                    .filter(|_| open)
                    .unwrap_or_default();
                let field = trigger.with("search");
                // Confirm the first match while the search box has focus. Tab
                // reaches individual results when the query has multiple matches.
                let confirmed = ui.memory(|memory| memory.has_focus(field))
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                let response = ui.add(
                    egui::TextEdit::singleline(&mut search.query)
                        .id(field)
                        .hint_text(Text::ScriptSearchReferences.plain())
                        .desired_width(ui.available_width()),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        response.enabled(),
                        Text::ScriptSearchReferences.plain(),
                    )
                });
                if !open {
                    response.request_focus();
                }
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ScriptSearchReferences, response.id);

                if search.revision != Some(references.revision) || response.changed() {
                    let filter = search.query.to_lowercase();
                    search.rows = references
                        .objects
                        .iter()
                        .enumerate()
                        .filter(|(_, object)| {
                            filter.is_empty()
                                || object.name.to_lowercase().contains(&filter)
                                || object.id.to_ascii_lowercase().contains(&filter)
                        })
                        .map(|(index, _)| index)
                        .collect();
                    search.rows.sort_unstable_by(|&a, &b| {
                        let a = &references.objects[a];
                        let b = &references.objects[b];
                        a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id))
                    });
                    search.revision = Some(references.revision);
                }
                if confirmed {
                    if let Some(&row) = search.rows.first() {
                        picked.chosen = Some(references.objects[row].id.clone());
                        ui.close();
                    }
                }
                if row.none
                    && ui
                        .add(egui::Button::selectable(
                            current.is_none(),
                            Text::CameraLookNone.plain(),
                        ))
                        .clicked()
                {
                    picked.cleared = true;
                    ui.close();
                }

                egui::ScrollArea::vertical()
                    .max_height(10. * ui.spacing().interact_size.y)
                    .show_rows(
                        ui,
                        ui.spacing().interact_size.y,
                        search.rows.len(),
                        |ui, visible| {
                            for &row in &search.rows[visible] {
                                let object = &references.objects[row];
                                if ui
                                    .add(
                                        egui::Button::selectable(
                                            current == Some(&object.id),
                                            &object.name,
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&object.id)
                                    .clicked()
                                {
                                    picked.chosen = Some(object.id.clone());
                                    ui.close();
                                }
                            }
                        },
                    );
                ui.data_mut(|data| data.insert_temp(state, search));
            })
            .response
            .labelled_by(label);
        let response = match row.hint {
            Some(hint) => response.on_hover_text(hint.plain()),
            None => response,
        };
        focus.restore(ui, &response, picked.chosen.is_some() || picked.cleared);
        #[cfg(test)]
        component_field::remember_test_field(ui, row.label, response.id);
        if begin {
            response.request_focus();
        }
    });
    picked
}

const LOOK_AT: &str = "camera-look-at";

/// Look At for a Transform camera: a target, then its offset and damping.
fn look_at_fields(ui: &mut egui::Ui, view: &mut CameraView, references: &References<'_>) -> bool {
    let CameraView::Transform(lens) = view else {
        return false;
    };
    // Fit Group on Look At changes a perspective view's field of view.
    let fov = match lens {
        rot_scene::component_scene::TransformLens::Perspective(lens) => {
            Some(lens.vertical_fov_degrees)
        }
        rot_scene::component_scene::TransformLens::Orthographic(_) => None,
    };
    let current = lens.look_at().map(|look| look.target.clone());
    let picked = target_field(
        ui,
        TargetRow {
            salt: LOOK_AT,
            label: Text::CameraLookAt,
            hint: Some(Text::CameraLookAtHint),
            none: true,
        },
        current.as_deref(),
        references,
        false,
    );
    // Look At and Follow do not go together: choosing one drops the other.
    if picked.chosen.is_some() {
        if let rot_scene::component_scene::TransformLens::Orthographic(lens) = lens {
            lens.follow = None;
        }
    }
    let slot = lens.look_at_mut();
    let mut changed = false;
    if picked.cleared && slot.is_some() {
        *slot = None;
        changed = true;
    } else if let Some(target) = picked
        .chosen
        .filter(|target| current.as_ref() != Some(target))
    {
        match slot {
            Some(look) => look.target = target,
            None => *slot = Some(CameraLookAt::new(target)),
        }
        changed = true;
    }
    if changed {
        component_field::note(ui, Text::CameraLookAt);
    }
    let Some(look) = slot else {
        return changed;
    };
    let scope = ui.scope(|ui| {
        component_inspector::vector(
            ui,
            Text::CameraLookAtOffset,
            &mut look.offset,
            0.05,
            -CameraLookAt::MAX_OFFSET..=CameraLookAt::MAX_OFFSET,
        )
    });
    scope
        .response
        .on_hover_text(Text::CameraLookAtOffsetHint.plain());
    let offset = scope.inner;
    let before = look.damping;
    ui_kit::property_row_with_label(ui, Text::CameraLookAtDamping.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut look.damping,
            Text::CameraLookAtDamping,
            0.01,
            0.0..=CameraLookAt::MAX_DAMPING,
        )
        .labelled_by(label)
        .on_hover_text(Text::CameraLookAtDampingHint.plain());
    });
    let fitted = fov.is_some_and(|fov| {
        let group = super::component_group_fit::is_group(references, &look.target);
        super::component_group_fit::fields(
            ui,
            &mut look.fit,
            super::component_group_fit::Fitted::FieldOfView,
            fov,
            group,
        )
    });
    changed || offset.submit || before != look.damping || fitted
}

fn follow_fields(ui: &mut egui::Ui, view: &mut ThirdPersonFollowView) -> bool {
    let mut changed = false;
    for (label, value, speed, range, suffix, hint) in [
        (
            Text::CameraPivotHeight,
            &mut view.pivot_height,
            0.01,
            ThirdPersonFollowView::PIVOT_HEIGHT,
            " u",
            Text::CameraPivotHeightHint,
        ),
        (
            Text::CameraArmDistance,
            &mut view.arm_distance,
            0.05,
            ThirdPersonFollowView::ARM_DISTANCE,
            " u",
            Text::CameraArmDistanceHint,
        ),
        (
            Text::CameraElevation,
            &mut view.elevation_degrees,
            0.25,
            ThirdPersonFollowView::ELEVATION_DEGREES,
            "°",
            Text::CameraElevationHint,
        ),
        (
            Text::CameraVerticalFov,
            &mut view.vertical_fov_degrees,
            0.25,
            ThirdPersonFollowView::VERTICAL_FOV_DEGREES,
            "°",
            Text::CameraTransformFovHint,
        ),
        (
            Text::CameraProbeRadius,
            &mut view.probe_radius,
            0.01,
            ThirdPersonFollowView::PROBE_RADIUS,
            " u",
            Text::CameraProbeRadiusHint,
        ),
        (
            Text::CameraRecoverySpeed,
            &mut view.recovery_speed,
            0.05,
            ThirdPersonFollowView::RECOVERY_SPEED,
            " u/s",
            Text::CameraRecoverySpeedHint,
        ),
    ] {
        let before = *value;
        ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
            component_field::number_with_suffix(ui, value, label, speed, range, suffix)
                .labelled_by(field_label)
                .on_hover_text(hint.plain());
            if label == Text::CameraArmDistance {
                framing_examples(ui, value, field_label);
            }
        });
        changed |= *value != before;
    }
    changed
}

/// Named arm distances to try beside the field. Choosing one is the same
/// commit as typing its value; choosing the current value changes nothing.
fn framing_examples(ui: &mut egui::Ui, arm_distance: &mut f32, field_label: egui::Id) {
    let examples = ThirdPersonFollowView::FRAMING_EXAMPLES;
    let current = examples
        .iter()
        .find(|example| example.arm_distance == *arm_distance);
    let focus = ComboFocus::capture(ui, FRAMING);
    let mut picked = false;
    let response = egui::ComboBox::from_id_salt(FRAMING)
        .width(ui.available_width())
        .wrap_mode(egui::TextWrapMode::Truncate)
        .selected_text(current.map_or(Text::CameraFramingExamples.plain(), |example| example.name))
        .show_ui(ui, |ui| {
            for example in &examples {
                let item = ui
                    .selectable_label(
                        current == Some(example),
                        format!("{} · {} u", example.name, example.arm_distance),
                    )
                    .on_hover_text(format!("{}\n{}", example.summary, example.trade_off));
                #[cfg(test)]
                ui.data_mut(|data| data.insert_temp(framing_test_id(example.id), item.id));
                if item.clicked() {
                    picked = true;
                    if *arm_distance != example.arm_distance {
                        *arm_distance = example.arm_distance;
                        component_field::note(ui, Text::CameraArmDistance);
                    }
                    ui.close();
                }
            }
        })
        .response
        .labelled_by(field_label)
        .on_hover_text(Text::CameraFramingHint.plain());
    focus.restore(ui, &response, picked);
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::CameraFramingExamples, response.id);
}

#[cfg(test)]
pub(super) fn framing_test_id(example: &str) -> egui::Id {
    egui::Id::unique("camera-framing-test-item").with(example)
}

/// Axis actions and limits the player turns the follow view with.
fn look_fields(ui: &mut egui::Ui, view: &mut ThirdPersonFollowView, actions: &ActionMap) -> bool {
    ui_kit::section_title(ui, Text::CameraPlayerLook.plain());
    let mut changed = false;
    for (label, salt, action) in [
        (
            Text::CameraYawAction,
            "camera-look-yaw-action",
            &mut view.look_yaw_action,
        ),
        (
            Text::CameraPitchAction,
            "camera-look-pitch-action",
            &mut view.look_pitch_action,
        ),
    ] {
        changed |= look_action_field(ui, label, salt, action, actions);
    }
    let (min, max) = (view.pitch_min_degrees, view.pitch_max_degrees);
    for (label, value, speed, range, suffix, hint) in [
        (
            Text::CameraLookSpeed,
            &mut view.look_speed_degrees,
            1.0,
            ThirdPersonFollowView::LOOK_SPEED_DEGREES,
            "°/s",
            Text::CameraLookSpeedHint,
        ),
        (
            Text::CameraPitchMin,
            &mut view.pitch_min_degrees,
            0.25,
            *ThirdPersonFollowView::PITCH_LIMIT_DEGREES.start()..=max,
            "°",
            Text::CameraPitchLimitHint,
        ),
        (
            Text::CameraPitchMax,
            &mut view.pitch_max_degrees,
            0.25,
            min..=*ThirdPersonFollowView::PITCH_LIMIT_DEGREES.end(),
            "°",
            Text::CameraPitchLimitHint,
        ),
        (
            Text::CameraRecenterDelay,
            &mut view.recentre_delay,
            0.05,
            ThirdPersonFollowView::RECENTRE_DELAY,
            " s",
            Text::CameraRecenterDelayHint,
        ),
        (
            Text::CameraRecenterSpeed,
            &mut view.recentre_speed_degrees,
            1.0,
            ThirdPersonFollowView::RECENTRE_SPEED_DEGREES,
            "°/s",
            Text::CameraRecenterSpeedHint,
        ),
    ] {
        let before = *value;
        ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
            component_field::number_with_suffix(ui, value, label, speed, range, suffix)
                .labelled_by(field_label)
                .on_hover_text(hint.plain());
        });
        changed |= *value != before;
    }
    changed
}

fn look_action_field(
    ui: &mut egui::Ui,
    label: Text,
    salt: &str,
    action: &mut Option<String>,
    actions: &ActionMap,
) -> bool {
    let axes = || {
        actions
            .iter()
            .filter(|(_, definition)| matches!(definition.kind, ActionKind::Axis1d { .. }))
    };
    let name = |id: &str| {
        actions
            .get(id)
            .and_then(|action| action.label.clone())
            .unwrap_or_else(|| id.to_owned())
    };
    let mut changed = false;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(
                action
                    .as_deref()
                    .map_or_else(|| Text::CameraLookNone.plain().to_owned(), name),
            )
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(action.is_none(), Text::CameraLookNone.plain())
                    .clicked()
                {
                    changed = action.take().is_some();
                    picked = true;
                    ui.close();
                }
                for (id, _) in axes() {
                    if ui
                        .selectable_label(action.as_deref() == Some(id.as_str()), name(id))
                        .on_hover_text(id)
                        .clicked()
                    {
                        changed = action.as_deref() != Some(id.as_str());
                        *action = Some(id.clone());
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(field_label)
            .on_hover_text(Text::CameraLookActionHint.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
    });
    if changed {
        component_field::note(ui, label);
    }
    if let Some(id) = action.as_deref() {
        if !axes().any(|(axis, _)| axis == id) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Axis {id:?} is unavailable."),
            );
        }
    }
    changed
}
