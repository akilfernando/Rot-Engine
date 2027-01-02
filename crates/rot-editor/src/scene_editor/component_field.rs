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

fn text_input_id(widget: egui::Id) -> egui::Id {
    widget.with("property-input")
}

/// A color button that leaves the value alone until the user picks a color:
/// egui's own writes it back a little rounded each time it is drawn, which the
/// Inspector takes for an edit.
pub(super) fn rgba(ui: &mut egui::Ui, value: &mut [f32; 4]) -> egui::Response {
    let mut shown = *value;
    let response = ui.color_edit_button_rgba_unmultiplied(&mut shown);
    if response.changed() {
        *value = shown;
    }
    response
}

/// As [`rgba`], for a color without opacity.
pub(super) fn rgb(ui: &mut egui::Ui, value: &mut [f32; 3]) -> egui::Response {
    let mut shown = *value;
    let response = ui.color_edit_button_rgb(&mut shown);
    if response.changed() {
        *value = shown;
    }
    response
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
    let state_id = text_input_id(id);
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
    } else if ui.memory(|memory| memory.has_focus(id)) {
        // A window can repaint while unfocused. The field still owns its
        // edit until egui transfers widget focus or the creator submits it.
        observe(
            ui.ctx(),
            response.id,
            Observed::Text {
                original: input.original.clone(),
                text: input.value.clone(),
            },
        );
        ui.data_mut(|data| data.insert_temp(state_id, input));
    }
    response
}

/// The Inspector object (and component card) whose fields are being drawn.
/// Unfinished typing is recoverable only inside this scope.
#[derive(Clone)]
struct DraftScope {
    owner: egui::Id,
    target_id: String,
    target_name: String,
    card_generation: Option<u64>,
    component: String,
}

fn scope_id() -> egui::Id {
    egui::Id::unique("recoverable-draft-scope")
}

fn observed_id() -> egui::Id {
    egui::Id::unique("recoverable-draft-field")
}

/// Restores the enclosing scope when the Inspector section ends.
pub(in crate::scene_editor) struct ScopeGuard {
    ctx: Option<egui::Context>,
    previous: Option<DraftScope>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        if let Some(ctx) = &self.ctx {
            ctx.data_mut(|data| match self.previous.take() {
                Some(previous) => {
                    data.insert_temp(scope_id(), previous);
                }
                None => data.remove::<DraftScope>(scope_id()),
            });
        }
    }
}

fn enter_scope(
    ui: &egui::Ui,
    next: impl FnOnce(Option<DraftScope>) -> Option<DraftScope>,
) -> ScopeGuard {
    // Only a focused field can hold unfinished typing.
    if ui.memory(|memory| memory.focused().is_none()) {
        return ScopeGuard {
            ctx: None,
            previous: None,
        };
    }
    let previous = ui.data(|data| data.get_temp::<DraftScope>(scope_id()));
    if let Some(scope) = next(previous.clone()) {
        ui.data_mut(|data| data.insert_temp(scope_id(), scope));
    }
    ScopeGuard {
        ctx: Some(ui.ctx().clone()),
        previous,
    }
}

/// Recovery may run after a document switch but before the next draw.
pub(in crate::scene_editor) fn draft_document(ui: &egui::Ui, owner: egui::Id) -> ScopeGuard {
    enter_scope(ui, |_| {
        Some(DraftScope {
            owner,
            target_id: String::new(),
            target_name: String::new(),
            card_generation: None,
            component: String::new(),
        })
    })
}

/// Mark the Inspector fields of one object until the guard drops.
pub(in crate::scene_editor) fn draft_object(ui: &egui::Ui, id: &str, name: &str) -> ScopeGuard {
    draft_object_part(ui, id, name, "")
}

/// An object scope for a field drawn outside any component card.
pub(in crate::scene_editor) fn draft_object_part(
    ui: &egui::Ui,
    id: &str,
    name: &str,
    part: &str,
) -> ScopeGuard {
    enter_scope(ui, |scope| {
        Some(DraftScope {
            owner: scope?.owner,
            target_id: id.to_owned(),
            target_name: name.to_owned(),
            card_generation: None,
            component: part.to_owned(),
        })
    })
}

/// Name the component card inside an object scope until the guard drops.
pub(in crate::scene_editor) fn draft_component(
    ui: &egui::Ui,
    card_generation: Option<u64>,
    heading: &str,
) -> ScopeGuard {
    enter_scope(ui, |scope| {
        scope.map(|scope| DraftScope {
            card_generation,
            component: heading.to_owned(),
            ..scope
        })
    })
}

#[derive(Clone)]
enum Observed {
    Text { original: String, text: String },
    Number(NumberSpec),
}

#[derive(Clone)]
struct ObservedField {
    widget: egui::Id,
    scope: DraftScope,
    field: String,
    kind: Observed,
}

fn observe(ctx: &egui::Context, widget: egui::Id, kind: Observed) {
    let Some(scope) = ctx.data(|data| data.get_temp::<DraftScope>(scope_id())) else {
        return;
    };
    if scope.target_id.is_empty() {
        return;
    }
    let field = ui_kit::row_label(ctx).unwrap_or_default();
    ctx.data_mut(|data| {
        data.insert_temp(
            observed_id(),
            ObservedField {
                widget,
                scope,
                field,
                kind,
            },
        )
    });
}

/// Unfinished typing in the focused Inspector field, if its text differs
/// from the value it would replace. Recovery records it but never applies it.
pub(in crate::scene_editor) struct UnfinishedField {
    pub target_id: String,
    pub target_name: String,
    pub card_generation: Option<u64>,
    pub component: String,
    pub field: String,
    pub text: String,
    pub original: String,
    /// `None` when the command that commits it does the checking.
    pub valid: Option<bool>,
}

pub(in crate::scene_editor) fn unfinished(
    ctx: &egui::Context,
    owner: egui::Id,
) -> Option<UnfinishedField> {
    let observed = ctx.data(|data| data.get_temp::<ObservedField>(observed_id()))?;
    if observed.scope.owner != owner || !ctx.memory(|memory| memory.has_focus(observed.widget)) {
        return None;
    }
    let (text, original, valid) = match observed.kind {
        Observed::Text { original, text } => (text, original, None),
        Observed::Number(spec) => {
            let (text, _) = number_text(ctx, observed.widget)?;
            let valid = (spec.parse)(&text, spec.current, spec.start, spec.end).is_some();
            (text, spec.original, Some(valid))
        }
    };
    (text != original).then_some(UnfinishedField {
        target_id: observed.scope.target_id,
        target_name: observed.scope.target_name,
        card_generation: observed.scope.card_generation,
        component: observed.scope.component,
        field: observed.field,
        text,
        original,
        valid,
    })
}

/// Close checks the widget buffer directly. Recovery also needs a single
/// target object, which shared Inspector fields do not have.
pub(super) fn needs_resolution_before_close(ctx: &egui::Context) -> bool {
    let Some(widget) = ctx.memory(|memory| memory.focused()) else {
        return false;
    };
    if let Some(input) = ctx.data(|data| data.get_temp::<Input<String>>(text_input_id(widget))) {
        return input.value != input.original;
    }
    let Some(spec) = ctx.data(|data| data.get_temp::<NumberSpec>(widget.with(NUMBER_SPEC))) else {
        return false;
    };
    // A numeric editor can hold newer text than its last recovery undo point.
    number_text(ctx, widget).is_some_and(|(text, in_flux)| in_flux || text != spec.original)
}

/// egui keeps a number field's typed text private. Its text editor records
/// the text as an undo point once typing pauses for a second, so recovery
/// sees the text as of the last pause.
fn number_text(ctx: &egui::Context, widget: egui::Id) -> Option<(String, bool)> {
    let mut undoer = egui::text_edit::TextEditState::load(ctx, widget)?.undoer();
    let in_flux = undoer.is_in_flux();
    if in_flux {
        ctx.request_repaint_after(std::time::Duration::from_millis(1100));
    }
    // Undo against a state no editor can hold returns the latest undo point.
    let probe = (egui::text::CCursorRange::default(), "\u{0}".to_owned());
    undoer.undo(&probe).map(|(_, text)| (text.clone(), in_flux))
}

// Check against the field's precision, just as Enter does. For example,
// the f32 lower bound for Mass is slightly greater than 0.001 as an f64.
fn parse_number<N: FieldNumber>(text: &str, current: f64, start: f64, end: f64) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .or_else(|| ui_kit::eval_number(text, Some(current)))
        .filter(|value| {
            value.is_finite()
                && if N::INTEGRAL {
                    value.fract() == 0.0 && (start..=end).contains(value)
                } else {
                    (start..=end).contains(&N::from_f64(*value).to_f64())
                }
        })
}

fn input_owner_id() -> egui::Id {
    egui::Id::unique("property-input-owner")
}

pub(super) fn remember_input(response: &egui::Response) {
    let ctx = &response.ctx;
    let id = response.id;
    // A number can still be in the field while its window is inactive.
    // Track the field for recovery. Only the active window owns shortcuts.
    if !ctx.memory(|memory| memory.has_focus(id)) {
        return;
    }
    if response.has_focus() {
        ctx.data_mut(|data| data.insert_temp(input_owner_id(), id));
    }
    if let Some(spec) = ctx.data(|data| data.get_temp::<NumberSpec>(id.with(NUMBER_SPEC))) {
        observe(ctx, id, Observed::Number(spec));
    }
}

const NUMBER_SPEC: &str = "recoverable-number";

/// What a focused number field accepts, for checking recovered text.
#[derive(Clone)]
struct NumberSpec {
    original: String,
    current: f64,
    start: f64,
    end: f64,
    parse: fn(&str, f64, f64, f64) -> Option<f64>,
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

/// Inspector fields whose dragged numbers show in the Scene view before
/// release. Windows and menus over the Inspector draw on other layers and
/// keep their numbers to themselves until release.
#[derive(Clone, Copy)]
struct Live {
    layer: egui::LayerId,
    dragged: bool,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            layer: egui::LayerId::background(),
            dragged: false,
        }
    }
}

fn live_id() -> egui::Id {
    egui::Id::unique("live-number-drag")
}

/// Until `end_live`, a dragged number writes its unfinished value into the
/// field on each frame. The caller puts the field back before the next one.
pub(super) fn begin_live(ui: &egui::Ui) {
    let live = Live {
        layer: ui.layer_id(),
        dragged: false,
    };
    ui.data_mut(|data| data.insert_temp(live_id(), live));
}

/// Whether a dragged number wrote its value since `begin_live`.
pub(super) fn end_live(ui: &egui::Ui) -> bool {
    ui.data_mut(|data| data.remove_temp::<Live>(live_id()))
        .is_some_and(|live| live.dragged)
}

/// Draw fields that hold their own state while a drag lasts, such as the
/// keys of a clip: their numbers change on release, inside `begin_live` too.
pub(super) fn on_release<R>(ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let live = ui.data_mut(|data| data.remove_temp::<Live>(live_id()));
    let result = draw(ui);
    if let Some(live) = live {
        ui.data_mut(|data| data.insert_temp(live_id(), live));
    }
    result
}

/// Write the unfinished `value` of a drag into `field`, when it may show.
fn write_live<N: FieldNumber>(ui: &egui::Ui, field: &mut N, value: N) {
    let layer = ui.layer_id();
    let live = ui.data_mut(|data| {
        let Some(mut live) = data.get_temp::<Live>(live_id()) else {
            return false;
        };
        if live.layer != layer {
            return false;
        }
        live.dragged = true;
        data.insert_temp(live_id(), live);
        true
    });
    if live {
        *field = value;
    }
}

fn drag_end_id() -> egui::Id {
    egui::Id::unique("ended-number-drag")
}

/// End the drag in progress without a release. A number dragged until now
/// keeps the value it had before.
pub(super) fn end_drag(ctx: &egui::Context) {
    ctx.stop_dragging();
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(drag_end_id(), frame));
}

fn drag_ended(ctx: &egui::Context) -> bool {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|data| data.get_temp::<u64>(drag_end_id())) == Some(frame)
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
        let stored = ui
            .data_mut(|data| data.remove_temp::<Input<N>>(state_id))
            .filter(|input| input.original == *value);
        let was_dragged = stored.is_some();
        let mut input = stored.unwrap_or(Input {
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
            // egui ends a drag on Escape before the field sees the key.
            || ((dragging || was_dragged) && escape)
            || (was_dragged && drag_ended(ui.ctx()));
        if cancelled {
            input.value = *value;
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
        crate::scene_editor::mark_field(ui, label.plain(), None, &response);
        #[cfg(test)]
        remember_test_field(ui, label, response.id);
        if !cancelled {
            if response.dragged() {
                write_live(ui, value, input.value);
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
    if ctx.memory(|memory| memory.has_focus(id)) {
        let spec = NumberSpec {
            original: N::from_f64(current).to_string(),
            current,
            start: range.start().to_f64(),
            end: range.end().to_f64(),
            parse: parse_number::<N>,
        };
        ctx.data_mut(|data| data.insert_temp(id.with(NUMBER_SPEC), spec));
    }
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
            let parsed = parse_number::<N>(
                text,
                current,
                accepted.start().to_f64(),
                accepted.end().to_f64(),
            );
            if parsed.is_none() {
                let message = limits_text(
                    bound::<N>(accepted.start().to_f64()),
                    bound::<N>(accepted.end().to_f64()),
                    N::INTEGRAL,
                );
                ctx.data_mut(|data| data.insert_temp(id.with(NUMBER_LIMITS), message));
            }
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
    let escape = (scrub.dragging || input.is_some())
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let cancelled = ui
        .data(|data| data.get_temp::<bool>(cancelled_id))
        .unwrap_or(false)
        || escape
        || (input.is_some() && drag_ended(ui.ctx()));
    if cancelled {
        ui.data_mut(|data| data.insert_temp(cancelled_id, scrub.dragging));
        return None;
    }
    // The field beside the letter takes its typed text in the frame the drag
    // starts, so the letter moves the value from the next one on.
    if scrub.dragging && ui.ctx().drag_started_id().is_some() {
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
        write_live(ui, value, candidate);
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
        match ui.data(|data| data.get_temp::<String>(response.id.with(NUMBER_LIMITS))) {
            Some(message) => {
                ui_kit::status_warning(ui, &message);
            }
            None => warn(ui, Text::ComponentInvalidNumber),
        }
    }
}

const NUMBER_LIMITS: &str = "number-limits";

/// Remember the limits of a number field that does not use `drag_value`,
/// so its refusal names them.
pub(super) fn remember_limits(ui: &egui::Ui, id: egui::Id, low: f64, high: f64, whole: bool) {
    let message = limits_text(bound::<f64>(low), bound::<f64>(high), whole);
    ui.data_mut(|data| data.insert_temp(id.with(NUMBER_LIMITS), message));
}

/// A limit as the creator would type it. Safety limits a normal project
/// never reaches (A12) are not limits worth naming.
fn bound<N: FieldNumber>(value: f64) -> Option<String> {
    (value.abs() < 1e9).then(|| N::from_f64(value).to_string())
}

/// "Enter 0 to 16." for a field that knows its limits, and
/// the general refusal for one that does not.
pub(super) fn limits_text(low: Option<String>, high: Option<String>, whole: bool) -> String {
    let key = match (&low, &high, whole) {
        (Some(_), Some(_), false) => Text::ComponentNumberRange,
        (Some(_), None, false) => Text::ComponentNumberAtLeast,
        (None, Some(_), false) => Text::ComponentNumberAtMost,
        (Some(_), Some(_), true) => Text::ComponentWholeNumberRange,
        (Some(_), None, true) => Text::ComponentWholeNumberAtLeast,
        (None, Some(_), true) => Text::ComponentWholeNumberAtMost,
        (None, None, _) => return Text::ComponentInvalidNumber.plain().into(),
    };
    let text = key
        .plain()
        .replace("{min}", low.as_deref().unwrap_or_default())
        .replace("{max}", high.as_deref().unwrap_or_default());
    if text.chars().count() <= 80 {
        text
    } else {
        Text::ComponentInvalidNumber.plain().into()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_protects_buffered_numeric_input_without_a_recovery_scope() {
        let ctx = egui::Context::default();
        let mut value = 1.0_f32;
        let paint = |value: &mut f32, events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    number(ui, value, Text::CameraNearClip, 0.01, 0.1..=10.0);
                },
            )
            .textures_delta
            .clear();
        };
        paint(&mut value, vec![]);
        let id = test_field(&ctx, Text::CameraNearClip).unwrap();
        ctx.memory_mut(|memory| memory.request_focus(id));
        paint(&mut value, vec![]);
        assert!(!needs_resolution_before_close(&ctx));

        paint(&mut value, vec![egui::Event::Text("5".into())]);
        assert!(unfinished(&ctx, egui::Id::NULL).is_none());
        assert_eq!(value, 1.0);
        assert!(needs_resolution_before_close(&ctx));

        paint(
            &mut value,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(value, 1.0);
        assert!(!needs_resolution_before_close(&ctx));
    }

    #[test]
    fn a_refusal_names_limits_a_creator_would_type_and_keeps_the_old_text_otherwise() {
        let text =
            |low: f64, high: f64, whole| limits_text(bound::<f32>(low), bound::<f32>(high), whole);
        assert_eq!(text(0.0, 16.0, false), "Enter 0 to 16.");
        assert_eq!(text(0.08, 1.0, false), "Enter 0.08 to 1.");
        let open_top = text(0.0, f64::from(f32::MAX), false);
        assert_eq!(open_top, "Enter 0 or more.");
        assert_eq!(text(-1e12, 5.0, false), "Enter 5 or less.");
        assert_eq!(text(1.0, 64.0, true), "Enter 1 to 64, no decimals.");
        let unbounded = text(f64::from(f32::MIN), f64::from(f32::MAX), false);
        assert_eq!(unbounded, "Enter a number in the allowed range.");
        assert_eq!(
            limits_text(Some("1".repeat(40)), Some("2".repeat(40)), false),
            "Enter a number in the allowed range."
        );
    }
}
