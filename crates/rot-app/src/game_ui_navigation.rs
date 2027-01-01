//! Shared hit testing and focus for the editor Game view and packaged player.
use crate::{
    bidi_text::{self, Caret, FieldCaret},
    egui,
    game_fonts::GameFonts,
    game_ui::{
        fade, field_inner, password::Dots, placed_rect, resolve_rect, rgba, scroll_bar_zone,
        scroll_view,
    },
};
use egui::{Pos2, Rect, Vec2};
use rot_scene::{
    game_ui::{
        ButtonEntry, UiFillDirection, UiFrame, UiInput, UiInputContentType, UiInputField,
        UiInputLineType, UiInputTextChange, UiSession, UiSlider,
    },
    input::{GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame},
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

#[path = "game_ui_caret.rs"]
mod caret;
#[cfg(test)]
#[path = "game_ui_clip_tests.rs"]
mod clip_tests;
#[path = "game_ui_dropdown.rs"]
mod dropdown;
#[path = "game_ui_fingers.rs"]
mod fingers;
#[cfg(test)]
#[path = "game_ui_input_field_tests.rs"]
mod input_field_tests;
#[path = "game_ui_on_screen.rs"]
pub(crate) mod on_screen;
#[path = "game_ui_world_navigation.rs"]
mod world;
pub(crate) use dropdown::ListGeometry;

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
    input: Option<FieldHit>,
    /// Whether a toggle shows as on.
    toggle: Option<bool>,
    /// The whole rect, before any clipping: where focus navigation aims.
    full: Rect,
    /// The scrolling group that clips this control, as an index into the views.
    view: Option<usize>,
    /// A dropdown's value as it shows, from 0, and how many options it has.
    dropdown: Option<(u32, usize)>,
}

#[derive(Clone)]
struct FieldHit {
    field: UiInputField,
    shown: String,
    text_change: Option<UiInputTextChange>,
    scale: f32,
    opacity: f32,
    align_right: bool,
}

/// A scrolling group on screen this frame.
struct View {
    id: String,
    /// Where its children show, cut to whatever clips it.
    viewport: Rect,
    /// The whole viewport: the track its bar runs along.
    area: Rect,
    horizontal: bool,
    /// It scrolls from the right: along its direction, coordinates here
    /// count from right to left.
    from_right: bool,
    /// The farthest it scrolls, in reference units.
    limit: f32,
    /// Pixels per reference unit.
    scale: f32,
    /// Where a press reaches its bar, and the thumb's length in pixels.
    bar: Option<(Rect, f32)>,
    /// The position the runtime shows, from 0 to 1, once a player or a
    /// script has moved it.
    shown: Option<f32>,
}

impl View {
    /// A point's coordinate along the scroll direction.
    fn along(&self, pos: Pos2) -> f32 {
        if self.from_right {
            -pos.x
        } else if self.horizontal {
            pos.x
        } else {
            pos.y
        }
    }

    /// The viewport's start and length along the scroll direction.
    fn track(&self) -> (f32, f32) {
        let (low, high) = self.span(self.area);
        (low, high - low)
    }

    /// Where a rect starts and ends along the scroll direction.
    fn span(&self, rect: Rect) -> (f32, f32) {
        if self.from_right {
            (-rect.right(), -rect.left())
        } else if self.horizontal {
            (rect.left(), rect.right())
        } else {
            (rect.top(), rect.bottom())
        }
    }

    /// Where the thumb starts and ends along the track at a position.
    fn thumb(&self, position: f32) -> Option<(f32, f32)> {
        let (_, thumb) = self.bar?;
        let (start, length) = self.track();
        let low = start + (length - thumb) * (position / self.limit).clamp(0.0, 1.0);
        Some((low, low + thumb))
    }
}

/// What a held pointer is doing to a scrolling group.
enum Drag {
    /// Pressed inside a scrolling group; it drags the content once it moves
    /// far enough along the group's direction. A press on a slider records
    /// whether the slider runs sideways: it keeps movement along its own axis.
    Pending { start: Pos2, slider: Option<bool> },
    /// The content follows the pointer from where the drag began.
    Content { id: String, from: f32, origin: f32 },
    /// The thumb follows the pointer, held this far from its start.
    Thumb { id: String, grab: f32 },
    /// A press on the track paged the group once.
    Track,
}

/// How far a press moves along a scrolling group, in reference units,
/// before it drags the content instead of clicking.
const DRAG_START: f32 = 8.0;

/// A scrolling group's position as the runtime knows it.
#[derive(Default)]
struct ScrollSync {
    /// The runtime's position when last looked at.
    seen: Option<f32>,
    /// Positions sent to the runtime that it has not shown yet, oldest first.
    sent: VecDeque<f32>,
    /// The position, in reference units, last reported or set by a script.
    reported: f32,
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
    seen_change: Option<UiInputTextChange>,
    /// Maximum length and whether the field accepts line breaks.
    limits: (u32, bool),
    /// The caret and the selection in `text`.
    selection: caret::Selection,
    /// Where a vertical move began, in layout points.
    column: Option<f32>,
    /// The game tick of the last key or click: the caret blinks from it.
    lit_at: u64,
}

/// Where the painter last drew the focused field's text, so a press can
/// find the gap under the pointer and the view can keep the caret in sight.
pub(crate) struct FieldView {
    /// The text, laid out as the player sees it.
    pub laid: crate::bidi_text::LaidText,
    /// Where the galley's top left was drawn.
    pub origin: Pos2,
    /// How far the text is shifted left or up to show the caret, in points.
    pub scroll: f32,
    /// The glyph used when the view's text is a password mask.
    pub password_dot: Option<char>,
}

/// Game ticks the caret stays lit, then dark, while it blinks.
const BLINK_TICKS: u64 = 30;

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
    fingers: fingers::Fingers,
    on_screen: on_screen::OnScreen,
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
    /// Per row that cuts its children: the rectangle they are cut to,
    /// within everything above that cuts it.
    row_cuts: Vec<Option<Rect>>,
    /// Per Clip Children row: its rectangle within the Clip Children rects
    /// above it, up to the nearest scrolling group. A control outside it
    /// can never be scrolled into view.
    row_fixed: Vec<Option<Rect>>,
    /// The focus the views were last scrolled to show.
    shown_focus: Option<String>,
    drag: Option<Drag>,
    /// The scrolling group whose thumb is under the pointer.
    thumb_hover: Option<String>,
    scroll_sync: HashMap<String, ScrollSync>,
    /// The open Dropdown list, if any: one at a time.
    list: Option<dropdown::OpenList>,
    /// The Game content of the last layout: where a list may open.
    screen: Option<Rect>,
    /// The last script request to open or close a list that was followed.
    previous_dropdown: Option<u64>,
    /// Where the pointer is in this pass.
    hover_pos: Option<Pos2>,
    /// The game's tick count and pause state in this pass: the caret blinks
    /// on the tick and holds still while the game is paused.
    tick: u64,
    paused: bool,
    /// A press in the focused field is selecting text as the pointer moves.
    selecting: bool,
    /// Where each input field's text was last drawn, by owner.
    field_views: std::cell::RefCell<HashMap<String, FieldView>>,
    fonts: Arc<GameFonts>,
    /// A Canvas in the world: only the pointer reaches it.
    world: bool,
    /// In the world: where each row that draws something shows.
    drawn: Vec<Rect>,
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

<<<<<<< HEAD
/// Whether a key pressed with Ctrl or Alt moves the caret, erases, selects or
/// uses the clipboard in a text field.
pub(crate) fn edits_text(key: egui::Key) -> bool {
||||||| 6a51b067d
/// Whether a focused input field keeps a key from focus moves and gameplay:
/// every key without Ctrl, Alt or Command but Up, Down and Tab, and with
/// them the caret and deleting keys and Ctrl+A.
fn field_keeps(key: egui::Key, modifiers: egui::Modifiers) -> bool {
=======
/// Whether a key pressed with Ctrl or Alt moves the caret, erases, selects or
/// uses the clipboard in a text field.
pub(crate) fn edits_text(key: egui::Key) -> bool {
    use egui::Key;
    matches!(
        key,
        Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Home
            | Key::End
            | Key::Backspace
            | Key::Delete
            | Key::Insert
            | Key::A
            | Key::C
            | Key::X
            | Key::V
    )
}

/// Whether a focused input field keeps a key from focus moves and gameplay:
/// every key without Ctrl, Alt or Command but Up, Down and Tab, and with
/// them the caret and deleting keys and Ctrl+A.
fn field_keeps(key: egui::Key, modifiers: egui::Modifiers) -> bool {
>>>>>>> eb6046c42529da6baa2c74fab0e45ecb5aa7ebe2
    use egui::Key;
    matches!(
        key,
        Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Home
            | Key::End
            | Key::Backspace
            | Key::Delete
            | Key::Insert
            | Key::A
            | Key::C
            | Key::X
            | Key::V
    )
}

/// Whether the field handles a key before focus moves and gameplay.
fn field_keeps(key: egui::Key, modifiers: egui::Modifiers, multiline: bool) -> bool {
    use egui::Key;
    match key {
        Key::Tab => return false,
        Key::ArrowUp | Key::ArrowDown => return multiline,
        _ => {}
    }
    if !(modifiers.ctrl || modifiers.alt || modifiers.command || modifiers.mac_cmd) {
        return true;
    }
    match key {
        Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End | Key::Backspace | Key::Delete => {
            true
        }
        Key::A => (modifiers.ctrl || modifiers.command) && !modifiers.alt && !modifiers.shift,
        _ => false,
    }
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
        self.pointer_owned || self.on_screen.held()
    }

    pub fn hide_buttons(&mut self) {
        self.list = None;
        self.hits.clear();
        self.canvases.clear();
        self.field_views.get_mut().clear();
        self.focus = None;
        self.hover = None;
        self.pointer_mode = false;
    }

    pub fn cancel_input(&mut self) {
        self.list = None;
        self.pressed = None;
        self.drag = None;
        self.thumb_hover = None;
        self.pointer_owned = false;
        self.fingers.clear();
        self.on_screen.clear();
        self.submit_key = false;
        self.submit_pad = false;
        self.hover = None;
        self.axes = [0.0; 2];
        self.direction = None;
        self.selecting = false;
        if let Some(typing) = &mut self.typing {
            typing.column = None;
        }
    }

    /// How far a scrolling group has scrolled, in reference units.
    pub fn scroll_position(&self, id: &str) -> f32 {
        self.scroll.get(id).copied().unwrap_or(0.0)
    }

    /// Scroll a group by an amount in reference units, within its range.
    fn scroll_by(&mut self, view: usize, amount: f32) {
        let position = self.scroll_position(&self.views[view].id) + amount;
        self.scroll_to(view, position);
    }

    /// Scroll a group to a position in reference units, within its range.
    fn scroll_to(&mut self, view: usize, position: f32) {
        let view = &self.views[view];
        self.scroll
            .insert(view.id.clone(), position.clamp(0.0, view.limit));
    }

    /// Whether the pointer is over a group's thumb, and whether it holds it.
    pub(crate) fn thumb_state(&self, id: &str) -> (bool, bool) {
        let held = matches!(&self.drag, Some(Drag::Thumb { id: held, .. }) if held == id);
        (self.thumb_hover.as_deref() == Some(id), held)
    }

    /// The innermost scrolling group whose bar is under the pointer.
    fn bar_at(&self, pos: Pos2) -> Option<usize> {
        self.views
            .iter()
            .rposition(|view| view.bar.is_some_and(|(zone, _)| zone.contains(pos)))
    }

    /// The scrolling group whose thumb is under the pointer.
    fn thumb_at(&self, pos: Pos2) -> Option<String> {
        let view = &self.views[self.bar_at(pos)?];
        let (low, high) = view.thumb(self.scroll_position(&view.id))?;
        (low..=high)
            .contains(&view.along(pos))
            .then(|| view.id.clone())
    }

    /// A press on a bar: the thumb is held, the track pages once.
    fn press_bar(&mut self, index: usize, pos: Pos2) {
        let view = &self.views[index];
        let along = view.along(pos);
        let Some((low, high)) = view.thumb(self.scroll_position(&view.id)) else {
            return;
        };
        if (low..=high).contains(&along) {
            self.drag = Some(Drag::Thumb {
                id: view.id.clone(),
                grab: along - low,
            });
        } else {
            let page = view.track().1 / view.scale;
            self.scroll_by(index, if along < low { -page } else { page });
            self.drag = Some(Drag::Track);
        }
    }

    fn view(&self, id: &str) -> Option<usize> {
        self.views.iter().position(|view| view.id == id)
    }

    /// Move what a held pointer drags. Returns whether it holds a group.
    fn drag_to(&mut self, pos: Pos2) -> bool {
        match self.drag.take() {
            Some(Drag::Pending { start, slider }) => {
                let moved = pos - start;
                // The innermost group that this movement runs along.
                let target = self.views.iter().rposition(|view| {
                    let (along, across) = if view.horizontal {
                        (moved.x, moved.y)
                    } else {
                        (moved.y, moved.x)
                    };
                    view.limit > 0.0
                        && view.viewport.contains(start)
                        && along.abs() > DRAG_START * view.scale
                        && slider.is_none_or(|sideways| {
                            sideways != view.horizontal && along.abs() > across.abs()
                        })
                });
                let Some(index) = target else {
                    self.drag = Some(Drag::Pending { start, slider });
                    return false;
                };
                // The pressed control will not click, nor a slider follow.
                self.pressed = None;
                let view = &self.views[index];
                self.drag = Some(Drag::Content {
                    id: view.id.clone(),
                    from: view.along(pos),
                    origin: self.scroll_position(&view.id),
                });
                true
            }
            Some(Drag::Content { id, from, origin }) => {
                if let Some(index) = self.view(&id) {
                    let view = &self.views[index];
                    // The content follows the pointer: dragging up shows what is below.
                    let position = origin - (view.along(pos) - from) / view.scale;
                    self.scroll_to(index, position);
                }
                self.drag = Some(Drag::Content { id, from, origin });
                true
            }
            Some(Drag::Thumb { id, grab }) => {
                if let Some(index) = self.view(&id) {
                    let view = &self.views[index];
                    let (start, length) = view.track();
                    let travel = length - view.bar.map_or(length, |(_, thumb)| thumb);
                    if travel > 0.0 {
                        let fraction = (view.along(pos) - grab - start) / travel;
                        self.scroll_to(index, fraction.clamp(0.0, 1.0) * view.limit);
                    }
                }
                self.drag = Some(Drag::Thumb { id, grab });
                true
            }
            other => {
                let held = matches!(other, Some(Drag::Track));
                self.drag = other;
                held
            }
        }
    }

    /// Take a position a script set, and let go of the runtime's echoes of
    /// the positions sent to it.
    fn sync_scroll(&mut self) {
        for view in &self.views {
            let sync = self.scroll_sync.entry(view.id.clone()).or_default();
            if view.shown == sync.seen {
                continue;
            }
            sync.seen = view.shown;
            let Some(shown) = view.shown else {
                continue;
            };
            if let Some(index) = sync.sent.iter().position(|sent| *sent == shown) {
                sync.sent.drain(..=index);
            } else {
                sync.sent.clear();
                let position = shown * view.limit;
                sync.reported = position;
                self.scroll.insert(view.id.clone(), position);
            }
        }
    }

    /// Tell the runtime where each group that moved is now, from 0 to 1.
    fn report_scroll(&mut self, input: &mut GameUiInput) {
        for view in &self.views {
            let position = self.scroll.get(&view.id).copied().unwrap_or(0.0);
            let sync = self.scroll_sync.entry(view.id.clone()).or_default();
            if position == sync.reported {
                continue;
            }
            sync.reported = position;
            let fraction = if view.limit > 0.0 {
                (position / view.limit).clamp(0.0, 1.0)
            } else {
                0.0
            };
            // A runtime that never answers must not grow this.
            if sync.sent.len() >= 64 {
                sync.sent.pop_front();
            }
            sync.sent.push_back(fraction);
            input
                .events
                .push(UiInput::Scrolled(view.id.clone(), fraction));
        }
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
        let (low, high) = view.span(full);
        let (from, to) = view.span(view.viewport);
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

    /// The caret and selection in the field being typed in, as byte offsets
    /// into its text, and whether the caret shows in this blink.
    pub(crate) fn caret(&self, owner: &str) -> Option<(caret::Selection, bool)> {
        let typing = self
            .typing
            .as_ref()
            .filter(|typing| typing.owner == owner)?;
        let since = self.tick.saturating_sub(typing.lit_at);
        let lit = self.paused || (since / BLINK_TICKS).is_multiple_of(2);
        Some((typing.selection, lit))
    }

    /// How far a field's text was shifted when last drawn.
    pub(crate) fn field_scroll(&self, owner: &str) -> f32 {
        self.field_views
            .borrow()
            .get(owner)
            .map_or(0.0, |view| view.scroll)
    }

    /// Record where a field's text was drawn.
    pub(crate) fn place_field(&self, owner: &str, view: FieldView) {
        let mut views = self.field_views.borrow_mut();
        match views.get_mut(owner) {
            Some(placed) => *placed = view,
            None => {
                views.insert(owner.to_owned(), view);
            }
        }
    }

    /// Use the same project fonts as the Canvas painter for row movement.
    pub fn set_fonts(&mut self, fonts: Arc<GameFonts>) {
        self.fonts = fonts;
    }

    /// Clear input and focus for a new scene or run, keeping the game's fonts.
    pub fn start_session(&mut self) {
        *self = Self {
            fonts: Arc::clone(&self.fonts),
            ..Self::default()
        };
    }

    /// The gap in the typed text nearest a pointer position, from where it
    /// was last drawn: always between whole characters.
    fn text_at(&self, pos: Pos2) -> Option<Caret> {
        let typing = self.typing.as_ref()?;
        let text = typing.text.as_str();
        if text.is_empty() {
            return Some(Caret::default());
        }
        let password = self.field_is_password();
        let end = || {
            if password {
                caret::Selection::at(text.len()).place()
            } else {
                caret::Selection::end(text).place()
            }
        };
        let views = self.field_views.borrow();
        let Some(view) = views.get(&typing.owner) else {
            return Some(end());
        };
        if password {
            if let Some(dot) = view.password_dot {
                let dots = Dots::new(text);
                // With the same number of dots, the drawn gaps still name
                // the same characters by position, even after an edit.
                if view.laid.galley.text().len() == dots.shown_byte(text.len(), dot) {
                    let shown = view.laid.caret_at(pos - view.origin).at;
                    return Some(caret::Selection::at(dots.text_byte(shown, dot)).place());
                }
            }
            return Some(end());
        }
        // A stale view cannot locate its text in the current value.
        if view.password_dot.is_some() || view.laid.galley.text() != text {
            return Some(end());
        }
        let found = view.laid.caret_at(pos - view.origin);
        let plain = |at| Caret { at, before: false };
        let after = caret::snap(text, found.at);
        // Text with its own caret map is placed by whole characters already.
        if after == found.at || view.laid.is_reordered() {
            return Some(found);
        }
        let x = |at: usize| view.origin.x + view.laid.caret_x(plain(at));
        let before = caret::previous(text, after);
        Some(plain(
            if (pos.x - x(before)).abs() <= (x(after) - pos.x).abs() {
                before
            } else {
                after
            },
        ))
    }

    /// A press in the focused field places the caret, or with Shift moves
    /// the selection's end, and starts selecting as the pointer moves.
    fn press_field(&mut self, pos: Pos2, extend: bool) {
        let Some(at) = self.text_at(pos) else {
            return;
        };
        let tick = self.tick;
        if let Some(typing) = self.typing.as_mut() {
            typing.selection = typing.selection.moved(at, extend);
            typing.column = None;
            typing.lit_at = tick;
            self.selecting = true;
        }
    }

    /// The pointer moved while selecting: the caret follows it.
    fn drag_field(&mut self, pos: Pos2) {
        let Some(at) = self.text_at(pos) else {
            return;
        };
        let tick = self.tick;
        if let Some(typing) = self.typing.as_mut() {
            typing.selection = typing.selection.moved(at, true);
            typing.column = None;
            typing.lit_at = tick;
        }
    }

    /// A double click selects the word, or the run of spaces, at the caret.
    fn select_word(&mut self) {
        let password = self.field_is_password();
        if let Some(typing) = self.typing.as_mut() {
            let word = if password {
                0..typing.text.len()
            } else {
                caret::word_at(&typing.text, typing.selection.caret)
            };
            typing.column = None;
            typing.selection = caret::Selection {
                caret: word.end,
                anchor: word.start,
                ..caret::Selection::default()
            };
        }
    }

    /// The focused, enabled input field.
    fn field(&self) -> Option<(&str, &UiInputField)> {
        let owner = self.focus.as_deref()?;
        let hit = self
            .hits
            .iter()
            .find(|hit| hit.enabled && hit.owner == owner)?;
        Some((owner, &hit.input.as_ref()?.field))
    }

    fn field_is_password(&self) -> bool {
        self.field()
            .is_some_and(|(_, field)| field.content_type == UiInputContentType::Password)
    }

    /// Keep the typed text for the focused field in step with the runtime.
    /// Its echoes of what was sent are expected. An authored or scripted
    /// replacement, or a tighter limit that invalidates the draft, takes over.
    fn sync_typing(&mut self) {
        let typed = self.focus.as_deref().filter(|_| !self.world);
        let focused = typed.and_then(|owner| {
            let hit = self
                .hits
                .iter()
                .find(|hit| hit.enabled && hit.owner == owner)?;
            Some((owner, hit.input.as_ref()?))
        });
        let Some((owner, field)) = focused else {
            self.typing = None;
            return;
        };
        let shown = &field.shown;
        let limits = (field.field.max_length, field.field.allows_newlines());
        match &mut self.typing {
            Some(typing) if typing.owner == owner => {
                let changed_limits = typing.limits != limits;
                let invalid = changed_limits && !field.field.accepts(&typing.text);
                if changed_limits {
                    typing.limits = limits;
                    typing.sent.retain(|sent| field.field.accepts(sent));
                }
                let new_change = field.text_change != typing.seen_change;
                let replaced =
                    new_change && field.text_change.is_some_and(|change| change.scripted);
                if invalid || new_change || shown != &typing.seen {
                    match typing.sent.iter().position(|sent| sent == shown) {
                        Some(index) if !invalid && !replaced => {
                            typing.sent.drain(..=index);
                        }
                        _ => {
                            typing.sent.clear();
                            typing.text.clone_from(shown);
                            typing.selection = caret::Selection::end(shown);
                            typing.column = None;
                        }
                    }
                    typing.seen.clone_from(shown);
                    typing.seen_change = field.text_change;
                }
            }
            _ => {
                self.selecting = false;
                self.typing = Some(Typing {
                    owner: owner.to_owned(),
                    selection: caret::Selection::end(shown),
                    column: None,
                    text: shown.clone(),
                    sent: VecDeque::new(),
                    seen: shown.clone(),
                    seen_change: field.text_change,
                    limits,
                    lit_at: self.tick,
                });
            }
        }
    }

    /// Set the typed text and the caret, show them at once and tell the
    /// runtime once when the text changed. The caret lights up.
    fn edit(&mut self, (text, selection): (String, caret::Selection), input: &mut GameUiInput) {
        let tick = self.tick;
        let Some(typing) = self.typing.as_mut() else {
            return;
        };
        typing.selection = selection.clamped(&text);
        typing.column = None;
        typing.lit_at = tick;
        if typing.text != text {
            typing.text = text.clone();
            typing.sent.push_back(text.clone());
            input
                .events
                .push(UiInput::TextChanged(typing.owner.clone(), text));
        }
    }

    /// Text typed or pasted at the caret, over any selection.
    fn type_text(&mut self, typed: &str, input: &mut GameUiInput) {
        let next = self
            .typing
            .as_ref()
            .zip(self.field())
            .map(|(typing, (_, field))| {
                caret::insert(&typing.text, typing.selection, typed, field)
            });
        if let Some(next) = next {
            self.edit(next, input);
        }
    }

    /// Cut or copy: the selected text, and for a cut the text without it.
    fn take_selection(&mut self, cut: bool, input: &mut GameUiInput) -> Option<String> {
        if self.field_is_password() {
            return None;
        }
        let typing = self.typing.as_ref()?;
        if typing.selection.is_empty() {
            return None;
        }
        let selected = caret::selected(&typing.text, typing.selection).to_owned();
        if cut {
            let next = caret::remove(&typing.text, typing.selection.range());
            self.edit(next, input);
        }
        Some(selected)
    }

    /// A caret, editing or submit key pressed or repeated in the focused
    /// field. Ctrl or Alt moves and deletes by word; on a Mac, Command
    /// moves to either end. Shift extends the selection.
    fn field_key(
        &mut self,
        ctx: &egui::Context,
        key: egui::Key,
        modifiers: egui::Modifiers,
        repeat: bool,
        input: &mut GameUiInput,
    ) {
        use egui::Key;
        if self.move_field_row(ctx, key, modifiers) {
            return;
        }
        let Some(((owner, field), typing)) = self.field().zip(self.typing.as_ref()) else {
            return;
        };
        let text = typing.text.as_str();
        let selection = typing.selection;
        let at = selection.caret;
        let word = modifiers.ctrl || modifiers.alt;
        let line = modifiers.mac_cmd;
        let password = field.content_type == UiInputContentType::Password;
        let delete_to_edge = line || password && word;
        let extend = modifiers.shift;
        let stepped = |step| {
            let to = if password {
                caret::step_password(text, selection, step, extend)
            } else {
                caret::step(text, selection, step, extend)
            };
            (text.to_owned(), selection.moved(to, extend))
        };
        let next = match key {
            Key::Backspace | Key::Delete => {
                let range = if !selection.is_empty() {
                    selection.range()
                } else if key == Key::Backspace {
                    let from = if delete_to_edge {
                        0
                    } else if word {
                        caret::previous_word(text, at)
                    } else {
                        caret::previous(text, at)
                    };
                    from..at
                } else {
                    let to = if delete_to_edge {
                        text.len()
                    } else if word {
                        caret::next_word(text, at)
                    } else {
                        caret::next(text, at)
                    };
                    at..to
                };
                caret::remove(text, range)
            }
            Key::ArrowLeft => stepped(if line {
                caret::Step::LineLeft
            } else if word {
                caret::Step::WordLeft
            } else {
                caret::Step::Left
            }),
            Key::ArrowRight => stepped(if line {
                caret::Step::LineRight
            } else if word {
                caret::Step::WordRight
            } else {
                caret::Step::Right
            }),
            Key::Home => stepped(caret::Step::Start),
            Key::End => stepped(caret::Step::End),
            Key::A if modifiers.ctrl || modifiers.command => (
                text.to_owned(),
                caret::Selection {
                    anchor: 0,
                    ..caret::Selection::end(text)
                },
            ),
            Key::Enter => {
                let newline = match field.line_type {
                    UiInputLineType::SingleLine => false,
                    UiInputLineType::MultiLineSubmit => modifiers.shift,
                    UiInputLineType::MultiLineNewline => true,
                };
                if newline && field.allows_newlines() {
                    caret::insert(text, selection, "\n", field)
                } else {
                    if !repeat {
                        input.events.push(UiInput::Submit(owner.to_owned()));
                    }
                    return;
                }
            }
            _ => return,
        };
        self.edit(next, input);
    }

    /// Move on the current layout. An earlier event can have changed the
    /// text or the field can have taken focus before its first painting.
    fn move_field_row(
        &mut self,
        ctx: &egui::Context,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> bool {
        use egui::Key;
        enum Movement {
            Vertical { down: bool },
            Edge { end: bool, visual: bool },
            Horizontal { right: bool },
            Word { right: bool },
        }
        let movement = match key {
            Key::ArrowUp | Key::ArrowDown => Movement::Vertical {
                down: key == Key::ArrowDown,
            },
            Key::Home | Key::End => Movement::Edge {
                end: key == Key::End,
                visual: false,
            },
            Key::ArrowLeft | Key::ArrowRight if modifiers.mac_cmd => Movement::Edge {
                end: key == Key::ArrowRight,
                visual: true,
            },
            Key::ArrowLeft | Key::ArrowRight if modifiers.ctrl || modifiers.alt => Movement::Word {
                right: key == Key::ArrowRight,
            },
            Key::ArrowLeft | Key::ArrowRight => Movement::Horizontal {
                right: key == Key::ArrowRight,
            },
            _ => return false,
        };
        let Some(typing) = self.typing.as_mut() else {
            return false;
        };
        let Some(hit) = self
            .hits
            .iter()
            .find(|hit| hit.enabled && self.focus.as_deref() == Some(&hit.owner))
        else {
            return false;
        };
        let Some(field) = hit
            .input
            .as_ref()
            .filter(|input| input.field.allows_newlines())
        else {
            return false;
        };
        let place = typing.selection.field_place();
        let text_edge = match movement {
            Movement::Edge { end, visual: false } if modifiers.ctrl || modifiers.command => {
                Some(end)
            }
            _ => None,
        };
        let (to, column) = if let Some(end) = text_edge {
            (
                FieldCaret::edge(if end { typing.text.len() } else { 0 }, end),
                None,
            )
        } else {
            let family = self
                .fonts
                .family_for(ctx, &field.field.font)
                .unwrap_or_else(|| self.fonts.family(ctx));
            let font = egui::FontId::new(field.field.font_size * field.scale, family);
            let width = field_inner(hit.full, field.scale).width() - 2.0 * field.scale;
            let color = rgba(fade(field.field.text_color, field.opacity));
            let job =
                egui::text::LayoutJob::simple(typing.text.clone(), font, color, width.max(1.0));
            let laid = bidi_text::lay_out_field(ctx, job, field.align_right);
            match movement {
                Movement::Vertical { down } => laid.field_vertical(place, down, typing.column),
                Movement::Edge { end, visual } => (laid.field_edge(place, end, visual), None),
                Movement::Horizontal { right } => {
                    let selection = (!modifiers.shift && !typing.selection.is_empty())
                        .then(|| typing.selection.range());
                    (laid.field_horizontal(place, right, selection), None)
                }
                Movement::Word { right } => {
                    let onward = right != laid.field_row_reads_right_to_left(place.position);
                    let at = if onward {
                        caret::next_word(&typing.text, place.position.at)
                    } else {
                        caret::previous_word(&typing.text, place.position.at)
                    };
                    (
                        Caret {
                            at,
                            before: !onward,
                        }
                        .into(),
                        None,
                    )
                }
            }
        };
        typing.selection = typing.selection.moved_in_field(to, modifiers.shift);
        typing.column = column;
        typing.lit_at = self.tick;
        true
    }

    pub(crate) fn focused(&self, button: &ButtonEntry) -> bool {
        !self.pointer_mode && !self.world && self.focus.as_deref() == Some(&button.owner)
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

    fn layout(
        &mut self,
        frame: Option<&UiFrame>,
        screen: Rect,
        clip: Rect,
        session: &UiSession,
        pixels_per_point: f32,
    ) {
        self.hits.clear();
        self.on_screen.begin_layout();
        self.views.clear();
        self.drawn.clear();
        self.screen = Some(screen.intersect(clip));
        let mut canvases = HashSet::new();
        let mut newly_enabled = None;
        if let Some(frame) = frame.filter(|frame| frame.takes_pointer()) {
            for layer in &frame.plan.layers {
                self.rows.clear();
                self.row_views.clear();
                self.row_cuts.clear();
                self.row_fixed.clear();
                let clip_parents = frame.clip_parents(layer);
                // Each row's opacity times those above it: at 0 it takes no
                // input and focus skips it.
                let mut opacities: Vec<f32> = Vec::with_capacity(layer.rows.len());
                let scale = screen.height() / layer.reference_height;
                let mut first = None;
                for (index, row) in layer.rows.iter().enumerate() {
                    let parent = row.parent.map_or(screen, |index| self.rows[index]);
                    let mut rect = frame
                        .row_rect(row)
                        .map_or(parent, |rect| resolve_rect(parent, &rect, scale));
                    rect = placed_rect(frame, &row.elements, screen, rect, pixels_per_point);
                    let opacity =
                        row.parent.map_or(1.0, |index| opacities[index]) * frame.row_opacity(row);
                    opacities.push(opacity);
                    // A scrolling parent shifts this row.
                    if let Some(scroll) = row
                        .parent
                        .and_then(|index| layer.rows[index].scroll.as_ref())
                    {
                        let position = self.scroll_position(&scroll.id);
                        rect = rect.translate(scroll_view(scroll, parent, scale, position).1);
                    }
                    self.rows.push(rect);
                    // The nearest scrolling or Clip Children row above cuts
                    // it, within whatever cuts that row.
                    let cutter = UiFrame::clip_parent(layer, clip_parents.as_deref(), index);
                    let view = cutter.and_then(|index| self.row_views[index]);
                    let cut = cutter
                        .and_then(|index| self.row_cuts[index])
                        .map_or(clip, |cut| cut.intersect(clip));
                    let fixed = cutter.and_then(|index| self.row_fixed[index]);
                    if self.world && opacity > 0.0 && !row.elements.is_empty() {
                        self.drawn.push(rect.intersect(cut));
                    }
                    if !self.world && opacity > 0.0 {
                        for element in &row.elements {
                            let rot_scene::game_ui::UiElement::OnScreen { id, value } = element
                            else {
                                continue;
                            };
                            if frame.shows_control(value) {
                                let above = self.hits.len();
                                self.on_screen.add(id, value, rect, cut, above);
                            }
                        }
                    }
                    let (own_view, own_cut, own_fixed) = if let Some(scroll) = &row.scroll {
                        let (area, _, limit) = scroll_view(scroll, rect, scale, 0.0);
                        // Whatever clips the group clips its viewport and its bar.
                        // A group faded out takes no wheel, drag or bar press.
                        let outer = cut.intersect(if opacity > 0.0 { clip } else { Rect::NOTHING });
                        let bar = scroll_bar_zone(scroll, rect, scale)
                            .map(|(zone, thumb)| (zone.intersect(outer), thumb))
                            .filter(|(zone, _)| zone.is_positive());
                        self.views.push(View {
                            id: scroll.id.clone(),
                            viewport: area.intersect(outer),
                            area,
                            horizontal: scroll.horizontal,
                            from_right: scroll.horizontal && scroll.mirrored,
                            limit,
                            scale,
                            bar,
                            shown: frame.scroll_value(scroll),
                        });
                        let viewport = self.views[self.views.len() - 1].viewport;
                        // Its content moves under the rects above it, so
                        // they no longer decide what can take focus.
                        (Some(self.views.len() - 1), Some(viewport), None)
                    } else if frame.clips_children(row) {
                        let own = fixed.map_or(rect, |fixed| fixed.intersect(rect));
                        (view, Some(cut.intersect(rect)), Some(own))
                    } else {
                        (None, None, None)
                    };
                    self.row_views.push(own_view);
                    self.row_cuts.push(own_cut);
                    self.row_fixed.push(own_fixed);
                    let Some(button) = row.button.as_ref().filter(|_| opacity > 0.0) else {
                        continue;
                    };
                    let track = rect;
                    let full = rect;
                    let rect = rect.intersect(cut);
                    // A control scrolled out of view cannot be clicked, but
                    // focus can still move to it and bring it into view. One
                    // a Clip Children rect cuts away entirely takes neither.
                    let cut_away = fixed.is_some_and(|fixed| !fixed.intersect(full).is_positive());
                    if !rect.is_positive() && (view.is_none() || cut_away) {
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
                            FieldHit {
                                field: field.clone(),
                                shown: text.to_owned(),
                                text_change: frame
                                    .overrides
                                    .get(&button.id)
                                    .and_then(|entry| entry.input_text_change),
                                scale,
                                opacity,
                                align_right: frame.direction.right_to_left,
                            }
                        }),
                        toggle: frame.toggle_on(button),
                        full,
                        view,
                        dropdown: frame
                            .dropdown_value(button)
                            .map(|value| (value, frame.dropdown_options(button).len())),
                    });
                }
                canvases.insert(layer.canvas.clone());
                if let Some(first) = first.filter(|_| !self.canvases.contains(&layer.canvas)) {
                    newly_enabled = Some(first);
                }
            }
        }
        self.on_screen.end_layout();
        self.canvases = canvases;
        if let Some(owner) = newly_enabled.filter(|_| !self.world) {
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
                .find(|row| row.enabled && !self.world)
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
        self.sync_scroll();
        self.clamp_scroll();
        self.show_focus();
        self.sync_list(session);
    }

    /// Hold each group within its range when its content or size changed:
    /// a shorter list stays at its new end, not past it. A group with no
    /// area this frame, as in a minimized window, keeps its position.
    fn clamp_scroll(&mut self) {
        for view in &self.views {
            if !view.area.is_positive() {
                continue;
            }
            if let Some(position) = self.scroll.get_mut(&view.id) {
                *position = position.clamp(0.0, view.limit);
            }
        }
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
            self.sync_typing();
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
        let owner = &ordered[next].owner;
        if self.focus.as_ref() != Some(owner) {
            self.focus = Some(owner.clone());
            self.sync_typing();
        }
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
        if self
            .hits
            .iter()
            .any(|hit| hit.owner == owner && hit.dropdown.is_some())
        {
            self.toggle_dropdown(owner);
            return;
        }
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

    /// While an input field has focus, South submits, Up and Down move
    /// focus, and Start opens the menu. Other presses stop here. Releases
    /// pass so a control held before typing lets go, and the right stick
    /// and triggers read as centred.
    fn pad_in_field(
        &mut self,
        owner: String,
        pad: &mut GamepadFrame,
        session: &UiSession,
        input: &mut GameUiInput,
    ) {
        pad.events.retain_mut(|event| match event {
            GamepadEvent::Button(GamepadButton::Start, _) if session.menu_enabled => true,
            GamepadEvent::Button(GamepadButton::DpadUp | GamepadButton::DpadDown, _) => true,
            GamepadEvent::Button(GamepadButton::South, pressed) => {
                if *pressed && !self.submit_pad {
                    input.events.push(UiInput::Submit(owner.clone()));
                }
                self.submit_pad = *pressed;
                false
            }
            GamepadEvent::Button(_, pressed) => !*pressed,
            // Sideways on the left stick is the caret's, not focus.
            GamepadEvent::Axis(GamepadAxis::LeftY, _) => true,
            GamepadEvent::Axis(_, value) => {
                *value = 0.0;
                true
            }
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
        let mut pad = pad;
        // What is taken here still says which device the player uses.
        let before = crate::game_ui_device::Before::new(&ctx, pad.as_deref());
        let input = self.interact_events(
            ui,
            screen,
            frame,
            session,
            pad.as_deref_mut(),
            keyboard,
            pointer,
            capture_binding,
        );
        before.note(&ctx, pad.as_deref());
        input
    }

    #[allow(clippy::too_many_arguments)]
    fn interact_events(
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
        self.tick = session.tick;
        if self.paused != session.paused {
            // The game's input lets go as well.
            self.on_screen.clear();
        }
        self.paused = session.paused;
        self.layout(
            frame,
            screen,
            screen.intersect(ui.clip_rect()),
            session,
            ctx.pixels_per_point(),
        );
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
            self.fingers.clear();
            self.on_screen.clear();
            self.hover = None;
            self.drag = None;
            self.thumb_hover = None;
            self.selecting = false;
        }
        // Text copied or cut from a field, sent to the clipboard once the
        // input is released.
        let mut copied = None;
        let mut on_ui = Vec::new();
        let mut result = GameUiInput::default();
        if capture_binding {
            self.on_screen.clear();
            if keyboard
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                result.events.push(UiInput::CancelCapture);
                result.keyboard = true;
            }
            return result;
        }
        // Release egui's input lock before routing. A row movement can
        // lay out the text changed by an earlier event in this pass.
        let (hover, double_click, events) = ctx.input_mut(|input| {
            (
                input.pointer.hover_pos(),
                input
                    .pointer
                    .button_double_clicked(egui::PointerButton::Primary),
                std::mem::take(&mut input.events),
            )
        });
        self.hover_pos = hover;
        let mut pass = Pass {
            ctx: &ctx,
            hover,
            double_click,
            keyboard,
            pointer,
            menu_enabled: session.menu_enabled,
            copied: &mut copied,
            result: &mut result,
        };
        self.fingers.begin_frame();
        let mut remaining = Vec::with_capacity(events.len());
        let mut events = events.into_iter().peekable();
        while let Some(event) = events.next() {
            let keep = match self.route(&event, events.peek(), pointer, &mut on_ui) {
                fingers::Route::Canvas => self.canvas_event(&event, &mut pass),
                fingers::Route::Game => true,
                fingers::Route::Taken => false,
                fingers::Route::CanvasAs(other) => {
                    self.canvas_event(&other, &mut pass);
                    true
                }
            };
            if keep {
                remaining.push(event);
            }
        }
        ctx.input_mut(|input| input.events = remaining);
        for finger in on_ui {
            crate::native_touch::note_ui_finger(&ctx, finger);
        }
        result.pointer |= self.on_screen.note(&ctx);
        if let Some(pad) = pad.filter(|_| keyboard) {
            if pad.device_changed || !pad.connected {
                self.axes = [0.0; 2];
                self.direction = None;
                self.submit_pad = false;
            }
            if let Some(owner) = self.field().map(|(owner, _)| owner.to_owned()) {
                self.pad_in_field(owner, pad, session, &mut result);
            }
            self.list_pad(pad, session, &mut result);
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
        if let Some(text) = copied {
            ctx.copy_text(text);
        }
        result.pointer |= self.pointer_owned;
        self.report_scroll(&mut result);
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

    /// What the controls do with one event. Returns whether the game may
    /// still have it.
    fn canvas_event(&mut self, event: &egui::Event, pass: &mut Pass<'_>) -> bool {
        let Pass {
            ctx,
            hover,
            double_click,
            keyboard,
            pointer,
            menu_enabled,
            ref mut copied,
            ref mut result,
        } = *pass;
        if self.list_open() && self.list_event(event, pointer, keyboard, result) {
            return false;
        }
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
                    let along = if view.from_right && delta.x != 0.0 {
                        -delta.x
                    } else if view.horizontal && delta.x != 0.0 {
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
                if self.drag_to(pos) {
                    // The group moves under the pointer: no control is hovered.
                    self.hover = None;
                } else {
                    self.thumb_hover = self.thumb_at(pos);
                }
                // Dragging a pressed slider follows the pointer anywhere.
                let dragged = self.pressed.as_ref().and_then(|owner| {
                    let hit = self.hits.iter().find(|hit| hit.owner == *owner)?;
                    Some((owner.clone(), hit.value_at(pos)?))
                });
                if let Some((owner, value)) = dragged {
                    self.set_slider(owner, value, result);
                }
                if self.selecting {
                    self.drag_field(pos);
                }
            }
            egui::Event::PointerGone => {
                self.hover = None;
                self.thumb_hover = None;
                self.pointer_mode = self.pointer_owned;
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            } if pointer => {
                if pressed {
                    // A scrolling group's bar is drawn over its items.
                    if let Some(index) = self.bar_at(pos) {
                        self.press_bar(index, pos);
                        self.pointer_owned = true;
                        self.pointer_mode = true;
                        self.pressed = None;
                        result.pointer = true;
                        return false;
                    }
                    // Inside a group with something to scroll, a press
                    // may become a drag of its content.
                    let scrolls = self
                        .views
                        .iter()
                        .any(|view| view.limit > 0.0 && view.viewport.contains(pos));
                    if let Some(hit) = self.hit(pos) {
                        let owner = hit.enabled.then(|| hit.owner.clone());
                        let start = owner.clone().zip(hit.value_at(pos));
                        let slider = hit.slider.as_ref().map(|(slider, ..)| {
                            matches!(
                                slider.direction,
                                UiFillDirection::Left | UiFillDirection::Right
                            )
                        });
                        let field = owner.is_some() && hit.input.is_some();
                        if let Some((owner, value)) = start {
                            self.set_slider(owner, value, result);
                        }
                        self.pointer_owned = true;
                        self.pointer_mode = true;
                        self.focus = owner.clone().or_else(|| self.focus.clone());
                        // A pointer press does not scroll to what it pressed.
                        self.shown_focus.clone_from(&self.focus);
                        self.pressed = owner;
                        self.drag = scrolls.then_some(Drag::Pending { start: pos, slider });
                        if field {
                            // A press in a field places its caret and
                            // a drag selects instead of scrolling.
                            self.sync_typing();
                            self.press_field(pos, modifiers.shift);
                            self.drag = None;
                        }
                        result.pointer = true;
                        return false;
                    }
                    if scrolls {
                        self.pointer_owned = true;
                        self.pointer_mode = true;
                        self.pressed = None;
                        self.drag = Some(Drag::Pending {
                            start: pos,
                            slider: None,
                        });
                        result.pointer = true;
                        return false;
                    }
                } else if self.pointer_owned {
                    if self.selecting && double_click {
                        self.select_word();
                    }
                    self.selecting = false;
                    self.pointer_owned = false;
                    self.drag = None;
                    let pressed = self.pressed.take();
                    if self
                        .hit(pos)
                        .filter(|hit| hit.enabled && hit.slider.is_none() && hit.input.is_none())
                        .is_some_and(|hit| pressed.as_deref() == Some(&hit.owner))
                    {
                        self.activate(pressed.expect("hit was pressed"), result);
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
            } if keyboard && menu_enabled && modifiers == egui::Modifiers::NONE => {
                if pressed && !repeat {
                    result.events.push(UiInput::Menu);
                }
                result.keyboard = true;
                return false;
            }
            // An input field with the keyboard takes what is typed.
            egui::Event::Text(ref typed) if keyboard && self.field().is_some() => {
                self.type_text(typed, result);
                result.keyboard = true;
                return false;
            }
            // Copy and cut take the selection; paste types at the caret.
            egui::Event::Copy | egui::Event::Cut if keyboard && self.field().is_some() => {
                let cut = matches!(event, egui::Event::Cut);
                if let Some(text) = self.take_selection(cut, result) {
                    **copied = Some(text);
                }
                result.keyboard = true;
                return false;
            }
            egui::Event::Paste(ref pasted) if keyboard && self.field().is_some() => {
                self.type_text(pasted, result);
                result.keyboard = true;
                return false;
            }
            // Editing keys stay in the field. Tab moves focus, as do Up
            // and Down in a single-line field.
            egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } if keyboard
                && self.field().is_some_and(|(_, field)| {
                    field_keeps(key, modifiers, field.allows_newlines())
                }) =>
            {
                if pressed {
                    self.field_key(ctx, key, modifiers, repeat, result);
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
                        self.direct(dir, result);
                    }
                } else if key == egui::Key::Tab {
                    if pressed {
                        self.tab(modifiers.shift);
                    }
                } else if matches!(key, egui::Key::Space | egui::Key::Enter) {
                    self.submit_key = pressed;
                    if pressed && !repeat {
                        self.submit(result);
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
    }
}

/// What a pass knows while its events are looked at.
struct Pass<'a> {
    ctx: &'a egui::Context,
    hover: Option<Pos2>,
    double_click: bool,
    keyboard: bool,
    pointer: bool,
    menu_enabled: bool,
    /// Text copied or cut from a field.
    copied: &'a mut Option<String>,
    result: &'a mut GameUiInput,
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
            rect_id: String::new(),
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
                dropdown: None,
            }),
            mirrored: false,
        })
        .collect();
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "test-menu".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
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
            rect_id: String::new(),
            layout_controlled: false,
            scroll: None,
            clip: None,
            parent: None,
            rect: Some(panel),
            elements: Vec::new(),
            button: None,
            mirrored: false,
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
                rect_id: String::new(),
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
                    dropdown: None,
                }),
                mirrored: false,
            });
        }
        let frame = UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "menu".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
                    mirror: false,
                }],
                has_buttons: true,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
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
                    set: None,
                    interaction: None,
                    processors: Default::default(),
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
            rect_id: String::new(),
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
                dropdown: None,
            }),
            mirrored: false,
        };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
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
            rect_id: String::new(),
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
                dropdown: None,
            }),
            mirrored: false,
        };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "settings".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        row("volume", [-80.0, -10.0], [80.0, 10.0], Some(slider)),
                        row("back", [-40.0, -60.0], [40.0, -30.0], None),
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
                rect_id: String::new(),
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
                    dropdown: None,
                }),
                mirrored: false,
            };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "entry".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        row("name", [-80.0, -15.0], [80.0, 15.0], Some(field)),
                        row("ok", [-40.0, -60.0], [40.0, -30.0], None),
                    ],
                    mirror: false,
                }],
                has_buttons: true,
            }),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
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
            direction: Default::default(),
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

    /// Both hosts take the keyboard back from the game on a Ctrl or Alt the
    /// game does not use. In an input field Ctrl+Left and Ctrl+V are typing.
    #[test]
    fn ctrl_in_a_field_keeps_the_keyboard_until_a_shortcut_the_field_has_no_use_for() {
        let conflicts = |typing: bool, pressed_key: Option<(egui::Key, bool)>, modifiers| {
            let ctx = egui::Context::default();
            let mut nav = GameUiNavigation::default();
            let frame = input_frame(UiInputField::default(), None);
            if typing {
                pass(&ctx, &mut nav, &frame, Vec::new(), None);
            }
            let mut events = vec![egui::Event::ModifiersChanged(modifiers)];
            events.extend(pressed_key.map(|(key, pressed)| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }));
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut conflict = false;
            let mut output = ctx.run_ui(input, |ui| {
                conflict = crate::conflicting_modifiers(ui.ctx(), None);
            });
            output.textures_delta.clear();
            conflict
        };
        use egui::{Key, Modifiers};
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        for modifiers in [ctrl, Modifiers::ALT] {
            assert!(conflicts(false, None, modifiers), "no field");
            assert!(!conflicts(true, None, modifiers), "held alone");
            for key in [Key::ArrowLeft, Key::Home, Key::Backspace, Key::A, Key::V] {
                assert!(conflicts(false, Some((key, true)), modifiers), "{key:?}");
                assert!(!conflicts(true, Some((key, true)), modifiers), "{key:?}");
            }
            assert!(conflicts(true, Some((Key::S, true)), modifiers));
            assert!(!conflicts(true, Some((Key::S, false)), modifiers));
        }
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
    fn a_focused_field_keeps_raw_keys_from_gameplay_too() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = input_frame(UiInputField::default(), None);
        let mut gameplay = KeyEventAccumulator::new(Default::default()).unwrap();
        let (_, native) = pass(&ctx, &mut nav, &frame, letter(egui::Key::W, "w"), None);
        assert_eq!(nav.focus.as_deref(), Some("name"));
        gameplay.native_frame(&native);
        assert!(
            gameplay.take_snapshot().raw_keys().is_empty(),
            "a key typed into the field is not a raw key for scripts"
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
                dropdown: None,
            })
        };
        let mut rows = vec![UiRow {
            owner_index: 0,
            rect_id: String::new(),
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
                component: "list-layout".into(),
                horizontal: false,
                padding: [0.0; 4],
                content: 230.0,
                mirrored: false,
            }),
            clip: None,
            mirrored: false,
        }];
        for index in 0..6 {
            let top = index as f32 * 40.0;
            rows.push(UiRow {
                owner_index: 0,
                rect_id: String::new(),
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
                mirrored: false,
            });
        }
        rows.push(UiRow {
            owner_index: 0,
            rect_id: String::new(),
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
            mirrored: false,
        });
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "lists".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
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
        // It clicks nothing; it reports where the list is now.
        assert!(turned.pointer);
        assert_eq!(
            turned.events,
            [UiInput::Scrolled("list".into(), 40.0 / 130.0)]
        );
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

    fn mouse(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn moved(x: f32, y: f32) -> egui::Event {
        egui::Event::PointerMoved(egui::pos2(x, y))
    }

    fn clicks(events: &[UiInput]) -> Vec<&UiInput> {
        events
            .iter()
            .filter(|event| !matches!(event, UiInput::Scrolled(..)))
            .collect()
    }

    #[test]
    fn a_short_press_in_a_list_clicks_and_a_drag_scrolls_without_clicking() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        // Item 0 spans y 50 to 80. Five pixels of wobble is still a click.
        let at = egui::pos2(100.0, 60.0);
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![moved(100.0, 60.0), mouse(at, true)],
            None,
        );
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 55.0)], None);
        let (up, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 55.0), false)],
            None,
        );
        assert_eq!(up.events, [UiInput::Click("item-0".into())]);
        assert_eq!(nav.scroll_position("list"), 0.0);

        // Past eight pixels along the list it drags: the content follows
        // the pointer from there, and the release clicks nothing.
        pass(&ctx, &mut nav, &frame, vec![mouse(at, true)], None);
        let (start, _) = pass(&ctx, &mut nav, &frame, vec![moved(100.0, 40.0)], None);
        assert!(start.events.is_empty() && start.pointer);
        let (drag, _) = pass(&ctx, &mut nav, &frame, vec![moved(100.0, 10.0)], None);
        assert_eq!(nav.scroll_position("list"), 30.0);
        assert_eq!(
            drag.events,
            [UiInput::Scrolled("list".into(), 30.0 / 130.0)]
        );
        // It follows the pointer outside the list, and stops at the end.
        pass(&ctx, &mut nav, &frame, vec![moved(150.0, -400.0)], None);
        assert_eq!(nav.scroll_position("list"), 130.0);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 20.0)], None);
        assert_eq!(
            nav.scroll_position("list"),
            20.0,
            "back to 20 above the start"
        );
        let (released, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 20.0), false)],
            None,
        );
        assert!(clicks(&released.events).is_empty(), "{:?}", released.events);
        assert!(!nav.owns_pointer());
        // Dragging down shows what is above, and stops at the start.
        pass(&ctx, &mut nav, &frame, vec![mouse(at, true)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 70.0)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 80.0)], None);
        assert_eq!(nav.scroll_position("list"), 10.0);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 400.0)], None);
        assert_eq!(nav.scroll_position("list"), 0.0);
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 400.0), false)],
            None,
        );

        // Sideways movement does not drag a column: the press still clicks.
        pass(&ctx, &mut nav, &frame, vec![mouse(at, true)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(150.0, 62.0)], None);
        let (side, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(150.0, 62.0), false)],
            None,
        );
        assert_eq!(side.events, [UiInput::Click("item-0".into())]);
        assert_eq!(nav.scroll_position("list"), 0.0);
    }

    #[test]
    fn a_press_inside_a_list_is_the_lists_and_does_not_reach_gameplay() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        // Between items 0 and 1: no control, but inside the list.
        let gap = egui::pos2(100.0, 85.0);
        let (down, gameplay) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![moved(100.0, 85.0), mouse(gap, true)],
            None,
        );
        assert!(down.pointer && nav.owns_pointer());
        assert!(
            gameplay.transitions.is_empty(),
            "gameplay must not see the press"
        );
        // A drag from there scrolls too.
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 70.0)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 45.0)], None);
        assert_eq!(nav.scroll_position("list"), 25.0);
        let (up, gameplay) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 45.0), false)],
            None,
        );
        assert!(up.pointer && clicks(&up.events).is_empty());
        assert!(gameplay.transitions.is_empty(), "nor the release");
        // Outside the list a press is still the game's.
        let (outside, gameplay) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(5.0, 5.0), true)],
            None,
        );
        assert!(!outside.pointer);
        assert!(!gameplay.transitions.is_empty());
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(5.0, 5.0), false)],
            None,
        );
        // So is one in a list with nothing to scroll.
        let mut plain = GameUiNavigation::default();
        let still = list_frame(false);
        pass(&ctx, &mut plain, &still, Vec::new(), None);
        let (fits, gameplay) = pass(&ctx, &mut plain, &still, vec![mouse(gap, true)], None);
        assert!(!fits.pointer);
        assert!(!gameplay.transitions.is_empty());
    }

    #[test]
    fn a_slider_in_a_list_keeps_a_drag_across_the_list_and_gives_one_along_it() {
        let ctx = egui::Context::default();
        let mut frame = list_frame(true);
        // Item 1, y 90 to 120 across x 20 to 180, is a sideways slider.
        Arc::make_mut(&mut frame.plan).layers[0].rows[2]
            .button
            .as_mut()
            .unwrap()
            .slider = Some(UiSlider::default());
        let mut nav = GameUiNavigation::default();
        let at = egui::pos2(100.0, 105.0);
        let (down, _) = pass(&ctx, &mut nav, &frame, vec![mouse(at, true)], None);
        assert_eq!(down.events, [changed("item-1", 0.5)]);
        // Across the list, with some wobble along it, the slider follows.
        let (across, _) = pass(&ctx, &mut nav, &frame, vec![moved(60.0, 111.0)], None);
        assert_eq!(across.events, [changed("item-1", 0.25)]);
        let (far, _) = pass(&ctx, &mut nav, &frame, vec![moved(40.0, 95.0)], None);
        assert_eq!(far.events, [changed("item-1", 0.125)]);
        assert_eq!(nav.scroll_position("list"), 0.0);
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(40.0, 95.0), false)],
            None,
        );

        // Mostly along the list, the press becomes a scroll and the slider stops.
        let mut nav = GameUiNavigation::default();
        pass(&ctx, &mut nav, &frame, vec![mouse(at, true)], None);
        let (start, _) = pass(&ctx, &mut nav, &frame, vec![moved(97.0, 80.0)], None);
        assert!(start.events.is_empty(), "{:?}", start.events);
        let (drag, _) = pass(&ctx, &mut nav, &frame, vec![moved(90.0, 60.0)], None);
        assert_eq!(
            drag.events,
            [UiInput::Scrolled("list".into(), 20.0 / 130.0)]
        );
        let (up, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(90.0, 60.0), false)],
            None,
        );
        assert!(clicks(&up.events).is_empty());
    }

    /// An outer column, x 20 to 180 and y 50 to 150, holding an inner
    /// column 60 high at its top and one button below that.
    fn nested_frame() -> UiFrame {
        use rot_scene::game_ui::UiScroll;
        let scroll = |id: &str, content| {
            Some(UiScroll {
                id: id.into(),
                component: format!("{id}-layout"),
                horizontal: false,
                padding: [0.0; 4],
                content,
                mirrored: false,
            })
        };
        let item = |owner: String, parent, top: f32, height: f32| UiRow {
            owner_index: 0,
            rect_id: String::new(),
            layout_controlled: false,
            parent: Some(parent),
            rect: Some(UiRect::anchored(
                [0.0, 1.0],
                [1.0, 1.0],
                [0.0, -top - height],
                [0.0, -top],
            )),
            elements: Vec::new(),
            button: Some(ButtonEntry {
                id: format!("{owner}-control"),
                owner,
                style: UiButton::default(),
                slider: None,
                input: None,
                toggle: None,
                dropdown: None,
            }),
            scroll: None,
            clip: Some(parent),
            mirrored: false,
        };
        let mut rows = vec![
            UiRow {
                owner_index: 0,
                rect_id: String::new(),
                layout_controlled: false,
                parent: None,
                rect: Some(UiRect {
                    offset_min: [-80.0, -50.0],
                    offset_max: [80.0, 50.0],
                    ..UiRect::default()
                }),
                elements: Vec::new(),
                button: None,
                scroll: scroll("outer", 300.0),
                clip: None,
                mirrored: false,
            },
            UiRow {
                button: None,
                scroll: scroll("inner", 200.0),
                ..item(String::new(), 0, 0.0, 60.0)
            },
        ];
        for index in 0..5 {
            rows.push(item(format!("inner-{index}"), 1, index as f32 * 40.0, 30.0));
        }
        rows.push(item("outer-item".into(), 0, 70.0, 30.0));
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "nested".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows,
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

    #[test]
    fn a_drag_in_a_list_inside_a_list_scrolls_the_inner_one() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = nested_frame();
        // Inner item 0 spans y 50 to 80.
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 70.0), true)],
            None,
        );
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 60.0)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 30.0)], None);
        assert_eq!(
            (nav.scroll_position("inner"), nav.scroll_position("outer")),
            (30.0, 0.0)
        );
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 30.0), false)],
            None,
        );
        // Below the inner list, the outer one drags.
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 135.0), true)],
            None,
        );
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 120.0)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 100.0)], None);
        assert_eq!(
            (nav.scroll_position("inner"), nav.scroll_position("outer")),
            (30.0, 20.0)
        );
    }

    #[test]
    fn dragging_the_thumb_maps_to_the_list_and_a_press_on_the_track_pages() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        // A 100-high viewport over 230 of content: the thumb is 100 * 100 / 230
        // long and travels the rest of the track, y 50 to 150. The bar is 4
        // wide at x 176 to 180; the pointer reaches it from x 168.
        let thumb = 100.0 * 100.0 / 230.0;
        let travel = 100.0 - thumb;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let grab = egui::pos2(170.0, 60.0);
        let (down, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![moved(170.0, 60.0), mouse(grab, true)],
            None,
        );
        assert!(
            down.pointer && down.events.is_empty(),
            "the item under the bar is not pressed"
        );
        assert_eq!(nav.thumb_state("list"), (true, true));
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![moved(170.0, 60.0 + travel)],
            None,
        );
        assert!(
            near(nav.scroll_position("list"), 130.0),
            "{}",
            nav.scroll_position("list")
        );
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![moved(170.0, 60.0 + travel * 0.5)],
            None,
        );
        assert!(
            near(nav.scroll_position("list"), 65.0),
            "{}",
            nav.scroll_position("list")
        );
        pass(&ctx, &mut nav, &frame, vec![moved(0.0, 500.0)], None);
        assert_eq!(nav.scroll_position("list"), 130.0, "held past the end");
        pass(&ctx, &mut nav, &frame, vec![moved(0.0, -500.0)], None);
        assert_eq!(nav.scroll_position("list"), 0.0, "and before the start");
        let (up, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(0.0, -500.0), false)],
            None,
        );
        assert!(clicks(&up.events).is_empty());
        assert!(!nav.thumb_state("list").1);

        // Below the thumb the track pages down a viewport, then to the end.
        let track = egui::pos2(170.0, 140.0);
        for expected in [100.0, 130.0] {
            pass(&ctx, &mut nav, &frame, vec![mouse(track, true)], None);
            let (up, _) = pass(&ctx, &mut nav, &frame, vec![mouse(track, false)], None);
            assert!(clicks(&up.events).is_empty());
            assert_eq!(nav.scroll_position("list"), expected);
        }
        // Holding the track does not drag. Above the thumb it pages up.
        let above = egui::pos2(170.0, 60.0);
        pass(&ctx, &mut nav, &frame, vec![mouse(above, true)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(170.0, 140.0)], None);
        assert_eq!(nav.scroll_position("list"), 30.0);
        pass(&ctx, &mut nav, &frame, vec![mouse(above, false)], None);
    }

    #[test]
    fn the_thumb_is_lighter_under_the_pointer_and_lighter_again_held() {
        use crate::game_ui::{scroll_thumb_color, GameUiPainter};
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        let mut painter = GameUiPainter::default();
        let textures = crate::TextureMap::new();
        // The thumb's fill as painted.
        let mut thumb = |nav: &mut GameUiNavigation, events| {
            pass(&ctx, nav, &frame, events, None);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    let layer = ui.ctx().layer_painter(egui::LayerId::background());
                    painter.paint_with_navigation(&layer, screen, &frame, &textures, Some(&*nav));
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.rect.left() == 176.0 => Some(rect.fill),
                    _ => None,
                })
                .expect("a painted thumb")
        };
        let normal = thumb(&mut nav, vec![moved(100.0, 100.0)]);
        let hovered = thumb(&mut nav, vec![moved(178.0, 60.0)]);
        let below = thumb(&mut nav, vec![moved(178.0, 140.0)]);
        let held = thumb(
            &mut nav,
            vec![moved(178.0, 60.0), mouse(egui::pos2(178.0, 60.0), true)],
        );
        assert_eq!(normal, scroll_thumb_color(false, false));
        assert_eq!(hovered, scroll_thumb_color(true, false));
        assert_eq!(below, normal, "the track below it is not the thumb");
        assert_eq!(held, scroll_thumb_color(true, true));
        let light = |color: egui::Color32| i32::from(color.a());
        assert!(light(normal) < light(hovered) && light(hovered) < light(held));
    }

    #[test]
    fn a_scripts_position_moves_the_list_and_the_runtimes_echo_does_not() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = list_frame(true);
        let show = |frame: &mut UiFrame, position: f32| {
            Arc::make_mut(&mut frame.overrides).insert(
                "list-layout".into(),
                rot_scene::game_ui::UiOverride {
                    value: Some(position),
                    ..Default::default()
                },
            );
        };
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 100.0)], None);
        let (first, _) = pass(&ctx, &mut nav, &frame, vec![wheel(-1.0)], None);
        let sent = 40.0 / 130.0;
        assert_eq!(first.events, [UiInput::Scrolled("list".into(), sent)]);
        // The runtime shows the first position after the player has moved on.
        let (second, _) = pass(&ctx, &mut nav, &frame, vec![wheel(-1.0)], None);
        assert_eq!(
            second.events,
            [UiInput::Scrolled("list".into(), 80.0 / 130.0)]
        );
        show(&mut frame, sent);
        let (echo, _) = pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert!(echo.events.is_empty());
        assert_eq!(
            nav.scroll_position("list"),
            80.0,
            "an echo does not pull it back"
        );
        // A script's position moves it, and is not reported back.
        show(&mut frame, 0.0);
        let (set, _) = pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert!(set.events.is_empty(), "{:?}", set.events);
        assert_eq!(nav.scroll_position("list"), 0.0);
        show(&mut frame, 0.5);
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.scroll_position("list"), 65.0);
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(top_of(&nav, "item-0"), 50.0 - 65.0, "the items follow");
    }

    #[test]
    fn a_focused_field_keeps_the_gamepad_from_gameplay_but_submits_and_moves_on() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = input_frame(UiInputField::default(), None);
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.focus.as_deref(), Some("name"));
        // Face buttons, shoulders, the right stick and the triggers are the
        // game's controls; sideways on the D-pad or stick stays in the field.
        let mut pad = GamepadFrame {
            connected: true,
            events: vec![
                GamepadEvent::Button(GamepadButton::East, true),
                GamepadEvent::Button(GamepadButton::West, true),
                GamepadEvent::Button(GamepadButton::North, true),
                GamepadEvent::Button(GamepadButton::RightShoulder, true),
                GamepadEvent::Button(GamepadButton::DpadLeft, true),
                GamepadEvent::Axis(GamepadAxis::RightX, 0.9),
                GamepadEvent::Axis(GamepadAxis::RightTrigger, 1.0),
                GamepadEvent::Axis(GamepadAxis::LeftX, -0.9),
                GamepadEvent::Button(GamepadButton::South, true),
            ],
            ..Default::default()
        };
        let (typing, _) = pass(&ctx, &mut nav, &frame, Vec::new(), Some(&mut pad));
        assert_eq!(nav.focus.as_deref(), Some("name"));
        // South submits the field, as Enter does.
        assert_eq!(typing.events, [UiInput::Submit("name".into())]);
        let button = |buttons: Vec<GamepadButton>| ActionKind::Button {
            keys: Vec::new(),
            mouse_buttons: Vec::new(),
            gamepad_buttons: buttons,
        };
        let axis = |axis| ActionKind::Axis1d {
            negative: Vec::new(),
            positive: Vec::new(),
            mouse: None,
            gamepad: Some(axis),
            sensitivity: 1.0,
        };
        let mut actions = KeyEventAccumulator::new(
            [
                (
                    "jump",
                    button(vec![
                        GamepadButton::East,
                        GamepadButton::West,
                        GamepadButton::North,
                        GamepadButton::RightShoulder,
                        GamepadButton::DpadLeft,
                        GamepadButton::South,
                    ]),
                ),
                ("look", axis(GamepadAxis::RightX)),
                ("throttle", axis(GamepadAxis::RightTrigger)),
                ("steer", axis(GamepadAxis::LeftX)),
            ]
            .into_iter()
            .map(|(id, kind)| {
                (
                    id.to_owned(),
                    rot_scene::input::ActionDefinition {
                        label: None,
                        set: None,
                        interaction: None,
                        processors: Default::default(),
                        kind,
                    },
                )
            })
            .collect(),
        )
        .unwrap();
        actions.gamepad_frame(&pad);
        let gameplay = actions.take_snapshot();
        assert_eq!(
            gameplay.get("jump"),
            Some(&rot_scene::input::ActionValue::Button(
                rot_scene::input::ButtonState::default()
            )),
            "{:?}",
            pad.events
        );
        for id in ["look", "throttle", "steer"] {
            assert_eq!(
                gameplay.get(id),
                Some(&rot_scene::input::ActionValue::Axis1d { value: 0.0 }),
                "{id}: {:?}",
                pad.events
            );
        }
        // The D-pad's Down still moves focus on, as the Down arrow does.
        let mut down = GamepadFrame {
            connected: true,
            events: vec![GamepadEvent::Button(GamepadButton::DpadDown, true)],
            ..Default::default()
        };
        pass(&ctx, &mut nav, &frame, Vec::new(), Some(&mut down));
        assert_eq!(nav.focus.as_deref(), Some("ok"));
        assert!(down.events.is_empty());
    }

    /// The same frame with the list's content this long.
    fn with_content(frame: &UiFrame, content: f32) -> UiFrame {
        let mut frame = frame.clone();
        let plan = Arc::make_mut(&mut frame.plan);
        plan.layers[0].rows[0].scroll.as_mut().unwrap().content = content;
        frame
    }

    #[test]
    fn a_shorter_list_clamps_its_scroll_position_to_the_new_end() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = list_frame(true);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 100.0)], None);
        pass(&ctx, &mut nav, &frame, vec![wheel(-10.0)], None);
        assert_eq!(nav.scroll_position("list"), 130.0);
        // A Layout edit in Play leaves 110 of content in the 100-high viewport.
        let shorter = with_content(&frame, 110.0);
        pass(&ctx, &mut nav, &shorter, Vec::new(), None);
        assert_eq!(nav.scroll_position("list"), 10.0, "held at the new end");
        // One line up moves it at once, back to the start.
        pass(&ctx, &mut nav, &shorter, vec![wheel(1.0)], None);
        assert_eq!(nav.scroll_position("list"), 0.0);
        // Grown again, it stays where it was shown.
        pass(&ctx, &mut nav, &shorter, vec![wheel(-1.0)], None);
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.scroll_position("list"), 10.0);
    }

    /// The list with text rows and nothing a player can click or focus.
    fn text_list_frame() -> UiFrame {
        let mut frame = list_frame(true);
        let plan = Arc::make_mut(&mut frame.plan);
        plan.has_buttons = false;
        for row in &mut plan.layers[0].rows {
            row.button = None;
        }
        frame
    }

    #[test]
    fn a_list_of_text_alone_scrolls_with_the_wheel_a_drag_and_a_script() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = text_list_frame();
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 100.0)], None);
        let (turned, native) = pass(&ctx, &mut nav, &frame, vec![wheel(-1.0)], None);
        assert!(turned.pointer);
        assert_eq!(nav.scroll_position("list"), 40.0);
        assert_eq!(native.scroll, 0.0, "the wheel did not reach gameplay");
        // A drag up the list shows what is below.
        let at = egui::pos2(100.0, 60.0);
        pass(&ctx, &mut nav, &frame, vec![mouse(at, true)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 40.0)], None);
        pass(&ctx, &mut nav, &frame, vec![moved(100.0, 10.0)], None);
        // The drag starts at y 40, so 30 more pixels on from 40.
        assert_eq!(nav.scroll_position("list"), 70.0);
        let (released, _) = pass(
            &ctx,
            &mut nav,
            &frame,
            vec![mouse(egui::pos2(100.0, 10.0), false)],
            None,
        );
        assert!(clicks(&released.events).is_empty());
        // A script's position shows too.
        Arc::make_mut(&mut frame.overrides).insert(
            "list-layout".into(),
            rot_scene::game_ui::UiOverride {
                value: Some(0.5),
                ..Default::default()
            },
        );
        pass(&ctx, &mut nav, &frame, Vec::new(), None);
        assert_eq!(nav.scroll_position("list"), 65.0);
    }
}
