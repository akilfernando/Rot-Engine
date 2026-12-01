//! Shared hit testing and focus for the editor Game view and packaged player.
use crate::{egui, game_ui::resolve_rect};
use egui::{Pos2, Rect, Vec2};
use rot_scene::{
    game_ui::{ButtonEntry, UiFillDirection, UiFrame, UiInput, UiSession, UiSlider},
    input::{GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame},
};
use std::collections::HashSet;

#[derive(Clone)]
struct Hit {
    owner: String,
    canvas: usize,
    rect: Rect,
    enabled: bool,
    /// A slider's settings, the value it shows and its whole track.
    slider: Option<(UiSlider, f32, Rect)>,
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
}

#[derive(Default)]
pub struct GameUiInput {
    pub events: Vec<UiInput>,
    pub pointer: bool,
    pub keyboard: bool,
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
        let mut canvases = HashSet::new();
        let mut newly_enabled = None;
        if let Some(frame) = frame.filter(|frame| frame.plan.has_buttons) {
            for layer in &frame.plan.layers {
                self.rows.clear();
                let scale = screen.height() / layer.reference_height;
                let mut first = None;
                for row in &layer.rows {
                    let parent = row.parent.map_or(screen, |index| self.rows[index]);
                    let rect = row
                        .rect
                        .as_ref()
                        .map_or(parent, |rect| resolve_rect(parent, rect, scale));
                    self.rows.push(rect);
                    let Some(button) = &row.button else {
                        continue;
                    };
                    let track = rect;
                    let rect = rect.intersect(clip);
                    if !rect.is_positive() {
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
        let center = current.rect.center();
        if let Some(next) = self
            .hits
            .iter()
            .filter(|other| {
                other.enabled && (other.rect.center() - center).dot(direction.vector()) > 0.5
            })
            .min_by(|a, b| {
                (a.rect.center() - center)
                    .length_sq()
                    .total_cmp(&(b.rect.center() - center).length_sq())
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
            // Enter, Space and South do nothing on a slider.
            if !self
                .hits
                .iter()
                .any(|hit| hit.owner == *owner && hit.slider.is_some())
            {
                input.events.push(UiInput::Click(owner.clone()));
            }
        }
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
            input.events.retain(|event| {
                match *event {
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
                                .filter(|hit| hit.enabled && hit.slider.is_none())
                                .is_some_and(|hit| pressed.as_deref() == Some(&hit.owner))
                            {
                                result
                                    .events
                                    .push(UiInput::Click(pressed.expect("hit was pressed")));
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
        if result.keyboard {
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::game_ui::{UiButton, UiDrawPlan, UiLayer, UiRect, UiRow};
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
}
