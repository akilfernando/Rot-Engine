//! Behaviour trees run natively over Nav Agents, staged with the Play tick.
//!
//! Each tick walks from the root. A Selector tries its children from the
//! first, so a higher branch pre-empts a lower one. A Sequence resumes the
//! child that was running and re-checks the conditions before it. Without
//! Parallel nodes at most one leaf runs at a time, so the tree's whole state
//! is that leaf, when it started, its Nav Agent goal and the blackboard.
//!
//! A Script Task or Script Check calls a function a Script on the tree's
//! object offers. The runtime passes the call in [`TreeTick::scripts`]; a
//! node whose call goes wrong fails and logs once, naming its path.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::sync::Arc;

use glam::DVec3;
use rot_scene::behavior_tree::{BehaviorTree, BlackboardType, BlackboardValue, BtNode};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::navigation::NavAgent;

use super::hearing::{self, Heard, Noise, NoiseRoom, Noises};
use super::navigation::{
    ControllerCommand, NavAgentSlot, NavCommand, NavQueries, NavRuntime, NavStatus,
};
use super::physics::{PhysicsQueryFilter, PhysicsState};

#[path = "behavior_tree_sight.rs"]
mod sight;
use sight::Sight;
#[path = "behavior_tree_spots.rs"]
mod spots;
use spots::{Finder, Rule, Spot};
pub use spots::{SpotCandidate, SpotReport};

const REPATH_DISTANCE: f64 = 0.25;
const REPATH_INTERVAL: f64 = 0.25;

/// A blackboard value during Play. Objects are scene rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Number(f64),
    Boolean(bool),
    Text(Arc<str>),
    Vector(DVec3),
    Object(usize),
}

impl Value {
    /// The authored value as Play holds it; an object that is not in the
    /// scene reads as unset.
    pub(crate) fn from_authored(
        value: &BlackboardValue,
        kind: BlackboardType,
        object: impl Fn(&str) -> Option<usize>,
    ) -> Option<Self> {
        Some(match (value, kind) {
            (BlackboardValue::Number(value), _) => Self::Number(*value),
            (BlackboardValue::Boolean(value), _) => Self::Boolean(*value),
            (BlackboardValue::Vector(value), _) => Self::Vector(DVec3::from_array(*value)),
            (BlackboardValue::Text(id), BlackboardType::Object) => Self::Object(object(id)?),
            (BlackboardValue::Text(text), _) => Self::Text(text.as_str().into()),
        })
    }

    fn authored(&self, scene: &ComponentScene) -> BlackboardValue {
        match self {
            Self::Number(value) => BlackboardValue::Number(*value),
            Self::Boolean(value) => BlackboardValue::Boolean(*value),
            Self::Text(text) => BlackboardValue::Text(text.to_string()),
            Self::Vector(value) => BlackboardValue::Vector(value.to_array()),
            Self::Object(row) => BlackboardValue::Text(scene.objects[*row].id.clone()),
        }
    }
}

pub(crate) type Board = Arc<Vec<Option<Value>>>;

/// Committed blackboards by Behavior Tree component ID, for scripts.
pub(crate) type Boards = BTreeMap<String, Board>;

/// A script's `set` or clear of one key, in call order.
#[derive(Clone, Debug)]
pub(crate) struct BoardWrite {
    pub(crate) component: String,
    pub(crate) key: usize,
    pub(crate) value: Option<Value>,
}

/// One tree's state for Play Values and MCP.
#[derive(Clone, Debug, PartialEq)]
pub struct BehaviorTreeSnapshot {
    /// The index path of the running node, such as `root.children[0]`.
    pub running: Option<String>,
    /// Each key with its type and value; objects are their object ID.
    pub blackboard: Vec<(String, BlackboardType, Option<BlackboardValue>)>,
    /// The index path of each Find Spot node that has looked, and what it
    /// last found.
    pub spots: Vec<(String, Arc<SpotReport>)>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct TreeRuntime {
    trees: Vec<Tree>,
    tags: Vec<Vec<usize>>,
    boards: Arc<Boards>,
    noises: Noises,
}

#[derive(Clone, Debug)]
struct Tree {
    id: String,
    owner: usize,
    slot: usize,
    nav_id: String,
    nav_agent: NavAgent,
    authored: BehaviorTree,
    nodes: Vec<Node>,
    board: Board,
    running: Option<Running>,
    /// Script nodes that have logged a failure, by node.
    logged: Vec<bool>,
    memory: Memory,
}

/// What a tree's sense nodes remember between ticks, by their place among
/// the nodes of their kind.
#[derive(Clone, Debug, Default)]
struct Memory {
    heard: Vec<Option<Heard>>,
    spots: Vec<Option<Spot>>,
}

impl Memory {
    fn new(nodes: &[Node]) -> Self {
        let count = |kind: fn(&Kind) -> bool| nodes.iter().filter(|node| kind(&node.kind)).count();
        Self {
            heard: vec![None; count(|kind| matches!(kind, Kind::Heard(_)))],
            spots: vec![None; count(|kind| matches!(kind, Kind::FindSpot(_)))],
        }
    }

    fn is_blank(&self) -> bool {
        self.heard.iter().all(Option::is_none) && self.spots.iter().all(Option::is_none)
    }
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    /// One past the last node of this subtree; children follow in order.
    end: usize,
}

#[derive(Clone, Debug)]
enum Kind {
    Selector,
    Sequence,
    Within(usize, f64),
    CanSee(usize, Sight, Option<usize>),
    Heard(Ear),
    IsSet(usize),
    MoveToTag(usize),
    MoveTo(usize),
    FindSpot(Arc<Finder>),
    Wait(f64),
    Set(usize, Option<Value>),
    /// A Script Task (true) or Script Check (false) and its function.
    Script(Arc<str>, bool),
}

/// A Heard Noise node's settings as Play uses them.
#[derive(Clone, Debug)]
struct Ear {
    tag: Option<Arc<str>>,
    memory: f64,
    store: Option<usize>,
    /// The node's place among the tree's Heard Noise nodes.
    slot: usize,
}

impl Kind {
    fn is_condition(&self) -> bool {
        matches!(
            self,
            Self::Within(..)
                | Self::CanSee(..)
                | Self::Heard(_)
                | Self::IsSet(_)
                | Self::Script(_, false)
        )
    }
}

/// One Script Task or Script Check call.
pub(crate) struct ScriptCall<'a> {
    /// The Behavior Tree's component ID.
    pub(crate) tree: &'a str,
    /// The tree's object row.
    pub(crate) owner: usize,
    pub(crate) function: &'a str,
    /// A task, which may return "running"; otherwise a check.
    pub(crate) task: bool,
    /// Seconds since the task started running; 0 on its first call.
    pub(crate) seconds: f64,
    /// The tree's blackboard as the walk has it; the call may change it.
    pub(crate) board: &'a mut Vec<Option<Value>>,
}

/// What a script node's call came to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScriptAnswer {
    Running,
    Success,
    Failure,
    /// The node fails, and logs this reason once.
    Failed(String),
}

pub(crate) type ScriptRunner<'a> = &'a dyn Fn(ScriptCall<'_>) -> ScriptAnswer;

/// A script node's failure, logged when its tick commits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TreeLog {
    /// The Behavior Tree's component ID.
    pub(crate) tree: String,
    /// The tree's object row.
    pub(crate) owner: usize,
    pub(crate) message: String,
    index: usize,
    node: usize,
}

#[derive(Clone, Copy, Debug)]
struct Running {
    node: usize,
    since: f64,
    goal: Option<Goal>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Destination {
    Object(usize),
    Point,
}

#[derive(Clone, Copy, Debug)]
struct Goal {
    destination: Destination,
    position: DVec3,
    requested_at: f64,
    token: NonZeroU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Success,
    Failure,
    Running,
}

/// What a tree tick needs besides the tree.
pub(super) struct TreeTick<'a, E, P> {
    pub(super) nav: &'a NavRuntime,
    /// The tick's queries, whose budget Find Spot shares with scripts.
    pub(super) queries: &'a NavQueries,
    pub(super) time: f64,
    pub(super) tick: NonZeroU64,
    pub(super) enabled: &'a E,
    pub(super) position: &'a P,
    /// An object's forward, its +Z axis in the world, at any length.
    pub(super) forward: &'a dyn Fn(usize) -> DVec3,
    pub(super) physics: Option<&'a PhysicsState>,
    pub(super) parents: &'a [Option<usize>],
    pub(super) writes: &'a [BoardWrite],
    /// Noises made so far this tick.
    pub(super) noises: &'a [Noise],
    /// Runs script nodes' functions; without it they fail.
    pub(super) scripts: Option<ScriptRunner<'a>>,
}

/// Changes become visible only if the normal simulation tick commits.
#[derive(Default)]
pub(super) struct TreeStage {
    changes: Vec<Change>,
    /// How many of the tick's noises the trees heard; `None` where no tree
    /// ran.
    pub(super) heard: Option<usize>,
    pub(super) logs: Vec<TreeLog>,
}

/// One tree's next state; the parts that stay as they are are `None`.
struct Change {
    index: usize,
    running: Option<Running>,
    board: Option<Board>,
    memory: Option<Memory>,
}

impl TreeRuntime {
    pub(super) fn new(scene: &ComponentScene, agents: &[NavAgentSlot]) -> Self {
        let mut next = Self::default();
        let mut tags = HashMap::new();
        let mut objects: Option<HashMap<&str, usize>> = None;
        for (slot, agent) in agents.iter().enumerate().filter(|(_, agent)| agent.enabled) {
            let Some((id, authored)) =
                scene.objects[agent.owner]
                    .components
                    .iter()
                    .find_map(|part| match &part.kind {
                        Component::BehaviorTree(tree) if part.enabled => Some((&part.id, tree)),
                        _ => None,
                    })
            else {
                continue;
            };
            let objects = objects.get_or_insert_with(|| {
                scene
                    .objects
                    .iter()
                    .enumerate()
                    .map(|(row, object)| (object.id.as_str(), row))
                    .collect()
            });
            let object = |id: &str| objects.get(id).copied();
            let keys: HashMap<_, _> = authored
                .blackboard
                .iter()
                .enumerate()
                .map(|(index, entry)| (entry.name.as_str(), (index, entry.kind)))
                .collect();
            let mut nodes = Vec::new();
            let (mut ears, mut finders) = (0, 0);
            flatten(&authored.root, &mut nodes, &mut |node| {
                let mut tag = |name: &str| {
                    let next = tags.len();
                    *tags.entry(name.to_owned()).or_insert(next)
                };
                let key = |name: &str| keys[name].0;
                match node {
                    BtNode::Selector { .. } => Kind::Selector,
                    BtNode::Sequence { .. } => Kind::Sequence,
                    BtNode::TargetWithin {
                        tag: name,
                        distance,
                    } => Kind::Within(tag(name), *distance),
                    BtNode::CanSee {
                        tag: name,
                        distance,
                        angle,
                        eye_height,
                        target_height,
                        blocking_layers,
                        store,
                    } => Kind::CanSee(
                        tag(name),
                        Sight::new(
                            *distance,
                            *angle,
                            [*eye_height, *target_height],
                            *blocking_layers,
                        ),
                        store.as_deref().map(key),
                    ),
                    BtNode::HeardNoise { tag, memory, store } => {
                        ears += 1;
                        Kind::Heard(Ear {
                            tag: tag.as_deref().map(Into::into),
                            memory: *memory,
                            store: store.as_deref().map(key),
                            slot: ears - 1,
                        })
                    }
                    BtNode::BlackboardIsSet { key: name } => Kind::IsSet(key(name)),
                    BtNode::MoveToTag { tag: name } => Kind::MoveToTag(tag(name)),
                    BtNode::MoveTo { key: name } => Kind::MoveTo(key(name)),
                    BtNode::FindSpot {
                        store,
                        radius,
                        count,
                        interval,
                        rules,
                    } => {
                        finders += 1;
                        Kind::FindSpot(Arc::new(Finder {
                            key: key(store),
                            radius: *radius,
                            count: *count as usize,
                            interval: *interval,
                            rules: rules.iter().map(|rule| Rule::new(rule, &mut tag)).collect(),
                            slot: finders - 1,
                        }))
                    }
                    BtNode::Wait { seconds } => Kind::Wait(*seconds),
                    BtNode::ScriptTask { function } => Kind::Script(function.as_str().into(), true),
                    BtNode::ScriptCheck { function } => {
                        Kind::Script(function.as_str().into(), false)
                    }
                    BtNode::SetBlackboard { key: name, value } => {
                        let (index, kind) = keys[name.as_str()];
                        Kind::Set(
                            index,
                            value
                                .as_ref()
                                .and_then(|value| Value::from_authored(value, kind, object)),
                        )
                    }
                }
            });
            let board = authored
                .blackboard
                .iter()
                .map(|entry| {
                    entry
                        .value
                        .as_ref()
                        .and_then(|value| Value::from_authored(value, entry.kind, object))
                })
                .collect();
            next.trees.push(Tree {
                id: id.clone(),
                owner: agent.owner,
                slot,
                nav_id: agent.id.clone(),
                nav_agent: agent.agent.clone(),
                authored: authored.clone(),
                logged: vec![false; nodes.len()],
                memory: Memory::new(&nodes),
                nodes,
                board: Arc::new(board),
                running: None,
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
        next.publish();
        next
    }

    fn publish(&mut self) {
        self.boards = Arc::new(
            self.trees
                .iter()
                .map(|tree| (tree.id.clone(), Arc::clone(&tree.board)))
                .collect(),
        );
    }

    pub(super) fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }

    /// Whether any tree has a Script Task or Script Check.
    pub(super) fn has_script_nodes(&self) -> bool {
        self.trees.iter().any(|tree| {
            tree.nodes
                .iter()
                .any(|node| matches!(node.kind, Kind::Script(..)))
        })
    }

    /// What a callback pass needs to count its noises.
    pub(super) fn noise_room(&self) -> NoiseRoom {
        self.noises.room()
    }

    /// Noises made outside a simulated tick, for the next one.
    pub(super) fn wait_noises(&mut self, made: &[Noise]) {
        self.noises.wait(made);
    }

    /// Writes from scripts' `on_start`, before the first tick.
    pub(super) fn apply(&mut self, writes: &[BoardWrite]) {
        if writes.is_empty() {
            return;
        }
        for tree in &mut self.trees {
            for write in writes.iter().filter(|write| write.component == tree.id) {
                Arc::make_mut(&mut tree.board)[write.key] = write.value.clone();
            }
        }
        self.publish();
    }

    /// Committed blackboards, as scripts read them at the tick's start.
    pub(super) fn boards(&self) -> &Arc<Boards> {
        &self.boards
    }

    /// Carry running state across a live edit or population change. A tree
    /// keeps its blackboard while its keys are unchanged and its running
    /// node while its nodes are unchanged too.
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
        next.noises = std::mem::take(&mut self.noises);
        let remap = |row: usize| {
            object_indices
                .get(old_scene.objects[row].id.as_str())
                .copied()
        };
        let mut old: HashMap<_, _> = self
            .trees
            .iter()
            .map(|tree| (tree.id.as_str(), tree))
            .collect();
        for tree in &mut next.trees {
            let Some(previous) = old.remove(tree.id.as_str()) else {
                continue;
            };
            let same_route = tree.nav_id == previous.nav_id && tree.nav_agent == previous.nav_agent;
            if tree.authored.blackboard == previous.authored.blackboard {
                tree.board = Arc::new(
                    previous
                        .board
                        .iter()
                        .map(|value| match value {
                            Some(Value::Object(row)) => remap(*row).map(Value::Object),
                            other => other.clone(),
                        })
                        .collect(),
                );
            }
            if tree.authored.root == previous.authored.root {
                tree.logged.clone_from(&previous.logged);
                tree.memory.clone_from(&previous.memory);
            }
            let keep = tree.authored.root == previous.authored.root
                && hierarchy.effectively_enabled[tree.owner];
            match previous.running.filter(|_| keep) {
                Some(mut running) => {
                    if let Some(goal) = &mut running.goal {
                        let moved = match goal.destination {
                            Destination::Object(row) => remap(row)
                                .filter(|&row| hierarchy.effectively_enabled[row])
                                .map(Destination::Object),
                            Destination::Point => Some(Destination::Point),
                        };
                        match moved.filter(|_| same_route) {
                            Some(destination) => goal.destination = destination,
                            None => {
                                nav.clear_controller_route(&previous.nav_id);
                                running.goal = None;
                            }
                        }
                    }
                    tree.running = Some(running);
                }
                None => nav.clear_controller_route(&previous.nav_id),
            }
        }
        for previous in old.values() {
            nav.clear_controller_route(&previous.nav_id);
        }
        next.publish();
        *self = next;
    }

    pub(super) fn snapshots(
        &self,
        scene: &ComponentScene,
    ) -> BTreeMap<String, BehaviorTreeSnapshot> {
        self.trees
            .iter()
            .map(|tree| {
                let running = tree
                    .running
                    .map(|running| path_of(&tree.nodes, running.node));
                let blackboard = tree
                    .authored
                    .blackboard
                    .iter()
                    .zip(tree.board.iter())
                    .map(|(entry, value)| {
                        (
                            entry.name.clone(),
                            entry.kind,
                            value.as_ref().map(|value| value.authored(scene)),
                        )
                    })
                    .collect();
                let spots = tree
                    .nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(index, node)| {
                        let Kind::FindSpot(finder) = &node.kind else {
                            return None;
                        };
                        let spot = tree.memory.spots[finder.slot].as_ref()?;
                        Some((path_of(&tree.nodes, index), Arc::clone(&spot.report)))
                    })
                    .collect();
                (
                    tree.id.clone(),
                    BehaviorTreeSnapshot {
                        running,
                        blackboard,
                        spots,
                    },
                )
            })
            .collect()
    }

    pub(super) fn stage<E, P>(
        &self,
        tick: &TreeTick<'_, E, P>,
        commands: &mut Vec<ControllerCommand>,
    ) -> TreeStage
    where
        E: Fn(usize) -> bool,
        P: Fn(usize) -> DVec3,
    {
        let mut stage = TreeStage {
            heard: Some(tick.noises.len()),
            ..TreeStage::default()
        };
        for (index, tree) in self.trees.iter().enumerate() {
            let mut board = None;
            for write in tick
                .writes
                .iter()
                .filter(|write| write.component == tree.id)
            {
                board.get_or_insert_with(|| (*tree.board).clone())[write.key] = write.value.clone();
            }
            if !(tick.enabled)(tree.owner) {
                if let Some(running) = tree.running {
                    if running.goal.is_some() && self.owns_route(tick.nav, tree, running) {
                        commands.push((tree.slot, NavCommand::Stop, tick.tick));
                    }
                }
                // An inactive agent hears nothing and forgets what it heard.
                let memory = (!tree.memory.is_blank()).then(|| Memory::new(&tree.nodes));
                if tree.running.is_some() || board.is_some() || memory.is_some() {
                    stage.changes.push(Change {
                        index,
                        running: None,
                        board: board.map(Arc::new),
                        memory,
                    });
                }
                continue;
            }
            let mut walk = Walk {
                runtime: self,
                tree,
                index,
                tick,
                origin: (tick.position)(tree.owner),
                board: board.as_deref().unwrap_or(&tree.board).to_vec(),
                board_changed: board.is_some(),
                previous: tree.running,
                next: None,
                memory: tree.memory.clone(),
                remembered: false,
                commands,
                logs: &mut stage.logs,
            };
            walk.listen();
            walk.node(0);
            // A move that lost to another branch stops, unless a new move
            // sent its own destination this tick.
            if let Some(previous) = tree.running.filter(|running| running.goal.is_some()) {
                let moving_on = walk.next.is_some_and(|next| next.goal.is_some());
                if !moving_on && self.owns_route(tick.nav, tree, previous) {
                    walk.commands.push((tree.slot, NavCommand::Stop, tick.tick));
                }
            }
            let board = walk.board_changed.then(|| Arc::new(walk.board));
            let memory = walk.remembered.then_some(walk.memory);
            stage.changes.push(Change {
                index,
                running: walk.next,
                board,
                memory,
            });
        }
        stage
    }

    fn owns_route(&self, nav: &NavRuntime, tree: &Tree, running: Running) -> bool {
        let token = running.goal.map(|goal| goal.token);
        nav.states.get(&tree.nav_id).is_some_and(|route| {
            route.controller_request.is_some() && route.controller_request == token
        })
    }

    /// The noises of a simulated tick whose stage committed: `made` is all
    /// of them, of which its trees heard the first `heard`.
    pub(super) fn commit_noises(&mut self, made: &[Noise], heard: usize) {
        self.noises.advance(made, heard);
    }

    pub(super) fn commit(&mut self, stage: TreeStage) {
        for log in &stage.logs {
            self.trees[log.index].logged[log.node] = true;
        }
        let mut published = false;
        for change in stage.changes {
            let tree = &mut self.trees[change.index];
            tree.running = change.running;
            if let Some(memory) = change.memory {
                tree.memory = memory;
            }
            if let Some(board) = change.board {
                tree.board = board;
                published = true;
            }
        }
        if published {
            self.publish();
        }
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
}

fn flatten(node: &BtNode, nodes: &mut Vec<Node>, kind: &mut impl FnMut(&BtNode) -> Kind) {
    let index = nodes.len();
    nodes.push(Node {
        kind: kind(node),
        end: 0,
    });
    for child in node.children().unwrap_or_default() {
        flatten(child, nodes, kind);
    }
    nodes[index].end = nodes.len();
}

fn children(nodes: &[Node], parent: usize) -> impl Iterator<Item = usize> + '_ {
    let end = nodes[parent].end;
    std::iter::successors(Some(parent + 1), move |&child| {
        Some(nodes[child].end).filter(|&next| next < end)
    })
    .take_while(move |&child| child < end)
}

/// The index path of a flattened node.
fn path_of(nodes: &[Node], target: usize) -> String {
    let mut path = String::from("root");
    let mut at = 0;
    while at != target {
        let (index, child) = children(nodes, at)
            .enumerate()
            .find(|&(_, child)| child <= target && target < nodes[child].end)
            .expect("the target is inside this subtree");
        path.push_str(&format!(".children[{index}]"));
        at = child;
    }
    path
}

struct Walk<'a, 'b, E, P> {
    runtime: &'a TreeRuntime,
    tree: &'a Tree,
    /// The tree's place in the runtime.
    index: usize,
    tick: &'a TreeTick<'b, E, P>,
    origin: DVec3,
    board: Vec<Option<Value>>,
    board_changed: bool,
    previous: Option<Running>,
    next: Option<Running>,
    memory: Memory,
    /// Whether `memory` changed.
    remembered: bool,
    commands: &'a mut Vec<ControllerCommand>,
    logs: &'a mut Vec<TreeLog>,
}

impl<E, P> Walk<'_, '_, E, P>
where
    E: Fn(usize) -> bool,
    P: Fn(usize) -> DVec3,
{
    /// Every Heard Noise node takes in the tick's noises, whether or not the
    /// walk reaches it. A noise heard this tick replaces an older one.
    fn listen(&mut self) {
        if self.memory.heard.is_empty() {
            return;
        }
        for node in &self.tree.nodes {
            let Kind::Heard(ear) = &node.kind else {
                continue;
            };
            let noises = self.runtime.noises.heard(self.tick.noises);
            if let Some(position) = hearing::nearest(self.origin, ear.tag.as_deref(), noises) {
                self.memory.heard[ear.slot] = Some(Heard {
                    position,
                    at: self.tick.time,
                });
                self.remembered = true;
            }
        }
    }

    fn node(&mut self, index: usize) -> Status {
        let nodes = &self.tree.nodes;
        match nodes[index].kind {
            Kind::Selector => {
                for child in children(nodes, index) {
                    let status = self.node(child);
                    if status != Status::Failure {
                        return status;
                    }
                }
                Status::Failure
            }
            Kind::Sequence => {
                let resume = self.previous.and_then(|running| {
                    children(nodes, index)
                        .find(|&child| child <= running.node && running.node < nodes[child].end)
                });
                for child in children(nodes, index) {
                    if resume.is_some_and(|resume| child < resume) {
                        // Done earlier in this run; conditions are checked again.
                        if nodes[child].kind.is_condition() && self.node(child) == Status::Failure {
                            return Status::Failure;
                        }
                        continue;
                    }
                    let status = self.node(child);
                    if status != Status::Success {
                        return status;
                    }
                }
                Status::Success
            }
            Kind::Within(tag, distance) => self
                .nearest(tag)
                .filter(|(_, _, squared)| squared.sqrt() <= distance)
                .map_or(Status::Failure, |_| Status::Success),
            Kind::CanSee(tag, sight, store) => {
                let Some((target, at, squared)) = self.nearest(tag) else {
                    return Status::Failure;
                };
                if squared.sqrt() > sight.distance || !self.sees(sight, target, at) {
                    return Status::Failure;
                }
                if let Some(key) = store {
                    self.set(key, Some(Value::Object(target)));
                }
                Status::Success
            }
            Kind::Heard(ref ear) => {
                let heard = self.memory.heard[ear.slot]
                    .filter(|heard| self.tick.time - heard.at <= ear.memory + 1e-9);
                let Some(heard) = heard else {
                    return Status::Failure;
                };
                if let Some(key) = ear.store {
                    self.set(key, Some(Value::Vector(heard.position)));
                }
                Status::Success
            }
            Kind::IsSet(key) => {
                let set = match &self.board[key] {
                    Some(Value::Object(row)) => (self.tick.enabled)(*row),
                    value => value.is_some(),
                };
                if set {
                    Status::Success
                } else {
                    Status::Failure
                }
            }
            Kind::FindSpot(ref finder) => self.find_spot(index, finder),
            Kind::Wait(seconds) => {
                let since = self
                    .previous
                    .filter(|running| running.node == index)
                    .map_or(self.tick.time, |running| running.since);
                if self.tick.time - since >= seconds - 1e-9 {
                    Status::Success
                } else {
                    self.next = Some(Running {
                        node: index,
                        since,
                        goal: None,
                    });
                    Status::Running
                }
            }
            Kind::Set(key, ref value) => {
                self.set(key, value.clone());
                Status::Success
            }
            Kind::Script(ref function, task) => self.script(index, function, task),
            Kind::MoveToTag(tag) => match self.nearest(tag) {
                Some((target, at, _)) => self.move_to(index, Destination::Object(target), at),
                None => Status::Failure,
            },
            Kind::MoveTo(key) => match self.board[key] {
                Some(Value::Object(row)) if (self.tick.enabled)(row) => {
                    self.move_to(index, Destination::Object(row), (self.tick.position)(row))
                }
                Some(Value::Vector(at)) => self.move_to(index, Destination::Point, at),
                _ => Status::Failure,
            },
        }
    }

    /// Call a script node's function. A task keeps its start time while it
    /// returns "running"; anything that goes wrong fails the node.
    fn script(&mut self, index: usize, function: &str, task: bool) -> Status {
        let time = self.tick.time;
        let since = self
            .previous
            .filter(|running| task && running.node == index)
            .map_or(time, |running| running.since);
        let answer = match self.tick.scripts {
            Some(run) => {
                let before = self.board.clone();
                let answer = run(ScriptCall {
                    tree: &self.tree.id,
                    owner: self.tree.owner,
                    function,
                    task,
                    seconds: time - since,
                    board: &mut self.board,
                });
                if self.board != before {
                    self.board_changed = true;
                }
                answer
            }
            None => ScriptAnswer::Failed(format!("No Script on this object offers {function}.")),
        };
        match answer {
            ScriptAnswer::Success => Status::Success,
            ScriptAnswer::Failure => Status::Failure,
            ScriptAnswer::Running if task => {
                self.next = Some(Running {
                    node: index,
                    since,
                    goal: None,
                });
                Status::Running
            }
            ScriptAnswer::Running => {
                self.log(
                    index,
                    format!("{function} returned \"running\"; return true or false."),
                );
                Status::Failure
            }
            ScriptAnswer::Failed(reason) => {
                self.log(index, reason);
                Status::Failure
            }
        }
    }

    /// Log a script node's failure once a Play session.
    fn log(&mut self, node: usize, reason: String) {
        if self.tree.logged[node] || reason.is_empty() {
            return;
        }
        self.logs.push(TreeLog {
            tree: self.tree.id.clone(),
            owner: self.tree.owner,
            message: format!(
                "Behavior Tree {}: {reason}",
                path_of(&self.tree.nodes, node)
            ),
            index: self.index,
            node,
        });
    }

    fn set(&mut self, key: usize, value: Option<Value>) {
        if self.board[key] != value {
            self.board[key] = value;
            self.board_changed = true;
        }
    }

    fn nearest(&self, tag: usize) -> Option<(usize, DVec3, f64)> {
        self.runtime.nearest(
            tag,
            self.tree.owner,
            self.origin,
            self.tick.enabled,
            self.tick.position,
        )
    }

    fn move_to(&mut self, index: usize, destination: Destination, at: DVec3) -> Status {
        let tick = self.tick;
        let previous = self
            .previous
            .filter(|running| running.node == index)
            .and_then(|running| Some((running.since, running.goal?)))
            .filter(|(_, goal)| goal.destination == destination);
        let since = previous.map_or(tick.time, |(since, _)| since);
        if let Some((_, goal)) = previous {
            let status = tick
                .nav
                .states
                .get(&self.tree.nav_id)
                .filter(|route| route.controller_request == Some(goal.token))
                .map(|route| route.status);
            match status {
                Some(NavStatus::Arrived) => return Status::Success,
                Some(NavStatus::Unreachable) => return Status::Failure,
                Some(NavStatus::Moving) => {
                    let moved = goal.position.distance_squared(at)
                        >= REPATH_DISTANCE * REPATH_DISTANCE
                        && tick.time >= goal.requested_at + REPATH_INTERVAL;
                    if !moved {
                        self.next = Some(Running {
                            node: index,
                            since,
                            goal: Some(goal),
                        });
                        return Status::Running;
                    }
                }
                // A script or a stop took the route; ask again.
                Some(NavStatus::Idle) | None => {}
            }
        }
        self.commands.push((
            self.tree.slot,
            NavCommand::Destination(at.to_array()),
            tick.tick,
        ));
        self.next = Some(Running {
            node: index,
            since,
            goal: Some(Goal {
                destination,
                position: at,
                requested_at: tick.time,
                token: tick.tick,
            }),
        });
        Status::Running
    }
}

#[cfg(test)]
#[path = "behavior_tree_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "behavior_tree_script_tests.rs"]
mod script_tests;

#[cfg(test)]
#[path = "behavior_tree_sight_tests.rs"]
mod sight_tests;

#[cfg(test)]
#[path = "behavior_tree_hearing_tests.rs"]
mod hearing_tests;

#[cfg(test)]
#[path = "behavior_tree_spots_tests.rs"]
mod spots_tests;
