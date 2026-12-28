//! Walkable-ground grid, grid pathfinding and the state of Nav Agents.
//!
//! Each cell's ground is the highest fixed surface over it, and, where
//! colliders overlap, every lower surface with headroom above it (see
//! [`spans`]). The grid is baked from physics when an agent first asks for a
//! path and again after physics is rebuilt.
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::f64::consts::{PI, TAU};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

use glam::{DMat4, DVec3};
use rot_scene::navigation::NavAgent;
use rot_scene::Transform;

use super::physics::PhysicsState;

#[path = "navigation_links.rs"]
mod links;
#[cfg(test)]
pub(crate) use links::take_binding_attempts;
pub use links::NavLinkBindingStatus;
pub(crate) use links::NavLinkSlot;
use links::{GridLinks, LinkRoute, LinkedMove, NavRoute, QueuedNavCommand};

#[path = "navigation_query.rs"]
mod query;

#[path = "navigation_sample.rs"]
mod sample;

#[path = "navigation_areas.rs"]
mod areas;

#[path = "navigation_spans.rs"]
mod spans;
pub(crate) use areas::{
    apply_commands as apply_area_commands, area_boxes, obstacle_owners, AreaCommand, AreaStates,
    NavAreaSlot,
};
use areas::{AreaBox, AreaCache, REPLAN_PER_TICK};
#[cfg(test)]
pub(crate) use query::{path_of as query_path_of, PathStatus};
pub(crate) use query::{path_on, NavPath, NavQueries, Skipped as QuerySkipped, MAX_NEAREST};
pub(crate) use sample::{MAX_SAMPLES, MAX_SAMPLE_RADIUS, MIN_SAMPLES};
pub(crate) use spans::{Column, HEADROOM};
use spans::{Node, NONE};

type Cell = (usize, usize);
type SearchPath = (Vec<Node>, Vec<Option<usize>>);

/// Cell size wanted; a large level grows it to stay within [`MAX_CELLS`].
pub(crate) const CELL: f64 = 0.2;
/// Cells along one side at most.
pub(crate) const MAX_CELLS: usize = 512;
/// Height a walking agent steps up or down without a slope.
const STEP: f64 = 0.3;
/// How far from a requested point a walkable cell may be.
const SNAP: f64 = 2.0;
/// How fast an agent turns to face its motion, in radians per second.
const TURN_RATE: f64 = TAU;
/// How far a push out of another agent leans to the pushed agent's right,
/// so two that meet head-on pass instead of stopping face to face.
const PASS_LEAN: f64 = 25.0 * PI / 180.0;
/// Seconds of almost no progress after which a crowded agent gives up.
const STALL_SECONDS: f64 = 0.5;
/// How near its destination a stalled agent counts as arrived.
const CROWD_REACH: f64 = 2.0;

/// The first fixed, solid surface straight below a point: its height and the
/// Y of its normal. `None` when nothing is below.
pub(crate) type Ground<'a> = dyn Fn(f64, f64, f64) -> Option<(f64, f64)> + 'a;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GridKey {
    radius: u32,
    slope: u32,
}

impl GridKey {
    pub(crate) fn new(agent: &NavAgent) -> Self {
        Self {
            radius: agent.radius.to_bits(),
            slope: agent.max_slope_degrees.to_bits(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct NavGrid {
    pub(crate) key: GridKey,
    min: [f64; 2],
    cell: f64,
    width: usize,
    depth: usize,
    /// Ground height per node: each cell's top span, then the lower spans;
    /// NaN where an agent cannot stand.
    heights: Vec<f32>,
    /// The next lower span below each node, or [`NONE`]; empty when no
    /// cell has a lower span.
    below: Vec<u32>,
    /// The cell index of each lower span, in node order.
    columns: Vec<u32>,
    /// Largest height change between connected neighbours, per unit of travel.
    climb: f64,
    /// Which connected stretch of ground a node belongs to; 0 for none.
    regions: Vec<u32>,
    links: Option<Box<GridLinks>>,
    /// Heights as baked, before Navigation Areas; `None` until areas apply.
    base: Option<Box<[f32]>>,
    /// What one unit walked across each cell counts as; `None` when every
    /// cell counts as 1.
    costs: Option<Box<[f32]>>,
    /// The lowest cell cost, at most 1, which scales the search estimate
    /// so it never exceeds the true cost.
    cost_floor: f64,
}

impl NavGrid {
    /// Sample the highest ground over `min..max` (X and Z) once per cell, then
    /// keep the cells with level ground all around them out to the radius.
    /// Walls, ledges and the edge of the ground are all a height change.
    #[cfg(test)]
    pub(crate) fn bake(
        key: GridKey,
        radius: f64,
        max_slope_degrees: f64,
        bounds: ([f64; 3], [f64; 3]),
        ground: &Ground<'_>,
    ) -> Self {
        Self::bake_until(key, radius, max_slope_degrees, bounds, ground, None, None)
            .expect("a bake without a cancel flag runs to the end")
    }

    /// [`Self::bake`], also finding ground below other ground where
    /// `column` says solids overlap.
    #[cfg(test)]
    pub(crate) fn bake_layered(
        key: GridKey,
        radius: f64,
        max_slope_degrees: f64,
        bounds: ([f64; 3], [f64; 3]),
        ground: &Ground<'_>,
        column: &Column<'_>,
    ) -> Self {
        Self::bake_until(
            key,
            radius,
            max_slope_degrees,
            bounds,
            ground,
            Some(column),
            None,
        )
        .expect("a bake without a cancel flag runs to the end")
    }

    /// The grid for one agent over every fixed collider physics holds, minus
    /// the objects `skip` marks. `None` when there is no ground at all, or
    /// when `cancel` is set before the bake ends.
    pub(crate) fn bake_from(
        physics: &PhysicsState,
        skip: &[bool],
        agent: &NavAgent,
        cancel: Option<&AtomicBool>,
    ) -> Option<Self> {
        let bounds = physics.nav_bounds(skip)?;
        let column = Column {
            footprints: physics.nav_footprints(skip),
            solids: &|x, top, z, solids| physics.nav_column(skip, x, top, z, solids),
        };
        Self::bake_until(
            GridKey::new(agent),
            f64::from(agent.radius),
            f64::from(agent.max_slope_degrees),
            bounds,
            &|x, top, z| physics.nav_ground(skip, x, top, z),
            Some(&column),
            cancel,
        )
    }

    /// The single-ray bake: the highest ground only, as before lower spans
    /// existed. Kept to show the layered bake gives the same top heights.
    #[cfg(test)]
    pub(crate) fn bake_from_single_ray(
        physics: &PhysicsState,
        skip: &[bool],
        agent: &NavAgent,
    ) -> Option<Self> {
        let bounds = physics.nav_bounds(skip)?;
        Self::bake_until(
            GridKey::new(agent),
            f64::from(agent.radius),
            f64::from(agent.max_slope_degrees),
            bounds,
            &|x, top, z| physics.nav_ground(skip, x, top, z),
            None,
            None,
        )
    }

    /// Sample the highest ground over `min..max` (X and Z) once per cell,
    /// and every lower surface in the columns `column` marks, then keep the
    /// spans with level ground all around them out to the radius, checking
    /// `cancel` once per row of cells.
    fn bake_until(
        key: GridKey,
        radius: f64,
        max_slope_degrees: f64,
        (min, max): ([f64; 3], [f64; 3]),
        ground: &Ground<'_>,
        column: Option<&Column<'_>>,
        cancel: Option<&AtomicBool>,
    ) -> Option<Self> {
        let extent = [(max[0] - min[0]).max(CELL), (max[2] - min[2]).max(CELL)];
        let cell = CELL.max(extent[0].max(extent[1]) / MAX_CELLS as f64);
        let width = ((extent[0] / cell).ceil() as usize).clamp(1, MAX_CELLS);
        let depth = ((extent[1] / cell).ceil() as usize).clamp(1, MAX_CELLS);
        let top = max[1] + 1.0;
        let flat = max_slope_degrees.to_radians().cos() - 1e-6;
        let slope = max_slope_degrees.to_radians().tan();
        let mut raw = vec![f32::NAN; width * depth];
        let mut steep = vec![false; width * depth];
        let covered = column.and_then(|column| column.covered(min, cell, width, depth));
        // Each lower span's cell, height and steepness, by cell, then from
        // highest to lowest.
        let mut lowers: Vec<(u32, f32, bool)> = Vec::new();
        let mut solids = Vec::new();
        for z in 0..depth {
            if cancel.is_some_and(|cancel| cancel.load(Relaxed)) {
                return None;
            }
            for x in 0..width {
                let px = min[0] + (x as f64 + 0.5) * cell;
                let pz = min[2] + (z as f64 + 0.5) * cell;
                let index = z * width + x;
                let Some((y, normal_y)) = ground(px, top, pz) else {
                    continue;
                };
                raw[index] = y as f32;
                steep[index] = normal_y < flat;
                if let (Some(column), Some(covered)) = (column, &covered) {
                    if covered[index] >= 2 {
                        solids.clear();
                        (column.solids)(px, top, pz, &mut solids);
                        spans::lower_spans(y, &mut solids, |height, normal_y| {
                            lowers.push((index as u32, height as f32, normal_y < flat));
                        });
                    }
                }
            }
        }
        let reach = radius + cell * 0.5;
        let span = (reach / cell).floor() as i64;
        let disc: Vec<(i64, i64, f64)> = (-span..=span)
            .flat_map(|dz| (-span..=span).map(move |dx| (dx, dz)))
            .filter(|&offset| offset != (0, 0))
            .map(|(dx, dz)| (dx, dz, (dx as f64).hypot(dz as f64) * cell))
            .filter(|&(_, _, distance)| distance <= reach)
            .collect();
        let (mut below, mut columns) = (Vec::new(), Vec::new());
        let heights = if lowers.is_empty() {
            let mut heights = vec![f32::NAN; width * depth];
            for z in 0..depth {
                for x in 0..width {
                    let here = raw[z * width + x];
                    if here.is_nan() || steep[z * width + x] {
                        continue;
                    }
                    let clear = disc.iter().all(|&(dx, dz, distance)| {
                        let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                        if nx < 0 || nz < 0 || nx as usize >= width || nz as usize >= depth {
                            return false;
                        }
                        let there = raw[nz as usize * width + nx as usize];
                        f64::from((there - here).abs()) <= STEP.max(slope * distance) + 1e-4
                    });
                    if clear {
                        heights[z * width + x] = here;
                    }
                }
            }
            heights
        } else {
            // Chain each column's lower spans under its top span, in order.
            let cells = width * depth;
            below = vec![NONE; cells + lowers.len()];
            let mut above: Option<(u32, usize)> = None;
            for (offset, &(index, height, flagged)) in lowers.iter().enumerate() {
                let node = cells + offset;
                match above {
                    Some((cell, upper)) if cell == index => below[upper] = node as u32,
                    _ => below[index as usize] = node as u32,
                }
                above = Some((index, node));
                raw.push(height);
                steep.push(flagged);
                columns.push(index);
            }
            spans::erode(&raw, &steep, &below, &columns, (width, depth), &disc, slope)
        };
        let nodes = heights.len();
        let mut grid = Self {
            key,
            min: [min[0], min[2]],
            cell,
            width,
            depth,
            heights,
            below,
            columns,
            climb: (STEP / cell).max(slope),
            regions: vec![0; nodes],
            links: None,
            base: None,
            costs: None,
            cost_floor: 1.0,
        };
        grid.label_regions();
        Some(grid)
    }

    /// Number every connected stretch of walkable ground, so a goal on
    /// another stretch is known to be unreachable without a search.
    ///
    /// The same steps as [`Self::neighbours`], written out over cell
    /// indices: this runs on the whole grid each time areas or obstacles
    /// change.
    fn label_regions(&mut self) {
        let (width, depth) = (self.width, self.depth);
        let heights = &self.heights;
        let straight = self.climb * self.cell + 1e-6;
        let diagonal = self.climb * (self.cell * 2.0_f64.sqrt()) + 1e-6;
        let mut regions = vec![0; heights.len()];
        let mut next = 0;
        let mut stack = Vec::new();
        for start in 0..regions.len() {
            if regions[start] != 0 || heights[start].is_nan() {
                continue;
            }
            next += 1;
            regions[start] = next;
            stack.push(start);
            while let Some(node) = stack.pop() {
                let here = f64::from(heights[node]);
                let index = self.column_of(node);
                let (x, z) = (index % width, index / width);
                let west = (x > 0).then(|| index - 1);
                let east = (x + 1 < width).then(|| index + 1);
                let south = (z > 0).then(|| index - width);
                let north = (z + 1 < depth).then(|| index + width);
                // The side cell and the span stepped onto in it.
                let open = |side: Option<usize>| {
                    side.and_then(|at| Some((at, self.step_to(here, at, straight)?)))
                };
                let sides = [open(west), open(east), open(south), open(north)];
                let mut visit = |at: usize| {
                    if regions[at] == 0 {
                        regions[at] = next;
                        stack.push(at);
                    }
                };
                for (_, at) in sides.into_iter().flatten() {
                    visit(at);
                }
                // A diagonal may not cut the corner of a blocked cell.
                for (across, along) in [(0, 2), (0, 3), (1, 2), (1, 3)] {
                    if let (Some((a, _)), Some((b, _))) = (sides[across], sides[along]) {
                        if let Some(corner) = self.step_to(here, a + b - index, diagonal) {
                            visit(corner);
                        }
                    }
                }
            }
        }
        self.regions = regions;
    }

    fn cell_of(&self, x: f64, z: f64) -> Option<(usize, usize)> {
        let cx = ((x - self.min[0]) / self.cell).floor();
        let cz = ((z - self.min[1]) / self.cell).floor();
        (cx >= 0.0 && cz >= 0.0 && (cx as usize) < self.width && (cz as usize) < self.depth)
            .then_some((cx as usize, cz as usize))
    }

    #[cfg(test)]
    fn height_at(&self, (x, z): (usize, usize)) -> Option<f64> {
        let height = self.heights[z * self.width + x];
        (!height.is_nan()).then_some(f64::from(height))
    }

    fn center(&self, (x, z): (usize, usize)) -> [f64; 2] {
        [
            self.min[0] + (x as f64 + 0.5) * self.cell,
            self.min[1] + (z as f64 + 0.5) * self.cell,
        ]
    }

    /// The edges of the ground an agent can stand on: each side a walkable
    /// cell shares with one that is not, or with the end of the grid, as a
    /// world-space segment at the cell's ground height. A lower span's side
    /// is open when it steps onto a span of the next cell. Stops at `limit`
    /// segments in `edges` and says whether any were left out.
    pub(crate) fn outline(&self, edges: &mut Vec<[[f64; 3]; 2]>, limit: usize) -> bool {
        /// Lifts the lines clear of the surface they follow.
        const LIFT: f64 = 0.03;
        let straight = self.climb * self.cell + 1e-6;
        for node in 0..self.heights.len() {
            let Some(height) = self.node_height(node) else {
                continue;
            };
            let (x, z) = self.node_cell(node);
            let walkable = |x: i64, z: i64| {
                if x < 0 || z < 0 || x as usize >= self.width || z as usize >= self.depth {
                    return false;
                }
                let index = z as usize * self.width + x as usize;
                if self.layered() {
                    self.step_to(height, index, straight).is_some()
                } else {
                    self.node_height(index).is_some()
                }
            };
            let (west, south) = (
                self.min[0] + x as f64 * self.cell,
                self.min[1] + z as f64 * self.cell,
            );
            let (east, north, y) = (west + self.cell, south + self.cell, height + LIFT);
            let (cx, cz) = (x as i64, z as i64);
            for (open, from, to) in [
                (walkable(cx - 1, cz), [west, y, south], [west, y, north]),
                (walkable(cx + 1, cz), [east, y, south], [east, y, north]),
                (walkable(cx, cz - 1), [west, y, south], [east, y, south]),
                (walkable(cx, cz + 1), [west, y, north], [east, y, north]),
            ] {
                if open {
                    continue;
                }
                if edges.len() >= limit {
                    return true;
                }
                edges.push([from, to]);
            }
        }
        false
    }

    /// Height of the top ground under a point, when an agent can stand there.
    #[cfg(test)]
    pub(crate) fn ground(&self, x: f64, z: f64) -> Option<f64> {
        self.height_at(self.cell_of(x, z)?)
    }

    /// The node `pick` chooses in the cell at a point, or the closest one it
    /// chooses within [`SNAP`].
    fn nearest(&self, x: f64, z: f64, pick: impl Fn(usize) -> Option<Node>) -> Option<Node> {
        if let Some(node) = self
            .cell_of(x, z)
            .and_then(|(cx, cz)| pick(cz * self.width + cx))
        {
            return Some(node);
        }
        let reach = (SNAP / self.cell).ceil() as i64;
        let cx = ((x - self.min[0]) / self.cell).floor() as i64;
        let cz = ((z - self.min[1]) / self.cell).floor() as i64;
        let mut best: Option<(Node, f64)> = None;
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                let (nx, nz) = (cx + dx, cz + dz);
                if nx < 0 || nz < 0 || nx as usize >= self.width || nz as usize >= self.depth {
                    continue;
                }
                let cell = (nx as usize, nz as usize);
                let Some(node) = pick(self.index(cell)) else {
                    continue;
                };
                let [px, pz] = self.center(cell);
                let distance = (px - x).hypot(pz - z);
                if distance <= SNAP && best.is_none_or(|(_, nearest)| distance < nearest) {
                    best = Some((node, distance));
                }
            }
        }
        best.map(|(node, _)| node)
    }

    /// Where an agent whose origin is at `position` stands: the highest span
    /// under it not above the agent, or the closest such span. On ground
    /// with lower spans, an agent below all of it takes the span under it
    /// nearest its height.
    fn standing_node(&self, position: [f64; 3]) -> Option<Node> {
        let limit = position[1] + STEP;
        self.nearest(position[0], position[2], |cell| {
            self.span_below(cell, limit)
        })
        .or_else(|| {
            let (cx, cz) = self.cell_of(position[0], position[2])?;
            self.layered()
                .then(|| self.nearest_span(cz * self.width + cx, position[1], |_| true))?
        })
    }

    /// Ground height where an agent at `position` stands.
    pub(crate) fn standing(&self, position: [f64; 3]) -> Option<f64> {
        self.node_height(self.standing_node(position)?)
    }

    fn neighbours(&self, node: Node) -> impl Iterator<Item = (Node, f64)> + '_ {
        const STEPS: [(i64, i64); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];
        let (x, z) = self.node_cell(node);
        let here = self.node_height(node);
        let straight = self.climb * self.cell + 1e-6;
        let diagonal = self.climb * (self.cell * 2.0_f64.sqrt()) + 1e-6;
        STEPS.into_iter().filter_map(move |(dx, dz)| {
            let here = here?;
            let (nx, nz) = (x as i64 + dx, z as i64 + dz);
            if nx < 0 || nz < 0 || nx as usize >= self.width || nz as usize >= self.depth {
                return None;
            }
            let (nx, nz) = (nx as usize, nz as usize);
            let across = dx != 0 && dz != 0;
            let next = self.step_to(
                here,
                self.index((nx, nz)),
                if across { diagonal } else { straight },
            )?;
            // A diagonal may not cut the corner of a blocked cell.
            if across
                && !(self.step_to(here, self.index((nx, z)), straight).is_some()
                    && self.step_to(here, self.index((x, nz)), straight).is_some())
            {
                return None;
            }
            Some((
                next,
                if across {
                    std::f64::consts::SQRT_2
                } else {
                    1.0
                },
            ))
        })
    }

    /// Whether the straight line between two nodes stays on connected ground.
    fn line_clear(&self, from: Node, to: Node) -> bool {
        self.line_walk(from, to, |_| {})
    }

    /// What walking the straight line between two nodes costs, in cells,
    /// or `None` when it leaves connected ground: its length times the
    /// mean cost of the nodes it crosses.
    fn line_cost(&self, from: Node, to: Node) -> Option<f64> {
        let (mut total, mut count) = (f64::from(self.cost_at(from)), 1.0);
        self.line_walk(from, to, |node| {
            total += f64::from(self.cost_at(node));
            count += 1.0;
        })
        .then(|| {
            let (a, b) = (self.node_cell(from), self.node_cell(to));
            let (dx, dz) = (a.0.abs_diff(b.0) as f64, a.1.abs_diff(b.1) as f64);
            dx.hypot(dz) * total / count
        })
    }

    /// Walk the straight line between two nodes, calling `visit` with each
    /// node after the first, while it stays on connected ground. On ground
    /// with lower spans it follows the spans it steps onto and must arrive
    /// on `to` itself.
    fn line_walk(&self, from: Node, to: Node, mut visit: impl FnMut(Node)) -> bool {
        let [ax, az] = self.center(self.node_cell(from));
        let [bx, bz] = self.center(self.node_cell(to));
        let steps = (((bx - ax).hypot(bz - az) / self.cell) * 4.0)
            .ceil()
            .max(1.0) as usize;
        let mut previous = from;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            let Some(cell) = self.cell_of(ax + (bx - ax) * t, az + (bz - az) * t) else {
                return false;
            };
            let last = self.node_cell(previous);
            if cell == last {
                continue;
            }
            let adjacent = cell.0.abs_diff(last.0) <= 1 && cell.1.abs_diff(last.1) <= 1;
            let Some((next, _)) = adjacent
                .then(|| {
                    self.neighbours(previous)
                        .find(|&(next, _)| self.node_cell(next) == cell)
                })
                .flatten()
            else {
                return false;
            };
            visit(next);
            previous = next;
        }
        !self.layered() || previous == to
    }

    /// A top span's node: the cell's index.
    fn index(&self, (x, z): Cell) -> usize {
        z * self.width + x
    }

    fn cell_point(&self, node: Node) -> [f64; 3] {
        let [x, z] = self.center(self.node_cell(node));
        [
            x,
            self.node_height(node).expect("searched nodes are walkable"),
            z,
        ]
    }

    /// The node a route to `goal` ends on: in the cell at the goal, the
    /// highest span at or below a step above it; otherwise the closest
    /// cell within [`SNAP`] with a span in a region `reachable` accepts,
    /// taking the highest of its spans at or below that height, or else the
    /// nearest in height.
    fn goal_node(&self, goal: [f64; 3], reachable: impl Fn(u32) -> bool) -> Option<Node> {
        let limit = goal[1] + STEP;
        // A valid ground destination across a gap must be reachable as
        // requested. A point inside a taller wall still snaps beside it.
        if let Some(exact) = self.cell_of(goal[0], goal[2]) {
            if let Some(node) = self.span_below(self.index(exact), limit) {
                return reachable(self.regions[node]).then_some(node);
            }
        }
        self.nearest(goal[0], goal[2], |cell| {
            let open = |node: Node| reachable(self.regions[node]);
            self.spans(cell)
                .find(|&node| {
                    self.node_height(node).is_some_and(|height| height <= limit) && open(node)
                })
                .or_else(|| self.nearest_span(cell, goal[1], open))
        })
    }

    #[cfg(test)]
    fn search<const LINKED: bool>(&self, from: Node, to: Node) -> Option<SearchPath> {
        match self.search_within::<LINKED>(from, to, usize::MAX, &mut 0) {
            Searched::Found(path) => Some(path),
            Searched::Stopped(_) | Searched::Failed => None,
        }
    }

    /// The search, expanding at most `limit` nodes and adding the number it
    /// expanded to `work`. When it stops at the limit, the route ends at the
    /// expanded node estimated nearest the goal.
    fn search_within<const LINKED: bool>(
        &self,
        from: Node,
        to: Node,
        limit: usize,
        work: &mut usize,
    ) -> Searched {
        let floor = self.cost_floor;
        let target = self.node_cell(to);
        let estimate = |node: Node| {
            let (x, z) = self.node_cell(node);
            let (dx, dz) = (x.abs_diff(target.0) as f64, z.abs_diff(target.1) as f64);
            let distance = if LINKED {
                dx.hypot(dz)
            } else {
                dx.max(dz) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dz)
            };
            // Cheaper ground would make the plain distance an overestimate.
            if self.costs.is_some() {
                distance * floor
            } else {
                distance
            }
        };
        let mut cost = vec![f64::INFINITY; self.heights.len()];
        let mut parent = vec![usize::MAX; self.heights.len()];
        let mut incoming = if LINKED {
            vec![None; self.heights.len()]
        } else {
            Vec::new()
        };
        let mut open = BinaryHeap::new();
        cost[from] = 0.0;
        open.push(Open {
            rank: estimate(from),
            node: from,
        });
        let trace = |parent: &[usize], incoming: &[Option<usize>], end: Node| {
            let mut at = end;
            let mut nodes = vec![end];
            let mut edges = Vec::new();
            while parent[at] != usize::MAX {
                if LINKED {
                    edges.push(incoming[at]);
                }
                at = parent[at];
                nodes.push(at);
            }
            nodes.reverse();
            edges.reverse();
            (nodes, edges)
        };
        let mut expanded = 0;
        // The expanded node estimated nearest the goal, for a stopped search.
        let mut best = (from, estimate(from));
        while let Some(Open { rank, node }) = open.pop() {
            if node == to {
                *work += expanded;
                return Searched::Found(trace(&parent, &incoming, to));
            }
            let here = cost[node];
            if rank > here + estimate(node) + 1e-9 {
                continue;
            }
            if expanded >= limit {
                *work += expanded;
                return Searched::Stopped(trace(&parent, &incoming, best.0));
            }
            expanded += 1;
            let left = estimate(node);
            if left < best.1 {
                best = (node, left);
            }
            let mut add = |next: Node, length, edge| {
                let through = here + length;
                if through + 1e-9 < cost[next] {
                    cost[next] = through;
                    parent[next] = node;
                    if LINKED {
                        incoming[next] = edge;
                    }
                    open.push(Open {
                        rank: through + estimate(next),
                        node: next,
                    });
                }
            };
            for (next, length) in self.neighbours(node) {
                let length = match &self.costs {
                    None => length,
                    Some(costs) => length * 0.5 * f64::from(costs[node] + costs[next]),
                };
                add(next, length, None);
            }
            if LINKED {
                if let Some(links) = &self.links {
                    for (edge, link) in links.leaving(node) {
                        add(link.to, link.cost, Some(edge));
                    }
                }
            }
        }
        *work += expanded;
        Searched::Failed
    }

    /// Keep only the corners of a continuous walking part of the route.
    fn smooth(&self, nodes: &[Node], mut push: impl FnMut([f64; 3])) {
        // With areas, what the route costs up to each node: a shortcut may
        // not cost more than the stretch of route it replaces.
        let spent: Option<Vec<f64>> = self.costs.as_ref().map(|_| {
            let mut total = 0.0;
            std::iter::once(0.0)
                .chain(nodes.windows(2).map(|pair| {
                    let (a, b) = (self.node_cell(pair[0]), self.node_cell(pair[1]));
                    let diagonal = a.0 != b.0 && a.1 != b.1;
                    let length = if diagonal {
                        std::f64::consts::SQRT_2
                    } else {
                        1.0
                    };
                    let ends = self.cost_at(pair[0]) + self.cost_at(pair[1]);
                    total += length * 0.5 * f64::from(ends);
                    total
                }))
                .collect()
        });
        let mut anchor = 0;
        while anchor + 1 < nodes.len() {
            let mut reach = anchor + 1;
            for candidate in (anchor + 2..nodes.len()).rev() {
                let clear = match &spent {
                    None => self.line_clear(nodes[anchor], nodes[candidate]),
                    Some(spent) => self
                        .line_cost(nodes[anchor], nodes[candidate])
                        .is_some_and(|cost| cost <= spent[candidate] - spent[anchor] + 1e-6),
                };
                if clear {
                    reach = candidate;
                    break;
                }
            }
            push(self.cell_point(nodes[reach]));
            anchor = reach;
        }
    }

    fn ground_points(&self, nodes: &[Node], to: Node, goal: [f64; 3]) -> Vec<[f64; 3]> {
        let mut points = Vec::new();
        self.smooth(nodes, |point| points.push(point));
        if self.cell_of(goal[0], goal[2]) == Some(self.node_cell(to)) {
            let end = [goal[0], self.node_height(to).unwrap_or(goal[1]), goal[2]];
            match points.last_mut() {
                Some(last) => *last = end,
                None => points.push(end),
            }
        }
        points
    }

    /// The existing walking path without its start.
    #[cfg(test)]
    fn path(&self, start: [f64; 3], goal: [f64; 3]) -> Option<Vec<[f64; 3]>> {
        let from = self.standing_node(start)?;
        let region = self.regions[from];
        let to = self.goal_node(goal, |target| target == region)?;
        let (nodes, _) = self.search::<false>(from, to)?;
        Some(self.ground_points(&nodes, to, goal))
    }
}

/// How a search ended.
enum Searched {
    Found(SearchPath),
    /// The work limit was reached: the route to the expanded cell estimated
    /// nearest the goal.
    Stopped(SearchPath),
    Failed,
}

struct Open {
    rank: f64,
    node: Node,
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.rank == other.rank
    }
}

impl Eq for Open {}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.rank.total_cmp(&self.rank)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NavStatus {
    #[default]
    Idle,
    Moving,
    Arrived,
    Unreachable,
}

impl NavStatus {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Moving => "moving",
            Self::Arrived => "arrived",
            Self::Unreachable => "unreachable",
        }
    }
}

/// What a script asked of an agent during a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NavCommand {
    Destination([f64; 3]),
    Stop,
    MissingTarget,
    Speed(f32),
}

/// One agent's route and progress during Play.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NavAgentState {
    pub(crate) status: NavStatus,
    pub(crate) controller_request: Option<NonZeroU64>,
    pub(crate) destination: Option<[f64; 3]>,
    /// Waypoints still ahead, nearest first.
    pub(crate) path: Vec<[f64; 3]>,
    // Walking-only agents use the original path buffer.
    linked: Option<Box<LinkRoute>>,
    /// Speed set from a script, replacing the authored one for this Play.
    pub(crate) speed: Option<f32>,
    /// How far above the ground the object's origin rides.
    pub(crate) lift: f64,
    /// Seconds the agent has made almost no progress on its path.
    pub(crate) stalled: f64,
}

impl NavAgentState {
    /// The points still ahead, nearest first.
    pub(crate) fn ahead(&self) -> Vec<[f64; 3]> {
        match &self.linked {
            Some(route) => route.ahead(),
            None => self.path.clone(),
        }
    }

    /// Distance left along the path from `position`.
    pub(crate) fn remaining(&self, position: [f64; 3]) -> f64 {
        if let Some(route) = &self.linked {
            return route.remaining(position);
        }
        let mut from = position;
        let mut total = 0.0;
        for point in &self.path {
            total += (point[0] - from[0]).hypot(point[2] - from[2]);
            from = *point;
        }
        total
    }

    fn is_crossing(&self) -> bool {
        self.linked
            .as_ref()
            .is_some_and(|route| route.is_crossing())
    }

    /// Whether a Navigation Link is still ahead on the route.
    fn has_links(&self) -> bool {
        self.linked.as_ref().is_some_and(|route| route.has_links())
    }

    fn set_route(&mut self, route: NavRoute) {
        self.clear_route();
        match route {
            NavRoute::Walking(path) => self.path = path,
            NavRoute::Linked(route) => self.linked = Some(route),
        }
    }

    fn clear_route(&mut self) {
        self.path.clear();
        self.linked = None;
    }

    fn motion(&mut self, from: [f64; 3], speed: f64, stopping: f64, dt: f64) -> Option<LinkedMove> {
        if let Some(route) = &mut self.linked {
            let movement = route.advance(from, speed * dt, stopping, self.lift);
            let at = movement.as_ref().map_or(from, |movement| movement.position);
            if !route.has_links()
                && route.queued.is_none()
                && route.remaining(at) <= stopping + 1e-6
            {
                self.status = NavStatus::Arrived;
                self.clear_route();
            }
            movement
        } else {
            self.advance(from, speed, stopping, dt)
                .map(|(position, heading)| LinkedMove {
                    position,
                    heading,
                    crossing: false,
                })
        }
    }

    /// Move up to `speed × dt` along the path. Returns the new position and
    /// the heading (X, Z) of the last move, when the agent moved.
    pub(crate) fn advance(
        &mut self,
        position: [f64; 3],
        speed: f64,
        stopping_distance: f64,
        dt: f64,
    ) -> Option<([f64; 3], [f64; 2])> {
        if self.status != NavStatus::Moving {
            return None;
        }
        let mut at = position;
        let mut budget = (speed * dt).max(0.0);
        let mut heading = None;
        // Stop short of the end by the stopping distance, never past it.
        let allowed = (self.remaining(position) - stopping_distance).max(0.0);
        budget = budget.min(allowed);
        while budget > 1e-9 {
            let Some(next) = self.path.first().copied() else {
                break;
            };
            let (dx, dz) = (next[0] - at[0], next[2] - at[2]);
            let distance = dx.hypot(dz);
            if distance <= budget {
                if distance > 1e-9 {
                    heading = Some([dx / distance, dz / distance]);
                }
                at = [next[0], next[1] + self.lift, next[2]];
                budget -= distance;
                self.path.remove(0);
            } else {
                let t = budget / distance;
                let ground = (at[1] - self.lift) + (next[1] - (at[1] - self.lift)) * t;
                at = [at[0] + dx * t, ground + self.lift, at[2] + dz * t];
                heading = Some([dx / distance, dz / distance]);
                budget = 0.0;
            }
        }
        if self.remaining(at) <= stopping_distance + 1e-6 {
            self.status = NavStatus::Arrived;
            self.path.clear();
        }
        heading.map(|heading| (at, heading))
    }
}

/// A Nav Agent component as the runtime addresses it.
#[derive(Clone, Debug)]
pub(crate) struct NavAgentSlot {
    pub(crate) id: String,
    pub(crate) owner: usize,
    pub(crate) enabled: bool,
    pub(crate) agent: NavAgent,
}

impl NavAgentSlot {
    pub(crate) fn collect(scene: &rot_scene::component_scene::ComponentScene) -> Arc<[Self]> {
        use rot_scene::component_scene::Component;
        scene
            .objects
            .iter()
            .enumerate()
            .flat_map(|(owner, object)| {
                object
                    .components
                    .iter()
                    .filter_map(move |component| match &component.kind {
                        Component::NavAgent(agent) => Some(Self {
                            id: component.id.clone(),
                            owner,
                            enabled: component.enabled,
                            agent: agent.clone(),
                        }),
                        _ => None,
                    })
            })
            .collect()
    }
}

#[cfg(test)]
thread_local! {
    static REPLANNED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The agents that found their route again after an area or obstacle
/// change since the last call, in order.
#[cfg(test)]
pub(crate) fn take_replanned() -> Vec<String> {
    REPLANNED.with(|replanned| std::mem::take(&mut *replanned.borrow_mut()))
}

/// A controller request carries a token so that a script's result cannot satisfy a transition.
pub(crate) type ControllerCommand = (usize, NavCommand, NonZeroU64);

pub(crate) type NavStates = HashMap<String, NavAgentState>;

/// Navigation state of one Play session.
#[derive(Clone, Debug, Default)]
pub(crate) struct NavRuntime {
    /// Per Nav Agent component ID.
    pub(crate) states: Arc<NavStates>,
    /// Baked grids, one per agent size. Cleared when physics is rebuilt.
    pub(crate) grids: Vec<Arc<NavGrid>>,
    /// Requests made before physics existed, resolved on the next tick.
    pub(crate) pending: Vec<(String, NavCommand)>,
    pub(crate) moving: usize,
    /// Counts each time the grids are dropped, so a grid a query baked
    /// from older ground is not kept.
    pub(crate) epoch: u64,
    /// Scripts already warned about a skipped query this Play. Messages,
    /// not game state: never rolled back.
    pub(crate) warned: std::rc::Rc<std::cell::RefCell<std::collections::BTreeSet<String>>>,
    /// The Navigation Areas applied to the grids, in scene order.
    pub(crate) areas: Arc<[AreaBox]>,
    /// Scripts' changes to areas this Play.
    pub(crate) area_states: Arc<AreaStates>,
    pub(crate) area_cache: AreaCache,
    /// Agents still to find their route again after an area changed.
    pub(crate) replan: std::collections::VecDeque<String>,
    /// Whether this Play has warned that obstacles were left out.
    pub(crate) obstacles_warned: bool,
    /// A Console warning from the last tick, taken when it commits.
    pub(crate) warning: Option<String>,
}

/// What one tick of navigation reads.
pub(crate) struct NavTick<'a> {
    pub(crate) agents: &'a [NavAgentSlot],
    pub(crate) scene: &'a Arc<rot_scene::component_scene::ComponentScene>,
    pub(crate) controller_commands: &'a [ControllerCommand],
    pub(crate) follow_staged_parents: bool,
    pub(crate) parents: &'a [Option<usize>],
    pub(crate) world_matrices: &'a [DMat4],
    pub(crate) committed: &'a [Transform],
    pub(crate) physics: Option<&'a PhysicsState>,
    pub(crate) dt: f64,
}

impl NavTick<'_> {
    fn local<'a>(&'a self, staged: &'a Option<Vec<Transform>>, owner: usize) -> &'a Transform {
        &staged.as_deref().unwrap_or(self.committed)[owner]
    }

    fn parent_matrix(&self, staged: &Option<Vec<Transform>>, owner: usize) -> Option<DMat4> {
        let parent = self.parents[owner]?;
        if self.follow_staged_parents {
            if let Some(local) = staged {
                let mut matrix = local[parent].affine_matrix();
                let mut ancestor = self.parents[parent];
                while let Some(row) = ancestor {
                    matrix = local[row].affine_matrix() * matrix;
                    ancestor = self.parents[row];
                }
                return Some(matrix);
            }
        }
        Some(self.world_matrices[parent])
    }

    fn position(&self, staged: &Option<Vec<Transform>>, owner: usize) -> [f64; 3] {
        let local = DVec3::from_array(self.local(staged, owner).translation.map(f64::from));
        match self.parent_matrix(staged, owner) {
            Some(parent) => parent.transform_point3(local),
            None => local,
        }
        .to_array()
    }
}

/// Objects whose colliders are not ground or walls: the owners of Nav
/// Agents and Navigation Obstacles, and their children.
pub(crate) fn skipped(
    owners: impl IntoIterator<Item = usize>,
    parents: &[Option<usize>],
) -> Vec<bool> {
    let mut skip = vec![false; parents.len()];
    for owner in owners {
        skip[owner] = true;
    }
    for index in 0..skip.len() {
        let mut at = parents[index];
        while let Some(parent) = at {
            if skip[parent] {
                skip[index] = true;
                break;
            }
            at = parents[parent];
        }
    }
    skip
}

impl NavRuntime {
    /// The outline of every baked grid, up to `limit` segments, and whether
    /// any were left out. Empty until an agent has asked for a path.
    pub(crate) fn outline(&self, limit: usize) -> (Vec<[[f64; 3]; 2]>, bool) {
        let mut edges = Vec::new();
        let mut truncated = false;
        for grid in &self.grids {
            truncated |= grid.outline(&mut edges, limit);
        }
        (edges, truncated)
    }

    fn grid(&self, key: GridKey) -> Option<&Arc<NavGrid>> {
        self.grids.iter().find(|grid| grid.key == key)
    }

    fn baked(
        &mut self,
        tick: &NavTick<'_>,
        agent: &NavAgent,
        object_enabled: impl Fn(usize) -> bool,
    ) -> Option<Arc<NavGrid>> {
        let key = GridKey::new(agent);
        if let Some(grid) = self.grid(key) {
            return Some(Arc::clone(grid));
        }
        let physics = tick.physics?;
        let slots = self.area_cache.slots(tick.scene);
        let skip = skipped(
            tick.agents
                .iter()
                .map(|slot| slot.owner)
                .chain(areas::obstacle_owners(&slots)),
            tick.parents,
        );
        let mut grid = NavGrid::bake_from(physics, &skip, agent, None)?;
        grid.apply_areas(&self.areas);
        let links = NavLinkSlot::collect(tick.scene, tick.world_matrices, object_enabled);
        grid.bind_links(&links);
        let grid = Arc::new(grid);
        self.grids.push(Arc::clone(&grid));
        Some(grid)
    }

    /// Ground or link changes retarget pending crossings from a valid bank.
    /// An agent already in the air completes the committed crossing first.
    pub(crate) fn invalidate_grids(&mut self) {
        self.grids.clear();
        self.epoch = self.epoch.wrapping_add(1);
        if self.states.values().any(|state| state.linked.is_some()) {
            for state in Arc::make_mut(&mut self.states).values_mut() {
                if let Some((route, goal)) = state.linked.as_mut().zip(state.destination) {
                    route.queued.get_or_insert(QueuedNavCommand {
                        command: NavCommand::Destination(goal),
                        token: state.controller_request,
                    });
                }
            }
        }
    }

    pub(crate) fn clear_controller_route(&mut self, id: &str) {
        if self
            .states
            .get(id)
            .is_some_and(|state| state.controller_request.is_some())
        {
            let state = Arc::make_mut(&mut self.states)
                .get_mut(id)
                .expect("known route");
            if let Some(route) = state.linked.as_mut().filter(|route| route.is_crossing()) {
                route.queued.get_or_insert(QueuedNavCommand {
                    command: NavCommand::Stop,
                    token: None,
                });
                return;
            }
            if state.status == NavStatus::Moving {
                self.moving -= 1;
            }
            state.controller_request = None;
            state.status = NavStatus::Idle;
            state.destination = None;
            state.clear_route();
            state.stalled = 0.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_command(
        &mut self,
        tick: &NavTick<'_>,
        slot: &NavAgentSlot,
        staged: &Option<Vec<Transform>>,
        state: &mut NavAgentState,
        request: QueuedNavCommand,
        object_enabled: impl Fn(usize) -> bool,
    ) {
        let QueuedNavCommand { command, token } = request;
        if let NavCommand::Speed(speed) = command {
            state.speed = Some(speed);
            return;
        }
        if let Some(route) = state.linked.as_mut().filter(|route| route.is_crossing()) {
            route.queued = Some(request);
            return;
        }
        if token.is_some() || state.controller_request.is_some() {
            state.stalled = 0.0;
        }
        match command {
            NavCommand::Stop | NavCommand::MissingTarget => {
                let missing = command == NavCommand::MissingTarget;
                state.controller_request = token.filter(|_| missing);
                state.status = if missing {
                    NavStatus::Unreachable
                } else {
                    NavStatus::Idle
                };
                state.destination = None;
                state.clear_route();
            }
            NavCommand::Destination(goal) => {
                state.controller_request = token;
                let from = tick.position(staged, slot.owner);
                let route = self
                    .baked(tick, &slot.agent, object_enabled)
                    .and_then(|grid| {
                        let route = grid.route(from, goal)?;
                        Some((route, from[1] - grid.standing(from)?))
                    });
                state.destination = Some(goal);
                match route {
                    Some((route, lift)) => {
                        state.set_route(route);
                        state.lift = lift;
                        state.status = NavStatus::Moving;
                    }
                    None => {
                        state.clear_route();
                        state.status = NavStatus::Unreachable;
                    }
                }
            }
            NavCommand::Speed(_) => unreachable!("speed command handled above"),
        }
    }

    /// Resolve this tick's requests and move every agent with a path, writing
    /// poses into `staged`. Returns the state to install when the tick
    /// commits, or `None` when nothing changed.
    pub(crate) fn step(
        &self,
        tick: &NavTick<'_>,
        commands: &[(String, NavCommand)],
        area_commands: &[(String, AreaCommand)],
        staged: &mut Option<Vec<Transform>>,
        object_enabled: impl Fn(usize) -> bool,
    ) -> Option<Self> {
        // Areas as they stand at this tick's start, with this tick's changes.
        let slots = self.area_cache.slots(tick.scene);
        let mut area_states = None;
        if !area_commands.is_empty() {
            let mut states = (*self.area_states).clone();
            areas::apply_commands(&mut states, area_commands);
            area_states = Some(Arc::new(states));
        }
        // Obstacles keep where they were applied until they move past their
        // threshold.
        let mut cut = false;
        let reshaped = if slots.is_empty() && self.areas.is_empty() {
            areas::Change::None
        } else {
            let (placed, left_out) = areas::area_boxes_counted(
                &slots,
                area_states.as_deref().unwrap_or(&self.area_states),
                tick.world_matrices,
                &object_enabled,
            );
            cut = left_out;
            areas::change(&self.areas, placed)
        };
        let warn = cut && !self.obstacles_warned;
        if self.moving == 0
            && self.pending.is_empty()
            && commands.is_empty()
            && tick.controller_commands.is_empty()
            && area_states.is_none()
            && reshaped == areas::Change::None
            && self.replan.is_empty()
            && !warn
        {
            return None;
        }
        let mut next = self.clone();
        if let Some(states) = area_states {
            next.area_states = states;
        }
        if warn {
            next.obstacles_warned = true;
            next.warning = Some(format!(
                "More than {} Navigation Obstacles are enabled; agents go round the first {} in scene order and ignore the rest.",
                areas::MAX_OBSTACLES,
                areas::MAX_OBSTACLES
            ));
        }
        match reshaped {
            areas::Change::None => {}
            areas::Change::Areas(boxes) => {
                let links = NavLinkSlot::collect(tick.scene, tick.world_matrices, &object_enabled);
                let moving = tick
                    .agents
                    .iter()
                    .filter(|slot| {
                        self.states
                            .get(&slot.id)
                            .is_some_and(|state| state.status == NavStatus::Moving)
                    })
                    .map(|slot| slot.id.clone());
                next.reshape(boxes, &links, moving);
            }
            areas::Change::Obstacles { applied, left } => {
                let links = NavLinkSlot::collect(tick.scene, tick.world_matrices, &object_enabled);
                next.reshape(applied, &links, std::iter::empty());
                next.queue_after_obstacles(tick.agents, tick.world_matrices, &left);
            }
        }
        let pending = std::mem::take(&mut next.pending);
        let mut states = (*next.states).clone();
        if states.len() > tick.agents.len() {
            states.retain(|id, _| tick.agents.iter().any(|slot| &slot.id == id));
        }
        let explicit = pending.iter().chain(commands).filter_map(|(id, command)| {
            let slot = tick.agents.iter().find(|slot| &slot.id == id)?;
            Some((slot, command, None))
        });
        let controller = tick
            .controller_commands
            .iter()
            .map(|(slot, command, token)| (&tick.agents[*slot], command, Some(*token)));
        for (slot, command, token) in controller.chain(explicit) {
            let state = states.entry(slot.id.clone()).or_default();
            next.apply_command(
                tick,
                slot,
                staged,
                state,
                QueuedNavCommand {
                    command: *command,
                    token,
                },
                &object_enabled,
            );
        }
        // After an area or obstacle change, the agents queued find their
        // route again, a few each tick. An Unreachable one is queued only
        // when an obstacle opened ground.
        for _ in 0..REPLAN_PER_TICK {
            let Some(id) = next.replan.pop_front() else {
                break;
            };
            let Some(slot) = tick.agents.iter().find(|slot| slot.id == id) else {
                continue;
            };
            let Some(state) = states.get_mut(&id) else {
                continue;
            };
            let Some(goal) = state
                .destination
                .filter(|_| matches!(state.status, NavStatus::Moving | NavStatus::Unreachable))
            else {
                continue;
            };
            let request = QueuedNavCommand {
                command: NavCommand::Destination(goal),
                token: state.controller_request,
            };
            #[cfg(test)]
            REPLANNED.with(|replanned| replanned.borrow_mut().push(id.clone()));
            next.apply_command(tick, slot, staged, state, request, &object_enabled);
        }
        // Every agent that others keep clear of: where it is, its radius and
        // whether it is on a path this tick (a moving neighbour shares a
        // push). Kept up to date as agents move within the tick.
        let mut field: Vec<(usize, [f64; 3], f64, bool)> = tick
            .agents
            .iter()
            .filter_map(|slot| {
                if !slot.agent.avoidance || !slot.enabled || !object_enabled(slot.owner) {
                    return None;
                }
                let state = states.get(&slot.id);
                if state.is_some_and(NavAgentState::is_crossing) {
                    return None;
                }
                Some((
                    slot.owner,
                    tick.position(staged, slot.owner),
                    f64::from(slot.agent.radius),
                    state.is_some_and(|state| state.status == NavStatus::Moving),
                ))
            })
            .collect();
        for slot in tick.agents {
            let Some(state) = states.get_mut(&slot.id) else {
                continue;
            };
            if state.status != NavStatus::Moving || !slot.enabled || !object_enabled(slot.owner) {
                continue;
            }
            if let Some(queued) = state
                .linked
                .as_mut()
                .filter(|route| !route.is_crossing())
                .and_then(|route| route.queued.take())
            {
                next.apply_command(tick, slot, staged, state, queued, &object_enabled);
            }
            if state.status != NavStatus::Moving
                || (tick.dt == 0.0 && state.controller_request.is_some())
            {
                continue;
            }
            let from = tick.position(staged, slot.owner);
            let speed = f64::from(state.speed.unwrap_or(slot.agent.speed));
            let stopping = f64::from(slot.agent.stopping_distance);
            let before = state.remaining(from);
            let Some(LinkedMove {
                position: mut at,
                mut heading,
                crossing,
            }) = state.motion(from, speed, stopping, tick.dt)
            else {
                continue;
            };
            let key = GridKey::new(&slot.agent);
            let grid = next.grid(key);
            // The ground the agent stood on at the start of the tick.
            let underfoot = from[1] - state.lift;
            // On ground with lower spans, an agent a headroom or more above
            // or below is on another floor.
            let layered = grid.is_some_and(|grid| grid.layered());
            if slot.agent.avoidance && !crossing {
                // The others near enough to matter this tick.
                let near = speed * tick.dt * 2.0 + 1e-3;
                let own = f64::from(slot.agent.radius);
                let others: Vec<([f64; 3], f64, bool)> = field
                    .iter()
                    .filter(|(owner, theirs, radius, _)| {
                        *owner != slot.owner
                            && (from[0] - theirs[0]).hypot(from[2] - theirs[2])
                                < own + radius + near
                            && !(layered && (from[1] - theirs[1]).abs() > HEADROOM)
                    })
                    .map(|&(_, theirs, radius, shares)| (theirs, own + radius, shares))
                    .collect();
                // How deep a point is inside the nearest other agent.
                let depth = |point: [f64; 3]| {
                    others
                        .iter()
                        .map(|(theirs, clear, _)| {
                            clear - (point[0] - theirs[0]).hypot(point[2] - theirs[2])
                        })
                        .fold(0.0, f64::max)
                };
                // The point pushed out of every overlap, on standable ground.
                let cleared = |point: [f64; 3]| {
                    let mut push = [0.0, 0.0];
                    for (theirs, clear, shares) in &others {
                        let (dx, dz) = (point[0] - theirs[0], point[2] - theirs[2]);
                        let distance = dx.hypot(dz);
                        if distance >= *clear {
                            continue;
                        }
                        // Exactly on top of each other: part to the side.
                        let away = if distance > 1e-6 {
                            [dx / distance, dz / distance]
                        } else {
                            [-heading[1], heading[0]]
                        };
                        let (sin, cos) = PASS_LEAN.sin_cos();
                        let lean = [away[0] * cos - away[1] * sin, away[0] * sin + away[1] * cos];
                        let share = if *shares { 0.5 } else { 1.0 };
                        push[0] += lean[0] * (clear - distance) * share;
                        push[1] += lean[1] * (clear - distance) * share;
                    }
                    let length = push[0].hypot(push[1]);
                    if length <= 1e-9 {
                        return Some(point);
                    }
                    let limit = (speed * tick.dt).min(length) / length;
                    let pushed = [
                        point[0] + push[0] * limit,
                        point[1],
                        point[2] + push[1] * limit,
                    ];
                    grid.is_none_or(|grid| grid.follow(pushed[0], pushed[2], underfoot).is_some())
                        .then_some(pushed)
                };
                // Step forward and out of any overlap; but never end deeper
                // inside another agent than the tick began. When forward is
                // taken, only step apart, or wait.
                let held = depth(from);
                let no_deeper = |point: &[f64; 3]| depth(*point) <= held.max(0.02);
                // A step along the edge of whoever blocks the way: toward the
                // side the agent is already heading for, or to its own right
                // when they meet squarely, so two agents pick opposite sides.
                let sidestep = || {
                    let (theirs, clear, _) = others.iter().max_by(|a, b| {
                        let depth = |other: &([f64; 3], f64, bool)| {
                            other.1 - (at[0] - other.0[0]).hypot(at[2] - other.0[2])
                        };
                        depth(a).total_cmp(&depth(b))
                    })?;
                    let (ax, az) = (from[0] - theirs[0], from[2] - theirs[2]);
                    let distance = ax.hypot(az);
                    if distance <= 1e-6 {
                        return None;
                    }
                    let right = [az / distance, -ax / distance];
                    let along = right[0] * heading[0] + right[1] * heading[1];
                    let side = if along < -0.2 { -1.0 } else { 1.0 };
                    let step = speed * tick.dt;
                    let moved = [
                        from[0] + right[0] * side * step,
                        from[2] + right[1] * side * step,
                    ];
                    // Back onto the other's edge, so the step goes round it.
                    let (rx, rz) = (moved[0] - theirs[0], moved[1] - theirs[2]);
                    let reach = rx.hypot(rz).max(1e-6);
                    let keep = clear.max(distance) / reach;
                    let point = [theirs[0] + rx * keep, from[1], theirs[2] + rz * keep];
                    grid.is_none_or(|grid| grid.follow(point[0], point[2], underfoot).is_some())
                        .then_some(point)
                };
                at = cleared(at)
                    .filter(no_deeper)
                    .or_else(|| sidestep().filter(no_deeper))
                    .or_else(|| cleared(from).filter(no_deeper))
                    .unwrap_or(from);
                let (mx, mz) = (at[0] - from[0], at[2] - from[2]);
                let moved = mx.hypot(mz);
                if moved > 1e-6 {
                    heading = [mx / moved, mz / moved];
                }
                // A spot that stays taken ends the walk near its destination.
                if state.status == NavStatus::Moving {
                    let progress = before - state.remaining(at);
                    let intended = (speed * tick.dt).min((before - stopping).max(0.0));
                    if progress < intended * 0.2 {
                        state.stalled += tick.dt;
                    } else {
                        state.stalled = 0.0;
                    }
                    if state.stalled >= STALL_SECONDS
                        && state.remaining(at) <= CROWD_REACH
                        && !state.linked.as_ref().is_some_and(|route| route.has_links())
                    {
                        state.status = NavStatus::Arrived;
                        state.clear_route();
                    }
                }
            }
            if state.status != NavStatus::Moving {
                state.stalled = 0.0;
            }
            if !crossing {
                if let Some(ground) = grid.and_then(|grid| grid.follow(at[0], at[2], underfoot)) {
                    at[1] = ground + state.lift;
                }
            }
            let mut pose = tick.local(staged, slot.owner).clone();
            match tick.parent_matrix(staged, slot.owner) {
                Some(parent) => {
                    let local = parent.inverse().transform_point3(DVec3::from_array(at));
                    pose.translation = local.as_vec3().to_array();
                }
                None => {
                    pose.translation = at.map(|value| value as f32);
                    pose.rotation[1] = turned(
                        f64::from(pose.rotation[1]),
                        heading[0].atan2(heading[1]),
                        TURN_RATE * tick.dt,
                    ) as f32;
                }
            }
            if pose.validate().is_ok() {
                staged.get_or_insert_with(|| tick.committed.to_vec())[slot.owner] = pose;
                if state.is_crossing() {
                    field.retain(|entry| entry.0 != slot.owner);
                } else if let Some(entry) = field.iter_mut().find(|entry| entry.0 == slot.owner) {
                    entry.1 = at;
                }
                if crossing && !state.is_crossing() {
                    if let Some(queued) =
                        state.linked.as_mut().and_then(|route| route.queued.take())
                    {
                        next.apply_command(tick, slot, staged, state, queued, &object_enabled);
                    }
                }
            }
        }
        next.moving = states
            .values()
            .filter(|state| state.status == NavStatus::Moving)
            .count();
        next.states = Arc::new(states);
        Some(next)
    }
}

/// `from` turned toward `to` (radians) by at most `limit`, the short way,
/// kept within half a turn of zero.
fn turned(from: f64, to: f64, limit: f64) -> f64 {
    let delta = (to - from + PI).rem_euclid(TAU) - PI;
    (from + delta.clamp(-limit, limit) + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 20 by 20 floor at height 0 with a wall across X from -6 to 6 at Z 0,
    /// one unit thick and three high, and a sealed box around (7, 7).
    fn level(x: f64, top: f64, z: f64) -> Option<(f64, f64)> {
        if !(-10.0..=10.0).contains(&x) || !(-10.0..=10.0).contains(&z) {
            return None;
        }
        let wall = (-6.0..=6.0).contains(&x) && (-0.5..=0.5).contains(&z);
        let ring = (5.0..=9.0).contains(&x)
            && (5.0..=9.0).contains(&z)
            && !((5.5..=8.5).contains(&x) && (5.5..=8.5).contains(&z));
        let surface = if wall || ring { 3.0 } else { 0.0 };
        (top >= surface).then_some((surface, 1.0))
    }

    fn grid() -> NavGrid {
        NavGrid::bake(
            GridKey::new(&NavAgent::default()),
            0.4,
            45.0,
            ([-10.0, 0.0, -10.0], [10.0, 3.0, 10.0]),
            &level,
        )
    }

    fn length(from: [f64; 3], path: &[[f64; 3]]) -> f64 {
        let mut at = from;
        let mut total = 0.0;
        for point in path {
            total += (point[0] - at[0]).hypot(point[2] - at[2]);
            at = *point;
        }
        total
    }

    #[test]
    fn the_outline_follows_the_edge_of_where_an_agent_can_stand() {
        let grid = grid();
        let mut edges = Vec::new();
        assert!(!grid.outline(&mut edges, usize::MAX));
        assert!(edges.len() > 100, "{}", edges.len());
        let mut ends = std::collections::HashMap::<[i64; 3], usize>::new();
        for [from, to] in &edges {
            // One cell long, level, along X or Z.
            let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
            assert!(dy.abs() < 1e-9, "{from:?} {to:?}");
            assert!(
                ((dx - grid.cell).abs() < 1e-9 && dz.abs() < 1e-9)
                    || ((dz - grid.cell).abs() < 1e-9 && dx.abs() < 1e-9),
                "{from:?} {to:?}"
            );
            // On the floor or on top of the wall and the room's walls.
            assert!(
                (from[1] - 0.03).abs() < 1e-6 || (from[1] - 3.03).abs() < 1e-6,
                "{from:?}"
            );
            // One side of it can be stood on and the other cannot.
            let middle = [(from[0] + to[0]) * 0.5, (from[2] + to[2]) * 0.5];
            let step = grid.cell * 0.5;
            let sides = if dz.abs() < 1e-9 {
                [[middle[0], middle[1] - step], [middle[0], middle[1] + step]]
            } else {
                [[middle[0] - step, middle[1]], [middle[0] + step, middle[1]]]
            };
            let standing = sides.map(|[x, z]| grid.ground(x, z).is_some());
            assert_ne!(standing[0], standing[1], "{from:?} {to:?}");
            for end in [from, to] {
                let key = end.map(|value| (value * 1000.0).round() as i64);
                *ends.entry(key).or_default() += 1;
            }
        }
        // Every loop closes: each corner joins an even number of segments.
        assert!(ends.values().all(|count| count % 2 == 0));
        // The floor's outline keeps the agent's radius inside the floor's edge.
        let reach = edges
            .iter()
            .filter(|[from, _]| from[1] < 1.0)
            .flat_map(|[from, to]| [from[0].abs(), from[2].abs(), to[0].abs(), to[2].abs()])
            .fold(0.0, f64::max);
        assert!((9.3..9.8).contains(&reach), "{reach}");
        // A small limit cuts it short and says so.
        let mut few = Vec::new();
        assert!(grid.outline(&mut few, 10));
        assert_eq!(few.len(), 10);
    }

    #[test]
    fn a_bake_stops_at_the_next_row_once_cancelled() {
        let cancel = AtomicBool::new(false);
        let rows = std::cell::Cell::new(0);
        let ground = |x: f64, top: f64, z: f64| {
            // Cancel while the first row is sampled.
            rows.set(rows.get() + 1);
            cancel.store(true, Relaxed);
            level(x, top, z)
        };
        let key = GridKey::new(&NavAgent::default());
        let bounds = ([-5.0, 0.0, -5.0], [5.0, 0.0, 5.0]);
        let grid = NavGrid::bake_until(key, 0.3, 45.0, bounds, &ground, None, Some(&cancel));
        assert!(grid.is_none());
        assert_eq!(rows.get(), 50, "one row of a 50 by 50 grid was sampled");
    }

    #[test]
    fn bake_keeps_the_agent_radius_away_from_walls_and_edges() {
        let grid = grid();
        assert_eq!(grid.ground(0.0, -5.0), Some(0.0));
        assert_eq!(grid.ground(0.0, 0.0), Some(3.0), "the top of the wall");
        assert_eq!(grid.ground(0.0, 0.45), None, "the wall's edge");
        assert_eq!(grid.ground(0.0, 0.85), None, "closer than the radius");
        assert_eq!(grid.ground(0.0, 1.1), Some(0.0));
        assert_eq!(grid.ground(9.7, 3.0), None, "the floor's edge");
        assert_eq!(grid.ground(9.3, 3.0), Some(0.0));
        // The corner of the wall at (6, 0.5) is rounded by the radius.
        assert_eq!(grid.ground(6.3, 0.7), None);
        assert_eq!(grid.ground(6.5, 0.9), Some(0.0));
        assert_eq!(grid.ground(40.0, 0.0), None);
    }

    #[test]
    fn path_goes_around_a_wall_and_straight_across_open_ground() {
        let grid = grid();
        let start = [0.0, 0.0, -5.0];
        let straight = grid.path(start, [4.0, 0.0, -5.0]).unwrap();
        assert_eq!(straight.len(), 1, "{straight:?}");
        assert!((length(start, &straight) - 4.0).abs() < 0.01);

        let goal = [0.0, 0.0, 5.0];
        let around = grid.path(start, goal).unwrap();
        assert_eq!(around.last(), Some(&goal));
        let total = length(start, &around);
        // Around either end of a 12-unit wall: well over the 10 units straight
        // through it, and no more than a tidy detour.
        assert!((16.0..20.0).contains(&total), "{total} via {around:?}");
        // Every sampled point of the route keeps clear of the wall.
        let mut at = start;
        for point in &around {
            for step in 0..=40 {
                let t = f64::from(step) / 40.0;
                let (x, z) = (
                    at[0] + (point[0] - at[0]) * t,
                    at[2] + (point[2] - at[2]) * t,
                );
                assert!(
                    !((-6.3..=6.3).contains(&x) && (-0.8..=0.8).contains(&z)),
                    "({x}, {z}) cuts the wall on {around:?}"
                );
            }
            at = *point;
        }
    }

    #[test]
    fn sealed_or_distant_goals_have_no_path() {
        let grid = grid();
        let start = [0.0, 0.0, -5.0];
        assert!(
            grid.path(start, [7.0, 0.0, 7.0]).is_none(),
            "inside the box"
        );
        assert!(
            grid.path(start, [40.0, 0.0, 0.0]).is_none(),
            "off the floor"
        );
        // A point inside the wall takes the nearest floor on the agent's side,
        // not the top of the wall.
        let snapped = grid.path(start, [0.0, 0.0, -0.4]).unwrap();
        let end = snapped.last().unwrap();
        assert!(end[2] < -0.9 && end[1] == 0.0, "{end:?}");
        // The top of the wall is ground, but nothing joins it to the floor.
        assert!(grid.path([0.0, 3.0, 0.0], [0.0, 0.0, 5.0]).is_none());
    }

    #[test]
    fn turning_takes_the_short_way_and_stays_within_half_a_turn() {
        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
        assert!(close(turned(0.0, 1.0, 0.25), 0.25));
        assert!(close(turned(0.0, 1.0, 2.0), 1.0));
        // From just short of half a turn to just past it: across, not back round.
        assert!(close(turned(3.0, -3.0, 0.1), 3.1));
        assert!(close(turned(3.1, -3.0, 0.1), 3.2 - TAU));
        assert!(close(turned(-3.1, 3.0, 1.0), 3.0));
    }

    #[test]
    fn an_agent_advances_at_its_speed_and_stops_at_its_stopping_distance() {
        let mut agent = NavAgentState {
            controller_request: None,
            status: NavStatus::Moving,
            destination: Some([4.0, 0.0, 3.0]),
            path: vec![[4.0, 0.0, 0.0], [4.0, 0.0, 3.0]],
            linked: None,
            speed: None,
            lift: 0.5,
            stalled: 0.0,
        };
        let start = [0.0, 0.5, 0.0];
        assert_eq!(agent.remaining(start), 7.0);
        let (at, heading) = agent.advance(start, 2.0, 0.5, 1.0).unwrap();
        assert_eq!((at, heading), ([2.0, 0.5, 0.0], [1.0, 0.0]));
        // Three more units: two to the corner, one up the next leg.
        let (at, heading) = agent.advance(at, 3.0, 0.5, 1.0).unwrap();
        assert_eq!((at, heading), ([4.0, 0.5, 1.0], [0.0, 1.0]));
        assert_eq!(agent.status, NavStatus::Moving);
        // Two units remain; the agent stops half a unit short.
        let (at, _) = agent.advance(at, 10.0, 0.5, 1.0).unwrap();
        assert_eq!(at, [4.0, 0.5, 2.5]);
        assert_eq!(agent.status, NavStatus::Arrived);
        assert!(agent.path.is_empty());
        assert!(agent.advance(at, 10.0, 0.5, 1.0).is_none());
    }
}
