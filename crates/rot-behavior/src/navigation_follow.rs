//! Ground that follows the level: what changed since the grids were made,
//! the update that brings them up to date, and the agents it concerns.
//!
//! Physics counts a new version whenever a collider navigation may read
//! changed. A tick that finds a new version compares the solids themselves,
//! so a spawn without a fixed collider leaves the ground alone. A worker
//! makes the new ground, and it takes the place of the old at a tick that
//! follows from the level alone (see [`Update`]).
use super::areas::{near_opened, way_meets};
use super::links::Plan;
use super::survey::{differences, NavSolid, NewGrid, Rect, Survey};
use super::update::{Before, Update};
use crate::component_runtime::ComponentWorld;

use super::{
    areas, Arc, Footing, GridKey, NavAgentSlot, NavGrid, NavLinkSlot, NavRoute, NavRuntime,
    NavStatus, NavTick, Node, PhysicsState, CELL, HEADROOM,
};
use rot_scene::component_scene::Component;

/// The level as the baked grids know it.
#[derive(Clone, Debug)]
pub(crate) struct Level {
    /// The physics state the solids were read from. See
    /// `PhysicsState::nav_version`.
    version: u64,
    solids: Arc<[NavSolid]>,
    /// `None` while the level has no fixed collider at all.
    survey: Option<Arc<Survey>>,
    /// The Navigation Links bound to the grids.
    pub(super) links: Arc<[NavLinkSlot]>,
}

#[cfg(test)]
thread_local! {
    static LEVEL_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often the level's colliders were read since the last call.
#[cfg(test)]
pub(crate) fn take_level_reads() -> usize {
    LEVEL_READS.with(|reads| reads.replace(0))
}

/// Every collider navigation reads, as physics holds them.
fn solids_of(physics: Option<&PhysicsState>) -> Vec<NavSolid> {
    #[cfg(test)]
    LEVEL_READS.with(|reads| reads.set(reads.get() + 1));
    physics.map_or_else(Vec::new, PhysicsState::nav_solids)
}

fn version_of(physics: Option<&PhysicsState>) -> u64 {
    physics.map_or(0, PhysicsState::nav_version)
}

impl Level {
    /// The level as physics holds it.
    pub(super) fn read(physics: Option<&PhysicsState>, links: Vec<NavLinkSlot>) -> Self {
        let solids = solids_of(physics);
        Self {
            version: version_of(physics),
            survey: Survey::of(&solids, None).map(Arc::new),
            solids: solids.into(),
            links: links.into(),
        }
    }

    /// Whether physics still holds the solids the ground was made from.
    pub(super) fn matches(&self, physics: Option<&PhysicsState>) -> bool {
        self.version == version_of(physics)
            || differences(&self.solids, &solids_of(physics)).is_empty()
    }

    /// The grid of one agent size, with areas and links.
    pub(super) fn grid(&self, key: GridKey, areas: &[areas::AreaBox]) -> Option<NavGrid> {
        let mut grid = self.survey.as_ref()?.grid(key, areas);
        grid.bind_links(&self.links);
        Some(grid)
    }
}

/// An update of the ground a worker is making.
#[derive(Clone, Debug)]
pub(crate) struct OnItsWay {
    update: Arc<Update>,
    /// Ticks of the game until it takes the place of the old ground.
    left: u32,
}

impl NavTick<'_> {
    pub(super) fn level(&self, object_enabled: impl Fn(usize) -> bool) -> Level {
        let links = NavLinkSlot::collect(self.scene, self.world_matrices, object_enabled);
        Level::read(self.physics, links)
    }
}

impl NavRuntime {
    /// The scene's Navigation Links as they stand, when they differ from
    /// those bound to the grids.
    pub(super) fn moved_links(
        &self,
        tick: &NavTick<'_>,
        object_enabled: &impl Fn(usize) -> bool,
    ) -> Option<Arc<[NavLinkSlot]>> {
        let level = self.level.as_ref()?;
        let owners = self.area_cache.link_owners(tick.scene);
        let mut bound = level.links.iter();
        let same = owners.iter().all(|&owner| {
            let parts = &tick.scene.objects[owner].components;
            parts.iter().all(|part| {
                let Component::NavLink(link) = &part.kind else {
                    return true;
                };
                let enabled = part.enabled && object_enabled(owner);
                let at = &tick.world_matrices[owner];
                bound
                    .next()
                    .is_some_and(|bound| bound.is(&part.id, link, enabled, at))
            })
        });
        if same && bound.next().is_none() {
            return None;
        }
        Some(
            NavLinkSlot::of(
                tick.scene,
                owners.iter().copied(),
                tick.world_matrices,
                object_enabled,
            )
            .collect(),
        )
    }

    /// Whether the level may have changed since the grids were made.
    fn follows(&self, tick: &NavTick<'_>) -> bool {
        self.level
            .as_ref()
            .is_some_and(|level| level.version != version_of(tick.physics))
    }

    /// Whether this tick has something to do for the ground, or scripts to
    /// tell of it. A tick without time, as when the game is paused, waits.
    pub(super) fn has_to_follow(&self, tick: &NavTick<'_>) -> bool {
        tick.dt > 0.0 && (self.next_ground.is_some() || self.changed || self.follows(tick))
    }

    /// Follow the level as this tick began: put the ground a worker made in
    /// place when its tick has come, and start on what changed since.
    /// Changes made while an update is on its way are the next one's.
    pub(super) fn follow(&mut self, tick: &NavTick<'_>, links: Option<Arc<[NavLinkSlot]>>) {
        if let Some(links) = links {
            self.bind(tick, links);
        }
        if tick.dt <= 0.0 {
            return;
        }
        if let Some(mut next) = self.next_ground.take() {
            next.left -= 1;
            if next.left > 0 {
                self.next_ground = Some(next);
                return;
            }
            self.land(tick, &next.update);
        }
        if !self.follows(tick) {
            return;
        }
        let Some(level) = &mut self.level else {
            return;
        };
        let version = version_of(tick.physics);
        let solids = solids_of(tick.physics);
        let changes = differences(&level.solids, &solids);
        if changes.is_empty() {
            level.version = version;
            level.solids = solids.into();
            return;
        }
        let before = Before {
            version,
            solids: solids.into(),
            changes,
            survey: level.survey.clone(),
            grids: self.grids.clone(),
            areas: Arc::clone(&self.areas),
        };
        self.next_ground = Some(OnItsWay {
            left: before.ticks(),
            update: Update::start(before),
        });
    }

    /// Bring areas, obstacles and links up to the world as a tick or an
    /// edit leaves it, so that all of the next tick uses them: only what a
    /// worker has to bake takes longer.
    pub(crate) fn settle(world: &mut ComponentWorld) {
        let ComponentWorld {
            nav,
            nav_agents,
            scene,
            hierarchy,
            local_transforms,
            world_matrices,
            visual_overrides,
            ..
        } = world;
        if nav.level.is_none() {
            // Whoever asks first reads it all.
            return;
        }
        let enabled = |owner: usize| {
            visual_overrides
                .object_enabled
                .get(&owner)
                .copied()
                .unwrap_or(hierarchy.effectively_enabled[owner])
        };
        let tick = NavTick {
            agents: nav_agents,
            scene,
            controller_commands: &[],
            follow_staged_parents: false,
            parents: &hierarchy.parents,
            world_matrices,
            committed: local_transforms,
            physics: None,
            dt: 0.0,
        };
        if let Some(links) = nav.moved_links(&tick, &enabled) {
            nav.bind(&tick, links);
        }
        let slots = nav.area_cache.slots(scene);
        if !slots.is_empty() || !nav.areas.is_empty() {
            let placed = areas::area_boxes(&slots, &nav.area_states, world_matrices, enabled);
            nav.rearrange(&tick, areas::change(&nav.areas, placed));
        }
    }

    /// Say that the grids are not what they were.
    pub(super) fn ground_changed(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.changed |= self.level.is_some();
    }

    /// Bind other links to every grid. Agents whose route crosses one find
    /// it again, and those that found none try once more.
    fn bind(&mut self, tick: &NavTick<'_>, links: Arc<[NavLinkSlot]>) {
        let Some(level) = &mut self.level else {
            return;
        };
        self.grids = self
            .grids
            .iter()
            .map(|grid| {
                let mut grid = NavGrid::clone(grid);
                grid.bind_links(&links);
                Arc::new(grid)
            })
            .collect();
        level.links = links;
        self.ground_changed();
        for slot in tick.agents {
            let Some(state) = self.states.get(&slot.id) else {
                continue;
            };
            let concerned = match state.status {
                NavStatus::Moving => state.linked.is_some(),
                NavStatus::Unreachable => state.destination.is_some(),
                NavStatus::Idle | NavStatus::Arrived => false,
            };
            if concerned {
                self.queue(&slot.id);
            }
        }
    }

    fn queue(&mut self, id: &str) {
        if !self.replan.iter().any(|queued| queued == id) {
            self.replan.push_back(id.to_owned());
        }
    }

    /// Put new ground in place of the old.
    fn land(&mut self, tick: &NavTick<'_>, update: &Update) {
        let Some(level) = &mut self.level else {
            return;
        };
        let (before, ground) = (&*update.before, update.finish());
        let changes = &before.changes;
        // Where the cells themselves lie elsewhere, every way is concerned.
        let moved = match (&level.survey, &ground.survey) {
            (Some(old), Some(new)) => old.frame != new.frame,
            _ => true,
        };
        level.version = before.version;
        level.solids = Arc::clone(&before.solids);
        let old = std::mem::replace(&mut level.survey, ground.survey.clone());
        let same = match (&old, &ground.survey) {
            (Some(old), Some(new)) => old.same(new),
            (old, new) => old.is_none() && new.is_none(),
        };
        if !same {
            // A grid a query made from the old survey is not to be kept,
            // also when none of those held changes.
            self.epoch = self.epoch.wrapping_add(1);
        }
        let links = Arc::clone(&level.links);
        if let Some(old) = &old {
            self.unsettle(tick, old, ground.survey.as_deref());
        }
        // Each size the change concerns, and where ground opened for it.
        let mut concerned: Vec<(GridKey, &[Rect])> = Vec::new();
        let mut grids = Vec::with_capacity(self.grids.len());
        for held in &self.grids {
            let key = held.key;
            let Some(survey) = &ground.survey else {
                concerned.push((key, &[]));
                continue;
            };
            let (mut grid, opened) = match before.place(key).map(|at| &ground.grids[at]) {
                Some(None) => {
                    grids.push(Arc::clone(held));
                    continue;
                }
                Some(Some(NewGrid { grid, opened })) => {
                    let mut grid = NavGrid::clone(grid);
                    // Areas and obstacles went on changing meanwhile.
                    if before.areas != self.areas {
                        grid.apply_areas(&self.areas);
                    }
                    (grid, opened)
                }
                // A size first asked for meanwhile.
                None => (survey.grid(key, &self.areas), changes),
            };
            grid.bind_links(&links);
            grids.push(Arc::new(grid));
            concerned.push((key, opened));
        }
        // Agents that found no ground at all may stand on some now.
        let first = self.grids.is_empty() && ground.survey.is_some();
        self.grids = grids;
        if concerned.is_empty() && !first {
            return;
        }
        self.ground_changed();
        for slot in tick.agents {
            if first {
                if self.waits(slot) {
                    self.queue(&slot.id);
                }
                continue;
            }
            let key = GridKey::new(&slot.agent);
            if let Some(&(_, opened)) = concerned.iter().find(|(size, _)| *size == key) {
                self.concern(tick, slot, (!moved).then_some(changes), opened);
            }
        }
    }

    /// An agent that does not walk, and whose floor is no longer where it
    /// was, remembers the height it stands at until it is asked to walk.
    fn unsettle(&mut self, tick: &NavTick<'_>, old: &Survey, new: Option<&Survey>) {
        for slot in tick.agents {
            // One that walks is seen to with its route, and one that already
            // remembers its height has no floor to go by.
            if self.states.get(&slot.id).is_some_and(|state| {
                state.status == NavStatus::Moving || state.footing != Footing::Sure
            }) {
                continue;
            }
            let from = tick.world_matrices[slot.owner].w_axis.truncate().to_array();
            let Some(feet) = old.surface_under(from) else {
                continue;
            };
            let now = new.and_then(|new| new.surface_under([from[0], feet, from[2]]));
            if now.is_some_and(|now| (now - feet).abs() <= 1e-4) {
                continue;
            }
            let states = Arc::make_mut(&mut self.states);
            let state = states.entry(slot.id.clone()).or_default();
            state.lift = from[1] - feet;
            state.footing = Footing::Check;
        }
    }

    /// Whether an agent still wants to go somewhere it found no way to.
    fn waits(&self, slot: &NavAgentSlot) -> bool {
        self.states.get(&slot.id).is_some_and(|state| {
            state.status == NavStatus::Unreachable && state.destination.is_some()
        })
    }

    /// Decide what new ground means for one agent. Its way changed when it
    /// passes over one of `changes` and is blocked there, crosses a link, or
    /// can be shorter where ground opened: the agent finds its route again.
    /// So does one inside something new, which walks out of it. An agent
    /// whose own floor is gone stops. The rest keep walking. With no
    /// `changes` they may be anywhere.
    fn concern(
        &mut self,
        tick: &NavTick<'_>,
        slot: &NavAgentSlot,
        changes: Option<&[Rect]>,
        opened: &[Rect],
    ) {
        if self.waits(slot) {
            if !opened.is_empty() {
                self.queue(&slot.id);
            }
            return;
        }
        let Some(state) = self
            .states
            .get(&slot.id)
            .filter(|state| state.status == NavStatus::Moving)
        else {
            return;
        };
        let from = tick.world_matrices[slot.owner].w_axis.truncate().to_array();
        let ahead = state.ahead();
        let grid = self.grid(GridKey::new(&slot.agent));
        // A change moves the edge of the ground by the radius, and a path
        // runs through the cells beside it.
        let reach = f64::from(slot.agent.radius) + 2.0 * grid.map_or(CELL, |grid| grid.cell);
        let near = |rects: &[Rect]| -> Vec<Rect> {
            rects
                .iter()
                .map(|[low, high]| [low.map(|low| low - reach), high.map(|high| high + reach)])
                .collect()
        };
        if changes.is_some_and(|changes| !way_meets(from, &ahead, &near(changes))) {
            return;
        }
        let feet = from[1] - state.lift;
        let stands = grid.and_then(|grid| Some((grid, grid.footing(from, feet)?.1)));
        // One that crosses a link lands first; the request waits until then.
        let again = state.is_crossing()
            || stands.is_none_or(|(grid, here)| {
                !here
                    || state.has_links()
                    || !grid.passes(from, &ahead)
                    || near_opened(from, state, &near(opened))
            });
        if !again {
            return;
        }
        let gone = stands.is_none() && !state.is_crossing();
        let state = Arc::make_mut(&mut self.states)
            .get_mut(&slot.id)
            .expect("found above");
        state.footing = Footing::Check;
        if gone {
            state.status = NavStatus::Unreachable;
            state.clear_route();
            state.stalled = 0.0;
        } else {
            self.queue(&slot.id);
        }
    }
}

impl NavGrid {
    /// The ground in a cell for an agent with its feet at `feet`: what it
    /// can step up to, or has sunk by less than a headroom. The top of
    /// something that stands where the agent does is neither.
    fn underfoot(&self, cell: usize, feet: f64) -> Option<Node> {
        let highest = feet + self.climb * self.cell + 1e-6;
        self.spans(cell).find(|&node| {
            self.node_height(node)
                .is_some_and(|height| height <= highest && height > feet - HEADROOM)
        })
    }

    /// The height of that ground at a point.
    pub(super) fn step_at(&self, x: f64, z: f64, feet: f64) -> Option<f64> {
        let cell = self.index(self.cell_of(x, z)?);
        self.node_height(self.underfoot(cell, feet)?)
    }

    /// The nearest such ground within 2 units of an agent, and whether the
    /// agent is on it.
    fn footing(&self, from: [f64; 3], feet: f64) -> Option<(Node, bool)> {
        let node = self.nearest(from[0], from[2], |cell| self.underfoot(cell, feet))?;
        let here = self.cell_of(from[0], from[2]) == Some(self.node_cell(node));
        Some((node, here))
    }

    /// The route to `goal` of an agent at `from` with its feet at `feet`,
    /// by the nearest ground it can step to, and its footing on the way.
    pub(super) fn route_from_feet(
        &self,
        from: [f64; 3],
        feet: f64,
        goal: [f64; 3],
    ) -> Option<(NavRoute, Footing)> {
        let (node, here) = self.footing(from, feet)?;
        let Plan::Route {
            route,
            complete: true,
        } = self.plan_from(node, goal, usize::MAX, &mut 0)
        else {
            return None;
        };
        Some(if here {
            (route, Footing::Sure)
        } else {
            (route.starting_at(self.cell_point(node)), Footing::Leaving)
        })
    }
}
