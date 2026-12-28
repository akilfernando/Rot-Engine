//! 2D follow in Play: each fixed tick moves every following orthographic
//! camera's view toward its target, through the dead zone, damping,
//! look-ahead and bounds, and publishes the pose beside the follow cameras'
//! samples. The last tick's view and target position travel in those
//! samples, so the same inputs give the same poses.
use super::component_runtime::ComponentWorld;
use glam::DVec2;
use rot_scene::camera_follow_2d::{FollowPlane, FollowTrack};
use rot_scene::{chase_sample, ChaseCameraSample};
use std::sync::Arc;

impl ComponentWorld {
    /// Add a sample for every following camera. `dt` is 0 when the tick does
    /// not advance, which holds each view where it was.
    pub(super) fn publish_follow_cameras(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        previous: Option<&[ChaseCameraSample]>,
        dt: f64,
    ) {
        let plan = &self.draw_plan;
        let prior = |id: &str| previous.and_then(|samples| chase_sample(samples, id));
        for camera in plan.follow_cameras() {
            let owner = camera.owner_index;
            if !camera.enabled || !self.hierarchy.effectively_enabled[owner] {
                continue;
            }
            let follow = &camera.follow;
            let plane = FollowPlane::new(self.world_matrices[owner], self.world_rotations[owner]);
            let target = plane.project(self.world_matrices[camera.target_index].w_axis.truncate());
            // A new target, like the first tick, is framed at once.
            let last = prior(&camera.id)
                .filter(|sample| sample.target_id == camera.target_id)
                .and_then(|sample| sample.follow);
            let track = match last {
                Some(last) if dt > 0.0 => {
                    let velocity = (target - last.target) / dt;
                    let goal = follow.goal(target, velocity);
                    FollowTrack {
                        centre: follow.step(last.centre, goal, dt, camera.half_view),
                        target,
                    }
                }
                Some(last) => FollowTrack {
                    centre: follow.clamp(last.centre, camera.half_view),
                    target: last.target,
                },
                None => FollowTrack {
                    centre: follow.start(follow.goal(target, DVec2::ZERO), camera.half_view),
                    target,
                },
            };
            self.push_followed(samples, &camera.id, &camera.target_id, track);
        }
        // A camera whose target was destroyed holds its last view.
        for sample in previous.into_iter().flatten() {
            let Some(track) = sample.follow else {
                continue;
            };
            if samples.iter().any(|kept| kept.id == sample.id)
                || plan.follow_cameras().iter().any(|c| c.id == sample.id)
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
            if enabled && self.hierarchy.effectively_enabled[owner] {
                self.push_followed(samples, &sample.id, &sample.target_id, track);
            }
        }
    }

    fn push_followed(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        id: &Arc<str>,
        target_id: &Arc<str>,
        track: FollowTrack,
    ) {
        let Some((owner, lens)) = self.draw_plan.transform_camera(id) else {
            return;
        };
        let rotation = self.world_rotations[owner];
        let plane = FollowPlane::new(self.world_matrices[owner], rotation);
        let mut placed = self.world_matrices[owner];
        placed.w_axis = plane.eye(track.centre).extend(1.0);
        let Ok(pose) = lens.resolve_pose(placed, rotation) else {
            return;
        };
        samples.push(ChaseCameraSample {
            id: Arc::clone(id),
            target_id: Arc::clone(target_id),
            distance: 0.0,
            pose,
            look: Default::default(),
            follow: Some(track),
            path: None,
        });
    }
}

#[cfg(test)]
#[path = "runtime_follow_2d_tests.rs"]
mod tests;
