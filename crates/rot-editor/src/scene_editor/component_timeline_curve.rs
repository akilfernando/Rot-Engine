//! A key's Ease in the Inspector and, for a Curve, a small plot of the
//! stretch to the next key with its two handles, as Unity's and CSS's
//! cubic-bezier editors draw them, plus a Preset menu. A handle drag keeps
//! its draft in egui memory and writes it on release, so one drag is one
//! Undo step; Escape cancels it.
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::component_field;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::timeline::{curve_shape, CurveHandles, CurvePreset, TimelineEase, CURVE_HANDLE_Y};
use ui_kit::tokens::{SPACE_XS, TEXT_SMALL};

/// Height of the plot.
const PLOT_HEIGHT: f32 = 120.0;
/// How near the pointer must be to a handle to grab it.
const HIT: f32 = 8.0;
const HANDLE_RADIUS: f32 = 4.0;

pub(super) fn ease_label(ease: TimelineEase) -> Text {
    match ease {
        TimelineEase::Linear => Text::TimelineEaseLinear,
        TimelineEase::Smooth => Text::TimelineEaseSmooth,
        TimelineEase::EaseIn => Text::CurveEaseIn,
        TimelineEase::EaseOut => Text::CurveEaseOut,
        TimelineEase::Curve => Text::TimelineEaseCurve,
        TimelineEase::Step => Text::TimelineEaseStep,
    }
}

pub(super) fn preset_label(preset: CurvePreset) -> Text {
    match preset {
        CurvePreset::EaseIn => Text::CurveEaseIn,
        CurvePreset::EaseOut => Text::CurveEaseOut,
        CurvePreset::EaseInOut => Text::CurveEaseInOut,
        CurvePreset::Overshoot => Text::CurveOvershoot,
        CurvePreset::Anticipate => Text::CurveAnticipate,
    }
}

/// Set a key's ease, keeping its handles only for a Curve. A key switched to
/// Curve starts with handles that draw its old ease.
pub(in crate::scene_editor) fn set_ease(
    ease: &mut TimelineEase,
    curve: &mut Option<CurveHandles>,
    next: TimelineEase,
) {
    if next == TimelineEase::Curve && curve.is_none() {
        *curve = Some(ease.as_curve());
    } else if next != TimelineEase::Curve {
        *curve = None;
    }
    *ease = next;
}

/// Round a handle to thousandths, inside its ranges.
pub(in crate::scene_editor) fn clamp_handle(x: f32, y: f32) -> (f32, f32) {
    let round = |value: f32| (value * 1000.0).round() / 1000.0;
    (
        round(x).clamp(0.0, 1.0),
        round(y).clamp(*CURVE_HANDLE_Y.start(), *CURVE_HANDLE_Y.end()),
    )
}

/// A handle being dragged.
#[derive(Clone, Copy)]
struct Drag {
    /// 0 for the first handle, 1 for the second.
    handle: usize,
    baseline: CurveHandles,
    draft: CurveHandles,
    range: (f32, f32),
    cancelled: bool,
}

/// The value range the plot shows: 0 to 1 and both handles, padded.
fn value_range(handles: CurveHandles) -> (f32, f32) {
    let low = handles[1].min(handles[3]).min(0.0);
    let high = handles[1].max(handles[3]).max(1.0);
    let pad = (high - low) * 0.08;
    (low - pad, high + pad)
}

fn to_screen(rect: egui::Rect, range: (f32, f32), x: f32, y: f32) -> egui::Pos2 {
    let span = (range.1 - range.0).max(1e-6);
    egui::pos2(
        rect.left() + x * rect.width(),
        rect.bottom() - (y - range.0) / span * rect.height(),
    )
}

fn from_screen(rect: egui::Rect, range: (f32, f32), pos: egui::Pos2) -> (f32, f32) {
    let span = range.1 - range.0;
    (
        (pos.x - rect.left()) / rect.width().max(1.0),
        range.0 + (rect.bottom() - pos.y) / rect.height().max(1.0) * span,
    )
}

/// The Ease row and, for a Curve, the plot and the Preset menu under it.
pub(super) fn ease_field(
    ui: &mut egui::Ui,
    salt: &str,
    ease: &mut TimelineEase,
    curve: &mut Option<CurveHandles>,
) {
    ui_kit::property_row_with_label(ui, Text::TimelineEase.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, salt);
        let mut selected = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .selected_text(ease_label(*ease).plain())
            .show_ui(ui, |ui| {
                for each in TimelineEase::ALL {
                    if ui
                        .selectable_label(*ease == each, ease_label(each).plain())
                        .clicked()
                    {
                        set_ease(ease, curve, each);
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    if *ease != TimelineEase::Curve {
        return;
    }
    let handles = curve.get_or_insert_with(|| TimelineEase::Smooth.as_curve());
    plot(ui, salt, handles);
    ui_kit::property_row_with_label(ui, Text::ScriptCurvePreset.plain(), |ui, label| {
        let current = CurvePreset::ALL
            .into_iter()
            .find(|preset| preset.handles() == *handles)
            .map_or(Text::ScriptCurveCustom, preset_label);
        let salt = format!("{salt}-preset");
        let focus = ComboFocus::capture(ui, &salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .selected_text(current.plain())
            .show_ui(ui, |ui| {
                for preset in CurvePreset::ALL {
                    let text = preset_label(preset);
                    if ui.selectable_label(current == text, text.plain()).clicked() {
                        *handles = preset.handles();
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
        focus.restore(ui, &response, chosen);
    });
}

fn plot(ui: &mut egui::Ui, salt: &str, handles: &mut CurveHandles) {
    let id = egui::Id::unique(("timeline-key-curve", salt));
    let drag_id = id.with("drag");
    let mut drag = ui
        .data(|data| data.get_temp::<Drag>(drag_id))
        .filter(|drag| drag.baseline == *handles);
    let width = ui.available_width().min(PLOT_HEIGHT * 2.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, PLOT_HEIGHT), egui::Sense::hover());
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Canvas,
            ui.is_enabled(),
            Text::TimelineCurveHandles.plain(),
        )
    });
    let response = response.on_hover_text(Text::TimelineCurveHandlesTip.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::TimelineCurveHandles, id);
    let range = drag.map_or_else(|| value_range(*handles), |held| held.range);
    let inner = rect.shrink(SPACE_XS + HANDLE_RADIUS);
    #[cfg(test)]
    ui.data_mut(|data| data.insert_temp(id.with("test-plot"), (rect, inner, range)));
    let enabled = ui.is_enabled();

    if let Some(held) = drag.as_mut().filter(|held| !held.cancelled) {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            held.cancelled = true;
            held.draft = held.baseline;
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
        let grabbed = pos
            .filter(|pos| rect.contains(*pos) && response.contains_pointer())
            .and_then(|pos| {
                [0, 1]
                    .into_iter()
                    .map(|handle| {
                        let [x, y] = [handles[handle * 2], handles[handle * 2 + 1]];
                        (handle, to_screen(inner, range, x, y).distance(pos))
                    })
                    .filter(|(_, distance)| *distance <= HIT)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
            });
        if let Some((handle, _)) = grabbed {
            response.request_focus();
            drag = Some(Drag {
                handle,
                baseline: *handles,
                draft: *handles,
                range,
                cancelled: false,
            });
        }
    }
    if let Some(held) = drag.as_mut() {
        if let Some(pos) = pos.filter(|_| !held.cancelled) {
            let (x, y) = from_screen(inner, held.range, pos);
            let (x, y) = clamp_handle(x, y);
            held.draft[held.handle * 2] = x;
            held.draft[held.handle * 2 + 1] = y;
        }
        // The release writes the draft once.
        if !down {
            if !held.cancelled && held.draft != *handles {
                *handles = held.draft;
                component_field::note(ui, Text::TimelineCurveHandles);
            }
            drag = None;
        }
    }
    let shown = drag.map_or(*handles, |held| held.draft);
    paint(ui, rect, inner, range, shown);
    editor_theme::paint_focus_ring(ui, &response);
    ui.data_mut(|data| match drag {
        Some(held) => {
            data.insert_temp(drag_id, held);
        }
        None => data.remove::<Drag>(drag_id),
    });
}

fn paint(
    ui: &egui::Ui,
    rect: egui::Rect,
    inner: egui::Rect,
    range: (f32, f32),
    handles: CurveHandles,
) {
    let palette = ui_kit::colors(ui);
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        ui_kit::tokens::RADIUS_CONTROL,
        palette.field,
        egui::Stroke::new(1.0, palette.control_border),
        egui::StrokeKind::Inside,
    );
    let thin = egui::Stroke::new(1.0, palette.divider);
    for level in [0.0, 1.0] {
        painter.hline(inner.x_range(), to_screen(inner, range, 0.0, level).y, thin);
    }
    let font = egui::FontId::proportional(TEXT_SMALL);
    for (level, align) in [
        (1.0, egui::Align2::LEFT_BOTTOM),
        (0.0, egui::Align2::LEFT_TOP),
    ] {
        painter.text(
            to_screen(inner, range, 0.0, level) + egui::vec2(SPACE_XS, 0.0),
            align,
            format!("{level}"),
            font.clone(),
            palette.secondary,
        );
    }
    let count = (inner.width() / 2.0).ceil().clamp(2.0, 512.0) as usize;
    let line = (0..=count)
        .map(|step| {
            let x = step as f32 / count as f32;
            to_screen(inner, range, x, curve_shape(handles, x))
        })
        .collect();
    painter.add(egui::Shape::line(
        line,
        egui::Stroke::new(1.5, palette.accent),
    ));
    let start = to_screen(inner, range, 0.0, 0.0);
    let end = to_screen(inner, range, 1.0, 1.0);
    for (anchor, x, y) in [
        (start, handles[0], handles[1]),
        (end, handles[2], handles[3]),
    ] {
        let handle = to_screen(inner, range, x, y);
        painter.line_segment([anchor, handle], egui::Stroke::new(1.0, palette.secondary));
        painter.circle(
            handle,
            HANDLE_RADIUS,
            palette.field,
            egui::Stroke::new(1.5, palette.text),
        );
    }
}

/// Remember a key header's ID so a test can open it.
#[cfg(test)]
pub(super) fn remember_test_header(ui: &egui::Ui, salt: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique(("test-key-header", salt)), id));
}

/// A key header's ID, for a test.
#[cfg(test)]
pub(super) fn test_header(ctx: &egui::Context, salt: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique(("test-key-header", salt))))
}

/// Where a test finds a key's plot: its rectangle, the inner area handles
/// are drawn in, and the value range shown.
#[cfg(test)]
pub(super) fn test_plot(
    ctx: &egui::Context,
    salt: &str,
) -> Option<(egui::Rect, egui::Rect, (f32, f32))> {
    let id = egui::Id::unique(("timeline-key-curve", salt));
    ctx.data(|data| data.get_temp(id.with("test-plot")))
}

/// A handle's place on screen in a plot.
#[cfg(test)]
pub(super) fn test_point(inner: egui::Rect, range: (f32, f32), x: f32, y: f32) -> egui::Pos2 {
    to_screen(inner, range, x, y)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn switching_to_curve_keeps_the_motion_and_away_drops_the_handles() {
        let (mut ease, mut curve) = (TimelineEase::EaseIn, None);
        set_ease(&mut ease, &mut curve, TimelineEase::Curve);
        assert_eq!(curve, Some(CurvePreset::EaseIn.handles()));
        for fraction in [0.1, 0.5, 0.9] {
            let shaped = TimelineEase::Curve.shape_with(curve, fraction);
            assert!((shaped - fraction * fraction).abs() < 1e-5);
        }
        set_ease(&mut ease, &mut curve, TimelineEase::Step);
        assert_eq!((ease, curve), (TimelineEase::Step, None));
        assert_eq!(clamp_handle(1.5, -3.0), (1.0, -1.0));
        assert_eq!(clamp_handle(0.12345, 2.5), (0.123, 2.0));
    }
}
