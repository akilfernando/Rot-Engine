use super::{Caret, LaidText, MapRow};
use crate::egui::{pos2, Rect};
use std::ops::Range;

impl LaidText {
    fn field_row(&self, caret: Caret) -> Option<(&[MapRow], usize)> {
        let rows = &self.map.as_ref()?.rows;
        let last = rows.len().checked_sub(1)?;
        let index = rows
            .iter()
            .enumerate()
            .position(|(index, row)| {
                caret.at < row.bytes.end
                    || caret.at == row.bytes.end
                        && (!caret.before
                            || rows
                                .get(index + 1)
                                .is_none_or(|next| next.bytes.start != caret.at))
            })
            .unwrap_or(last);
        Some((rows, index))
    }

    /// The caret's row and horizontal position in an editable multiline layout.
    /// At a soft wrap the caret goes with the character it touches.
    pub(crate) fn field_caret_rect(&self, caret: Caret) -> Rect {
        self.field_row(caret)
            .map(|(rows, index)| &rows[index])
            .map_or(Rect::ZERO, |row| row.rect([row.x(caret); 2]))
    }

    /// Keep the original visual column even after crossing a shorter row.
    pub(crate) fn field_vertical(
        &self,
        caret: Caret,
        down: bool,
        column: Option<f32>,
    ) -> (Caret, Option<f32>) {
        let Some((rows, index)) = self.field_row(caret) else {
            return (caret, column);
        };
        let x = column.unwrap_or_else(|| rows[index].x(caret));
        let next = index
            .checked_add_signed(if down { 1 } else { -1 })
            .and_then(|next| rows.get(next));
        (next.map_or(caret, |row| row.caret_at(x)), Some(x))
    }

    /// The row's start or end in reading order.
    pub(crate) fn field_edge(&self, caret: Caret, end: bool, visual: bool) -> Caret {
        let Some((rows, index)) = self.field_row(caret) else {
            return caret;
        };
        let row = &rows[index];
        let end = end ^ (visual && row.right_to_left);
        Caret {
            at: if end { row.bytes.end } else { row.bytes.start },
            before: !end,
        }
    }

    pub(crate) fn field_row_reads_right_to_left(&self, caret: Caret) -> bool {
        self.field_row(caret)
            .is_some_and(|(rows, index)| rows[index].right_to_left)
    }

    /// Step across one visible character. Beyond the edge, enter the
    /// adjacent row in the direction in which this row is read.
    pub(crate) fn field_horizontal(
        &self,
        caret: Caret,
        right: bool,
        selection: Option<Range<usize>>,
    ) -> Caret {
        let Some((rows, index)) = self.field_row(caret) else {
            return caret;
        };
        let row = &rows[index];
        let onward = right != row.right_to_left;
        if let Some(range) = selection {
            let start = Caret {
                at: range.start,
                before: true,
            };
            let end = Caret {
                at: range.end,
                before: false,
            };
            let same_row = self
                .field_row(start)
                .zip(self.field_row(end))
                .filter(|((_, start), (_, end))| start == end)
                .map(|((_, index), _)| &rows[index]);
            let endward = same_row.map_or(onward, |row| {
                (row.field_gap(start) < row.field_gap(end)) == right
            });
            return if endward { end } else { start };
        }

        let gap = row.field_gap(caret);
        let crossed = if right { Some(gap) } else { gap.checked_sub(1) };
        if let Some((bytes, rtl, _)) = crossed.and_then(|cell| row.cells.get(cell)) {
            let before = *rtl == right;
            return Caret {
                at: if before { bytes.start } else { bytes.end },
                before,
            };
        }
        let adjacent = index
            .checked_add_signed(if onward { 1 } else { -1 })
            .and_then(|next| rows.get(next));
        adjacent.map_or(caret, |next| {
            next.caret_at(if onward != next.right_to_left {
                f32::NEG_INFINITY
            } else {
                f32::INFINITY
            })
        })
    }

    /// Visible runs of a selection on every row. A selected hard line
    /// break has a small highlight even on an otherwise empty row.
    pub(crate) fn field_selection(&self, range: Range<usize>, break_width: f32) -> Vec<Rect> {
        let Some(map) = &self.map else {
            return Vec::new();
        };
        let mut boxes = Vec::new();
        for (row, drawn) in map.rows.iter().zip(&self.galley.rows) {
            boxes.extend(
                row.selected(&range)
                    .into_iter()
                    .map(|edges| row.rect(edges)),
            );
            if drawn.ends_with_newline && range.contains(&row.bytes.end) {
                let edge = row.x[usize::from(!row.right_to_left)];
                let mark = if row.right_to_left && edge >= break_width {
                    [edge - break_width, edge]
                } else {
                    [edge, edge + break_width]
                };
                boxes.push(row.rect(mark));
            }
        }
        boxes
    }
}

impl MapRow {
    /// The visual gap between cells, numbered from the left.
    fn field_gap(&self, caret: Caret) -> usize {
        let edge = |right| if right { self.cells.len() } else { 0 };
        if !caret.before && caret.at <= self.bytes.start {
            return edge(self.right_to_left);
        }
        self.touching_cell(caret).map_or_else(
            || edge(!self.right_to_left),
            |cell| cell + usize::from(self.cells[cell].1 == caret.before),
        )
    }

    fn rect(&self, [from, to]: [f32; 2]) -> Rect {
        Rect::from_min_max(pos2(from, self.y[0]), pos2(to, self.y[1]))
    }

    pub(super) fn selected(&self, range: &Range<usize>) -> Vec<[f32; 2]> {
        let mut parts: Vec<[f32; 2]> = Vec::new();
        for (bytes, _, x) in &self.cells {
            if bytes.start >= range.end || bytes.end <= range.start {
                continue;
            }
            match parts.last_mut() {
                Some(last) if (last[1] - x[0]).abs() < 0.01 => last[1] = x[1],
                _ => parts.push(*x),
            }
        }
        parts
    }
}
