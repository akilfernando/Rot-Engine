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
        let elapsed = now.saturating_duration_since(self.started).as_secs_f64();
        let fraction = (elapsed / self.seconds).clamp(0.0, 1.0);
        if fraction == 0.0 {
            return self.from;
        }
        if fraction == 1.0 {
            return self.to;
        }
        let t = fraction * fraction * (3.0 - 2.0 * fraction);
        let orientation = |pose: TransformCameraPose| {
            let forward = Vec3::from_array(pose.forward);
            let up = Vec3::from_array(pose.up);
            Quat::from_mat3(&Mat3::from_cols(forward.cross(up), up, -forward)).normalize()
        };
        let rotation = orientation(self.from).slerp(orientation(self.to), t as f32);
        let mut lens = if t < 0.5 { self.from } else { self.to };
        let lerp = |a: f32, b: f32| (f64::from(a) + t * (f64::from(b) - f64::from(a))) as f32;
        match (self.from.projection, self.to.projection) {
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
            eye: DVec3::from_array(self.from.eye.map(f64::from))
                .lerp(DVec3::from_array(self.to.eye.map(f64::from)), t)
                .as_vec3()
                .to_array(),
            forward: (rotation * -Vec3::Z).to_array(),
            up: (rotation * Vec3::Y).to_array(),
            ..lens
        }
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
