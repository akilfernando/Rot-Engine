//! Game-content admission shared by the editor and standalone host.
use std::sync::{Arc, Weak};

use crate::egui;
use crate::native_touch::{is_pointer, ui_fingers, FingerId, PointerSource, TouchReader};
use egui_winit::RotModifierKey;
use rot_scene::input::{
    ActionKind, ActionMap, CursorSettings, InputKey, MouseButton, MousePosition, NativeInputFrame,
    PhysicalInput,
};
use winit::window::{CursorGrabMode, Window};

/// Store only actual native grab state as the motion source. Confined is the
/// fallback on platforms where the pointer cannot use the Locked mode.
#[derive(Default)]
struct GameCursor {
    window: Option<Weak<Window>>,
    context: Option<egui::Context>,
    requested: CursorSettings,
    grab: Option<CursorGrabMode>,
    /// The window the game is shown in; the root window unless the editor
    /// shows the Game view in a window of its own.
    viewport: Option<egui::ViewportId>,
    /// The window holding the grab.
    grabbed_in: Option<egui::ViewportId>,
}

impl GameCursor {
    fn viewport(&self) -> egui::ViewportId {
        self.viewport.unwrap_or(egui::ViewportId::ROOT)
    }

    fn apply(&mut self, requested: CursorSettings) {
        if requested == self.requested {
            return;
        }
        let previous = std::mem::replace(&mut self.requested, requested);
        if self.viewport() != egui::ViewportId::ROOT
            || self
                .grabbed_in
                .is_some_and(|viewport| viewport != egui::ViewportId::ROOT)
        {
            self.apply_to_viewport(requested, previous);
            return;
        }
        let Some(window) = self.window.as_ref().and_then(Weak::upgrade) else {
            return;
        };
        if requested.locked != previous.locked {
            if requested.locked && window.has_focus() {
                for mode in [CursorGrabMode::Locked, CursorGrabMode::Confined] {
                    if window.set_cursor_grab(mode).is_ok() {
                        self.grab = Some(mode);
                        self.grabbed_in = Some(egui::ViewportId::ROOT);
                        break;
                    }
                }
                if self.grab.is_none() {
                    log::warn!("Rot Engine: the window system declined the game cursor grab");
                }
            } else if self.grab.take().is_some() {
                self.grabbed_in = None;
                if let Err(error) = window.set_cursor_grab(CursorGrabMode::None) {
                    log::warn!("Rot Engine: releasing the game cursor grab failed: {error}");
                }
            }
        }
        if requested.visible != previous.visible {
            window.set_cursor_visible(requested.visible);
        }
        if let Some(ctx) = &self.context {
            egui_winit::rot_set_game_cursor(ctx, self.grab.is_some(), !requested.visible);
        }
    }

    /// A window other than the root one: eframe exposes no winit window for
    /// it, so the grab and visibility go through its viewport commands.
    /// The window system's answer is not reported back; a refused grab is
    /// logged by egui-winit.
    fn apply_to_viewport(&mut self, requested: CursorSettings, previous: CursorSettings) {
        let Some(ctx) = self.context.clone() else {
            return;
        };
        let viewport = self.viewport();
        if requested.locked != previous.locked {
            if requested.locked && ctx.input_for(viewport, |input| input.focused) {
                ctx.send_viewport_cmd_to(
                    viewport,
                    egui::ViewportCommand::CursorGrab(egui::CursorGrab::Locked),
                );
                self.grab = Some(CursorGrabMode::Locked);
                self.grabbed_in = Some(viewport);
            } else if self.grab.take().is_some() {
                let held = self.grabbed_in.take().unwrap_or(viewport);
                ctx.send_viewport_cmd_to(
                    held,
                    egui::ViewportCommand::CursorGrab(egui::CursorGrab::None),
                );
            }
        }
        if requested.visible != previous.visible {
            ctx.send_viewport_cmd_to(
                viewport,
                egui::ViewportCommand::CursorVisible(requested.visible),
            );
        }
    }
}

impl Drop for GameCursor {
    fn drop(&mut self) {
        self.apply(CursorSettings::default());
    }
}

#[derive(Default)]
pub struct NativeActionInput {
    held: [bool; 3],
    cursor: GameCursor,
    last_position: Option<egui::Pos2>,
    hover: Option<egui::Pos2>,
    last_content: Option<egui::Rect>,
    position: Option<MousePosition>,
    grabbed_events: Vec<(usize, egui::Event)>,
    /// Game pixels per point on each axis while the view draws the game at a
    /// fixed resolution; the window's pixels per point otherwise.
    game_scale: Option<egui::Vec2>,
    touch: TouchReader,
    on_screen: crate::game_ui_navigation::on_screen::Heard,
}

impl NativeActionInput {
    pub fn attach_window(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        if self.cursor.window.is_none() {
            self.cursor.window = frame.winit_window().map(Arc::downgrade);
            self.cursor.context = Some(ctx.clone());
        }
    }

    /// Show the game in `ctx`'s current window: the cursor grab follows it.
    /// A grab held in another window is released first.
    pub fn set_cursor_viewport(&mut self, ctx: &egui::Context) {
        let viewport = ctx.viewport_id();
        if self.cursor.viewport() == viewport {
            return;
        }
        let requested = self.cursor_settings();
        self.apply_cursor(CursorSettings::default());
        if self.cursor.context.is_none() {
            self.cursor.context = Some(ctx.clone());
        }
        self.cursor.viewport = Some(viewport);
        self.apply_cursor(requested);
    }

    /// Rot's raw-motion and visibility policy for `ctx`'s current window,
    /// for a window other than the root one; the root window's is set when
    /// the cursor changes.
    pub fn sync_cursor_policy(&self, ctx: &egui::Context) {
        let viewport = ctx.viewport_id();
        let locked = self.cursor.grabbed_in == Some(viewport) && self.cursor.grab.is_some();
        let hidden = self.cursor.viewport() == viewport && !self.cursor.requested.visible;
        egui_winit::rot_set_game_cursor(ctx, locked, hidden);
    }

    pub fn apply_cursor(&mut self, requested: CursorSettings) {
        let locked = self.locked();
        self.cursor.apply(requested);
        if locked != self.locked() {
            self.last_position = None;
        }
    }

    pub fn cursor_settings(&self) -> CursorSettings {
        self.cursor.requested
    }

    pub fn locked(&self) -> bool {
        self.cursor.grab.is_some()
    }

    /// Remember where the pointer ended the activation frame, whose inputs the game skips.
    pub fn begin_control(&mut self, ctx: &egui::Context) {
        self.hover = ctx.input(|input| input.pointer.hover_pos());
    }

    pub fn clear(&mut self) {
        self.apply_cursor(CursorSettings::default());
        self.held = [false; 3];
        self.last_position = None;
        self.last_content = None;
        self.hover = None;
        self.position = None;
        self.grabbed_events.clear();
        self.touch.clear();
        self.on_screen.clear();
    }

    /// Whether the first finger on a touch screen is also the mouse.
    pub fn set_touch_as_mouse(&mut self, on: bool) {
        self.touch.set_as_mouse(on);
    }

    pub fn preserves_release(&self, events: &[egui::Event]) -> bool {
        events.iter().any(|event| {
            matches!(event, egui::Event::PointerButton { button, pressed: false, .. }
                if mouse_button(*button).is_some_and(|button| self.held[button as usize]))
        }) && !events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { pressed: true, .. }))
    }

    /// A grab can start from a menu or the player's Control runtime button.
    /// Stop stale absolute pointer coordinates from targeting host controls,
    /// while keeping the original events in order for the game.
    pub fn isolate_grabbed_pointer(&mut self, raw: &mut egui::RawInput) {
        self.grabbed_events.clear();
        // The root window's raw input: a grab held in another window is not
        // this window's to isolate.
        if !self.locked()
            || self
                .cursor
                .grabbed_in
                .is_some_and(|viewport| viewport != egui::ViewportId::ROOT)
        {
            return;
        }
        let mut index = 0;
        raw.events.retain(|event| {
            if matches!(
                event,
                egui::Event::PointerButton { .. }
                    | egui::Event::PointerMoved(_)
                    | egui::Event::MouseMoved(_)
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::PointerGone
            ) {
                self.grabbed_events.push((index, event.clone()));
                false
            } else {
                index += 1;
                true
            }
        });
    }

    /// The locked mouse's events, for a Canvas in the world: this window's
    /// private ones, or the input's when another window holds the grab.
    pub(crate) fn locked_pointer_events(&self, ctx: &egui::Context) -> Vec<(usize, egui::Event)> {
        if self.grabbed_events.is_empty() {
            return crate::game_ui_world::input::pointer_events(ctx);
        }
        let events = self.grabbed_events.iter().enumerate();
        events
            .map(|(index, (_, event))| (index, event.clone()))
            .collect()
    }

    /// Take some of [`Self::locked_pointer_events`] from the game.
    pub(crate) fn remove_locked_events(&mut self, ctx: &egui::Context, taken: &[usize]) {
        if self.grabbed_events.is_empty() {
            return crate::game_ui_world::input::remove_events(ctx, taken);
        }
        let mut index = 0;
        self.grabbed_events.retain(|_| {
            index += 1;
            !taken.contains(&(index - 1))
        });
    }

    /// Report the pointer and its motion in a fixed resolution's pixels:
    /// `scale` is that resolution's pixels per point on each axis. `None`
    /// reports the window's physical pixels.
    pub fn set_game_scale(&mut self, scale: Option<egui::Vec2>) {
        self.game_scale = scale.filter(|scale| scale.x > 0.0 && scale.y > 0.0);
    }

    pub fn mouse_position(&self) -> Option<MousePosition> {
        self.position
    }

    pub fn frame(&mut self, ctx: &egui::Context, content: Option<egui::Rect>) -> NativeInputFrame {
        let modifiers = while_typing(
            egui_winit::rot_modifier_events(ctx).to_vec(),
            crate::game_ui_navigation::text_captured(ctx),
        );
        let menu = crate::game_ui_device::take(ctx);
        let on_ui = ui_fingers(ctx);
        let on_screen = self.on_screen.frame(ctx);
        ctx.input(|input| {
            let grabbed = std::mem::take(&mut self.grabbed_events);
            let mut grabbed_events = grabbed.iter().peekable();
            let events = input.events.iter().map(Some).chain([None]).enumerate();
            // Merge the private pointer events back for game admission only.
            let mut merged = Vec::new();
            if !grabbed.is_empty() {
                merged.reserve(input.events.len() + grabbed.len());
                for (index, event) in events {
                    while grabbed_events
                        .peek()
                        .is_some_and(|(before, _)| *before <= index || event.is_none())
                    {
                        merged.push(&grabbed_events.next().expect("peeked pointer event").1);
                    }
                    merged.extend(event);
                }
            }
            let mut frame = if grabbed.is_empty() {
                self.events(
                    input.events.iter(),
                    &modifiers,
                    &on_ui,
                    input.pointer.hover_pos(),
                    content,
                    input.pixels_per_point,
                )
            } else {
                self.events(
                    merged,
                    &modifiers,
                    &on_ui,
                    input.pointer.hover_pos(),
                    content,
                    input.pixels_per_point,
                )
            };
            self.grabbed_events = grabbed;
            self.grabbed_events.clear();
            frame.menu = menu;
            frame.on_screen = on_screen;
            frame
        })
    }

    fn events<'a>(
        &mut self,
        events: impl IntoIterator<Item = &'a egui::Event>,
        modifiers: &[egui_winit::RotModifierEvent],
        on_ui: &[FingerId],
        hover: Option<egui::Pos2>,
        content: Option<egui::Rect>,
        pixels_per_point: f32,
    ) -> NativeInputFrame {
        let locked = self.locked();
        let scale = self
            .game_scale
            .unwrap_or(egui::Vec2::splat(pixels_per_point));
        let mut frame = NativeInputFrame::default();
        let mut modifiers = modifiers.iter().peekable();
        if content != self.last_content {
            self.last_position = None;
            self.position = None;
            self.last_content = content;
        }
        let inside_content =
            |pos| content.is_some_and(|rect| rect.is_positive() && rect.contains(pos));
        let place = |pos: egui::Pos2| {
            let rect = content.filter(egui::Rect::is_positive)?;
            let local = pos - rect.min;
            let place = MousePosition {
                pixels: (local * scale).into(),
                normalized: [local.x / rect.width(), local.y / rect.height()],
            };
            Some((place, rect.contains(pos)))
        };
        self.touch.begin_frame();
        let mut pointer = self.hover;
        for (index, event) in events.into_iter().map(Some).chain([None]).enumerate() {
            while modifiers
                .peek()
                .is_some_and(|m| event.is_none() || m.before_event <= index)
            {
                let modifier = modifiers.next().expect("peeked modifier");
                frame.transitions.push((
                    PhysicalInput::Key(modifier_key(modifier.key)),
                    modifier.pressed,
                ));
            }
            if event.is_some_and(|event| {
                is_pointer(event)
                    && self.touch.pointer(event, &mut frame.touches) == PointerSource::Ignored
            }) {
                self.last_position = None;
                continue;
            }
            match event {
                Some(event @ egui::Event::Touch { .. }) => {
                    let let_go = self.touch.touch(event, on_ui, place, &mut frame.touches);
                    let left = &mut self.held[MouseButton::Left as usize];
                    if let_go && std::mem::take(left) {
                        let release = (PhysicalInput::Mouse(MouseButton::Left), false);
                        frame.transitions.push(release);
                    }
                }
                Some(egui::Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    ..
                }) => {
                    if let Some(key) = InputKey::from_logical_name(key.name()) {
                        frame.transitions.push((PhysicalInput::Key(key), *pressed));
                    }
                }
                Some(egui::Event::PointerButton {
                    button,
                    pressed,
                    pos,
                    ..
                }) => {
                    pointer = Some(*pos);
                    if let Some(button) = mouse_button(*button) {
                        let held = &mut self.held[button as usize];
                        if *held != *pressed && (!pressed || locked || inside_content(*pos)) {
                            *held = *pressed;
                            frame
                                .transitions
                                .push((PhysicalInput::Mouse(button), *pressed));
                        }
                    }
                }
                Some(egui::Event::PointerMoved(pos)) => {
                    pointer = Some(*pos);
                    if !locked && inside_content(*pos) {
                        if let Some(previous) = self.last_position {
                            let delta = (*pos - previous) * scale;
                            frame.motion[0] += f64::from(delta.x);
                            frame.motion[1] += f64::from(delta.y);
                        }
                        self.last_position = Some(*pos);
                    } else {
                        self.last_position = None;
                    }
                }
                Some(egui::Event::PointerGone) => {
                    pointer = None;
                    self.last_position = None;
                }
                Some(egui::Event::MouseMoved(delta)) if locked => {
                    frame.motion[0] += f64::from(delta.x);
                    frame.motion[1] += f64::from(delta.y);
                }
                Some(egui::Event::MouseWheel { unit, delta, .. })
                    if locked || pointer.is_some_and(inside_content) =>
                {
                    let lines = match unit {
                        egui::MouseWheelUnit::Point => f64::from(delta.y) / 40.0,
                        egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => {
                            f64::from(delta.y)
                        }
                    };
                    frame.scroll += lines;
                }
                _ => {}
            }
            if frame.transitions.len() > 256 || frame.touches.len() > 256 {
                break;
            }
        }
        self.hover = pointer;
        if !locked {
            // A finger that is not the mouse takes the pointer from it.
            let hover = hover.filter(|_| !self.touch.ignores_pointer());
            self.position = self.touch.mouse_place().or_else(|| {
                hover
                    .and_then(place)
                    .and_then(|(place, inside)| inside.then_some(place))
            });
            if self.last_position.is_none() {
                self.last_position = hover.filter(|&pos| inside_content(pos));
            }
        }
        frame.position = self.position;
        frame
    }
}

pub fn action_source_hint(kind: &ActionKind) -> String {
    use rot_scene::input::MouseAxis;
    let names = |keys: &[InputKey]| {
        keys.iter()
            .map(|key| key.logical_name())
            .collect::<Vec<_>>()
    };
    let mouse = |button: &MouseButton| match button {
        MouseButton::Left => "Left Mouse",
        MouseButton::Right => "Right Mouse",
        MouseButton::Middle => "Middle Mouse",
    };
    match kind {
        ActionKind::Button {
            keys,
            mouse_buttons,
            gamepad_buttons,
        } => {
            let mut sources = names(keys);
            sources.extend(mouse_buttons.iter().map(mouse));
            sources.extend(gamepad_buttons.iter().map(|button| button.label()));
            if sources.is_empty() {
                "Unbound".into()
            } else {
                sources.join(" / ")
            }
        }
        ActionKind::Axis1d {
            negative,
            positive,
            mouse,
            gamepad,
            ..
        } => {
            let sources = match mouse {
                Some(MouseAxis::X) => "Mouse X",
                Some(MouseAxis::Y) => "Mouse Y",
                Some(MouseAxis::Scroll) => "Scroll Wheel",
                None => "",
            };
            let mut parts = Vec::new();
            if !sources.is_empty() {
                parts.push(sources.to_owned());
            }
            if let Some(axis) = gamepad {
                parts.push(axis.label().to_owned());
            }
            if !negative.is_empty() {
                parts.push(format!("− {}", names(negative).join(" / ")));
            }
            if !positive.is_empty() {
                parts.push(format!("+ {}", names(positive).join(" / ")));
            }
            if parts.is_empty() {
                "Unbound".into()
            } else {
                parts.join(" · ")
            }
        }
        ActionKind::Axis2d {
            up,
            down,
            left,
            right,
            stick,
            mouse,
            ..
        } => {
            let mut parts = Vec::new();
            if *mouse {
                parts.push("Mouse".to_owned());
            }
            if let Some(stick) = stick {
                parts.push(stick.label().to_owned());
            }
            for (arrow, keys) in [("Up", up), ("Down", down), ("Left", left), ("Right", right)] {
                if !keys.is_empty() {
                    parts.push(format!("{arrow} {}", names(keys).join(" / ")));
                }
            }
            if parts.is_empty() {
                "Unbound".into()
            } else {
                parts.join(" · ")
            }
        }
    }
}

pub fn escape_pressed(events: &[egui::Event]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            egui::Event::Key {
                key: egui::Key::Escape,
                pressed: true,
                ..
            }
        )
    })
}

pub fn mouse_button(button: egui::PointerButton) -> Option<MouseButton> {
    match button {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Secondary => Some(MouseButton::Right),
        egui::PointerButton::Middle => Some(MouseButton::Middle),
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
    }
}

/// First real sided key press in this native batch, for Input Actions capture.
pub fn captured_modifier(ctx: &egui::Context) -> Option<(usize, InputKey)> {
    egui_winit::rot_modifier_events(ctx)
        .iter()
        .find(|event| event.pressed)
        .map(|event| (event.before_event, modifier_key(event.key)))
}

fn modifier_key(key: RotModifierKey) -> InputKey {
    match key {
        RotModifierKey::LeftShift => InputKey::LeftShift,
        RotModifierKey::RightShift => InputKey::RightShift,
        RotModifierKey::LeftCtrl => InputKey::LeftCtrl,
        RotModifierKey::RightCtrl => InputKey::RightCtrl,
        RotModifierKey::LeftAlt => InputKey::LeftAlt,
        RotModifierKey::RightAlt => InputKey::RightAlt,
    }
}

/// Preserve the host's shortcut release behavior for Ctrl/Alt unless the
/// active game actually binds that modifier. Shift is always passed through.
///
/// While a player types in an input field, Ctrl and Alt belong to the text:
/// only a pressed shortcut the field has no use for counts.
pub fn conflicting_modifiers(ctx: &egui::Context, actions: Option<&ActionMap>) -> bool {
    let typing = crate::game_ui_navigation::text_captured(ctx);
    let bound = |a, b| {
        actions.is_some_and(|actions| {
            actions
                .values()
                .any(|action| action.kind.keys().any(|key| key == a || key == b))
        })
    };
    let conflict = |value: egui::Modifiers| {
        value.mac_cmd
            || value.ctrl && !bound(InputKey::LeftCtrl, InputKey::RightCtrl)
            || value.alt && !bound(InputKey::LeftAlt, InputKey::RightAlt)
    };
    ctx.input(|input| {
        !typing && conflict(input.modifiers)
            || input.events.iter().any(|event| match event {
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    conflict(*modifiers)
                        && !(typing && (!pressed || crate::game_ui_navigation::edits_text(*key)))
                }
                egui::Event::ModifiersChanged(modifiers) => !typing && conflict(*modifiers),
                _ => false,
            })
    })
}

/// The modifier events gameplay may see. While a player types in an input
/// field a press is text, such as Shift for a capital, and is dropped; a
/// release still passes, so a modifier held before the field took focus is
/// let go.
fn while_typing(
    mut modifiers: Vec<egui_winit::RotModifierEvent>,
    typing: bool,
) -> Vec<egui_winit::RotModifierEvent> {
    if typing {
        modifiers.retain(|modifier| !modifier.pressed);
    }
    modifiers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_drops_modifier_presses_and_keeps_releases() {
        let event = |pressed| egui_winit::RotModifierEvent {
            before_event: 0,
            key: RotModifierKey::LeftShift,
            pressed,
        };
        let both = || vec![event(true), event(false)];
        let kept = |typing| -> Vec<bool> {
            while_typing(both(), typing)
                .iter()
                .map(|modifier| modifier.pressed)
                .collect()
        };
        assert_eq!(kept(false), [true, false], "gameplay sees both");
        assert_eq!(kept(true), [false], "typing: only the release");
    }

    #[test]
    fn wheel_uses_pointer_location_at_the_event_across_batches() {
        let mut input = NativeActionInput::default();
        let content = Some(egui::Rect::from_min_max(
            egui::pos2(10.0, 10.0),
            egui::pos2(90.0, 90.0),
        ));
        let inside = egui::pos2(30.0, 30.0);
        let outside = egui::pos2(100.0, 30.0);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        let scroll = |input: &mut NativeActionInput, events: &[egui::Event], hover| {
            input.events(events, &[], &[], hover, content, 1.0).scroll
        };
        let moved = egui::Event::PointerMoved;
        assert_eq!(
            scroll(&mut input, &[wheel.clone(), moved(inside)], Some(inside)),
            0.0
        );
        assert_eq!(
            scroll(
                &mut input,
                &[wheel.clone(), moved(outside), wheel.clone()],
                Some(outside)
            ),
            1.0
        );

        scroll(&mut input, &[moved(inside)], Some(inside));
        assert_eq!(
            scroll(&mut input, &[egui::Event::PointerGone, wheel.clone()], None),
            0.0
        );
        assert_eq!(scroll(&mut input, std::slice::from_ref(&wheel), None), 0.0);
        scroll(&mut input, &[moved(inside)], Some(inside));
        input.clear();
        assert_eq!(
            scroll(&mut input, std::slice::from_ref(&wheel), Some(inside)),
            0.0
        );
        let ctx = egui::Context::default();
        let activation = egui::RawInput {
            events: vec![moved(inside)],
            ..Default::default()
        };
        ctx.run_ui(activation, |ui| input.begin_control(ui.ctx()))
            .textures_delta
            .clear();
        assert_eq!(scroll(&mut input, &[wheel], Some(inside)), 1.0);
    }

    #[test]
    fn grabbed_pointer_reaches_the_game_without_a_host_click_or_scroll() {
        let ctx = egui::Context::default();
        let mut input = NativeActionInput::default();
        input.cursor.grab = Some(CursorGrabMode::Locked);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 0.5),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        let mut raw = egui::RawInput {
            events: vec![
                egui::Event::PointerButton {
                    pos: egui::pos2(1.0, 1.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                wheel,
                egui::Event::MouseMoved(egui::vec2(2.0, 3.0)),
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        input.isolate_grabbed_pointer(&mut raw);
        assert_eq!(raw.events.len(), 1);
        let mut output = ctx.run_ui(raw, |ui| {
            assert!(!ui.input(|state| state.pointer.any_pressed()));
            let game = input.frame(ui.ctx(), None);
            assert_eq!(
                game.transitions,
                [
                    (PhysicalInput::Mouse(MouseButton::Left), true),
                    (PhysicalInput::Key(InputKey::A), true),
                ]
            );
            assert_eq!(game.scroll, 0.5);
            assert_eq!(game.motion, [2.0, 3.0]);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn content_admits_right_press_and_keeps_an_outside_release() {
        let mut input = NativeActionInput::default();
        let content = Some(egui::Rect::from_min_max(
            egui::pos2(10., 10.),
            egui::pos2(90., 90.),
        ));
        let pointer = |x, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, 40.),
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let key = egui::Event::Key {
            key: egui::Key::A,
            physical_key: Some(egui::Key::A),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let modifier = egui_winit::RotModifierEvent {
            before_event: 1,
            key: RotModifierKey::RightShift,
            pressed: true,
        };
        assert!(input
            .events(
                &[pointer(2., true), pointer(40., false)],
                &[],
                &[],
                None,
                content,
                1.0
            )
            .transitions
            .is_empty());
        assert_eq!(
            input
                .events(
                    &[pointer(40., true), key],
                    &[modifier],
                    &[],
                    None,
                    content,
                    1.0
                )
                .transitions,
            [
                (PhysicalInput::Mouse(MouseButton::Right), true),
                (PhysicalInput::Key(InputKey::RightShift), true),
                (PhysicalInput::Key(InputKey::A), true)
            ]
        );
        let release = [pointer(100., false)];
        assert!(input.preserves_release(&release));
        assert_eq!(
            input
                .events(&release, &[], &[], None, None, 1.0)
                .transitions,
            [(PhysicalInput::Mouse(MouseButton::Right), false)]
        );
    }

    #[test]
    fn lock_selects_raw_deltas_and_unlocked_position_is_content_relative() {
        let mut input = NativeActionInput::default();
        let content = Some(egui::Rect::from_min_max(
            egui::pos2(10., 20.),
            egui::pos2(90., 60.),
        ));
        let cursor = egui::pos2(50., 30.);
        let events = [
            egui::Event::PointerMoved(egui::pos2(40., 40.)),
            egui::Event::PointerMoved(cursor),
            egui::Event::MouseMoved(egui::vec2(12.5, -1.25)),
        ];
        let unlocked = input.events(&events, &[], &[], Some(cursor), content, 2.0);
        assert_eq!(unlocked.motion, [20.0, -20.0]);
        assert_eq!(
            unlocked.position,
            Some(MousePosition {
                pixels: [80.0, 20.0],
                normalized: [0.5, 0.25]
            })
        );
        input.cursor.grab = Some(CursorGrabMode::Locked);
        let locked = input.events(&events, &[], &[], None, content, 2.0);
        assert_eq!(locked.motion, [12.5, -1.25]);
        assert_eq!(locked.position, unlocked.position);
    }

    #[test]
    fn a_fixed_resolution_reports_the_pointer_in_game_pixels() {
        // A 1920 x 1080 game shown in 640 x 360 points at 1.25 pixels per
        // point: the pointer and its motion are in the game's pixels.
        let content = Some(egui::Rect::from_min_size(
            egui::pos2(10., 20.),
            egui::vec2(640., 360.),
        ));
        let cursor = egui::pos2(330., 200.);
        let events = [
            egui::Event::PointerMoved(egui::pos2(320., 190.)),
            egui::Event::PointerMoved(cursor),
        ];
        let mut window = NativeActionInput::default();
        let physical = window.events(&events, &[], &[], Some(cursor), content, 1.25);
        assert_eq!(physical.position.unwrap().pixels, [400.0, 225.0]);
        let mut input = NativeActionInput::default();
        input.set_game_scale(Some(egui::vec2(3.0, 3.0)));
        let fixed = input.events(&events, &[], &[], Some(cursor), content, 1.25);
        assert_eq!(
            fixed.position,
            Some(MousePosition {
                pixels: [960.0, 540.0],
                normalized: [0.5, 0.5]
            })
        );
        assert_eq!(fixed.motion, [30.0, 30.0]);
        input.set_game_scale(None);
        let restored = input.events(&events, &[], &[], Some(cursor), content, 1.25);
        assert_eq!(restored.position, physical.position);
    }
}
