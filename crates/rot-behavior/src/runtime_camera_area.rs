//! Camera Areas in Play. Each fixed tick tests every area's target at its
//! committed position. The winning area's camera is shown over every Camera
//! priority in a transient layer kept here, never in the scene, so priority
//! writes and `host.set_active_camera` keep applying beneath it and leaving
//! restores the camera beneath with the area's Blend Out.
use super::component_runtime::ComponentWorld;
use super::runtime_camera::CameraSwitch;
use rot_scene::camera_area::{winning_area, AreaChoice};
use rot_scene::{SceneDrawFrame, SceneError};
use std::sync::Arc;

/// The area holding its target, as of the last test.
#[derive(Clone, Debug, Default)]
pub(crate) struct AreaState {
    /// False until the first test after a load or Reset, which shows its
    /// camera at once instead of blending to it.
    tested: bool,
    holding: Option<AreaChoice>,
}

impl ComponentWorld {
    /// Keep the draw plan and `frame` showing the holding area's camera.
    /// With `test`, the areas are tested first; a change of camera returns
    /// the switch to blend with: the new area's Blend In, or on leaving
    /// every area the left one's Blend Out. `frame` must have been built
    /// from the current plan or the one it replaced this tick.
    pub(super) fn update_camera_area(
        &mut self,
        frame: &mut SceneDrawFrame,
        test: bool,
    ) -> Result<Option<CameraSwitch>, SceneError> {
        if !self.draw_plan.has_camera_areas() {
            self.camera_area = AreaState::default();
            return Ok(None);
        }
        let previous = self.camera_area.holding.clone();
        let first = !self.camera_area.tested;
        if test || first {
            self.camera_area = AreaState {
                tested: true,
                holding: winning_area(
                    &self.scene,
                    &self.hierarchy,
                    &self.object_indices,
                    &self.world_matrices,
                ),
            };
        }
        let wanted = self
            .camera_area
            .holding
            .as_ref()
            .map(|area| area.camera.as_str());
        if self.draw_plan.raised_camera() != wanted {
            let plan = self
                .draw_plan
                .with_raised_camera(&self.scene, &self.hierarchy, wanted);
            plan.refresh_frame_camera(
                frame,
                &self.world_matrices,
                &self.world_rotations,
                &self.visual_overrides,
            )?;
            self.draw_plan = Arc::new(plan);
        }
        let camera = |area: &Option<AreaChoice>| area.as_ref().map(|area| area.camera.clone());
        if first || camera(&previous) == camera(&self.camera_area.holding) {
            return Ok(None);
        }
        let seconds = match (&self.camera_area.holding, &previous) {
            (Some(entered), _) => entered.blend_in,
            (None, Some(left)) => left.blend_out,
            (None, None) => 0.0,
        };
        Ok(frame.active_camera().map(|active| CameraSwitch {
            target: active.component_id.clone(),
            seconds: f64::from(seconds),
        }))
    }
}

#[cfg(test)]
#[path = "runtime_camera_area_tests.rs"]
mod tests;
