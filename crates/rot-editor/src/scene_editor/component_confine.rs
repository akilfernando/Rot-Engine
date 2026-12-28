//! Confine To rows for a Transform, Third Person Follow or Orbit camera:
//! the object whose box holds the camera, then the box's size. The camera's
//! position never leaves the box in Play; it still looks where it would.
use super::component_chase_camera::{target_field, TargetRow};
use super::component_field;
use super::component_inspector;
use super::component_workspace::component_declared_properties::References;
use crate::strings::Text;
use eframe::egui;
use rot_scene::camera_confine::CameraConfine;
use rot_scene::component_scene::CameraView;

const CONFINE: &str = "camera-confine";

/// Draw the rows for any camera view. The draft changes in place; each
/// change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    view: &mut CameraView,
    references: &References<'_>,
) -> bool {
    let slot = view.confine_mut();
    let current = slot.as_ref().map(|confine| confine.object.clone());
    let picked = target_field(
        ui,
        TargetRow {
            salt: CONFINE,
            label: Text::CameraConfineTo,
            hint: Some(Text::CameraConfineToHint),
            none: true,
        },
        current.as_deref(),
        references,
        false,
    );
    let mut changed = false;
    if picked.cleared && slot.is_some() {
        *slot = None;
        changed = true;
    } else if let Some(object) = picked
        .chosen
        .filter(|object| current.as_ref() != Some(object))
    {
        match slot {
            Some(confine) => confine.object = object,
            None => *slot = Some(Box::new(CameraConfine::new(object))),
        }
        changed = true;
    }
    if changed {
        component_field::note(ui, Text::CameraConfineTo);
    }
    let Some(confine) = slot else {
        return changed;
    };
    let scope = ui.scope(|ui| {
        component_inspector::vector(
            ui,
            Text::CameraConfineSize,
            &mut confine.size,
            0.05,
            0.0..=CameraConfine::MAX_SIZE,
        )
    });
    scope
        .response
        .on_hover_text(Text::CameraConfineSizeHint.plain());
    ui.weak(Text::CameraConfinePlayOnly.plain());
    changed || scope.inner.submit
}
