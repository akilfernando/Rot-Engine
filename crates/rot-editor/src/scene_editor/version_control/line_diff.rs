//! The difference between two texts, line by line: Myers' shortest edit
//! script (E. W. Myers, "An O(ND) Difference Algorithm and Its Variations",
//! 1986) between the parts that are not equal at both ends.
use std::collections::HashMap;

/// Changed lines searched for before the rest counts as replaced. The
/// search keeps its steps, which takes this many squared times 4 bytes.
const MAX_EDITS: usize = 1500;
/// Unchanged lines shown around a change.
const CONTEXT: usize = 3;
/// The most rows shown.
const MAX_ROWS: usize = 4000;
/// The most characters of a line shown.
const MAX_CHARS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Same,
    Removed,
    Added,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    Line {
        kind: Kind,
        /// Line numbers from 1, in the earlier and the present text.
        old: Option<usize>,
        new: Option<usize>,
        text: String,
    },
    /// This many unchanged lines are not shown.
    Skipped(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LineDiff {
    pub pieces: Vec<Piece>,
    pub added: usize,
    pub removed: usize,
    /// Changed lines past the most that are shown.
    pub left_out: usize,
    /// The texts differ too much to be lined up in the middle.
    pub replaced: bool,
    /// Line endings differ, or the last line's. When no piece is listed,
    /// nothing else does.
    pub endings: bool,
}

/// The lines and how each ends.
fn lines(text: &str) -> (Vec<&str>, Vec<&str>) {
    text.split_inclusive('\n')
        .map(|line| {
            let text = line.strip_suffix('\n').unwrap_or(line);
            line.split_at(text.strip_suffix('\r').unwrap_or(text).len())
        })
        .unzip()
}

/// Whether a line that stayed ends in another way, or the last line does, or
/// the lines of the two texts end in other ways altogether.
fn endings(old: &[&str], new: &[&str], same: &[(usize, usize)]) -> bool {
    let (Some(old_last), Some(new_last)) = (old.last(), new.last()) else {
        return false;
    };
    // A line that is the last no more got its end with the next one.
    let stayed =
        |(a, b): &(usize, usize)| old[*a] != new[*b] && !old[*a].is_empty() && !new[*b].is_empty();
    let kinds = |all: &[&str]| ["\n", "\r\n"].map(|kind| all.contains(&kind));
    let (old_kinds, new_kinds) = (kinds(old), kinds(new));
    // A text of one line without an end has none to compare.
    let ends = |kinds: [bool; 2]| kinds.contains(&true);
    old_last != new_last
        || same.iter().any(stayed)
        || ends(old_kinds) && ends(new_kinds) && old_kinds != new_kinds
}

fn shown(line: &str) -> String {
    match line.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

/// The lines that stay, as `(old, new)` pairs in order, or `None` when more
/// than `most` lines changed.
fn matches(old: &[u32], new: &[u32], most: usize) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (old.len() as isize, new.len() as isize);
    let most = most.min(old.len() + new.len()) as isize;
    // The furthest old line reached on diagonal `k` is at `k + middle`.
    let middle = most + 1;
    let mut reached = vec![0isize; (2 * middle + 1) as usize];
    // The points of diagonals -d to d before each step d.
    let mut steps: Vec<Vec<u32>> = Vec::new();
    for d in 0..=most {
        let known = (middle - d) as usize..=(middle + d) as usize;
        steps.push(reached[known].iter().map(|x| *x as u32).collect());
        for k in (-d..=d).step_by(2) {
            let at = (k + middle) as usize;
            let mut x = if k == -d || k != d && reached[at - 1] < reached[at + 1] {
                reached[at + 1]
            } else {
                reached[at - 1] + 1
            };
            while x < n && x - k < m && old[x as usize] == new[(x - k) as usize] {
                x += 1;
            }
            reached[at] = x;
            if x >= n && x - k >= m {
                return Some(walk_back(&steps, n, m));
            }
        }
    }
    None
}

/// Follows the furthest points back from the end to the start.
fn walk_back(steps: &[Vec<u32>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let mut same = Vec::new();
    let (mut x, mut y) = (n, m);
    for (d, points) in steps.iter().enumerate().rev() {
        let d = d as isize;
        let before = |k: isize| points[(k + d) as usize] as isize;
        let k = x - y;
        let (from_x, from_y) = if d == 0 {
            (0, 0)
        } else {
            let from = if k == -d || k != d && before(k - 1) < before(k + 1) {
                k + 1
            } else {
                k - 1
            };
            (before(from), before(from) - from)
        };
        while x > from_x && y > from_y {
            x -= 1;
            y -= 1;
            same.push((x as usize, y as usize));
        }
        (x, y) = (from_x, from_y);
    }
    same.reverse();
    same
}

/// A number for each line; equal lines get the same one.
fn number<'a>(lines: &[&'a str], numbers: &mut HashMap<&'a str, u32>) -> Vec<u32> {
    lines
        .iter()
        .map(|line| {
            let next = numbers.len() as u32;
            *numbers.entry(line).or_insert(next)
        })
        .collect()
}

pub(crate) fn compare(old: &str, new: &str) -> LineDiff {
    compare_within(old, new, MAX_EDITS, MAX_ROWS)
}

fn compare_within(old: &str, new: &str, max_edits: usize, max_rows: usize) -> LineDiff {
    let ((old_lines, old_ends), (new_lines, new_ends)) = (lines(old), lines(new));
    let mut numbers = HashMap::new();
    let a = number(&old_lines, &mut numbers);
    let b = number(&new_lines, &mut numbers);
    let mut diff = LineDiff::default();
    if a == b {
        diff.endings = old != new;
        return diff;
    }
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a_end, b_end) = (a.len() - end, b.len() - end);
    let middle = matches(&a[start..a_end], &b[start..b_end], max_edits);
    diff.replaced = middle.is_none();
    let mut same: Vec<(usize, usize)> = (0..start).map(|line| (line, line)).collect();
    same.extend(
        middle
            .unwrap_or_default()
            .into_iter()
            .map(|(old, new)| (old + start, new + start)),
    );
    same.extend((0..end).map(|line| (a_end + line, b_end + line)));
    diff.endings = endings(&old_ends, &new_ends, &same);

    // Runs of equal lines between the changes, the changes first removed
    // and then added.
    let push = |diff: &mut LineDiff, kind, old: Option<usize>, new: Option<usize>| {
        if diff.pieces.len() >= max_rows {
            diff.left_out += usize::from(kind != Kind::Same);
            return;
        }
        let text = old.map_or_else(
            || new.map_or("", |line| new_lines[line]),
            |line| old_lines[line],
        );
        diff.pieces.push(Piece::Line {
            kind,
            old: old.map(|line| line + 1),
            new: new.map(|line| line + 1),
            text: shown(text),
        });
    };
    let (mut old_at, mut new_at, mut at) = (0, 0, 0);
    loop {
        let run = same[at..]
            .iter()
            .enumerate()
            .take_while(|(n, pair)| **pair == (old_at + n, new_at + n))
            .count();
        let last = old_at + run == a.len() && new_at + run == b.len();
        let head = if old_at == 0 && new_at == 0 {
            0
        } else {
            CONTEXT
        };
        let tail = if last { 0 } else { CONTEXT };
        let skipped = run.saturating_sub(head + tail);
        // Naming one line takes the room the line would.
        let skipped = if skipped > 1 { skipped } else { 0 };
        for n in 0..run {
            if skipped > 0 && n == head && diff.pieces.len() < max_rows {
                diff.pieces.push(Piece::Skipped(skipped));
            }
            if skipped == 0 || n < head || n >= head + skipped {
                push(&mut diff, Kind::Same, Some(old_at + n), Some(new_at + n));
            }
        }
        (old_at, new_at, at) = (old_at + run, new_at + run, at + run);
        if last {
            return diff;
        }
        let (next_old, next_new) = same.get(at).copied().unwrap_or((a.len(), b.len()));
        diff.removed += next_old - old_at;
        diff.added += next_new - new_at;
        for line in old_at..next_old {
            push(&mut diff, Kind::Removed, Some(line), None);
        }
        for line in new_at..next_new {
            push(&mut diff, Kind::Added, None, Some(line));
        }
        (old_at, new_at) = (next_old, next_new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(diff: &LineDiff) -> Vec<String> {
        diff.pieces
            .iter()
            .map(|piece| match piece {
                Piece::Skipped(lines) => format!("...{lines}"),
                Piece::Line { kind, text, .. } => {
                    let sign = match kind {
                        Kind::Same => ' ',
                        Kind::Removed => '-',
                        Kind::Added => '+',
                    };
                    format!("{sign}{text}")
                }
            })
            .collect()
    }

    #[test]
    fn a_changed_line_shows_with_three_lines_around_it() {
        let old: String = (1..=20).map(|line| format!("line {line}\n")).collect();
        let new = old.replace("line 10\n", "line ten\nand a half\n");
        let diff = compare(&old, &new);
        assert_eq!(
            short(&diff),
            [
                "...6",
                " line 7",
                " line 8",
                " line 9",
                "-line 10",
                "+line ten",
                "+and a half",
                " line 11",
                " line 12",
                " line 13",
                "...7"
            ]
        );
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(
            diff.pieces[7],
            Piece::Line {
                kind: Kind::Same,
                old: Some(11),
                new: Some(12),
                text: "line 11".into()
            }
        );
    }

    #[test]
    fn new_emptied_and_equal_texts() {
        assert_eq!(short(&compare("", "a\nb\n")), ["+a", "+b"]);
        assert_eq!(short(&compare("a\nb", "")), ["-a", "-b"]);
        assert_eq!(compare("a\nb\n", "a\nb\n"), LineDiff::default());
        // A blank line is a line.
        assert_eq!(short(&compare("a\n", "a\n\n")), [" a", "+"]);
    }

    #[test]
    fn line_endings_alone_are_said_and_not_listed() {
        for (old, new) in [("a\nb\n", "a\r\nb\r\n"), ("a\nb\n", "a\nb")] {
            let diff = compare(old, new);
            assert!(diff.endings && diff.pieces.is_empty(), "{old:?} {new:?}");
        }
        // Changed words in a file whose endings changed too: only the words.
        assert_eq!(
            short(&compare("a\nb\nc\n", "a\r\nB\r\nc\r\n")),
            [" a", "-b", "+B", " c"]
        );
    }

    #[test]
    fn line_endings_that_changed_beside_other_lines_are_said_too() {
        for (old, new, endings) in [
            ("a\nb\nc\n", "a\r\nB\r\nc\r\n", true),
            ("a\nb\nc\n", "A\nb\r\nc\n", true),
            // The last line has lost its end, also when it changed.
            ("a\nb\n", "A\nb", true),
            ("a\nb\n", "a\nB", true),
            // Only the changed line has another one.
            ("a\nb\n", "a\nB\r\n", true),
            ("a\nb\n", "A\nb\n", false),
            ("a\nb", "a\nb\nc", false),
            ("a", "a\nb", false),
            ("a\r\nb\r\n", "a\r\n", false),
            ("", "a\r\n", false),
            ("a\r\n", "", false),
        ] {
            let diff = compare(old, new);
            assert_eq!(diff.endings, endings, "{old:?} {new:?}");
            assert!(!diff.pieces.is_empty());
        }
    }

    /// A small generator, so that the texts are the same in every run.
    struct Numbers(u64);
    impl Numbers {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as usize
        }
    }

    /// The fewest changed lines there can be, from the longest common part.
    fn fewest(old: &[&str], new: &[&str]) -> usize {
        let mut table = vec![vec![0usize; new.len() + 1]; old.len() + 1];
        for i in 0..old.len() {
            for j in 0..new.len() {
                table[i + 1][j + 1] = if old[i] == new[j] {
                    table[i][j] + 1
                } else {
                    table[i][j + 1].max(table[i + 1][j])
                };
            }
        }
        old.len() + new.len() - 2 * table[old.len()][new.len()]
    }

    #[test]
    fn random_texts_are_rebuilt_from_the_fewest_changes() {
        let words = ["a", "b", "c", "d", ""];
        let mut numbers = Numbers(0x9e37_79b9_7f4a_7c15);
        for round in 0..3000 {
            let mut text = |longest: usize| -> Vec<&str> {
                (0..numbers.below(longest + 1))
                    .map(|_| words[numbers.below(words.len())])
                    .collect()
            };
            let (old, new) = (text(14), text(14));
            let join = |lines: &[&str]| lines.iter().map(|line| format!("{line}\n")).collect();
            let (old_text, new_text): (String, String) = (join(&old), join(&new));
            let diff = compare(&old_text, &new_text);
            let (mut old_at, mut new_at, mut changed) = (0, 0, 0);
            if old == new {
                assert_eq!(diff, LineDiff::default());
                continue;
            }
            for piece in &diff.pieces {
                match piece {
                    Piece::Skipped(lines) => {
                        assert_eq!(old[old_at..old_at + lines], new[new_at..new_at + lines]);
                        old_at += lines;
                        new_at += lines;
                    }
                    Piece::Line {
                        kind,
                        old: from,
                        new: to,
                        text,
                    } => {
                        if let Some(from) = from {
                            assert_eq!((*from, text.as_str()), (old_at + 1, old[old_at]));
                            old_at += 1;
                        }
                        if let Some(to) = to {
                            assert_eq!((*to, text.as_str()), (new_at + 1, new[new_at]));
                            new_at += 1;
                        }
                        changed += usize::from(*kind != Kind::Same);
                    }
                }
            }
            assert_eq!((old_at, new_at), (old.len(), new.len()), "round {round}");
            assert_eq!(changed, diff.added + diff.removed);
            assert_eq!(changed, fewest(&old, &new), "round {round}");
        }
    }

    #[test]
    fn texts_past_the_limits_say_so() {
        let old: String = (0..40).map(|line| format!("old {line}\n")).collect();
        let new: String = (0..40).map(|line| format!("new {line}\n")).collect();
        let diff = compare_within(&old, &new, 10, 1000);
        assert!(diff.replaced);
        assert_eq!((diff.added, diff.removed, diff.left_out), (40, 40, 0));
        let diff = compare_within(&old, &new, 1000, 30);
        assert!(!diff.replaced);
        assert_eq!((diff.pieces.len(), diff.left_out), (30, 50));
        assert_eq!((diff.added, diff.removed), (40, 40));

        let long = "é".repeat(MAX_CHARS + 5);
        let diff = compare("", &long);
        let Piece::Line { text, .. } = &diff.pieces[0] else {
            panic!("no line")
        };
        assert_eq!(text.chars().count(), MAX_CHARS + 1);
        assert!(text.ends_with('…'));
    }
}
