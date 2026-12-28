//! Look At in Play: turn each aimed Transform camera toward its target on
//! the committed tick, with damping, and publish the pose beside the follow
//! cameras' samples.
use super::component_runtime::ComponentWorld;
use glam::{DMat3, DQuat, DVec3};
use rot_scene::component_scene::{TransformCameraPose, TransformProjection};
use rot_scene::{chase_sample, ChaseCameraSample};

/// The rotation a drawn pose looks with.
fn pose_rotation(pose: &TransformCameraPose) -> Option<DQuat> {
    let forward = DVec3::from_array(pose.forward.map(f64::from)).try_normalize()?;
    let right = forward
        .cross(DVec3::from_array(pose.up.map(f64::from)))
        .try_normalize()?;
    let up = right.cross(forward);
    Some(DQuat::from_mat3(&DMat3::from_cols(right, up, -forward)).normalize())
}

/// The pose with a field of view a script or Timeline set.
fn with_fov(mut pose: TransformCameraPose, fov: Option<f32>) -> TransformCameraPose {
    if let (Some(fov), TransformProjection::Perspective { .. }) = (fov, pose.projection) {
        pose.projection = TransformProjection::Perspective {
            vertical_fov_degrees: fov,
        };
    }
    pose
}

impl ComponentWorld {
    /// Add a sample for every aimed camera. `dt` is 0 when the tick does
    /// not advance, which leaves a damped camera where it was.
    pub(super) fn publish_look_at_cameras(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        previous: Option<&[ChaseCameraSample]>,
        dt: f64,
    ) {
        let plan = &self.draw_plan;
        let prior = |id: &str| previous.and_then(|samples| chase_sample(samples, id));
        let fov = |id: &str| self.visual_overrides.camera_fovs.get(id).copied();
        for camera in plan.look_at_cameras() {
            let owner = camera.owner_index;
            if !camera.enabled || !self.hierarchy.effectively_enabled[owner] {
                continue;
            }
            let mut world = self.world_matrices[owner];
            let mut own = self.world_rotations[owner];
            // A camera on a Path turns from where the path put it.
            let on_path = samples
                .iter()
                .position(|sample| sample.id == camera.id && sample.path.is_some());
            if let Some(sample) = on_path.map(|index| &samples[index]) {
                world.w_axis = DVec3::from_array(sample.pose.eye.map(f64::from)).extend(1.0);
                own = pose_rotation(&sample.pose).unwrap_or(own);
            }
            let last = prior(&camera.id).and_then(|sample| pose_rotation(&sample.pose));
            let target = camera.target_index;
            let point = camera.look.aim_point(
                self.world_matrices[target].w_axis.truncate(),
                self.world_rotations[target],
            );
            // At its own position the target gives no direction: keep the
            // last one.
            let wanted =
                rot_scene::camera_look_at::aim(world.w_axis.truncate(), point, last.unwrap_or(own))
                    .or(last)
                    .unwrap_or(own);
            let rotation = match last {
                Some(last) => last.slerp(wanted, camera.look.blend(dt)).normalize(),
                None => wanted,
            };
            if let Some(index) = on_path {
                let Some((_, lens)) = plan.transform_camera(&camera.id) else {
                    continue;
                };
                if let Ok(pose) = lens.resolve_pose(world, rotation) {
                    samples[index].pose = with_fov(pose, fov(&camera.id));
                }
                continue;
            }
            self.push_aimed(
                samples,
                &camera.id,
                &camera.target_id,
                rotation,
                fov(&camera.id),
            );
        }
        // A camera whose target was destroyed keeps its last direction while
        // it follows its own object.
        for sample in previous.into_iter().flatten() {
            if samples.iter().any(|kept| kept.id == sample.id)
                || plan.look_at_cameras().iter().any(|c| c.id == sample.id)
                || self.object_indices.contains_key(sample.target_id.as_ref())
            {
                continue;
            }
            let Some((owner, _)) = plan.transform_camera(&sample.id) else {
                continue;
            };
            let enabled = self.scene.objects[owner]
                .components
                .iter()
                .any(|component| component.id == sample.id.as_ref() && component.enabled);
            if !enabled || !self.hierarchy.effectively_enabled[owner] {
                continue;
            }
            if let Some(rotation) = pose_rotation(&sample.pose) {
                let fov = fov(&sample.id);
                self.push_aimed(samples, &sample.id, &sample.target_id, rotation, fov);
            }
        }
    }

    fn push_aimed(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        id: &std::sync::Arc<str>,
        target_id: &std::sync::Arc<str>,
        rotation: DQuat,
        fov: Option<f32>,
    ) {
        let Some((owner, lens)) = self.draw_plan.transform_camera(id) else {
            return;
        };
        let Ok(pose) = lens.resolve_pose(self.world_matrices[owner], rotation) else {
            return;
        };
        let pose = with_fov(pose, fov);
        samples.push(ChaseCameraSample {
            id: std::sync::Arc::clone(id),
            target_id: std::sync::Arc::clone(target_id),
            distance: 0.0,
            pose,
            look: Default::default(),
            follow: None,
            path: None,
        });
    }
}

#[cfg(test)]
#[path = "runtime_look_at_tests.rs"]
mod tests;
