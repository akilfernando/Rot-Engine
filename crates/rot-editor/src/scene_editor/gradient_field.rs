//! A gradient in the Inspector: a strip in the property row shows it, and
//! clicking it opens an editor under the row, as Unity's gradient field opens
//! its Gradient Editor. The editor draws the bar with its alpha stops above
//! and its colour stops below. Stops drag (one edit on release; Escape
//! cancels), are added by a double-click or a button, and the chosen one has
//! Location and Color or Alpha. The arrow keys choose a stop and Delete
//! removes it.
//!
//! The caller stores the gradient when it differs after drawing, so a drag of
//! a stop or in the colour picker keeps its draft in egui memory and writes
//! it only on release.

use eframe::egui;
use rot_scene::{AlphaStop, ColorStop, Gradient, GRADIENT_STOPS};

use crate::scene_editor::component_field;
use crate::{editor_theme, strings::Text, ui_kit};
use ui_kit::tokens::{CONTROL_HEIGHT, SPACE_XS};

/// Height of the row of stops above the bar, and of the one below it.
const LANE: f32 = 16.0;
/// Room at the bar's ends, so the stops there are drawn whole.
const INSET: f32 = 8.0;
/// How near the pointer must be to a stop to grab it.
const HIT: f32 = 8.0;
/// Dragged and added stops land on thousandths, and stay this far apart.
const STEP: f32 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Alpha,
    Color,
}

/// One stop: its lane and its place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stop {
    lane: Lane,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// A stop in the bar; it moves once the pointer leaves where it pressed.
    Stop { origin: egui::Pos2, moved: bool },
    /// The colour picker of the chosen stop.
    Picker,
}

/// An edit that is written when the pointer is released.
#[derive(Clone)]
struct Draft {
    stop: Stop,
    hold: Hold,
    baseline: Gradient,
    value: Gradient,
    cancelled: bool,
}

fn round(time: f32) -> f32 {
    ((f64::from(time) * 1000.0).round() / 1000.0) as f32
}

fn times(gradient: &Gradient, lane: Lane) -> Vec<f32> {
    match lane {
        Lane::Alpha => gradient.alphas.iter().map(|stop| stop.time).collect(),
        Lane::Color => gradient.colors.iter().map(|stop| stop.time).collect(),
    }
}

fn time_mut(gradient: &mut Gradient, stop: Stop) -> &mut f32 {
    match stop.lane {
        Lane::Alpha => &mut gradient.alphas[stop.index].time,
        Lane::Color => &mut gradient.colors[stop.index].time,
    }
}

/// The times a stop may take: between its neighbours, within 0 to 1. None
/// when they leave no room.
fn time_range(gradient: &Gradient, stop: Stop) -> Option<(f32, f32)> {
    let times = times(gradient, stop.lane);
    let low = stop
        .index
        .checked_sub(1)
        .map_or(0.0, |before| times[before] + STEP);
    let high = times.get(stop.index + 1).map_or(1.0, |next| next - STEP);
    (low <= high).then_some((low, high))
}

/// Adds a stop at a time with the value the gradient has there, unless the
/// lane is full or a stop is already there.
fn add_stop(gradient: &mut Gradient, lane: Lane, time: f32) -> Option<Stop> {
    let time = round(time);
    let times = times(gradient, lane);
    if times.len() >= *GRADIENT_STOPS.end()
        || !(0.0..=1.0).contains(&time)
        || times.iter().any(|other| (other - time).abs() < STEP * 0.5)
    {
        return None;
    }
    let index = times.partition_point(|other| *other < time);
    let [r, g, b, alpha] = gradient.evaluate(time);
    match lane {
        Lane::Alpha => gradient.alphas.insert(index, AlphaStop { time, alpha }),
        Lane::Color => gradient.colors.insert(
            index,
            ColorStop {
                time,
                color: [r, g, b],
            },
        ),
    }
    Some(Stop { lane, index })
}

/// The middle of the widest stretch without a stop, where a button adds one.
fn widest_gap(gradient: &Gradient, lane: Lane) -> f32 {
    let mut edges = vec![0.0];
    edges.extend(times(gradient, lane));
    edges.push(1.0);
    edges
        .windows(2)
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .map_or(0.5, |gap| f32::midpoint(gap[0], gap[1]))
}

fn can_remove(gradient: &Gradient, lane: Lane) -> bool {
    times(gradient, lane).len() > *GRADIENT_STOPS.start()
}

fn remove_stop(gradient: &mut Gradient, stop: &mut Stop) {
    if !can_remove(gradient, stop.lane) {
        return;
    }
    match stop.lane {
        Lane::Alpha => drop(gradient.alphas.remove(stop.index)),
        Lane::Color => drop(gradient.colors.remove(stop.index)),
    }
    *stop = kept(gradient, *stop);
}

/// `stop`, or the last one of its lane when there are fewer now.
fn kept(gradient: &Gradient, stop: Stop) -> Stop {
    let count = times(gradient, stop.lane).len();
    Stop {
        index: stop.index.min(count.saturating_sub(1)),
        ..stop
    }
}

/// The bar between the two lanes.
fn bar(rect: egui::Rect) -> egui::Rect {
    rect.shrink2(egui::vec2(INSET, LANE))
}

fn stop_at(rect: egui::Rect, lane: Lane, time: f32) -> egui::Pos2 {
    let y = match lane {
        Lane::Alpha => rect.top() + LANE * 0.5,
        Lane::Color => rect.bottom() - LANE * 0.5,
    };
    egui::pos2(egui::lerp(bar(rect).x_range(), time), y)
}

fn time_at(rect: egui::Rect, x: f32) -> f32 {
    let bar = bar(rect);
    ((x - bar.left()) / bar.width().max(1.0)).clamp(0.0, 1.0)
}

fn stop_near(gradient: &Gradient, rect: egui::Rect, pos: egui::Pos2) -> Option<Stop> {
    [Lane::Alpha, Lane::Color]
        .into_iter()
        .flat_map(|lane| {
            times(gradient, lane)
                .into_iter()
                .enumerate()
                .map(move |(index, time)| (Stop { lane, index }, time))
        })
        .map(|(stop, time)| (stop, stop_at(rect, stop.lane, time).distance(pos)))
        .filter(|(_, distance)| *distance <= HIT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(stop, _)| stop)
}

/// The property row and, when open, the editor under it. `tip` says what the
/// gradient colours.
pub(in crate::scene_editor) fn gradient_field(
    ui: &mut egui::Ui,
    name: &str,
    gradient: &mut Gradient,
    tip: Text,
) {
    let id = ui.make_persistent_id(("gradient", name));
    let open_id = id.with("open");
    let draft_id = id.with("draft");
    let mut open = ui
        .data(|data| data.get_temp::<bool>(open_id))
        .unwrap_or(false);
    // A draft of a gradient that has changed since is dropped.
    let mut draft = ui
        .data(|data| data.get_temp::<Draft>(draft_id))
        .filter(|draft| draft.baseline == *gradient);
    ui_kit::property_row_with_label(ui, name, |ui, label| {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), CONTROL_HEIGHT),
            egui::Sense::hover(),
        );
        let strip = ui.interact(rect, id.with("strip"), egui::Sense::click());
        strip.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), Text::Gradient.plain())
        });
        let strip = strip.labelled_by(label).on_hover_text(tip.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::Gradient, strip.id);
        let shown = draft.as_ref().map_or(&*gradient, |draft| &draft.value);
        paint_strip(ui, rect, shown, open || strip.hovered());
        editor_theme::paint_focus_ring(ui, &strip);
        if strip.clicked() {
            open = !open;
            strip.request_focus();
        } else if open && draft.is_none() {
            // Escape on the row or the bar closes the editor; egui may drop
            // focus on Escape before this runs, so last frame's focus counts.
            let owned = [strip.id, id.with("stops")].into_iter().any(|owner| {
                ui.memory(|memory| memory.has_focus(owner) || memory.had_focus_last_frame(owner))
            });
            if owned
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                open = false;
                strip.request_focus();
            }
        }
    });
    if open {
        ui.indent(id.with("editor"), |ui| {
            editor(ui, id, gradient, &mut draft);
        });
    } else {
        draft = None;
    }
    ui.data_mut(|data| {
        data.insert_temp(open_id, open);
        match draft {
            Some(draft) => {
                data.insert_temp(draft_id, draft);
            }
            None => data.remove::<Draft>(draft_id),
        }
    });
}

fn editor(ui: &mut egui::Ui, id: egui::Id, gradient: &mut Gradient, draft: &mut Option<Draft>) {
    let selected_id = id.with("selected");
    let mut selected = ui
        .data(|data| data.get_temp::<Stop>(selected_id))
        .unwrap_or(Stop {
            lane: Lane::Color,
            index: 0,
        });
    selected = kept(gradient, selected);

    // Escape cancels a drag before anything else sees it.
    if let Some(held) = draft.as_mut().filter(|held| !held.cancelled) {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            held.cancelled = true;
            held.value = held.baseline.clone();
        }
    }
    let pressed = stops(ui, id, gradient, draft, &mut selected);
    buttons(ui, gradient, draft, &mut selected);
    values(ui, gradient, draft, selected);
    // A press on a stop is taken last: what was being typed for the stop
    // chosen before is written first, and to that stop.
    if let Some((stop, origin)) = pressed {
        selected = stop;
        *draft = Some(Draft {
            stop,
            hold: Hold::Stop {
                origin,
                moved: false,
            },
            baseline: gradient.clone(),
            value: gradient.clone(),
            cancelled: false,
        });
    }

    // The release writes the draft once.
    if !ui.input(|input| input.pointer.primary_down()) {
        if let Some(held) = draft.take() {
            if !held.cancelled {
                *gradient = held.value;
            }
        }
    }
    ui.data_mut(|data| data.insert_temp(selected_id, selected));
}

/// The bar with its stops: drag, add by double-click, and the keys. Returns
/// the stop pressed in this frame and where.
fn stops(
    ui: &mut egui::Ui,
    id: egui::Id,
    gradient: &mut Gradient,
    draft: &mut Option<Draft>,
    selected: &mut Stop,
) -> Option<(Stop, egui::Pos2)> {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), CONTROL_HEIGHT + LANE * 2.0),
        egui::Sense::hover(),
    );
    let area = ui.interact(rect, id.with("stops"), egui::Sense::click_and_drag());
    area.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Canvas,
            ui.is_enabled(),
            Text::GradientStops.plain(),
        )
    });
    let area = area.on_hover_text(Text::GradientStopsTip.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::GradientStops, area.id);

    let (pressed, pos) =
        ui.input(|input| (input.pointer.primary_pressed(), input.pointer.latest_pos()));
    let mut taken = None;
    // Only a press on the bar itself: a popup over it keeps its own.
    if ui.is_enabled() && pressed && draft.is_none() && area.is_pointer_button_down_on() {
        area.request_focus();
        taken = pos.and_then(|pos| Some((stop_near(gradient, rect, pos)?, pos)));
    }
    if let Some(held) = draft.as_mut().filter(|held| !held.cancelled) {
        if let (Hold::Stop { origin, moved }, Some(pos)) = (&mut held.hold, pos) {
            if *moved || pos.distance(*origin) > 1.0 {
                *moved = true;
                if let Some((low, high)) = time_range(&held.baseline, held.stop) {
                    *time_mut(&mut held.value, held.stop) =
                        round(time_at(rect, pos.x)).clamp(low, high);
                }
            }
        }
    }
    if ui.is_enabled() && area.double_clicked() {
        if let Some(pos) = area.interact_pointer_pos() {
            if stop_near(gradient, rect, pos).is_none() {
                let lane = if pos.y < rect.center().y {
                    Lane::Alpha
                } else {
                    Lane::Color
                };
                if let Some(stop) = add_stop(gradient, lane, time_at(rect, pos.x)) {
                    *selected = stop;
                }
            }
        }
    }
    if ui.is_enabled() && area.has_focus() {
        // The arrows choose a stop here instead of moving the focus.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                area.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        let pressed = |key| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
        if draft.is_none() {
            if pressed(egui::Key::ArrowLeft) {
                selected.index = selected.index.saturating_sub(1);
            }
            if pressed(egui::Key::ArrowRight) {
                selected.index += 1;
            }
            if pressed(egui::Key::ArrowUp) {
                selected.lane = Lane::Alpha;
            }
            if pressed(egui::Key::ArrowDown) {
                selected.lane = Lane::Color;
            }
            *selected = kept(gradient, *selected);
        }
        // Delete never reaches the scene from here, even with nothing to do.
        if pressed(egui::Key::Delete) && draft.is_none() {
            remove_stop(gradient, selected);
        }
    }
    let shown = draft.as_ref().map_or(&*gradient, |held| &held.value);
    paint_stops(ui, rect, shown, *selected);
    editor_theme::paint_focus_ring(ui, &area);
    taken
}

fn buttons(ui: &mut egui::Ui, gradient: &mut Gradient, draft: &Option<Draft>, selected: &mut Stop) {
    let idle = draft.is_none();
    ui.horizontal_wrapped(|ui| {
        for (lane, label, tip) in [
            (
                Lane::Color,
                Text::GradientAddColor,
                Text::GradientAddColorTip,
            ),
            (
                Lane::Alpha,
                Text::GradientAddAlpha,
                Text::GradientAddAlphaTip,
            ),
        ] {
            let room = times(gradient, lane).len() < *GRADIENT_STOPS.end();
            let add = ui
                .add_enabled(room, egui::Button::new(label.plain()))
                .on_hover_text(tip.plain())
                .on_disabled_hover_text(Text::GradientMostStops.plain());
            editor_theme::paint_focus_ring(ui, &add);
            #[cfg(test)]
            component_field::remember_test_field(ui, label, add.id);
            if add.clicked() && idle {
                let time = widest_gap(gradient, lane);
                if let Some(stop) = add_stop(gradient, lane, time) {
                    *selected = stop;
                }
            }
        }
        let delete = ui
            .add_enabled(
                can_remove(gradient, selected.lane),
                egui::Button::new(Text::GradientDeleteStop.plain()),
            )
            .on_hover_text(Text::GradientDeleteStopTip.plain())
            .on_disabled_hover_text(Text::GradientFewestStops.plain());
        editor_theme::paint_focus_ring(ui, &delete);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::GradientDeleteStop, delete.id);
        if delete.clicked() && idle {
            remove_stop(gradient, selected);
        }
    });
}

/// Location, and Color or Alpha, of the chosen stop.
fn values(ui: &mut egui::Ui, gradient: &mut Gradient, draft: &mut Option<Draft>, selected: Stop) {
    // While a stop is dragged the fields show the draft and change nothing.
    let mut shown = draft
        .as_ref()
        .map_or_else(|| gradient.clone(), |held| held.value.clone());
    let time = *time_mut(&mut shown, selected);
    let (low, high) = time_range(&shown, selected).unwrap_or((time, time));
    ui_kit::with_row_tip(ui, Some(Text::GradientLocationTip.plain()), |ui| {
        ui_kit::property_row_with_label(ui, Text::GradientLocation.plain(), |ui, label| {
            component_field::number(
                ui,
                time_mut(&mut shown, selected),
                Text::GradientLocation,
                0.005,
                low..=high,
            )
            .labelled_by(label)
            .on_hover_text(Text::GradientLocationTip.plain());
        });
    });
    let mut picked = false;
    match selected.lane {
        Lane::Alpha => {
            ui_kit::with_row_tip(ui, Some(Text::GradientAlphaTip.plain()), |ui| {
                ui_kit::property_row_with_label(ui, Text::GradientAlpha.plain(), |ui, label| {
                    component_field::number(
                        ui,
                        &mut shown.alphas[selected.index].alpha,
                        Text::GradientAlpha,
                        0.005,
                        0.0..=1.0,
                    )
                    .labelled_by(label)
                    .on_hover_text(Text::GradientAlphaTip.plain());
                });
            });
        }
        Lane::Color => {
            ui_kit::with_row_tip(ui, Some(Text::GradientColorTip.plain()), |ui| {
                ui_kit::property_row_with_label(ui, Text::GradientColor.plain(), |ui, label| {
                    let color = &mut shown.colors[selected.index].color;
                    let field = component_field::rgb(ui, color)
                        .labelled_by(label)
                        .on_hover_text(Text::GradientColorTip.plain());
                    #[cfg(test)]
                    component_field::remember_test_field(ui, Text::GradientColor, field.id);
                    if field.changed() {
                        picked = true;
                        *color = color.map(|channel| channel.clamp(0.0, 1.0));
                    }
                });
            });
        }
    }
    let down = ui.input(|input| input.pointer.primary_down());
    match draft {
        Some(held) if held.hold == Hold::Picker => {
            if picked && !held.cancelled {
                held.value = shown;
            }
        }
        Some(_) => {}
        None if picked && down => {
            *draft = Some(Draft {
                stop: selected,
                hold: Hold::Picker,
                baseline: gradient.clone(),
                value: shown,
                cancelled: false,
            });
        }
        None => *gradient = shown,
    }
}

fn color32([r, g, b, alpha]: [f32; 4]) -> egui::Color32 {
    egui::Rgba::from_rgba_unmultiplied(r, g, b, alpha).into()
}

/// The gradient over a checkered ground that shows through where it is clear.
fn paint_gradient(ui: &egui::Ui, rect: egui::Rect, gradient: &Gradient) {
    let palette = ui_kit::colors(ui);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, palette.field);
    let cell = rect.height() * 0.5;
    if cell <= 0.0 {
        return;
    }
    for column in 0..(rect.width() / cell).ceil() as usize {
        let corner = egui::pos2(
            rect.left() + column as f32 * cell,
            rect.top() + (column % 2) as f32 * cell,
        );
        let square = egui::Rect::from_min_size(corner, egui::Vec2::splat(cell));
        painter.rect_filled(square, 0.0, palette.divider);
    }
    // One pair of corners at least each two points, so every stop shows.
    let steps = ((rect.width() / 2.0).ceil() as u32).clamp(2, 1024);
    let mut mesh = egui::Mesh::default();
    for step in 0..=steps {
        let time = step as f32 / steps as f32;
        let x = egui::lerp(rect.x_range(), time);
        let color = color32(gradient.evaluate(time));
        mesh.colored_vertex(egui::pos2(x, rect.top()), color);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), color);
        if let Some(left) = step.checked_sub(1).map(|before| before * 2) {
            mesh.add_triangle(left, left + 1, left + 2);
            mesh.add_triangle(left + 1, left + 2, left + 3);
        }
    }
    painter.add(mesh);
}

fn paint_strip(ui: &egui::Ui, rect: egui::Rect, gradient: &Gradient, active: bool) {
    let palette = ui_kit::colors(ui);
    let border = if active {
        palette.accent
    } else {
        palette.control_border
    };
    ui.painter_at(rect).rect(
        rect,
        ui_kit::tokens::RADIUS_CONTROL,
        palette.field,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    paint_gradient(ui, rect.shrink(SPACE_XS), gradient);
}

fn paint_stops(ui: &egui::Ui, rect: egui::Rect, gradient: &Gradient, selected: Stop) {
    let palette = ui_kit::colors(ui);
    let bar = bar(rect);
    paint_gradient(ui, bar, gradient);
    let painter = ui.painter_at(rect);
    painter.rect_stroke(
        bar,
        0.0,
        egui::Stroke::new(1.0, palette.control_border),
        egui::StrokeKind::Outside,
    );
    let alphas = gradient
        .alphas
        .iter()
        .map(|stop| (Lane::Alpha, stop.time, [stop.alpha; 3]));
    let colors = gradient
        .colors
        .iter()
        .map(|stop| (Lane::Color, stop.time, stop.color));
    for (place, (lane, time, [r, g, b])) in alphas.chain(colors).enumerate() {
        let index = match lane {
            Lane::Alpha => place,
            Lane::Color => place - gradient.alphas.len(),
        };
        let chosen = selected == Stop { lane, index };
        let center = stop_at(rect, lane, time);
        // A house shape whose point touches the bar.
        let towards = match lane {
            Lane::Alpha => 1.0,
            Lane::Color => -1.0,
        };
        let half = if chosen { 5.5 } else { 4.5 };
        let at = |x: f32, y: f32| center + egui::vec2(x, y * towards);
        let stroke = if chosen {
            egui::Stroke::new(2.0, palette.accent)
        } else {
            egui::Stroke::new(1.0, palette.text)
        };
        painter.add(egui::Shape::convex_polygon(
            vec![
                at(-half, -half),
                at(half, -half),
                at(half, 2.0),
                at(0.0, LANE * 0.5 - 1.0),
                at(-half, 2.0),
            ],
            color32([r, g, b, 1.0]),
            stroke,
        ));
    }
}

#[cfg(test)]
#[path = "gradient_field_tests.rs"]
mod tests;
