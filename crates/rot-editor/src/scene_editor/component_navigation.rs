//! Inspector fields for the Nav Agent component.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::navigation::NavAgent;

pub(in crate::scene_editor) fn agent_fields(ui: &mut egui::Ui, value: &mut NavAgent) {
    for (label, field, speed, range) in [
        (
            Text::NavSpeed,
            &mut value.speed,
            0.05,
            0.0..=NavAgent::MAX_SPEED,
        ),
        (
            Text::NavStoppingDistance,
            &mut value.stopping_distance,
            0.01,
            0.0..=1000.0,
        ),
        (Text::ComponentRadius, &mut value.radius, 0.01, 0.05..=100.0),
        (
            Text::ComponentSlopeLimit,
            &mut value.max_slope_degrees,
            0.5,
            0.0..=89.0,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, field, label, speed, range)
                .labelled_by(id)
                .on_hover_text(label.plain());
        });
    }
    ui.checkbox(&mut value.avoidance, Text::NavAvoidance.plain())
        .on_hover_text(Text::NavAvoidanceHelp.plain());
}
