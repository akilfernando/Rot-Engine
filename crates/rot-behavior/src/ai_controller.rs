//! Scriptless decisions compiled over one Play session's scene membership.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;

use glam::DVec3;
use rot_scene::ai_controller::{AiAction, AiCondition, AiController};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::navigation::NavAgent;

use super::behavior_tree::{BoardWrite, ScriptRunner, TreeLog, TreeRuntime, TreeStage, TreeTick};
use super::hearing::Noise;
use super::navigation::{
    ControllerCommand, NavAgentSlot, NavCommand, NavQueries, NavRuntime, NavStatus,
};
use super::physics::PhysicsState;

const REPATH_DISTANCE: f64 = 0.25;
const REPATH_INTERVAL: f64 = 0.25;

#[derive(Clone, Debug, Default)]
pub(super) struct AiRuntime {
    controllers: Vec<Controller>,
    tags: Vec<Vec<usize>>,
    /// Behavior Trees share the Nav Agent channel; an object has one or the other.
    pub(super) trees: TreeRuntime,
    #[cfg(test)]
    pub(super) requests: [u64; 2],
}

#[derive(Clone, Debug)]
struct Controller {
    id: String,
    owner: usize,
    slot: usize,
    nav_id: String,
    nav_agent: NavAgent,
    authored: AiController,
    entry: usize,
    states: Vec<State>,
    active: Option<Active>,
}

#[derive(Clone, Debug)]
struct State {
    // No selector means Wait.
    tag: Option<usize>,
    transitions: Vec<(Condition, usize)>,
}

#[derive(Clone, Copy, Debug)]
enum Condition {
    Arrived,
    Unreachable,
    After(f64),
    Within(usize, f64),
    Outside(usize, f64),
}

#[derive(Clone, Copy, Debug)]
struct Active {
    state: usize,
    entered_at: f64,
    goal: Option<Goal>,
    missing: bool,
}

#[derive(Clone, Copy, Debug)]
struct Goal {
    target: usize,
    position: DVec3,
    requested_at: f64,
    token: NonZeroU64,
}

/// Changes become visible only if the normal simulation tick commits.
#[derive(Default)]
pub(super) struct AiStage {
    changes: Vec<(usize, Option<Active>)>,
    pub(super) commands: Vec<ControllerCommand>,
    trees: TreeStage,
    #[cfg(test)]
    requests: [u64; 2],
}

/// What Behavior Trees read besides positions: the ground for Can See,
/// parents, and the blackboard writes scripts made this tick.
pub(super) struct TreeInputs<'a> {
    pub(super) physics: Option<&'a PhysicsState>,
    /// The tick's queries, whose budget Find Spot shares with scripts.
    pub(super) queries: &'a NavQueries,
    pub(super) parents: &'a [Option<usize>],
    /// An object's forward, its +Z axis in the world.
    pub(super) forward: &'a dyn Fn(usize) -> DVec3,
    pub(super) writes: &'a [BoardWrite],
    /// Noises scripts made so far this tick, in call order.
    pub(super) noises: &'a [Noise],
    /// Runs Script Task and Script Check functions.
    pub(super) scripts: Option<ScriptRunner<'a>>,
}

impl AiRuntime {
    /// Whether a Behavior Tree has a Script Task or Script Check.
    pub(super) fn has_script_nodes(&self) -> bool {
        self.trees.has_script_nodes()
    }

    pub(super) fn new(scene: &ComponentScene, agents: &[NavAgentSlot]) -> Self {
        let mut next = Self {
            trees: TreeRuntime::new(scene, agents),
            ..Self::default()
        };
        let mut tags = HashMap::new();
        for (slot, agent) in agents.iter().enumerate().filter(|(_, agent)| agent.enabled) {
            let Some((id, authored)) =
                scene.objects[agent.owner]
                    .components
                    .iter()
                    .find_map(|part| {
                        if part.enabled {
                            if let Component::AiController(value) = &part.kind {
                                return Some((&part.id, value));
                            }
                        }
                        None
                    })
            else {
                continue;
            };
            let mut tag_index = |tag: &str| {
                let next = tags.len();
                *tags.entry(tag.to_owned()).or_insert(next)
            };
            let state_ids: HashMap<_, _> = authored
                .states
                .iter()
                .enumerate()
                .map(|(row, state)| (state.id.as_str(), row))
                .collect();
            let states = authored
                .states
                .iter()
                .map(|state| {
                    let tag = match &state.action {
                        AiAction::Wait => None,
                        AiAction::MoveTo { tag } => Some(tag_index(tag)),
                    };
                    let transitions = state
                        .transitions
                        .iter()
                        .map(|transition| {
                            let condition = match &transition.condition {
                                AiCondition::Arrived => Condition::Arrived,
                                AiCondition::Unreachable => Condition::Unreachable,
                                AiCondition::After { seconds } => Condition::After(*seconds),
                                AiCondition::TargetWithin { tag, distance } => {
                                    Condition::Within(tag_index(tag), *distance)
                                }
                                AiCondition::TargetOutside { tag, distance } => {
                                    Condition::Outside(tag_index(tag), *distance)
                                }
                            };
                            (condition, state_ids[transition.target.as_str()])
                        })
                        .collect();
                    State { tag, transitions }
                })
                .collect();
            next.controllers.push(Controller {
                id: id.clone(),
                owner: agent.owner,
                slot,
                nav_id: agent.id.clone(),
                nav_agent: agent.agent.clone(),
                authored: authored.clone(),
                entry: state_ids[authored.entry.as_str()],
                states,
                active: None,
            });
        }
        if !tags.is_empty() {
            next.tags = vec![Vec::new(); tags.len()];
            for (row, object) in scene.objects.iter().enumerate() {
                for tag in &object.tags {
                    if let Some(&tag) = tags.get(tag.as_str()) {
                        next.tags[tag].push(row);
                    }
                }
            }
        }
        next
    }

    pub(super) fn sync(
        &mut self,
        old_scene: &ComponentScene,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        object_indices: &HashMap<String, usize>,
        agents: &[NavAgentSlot],
        nav: &mut NavRuntime,
    ) {
        let mut next = Self::new(scene, agents);
        next.trees = std::mem::take(&mut self.trees);
        next.trees
            .sync(old_scene, scene, hierarchy, object_indices, agents, nav);
        if !self.controllers.is_empty() {
            let mut old: HashMap<_, _> = self
                .controllers
                .iter()
                .map(|row| (row.id.as_str(), row))
                .collect();
            for row in &mut next.controllers {
                if let Some(previous) = old.remove(row.id.as_str()) {
                    let same_graph =
                        row.authored == previous.authored && row.nav_id == previous.nav_id;
                    if same_graph && hierarchy.effectively_enabled[row.owner] {
                        row.active = previous.active.map(|mut active| {
                            if let Some(goal) = &mut active.goal {
                                let target = object_indices
                                    .get(old_scene.objects[goal.target].id.as_str())
                                    .copied()
                                    .filter(|&index| hierarchy.effectively_enabled[index]);
                                if let Some(target) =
                                    target.filter(|_| row.nav_agent == previous.nav_agent)
                                {
                                    goal.target = target;
                                } else {
                                    nav.clear_controller_route(&previous.nav_id);
                                    active.goal = None;
                                }
                            }
                            active
                        });
                    } else {
                        nav.clear_controller_route(&previous.nav_id);
                    }
                }
            }
            for previous in old.values() {
                nav.clear_controller_route(&previous.nav_id);
            }
        }
        #[cfg(test)]
        {
            next.requests = self.requests;
        }
        *self = next;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.controllers.is_empty() && self.trees.is_empty()
    }

    pub(super) fn snapshots(&self) -> BTreeMap<String, String> {
        self.controllers
            .iter()
            .filter_map(|row| {
                Some((
                    row.id.clone(),
                    row.authored.states[row.active?.state].id.clone(),
                ))
            })
            .collect()
    }

    fn nearest(
        &self,
        tag: usize,
        owner: usize,
        origin: DVec3,
        enabled: &impl Fn(usize) -> bool,
        position: &impl Fn(usize) -> DVec3,
    ) -> Option<(usize, DVec3, f64)> {
        let mut nearest = None;
        for &candidate in &self.tags[tag] {
            if candidate == owner || !enabled(candidate) {
                continue;
            }
            let at = position(candidate);
            let distance_squared = origin.distance_squared(at);
            if nearest.is_none_or(|(_, _, best)| distance_squared < best) {
                nearest = Some((candidate, at, distance_squared));
            }
        }
        nearest
    }

    pub(super) fn stage(
        &self,
        nav: &NavRuntime,
        time: f64,
        tick: NonZeroU64,
        enabled: impl Fn(usize) -> bool,
        position: impl Fn(usize) -> DVec3,
        inputs: TreeInputs<'_>,
    ) -> AiStage {
        let mut stage = AiStage::default();
        if !self.trees.is_empty() {
            stage.trees = self.trees.stage(
                &TreeTick {
                    nav,
                    queries: inputs.queries,
                    time,
                    tick,
                    enabled: &enabled,
                    position: &position,
                    forward: inputs.forward,
                    physics: inputs.physics,
                    parents: inputs.parents,
                    writes: inputs.writes,
                    noises: inputs.noises,
                    scripts: inputs.scripts,
                },
                &mut stage.commands,
            );
        }
        for (index, row) in self.controllers.iter().enumerate() {
            let route = nav.states.get(&row.nav_id);
            if !enabled(row.owner) {
                if row.active.is_some() {
                    if route.is_some_and(|route| route.controller_request.is_some()) {
                        stage.commands.push((row.slot, NavCommand::Stop, tick));
                    }
                    stage.changes.push((index, None));
                }
                continue;
            }
            let origin = position(row.owner);
            let nearest = |tag| self.nearest(tag, row.owner, origin, &enabled, &position);

            if let Some(mut active) = row.active {
                let state = &row.states[active.state];
                let target = state.tag.and_then(nearest);
                let request = target.filter(|(target, at, _)| {
                    active.goal.is_none_or(|goal| {
                        goal.target != *target
                            || (goal.position.distance_squared(*at)
                                >= REPATH_DISTANCE * REPATH_DISTANCE
                                && time >= goal.requested_at + REPATH_INTERVAL)
                    })
                });
                let status = match (state.tag, target, request, active.goal, route) {
                    (Some(_), None, _, _, _) => NavStatus::Unreachable,
                    (_, Some(_), None, Some(goal), Some(route))
                        if route.controller_request == Some(goal.token) =>
                    {
                        route.status
                    }
                    _ => NavStatus::Idle,
                };
                let next_state = state.transitions.iter().find_map(|&(condition, target)| {
                    let matches = match condition {
                        Condition::Arrived => status == NavStatus::Arrived,
                        Condition::Unreachable => status == NavStatus::Unreachable,
                        Condition::After(seconds) => time >= active.entered_at + seconds,
                        Condition::Within(tag, distance) => {
                            nearest(tag).is_some_and(|(_, _, squared)| squared.sqrt() <= distance)
                        }
                        Condition::Outside(tag, distance) => {
                            nearest(tag).is_none_or(|(_, _, squared)| squared.sqrt() > distance)
                        }
                    };
                    matches.then_some(target)
                });
                if let Some(state) = next_state {
                    stage.enter(
                        index,
                        row,
                        state,
                        time,
                        tick,
                        row.states[state].tag.and_then(nearest),
                    );
                } else if let Some((target, position, _)) = request {
                    let repath = active.goal.is_some_and(|goal| goal.target == target);
                    active.goal =
                        Some(stage.destination(row.slot, target, position, time, tick, repath));
                    active.missing = false;
                    stage.changes.push((index, Some(active)));
                } else if state.tag.is_some() && target.is_none() && !active.missing {
                    active.goal = None;
                    active.missing = true;
                    stage
                        .commands
                        .push((row.slot, NavCommand::MissingTarget, tick));
                    stage.changes.push((index, Some(active)));
                }
            } else {
                stage.enter(
                    index,
                    row,
                    row.entry,
                    time,
                    tick,
                    row.states[row.entry].tag.and_then(nearest),
                );
            }
        }
        stage
    }

    pub(super) fn commit(&mut self, stage: AiStage) {
        self.trees.commit(stage.trees);
        for (index, active) in stage.changes {
            self.controllers[index].active = active;
        }
        #[cfg(test)]
        for (count, delta) in self.requests.iter_mut().zip(stage.requests) {
            *count += delta;
        }
    }
}

impl AiStage {
    /// How many of the tick's noises have had their chance to be heard:
    /// those the trees heard, or all of them where there are no trees.
    pub(super) fn heard(&self, made: &[Noise]) -> usize {
        self.trees.heard.unwrap_or(made.len())
    }

    /// Script node failures to log when this stage commits.
    pub(super) fn tree_logs(&self) -> &[TreeLog] {
        &self.trees.logs
    }

    fn enter(
        &mut self,
        index: usize,
        row: &Controller,
        state: usize,
        time: f64,
        tick: NonZeroU64,
        target: Option<(usize, DVec3, f64)>,
    ) {
        let missing = row.states[state].tag.is_some() && target.is_none();
        let goal = if let Some((target, position, _)) = target {
            Some(self.destination(row.slot, target, position, time, tick, false))
        } else {
            let command = if missing {
                NavCommand::MissingTarget
            } else {
                NavCommand::Stop
            };
            self.commands.push((row.slot, command, tick));
            None
        };
        self.changes.push((
            index,
            Some(Active {
                state,
                entered_at: time,
                goal,
                missing,
            }),
        ));
    }

    fn destination(
        &mut self,
        slot: usize,
        target: usize,
        position: DVec3,
        time: f64,
        tick: NonZeroU64,
        _repath: bool,
    ) -> Goal {
        self.commands
            .push((slot, NavCommand::Destination(position.to_array()), tick));
        #[cfg(test)]
        {
            self.requests[0] += 1;
            self.requests[1] += u64::from(_repath);
        }
        Goal {
            target,
            position,
            requested_at: time,
            token: tick,
        }
    }
}
