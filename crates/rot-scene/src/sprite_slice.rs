//! Cutting a sheet into frames: a grid by cell count or cell size, or one
//! rectangle around each island of opaque pixels. Rectangles are
//! `[left, top, width, height]` in pixels from the sheet's top-left corner.
use crate::sprite::SpriteRenderer;

/// How a grid slice measures its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridCells {
    /// Columns and rows; the cells share the space after the offset.
    Count([u32; 2]),
    /// Cell width and height in pixels; as many as fit.
    Size([u32; 2]),
}

/// A grid of cells: the first starts at `offset`, with `padding` pixels
/// between neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSlice {
    pub cells: GridCells,
    pub offset: [u32; 2],
    pub padding: [u32; 2],
}

impl GridSlice {
    /// The cells that fit inside the sheet, left to right, then top to
    /// bottom, at most `SpriteRenderer::MAX_FRAMES` of them.
    pub fn rects(&self, sheet: [u32; 2]) -> Vec<[u32; 4]> {
        let axis = |side: usize| -> Option<(u64, u64)> {
            let space = u64::from(sheet[side]).checked_sub(u64::from(self.offset[side]))?;
            let padding = u64::from(self.padding[side]);
            let (cell, count) = match self.cells {
                GridCells::Count(count) => {
                    let count = u64::from(count[side].max(1));
                    let gaps = padding * (count - 1);
                    (space.checked_sub(gaps)? / count, count)
                }
                GridCells::Size(size) => {
                    let cell = u64::from(size[side]);
                    (cell, (space + padding) / (cell + padding).max(1))
                }
            };
            (cell > 0 && count > 0).then_some((cell, count))
        };
        let (Some((width, columns)), Some((height, rows))) = (axis(0), axis(1)) else {
            return Vec::new();
        };
        let step = |side: usize, cell: u64, index: u64| {
            u64::from(self.offset[side]) + index * (cell + u64::from(self.padding[side]))
        };
        let mut rects = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                let (x, y) = (step(0, width, column), step(1, height, row));
                if x + width <= u64::from(sheet[0]) && y + height <= u64::from(sheet[1]) {
                    rects.push([x as u32, y as u32, width as u32, height as u32]);
                }
                if rects.len() == SpriteRenderer::MAX_FRAMES {
                    return rects;
                }
            }
        }
        rects
    }
}

/// One rectangle around each island of pixels whose alpha is above zero,
/// joined along edges and corners, in rows of islands whose heights
/// overlap, top row first, each row left to right. Islands narrower and
/// shorter than `min_size` are left out, and
/// at most `SpriteRenderer::MAX_FRAMES` are kept. `rgba` holds
/// `width × height` pixels, four bytes each, top row first.
pub fn islands(size: [u32; 2], rgba: &[u8], min_size: u32) -> Vec<[u32; 4]> {
    let [width, height] = size.map(|side| side as usize);
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return Vec::new();
    }
    let opaque = |index: usize| rgba[index * 4 + 3] > 0;
    let mut seen = vec![false; width * height];
    let mut stack = Vec::new();
    let mut rects = Vec::new();
    for start in 0..width * height {
        if seen[start] || !opaque(start) {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut left, mut top) = (start % width, start / width);
        let (mut right, mut bottom) = (left, top);
        while let Some(index) = stack.pop() {
            let (x, y) = (index % width, index / width);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let next = ny * width + nx;
                    if !seen[next] && opaque(next) {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        let (w, h) = (right - left + 1, bottom - top + 1);
        if w.max(h) >= min_size as usize {
            rects.push([left as u32, top as u32, w as u32, h as u32]);
        }
    }
    rects.truncate(SpriteRenderer::MAX_FRAMES);
    in_rows(rects)
}

/// Order rectangles in rows: by top edge, an island starts a new row when
/// its top is at or below the bottom of every island in the current row;
/// each row then runs left to right. Figures of different heights standing
/// in one row of a sheet stay in reading order.
fn in_rows(mut rects: Vec<[u32; 4]>) -> Vec<[u32; 4]> {
    rects.sort_by_key(|rect| (rect[1], rect[0]));
    let mut ordered = Vec::with_capacity(rects.len());
    let mut row: Vec<[u32; 4]> = Vec::new();
    let mut row_bottom = 0;
    for rect in rects {
        if !row.is_empty() && rect[1] >= row_bottom {
            row.sort_by_key(|rect| rect[0]);
            ordered.append(&mut row);
        }
        row_bottom = if row.is_empty() {
            rect[1] + rect[3]
        } else {
            row_bottom.max(rect[1] + rect[3])
        };
        row.push(rect);
    }
    row.sort_by_key(|rect| rect[0]);
    ordered.append(&mut row);
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_by_count_or_size_steps_over_the_offset_and_padding() {
        let count = GridSlice {
            cells: GridCells::Count([4, 2]),
            offset: [0, 0],
            padding: [0, 0],
        };
        let rects = count.rects([64, 32]);
        assert_eq!(rects.len(), 8);
        assert_eq!(rects[0], [0, 0, 16, 16]);
        assert_eq!(rects[5], [16, 16, 16, 16]);
        // 2 pixels in and 2 between: three 10-pixel cells across 36.
        let size = GridSlice {
            cells: GridCells::Size([10, 10]),
            offset: [2, 2],
            padding: [2, 2],
        };
        assert_eq!(
            size.rects([36, 14]),
            [[2, 2, 10, 10], [14, 2, 10, 10], [26, 2, 10, 10]]
        );
        let padded = GridSlice {
            cells: GridCells::Count([3, 1]),
            ..size
        };
        assert_eq!(padded.rects([36, 14])[2], [26, 2, 10, 12]);
        // Nothing fits: an offset past the sheet, or cells larger than it.
        assert!(GridSlice {
            offset: [40, 0],
            ..size
        }
        .rects([36, 14])
        .is_empty());
        assert!(GridSlice {
            cells: GridCells::Size([40, 4]),
            ..size
        }
        .rects([36, 14])
        .is_empty());
    }

    #[test]
    fn three_islands_cut_three_rectangles_and_a_speck_is_left_out() {
        let (width, height) = (12, 8);
        let mut rgba = vec![0u8; width * height * 4];
        let mut paint = |x: usize, y: usize| rgba[(y * width + x) * 4 + 3] = 255;
        // A 3 by 2 block, a diagonal joined at its corners, a 2 by 3 block
        // and a single-pixel speck.
        for (x, y) in [(1, 1), (2, 1), (3, 1), (1, 2), (2, 2), (3, 2)] {
            paint(x, y);
        }
        for i in 0..4 {
            paint(6 + i, 1 + i);
        }
        for (x, y) in [(1, 5), (2, 5), (1, 6), (2, 6), (1, 7), (2, 7)] {
            paint(x, y);
        }
        paint(11, 7);
        let rects = islands([12, 8], &rgba, 2);
        assert_eq!(rects, [[1, 1, 3, 2], [6, 1, 4, 4], [1, 5, 2, 3]]);
        assert_eq!(islands([12, 8], &rgba, 1).len(), 4, "the speck");
        assert!(islands([12, 8], &rgba[..8], 1).is_empty(), "short pixels");
    }

    #[test]
    fn islands_in_one_row_keep_reading_order_whatever_their_tops() {
        // Two rows of figures; in each row the left figure is the shorter,
        // so its top edge is lower than its right neighbour's.
        let rects = vec![
            [10, 4, 6, 12],
            [0, 6, 6, 10],
            [20, 3, 6, 13],
            [10, 20, 6, 12],
            [0, 22, 6, 10],
        ];
        assert_eq!(
            in_rows(rects),
            [
                [0, 6, 6, 10],
                [10, 4, 6, 12],
                [20, 3, 6, 13],
                [0, 22, 6, 10],
                [10, 20, 6, 12],
            ]
        );
    }
}
