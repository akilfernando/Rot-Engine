//! Input Field text being edited: a caret and a selection,
//! counted in whole characters as a player sees them (extended grapheme
//! clusters), so an accented letter, an emoji or a flag is never split.
//! Positions are byte offsets into the text, always on a character boundary.
use crate::bidi_text::{Caret, FieldCaret, VisualOrder};
use rot_scene::game_ui::UiInputField;
use rot_scene::localization::direction::{has_right_to_left, TextDirection};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// The caret and the other end of the selection. Equal when nothing is
/// selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    pub caret: usize,
    pub anchor: usize,
    /// Draw the caret with the following character. This matters at a
    /// change in direction or a soft wrap.
    pub before: bool,
    pub row_edge: bool,
}

impl Selection {
    pub fn at(caret: usize) -> Self {
        Self {
            caret,
            anchor: caret,
            ..Self::default()
        }
    }

    /// The caret at the end of a text, on the side its line ends on.
    pub fn end(text: &str) -> Self {
        Self {
            before: has_right_to_left(text),
            ..Self::at(text.len())
        }
    }

    /// Where the caret is drawn.
    pub fn place(self) -> Caret {
        Caret {
            at: self.caret,
            before: self.before,
        }
    }

    pub fn field_place(self) -> FieldCaret {
        FieldCaret {
            position: self.place(),
            row_edge: self.row_edge,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn is_empty(self) -> bool {
        self.caret == self.anchor
    }

    /// The caret moved to `to`: a Shift move keeps the anchor, any other
    /// clears the selection.
    pub fn moved(self, to: Caret, extend: bool) -> Self {
        Self {
            caret: to.at,
            anchor: if extend { self.anchor } else { to.at },
            before: to.before,
            row_edge: false,
        }
    }

    pub fn moved_in_field(self, to: FieldCaret, extend: bool) -> Self {
        Self {
            row_edge: to.row_edge,
            ..self.moved(to.position, extend)
        }
    }

    /// Held inside `text`, each end on a character boundary.
    pub fn clamped(self, text: &str) -> Self {
        Self {
            caret: snap(text, self.caret),
            anchor: snap(text, self.anchor),
            ..self
        }
    }
}

/// Where an arrow key, or Home and End, take the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// The left and right end of the line, as Command does on a Mac.
    LineLeft,
    LineRight,
    /// Where the line starts and ends to a reader.
    Start,
    End,
}

/// The caret after a step. In text with right-to-left letters Left and Right
/// go one character that way on screen, whichever way it reads there, and
/// words go the way the line reads. Without Shift a step from a selection
/// goes to its left or right end.
pub(crate) fn step(text: &str, selection: Selection, step: Step, extend: bool) -> Caret {
    let at = selection.caret;
    let mixed = has_right_to_left(text);
    let start = Caret::default();
    let end = Caret {
        at: text.len(),
        before: mixed,
    };
    if !mixed {
        return step_left_to_right(text, selection, step, extend);
    }
    let order = VisualOrder::new(text, TextDirection::Automatic);
    let right = matches!(step, Step::Right | Step::WordRight | Step::LineRight);
    // Toward the end of the text, as the line reads.
    let onward = right != order.right_to_left;
    match step {
        Step::Start => start,
        Step::End => end,
        Step::LineLeft | Step::LineRight => {
            if onward {
                end
            } else {
                start
            }
        }
        // To the far side of the word it crossed.
        Step::WordLeft | Step::WordRight => {
            if onward {
                Caret {
                    at: next_word(text, at),
                    before: false,
                }
            } else {
                Caret {
                    at: previous_word(text, at),
                    before: true,
                }
            }
        }
        Step::Left | Step::Right if !extend && !selection.is_empty() => {
            let range = selection.range();
            // Both ends as they are drawn: at the selected text.
            let ends = [
                Caret {
                    at: range.start,
                    before: true,
                },
                Caret {
                    at: range.end,
                    before: false,
                },
            ];
            if (order.gap(ends[0]) < order.gap(ends[1])) == right {
                ends[1]
            } else {
                ends[0]
            }
        }
        Step::Left | Step::Right => order.step(selection.place(), right),
    }
}

/// Password dots are always left to right. Word movement uses the field
/// edges so the movement never reveals word boundaries.
pub(crate) fn step_password(text: &str, selection: Selection, step: Step, extend: bool) -> Caret {
    let step = match step {
        Step::WordLeft => Step::Start,
        Step::WordRight => Step::End,
        step => step,
    };
    step_left_to_right(text, selection, step, extend)
}

fn step_left_to_right(text: &str, selection: Selection, step: Step, extend: bool) -> Caret {
    let at = selection.caret;
    let at = match step {
        Step::Left if !extend && !selection.is_empty() => selection.range().start,
        Step::Right if !extend && !selection.is_empty() => selection.range().end,
        Step::Left => previous(text, at),
        Step::Right => next(text, at),
        Step::WordLeft => previous_word(text, at),
        Step::WordRight => next_word(text, at),
        Step::LineLeft | Step::Start => 0,
        Step::LineRight | Step::End => text.len(),
    };
    Caret { at, before: false }
}

/// The nearest character boundary at or after `at`, within the text.
pub(crate) fn snap(text: &str, at: usize) -> usize {
    if at >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(start, _)| start)
        .find(|start| *start >= at)
        .unwrap_or(text.len())
}

/// The boundary one character before `at`.
pub(crate) fn previous(text: &str, at: usize) -> usize {
    text.grapheme_indices(true)
        .map(|(start, _)| start)
        .take_while(|start| *start < at)
        .last()
        .unwrap_or(0)
}

/// The boundary one character after `at`.
pub(crate) fn next(text: &str, at: usize) -> usize {
    text.grapheme_indices(true)
        .map(|(start, grapheme)| start + grapheme.len())
        .find(|end| *end > at)
        .unwrap_or(text.len())
}

fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

/// The start of the word before `at`: Ctrl+Left.
pub(crate) fn previous_word(text: &str, at: usize) -> usize {
    text.split_word_bound_indices()
        .rfind(|(start, segment)| *start < at && is_word(segment))
        .map_or(0, |(start, _)| start)
}

/// The end of the word after `at`: Ctrl+Right.
pub(crate) fn next_word(text: &str, at: usize) -> usize {
    text.split_word_bound_indices()
        .map(|(start, segment)| (start + segment.len(), segment))
        .find(|(end, segment)| *end > at && is_word(segment))
        .map_or(text.len(), |(end, _)| end)
}

/// The word, or the run of spaces or punctuation, at `at`: what a double
/// click selects.
pub(crate) fn word_at(text: &str, at: usize) -> Range<usize> {
    let mut last = 0..0;
    for (start, segment) in text.split_word_bound_indices() {
        last = start..start + segment.len();
        if at < last.end {
            break;
        }
    }
    last
}

/// The text after `typed` replaces the selection, kept within `max_length`
/// Unicode scalar values (what the runtime checks) by dropping whole
/// characters from the end of what was typed. The caret follows it.
pub(crate) fn insert(
    text: &str,
    selection: Selection,
    typed: &str,
    field: &UiInputField,
) -> (String, Selection) {
    let range = selection.range();
    let kept = text.chars().count() - text[range.clone()].chars().count();
    let mut room = (field.max_length as usize).saturating_sub(kept);
    let typed: String = field.typed_chars(typed).collect();
    let mut fits = 0;
    for grapheme in typed.graphemes(true) {
        let count = grapheme.chars().count();
        if count > room {
            break;
        }
        room -= count;
        fits += grapheme.len();
    }
    let mut next = String::with_capacity(text.len() + fits);
    next.push_str(&text[..range.start]);
    next.push_str(&typed[..fits]);
    next.push_str(&text[range.end..]);
    let caret = snap(&next, range.start + fits);
    (next, Selection::at(caret))
}

/// The text without `range`, with the caret where it was.
pub(crate) fn remove(text: &str, range: Range<usize>) -> (String, Selection) {
    let mut next = String::with_capacity(text.len());
    next.push_str(&text[..range.start]);
    next.push_str(&text[range.end..]);
    let caret = snap(&next, range.start);
    (next, Selection::at(caret))
}

/// The selected text.
pub(crate) fn selected(text: &str, selection: Selection) -> &str {
    &text[selection.range()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "e" with a combining acute accent, a thumbs-up with a skin tone, a
    /// family joined by zero-width joiners, a flag of two regional
    /// indicators, and a heart with a variation selector.
    const MIXED: &str = "e\u{301}👍🏽👨\u{200d}👩\u{200d}👧🇳🇿❤\u{fe0f}a";

    fn walk(text: &str) -> Vec<usize> {
        let mut at = 0;
        let mut stops = vec![0];
        while at < text.len() {
            at = next(text, at);
            stops.push(at);
        }
        stops
    }

    #[test]
    fn the_caret_steps_over_whole_characters_both_ways() {
        let stops = walk(MIXED);
        let seen: Vec<&str> = stops.windows(2).map(|w| &MIXED[w[0]..w[1]]).collect();
        assert_eq!(
            seen,
            [
                "e\u{301}",
                "👍🏽",
                "👨\u{200d}👩\u{200d}👧",
                "🇳🇿",
                "❤\u{fe0f}",
                "a"
            ]
        );
        let mut back = vec![MIXED.len()];
        let mut at = MIXED.len();
        while at > 0 {
            at = previous(MIXED, at);
            back.push(at);
        }
        back.reverse();
        assert_eq!(back, stops);
        // A position inside a character snaps to its end.
        assert_eq!(snap(MIXED, 1), "e\u{301}".len());
        assert_eq!(snap(MIXED, 999), MIXED.len());
    }

    #[test]
    fn backspace_and_delete_ranges_remove_one_whole_character() {
        let flag = MIXED.find('🇳').unwrap();
        let after = next(MIXED, flag);
        let (gone, selection) = remove(MIXED, previous(MIXED, after)..after);
        assert_eq!(gone, "e\u{301}👍🏽👨\u{200d}👩\u{200d}👧❤\u{fe0f}a");
        assert_eq!(selection, Selection::at(flag));
        let (gone, _) = remove(MIXED, 0..next(MIXED, 0));
        assert!(gone.starts_with('👍'), "the accent went with its letter");
    }

    #[test]
    fn words_move_to_their_ends_and_a_double_click_takes_one() {
        let text = "Ada  King, Lovelace";
        assert_eq!(next_word(text, 0), 3);
        assert_eq!(next_word(text, 3), 9, "over the spaces to the end of King");
        assert_eq!(next_word(text, 9), text.len());
        assert_eq!(next_word(text, text.len()), text.len());
        assert_eq!(previous_word(text, text.len()), 11);
        assert_eq!(previous_word(text, 11), 5, "over the comma and space");
        assert_eq!(previous_word(text, 4), 0);
        assert_eq!(previous_word(text, 0), 0);
        assert_eq!(&text[word_at(text, 6)], "King");
        assert_eq!(&text[word_at(text, 3)], "  ");
        assert_eq!(&text[word_at(text, text.len())], "Lovelace");
        assert_eq!(word_at("", 0), 0..0);
    }

    #[test]
    fn insert_replaces_the_selection_within_the_length_in_whole_characters() {
        let field = |max_length| UiInputField {
            max_length,
            ..UiInputField::default()
        };
        let (text, selection) = insert("Ada", Selection::at(1), "l", &field(12));
        assert_eq!((text.as_str(), selection), ("Alda", Selection::at(2)));
        let over = Selection {
            caret: 1,
            anchor: 3,
            ..Selection::default()
        };
        let (text, selection) = insert("Alda", over, "x", &field(12));
        assert_eq!((text.as_str(), selection), ("Axa", Selection::at(2)));
        // Line breaks and control characters are removed.
        let (text, _) = insert("", Selection::at(0), "Ada\r\nKing\u{7}", &field(12));
        assert_eq!(text, "AdaKing");
        // Three scalar values left: the accented e (two) fits, the flag
        // (two more) does not, and nothing after it is taken.
        let (text, selection) = insert("abcde", Selection::at(5), "e\u{301}🇳🇿z", &field(8));
        assert_eq!(text, "abcdee\u{301}");
        assert_eq!(selection, Selection::at(text.len()));
        // A full field takes nothing, but typing over a selection fits.
        let (text, _) = insert("abcd", Selection::at(2), "x", &field(4));
        assert_eq!(text, "abcd");
        let (text, _) = insert(
            "abcd",
            Selection {
                caret: 2,
                anchor: 4,
                ..Selection::default()
            },
            "xy",
            &field(4),
        );
        assert_eq!(text, "abxy");
    }
}
