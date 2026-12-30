//! How a Dropdown draws: its chosen option and arrow, and its open list.
use crate::egui;
use crate::game_ui::{check_mark, check_width, multiply_color, rgba, scroll_thumb_color};
use crate::game_ui_navigation::ListGeometry;
use egui::text::LayoutJob;
use egui::{pos2, vec2, Color32, FontFamily, FontId, Painter, Rect};
use rot_scene::game_ui::{ButtonEntry, UiDropdown, UiFrame};

/// Space at each side of an option's text, in reference units.
const PADDING: f32 = 8.0;

/// One line of text at the side of `area` the language starts on, centred
/// down it and cut at its other edge.
fn line(
    painter: &Painter,
    area: Rect,
    ui: &UiFrame,
    text: &str,
    (size, family): (f32, &FontFamily),
    color: Color32,
) {
    if text.is_empty() || color == Color32::TRANSPARENT {
        return;
    }
    let font = FontId::new(size, family.clone());
    let job = LayoutJob::simple(text.to_owned(), font, color, f32::INFINITY);
    let galley = crate::bidi_text::lay_out(painter.ctx(), job, ui.text_direction()).galley;
    let left = if ui.direction.right_to_left {
        area.right() - galley.size().x
    } else {
        area.left()
    };
    let top = area.center().y - galley.size().y * 0.5;
    painter
        .with_clip_rect(area.intersect(painter.clip_rect()))
        .galley(pos2(left, top), galley, color);
}

/// `area` inside `bounds`, or its reflection there for a right-to-left
/// language.
fn side(ui: &UiFrame, bounds: Rect, area: Rect) -> Rect {
    if !ui.direction.right_to_left {
        return area;
    }
    let flip = |x: f32| bounds.left() + bounds.right() - x;
    Rect::from_min_max(
        pos2(flip(area.right()), area.top()),
        pos2(flip(area.left()), area.bottom()),
    )
}

/// The chosen option at the left of the box and an arrow at its right, or
/// the other way round for a right-to-left language.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_caption(
    painter: &Painter,
    rect: Rect,
    scale: f32,
    ui: &UiFrame,
    button: &ButtonEntry,
    dropdown: &UiDropdown,
    family: &FontFamily,
    tint: [f32; 4],
) {
    let color = rgba(multiply_color(dropdown.text_color, tint));
    let arrow = (rect.height() * 0.3).min(rect.width() * 0.25);
    let padding = PADDING * scale;
    let options = ui.dropdown_options(button);
    if let Some(option) = ui
        .dropdown_value(button)
        .and_then(|value| options.get(value as usize))
    {
        let area = Rect::from_min_max(
            pos2(rect.left() + padding, rect.top()),
            pos2(rect.right() - padding * 2.0 - arrow, rect.bottom()),
        );
        line(
            painter,
            side(ui, rect, area),
            ui,
            ui.option_text(option),
            (dropdown.font_size * scale, family),
            color,
        );
    }
    if color != Color32::TRANSPARENT && arrow > 0.0 {
        let right = pos2(rect.right() - padding - arrow * 0.5, rect.center().y);
        let centre = side(ui, rect, Rect::from_center_size(right, vec2(0.0, 0.0))).center();
        painter.add(egui::Shape::convex_polygon(
            vec![
                centre + vec2(-arrow * 0.5, -arrow * 0.25),
                centre + vec2(arrow * 0.5, -arrow * 0.25),
                centre + vec2(0.0, arrow * 0.35),
            ],
            color,
            egui::Stroke::NONE,
        ));
    }
}

/// The open list under (or over) the box: its rows from `first`, the marked
/// one highlighted, a check mark on the chosen one and a bar when it scrolls.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_list(
    painter: &Painter,
    rect: Rect,
    screen: Rect,
    scale: f32,
    ui: &UiFrame,
    button: &ButtonEntry,
    dropdown: &UiDropdown,
    family: &FontFamily,
    tint: [f32; 4],
    (highlight, first): (usize, usize),
) {
    let options = ui.dropdown_options(button);
    if options.is_empty() || !rect.is_positive() {
        return;
    }
    let list = ListGeometry::new(rect, screen, options.len());
    let painter = painter.with_clip_rect(list.rect.intersect(painter.clip_rect()));
    painter.rect_filled(
        list.rect,
        0.0,
        rgba(multiply_color(dropdown.list_color, tint)),
    );
    let value = ui.dropdown_value(button).unwrap_or_default() as usize;
    let color = rgba(multiply_color(dropdown.text_color, tint));
    let padding = PADDING * scale;
    let end = (first + list.rows).min(options.len());
    for (index, option) in options.iter().enumerate().take(end).skip(first) {
        let row = list.row_rect(index, first);
        if index == highlight {
            painter.rect_filled(
                row,
                0.0,
                rgba(multiply_color(dropdown.highlight_color, tint)),
            );
        }
        // A square at the start holds the check mark of the chosen option.
        let mark = Rect::from_min_size(row.min, vec2(row.height(), row.height()))
            .shrink(row.height() * 0.2);
        let mark = side(ui, row, mark);
        if index == value {
            let [start, corner, end] = check_mark(mark);
            let stroke = egui::Stroke::new(check_width(mark), color);
            painter.line_segment([start, corner], stroke);
            painter.line_segment([corner, end], stroke);
        }
        let area = Rect::from_min_max(
            pos2(row.left() + row.height(), row.top()),
            pos2(row.right() - padding, row.bottom()),
        );
        line(
            &painter,
            side(ui, row, area),
            ui,
            ui.option_text(option),
            (dropdown.font_size * scale, family),
            color,
        );
    }
    if options.len() > list.rows {
        let thick = 4.0 * scale;
        let length = list.rect.height() * list.rows as f32 / options.len() as f32;
        let travel = list.rect.height() - length;
        let last = (options.len() - list.rows) as f32;
        let top = list.rect.top() + travel * first as f32 / last;
        let bar = Rect::from_min_size(
            pos2(list.rect.right() - thick - scale, top),
            vec2(thick, length),
        );
        painter.rect_filled(
            side(ui, list.rect, bar),
            thick * 0.5,
            scroll_thumb_color(false, false),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_ui::GameUiPainter;
    use crate::{GameUiNavigation, TextureMap};
    use rot_scene::game_ui::{
        UiButton, UiDrawPlan, UiDropdownOption, UiElement, UiImage, UiLayer, UiRect, UiRow,
        UiSession,
    };
    use std::sync::Arc;

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    /// A Dropdown at y 40..60 of a 200 by 200 view, and after it a red Image
    /// at y 70..110 that its open list (y 60..120) covers.
    fn frame() -> UiFrame {
        let image = |color: [f32; 4]| {
            vec![UiElement::Image {
                id: format!("{color:?}"),
                value: UiImage {
                    color,
                    ..UiImage::default()
                },
            }]
        };
        let rect = |y: [f32; 2]| {
            Some(UiRect {
                offset_min: [-60.0, y[0]],
                offset_max: [60.0, y[1]],
                ..UiRect::default()
            })
        };
        let dropdown = UiDropdown {
            options: ["Small", "Medium", "Large"]
                .map(|text| UiDropdownOption {
                    text: text.into(),
                    key: String::new(),
                })
                .to_vec(),
            list_color: BLUE,
            ..UiDropdown::default()
        };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "canvas".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        UiRow {
                            owner_index: 0,
                            rect_id: String::new(),
                            layout_controlled: false,
                            parent: None,
                            rect: rect([40.0, 60.0]),
                            elements: image([1.0; 4]),
                            button: Some(ButtonEntry {
                                id: "size-control".into(),
                                owner: "size".into(),
                                style: UiButton::default(),
                                slider: None,
                                input: None,
                                toggle: None,
                                dropdown: Some(dropdown),
                            }),
                            scroll: None,
                            clip: None,
                            mirrored: false,
                        },
                        UiRow {
                            owner_index: 1,
                            rect_id: String::new(),
                            layout_controlled: false,
                            parent: None,
                            rect: rect([-10.0, 30.0]),
                            elements: image(RED),
                            button: None,
                            scroll: None,
                            clip: None,
                            mirrored: false,
                        },
                    ],
                    mirror: false,
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
        }
    }

    /// Paint the frame, its list opened by a script request when `open`.
    fn paint(open: bool) -> Vec<egui::epaint::ClippedShape> {
        let frame = frame();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 200.0));
        let ctx = egui::Context::default();
        let mut navigation = GameUiNavigation::default();
        let mut painter = GameUiPainter::default();
        let session = UiSession {
            dropdown: open.then(|| (1, "size".into(), true)),
            ..UiSession::default()
        };
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    navigation.interact(
                        ui,
                        screen,
                        Some(&frame),
                        &session,
                        None,
                        true,
                        true,
                        false,
                    );
                    let layer = ui.ctx().layer_painter(egui::LayerId::background());
                    painter.paint_with_navigation(
                        &layer,
                        screen,
                        &frame,
                        &TextureMap::new(),
                        Some(&navigation),
                    );
                },
            );
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    fn filled(shapes: &[egui::epaint::ClippedShape], color: [f32; 4]) -> Vec<(usize, Rect, Rect)> {
        shapes
            .iter()
            .enumerate()
            .filter_map(|(index, clipped)| match &clipped.shape {
                egui::Shape::Rect(shape) if shape.fill == rgba(color) => {
                    Some((index, shape.rect, clipped.clip_rect))
                }
                _ => None,
            })
            .collect()
    }

    fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_open_list_draws_over_later_rows_and_only_the_view_clips_it() {
        // Closed: the box shows its choice and no list.
        let closed = paint(false);
        assert_eq!(texts(&closed), ["Small"]);
        assert!(filled(&closed, BLUE).is_empty());
        // Open: the list is drawn after the red Image it covers, as wide as
        // the box with three rows as tall as it, clipped by the view alone.
        let open = paint(true);
        let red = filled(&open, RED);
        let list = filled(&open, BLUE);
        assert_eq!(red.len(), 1);
        assert_eq!(list.len(), 1);
        let (red_index, red_rect, _) = red[0];
        let (list_index, list_rect, list_clip) = list[0];
        assert_eq!(
            red_rect,
            Rect::from_min_max(pos2(40.0, 70.0), pos2(160.0, 110.0))
        );
        assert_eq!(
            list_rect,
            Rect::from_min_max(pos2(40.0, 60.0), pos2(160.0, 120.0))
        );
        assert!(list_index > red_index, "{list_index} after {red_index}");
        assert_eq!(list_clip, list_rect, "clipped to itself within the view");
        // The chosen option shows in the box and the list shows every row,
        // the marked one highlighted.
        assert_eq!(texts(&open), ["Small", "Small", "Medium", "Large"]);
        let highlight = filled(&open, UiDropdown::default().highlight_color);
        assert_eq!(highlight.len(), 1);
        assert_eq!(
            highlight[0].1,
            Rect::from_min_max(pos2(40.0, 60.0), pos2(160.0, 80.0))
        );
        assert!(highlight[0].0 > red_index);
    }
}
