//! Inspector rows for what breaks: a Joint's Break Force and Break Torque.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::breakable::{DEFAULT_JOINT_LIMIT, MAX_JOINT_LIMIT, MIN_JOINT_LIMIT};

/// A Joint's limits, each a box to tick and, once ticked, its number beside
/// it.
pub(super) fn joint_limits(
    ui: &mut egui::Ui,
    force: &mut Option<f32>,
    torque: &mut Option<f32>,
) -> bool {
    let mut submit = false;
    for (name, tip, unit, limit) in [
        (Text::JointBreakForce, Text::JointBreakForceTip, " N", force),
        (
            Text::JointBreakTorque,
            Text::JointBreakTorqueTip,
            " N m",
            torque,
        ),
    ] {
        ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
            ui_kit::property_row_with_label(ui, name.plain(), |ui, label| {
                let mut on = limit.is_some();
                super::component_inspector::named_checkbox(ui, &mut on, label, name)
                    .on_hover_text(tip.plain());
                if on != limit.is_some() {
                    *limit = on.then_some(DEFAULT_JOINT_LIMIT);
                    submit = true;
                }
                if let Some(limit) = limit {
                    component_field::number_with_suffix(
                        ui,
                        limit,
                        name,
                        10.0,
                        MIN_JOINT_LIMIT..=MAX_JOINT_LIMIT,
                        unit,
                    )
                    .labelled_by(label)
                    .on_hover_text(tip.plain());
                }
            });
        });
    }
    submit
}
