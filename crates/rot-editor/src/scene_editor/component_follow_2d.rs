//! 2D follow rows for an orthographic Transform camera: Follow Target, then
//! Follow Offset, Dead Zone, Follow Damping, Look Ahead and Level Bounds.
use super::component_chase_camera::{target_field, TargetRow};
use super::component_field;
use super::component_workspace::component_declared_properties::References;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::camera_follow_2d::{CameraFollow2d, FollowBounds};
use rot_scene::component_scene::{CameraView, TransformLens};
use std::ops::RangeInclusive;

const FOLLOW: &str = "camera-follow-2d";

/// The id of one axis of a two-axis row in the last frame, for tests.
#[cfg(test)]
pub(super) fn test_axis(ctx: &egui::Context, label: Text, axis: usize) -> Option<egui::Id> {
    ctx.data(|data| {
        data.get_temp(
            egui::Id::unique("follow-axis")
                .with(label.plain())
                .with(axis),
        )
    })
}

/// A row of two numbers, across and up.
fn axes(
    ui: &mut egui::Ui,
    label: Text,
    hint: Text,
    values: &mut [f32; 2],
    speed: f64,
    range: RangeInclusive<f32>,
) -> bool {
    let before = *values;
    ui.push_id(label.plain(), |ui| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
            ui.horizontal(|ui| {
                let width = ((ui.available_width() - 40.0) / 2.0).max(40.0);
                for (axis, value) in values.iter_mut().enumerate() {
                    let name = [Text::ComponentAxisX, Text::ComponentAxisY][axis].plain();
                    ui.label(name);
                    ui.scope(|ui| {
                        ui.set_max_width(width);
                        let response =
                            component_field::number(ui, value, label, speed, range.clone())
                                .labelled_by(row)
                                .on_hover_text(format!(
                                    "{} {name}. {}",
                                    label.plain(),
                                    hint.plain()
                                ));
                        #[cfg(test)]
                        ui.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("follow-axis")
                                    .with(label.plain())
                                    .with(axis),
                                response.id,
                            )
                        });
                        let _ = response;
                    });
                }
            });
        });
    });
    before != *values
}

/// Draw the rows for an orthographic Transform view. The draft changes in
/// place; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    view: &mut CameraView,
    references: &References<'_>,
) -> bool {
    let CameraView::Transform(TransformLens::Orthographic(lens)) = view else {
        return false;
    };
    let current = lens.follow.as_ref().map(|follow| follow.target.clone());
    let picked = target_field(
        ui,
        TargetRow {
            salt: FOLLOW,
            label: Text::CameraFollowTarget,
            hint: Some(Text::CameraFollowTargetHint),
            none: true,
        },
        current.as_deref(),
        references,
        false,
    );
    let mut changed = false;
    if picked.cleared && lens.follow.is_some() {
        lens.follow = None;
        changed = true;
    } else if let Some(target) = picked
        .chosen
        .filter(|target| current.as_ref() != Some(target))
    {
        match &mut lens.follow {
            Some(follow) => follow.target = target,
            None => lens.follow = Some(CameraFollow2d::new(target)),
        }
        // Look At and Follow do not go together, nor Follow and a Path.
        lens.look_at = None;
        lens.path = None;
        changed = true;
    }
    if changed {
        component_field::note(ui, Text::CameraFollowTarget);
    }
    let adaptive = lens.aspect_ratio.is_none();
    let size = lens.vertical_size;
    let Some(follow) = &mut lens.follow else {
        return changed;
    };
    let max = CameraFollow2d::MAX_OFFSET;
    changed |= axes(
        ui,
        Text::CameraFollowOffset,
        Text::CameraFollowOffsetHint,
        &mut follow.offset,
        0.05,
        -max..=max,
    );
    changed |= axes(
        ui,
        Text::CameraDeadZone,
        Text::CameraDeadZoneHint,
        &mut follow.dead_zone,
        0.05,
        0.0..=max,
    );
    changed |= axes(
        ui,
        Text::CameraFollowDamping,
        Text::CameraFollowDampingHint,
        &mut follow.damping,
        0.01,
        0.0..=CameraFollow2d::MAX_DAMPING,
    );
    let before = follow.look_ahead;
    ui_kit::property_row_with_label(ui, Text::CameraLookAhead.plain(), |ui, row| {
        component_field::number(
            ui,
            &mut follow.look_ahead,
            Text::CameraLookAhead,
            0.01,
            0.0..=CameraFollow2d::MAX_LOOK_AHEAD,
        )
        .labelled_by(row)
        .on_hover_text(Text::CameraLookAheadHint.plain());
    });
    changed |= before != follow.look_ahead;
    let mut bounded = follow.bounds.is_some();
    let toggled =
        ui_kit::property_row_with_label(ui, Text::CameraFollowBounds.plain(), |ui, row| {
            let response = ui
                .checkbox(&mut bounded, "")
                .labelled_by(row)
                .on_hover_text(Text::CameraFollowBoundsHint.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::CameraFollowBounds, response.id);
            response.changed()
        });
    if toggled {
        // My choice of a starting box: 40 by 20 around the world origin.
        follow.bounds = bounded.then_some(FollowBounds {
            min: [-20.0, -10.0],
            max: [20.0, 10.0],
        });
        component_field::note(ui, Text::CameraFollowBounds);
        changed = true;
    }
    if let Some(bounds) = &mut follow.bounds {
        let [low, high] = [bounds.min, bounds.max];
        axes(
            ui,
            Text::CameraBoundsMin,
            Text::CameraBoundsMinHint,
            &mut bounds.min,
            0.05,
            -max..=max,
        );
        axes(
            ui,
            Text::CameraBoundsMax,
            Text::CameraBoundsMaxHint,
            &mut bounds.max,
            0.05,
            -max..=max,
        );
        // Keep min below max: an edit that crosses the other corner is undone.
        for axis in 0..2 {
            if bounds.min[axis] >= bounds.max[axis] {
                bounds.min[axis] = low[axis];
                bounds.max[axis] = high[axis];
            }
        }
        changed |= bounds.min != low || bounds.max != high;
        if adaptive {
            ui.weak(Text::CameraFollowBoundsAdaptive.plain());
        }
    }
    let group = super::component_group_fit::is_group(references, &follow.target);
    changed |= super::component_group_fit::fields(
        ui,
        &mut follow.fit,
        super::component_group_fit::Fitted::Size,
        size,
        group,
    );
    changed
}
