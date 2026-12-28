//! Inspector rows for a Force Volume: Size, Force, Force Is Acceleration,
//! Falloff and Drag. The box and an arrow along the push are drawn in the
//! Scene view while its object is selected (`component_markers.rs`).
use super::component_field;
use crate::scene_editor::component_inspector::vector;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::force_volume::ForceVolume;

pub(in crate::scene_editor) fn fields(ui: &mut egui::Ui, volume: &mut ForceVolume) {
    ui_kit::with_row_tip(ui, Some(Text::ForceVolumeSizeHint.plain()), |ui| {
        vector(
            ui,
            Text::ComponentSize,
            &mut volume.size,
            0.05,
            0.01..=ForceVolume::MAX_SIZE,
        )
    });
    ui_kit::with_row_tip(ui, Some(Text::ForceVolumeForceHint.plain()), |ui| {
        vector(
            ui,
            Text::ForceVolumeForce,
            &mut volume.force,
            0.1,
            -ForceVolume::MAX_FORCE..=ForceVolume::MAX_FORCE,
        )
    });
    ui_kit::property_row_with_label(ui, Text::ForceVolumeAcceleration.plain(), |ui, label| {
        let response = ui
            .checkbox(&mut volume.force_is_acceleration, "")
            .labelled_by(label)
            .on_hover_text(Text::ForceVolumeAccelerationHint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::ForceVolumeAcceleration, response.id);
        if response.changed() {
            component_field::note(ui, Text::ForceVolumeAcceleration);
        }
    });
    for (label, hint, value, speed, range) in [
        (
            Text::ForceVolumeFalloff,
            Text::ForceVolumeFalloffHint,
            &mut volume.falloff,
            0.01,
            0.0..=1.0,
        ),
        (
            Text::ForceVolumeDrag,
            Text::ForceVolumeDragHint,
            &mut volume.drag,
            0.05,
            0.0..=ForceVolume::MAX_DRAG,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, value, label, speed, range)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    }
}
