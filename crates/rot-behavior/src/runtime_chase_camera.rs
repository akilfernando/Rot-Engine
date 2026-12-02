//! Stage the chase-camera arm on committed physics and publish it in the draw frame.
use super::component_runtime::ComponentWorld;
use super::physics::{CastShapeSpec, PhysicsQueryFilter};
use crate::Runtime;
use rot_scene::component_scene::TransformCameraPose;
use rot_scene::{chase_sample, ChaseCameraSample, SceneDrawFrame, SceneError};
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    static SWEEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn take_sweep_count() -> usize {
    SWEEPS.with(|count| count.replace(0))
}

impl ComponentWorld {
    pub(super) fn publish_chase_cameras(
        &self,
        draw: &mut SceneDrawFrame,
        previous: Option<&Arc<[ChaseCameraSample]>>,
        fixed_dt: f64,
    ) {
        let cameras = self.draw_plan.chase_cameras();
        if cameras.is_empty() && draw.chase_camera_samples().is_none() {
            return;
        }
        let physics = self.physics.as_ref().map(|physics| physics.borrow());
        let physics = physics.as_deref().filter(|physics| physics.has_colliders());
        let mut samples = Vec::with_capacity(cameras.len());
        for plan in cameras {
            if !plan.enabled || !self.hierarchy.effectively_enabled[plan.owner_index] {
                continue;
            }
            let target = plan.target_index;
            let Ok(arm) = plan
                .view
                .resolve_arm(self.world_matrices[target], self.world_rotations[target])
            else {
                continue;
            };
            let distance = if let Some(physics) = physics {
                let radius = f64::from(plan.view.probe_radius);
                #[cfg(test)]
                SWEEPS.with(|count| count.set(count.get() + 1));
                let clear = physics
                    .shapecast(
                        CastShapeSpec::Sphere { radius },
                        arm.pivot.to_array(),
                        arm.direction.to_array(),
                        arm.distance,
                        PhysicsQueryFilter {
                            exclude_owner: Some(target),
                            ..Default::default()
                        },
                    )
                    .ok()
                    .flatten()
                    .map_or(arm.distance, |hit| {
                        (hit.distance - (radius * 0.1).min(0.02)).clamp(0.0, arm.distance)
                    });
                previous
                    .and_then(|samples| chase_sample(samples, &plan.id))
                    .filter(|previous| previous.target_id == plan.target_id)
                    .map_or(clear, |previous| {
                        clear
                            .min(previous.distance + f64::from(plan.view.recovery_speed) * fixed_dt)
                    })
            } else {
                arm.distance
            };
            let fov = self
                .visual_overrides
                .camera_fovs
                .get(plan.id.as_ref())
                .copied();
            let Ok(pose) = arm.pose(distance, fov) else {
                continue;
            };
            samples.push(ChaseCameraSample {
                id: Arc::clone(&plan.id),
                target_id: Arc::clone(&plan.target_id),
                distance,
                pose,
            });
        }
        samples.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        if let Some(previous) = previous.filter(|previous| previous.as_ref() == samples) {
            draw.set_chase_camera_samples(Arc::clone(previous));
        } else {
            draw.set_chase_camera_samples(samples.into());
        }
    }
}

impl Runtime {
    /// Read a camera by component ID from the committed tick, independent of priority.
    pub fn camera_pose_by_id(&self, id: &str) -> Result<Option<TransformCameraPose>, SceneError> {
        if let Some(pose) = self.draw_frame.chase_camera_pose(id) {
            return Ok(Some(pose));
        }
        let Some(world) = &self.component_world else {
            return Ok(None);
        };
        world.draw_plan.camera_pose(
            id,
            &world.world_matrices,
            &world.world_rotations,
            &world.visual_overrides,
        )
    }
}

#[cfg(test)]
#[path = "runtime_chase_camera_tests.rs"]
mod tests;
