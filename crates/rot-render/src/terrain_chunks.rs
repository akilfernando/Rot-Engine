//! A terrain's grid of heights cut into square chunks, each drawn from every
//! sample or from every second, fourth, eighth or sixteenth one.
//!
//! Only the indices differ: every triangle joins samples of the full grid, so
//! the vertices and their numbers stay as `Terrain::to_mesh` wrote them.
//! Where two chunks meet, the shared edge has every point of the finer one,
//! and the outer edge of a terrain always has every sample. So no chunk needs
//! more than its four neighbors to fit, and two terrains side by side fit
//! without knowing of each other.

/// Grid squares along one side of a chunk.
pub(super) const CHUNK: usize = 32;

/// How many squares one drawn square may span along each side.
pub(super) const STEPS: [usize; 5] = [1, 2, 4, 8, 16];
const COARSEST: usize = STEPS[STEPS.len() - 1];

/// The sides of a chunk or a square, in the order its corners are walked in:
/// side `n` runs from corner `n` to the next. Seen from above the walk turns
/// the way the triangles of a terrain do.
pub(super) const WEST: usize = 0;
pub(super) const SOUTH: usize = 1;
pub(super) const EAST: usize = 2;
pub(super) const NORTH: usize = 3;

/// North-west, south-west, south-east and north-east, as column and row.
const CORNERS: [[usize; 2]; 4] = [[0, 0], [0, 1], [1, 1], [1, 0]];

/// How one terrain is cut into chunks. The last chunk of a row or column is
/// cut short when the grid is not a multiple of [`CHUNK`].
#[derive(Debug)]
pub(super) struct Chunks {
    /// Samples along X and Z.
    columns: usize,
    rows: usize,
    /// Grid squares with no triangles, row by row; empty when there are none.
    holes: Vec<bool>,
    /// Chunks along X and Z.
    across: usize,
    down: usize,
    /// Chunks that are always drawn in full: cut short, or with a hole.
    whole: Vec<bool>,
    /// The squares of each chunk that are no hole.
    ground: Vec<usize>,
}

impl Chunks {
    /// `columns` and `rows` are samples, at least 2 of each. `holes` is empty
    /// or has one entry for each grid square.
    pub fn new(columns: usize, rows: usize, holes: Vec<bool>) -> Self {
        debug_assert!(columns >= 2 && rows >= 2);
        debug_assert!(holes.is_empty() || holes.len() == (columns - 1) * (rows - 1));
        let (across, down) = ((columns - 1).div_ceil(CHUNK), (rows - 1).div_ceil(CHUNK));
        let mut chunks = Self {
            columns,
            rows,
            holes,
            across,
            down,
            whole: Vec::new(),
            ground: Vec::new(),
        };
        chunks.ground = (0..across * down)
            .map(|chunk| {
                let [left, top, right, bottom] = chunks.squares(chunk);
                (top..bottom)
                    .flat_map(|row| (left..right).map(move |column| (column, row)))
                    .filter(|&(column, row)| !chunks.is_hole(column, row))
                    .count()
            })
            .collect();
        // Cut short or with a hole, a chunk has fewer.
        chunks.whole = (chunks.ground.iter())
            .map(|&squares| squares < CHUNK * CHUNK)
            .collect();
        chunks
    }

    pub fn len(&self) -> usize {
        self.across * self.down
    }

    /// The coarsest step a chunk may be drawn at.
    pub fn coarsest(&self, chunk: usize) -> usize {
        if self.whole[chunk] {
            1
        } else {
            COARSEST
        }
    }

    /// The first column and row of a chunk's squares, and the ones after its
    /// last.
    pub fn squares(&self, chunk: usize) -> [usize; 4] {
        let (left, top) = (chunk % self.across * CHUNK, chunk / self.across * CHUNK);
        [
            left,
            top,
            (left + CHUNK).min(self.columns - 1),
            (top + CHUNK).min(self.rows - 1),
        ]
    }

    /// The chunks beside one: west, south, east and north.
    pub fn neighbors(&self, chunk: usize) -> [Option<usize>; 4] {
        let (column, row) = (chunk % self.across, chunk / self.across);
        let mut beside = [None; 4];
        beside[WEST] = (column > 0).then(|| chunk - 1);
        beside[SOUTH] = (row + 1 < self.down).then(|| chunk + self.across);
        beside[EAST] = (column + 1 < self.across).then(|| chunk + 1);
        beside[NORTH] = (row > 0).then(|| chunk - self.across);
        beside
    }

    /// Add one chunk's triangles, given the step of every chunk. A step a
    /// chunk may not have counts as 1, for it and for its neighbors alike.
    pub fn triangles(&self, chunk: usize, steps: &[usize], indices: &mut Vec<u32>) {
        let step = |chunk: usize| steps[chunk].min(self.coarsest(chunk));
        let own = step(chunk);
        let sides = self
            .neighbors(chunk)
            .map(|beside| beside.map_or(1, |beside| step(beside).min(own)));
        if own > 1 {
            let [left, top, ..] = self.squares(chunk);
            coarse_triangles(self.columns, [left, top], own, sides, indices);
        } else {
            self.full_triangles(chunk, indices);
        }
    }

    /// How many triangles [`Self::triangles`] adds.
    pub fn triangle_count(&self, chunk: usize, steps: &[usize]) -> usize {
        let step = |chunk: usize| steps[chunk].min(self.coarsest(chunk));
        let own = step(chunk);
        if own == 1 {
            return 2 * self.ground[chunk];
        }
        // Each point a side has beyond those of its squares adds one.
        let side = |beside: Option<usize>| CHUNK / beside.map_or(1, |beside| step(beside).min(own));
        2 * (CHUNK / own).pow(2)
            + (self.neighbors(chunk).into_iter())
                .map(|beside| side(beside) - CHUNK / own)
                .sum::<usize>()
    }

    /// The triangles `Terrain::to_mesh` gives a chunk's squares.
    fn full_triangles(&self, chunk: usize, indices: &mut Vec<u32>) {
        let [left, top, right, bottom] = self.squares(chunk);
        for row in top..bottom {
            for column in left..right {
                if !self.is_hole(column, row) {
                    square(self.columns, [column, row], 1, indices);
                }
            }
        }
    }

    fn is_hole(&self, column: usize, row: usize) -> bool {
        !self.holes.is_empty() && self.holes[row * (self.columns - 1) + column]
    }
}

/// Two triangles over a square `step` samples wide, cut the way every square
/// of a terrain is.
fn square(columns: usize, [column, row]: [usize; 2], step: usize, indices: &mut Vec<u32>) {
    let here = row * columns + column;
    let (east, south) = (here + step, here + step * columns);
    indices.extend([here, south, east, east, south, south + step].map(|index| index as u32));
}

/// A whole chunk at `step`, 2 or more, from its first column and row.
/// `sides` holds how far apart the points of each side are, at most `step`.
///
/// A square on a side with more points than its own becomes a fan from a
/// corner that lies on no such side. Every point the fan runs to is on the
/// two sides opposite that corner, so no triangle is flat.
fn coarse_triangles(
    columns: usize,
    [left, top]: [usize; 2],
    step: usize,
    sides: [usize; 4],
    indices: &mut Vec<u32>,
) {
    debug_assert!((2..=COARSEST).contains(&step) && sides.iter().all(|&side| side <= step));
    let last = CHUNK - step;
    for row in (0..CHUNK).step_by(step) {
        for column in (0..CHUNK).step_by(step) {
            let mut points = [step; 4];
            for (side, on_side) in [
                (WEST, column == 0),
                (SOUTH, row == last),
                (EAST, column == last),
                (NORTH, row == 0),
            ] {
                if on_side {
                    points[side] = sides[side];
                }
            }
            let at = [left + column, top + row];
            if points == [step; 4] {
                square(columns, at, step, indices);
                continue;
            }
            // South-west and north-east first: they keep the cut of a square.
            // A square lies on at most two sides, which meet in a corner, so
            // one of the four corners is always on neither.
            let from = [1, 3, 2, 0]
                .into_iter()
                .find(|&corner| points[corner] == step && points[(corner + 3) % 4] == step)
                .expect("a square of a chunk lies on at most two of its sides");
            let sample = |[x, z]: [usize; 2]| ((at[1] + z) * columns + at[0] + x) as u32;
            let corner = |corner: usize| CORNERS[corner % 4].map(|offset| offset * step);
            for side in [from + 1, from + 2] {
                let (start, end) = (corner(side), corner(side + 1));
                let along = |distance: usize| {
                    let share = |axis: usize| {
                        (start[axis] * (step - distance) + end[axis] * distance) / step
                    };
                    sample([share(0), share(1)])
                };
                let apart = points[side % 4];
                for distance in (0..step).step_by(apart) {
                    indices.extend([
                        sample(corner(from)),
                        along(distance),
                        along(distance + apart),
                    ]);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "terrain_chunks_tests.rs"]
mod tests;
