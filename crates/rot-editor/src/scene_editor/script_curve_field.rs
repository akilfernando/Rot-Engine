//! A curve Script property in the Inspector: a strip in the property row
//! shows its shape, and clicking it opens an editor under the row, as
//! Unity's curve field opens its Curve Editor. The editor draws the curve in
//! a box with its keys, which drag (one edit on release; Escape cancels),
//! plus Add Key, Delete Key, a Preset menu, and Time, Value and Ease for the
//! chosen key.
//!
//! The caller stores the curve when it differs after drawing, so a key drag
//! keeps its draft in egui memory and writes it only on release.

use eframe::egui;
use rot_scene::{Curve, CurveEase, CurveKey, CurvePreset, MAX_CURVE_KEYS};

use crate::scene_editor::{combo_focus, component_field};
use crate::{editor_theme, strings::Text, ui_kit};
use ui_kit::tokens::{CONTROL_HEIGHT, SPACE_XS, TEXT_SMALL};

/// Height of the editor's curve box.
const GRAPH_HEIGHT: f32 = 140.0;
/// How near the pointer must be to a key to grab it.
const HIT: f32 = 8.0;
const KEY_RADIUS: f32 = 4.0;
/// Dragged and added keys land on thousandths, and keys stay this far apart.
const STEP: f64 = 0.001;

/// The times and values a curve's keys may take. A curve with a fixed time
/// range, such as a particle's life from 0 to 1, shows that whole range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene_editor) struct CurveLimits {
    pub time: (f64, f64),
    pub value: (f64, f64),
}

impl CurveLimits {
    /// Any finite time and value, as a Script property allows.
    pub const FREE: Self = Self {
        time: (-f64::MAX, f64::MAX),
        value: (-f64::MAX, f64::MAX),
    };

    fn fixed_time(&self) -> bool {
        *self != Self::FREE && self.time.0 > -f64::MAX && self.time.1 < f64::MAX
    }

    fn clamp_value(&self, value: f64) -> f64 {
        value.clamp(self.value.0, self.value.1)
    }
}

/// The ranges of time and value the box shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bounds {
    time: (f64, f64),
    value: (f64, f64),
}

impl Bounds {
    /// The keys' spread, or the whole time range when the limits fix one.
    fn within(curve: &Curve, limits: CurveLimits) -> Self {
        let mut bounds = Self::of(curve);
        if limits.fixed_time() {
            let (low, high) = limits.time;
            let pad = (high - low) * 0.04;
            bounds.time = (low - pad, high + pad);
        }
        bounds
    }

    pub(super) fn of(curve: &Curve) -> Self {
        let (Some(first), Some(last)) = (curve.keys.first(), curve.keys.last()) else {
            return Self {
                time: (0.0, 1.0),
                value: (0.0, 1.0),
            };
        };
        let spread = |low: f64, high: f64, pad: f64| {
            if high - low < 1e-9 {
                (low - 0.5, high + 0.5)
            } else {
                let pad = (high - low) * pad;
                (low - pad, high + pad)
            }
        };
        let (low, high) = curve
            .keys
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), key| {
                (low.min(key.value), high.max(key.value))
            });
        Self {
            time: spread(first.time, last.time, 0.04),
            value: spread(low, high, 0.1),
        }
    }

    pub(super) fn point(&self, rect: egui::Rect, time: f64, value: f64) -> egui::Pos2 {
        let x = (time - self.time.0) / (self.time.1 - self.time.0);
        let y = (value - self.value.0) / (self.value.1 - self.value.0);
        egui::pos2(
            rect.left() + x as f32 * rect.width(),
            rect.bottom() - y as f32 * rect.height(),
        )
    }

    fn at(&self, rect: egui::Rect, pos: egui::Pos2) -> (f64, f64) {
        let x = f64::from((pos.x - rect.left()) / rect.width().max(1.0));
        let y = f64::from((rect.bottom() - pos.y) / rect.height().max(1.0));
        (
            self.time.0 + x * (self.time.1 - self.time.0),
            self.value.0 + y * (self.value.1 - self.value.0),
        )
    }
}

/// A key being dragged: the curve before, the draft, and the box's ranges
/// when the drag began, so the box holds still under the pointer.
#[derive(Clone)]
struct Drag {
    index: usize,
    baseline: Curve,
    draft: Curve,
    bounds: Bounds,
    /// Where the press began; the key moves once the pointer leaves it.
    origin: egui::Pos2,
    moved: bool,
    cancelled: bool,
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// The times key `index` may take: after the key before it, before the key
/// after it, and within the limits.
fn time_range(curve: &Curve, index: usize, limits: CurveLimits) -> (f64, f64) {
    let low = index
        .checked_sub(1)
        .and_then(|before| curve.keys.get(before))
        .map_or(-f64::MAX, |key| key.time + STEP);
    let high = curve
        .keys
        .get(index + 1)
        .map_or(f64::MAX, |key| key.time - STEP);
    (low.max(limits.time.0), high.min(limits.time.1))
}

fn ease_text(ease: CurveEase) -> Text {
    match ease {
        CurveEase::Linear => Text::CurveLinear,
        CurveEase::EaseIn => Text::CurveEaseIn,
        CurveEase::EaseOut => Text::CurveEaseOut,
        CurveEase::Smooth => Text::CurveSmooth,
        CurveEase::Step => Text::CurveStep,
    }
}

fn preset_text(preset: CurvePreset) -> Text {
    match preset {
        CurvePreset::Linear => Text::CurveLinear,
        CurvePreset::EaseIn => Text::CurveEaseIn,
        CurvePreset::EaseOut => Text::CurveEaseOut,
        CurvePreset::EaseInOut => Text::CurveEaseInOut,
        CurvePreset::Constant => Text::CurveConstant,
    }
}

/// Stable across a new version of the same Script card.
pub(in crate::scene_editor) const SCRIPT_CARD: &str = "rot-script-card";

/// The ID the field keeps its state under, for tests.
pub(super) fn field_id(ui: &egui::Ui, name: &str) -> egui::Id {
    ui.make_persistent_id(("script-curve", name))
}

/// The property row and, when open, the editor under it.
pub(super) fn curve_field(ui: &mut egui::Ui, name: &str, curve: &mut Curve) {
    curve_field_within(ui, name, curve, CurveLimits::FREE, Text::ScriptCurveTip);
}

/// A curve field whose keys stay within `limits`; `tip` says what the
/// curve does when the pointer rests on its strip.
pub(in crate::scene_editor) fn curve_field_within(
    ui: &mut egui::Ui,
    name: &str,
    curve: &mut Curve,
    limits: CurveLimits,
    tip: Text,
) {
    // The chosen key follows a key that passes another, so a curve changes
    // when a drag ends.
    component_field::on_release(ui, |ui| draw_curve(ui, name, curve, limits, tip));
}

fn draw_curve(ui: &mut egui::Ui, name: &str, curve: &mut Curve, limits: CurveLimits, tip: Text) {
    let id = field_id(ui, name);
    // Undo can replace the Script's data. Keep its property open without
    // bringing back a drag or text entry for the previous value.
    let open_id = ui
        .stack()
        .iter()
        .find_map(|parent| parent.tags().get_downcast::<egui::Id>(SCRIPT_CARD))
        .map_or(id, |card| card.with(("script-curve", name)))
        .with("open");
    let drag_id = id.with("drag");
    let mut open = ui
        .data(|data| data.get_temp::<bool>(open_id))
        .unwrap_or(false);
    let mut drag = ui
        .data(|data| data.get_temp::<Drag>(drag_id))
        .filter(|drag| drag.baseline == *curve);
    ui_kit::property_row_with_label(ui, name, |ui, label| {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), CONTROL_HEIGHT),
            egui::Sense::hover(),
        );
        let strip = ui.interact(rect, id.with("strip"), egui::Sense::click());
        strip.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                Text::ScriptCurve.plain(),
            )
        });
        let strip = strip.labelled_by(label).on_hover_text(tip.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::ScriptCurve, strip.id);
        let shown = drag.as_ref().map_or(&*curve, |drag| &drag.draft);
        paint_strip(ui, rect, shown, limits, open || strip.hovered());
        editor_theme::paint_focus_ring(ui, &strip);
        if strip.clicked() {
            open = !open;
            strip.request_focus();
        } else if open && drag.is_none() {
            // Escape on the row or the box closes the editor; egui may drop
            // focus on Escape before this runs, so last frame's focus counts.
            let owned = [strip.id, id.with("graph")].into_iter().any(|owner| {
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
            editor(ui, id, curve, limits, &mut drag)
        });
    } else {
        drag = None;
    }
    ui.data_mut(|data| {
        data.insert_temp(open_id, open);
        match drag {
            Some(drag) => {
                data.insert_temp(drag_id, drag);
            }
            None => data.remove::<Drag>(drag_id),
        }
    });
}

fn paint_strip(ui: &egui::Ui, rect: egui::Rect, curve: &Curve, limits: CurveLimits, active: bool) {
    let palette = ui_kit::colors(ui);
    let painter = ui.painter_at(rect);
    let border = if active {
        palette.accent
    } else {
        palette.control_border
    };
    painter.rect(
        rect,
        ui_kit::tokens::RADIUS_CONTROL,
        palette.field,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(egui::vec2(SPACE_XS, SPACE_XS));
    painter.add(egui::Shape::line(
        samples(curve, Bounds::within(curve, limits), inner),
        egui::Stroke::new(1.5, palette.accent),
    ));
}

/// The curve as a line across the box, one point per two pixels.
fn samples(curve: &Curve, bounds: Bounds, rect: egui::Rect) -> Vec<egui::Pos2> {
    let count = ((rect.width() / 2.0).ceil() as usize).clamp(2, 1024);
    (0..=count)
        .map(|step| {
            let time = bounds.time.0 + (bounds.time.1 - bounds.time.0) * step as f64 / count as f64;
            bounds.point(rect, time, curve.evaluate(time))
        })
        .collect()
}

fn key_at(curve: &Curve, bounds: Bounds, rect: egui::Rect, pos: egui::Pos2) -> Option<usize> {
    curve
        .keys
        .iter()
        .enumerate()
        .map(|(index, key)| (index, bounds.point(rect, key.time, key.value).distance(pos)))
        .filter(|(_, distance)| *distance <= HIT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// Add a key at a time, unless the curve is full, a key is already there or
/// the time is outside the limits. The value is kept within them. Returns
/// its index.
fn add_key(curve: &mut Curve, time: f64, value: f64, limits: CurveLimits) -> Option<usize> {
    let time = round(time);
    if curve.keys.len() >= MAX_CURVE_KEYS
        || !time.is_finite()
        || !value.is_finite()
        || !(limits.time.0..=limits.time.1).contains(&time)
        || curve.keys.iter().any(|key| (key.time - time).abs() < STEP)
    {
        return None;
    }
    let index = curve.keys.partition_point(|key| key.time < time);
    curve.keys.insert(
        index,
        CurveKey::new(time, limits.clamp_value(round(value)), CurveEase::Linear),
    );
    Some(index)
}

fn editor(
    ui: &mut egui::Ui,
    id: egui::Id,
    curve: &mut Curve,
    limits: CurveLimits,
    drag: &mut Option<Drag>,
) {
    let selected_id = id.with("selected");
    let mut selected = ui
        .data(|data| data.get_temp::<usize>(selected_id))
        .unwrap_or(0)
        .min(curve.keys.len().saturating_sub(1));

    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), GRAPH_HEIGHT),
        egui::Sense::hover(),
    );
    let graph = ui.interact(rect, id.with("graph"), egui::Sense::click_and_drag());
    graph.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Canvas,
            ui.is_enabled(),
            Text::ScriptCurveKeys.plain(),
        )
    });
    let graph = graph.on_hover_text(Text::ScriptCurveKeysTip.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::ScriptCurveKeys, graph.id);
    let enabled = ui.is_enabled();
    let bounds = drag
        .as_ref()
        .map_or_else(|| Bounds::within(curve, limits), |drag| drag.bounds);

    // Escape cancels a drag before anything else sees it.
    if let Some(held) = drag.as_mut().filter(|held| !held.cancelled) {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            held.cancelled = true;
            held.draft = held.baseline.clone();
        }
    }
    let (pressed, down, pos) = ui.input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_down(),
            input.pointer.latest_pos(),
        )
    });
    if enabled && pressed && drag.is_none() {
        if let Some((index, origin)) = pos
            .filter(|pos| rect.expand(HIT).contains(*pos))
            .and_then(|pos| Some((key_at(curve, bounds, rect, pos)?, pos)))
        {
            selected = index;
            graph.request_focus();
            *drag = Some(Drag {
                index,
                baseline: curve.clone(),
                draft: curve.clone(),
                bounds,
                origin,
                moved: false,
                cancelled: false,
            });
        }
    }
    if let Some(held) = drag.as_mut() {
        if !held.cancelled {
            if let Some(pos) = pos.filter(|pos| held.moved || pos.distance(held.origin) > 1.0) {
                held.moved = true;
                let (time, value) = held.bounds.at(rect, pos);
                let (low, high) = time_range(&held.baseline, held.index, limits);
                let key = &mut held.draft.keys[held.index];
                if low <= high {
                    key.time = round(time).clamp(low, high);
                }
                key.value = limits.clamp_value(round(value));
            }
        }
        // The release writes the draft once.
        if !down {
            if !held.cancelled && held.draft != *curve {
                *curve = held.draft.clone();
            }
            *drag = None;
        }
    }
    if enabled && drag.is_none() && graph.double_clicked() {
        if let Some(pos) = graph.interact_pointer_pos() {
            if key_at(curve, bounds, rect, pos).is_none() {
                let (time, value) = bounds.at(rect, pos);
                if let Some(index) = add_key(curve, time, value, limits) {
                    selected = index;
                }
            }
        }
    }
    if enabled && graph.clicked() {
        graph.request_focus();
    }
    if enabled
        && graph.has_focus()
        && curve.keys.len() > 1
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
    {
        curve.keys.remove(selected);
        selected = selected.min(curve.keys.len() - 1);
    }
    let shown = drag.as_ref().map_or(&*curve, |held| &held.draft);
    paint_graph(ui, rect, shown, bounds, selected);
    editor_theme::paint_focus_ring(ui, &graph);

    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                curve.keys.len() < MAX_CURVE_KEYS,
                egui::Button::new(Text::ScriptCurveAddKey.plain()),
            )
            .clicked()
        {
            let key = curve.keys[selected];
            let (time, value) = match curve.keys.get(selected + 1) {
                Some(next) => {
                    let time = (key.time + next.time) / 2.0;
                    (time, curve.evaluate(time))
                }
                None => {
                    let count = curve.keys.len();
                    let gap = if count > 1 {
                        (key.time - curve.keys[0].time) / (count - 1) as f64
                    } else {
                        1.0
                    };
                    let after = key.time + gap.max(STEP * 10.0);
                    // Past the last allowed time, the new key goes halfway
                    // between the last key and the end of the range.
                    if after > limits.time.1 {
                        ((key.time + limits.time.1) / 2.0, key.value)
                    } else {
                        (after, key.value)
                    }
                }
            };
            if let Some(index) = add_key(curve, time, value, limits) {
                selected = index;
            }
        }
        if ui
            .add_enabled(
                curve.keys.len() > 1,
                egui::Button::new(Text::ScriptCurveDeleteKey.plain()),
            )
            .clicked()
        {
            curve.keys.remove(selected);
            selected = selected.min(curve.keys.len() - 1);
        }
    });
    ui_kit::property_row_with_label(ui, Text::ScriptCurvePreset.plain(), |ui, label| {
        let current = CurvePreset::ALL
            .into_iter()
            .find(|preset| preset.curve() == *curve)
            .map_or(Text::ScriptCurveCustom, preset_text);
        let salt = format!("{:?}-preset", id.with("preset"));
        let focus = combo_focus::ComboFocus::capture(ui, &salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(&salt)
            .selected_text(current.plain())
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for preset in CurvePreset::ALL {
                    if ui
                        .selectable_label(
                            current == preset_text(preset),
                            preset_text(preset).plain(),
                        )
                        .clicked()
                    {
                        let shape = preset.curve();
                        if shape != *curve {
                            *curve = shape;
                            selected = 0;
                        }
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::ScriptCurvePreset, response.id);
        focus.restore(ui, &response, chosen);
    });

    let (low, high) = time_range(curve, selected, limits);
    let key = &mut curve.keys[selected];
    ui_kit::property_row_with_label(ui, Text::ScriptCurveTime.plain(), |ui, label| {
        let range = if low <= high {
            low..=high
        } else {
            key.time..=key.time
        };
        component_field::number(ui, &mut key.time, Text::ScriptCurveTime, 0.01, range)
            .labelled_by(label);
    });
    ui_kit::property_row_with_label(ui, Text::ScriptCurveValue.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut key.value,
            Text::ScriptCurveValue,
            0.01,
            limits.value.0..=limits.value.1,
        )
        .labelled_by(label);
    });
    ui_kit::property_row_with_label(ui, Text::ScriptCurveEase.plain(), |ui, label| {
        let salt = format!("{:?}-ease", id.with("ease"));
        let focus = combo_focus::ComboFocus::capture(ui, &salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(&salt)
            .selected_text(ease_text(key.ease).plain())
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for ease in CurveEase::ALL {
                    if ui
                        .selectable_label(key.ease == ease, ease_text(ease).plain())
                        .clicked()
                    {
                        key.ease = ease;
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::ScriptCurveEase, response.id);
        focus.restore(ui, &response, chosen);
    });
    ui.data_mut(|data| data.insert_temp(selected_id, selected));
}

fn paint_graph(ui: &egui::Ui, rect: egui::Rect, curve: &Curve, bounds: Bounds, selected: usize) {
    let palette = ui_kit::colors(ui);
    let painter = ui.painter_at(rect.expand(KEY_RADIUS + 1.0));
    painter.rect(
        rect,
        ui_kit::tokens::RADIUS_CONTROL,
        palette.field,
        egui::Stroke::new(1.0, palette.control_border),
        egui::StrokeKind::Inside,
    );
    let thin = egui::Stroke::new(1.0, palette.divider);
    if bounds.value.0 < 0.0 && bounds.value.1 > 0.0 {
        painter.hline(rect.x_range(), bounds.point(rect, 0.0, 0.0).y, thin);
    }
    if bounds.time.0 < 0.0 && bounds.time.1 > 0.0 {
        painter.vline(bounds.point(rect, 0.0, 0.0).x, rect.y_range(), thin);
    }
    let font = egui::FontId::proportional(TEXT_SMALL);
    let number = |value: f64| format!("{}", round(value));
    let corner = |text: String, pos: egui::Pos2, align: egui::Align2| {
        painter.text(pos, align, text, font.clone(), palette.secondary);
    };
    let inset = rect.shrink(SPACE_XS);
    if let (Some(first), Some(last)) = (curve.keys.first(), curve.keys.last()) {
        let (low, high) = curve
            .keys
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), key| {
                (low.min(key.value), high.max(key.value))
            });
        corner(number(high), inset.left_top(), egui::Align2::LEFT_TOP);
        if high != low {
            let above_times = inset.left_bottom() - egui::vec2(0.0, TEXT_SMALL + SPACE_XS);
            corner(number(low), above_times, egui::Align2::LEFT_BOTTOM);
        }
        corner(
            number(first.time),
            inset.left_bottom(),
            egui::Align2::LEFT_BOTTOM,
        );
        if last.time != first.time {
            corner(
                number(last.time),
                inset.right_bottom(),
                egui::Align2::RIGHT_BOTTOM,
            );
        }
    }
    painter.add(egui::Shape::line(
        samples(curve, bounds, rect),
        egui::Stroke::new(1.5, palette.accent),
    ));
    for (index, key) in curve.keys.iter().enumerate() {
        let center = bounds.point(rect, key.time, key.value);
        if index == selected {
            painter.circle(
                center,
                KEY_RADIUS + 1.0,
                palette.accent,
                egui::Stroke::new(1.0, palette.text),
            );
        } else {
            painter.circle(
                center,
                KEY_RADIUS,
                palette.field,
                egui::Stroke::new(1.5, palette.text),
            );
        }
    }
}
