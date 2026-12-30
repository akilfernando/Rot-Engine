//! Ground that follows the level: what changed since the grids were made,
//! the update that brings them up to date, and the agents it concerns.
//!
//! Physics counts a new version whenever a collider navigation may read
//! changed. A tick that finds a new version compares the solids themselves,
//! so a spawn without a fixed collider leaves the ground alone.
use super::areas::{near_opened, way_meets};
use super::survey::{differences, update, NavSolid, NewGrid, NewGround, Rect, Survey};
use super::{
    areas, Arc, GridKey, NavAgentSlot, NavGrid, NavLinkSlot, NavRuntime, NavStatus, NavTick,
    PhysicsState, CELL, HEADROOM,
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

    /// The grid of one agent size, with areas and links.
    pub(super) fn grid(&self, key: GridKey, areas: &[areas::AreaBox]) -> Option<NavGrid> {
        let mut grid = self.survey.as_ref()?.grid(key, areas);
        grid.bind_links(&self.links);
        Some(grid)
    }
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
    pub(super) fn follows(&self, tick: &NavTick<'_>) -> bool {
        self.level
            .as_ref()
            .is_some_and(|level| level.version != version_of(tick.physics))
    }

    /// Bring the grids up to the level as this tick began.
    pub(super) fn follow(&mut self, tick: &NavTick<'_>, links: Option<Arc<[NavLinkSlot]>>) {
        if let Some(links) = links {
            self.bind(tick, links);
        }
        if !self.follows(tick) {
            return;
        }
        let Some(level) = &mut self.level else {
            return;
        };
        let solids: Arc<[NavSolid]> = solids_of(tick.physics).into();
        let changes = differences(&level.solids, &solids);
        level.version = version_of(tick.physics);
        level.solids = Arc::clone(&solids);
        if changes.is_empty() {
            return;
        }
        let ground = update(
            level.survey.as_ref(),
            &self.grids,
            &solids,
            &changes,
            &self.areas,
            None,
        )
        .expect("an update without a cancel flag runs to the end");
        self.land(tick, &ground, &changes);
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
        self.epoch = self.epoch.wrapping_add(1);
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
    fn land(&mut self, tick: &NavTick<'_>, ground: &NewGround, changes: &[Rect]) {
        let Some(level) = &mut self.level else {
            return;
        };
        // Where the cells themselves lie elsewhere, every way is concerned.
        let moved = match (&level.survey, &ground.survey) {
            (Some(old), Some(new)) => old.frame != new.frame,
            _ => true,
        };
        level.survey.clone_from(&ground.survey);
        // Each size the change concerns, and where ground opened for it.
        let mut concerned: Vec<(GridKey, &[Rect])> = Vec::new();
        let mut grids = Vec::with_capacity(self.grids.len());
        for (index, held) in self.grids.iter().enumerate() {
            let key = held.key;
            match ground.grids.get(index) {
                Some(None) => grids.push(Arc::clone(held)),
                Some(Some(NewGrid { grid, opened })) => {
                    let mut grid = NavGrid::clone(grid);
                    grid.bind_links(&level.links);
                    grids.push(Arc::new(grid));
                    concerned.push((key, opened));
                }
                None => concerned.push((key, &[])),
            }
        }
        // Agents that found no ground at all may stand on some now.
        let first = self.grids.is_empty() && ground.survey.is_some();
        self.grids = grids;
        if concerned.is_empty() && !first {
            return;
        }
        self.epoch = self.epoch.wrapping_add(1);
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

    /// Whether an agent still wants to go somewhere it found no way to.
    fn waits(&self, slot: &NavAgentSlot) -> bool {
        self.states.get(&slot.id).is_some_and(|state| {
            state.status == NavStatus::Unreachable && state.destination.is_some()
        })
    }

    /// Decide what new ground means for one agent. Its way changed when it
    /// passes over one of `changes` and is blocked there, crosses a link, or
    /// can be shorter where ground opened: the agent finds its route again.
    /// An agent whose own floor is gone stops. The rest keep walking. With
    /// no `changes` they may be anywhere.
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
        if state.is_crossing() {
            // It lands first; the request waits until then.
            self.queue(&slot.id);
            return;
        }
        let stands = grid.filter(|grid| grid.holds(from, from[1] - state.lift));
        let Some(grid) = stands else {
            let states = Arc::make_mut(&mut self.states);
            let state = states.get_mut(&slot.id).expect("found above");
            state.status = NavStatus::Unreachable;
            state.clear_route();
            state.stalled = 0.0;
            return;
        };
        if state.has_links()
            || !grid.passes(from, &ahead)
            || near_opened(from, state, &near(opened))
        {
            self.queue(&slot.id);
        }
    }
}

impl NavGrid {
    /// Whether an agent at `from`, whose ground was last at `underfoot`,
    /// still has ground: within a headroom of that height, under it or
    /// where it would step back onto the ground.
    fn holds(&self, from: [f64; 3], underfoot: f64) -> bool {
        let near = |height: Option<f64>| {
            height.is_some_and(|height| (height - underfoot).abs() < HEADROOM)
        };
        near(self.follow(from[0], from[2], underfoot)) || near(self.standing(from))
    }
}
