//! Inspector rows for a Path: Smooth, Closed and how many points it has.
//! The points are the object's enabled children, in Hierarchy order, so
//! they are moved with the Move tool and reordered in the Hierarchy. Every
//! enabled path is drawn in the Scene view (`component_markers.rs`).
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::path::Path;

pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    path: &mut Path,
    owner: &str,
    objects: &[ObjectNode],
) {
    for (label, hint, value) in [
        (Text::PathSmooth, Text::PathSmoothHint, &mut path.smooth),
        (Text::PathClosed, Text::PathClosedHint, &mut path.closed),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            let response = ui
                .checkbox(value, "")
                .labelled_by(id)
                .on_hover_text(hint.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, label, response.id);
            if response.changed() {
                component_field::note(ui, label);
            }
        });
    }
    let count = point_count(owner, objects);
    ui_kit::property_row(ui, Text::PathPoints.plain(), |ui| {
        ui.label(
            Text::PathPointCount
                .plain()
                .replace("{count}", &count.to_string()),
        )
        .on_hover_text(Text::PathPointsHint.plain());
    });
    if count < 2 {
        ui.colored_label(ui.visuals().warn_fg_color, Text::PathTooShort.plain());
    }
}

/// The enabled direct children of `owner`.
fn point_count(owner: &str, objects: &[ObjectNode]) -> usize {
    objects
        .iter()
        .filter(|object| object.enabled && object.parent.as_deref() == Some(owner))
        .count()
}

const CAMERA_PATH: &str = "camera-path";
const CAMERA_PATH_TARGET: &str = "camera-path-target";

/// A Transform camera's Path rows: the path object, then Position, or a
/// target with its offset and damping. A Path replaces a 2D Follow.
pub(super) fn camera_fields(
    ui: &mut egui::Ui,
    view: &mut rot_scene::component_scene::CameraView,
    references: &super::component_workspace::component_declared_properties::References<'_>,
) -> bool {
    use super::component_chase_camera::{target_field, TargetRow};
    use rot_scene::camera_path::CameraPath;
    use rot_scene::component_scene::{CameraView, TransformLens};
    let CameraView::Transform(lens) = view else {
        return false;
    };
    let current = lens.path().map(|path| path.object.clone());
    let picked = target_field(
        ui,
        TargetRow {
            salt: CAMERA_PATH,
            label: Text::CameraPath,
            hint: Some(Text::CameraPathHint),
            none: true,
        },
        current.as_deref(),
        references,
        false,
    );
    let mut changed = false;
    if picked.cleared && lens.path().is_some() {
        *lens.path_mut() = None;
        changed = true;
    } else if let Some(object) = picked
        .chosen
        .filter(|object| current.as_ref() != Some(object))
    {
        match lens.path_mut() {
            Some(path) => path.object = object,
            slot => *slot = Some(CameraPath::new(object)),
        }
        if let TransformLens::Orthographic(lens) = lens {
            lens.follow = None;
        }
        changed = true;
    }
    if changed {
        component_field::note(ui, Text::CameraPath);
    }
    let Some(path) = lens.path_mut() else {
        return changed;
    };
    let current = path.target.clone();
    let picked = target_field(
        ui,
        TargetRow {
            salt: CAMERA_PATH_TARGET,
            label: Text::CameraPathTarget,
            hint: Some(Text::CameraPathTargetHint),
            none: true,
        },
        current.as_deref(),
        references,
        false,
    );
    let mut target_changed = false;
    if picked.cleared && path.target.is_some() {
        path.target = None;
        target_changed = true;
    } else if let Some(target) = picked
        .chosen
        .filter(|target| current.as_ref() != Some(target))
    {
        path.target = Some(target);
        target_changed = true;
    }
    if target_changed {
        component_field::note(ui, Text::CameraPathTarget);
    }
    changed |= target_changed;
    let before = (path.position, path.offset, path.damping);
    let rows = if path.target.is_some() {
        vec![
            (
                Text::CameraPathOffset,
                Text::CameraPathOffsetHint,
                &mut path.offset,
                -CameraPath::MAX_OFFSET..=CameraPath::MAX_OFFSET,
            ),
            (
                Text::CameraPathDamping,
                Text::CameraPathDampingHint,
                &mut path.damping,
                0.0..=CameraPath::MAX_DAMPING,
            ),
        ]
    } else {
        vec![(
            Text::CameraPathPosition,
            Text::CameraPathPositionHint,
            &mut path.position,
            -CameraPath::MAX_POSITION..=CameraPath::MAX_POSITION,
        )]
    };
    for (label, hint, value, range) in rows {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, value, label, 0.05, range)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    }
    changed || before != (path.position, path.offset, path.damping)
}
