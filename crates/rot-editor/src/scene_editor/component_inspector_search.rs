//! The Inspector's search field (P5B-260): type part of a property's name
//! to see only the rows whose labels contain it. The text stays when the
//! selection changes, so the same property can be compared across objects;
//! clearing the field or Escape brings every row back. The rows are
//! filtered by `ui_kit::filter`.
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui;

#[derive(Default)]
pub(in crate::scene_editor) struct InspectorSearch {
    /// What the field holds.
    pub(in crate::scene_editor) text: String,
    /// What filters the rows. It follows the text, except while a field
    /// inside the Inspector has focus: a field being edited is never
    /// hidden under its cursor.
    applied: String,
    pub(in crate::scene_editor) focus_requested: bool,
    /// Whether a row or card matched on the last frame.
    matched: bool,
}

impl InspectorSearch {
    /// The text the rows are filtered by now.
    pub(in crate::scene_editor) fn applied(&self) -> &str {
        &self.applied
    }

    /// How wide the field is in a header row of `available` points: it
    /// shares the row with the object's name, so nothing below it moves.
    pub(in crate::scene_editor) fn width(available: f32) -> f32 {
        (available * 0.35).clamp(96.0, 220.0)
    }

    /// Draw the field, `width` wide. `panel` is the Inspector's area: focus
    /// inside it, other than on this field, holds the filter as it is.
    pub(in crate::scene_editor) fn show(
        &mut self,
        ui: &mut egui::Ui,
        panel: egui::Rect,
        width: f32,
    ) {
        let response = ui
            .allocate_ui_with_layout(
                egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| ui_kit::search_field(ui, &mut self.text, Text::InspectorSearch.plain()),
            )
            .inner;
        ui_kit::name_control(
            &response,
            egui::Role::SearchInput,
            Text::InspectorSearch.plain(),
            Some(&self.text),
        );
        let response = response.on_hover_text(Text::InspectorSearchTip.plain());
        if std::mem::take(&mut self.focus_requested) {
            response.request_focus();
        }
        let editing = ui
            .memory(|memory| memory.focused())
            .filter(|&id| id != response.id)
            .and_then(|id| ui.ctx().read_response(id))
            .is_some_and(|focused| panel.contains(focused.rect.center()));
        if !editing && self.applied != self.text.trim() {
            self.applied = self.text.trim().to_owned();
            ui.ctx().request_repaint();
        }
    }

    /// Below the header: say so when nothing matched the last frame.
    pub(in crate::scene_editor) fn note(&self, ui: &mut egui::Ui) {
        if !self.applied.is_empty() && !self.matched {
            ui.weak(Text::InspectorSearchEmpty.plain());
        }
    }

    /// After the Inspector drew: whether anything matched.
    pub(in crate::scene_editor) fn finish(&mut self, ctx: &egui::Context, matched: bool) {
        if self.matched != matched {
            self.matched = matched;
            ctx.request_repaint();
        }
    }
}
