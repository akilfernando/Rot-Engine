//! A Sliced Image: nine textured quads whose corners keep their size.
use crate::egui;
use egui::{pos2, Rect};

/// Where a quad is drawn and the part of the texture it shows.
pub(crate) type Quad = (Rect, Rect);

/// The quads of a Sliced Image over `rect`, left to right, then top to
/// bottom. `border` is left, right, top and bottom in texture pixels of a
/// `texture` of this width and height; `scale` is points per texture pixel.
///
/// Corners keep their size, edges stretch along one axis and the middle
/// along both. Borders wider than the texture are first brought within it.
/// A rectangle narrower or shorter than its borders shrinks both borders of
/// that axis in proportion. A part with no width or height is left out, so
/// a border of 0 gives fewer quads. Neighbouring quads share the same edge
/// values, so there is no gap or overlap at any size.
///
/// Only the part inside `visible` is kept, with its texture coordinates cut
/// in proportion: this is how a fill fraction shows part of a sliced image.
pub(crate) fn sliced_quads(
    rect: Rect,
    border: [f32; 4],
    texture: [f32; 2],
    scale: f32,
    fill_center: bool,
    visible: Rect,
) -> Vec<Quad> {
    let [left, right, top, bottom] = border;
    let (xs, us) = edges(rect.left(), rect.right(), left, right, texture[0], scale);
    let (ys, vs) = edges(rect.top(), rect.bottom(), top, bottom, texture[1], scale);
    let mut quads = Vec::with_capacity(9);
    for row in 0..3 {
        for column in 0..3 {
            if row == 1 && column == 1 && !fill_center {
                continue;
            }
            let quad =
                Rect::from_min_max(pos2(xs[column], ys[row]), pos2(xs[column + 1], ys[row + 1]));
            if quad.width() <= 0.0 || quad.height() <= 0.0 {
                continue;
            }
            let uv =
                Rect::from_min_max(pos2(us[column], vs[row]), pos2(us[column + 1], vs[row + 1]));
            if let Some(cut) = clip(quad, uv, visible) {
                quads.push(cut);
            }
        }
    }
    quads
}

/// The four edges along one axis and their texture coordinates.
fn edges(
    start: f32,
    end: f32,
    near: f32,
    far: f32,
    texture: f32,
    scale: f32,
) -> ([f32; 4], [f32; 4]) {
    let texture = texture.max(1.0);
    let (near, far) = (near.max(0.0), far.max(0.0));
    // Borders that do not fit the texture keep their proportion within it.
    let fit = if near + far > texture {
        texture / (near + far)
    } else {
        1.0
    };
    let (near, far) = (near * fit, far * fit);
    let length = (end - start).max(0.0);
    let (mut low, mut high) = (near * scale, far * scale);
    let shrunk = low + high > length;
    if shrunk {
        let share = length / (low + high);
        low *= share;
        high *= share;
    }
    let first = start + low;
    // When shrunk the two borders meet: one value, so no sliver between.
    let second = if shrunk {
        first
    } else {
        (end - high).max(first)
    };
    (
        [start, first, second, end],
        [0.0, near / texture, 1.0 - far / texture, 1.0],
    )
}

/// The part of a quad inside `visible`, with its texture coordinates cut
/// in proportion; the quad as it is when it lies wholly inside.
fn clip(quad: Rect, uv: Rect, visible: Rect) -> Option<Quad> {
    if visible.contains_rect(quad) {
        return Some((quad, uv));
    }
    let cut = quad.intersect(visible);
    if cut.width() <= 0.0 || cut.height() <= 0.0 {
        return None;
    }
    let at = |value: f32, from: f32, to: f32, low: f32, high: f32| {
        low + (value - from) / (to - from) * (high - low)
    };
    let u = |x| at(x, quad.left(), quad.right(), uv.left(), uv.right());
    let v = |y| at(y, quad.top(), quad.bottom(), uv.top(), uv.bottom());
    Some((
        cut,
        Rect::from_min_max(
            pos2(u(cut.left()), v(cut.top())),
            pos2(u(cut.right()), v(cut.bottom())),
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
        Rect::from_min_max(pos2(min[0], min[1]), pos2(max[0], max[1]))
    }

    const EVERYWHERE: Rect = Rect::EVERYTHING;

    /// The quads tile the rectangle: their areas add up to it and no two
    /// overlap.
    fn assert_tiles(quads: &[Quad], whole: Rect) {
        let area: f32 = quads.iter().map(|(quad, _)| quad.area()).sum();
        assert!(
            (area - whole.area()).abs() <= whole.area() * 1e-6,
            "{area} != {}",
            whole.area()
        );
        for (index, (a, _)) in quads.iter().enumerate() {
            for (b, _) in &quads[index + 1..] {
                let shared = a.intersect(*b);
                assert!(
                    shared.width() <= 0.0 || shared.height() <= 0.0,
                    "{a:?} overlaps {b:?}"
                );
            }
        }
    }

    #[test]
    fn nine_quads_keep_their_corners_and_stretch_edges_and_middle() {
        // A 64 by 32 texture with borders 8, 12, 6, 10, at 2 points a pixel.
        let whole = rect([100.0, 50.0], [300.0, 150.0]);
        let quads = sliced_quads(
            whole,
            [8.0, 12.0, 6.0, 10.0],
            [64.0, 32.0],
            2.0,
            true,
            EVERYWHERE,
        );
        assert_eq!(quads.len(), 9);
        let xs = [100.0, 116.0, 276.0, 300.0];
        let ys = [50.0, 62.0, 130.0, 150.0];
        let us = [0.0, 0.125, 0.8125, 1.0];
        let vs = [0.0, 0.1875, 0.6875, 1.0];
        for (index, (quad, uv)) in quads.iter().enumerate() {
            let (row, column) = (index / 3, index % 3);
            assert_eq!(
                *quad,
                rect([xs[column], ys[row]], [xs[column + 1], ys[row + 1]])
            );
            assert_eq!(
                *uv,
                rect([us[column], vs[row]], [us[column + 1], vs[row + 1]])
            );
        }
        assert_tiles(&quads, whole);
        // Corners are the same size at any rectangle size.
        let wide = rect([0.0, 0.0], [1000.0, 400.0]);
        let quads = sliced_quads(
            wide,
            [8.0, 12.0, 6.0, 10.0],
            [64.0, 32.0],
            2.0,
            true,
            EVERYWHERE,
        );
        assert_eq!(quads[0].0, rect([0.0, 0.0], [16.0, 12.0]));
        assert_eq!(quads[8].0, rect([976.0, 380.0], [1000.0, 400.0]));
        assert_tiles(&quads, wide);
    }

    #[test]
    fn a_rectangle_smaller_than_its_borders_shrinks_them_in_proportion() {
        // Borders of 30 and 10 at scale 1 in a rectangle 20 wide: 15 and 5.
        let small = rect([10.0, 10.0], [30.0, 110.0]);
        let quads = sliced_quads(
            small,
            [30.0, 10.0, 0.0, 0.0],
            [64.0, 64.0],
            1.0,
            true,
            EVERYWHERE,
        );
        // No middle column: the borders meet; no top or bottom row.
        assert_eq!(quads.len(), 2);
        assert_eq!(quads[0].0, rect([10.0, 10.0], [25.0, 110.0]));
        assert_eq!(quads[1].0, rect([25.0, 10.0], [30.0, 110.0]));
        // The corners still show their whole part of the texture.
        assert_eq!(quads[0].1, rect([0.0, 0.0], [30.0 / 64.0, 1.0]));
        assert_eq!(quads[1].1, rect([1.0 - 10.0 / 64.0, 0.0], [1.0, 1.0]));
        assert_tiles(&quads, small);
        // Smaller than the borders on both axes.
        let tiny = rect([0.0, 0.0], [7.0, 3.0]);
        let quads = sliced_quads(
            tiny,
            [8.0, 8.0, 8.0, 8.0],
            [32.0, 32.0],
            1.0,
            true,
            EVERYWHERE,
        );
        assert_eq!(quads.len(), 4);
        assert_eq!(quads[0].0, rect([0.0, 0.0], [3.5, 1.5]));
        assert_eq!(quads[3].0, rect([3.5, 1.5], [7.0, 3.0]));
        assert_tiles(&quads, tiny);
        // A rectangle with no size draws nothing.
        let none = rect([5.0, 5.0], [5.0, 9.0]);
        assert!(sliced_quads(none, [4.0; 4], [16.0, 16.0], 1.0, true, EVERYWHERE).is_empty());
    }

    #[test]
    fn fractional_sizes_leave_no_gap_or_overlap() {
        for (min, max, scale) in [
            ([0.3, 0.7], [97.13, 41.9], 0.6667),
            ([12.25, 3.125], [12.25 + 33.333, 3.125 + 17.77], 1.37),
            ([1.0, 1.0], [24.9, 24.9], 0.5),
            ([0.1, 0.2], [13.1, 9.3], 1.0),
        ] {
            let whole = rect(min, max);
            let quads = sliced_quads(
                whole,
                [10.0, 7.0, 5.0, 9.0],
                [40.0, 30.0],
                scale,
                true,
                EVERYWHERE,
            );
            assert_tiles(&quads, whole);
            // Each inner edge is shared by the same value on both sides.
            for (a, _) in &quads {
                for (b, _) in &quads {
                    if a.top() == b.top()
                        && a.right() > b.left() - 1e-3
                        && a.right() < b.left() + 1e-3
                    {
                        assert_eq!(a.right(), b.left());
                    }
                }
            }
            let left: Vec<f32> = quads.iter().map(|(quad, _)| quad.left()).collect();
            assert!(left
                .iter()
                .all(|x| *x >= whole.left() && *x <= whole.right()));
        }
    }

    #[test]
    fn a_zero_border_leaves_out_its_row_or_column_and_fill_center_off_its_middle() {
        let whole = rect([0.0, 0.0], [100.0, 40.0]);
        let quads = sliced_quads(
            whole,
            [10.0, 10.0, 0.0, 0.0],
            [32.0, 32.0],
            1.0,
            true,
            EVERYWHERE,
        );
        assert_eq!(quads.len(), 3, "one row of three");
        let quads = sliced_quads(
            whole,
            [10.0, 10.0, 0.0, 0.0],
            [32.0, 32.0],
            1.0,
            false,
            EVERYWHERE,
        );
        assert_eq!(quads.len(), 2, "the middle left out");
        let quads = sliced_quads(whole, [0.0; 4], [32.0, 32.0], 1.0, true, EVERYWHERE);
        assert_eq!(
            quads,
            vec![(whole, rect([0.0, 0.0], [1.0, 1.0]))],
            "like Simple"
        );
        // Borders larger than the texture keep their proportion within it.
        let quads = sliced_quads(
            whole,
            [48.0, 16.0, 0.0, 0.0],
            [32.0, 32.0],
            1.0,
            true,
            EVERYWHERE,
        );
        assert_eq!(quads[0].1, rect([0.0, 0.0], [0.75, 1.0]));
        assert_eq!(quads[0].0.width(), 24.0);
    }

    #[test]
    fn a_fill_cuts_the_quads_and_their_texture_in_proportion() {
        // Half of a 100-wide image filled from the left: the right corner
        // column is gone and the middle is cut at its middle.
        let whole = rect([0.0, 0.0], [100.0, 20.0]);
        let visible = rect([0.0, 0.0], [50.0, 20.0]);
        let quads = sliced_quads(
            whole,
            [10.0, 10.0, 0.0, 0.0],
            [40.0, 40.0],
            1.0,
            true,
            visible,
        );
        assert_eq!(quads.len(), 2);
        assert_eq!(
            quads[0],
            (
                rect([0.0, 0.0], [10.0, 20.0]),
                rect([0.0, 0.0], [0.25, 1.0])
            )
        );
        assert_eq!(quads[1].0, rect([10.0, 0.0], [50.0, 20.0]));
        assert_eq!(quads[1].1, rect([0.25, 0.0], [0.5, 1.0]));
        assert_tiles(&quads, visible);
    }
}
