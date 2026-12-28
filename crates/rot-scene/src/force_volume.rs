//! Force Volume: a box that pushes every Dynamic Rigid Body whose centre of
//! mass is inside it, along the box's own axes, and can slow them with
//! drag. A fan, an updraft or a patch of thick air. It needs no collider and
//! no Rigid Body of its own; the physics step reads it before each fixed
//! step.
use crate::SceneError;
use serde::{Deserialize, Serialize};

/// The box sits at its object's position and turns and scales with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ForceVolume {
    /// Full width, height and depth of the box, before the object's scale.
    pub size: [f32; 3],
    /// The push, in the volume's own axes: an acceleration in units per
    /// second squared when `force_is_acceleration` is on, else newtons.
    pub force: [f32; 3],
    /// The same push for every mass, as wind and lift want. Off, heavy
    /// bodies move less.
    pub force_is_acceleration: bool,
    /// 0 to 1: how much the push and drag fade from the middle of the box
    /// to its faces. 0 is even throughout; 1 is nothing at the faces.
    pub falloff: f32,
    /// Per second: slows a body in proportion to its speed. 0 is none.
    pub drag: f32,
}

impl Default for ForceVolume {
    fn default() -> Self {
        Self {
            size: [2.0, 2.0, 2.0],
            force: [0.0, 10.0, 0.0],
            force_is_acceleration: true,
            falloff: 0.0,
            drag: 0.0,
        }
    }
}

impl ForceVolume {
    pub const MAX_SIZE: f32 = 10_000.0;
    /// Largest value of each axis of Force.
    pub const MAX_FORCE: f32 = 1.0e6;
    pub const MAX_DRAG: f32 = 1000.0;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "Force Volume {component_id} {what}"
            )))
        };
        if self
            .size
            .iter()
            .any(|axis| !(*axis > 0.0 && *axis <= Self::MAX_SIZE))
        {
            return invalid("size must be above 0 and at most 10000 on each axis.");
        }
        if !self.force.iter().all(|axis| Self::force_in_range(*axis)) {
            return invalid("force must be between -1000000 and 1000000 on each axis.");
        }
        if !(0.0..=1.0).contains(&self.falloff) {
            return invalid("falloff must be between 0 and 1.");
        }
        if !Self::drag_in_range(self.drag) {
            return invalid("drag must be between 0 and 1000.");
        }
        Ok(())
    }

    /// Whether one axis of Force is allowed.
    pub fn force_in_range(value: f32) -> bool {
        (-Self::MAX_FORCE..=Self::MAX_FORCE).contains(&value)
    }

    /// Whether a Drag is allowed.
    pub fn drag_in_range(value: f32) -> bool {
        (0.0..=Self::MAX_DRAG).contains(&value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{Component, ComponentInstance};

    #[test]
    fn a_force_volume_round_trips_and_refuses_values_out_of_range() {
        let volume = ForceVolume {
            size: [1.0, 2.0, 3.0],
            force: [4.0, -5.0, 6.0],
            force_is_acceleration: false,
            falloff: 0.5,
            drag: 2.0,
        };
        let instance = ComponentInstance {
            id: "fan".into(),
            enabled: true,
            kind: Component::ForceVolume(volume.clone()),
        };
        let text = serde_json::to_string(&instance).unwrap();
        assert_eq!(
            text,
            r#"{"id":"fan","enabled":true,"type":"force_volume","size":[1.0,2.0,3.0],"force":[4.0,-5.0,6.0],"force_is_acceleration":false,"falloff":0.5,"drag":2.0}"#
        );
        let back: ComponentInstance = serde_json::from_str(&text).unwrap();
        assert_eq!(back, instance);
        // Every field is optional and an unknown one is refused.
        let bare: ComponentInstance =
            serde_json::from_str(r#"{"id":"f","enabled":true,"type":"force_volume"}"#).unwrap();
        assert_eq!(bare.kind, Component::ForceVolume(ForceVolume::default()));
        assert!(serde_json::from_str::<ComponentInstance>(
            r#"{"id":"f","enabled":true,"type":"force_volume","strength":1}"#
        )
        .is_err());

        assert!(volume.validate("fan").is_ok());
        let refused = |change: fn(&mut ForceVolume)| {
            let mut volume = ForceVolume::default();
            change(&mut volume);
            volume.validate("fan").is_err()
        };
        assert!(refused(|v| v.size[0] = 0.0));
        assert!(refused(|v| v.size[1] = -1.0));
        assert!(refused(|v| v.size[2] = 10_001.0));
        assert!(refused(|v| v.size[0] = f32::NAN));
        assert!(refused(|v| v.force[1] = 2.0e6));
        assert!(refused(|v| v.force[2] = f32::INFINITY));
        assert!(refused(|v| v.force[0] = f32::NAN));
        assert!(refused(|v| v.falloff = 1.5));
        assert!(refused(|v| v.falloff = -0.1));
        assert!(refused(|v| v.drag = -1.0));
        assert!(refused(|v| v.drag = 1001.0));
        assert!(refused(|v| v.drag = f32::NAN));
        assert!(!refused(|v| v.drag = 1000.0));
        assert!(!refused(|v| v.force = [-1.0e6, 0.0, 1.0e6]));
    }
}
