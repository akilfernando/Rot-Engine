//! A camera on a Path in Play: each fixed tick it sits at Position, or
//! moves along the path toward the place nearest its target, with damping,
//! and publishes the pose beside the follow cameras' samples. The eased
//! distance and the target's last nearest place travel in those samples,
//! so the same inputs give the same poses. Runs before Look At, which turns
//! a camera on a path toward its own target from where the path put it.
use super::component_runtime::ComponentWorld;
use rot_scene::camera_path::{pose_at, PathTrack};
use rot_scene::{chase_sample, ChaseCameraSample};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The cameras warned about this Play, and the warnings not yet in the
/// Console: one per camera whose path is missing or too short.
#[derive(Clone, Debug, Default)]
pub(crate) struct PathWarnings {
    warned: RefCell<BTreeSet<Arc<str>>>,
    pending: RefCell<Vec<crate::ScriptLog>>,
}

impl PathWarnings {
    fn warn(&self, camera: &Arc<str>, object: &str, message: String) {
        if self.warned.borrow_mut().insert(Arc::clone(camera)) {
            self.pending.borrow_mut().push(crate::ScriptLog {
                binding_id: String::new(),
                object_id: object.to_owned(),
                level: crate::ScriptLogLevel::Warning,
                message,
                location: None,
            });
        }
    }

    /// The warnings to show this tick.
    pub(crate) fn take(&self) -> Vec<crate::ScriptLog> {
        std::mem::take(&mut self.pending.borrow_mut())
    }
}

impl ComponentWorld {
    /// Add a sample for every enabled camera on a path. `dt` is 0 when the
    /// tick does not advance, which holds each camera where it was.
    pub(super) fn publish_path_cameras(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        previous: Option<&[ChaseCameraSample]>,
        dt: f64,
    ) {
        let plan = &self.draw_plan;
        for camera in plan.path_cameras() {
            let owner = camera.owner_index;
            if !camera.enabled || !self.hierarchy.effectively_enabled[owner] {
                continue;
            }
            // Another path starts afresh.
            let prior = previous
                .and_then(|samples| chase_sample(samples, &camera.id))
                .filter(|sample| sample.target_id == camera.path_id && sample.path.is_some());
            let table = camera
                .path
                .and_then(|index| plan.paths()[index].table(&self.world_matrices));
            let Some(table) = table else {
                let object = &self.scene.objects[owner];
                self.path_warnings.warn(
                    &camera.id,
                    &object.id,
                    format!(
                        "Camera on \"{}\" holds still: its Path {} is missing or has fewer than two points.",
                        object.name, camera.path_id
                    ),
                );
                // Where it was, or where its own object puts it.
                if let Some(prior) = prior {
                    samples.push(prior.clone());
                }
                continue;
            };
            let settings = &camera.settings;
            let last = prior.and_then(|sample| sample.path);
            let track = match (&camera.target, last) {
                (Some((_, target)), last) => {
                    let point = self.world_matrices[*target].w_axis.truncate();
                    match last.filter(|last| last.nearest.is_some()) {
                        Some(last) if dt > 0.0 => {
                            let (nearest, goal) = settings.goal(&table, point, last.nearest);
                            PathTrack {
                                distance: settings.step(&table, last.distance, goal, dt),
                                nearest: Some(nearest),
                            }
                        }
                        Some(last) => PathTrack {
                            distance: table.hold(last.distance),
                            nearest: last.nearest.map(|nearest| table.hold(nearest)),
                        },
                        // The first tick, or a new target, is framed at once.
                        None => settings.stopped(&table, Some(point), 0.0),
                    }
                }
                // A target that is gone leaves the camera where it was.
                (None, Some(last)) if settings.target.is_some() => PathTrack {
                    distance: table.hold(last.distance),
                    nearest: last.nearest,
                },
                (None, _) => {
                    let position = self
                        .visual_overrides
                        .camera_lenses
                        .get(camera.id.as_ref())
                        .and_then(|lens| lens.path_position)
                        .unwrap_or(settings.position);
                    settings.stopped(&table, None, position)
                }
            };
            self.push_on_path(samples, camera, &table, track);
        }
    }

    fn push_on_path(
        &self,
        samples: &mut Vec<ChaseCameraSample>,
        camera: &rot_scene::camera_path::PlannedPathCamera,
        table: &rot_scene::path::PathTable,
        track: PathTrack,
    ) {
        let Some((owner, lens)) = self.draw_plan.transform_camera(&camera.id) else {
            return;
        };
        let (eye, rotation) = pose_at(table, track.distance, self.world_rotations[owner]);
        let mut placed = self.world_matrices[owner];
        placed.w_axis = eye.extend(1.0);
        let Ok(mut pose) = lens.resolve_pose(placed, rotation) else {
            return;
        };
        if let (Some(&fov), rot_scene::component_scene::TransformProjection::Perspective { .. }) = (
            self.visual_overrides.camera_fovs.get(camera.id.as_ref()),
            pose.projection,
        ) {
            pose.projection = rot_scene::component_scene::TransformProjection::Perspective {
                vertical_fov_degrees: fov,
            };
        }
        samples.push(ChaseCameraSample {
            id: Arc::clone(&camera.id),
            target_id: Arc::clone(&camera.path_id),
            distance: 0.0,
            pose,
            look: Default::default(),
            follow: None,
            path: Some(track),
        });
    }
}

#[cfg(test)]
#[path = "runtime_path_camera_tests.rs"]
mod tests;
