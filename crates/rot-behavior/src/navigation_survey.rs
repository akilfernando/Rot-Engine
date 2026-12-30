//! What the level's fixed colliders put over each cell, before any agent
//! size, and the grid of each size made from it.
//!
//! The height a collider has over a cell depends on that collider and the
//! cell alone, and where several meet the highest wins, then the flattest.
//! So a cell no change reaches keeps what it had, and an update that reads
//! again only the cells a change reaches equals a whole bake.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rapier3d_f64::geometry::{Ray, SharedShape};
use rapier3d_f64::math::{Pose, Vector};
use rapier3d_f64::parry::shape::TypedShape;

use super::spans::{self, HEADROOM, NONE};
use super::{Arc, GridKey, NavGrid, CELL, MAX_CELLS, STEP};

/// Slack on which cells a collider's bounds cover, in cells: its shape
/// decides at the edge, not the rounding of its bounds.
const EDGE: f64 = 1e-6;

/// World bounds on X and Z: `[[min x, min z], [max x, max z]]`.
pub(super) type Rect = [[f64; 2]; 2];

/// One fixed, solid collider as navigation reads it.
#[derive(Clone)]
pub(crate) struct NavSolid {
    shape: SharedShape,
    pose: Pose,
    low: [f64; 3],
    high: [f64; 3],
}

impl NavSolid {
    /// `None` for a shape without finite bounds.
    pub(crate) fn new(shape: SharedShape, pose: Pose) -> Option<Self> {
        let bounds = shape.compute_aabb(&pose);
        let (low, high) = (
            [bounds.mins.x, bounds.mins.y, bounds.mins.z],
            [bounds.maxs.x, bounds.maxs.y, bounds.maxs.z],
        );
        low.iter()
            .chain(&high)
            .all(|value| value.is_finite())
            .then_some(Self {
                shape,
                pose,
                low,
                high,
            })
    }

    fn rect(&self) -> Rect {
        [[self.low[0], self.low[2]], [self.high[0], self.high[2]]]
    }

    /// The top of this solid on the vertical line through a point and the
    /// Y of its normal there. Measured from its own bounds, so nothing else
    /// in the level changes the result by a rounding.
    fn surface(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        let from = self.high[1] + 1.0;
        let ray = Ray::new(Vector::new(x, from, z), Vector::new(0.0, -1.0, 0.0));
        let reach = from - self.low[1] + 1.0;
        let hit = self
            .shape
            .cast_ray_and_get_normal(&self.pose, &ray, reach, true)?;
        Some((from - hit.time_of_impact, hit.normal.y))
    }

    /// Where the same line enters the solid from below.
    fn underside(&self, x: f64, surface: f64, z: f64) -> f64 {
        let from = self.low[1] - 1.0;
        let ray = Ray::new(Vector::new(x, from, z), Vector::new(0.0, 1.0, 0.0));
        self.shape
            .cast_ray(&self.pose, &ray, surface - from, true)
            .map_or(surface, |distance| (from + distance).min(surface))
    }

    fn place(&self) -> [u64; 6] {
        let [a, b, c] = self.low.map(f64::to_bits);
        let [d, e, f] = self.high.map(f64::to_bits);
        [a, b, c, d, e, f]
    }

    fn same(&self, other: &Self) -> bool {
        self.pose == other.pose
            && self.place() == other.place()
            && same_shape(&self.shape, &other.shape)
    }
}

/// Whether two shapes are the same solid. Physics cooks shapes again when
/// it is rebuilt, so equal ones are often not the same allocation. A kind
/// not listed counts as changed.
fn same_shape(a: &SharedShape, b: &SharedShape) -> bool {
    if Arc::ptr_eq(&a.0, &b.0) {
        return true;
    }
    match (a.as_typed_shape(), b.as_typed_shape()) {
        (TypedShape::Ball(a), TypedShape::Ball(b)) => a.radius == b.radius,
        (TypedShape::Cuboid(a), TypedShape::Cuboid(b)) => a.half_extents == b.half_extents,
        (TypedShape::Capsule(a), TypedShape::Capsule(b)) => {
            a.radius == b.radius && a.segment.a == b.segment.a && a.segment.b == b.segment.b
        }
        (TypedShape::TriMesh(a), TypedShape::TriMesh(b)) => {
            a.indices() == b.indices() && a.vertices() == b.vertices()
        }
        (TypedShape::ConvexPolyhedron(a), TypedShape::ConvexPolyhedron(b)) => {
            a.points() == b.points()
        }
        (TypedShape::Compound(a), TypedShape::Compound(b)) => {
            a.shapes().len() == b.shapes().len()
                && a.shapes()
                    .iter()
                    .zip(b.shapes())
                    .all(|(a, b)| a.0 == b.0 && same_shape(&a.1, &b.1))
        }
        _ => false,
    }
}

/// The bounds of every solid in one list and not in the other: where the
/// ground may differ. A solid that moved gives where it was and where it is.
pub(super) fn differences(old: &[NavSolid], new: &[NavSolid]) -> Vec<Rect> {
    if old.len() == new.len() && old.iter().zip(new).all(|(a, b)| a.same(b)) {
        return Vec::new();
    }
    let mut unmatched: HashMap<[u64; 6], Vec<&NavSolid>> = HashMap::with_capacity(old.len());
    for solid in old {
        unmatched.entry(solid.place()).or_default().push(solid);
    }
    let mut rects = Vec::new();
    for solid in new {
        let found = unmatched.get_mut(&solid.place()).and_then(|held| {
            let at = held.iter().position(|old| old.same(solid))?;
            Some(held.swap_remove(at))
        });
        if found.is_none() {
            rects.push(solid.rect());
        }
    }
    // In the old list's order, not the map's.
    rects.extend(
        old.iter()
            .filter(|solid| {
                unmatched
                    .get(&solid.place())
                    .is_some_and(|held| held.iter().any(|old| std::ptr::eq(*old, *solid)))
            })
            .map(NavSolid::rect),
    );
    rects
}

/// Where the cells of a grid lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) min: [f64; 2],
    pub(super) cell: f64,
    pub(super) width: usize,
    pub(super) depth: usize,
}

/// First and last column, first and last row.
type Cells = [usize; 4];

impl Frame {
    pub(super) fn over([low, high]: Rect) -> Self {
        let extent = [(high[0] - low[0]).max(CELL), (high[1] - low[1]).max(CELL)];
        let cell = CELL.max(extent[0].max(extent[1]) / MAX_CELLS as f64);
        let count = |extent: f64| ((extent / cell).ceil() as usize).clamp(1, MAX_CELLS);
        Self {
            min: low,
            cell,
            width: count(extent[0]),
            depth: count(extent[1]),
        }
    }

    pub(super) fn cells(&self) -> usize {
        self.width * self.depth
    }

    pub(super) fn center(&self, x: usize, z: usize) -> [f64; 2] {
        [
            self.min[0] + (x as f64 + 0.5) * self.cell,
            self.min[1] + (z as f64 + 0.5) * self.cell,
        ]
    }

    /// The cells whose centres lie in `rect`, `grow` cells wider on each
    /// side. `None` when there are none.
    fn covered(&self, [low, high]: Rect, grow: usize) -> Option<Cells> {
        let range = |low: f64, high: f64, origin: f64, count: usize| {
            let grow = grow as f64 + EDGE;
            let first = ((low - origin) / self.cell - 0.5 - grow).ceil().max(0.0);
            let last = ((high - origin) / self.cell - 0.5 + grow)
                .floor()
                .min(count as f64 - 1.0);
            (first <= last).then_some((first as usize, last as usize))
        };
        let (x0, x1) = range(low[0], high[0], self.min[0], self.width)?;
        let (z0, z1) = range(low[1], high[1], self.min[1], self.depth)?;
        Some([x0, x1, z0, z1])
    }

    /// Which cells lie in any of `rects`, grown by `grow` cells.
    fn mask(&self, rects: &[Rect], grow: usize) -> Vec<bool> {
        let mut mask = vec![false; self.cells()];
        for &rect in rects {
            if let Some([x0, x1, z0, z1]) = self.covered(rect, grow) {
                for z in z0..=z1 {
                    mask[z * self.width + x0..=z * self.width + x1].fill(true);
                }
            }
        }
        mask
    }
}

/// The surfaces over each cell. Nodes are numbered as in a [`NavGrid`]: each
/// cell's top surface, then the lower ones by cell, highest first.
#[derive(Debug)]
pub(crate) struct Survey {
    pub(super) frame: Frame,
    /// Height of each node; NaN where a cell has no surface.
    raw: Vec<f32>,
    /// The Y of each node's normal.
    normals: Vec<f64>,
    /// See [`NavGrid::below`] and [`NavGrid::columns`], which share these.
    below: Arc<[u32]>,
    columns: Arc<[u32]>,
}

/// A lower surface: its cell, height and the Y of its normal.
pub(super) type Lower = (u32, f32, f64);

/// What one agent size asks of the ground.
struct Size {
    /// The Y of the normal below which ground is too steep to stand on.
    flat: f64,
    slope: f64,
    /// How far from a cell its ground must be level, in cells.
    span: usize,
    /// Offsets of those cells and their distances.
    disc: Vec<(i64, i64, f64)>,
}

impl Size {
    fn new(key: GridKey, cell: f64) -> Self {
        let radius = f64::from(f32::from_bits(key.radius));
        let slope = f64::from(f32::from_bits(key.slope)).to_radians();
        let reach = radius + cell * 0.5;
        let span = (reach / cell).floor() as i64;
        Self {
            flat: slope.cos() - 1e-6,
            slope: slope.tan(),
            span: span as usize,
            disc: (-span..=span)
                .flat_map(|dz| (-span..=span).map(move |dx| (dx, dz)))
                .filter(|&offset| offset != (0, 0))
                .map(|(dx, dz)| (dx, dz, (dx as f64).hypot(dz as f64) * cell))
                .filter(|&(_, _, distance)| distance <= reach)
                .collect(),
        }
    }
}

impl Survey {
    /// Every cell over `solids`. `None` when there are no solids, or when
    /// `cancel` is set before the end.
    pub(super) fn of(solids: &[NavSolid], cancel: Option<&AtomicBool>) -> Option<Self> {
        let frame = frame_of(solids)?;
        let mut raw = vec![f32::NAN; frame.cells()];
        let mut normals = vec![0.0; frame.cells()];
        let lowers = read_cells(&frame, solids, None, (&mut raw, &mut normals), cancel)?;
        Some(Self::new(frame, raw, normals, &lowers))
    }

    /// A survey from the top surface of each cell and the lower ones, in
    /// cell order.
    pub(super) fn new(
        frame: Frame,
        mut raw: Vec<f32>,
        mut normals: Vec<f64>,
        lowers: &[Lower],
    ) -> Self {
        let cells = frame.cells();
        let (mut below, mut columns) = (Vec::new(), Vec::with_capacity(lowers.len()));
        if !lowers.is_empty() {
            // Chain each column's lower spans under its top span, in order.
            below = vec![NONE; cells + lowers.len()];
            let mut above: Option<(u32, usize)> = None;
            for (offset, &(cell, height, normal)) in lowers.iter().enumerate() {
                let node = cells + offset;
                match above {
                    Some((held, upper)) if held == cell => below[upper] = node as u32,
                    _ => below[cell as usize] = node as u32,
                }
                above = Some((cell, node));
                raw.push(height);
                normals.push(normal);
                columns.push(cell);
            }
        }
        Self {
            frame,
            raw,
            normals,
            below: below.into(),
            columns: columns.into(),
        }
    }

    /// The survey of `solids`, reading again only the cells `changes`
    /// cover. The same as [`Self::of`] when `changes` holds every
    /// [`differences`] from the solids this one was read from.
    fn updated(
        &self,
        solids: &[NavSolid],
        changes: &[Rect],
        cancel: Option<&AtomicBool>,
    ) -> Option<Self> {
        let frame = frame_of(solids)?;
        if frame != self.frame {
            return Self::of(solids, cancel);
        }
        let cells = frame.cells();
        let wanted = frame.mask(changes, 0);
        let mut raw = self.raw[..cells].to_vec();
        let mut normals = self.normals[..cells].to_vec();
        let read = read_cells(
            &frame,
            solids,
            Some(&wanted),
            (&mut raw, &mut normals),
            cancel,
        )?;
        // Both lists are in cell order and share no cell.
        let mut lowers = Vec::with_capacity(self.columns.len() + read.len());
        let mut read = read.into_iter().peekable();
        for (offset, &cell) in self.columns.iter().enumerate() {
            if wanted[cell as usize] {
                continue;
            }
            while let Some(lower) = read.next_if(|lower| lower.0 < cell) {
                lowers.push(lower);
            }
            let node = cells + offset;
            lowers.push((cell, self.raw[node], self.normals[node]));
        }
        lowers.extend(read);
        Some(Self::new(frame, raw, normals, &lowers))
    }

    /// The ground an agent of this size can stand on, before areas and
    /// without numbering its regions.
    fn ground(&self, key: GridKey) -> NavGrid {
        let size = Size::new(key, self.frame.cell);
        let mut heights = vec![f32::NAN; self.raw.len()];
        self.stand(&size, None, &mut heights);
        self.grid_with(key, &size, heights)
    }

    fn grid_with(&self, key: GridKey, size: &Size, heights: Vec<f32>) -> NavGrid {
        let Frame {
            min,
            cell,
            width,
            depth,
        } = self.frame;
        NavGrid {
            key,
            min,
            cell,
            width,
            depth,
            heights: heights.into(),
            below: Arc::clone(&self.below),
            columns: Arc::clone(&self.columns),
            climb: (STEP / cell).max(size.slope),
            regions: Arc::default(),
            links: None,
            base: None,
            costs: None,
            cost_floor: 1.0,
        }
    }

    /// The grid of this size, with `areas` applied and no links bound.
    pub(super) fn grid(&self, key: GridKey, areas: &[super::AreaBox]) -> NavGrid {
        let mut grid = self.ground(key);
        if areas.is_empty() {
            grid.label_regions();
        } else {
            grid.apply_areas(areas);
        }
        grid
    }

    /// Fill in the height of every node in the `wanted` cells that has
    /// level ground all around it out to the agent's radius, NaN for the
    /// rest. Walls, ledges and the edge of the ground are all a height
    /// change.
    fn stand(&self, size: &Size, wanted: Option<&[bool]>, heights: &mut [f32]) {
        if self.below.is_empty() {
            self.stand_on::<false>(size, wanted, heights);
        } else {
            self.stand_on::<true>(size, wanted, heights);
        }
    }

    fn stand_on<const LAYERED: bool>(
        &self,
        size: &Size,
        wanted: Option<&[bool]>,
        heights: &mut [f32],
    ) {
        let Frame { width, depth, .. } = self.frame;
        let cells = self.frame.cells();
        for (node, stands) in heights.iter_mut().enumerate() {
            let index = if LAYERED && node >= cells {
                self.columns[node - cells] as usize
            } else {
                node
            };
            if wanted.is_some_and(|wanted| !wanted[index]) {
                continue;
            }
            let here = self.raw[node];
            if here.is_nan() || self.normals[node] < size.flat {
                *stands = f32::NAN;
                continue;
            }
            let (x, z) = ((index % width) as i64, (index / width) as i64);
            let clear = size.disc.iter().all(|&(dx, dz, distance)| {
                let (nx, nz) = (x + dx, z + dz);
                if nx < 0 || nz < 0 || nx as usize >= width || nz as usize >= depth {
                    return false;
                }
                let beside = nz as usize * width + nx as usize;
                let there = if LAYERED {
                    spans::raw_match(&self.raw, &self.below, beside, here)
                } else {
                    self.raw[beside]
                };
                f64::from((there - here).abs()) <= STEP.max(size.slope * distance) + 1e-4
            });
            *stands = if clear { here } else { f32::NAN };
        }
    }
}

fn frame_of(solids: &[NavSolid]) -> Option<Frame> {
    let bounds = solids.iter().map(NavSolid::rect).reduce(|all, next| {
        [
            std::array::from_fn(|axis| all[0][axis].min(next[0][axis])),
            std::array::from_fn(|axis| all[1][axis].max(next[1][axis])),
        ]
    })?;
    Some(Frame::over(bounds))
}

/// Read the top surface of each `wanted` cell into `raw` and `normals`, and
/// return the lower ones in cell order. `cancel` is looked at once a row.
fn read_cells(
    frame: &Frame,
    solids: &[NavSolid],
    wanted: Option<&[bool]>,
    (raw, normals): (&mut [f32], &mut [f64]),
    cancel: Option<&AtomicBool>,
) -> Option<Vec<Lower>> {
    struct Hit<'a> {
        x: usize,
        y: f64,
        normal: f64,
        solid: &'a NavSolid,
    }
    let reaches: Vec<(Cells, &NavSolid)> = solids
        .iter()
        .filter_map(|solid| Some((frame.covered(solid.rect(), 0)?, solid)))
        .collect();
    let mut lowers = Vec::new();
    let mut hits: Vec<Hit<'_>> = Vec::new();
    let mut column = Vec::new();
    for z in 0..frame.depth {
        if cancel.is_some_and(|cancel| cancel.load(Relaxed)) {
            return None;
        }
        let row = z * frame.width;
        let wanted = wanted.map(|wanted| &wanted[row..row + frame.width]);
        if let Some(wanted) = wanted {
            if !wanted.contains(&true) {
                continue;
            }
            for x in (0..frame.width).filter(|&x| wanted[x]) {
                raw[row + x] = f32::NAN;
                normals[row + x] = 0.0;
            }
        }
        hits.clear();
        for &([x0, x1, z0, z1], solid) in &reaches {
            if !(z0..=z1).contains(&z) {
                continue;
            }
            for x in x0..=x1 {
                if wanted.is_some_and(|wanted| !wanted[x]) {
                    continue;
                }
                let [px, pz] = frame.center(x, z);
                if let Some((y, normal)) = solid.surface(px, pz) {
                    hits.push(Hit {
                        x,
                        y,
                        normal,
                        solid,
                    });
                }
            }
        }
        hits.sort_by_key(|hit| hit.x);
        for hits in hits.chunk_by(|a, b| a.x == b.x) {
            let (top, normal) = hits
                .iter()
                .map(|hit| (hit.y, hit.normal))
                .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
                .expect("a chunk is never empty");
            let x = hits[0].x;
            raw[row + x] = top as f32;
            normals[row + x] = normal;
            // Nothing within the headroom of the top is ground below it.
            if hits.iter().any(|hit| top - hit.y >= HEADROOM) {
                let [px, pz] = frame.center(x, z);
                column.clear();
                column.extend(
                    hits.iter()
                        .map(|hit| (hit.y, hit.solid.underside(px, hit.y, pz), hit.normal)),
                );
                spans::lower_spans(top, &mut column, |height, normal| {
                    lowers.push(((row + x) as u32, height as f32, normal));
                });
            }
        }
    }
    Some(lowers)
}

impl std::fmt::Debug for NavSolid {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NavSolid")
            .field("low", &self.low)
            .field("high", &self.high)
            .finish_non_exhaustive()
    }
}

/// A grid an update made.
#[derive(Debug)]
pub(super) struct NewGrid {
    /// With the areas the update was given and no links.
    pub(super) grid: Arc<NavGrid>,
    /// Bounds of the changes that gave an agent of this size ground it did
    /// not have, or ground at another height.
    pub(super) opened: Vec<Rect>,
}

/// What an update of the ground gives.
#[derive(Debug)]
pub(super) struct NewGround {
    pub(super) survey: Option<Arc<Survey>>,
    /// One for each grid asked for, in order; `None` where no cell differs.
    pub(super) grids: Vec<Option<NewGrid>>,
}

/// Bring `old`, the grids made from it and their areas up to `solids`.
/// The result equals a whole bake over `solids`. `None` when cancelled.
pub(super) fn update(
    old: Option<&Arc<Survey>>,
    grids: &[Arc<NavGrid>],
    solids: &[NavSolid],
    changes: &[Rect],
    areas: &[super::AreaBox],
    cancel: Option<&AtomicBool>,
) -> Option<NewGround> {
    let stopped = || cancel.is_some_and(|cancel| cancel.load(Relaxed));
    let survey = match old {
        Some(survey) => survey.updated(solids, changes, cancel),
        None => Survey::of(solids, cancel),
    };
    if stopped() {
        return None;
    }
    let Some(survey) = survey else {
        return Some(NewGround {
            survey: None,
            grids: Vec::new(),
        });
    };
    let held = old.filter(|held| held.frame == survey.frame);
    let mut made = Vec::with_capacity(grids.len());
    for grid in grids {
        if stopped() {
            return None;
        }
        made.push(match held {
            Some(held) => survey.regrown(held, grid, changes, areas),
            // Every cell has moved.
            None => Some(NewGrid {
                grid: Arc::new(survey.grid(grid.key, areas)),
                opened: changes.to_vec(),
            }),
        });
    }
    Some(NewGround {
        survey: Some(Arc::new(survey)),
        grids: made,
    })
}

impl Survey {
    /// `grid`, made from `old`, on this survey: `None` when no cell differs.
    fn regrown(
        &self,
        old: &Self,
        grid: &NavGrid,
        changes: &[Rect],
        areas: &[super::AreaBox],
    ) -> Option<NewGrid> {
        let size = Size::new(grid.key, self.frame.cell);
        let cells = self.frame.cells();
        let before: &[f32] = grid.base.as_deref().unwrap_or(&grid.heights);
        let wanted = self.frame.mask(changes, size.span);
        let mut heights = vec![f32::NAN; self.raw.len()];
        heights[..cells].copy_from_slice(&before[..cells]);
        // Outside the changes both surveys hold the same lower spans.
        let mut kept = (0..old.columns.len()).filter(|&at| !wanted[old.columns[at] as usize]);
        for (at, &cell) in self.columns.iter().enumerate() {
            if !wanted[cell as usize] {
                let from = kept.next().expect("the same lower spans on both");
                debug_assert_eq!(old.columns[from], cell);
                heights[cells + at] = before[cells + from];
            }
        }
        self.stand(&size, Some(&wanted), &mut heights);
        let same = self.columns == old.columns
            && heights
                .iter()
                .zip(before)
                .all(|(a, b)| a.to_bits() == b.to_bits());
        if same {
            return None;
        }
        let mut next = self.grid_with(grid.key, &size, heights);
        // Ground in a cell that no span there had before.
        let had = |cell: usize, height: f32| {
            old.nodes(cell)
                .any(|node| before[node].to_bits() == height.to_bits())
        };
        let opened = changes
            .iter()
            .copied()
            .filter(|&rect| {
                self.frame
                    .covered(rect, size.span)
                    .is_some_and(|[x0, x1, z0, z1]| {
                        (z0..=z1).any(|z| {
                            (x0..=x1).any(|x| {
                                let cell = z * self.frame.width + x;
                                self.nodes(cell).any(|node| {
                                    let height = next.heights[node];
                                    !height.is_nan() && !had(cell, height)
                                })
                            })
                        })
                    })
            })
            .collect();
        if areas.is_empty() {
            next.label_regions();
        } else {
            next.apply_areas(areas);
        }
        Some(NewGrid {
            grid: Arc::new(next),
            opened,
        })
    }

    /// Whether every cell has the same surfaces in both.
    pub(super) fn same(&self, other: &Self) -> bool {
        self.frame == other.frame
            && self.below == other.below
            && self.columns == other.columns
            && self.normals == other.normals
            && self
                .raw
                .iter()
                .zip(&other.raw)
                .all(|(a, b)| a.to_bits() == b.to_bits())
    }

    /// The highest surface under a point or up to a step above it, whether
    /// an agent can stand there or not.
    pub(super) fn surface_under(&self, [x, y, z]: [f64; 3]) -> Option<f64> {
        let Frame {
            min,
            cell,
            width,
            depth,
        } = self.frame;
        let (cx, cz) = ((x - min[0]) / cell, (z - min[1]) / cell);
        if cx < 0.0 || cz < 0.0 || cx as usize >= width || cz as usize >= depth {
            return None;
        }
        self.nodes(cz as usize * width + cx as usize)
            .map(|node| f64::from(self.raw[node]))
            .find(|&height| height <= y + STEP)
    }

    /// Every node of a cell, highest first.
    fn nodes(&self, cell: usize) -> impl Iterator<Item = usize> + '_ {
        spans::chain(&self.below, cell)
    }
}

/// How many cells a range holds.
fn count([x0, x1, z0, z1]: Cells) -> usize {
    (x1 - x0 + 1) * (z1 - z0 + 1)
}

/// How much work an update is, in nanoseconds on the machine it was
/// measured on, from the level alone: the same number on every machine.
pub(super) fn cost(
    old: Option<&Arc<Survey>>,
    grids: &[Arc<NavGrid>],
    solids: &[NavSolid],
    changes: &[Rect],
) -> u64 {
    /// One collider read over one cell.
    const READ: usize = 60;
    /// One neighbour looked at to see whether an agent can stand on a cell.
    const LOOK: usize = 2;
    /// One cell of a grid copied, compared and given its region.
    const CELL: usize = 20;
    let Some(frame) = frame_of(solids) else {
        return 0;
    };
    let cells = frame.cells();
    let covered = |rects: &mut dyn Iterator<Item = Rect>, grow: usize| -> usize {
        rects
            .filter_map(|rect| frame.covered(rect, grow))
            .map(count)
            .sum()
    };
    let whole = old.is_none_or(|held| held.frame != frame);
    let mut all = solids.iter().map(NavSolid::rect);
    let mut reads = covered(&mut all, 0);
    if !whole {
        // As many colliders over a changed cell as over any other.
        let changed = covered(&mut changes.iter().copied(), 0).min(cells);
        reads = (reads / cells + 2) * changed;
    }
    let sizes: usize = grids
        .iter()
        .map(|grid| {
            let size = Size::new(grid.key, frame.cell);
            let stood = if whole {
                cells
            } else {
                covered(&mut changes.iter().copied(), size.span).min(cells)
            };
            stood * size.disc.len() * LOOK + cells * CELL
        })
        .sum();
    (reads * READ + sizes) as u64
}

#[cfg(test)]
#[path = "navigation_survey_tests.rs"]
mod tests;
