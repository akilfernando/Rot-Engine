//! **Help → Documentation**: the creator guide and the Lua and Visual Script
//! references in a window, searchable and readable offline. Links between
//! embedded pages open in the window at their heading; examples, crates and
//! other repository files open on GitHub in the browser.

mod markdown;
#[cfg(test)]
mod tests;

use crate::{
    editor_theme,
    strings::Text,
    ui_kit::{self, tokens::*},
};
use eframe::egui::{self, text::LayoutJob, TextFormat};
use rot_support::docs::{self, Hit, Link, PAGES};

/// Width of the contents and results list.
const LIST_WIDTH: f32 = 240.0;

pub(crate) struct Documentation {
    open: bool,
    query: String,
    hits: Vec<Hit>,
    /// The page in view, an index into [`PAGES`].
    page: usize,
    /// The section last opened, for Open on GitHub and the selected result.
    section: Option<usize>,
    /// Pages parsed so far; each is parsed once.
    parsed: Vec<Option<markdown::Page>>,
    /// The width pages were last drawn at.
    page_width: Option<f32>,
    /// The heading to scroll to the top on the next frame.
    jump: Option<usize>,
    focus_search: bool,
    search_focused: bool,
    /// The creator last pressed in the window or has focus in it, so Escape
    /// belongs to it.
    active: bool,
    rect: Option<egui::Rect>,
}

impl Default for Documentation {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            hits: Vec::new(),
            page: 0,
            section: None,
            parsed: PAGES.iter().map(|_| None).collect(),
            page_width: None,
            jump: None,
            focus_search: false,
            search_focused: false,
            active: false,
            rect: None,
        }
    }
}

impl Documentation {
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Open the window where it was left, with the search field focused.
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.focus_search = true;
        self.active = true;
    }

    /// Open the window at a heading: `path` is repository-relative, such as
    /// `docs/guide/components.md`, and `anchor` its GitHub fragment.
    pub(crate) fn open_at(&mut self, path: &str, anchor: Option<&str>) {
        self.open = true;
        self.active = true;
        let corpus = docs::corpus();
        let Some(page) = docs::page_index(path) else {
            return;
        };
        let section = anchor
            .and_then(|anchor| corpus.find(page, anchor))
            .unwrap_or(corpus.page_sections(page).start);
        self.go_to(section);
    }

    fn go_to(&mut self, section: usize) {
        let corpus = docs::corpus();
        let page = corpus.sections()[section].page;
        self.page = page;
        self.section = Some(section);
        self.jump = Some(section - corpus.page_sections(page).start);
    }

    /// The page and heading in view, as repository path and anchor.
    #[cfg(test)]
    pub(crate) fn location(&self) -> (&'static str, Option<&str>) {
        let anchor = self
            .section
            .map(|section| docs::corpus().sections()[section].anchor.as_str());
        (PAGES[self.page].path, anchor)
    }

    /// Draw the window. Returns an address to open in the browser.
    pub(crate) fn show(&mut self, ctx: &egui::Context) -> Option<String> {
        if !self.open {
            return None;
        }
        // A press elsewhere leaves the window; Escape is then the editor's.
        if let Some(position) = ctx.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        }) {
            self.active = self.rect.is_some_and(|rect| rect.contains(position));
        }
        let escape = self.active && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        // The first Escape clears a search, as in every search field; the
        // field clears itself when it has focus.
        if escape && self.query.is_empty() {
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            self.open = false;
            self.active = false;
            return None;
        }
        if escape && !self.search_focused {
            self.query.clear();
            self.hits.clear();
        }
        let screen = ctx.content_rect();
        let size = egui::vec2(
            (screen.width() - 64.0).clamp(320.0, 980.0),
            (screen.height() - 96.0).clamp(240.0, 720.0),
        );
        let mut open = true;
        let mut url = None;
        let mut focused = false;
        let window = egui::Window::new(Text::LabelDocumentation.plain())
            .id(egui::Id::unique("documentation-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(size)
            .default_pos(screen.center() - size / 2.0)
            .min_width(320.0)
            .min_height(240.0)
            .show(ctx, |ui| url = self.contents(ui, &mut focused));
        if let Some(window) = &window {
            self.rect = Some(window.response.rect);
        }
        if focused {
            self.active = true;
        } else if let Some(id) = ctx.memory(|memory| memory.focused()) {
            // Focus on a control elsewhere leaves the window. Its own
            // controls report no focus while the OS window is unfocused,
            // so a focused control in the window's layer keeps it active.
            let layer = window.as_ref().map(|window| window.response.layer_id);
            let inside = ctx
                .read_response(id)
                .is_some_and(|control| Some(control.layer_id) == layer);
            if !inside {
                self.active = false;
            }
        }
        if escape {
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        if !open {
            self.open = false;
            self.active = false;
        }
        url
    }

    fn contents(&mut self, ui: &mut egui::Ui, focused: &mut bool) -> Option<String> {
        let corpus = docs::corpus();
        let mut url = None;
        ui.horizontal(|ui| {
            let github = Text::DocumentationOpenOnGitHub.plain();
            let font = egui::TextStyle::Button.resolve(ui.style());
            let button_width = ui
                .ctx()
                .fonts_mut(|fonts| fonts.layout_no_wrap(github.into(), font, egui::Color32::WHITE))
                .size()
                .x
                + 2.0 * ui.spacing().button_padding.x;
            let before = self.query.clone();
            let search = ui
                .allocate_ui(
                    egui::vec2(
                        (ui.available_width() - button_width - SPACE_S).max(MIN_HIT * 4.0),
                        CONTROL_HEIGHT,
                    ),
                    |ui| {
                        ui_kit::search_field(ui, &mut self.query, Text::DocumentationSearch.plain())
                    },
                )
                .inner
                .on_hover_text(Text::DocumentationSearchTip.plain());
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            *focused |= search.has_focus();
            self.search_focused = search.has_focus();
            if self.query != before {
                self.hits = corpus.search(&self.query);
            }
            if search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                if let Some(hit) = self.hits.first() {
                    let section = hit.section;
                    self.go_to(section);
                }
            }
            let github = ui_kit::button(ui, github)
                .on_hover_text(Text::DocumentationOpenOnGitHubTip.plain());
            editor_theme::paint_focus_ring(ui, &github);
            *focused |= github.has_focus();
            if github.clicked() {
                let anchor = self
                    .section
                    .map(|section| &corpus.sections()[section])
                    .filter(|section| section.page == self.page && section.level > 1)
                    .map(|section| section.anchor.as_str());
                url = Some(docs::github_url(PAGES[self.page].path, anchor));
            }
        });
        ui.add_space(SPACE_XS);
        // Fixed rectangles: content sized from the window's own width would
        // grow a resizable window a little every frame.
        let body = ui.available_rect_before_wrap();
        let list = egui::Rect::from_min_size(
            body.min,
            egui::vec2(LIST_WIDTH.min(body.width() / 3.0), body.height()),
        );
        let divider = list.right() + SPACE_S;
        let page = egui::Rect::from_min_max(egui::pos2(divider + SPACE_S, body.top()), body.max);
        ui.painter().vline(
            divider,
            body.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        let column = |rect| {
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min))
        };
        ui.scope_builder(column(list).id_salt("documentation-list"), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("documentation-list")
                .auto_shrink([false, false])
                .show(ui, |ui| self.list(ui, focused));
        });
        ui.scope_builder(column(page).id_salt("documentation-page"), |ui| {
            if let Some(target) = self.page_view(ui, focused) {
                url = self.follow(&target).or(url.take());
            }
        });
        ui.advance_cursor_after_rect(body);
        url
    }

    /// The contents when there is no search, otherwise the results.
    fn list(&mut self, ui: &mut egui::Ui, focused: &mut bool) {
        crate::focus::scroll_focus_into_view(ui);
        let corpus = docs::corpus();
        let mut chosen = None;
        if self.query.trim().is_empty() {
            for page in 0..PAGES.len() {
                let first = corpus.page_sections(page).start;
                let response = result_row(ui, corpus.page_title(page), None, page == self.page);
                *focused |= response.has_focus();
                if response.clicked() {
                    chosen = Some(first);
                }
            }
        } else if self.hits.is_empty() {
            ui.weak(Text::DocumentationNoResults.plain());
        } else {
            for hit in &self.hits {
                let section = &corpus.sections()[hit.section];
                let page = corpus.page_title(section.page);
                let title = if section.level == 1 {
                    page.to_owned()
                } else {
                    format!("{page} › {}", section.title)
                };
                let response = result_row(
                    ui,
                    &title,
                    Some(&hit.snippet),
                    self.section == Some(hit.section),
                );
                *focused |= response.has_focus();
                if response.clicked() {
                    chosen = Some(hit.section);
                }
            }
        }
        if let Some(section) = chosen {
            self.go_to(section);
        }
    }

    fn page_view(&mut self, ui: &mut egui::Ui, focused: &mut bool) -> Option<String> {
        let page = self.page;
        let jump = self.jump.take();
        let corpus = docs::corpus();
        let describe = |target: &str| match corpus.resolve(page, target) {
            Link::Section(index) => {
                let section = &corpus.sections()[index];
                let title = corpus.page_title(section.page);
                if section.level == 1 {
                    title.to_owned()
                } else {
                    format!("{title} › {}", section.title)
                }
            }
            Link::Repository { path, anchor } => docs::github_url(&path, anchor),
            Link::Web(address) => address.to_owned(),
            Link::Broken => target.to_owned(),
        };
        let view = self.parsed[page].get_or_insert_with(|| markdown::parse(PAGES[page].source));
        let jump = jump.map(|heading| heading.min(view.heading_count().saturating_sub(1)));
        let shown = view.show(
            ui,
            ("documentation-page", page),
            jump,
            &describe,
            &mut self.page_width,
        );
        *focused |= shown.focused;
        shown.followed
    }

    /// Follow a link in the page in view: an embedded heading opens here,
    /// anything else is an address for the browser.
    fn follow(&mut self, target: &str) -> Option<String> {
        match docs::corpus().resolve(self.page, target) {
            Link::Section(section) => {
                self.go_to(section);
                None
            }
            Link::Repository { path, anchor } => Some(docs::github_url(&path, anchor)),
            Link::Web(address) => Some(address.to_owned()),
            Link::Broken => None,
        }
    }
}

/// A full-width selectable row: a title and an optional snippet beneath it.
fn result_row(
    ui: &mut egui::Ui,
    title: &str,
    snippet: Option<&str>,
    selected: bool,
) -> egui::Response {
    let width = ui.available_width();
    let padding = egui::vec2(SPACE_S, SPACE_XS);
    let colors = ui_kit::colors(ui);
    let mut job = LayoutJob::default();
    job.wrap.max_width = (width - 2.0 * padding.x).max(1.0);
    job.append(
        title,
        0.0,
        TextFormat::simple(ui_kit::semibold(TEXT_BODY), colors.text),
    );
    if let Some(snippet) = snippet {
        job.append(
            &format!("\n{snippet}"),
            0.0,
            TextFormat::simple(egui::FontId::proportional(TEXT_SMALL), colors.secondary),
        );
    }
    let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
    let size = egui::vec2(width, (galley.size().y + 2.0 * padding.y).max(ROW_HEIGHT));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, title));
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            Some(colors.selection)
        } else if response.hovered() {
            Some(colors.hover)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, RADIUS_CONTROL, fill);
        }
        ui.painter().galley(rect.min + padding, galley, colors.text);
    }
    editor_theme::paint_focus_ring(ui, &response);
    response
}
