//! Stage the chase-camera arm on committed physics and publish it in the draw frame.
use super::component_runtime::ComponentWorld;
use super::physics::{CastShapeSpec, PhysicsQueryFilter};
use crate::Runtime;
use rot_scene::component_scene::{ChaseLook, LookAxis, TransformCameraPose};
use rot_scene::input::{ActionValue, ValidatedActionFrame};
use rot_scene::{chase_sample, ChaseCameraSample, SceneDrawFrame, SceneError};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A script's aim for one follow camera, in degrees.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LookWrite {
    pub(super) yaw: Option<f64>,
    pub(super) pitch: Option<f64>,
}

/// What turns the view in a committed tick: the admitted actions and the
/// script aims.
#[derive(Clone, Copy)]
pub(super) struct LookInput<'a> {
    pub(super) frame: Option<&'a ValidatedActionFrame>,
    pub(super) writes: Option<&'a BTreeMap<String, LookWrite>>,
}

impl LookInput<'_> {
    /// An action's value split into the rate from keys or a stick and the
    /// distance the mouse moved. A supplied frame carries no mouse movement,
    /// so its whole value is a rate.
    fn axis(&self, action: Option<&str>) -> LookAxis {
        let Some((id, frame)) = action.zip(self.frame) else {
            return LookAxis::default();
        };
        match frame.get(id) {
            Some(ActionValue::Axis1d { value }) => {
                let moved = frame.mouse_part(id);
                LookAxis {
                    rate: *value - moved,
                    moved,
                }
            }
            _ => LookAxis::default(),
        }
    }
}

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
        look_input: Option<LookInput<'_>>,
    ) {
        let cameras = self.draw_plan.chase_cameras();
        if cameras.is_empty()
            && self.draw_plan.look_at_cameras().is_empty()
            && self.draw_plan.follow_cameras().is_empty()
            && self.draw_plan.path_cameras().is_empty()
            && self.draw_plan.confined_cameras().is_empty()
            && draw.chase_camera_samples().is_none()
            && previous.is_none()
        {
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
            // A new target starts from rest, like the arm.
            let prior = previous
                .and_then(|samples| chase_sample(samples, &plan.id))
                .filter(|previous| previous.target_id == plan.target_id);
            let mut look = prior.map_or_else(ChaseLook::default, |prior| prior.look);
            // A rig without look actions only turns when a script aims it.
            let input = look_input.filter(|input| {
                plan.view.has_look_actions() || input.writes.is_some_and(|w| !w.is_empty())
            });
            if let Some(input) = input {
                if let Some(aim) = input.writes.and_then(|writes| writes.get(plan.id.as_ref())) {
                    look = plan.view.aim_look(look, aim.yaw, aim.pitch);
                }
                look = plan.view.advance_look_moved(
                    look,
                    input.axis(plan.view.look_yaw_action.as_deref()),
                    input.axis(plan.view.look_pitch_action.as_deref()),
                    fixed_dt,
                );
            }
            let Ok(arm) = plan.view.resolve_arm_looking(
                self.world_matrices[target],
                self.world_rotations[target],
                look,
            ) else {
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
                prior.map_or(clear, |previous| {
                    clear.min(previous.distance + f64::from(plan.view.recovery_speed) * fixed_dt)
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
                look,
                follow: None,
                path: None,
            });
        }
        // Paths and follow first: Look At turns a camera on a path from
        // where it is, and holds any camera left without a sample.
        self.publish_path_cameras(&mut samples, previous.map(|samples| &samples[..]), fixed_dt);
        self.publish_follow_cameras(&mut samples, previous.map(|samples| &samples[..]), fixed_dt);
        self.publish_look_at_cameras(&mut samples, previous.map(|samples| &samples[..]), fixed_dt);
        // Last, after everything that moves a camera: hold confined ones
        // inside their boxes.
        let boxes = self.confine_cameras(&mut samples);
        if !boxes.is_empty() || draw.camera_confines().is_some() {
            draw.set_camera_confines(boxes.into());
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
