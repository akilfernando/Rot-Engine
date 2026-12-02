use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, Mat3, Quat, Vec3};

use crate::component_scene::{
    CameraClip, CameraSelection, CameraSelectionReason, ComponentScene, TransformCameraPose,
    TransformProjection,
};
use crate::ResolvedPlayerView;

/// The game camera selected for a committed frame.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ActiveCamera {
    pub component_id: String,
    pub object_id: String,
    pub priority: i32,
    pub reason: CameraSelectionReason,
}

impl ActiveCamera {
    pub fn from_selection(scene: &ComponentScene, camera: CameraSelection<'_>) -> Self {
        Self {
            component_id: camera.component.id.clone(),
            object_id: scene.objects[camera.owner].id.clone(),
            priority: camera.priority,
            reason: camera.reason,
        }
    }
}

/// The current endpoints of a transition, sampled on the presentation clock.
#[derive(Clone, Debug)]
pub struct CameraBlend {
    pub source_id: Option<String>,
    pub from: TransformCameraPose,
    pub to: TransformCameraPose,
    pub started: Instant,
    pub seconds: f64,
}

impl CameraBlend {
    pub fn in_progress(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started).as_secs_f64() < self.seconds
    }

    pub fn sample(&self, now: Instant) -> TransformCameraPose {
        self.sample_elapsed(now.saturating_duration_since(self.started).as_secs_f64())
    }

    /// Sample committed endpoints at an elapsed presentation time in seconds.
    pub fn sample_elapsed(&self, elapsed: f64) -> TransformCameraPose {
        Self::interpolate(self.from, self.to, Self::weight(elapsed, self.seconds))
    }

    pub(crate) fn weight(elapsed: f64, duration: f64) -> f64 {
        if duration <= 0.0 {
            return 1.0;
        }
        let fraction = (elapsed / duration).clamp(0.0, 1.0);
        fraction * fraction * (3.0 - 2.0 * fraction)
    }

    pub(crate) fn interpolate(
        from_pose: TransformCameraPose,
        to_pose: TransformCameraPose,
        t: f64,
    ) -> TransformCameraPose {
        if t == 0.0 {
            return from_pose;
        }
        if t == 1.0 {
            return to_pose;
        }
        let orientation = |pose: TransformCameraPose| {
            let forward = Vec3::from_array(pose.forward);
            let up = Vec3::from_array(pose.up);
            Quat::from_mat3(&Mat3::from_cols(forward.cross(up), up, -forward)).normalize()
        };
        let rotation = orientation(from_pose).slerp(orientation(to_pose), t as f32);
        let mut lens = if t < 0.5 { from_pose } else { to_pose };
        let lerp = |a: f32, b: f32| (f64::from(a) + t * (f64::from(b) - f64::from(a))) as f32;
        match (from_pose.projection, to_pose.projection) {
            (
                TransformProjection::Perspective {
                    vertical_fov_degrees: from,
                },
                TransformProjection::Perspective {
                    vertical_fov_degrees: to,
                },
            ) => {
                lens.projection = TransformProjection::Perspective {
                    vertical_fov_degrees: lerp(from, to),
                }
            }
            (
                TransformProjection::Orthographic {
                    vertical_size: from,
                },
                TransformProjection::Orthographic { vertical_size: to },
            ) => {
                lens.projection = TransformProjection::Orthographic {
                    vertical_size: lerp(from, to),
                }
            }
            _ => {}
        }
        TransformCameraPose {
            eye: DVec3::from_array(from_pose.eye.map(f64::from))
                .lerp(DVec3::from_array(to_pose.eye.map(f64::from)), t)
                .as_vec3()
                .to_array(),
            forward: (rotation * -Vec3::Z).to_array(),
            up: (rotation * Vec3::Y).to_array(),
            ..lens
        }
    }
}

/// Raise `target` above every other gameplay camera, writing the priorities
/// that change into `priorities`. `cameras` lists each gameplay camera with
/// its committed priority; a value already in `priorities` replaces it.
/// Shared by `host.set_active_camera` and Timeline camera cuts.
pub fn raise_camera_priorities<'a>(
    target: &str,
    cameras: impl Iterator<Item = (&'a str, i32)> + Clone,
    priorities: &mut BTreeMap<String, i32>,
) {
    let current = |priorities: &BTreeMap<String, i32>, id: &str, committed: i32| {
        priorities.get(id).copied().unwrap_or(committed)
    };
    let Some(committed) = cameras
        .clone()
        .find(|&(id, _)| id == target)
        .map(|(_, priority)| priority)
    else {
        return;
    };
    let target_priority = current(priorities, target, committed);
    let others = cameras.filter(|&(id, _)| id != target);
    let other_max = others
        .clone()
        .map(|(id, priority)| current(priorities, id, priority))
        .max();
    let raised = match other_max {
        Some(max) if target_priority > max => target_priority,
        Some(i32::MAX) => {
            // If the signed range is exhausted, preserve the order and ties
            // among other cameras while making room at the top.
            let mut ranks = others
                .map(|(id, priority)| (current(priorities, id, priority), id))
                .collect::<Vec<_>>();
            ranks.sort_unstable();
            let mut rank = 0;
            let mut previous = None;
            for (priority, id) in ranks {
                if previous != Some(priority) {
                    rank += 1;
                    previous = Some(priority);
                }
                priorities.insert(id.to_owned(), rank);
            }
            rank + 1
        }
        Some(max) => max + 1,
        None => target_priority,
    };
    if raised != target_priority {
        priorities.insert(target.to_owned(), raised);
    }
}

pub(crate) fn orbit_pose(view: ResolvedPlayerView) -> TransformCameraPose {
    let (sin_yaw, cos_yaw) = view.yaw.sin_cos();
    let (sin_pitch, cos_pitch) = view.pitch.sin_cos();
    let direction = Vec3::new(sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch);
    let forward = -direction.normalize();
    let up = forward.cross(Vec3::Y).normalize().cross(forward);
    TransformCameraPose {
        eye: (Vec3::from_array(view.anchor) + direction * view.distance).to_array(),
        forward: forward.to_array(),
        up: up.to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: view.vertical_fov_degrees,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: view.distance * 0.001,
            far: Some(view.distance * 100.0),
        }),
    }
}

pub(super) type ActiveSelection = Option<Arc<ActiveCamera>>;
