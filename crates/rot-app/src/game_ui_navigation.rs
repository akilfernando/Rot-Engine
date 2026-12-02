//! Shared hit testing and focus for the editor Game view and packaged player.
use crate::{
    egui,
    game_ui::{resolve_rect, scroll_view},
};
use egui::{Pos2, Rect, Vec2};
use rot_scene::{
    game_ui::{ButtonEntry, UiFillDirection, UiFrame, UiInput, UiInputField, UiSession, UiSlider},
    input::{GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame},
};
use std::collections::{HashMap, HashSet, VecDeque};

/// Whether an input field has the keyboard in this pass. True for the frame
/// that recorded it and the next, so a reader that runs earlier in a pass
/// than the Game UI still sees it.
pub(crate) fn text_captured(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<u64>(capture_id()))
        .is_some_and(|frame| ctx.cumulative_frame_nr() <= frame + 1)
}

fn capture_id() -> egui::Id {
    egui::Id::unique("rot-game-ui-text-capture")
}

#[derive(Clone)]
struct Hit {
    owner: String,
    canvas: usize,
    rect: Rect,
    enabled: bool,
    /// A slider's settings, the value it shows and its whole track.
    slider: Option<(UiSlider, f32, Rect)>,
    /// An input field's settings and the text the runtime shows for it.
    input: Option<(UiInputField, String)>,
    /// Whether a toggle shows as on.
    toggle: Option<bool>,
    /// The whole rect, before any clipping: where focus navigation aims.
    full: Rect,
    /// The scrolling group that clips this control, as an index into the views.
    view: Option<usize>,
}

/// A scrolling group on screen this frame.
struct View {
    id: String,
    viewport: Rect,
    horizontal: bool,
    /// The farthest it scrolls, in reference units.
    limit: f32,
    /// Pixels per reference unit.
    scale: f32,
}

/// What a player is typing into the focused input field. The local text is
/// shown at once; the runtime catches up a frame or more later.
struct Typing {
    owner: String,
    text: String,
    /// Texts sent to the runtime that it has not shown yet, oldest first.
    sent: VecDeque<String>,
    /// The runtime's text when last looked at.
    seen: String,
}

impl Hit {
    /// The value under a pointer position along the slider's direction.
    fn value_at(&self, pos: Pos2) -> Option<f32> {
        let (slider, _, track) = self.slider.as_ref()?;
        let across = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
        let down = ((pos.y - track.top()) / track.height().max(1.0)).clamp(0.0, 1.0);
        let fraction = match slider.direction {
            UiFillDirection::Right => across,
            UiFillDirection::Left => 1.0 - across,
            UiFillDirection::Down => down,
            UiFillDirection::Up => 1.0 - down,
        };
        Some(slider.clamp(slider.min_value + fraction * (slider.max_value - slider.min_value)))
    }

    /// The value one step along `direction`, when that is the slider's axis.
    fn stepped(&self, direction: Direction) -> Option<f32> {
        let (slider, value, _) = self.slider.as_ref()?;
        let sign = match (slider.direction, direction) {
            (UiFillDirection::Right, Direction::Right)
            | (UiFillDirection::Left, Direction::Left)
            | (UiFillDirection::Up, Direction::Up)
            | (UiFillDirection::Down, Direction::Down) => 1.0,
            (UiFillDirection::Right, Direction::Left)
            | (UiFillDirection::Left, Direction::Right)
            | (UiFillDirection::Up, Direction::Down)
            | (UiFillDirection::Down, Direction::Up) => -1.0,
            _ => return None,
        };
        Some(slider.clamp(value + sign * slider.step()))
    }
}

#[derive(Default)]
pub struct GameUiNavigation {
    hits: Vec<Hit>,
    rows: Vec<Rect>,
    canvases: HashSet<String>,
    focus: Option<String>,
    previous_request: Option<u64>,
    pointer_mode: bool,
    hover: Option<String>,
    pressed: Option<String>,
    pointer_owned: bool,
    submit_key: bool,
    submit_pad: bool,
    axes: [f32; 2],
    direction: Option<Direction>,
    last_frame: Option<u64>,
    typing: Option<Typing>,
    /// Scroll position per scrolling group, in reference units.
    scroll: HashMap<String, f32>,
    views: Vec<View>,
    /// Per row: the index of the view its children scroll in.
    row_views: Vec<Option<usize>>,
    /// The focus the views were last scrolled to show.
    shown_focus: Option<String>,
}

#[derive(Default)]
pub struct GameUiInput {
    pub events: Vec<UiInput>,
    pub pointer: bool,
    pub keyboard: bool,
    /// An input field has the keyboard: keys are text, not gameplay.
    pub text_capture: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    fn vector(self) -> Vec2 {
        match self {
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
            Self::Up => Vec2::new(0.0, -1.0),
            Self::Down => Vec2::new(0.0, 1.0),
        }
    }
}

impl GameUiNavigation {
    pub fn owns_pointer(&self) -> bool {
        self.pointer_owned
    }

    pub fn hide_buttons(&mut self) {
        self.hits.clear();
        self.canvases.clear();
        self.focus = None;
        self.hover = None;
        self.pointer_mode = false;
    }

    pub fn cancel_input(&mut self) {
        self.pressed = None;
        self.pointer_owned = false;
        self.submit_key = false;
        self.submit_pad = false;
        self.hover = None;
        self.axes = [0.0; 2];
        self.direction = None;
    }

    /// How far a scrolling group has scrolled, in reference units.
    pub(crate) fn scroll_position(&self, id: &str) -> f32 {
        self.scroll.get(id).copied().unwrap_or(0.0)
    }

    /// Scroll a group by an amount in reference units, within its range.
    fn scroll_by(&mut self, view: usize, amount: f32) {
        let view = &self.views[view];
        let position = (self.scroll_position(&view.id) + amount).clamp(0.0, view.limit);
        self.scroll.insert(view.id.clone(), position);
    }

    /// When focus has moved to a control outside its viewport, scroll just
    /// far enough to show it. The rects follow on the next frame.
    fn show_focus(&mut self) {
        if self.shown_focus == self.focus {
            return;
        }
        self.shown_focus = self.focus.clone();
        let Some((full, index)) = self.focus.as_deref().and_then(|owner| {
            let hit = self.hits.iter().find(|hit| hit.owner == owner)?;
            Some((hit.full, hit.view?))
        }) else {
            return;
        };
        let view = &self.views[index];
        let (low, high, from, to) = if view.horizontal {
            (
                full.left(),
                full.right(),
                view.viewport.left(),
                view.viewport.right(),
            )
        } else {
            (
                full.top(),
                full.bottom(),
                view.viewport.top(),
                view.viewport.bottom(),
            )
        };
        let amount = if low < from {
            low - from
        } else if high > to {
            high - to
        } else {
            return;
        };
        self.scroll_by(index, amount / view.scale);
    }

    /// The text an input field shows now: what is being typed, when it has
    /// the keyboard.
    pub(crate) fn input_text(&self, owner: &str) -> Option<&str> {
        self.typing
            .as_ref()
            .filter(|typing| typing.owner == owner)
            .map(|typing| typing.text.as_str())
    }

    /// Whether this input field takes what is typed.
    pub(crate) fn typing_into(&self, button: &ButtonEntry) -> bool {
        self.typing
            .as_ref()
            .is_some_and(|typing| typing.owner == button.owner)
    }

    /// The focused, enabled input field.
    fn field(&self) -> Option<(&str, &UiInputField)> {
        let owner = self.focus.as_deref()?;
        let hit = self
            .hits
            .iter()
            .find(|hit| hit.enabled && hit.owner == owner)?;
        Some((owner, &hit.input.as_ref()?.0))
    }

    /// Keep the typed text for the focused field in step with the runtime:
    /// its echoes of what was sent are expected, any other change is a
    /// script's and replaces the typed text.
    fn sync_typing(&mut self) {
        let shown = self.focus.as_deref().and_then(|owner| {
            let hit = self
                .hits
                .iter()
                .find(|hit| hit.enabled && hit.owner == owner)?;
            Some((owner.to_owned(), hit.input.as_ref()?.1.clone()))
        });
        let Some((owner, shown)) = shown else {
            self.typing = None;
            return;
        };
        match &mut self.typing {
            Some(typing) if typing.owner == owner => {
                if shown != typing.seen {
                    if let Some(index) = typing.sent.iter().position(|sent| *sent == shown) {
                        typing.sent.drain(..=index);
                    } else {
                        typing.sent.clear();
                        typing.text = shown.clone();
                    }
                    typing.seen = shown;
                }
            }
            _ => {
                self.typing = Some(Typing {
                    owner,
                    text: shown.clone(),
                    sent: VecDeque::new(),
                    seen: shown,
                });
            }
        }
    }

    /// Replace the typed text, show it at once and tell the runtime.
    fn set_text(&mut self, text: String, input: &mut GameUiInput) {
        if let Some(typing) = self.typing.as_mut().filter(|typing| typing.text != text) {
            typing.text = text.clone();
            typing.sent.push_back(text.clone());
            input
                .events
                .push(UiInput::TextChanged(typing.owner.clone(), text));
        }
    }

    pub(crate) fn focused(&self, button: &ButtonEntry) -> bool {
        !self.pointer_mode && self.focus.as_deref() == Some(&button.owner)
    }

    pub(crate) fn tint(&self, frame: &UiFrame, button: &ButtonEntry) -> [f32; 4] {
        if !frame.interactable(button) {
            button.style.disabled
        } else if self.pressed.as_deref() == Some(&button.owner)
            || (self.submit_key || self.submit_pad) && self.focused(button)
        {
            button.style.pressed
        } else if self.pointer_mode && self.hover.as_deref() == Some(&button.owner)
            || self.focused(button)
        {
            button.style.highlighted
        } else {
            button.style.normal
        }
    }

    fn layout(&mut self, frame: Option<&UiFrame>, screen: Rect, clip: Rect, session: &UiSession) {
        self.hits.clear();
        self.views.clear();
        let mut canvases = HashSet::new();
        let mut newly_enabled = None;
        if let Some(frame) = frame.filter(|frame| frame.plan.has_buttons) {
            for layer in &frame.plan.layers {
                self.rows.clear();
                self.row_views.clear();
                let scale = screen.height() / layer.reference_height;
                let mut first = None;
                for row in &layer.rows {
                    let parent = row.parent.map_or(screen, |index| self.rows[index]);
                    let mut rect = row
                        .rect
                        .as_ref()
                        .map_or(parent, |rect| resolve_rect(parent, rect, scale));
                    // A scrolling parent shifts this row.
                    if let Some(scroll) = row
                        .parent
                        .and_then(|index| layer.rows[index].scroll.as_ref())
                    {
                        let position = self.scroll_position(&scroll.id);
                        rect = rect.translate(scroll_view(scroll, parent, scale, position).1);
                    }
                    self.rows.push(rect);
                    // The nearest scrolling row above clips it.
                    let view = row.clip.and_then(|index| self.row_views[index]);
                    self.row_views.push(row.scroll.as_ref().map(|scroll| {
                        let (viewport, _, limit) = scroll_view(scroll, rect, scale, 0.0);
                        let viewport = view.map_or(viewport, |outer| {
                            viewport.intersect(self.views[outer].viewport)
                        });
                        self.views.push(View {
                            id: scroll.id.clone(),
                            viewport: viewport.intersect(clip),
                            horizontal: scroll.horizontal,
                            limit,
                            scale,
                        });
                        self.views.len() - 1
                    }));
                    let Some(button) = &row.button else {
                        continue;
                    };
                    let track = rect;
                    let full = rect;
                    let mut rect = rect.intersect(clip);
                    if let Some(view) = view {
                        rect = rect.intersect(self.views[view].viewport);
                    }
                    // A control scrolled out of view cannot be clicked, but
                    // focus can still move to it and bring it into view.
                    if !rect.is_positive() && view.is_none() {
                        continue;
                    }
                    let enabled = frame.interactable(button);
                    if enabled && first.is_none() {
                        first = Some(button.owner.clone());
                    }
                    self.hits.push(Hit {
                        owner: button.owner.clone(),
                        canvas: layer.order,
                        rect,
                        enabled,
                        slider: button.slider.as_ref().map(|slider| {
                            let value = frame.slider_value(button).unwrap_or(slider.value);
                            (slider.clone(), value, track)
                        }),
                        input: button.input.as_ref().map(|field| {
                            let text = frame.input_text(button).unwrap_or(&field.text);
                            (field.clone(), text.to_owned())
                        }),
                        toggle: frame.toggle_on(button),
                        full,
                        view,
                    });
                }
                canvases.insert(layer.canvas.clone());
                if let Some(first) = first.filter(|_| !self.canvases.contains(&layer.canvas)) {
                    newly_enabled = Some(first);
                }
            }
        }
        self.canvases = canvases;
        if let Some(owner) = newly_enabled {
            self.focus = Some(owner);
            self.pointer_mode = false;
        }
        if let Some((revision, owner)) = &session.focus {
            if self.previous_request != Some(*revision) {
                self.previous_request = Some(*revision);
                if self.valid(owner) {
                    self.focus = Some(owner.clone());
                    self.pointer_mode = false;
                }
            }
        }
        if !self.focus.as_deref().is_some_and(|owner| self.valid(owner)) {
            self.focus = self
                .hits
                .iter()
                .find(|row| row.enabled)
                .map(|row| row.owner.clone());
        }
        if !self
            .pressed
            .as_deref()
            .is_some_and(|owner| self.valid(owner))
        {
            self.pressed = None;
        }
        if !self.hover.as_deref().is_some_and(|owner| self.valid(owner)) {
            self.hover = None;
        }
        self.sync_typing();
        self.show_focus();
    }

    fn valid(&self, owner: &str) -> bool {
        self.hits
            .iter()
            .any(|hit| hit.enabled && hit.owner == owner)
    }

    fn hit(&self, p: Pos2) -> Option<&Hit> {
        self.hits.iter().rev().find(|hit| hit.rect.contains(p))
    }

    /// An arrow, D-pad or stick press: change the focused slider along its
    /// axis, otherwise move focus.
    fn direct(&mut self, direction: Direction, input: &mut GameUiInput) {
        let focused = self
            .hits
            .iter()
            .find(|hit| hit.enabled && self.focus.as_deref() == Some(&hit.owner));
        if let Some((hit, value)) = focused.and_then(|hit| Some((hit, hit.stepped(direction)?))) {
            self.pointer_mode = false;
            self.set_slider(hit.owner.clone(), value, input);
        } else {
            self.navigate(direction);
        }
    }

    /// Report a slider's new value once, and show it until the runtime answers.
    fn set_slider(&mut self, owner: String, value: f32, input: &mut GameUiInput) {
        if let Some(hit) = self.hits.iter_mut().find(|hit| hit.owner == owner) {
            if let Some((_, shown, _)) = &mut hit.slider {
                if *shown == value {
                    return;
                }
                *shown = value;
            }
        }
        input.events.push(UiInput::ValueChanged(owner, value));
    }

    fn navigate(&mut self, direction: Direction) {
        self.pointer_mode = false;
        let Some(current) = self
            .hits
            .iter()
            .find(|hit| self.focus.as_deref() == Some(&hit.owner))
        else {
            return;
        };
        let center = current.full.center();
        if let Some(next) = self
            .hits
            .iter()
            .filter(|other| {
                other.enabled && (other.full.center() - center).dot(direction.vector()) > 0.5
            })
            .min_by(|a, b| {
                (a.full.center() - center)
                    .length_sq()
                    .total_cmp(&(b.full.center() - center).length_sq())
            })
        {
            self.focus = Some(next.owner.clone());
        }
    }

    fn tab(&mut self, reverse: bool) {
        self.pointer_mode = false;
        let mut ordered: Vec<_> = self.hits.iter().filter(|hit| hit.enabled).collect();
        ordered.sort_by_key(|hit| hit.canvas);
        if ordered.is_empty() {
            return;
        }
        let index = ordered
            .iter()
            .position(|hit| self.focus.as_deref() == Some(&hit.owner));
        let next = match (index, reverse) {
            (Some(index), false) => (index + 1) % ordered.len(),
            (Some(index), true) => (index + ordered.len() - 1) % ordered.len(),
            (None, false) => 0,
            (None, true) => ordered.len() - 1,
        };
        self.focus = Some(ordered[next].owner.clone());
    }

    fn submit(&mut self, input: &mut GameUiInput) {
        self.pointer_mode = false;
        if let Some(owner) = self.focus.as_ref().filter(|owner| self.valid(owner)) {
            // Enter, Space and South do nothing on a slider; an input field
            // handles its own keys.
            if !self
                .hits
                .iter()
                .any(|hit| hit.owner == *owner && (hit.slider.is_some() || hit.input.is_some()))
            {
                let owner = owner.clone();
                self.activate(owner, input);
            }
        }
    }

    /// What activating a control reports: a toggle flips, a button clicks.
    /// The toggle shows its new state until the runtime answers.
    fn activate(&mut self, owner: String, input: &mut GameUiInput) {
        let toggle = self
            .hits
            .iter_mut()
            .find(|hit| hit.owner == owner)
            .and_then(|hit| hit.toggle.as_mut());
        input.events.push(match toggle {
            Some(shown) => {
                *shown = !*shown;
                UiInput::ValueChanged(owner, f32::from(u8::from(*shown)))
            }
            None => UiInput::Click(owner),
        });
    }

    /// Consumed physical events are removed before the native gameplay input
    /// latch reads this pass. Mouse press and release share one owner.
    #[allow(clippy::too_many_arguments)]
    pub fn interact(
        &mut self,
        ui: &mut egui::Ui,
        screen: Rect,
        frame: Option<&UiFrame>,
        session: &UiSession,
        pad: Option<&mut GamepadFrame>,
        keyboard: bool,
        pointer: bool,
        capture_binding: bool,
    ) -> GameUiInput {
        let ctx = ui.ctx().clone();
        self.layout(frame, screen, screen.intersect(ui.clip_rect()), session);
        if self.last_frame == Some(ctx.cumulative_frame_nr()) {
            return GameUiInput {
                pointer: self.pointer_owned,
                ..Default::default()
            };
        }
        self.last_frame = Some(ctx.cumulative_frame_nr());
        if !pointer {
            self.pressed = None;
            self.pointer_owned = false;
            self.hover = None;
        }
        let mut result = GameUiInput::default();
        if capture_binding {
            if keyboard
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                result.events.push(UiInput::CancelCapture);
                result.keyboard = true;
            }
            return result;
        }
        ctx.input_mut(|input| {
            let hover = input.pointer.hover_pos();
            input.events.retain(|event| {
                match *event {
                    // The wheel scrolls the innermost list under the pointer.
                    egui::Event::MouseWheel { unit, delta, .. } if pointer => {
                        let target = hover.and_then(|pos| {
                            self.views
                                .iter()
                                .rposition(|view| view.limit > 0.0 && view.viewport.contains(pos))
                        });
                        if let Some(index) = target {
                            let view = &self.views[index];
                            let along = if view.horizontal && delta.x != 0.0 {
                                delta.x
                            } else {
                                delta.y
                            };
                            let pixels = match unit {
                                egui::MouseWheelUnit::Point => along,
                                egui::MouseWheelUnit::Line => along * 40.0,
                                egui::MouseWheelUnit::Page => {
                                    along
                                        * if view.horizontal {
                                            view.viewport.width()
                                        } else {
                                            view.viewport.height()
                                        }
                                }
                            };
                            // Wheel up shows what is above.
                            self.scroll_by(index, -pixels / view.scale);
                            result.pointer = true;
                            return false;
                        }
                    }
                    egui::Event::PointerMoved(pos) if pointer => {
                        self.hover = self
                            .hit(pos)
                            .filter(|hit| hit.enabled)
                            .map(|hit| hit.owner.clone());
                        self.pointer_mode = self.hover.is_some() || self.pointer_owned;
                        // Dragging a pressed slider follows the pointer anywhere.
                        let dragged = self.pressed.as_ref().and_then(|owner| {
                            let hit = self.hits.iter().find(|hit| hit.owner == *owner)?;
                            Some((owner.clone(), hit.value_at(pos)?))
                        });
                        if let Some((owner, value)) = dragged {
                            self.set_slider(owner, value, &mut result);
                        }
                    }
                    egui::Event::PointerGone => {
                        self.hover = None;
                        self.pointer_mode = self.pointer_owned;
                    }
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        ..
                    } if pointer => {
                        if pressed {
                            if let Some(hit) = self.hit(pos) {
                                let owner = hit.enabled.then(|| hit.owner.clone());
                                let start = owner.clone().zip(hit.value_at(pos));
                                if let Some((owner, value)) = start {
                                    self.set_slider(owner, value, &mut result);
                                }
                                self.pointer_owned = true;
                                self.pointer_mode = true;
                                self.focus = owner.clone().or_else(|| self.focus.clone());
                                self.pressed = owner;
                                result.pointer = true;
                                return false;
                            }
                        } else if self.pointer_owned {
                            self.pointer_owned = false;
                            let pressed = self.pressed.take();
                            if self
                                .hit(pos)
                                .filter(|hit| {
                                    hit.enabled && hit.slider.is_none() && hit.input.is_none()
                                })
                                .is_some_and(|hit| pressed.as_deref() == Some(&hit.owner))
                            {
                                self.activate(pressed.expect("hit was pressed"), &mut result);
                            }
                            result.pointer = true;
                            return false;
                        }
                    }
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed,
                        repeat,
                        modifiers,
                        ..
                    } if keyboard && session.menu_enabled && modifiers == egui::Modifiers::NONE => {
                        if pressed && !repeat {
                            result.events.push(UiInput::Menu);
                        }
                        result.keyboard = true;
                        return false;
                    }
                    // An input field with the keyboard takes what is typed.
                    egui::Event::Text(ref typed) if keyboard && self.field().is_some() => {
                        let next = self
                            .field()
                            .zip(self.typing.as_ref())
                            .map(|((_, field), typing)| field.typed(&typing.text, typed));
                        if let Some(next) = next {
                            self.set_text(next, &mut result);
                        }
                        result.keyboard = true;
                        return false;
                    }
                    // Its keys are text, not gameplay: Backspace deletes, Enter
                    // submits, Up, Down and Tab still move focus, and every
                    // other key without Ctrl, Alt or Command stops here.
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat,
                        modifiers,
                        ..
                    } if keyboard
                        && self.field().is_some()
                        && !(modifiers.ctrl || modifiers.alt || modifiers.command)
                        && !matches!(
                            key,
                            egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::Tab
                        ) =>
                    {
                        if pressed && key == egui::Key::Backspace {
                            let next = self.typing.as_ref().map(|typing| {
                                let mut text = typing.text.clone();
                                text.pop();
                                text
                            });
                            if let Some(next) = next {
                                self.set_text(next, &mut result);
                            }
                        } else if pressed && !repeat && key == egui::Key::Enter {
                            if let Some((owner, _)) = self.field() {
                                result.events.push(UiInput::Submit(owner.to_owned()));
                            }
                        }
                        result.keyboard = true;
                        return false;
                    }
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat,
                        modifiers,
                        ..
                    } if keyboard
                        && self.focus.is_some()
                        && (modifiers == egui::Modifiers::NONE
                            || key == egui::Key::Tab && modifiers == egui::Modifiers::SHIFT) =>
                    {
                        let dir = match key {
                            egui::Key::ArrowLeft => Some(Direction::Left),
                            egui::Key::ArrowRight => Some(Direction::Right),
                            egui::Key::ArrowUp => Some(Direction::Up),
                            egui::Key::ArrowDown => Some(Direction::Down),
                            _ => None,
                        };
                        if let Some(dir) = dir {
                            if pressed {
                                self.direct(dir, &mut result);
                            }
                        } else if key == egui::Key::Tab {
                            if pressed {
                                self.tab(modifiers.shift);
                            }
                        } else if matches!(key, egui::Key::Space | egui::Key::Enter) {
                            self.submit_key = pressed;
                            if pressed && !repeat {
                                self.submit(&mut result);
                            }
                        } else {
                            return true;
                        }
                        result.keyboard = true;
                        return false;
                    }
                    _ => {}
                }
                true
            });
        });
        if let Some(pad) = pad.filter(|_| keyboard) {
            if pad.device_changed || !pad.connected {
                self.axes = [0.0; 2];
                self.direction = None;
                self.submit_pad = false;
            }
            pad.events.retain(|event| match *event {
                GamepadEvent::Button(GamepadButton::Start, pressed) if session.menu_enabled => {
                    if pressed {
                        result.events.push(UiInput::Menu);
                    }
                    false
                }
                GamepadEvent::Button(button, pressed) if self.focus.is_some() => {
                    let dir = match button {
                        GamepadButton::DpadLeft => Direction::Left,
                        GamepadButton::DpadRight => Direction::Right,
                        GamepadButton::DpadUp => Direction::Up,
                        GamepadButton::DpadDown => Direction::Down,
                        GamepadButton::South => {
                            self.submit_pad = pressed;
                            if pressed {
                                self.submit(&mut result);
                            }
                            return false;
                        }
                        _ => return true,
                    };
                    if pressed {
                        self.direct(dir, &mut result);
                    }
                    false
                }
                GamepadEvent::Axis(axis @ (GamepadAxis::LeftX | GamepadAxis::LeftY), value)
                    if self.focus.is_some() =>
                {
                    let index = usize::from(axis == GamepadAxis::LeftY);
                    self.axes[index] = value;
                    let [x, y] = self.axes;
                    let direction = if x.abs().max(y.abs()) < 0.55 {
                        None
                    } else if x.abs() >= y.abs() {
                        Some(if x > 0.0 {
                            Direction::Right
                        } else {
                            Direction::Left
                        })
                    } else {
                        Some(if y > 0.0 {
                            Direction::Up
                        } else {
                            Direction::Down
                        })
                    };
                    if direction != self.direction {
                        if let Some(direction) = direction {
                            self.direct(direction, &mut result);
                        }
                        self.direction = direction;
                    }
                    false
                }
                _ => true,
            });
        }
        result.pointer |= self.pointer_owned;
        // Focus may have moved this frame: typing follows it at once.
        self.sync_typing();
        result.text_capture = keyboard && self.field().is_some();
        if result.text_capture {
            // Gameplay input reads this: typing must not drive the game.
            let frame = ctx.cumulative_frame_nr();
            ctx.data_mut(|data| data.insert_temp(capture_id(), frame));
        }
        if result.keyboard {
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::game_ui::{UiButton, UiDrawPlan, UiLayer, UiRect, UiRow, UiSlider};
    use rot_scene::input::{ActionKind, InputKey, KeyEventAccumulator, MouseButton};
    use std::sync::Arc;

    fn grid() -> UiFrame {
        let rows = [
            ("top-left", [-94.0, 27.0], true),
            ("top-right", [6.0, 27.0], true),
            ("bottom-left", [-94.0, -69.0], true),
            ("bottom-right", [6.0, -69.0], true),
        ]
        .into_iter()
        .map(|(owner, lower, interactable)| UiRow {
            owner_index: 0,
            layout_controlled: false,
            scroll: None,
            clip: None,
            parent: None,
            rect: Some(UiRect {
                offset_min: lower,
                offset_max: [lower[0] + 88.0, lower[1] + 42.0],
                ..UiRect::default()
            }),
            elements: Vec::new(),
            button: Some(ButtonEntry {
                id: format!("{owner}-button"),
                owner: owner.into(),
                style: UiButton {
                    interactable,
                    ..UiButton::default()
                },
                slider: None,
                input: None,
                toggle: None,
            }),
        })
        .collect();
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    canvas: "test-menu".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
        }
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn pass(
        ctx: &egui::Context,
        nav: &mut GameUiNavigation,
        frame: &UiFrame,
        events: Vec<egui::Event>,
        mut pad: Option<&mut GamepadFrame>,
    ) -> (GameUiInput, rot_scene::input::NativeInputFrame) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        let mut input = None;
        let mut native = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                input = Some(nav.interact(
                    ui,
                    screen,
                    Some(frame),
                    &UiSession::default(),
                    pad.as_deref_mut(),
                    true,
                    true,
                    false,
                ));
                native = Some(crate::NativeActionInput::default().frame(ui.ctx(), Some(screen)));
            },
        );
        output.textures_delta.clear();
        (input.unwrap(), native.unwrap())
    }

    #[test]
    fn a_layout_group_column_resolves_to_pixels_and_takes_focus_in_order() {
        use rot_scene::game_ui::UiLayout;
        // A 120 by 160 panel centred on a 200 by 200 screen, one reference
        // unit per pixel, holding three 30-high buttons.
        let panel = UiRect {
            offset_min: [-60.0, -80.0],
            offset_max: [60.0, 80.0],
            ..UiRect::default()
        };
        let layout = UiLayout {
            spacing: 10.0,
            padding: [10.0, 20.0, 10.0, 0.0],
            ..UiLayout::default()
        };
        let mut rows = vec![UiRow {
            owner_index: 0,
            layout_controlled: false,
            scroll: None,
            clip: None,
            parent: None,
            rect: Some(panel),
            elements: Vec::new(),
            button: None,
        }];
        let mut offset = 0.0;
        for owner in ["resume", "options", "quit"] {
            let own = UiRect {
                offset_min: [0.0, 0.0],
                offset_max: [50.0, 30.0],
                ..UiRect::default()
            };
            let (rect, next) = layout.place(offset, &own);
            offset = next;
            rows.push(UiRow {
                owner_index: 0,
                layout_controlled: false,
                scroll: None,
                clip: None,
                parent: Some(0),
                rect: Some(rect),
                elements: Vec::new(),
                button: Some(ButtonEntry {
                    id: format!("{owner}-button"),
                    owner: owner.into(),
                    style: UiButton::default(),
                    slider: None,
                    input: None,
                    toggle: None,
                }),
            });
        }
        let frame = UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    canvas: "menu".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
        };
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        let rects: Vec<_> = nav
            .hits
            .iter()
            .map(|hit| (hit.owner.as_str(), hit.rect))
            .collect();
        // The panel spans x 40..160 and y 20..180; buttons fill its padded
        // width and stack down from 20 below its top.
        let slot =
            |top: f32| Rect::from_min_max(Pos2::new(50.0, top), Pos2::new(150.0, top + 30.0));
        assert_eq!(
            rects,
            [
                ("resume", slot(40.0)),
                ("options", slot(80.0)),
                ("quit", slot(120.0))
            ]
        );
        for expected in ["options", "quit"] {
            pass(
                &ctx,
                &mut nav,
                &frame,
                vec![key(egui::Key::ArrowDown)],
                None,
            );
            assert_eq!(nav.focus.as_deref(), Some(expected));
        }
        pass(&ctx, &mut nav, &frame, vec![key(egui::Key::ArrowUp)], None);
        assert_eq!(nav.focus.as_deref(), Some("options"));
    }

    #[test]
    fn focus_moves_in_all_directions_and_skips_a_disabled_button() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = grid();
        for (direction, expected) in [
            (egui::Key::ArrowRight, "top-right"),
            (egui::Key::ArrowDown, "bottom-right"),
            (egui::Key::ArrowLeft, "bottom-left"),
            (egui::Key::ArrowUp, "top-left"),
        ] {
            pass(&ctx, &mut nav, &frame, vec![key(direction)], None);
            assert_eq!(nav.focus.as_deref(), Some(expected));
        }
        Arc::make_mut(&mut frame.overrides).insert(
            "top-right-button".into(),
            rot_scene::game_ui::UiOverride {
                interactable: Some(false),
                ..Default::default()
            },
        );
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowRight)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("bottom-right"));
        pass(&ctx, &mut nav, &frame, vec![key(egui::Key::Tab)], None);
        assert_eq!(nav.focus.as_deref(), Some("top-left"));
    }

    #[test]
    fn pad_activation_and_pointer_gesture_are_consumed_before_the_gameplay_latch() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = grid();
        let mut pad = GamepadFrame {
            connected: true,
            events: vec![
                GamepadEvent::Button(GamepadButton::DpadRight, true),
                GamepadEvent::Button(GamepadButton::South, true),
            ],
            ..Default::default()
        };
        let (pad_input, _) = pass(&ctx, &mut nav, &frame, Vec::new(), Some(&mut pad));
        assert_eq!(pad_input.events, [UiInput::Click("top-right".into())]);
        assert!(pad.events.is_empty());

        let mouse = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(50.0, 55.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (down, gameplay_down) = pass(&ctx, &mut nav, &frame, vec![mouse(true)], None);
        let (up, gameplay_up) = pass(&ctx, &mut nav, &frame, vec![mouse(false)], None);
        assert!(down.pointer && up.pointer && down.events.is_empty());
        assert_eq!(up.events, [UiInput::Click("top-left".into())]);
        let mut actions = KeyEventAccumulator::new(
            [(
                "attack".into(),
                rot_scene::input::ActionDefinition {
                    label: None,
                    kind: ActionKind::Button {
                        keys: vec![InputKey::Space],
                        mouse_buttons: vec![MouseButton::Left],
                        gamepad_buttons: vec![GamepadButton::South],
                    },
                },
            )]
            .into(),
        )
        .unwrap();
        actions.native_frame(&gameplay_down);
        actions.native_frame(&gameplay_up);
        actions.gamepad_frame(&pad);
        assert_eq!(
            actions.take_snapshot().into_frame().0["attack"],
            rot_scene::input::ActionValue::Button(rot_scene::input::ButtonState::default())
        );
    }

    /// A toggle in the middle of a 200 by 200 screen with a Back button below.
    fn toggle_frame(interactable: bool) -> UiFrame {
        use rot_scene::game_ui::UiToggle;
        let row = |owner: &str, lower: [f32; 2], upper: [f32; 2], toggle: Option<UiToggle>| UiRow {
            owner_index: 0,
            layout_controlled: false,
            scroll: None,
            clip: None,
            parent: None,
            rect: Some(UiRect {
                offset_min: lower,
                offset_max: upper,
                ..UiRect::default()
            }),
            elements: Vec::new(),
            button: Some(ButtonEntry {
                id: format!("{owner}-control"),
                owner: owner.into(),
                style: UiButton {
                    interactable: toggle.is_none() || interactable,
                    ..UiButton::default()
                },
                slider: None,
                input: None,
                toggle,
            }),
        };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    canvas: "settings".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        row(
                            "mute",
                            [-12.0, -12.0],
                            [12.0, 12.0],
                            Some(UiToggle::default()),
                        ),
                        row("back", [-40.0, -60.0], [40.0, -30.0], None),
                    ],
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
        }
    }

    #[test]
    fn activating_a_toggle_flips_it_and_reports_its_new_state() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = toggle_frame(true);
        let answer = |frame: &mut UiFrame, on: bool| {
            Arc::make_mut(&mut frame.overrides).insert(
                "mute-control".into(),
                rot_scene::game_ui::UiOverride {
                    value: Some(f32::from(u8::from(on))),
                    ..Default::default()
                },
            );
        };
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        nav.focus = Some("mute".into());
        // Enter turns it on; it reports a value, not a click.
        let (on, _) = pass(&ctx, &mut nav, &frame, vec![key(egui::Key::Enter)], None);
        assert_eq!(on.events, [changed("mute", 1.0)]);
        // Once the runtime shows it on, Space turns it off.
        answer(&mut frame, true);
        let (off, _) = pass(&ctx, &mut nav, &frame, vec![key(egui::Key::Space)], None);
        assert_eq!(off.events, [changed("mute", 0.0)]);
        // The gamepad's South button does the same.
        answer(&mut frame, false);
        let mut pad = GamepadFrame {
            connected: true,
            events: vec![GamepadEvent::Button(GamepadButton::South, true)],
            ..Default::default()
        };
        let (south, _) = pass(&ctx, &mut nav, &frame, Vec::new(), Some(&mut pad));
        assert_eq!(south.events, [changed("mute", 1.0)]);
        // A press and release on it flips it; a release elsewhere does not.
        let mouse = |pressed, y| egui::Event::PointerButton {
            pos: egui::pos2(100.0, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        pass(&ctx, &mut nav, &frame, vec![mouse(true, 100.0)], None);
        let (click, _) = pass(&ctx, &mut nav, &frame, vec![mouse(false, 100.0)], None);
        assert_eq!(click.events, [changed("mute", 1.0)]);
        pass(&ctx, &mut nav, &frame, vec![mouse(true, 100.0)], None);
        let (away, _) = pass(&ctx, &mut nav, &frame, vec![mouse(false, 20.0)], None);
        assert!(away.events.is_empty());
        // Arrows move focus past it; they do not change it.
        nav.focus = Some("mute".into());
        let (down, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowDown)],
            None,
        );
        assert!(down.events.is_empty());
        assert_eq!(nav.focus.as_deref(), Some("back"));
    }

    #[test]
    fn a_toggle_that_is_not_interactable_takes_no_focus_or_click() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = toggle_frame(false);
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowDown)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("back"));
        let mouse = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(100.0, 100.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        pass(&ctx, &mut nav, &frame, vec![mouse(true)], None);
        let (up, _) = pass(&ctx, &mut nav, &frame, vec![mouse(false)], None);
        assert!(up.events.is_empty());
    }

    /// A slider across the middle of a 200 by 200 screen with a Back button below.
    fn slider_frame(slider: UiSlider) -> UiFrame {
        let row = |owner: &str, lower: [f32; 2], upper: [f32; 2], slider: Option<UiSlider>| UiRow {
            owner_index: 0,
            layout_controlled: false,
            scroll: None,
            clip: None,
            parent: None,
            rect: Some(UiRect {
                offset_min: lower,
                offset_max: upper,
                ..UiRect::default()
            }),
            elements: Vec::new(),
            button: Some(ButtonEntry {
                id: format!("{owner}-control"),
                owner: owner.into(),
                style: UiButton::default(),
                slider,
                input: None,
                toggle: None,
            }),
        };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    canvas: "settings".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        row("volume", [-80.0, -10.0], [80.0, 10.0], Some(slider)),
                        row("back", [-40.0, -60.0], [40.0, -30.0], None),
                    ],
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
        }
    }

    fn changed(owner: &str, value: f32) -> UiInput {
        UiInput::ValueChanged(owner.into(), value)
    }

    #[test]
    fn slider_keys_change_its_value_along_its_axis_and_move_focus_across_it() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = slider_frame(UiSlider::default());
        let (first, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowRight)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("volume"));
        assert_eq!(first.events, [changed("volume", 0.1)]);
        assert!(first.keyboard);
        // At the minimum a step down changes nothing, so nothing is reported.
        let (floor, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowLeft)],
            None,
        );
        assert!(floor.events.is_empty());
        // The runtime's answer arrives as a Play value; the next step starts there.
        Arc::make_mut(&mut frame.overrides).insert(
            "volume-control".into(),
            rot_scene::game_ui::UiOverride {
                value: Some(0.95),
                ..Default::default()
            },
        );
        let (top, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowRight)],
            None,
        );
        assert_eq!(top.events, [changed("volume", 1.0)]);
        let (two, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowLeft), key(egui::Key::ArrowLeft)],
            None,
        );
        assert_eq!(two.events.len(), 2, "each press steps from the last");
        assert!(
            matches!(two.events[1], UiInput::ValueChanged(_, value) if (value - 0.75).abs() < 1e-5)
        );

        // Enter does not click a slider; Down moves to the button and Up returns.
        let (enter, _) = pass(&ctx, &mut nav, &frame, vec![key(egui::Key::Enter)], None);
        assert!(enter.events.is_empty());
        // egui reads a second press of a held key as a repeat, so let go first.
        let release = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![release, key(egui::Key::ArrowDown)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("back"));
        let (click, _) = pass(&ctx, &mut nav, &frame, vec![key(egui::Key::Enter)], None);
        assert_eq!(click.events, [UiInput::Click("back".into())]);
        pass(&ctx, &mut nav, &frame, vec![key(egui::Key::ArrowUp)], None);
        assert_eq!(nav.focus.as_deref(), Some("volume"));

        let whole = slider_frame(UiSlider {
            max_value: 5.0,
            value: 2.0,
            whole_numbers: true,
            ..UiSlider::default()
        });
        let mut nav = GameUiNavigation::default();
        let (step, _) = pass(
            &ctx,
            &mut nav,
            &whole,
            vec![key(egui::Key::ArrowRight)],
            None,
        );
        assert_eq!(step.events, [changed("volume", 3.0)]);

        // A slider that grows upward takes Up and Down; Left and Right move focus.
        let upward = slider_frame(UiSlider {
            direction: UiFillDirection::Up,
            value: 0.5,
            ..UiSlider::default()
        });
        let mut nav = GameUiNavigation::default();
        let (up, _) = pass(&ctx, &mut nav, &upward, vec![key(egui::Key::ArrowUp)], None);
        assert_eq!(up.events, [changed("volume", 0.6)]);
        let (side, _) = pass(
            &ctx,
            &mut nav,
            &upward,
            vec![key(egui::Key::ArrowRight)],
            None,
        );
        assert!(side.events.is_empty());
    }

    #[test]
    fn slider_follows_a_press_and_drag_and_ignores_input_while_disabled() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = slider_frame(UiSlider::default());
        let button = |x: f32, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, 100.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // The track spans x 20 to 180.
        let (down, gameplay) = pass(&ctx, &mut nav, &frame, vec![button(100.0, true)], None);
        assert_eq!(down.events, [changed("volume", 0.5)]);
        assert!(down.pointer && nav.owns_pointer());
        assert!(
            gameplay.transitions.is_empty(),
            "gameplay must not see the press"
        );
        let (drag, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![egui::Event::PointerMoved(egui::pos2(60.0, 300.0))],
            None,
        );
        assert_eq!(drag.events, [changed("volume", 0.25)]);
        let (past, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![egui::Event::PointerMoved(egui::pos2(500.0, 100.0))],
            None,
        );
        assert_eq!(past.events, [changed("volume", 1.0)]);
        let (up, _) = pass(&ctx, &mut nav, &frame, vec![button(500.0, false)], None);
        assert!(
            up.events.is_empty(),
            "a slider does not click: {:?}",
            up.events
        );
        assert!(!nav.owns_pointer());
        let (idle, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![egui::Event::PointerMoved(egui::pos2(30.0, 100.0))],
            None,
        );
        assert!(
            idle.events.is_empty(),
            "moving without a press changes nothing"
        );

        let leftward = slider_frame(UiSlider {
            direction: UiFillDirection::Left,
            ..UiSlider::default()
        });
        let mut reversed = GameUiNavigation::default();
        let (flipped, _) = pass(
            &ctx,
            &mut reversed,
            &leftward,
            vec![button(60.0, true)],
            None,
        );
        assert_eq!(flipped.events, [changed("volume", 0.75)]);

        Arc::make_mut(&mut frame.overrides).insert(
            "volume-control".into(),
            rot_scene::game_ui::UiOverride {
                interactable: Some(false),
                ..Default::default()
            },
        );
        let mut nav = GameUiNavigation::default();
        let (off, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![button(100.0, true), key(egui::Key::ArrowRight)],
            None,
        );
        assert!(off.events.is_empty());
        assert_eq!(nav.focus.as_deref(), Some("back"));

        let mut nav = GameUiNavigation::default();
        let frame = slider_frame(UiSlider::default());
        let mut pad = GamepadFrame {
            connected: true,
            events: vec![
                GamepadEvent::Button(GamepadButton::DpadRight, true),
                GamepadEvent::Button(GamepadButton::South, true),
            ],
            ..Default::default()
        };
        let (pad_input, _) = pass(&ctx, &mut nav, &frame, Vec::new(), Some(&mut pad));
        assert_eq!(pad_input.events, [changed("volume", 0.1)]);
        assert!(pad.events.is_empty());
    }

    /// A name box across the middle of a 200 by 200 screen with an OK button
    /// below. `shown` is the text the runtime reports for the box.
    fn input_frame(field: UiInputField, shown: Option<&str>) -> UiFrame {
        let row =
            |owner: &str, lower: [f32; 2], upper: [f32; 2], input: Option<UiInputField>| UiRow {
                owner_index: 0,
                layout_controlled: false,
                scroll: None,
                clip: None,
                parent: None,
                rect: Some(UiRect {
                    offset_min: lower,
                    offset_max: upper,
                    ..UiRect::default()
                }),
                elements: Vec::new(),
                button: Some(ButtonEntry {
                    id: format!("{owner}-control"),
                    owner: owner.into(),
                    style: UiButton {
                        interactable: input.as_ref().is_none_or(|field| field.interactable),
                        ..UiButton::default()
                    },
                    slider: None,
                    input,
                    toggle: None,
                }),
            };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    canvas: "entry".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        row("name", [-80.0, -15.0], [80.0, 15.0], Some(field)),
                        row("ok", [-40.0, -60.0], [40.0, -30.0], None),
                    ],
                }],
                has_buttons: true,
            }),
            strings: Arc::default(),
            overrides: Arc::new(
                shown
                    .map(|text| {
                        (
                            "name-control".to_owned(),
                            rot_scene::game_ui::UiOverride {
                                text: Some(text.into()),
                                ..Default::default()
                            },
                        )
                    })
                    .into_iter()
                    .collect(),
            ),
        }
    }

    fn typed(text: &str) -> UiInput {
        UiInput::TextChanged("name".into(), text.into())
    }

    /// What a keyboard sends for a letter: the key, then its text.
    fn letter(key_code: egui::Key, text: &str) -> Vec<egui::Event> {
        vec![key(key_code), egui::Event::Text(text.into())]
    }

    #[test]
    fn a_focused_field_marks_the_pass_as_text_capture_until_focus_leaves() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = input_frame(UiInputField::default(), None);
        assert!(!text_captured(&ctx), "nothing has focus yet");
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.focus.as_deref(), Some("name"));
        assert!(text_captured(&ctx), "the field has the keyboard");
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert!(text_captured(&ctx), "and keeps it while focused");
        // Focus moves to the button. The mark from the frame before still covers
        // that pass, for readers that run before the Game UI in it, and is gone
        // once the pass ends.
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowDown)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("ok"));
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert!(!text_captured(&ctx), "typing is over");
    }

    #[test]
    fn typing_appends_backspace_removes_and_enter_submits() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let field = UiInputField {
            max_length: 4,
            ..UiInputField::default()
        };
        let frame = input_frame(field.clone(), None);
        let (first, native) = pass(&ctx, &mut nav, &frame, letter(egui::Key::A, "a"), None);
        assert_eq!(
            nav.focus.as_deref(),
            Some("name"),
            "the first control has focus"
        );
        assert_eq!(first.events, [typed("a")]);
        assert!(first.keyboard && first.text_capture);
        assert!(
            native.transitions.is_empty(),
            "the A key did not reach gameplay"
        );
        assert_eq!(nav.input_text("name"), Some("a"), "shown at once");

        // Two letters in one frame, before the runtime has echoed the first.
        let both = [letter(egui::Key::B, "b"), letter(egui::Key::C, "c")].concat();
        let (second, native) = pass(&ctx, &mut nav, &frame, both, None);
        assert_eq!(second.events, [typed("ab"), typed("abc")]);
        assert!(native.transitions.is_empty());

        // The runtime echoes an earlier text: the newer typing stays.
        let echo = input_frame(field.clone(), Some("ab"));
        let (idle, _) = pass(&ctx, &mut nav, &echo, Vec::new(), None);
        assert!(idle.events.is_empty());
        assert_eq!(nav.input_text("name"), Some("abc"));

        // The limit holds, and control characters are dropped.
        let echo = input_frame(field.clone(), Some("abc"));
        let (limited, _) = pass(
            &ctx,
            &mut nav,
            &echo,
            vec![egui::Event::Text("d\u{7}\nef".into())],
            None,
        );
        assert_eq!(
            limited.events,
            [typed("abcd")],
            "one more fits; the bell and newline are dropped"
        );
        let (full, _) = pass(&ctx, &mut nav, &echo, letter(egui::Key::G, "g"), None);
        assert!(
            full.events.is_empty() && full.keyboard,
            "full: consumed, unchanged"
        );

        let (erased, native) = pass(&ctx, &mut nav, &echo, vec![key(egui::Key::Backspace)], None);
        assert_eq!(erased.events, [typed("abc")]);
        assert!(native.transitions.is_empty());

        // Space is text here, not a click; Enter submits and clicks nothing.
        let (space, _) = pass(&ctx, &mut nav, &echo, letter(egui::Key::Space, " "), None);
        assert_eq!(space.events, [typed("abc ")]);
        let (enter, native) = pass(&ctx, &mut nav, &echo, vec![key(egui::Key::Enter)], None);
        assert_eq!(enter.events, [UiInput::Submit("name".into())]);
        assert!(native.transitions.is_empty());
    }

    #[test]
    fn a_script_change_replaces_the_typed_text_and_leaving_the_field_stops_typing() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let field = UiInputField::default();
        let frame = input_frame(field.clone(), None);
        pass(&ctx, &mut nav, &frame, letter(egui::Key::A, "a"), None);
        // The runtime shows something that was never sent: a script set it.
        let scripted = input_frame(field.clone(), Some("Player"));
        pass(&ctx, &mut nav, &scripted, Vec::new(), None);
        assert_eq!(nav.input_text("name"), Some("Player"));
        let (more, _) = pass(&ctx, &mut nav, &scripted, letter(egui::Key::S, "s"), None);
        assert_eq!(more.events, [typed("Players")]);

        // Down moves focus to the button: keys are no longer text.
        let (moved, _) = pass(
            &ctx,
            &mut nav,
            &scripted,
            vec![key(egui::Key::ArrowDown)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("ok"));
        assert!(moved.events.is_empty() && !moved.text_capture);
        assert_eq!(nav.input_text("name"), None);
        let (ignored, native) = pass(&ctx, &mut nav, &scripted, letter(egui::Key::X, "x"), None);
        assert!(ignored.events.is_empty());
        assert_eq!(
            native.transitions.len(),
            1,
            "the X key reaches gameplay again"
        );
        let (click, _) = pass(&ctx, &mut nav, &scripted, vec![key(egui::Key::Enter)], None);
        assert_eq!(click.events, [UiInput::Click("ok".into())]);

        // Tab returns to the field; Ctrl chords pass through it untouched.
        pass(&ctx, &mut nav, &scripted, vec![key(egui::Key::Tab)], None);
        assert_eq!(nav.focus.as_deref(), Some("name"));
        let chord = egui::Event::Key {
            key: egui::Key::S,
            physical_key: Some(egui::Key::S),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        };
        let (passed, _) = pass(&ctx, &mut nav, &scripted, vec![chord], None);
        assert!(
            passed.events.is_empty() && !passed.keyboard,
            "Ctrl+S is not text"
        );
        assert_eq!(
            nav.input_text("name"),
            Some("Player"),
            "back in the field, typing starts from what the runtime shows"
        );
    }

    #[test]
    fn a_disabled_field_takes_no_focus_and_no_text() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = input_frame(
            UiInputField {
                interactable: false,
                ..UiInputField::default()
            },
            None,
        );
        let (input, native) = pass(&ctx, &mut nav, &frame, letter(egui::Key::A, "a"), None);
        assert_eq!(
            nav.focus.as_deref(),
            Some("ok"),
            "focus skips the disabled field"
        );
        assert!(input.events.is_empty() && !input.text_capture);
        assert_eq!(native.transitions.len(), 1);
        // A click on it changes nothing either.
        let mouse = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(100.0, 100.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        pass(&ctx, &mut nav, &frame, vec![mouse(true)], None);
        let (up, _) = pass(&ctx, &mut nav, &frame, vec![mouse(false)], None);
        assert!(up.events.is_empty());
        assert_eq!(nav.focus.as_deref(), Some("ok"));
    }

    #[test]
    fn clicking_a_field_focuses_it_for_typing_without_a_click_event() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = input_frame(UiInputField::default(), None);
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![key(egui::Key::ArrowDown)],
            None,
        );
        assert_eq!(nav.focus.as_deref(), Some("ok"));
        let mouse = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(100.0, 100.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        pass(&ctx, &mut nav, &frame, vec![mouse(true)], None);
        let (up, _) = pass(&ctx, &mut nav, &frame, vec![mouse(false)], None);
        assert!(up.events.is_empty(), "a field does not click");
        assert_eq!(nav.focus.as_deref(), Some("name"));
        let (input, _) = pass(&ctx, &mut nav, &frame, letter(egui::Key::H, "h"), None);
        assert_eq!(input.events, [typed("h")]);
    }

    /// A 160 by 100 list in the middle of a 200 by 200 screen holding six
    /// 30-high buttons 10 apart (230 of content), and an OK button below it.
    /// The list's viewport is y 50 to 150.
    fn list_frame(scrolls: bool) -> UiFrame {
        use rot_scene::game_ui::UiScroll;
        let button = |owner: &str| {
            Some(ButtonEntry {
                id: format!("{owner}-control"),
                owner: owner.into(),
                style: UiButton::default(),
                slider: None,
                input: None,
                toggle: None,
            })
        };
        let mut rows = vec![UiRow {
            owner_index: 0,
            layout_controlled: false,
            parent: None,
            rect: Some(UiRect {
                offset_min: [-80.0, -50.0],
                offset_max: [80.0, 50.0],
                ..UiRect::default()
            }),
            elements: Vec::new(),
            button: None,
            scroll: scrolls.then(|| UiScroll {
                id: "list".into(),
                horizontal: false,
                padding: [0.0; 4],
                content: 230.0,
            }),
            clip: None,
        }];
        for index in 0..6 {
            let top = index as f32 * 40.0;
            rows.push(UiRow {
                owner_index: 0,
                layout_controlled: false,
                parent: Some(0),
                rect: Some(UiRect::anchored(
                    [0.0, 1.0],
                    [1.0, 1.0],
                    [0.0, -top - 30.0],
                    [0.0, -top],
                )),
                elements: Vec::new(),
                button: button(&format!("item-{index}")),
                scroll: None,
                clip: scrolls.then_some(0),
            });
        }
        rows.push(UiRow {
            owner_index: 0,
            layout_controlled: false,
            parent: None,
            rect: Some(UiRect {
                offset_min: [-40.0, -90.0],
                offset_max: [40.0, -65.0],
                ..UiRect::default()
            }),
            elements: Vec::new(),
            button: button("ok"),
            scroll: None,
            clip: None,
        });
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    canvas: "lists".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
        }
    }

    fn wheel(lines: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Where a control's whole rect is now.
    fn top_of(nav: &GameUiNavigation, owner: &str) -> f32 {
        nav.hits
            .iter()
            .find(|hit| hit.owner == owner)
            .unwrap()
            .full
            .top()
    }

    #[test]
    fn the_wheel_scrolls_the_list_under_the_pointer_within_its_range() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        let over_list = egui::Event::PointerMoved(egui::pos2(100.0, 100.0));
        pass(&ctx, &mut nav, &frame, vec![over_list.clone()], None);
        assert_eq!(
            top_of(&nav, "item-0"),
            50.0,
            "the first item starts at the top"
        );
        assert_eq!(nav.scroll_position("list"), 0.0);

        // One line down is 40 pixels: the items move up by 40.
        let (turned, native) = pass(&ctx, &mut nav, &frame, vec![wheel(-1.0)], None);
        assert!(turned.pointer && turned.events.is_empty());
        assert_eq!(native.scroll, 0.0, "the wheel did not reach gameplay");
        assert_eq!(nav.scroll_position("list"), 40.0);
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(top_of(&nav, "item-0"), 10.0);
        assert_eq!(
            top_of(&nav, "ok"),
            165.0,
            "controls outside the list stay put"
        );

        // It stops at the end, 230 of content in a 100-high viewport, and at the start.
        pass(&ctx, &mut nav, &frame, vec![wheel(-10.0)], None);
        assert_eq!(nav.scroll_position("list"), 130.0);
        pass(&ctx, &mut nav, &frame, vec![wheel(10.0)], None);
        assert_eq!(nav.scroll_position("list"), 0.0);

        // Away from the list the wheel is the game's.
        let elsewhere = egui::Event::PointerMoved(egui::pos2(20.0, 20.0));
        let (missed, native) = pass(&ctx, &mut nav, &frame, vec![elsewhere, wheel(-1.0)], None);
        assert!(!missed.pointer);
        assert_eq!(nav.scroll_position("list"), 0.0);
        assert_ne!(native.scroll, 0.0);

        // A list that does not scroll leaves the wheel alone too.
        let mut plain = GameUiNavigation::default();
        let frame = list_frame(false);
        let (missed, native) = pass(&ctx, &mut plain, &frame, vec![over_list, wheel(-1.0)], None);
        assert!(!missed.pointer);
        assert_ne!(native.scroll, 0.0);
    }

    #[test]
    fn moving_focus_down_a_list_scrolls_the_focused_item_into_view() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.focus.as_deref(), Some("item-0"));
        let viewport = 50.0..=150.0;
        for index in 1..6 {
            pass(
                &ctx,
                &mut nav,
                &frame,
                vec![key(egui::Key::ArrowDown)],
                None,
            );
            let owner = format!("item-{index}");
            assert_eq!(nav.focus.as_deref(), Some(owner.as_str()));
            // The list catches up on the following frames.
            pass(&ctx, &mut nav, &frame, Vec::new(), None);
            pass(&ctx, &mut nav, &frame, Vec::new(), None);
            let top = top_of(&nav, &owner);
            assert!(
                viewport.contains(&top) && viewport.contains(&(top + 30.0)),
                "{owner} is at {top} with the list at {}",
                nav.scroll_position("list")
            );
        }
        assert_eq!(
            nav.scroll_position("list"),
            130.0,
            "the last item sits at the bottom"
        );
        // And back up.
        for _ in 0..5 {
            pass(&ctx, &mut nav, &frame, vec![key(egui::Key::ArrowUp)], None);
            pass(&ctx, &mut nav, &frame, Vec::new(), None);
        }
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.focus.as_deref(), Some("item-0"));
        assert_eq!(nav.scroll_position("list"), 0.0);
    }

    #[test]
    fn an_item_scrolled_out_of_view_takes_no_click() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        let mouse = |pos: Pos2, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let click = |nav: &mut GameUiNavigation, pos: Pos2| {
            pass(
                &ctx,
                nav,
                &frame,
                vec![egui::Event::PointerMoved(pos), mouse(pos, true)],
                None,
            );
            pass(&ctx, nav, &frame, vec![mouse(pos, false)], None)
                .0
                .events
        };
        // Item 3 spans y 170 to 200 unscrolled: below the viewport, over the
        // OK button's row. A click there is not the item's.
        assert_eq!(
            top_of(
                &{
                    let mut probe = GameUiNavigation::default();
                    pass(&ctx, &mut probe, &frame, Vec::new(), None);
                    probe
                },
                "item-3"
            ),
            170.0
        );
        assert_eq!(
            click(&mut nav, egui::pos2(100.0, 175.0)),
            [UiInput::Click("ok".into())],
            "the visible OK button, not the hidden item under it"
        );
        // An item in view clicks as usual.
        assert_eq!(
            click(&mut nav, egui::pos2(100.0, 60.0)),
            [UiInput::Click("item-0".into())]
        );
        // Scrolled to the end, the same place is item 3.
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![
                egui::Event::PointerMoved(egui::pos2(100.0, 100.0)),
                wheel(-10.0),
            ],
            None,
        );
        assert_eq!(nav.scroll_position("list"), 130.0);
        assert_eq!(
            click(&mut nav, egui::pos2(100.0, 60.0)),
            [UiInput::Click("item-3".into())]
        );
    }
}
