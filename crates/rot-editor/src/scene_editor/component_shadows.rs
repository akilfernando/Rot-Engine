//! Inspector controls for per-object shadow casting and shadow softness.
use super::combo_focus::ComboFocus;
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::CastShadows;

pub(super) fn cast_shadows_label(mode: CastShadows) -> Text {
    match mode {
        CastShadows::On => Text::CastShadowsOn,
        CastShadows::Off => Text::CastShadowsOff,
        CastShadows::ShadowsOnly => Text::CastShadowsOnly,
    }
}

/// The Mesh Renderer's **Cast Shadows** dropdown.
pub(super) fn cast_shadows_field(ui: &mut egui::Ui, mode: &mut CastShadows) -> bool {
    let before = *mode;
    ui_kit::property_row_with_label(ui, Text::CastShadows.plain(), |ui, label| {
        let salt = "mesh-cast-shadows";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let combo = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(cast_shadows_label(*mode).plain())
            .show_ui(ui, |ui| {
                for choice in CastShadows::ALL {
                    if ui
                        .selectable_value(mode, choice, cast_shadows_label(choice).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, chosen);
        combo
            .response
            .labelled_by(label)
            .on_hover_text(Text::CastShadowsHint.plain());
    });
    if before != *mode {
        component_field::note(ui, Text::CastShadows);
    }
    before != *mode
}
