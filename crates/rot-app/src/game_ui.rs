//! Layout and paint of Canvas objects, below the legacy HUD.
use crate::{GameUiNavigation, TextureMap};
use eframe::egui;
use egui::{pos2, vec2, Align, Color32, FontId, Galley, Painter, Pos2, Rect, TextureHandle};
use rot_scene::game_ui::{UiAlignX, UiAlignY, UiElement, UiFillDirection, UiFrame, UiRect, UiText};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub struct GameUiPainter {
    rects: Vec<Rect>,
    tints: Vec<[f32; 4]>,
    plan: Option<Weak<rot_scene::game_ui::UiDrawPlan>>,
    textures: HashMap<String, (Weak<rot_assets::Texture>, TextureHandle)>,
}

impl GameUiPainter {
    pub fn clear(&mut self) {
        if self.plan.take().is_some() {
            self.textures.clear();
        }
    }

    pub fn paint(&mut self, painter: &Painter, screen: Rect, ui: &UiFrame, textures: &TextureMap) {
        self.paint_with_navigation(painter, screen, ui, textures, None);
    }

    pub fn paint_with_navigation(
        &mut self,
        painter: &Painter,
        screen: Rect,
        ui: &UiFrame,
        textures: &TextureMap,
        navigation: Option<&GameUiNavigation>,
    ) {
        self.retain_textures(ui, textures);
        let painter = painter.with_clip_rect(screen.intersect(painter.clip_rect()));
        let tint_buttons = ui.plan.has_buttons;
        for layer in &ui.plan.layers {
            let scale = screen.height() / layer.reference_height;
            if scale <= 0.0 {
                continue;
            }
            self.rects.clear();
            self.tints.clear();
            for row in &layer.rows {
                let parent = row.parent.map_or(screen, |index| self.rects[index]);
                let rect = row
                    .rect
                    .as_ref()
                    .map_or(parent, |rect| resolve_rect(parent, rect, scale));
                self.rects.push(rect);
                let tint = if tint_buttons {
                    let mut inherited = row.parent.map_or([1.0; 4], |index| self.tints[index]);
                    if let Some(button) = &row.button {
                        let color = navigation.map_or_else(
                            || {
                                if ui.interactable(button) {
                                    button.style.normal
                                } else {
                                    button.style.disabled
                                }
                            },
                            |navigation| navigation.tint(ui, button),
                        );
                        inherited = multiply_color(inherited, color);
                    }
                    self.tints.push(inherited);
                    inherited
                } else {
                    [1.0; 4]
                };
                if !rect.is_positive() || !painter.clip_rect().intersects(rect) {
                    continue;
                }
                for element in &row.elements {
                    match element {
                        UiElement::Text { id, value } => {
                            let changed = ui.overrides.get(id);
                            let text = changed
                                .and_then(|entry| entry.text.as_deref())
                                .unwrap_or(&value.text);
                            let color =
                                changed.and_then(|entry| entry.color).unwrap_or(value.color);
                            paint_text(
                                &painter,
                                rect,
                                scale,
                                value,
                                text,
                                rgba(multiply_color(color, tint)),
                            );
                        }
                        UiElement::Image { id, value } => {
                            let changed = ui.overrides.get(id);
                            let color = rgba(multiply_color(
                                changed.and_then(|entry| entry.color).unwrap_or(value.color),
                                tint,
                            ));
                            let fill = changed.and_then(|entry| entry.fill).unwrap_or(value.fill);
                            if fill <= 0.0 || color == Color32::TRANSPARENT {
                                continue;
                            }
                            let (visible, uv) = filled_rect(rect, fill, value.fill_direction);
                            if let Some(id) = value.texture.as_deref() {
                                if let Some(texture) = self.texture(&painter, textures, id) {
                                    painter.image(texture, visible, uv, color);
                                }
                            } else {
                                painter.rect_filled(visible, 0.0, color);
                            }
                        }
                    }
                }
                // A slider draws its fill and handle over its own track Image.
                if let Some((button, slider)) = row
                    .button
                    .as_ref()
                    .and_then(|button| Some((button, button.slider.as_ref()?)))
                {
                    let fraction = slider.fraction(ui.slider_value(button).unwrap_or(slider.value));
                    let (filled, _) = filled_rect(rect, fraction, slider.direction);
                    let fill = rgba(multiply_color(slider.fill_color, tint));
                    if fraction > 0.0 && fill != Color32::TRANSPARENT {
                        painter.rect_filled(filled, 0.0, fill);
                    }
                    painter.rect_filled(
                        slider_handle(rect, fraction, slider.direction, scale),
                        0.0,
                        rgba(multiply_color(slider.handle_color, tint)),
                    );
                }
            }
            // An input field draws its text, or its placeholder while empty,
            // over its own background Image, with a caret while it is typed in.
            for (row, rect) in layer.rows.iter().zip(&self.rects) {
                let Some((button, field)) = row
                    .button
                    .as_ref()
                    .and_then(|button| Some((button, button.input.as_ref()?)))
                else {
                    continue;
                };
                if !rect.is_positive() || !painter.clip_rect().intersects(*rect) {
                    continue;
                }
                let typing = ui.interactable(button)
                    && navigation.is_some_and(|navigation| navigation.typing_into(button));
                let text = navigation
                    .and_then(|navigation| navigation.input_text(&button.owner))
                    .or_else(|| ui.input_text(button))
                    .unwrap_or("");
                // The placeholder shows until something is typed, focused or not.
                let empty = text.is_empty();
                let (text, color) = if empty {
                    (field.placeholder.as_str(), field.placeholder_color)
                } else {
                    (text, field.text_color)
                };
                let inner = rect.shrink2(vec2(6.0 * scale, 0.0));
                let font = FontId::proportional(field.font_size * scale);
                let galley = painter.layout_no_wrap(text.to_owned(), font, rgba(color));
                let size = galley.size();
                // Room for the caret; a text too long for the box shows its end.
                let caret = 2.0 * scale;
                let left = if size.x + caret > inner.width() {
                    inner.right() - caret - size.x
                } else {
                    inner.left()
                };
                let clipped = painter.with_clip_rect(inner.intersect(painter.clip_rect()));
                clipped.galley(
                    egui::pos2(left, inner.center().y - size.y * 0.5),
                    galley,
                    rgba(color),
                );
                if typing {
                    let height = field.font_size * scale;
                    clipped.rect_filled(
                        Rect::from_min_size(
                            // Before the placeholder, after typed text.
                            egui::pos2(
                                if empty { left } else { left + size.x },
                                inner.center().y - height * 0.5,
                            ),
                            vec2(caret, height),
                        ),
                        0.0,
                        rgba(field.text_color),
                    );
                }
            }
            if let Some(navigation) = navigation {
                for (row, rect) in layer.rows.iter().zip(&self.rects) {
                    if rect.is_positive()
                        && row.button.as_ref().is_some_and(|button| {
                            ui.interactable(button) && navigation.focused(button)
                        })
                    {
                        painter.rect_stroke(
                            *rect,
                            2.0,
                            egui::Stroke::new(4.0, Color32::BLACK),
                            egui::StrokeKind::Outside,
                        );
                        painter.rect_stroke(
                            *rect,
                            2.0,
                            egui::Stroke::new(2.0, Color32::WHITE),
                            egui::StrokeKind::Outside,
                        );
                    }
                }
            }
        }
    }

    fn retain_textures(&mut self, ui: &UiFrame, textures: &TextureMap) {
        if self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.as_ptr() == Arc::as_ptr(&ui.plan))
        {
            self.textures.retain(|id, (weak, _)| {
                textures
                    .get(id)
                    .is_some_and(|texture| Arc::as_ptr(texture) == weak.as_ptr())
            });
            return;
        }
        let in_use: HashSet<_> = ui
            .plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .flat_map(|row| &row.elements)
            .filter_map(|element| match element {
                UiElement::Image { value, .. } => value.texture.as_deref(),
                UiElement::Text { .. } => None,
            })
            .collect();
        self.textures.retain(|id, _| in_use.contains(id.as_str()));
        self.plan = Some(Arc::downgrade(&ui.plan));
    }

    fn texture(
        &mut self,
        painter: &Painter,
        textures: &TextureMap,
        id: &str,
    ) -> Option<egui::TextureId> {
        let texture = textures.get(id)?;
        if texture.role != rot_assets::TextureRole::BaseColor {
            return None;
        }
        if let Some((old, handle)) = self.textures.get(id) {
            if old.as_ptr() == Arc::as_ptr(texture) {
                return Some(handle.id());
            }
        }
        let mip = texture.mips.first()?;
        let rgba = rot_assets::display_rgba8(texture.format, mip)?;
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [mip.width as usize, mip.height as usize],
            &rgba,
        );
        let handle = painter
            .ctx()
            .load_texture(id, image, egui::TextureOptions::LINEAR);
        let texture_id = handle.id();
        self.textures
            .insert(id.into(), (Arc::downgrade(texture), handle));
        Some(texture_id)
    }
}

pub fn game_ui_viewport(rect: Rect, dpi: f32, aspect: f32) -> Rect {
    rot_render::transform_camera_viewport(rect, dpi, aspect).map_or(rect, |(content, _)| content)
}

pub(crate) fn resolve_rect(parent: Rect, rect: &UiRect, scale: f32) -> Rect {
    let x = |anchor, offset| parent.left() + parent.width() * anchor + offset * scale;
    let y = |anchor, offset| parent.bottom() - parent.height() * anchor - offset * scale;
    Rect::from_min_max(
        pos2(
            x(rect.anchor_min[0], rect.offset_min[0]),
            y(rect.anchor_max[1], rect.offset_max[1]),
        ),
        pos2(
            x(rect.anchor_max[0], rect.offset_max[0]),
            y(rect.anchor_min[1], rect.offset_min[1]),
        ),
    )
}

fn filled_rect(rect: Rect, fill: f32, direction: UiFillDirection) -> (Rect, Rect) {
    let uv = match direction {
        UiFillDirection::Left => Rect::from_min_max(pos2(1.0 - fill, 0.0), pos2(1.0, 1.0)),
        UiFillDirection::Right => Rect::from_min_max(Pos2::ZERO, pos2(fill, 1.0)),
        UiFillDirection::Up => Rect::from_min_max(pos2(0.0, 1.0 - fill), pos2(1.0, 1.0)),
        UiFillDirection::Down => Rect::from_min_max(Pos2::ZERO, pos2(1.0, fill)),
    };
    let project = |p: Pos2| rect.min + p.to_vec2() * rect.size();
    (Rect::from_min_max(project(uv.min), project(uv.max)), uv)
}

/// The handle: 12 reference pixels along the slider, centered on the value
/// and kept inside the track.
pub(crate) fn slider_handle(
    rect: Rect,
    fraction: f32,
    direction: UiFillDirection,
    scale: f32,
) -> Rect {
    let horizontal = matches!(direction, UiFillDirection::Left | UiFillDirection::Right);
    let length = if horizontal {
        rect.width()
    } else {
        rect.height()
    };
    let size = (SLIDER_HANDLE * scale).min(length);
    let along = match direction {
        UiFillDirection::Right | UiFillDirection::Down => fraction,
        UiFillDirection::Left | UiFillDirection::Up => 1.0 - fraction,
    };
    let start = (along * length - size * 0.5).clamp(0.0, length - size);
    if horizontal {
        Rect::from_min_size(
            pos2(rect.left() + start, rect.top()),
            egui::vec2(size, rect.height()),
        )
    } else {
        Rect::from_min_size(
            pos2(rect.left(), rect.top() + start),
            egui::vec2(rect.width(), size),
        )
    }
}

const SLIDER_HANDLE: f32 = 12.0;

fn multiply_color(color: [f32; 4], tint: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|channel| color[channel] * tint[channel])
}

fn rgba(value: [f32; 4]) -> Color32 {
    let [r, g, b, a] = value.map(|v| (v * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn paint_text(
    painter: &Painter,
    rect: Rect,
    scale: f32,
    style: &UiText,
    text: &str,
    color: Color32,
) {
    if text.is_empty() || color == Color32::TRANSPARENT {
        return;
    }
    let align = match style.align_x {
        UiAlignX::Left => Align::Min,
        UiAlignX::Center => Align::Center,
        UiAlignX::Right => Align::Max,
    };
    let font = FontId::proportional(style.font_size * scale);
    let width = if style.wrap {
        rect.width()
    } else {
        f32::INFINITY
    };
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, Color32::PLACEHOLDER, width);
    job.halign = align;
    let galley: Arc<Galley> = painter.layout_job(job);
    let offset = |free, align| match align {
        Align::Min => 0.0,
        Align::Center => free * 0.5,
        Align::Max => free,
    };
    let y = match style.align_y {
        UiAlignY::Top => Align::Min,
        UiAlignY::Center => Align::Center,
        UiAlignY::Bottom => Align::Max,
    };
    let free = rect.size() - galley.size();
    let position =
        rect.min + vec2(offset(free.x, align), offset(free.y, y)) - galley.rect.min.to_vec2();
    painter
        .with_clip_rect(rect.intersect(painter.clip_rect()))
        .galley(position, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::game_ui::{UiDrawPlan, UiImage, UiLayer, UiRow};
    use std::hint::black_box;
    use std::time::Instant;

    fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
        Rect::from_min_max(Pos2::from(min), Pos2::from(max))
    }

    #[test]
    fn point_stretch_nested_and_resolution_scaling_are_consistent() {
        let top_right = UiRect::anchored([1.0, 1.0], [1.0, 1.0], [-220.0, -70.0], [-20.0, -20.0]);
        let stretch = UiRect::anchored([0.0, 0.0], [1.0, 1.0], [20.0, 30.0], [-35.0, -45.0]);
        let centered = UiRect::anchored([0.5, 0.5], [0.5, 0.5], [-30.0, -12.0], [30.0, 12.0]);
        for (width, height) in [
            (1280.0, 720.0),
            (960.0, 720.0),
            (2560.0, 1440.0),
            (1920.0, 1440.0),
        ] {
            let screen = rect([0.0, 0.0], [width, height]);
            let scale = height / 1080.0;
            let point = resolve_rect(screen, &top_right, scale);
            assert!((point.right() - (width - 20.0 * scale)).abs() < 0.001);
            assert!((point.top() - 20.0 * scale).abs() < 0.001);
            assert!((point.size() - vec2(200.0, 50.0) * scale).length() < 0.001);

            let bounds = resolve_rect(screen, &stretch, scale);
            assert_eq!(
                bounds,
                rect(
                    [20.0 * scale, 45.0 * scale],
                    [width - 35.0 * scale, height - 30.0 * scale]
                )
            );
            let child = resolve_rect(bounds, &top_right, scale);
            let grandchild = resolve_rect(child, &centered, scale);
            assert!((grandchild.center() - child.center()).length() < 0.001);
            assert!((grandchild.size() - vec2(60.0, 24.0) * scale).length() < 0.001);
            assert!((child.right() - (bounds.right() - 20.0 * scale)).abs() < 0.001);
        }
    }

    #[test]
    fn image_fill_crops_uvs_and_geometry_from_the_same_edge() {
        let area = rect([100.0, 100.0], [200.0, 160.0]);
        for (direction, expected, expected_uv) in [
            (
                UiFillDirection::Left,
                rect([175.0, 100.0], [200.0, 160.0]),
                rect([0.75, 0.0], [1.0, 1.0]),
            ),
            (
                UiFillDirection::Right,
                rect([100.0, 100.0], [125.0, 160.0]),
                rect([0.0, 0.0], [0.25, 1.0]),
            ),
            (
                UiFillDirection::Up,
                rect([100.0, 145.0], [200.0, 160.0]),
                rect([0.0, 0.75], [1.0, 1.0]),
            ),
            (
                UiFillDirection::Down,
                rect([100.0, 100.0], [200.0, 115.0]),
                rect([0.0, 0.0], [1.0, 0.25]),
            ),
        ] {
            assert_eq!(filled_rect(area, 0.25, direction), (expected, expected_uv));
        }
    }

    #[test]
    #[ignore = "release timing probe"]
    fn bench_500_canvas_layout_and_paint() {
        let display = rect([0.0, 0.0], [1920.0, 1080.0]);
        let rows = (0..500)
            .map(|i| {
                let x = ((i % 25) * 74) as f32;
                let y = -((i / 25) as f32) * 49.0;
                let id = format!("widget-{i}");
                let element = if i % 2 == 0 {
                    UiElement::Text {
                        id,
                        value: UiText {
                            text: format!("UI {i:03}"),
                            font_size: 15.0,
                            ..UiText::default()
                        },
                    }
                } else {
                    UiElement::Image {
                        id,
                        value: UiImage {
                            texture: (i % 4 == 1).then(|| "pixel".into()),
                            fill: 0.67,
                            ..UiImage::default()
                        },
                    }
                };
                UiRow {
                    parent: None,
                    rect: Some(UiRect::anchored(
                        [0.0, 1.0],
                        [0.0, 1.0],
                        [x, y - 44.0],
                        [x + 70.0, y],
                    )),
                    elements: vec![element],
                    button: None,
                }
            })
            .collect();
        let frame = UiFrame {
            plan: Arc::new(UiDrawPlan {
                has_buttons: false,
                layers: vec![UiLayer {
                    canvas: "benchmark".into(),
                    order: 0,
                    reference_height: 1080.0,
                    rows,
                }],
            }),
            overrides: Arc::default(),
        };
        let textures = TextureMap::from([(
            "pixel".into(),
            Arc::new(rot_assets::Texture {
                role: rot_assets::TextureRole::BaseColor,
                format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
                width: 1,
                height: 1,
                mips: vec![rot_assets::TextureMip {
                    width: 1,
                    height: 1,
                    bytes: vec![255; 4],
                }],
            }),
        )]);
        let ctx = egui::Context::default();
        let mut painter = GameUiPainter::default();
        let mut paint_samples = Vec::new();
        let mut all_samples = Vec::new();
        for i in 0..260 {
            let mut elapsed = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(display),
                    ..Default::default()
                },
                |ui| {
                    let painter_layer = ui.ctx().layer_painter(egui::LayerId::background());
                    let start = Instant::now();
                    painter.paint(&painter_layer, display, black_box(&frame), &textures);
                    elapsed = start.elapsed().as_secs_f64();
                },
            );
            assert_eq!(output.shapes.len(), 500);
            let start = Instant::now();
            black_box(ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point));
            let total = elapsed + start.elapsed().as_secs_f64();
            output.textures_delta.clear();
            if i >= 20 {
                paint_samples.push(elapsed * 1e3);
                all_samples.push(total * 1e3);
            }
        }
        paint_samples.sort_by(f64::total_cmp);
        all_samples.sort_by(f64::total_cmp);
        let p95 = paint_samples.len() * 95 / 100;
        println!("500 elements, layout+paint p50 {:.3} ms p95 {:.3} ms. With tessellation p50 {:.3} ms p95 {:.3} ms.",
            paint_samples[paint_samples.len()/2], paint_samples[p95], all_samples[all_samples.len()/2], all_samples[p95]);
        assert!(
            paint_samples[p95] < 0.5,
            "Canvas layout and paint exceeded 0.5 ms at p95"
        );
    }
}
