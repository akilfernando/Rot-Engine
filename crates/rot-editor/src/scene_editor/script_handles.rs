//! Script handles: grips an editor script's `gizmos.draw` adds with
//! `draw.handle_position`, `handle_slider` and `handle_radius`. The creator
//! drags one in the Scene view; the grip and its value follow the pointer,
//! and on release the file's `gizmos.on_handle(editor, object, id, value)`
//! runs as a command at the start of the next frame: one Undo step named
//! after the script.
//!
//! Hit testing projects each grip with the collider tool's `Projector`; the
//! nearest grip within 9 points of the pointer wins, then the nearer one.
//! A grip under the pointer wins over the collider tool, the transform
//! gizmo and object picking (`component_workspace.rs` asks this tool first).
//! Escape, losing window focus, Play, a blocked view, a changed scene or a
//! pass that no longer draws the handle cancels a drag with no change.
use super::{super::viewport_transform::PointerRelease, ComponentWorkspace, Projector};
use crate::strings::Text;
use eframe::egui;
use glam::DVec3;
use rot_behavior::{EditorGizmoHandle, EditorHandleKind, EditorHandleValue};
use rot_render::ViewportInteraction;

/// Pixels from a grip's centre that still pick it.
const PICK_RADIUS: f32 = 9.0;
/// Pointer travel, in points, under which a press is not a drag.
const DEAD_ZONE: f32 = 3.0;

#[derive(Default)]
pub(in crate::scene_editor) struct Tool {
    gesture: Option<Gesture>,
    release: PointerRelease,
}

impl Tool {
    pub(in crate::scene_editor) fn active(&self) -> bool {
        self.gesture.is_some()
    }

    pub(in crate::scene_editor) fn cancel(&mut self) {
        if self.gesture.take().is_some() {
            self.release = PointerRelease::Pending;
        }
    }
}

struct Gesture {
    file: String,
    handle: EditorGizmoHandle,
    revision: u64,
    camera: Projector,
    press: egui::Pos2,
    /// Where the press met the handle's line or plane.
    start: Start,
    value: EditorHandleValue,
}

#[derive(Clone, Copy)]
enum Start {
    /// The distance along the slider's axis, or the radius's.
    Along(f64),
    /// The point in the plane facing the camera, and that plane's normal.
    Plane(DVec3, DVec3),
}

/// Where a handle's grip is drawn for `value`.
fn grip(kind: &EditorHandleKind, value: &EditorHandleValue, right: DVec3) -> DVec3 {
    match (kind, value) {
        (_, EditorHandleValue::Point(point)) => DVec3::from_array(*point),
        (EditorHandleKind::Slider { origin, axis, .. }, EditorHandleValue::Number(value)) => {
            DVec3::from_array(*origin) + DVec3::from_array(*axis) * *value
        }
        (EditorHandleKind::Radius { center, .. }, EditorHandleValue::Number(radius)) => {
            DVec3::from_array(*center) + right * *radius
        }
        (EditorHandleKind::Position { point }, _) => DVec3::from_array(*point),
    }
}

fn initial(kind: &EditorHandleKind) -> EditorHandleValue {
    match kind {
        EditorHandleKind::Position { point } => EditorHandleValue::Point(*point),
        EditorHandleKind::Slider { value, .. } => EditorHandleValue::Number(*value),
        EditorHandleKind::Radius { radius, .. } => EditorHandleValue::Number(*radius),
    }
}

/// The camera's right, up and forward directions in world space.
fn camera_axes(viewport: &ViewportInteraction) -> [DVec3; 3] {
    let row = |index: usize| {
        DVec3::from_array(
            [
                viewport.view[0][index],
                viewport.view[1][index],
                viewport.view[2][index],
            ]
            .map(f64::from),
        )
        .normalize_or_zero()
    };
    [row(0), row(1), -row(2)]
}

/// The value text a label shows: a number with up to three decimals.
fn shown(value: &EditorHandleValue) -> String {
    let number = |value: f64| {
        let text = format!("{value:.3}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" {
            "0".to_owned()
        } else {
            text.to_owned()
        }
    };
    match value {
        EditorHandleValue::Number(value) => number(*value),
        EditorHandleValue::Point(point) => point.map(number).join(", "),
    }
}

impl ComponentWorkspace {
    /// The Scene view's pointer tools, in priority order: a script handle
    /// under the pointer wins over the collider tool, vertex snap and the
    /// transform gizmo, which are told they are blocked. Returns whether a
    /// tool owns the pointer (so picking and box selection do nothing),
    /// and whether a collider grip or a script handle is under it.
    pub(in crate::scene_editor) fn scene_pointer_tools(
        &mut self,
        ui: &egui::Ui,
        interaction: &ViewportInteraction,
        edit_blocked: bool,
        gizmos_shown: bool,
        editing: bool,
        frame: Option<&crate::behavior_worker::Frame>,
    ) -> (bool, bool, bool) {
        let (handling, handle_hovered) = if frame.is_none() {
            self.draw_script_handles(ui, interaction, edit_blocked, gizmos_shown)
        } else {
            (false, false)
        };
        // An Area Light's grips come next, as handles do.
        let (sizing, size_hovered) = if frame.is_none() && editing {
            let blocked = edit_blocked
                || handling
                || handle_hovered
                || self.surface_edit_pending()
                || self.ai_transition_pending();
            self.draw_area_light_tool(ui, interaction, blocked)
        } else {
            (false, false)
        };
        let handling = handling || sizing;
        let handle_hovered = handle_hovered || size_hovered;
        let handle_owns = handling || handle_hovered;
        let (colliding, collider_hovered) = if frame.is_none() {
            self.draw_collider_tool(ui, interaction, edit_blocked || handle_owns)
        } else {
            (false, false)
        };
        let snap_blocked =
            edit_blocked || self.surface_edit_pending() || self.ai_transition_pending();
        let moving = handling
            || colliding
            || (editing && self.draw_vertex_snap(ui, interaction, snap_blocked || handle_owns))
            || self.draw_transform_tool(ui, interaction, edit_blocked || handle_owns, frame);
        let moving = moving || (editing && self.draw_surface_snap(ui, interaction, snap_blocked));
        (moving, collider_hovered, handle_hovered)
    }

    /// Hit test, drag and paint the handles the last gizmo pass drew.
    /// `shown` is whether the gizmos are painted this frame. Returns
    /// whether this tool owns the pointer (a drag, or the frames around
    /// its release) and whether a grip is under the pointer.
    pub(in crate::scene_editor) fn draw_script_handles(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
        shown: bool,
    ) -> (bool, bool) {
        let frame = ui.ctx().cumulative_frame_nr();
        let (cursor, lost_focus, pressed, down, released, escape) = ui.input(|input| {
            (
                input.pointer.interact_pos(),
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false))),
                input.pointer.button_pressed(egui::PointerButton::Primary),
                input.pointer.button_down(egui::PointerButton::Primary),
                input.pointer.button_released(egui::PointerButton::Primary),
                input.key_pressed(egui::Key::Escape),
            )
        });
        let suppressed = self
            .script_handles
            .release
            .suppress(frame, down, pressed, released);
        let owned = self.script_handles.active();
        // Another tool's drag keeps the pointer; handles wait for it.
        let other = self.transform_tool.active() || self.collider_tool.active();
        let current = self.script_handles.gesture.as_ref().and_then(|gesture| {
            self.script_gizmo_handles()
                .iter()
                .find(|(file, handle)| *file == gesture.file && *handle == gesture.handle)
        });
        if owned
            && (escape
                || lost_focus
                || blocked
                || !shown
                || current.is_none()
                || self
                    .script_handles
                    .gesture
                    .as_ref()
                    .is_some_and(|gesture| gesture.revision != self.session.revision()))
        {
            self.script_handles.cancel();
            ui.ctx().request_repaint();
            return (true, false);
        }
        if !shown || self.script_gizmo_handles().is_empty() {
            return (owned || suppressed, false);
        }
        let camera = Projector::new(viewport);
        let [right, up, forward] = camera_axes(viewport);
        let hover = cursor
            .filter(|point| {
                !owned
                    && !other
                    && !blocked
                    && !suppressed
                    && viewport.rect.contains(*point)
                    && viewport.response.contains_pointer()
            })
            .and_then(|point| {
                self.script_gizmo_handles()
                    .iter()
                    .enumerate()
                    .filter_map(|(index, (_, handle))| {
                        let at = grip(&handle.kind, &initial(&handle.kind), right);
                        let (pixel, depth) = camera.screen(at)?;
                        let distance = pixel.distance(point);
                        (distance <= PICK_RADIUS).then_some((index, distance, depth))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
                    .map(|(index, ..)| index)
            });
        if pressed && !owned {
            if let Some((index, point)) = hover.zip(cursor) {
                let (file, handle) = self.script_gizmo_handles()[index].clone();
                let start = match &handle.kind {
                    EditorHandleKind::Slider { origin, axis, .. } => camera
                        .axis_at(point, DVec3::from_array(*origin), DVec3::from_array(*axis))
                        .map(Start::Along),
                    EditorHandleKind::Radius { center, .. } => camera
                        .axis_at(point, DVec3::from_array(*center), right)
                        .map(Start::Along),
                    EditorHandleKind::Position { point: at } => {
                        let origin = DVec3::from_array(*at);
                        camera
                            .plane_at(point, origin, forward)
                            .map(|hit| Start::Plane(hit, forward))
                    }
                };
                if let Some(start) = start {
                    self.script_handles.gesture = Some(Gesture {
                        value: initial(&handle.kind),
                        file,
                        handle,
                        revision: self.session.revision(),
                        camera,
                        press: point,
                        start,
                    });
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Some(gesture) = &mut self.script_handles.gesture {
            if let Some(point) = cursor {
                let original = initial(&gesture.handle.kind);
                let moved = if point.distance(gesture.press) <= DEAD_ZONE {
                    Some(original)
                } else {
                    match (&gesture.handle.kind, gesture.start) {
                        (
                            EditorHandleKind::Slider {
                                origin,
                                axis,
                                value,
                            },
                            Start::Along(start),
                        ) => gesture
                            .camera
                            .axis_at(point, DVec3::from_array(*origin), DVec3::from_array(*axis))
                            .map(|at| EditorHandleValue::Number(value + at - start)),
                        (EditorHandleKind::Radius { center, radius }, Start::Along(start)) => {
                            gesture
                                .camera
                                .axis_at(point, DVec3::from_array(*center), right)
                                .map(|at| EditorHandleValue::Number((radius + at - start).max(0.0)))
                        }
                        (EditorHandleKind::Position { point: at }, Start::Plane(start, normal)) => {
                            let origin = DVec3::from_array(*at);
                            gesture.camera.plane_at(point, origin, normal).map(|hit| {
                                EditorHandleValue::Point((origin + hit - start).to_array())
                            })
                        }
                        _ => None,
                    }
                };
                // Off the handle's line or plane, the value stays where it was.
                if let Some(value) = moved.filter(|value| match value {
                    EditorHandleValue::Number(number) => number.abs() <= 1_000_000.0,
                    EditorHandleValue::Point(point) => {
                        point.iter().all(|axis| axis.abs() <= 1_000_000.0)
                    }
                }) {
                    gesture.value = value;
                }
            }
        }
        self.paint_script_handles(ui, camera, [right, up], hover);
        if !down {
            if let Some(gesture) = self.script_handles.gesture.take() {
                self.script_handles.release = PointerRelease::InFrame(frame);
                if gesture.value != initial(&gesture.handle.kind) {
                    self.queue_editor_handle(
                        gesture.file,
                        gesture.handle.object,
                        gesture.handle.id,
                        gesture.value,
                        ui.ctx(),
                    );
                }
                ui.ctx().request_repaint();
                return (true, hover.is_some());
            }
        }
        if self.script_handles.active() {
            ui.ctx().request_repaint();
        }
        (
            owned || suppressed || self.script_handles.active(),
            hover.is_some(),
        )
    }

    fn paint_script_handles(
        &self,
        ui: &egui::Ui,
        camera: Projector,
        [right, up]: [DVec3; 2],
        hover: Option<usize>,
    ) {
        let painter = ui.painter().with_clip_rect(camera.rect);
        let color = ui.visuals().selection.stroke.color;
        let highlight = ui.visuals().widgets.active.fg_stroke.color;
        let under = egui::Stroke::new(3.5, egui::Color32::from_black_alpha(200));
        let gesture = self.script_handles.gesture.as_ref();
        for (index, (file, handle)) in self.script_gizmo_handles().iter().enumerate() {
            let dragged =
                gesture.filter(|gesture| gesture.file == *file && gesture.handle == *handle);
            let value =
                dragged.map_or_else(|| initial(&handle.kind), |gesture| gesture.value.clone());
            let hot = dragged.is_some() || hover == Some(index);
            let tint = if hot { highlight } else { color };
            let at = grip(&handle.kind, &value, right);
            let line = |from: DVec3, to: DVec3| {
                if let (Some((from, _)), Some((to, _))) = (camera.screen(from), camera.screen(to)) {
                    painter.line_segment([from, to], under);
                    painter.line_segment([from, to], egui::Stroke::new(1.5, tint));
                }
            };
            match &handle.kind {
                EditorHandleKind::Slider { origin, .. } => line(DVec3::from_array(*origin), at),
                EditorHandleKind::Radius { center, .. } => {
                    // A circle facing the camera through the grip.
                    let center = DVec3::from_array(*center);
                    let radius = (at - center).length();
                    const SEGMENTS: usize = 48;
                    let point = |index: usize| {
                        let (sin, cos) =
                            (std::f64::consts::TAU * index as f64 / SEGMENTS as f64).sin_cos();
                        center + radius * (cos * right + sin * up)
                    };
                    for index in 0..SEGMENTS {
                        line(point(index), point(index + 1));
                    }
                }
                EditorHandleKind::Position { .. } => {}
            }
            let Some((pixel, _)) = camera.screen(at) else {
                continue;
            };
            let size = if hot { 5.5 } else { 4.0 };
            match &handle.kind {
                EditorHandleKind::Position { .. } => {
                    painter.circle(pixel, size + 0.5, tint, under);
                }
                _ => {
                    let rect = egui::Rect::from_center_size(pixel, egui::Vec2::splat(size * 2.0));
                    painter.rect(rect, 1.0, tint, under, egui::StrokeKind::Outside);
                }
            }
            if hot {
                ui.ctx().set_cursor_icon(if dragged.is_some() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
                let label = Text::ScriptHandleValue
                    .plain()
                    .replace("{id}", &handle.id)
                    .replace("{value}", &shown(&value));
                let font = egui::FontId::proportional(12.0);
                let anchor = pixel + egui::vec2(9.0, -9.0);
                painter.text(
                    anchor + egui::vec2(1.0, 1.0),
                    egui::Align2::LEFT_BOTTOM,
                    &label,
                    font.clone(),
                    egui::Color32::BLACK,
                );
                painter.text(anchor, egui::Align2::LEFT_BOTTOM, label, font, highlight);
            }
        }
    }
}

#[cfg(test)]
#[path = "script_handles_tests.rs"]
mod tests;
