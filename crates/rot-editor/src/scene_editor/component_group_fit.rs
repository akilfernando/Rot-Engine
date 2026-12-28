//! Fit Group rows for a camera whose target is a Target Group: a switch,
//! then the smallest and largest view, the margin and the damping. A 2D
//! follow fits its vertical size; a perspective Look At its field of view.
use super::component_field;
use super::component_workspace::component_declared_properties::References;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::camera_fit::GroupFit;

/// Whether the object `id` holds a Target Group.
pub(super) fn is_group(references: &References<'_>, id: &str) -> bool {
    references
        .objects
        .iter()
        .find(|object| object.id == id)
        .is_some_and(|object| rot_scene::target_group::group_of(&object.components).is_some())
}

/// What the rows fit: an orthographic size or a perspective field of view.
#[derive(Clone, Copy)]
pub(super) enum Fitted {
    Size,
    FieldOfView,
}

impl Fitted {
    fn range(self) -> (f32, f32) {
        match self {
            Self::Size => GroupFit::SIZE,
            Self::FieldOfView => GroupFit::FOV,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Size => " u",
            Self::FieldOfView => "°",
        }
    }

    /// The limits a new fit starts with, around the camera's own value.
    fn start(self, current: f32) -> GroupFit {
        let (low, high) = self.range();
        // My choice: from the current view to three times it, or for a
        // field of view, to 90 degrees.
        let max = match self {
            Self::Size => (current * 3.0).min(high),
            Self::FieldOfView => current.max(90.0).min(high),
        };
        GroupFit::new(current.clamp(low, high), max.max(current.clamp(low, high)))
    }
}

/// Draw the rows. `current` is the camera's authored size or field of
/// view; `group` says whether the target is a Target Group. Returns whether
/// the fit changed; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    fit: &mut Option<GroupFit>,
    fitted: Fitted,
    current: f32,
    group: bool,
) -> bool {
    let mut on = fit.is_some();
    let toggled = ui_kit::property_row_with_label(ui, Text::CameraFitGroup.plain(), |ui, row| {
        let response = ui
            .checkbox(&mut on, "")
            .labelled_by(row)
            .on_hover_text(Text::CameraFitGroupHint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::CameraFitGroup, response.id);
        response.changed()
    });
    let mut changed = false;
    if toggled {
        *fit = on.then(|| fitted.start(current));
        component_field::note(ui, Text::CameraFitGroup);
        changed = true;
    }
    let Some(value) = fit else {
        return changed;
    };
    let before = *value;
    let (low, high) = fitted.range();
    let suffix = fitted.suffix();
    let rows = [
        (
            Text::CameraFitMin,
            Text::CameraFitMinHint,
            &mut value.min,
            0.05,
            low..=high,
            suffix,
        ),
        (
            Text::CameraFitMax,
            Text::CameraFitMaxHint,
            &mut value.max,
            0.05,
            low..=high,
            suffix,
        ),
        (
            Text::CameraFitMargin,
            Text::CameraFitMarginHint,
            &mut value.margin,
            0.05,
            0.0..=GroupFit::MAX_MARGIN,
            " u",
        ),
        (
            Text::CameraFitDamping,
            Text::CameraFitDampingHint,
            &mut value.damping,
            0.01,
            0.0..=GroupFit::MAX_DAMPING,
            " s",
        ),
    ];
    for (label, tip, number, speed, range, suffix) in rows {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
            component_field::number_with_suffix(ui, number, label, speed, range, suffix)
                .labelled_by(row)
                .on_hover_text(tip.plain());
        });
    }
    // Keep the minimum at or below the maximum: an edit that crosses the
    // other limit is undone.
    if value.min > value.max {
        value.min = before.min;
        value.max = before.max;
    }
    if !group {
        ui.weak(Text::CameraFitNeedsGroup.plain());
    }
    changed || *value != before
}
