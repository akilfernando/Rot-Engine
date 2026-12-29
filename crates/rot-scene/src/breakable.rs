//! What breaks in Play: Joints that let go under too much load, and objects
//! that a hard hit swaps for a prefab of pieces.
use serde::{Deserialize, Serialize};

use crate::component_scene::{Component, ObjectNode};
use crate::SceneError;

/// Largest Break Force and Break Torque.
pub const MAX_JOINT_LIMIT: f32 = 1.0e9;
/// Smallest, so that a joint with a limit can carry something.
pub const MIN_JOINT_LIMIT: f32 = 0.001;
/// What turning Break Force or Break Torque on in the Inspector starts at.
pub const DEFAULT_JOINT_LIMIT: f32 = 1000.0;

/// Check a Joint's Break Force (newtons) and Break Torque (newton metres).
pub fn validate_joint_limits(
    component_id: &str,
    force: Option<f32>,
    torque: Option<f32>,
) -> Result<(), SceneError> {
    for (name, value) in [("break_force", force), ("break_torque", torque)] {
        if value.is_some_and(|value| !(MIN_JOINT_LIMIT..=MAX_JOINT_LIMIT).contains(&value)) {
            return Err(SceneError::Invalid(format!(
                "Joint {component_id} {name} must be in 0.001..=1000000000, or left out"
            )));
        }
    }
    Ok(())
}

/// An object that breaks when something hits it hard enough: a prefab of
/// pieces takes its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Breakable {
    /// The impulse of one contact in one tick it withstands, in newton
    /// seconds: a mass times a change of speed.
    pub strength: f32,
    /// Asset ID of the prefab that takes its place. `None` leaves nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pieces: Option<String>,
    /// The pieces go on with the object's speed and spin.
    pub carry_speed: bool,
    /// Seconds until the pieces go again. 0 keeps them.
    pub pieces_last: f32,
}

impl Default for Breakable {
    fn default() -> Self {
        Self {
            strength: 10.0,
            pieces: None,
            carry_speed: true,
            pieces_last: 0.0,
        }
    }
}

impl Breakable {
    pub const MAX_STRENGTH: f32 = 1.0e9;
    pub const MAX_LAST: f32 = 3600.0;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "Breakable {component_id} {what}"
            )))
        };
        if !(0.0..=Self::MAX_STRENGTH).contains(&self.strength) {
            return invalid("strength must be between 0 and 1000000000.");
        }
        if !(0.0..=Self::MAX_LAST).contains(&self.pieces_last) {
            return invalid("pieces_last must be between 0 and 3600 seconds.");
        }
        if self.pieces.as_ref().is_some_and(String::is_empty) {
            return invalid("pieces must name a prefab, or be left out.");
        }
        Ok(())
    }
}

/// The prefabs the Breakables among `objects` turn into, by asset ID.
pub fn pieces_ids(objects: &[ObjectNode]) -> impl Iterator<Item = &str> {
    objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Breakable(breakable) => breakable.pieces.as_deref(),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::ComponentInstance;

    #[test]
    fn a_breakable_round_trips_and_refuses_values_out_of_range() {
        let bare = r#"{"id":"crate","enabled":true,"type":"breakable"}"#;
        let bare: ComponentInstance = serde_json::from_str(bare).unwrap();
        assert_eq!(bare.kind, Component::Breakable(Breakable::default()));
        let text = serde_json::to_string(&bare).unwrap();
        assert!(!text.contains("\"pieces\""), "{text}");
        let breakable = Breakable {
            strength: 4.5,
            pieces: Some("asset-pieces".into()),
            carry_speed: false,
            pieces_last: 3.0,
        };
        let instance = ComponentInstance {
            kind: Component::Breakable(breakable.clone()),
            ..bare
        };
        let text = serde_json::to_string(&instance).unwrap();
        assert_eq!(
            serde_json::from_str::<ComponentInstance>(&text).unwrap(),
            instance
        );
        assert!(breakable.validate("crate").is_ok());
        for bad in [-1.0, 2.0e9, f32::NAN] {
            let strength = Breakable {
                strength: bad,
                ..breakable.clone()
            };
            assert!(strength.validate("crate").is_err());
            let last = Breakable {
                pieces_last: bad,
                ..breakable.clone()
            };
            assert!(last.validate("crate").is_err());
        }
        let empty = Breakable {
            pieces: Some(String::new()),
            ..breakable
        };
        assert!(empty.validate("crate").is_err());
    }
}
