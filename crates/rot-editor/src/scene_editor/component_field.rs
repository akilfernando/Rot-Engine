//! The text and drag state belongs to the individual widget. Only completed
//! edits reach the scene or project model.
use crate::{strings::Text, ui_kit};
use eframe::egui;
use std::{cell::Cell, ops::RangeInclusive};

#[derive(Clone, Default)]
struct Input<T> {
    original: T,
    value: T,
}

pub(super) fn text(
    ui: &mut egui::Ui,
    value: &mut String,
    widget: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    text_with_id(ui, ui.next_auto_id(), value, widget)
}

pub(super) fn text_with_id(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    widget: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    edit_text(ui, id, value, false, widget)
}

pub(super) fn multiline_text(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    widget: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    edit_text(ui, id, value, true, widget)
}

fn edit_text(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    multiline: bool,
    widget: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    blur_on_pointer_press(ui, id);
    let state_id = id.with("property-input");
    let mut input = ui
        .data_mut(|data| data.remove_temp::<Input<String>>(state_id))
        .filter(|input| input.original == *value)
        .unwrap_or_else(|| Input {
            original: value.clone(),
            value: value.clone(),
        });
    let escape = cancel(ui, id);
    if escape {
        input.value.clone_from(value);
    }
    let submit = multiline
        && ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| {
            let count = input.events.len();
            // consume_key also matches Shift+Enter. Keep those events for
            // the multiline editor, even if Shift was released this frame.
            input.events.retain(|event| {
                !matches!(event, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. }
                    if modifiers.is_none())
            });
            input.events.len() != count
        });
    let field = if multiline {
        egui::TextEdit::multiline(&mut input.value)
            .align(egui::Align2::LEFT_TOP)
            .desired_rows(1)
            .return_key(egui::KeyboardShortcut::new(
                egui::Modifiers::SHIFT,
                egui::Key::Enter,
            ))
    } else {
        egui::TextEdit::singleline(&mut input.value)
    };
    let response = ui.add(widget(field.id(id)));
    if submit {
        ui.memory_mut(|memory| memory.surrender_focus(id));
    }
    remember_input(&response);
    if (submit || response.lost_focus()) && !escape {
        *value = input.value;
    } else if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(state_id, input));
    }
    response
}

fn input_owner_id() -> egui::Id {
    egui::Id::unique("property-input-owner")
}

pub(super) fn remember_input(response: &egui::Response) {
    if response.has_focus() {
        response
            .ctx
            .data_mut(|data| data.insert_temp(input_owner_id(), response.id));
    }
}

pub(super) fn owns_input(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<egui::Id>(input_owner_id()))
        .is_some_and(|id| {
            ctx.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id))
        })
}

fn blur_on_pointer_press(ui: &egui::Ui, id: egui::Id) {
    if !ui.memory(|memory| memory.has_focus(id)) {
        return;
    }
    let (pointer, window_blurred) = ui.input(|input| {
        let pointer = input
            .pointer
            .any_pressed()
            .then(|| input.pointer.interact_pos())
            .flatten();
        let window_blurred = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::WindowFocused(false)));
        (pointer, window_blurred)
    });
    let pressed_outside = pointer.is_some_and(|pointer| {
        ui.ctx()
            .read_response(id)
            .is_some_and(|field| !field.rect.contains(pointer))
    });
    if window_blurred || pressed_outside {
        ui.memory_mut(|memory| memory.surrender_focus(id));
    }
}

pub(super) fn cancel(ui: &egui::Ui, id: egui::Id) -> bool {
    let focused = ui.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id));
    if focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        ui.memory_mut(|memory| memory.surrender_focus(id));
        true
    } else {
        false
    }
}

pub(super) fn warn(ui: &mut egui::Ui, label: Text) {
    ui_kit::status_warning(ui, label.plain());
}

pub(super) trait FieldNumber:
    egui::emath::Numeric + Default + std::fmt::Display + Send + Sync
{
}
impl FieldNumber for f32 {}
impl FieldNumber for f64 {}
impl FieldNumber for i32 {}
impl FieldNumber for u32 {}

pub(super) fn number<N: FieldNumber>(
    ui: &mut egui::Ui,
    value: &mut N,
    label: Text,
    speed: f64,
    range: RangeInclusive<N>,
) -> egui::Response {
    number_with_suffix(ui, value, label, speed, range, "")
}

pub(super) fn number_with_suffix<N: FieldNumber>(
    ui: &mut egui::Ui,
    value: &mut N,
    label: Text,
    speed: f64,
    range: RangeInclusive<N>,
    suffix: &str,
) -> egui::Response {
    ui.vertical(|ui| {
        let id = ui.next_auto_id();
        let state_id = id.with("property-drag");
        let mut input = ui
            .data_mut(|data| data.remove_temp::<Input<N>>(state_id))
            .filter(|input| input.original == *value)
            .unwrap_or(Input {
                original: *value,
                value: *value,
            });
        let dragging = ui.ctx().is_being_dragged(id);
        let typed_escape = ui
            .memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id))
            && ui.input(|input| input.key_pressed(egui::Key::Escape));
        let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let cancelled = ui
            .data(|data| data.get_temp::<bool>(state_id.with("cancelled")))
            .unwrap_or(false)
            || (dragging && escape);
        if cancelled {
            ui.data_mut(|data| data.insert_temp(state_id.with("cancelled"), dragging));
            if escape {
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            }
        }
        let typed_invalid = Cell::new(None);
        let response = ui.add(
            drag_value(ui, &mut input.value, &typed_invalid, range)
                .speed(speed)
                .suffix(suffix),
        );
        remember_input(&response);
        #[cfg(test)]
        remember_test_field(ui, label, response.id);
        if !cancelled {
            if response.dragged() {
                ui.data_mut(|data| data.insert_temp(state_id, input));
            } else if !typed_escape && *value != input.value {
                *value = input.value;
                note(ui, label);
            }
        }
        if typed_escape {
            cancel(ui, id);
            number_feedback(ui, &response, Some(false));
        } else {
            number_feedback(ui, &response, typed_invalid.get());
        }
        response
    })
    .inner
}

pub(super) fn drag_value<'a, N: FieldNumber>(
    ui: &egui::Ui,
    value: &'a mut N,
    typed_invalid: &'a Cell<Option<bool>>,
    range: RangeInclusive<N>,
) -> egui::DragValue<'a> {
    let id = ui.next_auto_id();
    blur_on_pointer_press(ui, id);
    let ctx = ui.ctx().clone();
    let formatter = ui.style().number_formatter.clone();
    let text_ctx = ctx.clone();
    let current = value.to_f64();
    let cancelled = id.with("cancelled-number-input");
    let frame = ctx.cumulative_frame_nr();
    if ctx.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id))
        && ui.input(|input| input.key_pressed(egui::Key::Escape))
    {
        ctx.data_mut(|data| data.insert_temp(cancelled, frame));
    }
    let accepted = range.clone();
    egui::DragValue::new(value)
        .update_while_editing(false)
        .clamp_existing_to_range(false)
        .range(range)
        .clip_text(true)
        .custom_formatter(move |value, decimals| {
            if text_ctx.memory(|memory| memory.has_focus(id)) {
                N::from_f64(value).to_string()
            } else {
                formatter.format(value, decimals)
            }
        })
        .custom_parser(move |text| {
            // egui reports focus loss for two frames and can reparse the old
            // text on the frame after Escape. Ignore that delayed callback.
            if ctx
                .data(|data| data.get_temp::<u64>(cancelled))
                .is_some_and(|cancelled| frame.saturating_sub(cancelled) <= 1)
                && !ctx.memory(|memory| memory.has_focus(id))
            {
                return None;
            }
            let parsed = text
                .trim()
                .parse::<f64>()
                .ok()
                .or_else(|| ui_kit::eval_number(text, Some(current)))
                .filter(|value| {
                    value.is_finite()
                        && if N::INTEGRAL {
                            value.fract() == 0.0
                                && (accepted.start().to_f64()..=accepted.end().to_f64())
                                    .contains(value)
                        } else {
                            accepted.contains(&N::from_f64(*value))
                        }
                });
            typed_invalid.set(Some(parsed.is_none()));
            parsed
        })
}

pub(super) fn scrub_axis(
    ui: &mut egui::Ui,
    label: Text,
    axis: usize,
    value: &mut f32,
    speed: f64,
    range: &RangeInclusive<f32>,
) -> Option<f32> {
    let id = ui.next_auto_id().with("component-axis-scrub");
    let title = [
        Text::ComponentAxisX,
        Text::ComponentAxisY,
        Text::ComponentAxisZ,
    ][axis];
    let scrub = ui_kit::scrub_label(ui, title.plain(), ui_kit::colors(ui).axis[axis], speed);
    let input = ui
        .data_mut(|data| data.remove_temp::<Input<f32>>(id))
        .filter(|input| input.original == *value);
    let cancelled_id = id.with("cancelled");
    let escape = scrub.dragging
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let cancelled = ui
        .data(|data| data.get_temp::<bool>(cancelled_id))
        .unwrap_or(false)
        || escape;
    if cancelled {
        ui.data_mut(|data| data.insert_temp(cancelled_id, scrub.dragging));
        return None;
    }
    if scrub.dragging {
        let original = *value;
        let previous = input.map_or(original, |input| input.value);
        let candidate = (f64::from(previous) + scrub.delta)
            .clamp(f64::from(*range.start()), f64::from(*range.end()))
            as f32;
        ui.data_mut(|data| {
            data.insert_temp(
                id,
                Input {
                    original,
                    value: candidate,
                },
            )
        });
        return Some(candidate);
    }
    if let Some(input) = input.filter(|_| scrub.released) {
        if *value != input.value {
            *value = input.value;
            note(ui, label);
        }
    }
    None
}

pub(super) fn number_feedback(
    ui: &mut egui::Ui,
    response: &egui::Response,
    typed_invalid: Option<bool>,
) {
    let id = response.id.with("number-warning");
    if let Some(invalid) = typed_invalid {
        ui.data_mut(|data| data.insert_temp(id, invalid));
    } else if response.gained_focus() {
        ui.data_mut(|data| data.remove::<bool>(id));
    }
    if ui
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or_default()
    {
        warn(ui, Text::ComponentInvalidNumber);
    }
}

fn label_id() -> egui::Id {
    egui::Id::unique("current-property-commit")
}

pub(super) fn note(ui: &egui::Ui, label: Text) {
    let frame = ui.ctx().cumulative_frame_nr();
    ui.data_mut(|data| data.insert_temp(label_id(), (frame, label)));
}

pub(super) fn take_label(ui: &egui::Ui) -> Option<Text> {
    let frame = ui.ctx().cumulative_frame_nr();
    ui.data_mut(|data| {
        let label = data.get_temp::<(u64, Text)>(label_id());
        data.remove::<(u64, Text)>(label_id());
        label.and_then(|(drawn, label)| (drawn == frame).then_some(label))
    })
}

#[cfg(test)]
pub(super) fn test_field(ctx: &egui::Context, label: Text) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique("property-test-field").with(label.plain())))
}

#[cfg(test)]
pub(super) fn remember_test_field(ui: &egui::Ui, label: Text, id: egui::Id) {
    ui.data_mut(|data| {
        data.insert_temp(
            egui::Id::unique("property-test-field").with(label.plain()),
            id,
        )
    });
}
