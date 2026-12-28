//! Confine To in Play: after follow, path, look-at and the Third Person
//! Follow arm have placed every camera, hold each confined camera's position
//! inside its box. A camera that looks at something (Look At, an orbit's
//! anchor, the arm's pivot) turns to keep looking at it from where it was
//! held; one that does not keeps its turn. The boxes also travel in the draw
//! frame, so the shake drawn on top is held inside them too.
use super::component_runtime::ComponentWorld;
use glam::{DMat3, DQuat, DVec3};
use rot_scene::camera_confine::ConfineBox;
use rot_scene::component_scene::TransformCameraPose;
use rot_scene::{ChaseCameraSample, ConfineAim, PlannedConfine};
use std::sync::Arc;

fn rotation_of(pose: &TransformCameraPose) -> Option<DQuat> {
    let forward = DVec3::from_array(pose.forward.map(f64::from)).try_normalize()?;
    let right = forward
        .cross(DVec3::from_array(pose.up.map(f64::from)))
        .try_normalize()?;
    let up = right.cross(forward);
    Some(DQuat::from_mat3(&DMat3::from_cols(right, up, -forward)).normalize())
}

impl ComponentWorld {
    /// Hold every enabled confined camera inside its box, changing or adding
    /// its sample, and return the boxes for the draw frame, sorted by camera.
    pub(super) fn confine_cameras(&self, samples: &mut Vec<ChaseCameraSample>) -> Vec<ConfineBox> {
        let plan = &self.draw_plan;
        let mut boxes = Vec::new();
        for camera in plan.confined_cameras() {
            let owner = camera.owner_index;
            if !camera.enabled || !self.hierarchy.effectively_enabled[owner] {
                continue;
            }
            let matrix = self.world_matrices[camera.box_index];
            boxes.push(ConfineBox {
                id: Arc::clone(&camera.id),
                matrix,
                confine: camera.confine.clone(),
            });
            let index = samples.iter().position(|sample| sample.id == camera.id);
            let pose = match index {
                Some(index) => samples[index].pose,
                None => match plan.camera_pose(
                    &camera.id,
                    &self.world_matrices,
                    &self.world_rotations,
                    &self.visual_overrides,
                ) {
                    Ok(Some(pose)) => pose,
                    _ => continue,
                },
            };
            let distance = index.map_or(0.0, |index| samples[index].distance);
            let Some(held) = self.held(camera, pose, distance) else {
                continue;
            };
            match index {
                Some(index) => samples[index].pose = held,
                None => samples.push(ChaseCameraSample {
                    id: Arc::clone(&camera.id),
                    // Its own object, so no follow takes the sample for one
                    // whose target is gone.
                    target_id: Arc::from(self.scene.objects[owner].id.as_str()),
                    distance: 0.0,
                    pose: held,
                    look: Default::default(),
                    follow: None,
                    path: None,
                }),
            }
        }
        boxes.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        boxes
    }

    /// The pose held inside the camera's box, or `None` when it is inside.
    fn held(
        &self,
        camera: &PlannedConfine,
        pose: TransformCameraPose,
        distance: f64,
    ) -> Option<TransformCameraPose> {
        let eye = DVec3::from_array(pose.eye.map(f64::from));
        let held = camera
            .confine
            .clamp(eye, self.world_matrices[camera.box_index]);
        if held.as_vec3() == eye.as_vec3() {
            return None;
        }
        let forward = DVec3::from_array(pose.forward.map(f64::from));
        // What the camera looks at, which it keeps looking at.
        let point = match camera.aim {
            ConfineAim::Keep => None,
            ConfineAim::LookAt(look) => {
                let look = &self.draw_plan.look_at_cameras()[look];
                Some(look.look.aim_point(
                    self.world_matrices[look.target_index].w_axis.truncate(),
                    self.world_rotations[look.target_index],
                ))
            }
            ConfineAim::Orbit(reach) => Some(eye + forward * reach),
            ConfineAim::Arm => (distance > 0.0).then(|| eye + forward * distance),
        };
        let mut held_pose = pose;
        held_pose.eye = held.as_vec3().to_array();
        let hint = rotation_of(&pose).unwrap_or(DQuat::IDENTITY);
        if let Some(rotation) =
            point.and_then(|point| rot_scene::camera_look_at::aim(held, point, hint))
        {
            held_pose.forward = (rotation * -DVec3::Z).as_vec3().to_array();
            held_pose.up = (rotation * DVec3::Y).as_vec3().to_array();
        }
        Some(held_pose)
    }
}

#[cfg(test)]
#[path = "runtime_confine_tests.rs"]
mod tests;
