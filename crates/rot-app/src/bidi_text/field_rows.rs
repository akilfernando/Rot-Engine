use super::{Caret, LaidText, MapRow};
use crate::egui::{pos2, Rect};
use std::ops::Range;

impl LaidText {
    /// The caret's row and horizontal position in an editable multiline layout.
    /// At a soft wrap the caret goes with the character it touches.
    pub(crate) fn field_caret_rect(&self, caret: Caret) -> Rect {
        let Some(map) = &self.map else {
            return Rect::ZERO;
        };
        let row = map.rows.iter().enumerate().find(|(index, row)| {
            if caret.at != row.bytes.end {
                return caret.at < row.bytes.end;
            }
            !caret.before
                || map
                    .rows
                    .get(index + 1)
                    .is_none_or(|next| next.bytes.start != caret.at)
        });
        row.map(|(_, row)| row)
            .or(map.rows.last())
            .map_or(Rect::ZERO, |row| row.rect([row.x(caret); 2]))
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
