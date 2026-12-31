//! Navigation Areas: boxes that make ground cost more or less to walk, or
//! remove it. Areas are applied to each baked grid after the bake, from a
//! copy of its heights, so a change during Play never samples physics again.
//!
//! Rules: where areas overlap, Blocked wins, otherwise the highest cost.
//! A Blocked area removes the ground within the agent's radius of the box,
//! as a wall would; a cost applies to ground whose centre is inside it.
//! Cost changes which route is cheapest, never an agent's speed.
use std::collections::BTreeMap;
use std::sync::Weak;

use glam::{DMat4, DVec3};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::navigation::{NavArea, NavObstacle, ObstacleShape};

use super::survey::Rect;
use super::{Arc, GridKey, NavGrid, NavRuntime, STEP};

/// Agents re-planned per tick after an area change; the rest follow on the
/// next ticks in scene order.
pub(crate) const REPLAN_PER_TICK: usize = 16;

/// A script's change to an area for this Play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AreaCommand {
    Enabled(bool),
    Cost(f32),
    Blocked(bool),
}

/// What scripts changed on one area, over its authored values.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AreaState {
    pub(crate) enabled: Option<bool>,
    pub(crate) cost: Option<f32>,
    pub(crate) blocked: Option<bool>,
}

pub(crate) type AreaStates = BTreeMap<String, AreaState>;

pub(crate) fn apply_commands(states: &mut AreaStates, commands: &[(String, AreaCommand)]) {
    for (id, command) in commands {
        let state = states.entry(id.clone()).or_default();
        match *command {
            AreaCommand::Enabled(on) => state.enabled = Some(on),
            AreaCommand::Cost(cost) => state.cost = Some(cost),
            AreaCommand::Blocked(blocked) => state.blocked = Some(blocked),
        }
    }
}

/// Enabled Navigation Obstacles applied at once; the rest are left out with
/// one Console warning.
pub(crate) const MAX_OBSTACLES: usize = 32;

/// What a slot holds: an area, or an obstacle that is always Blocked.
#[derive(Clone, Debug)]
pub(crate) enum SlotKind {
    Area(NavArea),
    Obstacle(NavObstacle),
}

/// A Navigation Area or Navigation Obstacle component as the runtime
/// addresses it.
#[derive(Clone, Debug)]
pub(crate) struct NavAreaSlot {
    pub(crate) id: String,
    pub(crate) owner: usize,
    pub(crate) enabled: bool,
    pub(crate) kind: SlotKind,
}

impl NavAreaSlot {
    pub(crate) fn collect(scene: &ComponentScene) -> Arc<[Self]> {
        scene
            .objects
            .iter()
            .enumerate()
            .flat_map(|(owner, object)| {
                object.components.iter().filter_map(move |part| {
                    let kind = match &part.kind {
                        Component::NavArea(area) => SlotKind::Area(area.clone()),
                        Component::NavObstacle(obstacle) => SlotKind::Obstacle(obstacle.clone()),
                        _ => return None,
                    };
                    Some(Self {
                        id: part.id.clone(),
                        owner,
                        enabled: part.enabled,
                        kind,
                    })
                })
            })
            .collect()
    }

    pub(crate) fn is_obstacle(&self) -> bool {
        matches!(self.kind, SlotKind::Obstacle(_))
    }
}

/// The footprint test an entry uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Footprint {
    Box,
    /// Upright along local Y; `half.x` is the radius.
    Cylinder,
}

/// One enabled area or obstacle in world space, as it applies to the ground.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AreaBox {
    pub(crate) id: String,
    pub(crate) to_world: DMat4,
    to_local: DMat4,
    pub(crate) center: DVec3,
    /// Half the box; for a cylinder the radius, half the height, the radius.
    pub(crate) half: DVec3,
    pub(crate) cost: f32,
    pub(crate) blocked: bool,
    pub(crate) footprint: Footprint,
    /// An obstacle's move threshold; `None` for an area.
    pub(crate) move_threshold: Option<f64>,
}

impl AreaBox {
    /// The eight corners in world space; a cylinder's are those of the box
    /// round it.
    pub(crate) fn corners(&self) -> [DVec3; 8] {
        std::array::from_fn(|corner| {
            let sign = |bit: usize| if corner & bit == 0 { -1.0 } else { 1.0 };
            let local = self.center + self.half * DVec3::new(sign(1), sign(2), sign(4));
            self.to_world.transform_point3(local)
        })
    }

    pub(crate) fn is_obstacle(&self) -> bool {
        self.move_threshold.is_some()
    }

    /// The world-space offset from the nearest point of the shape to `point`.
    fn offset(&self, point: DVec3) -> DVec3 {
        let local = self.to_local.transform_point3(point);
        let nearest = match self.footprint {
            Footprint::Box => local.clamp(self.center - self.half, self.center + self.half),
            Footprint::Cylinder => {
                let from = local - self.center;
                let radius = self.half.x;
                let across = from.x.hypot(from.z);
                let scale = if across > radius {
                    radius / across
                } else {
                    1.0
                };
                self.center
                    + DVec3::new(
                        from.x * scale,
                        from.y.clamp(-self.half.y, self.half.y),
                        from.z * scale,
                    )
            }
        };
        self.to_world.transform_vector3(local - nearest)
    }

    /// Whether this obstacle, placed again, still counts as where `applied`
    /// put it: the same shape with no corner moved further than its
    /// threshold.
    fn still_at(&self, applied: &Self) -> bool {
        let Some(threshold) = self.move_threshold else {
            return false;
        };
        self.id == applied.id
            && self.footprint == applied.footprint
            && self.center == applied.center
            && self.half == applied.half
            && self
                .corners()
                .iter()
                .zip(applied.corners())
                .all(|(now, then)| now.distance(then) <= threshold)
    }

    /// The ground an obstacle covers, grown by `reach`, as world X and Z
    /// bounds.
    pub(crate) fn reach(&self, reach: f64) -> [[f64; 2]; 2] {
        let corners = self.corners();
        let low = corners.iter().fold(DVec3::INFINITY, |low, c| low.min(*c));
        let high = corners
            .iter()
            .fold(DVec3::NEG_INFINITY, |high, c| high.max(*c));
        [
            [low.x - reach, low.z - reach],
            [high.x + reach, high.z + reach],
        ]
    }
}

/// The enabled areas and obstacles, in scene order, with each script's
/// changes. At most [`MAX_OBSTACLES`] obstacles.
pub(crate) fn area_boxes(
    slots: &[NavAreaSlot],
    states: &AreaStates,
    world: &[DMat4],
    object_enabled: impl Fn(usize) -> bool,
) -> Vec<AreaBox> {
    area_boxes_counted(slots, states, world, object_enabled).0
}

/// [`area_boxes`], and whether enabled obstacles were left out.
pub(crate) fn area_boxes_counted(
    slots: &[NavAreaSlot],
    states: &AreaStates,
    world: &[DMat4],
    object_enabled: impl Fn(usize) -> bool,
) -> (Vec<AreaBox>, bool) {
    let mut obstacles = 0;
    let mut cut = false;
    let boxes = slots
        .iter()
        .filter_map(|slot| {
            let state = states.get(&slot.id).copied().unwrap_or_default();
            if !state.enabled.unwrap_or(slot.enabled) || !object_enabled(slot.owner) {
                return None;
            }
            if slot.is_obstacle() {
                if obstacles == MAX_OBSTACLES {
                    cut = true;
                    return None;
                }
                obstacles += 1;
            }
            let to_world = *world.get(slot.owner)?;
            let to_local = to_world.inverse();
            if !to_local.is_finite() {
                return None;
            }
            let at = |point: [f32; 3]| DVec3::from_array(point.map(f64::from));
            Some(match &slot.kind {
                SlotKind::Area(area) => AreaBox {
                    id: slot.id.clone(),
                    to_world,
                    to_local,
                    center: at(area.center),
                    half: at(area.size) * 0.5,
                    cost: state.cost.unwrap_or(area.cost),
                    blocked: state.blocked.unwrap_or(area.blocked),
                    footprint: Footprint::Box,
                    move_threshold: None,
                },
                SlotKind::Obstacle(obstacle) => {
                    let (footprint, half) = match obstacle.shape {
                        ObstacleShape::Box => (Footprint::Box, at(obstacle.size) * 0.5),
                        ObstacleShape::Cylinder => {
                            let radius = f64::from(obstacle.radius);
                            (
                                Footprint::Cylinder,
                                DVec3::new(radius, f64::from(obstacle.height) * 0.5, radius),
                            )
                        }
                    };
                    AreaBox {
                        id: slot.id.clone(),
                        to_world,
                        to_local,
                        center: at(obstacle.center),
                        half,
                        cost: 1.0,
                        blocked: true,
                        footprint,
                        move_threshold: Some(f64::from(obstacle.move_threshold)),
                    }
                }
            })
        })
        .collect();
    (boxes, cut)
}

/// How the entries placed this tick differ from those applied.
#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    None,
    /// Only obstacles moved, or were turned on or off. `left` holds the
    /// obstacles no longer where they were applied, whose ground opens.
    Obstacles {
        applied: Vec<AreaBox>,
        left: Vec<AreaBox>,
    },
    /// An area changed: every moving agent finds its route again.
    Areas(Vec<AreaBox>),
}

/// Compare `placed` with `applied`. An obstacle within its move threshold
/// of where it was applied keeps that placement.
pub(crate) fn change(applied: &[AreaBox], placed: Vec<AreaBox>) -> Change {
    let next: Vec<AreaBox> = placed
        .into_iter()
        .map(|entry| {
            applied
                .iter()
                .find(|old| entry.still_at(old))
                .cloned()
                .unwrap_or(entry)
        })
        .collect();
    if next == applied {
        return Change::None;
    }
    let areas = |entries: &[AreaBox]| {
        entries
            .iter()
            .filter(|entry| !entry.is_obstacle())
            .cloned()
            .collect::<Vec<_>>()
    };
    if areas(applied) != areas(&next) {
        return Change::Areas(next);
    }
    let left = applied
        .iter()
        .filter(|old| old.is_obstacle() && !next.contains(old))
        .cloned()
        .collect();
    Change::Obstacles {
        applied: next,
        left,
    }
}

impl NavGrid {
    /// Apply `areas` to the ground as baked. With no areas, a grid that
    /// never had any is left exactly as baked. The caller binds links again.
    pub(crate) fn apply_areas(&mut self, areas: &[AreaBox]) {
        if areas.is_empty() && self.base.is_none() {
            return;
        }
        let base = self
            .base
            .take()
            .unwrap_or_else(|| Arc::clone(&self.heights));
        self.heights = Arc::clone(&base);
        self.links = None;
        self.costs = None;
        self.cost_floor = 1.0;
        if areas.is_empty() {
            self.label_regions();
            return;
        }
        self.base = Some(base);
        let radius = f64::from(f32::from_bits(self.key.radius));
        // The highest cost on each cell; NaN where no area covers it.
        let mut costs = vec![f32::NAN; self.heights.len()];
        let mut blocked = vec![false; self.heights.len()];
        for area in areas {
            let reach = if area.blocked { radius } else { 0.0 };
            let corners = area.corners();
            let low = corners.iter().fold(DVec3::INFINITY, |low, c| low.min(*c));
            let high = corners
                .iter()
                .fold(DVec3::NEG_INFINITY, |high, c| high.max(*c));
            let first = |value: f64, min: f64| ((value - reach - min) / self.cell).floor().max(0.0);
            let last = |value: f64, min: f64, count: usize| {
                ((value + reach - min) / self.cell)
                    .floor()
                    .min(count as f64 - 1.0)
            };
            let (x0, x1) = (
                first(low.x, self.min[0]),
                last(high.x, self.min[0], self.width),
            );
            let (z0, z1) = (
                first(low.z, self.min[1]),
                last(high.z, self.min[1], self.depth),
            );
            if x1 < x0 || z1 < z0 {
                continue;
            }
            for z in z0 as usize..=z1 as usize {
                for x in x0 as usize..=x1 as usize {
                    let [px, pz] = self.center((x, z));
                    // Each span of the column, by its own height: an area
                    // on a deck leaves the ground below alone.
                    for index in self.spans(z * self.width + x) {
                        let Some(height) = self.node_height(index) else {
                            continue;
                        };
                        let offset = area.offset(DVec3::new(px, height, pz));
                        if offset.y.abs() > STEP {
                            continue;
                        }
                        if area.blocked {
                            if offset.x.hypot(offset.z) <= reach + 1e-9 {
                                blocked[index] = true;
                            }
                        } else if offset.x.hypot(offset.z) <= 1e-9
                            && (costs[index].is_nan() || area.cost > costs[index])
                        {
                            costs[index] = area.cost;
                        }
                    }
                }
            }
        }
        let mut weighted = false;
        let mut floor: f32 = 1.0;
        let mut heights = self.heights.to_vec();
        for (index, cost) in costs.iter_mut().enumerate() {
            if blocked[index] {
                heights[index] = f32::NAN;
            }
            if cost.is_nan() {
                *cost = 1.0;
            } else if *cost != 1.0 && !heights[index].is_nan() {
                weighted = true;
                floor = floor.min(*cost);
            }
        }
        self.heights = heights.into();
        if weighted {
            self.costs = Some(costs.into());
            self.cost_floor = f64::from(floor);
        }
        self.label_regions();
    }

    /// What one unit walked across a cell counts as.
    pub(super) fn cost_at(&self, index: usize) -> f32 {
        self.costs.as_ref().map_or(1.0, |costs| costs[index])
    }
}

/// Scene areas, collected once per scene the runtime holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct AreaCache(std::rc::Rc<std::cell::RefCell<Option<HeldSlots>>>);

/// The scene the slots were collected from, the slots, and the rows of the
/// objects that hold a Navigation Link.
type HeldSlots = (Weak<ComponentScene>, Arc<[NavAreaSlot]>, Arc<[usize]>);

impl AreaCache {
    /// The slots collected for `scene`, if they were.
    fn slots_of(&self, scene: &ComponentScene) -> Arc<[NavAreaSlot]> {
        match &*self.0.borrow() {
            Some((held, slots, _)) if std::ptr::eq(held.as_ptr(), scene) => Arc::clone(slots),
            _ => NavAreaSlot::collect(scene),
        }
    }

    pub(crate) fn slots(&self, scene: &Arc<ComponentScene>) -> Arc<[NavAreaSlot]> {
        self.held(scene).0
    }

    /// The objects that hold a Navigation Link.
    pub(super) fn link_owners(&self, scene: &Arc<ComponentScene>) -> Arc<[usize]> {
        self.held(scene).1
    }

    fn held(&self, scene: &Arc<ComponentScene>) -> (Arc<[NavAreaSlot]>, Arc<[usize]>) {
        if let Some((held, slots, links)) = &*self.0.borrow() {
            if std::ptr::eq(held.as_ptr(), Arc::as_ptr(scene)) {
                return (Arc::clone(slots), Arc::clone(links));
            }
        }
        let slots = NavAreaSlot::collect(scene);
        let links: Arc<[usize]> = scene
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| {
                let link = |part: &ComponentInstance| matches!(part.kind, Component::NavLink(_));
                object.components.iter().any(link)
            })
            .map(|(row, _)| row)
            .collect();
        *self.0.borrow_mut() = Some((
            Arc::downgrade(scene),
            Arc::clone(&slots),
            Arc::clone(&links),
        ));
        (slots, links)
    }
}

impl NavRuntime {
    /// Fill the Navigation Paths part of a Physics Debug snapshot. Returns
    /// whether some were left out.
    pub(crate) fn debug(
        &self,
        scene: &ComponentScene,
        agents: &[super::NavAgentSlot],
        world: &[DMat4],
        snapshot: &mut crate::physics_debug::Snapshot,
    ) -> bool {
        use crate::physics_debug::{NavArea as Area, NavPath, Snapshot};
        let mut cut = false;
        for slot in agents {
            let Some(state) = self.states.get(&slot.id) else {
                continue;
            };
            if snapshot.nav_paths.len() >= Snapshot::NAV_LIMIT {
                cut = true;
                break;
            }
            let Some(at) = world.get(slot.owner) else {
                continue;
            };
            let here = at.w_axis.truncate().to_array();
            let mut points = vec![here];
            if state.status == super::NavStatus::Moving {
                points.extend(state.ahead());
            }
            snapshot.nav_paths.push(NavPath {
                object: scene.objects[slot.owner].id.clone(),
                points,
                destination: state.destination,
                status: state.status.name(),
            });
        }
        let slots = self.area_cache.slots_of(scene);
        // Obstacles show as the hole in the walkable ground, not as areas.
        for area in self.areas.iter().filter(|area| !area.is_obstacle()) {
            if snapshot.nav_areas.len() >= Snapshot::NAV_LIMIT {
                cut = true;
                break;
            }
            let owner = slots
                .iter()
                .find(|slot| slot.id == area.id)
                .map_or_else(String::new, |slot| scene.objects[slot.owner].id.clone());
            snapshot.nav_areas.push(Area {
                object: owner,
                corners: area.corners().map(|corner| corner.to_array()),
                cost: area.cost,
                blocked: area.blocked,
            });
        }
        cut
    }

    /// Take in areas and obstacles that changed, and queue the agents that
    /// need a new route for it.
    pub(super) fn rearrange(&mut self, tick: &super::NavTick<'_>, change: Change) {
        match change {
            Change::None => {}
            Change::Areas(boxes) => {
                let states = Arc::clone(&self.states);
                let moving = tick.agents.iter().filter(|slot| {
                    states
                        .get(&slot.id)
                        .is_some_and(|state| state.status == super::NavStatus::Moving)
                });
                self.reshape(boxes, moving.map(|slot| slot.id.clone()));
            }
            Change::Obstacles { applied, left } => {
                self.reshape(applied, std::iter::empty());
                self.queue_after_obstacles(tick.agents, tick.world_matrices, &left);
            }
        }
    }

    /// Apply new areas to every baked grid, binding links again, and queue
    /// every moving agent to find its route again.
    fn reshape(&mut self, areas: Vec<AreaBox>, moving: impl Iterator<Item = String>) {
        self.areas = areas.into();
        let links = self.level.as_ref().map_or(&[][..], |level| &level.links);
        self.grids = self
            .grids
            .iter()
            .map(|grid| {
                let mut grid = NavGrid::clone(grid);
                grid.apply_areas(&self.areas);
                grid.bind_links(links);
                Arc::new(grid)
            })
            .collect();
        self.ground_changed();
        for id in moving {
            if !self.replan.contains(&id) {
                self.replan.push_back(id);
            }
        }
    }

    /// After only obstacles changed, and the grids were reshaped, queue the
    /// agents that need a new route, in scene order: a moving agent whose
    /// way ahead no longer passes or crosses a Navigation Link, a moving
    /// agent whose way ahead comes within reach of ground an obstacle
    /// `left` (a shorter way may have opened), and an Unreachable agent
    /// with a destination when any ground opened. The rest keep their path.
    fn queue_after_obstacles(
        &mut self,
        agents: &[super::NavAgentSlot],
        world: &[DMat4],
        left: &[AreaBox],
    ) {
        let bounds = |slot: &super::NavAgentSlot| -> Vec<Rect> {
            let reach = f64::from(slot.agent.radius) + super::CELL;
            left.iter().map(|obstacle| obstacle.reach(reach)).collect()
        };
        for slot in agents {
            let Some(state) = self.states.get(&slot.id) else {
                continue;
            };
            let queue = match state.status {
                super::NavStatus::Moving => {
                    let Some(at) = world.get(slot.owner) else {
                        continue;
                    };
                    let from = at.w_axis.truncate().to_array();
                    let grid = self
                        .grids
                        .iter()
                        .find(|grid| grid.key == GridKey::new(&slot.agent));
                    state.has_links()
                        || grid.is_some_and(|grid| !grid.passes(from, &state.ahead()))
                        || near_opened(from, state, &bounds(slot))
                }
                super::NavStatus::Unreachable => state.destination.is_some() && !left.is_empty(),
                super::NavStatus::Idle | super::NavStatus::Arrived => false,
            };
            if queue && !self.replan.contains(&slot.id) {
                self.replan.push_back(slot.id.clone());
            }
        }
    }
}

/// Whether an agent's way ahead, from `from`, passes over any of `bounds`,
/// where ground opened, and could be shorter: an agent going round something
/// passes there.
pub(super) fn near_opened(from: [f64; 3], state: &super::NavAgentState, bounds: &[Rect]) -> bool {
    if bounds.is_empty() {
        return false;
    }
    let ahead = state.ahead();
    // A way ahead that is already straight has no shorter one.
    let Some(last) = ahead.last() else {
        return false;
    };
    if state.remaining(from) <= (last[0] - from[0]).hypot(last[2] - from[2]) + super::CELL {
        return false;
    }
    way_meets(from, &ahead, bounds)
}

/// Whether the way from `from` through `ahead` passes over any of `bounds`.
pub(super) fn way_meets(from: [f64; 3], ahead: &[[f64; 3]], bounds: &[Rect]) -> bool {
    let mut at = [from[0], from[2]];
    ahead.iter().any(|point| {
        let next = [point[0], point[2]];
        let meets = bounds
            .iter()
            .any(|&[min, max]| segment_meets(at, next, min, max));
        at = next;
        meets
    })
}

/// Whether the segment from `a` to `b` passes through the rectangle
/// `min..max` (X and Z).
fn segment_meets(a: [f64; 2], b: [f64; 2], min: [f64; 2], max: [f64; 2]) -> bool {
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for axis in 0..2 {
        let delta = b[axis] - a[axis];
        if delta.abs() < 1e-12 {
            if a[axis] < min[axis] || a[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let (t0, t1) = ((min[axis] - a[axis]) / delta, (max[axis] - a[axis]) / delta);
        enter = enter.max(t0.min(t1));
        leave = leave.min(t0.max(t1));
        if enter > leave {
            return false;
        }
    }
    true
}

impl NavGrid {
    /// Whether an agent at `from` can still walk straight through each of
    /// `points` in turn on this ground.
    pub(super) fn passes(&self, from: [f64; 3], points: &[[f64; 3]]) -> bool {
        // The span each point is on, by its height.
        let walkable = |point: &[f64; 3]| {
            let cell = self.cell_of(point[0], point[2])?;
            self.span_at(self.index(cell), point[1])
        };
        let Some(mut at) = walkable(&from) else {
            return false;
        };
        for point in points {
            let Some(next) = walkable(point) else {
                return false;
            };
            if !self.line_clear(at, next) {
                return false;
            }
            at = next;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{links::Plan, GridKey, NavGrid, NavRoute, Searched};
    use super::*;
    use rot_scene::navigation::NavAgent;

    /// A 20 by 20 floor at height 0.
    fn floor() -> NavGrid {
        NavGrid::bake(
            GridKey::new(&NavAgent::default()),
            0.4,
            45.0,
            ([-10.0, 0.0, -10.0], [10.0, 0.0, 10.0]),
            &|x: f64, top: f64, z: f64| {
                ((-10.0..=10.0).contains(&x) && (-10.0..=10.0).contains(&z) && top >= 0.0)
                    .then_some((0.0, 1.0))
            },
        )
    }

    fn area(center: [f64; 3], size: [f64; 3], cost: f32, blocked: bool) -> AreaBox {
        let to_world = DMat4::from_translation(DVec3::from_array(center));
        AreaBox {
            id: "area".into(),
            to_world,
            to_local: to_world.inverse(),
            center: DVec3::ZERO,
            half: DVec3::from_array(size) * 0.5,
            cost,
            blocked,
            footprint: Footprint::Box,
            move_threshold: None,
        }
    }

    /// A Navigation Obstacle on an object at `to_world`, as the runtime
    /// places it.
    fn obstacle(obstacle: NavObstacle, to_world: DMat4) -> AreaBox {
        let slots = [NavAreaSlot {
            id: "gate".into(),
            owner: 0,
            enabled: true,
            kind: SlotKind::Obstacle(obstacle),
        }];
        area_boxes(&slots, &AreaStates::new(), &[to_world], |_| true).remove(0)
    }

    fn cylinder(radius: f32) -> NavObstacle {
        NavObstacle {
            shape: ObstacleShape::Cylinder,
            radius,
            height: 2.0,
            ..NavObstacle::default()
        }
    }

    /// A cylinder blocks within its radius plus the agent's (0.4) of its
    /// axis, round, not out to the corners of the box round it.
    #[test]
    fn a_cylinder_blocks_its_radius_and_the_agents() {
        let mut grid = floor();
        grid.apply_areas(&[obstacle(cylinder(1.0), DMat4::IDENTITY)]);
        assert_eq!(grid.ground(0.0, 0.0), None);
        assert_eq!(grid.ground(1.3, 0.0), None, "within 1 + 0.4 along X");
        assert_eq!(grid.ground(0.0, -1.3), None, "and along Z");
        assert_eq!(grid.ground(1.5, 0.0), Some(0.0));
        assert_eq!(grid.ground(0.0, 1.5), Some(0.0));
        // On the diagonal the box round it would block out to 1.4 on each
        // axis; the cylinder stops at 1.4 from its axis.
        assert_eq!(grid.ground(0.9, 0.9), None, "1.27 from the axis");
        assert_eq!(grid.ground(1.1, 1.1), Some(0.0), "1.56 from the axis");
        let mut boxed = floor();
        boxed.apply_areas(&[obstacle(
            NavObstacle {
                size: [2.0, 2.0, 2.0],
                ..NavObstacle::default()
            },
            DMat4::IDENTITY,
        )]);
        assert_eq!(boxed.ground(1.1, 1.1), None, "a box blocks its corner");
        // Scaled 2 along X the cylinder is an ellipse 2 by 1 across.
        let mut scaled = floor();
        scaled.apply_areas(&[obstacle(
            cylinder(1.0),
            DMat4::from_scale(DVec3::new(2.0, 1.0, 1.0)),
        )]);
        assert_eq!(scaled.ground(2.3, 0.0), None);
        assert_eq!(scaled.ground(2.5, 0.0), Some(0.0));
        assert_eq!(scaled.ground(0.0, 1.5), Some(0.0));
        // Raised clear of the floor it blocks nothing.
        let mut raised = floor();
        raised.apply_areas(&[obstacle(
            cylinder(1.0),
            DMat4::from_translation(DVec3::new(0.0, 1.5, 0.0)),
        )]);
        assert_eq!(raised.ground(0.0, 0.0), Some(0.0));
    }

    /// An obstacle keeps where it was applied until a corner moves further
    /// than its threshold; turning it off always counts.
    #[test]
    fn an_obstacle_counts_as_moved_only_past_its_threshold() {
        let at = |x: f64| {
            obstacle(
                NavObstacle::default(),
                DMat4::from_translation(DVec3::X * x),
            )
        };
        let applied = vec![at(0.0)];
        assert_eq!(change(&applied, vec![at(0.09)]), Change::None);
        let Change::Obstacles {
            applied: next,
            left,
        } = change(&applied, vec![at(0.11)])
        else {
            panic!("past the threshold");
        };
        assert_eq!((next, left), (vec![at(0.11)], vec![at(0.0)]));
        let Change::Obstacles {
            applied: next,
            left,
        } = change(&applied, Vec::new())
        else {
            panic!("turned off");
        };
        assert_eq!((next, left), (Vec::new(), vec![at(0.0)]));
        // Turned on: nothing left, nothing opens.
        let Change::Obstacles { left, .. } = change(&[], vec![at(0.0)]) else {
            panic!("turned on");
        };
        assert!(left.is_empty());
        // A threshold of 0 applies any move; an area change re-plans all.
        let exact = |x: f64| {
            obstacle(
                NavObstacle {
                    move_threshold: 0.0,
                    ..NavObstacle::default()
                },
                DMat4::from_translation(DVec3::X * x),
            )
        };
        assert_ne!(change(&[exact(0.0)], vec![exact(0.001)]), Change::None);
        let patch = area([5.0, 0.0, 5.0], [1.0; 3], 3.0, false);
        assert!(matches!(
            change(&applied, vec![at(0.0), patch]),
            Change::Areas(_)
        ));
    }

    #[test]
    fn at_most_32_obstacles_apply_and_the_rest_are_counted() {
        let slots: Vec<NavAreaSlot> = (0..40)
            .map(|index| NavAreaSlot {
                id: format!("gate-{index}"),
                owner: 0,
                enabled: index != 3,
                kind: SlotKind::Obstacle(NavObstacle::default()),
            })
            .collect();
        let (boxes, cut) =
            area_boxes_counted(&slots, &AreaStates::new(), &[DMat4::IDENTITY], |_| true);
        assert_eq!(boxes.len(), MAX_OBSTACLES);
        assert!(cut);
        assert_eq!(
            boxes.last().unwrap().id,
            "gate-32",
            "the disabled one is not counted"
        );
        let (boxes, cut) =
            area_boxes_counted(&slots[..33], &AreaStates::new(), &[DMat4::IDENTITY], |_| {
                true
            });
        assert_eq!((boxes.len(), cut), (32, false));
    }

    fn route(grid: &NavGrid, from: [f64; 3], to: [f64; 3]) -> Vec<[f64; 3]> {
        let Plan::Route {
            route: NavRoute::Walking(points),
            complete: true,
        } = grid.plan(from, to, usize::MAX, &mut 0)
        else {
            panic!("no complete walking route");
        };
        points
    }

    /// The weighted cost of the route the search finds.
    fn route_cost(grid: &NavGrid, from: [f64; 3], to: [f64; 3]) -> f64 {
        let start = grid.standing_node(from).unwrap();
        let goal = grid.index(grid.cell_of(to[0], to[2]).unwrap());
        let Searched::Found((nodes, _)) =
            grid.search_within::<false>(start, goal, usize::MAX, &mut 0)
        else {
            panic!("no route");
        };
        nodes
            .windows(2)
            .map(|pair| {
                let (a, b) = (grid.node_cell(pair[0]), grid.node_cell(pair[1]));
                let diagonal = a.0 != b.0 && a.1 != b.1;
                let length = if diagonal {
                    std::f64::consts::SQRT_2
                } else {
                    1.0
                };
                let ends = grid.cost_at(pair[0]) + grid.cost_at(pair[1]);
                length * 0.5 * f64::from(ends)
            })
            .sum()
    }

    #[test]
    fn no_areas_leave_the_grid_as_baked_and_cost_one_areas_change_nothing() {
        let mut grid = floor();
        let bits = |grid: &NavGrid| grid.heights.iter().map(|h| h.to_bits()).collect::<Vec<_>>();
        let heights = bits(&grid);
        grid.apply_areas(&[]);
        assert!(grid.base.is_none() && grid.costs.is_none());
        assert_eq!(bits(&grid), heights);
        grid.apply_areas(&[area([0.0; 3], [4.0, 1.0, 4.0], 1.0, false)]);
        assert!(grid.costs.is_none(), "cost 1 is plain ground");
        assert_eq!(grid.cost_floor, 1.0);
        // Taking every area away restores the ground as baked.
        grid.apply_areas(&[area([0.0; 3], [4.0, 1.0, 4.0], 1.0, true)]);
        assert_ne!(bits(&grid), heights);
        grid.apply_areas(&[]);
        assert_eq!(bits(&grid), heights);
        assert!(grid.base.is_none());
    }

    #[test]
    fn overlapping_areas_take_the_highest_cost_and_blocked_wins() {
        let mut grid = floor();
        grid.apply_areas(&[
            area([0.0, 0.0, 0.0], [4.0, 1.0, 4.0], 5.0, false),
            area([1.0, 0.0, 0.0], [4.0, 1.0, 4.0], 0.5, false),
            area([-1.0, 0.0, 0.0], [1.0, 1.0, 1.0], 9.0, true),
            area([5.0, 0.0, 5.0], [2.0, 1.0, 2.0], 0.25, false),
        ]);
        let cost = |x: f64, z: f64| grid.cost_at(grid.index(grid.cell_of(x, z).unwrap()));
        assert_eq!(cost(0.5, 0.5), 5.0, "the higher of 5 and 0.5");
        assert_eq!(cost(2.5, 0.5), 0.5, "only the cheap area");
        assert_eq!(cost(-1.9, 1.9), 5.0);
        assert_eq!(cost(5.0, 5.0), 0.25);
        assert_eq!(cost(8.0, -8.0), 1.0, "outside every area");
        assert_eq!(grid.cost_floor, 0.25);
        // Blocked removes the box and the agent's radius round it, whatever
        // the cost of the areas under it.
        assert_eq!(grid.ground(-1.0, 0.0), None);
        assert_eq!(grid.ground(-1.0, 0.8), None, "within the radius");
        assert_eq!(grid.ground(-1.0, 1.1), Some(0.0));
        // A box above the ground does not touch it.
        let mut raised = floor();
        raised.apply_areas(&[area([0.0, 3.0, 0.0], [4.0, 1.0, 4.0], 1.0, true)]);
        assert_eq!(raised.ground(0.0, 0.0), Some(0.0));
    }

    /// Through a patch of cost c the route is 8 + 4c (12 units, 4 inside);
    /// round its corners at (±2, ±3) it is twice the octile run from the
    /// start to a corner plus 4 along the edge. The route changes there.
    #[test]
    fn cost_changes_the_route_at_the_computed_threshold() {
        let corner = 4.0 + (std::f64::consts::SQRT_2 - 1.0) * 3.0;
        let threshold = (2.0 * corner + 4.0 - 8.0) / 4.0;
        assert!((1.5..1.7).contains(&threshold), "{threshold}");
        let patch = |cost: f64| {
            let mut grid = floor();
            grid.apply_areas(&[area([0.0; 3], [4.0, 1.0, 6.0], cost as f32, false)]);
            route(&grid, [-6.0, 0.0, 0.0], [6.0, 0.0, 0.0])
        };
        let widest = |points: &[[f64; 3]]| points.iter().map(|p| p[2].abs()).fold(0.0, f64::max);
        for cost in [1.0, threshold - 0.15] {
            let through = patch(cost);
            assert!(widest(&through) < 0.5, "{cost}: {through:?}");
        }
        for cost in [threshold + 0.15, 4.0] {
            let around = patch(cost);
            assert!(widest(&around) > 2.9, "{cost}: {around:?}");
        }
    }

    /// With ground cheaper than 1 the estimate is scaled down, so the search
    /// still finds the cheapest route: the same cost as a search with no
    /// estimate at all.
    #[test]
    fn a_preferred_road_is_followed_and_the_search_stays_optimal() {
        let mut grid = floor();
        grid.apply_areas(&[area([0.0, 0.0, 2.0], [16.0, 1.0, 1.0], 0.2, false)]);
        let from = [-7.0, 0.0, 0.0];
        let to = [7.0, 0.0, 0.0];
        let found = route_cost(&grid, from, to);
        let points = route(&grid, from, to);
        assert!(
            points.iter().any(|p| (1.4..=2.6).contains(&p[2])),
            "{points:?}"
        );
        let mut exhaustive = grid.clone();
        exhaustive.cost_floor = 0.0;
        let best = route_cost(&exhaustive, from, to);
        assert!((found - best).abs() < 1e-9, "{found} against {best}");
        assert!(
            found < 70.0,
            "{found}: cheaper than the 70-cell straight walk"
        );
    }
}
