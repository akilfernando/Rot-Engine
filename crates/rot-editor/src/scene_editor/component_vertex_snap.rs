//! Tools → Snap Vertex to Vertex: an armed Scene view mode. The nearest
//! vertex of the selection under the pointer shows as a handle; dragging it
//! onto a vertex of another object moves the selection by target − source.
use super::{ComponentWorkspace, Delta, GizmoTransform, GizmoVector, PointerRelease};
use crate::strings::Text;
use eframe::egui;
use glam::{DMat4, DVec3, DVec4};
use rot_render::{component_preview::ComponentPreview, CameraMatrices, VertexCache};
use std::collections::HashSet;

/// How near the pointer, in points, a vertex must be to be offered.
pub(super) const RADIUS: f32 = 12.0;

type Sample = (egui::Pos2, egui::Rect, CameraMatrices);

#[derive(Default)]
pub(in crate::scene_editor) struct VertexState {
    pub(super) drag: Option<VertexDrag>,
    selection: Option<SelectionVertices>,
    hover: Option<(Sample, Option<DVec3>)>,
    cache: VertexCache,
}

/// The selection's displayed world vertices, kept until the scene, the
/// assets, the preview or the camera change.
struct SelectionVertices {
    key: SelectionKey,
    points: Vec<(usize, DVec3)>,
}

#[derive(Clone, Copy, PartialEq)]
struct SelectionKey {
    revision: u64,
    asset_revision: Option<u64>,
    preview: usize,
    matrices: CameraMatrices,
}

pub(in crate::scene_editor) struct VertexDrag {
    source: DVec3,
    /// Draw rows that move with the selection, sorted.
    moving: Vec<usize>,
    asset_revision: Option<u64>,
    sample: Option<Sample>,
    target: Option<DVec3>,
    offset: DVec3,
}

impl super::TransformTool {
    /// The armed mode owns a plain primary press while a handle shows, and
    /// every pointer event of its drag.
    pub(in crate::scene_editor) fn vertex_owns_press(&self) -> bool {
        self.vertex_armed
            && (self.vertex.drag.is_some()
                || self
                    .vertex
                    .hover
                    .is_some_and(|(_, source)| source.is_some()))
    }
}

fn screen(rect: egui::Rect, view_projection: DMat4, point: DVec3) -> Option<egui::Pos2> {
    let clip: DVec4 = view_projection * point.extend(1.0);
    if !clip.is_finite() || clip.w <= f64::EPSILON || clip.z < 0.0 || clip.z > clip.w {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(egui::pos2(
        rect.left() + (ndc.x as f32 + 1.0) * 0.5 * rect.width(),
        rect.top() + (1.0 - ndc.y as f32) * 0.5 * rect.height(),
    ))
}

fn view_projection((view, projection): CameraMatrices) -> DMat4 {
    let matrix = |m: [[f32; 4]; 4]| DMat4::from_cols_array_2d(&m.map(|c| c.map(f64::from)));
    matrix(projection) * matrix(view)
}

/// The direction the camera looks along, in world space.
fn view_forward((view, _): CameraMatrices) -> DVec3 {
    -DVec3::new(
        f64::from(view[0][2]),
        f64::from(view[1][2]),
        f64::from(view[2][2]),
    )
    .normalize_or_zero()
}

fn paint_handle(
    ui: &egui::Ui,
    rect: egui::Rect,
    matrices: CameraMatrices,
    point: DVec3,
    hot: bool,
) {
    let Some(at) = screen(rect, view_projection(matrices), point) else {
        return;
    };
    let color = if hot {
        ui.visuals().widgets.active.fg_stroke.color
    } else {
        ui.visuals().selection.stroke.color
    };
    ui.painter()
        .with_clip_rect(rect)
        .circle_filled(at, if hot { 5.0 } else { 3.5 }, color);
}

impl ComponentWorkspace {
    /// Draw rows of the selected objects and everything under them.
    fn selection_draw_rows(&self, preview: &ComponentPreview) -> Vec<usize> {
        let Some(target) = self.transform_tool.target.as_ref() else {
            return Vec::new();
        };
        let objects = &self.session.scene().objects;
        let mut moving = HashSet::new();
        let mut subtree = None;
        for &(index, depth) in &self.rows {
            if subtree.is_some_and(|start| depth <= start) {
                subtree = None;
            }
            if subtree.is_none() && target.roots.contains(&index) {
                subtree = Some(depth);
            }
            if subtree.is_some() {
                moving.insert(objects[index].id.as_str());
            }
        }
        preview
            .scene()
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| moving.contains(object.id.as_str()))
            .map(|(row, _)| row)
            .collect()
    }

    /// The selection's vertex nearest the pointer, re-queried only when the
    /// pointer, the camera or the scene changes.
    fn hovered_vertex(
        &mut self,
        rect: egui::Rect,
        matrices: CameraMatrices,
        cursor: egui::Pos2,
        asset_revision: Option<u64>,
    ) -> Option<DVec3> {
        let preview = self.preview.as_ref().ok()?;
        let key = SelectionKey {
            revision: self.session.revision(),
            asset_revision,
            preview: std::ptr::from_ref(preview.scene()) as usize,
            matrices,
        };
        if self
            .transform_tool
            .vertex
            .selection
            .as_ref()
            .is_none_or(|cached| cached.key != key)
        {
            let rows = self.selection_draw_rows(preview);
            let points = preview.snap_vertices(
                &self.meshes,
                matrices,
                rows.into_iter(),
                &mut self.transform_tool.vertex.cache,
            );
            self.transform_tool.vertex.selection = Some(SelectionVertices { key, points });
            self.transform_tool.vertex.hover = None;
        }
        let sample = (cursor, rect, matrices);
        let state = &mut self.transform_tool.vertex;
        match state.hover {
            Some((cached, source)) if cached == sample => source,
            _ => {
                let points = &state.selection.as_ref()?.points;
                let source =
                    ComponentPreview::nearest_screen_point(points, matrices, rect, cursor, RADIUS)
                        .map(|index| points[index].1);
                state.hover = Some((sample, source));
                source
            }
        }
    }

    /// Own the armed mode's handle and drag in the Scene view. Runs before
    /// the gizmo so a press on a handle never starts a gizmo drag.
    pub(in crate::scene_editor) fn draw_vertex_snap(
        &mut self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        blocked: bool,
    ) -> bool {
        if !self.transform_tool.vertex_armed {
            return false;
        }
        let (focused, focus_lost, cursor, pressed, down, released, plain, escape) =
            ui.input(|input| {
                let button = egui::PointerButton::Primary;
                (
                    input.focused,
                    input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(false))),
                    input.pointer.interact_pos().or(input.pointer.hover_pos()),
                    input.pointer.button_pressed(button),
                    input.pointer.button_down(button),
                    input.pointer.button_released(button),
                    super::surface_primary_is_plain(input),
                    input.key_pressed(egui::Key::Escape),
                )
            });
        let owned = self.transform_tool.vertex.drag.is_some();
        let cursor = cursor.filter(|point| {
            viewport.response.contains_pointer()
                && viewport.rect.intersect(ui.clip_rect()).contains(*point)
        });
        // An unfocused window can still show the handle; only losing focus
        // ends the mode, and a drag needs focus throughout.
        if blocked
            || focus_lost
            || escape
            || self.preview.is_err()
            || (owned && (!focused || cursor.is_none() || !plain || (!down && !released)))
        {
            self.transform_tool.cancel_surface();
            ui.ctx().request_repaint();
            return owned;
        }
        let asset_revision = self.assets.as_ref().map(rot_assets::AssetStore::revision);
        let matrices = (viewport.view, viewport.projection);
        let rect = viewport.rect;
        if !owned {
            let Some(cursor) = cursor else {
                self.transform_tool.vertex.hover = None;
                return false;
            };
            self.refresh_transform_target();
            let Some(source) = self.hovered_vertex(rect, matrices, cursor, asset_revision) else {
                return false;
            };
            paint_handle(ui, rect, matrices, source, true);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            if !(focused && plain && pressed && down) {
                return false;
            }
            let Some(gesture) = self.begin_transform(cursor) else {
                self.transform_tool.cancel_surface();
                self.error = Some(Text::ComponentMoveOutsideRange.plain().into());
                return true;
            };
            let mut moving: Vec<_> = gesture
                .roots
                .iter()
                .flat_map(|root| root.draw_rows.iter().map(|&(row, _)| row))
                .collect();
            moving.sort_unstable();
            self.transform_tool.gesture = Some(gesture);
            self.transform_tool.vertex.drag = Some(VertexDrag {
                source,
                moving,
                asset_revision,
                sample: None,
                target: None,
                offset: DVec3::ZERO,
            });
            ui.ctx().request_repaint();
            return true;
        }
        let cursor = cursor.expect("an owned drag has a pointer");
        let gesture = self
            .transform_tool
            .gesture
            .as_mut()
            .expect("vertex snap owns the transform");
        let state = &mut self.transform_tool.vertex;
        let drag = state.drag.as_mut().expect("active vertex drag");
        if gesture.revision != self.session.revision() || drag.asset_revision != asset_revision {
            self.transform_tool.cancel_surface();
            ui.ctx().request_repaint();
            return true;
        }
        let sample = (cursor, rect, matrices);
        if drag.sample != Some(sample) {
            drag.sample = Some(sample);
            let original = self.preview.as_ref().expect("validated vertex drag");
            let moving = &drag.moving;
            let hit = original.vertex_at(
                &self.meshes,
                matrices,
                rect,
                cursor,
                RADIUS,
                |row| moving.binary_search(&row).is_err(),
                &mut state.cache,
            );
            drag.target = hit.map(|hit| DVec3::from_array(hit.position));
            let mut offset = drag
                .target
                .map_or(DVec3::ZERO, |target| target - drag.source);
            if self.view.navigation.flat_view {
                // In 2D each object keeps its depth.
                let forward = view_forward(matrices);
                offset -= forward * forward.dot(offset);
            }
            drag.offset = offset;
            if !gesture.stage(Delta::Move(offset)) {
                self.transform_tool.cancel_surface();
                self.error = Some(Text::ComponentMoveOutsideRange.plain().into());
                ui.ctx().request_repaint();
                return true;
            }
            gesture.proxy = GizmoTransform {
                translation: GizmoVector::from_array(
                    (super::position(gesture.start) + offset).to_array(),
                )
                .into(),
                ..gesture.start
            };
            ui.ctx().request_repaint();
        }
        paint_handle(ui, rect, matrices, drag.source + drag.offset, false);
        if let Some(target) = drag.target {
            paint_handle(ui, rect, matrices, target, true);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if released {
            let commit = drag.target.is_some();
            let gesture = self
                .transform_tool
                .gesture
                .take()
                .expect("active vertex transform");
            self.transform_tool.vertex.drag = None;
            self.transform_tool.vertex.hover = None;
            self.transform_tool.pointer_release =
                PointerRelease::InFrame(ui.ctx().cumulative_frame_nr());
            if commit {
                // A release on a target moves the selection and disarms; a
                // release elsewhere changes nothing and stays armed.
                self.transform_tool.cancel_surface();
                self.commit_transform(gesture);
            }
            ui.ctx().request_repaint();
        }
        true
    }
}

#[cfg(test)]
#[path = "component_vertex_snap_tests.rs"]
mod tests;
