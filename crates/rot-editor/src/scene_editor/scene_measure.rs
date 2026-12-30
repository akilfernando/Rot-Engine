//! Tools → Measure (P5B-259): click two points in the Scene view and read
//! the distance between them, with its X, Y and Z parts. A point is the
//! surface under the pointer; with Snap Vertex to Vertex (Shift+V) pressed
//! while measuring, the nearest displayed vertex instead. In Play the
//! surface is the running pose the Scene view shows.
//!
//! With nothing under the pointer, an orthographic view takes the point on
//! the view's plane through the camera target; a perspective view takes no
//! point, because that plane's depth is arbitrary there.
//!
//! The tool only reads: a click never selects, starts a box selection or
//! drags a handle, and nothing in the scene changes. Orbit, pan and zoom
//! keep working. A third click starts again; Escape or another tool leaves
//! it and forgets the measurement. Inactive, it costs one check per frame.
use super::{outlines::projected_segment, ComponentWorkspace, Projector};
use crate::strings::Text;
use eframe::egui;
use glam::DVec3;
use rot_render::{CameraMatrices, VertexCache, ViewportInteraction};

/// How near the pointer, in points, a vertex must be to snap to it.
const VERTEX_RADIUS: f32 = 12.0;

type Sample = (egui::Pos2, egui::Rect, CameraMatrices, bool);

#[derive(Default)]
pub(in crate::scene_editor) struct MeasureTool {
    active: bool,
    /// Points snap to vertices rather than surfaces.
    vertex: bool,
    points: Vec<DVec3>,
    /// The point under the pointer, for the last pointer, view and mode.
    hover: Option<(Sample, Option<DVec3>)>,
    cache: VertexCache,
}

impl MeasureTool {
    pub(in crate::scene_editor) fn active(&self) -> bool {
        self.active
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn vertex(&self) -> bool {
        self.vertex
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn points(&self) -> &[DVec3] {
        &self.points
    }

    pub(in crate::scene_editor) fn enter(&mut self) {
        self.exit();
        self.active = true;
    }

    /// Leave the tool and forget the measurement.
    pub(in crate::scene_editor) fn exit(&mut self) {
        self.active = false;
        self.vertex = false;
        self.points.clear();
        self.hover = None;
    }

    pub(in crate::scene_editor) fn toggle_vertex(&mut self) {
        self.vertex = !self.vertex;
        self.hover = None;
    }

    /// A first point, a second, then a third click starts again.
    pub(in crate::scene_editor) fn click(&mut self, point: DVec3) {
        if self.points.len() == 2 {
            self.points.clear();
        }
        self.points.push(point);
    }
}

/// A length with decimals that suit its size.
fn decimals(length: f64) -> usize {
    match length.abs() {
        length if length >= 100.0 => 1,
        length if length >= 1.0 => 2,
        _ => 3,
    }
}

/// The distance from `a` to `b`, and its X, Y and Z parts, in world units.
pub(in crate::scene_editor) fn measurement(a: DVec3, b: DVec3) -> (String, String) {
    let delta = b - a;
    let length = delta.length();
    let places = decimals(length);
    let part = |value: f64| {
        // No "-0.00" for a part that rounds to nothing.
        let value = if format!("{:.*}", places, value.abs())
            .trim_matches(['0', '.'])
            .is_empty()
        {
            0.0
        } else {
            value
        };
        format!("{value:.places$}")
    };
    (
        format!("{length:.places$}"),
        format!(
            "X {}   Y {}   Z {}",
            part(delta.x),
            part(delta.y),
            part(delta.z)
        ),
    )
}

/// The direction the view looks along, in world space.
fn view_forward(view: [[f32; 4]; 4]) -> DVec3 {
    -DVec3::new(
        f64::from(view[0][2]),
        f64::from(view[1][2]),
        f64::from(view[2][2]),
    )
    .normalize_or_zero()
}

impl ComponentWorkspace {
    /// The point a click at `cursor` measures to, or None.
    fn measure_point(
        &mut self,
        viewport: &ViewportInteraction,
        cursor: egui::Pos2,
        frame: Option<&crate::behavior_worker::Frame>,
    ) -> Option<DVec3> {
        let matrices = (viewport.view, viewport.projection);
        let rect = viewport.rect;
        let running = frame.and_then(|frame| frame.draw_frame.as_ref());
        let mut cache = std::mem::take(&mut self.measure.cache);
        let preview = self
            .current_animation_preview()
            .map(|preview| &preview.projection)
            .or(self.preview.as_ref().ok());
        let hit = match (running, preview) {
            (Some(draw), _) => rot_render::component_preview::surface_at_in_frame(
                draw,
                &self.meshes,
                matrices,
                rect,
                cursor,
            )
            .map(|hit| hit.surface.position),
            (None, Some(preview)) if self.measure.vertex => preview
                .vertex_at(
                    &self.meshes,
                    matrices,
                    rect,
                    cursor,
                    VERTEX_RADIUS,
                    |_| true,
                    &mut cache,
                )
                .map(|hit| hit.position),
            (None, Some(preview)) => preview
                .surface_at(&self.meshes, matrices, rect, cursor, |_| false)
                .map(|hit| hit.surface.position),
            (None, None) => None,
        };
        self.measure.cache = cache;
        if let Some(point) = hit.map(DVec3::from_array) {
            return Some(point);
        }
        let camera = self.view.navigation.camera?;
        if !camera.orthographic {
            return None;
        }
        let target = DVec3::from_array(camera.target.map(f64::from));
        Projector::new(viewport).plane_at(cursor, target, view_forward(viewport.view))
    }

    /// Draw the measured points in a Scene view the pointer is not in.
    pub(in crate::scene_editor) fn show_measure(&self, ui: &egui::Ui, view: &ViewportInteraction) {
        if self.measure.active {
            paint(ui, view, &self.measure.points, None);
        }
    }

    /// Run the Measure tool for one Scene view frame: pick, click and draw.
    /// Returns whether it owns the view's clicks.
    pub(in crate::scene_editor) fn draw_measure(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
        frame: Option<&crate::behavior_worker::Frame>,
    ) -> bool {
        if !self.measure.active {
            return false;
        }
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.measure.exit();
            ui.ctx().request_repaint();
            return false;
        }
        let (cursor, plain) = ui.input(|input| {
            (
                input.pointer.hover_pos(),
                super::super::viewport_transform::surface_primary_is_plain(input),
            )
        });
        let cursor = cursor.filter(|point| {
            !blocked
                && viewport.response.contains_pointer()
                && viewport.rect.intersect(ui.clip_rect()).contains(*point)
        });
        let hover = cursor.and_then(|cursor| {
            let sample = (
                cursor,
                viewport.rect,
                (viewport.view, viewport.projection),
                self.measure.vertex,
            );
            match self.measure.hover {
                // A running game moves its surfaces every frame.
                Some((cached, point)) if cached == sample && frame.is_none() => point,
                _ => {
                    let point = self.measure_point(viewport, cursor, frame);
                    self.measure.hover = Some((sample, point));
                    point
                }
            }
        });
        if viewport.response.clicked() && plain {
            if let Some(point) = hover {
                self.measure.click(point);
            }
        }
        paint(ui, viewport, &self.measure.points, hover);
        true
    }
}

fn paint(ui: &egui::Ui, viewport: &ViewportInteraction, points: &[DVec3], hover: Option<DVec3>) {
    let projector = Projector::new(viewport);
    let painter = ui.painter().with_clip_rect(viewport.rect);
    let accent = ui.visuals().selection.stroke.color;
    let under = egui::Stroke::new(4.0, egui::Color32::from_black_alpha(200));
    let line = egui::Stroke::new(2.0, accent);
    let dot = |at: DVec3, radius: f32| {
        if let Some((pixel, _)) = projector.screen(at) {
            painter.circle_filled(pixel, radius + 1.5, egui::Color32::from_black_alpha(200));
            painter.circle_filled(pixel, radius, accent);
        }
    };
    let pair = match points {
        [a, b] => Some((*a, *b)),
        [a] => hover.map(|hover| (*a, hover)),
        _ => None,
    };
    if let Some((a, b)) = pair {
        if let Some(segment) = projected_segment(projector, a, b) {
            painter.line_segment(segment, under);
            painter.line_segment(segment, line);
            let (distance, parts) = measurement(a, b);
            label(
                &painter,
                egui::pos2(
                    (segment[0].x + segment[1].x) * 0.5,
                    (segment[0].y + segment[1].y) * 0.5,
                ),
                &format!("{} {distance}", Text::MeasureDistance.plain()),
                &parts,
            );
        }
    }
    for &point in points {
        dot(point, 4.0);
    }
    if let Some(hover) = hover.filter(|_| points.len() < 2) {
        dot(hover, 3.0);
    }
}

/// White text on a dark plate, so it reads over light and dark ground.
fn label(painter: &egui::Painter, at: egui::Pos2, title: &str, parts: &str) {
    let fonts = |text: &str, size: f32| {
        painter.layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(size),
            egui::Color32::WHITE,
        )
    };
    let title = fonts(title, 13.0);
    let parts = fonts(parts, 11.0);
    let width = title.size().x.max(parts.size().x);
    let height = title.size().y + parts.size().y;
    let rect = egui::Rect::from_center_size(
        at - egui::vec2(0.0, height * 0.5 + 10.0),
        egui::vec2(width, height) + egui::vec2(12.0, 8.0),
    );
    painter.rect_filled(rect, 4.0, egui::Color32::from_black_alpha(215));
    let left = rect.left() + 6.0;
    let top = rect.top() + 4.0;
    let title_height = title.size().y;
    painter.galley(egui::pos2(left, top), title, egui::Color32::WHITE);
    painter.galley(
        egui::pos2(left, top + title_height),
        parts,
        egui::Color32::from_gray(225),
    );
}

#[cfg(test)]
#[path = "scene_measure_tests.rs"]
mod tests;
