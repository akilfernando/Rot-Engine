//! Inspector rows for what breaks: a Joint's Break Force and Break Torque,
//! and a Breakable.
use super::component_field;
use super::component_workspace::component_declared_properties::{
    reference_field, ReferenceKind, References, Reveal,
};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::breakable::{Breakable, DEFAULT_JOINT_LIMIT, MAX_JOINT_LIMIT, MIN_JOINT_LIMIT};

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
                let ticked = super::component_inspector::named_checkbox(ui, &mut on, label, name)
                    .on_hover_text(tip.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, name, ticked.id);
                if ticked.changed() {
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

/// Strength, Pieces, Carry Speed and Pieces Last. Returns the prefab to show
/// in Assets.
pub(super) fn fields(
    ui: &mut egui::Ui,
    breakable: &mut Breakable,
    references: &References<'_>,
) -> Option<Reveal> {
    strength(ui, breakable);
    let tip = Some(Text::BreakablePiecesTip.plain());
    let (chosen, reveal, _) = ui_kit::with_row_tip(ui, tip, |ui| {
        ui_kit::property_row_with_label(ui, Text::BreakablePieces.plain(), |ui, label| {
            reference_field(
                ui,
                (Text::BreakablePieces.plain(), label),
                ReferenceKind::Prefab,
                breakable.pieces.as_deref(),
                references,
                false,
            )
        })
    });
    if let Some(pieces) = chosen {
        breakable.pieces = pieces;
        component_field::note(ui, Text::BreakablePieces);
    }
    after(ui, breakable);
    reveal
}

/// What Play can change: everything but the prefab, which a build carries.
pub(super) fn numbers(ui: &mut egui::Ui, breakable: &mut Breakable) {
    strength(ui, breakable);
    after(ui, breakable);
}

fn strength(ui: &mut egui::Ui, breakable: &mut Breakable) {
    let tip = Text::BreakableStrengthTip.plain();
    ui_kit::with_row_tip(ui, Some(tip), |ui| {
        ui_kit::property_row_with_label(ui, Text::BreakableStrength.plain(), |ui, label| {
            component_field::number_with_suffix(
                ui,
                &mut breakable.strength,
                Text::BreakableStrength,
                0.1,
                0.0..=Breakable::MAX_STRENGTH,
                " N s",
            )
            .labelled_by(label)
            .on_hover_text(tip);
        });
    });
}

fn after(ui: &mut egui::Ui, breakable: &mut Breakable) {
    let tip = Text::BreakableCarrySpeedTip.plain();
    ui_kit::with_row_tip(ui, Some(tip), |ui| {
        ui_kit::property_row_with_label(ui, Text::BreakableCarrySpeed.plain(), |ui, label| {
            let ticked = super::component_inspector::named_checkbox(
                ui,
                &mut breakable.carry_speed,
                label,
                Text::BreakableCarrySpeed,
            )
            .on_hover_text(tip);
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::BreakableCarrySpeed, ticked.id);
            if ticked.changed() {
                component_field::note(ui, Text::BreakableCarrySpeed);
            }
        });
    });
    let tip = Text::BreakablePiecesLastTip.plain();
    ui_kit::with_row_tip(ui, Some(tip), |ui| {
        ui_kit::property_row_with_label(ui, Text::BreakablePiecesLast.plain(), |ui, label| {
            component_field::number_with_suffix(
                ui,
                &mut breakable.pieces_last,
                Text::BreakablePiecesLast,
                0.1,
                0.0..=Breakable::MAX_LAST,
                " s",
            )
            .labelled_by(label)
            .on_hover_text(tip);
        });
    });
}
