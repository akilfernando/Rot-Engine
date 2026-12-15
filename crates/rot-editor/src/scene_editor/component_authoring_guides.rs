use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_support::authoring_guides::{search, AuthoringGuide, QUERY_LIMIT};

use super::ComponentWorkspace;

pub(super) struct Dialog {
    query: String,
    matches: Vec<&'static AuthoringGuide>,
    focus_search: bool,
}

impl Default for Dialog {
    fn default() -> Self {
        Self {
            query: String::new(),
            matches: search(""),
            focus_search: true,
        }
    }
}

impl ComponentWorkspace {
    // Draw before workspace keyboard routing so Escape belongs to the guide view.
    pub(super) fn show_authoring_guides(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut dialog) = self.authoring_guides.take() else {
            return false;
        };
        let response = egui::Modal::new(egui::Id::unique("component_authoring_guides"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| dialog.content(ui));
        let (path, close) = response.inner;
        // A guide opens in the Documentation window; the dialog is modal and
        // would cover it, so it closes.
        if let Some(path) = path {
            let (page, anchor) = match path.split_once('#') {
                Some((page, anchor)) => (page, Some(anchor)),
                None => (path, None),
            };
            self.documentation.open_at(page, anchor);
            return true;
        }
        if !close && !response.should_close() {
            self.authoring_guides = Some(dialog);
        }
        true
    }
}

impl Dialog {
    fn content(&mut self, ui: &mut egui::Ui) -> (Option<&'static str>, bool) {
        let size = ui.ctx().content_rect().size();
        ui.set_width((size.x - 48.0).clamp(180.0, 600.0));
        ui_kit::dialog_heading(ui, Text::AuthoringGuidesTitle.plain());
        let search_field = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text(Text::AuthoringGuidesSearch.plain())
                .desired_width(f32::INFINITY)
                .char_limit(QUERY_LIMIT),
        );
        let opening = std::mem::take(&mut self.focus_search);
        if opening {
            search_field.request_focus();
        }
        if search_field.changed() {
            self.matches = search(&self.query);
        }
        let results = egui::ScrollArea::vertical()
            .id_salt("authoring_guide_results")
            .max_height((size.y - 140.0).clamp(80.0, 420.0))
            .auto_shrink([false, true]);
        let results = if opening || search_field.changed() {
            results.vertical_scroll_offset(0.0)
        } else {
            results
        };
        let path = results
            .show(ui, |ui| {
                crate::focus::scroll_focus_into_view(ui);
                let mut path = None;
                if self.matches.is_empty() {
                    ui.weak(Text::AuthoringGuidesEmpty.plain());
                }
                for (index, guide) in self.matches.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    let link = ui.link(guide.title);
                    editor_theme::paint_focus_ring(ui, &link);
                    if link.clicked() {
                        path = Some(guide.guide_path);
                    }
                    ui.weak(guide.applicability);
                    ui.label(guide.choice);
                    ui.label(guide.scope);
                    ui.label(guide.check);
                }
                path
            })
            .inner;
        let close = ui.button(Text::AuthoringGuidesClose.plain());
        editor_theme::paint_focus_ring(ui, &close);
        (path, close.clicked())
    }
}
