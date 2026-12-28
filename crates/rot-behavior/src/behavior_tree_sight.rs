//! What an agent sees: a cone on the ground plane about its forward, and one
//! ray between two heights.
use glam::DVec3;

use super::{PhysicsQueryFilter, Walk};
use rot_scene::behavior_tree::FULL_ANGLE;

/// Keeps a target exactly on the cone's edge inside it, whatever way the
/// cosine rounded.
const EDGE: f64 = 1e-9;

/// A Can See node's settings as Play uses them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sight {
    pub(super) distance: f64,
    /// The cosine of half the angle; `None` sees all round.
    cone: Option<f64>,
    eye_height: f64,
    target_height: f64,
    /// `None` when every layer blocks.
    layers: Option<u32>,
}

impl Sight {
    pub(super) fn new(
        distance: f64,
        angle: f64,
        [eye_height, target_height]: [f64; 2],
        layers: u32,
    ) -> Self {
        Self {
            distance,
            cone: (angle < FULL_ANGLE).then(|| (angle * 0.5).to_radians().cos()),
            eye_height,
            target_height,
            layers: (layers != u32::MAX).then_some(layers),
        }
    }
}

/// Whether `to` is within the cone about `forward`, both flattened onto the
/// ground plane; the edge itself is inside. A target straight above or
/// below has no direction on the ground, so the cone does not leave it out.
/// An agent facing straight up or down has no cone, and sees nothing else.
fn in_cone(cosine: f64, forward: DVec3, to: DVec3) -> bool {
    let flat = |v: DVec3| DVec3::new(v.x, 0.0, v.z);
    let to = flat(to);
    let distance = to.length();
    if distance <= 1e-6 {
        return true;
    }
    let forward = flat(forward);
    let length = forward.length();
    length > 1e-6 && forward.dot(to) >= (cosine - EDGE) * length * distance
}

impl<E, P> Walk<'_, '_, E, P>
where
    E: Fn(usize) -> bool,
    P: Fn(usize) -> DVec3,
{
    /// Whether the target, already within the distance, is in the cone with
    /// a clear ray from the eye.
    pub(super) fn sees(&self, sight: Sight, target: usize, at: DVec3) -> bool {
        if sight.cone.is_some_and(|cosine| {
            !in_cone(
                cosine,
                (self.tick.forward)(self.tree.owner),
                at - self.origin,
            )
        }) {
            return false;
        }
        self.visible(
            self.origin + DVec3::Y * sight.eye_height,
            target,
            at + DVec3::Y * sight.target_height,
            sight.layers,
        )
    }

    /// One ray from `eye` to `at`, a point of the target; the agent and its
    /// children are left out, and the target or its children do not hide it.
    pub(super) fn visible(
        &self,
        eye: DVec3,
        target: usize,
        at: DVec3,
        layers: Option<u32>,
    ) -> bool {
        let Some(physics) = self.tick.physics else {
            return true;
        };
        let step = at - eye;
        let distance = step.length();
        if distance <= 1e-6 {
            return true;
        }
        let filter = PhysicsQueryFilter {
            include_sensors: false,
            exclude_owner: Some(self.tree.owner),
            layers,
        };
        let Ok(Some(hit)) =
            physics.raycast(eye.to_array(), step.to_array(), distance, filter, false)
        else {
            return true;
        };
        let under = |row: usize, root: usize| {
            std::iter::successors(Some(row), |&row| self.tick.parents[row]).any(|row| row == root)
        };
        hit.distance >= distance - 1e-6
            || under(hit.owner_index, target)
            || under(hit.owner_index, self.tree.owner)
    }
}
