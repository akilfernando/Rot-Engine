//! Move to View and Align with View: put the selection where the Scene view
//! is looking, as Unity's GameObject menu does. Results are world poses
//! from the view camera, written back as local transforms under each
//! object's parent.

use super::ComponentWorkspace;
use crate::{strings::Text, workspace::Action};
use glam::{DMat3, DMat4, DQuat, DVec3, Mat4};
use rot_render::CameraState;

/// The view camera's eye, its rotation (an object turned to it looks along
/// its own -Z with +Y up, as a Camera does) and the point it orbits.
pub(super) fn view_pose(camera: CameraState) -> Option<(DVec3, DQuat, DVec3)> {
    let (view, _) = camera.matrices(1.0)?;
    let world = Mat4::from_cols_array_2d(&view).as_dmat4().inverse();
    let rotation = DQuat::from_mat3(&DMat3::from_mat4(world)).normalize();
    let eye = world.w_axis.truncate();
    let pivot = DVec3::from_array(camera.target.map(f64::from));
    (eye.is_finite() && rotation.is_finite()).then_some((eye, rotation, pivot))
}

/// A world point as a translation under a parent's world matrix.
pub(super) fn local_point(parent_world: DMat4, world: DVec3) -> DVec3 {
    parent_world.inverse().transform_point3(world)
}

impl ComponentWorkspace {
    /// Move to View and Align with View in View Presets, disabled with
    /// their reason.
    pub(super) fn view_move_commands(&self) -> Vec<(Action, Option<Option<Text>>)> {
        [Action::MoveToView, Action::AlignWithView]
            .into_iter()
            .map(|action| (action, self.view_move_refusal(action).map(Some)))
            .collect()
    }

    /// Why Move to View or Align with View cannot run now, if it cannot.
    pub(super) fn view_move_refusal(&self, action: Action) -> Option<Text> {
        if self.runtime.in_play_mode() {
            Some(Text::ViewMoveStopPlay)
        } else if self.selection.is_empty() {
            Some(Text::ViewMoveSelect)
        } else if action == Action::AlignWithView && self.selection.len() > 1 {
            Some(Text::AlignWithViewOne)
        } else if self.view.navigation.camera.is_none() {
            Some(Text::ViewMoveOpenScene)
        } else if self.authored_edit_pending() || self.ai_transition_pending() {
            Some(Text::CameraFinishEdit)
        } else {
            None
        }
    }

    pub(super) fn move_selection_to_view(&mut self, action: Action) {
        if let Some(reason) = self.view_move_refusal(action) {
            self.error = Some(reason.plain().into());
            return;
        }
        if !self.apply() {
            return;
        }
        let Some((eye, rotation, pivot)) = self.view.navigation.camera.and_then(view_pose) else {
            self.error = Some(Text::ViewMoveOpenScene.plain().into());
            return;
        };
        let scene = self.session.scene();
        // Topmost selected objects: a selected child moves with its parent.
        let roots: Vec<usize> = self
            .rows
            .iter()
            .map(|&(index, _)| index)
            .filter(|&index| {
                self.selection.contains(&scene.objects[index].id)
                    && !std::iter::successors(self.parents[index], |&parent| self.parents[parent])
                        .any(|ancestor| self.selection.contains(&scene.objects[ancestor].id))
            })
            .collect();
        let world = |index: usize| self.preview_world.get(index).copied();
        let parent_world = |index: usize| self.parents[index].map_or(Some(DMat4::IDENTITY), world);
        let mut edits = Vec::with_capacity(roots.len());
        if action == Action::AlignWithView {
            let Some(&index) = roots.first() else { return };
            let Some(parent) = parent_world(index) else {
                return;
            };
            let parent_rotation = self.parents[index].map_or(DQuat::IDENTITY, |parent| {
                scene.world_rotation(parent, &self.parents)
            });
            let mut object = scene.objects[index].clone();
            object.transform.translation = local_point(parent, eye).as_vec3().to_array();
            // Stored as X, Y and Z angles in radians applied Z, then Y, then X.
            let (z, y, x) = (parent_rotation.inverse() * rotation)
                .normalize()
                .to_euler(glam::EulerRot::ZYX);
            object.transform.rotation = [x as f32, y as f32, z as f32];
            edits.push(object);
        } else {
            let positions: Option<Vec<DVec3>> = roots
                .iter()
                .map(|&index| world(index).map(|world| world.w_axis.truncate()))
                .collect();
            let Some(positions) = positions.filter(|positions| !positions.is_empty()) else {
                return;
            };
            let center = positions.iter().sum::<DVec3>() / positions.len() as f64;
            let delta = pivot - center;
            for (&index, position) in roots.iter().zip(positions) {
                let Some(parent) = parent_world(index) else {
                    return;
                };
                let mut object = scene.objects[index].clone();
                object.transform.translation =
                    local_point(parent, position + delta).as_vec3().to_array();
                edits.push(object);
            }
        }
        if let Some(error) = edits
            .iter()
            .find_map(|object| object.transform.validate().err())
        {
            self.error = Some(error.to_string());
            return;
        }
        let revision = self.session.revision();
        self.record_keys(&mut edits);
        match self.session.put_objects(revision, edits) {
            Ok(_) => {
                let label = if action == Action::AlignWithView {
                    Text::AlignWithView
                } else {
                    Text::MoveToView
                };
                self.session.label_edit(revision, label.plain());
                self.finish_record(revision);
                self.error = None;
                self.refresh();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}

#[cfg(test)]
#[path = "scene_view_move_tests.rs"]
mod tests;
