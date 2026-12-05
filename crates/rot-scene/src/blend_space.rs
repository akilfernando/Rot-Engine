//! Weights of a two-parameter Blend Tree: gradient band interpolation
//! (Johansen 2009, "Automated Semi-Procedural Animation for Character
//! Locomotion"), the method behind Unity's 2D Freeform Cartesian blend.
//!
//! For a parameter point `p` and clip positions `p_i`, each clip gets
//!
//! ```text
//! h_i(p) = max(0, min over j != i of 1 - ((p - p_i) . (p_j - p_i)) / |p_j - p_i|^2)
//! w_i(p) = h_i(p) / sum_k h_k(p)
//! ```
//!
//! * Each `h_i` is a minimum of linear functions, so the weights are
//!   continuous over the whole plane, non-negative and sum to one.
//! * The clip nearest to `p` always has `h >= 1/2`, so the sum is never zero.
//! * At a clip's own position its `h` is exactly 1 and every other clip's is
//!   exactly 0: that clip has weight one.
//! * Outside the clips' hull the weight passes to the clips furthest out in
//!   that direction; beyond an end of a line of clips the end clip has weight
//!   one, as a one-parameter tree clamps.
//! * Clips that all lie on one line blend by the point's projection onto the
//!   line, and along the line they match a one-parameter tree's weights.
//! * Two clips at the same position are refused: the band between them has
//!   no width.
//!
//! The cost is `n - 1` dot products and divisions per clip, `n * (n - 1)` for
//! a tree of `n` clips, with no allocation once the output has capacity.

/// Positions of a two-parameter tree's clips, checked once.
#[derive(Clone, Debug, PartialEq)]
pub struct BlendSpace {
    points: Vec<[f64; 2]>,
    /// `|p_j - p_i|^2` for every ordered pair, row `i`, column `j`.
    lengths: Vec<f64>,
}

/// Why a set of clip positions has no two-parameter blend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendSpaceError {
    /// A two-parameter tree needs at least two clips.
    TooFewClips,
    /// Two clips share a position; the indices are in child order.
    SamePosition(usize, usize),
    /// A position is not finite.
    NotFinite(usize),
}

impl BlendSpace {
    pub fn new(points: impl IntoIterator<Item = [f32; 2]>) -> Result<Self, BlendSpaceError> {
        let points: Vec<[f64; 2]> = points
            .into_iter()
            .map(|[x, y]| [f64::from(x), f64::from(y)])
            .collect();
        if points.len() < 2 {
            return Err(BlendSpaceError::TooFewClips);
        }
        if let Some(index) = points
            .iter()
            .position(|point| !point.iter().all(|value| value.is_finite()))
        {
            return Err(BlendSpaceError::NotFinite(index));
        }
        let count = points.len();
        let mut lengths = vec![0.0; count * count];
        for (i, a) in points.iter().enumerate() {
            for (j, b) in points.iter().enumerate() {
                if i == j {
                    continue;
                }
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let length = dx * dx + dy * dy;
                if length == 0.0 {
                    return Err(BlendSpaceError::SamePosition(i.min(j), i.max(j)));
                }
                lengths[i * count + j] = length;
            }
        }
        Ok(Self { points, lengths })
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Write one weight per clip, in child order, for the parameter point.
    pub fn weights(&self, point: [f64; 2], out: &mut Vec<f64>) {
        let count = self.points.len();
        out.clear();
        let mut total = 0.0;
        for (i, a) in self.points.iter().enumerate() {
            let (px, py) = (point[0] - a[0], point[1] - a[1]);
            let mut band = f64::INFINITY;
            for (j, b) in self.points.iter().enumerate() {
                if i == j {
                    continue;
                }
                // The same operations as the stored length, so at `p_j` the
                // ratio is exactly one.
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                band = band.min(1.0 - (px * dx + py * dy) / self.lengths[i * count + j]);
            }
            let band = band.max(0.0);
            total += band;
            out.push(band);
        }
        if !(total.is_finite() && total > 0.0) {
            // Only a point that is not finite gets here: give it to the first clip.
            out.iter_mut().for_each(|weight| *weight = 0.0);
            out[0] = 1.0;
            return;
        }
        for weight in out.iter_mut() {
            *weight /= total;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weights(space: &BlendSpace, x: f64, y: f64) -> Vec<f64> {
        let mut out = Vec::new();
        space.weights([x, y], &mut out);
        out
    }

    fn assert_close(actual: &[f64], expected: &[f64], tolerance: f64) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= tolerance, "{actual:?} != {expected:?}");
        }
    }

    fn valid(weights: &[f64]) {
        assert!(weights.iter().all(|w| *w >= 0.0), "{weights:?}");
        let sum: f64 = weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-12, "{weights:?} sums to {sum}");
    }

    /// Idle in the centre and four walks around it, as the sample lays them out.
    fn cross() -> BlendSpace {
        BlendSpace::new([[0., 0.], [0., 1.], [0., -1.], [-1., 0.], [1., 0.]]).unwrap()
    }

    #[test]
    fn each_clip_has_weight_one_at_its_own_position() {
        for space in [
            cross(),
            BlendSpace::new([[0., 0.], [1., 0.], [0., 1.]]).unwrap(),
            BlendSpace::new([[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]).unwrap(),
            BlendSpace::new([[0.3, -2.7], [5.1, 0.25], [-1.9, 3.3], [0.1, 0.1]]).unwrap(),
        ] {
            for (index, point) in space.points.clone().into_iter().enumerate() {
                let weights = weights(&space, point[0], point[1]);
                for (other, weight) in weights.iter().enumerate() {
                    assert_eq!(*weight, f64::from(u8::from(other == index)), "{weights:?}");
                }
            }
        }
    }

    #[test]
    fn midway_between_two_clips_they_share_the_weight() {
        let space = cross();
        // Halfway from Idle to Forward, and halfway on the diagonal between
        // Forward and Right, where Idle keeps a share.
        assert_close(&weights(&space, 0.0, 0.5), &[0.5, 0.5, 0., 0., 0.], 1e-15);
        assert_close(&weights(&space, -0.5, 0.0), &[0.5, 0., 0., 0.5, 0.], 1e-15);
        let diagonal = weights(&space, 0.5, 0.5);
        valid(&diagonal);
        assert!((diagonal[1] - diagonal[4]).abs() < 1e-15, "{diagonal:?}");
        assert_eq!((diagonal[2], diagonal[3]), (0.0, 0.0));
        // Three clips: at a right triangle's centroid the right-angle corner
        // has band 2/3 and the others 1/3 each, so weights 1/2, 1/4, 1/4.
        let triangle = BlendSpace::new([[0., 0.], [3., 0.], [0., 3.]]).unwrap();
        let centroid = weights(&triangle, 1.0, 1.0);
        valid(&centroid);
        assert_close(&centroid, &[0.5, 0.25, 0.25], 1e-15);
        // Four corners of a square: the centre gives each a quarter.
        let square = BlendSpace::new([[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]).unwrap();
        assert_close(&weights(&square, 0.0, 0.0), &[0.25; 4], 1e-15);
    }

    #[test]
    fn outside_the_hull_the_furthest_clips_take_the_weight() {
        let space = cross();
        // Straight ahead beyond Forward: Forward only, as a 1D tree clamps.
        assert_close(&weights(&space, 0.0, 3.0), &[0., 1., 0., 0., 0.], 0.0);
        assert_close(&weights(&space, -7.0, 0.0), &[0., 0., 0., 1., 0.], 0.0);
        // Far out on the diagonal, Forward and Right share it evenly.
        let far = weights(&space, 4.0, 4.0);
        valid(&far);
        assert_close(&far, &[0., 0.5, 0., 0., 0.5], 1e-15);
        // Weights stay valid everywhere on a wide ring.
        for step in 0..360 {
            let angle = f64::from(step).to_radians();
            valid(&weights(&space, 9.0 * angle.cos(), 9.0 * angle.sin()));
        }
    }

    #[test]
    fn weights_are_continuous_over_a_sweep_for_three_four_and_five_clips() {
        let layouts = [
            vec![[0., 0.], [1., 0.], [0.5, 1.]],
            vec![[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]],
            vec![[0., 0.], [0., 1.], [0., -1.], [-1., 0.], [1., 0.]],
        ];
        for layout in layouts {
            let space = BlendSpace::new(layout).unwrap();
            // A fine raster over [-2, 2]^2: neighbouring points 0.001 apart
            // never change a weight by more than a bounded slope allows. A
            // jump in a weight would show here as a step near 0.1 or more.
            let step = 0.001;
            let mut largest: f64 = 0.0;
            for row in 0..=40 {
                let y = -2.0 + 0.1 * f64::from(row);
                let mut previous: Option<Vec<f64>> = None;
                for column in 0..=4000 {
                    let x = -2.0 + step * f64::from(column);
                    let current = weights(&space, x, y);
                    valid(&current);
                    if let Some(previous) = &previous {
                        for (a, b) in previous.iter().zip(&current) {
                            largest = largest.max((a - b).abs());
                        }
                    }
                    previous = Some(current);
                }
            }
            assert!(largest < 0.02, "largest jump {largest} over {step}");
            assert!(largest > 0.0);
        }
    }

    #[test]
    fn a_line_of_clips_blends_along_the_line_like_a_one_parameter_tree() {
        let line = BlendSpace::new([[0., 0.], [1., 0.], [3., 0.]]).unwrap();
        assert_close(&weights(&line, 0.5, 0.0), &[0.5, 0.5, 0.], 1e-15);
        assert_close(&weights(&line, 2.5, 0.0), &[0., 0.25, 0.75], 1e-15);
        // Off the line, the projection decides.
        assert_eq!(weights(&line, 2.5, 4.0), weights(&line, 2.5, 0.0));
        assert_eq!(weights(&line, 0.25, -2.0), weights(&line, 0.25, 0.0));
        // Beyond the ends the end clip has it all.
        assert_close(&weights(&line, -5.0, 1.0), &[1., 0., 0.], 0.0);
        assert_close(&weights(&line, 8.0, 0.0), &[0., 0., 1.], 0.0);
        // A diagonal line behaves the same.
        let diagonal = BlendSpace::new([[0., 0.], [1., 1.]]).unwrap();
        assert_close(&weights(&diagonal, 0.25, 0.25), &[0.75, 0.25], 1e-15);
    }

    #[test]
    fn degenerate_layouts_are_refused_by_name() {
        assert_eq!(
            BlendSpace::new([[0., 0.]]),
            Err(BlendSpaceError::TooFewClips)
        );
        assert_eq!(
            BlendSpace::new([[0., 0.], [1., 0.], [1., 0.]]),
            Err(BlendSpaceError::SamePosition(1, 2))
        );
        assert_eq!(
            BlendSpace::new([[0., 0.], [f32::NAN, 0.]]),
            Err(BlendSpaceError::NotFinite(1))
        );
    }
}
