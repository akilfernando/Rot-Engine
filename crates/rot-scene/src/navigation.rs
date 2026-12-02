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
    /// Steepest ground the agent walks on.
    pub max_slope_degrees: f32,
    /// Keep clear of other agents that also have this on.
    pub avoidance: bool,
}

impl Default for NavAgent {
    fn default() -> Self {
        Self {
            speed: 3.5,
            stopping_distance: 0.1,
            radius: 0.4,
            max_slope_degrees: 45.0,
            avoidance: true,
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

/// A directed crossing authored in the owner's local space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavLink {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub bidirectional: bool,
    /// Height above the linear takeoff-to-landing interpolation, in world units.
    pub arc_height: f32,
}

impl Default for NavLink {
    fn default() -> Self {
        Self {
            start: [-1.0, 0.0, 0.0],
            end: [1.0, 0.0, 0.0],
            bidirectional: false,
            arc_height: 0.5,
        }
    }
}

impl NavLink {
    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        if self.world_endpoints(glam::DMat4::IDENTITY).is_none()
            || !self.arc_height.is_finite()
            || self.arc_height < 0.0
        {
            return Err(SceneError::Invalid(format!(
                "Navigation Link {component_id} needs finite, horizontally separated endpoints and a finite nonnegative arc height"
            )));
        }
        Ok(())
    }

    pub fn world_endpoints(&self, owner: glam::DMat4) -> Option<[[f64; 3]; 2]> {
        let [start, end] = [self.start, self.end]
            .map(|point| owner.transform_point3(glam::DVec3::from_array(point.map(f64::from))));
        let relative = end - start;
        (start.is_finite() && end.is_finite() && relative.x.hypot(relative.z) > 1e-6)
            .then_some([start.to_array(), end.to_array()])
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

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DMat4, DQuat, DVec3};
    use serde_json::json;

    #[test]
    fn navigation_link_roundtrips_local_endpoints_and_rejects_invalid_geometry() {
        let payload = json!({
            "type":"nav_link", "start":[-1,0,0], "end":[1,0,0],
            "bidirectional":true, "arc_height":1.0
        });
        let component: Component = serde_json::from_value(payload).unwrap();
        let Component::NavLink(link) = &component else {
            unreachable!()
        };
        assert!(link.bidirectional);
        assert_eq!(link.arc_height, 1.0);
        assert_eq!(
            serde_json::from_value::<Component>(serde_json::to_value(&component).unwrap()).unwrap(),
            component
        );
        let owner = DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 3.0, 4.0),
            DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            DVec3::new(5.0, 1.0, 6.0),
        );
        let [start, end] = link.world_endpoints(owner).unwrap();
        assert!(DVec3::from_array(start).abs_diff_eq(DVec3::new(5.0, 1.0, 8.0), 1e-12));
        assert!(DVec3::from_array(end).abs_diff_eq(DVec3::new(5.0, 1.0, 4.0), 1e-12));
        for invalid in [
            NavLink {
                end: [-1.0, 2.0, 0.0],
                ..NavLink::default()
            },
            NavLink {
                arc_height: -0.5,
                ..NavLink::default()
            },
            NavLink {
                arc_height: f32::INFINITY,
                ..NavLink::default()
            },
            NavLink {
                end: [1.0, f32::NAN, 0.0],
                ..NavLink::default()
            },
        ] {
            assert!(invalid.validate("bridge-part").is_err(), "{invalid:?}");
        }
        assert!(link
            .world_endpoints(DMat4::from_rotation_z(std::f64::consts::FRAC_PI_2))
            .is_none());
    }
}
