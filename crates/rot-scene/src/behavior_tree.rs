//! A behaviour tree with a per-agent blackboard, run without Lua on a Nav Agent.
//!
//! Nodes are named by their index path from the root, for example
//! `root.children[0].children[1]`; refusals and Play report that path.

use crate::{
    component_scene::{Component, ComponentInstance},
    validate_id, validate_name, SceneError,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_NODES: usize = 256;
pub const MAX_DEPTH: usize = 32;
pub const MAX_KEYS: usize = 256;
pub const MAX_TEXT_BYTES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BehaviorTree {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blackboard: Vec<BlackboardEntry>,
    #[serde(skip_serializing_if = "root_is_default")]
    pub root: BtNode,
}

impl Default for BehaviorTree {
    fn default() -> Self {
        Self {
            blackboard: Vec::new(),
            root: default_root(),
        }
    }
}

fn default_root() -> BtNode {
    BtNode::Selector {
        children: vec![BtNode::Wait { seconds: 1.0 }],
    }
}

fn root_is_default(root: &BtNode) -> bool {
    *root == default_root()
}

/// One named, typed value the tree and scripts read and write.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlackboardEntry {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: BlackboardType,
    /// The value at the start of Play; unset when absent. An object is its ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<BlackboardValue>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlackboardType {
    #[default]
    Number,
    Boolean,
    Text,
    Vector,
    Object,
}

impl BlackboardType {
    pub const ALL: [Self; 5] = [
        Self::Number,
        Self::Boolean,
        Self::Text,
        Self::Vector,
        Self::Object,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Text => "text",
            Self::Vector => "vector",
            Self::Object => "object",
        }
    }

    /// A value of this type for a new row or a new Set Blackboard node.
    pub fn sample(self) -> BlackboardValue {
        match self {
            Self::Number => BlackboardValue::Number(0.0),
            Self::Boolean => BlackboardValue::Boolean(true),
            Self::Text => BlackboardValue::Text(String::new()),
            Self::Vector => BlackboardValue::Vector([0.0; 3]),
            Self::Object => BlackboardValue::Text("object".into()),
        }
    }
}

/// An authored value. Objects are written as their object ID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BlackboardValue {
    Boolean(bool),
    Number(f64),
    Vector([f64; 3]),
    Text(String),
}

impl BlackboardValue {
    /// Whether this value can be stored in a key of `kind`.
    pub fn fits(&self, kind: BlackboardType) -> Result<(), String> {
        let fits = match (self, kind) {
            (Self::Number(value), BlackboardType::Number) => value.is_finite(),
            (Self::Boolean(_), BlackboardType::Boolean) => true,
            (Self::Text(text), BlackboardType::Text) => text.len() <= MAX_TEXT_BYTES,
            (Self::Vector(value), BlackboardType::Vector) => value.iter().all(|v| v.is_finite()),
            (Self::Text(id), BlackboardType::Object) => validate_id(id).is_ok(),
            _ => false,
        };
        if fits {
            Ok(())
        } else {
            Err(format!("Use {} {} value.", article(kind), kind.name()))
        }
    }
}

fn article(kind: BlackboardType) -> &'static str {
    if kind == BlackboardType::Object {
        "an"
    } else {
        "a"
    }
}

/// A Can See angle that leaves nothing out.
pub const FULL_ANGLE: f64 = 360.0;
/// The most an Eye Height or Target Height adds or takes away.
pub const MAX_HEIGHT_OFFSET: f64 = 1000.0;

fn full_angle() -> f64 {
    FULL_ANGLE
}

fn is_full_angle(angle: &f64) -> bool {
    *angle == FULL_ANGLE
}

/// Seconds a Heard Noise node remembers a noise for when none is given.
pub const DEFAULT_MEMORY: f64 = 5.0;

fn default_memory() -> f64 {
    DEFAULT_MEMORY
}

/// The fewest and most points a Find Spot node looks at.
pub const MIN_SPOT_COUNT: u32 = 5;
pub const MAX_SPOT_COUNT: u32 = 256;
/// The farthest a Find Spot node looks from its agent.
pub const MAX_SPOT_RADIUS: f64 = 100.0;
/// The shortest time between two searches of one Find Spot node.
pub const MIN_SPOT_INTERVAL: f64 = 0.1;
pub const MAX_SPOT_RULES: usize = 8;
pub const MAX_SPOT_WEIGHT: f64 = 1000.0;

/// Which end of a distance a rule scores higher.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotPrefer {
    #[default]
    Near,
    Far,
}

/// One rule of a Find Spot node: a value from 0 to 1 for each point, times
/// the weight. A tag stands for the nearest enabled object that has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SpotRule {
    /// How near the point is to the agent, or how far from it.
    AgentDistance {
        #[serde(default)]
        prefer: SpotPrefer,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        weight: f64,
    },
    /// How near the point is to a tagged object, or how far from it.
    TagDistance {
        tag: String,
        #[serde(default)]
        prefer: SpotPrefer,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        weight: f64,
    },
    /// 1 when a collider is between the tagged object and the point.
    HiddenFrom {
        tag: String,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        weight: f64,
        /// Leaves out points that are not hidden.
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        required: bool,
    },
    /// 1 when nothing is between the tagged object and the point.
    VisibleTo {
        tag: String,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        weight: f64,
        /// Leaves out points that are not visible.
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        required: bool,
    },
}

impl SpotRule {
    pub fn tag(&self) -> Option<&str> {
        match self {
            Self::AgentDistance { .. } => None,
            Self::TagDistance { tag, .. }
            | Self::HiddenFrom { tag, .. }
            | Self::VisibleTo { tag, .. } => Some(tag),
        }
    }

    pub fn weight(&self) -> f64 {
        match self {
            Self::AgentDistance { weight, .. }
            | Self::TagDistance { weight, .. }
            | Self::HiddenFrom { weight, .. }
            | Self::VisibleTo { weight, .. } => *weight,
        }
    }
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

fn default_spot_radius() -> f64 {
    10.0
}

fn default_spot_count() -> u32 {
    64
}

/// Whether `tag` can be an object's tag, or a noise's: 1 to 128 bytes
/// without surrounding spaces or control characters.
pub fn valid_tag(tag: &str) -> bool {
    validate_name(Some(tag)).is_ok()
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn all_layers() -> u32 {
    u32::MAX
}

fn is_all_layers(layers: &u32) -> bool {
    *layers == u32::MAX
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BtNode {
    /// Tries its children from the first and stops at the first that does
    /// not fail, so a higher child pre-empts a lower one every tick.
    Selector {
        #[serde(default)]
        children: Vec<BtNode>,
    },
    /// Runs its children in order and stops at the first that does not
    /// succeed; it resumes a running child on the next tick.
    Sequence {
        #[serde(default)]
        children: Vec<BtNode>,
    },
    TargetWithin {
        tag: String,
        distance: f64,
    },
    CanSee {
        tag: String,
        distance: f64,
        /// Degrees across, centred on the agent's forward (+Z) and measured
        /// on the ground plane; 360 sees all round.
        #[serde(default = "full_angle", skip_serializing_if = "is_full_angle")]
        angle: f64,
        /// Added to the height of the agent's position, where the ray starts.
        #[serde(default, skip_serializing_if = "is_zero")]
        eye_height: f64,
        /// Added to the height of the target's position, where the ray ends.
        #[serde(default, skip_serializing_if = "is_zero")]
        target_height: f64,
        /// The collision layers whose colliders hide the target, a bit per
        /// layer.
        #[serde(default = "all_layers", skip_serializing_if = "is_all_layers")]
        blocking_layers: u32,
        /// An object key that receives the object seen.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        store: Option<String>,
    },
    /// Succeeds when a noise a script made with `host.ai.noise` reached the
    /// agent this tick or within the last `memory` seconds.
    HeardNoise {
        /// Only noises with this tag; any noise when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// Seconds of game time a noise is remembered; 0 is its tick alone.
        #[serde(default = "default_memory")]
        memory: f64,
        /// A vector key that receives the noise's position.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        store: Option<String>,
    },
    BlackboardIsSet {
        key: String,
    },
    MoveToTag {
        tag: String,
    },
    /// Walks to the object or position in a blackboard key.
    MoveTo {
        key: String,
    },
    /// Scores points on the ground about the agent and stores the best. It
    /// fails when no point passes its rules.
    FindSpot {
        /// A vector key that receives the point.
        store: String,
        #[serde(default = "default_spot_radius")]
        radius: f64,
        /// At most this many points, spread evenly over the circle.
        #[serde(default = "default_spot_count")]
        count: u32,
        /// Seconds of game time the last answer is kept before it looks again.
        #[serde(default = "one")]
        interval: f64,
        rules: Vec<SpotRule>,
    },
    Wait {
        seconds: f64,
    },
    /// Sets the key, or clears it when there is no value.
    SetBlackboard {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<BlackboardValue>,
    },
    /// Calls a function a Script on the same object offers, each tick the
    /// node runs. It returns "running", "success" or "failure".
    ScriptTask {
        function: String,
    },
    /// Calls a function a Script on the same object offers; true succeeds
    /// and false fails.
    ScriptCheck {
        function: String,
    },
}

/// The longest function name a Script Task or Script Check can name, as a
/// Script's `functions` table allows.
pub const MAX_FUNCTION_BYTES: usize = 128;

/// Whether `name` can name a Script Task's or Script Check's function: a
/// Lua name of 1 to 128 ASCII letters, digits and '_'.
pub fn valid_function_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FUNCTION_BYTES
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl BtNode {
    pub fn children(&self) -> Option<&[BtNode]> {
        match self {
            Self::Selector { children } | Self::Sequence { children } => Some(children),
            _ => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<BtNode>> {
        match self {
            Self::Selector { children } | Self::Sequence { children } => Some(children),
            _ => None,
        }
    }

    /// Conditions answer at once and change nothing but a store key.
    pub fn is_condition(&self) -> bool {
        matches!(
            self,
            Self::TargetWithin { .. }
                | Self::CanSee { .. }
                | Self::HeardNoise { .. }
                | Self::BlackboardIsSet { .. }
                | Self::ScriptCheck { .. }
        )
    }

    /// Visits this node and its descendants in order with their paths and depths.
    pub fn walk(&self, path: &str, depth: usize, visit: &mut impl FnMut(&BtNode, &str, usize)) {
        visit(self, path, depth);
        if let Some(children) = self.children() {
            for (index, child) in children.iter().enumerate() {
                child.walk(&format!("{path}.children[{index}]"), depth + 1, visit);
            }
        }
    }

    /// The node at an index path such as `root.children[0]`.
    pub fn at_path(&self, path: &str) -> Option<&BtNode> {
        let mut node = self;
        let mut rest = path.strip_prefix("root")?;
        while !rest.is_empty() {
            let after = rest.strip_prefix(".children[")?;
            let end = after.find(']')?;
            let index: usize = after[..end].parse().ok()?;
            node = node.children()?.get(index)?;
            rest = &after[end + 1..];
        }
        Some(node)
    }
}

impl BehaviorTree {
    pub fn key(&self, name: &str) -> Option<&BlackboardEntry> {
        self.blackboard.iter().find(|entry| entry.name == name)
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        let invalid = |at: &str, reason: &str| {
            SceneError::Invalid(format!("Invalid Behavior Tree. {at}: {reason}"))
        };
        if self.blackboard.len() > MAX_KEYS {
            return Err(invalid(
                "blackboard",
                &format!("Use at most {MAX_KEYS} keys."),
            ));
        }
        let mut keys = HashMap::with_capacity(self.blackboard.len());
        for (index, entry) in self.blackboard.iter().enumerate() {
            let at = format!("blackboard[{index}]");
            validate_id(&entry.name).map_err(|_| {
                invalid(
                    &at,
                    "Key names use 1 to 128 ASCII letters, digits, '-', '_' or '.'.",
                )
            })?;
            if keys.insert(entry.name.as_str(), entry.kind).is_some() {
                return Err(invalid(&at, &format!("Key {} is repeated.", entry.name)));
            }
            if let Some(value) = &entry.value {
                value
                    .fits(entry.kind)
                    .map_err(|reason| invalid(&at, &reason))?;
            }
        }
        let mut count = 0;
        let mut failure = None;
        self.root.walk("root", 1, &mut |node, path, depth| {
            if failure.is_some() {
                return;
            }
            count += 1;
            failure = check_node(node, path, depth, count, &keys).err();
        });
        failure.map_or(Ok(()), |(path, reason)| Err(invalid(&path, &reason)))
    }
}

fn check_node(
    node: &BtNode,
    path: &str,
    depth: usize,
    count: usize,
    keys: &HashMap<&str, BlackboardType>,
) -> Result<(), (String, String)> {
    let fail = |reason: String| Err((path.to_owned(), reason));
    if count > MAX_NODES {
        return fail(format!("Use at most {MAX_NODES} nodes."));
    }
    if depth > MAX_DEPTH {
        return fail(format!("Nest at most {MAX_DEPTH} levels."));
    }
    let key =
        |name: &str, allowed: &[BlackboardType]| -> Result<BlackboardType, (String, String)> {
            let Some(&kind) = keys.get(name) else {
                return Err((
                    path.to_owned(),
                    format!("Blackboard key {name} is not declared."),
                ));
            };
            if !allowed.is_empty() && !allowed.contains(&kind) {
                let names: Vec<_> = allowed.iter().map(|kind| kind.name()).collect();
                return Err((
                    path.to_owned(),
                    format!(
                        "Key {name} is {}; use {} {} key.",
                        kind.name(),
                        article(allowed[0]),
                        names.join(" or ")
                    ),
                ));
            }
            Ok(kind)
        };
    let tag = |tag: &str| {
        validate_name(Some(tag)).map_err(|_| {
            (
                path.to_owned(),
                "Tags use 1 to 128 bytes without surrounding spaces.".to_owned(),
            )
        })
    };
    let amount = |value: f64| {
        if value.is_finite() && value >= 0.0 {
            Ok(())
        } else {
            Err((
                path.to_owned(),
                "Distances and times must be finite and nonnegative.".to_owned(),
            ))
        }
    };
    match node {
        BtNode::Selector { children } | BtNode::Sequence { children } => {
            if children.is_empty() {
                let name = if matches!(node, BtNode::Selector { .. }) {
                    "Selector"
                } else {
                    "Sequence"
                };
                return fail(format!("Add at least one child to the {name}."));
            }
        }
        BtNode::TargetWithin {
            tag: name,
            distance,
        } => {
            tag(name)?;
            amount(*distance)?;
        }
        BtNode::CanSee {
            tag: name,
            distance,
            angle,
            eye_height,
            target_height,
            blocking_layers: _,
            store,
        } => {
            tag(name)?;
            amount(*distance)?;
            if !(*angle > 0.0 && *angle <= FULL_ANGLE) {
                return fail("Angle must be above 0 and at most 360 degrees.".to_owned());
            }
            for height in [eye_height, target_height] {
                if !(-MAX_HEIGHT_OFFSET..=MAX_HEIGHT_OFFSET).contains(height) {
                    return fail("Eye and target heights must be from -1000 to 1000.".to_owned());
                }
            }
            if let Some(store) = store {
                key(store, &[BlackboardType::Object])?;
            }
        }
        BtNode::HeardNoise {
            tag: name,
            memory,
            store,
        } => {
            if let Some(name) = name {
                tag(name)?;
            }
            amount(*memory)?;
            if let Some(store) = store {
                key(store, &[BlackboardType::Vector])?;
            }
        }
        BtNode::BlackboardIsSet { key: name } => {
            key(name, &[])?;
        }
        BtNode::MoveToTag { tag: name } => tag(name)?,
        BtNode::MoveTo { key: name } => {
            key(name, &[BlackboardType::Object, BlackboardType::Vector])?;
        }
        BtNode::FindSpot {
            store,
            radius,
            count,
            interval,
            rules,
        } => {
            key(store, &[BlackboardType::Vector])?;
            if !(*radius > 0.0 && *radius <= MAX_SPOT_RADIUS) {
                return fail(format!(
                    "Radius must be above 0 and at most {MAX_SPOT_RADIUS}."
                ));
            }
            if !(MIN_SPOT_COUNT..=MAX_SPOT_COUNT).contains(count) {
                return fail(format!(
                    "Points must be from {MIN_SPOT_COUNT} to {MAX_SPOT_COUNT}."
                ));
            }
            if !(interval.is_finite() && *interval >= MIN_SPOT_INTERVAL) {
                return fail(format!(
                    "Interval must be at least {MIN_SPOT_INTERVAL} seconds."
                ));
            }
            if rules.is_empty() || rules.len() > MAX_SPOT_RULES {
                return fail(format!("Use 1 to {MAX_SPOT_RULES} rules."));
            }
            for rule in rules {
                if let Some(name) = rule.tag() {
                    tag(name)?;
                }
                if !(0.0..=MAX_SPOT_WEIGHT).contains(&rule.weight()) {
                    return fail(format!("Weights must be from 0 to {MAX_SPOT_WEIGHT}."));
                }
            }
        }
        BtNode::Wait { seconds } => amount(*seconds)?,
        BtNode::SetBlackboard { key: name, value } => {
            let kind = key(name, &[])?;
            if let Some(value) = value {
                value
                    .fits(kind)
                    .map_err(|reason| (path.to_owned(), format!("Key {name}: {reason}")))?;
            }
        }
        BtNode::ScriptTask { function } | BtNode::ScriptCheck { function } => {
            if !valid_function_name(function) {
                return fail(
                    "Function names use 1 to 128 ASCII letters, digits or '_', \
                     not starting with a digit."
                        .to_owned(),
                );
            }
        }
    }
    Ok(())
}

/// An object carries an AI Controller or a Behavior Tree, not both; a tree
/// needs a Nav Agent and is the only one on its object.
pub(crate) fn validate_owner(
    object: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut trees = components.iter().filter_map(|part| match &part.kind {
        Component::BehaviorTree(tree) => Some(tree),
        _ => None,
    });
    let Some(tree) = trees.next() else {
        return Ok(());
    };
    if trees.next().is_some() {
        return Err(SceneError::Invalid(format!(
            "Object {object} can have one Behavior Tree."
        )));
    }
    if components
        .iter()
        .any(|part| matches!(part.kind, Component::AiController(_)))
    {
        return Err(SceneError::Invalid(format!(
            "Object {object} has an AI Controller and a Behavior Tree. Keep one."
        )));
    }
    if !components
        .iter()
        .any(|part| matches!(part.kind, Component::NavAgent(_)))
    {
        return Err(SceneError::Invalid(format!(
            "Object {object} needs a Nav Agent for its Behavior Tree."
        )));
    }
    tree.validate()
}

#[cfg(test)]
#[path = "behavior_tree_tests.rs"]
mod tests;
