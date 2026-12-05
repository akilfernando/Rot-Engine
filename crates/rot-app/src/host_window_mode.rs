//! Desktop-confirmed window mode for the packaged player.
use crate::creation::{PlayerWindow, PlayerWindowMode};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::{Duration, Instant};
#[cfg(target_os = "linux")]
use x11rb::{
    protocol::xproto::{Atom, AtomEnum, ConnectionExt},
    rust_connection::RustConnection,
};

const CONFIRM_TIME: Duration = Duration::from_secs(2);
const PROBE_INTERVAL: Duration = Duration::from_millis(50);
const SIZE_RESTORE_TIME: Duration = Duration::from_millis(500);

pub(super) struct WindowMode {
    probe: Probe,
    requested: Option<(bool, Instant)>,
    observed: Option<bool>,
    windowed_size: egui::Vec2,
    #[cfg(target_os = "linux")]
    last_size: Option<egui::Vec2>,
    restore_until: Option<Instant>,
    #[cfg(target_os = "linux")]
    next_probe: Instant,
    #[cfg(target_os = "linux")]
    probe_attempted: bool,
    f11_down: bool,
    /// The mode F11 asked for, until the desktop confirms or refuses it.
    f11_goal: Option<bool>,
    /// A script's mode in this run, until the desktop confirms or refuses it.
    aim_goal: Option<bool>,
    /// A mode F11 changed to and the desktop confirmed, not yet saved.
    chosen: Option<bool>,
    warning: Option<&'static str>,
}

impl WindowMode {
    pub(super) fn new(owner: &impl HasWindowHandle, player: &PlayerWindow) -> Self {
        let probe = match owner.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Wayland(_) | RawWindowHandle::Win32(_)) => Probe::Viewport,
            #[cfg(target_os = "linux")]
            Ok(RawWindowHandle::Xlib(handle)) => u32::try_from(handle.window)
                .ok()
                .and_then(Probe::x11)
                .unwrap_or(Probe::Unavailable),
            #[cfg(target_os = "linux")]
            Ok(RawWindowHandle::Xcb(handle)) => {
                Probe::x11(handle.window.get()).unwrap_or(Probe::Unavailable)
            }
            _ => Probe::Unavailable,
        };
        Self::start(probe, player)
    }

    fn start(probe: Probe, player: &PlayerWindow) -> Self {
        let now = Instant::now();
        let size = player.effective_size();
        Self {
            probe,
            requested: (player.effective_mode() == PlayerWindowMode::BorderlessFullscreen)
                .then_some((true, now + CONFIRM_TIME)),
            observed: None,
            windowed_size: egui::vec2(size.width as f32, size.height as f32),
            #[cfg(target_os = "linux")]
            last_size: None,
            restore_until: None,
            #[cfg(target_os = "linux")]
            next_probe: now,
            #[cfg(target_os = "linux")]
            probe_attempted: false,
            f11_down: false,
            f11_goal: None,
            aim_goal: None,
            chosen: None,
            warning: None,
        }
    }

    pub(super) fn input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, blurred: bool) {
        let toggle = self.consume_f11(&mut raw.events, blurred);
        let now = Instant::now();
        let info = raw.viewport();
        let size = info
            .inner_rect
            .map(|rect| rect.size())
            .filter(|size| size.is_finite() && size.x > 0.0 && size.y > 0.0);
        #[cfg(target_os = "linux")]
        let previous_size = std::mem::replace(&mut self.last_size, size);
        match &self.probe {
            Probe::Viewport => self.observed = info.fullscreen,
            #[cfg(target_os = "linux")]
            Probe::X11(x11) => {
                if toggle
                    || previous_size != size
                    || !self.probe_attempted
                    || self.requested.is_some() && now >= self.next_probe
                {
                    self.observed = x11.fullscreen();
                    self.probe_attempted = true;
                    self.next_probe = now + PROBE_INTERVAL;
                }
            }
            Probe::Unavailable => {}
        }
        if let Some((goal, deadline)) = self.requested {
            if self.observed == Some(goal) {
                self.requested = None;
                self.warning = None;
                if self.f11_goal.take() == Some(goal) {
                    self.chosen = Some(goal);
                }
                self.aim_goal = None;
                if !goal {
                    self.restore_until = Some(now + SIZE_RESTORE_TIME);
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.windowed_size));
                }
            } else if now >= deadline {
                self.requested = None;
                self.f11_goal = None;
                // A script's mode the desktop refused: save the mode the
                // desktop kept, so the next launch does not ask again.
                if self.aim_goal.take().is_some() {
                    self.chosen = self.observed;
                }
                self.warning = Some(if goal {
                    "The desktop did not confirm fullscreen."
                } else {
                    "The desktop did not confirm windowed mode."
                });
            } else {
                ctx.request_repaint_after(PROBE_INTERVAL);
            }
        }

        if self.observed == Some(false) && self.requested.is_none() {
            if let Some(deadline) = self.restore_until {
                if size.is_some_and(|size| (size - self.windowed_size).length_sq() <= 1.0) {
                    self.restore_until = None;
                } else if now >= deadline {
                    self.restore_until = None;
                    self.warning = Some("The desktop could not restore the previous window size.");
                } else {
                    ctx.request_repaint_after(PROBE_INTERVAL);
                }
            }
            if self.restore_until.is_none() {
                if let Some(size) = size {
                    self.windowed_size = size;
                }
            }
        }
        if toggle {
            self.request_toggle(ctx, now);
        }
    }

    #[cfg(feature = "inspection")]
    pub(super) fn inspection_input(&mut self, ctx: &egui::Context) {
        // egui-inspection can append scoped events after the native raw hook.
        let toggle = ctx.input_mut(|input| {
            let blurred = !input.focused
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)));
            self.consume_f11(&mut input.events, blurred)
        });
        if toggle {
            let now = Instant::now();
            #[cfg(target_os = "linux")]
            if let Probe::X11(probe) = &self.probe {
                self.observed = probe.fullscreen();
                self.probe_attempted = true;
                self.next_probe = now + PROBE_INTERVAL;
            }
            self.request_toggle(ctx, now);
        }
    }

    fn request_toggle(&mut self, ctx: &egui::Context, now: Instant) {
        if self.requested.is_none() {
            if let Some(actual) = self.observed {
                self.requested = Some((!actual, now + CONFIRM_TIME));
                self.f11_goal = Some(!actual);
                self.warning = None;
                self.restore_until = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!actual));
                ctx.request_repaint_after(PROBE_INTERVAL);
            } else {
                self.warning = Some("The desktop did not report its window mode.");
            }
        }
    }

    /// Every F11 event belongs here, including releases, repeats and blurred
    /// batches. A held key can request a change at most once.
    fn consume_f11(&mut self, events: &mut Vec<egui::Event>, blurred: bool) -> bool {
        let mut toggle = false;
        if blurred {
            self.f11_down = false;
        }
        events.retain(|event| {
            let egui::Event::Key {
                key: egui::Key::F11,
                pressed,
                repeat,
                ..
            } = event
            else {
                return true;
            };
            if !pressed {
                self.f11_down = false;
            } else if !blurred && !repeat && !self.f11_down {
                self.f11_down = true;
                toggle = true;
            }
            false
        });
        toggle
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let label = match (self.requested, self.observed) {
            (Some((true, _)), _) => "Switching to fullscreen…",
            (Some((false, _)), _) => "Switching to windowed…",
            (None, Some(true)) => "Borderless Fullscreen · F11",
            (None, Some(false)) => "Windowed · F11",
            (None, None) => "Window Mode Unavailable · F11",
        };
        ui.add(egui::Label::new(label).truncate())
            .on_hover_text("F11 switches between Windowed and Borderless Fullscreen.");
    }

    /// The size the window returns to when it leaves fullscreen, in points.
    pub(super) fn windowed_size(&self) -> egui::Vec2 {
        self.windowed_size
    }

    /// Aim for a script's choice (`host.window.set`): fullscreen or not,
    /// and the size the window has when windowed. A mode change goes
    /// through the same confirmation as F11; a windowed resize waits for
    /// the compositor the same way a restore does.
    pub(super) fn aim(&mut self, ctx: &egui::Context, fullscreen: bool, windowed: egui::Vec2) {
        let now = Instant::now();
        let resized = (windowed - self.windowed_size).length_sq() > 1.0;
        self.windowed_size = windowed;
        let goal = self.requested.map(|(goal, _)| goal).or(self.observed);
        // A script's choice is saved by the script's own call, not here.
        self.f11_goal = None;
        if goal != Some(fullscreen) {
            self.aim_goal = Some(fullscreen);
            self.requested = Some((fullscreen, now + CONFIRM_TIME));
            self.warning = None;
            self.restore_until = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
            ctx.request_repaint_after(PROBE_INTERVAL);
        } else if !fullscreen && resized && self.requested.is_none() {
            self.resize(ctx, windowed);
        }
    }

    /// Ask for a windowed size and wait for the compositor to apply it.
    /// Fullscreen, or a mode change in progress, only keeps the size.
    pub(super) fn resize(&mut self, ctx: &egui::Context, windowed: egui::Vec2) {
        self.windowed_size = windowed;
        if self.requested.is_none() && self.observed != Some(true) {
            self.restore_until = Some(Instant::now() + SIZE_RESTORE_TIME);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(windowed));
            ctx.request_repaint_after(PROBE_INTERVAL);
        }
    }

    /// A mode F11 changed to once the desktop confirmed it, or the mode the
    /// desktop kept when it refused a script's switch, taken once so the
    /// saved choice agrees with the window: `Some(true)` for fullscreen.
    /// A refused F11 press saves nothing; the saved choice was already the
    /// mode the window kept.
    pub(super) fn take_chosen(&mut self) -> Option<bool> {
        self.chosen.take()
    }

    /// The mode the desktop last confirmed: `Some(true)` for fullscreen.
    pub(super) fn observed(&self) -> Option<bool> {
        self.observed
    }

    pub(super) fn warning(&self) -> Option<&'static str> {
        self.warning
    }
}

enum Probe {
    Viewport,
    #[cfg(target_os = "linux")]
    X11(Box<X11Probe>),
    Unavailable,
}

#[cfg(target_os = "linux")]
struct X11Probe {
    connection: RustConnection,
    window: u32,
    state: Atom,
    fullscreen: Atom,
}

#[cfg(target_os = "linux")]
impl Probe {
    fn x11(window: u32) -> Option<Self> {
        let (connection, _) = x11rb::connect(None).ok()?;
        let atom = |name: &[u8]| Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom);
        let state = atom(b"_NET_WM_STATE")?;
        let fullscreen = atom(b"_NET_WM_STATE_FULLSCREEN")?;
        Some(Self::X11(Box::new(X11Probe {
            connection,
            window,
            state,
            fullscreen,
        })))
    }
}

#[cfg(target_os = "linux")]
impl X11Probe {
    fn fullscreen(&self) -> Option<bool> {
        // The X11 winit getter may report the requested mode before the window
        // manager changes it. Read the compositor's property on this window.
        let reply = self
            .connection
            .get_property(false, self.window, self.state, AtomEnum::ATOM, 0, 64)
            .ok()?
            .reply()
            .ok()?;
        if reply.type_ == u32::from(AtomEnum::NONE) {
            return Some(false);
        }
        if reply.bytes_after != 0 {
            return None;
        }
        let fullscreen = reply.value32()?.any(|state| state == self.fullscreen);
        Some(fullscreen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, ViewportCommand, ViewportId};

    fn key(key: Key, pressed: bool, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        }
    }

    fn frame(
        mode: &mut WindowMode,
        cx: &egui::Context,
        fullscreen: Option<bool>,
        size: egui::Vec2,
        events: Vec<Event>,
    ) -> (Vec<Event>, Vec<ViewportCommand>) {
        let mut raw = egui::RawInput {
            events,
            focused: true,
            ..Default::default()
        };
        let info = raw.viewports.get_mut(&ViewportId::ROOT).unwrap();
        info.fullscreen = fullscreen;
        info.inner_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        let blurred = raw
            .events
            .iter()
            .any(|event| matches!(event, Event::WindowFocused(false)));
        mode.input(cx, &mut raw, blurred);
        let events = raw.events.clone();
        let mut output = cx.run_ui(raw, |_| {});
        output.textures_delta.clear();
        let mut commands = std::mem::take(
            &mut output
                .viewport_output
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .commands,
        );
        commands.retain(|command| {
            matches!(
                command,
                ViewportCommand::Fullscreen(_) | ViewportCommand::InnerSize(_)
            )
        });
        (events, commands)
    }

    #[test]
    fn f11_is_host_owned_and_restore_waits_for_the_compositor() {
        let mut mode = WindowMode::start(Probe::Viewport, &PlayerWindow::default());
        let cx = egui::Context::default();
        let resized = egui::vec2(1030.0, 741.0);
        let desktop = egui::vec2(1920.0, 1080.0);
        assert!(frame(&mut mode, &cx, Some(false), resized, vec![])
            .1
            .is_empty());
        let e = key(Key::E, true, false);
        let (input, commands) = frame(
            &mut mode,
            &cx,
            Some(false),
            resized,
            vec![
                key(Key::F11, true, false),
                key(Key::F11, true, true),
                e.clone(),
            ],
        );
        assert_eq!(input, vec![e]);
        assert!(commands.contains(&ViewportCommand::Fullscreen(true)));
        assert_eq!(mode.observed, Some(false));
        let (input, commands) = frame(
            &mut mode,
            &cx,
            Some(true),
            desktop,
            vec![key(Key::F11, true, true)],
        );
        assert!(input.is_empty() && commands.is_empty());
        assert_eq!(mode.observed, Some(true));
        let (input, commands) = frame(
            &mut mode,
            &cx,
            Some(true),
            desktop,
            vec![key(Key::F11, false, false), key(Key::F11, true, false)],
        );
        assert!(input.is_empty());
        assert!(commands.contains(&ViewportCommand::Fullscreen(false)));
        assert!(!commands
            .iter()
            .any(|c| matches!(c, ViewportCommand::InnerSize(_))));
        let (_, commands) = frame(&mut mode, &cx, Some(false), desktop, vec![]);
        assert!(commands.contains(&ViewportCommand::InnerSize(resized)));
        assert_eq!(mode.windowed_size, resized);
        frame(&mut mode, &cx, Some(false), resized, vec![]);
        assert!(mode.restore_until.is_none());
    }

    #[test]
    fn mode_timeout_and_focus_loss_do_not_claim_fullscreen() {
        let mut mode = WindowMode::start(
            Probe::Viewport,
            &PlayerWindow {
                mode: Some(PlayerWindowMode::BorderlessFullscreen),
                ..Default::default()
            },
        );
        let cx = egui::Context::default();
        mode.requested = Some((true, Instant::now() - Duration::from_millis(1)));
        let (input, commands) = frame(
            &mut mode,
            &cx,
            Some(false),
            egui::vec2(960.0, 720.0),
            vec![
                Event::WindowFocused(false),
                Event::WindowFocused(true),
                key(Key::F11, true, false),
            ],
        );
        assert_eq!(
            input,
            vec![Event::WindowFocused(false), Event::WindowFocused(true)]
        );
        assert!(commands.is_empty());
        assert_eq!(mode.observed, Some(false));
        assert!(mode.requested.is_none());
        assert_eq!(
            mode.warning(),
            Some("The desktop did not confirm fullscreen.")
        );
    }

    /// The window-system calls a script's request makes, read from egui's
    /// recorded viewport commands: no real window is involved.
    #[test]
    fn a_script_request_asks_once_and_borderless_keeps_the_windowed_size() {
        use super::super::window::{current_target, plan, project_target};
        use rot_scene::window_settings::{WindowChange, WindowMode as Mode, WindowRequest};
        let project = project_target(&PlayerWindow::default());
        let display = [1280, 720];
        let request = |mode, size, vsync| WindowRequest {
            reset: false,
            change: WindowChange { mode, size, vsync },
        };
        let mut mode = WindowMode::start(Probe::Viewport, &PlayerWindow::default());
        let cx = egui::Context::default();
        let desktop = egui::vec2(1280.0, 720.0);
        let start = egui::vec2(1100.0, 720.0);
        assert!(frame(&mut mode, &cx, Some(false), start, vec![])
            .1
            .is_empty());
        let apply = |mode: &mut WindowMode, wanted: WindowRequest| {
            let now = current_target(mode.observed(), mode.windowed_size(), 1.0, true);
            let plan = plan(now, &wanted, project, display, 1.0);
            mode.aim(&cx, plan.fullscreen, plan.windowed);
            plan
        };

        // Windowed 960 x 540: one resize, nothing else.
        let plan = apply(
            &mut mode,
            request(Some(Mode::Windowed), Some([960, 540]), None),
        );
        assert_eq!(plan.vsync, None);
        let (_, commands) = frame(&mut mode, &cx, Some(false), start, vec![]);
        assert_eq!(
            commands,
            vec![ViewportCommand::InnerSize(egui::vec2(960.0, 540.0))]
        );
        let small = egui::vec2(960.0, 540.0);
        assert!(frame(&mut mode, &cx, Some(false), small, vec![])
            .1
            .is_empty());
        assert_eq!(mode.windowed_size(), small);

        // Borderless with vertical sync off: fullscreen, the windowed size
        // kept, and a new present mode.
        let plan = apply(
            &mut mode,
            request(Some(Mode::Borderless), None, Some(false)),
        );
        assert_eq!(plan.vsync, Some(false));
        assert_eq!(
            super::super::window::present_mode(false),
            wgpu::PresentMode::AutoNoVsync
        );
        let (_, commands) = frame(&mut mode, &cx, Some(false), small, vec![]);
        assert_eq!(commands, vec![ViewportCommand::Fullscreen(true)]);
        assert!(frame(&mut mode, &cx, Some(true), desktop, vec![])
            .1
            .is_empty());
        assert_eq!(mode.windowed_size(), small);
        // Asking again for what it already is asks for nothing.
        apply(&mut mode, request(Some(Mode::Borderless), None, None));
        assert!(frame(&mut mode, &cx, Some(true), desktop, vec![])
            .1
            .is_empty());

        // Back to windowed: leave fullscreen, then restore 960 x 540.
        apply(&mut mode, request(Some(Mode::Windowed), None, None));
        let (_, commands) = frame(&mut mode, &cx, Some(true), desktop, vec![]);
        assert_eq!(commands, vec![ViewportCommand::Fullscreen(false)]);
        let (_, commands) = frame(&mut mode, &cx, Some(false), desktop, vec![]);
        assert_eq!(commands, vec![ViewportCommand::InnerSize(small)]);

        // Too large for the display: clamped to it.
        let plan = apply(&mut mode, request(None, Some([4000, 3000]), None));
        assert_eq!(plan.windowed, desktop);
        // A reset returns to the project's 1100 x 760, clamped to 720 high.
        let plan = apply(
            &mut mode,
            WindowRequest {
                reset: true,
                ..Default::default()
            },
        );
        assert_eq!(
            (plan.fullscreen, plan.windowed),
            (false, egui::vec2(1100.0, 720.0))
        );
    }

    /// F11 and the saved choice agree: a confirmed F11 change is saved, a
    /// refused one is not, and the next start opens in the saved mode.
    #[test]
    fn f11_saves_the_mode_the_desktop_confirmed() {
        use super::super::window::{chosen_change, start_player_window, start_target};
        let project = PlayerWindow::default();
        let mut mode = WindowMode::start(Probe::Viewport, &project);
        let cx = egui::Context::default();
        let window = egui::vec2(1100.0, 760.0);
        let desktop = egui::vec2(1920.0, 1080.0);
        frame(&mut mode, &cx, Some(false), window, vec![]);
        frame(
            &mut mode,
            &cx,
            Some(false),
            window,
            vec![key(Key::F11, true, false)],
        );
        // Asked, not yet confirmed: nothing to save.
        assert_eq!(mode.take_chosen(), None);
        frame(
            &mut mode,
            &cx,
            Some(true),
            desktop,
            vec![key(Key::F11, false, false)],
        );
        assert_eq!(mode.take_chosen(), Some(true));
        assert_eq!(mode.take_chosen(), None);

        // The next start with that choice saved opens fullscreen.
        let saved = chosen_change(true);
        let start = start_player_window(&project, start_target(&project, Some(saved)));
        assert_eq!(
            start.effective_mode(),
            PlayerWindowMode::BorderlessFullscreen
        );
        // F11 saves the mode only; the size it returns to is the project's.
        assert_eq!(start.effective_size(), project.effective_size());
        assert_eq!((saved.size, saved.vsync), (None, None));

        // Back to windowed with F11.
        frame(
            &mut mode,
            &cx,
            Some(true),
            desktop,
            vec![key(Key::F11, true, false)],
        );
        frame(
            &mut mode,
            &cx,
            Some(false),
            window,
            vec![key(Key::F11, false, false)],
        );
        assert_eq!(mode.take_chosen(), Some(false));
        let start =
            start_player_window(&project, start_target(&project, Some(chosen_change(false))));
        assert_eq!(start.effective_mode(), PlayerWindowMode::Windowed);

        // A script's change is saved by the script, not as an F11 choice.
        mode.aim(&cx, true, window);
        frame(&mut mode, &cx, Some(true), desktop, vec![]);
        assert_eq!(mode.take_chosen(), None);

        // A change the desktop never confirms is not saved.
        let mut refused = WindowMode::start(Probe::Viewport, &project);
        frame(&mut refused, &cx, Some(false), window, vec![]);
        frame(
            &mut refused,
            &cx,
            Some(false),
            window,
            vec![key(Key::F11, true, false)],
        );
        refused.requested = refused.requested.map(|(goal, _)| (goal, Instant::now()));
        frame(&mut refused, &cx, Some(false), window, vec![]);
        assert_eq!(
            refused.warning(),
            Some("The desktop did not confirm fullscreen.")
        );
        assert_eq!(refused.take_chosen(), None);

        // A script's switch the desktop refuses saves the mode it kept,
        // once, and asks for nothing more.
        refused.aim(&cx, true, window);
        let (_, commands) = frame(&mut refused, &cx, Some(false), window, vec![]);
        assert_eq!(commands, vec![ViewportCommand::Fullscreen(true)]);
        assert_eq!(refused.take_chosen(), None);
        refused.requested = refused.requested.map(|(goal, _)| (goal, Instant::now()));
        frame(&mut refused, &cx, Some(false), window, vec![]);
        assert_eq!(refused.take_chosen(), Some(false));
        for _ in 0..3 {
            assert!(frame(&mut refused, &cx, Some(false), window, vec![])
                .1
                .is_empty());
        }
        assert_eq!(refused.take_chosen(), None);
    }
}
