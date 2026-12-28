//! 2D follow in Play: each fixed tick moves every following orthographic
//! camera's view toward its target, through the dead zone, damping,
//! look-ahead and bounds, and publishes the pose beside the follow cameras'
//! samples. The last tick's view and target position travel in those
//! samples, so the same inputs give the same poses.
use super::component_runtime::ComponentWorld;
use glam::DVec2;
use rot_scene::camera_fit::ADAPTIVE_ASPECT;
use rot_scene::camera_follow_2d::{FollowPlane, FollowTrack};
use rot_scene::component_scene::{TransformLens, TransformProjection};
use rot_scene::{chase_sample, ChaseCameraSample};
use std::sync::Arc;

/// The vertical size an orthographic sample drew with.
fn drawn_size(sample: &ChaseCameraSample) -> Option<f64> {
    match sample.pose.projection {
        TransformProjection::Orthographic { vertical_size } => Some(f64::from(vertical_size)),
        TransformProjection::Perspective { .. } => None,
    }
}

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
            let last_sample =
                prior(&camera.id).filter(|sample| sample.target_id == camera.target_id);
            let last = last_sample.and_then(|sample| sample.follow);
            let goal = match last {
                Some(last) if dt > 0.0 => follow.goal(target, (target - last.target) / dt),
                _ => follow.goal(target, DVec2::ZERO),
            };
            // Fit Group sets the size first, about where the view heads, so
            // the bounds then hold the view of that size.
            let size = self.fitted_size(camera, &plane, last_sample, last, goal, dt);
            let half_view = match (size, self.draw_plan.transform_camera(&camera.id)) {
                (Some(size), Some((_, TransformLens::Orthographic(lens)))) => lens
                    .aspect_ratio
                    .map(|ratio| DVec2::new(size * 0.5 * f64::from(ratio), size * 0.5)),
                _ => camera.half_view,
            };
            let track = match last {
                Some(last) if dt > 0.0 => FollowTrack {
                    centre: follow.step(last.centre, goal, dt, half_view),
                    target,
                },
                Some(last) => FollowTrack {
                    centre: follow.clamp(last.centre, half_view),
                    target: last.target,
                },
                None => FollowTrack {
                    centre: follow.start(goal, half_view),
                    target,
                },
            };
            self.push_followed(samples, &camera.id, &camera.target_id, track, size);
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
                // A fitted view keeps the size it had.
                let fitted = matches!(
                    plan.transform_camera(&sample.id),
                    Some((_, TransformLens::Orthographic(lens)))
                        if lens.follow.as_ref().is_some_and(|follow| follow.fit.is_some())
                );
                let size = drawn_size(sample).filter(|_| fitted);
                self.push_followed(samples, &sample.id, &sample.target_id, track, size);
            }
        }
    }

    /// The size Fit Group gives a following camera this tick, or `None`
    /// for one without it. A size a script or Timeline set wins for the
    /// Play session. A group with no member that counts holds the size it
    /// had.
    fn fitted_size(
        &self,
        camera: &rot_scene::PlannedFollow2d,
        plane: &FollowPlane,
        last_sample: Option<&ChaseCameraSample>,
        last: Option<FollowTrack>,
        goal: DVec2,
        dt: f64,
    ) -> Option<f64> {
        let fit = camera.follow.fit?;
        let set = self
            .visual_overrides
            .camera_lenses
            .get(camera.id.as_ref())
            .and_then(|lens| lens.size);
        if let Some(set) = set {
            return Some(f64::from(set));
        }
        let before = last_sample.and_then(drawn_size);
        let Some(frame) = self.target_groups.frame(camera.target_index) else {
            return before;
        };
        let Some((_, TransformLens::Orthographic(lens))) =
            self.draw_plan.transform_camera(&camera.id)
        else {
            return None;
        };
        let follow = &camera.follow;
        let aspect = lens.aspect_ratio.map_or(ADAPTIVE_ASPECT, f64::from);
        // Where the view's centre goes before the bounds hold it.
        let heading = match last {
            Some(last) if dt > 0.0 => follow.step(last.centre, goal, dt, None),
            Some(last) => last.centre,
            None => follow.start(goal, None),
        };
        // A view no larger than the bounds, so it never has to be centred
        // on them; the minimum still wins.
        let cap = follow.bounds.map(|bounds| {
            let height = f64::from(bounds.max[1] - bounds.min[1]);
            let width = f64::from(bounds.max[0] - bounds.min[0]);
            height.min(width / aspect)
        });
        let wanted = fit.orthographic_size(plane, heading, aspect, &frame.members, cap);
        Some(match before {
            Some(before) if dt > 0.0 => fit.step(before, wanted, dt),
            Some(before) => before,
            None => wanted,
        })
    }

    fn push_followed(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        id: &Arc<str>,
        target_id: &Arc<str>,
        track: FollowTrack,
        size: Option<f64>,
    ) {
        let Some((owner, lens)) = self.draw_plan.transform_camera(id) else {
            return;
        };
        let rotation = self.world_rotations[owner];
        let plane = FollowPlane::new(self.world_matrices[owner], rotation);
        let mut placed = self.world_matrices[owner];
        placed.w_axis = plane.eye(track.centre).extend(1.0);
        let Ok(mut pose) = lens.resolve_pose(placed, rotation) else {
            return;
        };
        if let (Some(size), TransformProjection::Orthographic { .. }) = (size, pose.projection) {
            pose.projection = TransformProjection::Orthographic {
                vertical_size: size as f32,
            };
        }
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
