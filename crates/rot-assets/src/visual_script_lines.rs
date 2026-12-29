//! Which lines of the generated Lua each action became, so a debugger can
//! stop on an action. The lines are beside the text, never in it.
use std::cell::RefCell;

/// One action's lines in the generated Lua, counting from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionLine {
    /// The action's place in the file, such as `events[0].actions[2].then[0]`.
    pub path: String,
    /// Its first and last line, the actions inside it included.
    pub first: u32,
    pub last: u32,
    /// The first line that runs when the action starts: where it stops.
    pub stop: u32,
}

/// Every action's lines, an action before the actions inside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionLines(Vec<ActionLine>);

impl ActionLines {
    pub fn iter(&self) -> impl Iterator<Item = &ActionLine> {
        self.0.iter()
    }

    pub fn path(&self, path: &str) -> Option<&ActionLine> {
        self.0.iter().find(|action| action.path == path)
    }

    /// The lines actions stop on, in order and without repeats.
    pub fn stops(&self) -> Vec<u32> {
        let mut stops: Vec<u32> = self.0.iter().map(|action| action.stop).collect();
        stops.sort_unstable();
        stops.dedup();
        stops
    }

    /// The innermost action a line belongs to; none for the code around them.
    pub fn at_line(&self, line: u32) -> Option<&ActionLine> {
        self.0
            .iter()
            .rev()
            .find(|action| (action.first..=action.last).contains(&line))
    }
}

/// The text an action's Lua was written to, before the parts are put together.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// The event being compiled.
    Event,
    Functions,
    Listeners,
    Callback(usize),
    /// The finished text.
    Whole,
}

struct Mark {
    path: String,
    part: Part,
    start: usize,
    end: usize,
}

/// The byte range each action wrote, moved along as the parts are joined.
#[derive(Default)]
pub(super) struct Marks(RefCell<Vec<Mark>>);

impl Marks {
    /// An action begins at `start` of the text being written.
    pub(super) fn open(&self, path: &str, start: usize) -> usize {
        let mut marks = self.0.borrow_mut();
        marks.push(Mark {
            path: path.to_owned(),
            part: Part::Event,
            start,
            end: start,
        });
        marks.len() - 1
    }

    pub(super) fn close(&self, mark: usize, end: usize) {
        self.0.borrow_mut()[mark].end = end;
    }

    /// The text of `from` goes into `to`, `by` bytes from its start.
    pub(super) fn moved(&self, from: Part, to: Part, by: usize) {
        for mark in self.0.borrow_mut().iter_mut() {
            if mark.part == from {
                mark.part = to;
                mark.start += by;
                mark.end += by;
            }
        }
    }

    /// The marks as lines of the finished text.
    pub(super) fn lines(&self, text: &str) -> ActionLines {
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let line_of = |at: usize| starts.partition_point(|start| *start <= at) as u32;
        let marks = self.0.borrow();
        let mut order: Vec<&Mark> = marks.iter().collect();
        order.sort_by_key(|mark| (mark.start, std::cmp::Reverse(mark.end)));
        let mut lines: Vec<ActionLine> = order
            .iter()
            .map(|mark| {
                let first = line_of(mark.start);
                // `do` and a condition that is always true run no code of
                // their own, so Lua never reports their lines.
                let skipped = text[mark.start..mark.end]
                    .lines()
                    .take_while(|line| matches!(line.trim(), "do" | "while true do"))
                    .count() as u32;
                ActionLine {
                    path: mark.path.clone(),
                    first,
                    last: line_of(mark.end.saturating_sub(1).max(mark.start)),
                    stop: first + skipped,
                }
            })
            .collect();
        // An If that is always true starts with its first action.
        for index in (0..lines.len()).rev() {
            let mark = order[index];
            if text[mark.start..mark.end]
                .trim_start()
                .starts_with("if true then\n")
            {
                if let Some(inner) = lines
                    .get(index + 1)
                    .filter(|inner| inner.path == format!("{}.then[0]", mark.path))
                {
                    lines[index].stop = inner.stop;
                }
            }
        }
        ActionLines(lines)
    }
}
