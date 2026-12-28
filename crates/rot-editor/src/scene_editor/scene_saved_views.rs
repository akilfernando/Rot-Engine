//! The Scene view's remembered camera (P5B-259). The camera is editor data
//! in the scene's `scene-views` file, beside the hidden and locked objects:
//! it never marks the scene changed, adds an Undo step or touches the scene
//! file.
//!
//! The camera is written when the scene closes (another scene opens, the
//! Project Hub opens, the editor exits) and once the view has stayed still
//! for [`SETTLE_SECONDS`] with no pointer button held, so an orbit is
//! written once, after it ends.

use super::ComponentWorkspace;
use crate::workspace::SceneViewState;
use eframe::egui;
use rot_render::CameraState;

/// How long the Scene view camera stays still before it is written.
const SETTLE_SECONDS: f64 = 1.0;

#[derive(Default)]
pub(super) struct SavedViews {
    /// The camera waiting to be written and when it last moved.
    settle: Option<(CameraState, f64)>,
}

impl ComponentWorkspace {
    /// Open the scene where it was left: a stored camera replaces the
    /// first frame's fit. A scene without one keeps today's start.
    pub(super) fn restore_view_camera(&mut self, state: &SceneViewState) {
        if self.prefab_stage.is_some() {
            return;
        }
        if let Some(camera) = state.camera.filter(|camera| camera.is_valid()) {
            self.navigation.camera = Some(camera);
            self.navigation.view_preset = None;
        }
    }

    /// The scene's own Scene view camera; in Prefab Mode, the one parked
    /// with the scene.
    fn scene_camera(&self) -> Option<CameraState> {
        match &self.prefab_stage {
            Some(stage) => stage.host_camera(),
            None => self.navigation.camera,
        }
        .filter(|camera| camera.is_valid())
    }

    /// Write the scene's Scene view camera to its `scene-views` file when
    /// it changed. A failed write is not reported: this runs as the scene
    /// closes, and the next close or pause tries again.
    pub(super) fn remember_view_camera(&mut self) {
        self.saved_views.settle = None;
        let Some(camera) = self.scene_camera() else {
            return;
        };
        if self.prefab_stage.is_none() && self.scene_view.camera == Some(camera) {
            return;
        }
        // In Prefab Mode the scene's own state is parked with the stage;
        // the file is merged and written all the same.
        let mut parked = SceneViewState::default();
        let state = if self.prefab_stage.is_some() {
            &mut parked
        } else {
            &mut self.scene_view
        };
        let _ = self
            .workspace
            .change_scene_view(&self.path, state, |state| state.camera = Some(camera));
    }

    /// After each Scene view frame: write the camera once it has stayed
    /// still, and wake the editor when that time comes.
    pub(super) fn settle_view_camera(&mut self, ctx: &egui::Context) {
        if self.prefab_stage.is_some() {
            return;
        }
        let Some(camera) = self.navigation.camera.filter(|camera| camera.is_valid()) else {
            return;
        };
        if self.scene_view.camera == Some(camera) {
            self.saved_views.settle = None;
            return;
        }
        let (now, held) = ctx.input(|input| (input.time, input.pointer.any_down()));
        match self.saved_views.settle {
            Some((waiting, since)) if waiting == camera && !held => {
                let waited = now - since;
                if waited >= SETTLE_SECONDS {
                    self.remember_view_camera();
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                        SETTLE_SECONDS - waited,
                    ));
                }
            }
            _ => {
                self.saved_views.settle = Some((camera, now));
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(SETTLE_SECONDS));
            }
        }
    }
}

#[cfg(test)]
#[path = "scene_saved_views_tests.rs"]
mod tests;
