//! Guide pages in the Documentation window. A page is parsed once into
//! blocks: headings, paragraphs, list items, code, tables and rules. Only
//! the blocks in view are laid out and drawn; the rest start from an
//! estimated height and are measured a few at a time while the page is
//! open. A block above the view that changes size moves the view with it,
//! so what the creator is reading stays put.
//! Inline text keeps bold, italics, code and links; a link is a focusable
//! region over its words.

use crate::ui_kit::{self, tokens::*};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, Galley, TextFormat};
use pulldown_cmark::{Alignment, Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Time each frame may spend measuring blocks out of view.
const IDLE_BUDGET: Duration = Duration::from_millis(2);

const LIST_INDENT: f32 = 20.0;
const QUOTE_INDENT: f32 = 14.0;
const HEADING_SIZES: [f32; 6] = [
    TEXT_MODAL_TITLE,
    17.0,
    15.0,
    TEXT_BODY,
    TEXT_BODY,
    TEXT_BODY,
];

pub(super) struct Page {
    blocks: Vec<Block>,
    links: Vec<String>,
    /// Block index of each heading, in page order.
    headings: Vec<usize>,
    layout: Option<Layout>,
    /// The scroll position after the last frame.
    offset: f32,
}

/// Block heights and positions for one width and text scale.
struct Layout {
    width: f32,
    pixels_per_point: f32,
    heights: Vec<f32>,
    measured: Vec<bool>,
    /// Top of each block, then the page height.
    tops: Vec<f32>,
    /// Blocks before this one have been measured, or were in view.
    cursor: usize,
}

impl Layout {
    /// The block at `y`, the last one when `y` is past the end.
    fn block_at(&self, y: f32) -> usize {
        self.tops
            .partition_point(|&top| top <= y)
            .saturating_sub(1)
            .min(self.heights.len().saturating_sub(1))
    }

    /// Heights are whole pixels, so moving the view by what a block grew
    /// moves the text by whole pixels and it does not shimmer.
    fn snap(pixels_per_point: f32, height: f32) -> f32 {
        (height * pixels_per_point).round() / pixels_per_point
    }

    /// Record a block's measured height; returns how much it grew.
    fn measure(&mut self, index: usize, height: f32) -> f32 {
        let height = Self::snap(self.pixels_per_point, height);
        self.measured[index] = true;
        let grew = height - self.heights[index];
        if grew != 0.0 {
            self.heights[index] = height;
            for top in &mut self.tops[index + 1..] {
                *top += grew;
            }
        }
        grew
    }
}

struct Block {
    indent: f32,
    kind: Kind,
}

enum Kind {
    Heading {
        level: u8,
        text: Inline,
    },
    Text {
        marker: Option<String>,
        quote: bool,
        text: Inline,
    },
    Code(String),
    Table(Table),
    Rule,
}

#[derive(Default)]
struct Inline {
    runs: Vec<Run>,
}

struct Run {
    text: String,
    style: Style,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Style {
    strong: u8,
    emphasis: u8,
    code: bool,
    /// Index into [`Page::links`].
    link: Option<usize>,
}

struct Table {
    alignments: Vec<Alignment>,
    rows: Vec<Vec<Inline>>,
    column_chars: Vec<usize>,
}

/// What [`Page::show`] did this frame.
#[derive(Default)]
pub(super) struct Shown {
    /// The target of a link the creator followed.
    pub(super) followed: Option<String>,
    /// A link or selectable text in the page has keyboard focus.
    pub(super) focused: bool,
}

impl Inline {
    fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.trim().is_empty())
    }

    fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Each link and the characters it covers, in order.
    fn link_spans(&self) -> Vec<(usize, Range<usize>)> {
        let mut spans: Vec<(usize, Range<usize>)> = Vec::new();
        let mut at = 0;
        for run in &self.runs {
            let count = run.text.chars().count();
            if let Some(link) = run.style.link {
                match spans.last_mut() {
                    Some((last, range)) if *last == link && range.end == at => {
                        range.end = at + count;
                    }
                    _ => spans.push((link, at..at + count)),
                }
            }
            at += count;
        }
        spans
    }

    fn job(&self, ui: &egui::Ui, font: &FontId, color: Color32, width: f32) -> LayoutJob {
        let visuals = ui.visuals();
        let mono = FontId::monospace(TEXT_MONO * font.size / TEXT_BODY);
        let mut job = LayoutJob::default();
        job.wrap.max_width = width.max(1.0);
        for run in &self.runs {
            let mut format = TextFormat::simple(font.clone(), color);
            format.valign = egui::Align::Center;
            if run.style.code {
                format.font_id = mono.clone();
                format.background = visuals.code_bg_color;
            } else if run.style.strong > 0 {
                format.font_id = ui_kit::semibold(font.size);
            }
            format.italics = run.style.emphasis > 0;
            if run.style.link.is_some() {
                format.color = visuals.hyperlink_color;
                format.underline = egui::Stroke::new(1.0, visuals.hyperlink_color);
            }
            job.append(&run.text, 0.0, format);
        }
        job
    }
}

pub(super) fn parse(source: &str) -> Page {
    let mut builder = Builder::default();
    for event in Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    ) {
        builder.event(event);
    }
    builder.flush();
    let headings = builder
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| matches!(block.kind, Kind::Heading { .. }))
        .map(|(index, _)| index)
        .collect();
    Page {
        blocks: builder.blocks,
        links: builder.links,
        headings,
        layout: None,
        offset: 0.0,
    }
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    links: Vec<String>,
    inline: Inline,
    style: Style,
    heading: Option<u8>,
    code: Option<String>,
    /// The next number of each open list, or `None` for a bulleted one.
    lists: Vec<Option<u64>>,
    marker: Option<String>,
    quote: usize,
    table: Option<Table>,
    row: Vec<Inline>,
}

impl Builder {
    fn indent(&self) -> f32 {
        self.lists.len() as f32 * LIST_INDENT + self.quote as f32 * QUOTE_INDENT
    }

    fn push(&mut self, text: &str) {
        let style = self.style;
        match self.inline.runs.last_mut() {
            Some(run) if run.style == style => run.text.push_str(text),
            _ => self.inline.runs.push(Run {
                text: text.to_owned(),
                style,
            }),
        }
    }

    /// End the text gathered so far as a paragraph or list item.
    fn flush(&mut self) {
        let text = std::mem::take(&mut self.inline);
        if text.is_empty() {
            return;
        }
        self.blocks.push(Block {
            indent: self.indent(),
            kind: Kind::Text {
                marker: self.marker.take(),
                quote: self.quote > 0,
                text,
            },
        });
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some(code) => code.push_str(&text),
                None => self.push(&text),
            },
            Event::Code(text) => {
                let style = self.style;
                self.style.code = true;
                self.push(&text);
                self.style = style;
            }
            Event::SoftBreak => self.push(" "),
            Event::HardBreak => self.push("\n"),
            // The guide has no HTML; show any literally, as GitHub shows `<name>`-like text in code.
            Event::Html(html) | Event::InlineHtml(html) => self.push(&html),
            Event::Rule => {
                self.flush();
                self.blocks.push(Block {
                    indent: self.indent(),
                    kind: Kind::Rule,
                });
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as u8);
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "•".into(),
                });
            }
            Tag::Table(alignments) => {
                self.flush();
                self.table = Some(Table {
                    column_chars: vec![0; alignments.len()],
                    alignments,
                    rows: Vec::new(),
                });
            }
            Tag::TableHead | Tag::TableRow => self.row.clear(),
            Tag::TableCell => self.inline = Inline::default(),
            Tag::Emphasis => self.style.emphasis += 1,
            Tag::Strong => self.style.strong += 1,
            Tag::Link { dest_url, .. } => {
                self.links.push(dest_url.into_string());
                self.style.link = Some(self.links.len() - 1);
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.flush(),
            TagEnd::Heading(_) => {
                let text = std::mem::take(&mut self.inline);
                self.blocks.push(Block {
                    indent: 0.0,
                    kind: Kind::Heading {
                        level: self.heading.take().unwrap_or(1),
                        text,
                    },
                });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                self.blocks.push(Block {
                    indent: self.indent(),
                    kind: Kind::Code(code.trim_end_matches('\n').to_owned()),
                });
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inline);
                if let Some(table) = &mut self.table {
                    let column = self
                        .row
                        .len()
                        .min(table.column_chars.len().saturating_sub(1));
                    if let Some(chars) = table.column_chars.get_mut(column) {
                        *chars = (*chars).max(cell.text().chars().count());
                    }
                }
                self.row.push(cell);
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(std::mem::take(&mut self.row));
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.blocks.push(Block {
                        indent: self.indent(),
                        kind: Kind::Table(table),
                    });
                }
            }
            TagEnd::Emphasis => self.style.emphasis = self.style.emphasis.saturating_sub(1),
            TagEnd::Strong => self.style.strong = self.style.strong.saturating_sub(1),
            TagEnd::Link => self.style.link = None,
            _ => {}
        }
    }
}

/// A block's galleys at one width.
enum Laid {
    Text {
        marker: Option<Arc<Galley>>,
        galley: Arc<Galley>,
        top: f32,
    },
    Code(Arc<Galley>),
    Table {
        widths: Vec<f32>,
        rows: Vec<(f32, Vec<Arc<Galley>>)>,
    },
    Rule,
}

fn galley(ui: &egui::Ui, job: LayoutJob) -> Arc<Galley> {
    ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
}

fn body_font(ui: &egui::Ui) -> FontId {
    egui::TextStyle::Body.resolve(ui.style())
}

fn heading_size(level: u8) -> f32 {
    HEADING_SIZES[usize::from(level.clamp(1, 6) - 1)]
}

/// Space above a heading; none at the top of the page.
fn heading_space(level: u8, first: bool) -> f32 {
    if first {
        0.0
    } else if level <= 2 {
        SPACE_XL
    } else {
        SPACE_M
    }
}

impl Page {
    /// How many headings the page has; the window maps them to the corpus.
    pub(super) fn heading_count(&self) -> usize {
        self.headings.len()
    }

    /// The text of each heading, in order.
    #[cfg(test)]
    pub(super) fn heading_texts(&self) -> Vec<String> {
        self.headings
            .iter()
            .filter_map(|&index| match &self.blocks[index].kind {
                Kind::Heading { text, .. } => Some(text.text()),
                _ => None,
            })
            .collect()
    }

    /// Every link target in the page, in order.
    #[cfg(test)]
    pub(super) fn links(&self) -> &[String] {
        &self.links
    }

    /// Blocks out of view are still being measured.
    #[cfg(test)]
    pub(super) fn measuring(&self) -> bool {
        self.layout
            .as_ref()
            .is_none_or(|layout| layout.cursor < self.blocks.len())
    }

    fn lay_out(&self, ui: &egui::Ui, block: &Block, width: f32, first: bool) -> (Laid, f32) {
        let width = (width - block.indent).max(40.0);
        let color = ui.visuals().text_color();
        match &block.kind {
            Kind::Heading { level, text } => {
                let font = ui_kit::semibold(heading_size(*level));
                let galley = galley(ui, text.job(ui, &font, color, width));
                let top = heading_space(*level, first);
                let height = top + galley.size().y + SPACE_S;
                (
                    Laid::Text {
                        marker: None,
                        galley,
                        top,
                    },
                    height,
                )
            }
            Kind::Text { marker, text, .. } => {
                let font = body_font(ui);
                let marker = marker.as_ref().map(|marker| {
                    galley(
                        ui,
                        LayoutJob::simple_singleline(
                            marker.clone(),
                            font.clone(),
                            ui.visuals().weak_text_color(),
                        ),
                    )
                });
                let text_width = if marker.is_some() {
                    width - LIST_INDENT
                } else {
                    width
                };
                let galley = galley(ui, text.job(ui, &font, color, text_width));
                let gap = if marker.is_some() { SPACE_XS } else { SPACE_S };
                let height = galley.size().y + gap;
                (
                    Laid::Text {
                        marker,
                        galley,
                        top: 0.0,
                    },
                    height,
                )
            }
            Kind::Code(code) => {
                let mut job = LayoutJob::simple(
                    code.clone(),
                    FontId::monospace(TEXT_MONO),
                    color,
                    width - 2.0 * SPACE_S,
                );
                job.wrap.max_width = (width - 2.0 * SPACE_S).max(1.0);
                let galley = galley(ui, job);
                let height = galley.size().y + 2.0 * SPACE_S + SPACE_S;
                (Laid::Code(galley), height)
            }
            Kind::Table(table) => {
                let font = body_font(ui);
                let (widths, _) =
                    ui_kit::table_column_widths(&table.column_chars, width, font.size);
                let header = ui_kit::semibold(font.size);
                let mut height = SPACE_S;
                let rows: Vec<_> = table
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(index, row)| {
                        let galleys: Vec<_> = row
                            .iter()
                            .zip(&widths)
                            .map(|(cell, &width)| {
                                let font = if index == 0 { &header } else { &font };
                                galley(ui, cell.job(ui, font, color, width))
                            })
                            .collect();
                        let row_height = galleys
                            .iter()
                            .map(|galley| galley.size().y)
                            .fold(font.size, f32::max)
                            + 2.0 * SPACE_XS;
                        height += row_height;
                        (row_height, galleys)
                    })
                    .collect();
                (Laid::Table { widths, rows }, height)
            }
            Kind::Rule => (Laid::Rule, SPACE_L),
        }
    }

    /// A block's height without laying out its text: lines from its length.
    fn estimate(&self, ui: &egui::Ui, block: &Block, width: f32, first: bool) -> f32 {
        let width = (width - block.indent).max(40.0);
        let row = |font: &FontId| ui.ctx().fonts_mut(|fonts| fonts.row_height(font));
        let lines = |text: &str, font: &FontId, width: f32| {
            let per_line = (width / (font.size * 0.5)).max(1.0);
            text.split('\n')
                .map(|line| (line.chars().count() as f32 / per_line).ceil().max(1.0))
                .sum::<f32>()
        };
        match &block.kind {
            Kind::Heading { level, text } => {
                let font = ui_kit::semibold(heading_size(*level));
                heading_space(*level, first)
                    + lines(&text.text(), &font, width) * row(&font)
                    + SPACE_S
            }
            Kind::Text { marker, text, .. } => {
                let font = body_font(ui);
                let (width, gap) = if marker.is_some() {
                    (width - LIST_INDENT, SPACE_XS)
                } else {
                    (width, SPACE_S)
                };
                lines(&text.text(), &font, width) * row(&font) + gap
            }
            Kind::Code(code) => {
                code.lines().count().max(1) as f32 * row(&FontId::monospace(TEXT_MONO))
                    + 3.0 * SPACE_S
            }
            Kind::Table(table) => {
                SPACE_S + table.rows.len() as f32 * (row(&body_font(ui)) + 2.0 * SPACE_XS)
            }
            Kind::Rule => SPACE_L,
        }
    }

    /// Start a new layout from estimates when the width or text scale
    /// changed, keeping the block at the top of the view in place.
    fn ensure_layout(&mut self, ui: &egui::Ui, width: f32) {
        let pixels_per_point = ui.ctx().pixels_per_point();
        if self.layout.as_ref().is_some_and(|layout| {
            (layout.width - width).abs() < 0.5 && layout.pixels_per_point == pixels_per_point
        }) {
            return;
        }
        let anchor = self.layout.as_ref().map(|layout| {
            let block = layout.block_at(self.offset);
            let into = (self.offset - layout.tops[block]) / layout.heights[block].max(1.0);
            (block, into)
        });
        let heights: Vec<f32> = self
            .blocks
            .iter()
            .enumerate()
            .map(|(index, block)| {
                Layout::snap(
                    pixels_per_point,
                    self.estimate(ui, block, width, index == 0),
                )
            })
            .collect();
        let mut tops = Vec::with_capacity(heights.len() + 1);
        let mut top = 0.0;
        for height in &heights {
            tops.push(top);
            top += height;
        }
        tops.push(top);
        let layout = Layout {
            width,
            pixels_per_point,
            measured: vec![false; heights.len()],
            heights,
            tops,
            cursor: 0,
        };
        if let Some((block, into)) = anchor {
            let offset = layout.tops[block] + into * layout.heights[block];
            self.offset = Layout::snap(pixels_per_point, offset);
        }
        self.layout = Some(layout);
    }

    /// Measure block `index` if it has not been; a block above the view
    /// moves the view by what it grew.
    fn measure(&mut self, ui: &egui::Ui, layout: &mut Layout, index: usize) {
        if layout.measured[index] {
            return;
        }
        let above = layout.tops[index] < self.offset;
        let height = self
            .lay_out(ui, &self.blocks[index], layout.width, index == 0)
            .1;
        let grew = layout.measure(index, height);
        if above {
            self.offset += grew;
        }
    }

    /// Draw the page in a scroll area, scrolling heading `jump` to the top.
    /// `content_width` is the width the scroll area gave a page last frame,
    /// shared by every page so a page opens at the right width.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        id_salt: impl egui::AsIdSalt,
        jump: Option<usize>,
        describe: &dyn Fn(&str) -> String,
        content_width: &mut Option<f32>,
    ) -> Shown {
        if self.blocks.is_empty() {
            return Shown::default();
        }
        let width = content_width
            .unwrap_or_else(|| ui.available_width() - ui.spacing().scroll.allocated_width())
            .max(80.0);
        self.ensure_layout(ui, width);
        let Some(mut layout) = self.layout.take() else {
            return Shown::default();
        };
        if let Some(heading) = jump {
            let block = self.headings.get(heading).copied().unwrap_or(0);
            self.offset = layout.tops[block];
        }
        // What this frame shows, then what time allows of the rest.
        let view = ui.available_height();
        let mut index = layout.block_at(self.offset);
        while index < self.blocks.len() && layout.tops[index] < self.offset + view {
            self.measure(ui, &mut layout, index);
            index += 1;
        }
        let deadline = Instant::now() + IDLE_BUDGET;
        while layout.cursor < self.blocks.len() && Instant::now() < deadline {
            let index = layout.cursor;
            layout.cursor += 1;
            self.measure(ui, &mut layout, index);
        }
        if layout.cursor < self.blocks.len() {
            ui.ctx().request_repaint();
        }

        let area = egui::ScrollArea::vertical()
            .id_salt(id_salt)
            .auto_shrink([false, false])
            .animated(false)
            .vertical_scroll_offset(self.offset);
        let mut shown = Shown::default();
        let mut drawn_width = width;
        let output = area.show_viewport(ui, |ui, viewport| {
            drawn_width = ui.available_width();
            ui.set_min_height(layout.tops[self.blocks.len()]);
            let origin = ui.max_rect().min;
            let mut index = layout.block_at(viewport.min.y);
            let mut top = layout.tops[index];
            while index < self.blocks.len() && top < viewport.max.y {
                let block = &self.blocks[index];
                let (laid, height) = self.lay_out(ui, block, width, index == 0);
                layout.measure(index, height);
                let height = layout.heights[index];
                let rect = egui::Rect::from_min_size(
                    origin + egui::vec2(block.indent, top),
                    egui::vec2(width - block.indent, height),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .id_salt(("documentation-block", index))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                self.draw(&mut child, block, laid, describe, &mut shown);
                top += height;
                index += 1;
            }
        });
        self.offset = output.state.clamped_offset().y;
        self.layout = Some(layout);
        *content_width = Some(drawn_width);
        shown
    }

    fn draw(
        &self,
        ui: &mut egui::Ui,
        block: &Block,
        laid: Laid,
        describe: &dyn Fn(&str) -> String,
        shown: &mut Shown,
    ) {
        match (&block.kind, laid) {
            (Kind::Heading { level, text }, Laid::Text { galley, top, .. }) => {
                ui.add_space(top);
                let response = self.text(ui, text, galley, describe, shown);
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_role(egui::accesskit::Role::Heading);
                    node.set_level(usize::from(*level));
                });
            }
            (
                Kind::Text {
                    text,
                    quote,
                    marker: marked,
                },
                Laid::Text { marker, galley, .. },
            ) => {
                let start = ui.cursor().min;
                if *quote {
                    let bar = egui::Rect::from_min_size(
                        start - egui::vec2(QUOTE_INDENT - SPACE_XXS, 0.0),
                        egui::vec2(SPACE_XXS, galley.size().y),
                    );
                    ui.painter().rect_filled(
                        bar,
                        0.0,
                        ui.visuals().widgets.noninteractive.bg_stroke.color,
                    );
                }
                if let Some(marker) = marker.filter(|_| marked.is_some()) {
                    ui.painter()
                        .galley(start, marker, ui.visuals().weak_text_color());
                    ui.horizontal_top(|ui| {
                        ui.add_space(LIST_INDENT);
                        self.text(ui, text, galley, describe, shown);
                    });
                } else {
                    self.text(ui, text, galley, describe, shown);
                }
            }
            (Kind::Code(_), Laid::Code(galley)) => {
                egui::Frame::new()
                    .fill(ui.visuals().code_bg_color)
                    .corner_radius(RADIUS_CONTROL)
                    .inner_margin(SPACE_S)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let response = ui.add(egui::Label::new(galley).selectable(true));
                        shown.focused |= response.has_focus();
                    });
            }
            (Kind::Table(table), Laid::Table { widths, rows }) => {
                let left = ui.cursor().min.x;
                let mut y = ui.cursor().min.y;
                let row_width =
                    widths.iter().sum::<f32>() + widths.len().saturating_sub(1) as f32 * SPACE_S;
                for (index, ((height, galleys), cells)) in
                    rows.into_iter().zip(&table.rows).enumerate()
                {
                    let row_rect = egui::Rect::from_min_size(
                        egui::pos2(left, y),
                        egui::vec2(row_width, height),
                    );
                    if index == 0 {
                        ui.painter()
                            .rect_filled(row_rect, 0.0, ui.visuals().faint_bg_color);
                    } else if index % 2 == 0 {
                        ui.painter()
                            .rect_filled(row_rect, 0.0, ui_kit::list_stripe(ui));
                    }
                    let mut x = left;
                    for (((galley, cell), &width), alignment) in galleys
                        .into_iter()
                        .zip(cells)
                        .zip(&widths)
                        .zip(&table.alignments)
                    {
                        let offset = match alignment {
                            Alignment::Right => width - galley.size().x,
                            Alignment::Center => (width - galley.size().x) / 2.0,
                            _ => 0.0,
                        };
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(x + offset.max(0.0), y + SPACE_XS),
                            egui::vec2(width, height - SPACE_XS),
                        );
                        let mut cell_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .id_salt(("cell", index, x as i32))
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        self.text(&mut cell_ui, cell, galley, describe, shown);
                        x += width + SPACE_S;
                    }
                    y += height;
                }
            }
            (Kind::Rule, Laid::Rule) => {
                ui.add_space(SPACE_S);
                ui.separator();
            }
            _ => {}
        }
    }

    /// One wrapped run of text with its links over it.
    fn text(
        &self,
        ui: &mut egui::Ui,
        inline: &Inline,
        galley: Arc<Galley>,
        describe: &dyn Fn(&str) -> String,
        shown: &mut Shown,
    ) -> egui::Response {
        let response = ui.add(egui::Label::new(galley.clone()).selectable(true));
        let origin = response.rect.min.to_vec2();
        for (link, range) in inline.link_spans() {
            let target = &self.links[link];
            let words: String = inline
                .text()
                .chars()
                .skip(range.start)
                .take(range.len())
                .collect();
            for (part, rect) in link_rects(&galley, range).into_iter().enumerate() {
                // One Tab stop per link; a wrapped link's other rows only click.
                let sense = if part == 0 {
                    egui::Sense::click()
                } else {
                    egui::Sense::CLICK
                };
                let link_response = ui
                    .interact(
                        rect.translate(origin),
                        response.id.with(("link", link, part)),
                        sense,
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                link_response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &words));
                let link_response = link_response.on_hover_text(describe(target));
                crate::editor_theme::paint_focus_ring(ui, &link_response);
                shown.focused |= link_response.has_focus();
                if link_response.clicked() {
                    shown.followed = Some(target.clone());
                }
            }
        }
        response
    }
}

/// The rectangles, one per row, that cover characters `range` of `galley`.
fn link_rects(galley: &Galley, range: Range<usize>) -> Vec<egui::Rect> {
    let mut rects = Vec::new();
    let mut at = 0;
    for row in &galley.rows {
        let mut rect = egui::Rect::NOTHING;
        for glyph in &row.row.glyphs {
            if range.contains(&at) {
                rect = rect.union(glyph.logical_rect().translate(row.pos.to_vec2()));
            }
            at += 1;
        }
        if row.ends_with_newline {
            at += 1;
        }
        if rect.is_positive() {
            rects.push(rect);
        }
    }
    rects
}
