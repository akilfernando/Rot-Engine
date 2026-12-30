//! Text to pieces egui has shaped: each word in one go, so its letters join,
//! and for every character of it the glyphs and the width it got.
use super::mirror::mirrored;
use eframe::egui;
use egui::epaint::text::{FontsView, Galley, Glyph, LayoutJob, LayoutSection, TextFormat};
use egui::Color32;
use rot_scene::localization::direction::is_right_to_left;
use std::ops::Range;
use std::sync::Arc;
use unicode_bidi::Level;
use unicode_segmentation::UnicodeSegmentation;

/// The longest part of a word shaped at once, in characters.
const MAX_WORD: usize = 128;

/// One whole character, in reading order, with what is drawn for it.
#[derive(Clone, Debug)]
pub(super) struct Cell {
    pub bytes: Range<usize>,
    pub level: Level,
    /// The section whose colour and slant it takes.
    pub section: usize,
    pub width: f32,
    /// Its glyphs, in one of the pieces: none for a mark nobody sees, and
    /// for the later letters of a ligature.
    pub piece: Option<usize>,
    pub glyphs: Range<usize>,
    /// Where it starts from the piece's left edge.
    pub left: f32,
    pub space: bool,
    /// A line may end after it.
    pub break_after: bool,
}

/// The pieces of one text, and its characters in reading order.
#[derive(Default)]
pub(super) struct Shaped {
    pub pieces: Vec<Arc<Galley>>,
    pub cells: Vec<Cell>,
}

/// How a character is handed to the shaper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// With its neighbours: a right-to-left letter in a right-to-left run,
    /// or anything else in a left-to-right one.
    Word {
        right_to_left: bool,
    },
    /// By itself, turned round when it has a mirror image. egui guesses a
    /// run's direction from its letters, so what has none, or runs against
    /// its own letters, must not be shaped as a run.
    Alone,
    Space,
    /// A direction mark: it takes no room and draws nothing.
    Mark,
}

fn kind(part: &str, level: Level) -> Kind {
    let Some(first) = part.chars().next() else {
        return Kind::Mark;
    };
    if matches!(
        first,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
    ) || first.is_control() && first != '\t'
    {
        return Kind::Mark;
    }
    if first.is_whitespace() {
        return Kind::Space;
    }
    if level.is_rtl() == is_right_to_left(first) {
        return Kind::Word {
            right_to_left: level.is_rtl(),
        };
    }
    Kind::Alone
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}')
}

/// Whether a line may end between two characters: after a space, after a
/// hyphen inside a word, and around Chinese and Japanese characters, but
/// never before a closing mark. As egui wraps text without right-to-left
/// letters.
fn breaks_between(before: &str, after: &str) -> bool {
    let (Some(last), Some(next)) = (before.chars().next(), after.chars().next()) else {
        return false;
    };
    let glue = |c: char| matches!(c, '\u{A0}' | '\u{202F}' | '\u{2007}');
    if last.is_whitespace() || last == '\u{200B}' {
        return !glue(last) && !next.is_whitespace();
    }
    if next.is_whitespace() {
        return false;
    }
    if matches!(last, '-' | '–' | '—') {
        return next.is_alphabetic();
    }
    (is_cjk(last) || is_cjk(next))
        && !")]｝〕〉》」』】〙〗〟'\"｠»ヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖ々〻‐゠–〜?!‼⁇⁈⁉・、:;,。.！％），．：；？］”’…"
            .contains(next)
}

/// A section's look without its colour and slant, which are put on the
/// glyphs afterwards: a word stays joined across a change of either.
fn style(format: &TextFormat) -> TextFormat {
    TextFormat {
        color: Color32::PLACEHOLDER,
        italics: false,
        ..format.clone()
    }
}

fn piece(fonts: &mut FontsView<'_>, text: String, format: TextFormat) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text, format);
    job.break_on_newline = false;
    job.round_output_to_gui = false;
    job.keep_trailing_whitespace = true;
    fonts.layout_job(job)
}

fn glyphs(galley: &Galley) -> &[Glyph] {
    galley.rows.first().map_or(&[], |row| &row.glyphs)
}

fn advance(glyphs: &[Glyph]) -> f32 {
    glyphs.iter().map(|glyph| glyph.advance_width).sum()
}

fn invisible(glyph: &Glyph) -> bool {
    glyph.advance_width == 0.0 && glyph.uv_rect.is_nothing()
}

/// How many of a right-to-left run's glyphs are real. epaint 0.37 keeps one
/// glyph for each character by adding empty ones after a ligature, which it
/// counts from the left: a right-to-left run gets them all at its end, one
/// for each character beyond those of its first cluster.
fn real_glyphs(glyphs: &[Glyph], chars: &[char]) -> usize {
    let (count, length) = (glyphs.len(), chars.len());
    for first in 1..length.min(count + 1) {
        let Some(real) = count
            .checked_sub(length - first)
            .filter(|real| *real >= first)
        else {
            continue;
        };
        let filler = glyphs[real..]
            .iter()
            .zip(&chars[first..])
            .all(|(glyph, c)| invisible(glyph) && glyph.chr == *c);
        if filler
            && glyphs[real - first..real]
                .iter()
                .all(|glyph| glyph.chr == chars[0])
        {
            return real;
        }
    }
    count
}

/// Which character each glyph belongs to, both in reading order: a glyph
/// names its cluster's first character but not where that is, and whether it
/// takes room. Of the ways to match them, the one with the fewest ligatures,
/// then the one where each cluster starts with a glyph that takes room and
/// its dots and marks do not, then the most clusters. None when they do not
/// match.
fn owners(glyphs: &[(char, bool)], parts: &[char]) -> Option<Vec<usize>> {
    const LIGATURE: i32 = 1000;
    const ODD: i32 = 10;
    const NEVER: i32 = i32::MAX / 2;
    if glyphs.first().map(|(c, _)| c) != parts.first() || parts.is_empty() {
        return None;
    }
    if glyphs.len() == parts.len()
        && glyphs
            .iter()
            .zip(parts)
            .all(|((c, wide), part)| c == part && *wide)
    {
        return Some((0..parts.len()).collect());
    }
    let mut costs = vec![NEVER; parts.len()];
    costs[0] = 0;
    // Per later glyph and part: the part the glyph before it belonged to.
    let mut from = Vec::with_capacity(glyphs.len());
    for (glyph, wide) in &glyphs[1..] {
        let mut next = vec![NEVER; parts.len()];
        let mut came = vec![0; parts.len()];
        let stay = if *wide { ODD } else { 0 };
        let start = if *wide { -1 } else { ODD - 1 };
        // The cheapest part at least two before this one.
        let mut far = (NEVER, 0);
        for part in 0..parts.len() {
            if let Some(old) = part.checked_sub(2) {
                if costs[old] < far.0 {
                    far = (costs[old], old);
                }
            }
            if parts[part] != *glyph {
                continue;
            }
            let mut best = (costs[part] + stay, part);
            if part > 0 && costs[part - 1] + start < best.0 {
                best = (costs[part - 1] + start, part - 1);
            }
            if far.0 + LIGATURE + start < best.0 {
                best = (far.0 + LIGATURE + start, far.1);
            }
            next[part] = best.0;
            came[part] = best.1;
        }
        costs = next;
        from.push(came);
    }
    let (mut part, cost) = costs
        .iter()
        .enumerate()
        .map(|(part, cost)| {
            let last = part + 1 == parts.len();
            (part, cost.saturating_add(if last { 0 } else { LIGATURE }))
        })
        .min_by_key(|(_, cost)| *cost)?;
    if cost >= NEVER {
        return None;
    }
    let mut owners = vec![part];
    for came in from.iter().rev() {
        part = came[part];
        owners.push(part);
    }
    owners.reverse();
    Some(owners)
}

struct Shaper<'a, 'f> {
    fonts: &'a mut FontsView<'f>,
    job: &'a LayoutJob,
    out: Shaped,
}

/// A character still to be shaped.
struct Part<'t> {
    bytes: Range<usize>,
    text: &'t str,
    level: Level,
    section: usize,
    break_after: bool,
}

impl Part<'_> {
    fn cell(&self) -> Cell {
        Cell {
            bytes: self.bytes.clone(),
            level: self.level,
            section: self.section,
            width: 0.0,
            piece: None,
            glyphs: 0..0,
            left: 0.0,
            space: false,
            break_after: self.break_after,
        }
    }
}

impl Shaper<'_, '_> {
    fn format(&self, section: usize) -> TextFormat {
        self.job
            .sections
            .get(section)
            .map(|section| style(&section.format))
            .unwrap_or_default()
    }

    fn add(&mut self, galley: Arc<Galley>) -> usize {
        self.out.pieces.push(galley);
        self.out.pieces.len() - 1
    }

    /// One character by itself, or a space.
    fn alone(&mut self, part: &Part<'_>, space: bool) {
        let text = if part.level.is_rtl() {
            part.text.chars().map(mirrored).collect()
        } else {
            part.text.to_owned()
        };
        let format = self.format(part.section);
        let galley = piece(self.fonts, text, format);
        let count = glyphs(&galley).len();
        let width = advance(glyphs(&galley));
        let piece = Some(self.add(galley));
        self.out.cells.push(Cell {
            width,
            piece,
            glyphs: 0..count,
            space,
            ..part.cell()
        });
    }

    /// A word, or as much of one as is shaped at once. Where its size or
    /// font changes inside, it is shaped whole in each of them and every
    /// letter taken from its own, so all of them join.
    fn word(&mut self, parts: &[Part<'_>], right_to_left: bool) {
        let start = self.out.cells.len();
        self.out.cells.extend(parts.iter().map(Part::cell));
        let mut done: Vec<TextFormat> = Vec::new();
        for part in parts {
            let format = self.format(part.section);
            if done.contains(&format) {
                continue;
            }
            self.shape(parts, 0..parts.len(), &format, right_to_left, start, true);
            done.push(format);
        }
    }

    /// Shape `range` of a word in one format and fill in the cells that have
    /// that format.
    fn shape(
        &mut self,
        parts: &[Part<'_>],
        range: Range<usize>,
        format: &TextFormat,
        right_to_left: bool,
        start: usize,
        split_by_font: bool,
    ) {
        let word = &parts[range.clone()];
        let text: String = word.iter().map(|part| part.text).collect();
        let galley = piece(self.fonts, text, format.clone());
        let all = glyphs(&galley);
        // A letter the word's font lacks comes from another one. egui sets
        // each font's letters down from left to right: right for Latin, but
        // here they are shaped apart and placed in their own order.
        if right_to_left && split_by_font && word.len() > 1 {
            let face = |glyph: &Glyph| (glyph.font_face_ascent, glyph.font_face_height);
            if all.windows(2).any(|pair| face(&pair[0]) != face(&pair[1])) {
                let faces: Vec<_> = word
                    .iter()
                    .map(|part| {
                        let alone = piece(self.fonts, part.text.to_owned(), format.clone());
                        glyphs(&alone).first().map(face)
                    })
                    .collect();
                let mut from = 0;
                for to in 1..=faces.len() {
                    if to == faces.len() || faces[to] != faces[from] {
                        let part = range.start + from..range.start + to;
                        self.shape(parts, part, format, right_to_left, start, false);
                        from = to;
                    }
                }
                return;
            }
        }
        let firsts: Vec<char> = word
            .iter()
            .filter_map(|part| part.text.chars().next())
            .collect();
        let chars: Vec<char> = word.iter().flat_map(|part| part.text.chars()).collect();
        let count = if right_to_left {
            real_glyphs(all, &chars)
        } else {
            all.len()
        };
        // Glyphs in reading order; an accent of its own belongs to the
        // letter before it.
        let at = |index: usize| {
            if right_to_left {
                count - 1 - index
            } else {
                index
            }
        };
        let mut owner: Vec<usize> = Vec::with_capacity(count);
        let matched = if right_to_left {
            let names: Vec<_> = (0..count)
                .map(|index| &all[at(index)])
                .map(|glyph| (glyph.chr, glyph.advance_width > 0.0))
                .collect();
            owners(&names, &firsts)
        } else if count == chars.len() {
            for (index, part) in word.iter().enumerate() {
                owner.extend(part.text.chars().map(|_| index));
            }
            Some(owner)
        } else {
            None
        };
        // A run that cannot be matched is one long ligature.
        let owner = matched.unwrap_or_else(|| vec![0; count]);
        let mut pens = Vec::with_capacity(count + 1);
        let mut pen = 0.0;
        for glyph in &all[..count] {
            pens.push(pen);
            pen += glyph.advance_width;
        }
        pens.push(pen);
        // Zero-width followers of a Latin ligature share its width, as every
        // later letter of any ligature does.
        let empty = |index: usize| {
            (0..count)
                .filter(|glyph| owner[*glyph] == index)
                .all(|glyph| invisible(&all[at(glyph)]))
        };
        let shown: Vec<bool> = (0..word.len()).map(|index| !empty(index)).collect();
        let index = self.add(Arc::clone(&galley));
        let mut first = 0;
        while first < word.len() {
            let mut end = first + 1;
            while end < word.len() && !shown[end] {
                end += 1;
            }
            let own: Vec<usize> = (0..count)
                .filter(|glyph| (first..end).contains(&owner[*glyph]))
                .map(at)
                .collect();
            let glyph_range = match (own.iter().min(), own.iter().max()) {
                (Some(low), Some(high)) => *low..*high + 1,
                _ => 0..0,
            };
            let left = pens[glyph_range.start];
            let share = (pens[glyph_range.end] - left) / (end - first) as f32;
            for offset in 0..end - first {
                let cell = &mut self.out.cells[start + range.start + first + offset];
                if style(&self.job.sections[cell.section].format) != *format {
                    continue;
                }
                let steps = if right_to_left {
                    end - first - 1 - offset
                } else {
                    offset
                };
                cell.piece = Some(index);
                cell.glyphs = if offset == 0 {
                    glyph_range.clone()
                } else {
                    0..0
                };
                cell.left = left + share * steps as f32;
                cell.width = share;
            }
            first = end;
        }
    }
}

/// Shape one paragraph, `text` being all of `job`'s and `paragraph` its
/// part between line breaks. `levels` has one level for each byte of it.
pub(super) fn shape(
    fonts: &mut FontsView<'_>,
    job: &LayoutJob,
    paragraph: Range<usize>,
    levels: &[Level],
) -> Shaped {
    let text = &job.text[paragraph.clone()];
    let mut section = 0;
    let mut parts: Vec<(Kind, Part<'_>)> = Vec::new();
    for (at, part) in text.grapheme_indices(true) {
        let bytes = paragraph.start + at..paragraph.start + at + part.len();
        while job
            .sections
            .get(section)
            .is_some_and(|section: &LayoutSection| section.byte_range.end.0 <= bytes.start)
            && section + 1 < job.sections.len()
        {
            section += 1;
        }
        let level = levels[at];
        if let Some((_, last)) = parts.last_mut() {
            last.break_after = breaks_between(last.text, part);
        }
        parts.push((
            kind(part, level),
            Part {
                bytes,
                text: part,
                level,
                section,
                break_after: false,
            },
        ));
    }
    let mut shaper = Shaper {
        fonts,
        job,
        out: Shaped::default(),
    };
    let mut parts = parts.into_iter().peekable();
    let mut word = Vec::new();
    while let Some((kind, part)) = parts.next() {
        match kind {
            Kind::Mark => shaper.out.cells.push(part.cell()),
            Kind::Space => shaper.alone(&part, true),
            Kind::Alone => shaper.alone(&part, false),
            Kind::Word { right_to_left } => {
                let ends = part.break_after
                    || word.len() + 1 >= MAX_WORD
                    || parts
                        .peek()
                        .is_none_or(|(next, after)| *next != kind || after.level != part.level);
                word.push(part);
                if ends {
                    shaper.word(&word, right_to_left);
                    word.clear();
                }
            }
        }
    }
    shaper.out
}

#[cfg(test)]
mod tests {
    use super::owners;

    /// Capital letters stand for glyphs that take no room.
    fn owned(glyphs: &str, parts: &str) -> Option<Vec<usize>> {
        let glyphs: Vec<_> = glyphs
            .chars()
            .map(|c| (c.to_ascii_lowercase(), c.is_lowercase()))
            .collect();
        owners(&glyphs, &parts.chars().collect::<Vec<_>>())
    }

    #[test]
    fn glyphs_find_the_letters_they_were_made_from() {
        assert_eq!(owned("abc", "abc"), Some(vec![0, 1, 2]));
        // A letter with a dot of its own is two glyphs, twice in a row too.
        assert_eq!(owned("aAbc", "abc"), Some(vec![0, 0, 1, 2]));
        assert_eq!(owned("bBbBBb", "bbb"), Some(vec![0, 0, 1, 1, 1, 2]));
        // b and c are one ligature; then a, b and c are.
        assert_eq!(owned("ab", "abc"), Some(vec![0, 1]));
        assert_eq!(owned("a", "abc"), Some(vec![0]));
        // The word for God: the ligature is of the last three letters.
        assert_eq!(owned("al", "allh"), Some(vec![0, 1]));
        // Two lams and an alef: only the second lam joins the alef.
        assert_eq!(owned("ll", "lla"), Some(vec![0, 1]));
        assert_eq!(owned("x", "abc"), None);
        assert_eq!(owned("ax", "abc"), None);
        assert_eq!(owned("", ""), None);
    }
}
