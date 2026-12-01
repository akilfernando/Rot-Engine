//! Authored navigation data. The runtime that bakes walkable ground and
//! moves agents lives in `rot-behavior`.
use crate::component_scene::{Component, ComponentInstance, RigidBodyType};
use crate::SceneError;
use serde::{Deserialize, Serialize};

/// An object that walks to a destination across walkable ground, around
/// static colliders. Defaults follow Unity's NavMeshAgent where they apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavAgent {
    /// Units per second along the path.
    pub speed: f32,
    /// How close to the destination the agent stops.
    pub stopping_distance: f32,
    /// Clearance kept from obstacles.
    pub radius: f32,
    /// Room the agent needs above the ground.
    pub height: f32,
    /// Steepest ground the agent walks on.
    pub max_slope_degrees: f32,
}

impl Default for NavAgent {
    fn default() -> Self {
        Self {
            speed: 3.5,
            stopping_distance: 0.1,
            radius: 0.4,
            height: 1.8,
            max_slope_degrees: 45.0,
        }
    }
}

impl NavAgent {
    pub const MAX_SPEED: f32 = 1000.0;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let checks = [
            ("speed", self.speed, 0.0, Self::MAX_SPEED),
            ("stopping distance", self.stopping_distance, 0.0, 1000.0),
            ("radius", self.radius, 0.05, 100.0),
            ("height", self.height, 0.1, 200.0),
            ("max slope", self.max_slope_degrees, 0.0, 89.0),
        ];
        for (name, value, low, high) in checks {
            if !(low..=high).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "NavAgent {component_id} {name} must be finite in {low}..={high}"
                )));
            }
        }
        Ok(())
    }
}

/// One Nav Agent per object, and nothing else that owns the object's motion.
pub(crate) fn validate_nav_agents(
    object_id: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut agents = 0;
    for component in components {
        if let Component::NavAgent(agent) = &component.kind {
            agent.validate(&component.id)?;
            agents += 1;
        }
    }
    if agents == 0 {
        return Ok(());
    }
    if agents > 1 {
        return Err(SceneError::Invalid(format!(
            "object {object_id} cannot have more than one NavAgent component"
        )));
    }
    for component in components {
        match &component.kind {
            Component::CharacterController { .. } => {
                return Err(SceneError::Invalid(format!(
                    "object {object_id} cannot combine NavAgent and CharacterController components"
                )))
            }
            Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                ..
            } => {
                return Err(SceneError::Invalid(format!(
                    "object {object_id} cannot combine NavAgent with a Dynamic RigidBody"
                )))
            }
            _ => {}
        }
    }
    Ok(())
}
