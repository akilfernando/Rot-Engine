//! Look At: turns a bone (a head, an eye) toward a target object after
//! animation, within left-right and up-down limits measured from the
//! animated pose, at a set speed. The solver and its place in the tick live
//! in `rot-behavior`.
use crate::component_scene::{Component, ObjectNode};
use crate::SceneError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One of a bone's own axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoneAxis {
    #[serde(rename = "x")]
    X,
    #[serde(rename = "-x")]
    NegX,
    #[serde(rename = "y")]
    Y,
    #[serde(rename = "-y")]
    NegY,
    #[default]
    #[serde(rename = "z")]
    Z,
    #[serde(rename = "-z")]
    NegZ,
}

impl BoneAxis {
    pub const ALL: [Self; 6] = [
        Self::Z,
        Self::NegZ,
        Self::X,
        Self::NegX,
        Self::Y,
        Self::NegY,
    ];

    /// The axis as a unit vector in the bone's own space.
    pub fn vector(self) -> [f64; 3] {
        match self {
            Self::X => [1.0, 0.0, 0.0],
            Self::NegX => [-1.0, 0.0, 0.0],
            Self::Y => [0.0, 1.0, 0.0],
            Self::NegY => [0.0, -1.0, 0.0],
            Self::Z => [0.0, 0.0, 1.0],
            Self::NegZ => [0.0, 0.0, -1.0],
        }
    }

    /// The axis left-right turns are made about: the bone's +Y, or its +Z
    /// when forward lies along Y.
    pub fn up(self) -> [f64; 3] {
        match self {
            Self::Y | Self::NegY => [0.0, 0.0, 1.0],
            _ => [0.0, 1.0, 0.0],
        }
    }

    /// As scene files write it.
    pub fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::NegX => "-x",
            Self::Y => "y",
            Self::NegY => "-y",
            Self::Z => "z",
            Self::NegZ => "-z",
        }
    }
}

/// Placed on the bone it turns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookAt {
    /// Object the bone turns toward. Without one the animation shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The bone's axis that points the way it faces.
    #[serde(skip_serializing_if = "is_z")]
    pub forward_axis: BoneAxis,
    /// 0 keeps the animated pose, 1 turns all the way.
    #[serde(skip_serializing_if = "is_full")]
    pub weight: f32,
    /// Degrees the bone may turn left or right of the animated pose.
    #[serde(skip_serializing_if = "is_default_left_right")]
    pub left_right_limit: f32,
    /// Degrees the bone may turn up or down from the animated pose.
    #[serde(skip_serializing_if = "is_default_up_down")]
    pub up_down_limit: f32,
    /// Degrees a second the turn may change by.
    #[serde(skip_serializing_if = "is_default_speed")]
    pub speed: f32,
    /// 0..1 of the turn the bone's parent (a neck) makes; the bone makes
    /// the rest.
    #[serde(skip_serializing_if = "is_zero")]
    pub parent_share: f32,
}

pub const DEFAULT_LEFT_RIGHT_LIMIT: f32 = 70.0;
pub const DEFAULT_UP_DOWN_LIMIT: f32 = 40.0;
pub const DEFAULT_SPEED: f32 = 240.0;
/// The fastest turn, in degrees a second.
pub const MAX_SPEED: f32 = 100_000.0;

fn is_z(axis: &BoneAxis) -> bool {
    *axis == BoneAxis::Z
}

fn is_full(value: &f32) -> bool {
    *value == 1.0
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_default_left_right(value: &f32) -> bool {
    *value == DEFAULT_LEFT_RIGHT_LIMIT
}

fn is_default_up_down(value: &f32) -> bool {
    *value == DEFAULT_UP_DOWN_LIMIT
}

fn is_default_speed(value: &f32) -> bool {
    *value == DEFAULT_SPEED
}

impl Default for LookAt {
    fn default() -> Self {
        Self {
            target: None,
            forward_axis: BoneAxis::Z,
            weight: 1.0,
            left_right_limit: DEFAULT_LEFT_RIGHT_LIMIT,
            up_down_limit: DEFAULT_UP_DOWN_LIMIT,
            speed: DEFAULT_SPEED,
            parent_share: 0.0,
        }
    }
}

impl LookAt {
    pub fn validate_settings(&self, component_id: &str) -> Result<(), SceneError> {
        let check = |ok: bool, what: &str| {
            if ok {
                Ok(())
            } else {
                Err(SceneError::Invalid(format!(
                    "Look At {component_id} {what}"
                )))
            }
        };
        check(
            (0.0..=1.0).contains(&self.weight),
            "weight must be in 0..=1",
        )?;
        check(
            (0.0..=180.0).contains(&self.left_right_limit),
            "left_right_limit must be in 0..=180 degrees",
        )?;
        check(
            (0.0..=90.0).contains(&self.up_down_limit),
            "up_down_limit must be in 0..=90 degrees",
        )?;
        check(
            self.speed > 0.0 && self.speed <= MAX_SPEED,
            "speed must be above 0 and at most 100000 degrees a second",
        )?;
        check(
            (0.0..=1.0).contains(&self.parent_share),
            "parent_share must be in 0..=1",
        )?;
        if let Some(id) = &self.target {
            crate::validate_id(id)?;
        }
        Ok(())
    }
}

/// One per object; the target is another object, and not the parent the
/// turn is shared with.
pub(crate) fn validate_look_at(
    owner: usize,
    objects: &[ObjectNode],
    parents: &[Option<usize>],
    indices: &HashMap<&str, usize>,
) -> Result<(), SceneError> {
    let object = &objects[owner];
    let mut found = None;
    for component in &object.components {
        if let Component::LookAt(look) = &component.kind {
            if found.is_some() {
                return Err(SceneError::Invalid(format!(
                    "object {} cannot have more than one Look At component",
                    object.id
                )));
            }
            found = Some((component, look));
        }
    }
    let Some((component, look)) = found else {
        return Ok(());
    };
    look.validate_settings(&component.id)?;
    if look.parent_share > 0.0 && parents[owner].is_none() {
        return Err(SceneError::Invalid(format!(
            "Look At {} shares its turn with a parent, but object {} has none",
            component.id, object.id
        )));
    }
    let Some(id) = &look.target else {
        return Ok(());
    };
    let Some(&index) = indices.get(id.as_str()) else {
        return Err(SceneError::Invalid(format!(
            "Look At {} references missing target {id}",
            component.id
        )));
    };
    if index == owner || (look.parent_share > 0.0 && parents[owner] == Some(index)) {
        return Err(SceneError::Invalid(format!(
            "Look At {} target {id} cannot be the bone it turns",
            component.id
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "look_at_tests.rs"]
mod tests;
