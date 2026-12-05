//! Where an asset dropped into the Scene view lands: on the first surface
//! under the pointer, else on the ground plane, else in front of the view at
//! the depth of its pivot. The object rests on the surface by its lowest
//! point along the surface normal and is not tilted.

use super::asset_panel::AssetDrag;
use super::ComponentWorkspace;
use eframe::egui;
use glam::{DMat4, DVec3, Mat4};
use rot_render::{component_preview::ComponentPreview, CameraMatrices};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The ground plane counts only this close to the camera (world units).
pub(super) const GROUND_DISTANCE: f64 = 1_000.0;
/// With nothing under the pointer and no view pivot, this far along the ray.
pub(super) const AIR_DISTANCE: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DropOn {
    /// A drawn surface; the hit point and its normal, facing the camera.
    Surface,
    /// The plane y = 0, normal up.
    Ground,
    /// Nothing to rest on: the point on the ray at the view pivot's depth.
    Air,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DropPoint {
    pub on: DropOn,
    pub position: DVec3,
    pub normal: DVec3,
}

/// The view a drop was released over.
#[derive(Clone, Copy)]
pub(super) struct ViewDrop {
    pub matrices: CameraMatrices,
    pub rect: egui::Rect,
    pub pointer: egui::Pos2,
    /// The point the Scene view orbits.
    pub pivot: Option<[f32; 3]>,
    /// Snap While Dragging is on, or Ctrl is held.
    pub snap: bool,
}

struct Ray {
    origin: DVec3,
    direction: DVec3,
    length: f64,
}

fn ray(matrices: CameraMatrices, rect: egui::Rect, pointer: egui::Pos2) -> Option<Ray> {
    if !rect.is_finite() || !rect.is_positive() || !rect.contains(pointer) {
        return None;
    }
    let x = f64::from((pointer.x - rect.left()) / rect.width() * 2.0 - 1.0);
    let y = f64::from(1.0 - (pointer.y - rect.top()) / rect.height() * 2.0);
    let (view, projection) = matrices;
    let view_projection =
        (Mat4::from_cols_array_2d(&projection) * Mat4::from_cols_array_2d(&view)).as_dmat4();
    if !view_projection.is_finite() || view_projection.determinant() == 0.0 {
        return None;
    }
    let inverse = view_projection.inverse();
    let near = inverse.project_point3(DVec3::new(x, y, 0.0));
    let far = inverse.project_point3(DVec3::new(x, y, 1.0));
    let length = (far - near).length();
    (near.is_finite() && far.is_finite() && length.is_finite() && length > 0.0).then(|| Ray {
        origin: near,
        direction: (far - near) / length,
        length,
    })
}

/// Where a drop at `pointer` lands, before the dropped object exists, so it
/// can never be its own surface. Hidden and pick-locked objects are not
/// surfaces, as for Snap Selection to Surface.
pub(super) fn drop_point(
    preview: &ComponentPreview,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    view: &ViewDrop,
) -> Option<DropPoint> {
    let ray = ray(view.matrices, view.rect, view.pointer)?;
    if let Some(hit) = preview.surface_at(meshes, view.matrices, view.rect, view.pointer, |_| false)
    {
        return Some(DropPoint {
            on: DropOn::Surface,
            position: DVec3::from_array(hit.surface.position),
            normal: DVec3::from_array(hit.surface.normal),
        });
    }
    if ray.direction.y.abs() > 1e-12 {
        let distance = -ray.origin.y / ray.direction.y;
        if distance >= 0.0 && distance <= GROUND_DISTANCE.min(ray.length) {
            let mut position = ray.origin + distance * ray.direction;
            position.y = 0.0;
            return Some(DropPoint {
                on: DropOn::Ground,
                position,
                normal: DVec3::Y,
            });
        }
    }
    // The plane through the pivot that faces the view, as new objects land
    // at the pivot. Pointing at the middle of the view lands on the pivot.
    let view_matrix = Mat4::from_cols_array_2d(&view.matrices.0).as_dmat4();
    let forward = -view_matrix.inverse().z_axis.truncate().normalize_or_zero();
    let distance = view
        .pivot
        .map(|pivot| DVec3::from_array(pivot.map(f64::from)))
        .and_then(|pivot| {
            let facing = forward.dot(ray.direction);
            (facing > 1e-9).then(|| forward.dot(pivot - ray.origin) / facing)
        })
        .filter(|distance| distance.is_finite() && *distance > 0.0)
        .unwrap_or(AIR_DISTANCE);
    Some(DropPoint {
        on: DropOn::Air,
        position: ray.origin + distance * ray.direction,
        normal: DVec3::Y,
    })
}

/// The world position for the dropped root whose geometry, placed with its
/// root at `pivot`, reaches `support` below the pivot along the drop normal.
pub(super) fn rest(point: DropPoint, support: f64, snap: Option<f64>) -> DVec3 {
    let mut position = match point.on {
        DropOn::Surface | DropOn::Ground => point.position - support * point.normal,
        DropOn::Air => point.position,
    };
    if let Some(step) = snap.filter(|step| step.is_finite() && *step > 0.0) {
        let round = |value: f64| (value / step).round() * step;
        position.x = round(position.x);
        position.z = round(position.z);
        // Resting height stays exact; only a drop in empty space snaps Y.
        if point.on == DropOn::Air {
            position.y = round(position.y);
        }
    }
    position
}

impl ComponentWorkspace {
    /// Place a dragged asset where the pointer is, in one Undo step with the
    /// same label as a placement at the origin.
    pub(super) fn place_asset_in_view(&mut self, drag: &AssetDrag, view: ViewDrop) {
        let point = self
            .preview
            .as_ref()
            .ok()
            .and_then(|preview| drop_point(preview, &self.meshes, &view));
        let (history, _) = self.session.history_position();
        let revision = self.session.revision();
        self.place_asset(drag, None);
        let (Some(point), Some(root)) = (point, self.selection.iter().next().cloned()) else {
            return;
        };
        if self.session.revision() != revision + 1 || self.selection.len() != 1 {
            return;
        }
        if let Err(error) = self.rest_placed(&root, point, &view) {
            self.error = Some(error.to_string());
        }
        if self.session.history_position().0 > history + 1 {
            self.session.join_history_since(history);
        }
        self.refresh();
    }

    fn rest_placed(
        &mut self,
        root: &str,
        point: DropPoint,
        view: &ViewDrop,
    ) -> Result<(), rot_scene::SceneError> {
        let scene = self.session.scene();
        let Some(index) = scene.objects.iter().position(|object| object.id == root) else {
            return Ok(());
        };
        let parent_world = self.parents[index]
            .and_then(|parent| self.preview_world.get(parent).copied())
            .unwrap_or(DMat4::IDENTITY);
        let pivot = self
            .preview_world
            .get(index)
            .map_or(DVec3::ZERO, |world| world.w_axis.truncate());
        let mut subtree = std::collections::HashSet::from([index]);
        for &(row, _) in &self.rows {
            if self.parents[row].is_some_and(|parent| subtree.contains(&parent)) {
                subtree.insert(row);
            }
        }
        let ids: std::collections::HashSet<&str> = subtree
            .iter()
            .map(|&row| scene.objects[row].id.as_str())
            .collect();
        let support = self.preview.as_ref().map_or(0.0, |preview| {
            let rows = preview
                .scene()
                .objects
                .iter()
                .enumerate()
                .filter(|(_, object)| ids.contains(object.id.as_str()))
                .map(|(row, _)| row);
            preview.surface_support(&self.meshes, view.matrices, rows, pivot, point.normal)
        });
        let snap = view
            .snap
            .then_some(f64::from(self.transform_tool.snap_distance));
        let world = rest(point, support, snap);
        let local = parent_world.inverse().transform_point3(world);
        let mut object = scene.objects[index].clone();
        object.transform.translation = local.as_vec3().to_array();
        object.transform.validate()?;
        let revision = self.session.revision();
        self.session.put_object(revision, object)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "scene_drop_tests.rs"]
mod tests;
