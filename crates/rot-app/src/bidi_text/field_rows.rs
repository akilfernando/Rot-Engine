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
