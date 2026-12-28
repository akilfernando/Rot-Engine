//! Target Group: an object that stands for several others. Each fixed tick
//! in Play its object moves to the weighted centre of its enabled members,
//! so any camera that takes a target can name the group's object. The group
//! also knows the sphere and box that hold every member, which a 2D follow
//! or a Look At with Fit Group uses to keep them all in view.
use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::component_scene::{Component, ComponentInstance, ObjectNode};
use crate::SceneError;

/// Most members a group may have.
pub const MAX_MEMBERS: usize = 16;
/// The largest weight a member may have.
pub const MAX_WEIGHT: f32 = 100.0;
/// The largest radius a member may have, in world units.
pub const MAX_RADIUS: f32 = 10_000.0;

/// The objects a group stands for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TargetGroup {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<GroupMember>,
}

/// One member: an object, how much it pulls the centre toward itself, and
/// how much room around it stays in view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupMember {
    pub object: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub weight: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub radius: f32,
}

fn one() -> f32 {
    1.0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

impl GroupMember {
    pub fn new(object: String) -> Self {
        Self {
            object,
            weight: 1.0,
            radius: 1.0,
        }
    }

    /// The weight and radius are in range.
    pub fn values_valid(weight: f32, radius: f32) -> bool {
        (0.0..=MAX_WEIGHT).contains(&weight) && (0.0..=MAX_RADIUS).contains(&radius)
    }
}

impl TargetGroup {
    pub fn validate(&self, component: &str) -> Result<(), SceneError> {
        let invalid = |what: String| {
            Err(SceneError::Invalid(format!(
                "Target Group {component} {what}"
            )))
        };
        if self.members.len() > MAX_MEMBERS {
            return invalid(format!(
                "can have at most {MAX_MEMBERS} members; it has {}.",
                self.members.len()
            ));
        }
        for (index, member) in self.members.iter().enumerate() {
            if crate::validate_id(&member.object).is_err() {
                return invalid(format!("member {} must name an object.", index + 1));
            }
            if self.members[..index]
                .iter()
                .any(|other| other.object == member.object)
            {
                return invalid(format!("lists {} twice.", member.object));
            }
            if !GroupMember::values_valid(member.weight, member.radius) {
                return invalid(format!(
                    "member {} needs a weight from 0 to 100 and a radius from 0 to 10000.",
                    member.object
                ));
            }
        }
        Ok(())
    }
}

/// Check the object holding a Target Group: one group on it, no parent,
/// no Rigid Body, Collider or Character Controller (the group moves it
/// each tick), and not a member of its own group. A member that is not in
/// the scene is not refused: it is left out, like a disabled one.
pub(crate) fn validate_owner(
    owner: usize,
    object: &ObjectNode,
    parents: &[Option<usize>],
) -> Result<(), SceneError> {
    let groups = object
        .components
        .iter()
        .filter(|component| matches!(component.kind, Component::TargetGroup(_)))
        .count();
    if groups > 1 {
        return Err(SceneError::Invalid(format!(
            "Object {} can hold one Target Group.",
            object.id
        )));
    }
    if parents.get(owner).copied().flatten().is_some() {
        return Err(SceneError::Invalid(format!(
            "Target Group on {} moves its object each tick; it must not have a parent.",
            object.id
        )));
    }
    if object.components.iter().any(|component| {
        matches!(
            component.kind,
            Component::RigidBody { .. }
                | Component::Collider { .. }
                | Component::CharacterController { .. }
        )
    }) {
        return Err(SceneError::Invalid(format!(
            "Target Group on {} moves its object; it can't also hold physics.",
            object.id
        )));
    }
    for component in &object.components {
        if let Component::TargetGroup(group) = &component.kind {
            group.validate(&component.id)?;
            if group
                .members
                .iter()
                .any(|member| member.object == object.id)
            {
                return Err(SceneError::Invalid(format!(
                    "Target Group {} can't list its own object.",
                    component.id
                )));
            }
        }
    }
    Ok(())
}

/// The enabled Target Group on an object, if it has one.
pub fn group_of(components: &[ComponentInstance]) -> Option<&TargetGroup> {
    components
        .iter()
        .find_map(|component| match &component.kind {
            Component::TargetGroup(group) if component.enabled => Some(group),
            _ => None,
        })
}

/// One member as a tick found it: where it is and the room around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemberPlace {
    pub position: DVec3,
    pub radius: f64,
}

/// Where a group's counted members were: their weighted centre, the
/// sphere about that centre and the box that hold every member with its
/// radius, and each member's place, in member order.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupFrame {
    pub centre: DVec3,
    pub radius: f64,
    pub min: DVec3,
    pub max: DVec3,
    pub members: Vec<MemberPlace>,
}

impl GroupFrame {
    /// The frame of the members with a weight above 0, from `(position,
    /// weight, radius)` in member order. `None` when none counts.
    pub fn of(members: impl IntoIterator<Item = (DVec3, f64, f64)>) -> Option<Self> {
        let mut total = 0.0;
        let mut sum = DVec3::ZERO;
        let mut places = Vec::new();
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for (position, weight, radius) in members {
            if weight <= 0.0 || !position.is_finite() {
                continue;
            }
            total += weight;
            sum += position * weight;
            min = min.min(position - DVec3::splat(radius));
            max = max.max(position + DVec3::splat(radius));
            places.push(MemberPlace { position, radius });
        }
        if places.is_empty() || total <= 0.0 {
            return None;
        }
        let centre = sum / total;
        let radius = places
            .iter()
            .map(|place| place.position.distance(centre) + place.radius)
            .fold(0.0, f64::max);
        Some(Self {
            centre,
            radius,
            min,
            max,
            members: places,
        })
    }
}

#[cfg(test)]
#[path = "target_group_tests.rs"]
mod tests;
