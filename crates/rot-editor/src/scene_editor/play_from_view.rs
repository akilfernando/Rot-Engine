//! Play From Scene View (Unreal's Play From Here): start Play with the
//! player where the Scene view is looking. The player is the object the
//! game camera follows, else the scene's only enabled Character
//! Controller. With neither, the game camera takes the Scene view's pose.
//! Only the Play snapshot changes; the scene and its file do not.

use super::{
    component_camera::orthographic_shot,
    scene_view_move::{local_point, view_pose},
    ComponentWorkspace,
};
use crate::behavior_ui::PlayStart;
use crate::{strings::Text, workspace::Action};
use eframe::egui;
use glam::{DMat4, DQuat, DVec3, EulerRot};
use rot_render::{CameraMatrices, CameraState};
use rot_scene::component_scene::{CameraView, Component, ObjectNode, TransformLens};
use rot_scene::Transform;
use std::collections::HashSet;

/// The Scene view's perspective field of view, in degrees.
const SCENE_VIEW_FOV: f32 = 45.0;

/// An enabled Character Controller's radius, height and offset.
fn controller(object: &ObjectNode) -> Option<(f64, f64, DVec3)> {
    object
        .components
        .iter()
        .find_map(|component| match component.kind {
            Component::CharacterController {
                radius,
                height,
                offset,
                ..
            } if component.enabled => Some((
                f64::from(radius),
                f64::from(height),
                DVec3::from_array(offset.map(f64::from)),
            )),
            _ => None,
        })
}

impl ComponentWorkspace {
    /// Why Play From Scene View cannot run now, if it cannot.
    pub(super) fn play_from_view_refusal(&self) -> Option<Text> {
        if self.runtime.in_play_mode() || self.runtime.play_transition_pending() {
            Some(Text::PlayFromViewStopPlay)
        } else if self.runtime.recording_armed() {
            Some(Text::PlayFromViewRecording)
        } else if self.view.navigation.camera.is_none() {
            Some(Text::ViewMoveOpenScene)
        } else {
            None
        }
    }

    /// The Edit menu item: disabled with its reason, else its hint.
    pub(super) fn play_from_view_menu_item(&mut self, ui: &mut egui::Ui, action: Action) {
        let refusal = self.play_from_view_refusal();
        let response = ui.add_enabled(
            refusal.is_none() && self.prefab_stage_allows(action),
            egui::Button::new(action.label()).shortcut_text(self.workspace.shortcut_hint(action)),
        );
        let response = match refusal {
            Some(reason) => response.on_disabled_hover_text(reason.plain()),
            None => response.on_hover_text(Text::PlayFromSceneViewHint.plain()),
        };
        if response.clicked() {
            ui.close();
            self.command_from_ui(ui.ctx(), action);
        }
    }

    pub(super) fn play_from_scene_view(&mut self) {
        let start = match self.play_from_view_refusal() {
            Some(reason) => Err(reason.plain().to_owned()),
            None => self.play_start_from_view(),
        };
        match start {
            Ok(start) => {
                self.error = None;
                self.clear_animation_preview();
                self.runtime.queue_play_from_view(start);
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    fn play_start_from_view(&self) -> Result<PlayStart, String> {
        let state = self
            .view
            .navigation
            .camera
            .ok_or(Text::ViewMoveOpenScene.plain())?;
        let scene = self.session.scene();
        let hierarchy = scene.validate().map_err(|error| error.to_string())?;
        let camera = scene.camera_selection(&hierarchy);
        let followed = camera
            .and_then(|camera| camera.view.followed_target())
            .and_then(|id| scene.objects.iter().position(|object| object.id == id));
        let controllers: Vec<usize> = (0..scene.objects.len())
            .filter(|&index| {
                hierarchy.effectively_enabled[index] && controller(&scene.objects[index]).is_some()
            })
            .collect();
        let (player, note) = match (followed, controllers.as_slice()) {
            (Some(index), _) | (None, &[index]) => (Some(index), None),
            (None, []) => (None, None),
            (None, _) => (None, Some(Text::PlayFromViewWhichPlayer.plain())),
        };
        let aspect = self
            .view
            .aspect
            .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
            .unwrap_or(16.0 / 9.0);
        let matrices = state
            .matrices(aspect)
            .ok_or(Text::ViewMoveOpenScene.plain())?;
        if let Some(index) = player {
            let transform = self.player_start(index, state, matrices, aspect);
            transform.validate().map_err(|error| error.to_string())?;
            return Ok(PlayStart {
                transforms: vec![(scene.objects[index].id.clone(), transform)],
                camera: None,
                note,
            });
        }
        let camera = camera.ok_or(Text::PlayFromViewNothing.plain())?;
        let (transform, view) =
            self.camera_start(camera.owner, camera.view, state, matrices, aspect)?;
        transform.validate().map_err(|error| error.to_string())?;
        Ok(PlayStart {
            transforms: vec![(scene.objects[camera.owner].id.clone(), transform)],
            camera: Some((camera.component.id.clone(), view)),
            note,
        })
    }

    fn parent_world(&self, index: usize) -> DMat4 {
        self.parents[index]
            .and_then(|parent| self.preview_world.get(parent).copied())
            .unwrap_or(DMat4::IDENTITY)
    }

    /// The player's start: its feet on the surface under the centre of the
    /// Scene view, else at the view's pivot. In 2D, the pivot's x and y and
    /// the saved z. Rotation stays as saved.
    fn player_start(
        &self,
        index: usize,
        state: CameraState,
        matrices: CameraMatrices,
        aspect: f32,
    ) -> Transform {
        let scene = self.session.scene();
        let object = &scene.objects[index];
        let origin = self.preview_world.get(index).map_or(
            DVec3::from_array(object.transform.translation.map(f64::from)),
            |world| world.w_axis.truncate(),
        );
        let pivot = DVec3::from_array(state.target.map(f64::from));
        let world = if self.view.navigation.flat_view {
            DVec3::new(pivot.x, pivot.y, origin.z)
        } else {
            // The player and its children are never its own surface.
            let ids: HashSet<&str> = (0..scene.objects.len())
                .filter(|&row| {
                    std::iter::successors(Some(row), |&row| self.parents[row])
                        .any(|ancestor| ancestor == index)
                })
                .map(|row| scene.objects[row].id.as_str())
                .collect();
            let preview = self.preview.as_ref().ok();
            let rows: HashSet<usize> = preview.map_or_else(HashSet::new, |preview| {
                preview
                    .scene()
                    .objects
                    .iter()
                    .enumerate()
                    .filter(|(_, drawn)| ids.contains(drawn.id.as_str()))
                    .map(|(row, _)| row)
                    .collect()
            });
            let rect =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(512.0 * aspect, 512.0));
            let ground = preview
                .and_then(|preview| {
                    preview.surface_at(&self.meshes, matrices, rect, rect.center(), |row| {
                        rows.contains(&row)
                    })
                })
                .map_or(pivot, |hit| DVec3::from_array(hit.surface.position));
            // Below the origin: the capsule's lowest point, else the lowest
            // drawn point of the object and its children.
            let (shift, lowest) = match controller(object) {
                Some((radius, height, offset)) => {
                    let rotation = scene.world_rotation(index, &self.parents);
                    let center = rotation * offset;
                    let upright = (rotation * DVec3::Y).y.abs();
                    let half = (height * 0.5 - radius).max(0.0);
                    (
                        DVec3::new(center.x, 0.0, center.z),
                        center.y - upright * half - radius,
                    )
                }
                None => (
                    DVec3::ZERO,
                    preview.map_or(0.0, |preview| {
                        preview.surface_support(
                            &self.meshes,
                            matrices,
                            rows.iter().copied(),
                            origin,
                            DVec3::Y,
                        )
                    }),
                ),
            };
            ground - shift - DVec3::Y * lowest
        };
        let mut transform = object.transform.clone();
        transform.translation = local_point(self.parent_world(index), world)
            .as_vec3()
            .to_array();
        transform
    }

    /// The game camera at the Scene view's pose. An orthographic view gives
    /// an orthographic camera of the same size; a perspective view keeps a
    /// Transform camera's lens and gives any other camera the view's lens.
    fn camera_start(
        &self,
        owner: usize,
        view: &CameraView,
        state: CameraState,
        matrices: CameraMatrices,
        aspect: f32,
    ) -> Result<(Transform, CameraView), String> {
        let scene = self.session.scene();
        let (eye, rotation, view) = if state.orthographic {
            let (shot, lens) = orthographic_shot(matrices, aspect)?;
            let [x, y, z] = shot.rotation.map(f64::from);
            (
                DVec3::from_array(shot.translation.map(f64::from)),
                DQuat::from_euler(EulerRot::ZYX, z, y, x),
                CameraView::Transform(TransformLens::Orthographic(lens)),
            )
        } else {
            let (eye, rotation, _) = view_pose(state).ok_or(Text::ViewMoveOpenScene.plain())?;
            let view = match view {
                CameraView::Transform(TransformLens::Perspective(lens)) => {
                    let mut lens = lens.clone();
                    lens.look_at = None;
                    lens.path = None;
                    CameraView::Transform(TransformLens::Perspective(lens))
                }
                _ => CameraView::transform_perspective(SCENE_VIEW_FOV),
            };
            (eye, rotation, view)
        };
        let parent_rotation = self.parents[owner].map_or(DQuat::IDENTITY, |parent| {
            scene.world_rotation(parent, &self.parents)
        });
        let mut transform = scene.objects[owner].transform.clone();
        transform.translation = local_point(self.parent_world(owner), eye)
            .as_vec3()
            .to_array();
        let (z, y, x) = (parent_rotation.inverse() * rotation)
            .normalize()
            .to_euler(EulerRot::ZYX);
        transform.rotation = [x as f32, y as f32, z as f32];
        Ok((transform, view))
    }

    /// Play Values' Apply to Scene. The saved start of an object Play From
    /// Scene View moved stays as saved. True when the scene changed.
    pub(super) fn apply_play_values(&mut self, mut object: ObjectNode) -> bool {
        if let Some(start) = self.runtime.play_start() {
            if let Some(saved) = self
                .session
                .scene()
                .objects
                .iter()
                .find(|o| o.id == object.id)
            {
                if start.keep_saved(saved, &mut object) {
                    self.console.push(
                        crate::console::Level::Warning,
                        "Play",
                        Text::PlayFromViewApplyKept.plain(),
                    );
                }
            }
        }
        let revision = self.session.revision();
        match self.session.put_object(revision, object) {
            Ok(next) if next != revision => {
                self.refresh();
                true
            }
            Ok(_) => false,
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "play_from_view_tests.rs"]
mod tests;
