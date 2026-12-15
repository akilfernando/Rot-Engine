//! Query shapes and the list of every object inside one: what
//! `host.shapecast` sweeps and what `host.overlap_all` returns.
use glam::{DQuat, EulerRot};
use rapier3d_f64::math::{Pose, Rotation, Vector};
use rapier3d_f64::parry::shape::{Ball, Capsule, Cuboid, Shape};

use super::{CastShapeSpec, PhysicsQueryFilter, PhysicsState};

/// The most objects one `host.overlap_all` returns; more is an error.
pub(crate) const MAX_OVERLAP_RESULTS: usize = 256;

/// One object inside an overlap shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OverlapHit {
    pub(crate) owner_index: usize,
    /// Whether every collider of the object inside the shape is a sensor.
    pub(crate) is_sensor: bool,
}

fn rotation(euler: [f64; 3]) -> Rotation {
    let q = DQuat::from_euler(EulerRot::ZYX, euler[2], euler[1], euler[0]).normalize();
    Rotation::from_array([q.x, q.y, q.z, q.w])
}

/// A query shape placed at `origin`, checked as `what` (`shapecast` or
/// `overlap_all`) names it in errors.
pub(super) fn query_shape(
    spec: CastShapeSpec,
    origin: [f64; 3],
    what: &str,
) -> Result<(Pose, Box<dyn Shape>), String> {
    let at = Vector::from_array(origin);
    match spec {
        CastShapeSpec::Sphere { radius } => {
            if !radius.is_finite() || !(0.001..=1_000.0).contains(&radius) {
                return Err(format!(
                    "{what} sphere radius must be finite in 0.001..=1000"
                ));
            }
            Ok((Pose::from_translation(at), Box::new(Ball::new(radius))))
        }
        CastShapeSpec::Box {
            half_extents,
            rotation: euler,
        } => {
            if !half_extents
                .iter()
                .all(|v| v.is_finite() && (0.001..=1_000.0).contains(v))
                || !euler.iter().all(|v| v.is_finite())
            {
                return Err(format!(
                    "{what} box half_extents and rotation must be valid"
                ));
            }
            Ok((
                Pose::from_parts(at, rotation(euler)),
                Box::new(Cuboid::new(Vector::from_array(half_extents))),
            ))
        }
        CastShapeSpec::Capsule {
            radius,
            half_height,
            rotation: euler,
        } => {
            if !radius.is_finite()
                || !(0.001..=1_000.0).contains(&radius)
                || !half_height.is_finite()
                || !(0.0..=1_000.0).contains(&half_height)
                || !euler.iter().all(|v| v.is_finite())
            {
                return Err(format!(
                    "{what} capsule radius, half_height and rotation must be valid"
                ));
            }
            Ok((
                Pose::from_parts(at, rotation(euler)),
                Box::new(Capsule::new_y(half_height, radius)),
            ))
        }
    }
}

impl PhysicsState {
    /// Every object with an enabled collider inside a shape at `position`,
    /// once each, in scene order. More than [`MAX_OVERLAP_RESULTS`] objects
    /// is an error rather than a cut list.
    pub(crate) fn overlap_all(
        &self,
        spec: CastShapeSpec,
        position: [f64; 3],
        query: PhysicsQueryFilter,
    ) -> Result<Vec<OverlapHit>, String> {
        if !position.iter().all(|v| v.is_finite()) {
            return Err("overlap_all requires a finite position".into());
        }
        let (pose, shape) = query_shape(spec, position, "overlap_all")?;
        let predicate = |_, collider: &rapier3d_f64::geometry::Collider| query.allows(collider);
        let filter = query.rapier_filter(&predicate);
        let mut hits: Vec<OverlapHit> = Vec::new();
        for (handle, collider) in self.queries(filter).intersect_shape(pose, shape.as_ref()) {
            let owner_index = self
                .collider_to_owner
                .get(&handle)
                .copied()
                .unwrap_or(collider.user_data as usize);
            let is_sensor = collider.is_sensor();
            if let Some(hit) = hits.iter_mut().find(|hit| hit.owner_index == owner_index) {
                hit.is_sensor &= is_sensor;
                continue;
            }
            if hits.len() == MAX_OVERLAP_RESULTS {
                return Err(format!(
                    "overlap_all found more than {MAX_OVERLAP_RESULTS} objects; use a smaller shape or a layer mask"
                ));
            }
            hits.push(OverlapHit {
                owner_index,
                is_sensor,
            });
        }
        hits.sort_unstable_by_key(|hit| hit.owner_index);
        Ok(hits)
    }
}
