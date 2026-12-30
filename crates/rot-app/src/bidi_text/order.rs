//! The order a line of mixed text is read and shown in: whole characters
//! with their direction, and where the caret goes. It needs no fonts, so
//! the keyboard can move a caret before the text is drawn.
use rot_scene::localization::direction::TextDirection;
use std::ops::Range;
use unicode_bidi::{Level, ParagraphBidiInfo};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn base_level(direction: TextDirection) -> Option<Level> {
    match direction {
        TextDirection::Automatic => None,
        TextDirection::LeftToRight => Some(Level::ltr()),
        TextDirection::RightToLeft => Some(Level::rtl()),
    }
}

/// Where a caret sits: a byte offset between two characters, and which of
/// the two it touches. Where the direction changes, those are different
/// places on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub at: usize,
    /// It touches the character after it, or the end of the line when there
    /// is none. Off, it touches the character before it, or the start of
    /// the line.
    pub before: bool,
}

/// One whole character (an extended grapheme cluster).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cluster {
    pub bytes: Range<usize>,
    pub right_to_left: bool,
}

/// One line's characters from left to right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualOrder {
    pub(super) clusters: Vec<Cluster>,
    /// The line itself starts at the right.
    pub right_to_left: bool,
    length: usize,
}

impl VisualOrder {
    pub fn new(text: &str, direction: TextDirection) -> Self {
        let info = ParagraphBidiInfo::new(text, base_level(direction));
        let (levels, runs) = info.visual_runs(0..text.len());
        let mut clusters = Vec::new();
        for run in runs {
            let right_to_left = levels[run.start].is_rtl();
            let first = clusters.len();
            clusters.extend(text[run.clone()].grapheme_indices(true).map(|(at, part)| {
                let start = run.start + at;
                Cluster {
                    bytes: start..start + part.len(),
                    right_to_left,
                }
            }));
            if right_to_left {
                clusters[first..].reverse();
            }
        }
        Self {
            clusters,
            right_to_left: info.paragraph_level.is_rtl(),
            length: text.len(),
        }
    }

    /// The gap between two characters, counted from the left, that a caret
    /// is drawn in.
    pub(crate) fn gap(&self, caret: Caret) -> usize {
        let edge = |start: bool| {
            if start == self.right_to_left {
                self.clusters.len()
            } else {
                0
            }
        };
        if !caret.before && caret.at == 0 {
            return edge(true);
        }
        if caret.before && caret.at >= self.length {
            return edge(false);
        }
        let touches = |cluster: &Cluster| {
            if caret.before {
                cluster.bytes.contains(&caret.at)
            } else {
                cluster.bytes.start < caret.at && caret.at <= cluster.bytes.end
            }
        };
        self.clusters.iter().position(touches).map_or(0, |index| {
            // The far side of a character is its right when it runs that way.
            index + usize::from(self.clusters[index].right_to_left == caret.before)
        })
    }

    /// One character to the left or right on screen; the caret then touches
    /// the character it crossed. At the end of the line it stays.
    pub fn step(&self, caret: Caret, right: bool) -> Caret {
        let gap = self.gap(caret);
        let crossed = if right {
            self.clusters.get(gap)
        } else {
            gap.checked_sub(1).map(|index| &self.clusters[index])
        };
        crossed.map_or(caret, |cluster| {
            // Moving the way it runs passes its end; the other way, its start.
            let before = cluster.right_to_left == right;
            Caret {
                at: if before {
                    cluster.bytes.start
                } else {
                    cluster.bytes.end
                },
                before,
            }
        })
    }
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
