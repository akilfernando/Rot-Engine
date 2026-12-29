//! An Area Light in the Scene view and the Inspector: its outline, the grips
//! that size it, and its fields.
//!
//! A selected light shows a grip in the middle of each side, or four around
//! a disc. A drag moves both sides, so the light stays where it is, and the
//! release is one Undo step. Escape, losing window focus, a blocked view or
//! a changed scene cancels a drag with no change. A grip under the pointer
//! wins over the transform gizmo and object picking.
use super::{super::viewport_transform::PointerRelease, ComponentWorkspace, Projector};
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use glam::{DQuat, DVec3};
use rot_render::ViewportInteraction;
use rot_scene::{component_scene::Component, AreaShape, LightKind};
use rot_scene::{AREA_RADIUS, AREA_SIZE};

/// Pixels from a grip's centre that still pick it.
const PICK_RADIUS: f32 = 9.0;
/// Pointer travel, in points, under which a press is not a drag.
const DEAD_ZONE: f32 = 3.0;
const SEGMENTS: usize = 48;
/// The grips: along right, then up, each both ways.
const GRIPS: [(bool, f64); 4] = [(true, 1.0), (true, -1.0), (false, 1.0), (false, -1.0)];

#[derive(Default)]
pub(in crate::scene_editor) struct Tool {
    gesture: Option<Gesture>,
    release: PointerRelease,
}

struct Gesture {
    component: String,
    revision: u64,
    camera: Projector,
    press: egui::Pos2,
    grip: usize,
    /// Along the grip's axis from the light's middle.
    start: f64,
    original: AreaShape,
    shape: AreaShape,
}

/// The selected light in world space.
struct Target {
    row: usize,
    component: String,
    center: DVec3,
    rotation: DQuat,
    shape: AreaShape,
}

impl Target {
    fn axis(&self, grip: usize) -> DVec3 {
        let (along_right, sign) = GRIPS[grip];
        self.rotation * if along_right { DVec3::X } else { DVec3::Y } * sign
    }

    fn grip(&self, grip: usize, shape: &AreaShape) -> DVec3 {
        let half = shape.half_size().map(f64::from);
        self.center + self.axis(grip) * half[usize::from(!GRIPS[grip].0)]
    }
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

    /// The shape a drag has given this light so far.
    pub(in crate::scene_editor) fn dragged(&self, component: &str) -> Option<&AreaShape> {
        self.gesture
            .as_ref()
            .filter(|gesture| gesture.component == component)
            .map(|gesture| &gesture.shape)
    }
}

/// `original` with the side under a grip moved out by `by`, to centimetres.
fn resized(original: &AreaShape, along_right: bool, by: f64) -> AreaShape {
    let size = |old: f32, by: f64, (low, high): (f32, f32)| {
        let new = ((f64::from(old) + by) * 100.0).round() / 100.0;
        (new as f32).clamp(low, high)
    };
    let mut shape = *original;
    match &mut shape {
        AreaShape::Rectangle { width, .. } if along_right => {
            *width = size(*width, by * 2.0, AREA_SIZE);
        }
        AreaShape::Rectangle { height, .. } => *height = size(*height, by * 2.0, AREA_SIZE),
        AreaShape::Disc { radius } => *radius = size(*radius, by, AREA_RADIUS),
    }
    shape
}

impl ComponentWorkspace {
    fn area_light_target(&self) -> Option<Target> {
        let row = self.selected_index?;
        let scene = self.session.scene();
        let (component, shape) = scene
            .objects
            .get(row)?
            .components
            .iter()
            .find_map(|entry| match &entry.kind {
                Component::Light {
                    kind: LightKind::Area { shape, .. },
                    ..
                } if entry.enabled => Some((entry.id.clone(), *shape)),
                _ => None,
            })?;
        if self.view_flags.get(row).is_some_and(|flags| flags.hidden) {
            return None;
        }
        Some(Target {
            row,
            component,
            center: self.preview_world.get(row)?.w_axis.truncate(),
            rotation: scene.world_rotation(row, &self.parents).normalize(),
            shape,
        })
    }

    /// Hit test, drag and paint the selected Area Light's grips. Returns
    /// whether this tool owns the pointer and whether a grip is under it.
    pub(in crate::scene_editor) fn draw_area_light_tool(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
    ) -> (bool, bool) {
        let owned = self.area_light_tool.active();
        let target = self.area_light_target();
        if target.is_none() && !owned && self.area_light_tool.release == PointerRelease::Idle {
            return (false, false);
        }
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
            .area_light_tool
            .release
            .suppress(frame, down, pressed, released);
        let revision = self.session.revision();
        let stale = self
            .area_light_tool
            .gesture
            .as_ref()
            .is_some_and(|gesture| {
                gesture.revision != revision
                    || target
                        .as_ref()
                        .is_none_or(|target| target.component != gesture.component)
            });
        if owned && (escape || lost_focus || blocked || stale) {
            self.area_light_tool.cancel();
            ui.ctx().request_repaint();
            return (true, false);
        }
        let Some(target) = target else {
            return (owned || suppressed, false);
        };
        // Another tool's drag keeps the pointer.
        let other = self.transform_tool.active()
            || self.collider_tool.active()
            || self.script_handles.active();
        let camera = Projector::new(viewport);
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
                (0..GRIPS.len())
                    .filter_map(|grip| {
                        let (pixel, depth) = camera.screen(target.grip(grip, &target.shape))?;
                        let distance = pixel.distance(point);
                        (distance <= PICK_RADIUS).then_some((grip, distance, depth))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
                    .map(|(grip, ..)| grip)
            });
        if let Some((grip, point)) = hover.zip(cursor).filter(|_| pressed) {
            if let Some(start) = camera.axis_at(point, target.center, target.axis(grip)) {
                self.area_light_tool.gesture = Some(Gesture {
                    component: target.component.clone(),
                    revision,
                    camera,
                    press: point,
                    grip,
                    start,
                    original: target.shape,
                    shape: target.shape,
                });
            }
        }
        if let Some((gesture, point)) = self.area_light_tool.gesture.as_mut().zip(cursor) {
            if point.distance(gesture.press) <= DEAD_ZONE {
                gesture.shape = gesture.original;
            } else if let Some(at) =
                gesture
                    .camera
                    .axis_at(point, target.center, target.axis(gesture.grip))
            {
                gesture.shape =
                    resized(&gesture.original, GRIPS[gesture.grip].0, at - gesture.start);
            }
        }
        self.paint_area_grips(ui, camera, &target, hover);
        if !down {
            if let Some(gesture) = self.area_light_tool.gesture.take() {
                self.area_light_tool.release = PointerRelease::InFrame(frame);
                if gesture.shape != gesture.original {
                    self.commit_area_shape(target.row, &gesture);
                }
                ui.ctx().request_repaint();
                return (true, hover.is_some());
            }
        }
        if self.area_light_tool.active() {
            ui.ctx().request_repaint();
        }
        (
            owned || suppressed || self.area_light_tool.active(),
            hover.is_some(),
        )
    }

    fn commit_area_shape(&mut self, row: usize, gesture: &Gesture) {
        let mut object = self.session.scene().objects[row].clone();
        for component in &mut object.components {
            if component.id == gesture.component {
                if let Component::Light {
                    kind: LightKind::Area { shape, .. },
                    ..
                } = &mut component.kind
                {
                    *shape = gesture.shape;
                }
            }
        }
        match self.session.put_object(gesture.revision, object) {
            Ok(next) => {
                self.error = None;
                if next != gesture.revision {
                    self.refresh();
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn paint_area_grips(
        &self,
        ui: &egui::Ui,
        camera: Projector,
        target: &Target,
        hover: Option<usize>,
    ) {
        let painter = ui.painter().with_clip_rect(camera.rect);
        let color = ui.visuals().selection.stroke.color;
        let highlight = ui.visuals().widgets.active.fg_stroke.color;
        let under = egui::Stroke::new(2.0, egui::Color32::from_black_alpha(200));
        let gesture = self.area_light_tool.gesture.as_ref();
        let shape = gesture.map_or(&target.shape, |gesture| &gesture.shape);
        for (grip, (along_width, _)) in GRIPS.iter().enumerate() {
            let Some((pixel, _)) = camera.screen(target.grip(grip, shape)) else {
                continue;
            };
            let dragged = gesture.is_some_and(|gesture| gesture.grip == grip);
            let hot = dragged || hover == Some(grip);
            let size = if hot { 5.5 } else { 4.0 };
            let rect = egui::Rect::from_center_size(pixel, egui::Vec2::splat(size * 2.0));
            let tint = if hot { highlight } else { color };
            painter.rect(rect, 1.0, tint, under, egui::StrokeKind::Outside);
            if hot {
                ui.ctx().set_cursor_icon(if dragged {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
                let (label, value) = match shape {
                    AreaShape::Rectangle { width, .. } if *along_width => (Text::UiWidth, *width),
                    AreaShape::Rectangle { height, .. } => (Text::UiHeight, *height),
                    AreaShape::Disc { radius } => (Text::ComponentRadius, *radius),
                };
                let text = format!("{}: {value}", label.plain());
                let font = egui::FontId::proportional(12.0);
                let at = pixel + egui::vec2(9.0, -9.0);
                let align = egui::Align2::LEFT_BOTTOM;
                let shadow = at + egui::Vec2::splat(1.0);
                painter.text(shadow, align, &text, font.clone(), egui::Color32::BLACK);
                painter.text(at, align, text, font, highlight);
            }
        }
    }
}

/// The light's outline and an arrow the way it shines, both ways when it
/// lights from both sides.
pub(in crate::scene_editor) fn guide(
    ui: &egui::Ui,
    viewport: &ViewportInteraction,
    light: &rot_scene::Light,
    dragged: Option<&AreaShape>,
) {
    let LightKind::Area {
        shape,
        range,
        two_sided,
        ..
    } = &light.kind
    else {
        return;
    };
    let shape = dragged.unwrap_or(shape);
    let matrix = crate::scene_editor::lighting_viewport::view_projection(viewport);
    let painter = ui.painter().with_clip_rect(viewport.rect);
    let color = ui.visuals().selection.stroke.color;
    let stroke = egui::Stroke::new(1.5, color);
    let center = DVec3::from_array(light.transform.translation.map(f64::from));
    let [x, y, z] = light.transform.rotation.map(f64::from);
    let rotation = DQuat::from_euler(glam::EulerRot::ZYX, z, y, x).normalize();
    let line = |from: DVec3, to: DVec3| {
        let points = crate::scene_editor::lighting_viewport::segment(
            viewport.rect,
            matrix,
            (center + rotation * from).to_array().into(),
            (center + rotation * to).to_array().into(),
        );
        if let Some(points) = points {
            painter.line_segment(points, stroke);
        }
    };
    let [half_width, half_height] = shape.half_size().map(f64::from);
    let points: Vec<_> = match shape {
        AreaShape::Rectangle { .. } => [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)]
            .map(|(x, y)| DVec3::new(x * half_width, y * half_height, 0.0))
            .to_vec(),
        AreaShape::Disc { .. } => (0..SEGMENTS)
            .map(|index| {
                let (sin, cos) = (std::f64::consts::TAU * index as f64 / SEGMENTS as f64).sin_cos();
                DVec3::new(cos * half_width, sin * half_width, 0.0)
            })
            .collect(),
    };
    for (index, point) in points.iter().enumerate() {
        line(*point, points[(index + 1) % points.len()]);
    }
    for forward in [-DVec3::Z, DVec3::Z] {
        if forward == DVec3::Z && !two_sided {
            continue;
        }
        let tip = forward * f64::from(*range).min(half_width.max(half_height).max(0.5));
        let head = tip.length() * 0.2;
        line(DVec3::ZERO, tip);
        for side in [DVec3::X, -DVec3::X, DVec3::Y, -DVec3::Y] {
            line(tip, tip - forward * head + side * head * 0.5);
        }
    }
}

/// The Inspector's rows for the shape and the sides it lights from.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    shape: &mut AreaShape,
    two_sided: &mut bool,
) -> bool {
    let before = (*shape, *two_sided);
    ui_kit::property_row_with_label(ui, Text::ComponentColliderShape.plain(), |ui, label| {
        let round = matches!(shape, AreaShape::Disc { .. });
        let name = |round| {
            if round {
                Text::AreaDisc
            } else {
                Text::AreaRectangle
            }
            .plain()
        };
        let mut picked = round;
        egui::ComboBox::from_id_salt("area_light_shape")
            .width(ui.available_width())
            .truncate()
            .selected_text(name(round))
            .show_ui(ui, |ui| {
                for choice in [false, true] {
                    ui.selectable_value(&mut picked, choice, name(choice));
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::AreaShapeTip.plain());
        if picked != round {
            *shape = if picked {
                shape.as_disc()
            } else {
                shape.as_rectangle()
            };
        }
    });
    if before.0 != *shape {
        component_field::note(ui, Text::ComponentColliderShape);
    }
    let size = |ui: &mut egui::Ui, value: &mut f32, label: Text, (low, high): (f32, f32)| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, field| {
            component_field::number(ui, value, label, 0.01, low..=high)
                .labelled_by(field)
                .on_hover_text(Text::AreaSizeTip.plain());
        });
    };
    match shape {
        AreaShape::Rectangle { width, height } => {
            size(ui, width, Text::UiWidth, AREA_SIZE);
            size(ui, height, Text::UiHeight, AREA_SIZE);
        }
        AreaShape::Disc { radius } => size(ui, radius, Text::ComponentRadius, AREA_RADIUS),
    }
    if ui_kit::checkbox_row(ui, two_sided, Text::AreaTwoSided.plain())
        .on_hover_text(Text::AreaTwoSidedTip.plain())
        .changed()
    {
        component_field::note(ui, Text::AreaTwoSided);
    }
    before != (*shape, *two_sided)
}

#[cfg(test)]
#[path = "component_area_light_tests.rs"]
mod tests;
