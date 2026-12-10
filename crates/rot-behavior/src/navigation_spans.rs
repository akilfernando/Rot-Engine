//! Walkable ground below other ground: lower spans in a column of cells.
//!
//! Each cell's top span is the highest surface, sampled by one ray as
//! before. A column that lies under two or more collider bounds is also
//! sampled for every solid it passes through; each surface below with at
//! least [`HEADROOM`] of clear space above it becomes a lower span. Lower
//! spans are path nodes stored after the cells, chained per column from
//! highest to lowest. A grid with no lower spans keeps an empty chain and
//! takes the single-layer code paths throughout.
use super::{Cell, NavGrid, STEP};

/// Clear height a surface needs under the solid above it to be ground.
pub(crate) const HEADROOM: f64 = 2.0;
/// The end of a column's chain.
pub(super) const NONE: u32 = u32::MAX;

/// A path node: a cell's index for its top span, or a lower span's index
/// after the cells.
pub(super) type Node = usize;

/// One solid a vertical line passes through: its top, its bottom and the Y
/// of its normal at the top.
pub(crate) type Solid = (f64, f64, f64);

/// What the bake needs to find lower spans: the X and Z bounds of every
/// collider (`[min x, min z, max x, max z]`), and every solid a vertical
/// line through a point passes through below a height.
pub(crate) struct Column<'a> {
    pub(crate) footprints: Vec<[f64; 4]>,
    #[allow(clippy::type_complexity)]
    pub(crate) solids: &'a dyn Fn(f64, f64, f64, &mut Vec<Solid>),
}

impl Column<'_> {
    /// How many collider bounds each cell's centre lies in, at most 255.
    /// `None` when fewer than two colliders exist, so no column can have
    /// ground under other ground.
    pub(super) fn covered(
        &self,
        min: [f64; 3],
        cell: f64,
        width: usize,
        depth: usize,
    ) -> Option<Vec<u8>> {
        if self.footprints.len() < 2 {
            return None;
        }
        let mut counts = vec![0_u8; width * depth];
        let range = |low: f64, high: f64, origin: f64, count: usize| {
            let first = ((low - origin) / cell - 0.5).ceil().max(0.0);
            let last = ((high - origin) / cell - 0.5)
                .floor()
                .min(count as f64 - 1.0);
            (first <= last).then_some((first as usize, last as usize))
        };
        for &[x0, z0, x1, z1] in &self.footprints {
            let (Some((xa, xb)), Some((za, zb))) =
                (range(x0, x1, min[0], width), range(z0, z1, min[2], depth))
            else {
                continue;
            };
            for z in za..=zb {
                for count in &mut counts[z * width + xa..=z * width + xb] {
                    *count = count.saturating_add(1);
                }
            }
        }
        Some(counts)
    }
}

/// The surfaces below the top one in a column, highest first: each top of
/// a solid with at least [`HEADROOM`] between it and the solid above.
/// Solids closer than that are one solid. `top` is the ray's first hit, so
/// nothing at or above it becomes a lower span.
pub(super) fn lower_spans(top: f64, solids: &mut [Solid], mut emit: impl FnMut(f64, f64)) {
    solids.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
    let mut ceiling = top;
    for &(surface, bottom, normal_y) in solids.iter() {
        if surface >= top || ceiling - surface < HEADROOM {
            ceiling = ceiling.min(bottom);
            continue;
        }
        emit(surface, normal_y);
        ceiling = bottom;
    }
}

/// The span in `cell` whose raw height is nearest `here`, the higher on a
/// tie; NaN when the cell has no surface.
fn raw_match(raw: &[f32], below: &[u32], cell: usize, here: f32) -> f32 {
    let mut best = raw[cell];
    if best.is_nan() {
        return best;
    }
    let mut at = below[cell];
    while at != NONE {
        let height = raw[at as usize];
        if (height - here).abs() < (best - here).abs() {
            best = height;
        }
        at = below[at as usize];
    }
    best
}

/// Keep the spans with level ground all around them out to the radius,
/// matching each neighbour cell's span by height. `raw`, `steep` and
/// `below` hold every node; `columns` holds each lower span's cell.
#[allow(clippy::too_many_arguments)]
pub(super) fn erode(
    raw: &[f32],
    steep: &[bool],
    below: &[u32],
    columns: &[u32],
    (width, depth): (usize, usize),
    disc: &[(i64, i64, f64)],
    slope: f64,
) -> Vec<f32> {
    let cells = width * depth;
    let mut heights = vec![f32::NAN; raw.len()];
    for node in 0..raw.len() {
        let here = raw[node];
        if here.is_nan() || steep[node] {
            continue;
        }
        let index = if node < cells {
            node
        } else {
            columns[node - cells] as usize
        };
        let (x, z) = (index % width, index / width);
        let clear = disc.iter().all(|&(dx, dz, distance)| {
            let (nx, nz) = (x as i64 + dx, z as i64 + dz);
            if nx < 0 || nz < 0 || nx as usize >= width || nz as usize >= depth {
                return false;
            }
            let there = raw_match(raw, below, nz as usize * width + nx as usize, here);
            f64::from((there - here).abs()) <= STEP.max(slope * distance) + 1e-4
        });
        if clear {
            heights[node] = here;
        }
    }
    heights
}

impl NavGrid {
    /// Whether any cell has a lower span.
    pub(super) fn layered(&self) -> bool {
        !self.below.is_empty()
    }

    /// The cell index a node lies in.
    pub(super) fn column_of(&self, node: Node) -> usize {
        let cells = self.width * self.depth;
        if node < cells {
            node
        } else {
            self.columns[node - cells] as usize
        }
    }

    /// The cell a node lies in.
    pub(super) fn node_cell(&self, node: Node) -> Cell {
        let index = self.column_of(node);
        (index % self.width, index / self.width)
    }

    /// A node's ground height, when an agent can stand there.
    pub(super) fn node_height(&self, node: Node) -> Option<f64> {
        let height = self.heights[node];
        (!height.is_nan()).then_some(f64::from(height))
    }

    /// Every span of a cell, walkable or not, highest first.
    pub(super) fn spans(&self, cell: usize) -> impl Iterator<Item = Node> + '_ {
        std::iter::successors(Some(cell), move |&node| {
            self.below
                .get(node)
                .copied()
                .filter(|&next| next != NONE)
                .map(|next| next as usize)
        })
    }

    /// The walkable span of `cell` an agent at height `here` steps onto
    /// within `limit`: the nearest in height, the higher on a tie.
    pub(super) fn step_to(&self, here: f64, cell: usize, limit: f64) -> Option<Node> {
        if !self.layered() {
            let to = self.heights[cell];
            return (!to.is_nan() && (here - f64::from(to)).abs() <= limit).then_some(cell);
        }
        self.nearest_span(cell, here, |_| true)
            .filter(|&node| (here - f64::from(self.heights[node])).abs() <= limit)
    }

    /// The walkable span of `cell` nearest `height` among those `accept`
    /// takes, the higher on a tie.
    pub(super) fn nearest_span(
        &self,
        cell: usize,
        height: f64,
        accept: impl Fn(Node) -> bool,
    ) -> Option<Node> {
        let mut best: Option<(Node, f64)> = None;
        for node in self.spans(cell) {
            let Some(at) = self.node_height(node) else {
                continue;
            };
            let gap = (at - height).abs();
            if accept(node) && best.is_none_or(|(_, nearest)| gap < nearest) {
                best = Some((node, gap));
            }
        }
        best.map(|(node, _)| node)
    }

    /// The highest walkable span of `cell` at or below `limit`.
    pub(super) fn span_below(&self, cell: usize, limit: f64) -> Option<Node> {
        self.spans(cell)
            .find(|&node| self.node_height(node).is_some_and(|height| height <= limit))
    }

    /// The span a point at height `y` in `cell` is on: the highest at or
    /// below a step above it, otherwise the nearest in height.
    pub(super) fn span_at(&self, cell: usize, y: f64) -> Option<Node> {
        self.span_below(cell, y + STEP)
            .or_else(|| self.nearest_span(cell, y, |_| true))
    }

    /// Ground height for an agent at `(x, z)` whose ground was last at
    /// `near`: its own span, the one nearest that height. On ground with
    /// lower spans, a span a headroom or more away is not its own.
    pub(crate) fn follow(&self, x: f64, z: f64, near: f64) -> Option<f64> {
        let (cx, cz) = self.cell_of(x, z)?;
        let cell = cz * self.width + cx;
        if !self.layered() {
            return self.node_height(cell);
        }
        let node = self.nearest_span(cell, near, |_| true)?;
        let height = self.node_height(node)?;
        ((height - near).abs() < HEADROOM).then_some(height)
    }

    /// How many lower spans the grid has.
    #[cfg(test)]
    pub(crate) fn lower_spans(&self) -> usize {
        self.columns.len()
    }

    /// Whether two grids have the same cells, bit-equal heights, the same
    /// chains and the same connected stretches.
    #[cfg(test)]
    pub(crate) fn same_ground(&self, other: &Self) -> bool {
        let bits = |grid: &Self| -> Vec<u32> { grid.heights.iter().map(|h| h.to_bits()).collect() };
        (self.min, self.cell, self.width, self.depth)
            == (other.min, other.cell, other.width, other.depth)
            && self.climb.to_bits() == other.climb.to_bits()
            && bits(self) == bits(other)
            && self.below == other.below
            && self.columns == other.columns
            && self.regions == other.regions
    }
}

#[cfg(test)]
mod tests {
    use rot_scene::navigation::NavAgent;

    use super::super::GridKey;
    use super::*;

    #[test]
    fn solids_closer_than_the_headroom_are_one_and_each_gap_below_a_top_is_a_span() {
        let mut found = Vec::new();
        // A roof from 4 to 3.8, a table from 1 to 0.9, a floor from 0 to -1
        // and a basement floor at -3.5: the table closes the gap to the
        // floor, the floor has 2.8 under the roof, the basement 2.5 under
        // the floor.
        let mut solids = vec![
            (0.0, -1.0, 1.0),
            (4.0, 3.8, 1.0),
            (-3.5, -4.0, 0.5),
            (1.0, 0.9, 1.0),
        ];
        lower_spans(4.0, &mut solids, |height, normal| {
            found.push((height, normal))
        });
        assert_eq!(found, vec![(1.0, 1.0), (-3.5, 0.5)]);
        // A wall standing on the floor is one solid with it; so is a
        // shelf 1.9 below the roof.
        found.clear();
        let mut solids = vec![(3.0, 0.0, 1.0), (0.0, -1.0, 1.0), (1.9, 1.8, 1.0)];
        lower_spans(3.0, &mut solids, |height, normal| {
            found.push((height, normal))
        });
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_cell_counts_the_collider_bounds_its_centre_lies_in() {
        let column = Column {
            footprints: vec![[-1.0, -1.0, 1.0, 1.0], [0.0, -1.0, 0.4, 1.0]],
            solids: &|_, _, _, _| {},
        };
        // Ten cells of 0.2 from -1: centres at -0.9, -0.7 … 0.9.
        let counts = column.covered([-1.0, 0.0, -1.0], 0.2, 10, 10).unwrap();
        let row: Vec<u8> = counts[..10].to_vec();
        assert_eq!(row, vec![1, 1, 1, 1, 1, 2, 2, 1, 1, 1]);
        let one = Column {
            footprints: vec![[-1.0, -1.0, 1.0, 1.0]],
            solids: &|_, _, _, _| {},
        };
        assert!(one.covered([-1.0, 0.0, -1.0], 0.2, 10, 10).is_none());
    }

    /// A 20 by 20 floor with its top at 0 and a deck from 4 down to 3.8
    /// over X -1.5 to 1.5 and Z -8 to 8.
    fn deck(x: f64, z: f64) -> bool {
        x.abs() <= 1.5 && z.abs() <= 8.0
    }

    fn floor(x: f64, z: f64) -> bool {
        x.abs() <= 10.0 && z.abs() <= 10.0
    }

    fn bridge() -> NavGrid {
        let ground = |x: f64, top: f64, z: f64| {
            if deck(x, z) && top >= 4.0 {
                Some((4.0, 1.0))
            } else {
                (floor(x, z) && top >= 0.0).then_some((0.0, 1.0))
            }
        };
        let solids = |x: f64, _top: f64, z: f64, out: &mut Vec<Solid>| {
            if floor(x, z) {
                out.push((0.0, -1.0, 1.0));
            }
            if deck(x, z) {
                out.push((4.0, 3.8, 1.0));
            }
        };
        NavGrid::bake_layered(
            GridKey::new(&NavAgent::default()),
            0.4,
            45.0,
            ([-10.0, -1.0, -10.0], [10.0, 4.0, 10.0]),
            &ground,
            &Column {
                footprints: vec![[-10.0, -10.0, 10.0, 10.0], [-1.5, -8.0, 1.5, 8.0]],
                solids: &solids,
            },
        )
    }

    #[test]
    fn the_floor_under_a_deck_is_ground_joined_to_the_floor_around_it() {
        let grid = bridge();
        assert!(grid.layered());
        let cell = |x: f64, z: f64| grid.index(grid.cell_of(x, z).unwrap());
        let heights = |x: f64, z: f64| -> Vec<Option<f64>> {
            grid.spans(cell(x, z))
                .map(|node| grid.node_height(node))
                .collect()
        };
        assert_eq!(heights(0.0, 0.0), vec![Some(4.0), Some(0.0)]);
        // The deck's edge is kept the radius in; the floor below is not.
        assert_eq!(heights(1.3, 0.0), vec![None, Some(0.0)]);
        assert_eq!(heights(5.0, 0.0), vec![Some(0.0)]);
        let top = cell(0.0, 0.0);
        let under = grid.below[top] as usize;
        assert_eq!(grid.regions[under], grid.regions[cell(5.0, 0.0)]);
        assert_ne!(grid.regions[top], grid.regions[under]);
        // An agent stands on the floor or on the deck by its height.
        assert_eq!(grid.standing([0.0, 0.5, 0.0]), Some(0.0));
        assert_eq!(grid.standing([0.0, 4.5, 0.0]), Some(4.0));
        // Following keeps an agent on its own span.
        assert_eq!(grid.follow(0.0, 1.0, 0.0), Some(0.0));
        assert_eq!(grid.follow(0.0, 1.0, 4.0), Some(4.0));
        assert_eq!(grid.follow(1.3, 1.0, 4.0), None, "off the deck's edge");
        // A floor route passes straight under the deck.
        let path = grid.path([-5.0, 0.5, 0.0], [5.0, 0.0, 0.0]).unwrap();
        assert_eq!(path, vec![[5.0, 0.0, 0.0]]);
        // A walk along the deck stays on it.
        let along = grid.path([0.0, 4.5, -6.0], [0.0, 4.0, 6.0]).unwrap();
        assert_eq!(along, vec![[0.0, 4.0, 6.0]]);
        // A goal on the deck is not reachable from the floor, and a goal
        // on the floor below it is.
        assert!(grid.path([-5.0, 0.5, 0.0], [0.0, 4.0, 3.0]).is_none());
        assert_eq!(
            grid.path([-5.0, 0.5, 0.0], [0.0, 0.0, 3.0]).unwrap().last(),
            Some(&[0.0, 0.0, 3.0])
        );
    }

    #[test]
    fn the_overlay_outlines_the_deck_and_not_the_floor_under_it() {
        let grid = bridge();
        let mut edges = Vec::new();
        assert!(!grid.outline(&mut edges, usize::MAX));
        let deck_edges = edges.iter().filter(|[from, _]| from[1] > 3.0).count();
        assert!(deck_edges > 50, "{deck_edges}");
        // The floor's only edges are its own outer edge.
        for [from, to] in edges.iter().filter(|[from, _]| from[1] < 1.0) {
            for end in [from, to] {
                assert!(end[0].abs().max(end[2].abs()) > 9.0, "{end:?}");
            }
        }
    }

    #[test]
    fn a_link_endpoint_binds_to_the_span_at_its_height() {
        let grid = bridge();
        let low = grid.link_endpoint_height([0.0, 0.1, 2.0]);
        let high = grid.link_endpoint_height([0.0, 3.9, 2.0]);
        assert_eq!((low, high), (Some(0.0), Some(4.0)));
        assert_eq!(grid.link_endpoint_height([0.0, 2.0, 2.0]), None);
    }

    #[test]
    fn single_ray_and_layered_bakes_agree_where_nothing_overhangs() {
        // Walls standing on the floor overlap it, so their columns are
        // sampled for every solid, and none has ground below.
        let ground = |x: f64, top: f64, z: f64| {
            if !floor(x, z) {
                return None;
            }
            let wall = x.abs() <= 6.0 && z.abs() <= 0.5;
            let surface = if wall { 3.0 } else { 0.0 };
            (top >= surface).then_some((surface, 1.0))
        };
        let solids = |x: f64, _top: f64, z: f64, out: &mut Vec<Solid>| {
            if floor(x, z) {
                out.push((0.0, -1.0, 1.0));
            }
            if x.abs() <= 6.0 && z.abs() <= 0.5 {
                out.push((3.0, 0.0, 1.0));
            }
        };
        let key = GridKey::new(&NavAgent::default());
        let bounds = ([-10.0, -1.0, -10.0], [10.0, 3.0, 10.0]);
        let single = NavGrid::bake(key, 0.4, 45.0, bounds, &ground);
        let layered = NavGrid::bake_layered(
            key,
            0.4,
            45.0,
            bounds,
            &ground,
            &Column {
                footprints: vec![[-10.0, -10.0, 10.0, 10.0], [-6.0, -0.5, 6.0, 0.5]],
                solids: &solids,
            },
        );
        assert!(!layered.layered());
        let bits = |grid: &NavGrid| grid.heights.iter().map(|h| h.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&single), bits(&layered));
        assert_eq!(single.regions, layered.regions);
    }
}
