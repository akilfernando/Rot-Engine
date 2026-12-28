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

/// The field of view a perspective sample drew with.
fn drawn_fov(sample: &ChaseCameraSample) -> Option<f32> {
    match sample.pose.projection {
        TransformProjection::Perspective {
            vertical_fov_degrees,
        } => Some(vertical_fov_degrees),
        TransformProjection::Orthographic { .. } => None,
    }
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
            // A script's or Timeline's field of view wins over Fit Group.
            let set = fov(&camera.id);
            let fov =
                |_: &str| set.or_else(|| self.fitted_fov(camera, world, rotation, previous, dt));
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
                // A fitted view keeps the field of view it had.
                let fitted = plan
                    .transform_camera(&sample.id)
                    .and_then(|(_, lens)| lens.look_at())
                    .is_some_and(|look| look.fit.is_some());
                let fov = fov(&sample.id).or_else(|| drawn_fov(sample).filter(|_| fitted));
                self.push_aimed(samples, &sample.id, &sample.target_id, rotation, fov);
            }
        }
    }

    /// The field of view Fit Group gives an aimed perspective camera this
    /// tick, from `world`, its position, turned by `rotation`. `None` for a
    /// camera without it. A group with no member that counts holds the
    /// field of view it had.
    fn fitted_fov(
        &self,
        camera: &rot_scene::PlannedLookAt,
        world: glam::DMat4,
        rotation: DQuat,
        previous: Option<&[ChaseCameraSample]>,
        dt: f64,
    ) -> Option<f32> {
        let fit = camera.look.fit?;
        let before = previous
            .and_then(|samples| chase_sample(samples, &camera.id))
            .filter(|sample| sample.target_id == camera.target_id)
            .and_then(drawn_fov)
            .map(f64::from);
        let Some(frame) = self.target_groups.frame(camera.target_index) else {
            return before.map(|fov| fov as f32);
        };
        let Some((_, rot_scene::component_scene::TransformLens::Perspective(lens))) =
            self.draw_plan.transform_camera(&camera.id)
        else {
            return None;
        };
        let aspect = lens
            .aspect_ratio
            .map_or(rot_scene::camera_fit::ADAPTIVE_ASPECT, f64::from);
        let wanted = fit.field_of_view(world.w_axis.truncate(), rotation, aspect, &frame.members);
        let fov = match before {
            Some(before) if dt > 0.0 => fit.step(before, wanted, dt),
            Some(before) => before,
            None => wanted,
        };
        Some(fov as f32)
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
