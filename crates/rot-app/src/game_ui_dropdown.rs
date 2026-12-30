//! A Dropdown's open list: where it sits, and how the pointer, keyboard and
//! gamepad move through it. Part of Game UI navigation.
//!
//! The list opens below its control, or above it when there is more room
//! there, as wide as the control with rows as tall as it. It shows at most
//! `UiDropdown::VISIBLE_ROWS` rows and scrolls past them. It draws after
//! every other row of its Canvas and is clipped only by the Game view, so it
//! is above its siblings and outside any scrolling list that holds the
//! control. One list is open at a time.
use super::{Direction, GameUiNavigation};
use crate::egui;
use egui::{pos2, vec2, Pos2, Rect};
use rot_scene::game_ui::{UiDropdown, UiInput, UiSession};
use rot_scene::input::{GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame};

/// The open list of one Dropdown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OpenList {
    pub(crate) owner: String,
    /// The row the pointer, the arrows or the D-pad last marked.
    pub(crate) highlight: usize,
    /// The first row shown.
    pub(crate) first: usize,
    /// The row a pointer press began on: chosen if released over it.
    pressed: Option<usize>,
}

/// Where an open list sits for a control, and its rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ListGeometry {
    pub(crate) rect: Rect,
    /// Height of one row: the control's own height.
    pub(crate) row: f32,
    /// Rows shown at once.
    pub(crate) rows: usize,
}

impl ListGeometry {
    /// The list of `count` options for a control at `control` on `screen`.
    pub(crate) fn new(control: Rect, screen: Rect, count: usize) -> Self {
        let rows = count.min(UiDropdown::VISIBLE_ROWS);
        let row = control.height().max(1.0);
        let height = row * rows as f32;
        let below = screen.bottom() - control.bottom();
        let above = control.top() - screen.top();
        let top = if height <= below || below >= above {
            control.bottom()
        } else {
            control.top() - height
        };
        Self {
            rect: Rect::from_min_size(pos2(control.left(), top), vec2(control.width(), height)),
            row,
            rows,
        }
    }

    /// The rectangle of option `index` when the list shows from `first`.
    pub(crate) fn row_rect(&self, index: usize, first: usize) -> Rect {
        let top = self.rect.top() + (index as f32 - first as f32) * self.row;
        Rect::from_min_size(
            pos2(self.rect.left(), top),
            vec2(self.rect.width(), self.row),
        )
    }

    /// The option under a point, when the list shows from `first`.
    pub(crate) fn row_at(&self, pos: Pos2, first: usize, count: usize) -> Option<usize> {
        if !self.rect.contains(pos) {
            return None;
        }
        let index = first + ((pos.y - self.rect.top()) / self.row) as usize;
        (index < count).then_some(index)
    }
}

/// The first row to show so that `highlight` is in view.
fn keep_in_view(first: usize, highlight: usize, count: usize) -> usize {
    let rows = count.min(UiDropdown::VISIBLE_ROWS);
    let first = if highlight < first {
        highlight
    } else if highlight >= first + rows {
        highlight + 1 - rows
    } else {
        first
    };
    first.min(count.saturating_sub(rows))
}

impl GameUiNavigation {
    /// The open list of this control: its marked row and the first row shown.
    pub(crate) fn open_list(&self, owner: &str) -> Option<(usize, usize)> {
        self.list
            .as_ref()
            .filter(|list| list.owner == owner)
            .map(|list| (list.highlight, list.first))
    }

    /// Whether a list is open.
    pub(crate) fn list_open(&self) -> bool {
        self.list.is_some()
    }

    /// The value a Dropdown shows and how many options it has.
    fn dropdown_state(&self, owner: &str) -> Option<(u32, usize)> {
        self.hits
            .iter()
            .find(|hit| hit.enabled && hit.owner == owner)?
            .dropdown
    }

    /// Open a Dropdown's list at its value, closing any other. A Dropdown
    /// with no options does not open.
    pub(super) fn open_dropdown(&mut self, owner: &str) {
        let Some((value, count)) = self.dropdown_state(owner).filter(|(_, count)| *count > 0)
        else {
            return;
        };
        let highlight = (value as usize).min(count - 1);
        self.list = Some(OpenList {
            owner: owner.to_owned(),
            highlight,
            first: keep_in_view(0, highlight, count),
            pressed: None,
        });
    }

    pub(super) fn close_list(&mut self) {
        self.list = None;
    }

    /// Activating a Dropdown opens its list, or closes it when open.
    pub(super) fn toggle_dropdown(&mut self, owner: String) {
        if self.list.as_ref().is_some_and(|list| list.owner == owner) {
            self.close_list();
        } else {
            self.open_dropdown(&owner);
        }
    }

    /// Choose an option: the Dropdown reports a new value once, shows it
    /// until the runtime answers, and its list closes. The value it already
    /// shows reports nothing.
    fn choose(&mut self, index: usize, input: &mut Vec<UiInput>) {
        let Some(list) = self.list.take() else {
            return;
        };
        if let Some(hit) = self.hits.iter_mut().find(|hit| hit.owner == list.owner) {
            if let Some((shown, _)) = &mut hit.dropdown {
                if *shown as usize == index {
                    return;
                }
                *shown = index as u32;
            }
        }
        input.push(UiInput::ValueChanged(list.owner, index as f32));
    }

    /// The open list's place on screen, and how many options it has.
    fn list_geometry(&self) -> Option<(ListGeometry, usize)> {
        let list = self.list.as_ref()?;
        let hit = self.hits.iter().find(|hit| hit.owner == list.owner)?;
        let (_, count) = hit.dropdown?;
        Some((ListGeometry::new(hit.full, self.screen?, count), count))
    }

    /// Move the marked row by `step`, kept within the options and in view.
    fn move_highlight(&mut self, step: isize) {
        let Some((_, count)) = self.list_geometry() else {
            return;
        };
        if let Some(list) = self.list.as_mut() {
            list.highlight = list
                .highlight
                .saturating_add_signed(step)
                .min(count.saturating_sub(1));
            list.first = keep_in_view(list.first, list.highlight, count);
        }
    }

    /// After layout: follow a script's request to open or close a list, and
    /// close the list whose Dropdown is gone, disabled, out of options or no
    /// longer focused. Keep its rows within its options.
    pub(super) fn sync_list(&mut self, session: &UiSession) {
        if let Some((revision, owner, open)) = &session.dropdown {
            if self.previous_dropdown != Some(*revision) {
                self.previous_dropdown = Some(*revision);
                if *open {
                    if self.dropdown_state(owner).is_some() {
                        self.focus = Some(owner.clone());
                        self.pointer_mode = false;
                        self.open_dropdown(owner);
                    }
                } else if self.list.as_ref().is_some_and(|list| list.owner == *owner) {
                    self.close_list();
                }
            }
        }
        let Some(list) = &self.list else {
            return;
        };
        let state = self
            .dropdown_state(&list.owner)
            .filter(|(_, count)| *count > 0);
        let Some((_, count)) = state.filter(|_| self.focus.as_deref() == Some(&list.owner)) else {
            self.close_list();
            return;
        };
        let list = self.list.as_mut().expect("checked above");
        list.highlight = list.highlight.min(count - 1);
        list.first = keep_in_view(list.first, list.highlight, count);
    }

    /// A pointer, wheel or key event while a list is open. Returns whether
    /// the list took it; it then reaches nothing else.
    pub(super) fn list_event(
        &mut self,
        event: &egui::Event,
        pointer: bool,
        keyboard: bool,
        input: &mut super::GameUiInput,
    ) -> bool {
        let Some((geometry, count)) = self.list_geometry() else {
            return false;
        };
        let first = self.list.as_ref().map_or(0, |list| list.first);
        match *event {
            egui::Event::PointerMoved(pos) if pointer => {
                let Some(row) = geometry.row_at(pos, first, count) else {
                    return false;
                };
                if let Some(list) = self.list.as_mut() {
                    list.highlight = row;
                }
                self.hover = None;
                self.pointer_mode = true;
                true
            }
            egui::Event::MouseWheel { unit, delta, .. }
                if pointer
                    && self
                        .hover_pos
                        .is_some_and(|pos| geometry.rect.contains(pos)) =>
            {
                let rows = match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Point => delta.y / geometry.row,
                    egui::MouseWheelUnit::Page => delta.y * geometry.rows as f32,
                }
                .round() as isize;
                if let Some(list) = self.list.as_mut() {
                    let last = count.saturating_sub(geometry.rows);
                    list.first = list.first.saturating_add_signed(-rows).min(last);
                }
                input.pointer = true;
                true
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                ..
            } if pointer => {
                let row = geometry.row_at(pos, first, count);
                if pressed {
                    match row {
                        Some(row) => {
                            if let Some(list) = self.list.as_mut() {
                                list.pressed = Some(row);
                                list.highlight = row;
                            }
                        }
                        // A press anywhere else closes the list and does
                        // nothing more, on the Dropdown itself too.
                        None => self.close_list(),
                    }
                    self.pressed = None;
                    self.drag = None;
                    self.pointer_owned = true;
                    self.pointer_mode = true;
                } else {
                    let held = self.list.as_mut().and_then(|list| list.pressed.take());
                    if let Some(row) = row.filter(|row| held == Some(*row)) {
                        self.choose(row, &mut input.events);
                    }
                    self.pointer_owned = false;
                    self.pressed = None;
                }
                input.pointer = true;
                true
            }
            egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } if keyboard && modifiers.is_none() => {
                match key {
                    egui::Key::ArrowUp if pressed => self.move_highlight(-1),
                    egui::Key::ArrowDown if pressed => self.move_highlight(1),
                    egui::Key::Enter | egui::Key::Space => {
                        self.submit_key = pressed;
                        if pressed && !repeat {
                            let highlight = self.list.as_ref().map_or(0, |list| list.highlight);
                            self.choose(highlight, &mut input.events);
                        }
                    }
                    // Cancel closes the list; the value stays as it was.
                    egui::Key::Escape if pressed => self.close_list(),
                    // Tab closes the list and moves focus on as usual.
                    egui::Key::Tab => {
                        self.close_list();
                        return false;
                    }
                    egui::Key::ArrowUp
                    | egui::Key::ArrowDown
                    | egui::Key::ArrowLeft
                    | egui::Key::ArrowRight
                    | egui::Key::Escape => {}
                    _ => return false,
                }
                input.keyboard = true;
                true
            }
            _ => false,
        }
    }

    /// The gamepad while a list is open: Up and Down on the D-pad or the left
    /// stick move the marked row, South chooses it and East closes the list.
    /// Start still opens the menu; no other press reaches gameplay. Releases
    /// pass so a control held before the list opened lets go.
    pub(super) fn list_pad(
        &mut self,
        pad: &mut GamepadFrame,
        session: &UiSession,
        input: &mut super::GameUiInput,
    ) {
        if self.list.is_none() {
            return;
        }
        let mut events = std::mem::take(&mut pad.events);
        events.retain_mut(|event| match *event {
            GamepadEvent::Button(GamepadButton::Start, _) if session.menu_enabled => true,
            GamepadEvent::Button(button, pressed) => {
                if self.list.is_none() {
                    return true;
                }
                match button {
                    GamepadButton::DpadUp if pressed => self.move_highlight(-1),
                    GamepadButton::DpadDown if pressed => self.move_highlight(1),
                    GamepadButton::South => {
                        self.submit_pad = pressed;
                        if pressed {
                            let highlight = self.list.as_ref().map_or(0, |list| list.highlight);
                            self.choose(highlight, &mut input.events);
                        }
                    }
                    GamepadButton::East if pressed => self.close_list(),
                    _ => return !pressed,
                }
                false
            }
            GamepadEvent::Axis(axis @ (GamepadAxis::LeftX | GamepadAxis::LeftY), value) => {
                if self.list.is_none() {
                    return true;
                }
                let index = usize::from(axis == GamepadAxis::LeftY);
                self.axes[index] = value;
                let y = self.axes[1];
                let direction = if y.abs() < 0.55 {
                    None
                } else if y > 0.0 {
                    Some(Direction::Up)
                } else {
                    Some(Direction::Down)
                };
                if direction != self.direction {
                    match direction {
                        Some(Direction::Up) => self.move_highlight(-1),
                        Some(Direction::Down) => self.move_highlight(1),
                        _ => {}
                    }
                    self.direction = direction;
                }
                false
            }
            GamepadEvent::Axis(..) => true,
        });
        pad.events = events;
    }
}

#[cfg(test)]
mod tests {
    use super::super::GameUiInput;
    use super::*;
    use rot_scene::game_ui::{
        ButtonEntry, UiButton, UiDrawPlan, UiDropdownOption, UiFrame, UiLayer, UiRect, UiRow,
    };
    use std::sync::Arc;

    /// A 200 by 200 Game view at scale 1: a Dropdown of `count` options
    /// across y 40..60, a Button under where its list opens (y 90..110) and
    /// a Back button at the bottom (y 170..190).
    fn frame(count: usize) -> UiFrame {
        let row = |owner: &str, y: [f32; 2], dropdown: Option<UiDropdown>| UiRow {
            owner_index: 0,
            rect_id: String::new(),
            layout_controlled: false,
            scroll: None,
            clip: None,
            parent: None,
            rect: Some(UiRect {
                offset_min: [-60.0, y[0]],
                offset_max: [60.0, y[1]],
                ..UiRect::default()
            }),
            elements: Vec::new(),
            button: Some(ButtonEntry {
                id: format!("{owner}-control"),
                owner: owner.into(),
                style: UiButton::default(),
                slider: None,
                input: None,
                toggle: None,
                dropdown,
            }),
            mirrored: false,
        };
        let dropdown = UiDropdown {
            options: (0..count)
                .map(|index| UiDropdownOption {
                    text: format!("Option {index}"),
                    key: String::new(),
                })
                .collect(),
            ..UiDropdown::default()
        };
        UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "settings".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![
                        row("size", [40.0, 60.0], Some(dropdown)),
                        row("under", [-10.0, 10.0], None),
                        row("back", [-90.0, -70.0], None),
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

    fn pass_with(
        ctx: &egui::Context,
        nav: &mut GameUiNavigation,
        frame: &UiFrame,
        session: &UiSession,
        events: Vec<egui::Event>,
        mut pad: Option<&mut GamepadFrame>,
    ) -> GameUiInput {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let mut input = None;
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
                    session,
                    pad.as_deref_mut(),
                    true,
                    true,
                    false,
                ));
            },
        );
        output.textures_delta.clear();
        input.unwrap()
    }

    fn pass(
        ctx: &egui::Context,
        nav: &mut GameUiNavigation,
        frame: &UiFrame,
        events: Vec<egui::Event>,
    ) -> GameUiInput {
        pass_with(ctx, nav, frame, &UiSession::default(), events, None)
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

    /// A key pressed and let go: egui counts a second press of a key that
    /// is still down as a repeat.
    fn tap(code: egui::Key) -> Vec<egui::Event> {
        let mut release = key(code);
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        vec![key(code), release]
    }

    fn mouse(x: f32, y: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click(x: f32, y: f32) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos2(x, y)),
            mouse(x, y, true),
            mouse(x, y, false),
        ]
    }

    /// The runtime's answer to a change: the Dropdown shows `value`.
    fn answer(frame: &mut UiFrame, value: f32) {
        Arc::make_mut(&mut frame.overrides).insert(
            "size-control".into(),
            rot_scene::game_ui::UiOverride {
                value: Some(value),
                ..Default::default()
            },
        );
    }

    fn changed(value: f32) -> UiInput {
        UiInput::ValueChanged("size".into(), value)
    }

    fn pad_press(button: GamepadButton) -> GamepadFrame {
        GamepadFrame {
            connected: true,
            events: vec![GamepadEvent::Button(button, true)],
            ..Default::default()
        }
    }

    #[test]
    fn a_click_opens_the_list_a_row_chooses_and_a_click_outside_closes() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = frame(3);
        pass(&ctx, &mut nav, &frame, Vec::new());
        // A click on the box opens its list below it, at the chosen row.
        let opened = pass(&ctx, &mut nav, &frame, click(100.0, 50.0));
        assert!(opened.events.is_empty(), "{:?}", opened.events);
        assert_eq!(nav.open_list("size"), Some((0, 0)));
        // The pointer marks the row it is over; the list covers the button
        // under it, so a click there chooses option 2 and clicks nothing.
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![egui::Event::PointerMoved(pos2(100.0, 95.0))],
        );
        assert_eq!(nav.open_list("size"), Some((1, 0)));
        let chose = pass(&ctx, &mut nav, &frame, click(100.0, 105.0));
        assert_eq!(chose.events, [changed(2.0)]);
        assert!(chose.pointer);
        assert!(!nav.list_open());
        answer(&mut frame, 2.0);
        // Choosing the option it shows reports nothing.
        pass(&ctx, &mut nav, &frame, click(100.0, 50.0));
        let same = pass(&ctx, &mut nav, &frame, click(100.0, 105.0));
        assert!(same.events.is_empty(), "{:?}", same.events);
        assert!(!nav.list_open());
        // A click outside closes it, and reaches nothing else.
        pass(&ctx, &mut nav, &frame, click(100.0, 50.0));
        let outside = pass(&ctx, &mut nav, &frame, click(100.0, 180.0));
        assert!(outside.events.is_empty(), "{:?}", outside.events);
        assert!(!nav.list_open());
        // A click on the box while open closes it too.
        pass(&ctx, &mut nav, &frame, click(100.0, 50.0));
        let again = pass(&ctx, &mut nav, &frame, click(100.0, 50.0));
        assert!(again.events.is_empty());
        assert!(!nav.list_open());
        // With the list closed the button below takes its click again.
        let under = pass(&ctx, &mut nav, &frame, click(100.0, 100.0));
        assert_eq!(under.events, [UiInput::Click("under".into())]);
    }

    #[test]
    fn keys_open_move_choose_and_cancel_restores_the_value() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let mut frame = frame(3);
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        // Submit opens, Down moves, Submit chooses.
        let opened = pass(&ctx, &mut nav, &frame, tap(egui::Key::Enter));
        assert!(opened.events.is_empty());
        assert_eq!(nav.open_list("size"), Some((0, 0)));
        pass(&ctx, &mut nav, &frame, tap(egui::Key::ArrowDown));
        pass(&ctx, &mut nav, &frame, tap(egui::Key::ArrowDown));
        // Down stops at the last option and does not move focus away.
        pass(&ctx, &mut nav, &frame, tap(egui::Key::ArrowDown));
        assert_eq!(nav.open_list("size"), Some((2, 0)));
        assert_eq!(nav.focus.as_deref(), Some("size"));
        let chose = pass(&ctx, &mut nav, &frame, tap(egui::Key::Space));
        assert_eq!(chose.events, [changed(2.0)]);
        assert!(chose.keyboard);
        assert!(!nav.list_open());
        answer(&mut frame, 2.0);
        // Cancel closes it with the value as it was, and opens no menu.
        pass(&ctx, &mut nav, &frame, tap(egui::Key::Enter));
        assert_eq!(nav.open_list("size"), Some((2, 0)), "opens at the value");
        pass(&ctx, &mut nav, &frame, tap(egui::Key::ArrowUp));
        let cancel = pass(&ctx, &mut nav, &frame, tap(egui::Key::Escape));
        assert!(cancel.events.is_empty(), "{:?}", cancel.events);
        assert!(!nav.list_open());
        assert_eq!(nav.focus.as_deref(), Some("size"));
        // Closed, Down moves focus on as for any control.
        pass(&ctx, &mut nav, &frame, tap(egui::Key::ArrowDown));
        assert_eq!(nav.focus.as_deref(), Some("under"));
    }

    #[test]
    fn the_gamepad_opens_moves_chooses_and_cancels() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = frame(3);
        let session = UiSession::default();
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        let press = |nav: &mut GameUiNavigation, button| {
            let mut pad = pad_press(button);
            let input = pass_with(&ctx, nav, &frame, &session, Vec::new(), Some(&mut pad));
            (input, pad.events)
        };
        let (opened, left) = press(&mut nav, GamepadButton::South);
        assert!(opened.events.is_empty() && left.is_empty());
        assert!(nav.list_open());
        press(&mut nav, GamepadButton::DpadDown);
        let (chose, left) = press(&mut nav, GamepadButton::South);
        assert_eq!(chose.events, [changed(1.0)]);
        assert!(left.is_empty(), "the press reaches no gameplay");
        assert!(!nav.list_open());
        press(&mut nav, GamepadButton::South);
        press(&mut nav, GamepadButton::DpadDown);
        // Other buttons do nothing while it is open and stay from gameplay.
        let (west, left) = press(&mut nav, GamepadButton::West);
        assert!(west.events.is_empty() && left.is_empty());
        let (cancel, _) = press(&mut nav, GamepadButton::East);
        assert!(cancel.events.is_empty());
        assert!(!nav.list_open());
        assert_eq!(nav.focus.as_deref(), Some("size"));
    }

    #[test]
    fn a_long_list_shows_six_rows_and_scrolls_with_keys_and_the_wheel() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = frame(10);
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        pass(&ctx, &mut nav, &frame, tap(egui::Key::Enter));
        // Six rows of 20 below the box: y 60..180.
        let (geometry, count) = nav.list_geometry().unwrap();
        assert_eq!(count, 10);
        assert_eq!(
            geometry.rect,
            Rect::from_min_max(pos2(40.0, 60.0), pos2(160.0, 180.0))
        );
        for _ in 0..7 {
            pass(&ctx, &mut nav, &frame, tap(egui::Key::ArrowDown));
        }
        assert_eq!(
            nav.open_list("size"),
            Some((7, 2)),
            "the marked row stays in view"
        );
        // The wheel over the list scrolls it, within its ends.
        let wheel = |lines: f32| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        };
        pass(
            &ctx,
            &mut nav,
            &frame,
            vec![egui::Event::PointerMoved(pos2(100.0, 150.0)), wheel(-10.0)],
        );
        assert_eq!(nav.open_list("size").map(|(_, first)| first), Some(4));
        pass(&ctx, &mut nav, &frame, vec![wheel(1.0)]);
        assert_eq!(nav.open_list("size").map(|(_, first)| first), Some(3));
        // A click on the first row shown chooses option 3.
        let chose = pass(&ctx, &mut nav, &frame, click(100.0, 65.0));
        assert_eq!(chose.events, [changed(3.0)]);
    }

    #[test]
    fn the_list_closes_on_losing_focus_hiding_and_a_script_and_one_is_open_at_a_time() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = frame(3);
        pass(&ctx, &mut nav, &frame, Vec::new());
        // A script opens it: focus moves to it.
        let open = UiSession {
            dropdown: Some((1, "size".into(), true)),
            ..UiSession::default()
        };
        pass_with(&ctx, &mut nav, &frame, &open, Vec::new(), None);
        assert!(nav.list_open());
        assert_eq!(nav.focus.as_deref(), Some("size"));
        // The same request is followed once.
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.close_list();
        pass_with(&ctx, &mut nav, &frame, &open, Vec::new(), None);
        assert!(!nav.list_open());
        let close = UiSession {
            dropdown: Some((2, "size".into(), false)),
            ..UiSession::default()
        };
        nav.open_dropdown("size");
        pass_with(&ctx, &mut nav, &frame, &close, Vec::new(), None);
        assert!(!nav.list_open());
        // Focus moving elsewhere closes it.
        nav.open_dropdown("size");
        nav.focus = Some("back".into());
        pass(&ctx, &mut nav, &frame, Vec::new());
        assert!(!nav.list_open());
        // So do hiding the UI (a scene change or Stop) and cancelling input.
        nav.focus = Some("size".into());
        nav.open_dropdown("size");
        nav.hide_buttons();
        assert!(!nav.list_open());
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        nav.open_dropdown("size");
        nav.cancel_input();
        assert!(!nav.list_open());
        // A Dropdown that is gone or disabled closes its list.
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        nav.open_dropdown("size");
        let mut disabled = frame.clone();
        Arc::make_mut(&mut disabled.overrides).insert(
            "size-control".into(),
            rot_scene::game_ui::UiOverride {
                interactable: Some(false),
                ..Default::default()
            },
        );
        pass(&ctx, &mut nav, &disabled, Vec::new());
        assert!(!nav.list_open());
        // Only one list: opening another replaces it.
        nav.list = Some(OpenList {
            owner: "other".into(),
            highlight: 0,
            first: 0,
            pressed: None,
        });
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        nav.open_dropdown("size");
        assert_eq!(
            nav.list.as_ref().map(|list| list.owner.as_str()),
            Some("size")
        );
    }

    #[test]
    fn a_dropdown_without_options_does_not_open() {
        let ctx = egui::Context::default();
        let mut nav = GameUiNavigation::default();
        let frame = frame(0);
        pass(&ctx, &mut nav, &frame, Vec::new());
        nav.focus = Some("size".into());
        let input = pass(&ctx, &mut nav, &frame, tap(egui::Key::Enter));
        assert!(input.events.is_empty());
        assert!(!nav.list_open());
    }

    #[test]
    fn the_list_opens_below_or_above_and_shows_six_rows_at_most() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let control = Rect::from_min_size(pos2(50.0, 40.0), vec2(120.0, 20.0));
        let list = ListGeometry::new(control, screen, 3);
        assert_eq!(
            list.rect,
            Rect::from_min_size(pos2(50.0, 60.0), vec2(120.0, 60.0))
        );
        assert_eq!((list.row, list.rows), (20.0, 3));
        let long = ListGeometry::new(control, screen, 40);
        assert_eq!(long.rows, UiDropdown::VISIBLE_ROWS);
        assert_eq!(long.rect.height(), 120.0);
        // Near the bottom, with more room above: it opens upward.
        let low = Rect::from_min_size(pos2(50.0, 260.0), vec2(120.0, 20.0));
        let up = ListGeometry::new(low, screen, 40);
        assert_eq!(up.rect.bottom(), 260.0);
        assert_eq!(up.row_at(pos2(60.0, 145.0), 0, 40), Some(0));
        assert_eq!(up.row_at(pos2(60.0, 259.0), 3, 40), Some(8));
        assert_eq!(up.row_at(pos2(60.0, 261.0), 0, 40), None);
        assert_eq!(up.row_rect(4, 3).top(), 160.0);
    }

    #[test]
    fn the_first_row_follows_the_marked_one() {
        assert_eq!(keep_in_view(0, 3, 40), 0);
        assert_eq!(keep_in_view(0, 6, 40), 1);
        assert_eq!(keep_in_view(10, 4, 40), 4);
        assert_eq!(keep_in_view(0, 39, 40), 34);
        assert_eq!(keep_in_view(5, 2, 3), 0, "a short list never scrolls");
    }
}
