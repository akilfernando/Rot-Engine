//! Right-to-left text as the game draws it, on a row under the field it is
//! typed in, or a warning when no Game Font has its letters. A text without
//! such letters adds nothing.
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_app::game_fonts::GameFonts;
use rot_scene::{
    game_ui::rich,
    localization::direction::{has_right_to_left, is_right_to_left, TextDirection},
};
use std::sync::Arc;

type Set = (Arc<GameFonts>, TextDirection);

fn fonts_id() -> egui::Id {
    egui::Id::unique("rot-text-preview-fonts")
}

/// The project's Game Fonts and the way a text starts, for the previews
/// drawn after this.
pub(in crate::scene_editor) fn set_fonts(
    ctx: &egui::Context,
    fonts: Arc<GameFonts>,
    direction: TextDirection,
) {
    ctx.data_mut(|data| data.insert_temp(fonts_id(), (fonts, direction)));
}

/// A field's font for a right-to-left text: the project's, as the editor's own
/// has no such letters. `wanted` asks for it while the field is still empty.
pub(in crate::scene_editor) fn field_font(
    ui: &egui::Ui,
    text: &str,
    wanted: bool,
) -> egui::FontSelection {
    let fonts = ui.data(|data| data.get_temp::<Set>(fonts_id()));
    match fonts {
        Some((fonts, _)) if (wanted || has_right_to_left(text)) && !fonts.is_empty() => {
            let size = egui::TextStyle::Body.resolve(ui.style()).size;
            egui::FontId::new(size, fonts.family(ui.ctx())).into()
        }
        _ => egui::FontSelection::Default,
    }
}

fn no_font(ui: &mut egui::Ui) {
    ui_kit::status_warning(ui, Text::GameTextNoFont.plain())
        .on_hover_text(Text::GameTextNoFontHint.plain());
}

/// The preview of a Canvas text, in the Game Font at the path `font` or in
/// the whole list for an empty path.
pub(in crate::scene_editor) fn show(ui: &mut egui::Ui, text: &str, font: &str) {
    let direction = ui.data(|data| data.get_temp::<Set>(fonts_id()));
    let direction = direction.map_or(TextDirection::Automatic, |(_, set)| set);
    show_in(ui, text, font, direction);
}

/// The preview of an Input Field's text, which starts by its first letter.
pub(in crate::scene_editor) fn typed(ui: &mut egui::Ui, text: &str, font: &str) {
    show_in(ui, text, font, TextDirection::Automatic);
}

/// [`show`] for a text that starts one way.
pub(in crate::scene_editor) fn show_in(
    ui: &mut egui::Ui,
    text: &str,
    font: &str,
    direction: TextDirection,
) {
    if !has_right_to_left(text) {
        return;
    }
    let (fonts, _) = ui
        .data(|data| data.get_temp::<Set>(fonts_id()))
        .unwrap_or_default();
    // The built-in font has no right-to-left letters.
    if fonts.is_empty() {
        no_font(ui);
        return;
    }
    let family = fonts.family(ui.ctx());
    if family == egui::FontFamily::Proportional {
        // The fonts are ready in the next pass.
        ui.ctx().request_repaint();
        return;
    }
    let family = fonts.family_for(ui.ctx(), font).unwrap_or(family);
    let font = egui::FontId::new(egui::TextStyle::Body.resolve(ui.style()).size * 1.2, family);
    let missing = ui.fonts_mut(|fonts| {
        text.chars()
            .any(|c| is_right_to_left(c) && c.is_alphabetic() && !fonts.has_glyph(&font, c))
    });
    if missing {
        no_font(ui);
        return;
    }
    ui_kit::property_row_with_label(ui, Text::GameTextPreview.plain(), |ui, label| {
        let width = ui.available_width();
        let color = ui.visuals().text_color();
        let job = |halign| {
            let mut job =
                egui::text::LayoutJob::simple(text.to_owned(), font.clone(), color, width);
            job.halign = halign;
            job
        };
        let mut laid = rot_app::bidi_text::lay_out(ui.ctx(), job(egui::Align::LEFT), direction);
        let right = laid.is_right_to_left();
        if right {
            laid = rot_app::bidi_text::lay_out(ui.ctx(), job(egui::Align::RIGHT), direction);
        }
        let size = egui::vec2(width, laid.galley.size().y);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        let at = if right {
            rect.right_top()
        } else {
            rect.left_top()
        };
        ui.painter().galley(at, laid.galley, color);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
        response
            .labelled_by(label)
            .on_hover_text(Text::GameTextPreviewHint.plain());
    });
}

/// [`show`] for a Text's caption: without its tags when it has Rich Text on.
pub(in crate::scene_editor) fn caption(ui: &mut egui::Ui, text: &str, rich: bool, font: &str) {
    match rich::parse(text) {
        Ok(runs) if rich && has_right_to_left(text) => {
            let plain: String = runs.iter().map(|run| run.text.as_str()).collect();
            show(ui, &plain, font);
        }
        _ => show(ui, text, font),
    }
}

#[cfg(test)]
#[path = "component_text_preview_tests.rs"]
mod tests;
