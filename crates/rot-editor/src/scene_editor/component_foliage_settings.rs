//! The Foliage Inspector's draw settings: Draw Distance and Wind Response.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::foliage::{Foliage, DRAW_DISTANCE_RANGE};
use rot_scene::wind::RESPONSE_RANGE;

/// The Draw Distance a ticked box starts from, in metres.
const FIRST_DRAW_DISTANCE: f32 = 100.0;

pub(in crate::scene_editor) fn fields(ui: &mut egui::Ui, foliage: &mut Foliage) {
    let label = Text::FoliageDrawDistance;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        ui.horizontal(|ui| {
            let mut on = foliage.draw_distance.is_some();
            if ui
                .checkbox(&mut on, "")
                .labelled_by(id)
                .on_hover_text(Text::FoliageDrawDistanceHint.plain())
                .changed()
            {
                foliage.draw_distance = on.then_some(FIRST_DRAW_DISTANCE);
                component_field::note(ui, label);
            }
            if let Some(metres) = &mut foliage.draw_distance {
                component_field::number_with_suffix(
                    ui,
                    metres,
                    label,
                    1.0,
                    *DRAW_DISTANCE_RANGE.start()..=*DRAW_DISTANCE_RANGE.end(),
                    " m",
                )
                .labelled_by(id)
                .on_hover_text(Text::FoliageDrawDistanceHint.plain());
            }
        });
    });
    let label = Text::FoliageWindResponse;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut foliage.wind_response,
            label,
            0.01,
            *RESPONSE_RANGE.start()..=*RESPONSE_RANGE.end(),
        )
        .labelled_by(id)
        .on_hover_text(Text::FoliageWindResponseHint.plain());
    });
}
