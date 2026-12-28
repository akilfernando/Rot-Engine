//! What breaks in Play: Joints that let go under too much load.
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
