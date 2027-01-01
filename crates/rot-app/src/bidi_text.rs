//! Text with right-to-left letters, such as Arabic and Hebrew, laid out
//! with egui's own fonts.
//!
//! egui shapes a run well, joined letters included, but sets every run down
//! from left to right and wraps by the order of the glyphs. So this lays a
//! paragraph out itself: directions by the Unicode Bidirectional Algorithm
//! (the `unicode-bidi` crate), then words shaped one at a time by egui
//! ([`shape`]), then lines broken in reading order, then each line's
//! characters put in the order they are seen. The result is an ordinary
//! [`Galley`] whose glyphs run from left to right, and a [`TextMap`] that
//! says which character is where.
//!
//! [`lay_out`] hands text without those letters straight to egui.
//! Multiline fields use the character map in either direction.
use eframe::egui;
use egui::emath::GuiRounding;
use egui::epaint::text::{Galley, LayoutJob, PlacedRow};
use egui::epaint::{Mesh, Vertex};
use egui::text::CCursor;
use egui::{pos2, vec2, Align, Color32, Rect};
use rot_scene::localization::direction::{has_right_to_left, TextDirection};
use shape::{Cell, Shaped};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use unicode_bidi::ParagraphBidiInfo;

#[path = "bidi_text/field_rows.rs"]
mod field_rows;
#[path = "bidi_text/mirror.rs"]
mod mirror;
#[path = "bidi_text/order.rs"]
mod order;
#[path = "bidi_text/shape.rs"]
mod shape;
pub(crate) use field_rows::FieldCaret;
pub use order::{Caret, VisualOrder};

/// A laid-out text, and where its characters are.
#[derive(Clone, Debug)]
pub struct LaidText {
    pub galley: Arc<Galley>,
    /// Character positions for text laid out here. Its galley holds glyphs
    /// in the order they are seen, so it cannot map them back to characters.
    map: Option<Arc<TextMap>>,
}

/// Where every character of a text is.
#[derive(Debug)]
struct TextMap {
    rows: Vec<MapRow>,
    /// What it was laid out from.
    direction: LayoutDirection,
    pixels_per_point: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LayoutDirection {
    Text(TextDirection),
    InputField { align_right: bool },
}

#[derive(Debug)]
struct MapRow {
    /// The bytes on it, without the line break after them.
    bytes: Range<usize>,
    right_to_left: bool,
    /// From left to right, in the galley's points: each character, and its
    /// left and right edge.
    cells: Vec<(Range<usize>, bool, [f32; 2])>,
    /// Its own left and right edge, and top and bottom.
    x: [f32; 2],
    y: [f32; 2],
}

impl MapRow {
    fn touching_cell(&self, caret: Caret) -> Option<usize> {
        self.cells.iter().position(|(bytes, ..)| {
            if caret.before {
                bytes.contains(&caret.at)
            } else {
                bytes.start < caret.at && caret.at <= bytes.end
            }
        })
    }

    /// Where a caret is on this row.
    fn x(&self, caret: Caret) -> f32 {
        let edge = |start: bool| self.x[usize::from(start == self.right_to_left)];
        if !caret.before && caret.at <= self.bytes.start {
            return edge(true);
        }
        if caret.before && caret.at >= self.bytes.end {
            return edge(false);
        }
        self.touching_cell(caret)
            .and_then(|index| self.cells.get(index))
            .map_or(edge(false), |(_, right_to_left, x)| {
                x[usize::from(*right_to_left == caret.before)]
            })
    }

    fn caret_at(&self, x: f32) -> Caret {
        let Some((bytes, right_to_left, edges)) = self
            .cells
            .iter()
            .find(|(.., edges)| x < edges[1])
            .or(self.cells.last())
        else {
            return Caret {
                at: self.bytes.start,
                before: false,
            };
        };
        // The half it runs toward is after it.
        let before = (x >= (edges[0] + edges[1]) * 0.5) == *right_to_left;
        Caret {
            at: if before { bytes.start } else { bytes.end },
            before,
        }
    }
}

impl LaidText {
    /// Whether it uses the character map instead of egui's cursor mapping.
    pub fn is_reordered(&self) -> bool {
        self.map.is_some()
    }

    /// Whether its first line starts at the right.
    pub fn is_right_to_left(&self) -> bool {
        (self.map.as_ref())
            .and_then(|map| map.rows.first())
            .is_some_and(|row| row.right_to_left)
    }

    /// Where a caret is drawn, from the galley's origin.
    pub fn caret_x(&self, caret: Caret) -> f32 {
        let Some(map) = &self.map else {
            let text = self.galley.text();
            let chars = text[..caret.at.min(text.len())].chars().count();
            return self.galley.pos_from_cursor(CCursor::new(chars)).center().x;
        };
        map.rows
            .iter()
            .find(|row| caret.at <= row.bytes.end)
            .or(map.rows.last())
            .map_or(0.0, |row| row.x(caret))
    }

    /// The gap between two characters nearest a point, from the galley's
    /// origin.
    pub fn caret_at(&self, point: egui::Vec2) -> Caret {
        let Some(map) = &self.map else {
            let chars = self.galley.cursor_from_pos(point).index.0;
            let text = self.galley.text();
            let at = text
                .char_indices()
                .nth(chars)
                .map_or(text.len(), |(at, _)| at);
            return Caret { at, before: false };
        };
        map.rows
            .iter()
            .find(|row| point.y < row.y[1])
            .or(map.rows.last())
            .map_or(Caret::default(), |row| row.caret_at(point.x))
    }

    /// The left and right edges of each part of the text's first line that
    /// `range` covers. One range can be seen in several places.
    pub fn selected(&self, range: Range<usize>) -> Vec<[f32; 2]> {
        let Some(map) = &self.map else {
            let edge = |at| self.caret_x(Caret { at, before: false });
            return vec![[edge(range.start), edge(range.end)]];
        };
        map.rows
            .first()
            .map_or_else(Vec::new, |row| row.selected(&range))
    }
}

/// Lay a text out: with egui alone, or as this module does when it has
/// right-to-left letters. A paragraph without a direction of its own starts
/// on the side of its first letter.
pub fn lay_out(ctx: &egui::Context, job: LayoutJob, direction: TextDirection) -> LaidText {
    if !has_right_to_left(&job.text) {
        return LaidText {
            galley: ctx.fonts_mut(|fonts| fonts.layout_job(job)),
            map: None,
        };
    }
    lay_out_mapped(ctx, job, LayoutDirection::Text(direction))
}

/// A wrapped Input Field needs a row map even for left-to-right text.
/// Break long words only between whole characters and keep trailing spaces
/// available to the caret. The rounded width is also the cache's width.
pub(crate) fn lay_out_field(
    ctx: &egui::Context,
    mut job: LayoutJob,
    align_right: bool,
) -> LaidText {
    job.keep_trailing_whitespace = true;
    job.wrap.max_width = job.wrap.max_width.floor();
    lay_out_mapped(ctx, job, LayoutDirection::InputField { align_right })
}

fn lay_out_mapped(ctx: &egui::Context, job: LayoutJob, direction: LayoutDirection) -> LaidText {
    let cache = ctx.data_mut(|data| {
        Arc::clone(
            data.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(egui::Id::unique("rot-bidi-text")),
        )
    });
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    cache.get(ctx, job, direction)
}

/// [`lay_out`] for one line that is edited: it starts on the side of its
/// first letter, and a space at its end is as wide as any other.
pub fn lay_out_line(ctx: &egui::Context, mut job: LayoutJob) -> LaidText {
    if has_right_to_left(&job.text) {
        job.keep_trailing_whitespace = true;
        job.break_on_newline = false;
    }
    lay_out(ctx, job, TextDirection::Automatic)
}

/// Laid-out texts, kept while they are shown.
#[derive(Default)]
struct Cache {
    texts: HashMap<u64, (LaidText, u64)>,
    pass: u64,
    /// One letter egui laid out. egui forgets its texts when the font
    /// picture they point into is made anew; then it returns another one
    /// for this, and everything here is out of date too.
    probe: Option<Arc<Galley>>,
}

impl Cache {
    fn get(&mut self, ctx: &egui::Context, job: LayoutJob, direction: LayoutDirection) -> LaidText {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let probe = ctx.fonts_mut(|fonts| {
            fonts.layout_no_wrap(
                ".".to_owned(),
                egui::FontId::proportional(12.0),
                Color32::PLACEHOLDER,
            )
        });
        if !self
            .probe
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, &probe))
        {
            self.texts.clear();
            self.probe = Some(probe);
        }
        let pass = ctx.cumulative_pass_nr();
        if self.pass != pass {
            // A text shown in the pass before is likely shown in this one.
            let last = self.pass;
            self.texts.retain(|_, (_, used)| *used >= last);
            self.pass = pass;
        }
        let pixels_per_point = ctx.pixels_per_point();
        let mut hasher = DefaultHasher::new();
        job.hash(&mut hasher);
        direction.hash(&mut hasher);
        pixels_per_point.to_bits().hash(&mut hasher);
        let key = hasher.finish();
        if let Some((laid, used)) = self.texts.get_mut(&key) {
            let same = laid.map.as_ref().is_some_and(|map| {
                map.direction == direction && map.pixels_per_point == pixels_per_point
            });
            if same && *laid.galley.job == job {
                *used = pass;
                return laid.clone();
            }
        }
        let laid = compose(ctx, job, direction);
        self.texts.insert(key, (laid.clone(), pass));
        laid
    }
}

/// One line of a paragraph: its cells, and whether the text goes on after
/// the last line there is room for.
struct Line {
    cells: Range<usize>,
    /// A `…` after the last cell: its piece and width.
    ellipsis: Option<(usize, f32)>,
}

/// What the lines are built into.
struct Rows {
    placed: Vec<PlacedRow>,
    map: Vec<MapRow>,
    bottom: f32,
    pixels_per_point: f32,
    direction: LayoutDirection,
}

fn compose(ctx: &egui::Context, job: LayoutJob, direction: LayoutDirection) -> LaidText {
    let pixels_per_point = ctx.pixels_per_point();
    let paragraph_direction = match direction {
        LayoutDirection::Text(direction) => direction,
        LayoutDirection::InputField { .. } => TextDirection::Automatic,
    };
    let mut job = job;
    if job.wrap.max_width.is_finite() {
        // As egui's own cache does before it wraps.
        job.wrap.max_width = job.wrap.max_width.round();
    }
    let mut rows = Rows {
        placed: Vec::new(),
        map: Vec::new(),
        bottom: 0.0,
        pixels_per_point,
        direction,
    };
    let mut elided = false;
    let mut start = 0;
    // An empty line's height, and the parts of a galley only egui can make.
    let base = ctx.fonts_mut(|fonts| {
        let mut empty = LayoutJob::default();
        if let Some(section) = job.sections.first() {
            empty.append(" ", 0.0, section.format.clone());
        }
        fonts.layout_job(empty)
    });
    loop {
        let end = if job.break_on_newline {
            job.text[start..]
                .find('\n')
                .map_or(job.text.len(), |at| start + at)
        } else {
            job.text.len()
        };
        if job.wrap.max_rows == 0 {
            elided = true;
            break;
        }
        let info = ParagraphBidiInfo::new(
            &job.text[start..end],
            order::base_level(paragraph_direction),
        );
        let right_to_left = info.paragraph_level.is_rtl();
        let mut shaped = ctx.fonts_mut(|fonts| shape::shape(fonts, &job, start..end, &info.levels));
        let room = job.wrap.max_rows - rows.placed.len();
        let mut lines = break_lines(&shaped.cells, &job);
        let more = end < job.text.len();
        if lines.len() > room || lines.len() == room && more {
            elided = true;
            lines.truncate(room);
            if let Some(last) = lines.last_mut() {
                ctx.fonts_mut(|fonts| elide(fonts, &mut shaped, last, &job));
            }
        }
        let count = lines.len();
        for (index, line) in lines.into_iter().enumerate() {
            let bytes = match (
                shaped.cells[line.cells.clone()].first(),
                shaped.cells[line.cells.clone()].last(),
            ) {
                (Some(first), Some(last)) => first.bytes.start - start..last.bytes.end - start,
                _ => 0..0,
            };
            let mut order: Vec<usize> = Vec::with_capacity(line.cells.len());
            if !bytes.is_empty() {
                let (levels, runs) = info.visual_runs(bytes);
                for run in runs {
                    let first = order.len();
                    let from = line.cells.start
                        + shaped.cells[line.cells.clone()]
                            .partition_point(|cell| cell.bytes.start - start < run.start);
                    order.extend(
                        (from..line.cells.end)
                            .take_while(|cell| shaped.cells[*cell].bytes.start - start < run.end),
                    );
                    if levels[run.start].is_rtl() {
                        order[first..].reverse();
                    }
                }
            }
            let ends = index + 1 == count && more && !elided;
            rows.add(
                &base,
                &job,
                &shaped,
                &line,
                &order,
                (right_to_left, start..end),
                ends,
            );
        }
        if !more || elided {
            break;
        }
        start = end + 1;
    }
    let mut galley = Galley::clone(&base);
    let mut rect = Rect::ZERO;
    let mut mesh_bounds = Rect::NOTHING;
    (galley.num_vertices, galley.num_indices) = (0, 0);
    for placed in &rows.placed {
        rect |= placed.rect();
        let visuals = &placed.row.visuals;
        mesh_bounds |= visuals.mesh_bounds.translate(placed.pos.to_vec2());
        galley.num_vertices += visuals.mesh.vertices.len();
        galley.num_indices += visuals.mesh.indices.len();
    }
    if job.round_output_to_gui {
        // As egui rounds its own, and never wider than the wrap width.
        let wide = rect.width() > job.wrap.max_width + 1.0;
        rect = rect.round_ui();
        if !wide {
            let limit = rect.min.x + job.wrap.max_width;
            rect.max.x = rect.max.x.min(limit).floor_ui();
        }
    }
    galley.job = Arc::new(job);
    galley.rows = rows.placed;
    galley.elided = elided;
    galley.rect = rect;
    galley.mesh_bounds = mesh_bounds;
    LaidText {
        galley: Arc::new(galley),
        map: Some(Arc::new(TextMap {
            rows: rows.map,
            direction,
            pixels_per_point,
        })),
    }
}

/// The lines of a paragraph, broken in reading order. A space at the end of
/// a line may hang past it. A word wider than a line is cut between two
/// characters, and its letters keep the shapes they have joined.
fn break_lines(cells: &[Cell], job: &LayoutJob) -> Vec<Line> {
    let room = job.effective_wrap_width();
    let mut lines = Vec::new();
    let mut add = |cells| {
        lines.push(Line {
            cells,
            ellipsis: None,
        });
    };
    let (mut start, mut width) = (0, 0.0);
    // The cell a line can start with, and the width up to it.
    let mut candidate: Option<(usize, f32)> = None;
    for (index, cell) in cells.iter().enumerate() {
        if width + cell.width > room && !cell.space && index > start {
            let (next, before) = candidate
                .take()
                .filter(|_| !job.wrap.break_anywhere)
                .unwrap_or((index, width));
            add(start..next);
            start = next;
            width -= before;
        }
        width += cell.width;
        if cell.break_after {
            candidate = Some((index + 1, width));
        }
    }
    add(start..cells.len());
    lines
}

/// Make room for a `…` at the end of a cut line.
fn elide(
    fonts: &mut egui::epaint::text::FontsView<'_>,
    shaped: &mut Shaped,
    line: &mut Line,
    job: &LayoutJob,
) {
    let Some(mark) = job.wrap.overflow_character else {
        return;
    };
    let section = shaped.cells[line.cells.clone()]
        .last()
        .map_or(0, |cell| cell.section);
    let mut alone = LayoutJob::default();
    if let Some(section) = job.sections.get(section) {
        alone.append(&mark.to_string(), 0.0, section.format.clone());
    }
    alone.round_output_to_gui = false;
    let galley = fonts.layout_job(alone);
    let width = galley
        .rows
        .iter()
        .flat_map(|row| &row.glyphs)
        .map(|glyph| glyph.advance_width)
        .sum();
    let room = job.effective_wrap_width();
    let mut taken: f32 = shaped.cells[line.cells.clone()]
        .iter()
        .map(|cell| cell.width)
        .sum();
    while !line.cells.is_empty() && taken + width > room {
        line.cells.end -= 1;
        taken -= shaped.cells[line.cells.end].width;
    }
    shaped.pieces.push(galley);
    line.ellipsis = Some((shaped.pieces.len() - 1, width));
}

/// Draws glyphs of pieces into one row.
struct RowPainter<'a> {
    job: &'a LayoutJob,
    shaped: &'a Shaped,
    row: egui::epaint::text::Row,
    height: f32,
    pixels_per_point: f32,
}

impl RowPainter<'_> {
    fn round(&self, x: f32) -> f32 {
        (x * self.pixels_per_point).round() / self.pixels_per_point
    }

    /// Glyphs of a piece whose left edge is at `x`, in a section's colour.
    fn glyphs(&mut self, piece: usize, glyphs: Range<usize>, x: f32, section: usize) {
        let Some(source) = self.shaped.pieces[piece].rows.first() else {
            return;
        };
        let format = &self.job.sections[section].format;
        let lower = self.height - source.size.y;
        let offset = vec2(x, self.round(format.valign.to_factor() * lower));
        let mesh: &mut Mesh = &mut self.row.visuals.mesh;
        for glyph in &source.glyphs[glyphs] {
            let mut placed = *glyph;
            placed.pos += offset;
            placed.first_vertex = mesh.vertices.len() as u32;
            self.row.glyphs.push(placed);
            if glyph.uv_rect.is_nothing() {
                continue;
            }
            let first = glyph.first_vertex as usize;
            let Some(corners) = source.visuals.mesh.vertices.get(first..first + 4) else {
                continue;
            };
            let index = placed.first_vertex;
            mesh.add_triangle(index, index + 1, index + 2);
            mesh.add_triangle(index + 2, index + 1, index + 3);
            // egui slants by moving the top a quarter of the height.
            let slant = if format.italics {
                (corners[2].pos.y - corners[0].pos.y) * 0.25
            } else {
                0.0
            };
            for (corner, vertex) in corners.iter().enumerate() {
                let slant = if corner < 2 { slant } else { 0.0 };
                mesh.vertices.push(Vertex {
                    pos: vertex.pos + offset + vec2(slant, 0.0),
                    uv: vertex.uv,
                    color: format.color,
                });
            }
        }
    }
}

impl Rows {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        base: &Galley,
        job: &LayoutJob,
        shaped: &Shaped,
        line: &Line,
        order: &[usize],
        (right_to_left, paragraph): (bool, Range<usize>),
        ends_with_newline: bool,
    ) {
        let ppp = self.pixels_per_point;
        let round = |x: f32| (x * ppp).round() / ppp;
        let cells = &shaped.cells[line.cells.clone()];
        // Spaces at the end of a line hang outside it.
        let hanging = if job.keep_trailing_whitespace {
            0
        } else {
            cells.iter().rev().take_while(|cell| cell.space).count()
        };
        let visible = line.cells.start..line.cells.end - hanging;
        let mut height = 0.0f32;
        for cell in cells {
            if let Some(row) = cell
                .piece
                .and_then(|piece| shaped.pieces[piece].rows.first())
            {
                height = height.max(row.size.y);
            }
        }
        if height == 0.0 {
            height = base.rows.first().map_or(0.0, |row| row.size.y);
        }
        let mut row = base
            .rows
            .first()
            .map(|placed| (*placed.row).clone())
            .expect("egui always lays out one row");
        row.glyphs.clear();
        row.visuals = Default::default();
        let mut painter = RowPainter {
            job,
            shaped,
            row,
            height,
            pixels_per_point: ppp,
        };
        let mut pen = 0.0f32;
        let mut map = Vec::with_capacity(order.len());
        let section = cells.last().map_or(0, |cell| cell.section);
        if let Some((piece, width)) = line.ellipsis.filter(|_| right_to_left) {
            let count = shaped.pieces[piece].rows[0].glyphs.len();
            painter.glyphs(piece, 0..count, 0.0, section);
            pen += width;
        }
        // Neighbours from one piece keep the distances they were shaped at:
        // the piece is put on a whole pixel once, as egui does with a line.
        let mut placed: Option<(usize, f32, f32)> = None;
        for index in order {
            if !visible.contains(index) {
                continue;
            }
            let cell = &shaped.cells[*index];
            if let Some(piece) = cell.piece {
                let origin = match placed {
                    Some((last, origin, end))
                        if last == piece && (end - cell.left).abs() < 0.001 =>
                    {
                        origin
                    }
                    _ => round(pen - cell.left),
                };
                painter.glyphs(piece, cell.glyphs.clone(), origin, cell.section);
                placed = Some((piece, origin, cell.left + cell.width));
            }
            let right = pen + cell.width;
            map.push((cell.bytes.clone(), cell.level.is_rtl(), [pen, right]));
            pen = right;
        }
        if let Some((piece, width)) = line.ellipsis.filter(|_| !right_to_left) {
            let count = shaped.pieces[piece].rows[0].glyphs.len();
            painter.glyphs(piece, 0..count, round(pen), section);
            pen += width;
        }
        let mut row = painter.row;
        row.size = vec2(pen, height);
        let vertices = row.visuals.mesh.vertices.len();
        row.visuals.glyph_vertex_range = 0..vertices;
        row.visuals.mesh_bounds = row.visuals.mesh.calc_bounds();
        let left = match self.direction {
            // Kept trailing spaces in a right-to-left row hang off its left edge.
            LayoutDirection::InputField { .. } if right_to_left => job.wrap.max_width - pen,
            LayoutDirection::InputField { align_right: true } => {
                (job.wrap.max_width - pen).max(0.0)
            }
            LayoutDirection::InputField { align_right: false } => 0.0,
            LayoutDirection::Text(_) => match job.halign {
                Align::Min => 0.0,
                Align::Center => round(-pen * 0.5),
                Align::Max => round(-pen),
            },
        };
        for (.., x) in &mut map {
            x[0] += left;
            x[1] += left;
        }
        self.map.push(MapRow {
            bytes: match (cells.first(), cells.last()) {
                (Some(first), Some(last)) => first.bytes.start..last.bytes.end,
                _ => paragraph,
            },
            right_to_left,
            cells: map,
            x: [left, left + pen],
            y: [self.bottom, self.bottom + height],
        });
        self.placed.push(PlacedRow {
            pos: pos2(left, self.bottom),
            row: Arc::new(row),
            ends_with_newline,
        });
        self.bottom = round(self.bottom + height);
    }
}

#[cfg(test)]
#[path = "bidi_text/tests.rs"]
pub(crate) mod tests;
