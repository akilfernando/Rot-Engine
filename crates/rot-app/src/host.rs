#[path = "host_offscreen.rs"]
pub(crate) mod offscreen;
#[path = "host_window.rs"]
mod window;
#[path = "host_window_mode.rs"]
mod window_mode;
use crate::creation::{PlayerWindow, PlayerWindowMode, MIN_WINDOW_SIZE};
use crate::{egui, Application, Gamepads, InputFrame, Runtime};
use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use window_mode::WindowMode;

/// Linux development host options. max_frames bounds UI-frame smoke tests (1..=10000).
#[derive(Clone, Debug)]
pub struct HostOptions {
    pub title: String,
    pub player_window: PlayerWindow,
    /// The window the player chose last time (`host.window`, F11), over
    /// `player_window`; read from the game's saved settings.
    pub saved_window: Option<rot_scene::window_settings::WindowChange>,
    /// Enable F11 and compositor status for packaged players.
    pub player_window_controls: bool,
    pub app_id: String,
    pub tick_duration: Duration,
    pub max_frames: Option<u64>,
    pub start_running: bool,
    pub initial_camera: Option<rot_render::CameraState>,
    /// Where the Development Build's Profiler saves captures: the game's
    /// logs folder. None offers no Save Capture.
    pub capture_folder: Option<PathBuf>,
}

impl Default for HostOptions {
    fn default() -> Self {
        Self {
            title: "Application".into(),
            player_window: PlayerWindow::default(),
            saved_window: None,
            player_window_controls: false,
            app_id: "org.rot.application".into(),
            tick_duration: Duration::from_millis(100),
            max_frames: None,
            start_running: false,
            initial_camera: None,
            capture_folder: None,
        }
    }
}

struct Diagnostics;
impl log::Log for Diagnostics {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record<'_>) {
        self.report(record, |line| eprintln!("{line}"));
    }
    fn flush(&self) {}
}

impl Diagnostics {
    fn report(&self, record: &log::Record<'_>, output: impl FnOnce(std::fmt::Arguments<'_>)) {
        if log::Log::enabled(self, record.metadata())
            && !rot_support::platform::audio::duplicate_reactor_disconnect(
                record.target(),
                *record.args(),
            )
        {
            output(format_args!(
                "{} {}: {}",
                record.level(),
                record.target(),
                record.args()
            ));
        }
    }
}

static DIAGNOSTICS: Diagnostics = Diagnostics;

/// Launch a single shared scene viewport. No editor, MCP listener, cache writes or new GPU path.
/// Existing caller loggers are preserved; otherwise warning/error diagnostics go to stderr.
pub fn run<A: Application>(app: A, options: HostOptions) -> Result<(), String> {
    run_host(app, options, false, true, false, None)
}

/// Launch with scene resources deferred while the view can use a solid SDR
/// fill. The first frame that needs the full scene renderer installs it.
pub fn run_with_deferred_scene_renderer<A: Application>(
    app: A,
    options: HostOptions,
) -> Result<(), String> {
    run_host(app, options, true, true, false, None)
}

/// Launch the packaged player and defer scene resources until they are needed.
/// Development mode (a Development Build or `--development`) exposes the host
/// toolbar and diagnostics, opens with the Stats overlay and marks the title.
pub fn run_packaged_player<A: Application>(
    app: A,
    options: HostOptions,
    development: bool,
    icon: Option<Arc<egui::IconData>>,
) -> Result<(), String> {
    run_host(app, options, true, development, development, icon)
}

/// The window title. A packaged development build says so, as Unity's and
/// Unreal's development players do.
fn window_title(options: &HostOptions, development_build: bool) -> String {
    let title = options.player_window.effective_title(&options.title);
    if development_build {
        format!("{title} (Development)")
    } else {
        title
    }
}

/// Motion blur draws only while the game runs and is not paused, by the
/// host or by its own Game UI, so a held frame is sharp.
fn motion_blur_draws<A: Application>(runtime: &Runtime<A>) -> bool {
    runtime.is_running() && !runtime.app().game_ui_session().is_some_and(|ui| ui.paused)
}

fn initial_navigation(
    camera: Option<rot_render::CameraState>,
    development: bool,
    development_build: bool,
) -> rot_render::NavigationOptions {
    rot_render::NavigationOptions {
        camera,
        show_controls: development,
        show_stats: development_build,
        // The window's Game view keeps a TAA history when a scene chooses it.
        temporal_aa: true,
        lod_switching: rot_render::LodSwitching::Play,
        ..Default::default()
    }
}

fn run_host<A: Application>(
    mut app: A,
    options: HostOptions,
    defer_scene_renderer: bool,
    development: bool,
    development_build: bool,
    icon: Option<Arc<egui::IconData>>,
) -> Result<(), String> {
    if options.title.trim().is_empty() || options.app_id.trim().is_empty() {
        return Err("application title and app_id must not be empty".into());
    }
    if options.max_frames.is_some_and(|n| n == 0 || n > 10_000) {
        return Err("max_frames must be 1..=10000".into());
    }
    if options
        .initial_camera
        .is_some_and(|camera| !camera.is_valid())
    {
        return Err("invalid application initial camera".into());
    }
    if options.initial_camera.is_some()
        && app.content().has_player_camera()
        && app.content().draw_frame().active_camera().is_none()
    {
        return Err(
            "Remove legacy initial camera framing when the scene owns a player view".into(),
        );
    }
    if log::set_logger(&DIAGNOSTICS).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    rot_render::configure_setup(&mut setup);
    options.player_window.validate()?;
    // The saved choice is applied before the first frame; its size is
    // checked against the display once the display is known.
    let start = window::start_target(&options.player_window, options.saved_window);
    let start_window = window::start_player_window(&options.player_window, start);
    let size = start_window.effective_size();
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    wgpu_options.surface.present_mode = window::present_mode(start.vsync);
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([size.width as f32, size.height as f32])
            .with_min_inner_size([MIN_WINDOW_SIZE.width as f32, MIN_WINDOW_SIZE.height as f32])
            .with_fullscreen(
                start_window.effective_mode() == PlayerWindowMode::BorderlessFullscreen,
            )
            .with_app_id(&options.app_id)
            .with_icon(icon.unwrap_or_else(rot_render::window_icon)),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..wgpu_options
        },
        ..Default::default()
    };
    let title = window_title(&options, development_build);
    let exit_error = Arc::new(Mutex::new(None));
    let host_error = exit_error.clone();
    eframe::run_native(&title, native, Box::new(move |cc| {
        let render = cc.wgpu_render_state.as_ref().ok_or("Vulkan renderer unavailable")?;
        let mut gamepads = Gamepads::default();
        if app.keyboard_actions().is_some() {
            app.gamepad_connection_changed(gamepads.poll().connected);
        }
        let adapter = render.adapter.get_info();
        let adapter = format!(
            "{} ({:?}, {} {})",
            adapter.name, adapter.backend, adapter.driver, adapter.driver_info
        );
        app.graphics_adapter(&adapter);
        app.initialize_native()?;
        let mut runtime = Runtime::new(app, options.tick_duration)?;
        runtime.set_running(options.start_running);
        let metrics = (!defer_scene_renderer).then(|| {
            let quality = runtime.app().quality().unwrap_or_else(|| options.player_window.resolved_quality());
            rot_render::install_with_sample_limit(render, quality.anti_aliasing)
        });
        Ok(Box::new(Host {
            development,
            window_mode: options.player_window_controls.then(|| WindowMode::new(cc, &start_window)),
            window: window::HostWindow::starting(options.player_window_controls.then_some(start)),
            game_ui_needs_focus: true,
            action_surface: None,
            action_surface_rect: None,
            action_content_rect: None,
            native_action_input: Default::default(),
            gamepads,
            gamepad_frame: None,
            last_gamepad_frame: None,
            action_control_owned: false,
            action_claim_frame: None,
            last_control_frame: None,
            last_action_frame: None,
            last_buffered_frame: None,
            last_buffered_input_frame: None,
            navigation: initial_navigation(options.initial_camera, development, development_build),
            profiler: None,
            link: None,
            profiler_note: None,
            adapter: Some(adapter),
            runtime, metrics, defer_scene_renderer, screen_color: Default::default(), render: Some(render.clone()), options, last_frame: Instant::now(), error: None,
            ui_frames: 0, receipt: None, exit_error: host_error,
        }))
    })).map_err(|e| format!("application desktop/Vulkan initialization failed: {e}; verify your desktop session and Vulkan driver"))?;
    let error = exit_error
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    error.map_or(Ok(()), |error| {
        Err(format!("application closed with unresolved error: {error}"))
    })
}

struct Host<A: Application> {
    runtime: Runtime<A>,
    options: HostOptions,
    development: bool,
    window_mode: Option<WindowMode>,
    /// `host.window`: what the game was last told about its window.
    window: window::HostWindow,
    last_frame: Instant,
    metrics: Option<rot_render::MetricsHandle>,
    defer_scene_renderer: bool,
    screen_color: rot_render::ScreenColorCache,
    render: Option<eframe::egui_wgpu::RenderState>,
    error: Option<String>,
    ui_frames: u64,
    /// What became of the latest draw, for a host that waits for it.
    receipt: Option<rot_render::FrameReceipt>,
    exit_error: Arc<Mutex<Option<String>>>,
    navigation: rot_render::NavigationOptions,
    /// The Development Build's Profiler; `None` while it is off.
    profiler: Option<rot_render::profiler::Recorder>,
    /// The editor's live link to the Profiler; open only while it is on.
    link: Option<crate::profile_link::Link>,
    /// Where the last Save Capture went, or why it failed.
    profiler_note: Option<String>,
    /// The graphics adapter a saved capture names.
    adapter: Option<String>,
    game_ui_needs_focus: bool,
    action_surface: Option<egui::Id>,
    action_surface_rect: Option<egui::Rect>,
    action_content_rect: Option<egui::Rect>,
    native_action_input: crate::NativeActionInput,
    gamepads: crate::Gamepads,
    gamepad_frame: Option<rot_scene::input::GamepadFrame>,
    last_gamepad_frame: Option<u64>,
    action_control_owned: bool,
    action_claim_frame: Option<u64>,
    last_control_frame: Option<u64>,
    last_action_frame: Option<u64>,
    last_buffered_frame: Option<u64>,
    last_buffered_input_frame: Option<u64>,
}

impl<A: Application> Host<A> {
    fn report(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            if self.error.as_ref() != Some(&error) {
                eprintln!("Rot Engine application: {error}");
            }
            self.error = Some(error);
            self.runtime.set_running(false);
        }
    }
    fn reset(&mut self) {
        self.game_ui_needs_focus = true;
        match self.runtime.reset() {
            Ok(()) => {
                self.error = None;
                if !self.development {
                    self.runtime.set_running(true);
                }
            }
            Err(error) => self.report(Err(error)),
        }
        self.last_frame = Instant::now();
    }

    fn route_keyboard(&mut self, ctx: &egui::Context) {
        if self.runtime.app().keyboard_actions().is_some() {
            self.route_action_keyboard(ctx);
            return;
        }
        // UI gets first refusal: editing text or keyboard-focused widgets must not drive behavior.
        // So does a Game UI input field: what a player types there is text.
        let mut input = InputFrame::default();
        if !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.focused)
            && !crate::game_ui_navigation::text_captured(ctx)
        {
            if self.development
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))
                && self.error.is_none()
                && !self.runtime.app().completed()
            {
                self.runtime.set_running(!self.runtime.is_running());
            }
            input = ctx.input(|i| InputFrame {
                pressed: i
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::Key {
                            key,
                            pressed: true,
                            repeat: false,
                            ..
                        } if !self.development || *key != egui::Key::Space => Some(*key),
                        _ => None,
                    })
                    .collect(),
                held: i
                    .keys_down
                    .iter()
                    .filter(|key| !self.development || **key != egui::Key::Space)
                    .copied()
                    .collect(),
                modifiers: i.modifiers,
            });
        }
        // Empty state on focus loss also releases application-owned held-key behavior.
        if self.error.is_none() {
            let result = self.runtime.app_mut().input(&input);
            self.report(result);
        }
    }
    fn revoke_action_control(&mut self) {
        self.native_action_input.clear();
        self.action_control_owned = false;
        self.action_claim_frame = None;
        self.runtime.app_mut().cancel_action_input();
    }
    fn release_action_control(&mut self, ctx: &egui::Context) {
        self.revoke_action_control();
        if let Some(surface) = self.action_surface {
            ctx.memory_mut(|memory| memory.surrender_focus(surface));
        }
    }
    fn route_action_keyboard(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        let focused = ctx.input(|i| i.focused);
        let focus_lost = !focused
            || ctx.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)))
            });
        if self.error.is_some()
            || focus_lost
            || ctx.memory(|memory| memory.top_modal_layer().is_some())
        {
            self.release_action_control(ctx);
            self.last_action_frame = Some(frame);
            return;
        }
        if !self.runtime.is_running()
            && !self.runtime.app().has_game_ui_buttons()
            && !(self.runtime.app().has_game_ui_buttons()
                && self.runtime.app().binding_capture_active())
        {
            self.release_action_control(ctx);
            if self.development
                && !ctx.egui_wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))
            {
                self.runtime.set_running(true);
            }
            self.last_action_frame = Some(frame);
            return;
        }
        if self.action_control_owned
            && ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Tab,
                            pressed: true,
                            ..
                        }
                    )
                })
            })
        {
            // Leave egui's actual focus and traversal intent intact. Surrendering
            // here would restart traversal instead of leaving the viewport.
            self.revoke_action_control();
            self.last_action_frame = Some(frame);
            return;
        }
        if ctx.input(|i| crate::escape_pressed(&i.events)) {
            self.release_action_control(ctx);
            self.last_action_frame = Some(frame);
            return;
        }
        if !self.action_control_owned {
            self.runtime.app_mut().cancel_action_input();
            if self.development
                && !ctx.egui_wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))
            {
                self.runtime.set_running(false);
            }
            self.last_action_frame = Some(frame);
            return;
        }
        let forbidden_modifier = ctx.input(|input| {
            crate::conflicting_modifiers(self.runtime.app().keyboard_actions(), input)
        });
        if forbidden_modifier && !self.runtime.app().binding_capture_active()
            || egui::Popup::is_any_open(ctx)
        {
            self.release_action_control(ctx);
            self.last_action_frame = Some(frame);
            return;
        }
        // Activation admits no gameplay events, including on a discarded pass.
        // Tab/Escape, blur, popups and modifiers take priority over its focus claim.
        if self.action_claim_frame == Some(frame) {
            self.last_action_frame = Some(frame);
            self.runtime.app_mut().cancel_action_input();
            return;
        }
        // The current viewport Response is built after routing. Egui will
        // surrender its focus on outside clicks then, so reject that interaction
        // now, before a held key could advance a same-frame tick.
        let outside_pointer = !self.native_action_input.locked()
            && ctx.input(|input| {
                (input.pointer.any_pressed() || input.pointer.any_click())
                    && !self.native_action_input.preserves_release(&input.events)
            })
            && ctx
                .input(|input| input.pointer.interact_pos())
                .is_none_or(|position| {
                    self.action_surface_rect
                        .is_none_or(|rect| !rect.contains(position))
                });
        if outside_pointer {
            self.release_action_control(ctx);
            self.last_action_frame = Some(frame);
            return;
        }
        let owns_focus = ctx.memory(|memory| {
            self.action_surface
                .is_some_and(|surface| memory.focused() == Some(surface))
        });
        if !owns_focus {
            self.release_action_control(ctx);
            self.last_action_frame = Some(frame);
            return;
        }
        // Discarded layout passes must not replay a short down/up after an
        // earlier pass's tick already consumed it.
        if self.last_action_frame == Some(frame) {
            return;
        }
        self.last_action_frame = Some(frame);
        let as_mouse = self.runtime.app().touch_as_mouse();
        self.native_action_input.set_touch_as_mouse(as_mouse);
        let mut events = self
            .native_action_input
            .frame(ctx, self.action_content_rect);
        events.gamepad = self.gamepad_frame.take();
        if events.transitions.len() > 256
            || events.touches.len() > 256
            || events.on_screen.len() > 256
        {
            self.release_action_control(ctx);
            self.report(Err(
                "Input overflow; controls suspended. Reset to recover.".into()
            ));
            return;
        }
        let result = self.runtime.app_mut().action_native_frame(&events);
        self.report(result);
    }

    // Shared production layout also permits the GPU-free owner case to inspect
    // real panel/callback bounds without constructing a native eframe::Frame.
    #[cfg(test)]
    fn scene_ui(&mut self, root: &mut egui::Ui) {
        self.scene_ui_with_input_time(root, None);
    }
    fn scene_ui_with_input_time(&mut self, root: &mut egui::Ui, input_time: Option<Duration>) {
        let ctx = root.ctx().clone();
        if self.development {
            self.development_panels(root, &ctx);
        } else if let Some(error) = self.error.clone() {
            egui::Panel::top("application-error").show(root, |ui| {
                ui.colored_label(ui.visuals().error_fg_color, &error);
                ui.horizontal(|ui| {
                    if ui.button("Reset").clicked() {
                        self.reset();
                    }
                    if ui.button("Quit").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        }
        self.game_view(root, &ctx, input_time);
        if self.profiler.is_some() {
            self.profiler_window(&ctx);
        }
    }

    fn set_profiling(&mut self, on: bool, ctx: &egui::Context) {
        if let Some(port) = self.runtime.app().debugger().filter(|_| on) {
            let ctx = ctx.clone();
            port.wake_with(move || ctx.request_repaint());
        }
        // The link closes before a new one opens; off, there is none.
        self.link = None;
        self.profiler = on.then(|| {
            let mut recorder = rot_render::profiler::Recorder::default();
            recorder.set_recording(true);
            recorder
        });
        self.navigation.profiler = None;
        self.profiler_note = None;
        self.runtime.app_mut().set_script_timing(on);
        // The editor can attach while a run with a logs folder profiles.
        let folder = self.options.capture_folder.as_deref();
        if let Some(folder) = folder.filter(|_| on && self.development) {
            match crate::profile_link::Link::open_with(
                folder,
                &self.options.title,
                self.adapter.as_deref(),
                self.runtime.app().debugger(),
            ) {
                Ok(link) => self.link = Some(link),
                Err(error) => self.profiler_note = Some(format!("Editor link not opened: {error}")),
            }
        }
    }

    /// Before the frame's ticks: Stats' frame time, and the Profiler's frame.
    fn begin_profile_frame(&mut self, id: u64, cpu_seconds: Option<f32>) {
        // Lines typed in the editor's Profiler run at this frame's ticks.
        if let Some(link) = &self.link {
            crate::profile_link::take_commands(self.runtime.app_mut(), link);
        }
        self.navigation.frame_cpu_seconds = cpu_seconds;
        self.navigation.profiler = self
            .profiler
            .as_mut()
            .and_then(|recorder| recorder.begin_frame(id, cpu_seconds, Instant::now()));
    }

    /// After the frame's ticks and UI work.
    fn end_profile_frame(&mut self, id: u64) {
        let Some(recorder) = &mut self.profiler else {
            return;
        };
        crate::profile_link::end_frame(recorder, self.runtime.app_mut(), id, self.link.as_mut());
    }

    fn profiler_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 640.0);
        egui::Window::new("Profiler")
            .id(egui::Id::unique("application-profiler"))
            .open(&mut open)
            .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(8.0, -8.0))
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.set_width(width);
                let Some(recorder) = &mut self.profiler else {
                    return;
                };
                if recorder.frames.is_empty() {
                    ui.label("Waiting for frames");
                    return;
                }
                let id = recorder.frames[recorder.selection()].id;
                ui.horizontal(|ui| {
                    ui.label(format!("Frame {id}"));
                    let folder = self.options.capture_folder.as_ref();
                    let save = ui
                        .add_enabled(folder.is_some(), egui::Button::new("Save Capture"))
                        .on_hover_text("Save the recorded frames to the game's logs folder")
                        .on_disabled_hover_text("This run has no logs folder");
                    if let Some(folder) = folder.filter(|_| save.clicked()) {
                        let capture = crate::profile_capture::Capture {
                            game: self.options.title.clone(),
                            adapter: self.adapter.clone(),
                            frames: recorder.frames.iter().cloned().collect(),
                        };
                        self.profiler_note =
                            Some(match crate::profile_capture::save(folder, &capture) {
                                Ok(path) => format!("Saved {}", path.display()),
                                Err(error) => format!("Capture not saved: {error}"),
                            });
                    }
                    let snapshot = ui
                        .add_enabled(folder.is_some(), egui::Button::new("Save Memory Snapshot"))
                        .on_hover_text("Save what is using memory now to the game's logs folder")
                        .on_disabled_hover_text("This run has no logs folder");
                    if let Some(folder) = folder.filter(|_| snapshot.clicked()) {
                        let snapshot = crate::memory_snapshot::MemorySnapshot::new(
                            self.options.title.clone(),
                            crate::resident_bytes(),
                            self.render.as_ref().and_then(rot_render::memory_rows),
                            self.runtime.app().memory_rows(),
                        );
                        self.profiler_note =
                            Some(match crate::memory_snapshot::save(folder, &snapshot) {
                                Ok(path) => format!("Saved {}", path.display()),
                                Err(error) => format!("Snapshot not saved: {error}"),
                            });
                    }
                });
                if let Some(note) = &self.profiler_note {
                    ui.add(egui::Label::new(note.as_str()).truncate());
                }
                recorder.chart(ui, &rot_render::profiler::BUILD_TRACKS);
                let frame = &recorder.frames[recorder.selection()];
                let state = recorder.gpu_state_label(frame);
                let height = (ui.ctx().content_rect().height() * 0.4).max(120.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        egui::CollapsingHeader::new("GPU Passes")
                            .id_salt("application-profiler-passes")
                            .show(ui, |ui| {
                                rot_render::profiler::gpu_passes_ui(ui, frame, state);
                            });
                        egui::CollapsingHeader::new("Systems")
                            .id_salt("application-profiler-systems")
                            .show(ui, |ui| rot_render::profiler::systems_ui(ui, frame, true));
                    });
            });
        if !open {
            self.set_profiling(false, ctx);
        }
    }

    fn development_panels(&mut self, root: &mut egui::Ui, ctx: &egui::Context) {
        egui::Panel::top("application-lifecycle").show(root, |ui| {
            ui.horizontal(|ui| {
                let running = self.runtime.is_running();
                let completed = self.runtime.app().completed();
                let enabled = self.error.is_none() && !completed;
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(if running { "Pause" } else { "Run" }),
                    )
                    .on_hover_text("Space outside text fields and focused controls")
                    .clicked()
                {
                    self.runtime.set_running(!running);
                }
                if ui
                    .add_enabled(enabled && !running, egui::Button::new("Step"))
                    .clicked()
                {
                    let result = self.runtime.step();
                    self.report(result);
                }
                if ui
                    .button("Reset")
                    .on_hover_text("Restore application state and pause")
                    .clicked()
                {
                    self.reset();
                }
                ui.separator();
                ui.label(if completed {
                    "Complete"
                } else if self.runtime.is_running() {
                    "Running"
                } else {
                    "Paused"
                });
                ui.label(format!("Tick {}", self.runtime.tick()));
                if ui
                    .selectable_label(self.navigation.show_stats, "Stats")
                    .on_hover_text("Frame time, draw calls and triangles over the game view")
                    .clicked()
                {
                    self.navigation.show_stats = !self.navigation.show_stats;
                }
                if ui
                    .selectable_label(self.profiler.is_some(), "Profiler")
                    .on_hover_text("Frame, renderer, GPU and Lua time over the last 300 frames")
                    .clicked()
                {
                    self.set_profiling(self.profiler.is_none(), ctx);
                }
                if self.runtime.app().keyboard_actions().is_some() {
                    let game_menu = self
                        .runtime
                        .app()
                        .game_ui_session()
                        .is_some_and(|state| state.menu_enabled);
                    let label = match (self.action_control_owned, game_menu) {
                        (true, true) => "Release controls",
                        (true, false) => "Release controls (Esc)",
                        _ => "Control runtime",
                    };
                    if ui
                        .add_enabled(
                            self.runtime.is_running()
                                && self.error.is_none()
                                && self.action_surface.is_some(),
                            egui::Button::new(label),
                        )
                        .on_hover_text(if game_menu {
                            "Escape or controller Start opens the game menu."
                        } else {
                            "Escape releases scene controls. Use Pause to stop the simulation."
                        })
                        .clicked()
                        && self.last_control_frame != Some(ctx.cumulative_frame_nr())
                    {
                        self.last_control_frame = Some(ctx.cumulative_frame_nr());
                        if self.action_control_owned {
                            self.release_action_control(ctx);
                        } else if !ctx.input(|input| crate::escape_pressed(&input.events)) {
                            self.action_control_owned = true;
                            self.action_claim_frame = Some(ctx.cumulative_frame_nr());
                            self.native_action_input.begin_control(ctx);
                        }
                    }
                }

                if let Some(mode) = &self.window_mode {
                    mode.show(ui);
                }
                if let Some(message) = self
                    .metrics
                    .as_ref()
                    .and_then(|metrics| metrics.lock().ok())
                    .and_then(|metrics| {
                        (metrics.frames > 0)
                            .then(|| metrics.display_status.warning())
                            .flatten()
                    })
                {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(message).color(ui.visuals().warn_fg_color),
                        )
                        .truncate(),
                    )
                    .on_hover_text(message);
                }
            });
            if let Some(warning) = self.window_mode.as_ref().and_then(WindowMode::warning) {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
            if let Some(error) = &self.error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("{error} · Correct the settings/content and Reset."),
                );
            }
        });
        egui::Panel::right("application-controls")
            .default_size(280.0)
            .resizable(true)
            .show(root, |ui| {
                let playing = self.runtime.is_running();
                let result = self.runtime.app_mut().ui_with_playback(ui, playing);
                self.report(result);
            });
    }

    fn game_view(
        &mut self,
        root: &mut egui::Ui,
        ctx: &egui::Context,
        input_time: Option<Duration>,
    ) {
        if self.runtime.app_mut().take_reset_request() {
            self.reset();
        }
        let native_pointer = self.runtime.app().game_cursor_settings().is_some()
            || self
                .runtime
                .app()
                .keyboard_actions()
                .is_some_and(rot_scene::input::has_mouse_actions);
        let game_ui = self.runtime.app().game_ui_takes_pointer()
            || self.runtime.app().game_ui_owns_pointer()
            || self
                .runtime
                .app()
                .game_ui_session()
                .is_some_and(|ui| ui.menu_enabled || ui.paused);
        let world_ui = self.runtime.app().world_ui_takes_pointer();
        let buffered =
            native_pointer || game_ui || world_ui || self.runtime.app().buffered_viewport_input();
        let first_buffered_pass =
            !buffered || self.last_buffered_frame != Some(ctx.cumulative_frame_nr());
        if buffered && first_buffered_pass {
            self.last_buffered_frame = Some(ctx.cumulative_frame_nr());
            if ctx.input(|input| {
                !input.focused
                    || crate::escape_pressed(&input.events)
                        && !self
                            .runtime
                            .app()
                            .game_ui_session()
                            .is_some_and(|ui| ui.menu_enabled)
                        && !(self.runtime.app().has_game_ui_buttons()
                            && self.runtime.app().binding_capture_active())
            }) || egui::Popup::is_any_open(ctx)
                || ctx.memory(|memory| memory.top_modal_layer().is_some())
            {
                self.release_action_control(ctx);
                self.runtime.app_mut().cancel_viewport_input();
            }
            let result = self.runtime.app_mut().viewport_frame_begin(ctx);
            self.report(result);
        }
        if !buffered {
            self.route_keyboard(ctx);
        }
        if first_buffered_pass && !native_pointer && !game_ui && !world_ui {
            if let Some(elapsed) = input_time {
                let advanced = self.runtime.advance(elapsed).map(|_| ());
                self.report(advanced);
            }
        }

        // Application UI/input may have edited scene data. Invalid state never reaches the GPU.
        let valid = self.runtime.app().content().validate();
        let can_render = valid.is_ok();
        self.report(valid);
        let mut panel = egui::CentralPanel::default();
        if !self.development {
            panel = panel.frame(egui::Frame::NONE);
        }
        let mut game_pointer_region = true;
        let pixel_size = self.options.player_window.pixel_size();
        panel.show(root, |ui| {
            // A Pixel Size draws the game in a whole-number multiple of it,
            // centred, with black bars; the game, its UI and its pointer
            // all use that picture.
            let mut pixel_ui;
            let pixel_layout = pixel_size.and_then(|size| {
                rot_render::pixel_size_layout(ui.max_rect(), ctx.pixels_per_point(), size)
            });
            let ui = match pixel_layout {
                Some(layout) => {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK);
                    pixel_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt("rot-pixel-size")
                            .max_rect(layout.rect),
                    );
                    &mut pixel_ui
                }
                None => ui,
            };
            self.navigation.fixed_resolution = pixel_layout.and(pixel_size);
            self.navigation.pixel_perfect = pixel_layout.is_some();
            if can_render {
                if self.navigation.show_stats {
                    self.navigation.network = self.runtime.app().network_row();
                }
                self.navigation.player_view = self.runtime.app().content().has_player_camera()
                    || self.options.player_window_controls && self.options.initial_camera.is_none();
                // The player's quality choice, else the project's level.
                self.navigation.quality = self.runtime.app().quality()
                    .unwrap_or_else(|| self.options.player_window.resolved_quality());
                self.navigation.motion_blur = self.navigation.picture.is_none()
                    && motion_blur_draws(&self.runtime);
                let mut surface = {
                    let app = self.runtime.app();
                    let selected = app.selected();
                    // Only a game with keyboard actions makes the surface a focus target.
                    self.navigation.focusable = app.keyboard_actions().is_some();
                    rot_render::allocate_viewport(
                        ui, app.content().scene(), selected.as_slice(), &mut self.navigation,
                    )
                };
                // With a Pixel Size, scripts measure the screen and the
                // pointer in its pixels.
                let screen = rot_render::game_screen_pixels(surface.rect, ctx.pixels_per_point());
                let fixed = self.navigation.fixed_resolution.filter(|_| screen.is_some());
                self.runtime.app_mut().game_screen_changed(fixed.or(screen));
                self.native_action_input.set_game_scale(fixed.and_then(|[width, height]| {
                    surface.rect.is_positive().then(|| {
                        egui::vec2(
                            width as f32 / surface.rect.width(),
                            height as f32 / surface.rect.height(),
                        )
                    })
                }));
                let content = self.runtime.app().content();
                let draw = content.draw_frame();
                let split = draw.has_screen_camera_outputs();
                let primary = if split {
                    let camera = crate::blended_game_camera(draw, ctx).or_else(|| content.transform_camera());
                    rot_render::game_camera_content(draw, surface.rect, ctx.pixels_per_point(), camera)
                } else {
                    Some(surface.rect)
                };
                if primary.is_none() {
                    self.native_action_input.apply_cursor(Default::default());
                }
                let grabbed = self.native_action_input.locked();
                let game_focus = self.action_surface.filter(|_| self.action_control_owned);
                let ownership = if grabbed || primary.is_none() || self.runtime.app().game_ui_owns_pointer() {
                    Ok(crate::ViewportInputOwnership::default())
                } else {
                    self.runtime.app_mut().viewport_interaction_with_game_focus(ui, primary.unwrap_or(surface.rect), game_focus)
                };
                let ownership = match ownership {
                    Ok(ownership) => ownership,
                    Err(error) => {
                        self.report(Err(error));
                        crate::ViewportInputOwnership { pointer: true, keyboard: true, keep_game_keyboard: false }
                    }
                };
                let mut game_input = crate::GameUiInput::default();
                let can_claim_surface = !self.development
                    && !self.action_control_owned
                    && self.runtime.is_running()
                    && self.error.is_none()
                    && self.runtime.app().keyboard_actions().is_some()
                    && !ownership.pointer
                    && !ownership.keyboard
                    && !egui::Popup::is_any_open(ctx)
                    && ctx.memory(|memory| memory.top_modal_layer().is_none())
                    && ctx.input(|input| {
                        input.focused && !crate::escape_pressed(&input.events)
                            && !crate::conflicting_modifiers(self.runtime.app().keyboard_actions(), input)
                    });
                let mut claim_game_ui = can_claim_surface
                    && (surface.response.clicked()
                        && (!split || surface.response.interact_pointer_pos()
                            .is_some_and(|pointer| primary.is_some_and(|rect| rect.contains(pointer))))
                        || self.game_ui_needs_focus && !ctx.egui_wants_keyboard_input());
                if game_ui && self.error.is_none() && ctx.input(|input| input.focused)
                    && !egui::Popup::is_any_open(ctx)
                    && ctx.memory(|memory| memory.top_modal_layer().is_none())
                {
                    let auto_focus = self.game_ui_needs_focus
                        && !ctx.egui_wants_keyboard_input()
                        && self.runtime.app().has_game_ui_buttons();
                    let escape = ctx.input(|input| crate::escape_pressed(&input.events));
                    let owns_focus = self.action_control_owned && (grabbed
                        || self.action_surface.is_some_and(|id| ctx.memory(|memory| {
                            memory.has_focus(id) || memory.had_focus_last_frame(id)
                                && escape
                        })))
                        || auto_focus;
                    let result = self.runtime.app_mut().viewport_game_ui(
                        ui, primary.unwrap_or(surface.rect), owns_focus && !ownership.keyboard,
                        primary.is_some() && !grabbed && !ownership.pointer, self.gamepad_frame.as_mut(),
                    );
                    match result {
                        Ok(input) => game_input = input,
                        Err(error) => self.report(Err(error)),
                    }
                    claim_game_ui |= game_input.keyboard || game_input.pointer
                        || (auto_focus && !ownership.keyboard && !ownership.pointer);
                }
                if world_ui {
                    let free = self.error.is_none()
                        && ctx.input(|input| input.focused)
                        && !egui::Popup::is_any_open(ctx)
                        && ctx.memory(|memory| memory.top_modal_layer().is_none())
                        && !ownership.pointer
                        && !self.runtime.app().binding_capture_active();
                    let pointer = if !free {
                        crate::WorldPointer::None
                    } else if grabbed {
                        crate::WorldPointer::Locked(&mut self.native_action_input)
                    } else {
                        crate::WorldPointer::Free
                    };
                    match self.runtime.app_mut().viewport_world_ui(ctx, surface.rect, pointer) {
                        Ok(input) => {
                            game_input.pointer |= input.pointer;
                            claim_game_ui |= input.pointer;
                        }
                        Err(error) => self.report(Err(error)),
                    }
                }
                self.game_ui_needs_focus &= !claim_game_ui;
                let effect = self.runtime.app_mut().take_game_ui_effect();
                if effect.start { self.runtime.set_running(true); }
                if effect.quit { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                surface.input_owned = ownership.pointer || ownership.keyboard || grabbed || game_input.pointer || game_input.keyboard;
                self.action_content_rect = if native_pointer && !ownership.pointer {
                    if split {
                        primary.map(|rect| rect.intersect(ui.clip_rect()))
                    } else {
                        let content = self.runtime.app().content();
                        let camera = crate::blended_game_camera(content.draw_frame(), ctx)
                            .or_else(|| content.transform_camera());
                        match camera.and_then(|camera| camera.aspect_ratio) {
                            Some(aspect) => rot_render::transform_camera_viewport(surface.rect, ctx.pixels_per_point(), aspect)
                                .map(|(rect, _)| rect.intersect(ui.clip_rect())),
                            None => Some(surface.rect.intersect(ui.clip_rect())),
                        }
                    }
                } else {
                    None
                };
                if buffered {
                    let frame = ctx.cumulative_frame_nr();
                    if (ownership.pointer || ownership.keyboard) && !ownership.keep_game_keyboard {
                        self.release_action_control(ctx);
                    } else if self.last_buffered_input_frame != Some(frame) {
                        self.route_keyboard(ctx);
                    }
                    self.last_buffered_input_frame = Some(frame);
                }
                if (native_pointer || game_ui || world_ui) && first_buffered_pass {
                    if let Some(elapsed) = input_time {
                        let advanced = self.runtime.advance(elapsed).map(|_| ());
                        self.report(advanced);
                    }
                }
                self.navigation.world_ui = self.runtime.app_mut().world_ui(ctx);
                let (viewport, split) = {
                    let app = self.runtime.app();
                    let content = app.content();
                    let selected = app.selected();
                    self.navigation.player_view = content.has_player_camera()
                        || self.options.player_window_controls && self.options.initial_camera.is_none();
                    surface.set_transform_camera(crate::blended_game_camera(content.draw_frame(), ctx)
                        .or_else(|| content.drawn_camera()));
                    let shader = content.scene().screen_color.as_ref();
                    let crate::ContentScene::Behavior(scene) = &content.scene;
                    // Cameras and Post Process Volumes may have shaders of their own.
                    let sources = rot_render::frame_screen_colors(scene);
                    let own_shaders = !sources.is_empty();
                    if (shader.is_some() || own_shaders) && self.metrics.is_none() {
                        self.metrics = self.render.as_ref().map(|render| {
                            rot_render::install_with_sample_limit(render, self.navigation.quality.anti_aliasing)
                        });
                    }
                    self.navigation.screen_color = self.screen_color.for_view(
                        self.render.as_ref(), ctx, shader, |error| log::warn!("{error}"),
                    );
                    self.navigation.screen_colors = self.screen_color.for_sources(
                        self.render.as_ref(), ctx, sources, |error| log::warn!("{error}"),
                    );
                    if shader.is_none() && !own_shaders && self.defer_scene_renderer {
                        surface.allow_solid_sdr();
                    }
                    let split = scene.has_screen_camera_outputs();
                    self.navigation.atlases = content.atlases().cloned();
                    let viewport = rot_render::render_game_draw_frame(
                        ui,
                        scene,
                        selected.as_slice(),
                        content.meshes(),
                        content.textures(),
                        &mut self.navigation,
                        surface,
                    );
                    (viewport, split)
                };
                game_pointer_region = !split || viewport.player_content.is_some();
                self.receipt = Some(viewport.receipt.clone());
                if self.metrics.is_none() && viewport.receipt.scene_callback_queued() {
                    // Eframe prepares queued callbacks after this UI pass. Use
                    // the current committed scene, including start transitions.
                    self.metrics = self.render.as_ref().map(|render| {
                        rot_render::install_with_sample_limit(render, self.navigation.quality.anti_aliasing)
                    });
                }
                if self.runtime.app().keyboard_actions().is_some() {
                    self.action_surface = Some(viewport.response.id);
                    self.action_surface_rect = if split { viewport.player_content } else { Some(viewport.rect) };
                    // The activation button is outside the viewport. Request
                    // focus only after its real Response has processed that click.
                    if claim_game_ui && !self.action_control_owned {
                        self.action_control_owned = true;
                        self.action_claim_frame = Some(ctx.cumulative_frame_nr());
                        self.native_action_input.begin_control(ctx);
                    }
                    if self.action_control_owned && (claim_game_ui || ownership.keep_game_keyboard
                        || self.action_claim_frame == Some(ctx.cumulative_frame_nr()))
                    {
                        viewport.response.request_focus();
                    }
                    if self.action_control_owned && viewport.response.has_focus() {
                        let arrow_navigation = ctx.input(|input| {
                            !input.key_pressed(egui::Key::Tab)
                                && !input.key_pressed(egui::Key::Escape)
                                && input.events.iter().any(|event| matches!(event,
                                    egui::Event::Key { key, pressed: true, modifiers, .. }
                                    if *modifiers == egui::Modifiers::NONE
                                        && matches!(*key, egui::Key::ArrowLeft | egui::Key::ArrowRight
                                            | egui::Key::ArrowUp | egui::Key::ArrowDown)))
                        });
                        ctx.memory_mut(|memory| {
                            memory.set_focus_lock_filter(viewport.response.id, egui::EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                tab: self.runtime.app().has_game_ui_buttons(),
                                escape: self.runtime.app().binding_capture_active() && self.runtime.app().has_game_ui_buttons()
                                    || self.runtime.app().game_ui_session().is_some_and(|state| state.menu_enabled),
                            });
                            // On the first owned frame the previous filter was
                            // empty when begin_pass queued directional navigation.
                            if arrow_navigation { memory.move_focus(egui::FocusDirection::None); }
                        });
                    }
                }
                let overlay_rect = if split {
                    viewport.player_content.unwrap_or(viewport.rect)
                } else {
                    viewport.rect
                };
                let painter = ui.painter().with_clip_rect(overlay_rect);
                let overlay = self.runtime.app_mut().viewport_overlay(&painter, overlay_rect);
                self.report(overlay);
                // A Timeline fade covers the whole picture, every split
                // screen view and the Game UI; the Pixel Size bars stay black.
                crate::hud::paint_screen_fade(
                    &ui.painter().with_clip_rect(viewport.rect),
                    viewport.rect,
                    self.runtime.app().content().draw_frame().screen_fade(),
                );
                if let Some(id) = viewport.picked {
                    self.runtime.app_mut().select(&id);
                }
            } else {
                ui.label(
                    "Scene unavailable. Correct the application content and Reset to recover.",
                );
            }
        });
        if game_pointer_region
            && self.action_control_owned
            && self.runtime.is_running()
            && self.error.is_none()
        {
            self.native_action_input.apply_cursor(
                self.runtime
                    .app()
                    .game_cursor_settings()
                    .unwrap_or_default(),
            );
        } else {
            self.native_action_input.apply_cursor(Default::default());
        }
    }
}

impl<A: Application> Host<A> {
    /// Tell the game about its window before this frame's ticks.
    fn report_window(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let vsync = frame
            .wgpu_surface_config()
            .is_none_or(|config| window::waits_for_display(config.present_mode));
        let fullscreen = self.window_mode.as_ref().and_then(WindowMode::observed);
        let state = ctx.input(|input| {
            window::reported_state(input.viewport(), input.pixels_per_point, fullscreen, vsync)
        });
        if let Some(state) = self.window.changed(state) {
            self.runtime.app_mut().set_window_state(state);
            let monitor_known = ctx.input(|input| input.viewport().monitor_size.is_some());
            self.fit_start(ctx, state, monitor_known);
        }
    }

    /// Once the display is known, a saved size that does not fit falls back
    /// to the project's (`WindowTarget::fit`), and a size the window did
    /// not get is asked for once. It runs one time, so it cannot loop.
    fn fit_start(
        &mut self,
        ctx: &egui::Context,
        state: rot_scene::window_settings::WindowState,
        monitor_known: bool,
    ) {
        let (Some(mode), Some(start)) =
            (&mut self.window_mode, self.window.take_start(monitor_known))
        else {
            return;
        };
        let project = window::project_target(&self.options.player_window);
        let target = start.fit(project, state.display());
        let ppp = ctx.pixels_per_point();
        let windowed = egui::vec2(
            target.windowed[0] as f32 / ppp,
            target.windowed[1] as f32 / ppp,
        );
        let fullscreen = target.mode == rot_scene::window_settings::WindowMode::Borderless;
        if !fullscreen && [state.width, state.height] != target.windowed {
            mode.resize(ctx, windowed);
        } else {
            mode.aim(ctx, fullscreen, windowed);
        }
    }

    /// Carry out what scripts asked for this frame. Only the packaged
    /// player's window is changed; a development host without window
    /// controls drops the request.
    fn apply_window_request(
        &mut self,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
        request: rot_scene::window_settings::WindowRequest,
    ) {
        let Some(mode) = &mut self.window_mode else {
            return;
        };
        let config = frame.wgpu_surface_config();
        let current = window::current_target(
            mode.observed(),
            mode.windowed_size(),
            ctx.pixels_per_point(),
            config.is_none_or(|config| window::waits_for_display(config.present_mode)),
        );
        let display = self.window.display();
        let plan = window::plan(
            current,
            &request,
            window::project_target(&self.options.player_window),
            display,
            ctx.pixels_per_point(),
        );
        if let (Some(vsync), Some(mut config)) = (plan.vsync, config) {
            config.present_mode = window::present_mode(vsync);
            frame.set_wgpu_surface_config(config);
        }
        mode.aim(ctx, plan.fullscreen, plan.windowed);
    }
}

impl<A: Application> eframe::App for Host<A> {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.native_action_input.isolate_grabbed_pointer(raw);
        let blurred = !raw.focused
            || raw
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(false)));
        if self.action_control_owned
            && crate::escape_pressed(&raw.events)
            && !self
                .runtime
                .app()
                .game_ui_session()
                .is_some_and(|ui| ui.menu_enabled)
            && !self.runtime.app().binding_capture_active()
        {
            self.release_action_control(ctx);
        }
        if let Some(mode) = &mut self.window_mode {
            mode.input(ctx, raw, blurred);
        }
        if blurred {
            self.runtime.app_mut().cancel_viewport_input();
        }
        if self.runtime.app().keyboard_actions().is_some() && blurred {
            // A coalesced blur/regain batch can end focused while the
            // application's separate held-key latch still needs cancellation.
            self.release_action_control(ctx);
        }
    }
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.native_action_input.attach_window(frame, ctx);
        let frame_id = ctx.cumulative_frame_nr();
        if self.last_gamepad_frame != Some(frame_id)
            && self.runtime.app().keyboard_actions().is_some()
        {
            self.last_gamepad_frame = Some(frame_id);
            let gamepad = self.gamepads.poll();
            if gamepad.device_changed || !gamepad.connected {
                self.gamepads.stop_rumble(crate::RumbleStop::Disconnected);
            }
            self.runtime
                .app_mut()
                .gamepad_connection_changed(gamepad.connected);
            self.gamepad_frame = Some(gamepad);
        }
        #[cfg(feature = "inspection")]
        if let Some(mode) = &mut self.window_mode {
            mode.inspection_input(ctx);
        }
        if let Some(render) = &self.render {
            let result = rot_render::maintain_assets(render, ctx).map(|_| ());
            self.report(result);
        }
    }
    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.report_window(&ctx, frame);
        if ctx.input(|i| i.viewport().close_requested()) && !self.runtime.app_mut().request_close()
        {
            self.runtime.set_running(false);
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.ui_frames = self.ui_frames.saturating_add(1);
        let frame_id = ctx.cumulative_frame_nr();
        self.begin_profile_frame(frame_id, frame.info().cpu_usage);
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last_frame);
        self.last_frame = now;
        let authored_input = self.runtime.app().keyboard_actions().is_some();
        let buffered = self.runtime.app().buffered_viewport_input();
        if !authored_input && !buffered {
            let advanced = self.runtime.advance(elapsed).map(|_| ());
            self.report(advanced);
        }
        self.scene_ui_with_input_time(root, (authored_input || buffered).then_some(elapsed));
        if let Some(request) = self.runtime.app_mut().take_window_request() {
            self.apply_window_request(&ctx, frame, request);
        }
        if let Some(fullscreen) = self.window_mode.as_mut().and_then(WindowMode::take_chosen) {
            self.runtime
                .app_mut()
                .window_chosen(window::chosen_change(fullscreen));
        }
        if let Some(request) = self.runtime.take_rumble() {
            self.gamepads.rumble(request);
        }
        self.gamepads.advance_rumble(elapsed);
        self.end_profile_frame(frame_id);
        if !ctx.input(|input| input.focused) {
            self.gamepads.stop_rumble(crate::RumbleStop::FocusLost);
        }
        // A paused game stays in its session; see `Application::service_network`.
        if self.runtime.app_mut().service_network() {
            ctx.request_repaint_after(crate::SERVICE_INTERVAL);
        }
        // A game the debugger paused looks each tick whether it may go on.
        if self.runtime.is_running() || self.runtime.waits_for_debugger() {
            ctx.request_repaint_after(
                self.options
                    .tick_duration
                    .saturating_sub(self.runtime.accumulator),
            );
        }
        if let Some(limit) = self.options.max_frames {
            if self.ui_frames >= limit {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint();
            }
        }
    }
}

impl<A: Application> Drop for Host<A> {
    fn drop(&mut self) {
        let metrics = self.metrics.as_ref().map(|metrics| {
            metrics
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        });
        let empty_metrics = rot_render::Metrics::default();
        let metrics = metrics.as_deref().unwrap_or(&empty_metrics);
        *self
            .exit_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = self.error.clone();
        eprintln!(
            "Rot Engine application summary: tick={} completed={} ui_frames={} frames={} objects={} mesh_uploads={} mesh_upload_bytes={} draw_calls={} unresolved_error={}",
            self.runtime.tick(),
            self.runtime.app().completed(),
            self.ui_frames,
            metrics.frames,
            metrics.objects,
            metrics.mesh_uploads,
            metrics.mesh_upload_bytes,
            metrics.draw_calls,
            self.error.is_some()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Content, MeshMap, Step};

    #[test]
    fn diagnostics_skip_the_duplicate_reactor_disconnect_and_report_audio_failures() {
        fn reported(level: log::Level, target: &str, message: &str) -> Vec<String> {
            let mut lines = Vec::new();
            DIAGNOSTICS.report(
                &log::Record::builder()
                    .level(level)
                    .target(target)
                    .args(format_args!("{message}"))
                    .build(),
                |line| lines.push(line.to_string()),
            );
            lines
        }

        use log::Level::{Error, Info, Warn};
        let reactor = "pulseaudio::client::reactor";
        let duplicate = "Reactor error: Client disconnected";
        let lines = reported(Error, reactor, duplicate);
        if cfg!(target_os = "linux") {
            assert!(lines.is_empty(), "clean shutdown logged {lines:?}");
        } else {
            assert_eq!(lines, [format!("ERROR {reactor}: {duplicate}")]);
        }
        for (level, target, message) in [
            (Warn, reactor, "Reactor error: Connection refused"),
            (Warn, "unrelated", duplicate),
            (
                Warn,
                "rot_audio",
                "Audio output unavailable: No default output device",
            ),
            (
                Error,
                "rot_audio",
                "Audio output disconnected: Client disconnected",
            ),
        ] {
            assert_eq!(
                reported(level, target, message),
                [format!("{level} {target}: {message}")]
            );
        }
        assert!(reported(Info, "unrelated", "informational message").is_empty());
    }

    #[test]
    fn a_development_build_opens_with_controls_stats_and_a_marked_title() {
        let options = HostOptions {
            title: "rail".into(),
            ..Default::default()
        };
        assert_eq!(window_title(&options, false), "Rot Engine | rail");
        assert_eq!(
            window_title(&options, true),
            "Rot Engine | rail (Development)"
        );
        let mut authored = options.clone();
        authored.player_window.title = Some("Night Rail".into());
        assert_eq!(window_title(&authored, true), "Night Rail (Development)");

        let normal = initial_navigation(None, false, false);
        assert!(!normal.show_controls && !normal.show_stats);
        let development = initial_navigation(None, true, true);
        assert!(development.show_controls && development.show_stats);
        // Other development hosts keep their controls without the overlay.
        let tool = initial_navigation(None, true, false);
        assert!(tool.show_controls && !tool.show_stats);

        // A built game's Stats shows the frame time eframe measured.
        let mut host = test_host(ProfiledApp::new(), true);
        host.navigation = development;
        let ctx = egui::Context::default();
        let texts = profiled_pass(&mut host, &ctx, Vec::new()).0;
        assert!(
            texts.iter().any(|(text, _)| text.contains("4.0 ms")),
            "Stats shows the frame time: {texts:?}"
        );
    }

    #[test]
    fn motion_blur_draws_only_while_the_game_runs_unpaused() {
        struct Paused(ProfiledApp, rot_scene::game_ui::UiSession);
        impl Application for Paused {
            fn content(&self) -> &Content {
                self.0.content()
            }
            fn tick(&mut self, step: Step) -> Result<(), String> {
                self.0.tick(step)
            }
            fn reset(&mut self) -> Result<(), String> {
                self.0.reset()
            }
            fn game_ui_session(&self) -> Option<&rot_scene::game_ui::UiSession> {
                Some(&self.1)
            }
        }
        let mut runtime = Runtime::new(ProfiledApp::new(), Duration::from_millis(16)).unwrap();
        assert!(!motion_blur_draws(&runtime), "stopped");
        runtime.set_running(true);
        assert!(motion_blur_draws(&runtime), "running");
        runtime.set_running(false);
        assert!(!motion_blur_draws(&runtime), "paused by the host");
        let session = rot_scene::game_ui::UiSession {
            paused: true,
            ..Default::default()
        };
        let mut runtime = Runtime::new(
            Paused(ProfiledApp::new(), session),
            Duration::from_millis(16),
        )
        .unwrap();
        runtime.set_running(true);
        assert!(!motion_blur_draws(&runtime), "paused by its Game UI");
        assert!(!initial_navigation(None, false, false).motion_blur);
    }

    struct ProfiledApp {
        content: Content,
        timing: bool,
        debugger: Option<Arc<crate::debug_link::Port>>,
    }

    impl ProfiledApp {
        fn new() -> Self {
            Self {
                content: Content::new(rot_scene::Scene::demo(), MeshMap::new()).unwrap(),
                timing: false,
                debugger: None,
            }
        }
    }

    impl Application for ProfiledApp {
        fn content(&self) -> &Content {
            &self.content
        }
        fn tick(&mut self, _step: Step) -> Result<(), String> {
            Ok(())
        }
        fn reset(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn set_script_timing(&mut self, on: bool) {
            self.timing = on;
        }
        fn debugger(&self) -> Option<Arc<crate::debug_link::Port>> {
            self.debugger.clone()
        }
        fn memory_rows(&self) -> Vec<crate::memory_snapshot::MemoryRow> {
            use crate::memory_snapshot::{MemoryKind, MemoryRow};
            vec![MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", 4 << 20)]
        }
        fn take_script_reports(
            &mut self,
        ) -> Option<Vec<(u64, rot_behavior::script_profile::Report)>> {
            use rot_behavior::{script_profile, system_profile};
            self.timing.then(|| {
                let report = script_profile::Report {
                    totals: script_profile::Totals {
                        time: Duration::from_micros(500),
                        calls: 1,
                        failed: 0,
                    },
                    rows: vec![script_profile::Row {
                        source_id: "file-lua-1".into(),
                        origin: Some("@rot/file-lua-1".into()),
                        source_hash: None,
                        line: None,
                        callback: script_profile::Callback::Update,
                        event: None,
                        totals: script_profile::Totals {
                            time: Duration::from_micros(500),
                            calls: 1,
                            failed: 0,
                        },
                        owners: Vec::new(),
                        other_owners: Default::default(),
                    }],
                    ticks: vec![system_profile::Tick {
                        total: Duration::from_micros(800),
                        spans: vec![system_profile::Span {
                            system: system_profile::System::Physics,
                            start: Duration::from_micros(100),
                            duration: Duration::from_micros(300),
                        }],
                    }],
                    ..Default::default()
                };
                vec![(3, report)]
            })
        }
        fn script_path(&self, source_id: &str) -> Option<String> {
            (source_id == "file-lua-1").then(|| "Assets/Door.lua".to_owned())
        }
    }

    fn test_host<A: Application>(app: A, development: bool) -> Host<A> {
        let options = HostOptions::default();
        Host {
            development,
            window_mode: None,
            window: Default::default(),
            game_ui_needs_focus: true,
            action_surface: None,
            action_surface_rect: None,
            action_content_rect: None,
            native_action_input: Default::default(),
            gamepads: Default::default(),
            gamepad_frame: None,
            last_gamepad_frame: None,
            action_control_owned: false,
            action_claim_frame: None,
            last_control_frame: None,
            last_action_frame: None,
            last_buffered_frame: None,
            last_buffered_input_frame: None,
            navigation: rot_render::NavigationOptions::default(),
            profiler: None,
            link: None,
            profiler_note: None,
            adapter: Some("Test Adapter".into()),
            runtime: Runtime::new(app, options.tick_duration).unwrap(),
            options,
            last_frame: Instant::now(),
            metrics: Some(Arc::new(Mutex::new(rot_render::Metrics::default()))),
            defer_scene_renderer: false,
            screen_color: Default::default(),
            render: None,
            error: None,
            ui_frames: 0,
            receipt: None,
            exit_error: Arc::new(Mutex::new(None)),
        }
    }

    /// One host frame as `ui` runs it, with 4 ms of CPU time reported for the
    /// previous frame. Returns the drawn text with positions, and the repaint
    /// the frame asked for.
    fn profiled_pass(
        host: &mut Host<ProfiledApp>,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> (Vec<(String, egui::Pos2)>, Duration) {
        let id = ctx.cumulative_frame_nr();
        host.begin_profile_frame(id, Some(0.004));
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                events,
                // A tenth of a second per frame lets window fades finish.
                time: Some(id as f64 * 0.1),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| host.scene_ui(ui),
        );
        host.end_profile_frame(id);
        output.textures_delta.clear();
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()).center(),
                )),
                _ => None,
            })
            .collect();
        let repaint = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        (texts, repaint)
    }

    #[test]
    fn development_profiler_toggle_charts_every_track_and_costs_nothing_off() {
        let ctx = egui::Context::default();
        let click = |position| {
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };

        // A normal build has no toolbar, so no toggle.
        let mut normal = test_host(ProfiledApp::new(), false);
        for _ in 0..3 {
            let (texts, _) = profiled_pass(&mut normal, &ctx, Vec::new());
            assert!(!texts.iter().any(|(text, _)| text == "Profiler"));
        }
        assert!(normal.profiler.is_none() && normal.navigation.profiler.is_none());

        let ctx = egui::Context::default();
        let mut host = test_host(ProfiledApp::new(), true);
        let mut toggle = None;
        let mut repaints = Vec::new();
        for _ in 0..6 {
            let (texts, repaint) = profiled_pass(&mut host, &ctx, Vec::new());
            toggle = texts
                .iter()
                .find_map(|(text, at)| (text == "Profiler").then_some(*at));
            repaints.push(repaint);
        }
        // egui settles its first layout passes; then an idle paused game rests.
        assert_eq!(repaints.last(), Some(&Duration::MAX), "{repaints:?}");
        assert!(host.profiler.is_none(), "off at start");
        assert!(host.navigation.profiler.is_none(), "off, no receipt");
        assert!(!host.runtime.app().timing, "off, Lua is not timed");
        // Stats still gets the frame time with the Profiler off.
        assert_eq!(host.navigation.frame_cpu_seconds, Some(0.004));

        let toggle = toggle.expect("a Profiler toggle beside Stats");
        profiled_pass(&mut host, &ctx, click(toggle));
        assert!(host.profiler.is_some() && host.runtime.app().timing);
        let mut texts = Vec::new();
        let mut repaint = Duration::ZERO;
        for _ in 0..6 {
            (texts, repaint) = profiled_pass(&mut host, &ctx, Vec::new());
        }
        assert!(
            host.navigation.profiler.is_some(),
            "on, the renderer reports"
        );
        let recorder = host.profiler.as_ref().unwrap();
        assert!(recorder.frames.len() >= 5, "{}", recorder.frames.len());
        let last = recorder.frames.back().unwrap();
        assert_eq!(last.lua_ms, Some(0.5));
        assert!((last.cpu_ms.unwrap() - 4.0).abs() < 1e-3);
        assert!(last.present_ms.is_some(), "the clock measures the interval");
        for (label, unit, _) in rot_render::profiler::BUILD_TRACKS {
            assert!(
                texts
                    .iter()
                    .any(|(text, _)| text.starts_with(&format!("{label} ({unit})"))),
                "{label} is charted: {texts:?}"
            );
        }
        assert!(texts.iter().any(|(text, _)| text == "Lua (ms)  0.50"));
        assert!(texts.iter().any(|(text, _)| text == "CPU Work (ms)  4.00"));
        assert_eq!(repaint, Duration::MAX, "on, the panel asks for no repaint");
        // The built game keeps each tick's systems with the frame.
        let cpu = last.cpu.as_ref().expect("the tick's systems");
        assert_eq!(cpu.ticks[0].number, Some(3));
        assert_eq!(cpu.ticks[0].spans[0].system, "Physics");
        // Callback rows name the script's project file, not its source key.
        assert_eq!(cpu.scripts[0].script, "Assets/Door.lua");
        let at = |texts: &[(String, egui::Pos2)], label: &str| {
            texts
                .iter()
                .find_map(|(text, at)| text.ends_with(label).then_some(*at))
        };
        for section in ["GPU Passes", "Systems"] {
            assert!(at(&texts, section).is_some(), "{section}: {texts:?}");
        }
        // Without a logs folder there is nothing to save into.
        let save = at(&texts, "Save Capture").expect("Save Capture");
        profiled_pass(&mut host, &ctx, click(save));
        assert!(host.profiler_note.is_none());
        // Open both sections; the game here has no scene callback, so its
        // passes say so beside the row that is never measured.
        // The anchored window settles its new height over a few frames.
        let settle = |host: &mut Host<ProfiledApp>| {
            (0..4)
                .map(|_| profiled_pass(host, &ctx, Vec::new()).0)
                .last()
                .unwrap()
        };
        profiled_pass(&mut host, &ctx, click(at(&texts, "GPU Passes").unwrap()));
        let texts = settle(&mut host);
        profiled_pass(&mut host, &ctx, click(at(&texts, "Systems").unwrap()));
        let texts = settle(&mut host);
        for text in [
            "Composite and UI",
            "Not Measured",
            "Tick 3  0.800 ms",
            "Physics",
            "Render Prepare",
            "Other CPU Work",
        ] {
            assert!(at(&texts, text).is_some(), "{text}: {texts:?}");
        }
        let folder = tempfile::tempdir().unwrap();
        host.options.capture_folder = Some(folder.path().to_owned());
        let texts = profiled_pass(&mut host, &ctx, Vec::new()).0;
        profiled_pass(&mut host, &ctx, click(at(&texts, "Save Capture").unwrap()));
        let note = host.profiler_note.clone().expect("saved");
        let saved = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(saved.len(), 1, "{note}");
        assert_eq!(note, format!("Saved {}", saved[0].display()));
        let capture = crate::profile_capture::open(&saved[0]).unwrap();
        assert_eq!(capture.adapter.as_deref(), Some("Test Adapter"));
        assert!(capture.frames.len() >= 5);
        let last = capture.frames.last().unwrap();
        assert_eq!(last.lua_ms, Some(0.5));
        assert_eq!(last.cpu.as_ref().unwrap().ticks[0].number, Some(3));
        assert_eq!(
            last.cpu.as_ref().unwrap().scripts[0].script,
            "Assets/Door.lua"
        );
        // A memory snapshot saves beside the capture, and the editor opens it.
        let texts = profiled_pass(&mut host, &ctx, Vec::new()).0;
        let take = at(&texts, "Save Memory Snapshot").expect("Save Memory Snapshot");
        profiled_pass(&mut host, &ctx, click(take));
        let note = host.profiler_note.clone().expect("snapshot saved");
        let path = note.strip_prefix("Saved ").expect(&note);
        assert_eq!(std::path::Path::new(path).parent(), Some(folder.path()));
        let snapshot = crate::memory_snapshot::open(std::path::Path::new(path)).unwrap();
        assert_eq!(snapshot.source, host.options.title);
        let heap = crate::memory_snapshot::MemoryKind::LuaHeap;
        assert_eq!(snapshot.total(heap), 4 << 20);
        // Process Resident moves between reads; it is only known or not.
        assert_eq!(
            snapshot.resident.is_some(),
            crate::resident_bytes().is_some()
        );
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);

        profiled_pass(&mut host, &ctx, click(toggle));
        assert!(host.profiler.is_none() && !host.runtime.app().timing);
        let mut repaints = Vec::new();
        for _ in 0..6 {
            let (texts, repaint) = profiled_pass(&mut host, &ctx, Vec::new());
            assert!(!texts.iter().any(|(text, _)| text.starts_with("Lua (ms)")));
            repaints.push(repaint);
        }
        // Once the panel's close fade ends, nothing asks for frames.
        assert_eq!(repaints.last(), Some(&Duration::MAX), "{repaints:?}");
        assert!(host.profiler.is_none() && host.navigation.profiler.is_none());
    }

    #[test]
    fn profile_link_opens_only_while_a_development_profiler_is_on() {
        use crate::profile_link::{list, Reader, FOLDER};
        let root = tempfile::tempdir().unwrap();
        let logs = root.path().join("Sample").join("logs");
        let ctx = egui::Context::default();
        // A normal build never opens one, even with a logs folder.
        let mut normal = test_host(ProfiledApp::new(), false);
        normal.options.capture_folder = Some(logs.clone());
        normal.set_profiling(true, &ctx);
        assert!(normal.link.is_none());
        normal.set_profiling(false, &ctx);

        let mut host = test_host(ProfiledApp::new(), true);
        host.options.title = "Sample".into();
        host.options.capture_folder = Some(logs.clone());
        for _ in 0..3 {
            profiled_pass(&mut host, &ctx, Vec::new());
        }
        assert!(host.link.is_none() && !logs.join(FOLDER).exists(), "off");
        host.set_profiling(true, &ctx);
        assert!(host.profiler_note.is_none(), "{:?}", host.profiler_note);
        let running = list(root.path());
        assert_eq!(running.len(), 1);
        let mut reader = Reader::connect(&running[0]).unwrap();
        assert_eq!(reader.hello().adapter.as_deref(), Some("Test Adapter"));
        for _ in 0..8 {
            profiled_pass(&mut host, &ctx, Vec::new());
        }
        let recorded: Vec<u64> = host
            .profiler
            .as_ref()
            .unwrap()
            .frames
            .iter()
            .map(|frame| frame.id)
            .collect();
        let mut frames = Vec::new();
        assert!(crate::profile_link::wait_for(
            Duration::from_secs(20),
            || {
                frames.extend(reader.ask().unwrap().frames);
                frames.len() >= recorded.len()
            }
        ));
        let received: Vec<u64> = frames.iter().map(|frame| frame.id).collect();
        assert_eq!(received, recorded);
        let last = frames.last().unwrap();
        assert_eq!(last.lua_ms, Some(0.5));
        let cpu = last.cpu.as_ref().unwrap();
        assert_eq!(cpu.ticks[0].spans[0].system, "Physics");
        assert_eq!(cpu.scripts[0].script, "Assets/Door.lua");

        // Off again: the locator is gone and the reader learns it.
        let locator = host.link.as_ref().unwrap().locator().to_owned();
        host.set_profiling(false, &ctx);
        assert!(host.link.is_none() && !locator.exists());
        assert!(list(root.path()).is_empty());
        assert!(reader.ask().is_err());
    }

    /// `--development` on a release build gives it a development window, and
    /// with it the Profiler's link, but no debugger.
    #[test]
    fn profile_link_debugger_needs_a_development_build() {
        use crate::debug_link::{list, Debugger, Port};
        for (offered, port) in [(false, None), (true, Some(Arc::new(Port::default())))] {
            let root = tempfile::tempdir().unwrap();
            let mut app = ProfiledApp::new();
            app.debugger = port;
            let mut host = test_host(app, true);
            host.options.capture_folder = Some(root.path().join("Sample").join("logs"));
            host.set_profiling(true, &egui::Context::default());
            let running = list(root.path()).pop().expect("the Profiler's link");
            let attached = Debugger::attach(&running).unwrap();
            assert_eq!(attached.is_ok(), offered);
            // Asking all the same gets no further.
            let mut reader = crate::profile_link::Reader::connect(&running).unwrap();
            assert_eq!(reader.takes_debugger(), offered);
            let reply = reader
                .request(&serde_json::json!({"ask": "debug", "do": "attach"}))
                .unwrap();
            assert!(reply.get("refused").is_some(), "{reply}");
            assert!(reader.ask().is_ok(), "the Profiler still reads");
        }
    }

    /// A paused game rests: it draws no frame until something asks for one,
    /// and only a frame lets the debugger attach or leave.
    #[test]
    fn debug_port_wakes_a_resting_window_when_the_editor_attaches_or_leaves() {
        use crate::debug_link::{Debugger, Port};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let ctx = egui::Context::default();
        let mut app = ProfiledApp::new();
        let port = Arc::new(Port::default());
        app.debugger = Some(port.clone());
        let mut host = test_host(app, true);
        host.set_profiling(true, &ctx);
        let mut repaint = Duration::ZERO;
        for _ in 0..12 {
            repaint = profiled_pass(&mut host, &ctx, Vec::new()).1;
        }
        assert_eq!(repaint, Duration::MAX, "a paused game rests");
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        ctx.set_request_repaint_callback(move |_| {
            count.fetch_add(1, Ordering::AcqRel);
        });
        let debugger = Debugger::direct(&port).unwrap().unwrap();
        assert!(
            asked.load(Ordering::Acquire) > 0,
            "the attach asks for a frame"
        );
        let mut engine = rot_behavior::Engine::new(Default::default()).unwrap();
        port.sync(&mut engine).unwrap();
        for _ in 0..12 {
            repaint = profiled_pass(&mut host, &ctx, Vec::new()).1;
        }
        assert_eq!(repaint, Duration::MAX, "it rests again, attached");
        asked.store(0, Ordering::Release);
        drop(debugger);
        assert!(asked.load(Ordering::Acquire) > 0, "so does leaving");
    }

    /// Frame time of a headless Development Build host with its Profiler
    /// on, without and then with a reader attached that asks continuously.
    /// Run by hand: `-- --ignored --nocapture profile_link_cost`.
    #[test]
    #[ignore]
    fn profile_link_cost_with_and_without_a_reader() {
        let root = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut host = test_host(ProfiledApp::new(), true);
        host.options.capture_folder = Some(root.path().join("Sample").join("logs"));
        host.set_profiling(true, &ctx);
        let mean = |host: &mut Host<ProfiledApp>| {
            for _ in 0..60 {
                profiled_pass(host, &ctx, Vec::new());
            }
            let start = Instant::now();
            for _ in 0..600 {
                profiled_pass(host, &ctx, Vec::new());
            }
            start.elapsed().as_secs_f64() * 1000.0 / 600.0
        };
        let alone = mean(&mut host);
        let running = crate::profile_link::list(root.path()).pop().unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        let reader = std::thread::spawn(move || {
            let mut reader = crate::profile_link::Reader::connect(&running).unwrap();
            let mut frames = 0;
            while !stopped.load(std::sync::atomic::Ordering::Acquire) {
                frames += reader.ask().unwrap().frames.len();
            }
            frames
        });
        let watched = mean(&mut host);
        stop.store(true, std::sync::atomic::Ordering::Release);
        let received = reader.join().unwrap();
        println!(
            "profile link cost: {alone:.3} ms/frame alone, {watched:.3} ms/frame with a reader ({received} frames received)"
        );
    }

    /// A headless Development Build with its Profiler on, for attaching the
    /// editor by hand or with ui_drive.py: games under ROT_PROFILE_LINK_ROOT,
    /// served until the file ROT_PROFILE_LINK_ROOT/stop appears (10 min at most).
    #[test]
    #[ignore]
    fn profile_link_serves_a_headless_build_until_stopped() {
        let root = std::path::PathBuf::from(std::env::var_os("ROT_PROFILE_LINK_ROOT").unwrap());
        let ctx = egui::Context::default();
        let mut host = test_host(ProfiledApp::new(), true);
        host.options.title = "Headless Sample".into();
        host.options.capture_folder = Some(root.join("Headless Sample").join("logs"));
        host.set_profiling(true, &ctx);
        let start = Instant::now();
        while !root.join("stop").exists() && start.elapsed() < Duration::from_secs(600) {
            profiled_pass(&mut host, &ctx, Vec::new());
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    // The overlay must observe the same post-advance scene used by the viewport.
    // A sidebar callback runs earlier and would expose an older tick here.
    #[test]
    fn viewport_overlay_observes_post_advance_scene_with_viewport_clipping() {
        struct OverlayApp {
            content: Content,
            tick: u64,
            observed: Vec<u64>,
            buffered: bool,
            drawable: egui::Rect,
            development: bool,
            phases: Vec<(&'static str, u64)>,
        }
        impl Application for OverlayApp {
            fn content(&self) -> &Content {
                &self.content
            }
            fn tick(&mut self, step: Step) -> Result<(), String> {
                self.tick = step.tick;
                self.phases.push(("tick", self.tick));
                self.content.scene_mut().objects[0].transform.translation[0] = step.tick as f32;
                Ok(())
            }
            fn reset(&mut self) -> Result<(), String> {
                Ok(())
            }
            fn buffered_viewport_input(&self) -> bool {
                self.buffered
            }
            fn viewport_frame_begin(&mut self, _ctx: &egui::Context) -> Result<(), String> {
                self.phases.push(("begin", self.tick));
                Ok(())
            }
            fn input(&mut self, _input: &InputFrame) -> Result<(), String> {
                self.phases.push(("input", self.tick));
                Ok(())
            }
            fn viewport_interaction(
                &mut self,
                ui: &mut egui::Ui,
                _rect: egui::Rect,
            ) -> Result<crate::ViewportInputOwnership, String> {
                self.phases.push(("interact", self.tick));
                if self.buffered && ui.ctx().current_pass_index() == 0 {
                    ui.ctx().request_discard("verify one physical-frame owner");
                }
                Ok(crate::ViewportInputOwnership::default())
            }
            fn viewport_overlay(
                &mut self,
                painter: &egui::Painter,
                rect: egui::Rect,
            ) -> Result<(), String> {
                assert_eq!(
                    self.content.scene().objects[0].transform.translation[0],
                    self.tick as f32
                );
                assert!(rect.is_positive());
                assert_eq!(painter.clip_rect(), rect);
                if self.development {
                    assert!(
                        rect.width() < self.drawable.width()
                            && rect.height() < self.drawable.height()
                    );
                } else {
                    assert_eq!(rect, self.drawable);
                }
                self.observed.push(self.tick);
                self.phases.push(("paint", self.tick));
                Ok(())
            }
        }
        for (buffered, development, [width, height]) in [
            (false, true, [800.0, 620.0]),
            (false, false, [800.0, 620.0]),
            (true, false, [1920.0, 1080.0]),
        ] {
            let options = HostOptions::default();
            let drawable = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let app = OverlayApp {
                content: Content::new(rot_scene::Scene::demo(), MeshMap::new()).unwrap(),
                tick: 0,
                observed: Vec::new(),
                buffered,
                drawable,
                development,
                phases: Vec::new(),
            };
            let mut host = Host {
                development,
                window_mode: None,
                window: Default::default(),
                game_ui_needs_focus: true,
                action_surface: None,
                action_surface_rect: None,
                action_content_rect: None,
                native_action_input: Default::default(),
                gamepads: Default::default(),
                gamepad_frame: None,
                last_gamepad_frame: None,
                action_control_owned: false,
                action_claim_frame: None,
                last_control_frame: None,
                last_action_frame: None,
                last_buffered_frame: None,
                last_buffered_input_frame: None,
                navigation: rot_render::NavigationOptions::default(),
                profiler: None,
                link: None,
                profiler_note: None,
                adapter: Some("Test Adapter".into()),
                runtime: Runtime::new(app, options.tick_duration).unwrap(),
                options,
                last_frame: Instant::now(),
                metrics: Some(Arc::new(Mutex::new(rot_render::Metrics::default()))),
                defer_scene_renderer: false,
                screen_color: Default::default(),
                render: None,
                error: None,
                ui_frames: 0,
                receipt: None,
                exit_error: Arc::new(Mutex::new(None)),
            };
            host.runtime.set_running(true);
            let context = egui::Context::default();
            run_ui(
                &context,
                egui::RawInput {
                    screen_rect: Some(drawable),
                    ..Default::default()
                },
                |ui| host.scene_ui_with_input_time(ui, Some(Duration::from_millis(100))),
            );
            assert!(host.runtime.tick() > 0);
            assert_eq!(
                host.runtime.app().observed.last(),
                Some(&host.runtime.tick())
            );
            assert!(host.error.is_none());
            let phases = &host.runtime.app().phases;
            if buffered {
                assert_eq!(
                    &phases[..5],
                    &[
                        ("begin", 0),
                        ("tick", 1),
                        ("interact", 1),
                        ("input", 1),
                        ("paint", 1)
                    ]
                );
                assert!(
                    phases.len() > 5,
                    "the requested discarded pass must actually run"
                );
                assert_eq!(
                    phases.iter().filter(|(name, _)| *name == "begin").count(),
                    1
                );
                assert_eq!(phases.iter().filter(|(name, _)| *name == "tick").count(), 1);
                assert_eq!(
                    phases.iter().filter(|(name, _)| *name == "input").count(),
                    1
                );
            } else {
                assert_eq!(
                    phases,
                    &[("input", 0), ("tick", 1), ("interact", 1), ("paint", 1)]
                );
            }
        }
    }

    struct KeyboardApp {
        content: Content,
        inputs: Vec<InputFrame>,
        actions: Option<rot_scene::input::ActionMap>,
        action_events: Vec<Vec<(rot_scene::input::InputKey, bool)>>,
        action_owned: bool,
        action_keys: Option<rot_scene::input::KeyEventAccumulator>,
        action_cancels: usize,
        text: String,
    }

    impl Application for KeyboardApp {
        fn content(&self) -> &Content {
            &self.content
        }
        fn tick(&mut self, _step: Step) -> Result<(), String> {
            Ok(())
        }
        fn reset(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn input(&mut self, input: &InputFrame) -> Result<(), String> {
            self.inputs.push(input.clone());
            Ok(())
        }
        fn keyboard_actions(&self) -> Option<&rot_scene::input::ActionMap> {
            self.actions.as_ref()
        }
        fn action_input(
            &mut self,
            owned: bool,
            events: &[(rot_scene::input::InputKey, bool)],
        ) -> Result<(), String> {
            self.action_owned = owned;
            self.action_events.push(events.to_vec());
            if let (None, Some(actions)) = (&self.action_keys, &self.actions) {
                self.action_keys = Some(
                    rot_scene::input::KeyEventAccumulator::new(actions.clone())
                        .map_err(|error| error.to_string())?,
                );
            }
            if let Some(keys) = &mut self.action_keys {
                for (key, pressed) in events {
                    keys.key_event(*key, *pressed);
                }
            }
            Ok(())
        }
        fn cancel_action_input(&mut self) {
            self.action_owned = false;
            self.action_cancels += 1;
            if let Some(keys) = &mut self.action_keys {
                keys.cancel();
            }
        }
        fn ui(&mut self, ui: &mut egui::Ui) -> Result<(), String> {
            if self.actions.is_some() {
                ui.text_edit_singleline(&mut self.text);
            }
            Ok(())
        }
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn raw_input(focused: bool, modifiers: egui::Modifiers) -> egui::RawInput {
        egui::RawInput {
            focused,
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                key(egui::Key::Space, modifiers),
                key(egui::Key::A, modifiers),
            ],
            ..Default::default()
        }
    }

    fn run_ui(ctx: &egui::Context, input: egui::RawInput, run: impl FnMut(&mut egui::Ui)) {
        let mut output = ctx.run_ui(input, run);
        // This is a routing test without a painter; explicitly discard generated font textures.
        output.textures_delta.clear();
    }

    // Unique boundary: the shared native host must acquire a real viewport
    // response, suppress activation/repeat keys and fold input once per frame.
    #[test]
    fn authored_controls_use_real_viewport_focus_and_do_not_replay_discarded_passes() {
        use rot_scene::input::{ActionDefinition, ActionKind, InputKey};
        let app = KeyboardApp {
            content: Content::new(rot_scene::Scene::demo(), MeshMap::new()).unwrap(),
            inputs: Vec::new(),
            actions: Some(std::collections::BTreeMap::from([
                (
                    "fire".into(),
                    ActionDefinition {
                        set: None,
                        interaction: None,
                        processors: Default::default(),
                        label: None,
                        kind: ActionKind::Button {
                            keys: vec![InputKey::Space],
                            mouse_buttons: vec![],
                            gamepad_buttons: vec![],
                        },
                    },
                ),
                (
                    "traverse".into(),
                    ActionDefinition {
                        set: None,
                        interaction: None,
                        processors: Default::default(),
                        label: None,
                        kind: ActionKind::Axis1d {
                            negative: vec![InputKey::ArrowLeft],
                            positive: vec![InputKey::ArrowRight],
                            mouse: None,
                            gamepad: None,
                            sensitivity: 1.0,
                        },
                    },
                ),
                (
                    "lift".into(),
                    ActionDefinition {
                        set: None,
                        interaction: None,
                        processors: Default::default(),
                        label: None,
                        kind: ActionKind::Axis1d {
                            negative: vec![InputKey::ArrowDown],
                            positive: vec![InputKey::ArrowUp],
                            mouse: None,
                            gamepad: None,
                            sensitivity: 1.0,
                        },
                    },
                ),
            ])),
            action_events: Vec::new(),
            action_owned: false,
            action_keys: None,
            action_cancels: 0,
            text: String::new(),
        };
        let options = HostOptions::default();
        let mut host = Host {
            development: true,
            window_mode: None,
            window: Default::default(),
            game_ui_needs_focus: true,
            action_surface: None,
            action_surface_rect: None,
            action_content_rect: None,
            native_action_input: Default::default(),
            gamepads: Default::default(),
            gamepad_frame: None,
            last_gamepad_frame: None,
            action_control_owned: false,
            action_claim_frame: None,
            last_control_frame: None,
            last_action_frame: None,
            last_buffered_frame: None,
            last_buffered_input_frame: None,
            navigation: rot_render::NavigationOptions::default(),
            profiler: None,
            link: None,
            profiler_note: None,
            adapter: Some("Test Adapter".into()),
            runtime: Runtime::new(app, options.tick_duration).unwrap(),
            options,
            last_frame: Instant::now(),
            metrics: Some(Arc::new(Mutex::new(rot_render::Metrics::default()))),
            defer_scene_renderer: false,
            screen_color: Default::default(),
            render: None,
            error: None,
            ui_frames: 0,
            receipt: None,
            exit_error: Arc::new(Mutex::new(None)),
        };
        host.runtime.set_running(true);
        let ctx = egui::Context::default();
        let mut time = 0.;
        let mut draw = |host: &mut Host<KeyboardApp>,
                        events: Vec<egui::Event>,
                        focused: bool,
                        discard: bool| {
            time += 0.1;
            let crossed_focus = focused
                && events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)));
            let events_before = events.clone();
            let cancels_before = host.runtime.app().action_cancels;
            let mut raw = egui::RawInput {
                focused,
                events,
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                ..Default::default()
            };
            eframe::App::raw_input_hook(host, &ctx, &mut raw);
            assert_eq!(
                raw.events, events_before,
                "raw focus observation preserves every event"
            );
            assert_eq!(raw.focused, focused);
            if crossed_focus {
                assert!(
                    host.runtime.app().action_cancels > cancels_before,
                    "raw hook must cancel the application's separate latch before egui/UI processing"
                );
                assert!(!host.action_control_owned && !host.runtime.app().action_owned);
            }
            let mut output = ctx.run_ui(raw, |ui| {
                host.scene_ui(ui);
                if discard && ctx.current_pass_index() == 0 {
                    ctx.request_discard("input pass replay guard");
                }
            });
            output.textures_delta.clear();
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == "Control runtime" => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            })
        };
        let mut control = None;
        for _ in 0..3 {
            control = draw(&mut host, vec![], true, false);
        }
        let position = control.expect("real production Control runtime button");
        let click = |position| {
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        draw(&mut host, click(position), true, false);
        assert!(
            host.action_control_owned,
            "actual button must claim control"
        );
        assert!(
            !host.runtime.app().action_owned,
            "activation frame admits no gameplay input"
        );
        // No idle frame intervenes. The first arrow arrives before the newly
        // focused widget could install egui's previous-frame focus filter.
        for (arrow, logical) in [
            (egui::Key::ArrowRight, InputKey::ArrowRight),
            (egui::Key::ArrowLeft, InputKey::ArrowLeft),
            (egui::Key::ArrowUp, InputKey::ArrowUp),
            (egui::Key::ArrowDown, InputKey::ArrowDown),
        ] {
            draw(
                &mut host,
                vec![key(arrow, egui::Modifiers::NONE)],
                true,
                false,
            );
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                host.action_surface,
                "owned arrow must retain the real viewport focus after the whole pass"
            );
            assert!(host.action_control_owned && host.runtime.app().action_owned);
            assert_eq!(
                host.runtime.app().action_events.last().unwrap(),
                &vec![(logical, true)]
            );
            let mut release = key(arrow, egui::Modifiers::NONE);
            if let egui::Event::Key { pressed, .. } = &mut release {
                *pressed = false;
            }
            draw(&mut host, vec![release], true, false);
            assert_eq!(ctx.memory(|memory| memory.focused()), host.action_surface);
            assert_eq!(
                host.runtime.app().action_events.last().unwrap(),
                &vec![(logical, false)]
            );
        }
        let before = host.runtime.app().action_events.len();
        let mut release = key(egui::Key::Space, egui::Modifiers::NONE);
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        draw(
            &mut host,
            vec![key(egui::Key::Space, egui::Modifiers::NONE), release],
            true,
            true,
        );
        assert!(
            host.runtime.is_running(),
            "mapped Space belongs to gameplay while controlled"
        );
        assert_eq!(
            host.runtime.app().action_events.len(),
            before + 1,
            "discarded pass cannot duplicate a tap"
        );
        assert_eq!(
            host.runtime.app().action_events.last().unwrap(),
            &vec![(InputKey::Space, true), (InputKey::Space, false)]
        );
        assert!(host.runtime.app().action_owned);
        let before_tab = host.runtime.app().action_events.len();
        draw(
            &mut host,
            vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
            true,
            false,
        );
        assert!(
            !host.action_control_owned && !host.runtime.app().action_owned,
            "Tab cancels gameplay ownership before admitting another key"
        );
        let mut tab_up = key(egui::Key::Tab, egui::Modifiers::NONE);
        if let egui::Event::Key { pressed, .. } = &mut tab_up {
            *pressed = false;
        }
        let control = draw(&mut host, vec![tab_up], true, false).unwrap();
        assert_eq!(host.runtime.app().action_events.len(), before_tab);
        assert!(ctx.memory(|memory| memory.focused()).is_some());
        assert_ne!(
            ctx.memory(|memory| memory.focused()),
            host.action_surface,
            "Tab traverses to a real host control"
        );
        // Exercise activation's discarded-pass replay independently as well.
        draw(&mut host, click(control), true, true);
        assert!(host.action_control_owned);
        draw(
            &mut host,
            vec![key(egui::Key::Tab, egui::Modifiers::SHIFT)],
            true,
            false,
        );
        assert!(!host.action_control_owned && !host.runtime.app().action_owned);
        let mut tab_up = key(egui::Key::Tab, egui::Modifiers::SHIFT);
        if let egui::Event::Key { pressed, .. } = &mut tab_up {
            *pressed = false;
        }
        draw(&mut host, vec![tab_up], true, false);
        assert!(ctx.memory(|memory| memory.focused()).is_some());
        assert_ne!(
            ctx.memory(|memory| memory.focused()),
            host.action_surface,
            "Shift+Tab leaves the viewport through native previous-widget traversal"
        );
        for reserved in [egui::Key::Tab, egui::Key::Escape] {
            let control = draw(&mut host, vec![], true, false).unwrap();
            let before = host.runtime.app().action_events.len();
            let mut activation = click(control);
            activation.push(key(reserved, egui::Modifiers::NONE));
            draw(&mut host, activation, true, false);
            assert!(
                !host.action_control_owned && !host.runtime.app().action_owned,
                "reserved control key wins over same-frame activation"
            );
            assert!(host.action_claim_frame.is_none());
            if reserved == egui::Key::Escape {
                assert_ne!(ctx.memory(|memory| memory.focused()), host.action_surface);
            }
            let mut release = key(reserved, egui::Modifiers::NONE);
            if let egui::Event::Key { pressed, .. } = &mut release {
                *pressed = false;
            }
            draw(&mut host, vec![release], true, false);
            assert_eq!(host.runtime.app().action_events.len(), before);
        }
        let control = draw(&mut host, vec![], true, false).unwrap();
        draw(&mut host, click(control), true, true);
        assert!(host.action_control_owned);
        draw(
            &mut host,
            vec![key(egui::Key::Space, egui::Modifiers::NONE)],
            true,
            false,
        );
        let held = host
            .runtime
            .app_mut()
            .action_keys
            .as_mut()
            .unwrap()
            .take_snapshot();
        assert_eq!(
            held.get("fire"),
            Some(&rot_scene::input::ActionValue::Button(
                rot_scene::input::ButtonState {
                    held: true,
                    pressed: true,
                    released: false
                }
            ))
        );
        draw(
            &mut host,
            vec![
                egui::Event::WindowFocused(false),
                egui::Event::WindowFocused(true),
            ],
            true,
            false,
        );
        let neutral = host
            .runtime
            .app_mut()
            .action_keys
            .as_mut()
            .unwrap()
            .take_snapshot();
        assert_eq!(
            neutral.get("fire"),
            Some(&rot_scene::input::ActionValue::Button(Default::default()))
        );
        assert!(!host.action_control_owned && !host.runtime.app().action_owned);
        draw(&mut host, vec![], true, false);
        assert!(
            !host.action_control_owned,
            "focus regain needs a fresh explicit control claim"
        );
        let control = draw(&mut host, vec![], true, false).unwrap();
        draw(&mut host, click(control), true, true);
        assert!(host.action_control_owned);
        draw(&mut host, vec![], false, false);
        assert!(!host.action_control_owned);
        assert!(
            !host.runtime.app().action_owned,
            "real window blur cancels control"
        );
        let control = draw(&mut host, vec![], true, false).unwrap();
        draw(&mut host, click(control), true, false);
        assert!(host.action_control_owned);
        draw(
            &mut host,
            vec![key(egui::Key::Space, egui::Modifiers::NONE)],
            true,
            false,
        );
        draw(
            &mut host,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            true,
            false,
        );
        let control = draw(&mut host, vec![], true, false).unwrap();
        draw(&mut host, click(control), true, false);
        assert!(host.action_control_owned);
        let mut repeat = key(egui::Key::Space, egui::Modifiers::NONE);
        if let egui::Event::Key { repeat: flag, .. } = &mut repeat {
            *flag = true;
        }
        draw(&mut host, vec![repeat], true, false);
        assert!(
            host.runtime.app().action_events.last().unwrap().is_empty(),
            "OS repeat cannot revive a held key after cancellation"
        );
        let before_outside = host.runtime.app().action_events.len();
        let mut outside = click(egui::pos2(1190., 790.));
        outside.push(key(egui::Key::A, egui::Modifiers::NONE));
        draw(&mut host, outside, true, false);
        assert_eq!(
            host.runtime.app().action_events.len(),
            before_outside,
            "outside interaction cancels before admitting a same-frame key"
        );
        assert!(!host.action_control_owned);
        assert!(host.runtime.is_running(), "Escape releases without pausing");
        let mut released_space = key(egui::Key::Space, egui::Modifiers::NONE);
        if let egui::Event::Key { pressed, .. } = &mut released_space {
            *pressed = false;
        }
        draw(&mut host, vec![released_space], true, false);
        draw(
            &mut host,
            vec![key(egui::Key::Space, egui::Modifiers::NONE)],
            true,
            false,
        );
        assert!(
            !host.runtime.is_running(),
            "unowned Space retains the lifecycle shortcut"
        );

        // Reuse the same real routing fixture as a fresh packaged no-HUD
        // viewport. There is no toolbar for acquiring or restoring control.
        host.development = false;
        host.navigation.show_controls = false;
        host.release_action_control(&ctx);
        host.game_ui_needs_focus = true;
        host.runtime.set_running(true);
        let before = host.runtime.app().action_events.len();
        let initial = draw(&mut host, vec![], true, true);
        assert!(initial.is_none() && host.action_control_owned);
        assert_eq!(host.runtime.app().action_events.len(), before);
        draw(
            &mut host,
            vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)],
            true,
            false,
        );
        assert_eq!(
            host.runtime.app().action_events.last().unwrap(),
            &[(InputKey::ArrowRight, true)]
        );
        draw(
            &mut host,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            true,
            false,
        );
        assert!(!host.action_control_owned && !host.runtime.app().action_owned);
        draw(
            &mut host,
            vec![key(egui::Key::Space, egui::Modifiers::NONE)],
            true,
            false,
        );
        assert!(host.runtime.is_running());
        let position = host.action_surface_rect.unwrap().center();
        draw(&mut host, click(position), true, false);
        assert!(host.action_control_owned);
        draw(&mut host, vec![], false, false);
        assert!(!host.action_control_owned);
        draw(&mut host, vec![], true, false);
        assert!(!host.action_control_owned);
        draw(&mut host, click(position), true, false);
        assert!(host.action_control_owned);
    }

    #[test]
    fn real_egui_focus_routes_shortcuts_text_and_held_state() {
        let app = KeyboardApp {
            content: Content::new(rot_scene::Scene::demo(), MeshMap::new()).unwrap(),
            inputs: Vec::new(),
            actions: None,
            action_events: Vec::new(),
            action_owned: false,
            action_keys: None,
            action_cancels: 0,
            text: String::new(),
        };
        let options = HostOptions::default();
        let mut host = Host {
            development: true,
            window_mode: None,
            window: Default::default(),
            game_ui_needs_focus: true,
            action_surface: None,
            action_surface_rect: None,
            action_content_rect: None,
            native_action_input: Default::default(),
            gamepads: Default::default(),
            gamepad_frame: None,
            last_gamepad_frame: None,
            action_control_owned: false,
            action_claim_frame: None,
            last_control_frame: None,
            last_action_frame: None,
            last_buffered_frame: None,
            last_buffered_input_frame: None,
            navigation: rot_render::NavigationOptions::default(),
            profiler: None,
            link: None,
            profiler_note: None,
            adapter: Some("Test Adapter".into()),
            runtime: Runtime::new(app, options.tick_duration).unwrap(),
            options,
            last_frame: Instant::now(),
            metrics: Some(Arc::new(Mutex::new(rot_render::Metrics::default()))),
            defer_scene_renderer: false,
            screen_color: Default::default(),
            render: None,
            error: None,
            ui_frames: 0,
            receipt: None,
            exit_error: Arc::new(Mutex::new(None)),
        };
        let ctx = egui::Context::default();

        run_ui(&ctx, raw_input(true, egui::Modifiers::NONE), |ui| {
            assert!(!ui.ctx().egui_wants_keyboard_input());
            host.route_keyboard(ui.ctx());
        });
        assert!(
            host.runtime.is_running(),
            "Space starts an unfocused-widget runtime"
        );
        let input = host.runtime.app().inputs.last().unwrap();
        assert_eq!(input.pressed, [egui::Key::A]);
        assert_eq!(input.held, [egui::Key::A]);
        assert_eq!(input.modifiers, egui::Modifiers::NONE);

        // No widget owns focus: this specifically exercises the native-focus guard.
        run_ui(&ctx, raw_input(false, egui::Modifiers::NONE), |ui| {
            assert!(!ui.ctx().egui_wants_keyboard_input());
            host.route_keyboard(ui.ctx());
        });
        assert!(
            host.runtime.is_running(),
            "unfocused window must not toggle Run"
        );
        let input = host.runtime.app().inputs.last().unwrap();
        assert!(input.pressed.is_empty());
        assert!(
            input.held.is_empty(),
            "focus loss releases held application keys"
        );

        host.runtime.set_running(false);
        let ctx = egui::Context::default();
        run_ui(&ctx, raw_input(true, egui::Modifiers::CTRL), |ui| {
            host.route_keyboard(ui.ctx());
        });
        assert!(
            !host.runtime.is_running(),
            "Ctrl+Space is not the host shortcut"
        );
        let input = host.runtime.app().inputs.last().unwrap();
        assert_eq!(input.pressed, [egui::Key::A]);
        assert_eq!(input.held, [egui::Key::A]);
        assert_eq!(input.modifiers, egui::Modifiers::CTRL);

        let ctx = egui::Context::default();
        let mut text = String::new();
        run_ui(
            &ctx,
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).id_salt("settings"))
                    .request_focus();
                assert!(ui.ctx().egui_wants_keyboard_input());
                host.route_keyboard(ui.ctx());
            },
        );
        let mut raw = raw_input(true, egui::Modifiers::NONE);
        raw.events.push(egui::Event::Text("a".into()));
        run_ui(&ctx, raw, |ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut text).id_salt("settings"));
            assert!(field.has_focus());
            assert!(ui.ctx().text_edit_focused());
            host.route_keyboard(ui.ctx());
        });
        assert_eq!(text, "a", "the actual text widget receives text input");
        assert!(
            !host.runtime.is_running(),
            "text editing must not toggle Run"
        );
        let input = host.runtime.app().inputs.last().unwrap();
        assert!(input.pressed.is_empty());
        assert!(
            input.held.is_empty(),
            "text-widget focus releases application keys"
        );

        // Transient renderer Pending must not resize the application's actual
        // viewport or push ordinary lifecycle controls outside a narrow window.
        let layout_ctx = egui::Context::default();
        let mut time = 0.0;
        let mut layout = |host: &mut Host<KeyboardApp>| {
            time += 0.1;
            let mut output = layout_ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 540.),
                    )),
                    ..Default::default()
                },
                |root| host.scene_ui(root),
            );
            output.textures_delta.clear();
            for action in ["Run", "Step", "Reset"] {
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::epaint::Shape::Text(text) if text.galley.job.text == action
                    && shape.clip_rect.contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size())))),
                    "lifecycle control must remain visible at800: {action}");
            }
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Callback(callback) => {
                        Some(callback.rect.intersect(shape.clip_rect))
                    }
                    _ => None,
                })
                .expect("production scene layout must emit its real viewport callback")
        };
        for _ in 0..3 {
            layout(&mut host);
        }
        let ordinary = layout(&mut host);
        for status in [
            rot_render::DisplayStatus::Pending,
            rot_render::DisplayStatus::PendingUnavailable,
        ] {
            {
                let mut metrics = host.metrics.as_ref().unwrap().lock().unwrap();
                metrics.frames = 1;
                metrics.display_status = status;
            }
            for _ in 0..3 {
                assert_eq!(
                    layout(&mut host),
                    ordinary,
                    "resource waiting warning must share the ordinary header footprint"
                );
            }
            host.metrics
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .display_status = rot_render::DisplayStatus::LegacySdr;
            for _ in 0..3 {
                assert_eq!(
                    layout(&mut host),
                    ordinary,
                    "clearing a waiting warning must preserve the same viewport bounds"
                );
            }
        }
    }

    /// P5B-129: while a Game UI Input Field has the keyboard, the legacy
    /// keyboard path hands gameplay no pressed or held key, in the pass that
    /// marks the field and in the next one, where the guard runs before the
    /// Game UI. With no field the same keys reach the game.
    #[test]
    fn a_focused_input_field_keeps_typed_and_held_keys_from_legacy_gameplay() {
        use rot_scene::game_ui::UiSession;
        use rot_scene::game_ui::{
            ButtonEntry, UiButton, UiDrawPlan, UiFrame, UiInputField, UiLayer, UiRect, UiRow,
        };
        let app = KeyboardApp {
            content: Content::new(rot_scene::Scene::demo(), MeshMap::new()).unwrap(),
            inputs: Vec::new(),
            actions: None,
            action_events: Vec::new(),
            action_owned: false,
            action_keys: None,
            action_cancels: 0,
            text: String::new(),
        };
        let options = HostOptions::default();
        let mut host = Host {
            development: false,
            window_mode: None,
            window: Default::default(),
            game_ui_needs_focus: true,
            action_surface: None,
            action_surface_rect: None,
            action_content_rect: None,
            native_action_input: Default::default(),
            gamepads: Default::default(),
            gamepad_frame: None,
            last_gamepad_frame: None,
            action_control_owned: false,
            action_claim_frame: None,
            last_control_frame: None,
            last_action_frame: None,
            last_buffered_frame: None,
            last_buffered_input_frame: None,
            navigation: rot_render::NavigationOptions::default(),
            profiler: None,
            link: None,
            profiler_note: None,
            adapter: Some("Test Adapter".into()),
            runtime: Runtime::new(app, options.tick_duration).unwrap(),
            options,
            last_frame: Instant::now(),
            metrics: Some(Arc::new(Mutex::new(rot_render::Metrics::default()))),
            defer_scene_renderer: false,
            screen_color: Default::default(),
            render: None,
            error: None,
            ui_frames: 0,
            receipt: None,
            exit_error: Arc::new(Mutex::new(None)),
        };
        // One name box across the middle of a 200 by 200 screen.
        let field = |input: Option<UiInputField>| UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "entry".into(),
                    order: 0,
                    reference_height: 200.0,
                    rows: vec![UiRow {
                        owner_index: 0,
                        rect_id: String::new(),
                        layout_controlled: false,
                        scroll: None,
                        clip: None,
                        parent: None,
                        rect: Some(UiRect {
                            offset_min: [-80.0, -15.0],
                            offset_max: [80.0, 15.0],
                            ..UiRect::default()
                        }),
                        elements: Vec::new(),
                        button: Some(ButtonEntry {
                            id: "name-control".into(),
                            owner: "name".into(),
                            style: UiButton::default(),
                            slider: None,
                            input,
                            toggle: None,
                            dropdown: None,
                        }),
                        mirrored: false,
                    }],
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
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(200.0));
        // A held Shift and a letter, as a player types a capital.
        let typing = || egui::RawInput {
            focused: true,
            screen_rect: Some(screen),
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
                key(egui::Key::A, egui::Modifiers::SHIFT),
                egui::Event::Text("A".into()),
            ],
            ..Default::default()
        };
        let pass = |host: &mut Host<KeyboardApp>,
                    ctx: &egui::Context,
                    nav: &mut crate::GameUiNavigation,
                    frame: &UiFrame,
                    guard_first: bool| {
            run_ui(ctx, typing(), |ui| {
                if guard_first {
                    host.route_keyboard(ui.ctx());
                }
                nav.interact(
                    ui,
                    screen,
                    Some(frame),
                    &UiSession::default(),
                    None,
                    true,
                    true,
                    false,
                );
                if !guard_first {
                    host.route_keyboard(ui.ctx());
                }
            });
            host.runtime.app().inputs.last().unwrap().clone()
        };

        // Without a field the letter reaches the game.
        let ctx = egui::Context::default();
        let mut nav = crate::GameUiNavigation::default();
        let plain = field(None);
        let input = pass(&mut host, &ctx, &mut nav, &plain, true);
        assert_eq!(input.held, [egui::Key::A], "no field: the game sees A");

        // The field takes focus as the first control and holds the keyboard.
        let ctx = egui::Context::default();
        let mut nav = crate::GameUiNavigation::default();
        let entry = field(Some(UiInputField::default()));
        let input = pass(&mut host, &ctx, &mut nav, &entry, false);
        assert!(
            crate::game_ui_navigation::text_captured(&ctx),
            "the field has the keyboard"
        );
        assert!(
            input.pressed.is_empty() && input.held.is_empty(),
            "typing in the field reached gameplay: {input:?}"
        );
        // The next pass reads the guard before the Game UI runs.
        let input = pass(&mut host, &ctx, &mut nav, &entry, true);
        assert!(
            input.pressed.is_empty() && input.held.is_empty(),
            "a key held in the field reached gameplay: {input:?}"
        );
    }
}
