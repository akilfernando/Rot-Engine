//! Path queries from scripts: `host.nav.path`, `nearest` and `reachable`.
//! `sample` is in `navigation_sample.rs`.
//!
//! A query reads the same baked ground, links and search an agent uses and
//! changes nothing. Each call is bounded, and the calls of one tick share a
//! budget. A query for an agent size with no ground yet bakes it the way an
//! agent's first request does; a tick that commits hands the new grid to
//! the agents' cache, so later ticks and agents of that size reuse it.
use crate::net_share::Work;
use std::cell::{Cell as Counter, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use super::links::{horizontal_distance, Plan};
use super::{Arc, GridKey, Level, NavAgent, NavGrid, NavLinkSlot, NavRuntime, STEP};
use crate::component_runtime::ComponentWorld;

/// Cells one `path` call searches at most before it returns a partial path.
pub(crate) const PATH_LIMIT: usize = 65_536;
/// Work shared by every query of one tick: cells searched, cells scanned by
/// `nearest` and `reachable`, and cells sampled to bake new ground.
pub(crate) const TICK_BUDGET: usize = 262_144;
/// Farthest `nearest` looks, in world units.
pub(crate) const MAX_NEAREST: f64 = 50.0;
/// Distinct agent sizes whose ground queries may bake in one Play.
pub(crate) const MAX_SIZES: usize = 16;

/// Why a query did not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skipped {
    /// Called before the first tick, when there is no ground to read yet.
    NotReady,
    /// The tick's budget is spent.
    Budget,
    /// Ground for more agent sizes than [`MAX_SIZES`] was asked for.
    Sizes,
}

impl Skipped {
    pub(crate) fn reason(self) -> String {
        match self {
            Self::NotReady => "the walkable ground is read from the first tick on; queries in \
                 on_start when Play starts return nil"
                .into(),
            Self::Budget => format!(
                "the queries of this tick used their budget of {TICK_BUDGET} cells; \
                 further queries this tick return nil"
            ),
            Self::Sizes => format!(
                "queries asked for ground for more than {MAX_SIZES} agent sizes; \
                 use the radius of an existing agent"
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathStatus {
    /// The path reaches the goal, or the walkable point within 2 units of
    /// it that an agent would take.
    Complete,
    /// The search stopped at its limit; the path ends at the searched
    /// point estimated nearest the goal.
    Partial,
    /// No path: the start is not on the ground, or nothing joins it to
    /// the goal.
    Unreachable,
}

impl PathStatus {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Unreachable => "unreachable",
        }
    }
}

/// A path as a script receives it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NavPath {
    pub(crate) status: PathStatus,
    /// The start on the ground, then each corner an agent would walk to
    /// and each link's takeoff and landing. Empty when unreachable.
    pub(crate) points: Vec<[f64; 3]>,
    /// Measured across the ground the way `remaining_distance` is.
    pub(crate) length: f64,
}

impl NavPath {
    fn unreachable() -> Self {
        Self {
            status: PathStatus::Unreachable,
            points: Vec::new(),
            length: 0.0,
        }
    }
}

/// The level and the areas on it that ground is made from.
type Made = (Level, Arc<[super::AreaBox]>);

/// Reads both as they stand, for the first ground of a Play.
type ReadLevel = Box<dyn Fn() -> Made>;

/// The queries of one callback pass.
pub(crate) struct NavQueries {
    grids: RefCell<Vec<Arc<NavGrid>>>,
    /// Grids baked by this pass, handed to the agents' cache on commit.
    baked: RefCell<Vec<Arc<NavGrid>>>,
    /// The level the ground is made from.
    level: RefCell<Option<Made>>,
    /// By the kind of work the scripts do, so that none uses up another's.
    work: [Counter<usize>; Work::KINDS],
    kind: Counter<usize>,
    epoch: u64,
    pub(crate) warned: Rc<RefCell<BTreeSet<String>>>,
    /// Scripts' committed changes to Navigation Areas, for the NavArea handle.
    pub(crate) area_states: Arc<super::AreaStates>,
    /// `None` before the first tick.
    read: Option<ReadLevel>,
    /// Whether the ground was the level's as this tick began; `None` until
    /// a script asks.
    up_to_date: Counter<Option<bool>>,
    asks_up_to_date: Box<dyn Fn() -> bool>,
}

impl std::fmt::Debug for NavQueries {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NavQueries")
            .field("work", &self.work)
            .finish_non_exhaustive()
    }
}

impl NavQueries {
    /// Queries that cannot read ground: callbacks before the first tick.
    pub(crate) fn not_ready() -> Rc<Self> {
        Rc::new(Self {
            grids: RefCell::default(),
            baked: RefCell::default(),
            level: RefCell::default(),
            work: Default::default(),
            kind: Counter::new(0),
            epoch: 0,
            warned: Rc::default(),
            area_states: Arc::default(),
            read: None,
            up_to_date: Counter::new(None),
            asks_up_to_date: Box::new(|| true),
        })
    }

    /// Queries over a Play world's ground as it stands at the tick's start.
    pub(crate) fn for_world(world: &ComponentWorld) -> Rc<Self> {
        let enabled = {
            let hierarchy = Arc::clone(&world.hierarchy);
            let overrides = Arc::clone(&world.visual_overrides);
            move |owner: usize| {
                overrides
                    .object_enabled
                    .get(&owner)
                    .copied()
                    .unwrap_or(hierarchy.effectively_enabled[owner])
            }
        };
        let slots = world.nav.area_cache.slots(&world.scene);
        let physics = world.physics.clone();
        let scene = Arc::clone(&world.scene);
        let matrices = Arc::clone(&world.world_matrices);
        let area_states = Arc::clone(&world.nav.area_states);
        let read: ReadLevel = Box::new(move || {
            let level = Level::read(
                physics.as_ref().map(|physics| physics.borrow()).as_deref(),
                NavLinkSlot::collect(&scene, &matrices, &enabled),
            );
            let areas = super::areas::area_boxes(&slots, &area_states, &matrices, &enabled);
            (level, areas.into())
        });
        Rc::new(Self {
            grids: RefCell::new(world.nav.grids.clone()),
            baked: RefCell::default(),
            level: RefCell::new(
                world
                    .nav
                    .level
                    .clone()
                    .map(|level| (level, Arc::clone(&world.nav.areas))),
            ),
            work: Default::default(),
            kind: Counter::new(0),
            epoch: world.nav.epoch,
            warned: Rc::clone(&world.nav.warned),
            area_states: Arc::clone(&world.nav.area_states),
            read: Some(read),
            up_to_date: Counter::new(None),
            asks_up_to_date: {
                let physics = world.physics.clone();
                let on_its_way = world.nav.next_ground.is_some();
                let level = world.nav.level.clone();
                Box::new(move || {
                    let physics = physics.as_ref().map(|physics| physics.borrow());
                    !on_its_way
                        && level
                            .as_ref()
                            .is_none_or(|level| level.matches(physics.as_deref()))
                })
            },
        })
    }

    /// `host.nav.up_to_date`: whether the ground is that of the level as
    /// this tick began. Ground nobody asked for yet has nothing to follow.
    pub(crate) fn up_to_date(&self) -> bool {
        let known = self
            .up_to_date
            .get()
            .unwrap_or_else(|| (self.asks_up_to_date)());
        self.up_to_date.set(Some(known));
        known
    }

    /// Whose share the next queries use.
    pub(crate) fn work_for(&self, work: Work) {
        self.kind.set(work.kind());
    }

    /// Work left in this tick's budget.
    pub(super) fn left(&self) -> Result<usize, Skipped> {
        match TICK_BUDGET.saturating_sub(self.work[self.kind.get()].get()) {
            0 => Err(Skipped::Budget),
            left => Ok(left),
        }
    }

    pub(super) fn charge(&self, cells: usize) {
        let work = &self.work[self.kind.get()];
        work.set(work.get().saturating_add(cells));
    }

    /// The ground for an agent of this size, baking it when no agent or
    /// query has yet. `None` when the scene has no ground at all.
    pub(super) fn grid(&self, agent: &NavAgent) -> Result<Option<Arc<NavGrid>>, Skipped> {
        let key = GridKey::new(agent);
        if let Some(grid) = self.grids.borrow().iter().find(|grid| grid.key == key) {
            return Ok(Some(Arc::clone(grid)));
        }
        let read = self.read.as_ref().ok_or(Skipped::NotReady)?;
        if self.grids.borrow().len() >= MAX_SIZES {
            return Err(Skipped::Sizes);
        }
        let grid = {
            let mut made = self.level.borrow_mut();
            let (level, areas) = made.get_or_insert_with(read);
            level.grid(key, areas)
        };
        let Some(grid) = grid else {
            return Ok(None);
        };
        self.charge(grid.width * grid.depth);
        let grid = Arc::new(grid);
        self.grids.borrow_mut().push(Arc::clone(&grid));
        self.baked.borrow_mut().push(Arc::clone(&grid));
        Ok(Some(grid))
    }

    /// `host.nav.path`: the route an agent of this size standing at `from`
    /// would walk to `to`.
    pub(crate) fn path(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        agent: &NavAgent,
    ) -> Result<NavPath, Skipped> {
        // A call that bakes new ground still searches with what was left
        // before the bake.
        let limit = PATH_LIMIT.min(self.left()?);
        let Some(grid) = self.grid(agent)? else {
            return Ok(NavPath::unreachable());
        };
        let mut work = 0;
        let plan = grid.plan(from, to, limit, &mut work);
        self.charge(work);
        Ok(path_of(&grid, from, plan))
    }

    /// `host.nav.nearest`: the walkable point nearest `point` across the
    /// ground, within `max_distance`.
    pub(crate) fn nearest(
        &self,
        point: [f64; 3],
        max_distance: f64,
        agent: &NavAgent,
    ) -> Result<Option<[f64; 3]>, Skipped> {
        self.left()?;
        let Some(grid) = self.grid(agent)? else {
            return Ok(None);
        };
        let mut work = 0;
        let found = grid.nearest_within(point, max_distance, &mut work);
        self.charge(work);
        Ok(found)
    }

    /// `host.nav.reachable`: whether an agent of this size at `from` has a
    /// route to `to`.
    pub(crate) fn reachable(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        agent: &NavAgent,
    ) -> Result<bool, Skipped> {
        self.left()?;
        let Some(grid) = self.grid(agent)? else {
            return Ok(false);
        };
        // The stand and goal snaps each scan at most 21 by 21 cells.
        self.charge(2 * 441);
        Ok(grid.reaches(from, to).unwrap_or(false))
    }

    /// Grids this pass baked, the level they were made from and the cache
    /// generation they were baked in.
    pub(crate) fn take_baked(&self) -> (Vec<Arc<NavGrid>>, Option<Level>, u64) {
        (
            std::mem::take(&mut *self.baked.borrow_mut()),
            self.level.take().map(|(level, _)| level),
            self.epoch,
        )
    }

    #[cfg(test)]
    pub(crate) fn work(&self) -> usize {
        self.work.iter().map(Counter::get).sum()
    }
}

/// The path a plan describes, with its start on the ground.
/// One `host.nav.path` search on ground already baked, outside Play.
pub(crate) fn path_on(grid: &NavGrid, from: [f64; 3], to: [f64; 3]) -> NavPath {
    path_of(grid, from, grid.plan(from, to, PATH_LIMIT, &mut 0))
}

pub(crate) fn path_of(grid: &NavGrid, from: [f64; 3], plan: Plan) -> NavPath {
    let Plan::Route { route, complete } = plan else {
        return NavPath::unreachable();
    };
    let start = [from[0], grid.standing(from).unwrap_or(from[1]), from[2]];
    let mut points = vec![start];
    points.extend(route.points());
    let length = points
        .windows(2)
        .map(|pair| horizontal_distance(pair[0], pair[1]))
        .sum();
    NavPath {
        status: if complete {
            PathStatus::Complete
        } else {
            PathStatus::Partial
        },
        points,
        length,
    }
}

impl NavGrid {
    /// The walkable point nearest `point` within `max_distance`, measured
    /// in 3D: the point itself on the ground under it when that ground is
    /// within a step of its height, or else the centre of the nearest
    /// walkable cell. Scans outward ring by ring and adds the cells scanned
    /// to `work`.
    pub(super) fn nearest_within(
        &self,
        [x, y, z]: [f64; 3],
        max_distance: f64,
        work: &mut usize,
    ) -> Option<[f64; 3]> {
        *work += 1;
        if let Some(height) = self
            .cell_of(x, z)
            .and_then(|cell| self.step_to(y, self.index(cell), STEP))
            .and_then(|node| self.node_height(node))
        {
            return Some([x, height, z]);
        }
        let cx = ((x - self.min[0]) / self.cell).floor() as i64;
        let cz = ((z - self.min[1]) / self.cell).floor() as i64;
        let reach = (max_distance / self.cell).ceil() as i64;
        let mut best: Option<(usize, f64)> = None;
        for ring in 0..=reach {
            // Every cell of a later ring is at least this far away.
            if best.is_some_and(|(_, distance)| (ring - 1) as f64 * self.cell > distance) {
                break;
            }
            for dz in -ring..=ring {
                let edge = dz.abs() == ring;
                let mut dx = -ring;
                while dx <= ring {
                    *work += 1;
                    let (nx, nz) = (cx + dx, cz + dz);
                    let inside = nx >= 0
                        && nz >= 0
                        && (nx as usize) < self.width
                        && (nz as usize) < self.depth;
                    if inside {
                        let cell = (nx as usize, nz as usize);
                        let [px, pz] = self.center(cell);
                        for node in self.spans(self.index(cell)) {
                            let Some(height) = self.node_height(node) else {
                                continue;
                            };
                            let distance = ((px - x).hypot(pz - z)).hypot(height - y);
                            if distance <= max_distance
                                && best.is_none_or(|(_, nearest)| distance < nearest)
                            {
                                best = Some((node, distance));
                            }
                        }
                    }
                    dx += if edge || ring == 0 { 1 } else { 2 * ring };
                }
            }
        }
        best.map(|(cell, _)| self.cell_point(cell))
    }
}

impl NavRuntime {
    /// Whether any ground was asked for yet, so that it follows the level.
    pub(crate) fn has_level(&self) -> bool {
        self.level.is_some()
    }

    /// Keep grids that queries baked in a tick that committed, unless the
    /// ground changed since and they no longer match.
    pub(crate) fn adopt(&mut self, (grids, level, epoch): (Vec<Arc<NavGrid>>, Option<Level>, u64)) {
        if epoch != self.epoch {
            // The scripts that asked saw ground that has changed since. The
            // first ground of a Play is no change.
            self.changed |= self.level.is_some() && !grids.is_empty();
            return;
        }
        if self.level.is_none() {
            self.level = level;
        }
        for grid in grids {
            if self.grid(grid.key).is_none() {
                self.grids.push(grid);
            }
        }
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;

    /// Navigation counts cells, not calls, so it keeps its own count.
    #[test]
    fn each_kind_of_work_has_the_cells_of_a_tick() {
        let queries = NavQueries::not_ready();
        for work in [Work::Message(2), Work::Coming(2), Work::Own] {
            queries.work_for(work);
            assert_eq!(queries.left().ok(), Some(TICK_BUDGET), "{work:?}");
            queries.charge(TICK_BUDGET);
            assert!(queries.left().is_err(), "{work:?}");
        }
    }
}
