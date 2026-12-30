//! Native ownership only. Worker leases own the map and per-tick latch.
use super::*;
use crate::behavior_worker::{InputLease, InputMeta, InputOrigin};
use crate::strings::Text;
use rot_scene::input::{
    ActionKind, ActionValue, CursorSettings, GamepadFrame, InputSettings, NativeInputFrame,
};

fn focus_lost(focused: bool, events: &[egui::Event]) -> bool {
    !focused
        || events
            .iter()
            .any(|event| matches!(event, egui::Event::WindowFocused(false)))
}

#[derive(Default)]
pub(super) struct InputControl {
    lease: Option<InputLease>,
    native: rot_app::NativeActionInput,
    intent: Option<InputMeta>,
    surface: Option<(egui::Id, egui::Rect)>,
    activation_frame: Option<u64>,
    last_button_frame: Option<u64>,
    last_frame: Option<u64>,
    last_escape_frame: Option<u64>,
    raw_escape: bool,
    pending_motion: Option<NativeInputFrame>,
    gamepad: Option<GamepadFrame>,
    pub(super) gamepad_connected: bool,
    pub(super) pad_slots: [bool; rot_scene::input::MAX_GAMEPADS],
    settings: InputSettings,
    release_pointer_gesture: bool,
    help_open: bool,
    help_focus: bool,
    help_activation_frame: Option<u64>,
    help_return_focus: Option<egui::Id>,
    help_close: Option<egui::Id>,
    /// The Game view is in a window of its own: the main window's focus and
    /// raw input say nothing about the game's input.
    elsewhere: bool,
}
impl RuntimeUi {
    pub(crate) fn input_owned(&self) -> bool {
        self.input_control.lease.is_some() || self.input_control.intent.is_some()
    }
    pub(crate) fn game_keyboard_focus(&self) -> Option<egui::Id> {
        self.input_control
            .lease
            .and(self.input_control.surface.map(|(id, _)| id))
    }

    fn game_handles_escape(&self) -> bool {
        self.frame.as_ref().is_some_and(|frame| {
            frame.ui_session.menu_enabled || frame.capture_active && self.game_has_buttons()
        }) && self.ready
            && self.visible
            && !self.stale
    }

    fn game_has_buttons(&self) -> bool {
        self.frame
            .as_ref()
            .and_then(|frame| frame.draw_frame.as_ref())
            .and_then(rot_scene::SceneDrawFrame::ui)
            .is_some_and(rot_scene::game_ui::UiFrame::has_buttons)
    }

    /// `fitted` is the frame's Canvas with fitted Texts sized, when it has
    /// any; input then hits the rectangles as drawn.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn game_ui_input(
        &mut self,
        frame: &crate::behavior_worker::Frame,
        fitted: Option<&rot_scene::game_ui::UiFrame>,
        navigation: &mut rot_app::GameUiNavigation,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        keyboard: bool,
        pointer: bool,
    ) -> rot_app::GameUiInput {
        if self.stale
            || !self.ready
            || self.simulating()
            || self.debug_snapshot().is_some()
            || self.current_run() != Some(frame.key)
        {
            navigation.cancel_input();
            return rot_app::GameUiInput::default();
        }
        let Some(worker) = &self.worker else {
            return rot_app::GameUiInput::default();
        };
        let input = navigation.interact(
            ui,
            rect,
            fitted.or_else(|| {
                frame
                    .draw_frame
                    .as_ref()
                    .and_then(rot_scene::SceneDrawFrame::ui)
            }),
            &frame.ui_session,
            self.input_control.gamepad.as_mut(),
            keyboard,
            pointer,
            frame.capture_active,
        );
        for input in &input.events {
            if let Err(error) = worker.try_request(crate::behavior_worker::Command::GameUi {
                key: frame.key,
                scene_id: frame.scene.id.clone(),
                visit: frame.visit_number(),
                input: input.clone(),
            }) {
                self.status = error.to_string();
                break;
            }
        }
        input
    }

    /// The pointer on the Canvases in the world, after
    /// [`Self::game_ui_input`] had its turn.
    pub(crate) fn world_ui_input(
        &mut self,
        ctx: &egui::Context,
        frame: &crate::behavior_worker::Frame,
        canvases: &mut rot_app::GameUiWorld,
        views: &[rot_render::GameUiView],
        screen_ui: Option<&rot_app::GameUiNavigation>,
        free: bool,
    ) -> rot_app::GameUiInput {
        let shown = frame.draw_frame.as_ref().and_then(|draw| draw.ui_world());
        let (Some(shown), Some(worker)) = (shown, &self.worker) else {
            return rot_app::GameUiInput::default();
        };
        if self.stale
            || !self.ready
            || self.simulating()
            || self.debug_snapshot().is_some()
            || self.current_run() != Some(frame.key)
        {
            canvases.cancel_input();
            return rot_app::GameUiInput::default();
        }
        let pointer = if !free || frame.capture_active {
            rot_app::WorldPointer::None
        } else if self.input_control.native.locked() {
            rot_app::WorldPointer::Locked(&mut self.input_control.native)
        } else {
            rot_app::WorldPointer::Free
        };
        let input = canvases.interact(ctx, shown, views, screen_ui, &frame.ui_session, pointer);
        for input in &input.events {
            if let Err(error) = worker.try_request(crate::behavior_worker::Command::GameUi {
                key: frame.key,
                scene_id: frame.scene.id.clone(),
                visit: frame.visit_number(),
                input: input.clone(),
            }) {
                self.status = error.to_string();
                break;
            }
        }
        input
    }

    pub(crate) fn input_raw_focus(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.input_control.native.isolate_grabbed_pointer(raw);
        self.input_control.raw_escape = (self.input_owned()
            || self.input_control.native.cursor_settings() != CursorSettings::default())
            && !self.game_handles_escape()
            && rot_app::escape_pressed(&raw.events);
        if self.input_control.raw_escape {
            self.release_input(ctx);
        }
        if !self.input_control.elsewhere && focus_lost(raw.focused, &raw.events) {
            self.cancel_native_hud_activation();
            self.release_input(ctx);
            self.cancel_control_focus();
        }
    }

    pub(crate) fn attach_input_window(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        self.input_control.native.attach_window(frame, ctx);
    }

    /// The Game view is drawn in `ctx`'s current window this frame, which
    /// is not the main one when `elsewhere`. The cursor grab follows it.
    pub(crate) fn set_input_window(&mut self, ctx: &egui::Context, elsewhere: bool) {
        self.input_control.elsewhere = elsewhere;
        self.input_control.native.set_cursor_viewport(ctx);
        if elsewhere {
            self.input_control.native.sync_cursor_policy(ctx);
        }
    }

    pub(crate) fn observe_gamepad(&mut self, frame: GamepadFrame) {
        self.input_control.gamepad_connected = frame.connected;
        self.input_control.pad_slots = frame.slot_connections();
        if let Some(worker) = &self.worker {
            worker.observe_gamepad(frame.connected);
            worker.observe_pad_slots(self.input_control.pad_slots);
        }
        self.input_control.gamepad = frame.has_changes().then_some(frame);
    }

    /// Report the pointer in a fixed Game resolution's pixels: its pixels
    /// per point on each axis, or `None` for the view's own pixels.
    pub(crate) fn set_game_pixel_scale(&mut self, scale: Option<egui::Vec2>) {
        self.input_control.native.set_game_scale(scale);
    }

    /// Tell Play what the previewed phone keeps clear, for `host.screen`.
    pub(crate) fn observe_safe_area(&mut self, area: rot_scene::game_ui::safe_area::SafeArea) {
        if let Some(worker) = &self.worker {
            worker.observe_safe_area(area);
        }
    }

    /// Tell Play the Game view's pixel size for Lua's screen conversions.
    pub(crate) fn observe_game_screen(&mut self, size: Option<[u32; 2]>) {
        if let Some(worker) = &self.worker {
            worker.observe_game_screen(size);
        }
    }

    pub(crate) fn set_input_settings(&mut self, settings: InputSettings) {
        self.input_control.settings = settings;
        self.input_control
            .native
            .set_touch_as_mouse(settings.touch_as_mouse);
        if let Some(worker) = &self.worker {
            worker.set_input_settings(settings);
        }
    }

    pub(crate) fn input_settings(&self) -> InputSettings {
        self.input_control.settings
    }

    pub(crate) fn input_cursor_locked(&self) -> bool {
        self.input_control.native.locked()
    }

    /// Escape releases the OS grab and restores visibility before editor
    /// shortcuts, modals, HUD actions or a same-frame control claim can run.
    pub(crate) fn input_escape(&mut self, ctx: &egui::Context) {
        let cursor_active =
            self.input_control.native.cursor_settings() != CursorSettings::default();
        if (std::mem::take(&mut self.input_control.raw_escape)
            || self.input_owned()
            || cursor_active)
            && !self.game_handles_escape()
            && ctx.input(|input| rot_app::escape_pressed(&input.events))
        {
            self.release_input(ctx);
            self.input_control.last_escape_frame = Some(ctx.cumulative_frame_nr());
            ctx.input_mut(|input| {
                input
                    .events
                    .retain(|event| !rot_app::escape_pressed(std::slice::from_ref(event)));
            });
        }
    }

    pub(crate) fn release_input(&mut self, ctx: &egui::Context) {
        self.revoke_input_control();
        if let Some((id, _)) = self.input_control.surface {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
    }
    fn revoke_input_control(&mut self) {
        self.input_control.native.clear();
        self.input_control.pending_motion = None;
        if self.input_control.lease.take().is_some() || self.input_control.intent.take().is_some() {
            self.input_control.intent = None;
            if let Some(worker) = &self.worker {
                let _ = worker.revoke_input(worker.current_key());
            }
        }
    }
    // Called before editor shortcuts. Cancellation precedes publication; the
    // independent VM may finish a previously admitted immutable tick.
    pub(crate) fn input_begin(&mut self, ctx: &egui::Context, blocked: bool) {
        self.input_escape(ctx);
        if !self.input_owned() {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        let outside_pointer = !self.input_control.native.locked()
            && ctx.input(|input| {
                (input.pointer.any_pressed() || input.pointer.any_click())
                    && !self.input_control.native.preserves_release(&input.events)
                    && input.pointer.interact_pos().is_none_or(|position| {
                        self.input_control
                            .surface
                            .is_none_or(|(_, rect)| !rect.contains(position))
                    })
            });
        let cancel = blocked
            || !self.ready
            || !self.visible
            || self.stale
            || self.shutdown
            || ctx.input(|input| focus_lost(input.focused, &input.events))
            || self.debug_snapshot().is_some()
            || !self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.capture_active)
                && ctx.input(|input| {
                    rot_app::conflicting_modifiers(
                        self.frame.as_ref().map(|f| f.action_map()),
                        input,
                    )
                })
            || egui::Popup::is_any_open(ctx)
            || (self.input_control.activation_frame != Some(frame) && outside_pointer);
        if cancel {
            if outside_pointer {
                self.input_control.release_pointer_gesture = true;
            }
            self.release_input(ctx);
        } else if !self.game_has_buttons() && ctx.input(|input| input.key_pressed(egui::Key::Tab)) {
            // Keep the real widget as the traversal origin. Surrendering its
            // focus here would restart Tab navigation at the first control.
            self.revoke_input_control();
        }
    }
    /// Clicking the running Game view gives it the keyboard; Escape gives it
    /// back. `clicked` is the view's click this frame.
    pub(crate) fn input_control_click(
        &mut self,
        ctx: &egui::Context,
        blocked: bool,
        has_actions: bool,
        clicked: bool,
    ) {
        let ui = ctx;
        // Keep the release gesture through pointer-up, including when the
        // press and release arrive in separate UI frames. It cannot reacquire.
        if self.input_control.release_pointer_gesture
            && ui.input(|input| {
                !input.pointer.any_down()
                    && !input.pointer.any_released()
                    && !input.pointer.any_click()
            })
        {
            self.input_control.release_pointer_gesture = false;
        }
        let release_gesture = self.input_control.release_pointer_gesture;
        let enabled = has_actions
            && !blocked
            && self.ready
            && self.visible
            && self.playing
            && !self.simulating()
            && !self.shutdown
            && self.pending.is_none()
            && self.awaiting.is_none()
            && self.debug_snapshot().is_none()
            && self.input_control.surface.is_some();
        let owned = self.input_owned();
        if clicked
            && (enabled || owned)
            && !ctx.input(|input| focus_lost(input.focused, &input.events))
            && self.input_control.last_button_frame != Some(ui.cumulative_frame_nr())
            && self.input_control.last_escape_frame != Some(ui.cumulative_frame_nr())
            && !ctx.input(|input| rot_app::escape_pressed(&input.events))
        {
            self.input_control.last_button_frame = Some(ui.cumulative_frame_nr());
            if owned || release_gesture {
                return;
            }
            let Some(worker) = &self.worker else {
                return;
            };
            match worker.current_input_meta(worker.current_key()) {
                Ok(meta) => {
                    // This exact epoch also guards an explicit post-debugger
                    // Play→claim intent. A newer stop invalidates that intent.
                    self.input_control.intent = Some(meta);
                    self.input_control.activation_frame = Some(ui.cumulative_frame_nr());
                    if !meta.enabled {
                        if let Err(error) = self.queue_control(Operation::Play) {
                            self.release_input(ui);
                            self.status = error;
                        }
                    }
                }
                Err(error) => self.status = format!("Controls unavailable: {error:?}. Try again."),
            }
        }
    }

    pub(super) fn open_input_help(&mut self, ctx: &egui::Context) {
        self.release_input(ctx);
        self.input_control.help_open = true;
        self.input_control.help_focus = true;
        self.input_control.help_return_focus = None;
        self.input_control.help_close = None;
        self.input_control.help_activation_frame = Some(ctx.cumulative_frame_nr());
    }

    pub(crate) fn input_help_menu_response(&mut self, response: &egui::Response) {
        if self.input_control.help_activation_frame == Some(response.ctx.cumulative_frame_nr()) {
            self.input_control.help_return_focus = Some(response.id);
        }
    }

    fn input_help_snapshot_current(&self, source: RuntimeSource<'_>, generation: u64) -> bool {
        let (Some(frame), Some(captured)) = (&self.frame, &self.captured) else {
            return false;
        };
        let revision = source.revision();
        self.ready
            && !self.stale
            && !self.shutdown
            && self.current_run() == Some(frame.key)
            && frame.key.generation == generation
            && (frame.key.authored_revision == revision || self.synced_revision == Some(revision))
            && (frame.scene_visit.is_some()
                || (captured.actions == *source.actions() && source.bindings_match(captured)))
    }

    pub(super) fn input_help_window(
        &mut self,
        ctx: &egui::Context,
        source: RuntimeSource<'_>,
        generation: u64,
    ) {
        if !self.input_control.help_open {
            return;
        }
        let current = self.input_help_snapshot_current(source, generation);
        let captured = current.then(|| self.captured.clone().expect("snapshot requires map"));
        let actions = captured
            .as_ref()
            .map_or_else(|| source.actions(), |view| &view.actions);
        let popup_at_start = egui::Popup::is_any_open(ctx);
        let activation =
            self.input_control.help_activation_frame == Some(ctx.cumulative_frame_nr());
        let pointer_gesture = ctx.input(|input| {
            input.pointer.any_pressed() || input.pointer.any_released() || input.pointer.any_click()
        });
        let navigation = if !activation
            && !popup_at_start
            && !pointer_gesture
            && ctx.input(|input| {
                input.focused
                    && !input.modifiers.any()
                    && !input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(false)))
            })
            && self.input_control.help_close.is_some_and(|id| {
                ctx.memory(|memory| memory.focused()) == Some(id)
                    && ctx.read_response(id).is_some_and(|response| {
                        response.enabled()
                            && response.has_focus()
                            && response.interact_rect.contains_rect(response.rect)
                    })
            }) {
            ctx.input_mut(|input| {
                [
                    egui::Key::PageUp,
                    egui::Key::PageDown,
                    egui::Key::Home,
                    egui::Key::End,
                ]
                .into_iter()
                .find(|key| input.consume_key(egui::Modifiers::NONE, *key))
            })
        } else {
            None
        };
        let mut opened = true;
        let mut close = false;
        let mut focus = self.input_control.help_focus;
        egui::Window::new(Text::RuntimeInputHelp.plain())
            .id(egui::Id::unique("runtime_input_help"))
            .open(&mut opened).collapsible(false).default_width(520.0)
            .min_width(180.0).max_width((ctx.content_rect().width() - 32.0).clamp(180.0, 520.0))
            .max_height((ctx.content_rect().height() - 48.0).max(200.0))
            .show(ctx, |ui| {
                let hint = egui::WidgetText::from("Page Up/Down scroll · Home/End jump.")
                    .into_galley(ui, Some(egui::TextWrapMode::Wrap), ui.available_width(), egui::TextStyle::Body);
                let padding = egui::Margin::from(ui.spacing().button_padding).sum();
                let close_text = egui::WidgetText::from("Close input help")
                    .into_galley(ui, Some(egui::TextWrapMode::Wrap),
                        (ui.available_width() - padding.x).max(0.0), egui::TextStyle::Body);
                let close_height = (close_text.size().y + padding.y).max(ui.spacing().interact_size.y);
                // Reserve the measured footer in this retained Window before
                // sizing the body. Screen budget alone can clip its Close row.
                let footer_height = hint.size().y + close_height + 2.0 * ui.spacing().item_spacing.y;
                let body_height = (ui.available_height() - footer_height).max(0.0)
                    .min((ctx.content_rect().height() - 160.0).clamp(100.0, 720.0));
                egui::ScrollArea::vertical().id_salt("runtime_input_help_scroll")
                    .animated(false)
                    .min_scrolled_height(0.0)
                    .max_height(body_height)
                    .show(ui, |ui| {
                        match navigation {
                            Some(egui::Key::PageUp) => ui.scroll_with_delta(egui::vec2(0.0, ui.clip_rect().height() * 0.8)),
                            Some(egui::Key::PageDown) => ui.scroll_with_delta(egui::vec2(0.0, -ui.clip_rect().height() * 0.8)),
                            Some(egui::Key::Home) => ui.scroll_to_cursor(Some(egui::Align::TOP)),
                            _ => {}
                        }
                        ui.heading(Text::SceneControls.plain());
                        if actions.is_empty() {
                            ui.label(Text::RuntimeInputNoActionsDefinedAdd.plain());
                        }
                        ui.label(Text::RuntimeInputSharedKeysDriveEvery.plain());
                        for (id, definition) in actions {
                            ui.separator();
                            ui.strong(format!("{} · {id}", definition.label.as_deref().unwrap_or(id)));
                            ui.weak(action_hint(&definition.kind));
                        }
                        ui.separator();
                        ui.heading(Text::PreviewState.plain());
                        if !current {
                            ui.label(if self.stale {
                                Text::GameControlsPreviousPlay.plain()
                            } else {
                                Text::GameControlsNoPlay.plain()
                            });
                            if let Some(frame) = &self.frame {
                                ui.label(format!("Retained preview tick {}", frame.tick));
                            }
                        } else {
                        ui.label(if self.input_owned() {
                            Text::GameControlsActive.plain()
                        } else if self.playing {
                            Text::GameControlsClickGame.plain()
                        } else {
                            Text::GameControlsPaused.plain()
                        });
                        let frame = self.frame.as_ref().expect("current snapshot checked");
                        ui.label(format!("Committed preview tick {}", frame.tick));
                        if let Some(input) = frame.input.as_deref().filter(|input| {
                            input.receipt.tick == frame.tick
                                && input.frame.0.keys().filter(|id| !id.starts_with('$')).eq(actions.keys())
                        }) {
                            let origin = match input.receipt.origin {
                                InputOrigin::Neutral => "neutral",
                                InputOrigin::Native => "native controls",
                                InputOrigin::Programmatic => "programmatic step",
                            };
                            ui.strong(format!("Last committed input · tick {} · {origin}", input.receipt.tick));
                            ui.weak(Text::RuntimeInputTheseValuesDescribeInput.plain());
                            for (id, value) in &input.frame.0 {
                                ui.label(match value {
                                    ActionValue::Button(value) => format!("{id} · Held {} · Pressed {} · Released {}", value.held, value.pressed, value.released),
                                    ActionValue::Axis1d { value } => format!("{id} · Axis {value}"),
                                    ActionValue::Axis2d { x, y } => format!("{id} · X {x:.3} · Y {y:.3}"),
                                    ActionValue::Keys(keys) => format!("{id} · {}", keys.describe()),
                                    ActionValue::Pads(pads) => format!("{id} · {}", pads.describe()),
                                    ActionValue::Commands { lines } => format!("{id} · {}", lines.join(" · ")),
                                    ActionValue::Device { device } => format!("{id} · {}", device.id()),
                                    ActionValue::Touches { touches } => format!("{id} · {}", rot_scene::input::describe_touches(touches)),
                                });
                            }
                        } else {
                            ui.label(if frame.tick == 0 { Text::RuntimeInputNoInputHasBeen.plain() }
                                else { Text::RuntimeInputInputIsUnavailableFor.plain() });
                        }
                        ui.separator();
                        ui.heading(if frame.scene.hierarchy.is_empty() {
                            Text::ObjectTransforms.plain()
                        } else {
                            Text::GroupTransforms.plain()
                        });
                        let bindings = &frame.authoring.bindings;
                        let count = bindings.values().filter(|binding| binding.enabled).count();
                        if count == 0 { ui.label(Text::NoScriptsAreEnabled.plain()); }
                        if count > 16 { ui.label(format!("Showing 16 of {count} enabled script instances.")); }
                        for (id, binding) in bindings.iter().filter(|(_, binding)| binding.enabled).take(16) {
                            match &binding.target {
                                rot_scene::BindingTarget::Object(owner) => {
                                    if let Some(object) = frame.scene.objects.iter().find(|object| object.id == *owner) {
                                        ui.strong(format!("{} · {id}", object.display_name()));
                                        ui.label(format!("Position {:.3?}", object.transform.translation));
                                        ui.label(format!("Rotation {:.3?}", object.transform.rotation));
                                    } else {
                                        ui.label(format!("{id} · Object {owner} unavailable in this snapshot."));
                                    }
                                }
                                rot_scene::BindingTarget::Group(owner) => {
                                    if let Some(group) = frame.scene.hierarchy.groups.get(owner) {
                                        ui.strong(format!("{} · {id}", group.name.as_deref().unwrap_or(owner)));
                                        ui.label(format!("Group-local rotation (radians) {:.3?}", group.transform.rotation));
                                    } else {
                                        ui.label(format!("{id} · Group {owner} unavailable in this snapshot."));
                                    }
                                }
                                rot_scene::BindingTarget::Application => {
                                    ui.label(format!("{id} · Application script"));
                                }
                            }
                        }
                        }
                        if navigation == Some(egui::Key::End) {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                        }
                    });
                ui.label(hint);
                let button = ui.button(close_text);
                self.input_control.help_close = Some(button.id);
                // Closing the opening menu can surrender focus later in the
                // activation pass. Hand it to Close once the popup is gone.
                let pointer_gesture = ui.input(|input| input.pointer.any_pressed()
                    || input.pointer.any_released() || input.pointer.any_click());
                if focus && !activation && !popup_at_start && !egui::Popup::is_any_open(ctx) {
                    let available = ui.memory(|memory| memory.focused().is_none_or(|id|
                        id == button.id || Some(id) == self.input_control.help_return_focus));
                    if available && !pointer_gesture && ui.input(|input| input.focused) {
                        button.request_focus();
                    }
                    focus = false;
                }
                // Escape clears ordinary focus at begin_pass. Only the real
                // Close owner from the preceding frame may bridge that clear.
                let owns = button.has_focus() || ui.memory(|memory|
                    memory.focused().is_none() && memory.had_focus_last_frame(button.id));
                if !activation && !popup_at_start && !egui::Popup::is_any_open(ctx) {
                    close = button.clicked() || (owns && !pointer_gesture && ui.input_mut(|input|
                        input.focused && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)));
                    if close {
                        if let Some(id) = self.input_control.help_return_focus {
                            ui.memory_mut(|memory| memory.request_focus(id));
                        }
                    }
                }
            });
        self.input_control.help_focus = focus;
        self.input_control.help_open = opened && !close;
        if !self.input_control.help_open {
            self.input_control.help_close = None;
        }
    }
    pub(crate) fn input_finish(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        blocked: bool,
        allow_pointer: bool,
        game_content: Option<egui::Rect>,
    ) {
        self.input_control.surface = Some((response.id, response.rect));
        if !self.input_owned() {
            return;
        }
        self.input_begin(ctx, blocked);
        if !self.input_owned() {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        if let Some(intent) = self.input_control.intent {
            let result = self
                .worker
                .as_ref()
                .ok_or_else(|| "Reset before controlling the runtime.".to_owned())
                .and_then(|worker| {
                    let meta = worker
                        .current_input_meta(intent.key)
                        .map_err(|error| format!("{error:?}"))?;
                    if meta.epoch != intent.epoch || meta.map_identity != intent.map_identity {
                        return Err("Control request expired; click the game view again.".into());
                    }
                    if !meta.enabled || self.pending.is_some() || self.awaiting.is_some() {
                        return Ok(None);
                    }
                    worker
                        .claim_input(intent.key, intent.map_identity)
                        .map(Some)
                        .map_err(|error| format!("{error:?}"))
                });
            match result {
                Ok(Some(lease)) => {
                    self.input_control.intent = None;
                    self.input_control.lease = Some(lease);
                    self.input_control.activation_frame = Some(frame);
                    self.input_control.native.begin_control(ctx);
                    response.request_focus();
                }
                Ok(None) => return,
                Err(error) => {
                    self.release_input(ctx);
                    self.status = error;
                    return;
                }
            }
        }
        if self.input_control.activation_frame == Some(frame) {
            // A discarded activation pass can rebuild the same actual surface.
            response.request_focus();
        }
        if response.has_focus() {
            let arrow_navigation = ctx.input(|input| {
                !input.key_pressed(egui::Key::Tab)
                    && !input.key_pressed(egui::Key::Escape)
                    && input.events.iter().any(|event| matches!(event,
                        egui::Event::Key { key: egui::Key::ArrowLeft | egui::Key::ArrowRight | egui::Key::ArrowUp | egui::Key::ArrowDown, pressed: true, modifiers, .. } if modifiers.is_none()))
            });
            ctx.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        tab: self.game_has_buttons(),
                        escape: self.game_handles_escape(),
                    },
                );
                // The first frame after activation began with the old filter.
                // Cancel only its queued arrow navigation, never Tab/Escape.
                if arrow_navigation {
                    memory.move_focus(egui::FocusDirection::None);
                }
            });
        }
        if self.input_control.activation_frame == Some(frame) {
            self.input_control.last_frame = Some(frame);
            return;
        }
        if !response.has_focus()
            || self.pending.is_some()
            || self.awaiting.is_some()
            || !self.playing
        {
            self.release_input(ctx);
            return;
        }
        if self.input_control.last_frame == Some(frame) {
            return;
        }
        self.input_control.last_frame = Some(frame);
        if !allow_pointer {
            self.input_control
                .native
                .apply_cursor(CursorSettings::default());
        }
        let previous_position = self.input_control.native.mouse_position();
        let pending_motion = self.input_control.pending_motion.take();
        let mut events = self.input_control.native.frame(ctx, game_content);
        events.gamepad = self.input_control.gamepad.take();
        let changed = pending_motion.is_some()
            || previous_position != events.position
            || !events.transitions.is_empty()
            || events.motion != [0.0; 2]
            || events.scroll != 0.0
            || !events.menu.is_empty()
            || !events.touches.is_empty()
            || !events.on_screen.is_empty()
            || events.gamepad.is_some();
        if let Some(pending) = pending_motion {
            events.motion[0] += pending.motion[0];
            events.motion[1] += pending.motion[1];
            events.scroll += pending.scroll;
            events.menu.absorb(pending.menu);
            // Only movement waits: a finger going down or up is never held.
            events.touches.splice(0..0, pending.touches);
            events.on_screen.splice(0..0, pending.on_screen);
            if let Some(old) = pending.gamepad {
                if let Some(new) = events.gamepad.as_mut() {
                    new.absorb_older(old);
                } else {
                    events.gamepad = Some(old);
                }
            }
        }
        if events.transitions.len() > 256
            || events.touches.len() > 256
            || events.on_screen.len() > 256
        {
            self.release_input(ctx);
            self.status = Text::RuntimeInputKeyboardInputOverflowClick.plain().into();
            return;
        }
        let (Some(worker), Some(mut lease)) = (&self.worker, self.input_control.lease) else {
            return;
        };
        // A fresh metadata read detects debug/Reset revocation even in an eventless
        // UI frame. A failed event publication must never leave held state armed.
        let meta = match worker.current_input_meta(lease.key) {
            Err(crate::behavior_worker::InputError::Busy) if !events.has_transitions() => {
                self.input_control.pending_motion = changed.then_some(events);
                return;
            }
            result => result,
        };
        let result = meta.map_err(|error| format!("{error:?}")).and_then(|meta| {
            if meta.epoch != lease.epoch || !meta.enabled || !meta.claimed {
                return Err("Scene controls were suspended.".into());
            }
            lease.map_identity = meta.map_identity;
            if changed {
                let mut result = worker.publish_native_frame(lease, &events);
                if result == Err(crate::behavior_worker::InputError::StaleMap) {
                    let current = worker
                        .current_input_meta(lease.key)
                        .map_err(|error| format!("{error:?}"))?;
                    if current.epoch == lease.epoch && current.enabled && current.claimed {
                        lease.map_identity = current.map_identity;
                        result = worker.publish_native_frame(lease, &events);
                    }
                }
                if result == Err(crate::behavior_worker::InputError::Busy)
                    && !events.has_transitions()
                {
                    self.input_control.pending_motion = Some(events);
                    return Ok(());
                }
                result.map_err(|error| format!("{error:?}"))?;
            }
            self.input_control.lease = Some(lease);
            self.input_control.native.apply_cursor(
                self.frame
                    .as_ref()
                    .filter(|frame| allow_pointer && frame.key == lease.key)
                    .map_or_else(CursorSettings::default, |frame| frame.cursor),
            );
            Ok(())
        });
        if let Err(error) = result {
            self.release_input(ctx);
            self.status = format!("{error} Click the game view again.");
        }
    }
}

fn action_hint(kind: &ActionKind) -> String {
    crate::input_ui::binding_summary(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::input::InputKey;
    use rot_scene::input::{ActionDefinition, ActionKind};
    use std::time::{Duration, Instant};

    #[test]
    fn escape_releases_all_cursor_states_before_other_game_input() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0));
        for locked in [false, true] {
            for visible in [false, true] {
                for pending in [false, true] {
                    for raw_hook in [false, true] {
                        let ctx = egui::Context::default();
                        let mut runtime = RuntimeUi::default();
                        let control = &mut runtime.input_control;
                        control
                            .native
                            .apply_cursor(CursorSettings { locked, visible });
                        control.surface = Some((egui::Id::unique("escape-game"), rect));
                        let key = RunKey::default();
                        if pending {
                            control.intent = Some(InputMeta {
                                key,
                                map_identity: [0; 32],
                                epoch: 0,
                                enabled: true,
                                claimed: false,
                            });
                        } else {
                            control.lease = Some(InputLease {
                                key,
                                map_identity: [0; 32],
                                epoch: 0,
                            });
                        }
                        let mut raw = egui::RawInput {
                            events: vec![
                                egui::Event::Key {
                                    key: egui::Key::Escape,
                                    physical_key: None,
                                    pressed: true,
                                    repeat: false,
                                    modifiers: egui::Modifiers::SHIFT,
                                },
                                egui::Event::MouseMoved(egui::vec2(20.0, 20.0)),
                            ],
                            ..Default::default()
                        };
                        if raw_hook {
                            runtime.input_raw_focus(&ctx, &mut raw);
                            assert!(!runtime.input_owned());
                            assert_eq!(
                                runtime.input_control.native.cursor_settings(),
                                CursorSettings::default()
                            );
                        }
                        let mut output = ctx.run_ui(raw, |ui| {
                            // Escape still comes first during simultaneous modal/blocking work.
                            runtime.input_begin(ui.ctx(), true);
                            assert!(!runtime.input_owned());
                            assert_eq!(
                                runtime.input_control.native.cursor_settings(),
                                CursorSettings::default()
                            );
                            assert!(!ui.input(|input| input.key_pressed(egui::Key::Escape)));
                            assert_eq!(
                                runtime.input_control.last_escape_frame,
                                Some(ui.ctx().cumulative_frame_nr())
                            );
                        });
                        output.textures_delta.clear();
                    }
                }
            }
        }
    }

    #[test]
    fn component_game_focus_loss_revokes_keys_even_when_final_focus_is_true() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession};

        let legacy = Session::new(rot_scene::Scene::empty("focus")).unwrap();
        let scene = ComponentSession::new(ComponentScene::from_legacy(&legacy).unwrap()).unwrap();
        let actions = rot_scene::input::ActionMap::from([(
            "move".into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Axis1d {
                    negative: vec![InputKey::A],
                    positive: vec![InputKey::D],
                    mouse: None,
                    gamepad: None,
                    sensitivity: 1.0,
                },
            },
        )]);
        let ctx = egui::Context::default();
        let mut runtime = RuntimeUi::default();
        let key = runtime
            .reset_source(
                &ctx,
                RuntimeSource::Components(&scene, None, &actions),
                1,
                None,
            )
            .unwrap();
        let wait = |runtime: &mut RuntimeUi, ready: fn(&RuntimeUi) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready(runtime) {
                assert!(Instant::now() < deadline, "runtime: {}", runtime.status);
                runtime.poll(&ctx);
                std::thread::yield_now();
            }
        };
        wait(&mut runtime, |runtime| runtime.ready);
        let (tick_reached, resume_tick) =
            runtime.worker.as_ref().unwrap().gate_input_tick_for_test();
        runtime.pending = Some(Request::Play(key));
        runtime.flush();
        wait(&mut runtime, |runtime| runtime.playing);
        tick_reached.recv_timeout(Duration::from_secs(5)).unwrap();

        for raw_hook in [true, false] {
            let worker = runtime.worker.as_ref().unwrap();
            let meta = worker.current_input_meta(key).unwrap();
            let lease = worker.claim_input(key, meta.map_identity).unwrap();
            worker.publish_key_event(lease, InputKey::A, true).unwrap();
            runtime.input_control.lease = Some(lease);
            let mut raw = egui::RawInput {
                focused: true,
                events: vec![
                    egui::Event::WindowFocused(false),
                    egui::Event::WindowFocused(true),
                ],
                ..Default::default()
            };
            if raw_hook {
                runtime.input_raw_focus(&ctx, &mut raw);
            } else {
                ctx.run_ui(raw, |_| {
                    assert!(ctx.input(|input| input.focused));
                    runtime.input_begin(&ctx, false);
                })
                .textures_delta
                .clear();
            }
            assert!(!runtime.input_owned());
            let worker = runtime.worker.as_ref().unwrap();
            let revoked = worker.current_input_meta(key).unwrap();
            assert!(!revoked.claimed && revoked.epoch > lease.epoch);
            assert_eq!(
                worker.publish_key_event(lease, InputKey::A, false),
                Err(crate::behavior_worker::InputError::StaleLease)
            );
        }
        resume_tick.send(()).unwrap();
        wait(&mut runtime, |runtime| {
            runtime.frame.as_ref().is_some_and(|frame| frame.tick > 0)
        });
        let input = runtime.frame.as_ref().unwrap().input.as_ref().unwrap();
        assert_eq!(input.receipt.origin, InputOrigin::Neutral);
        assert_eq!(input.frame.0["move"], ActionValue::Axis1d { value: 0.0 });
    }

    #[test]
    fn walk_starter_moves_for_a_held_game_key_and_stops_on_release() {
        use rot_scene::component_scene::{
            Component, ComponentInstance, ComponentScene, ComponentSession, ScriptSourceKind,
        };
        use rot_scene::{BehaviorBinding, BindingTarget, Collider, Object};

        let temp_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&temp_root).unwrap();
        let project = tempfile::tempdir_in(temp_root).unwrap();
        let source = "Assets/Walk Controller.lua";
        std::fs::create_dir(project.path().join("Assets")).unwrap();
        std::fs::write(
            project.path().join(source),
            include_str!("../../assets/walk_controller.lua"),
        )
        .unwrap();
        let mut assets = rot_assets::AssetStore::open(project.path()).unwrap();
        assets.import("walk-controller", source).unwrap();

        let mut ground = Object::cube("ground", None);
        ground.transform.translation = [0.0, -0.05, 0.0];
        ground.transform.scale = [20.0, 0.1, 20.0];
        ground.collider = Some(Collider {
            enabled: true,
            ..Collider::default()
        });
        let mut player = Object::cube("player", None);
        player.transform.translation = [0.0, 0.55, 0.0];
        player.transform.scale = [0.4, 1.0, 0.4];
        let mut legacy = rot_scene::Scene::empty("walk-controls");
        legacy.objects = vec![ground, player];
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        for (id, negative, positive) in [
            ("move_x", InputKey::A, InputKey::D),
            ("move_z", InputKey::W, InputKey::S),
        ] {
            scene.actions.insert(
                id.into(),
                ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: None,
                    kind: ActionKind::Axis1d {
                        negative: vec![negative],
                        positive: vec![positive],
                        mouse: None,
                        gamepad: None,
                        sensitivity: 1.0,
                    },
                },
            );
        }
        let player_index = scene.objects.iter().position(|o| o.id == "player").unwrap();
        scene.objects[player_index].components.extend([
            ComponentInstance {
                id: "player-controller".into(),
                enabled: true,
                kind: Component::CharacterController {
                    radius: 0.30,
                    height: 1.0,
                    offset: [0.; 3],
                    slope_limit_degrees: 45.0,
                    step_height: 0.25,
                    skin_width: 0.02,
                    snap_to_ground: 0.2,
                },
            },
            ComponentInstance {
                id: "player-walk".into(),
                enabled: true,
                kind: Component::Script {
                    source_kind: Some(ScriptSourceKind::Asset),
                    movement: Default::default(),
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("player".into()),
                        source_id: "walk-controller".into(),
                        enabled: true,
                        properties: Default::default(),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                },
            },
        ]);
        let scene = ComponentSession::new(scene).unwrap();

        let ctx = egui::Context::default();
        let mut runtime = RuntimeUi::default();
        let key = runtime
            .reset_source(
                &ctx,
                RuntimeSource::Components(&scene, None, &scene.scene().actions),
                1,
                Some(&assets),
            )
            .unwrap();
        let wait = |runtime: &mut RuntimeUi, ready: fn(&RuntimeUi) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready(runtime) {
                assert!(Instant::now() < deadline, "{}", runtime.status);
                runtime.poll(&ctx);
                std::thread::yield_now();
            }
        };
        wait(&mut runtime, |r| r.ready);
        let gate = |r: &RuntimeUi| r.worker.as_ref().unwrap().gate_input_tick_for_test();
        let (first, release_first) = gate(&runtime);
        runtime.queue_control(Operation::Play).unwrap();
        wait(&mut runtime, |r| r.playing);
        first.recv_timeout(Duration::from_secs(5)).unwrap();

        let draw = |runtime: &mut RuntimeUi, events| {
            let mut raw = egui::RawInput {
                focused: true,
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 480.),
                )),
                ..Default::default()
            };
            runtime.input_raw_focus(&ctx, &mut raw);
            let mut center = egui::Pos2::ZERO;
            ctx.run_ui(raw, |ui| {
                runtime.input_begin(&ctx, false);
                let (_, surface) =
                    ui.allocate_exact_size(egui::vec2(400., 300.), egui::Sense::click_and_drag());
                center = surface.rect.center();
                runtime.input_control_click(&ctx, false, true, surface.clicked());
                runtime.input_finish(&ctx, &surface, false, true, Some(surface.rect));
            })
            .textures_delta
            .clear();
            center
        };
        let mut center = egui::Pos2::ZERO;
        for _ in 0..3 {
            center = draw(&mut runtime, vec![]);
        }
        let pointer = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut runtime,
            vec![
                egui::Event::PointerMoved(center),
                pointer(true),
                pointer(false),
            ],
        );
        assert!(runtime.input_owned(), "{}", runtime.status);
        let walk_key = |pressed| egui::Event::Key {
            key: egui::Key::W,
            physical_key: Some(egui::Key::W),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut runtime, vec![walk_key(true)]);
        assert!(runtime.input_owned(), "{}", runtime.status);
        let step = (3.0 * rot_behavior::Limits::default().fixed_dt) as f32;
        let inspect = |runtime: &RuntimeUi, tick: u64, z: f32, axis: f64| {
            let frame = runtime.worker.as_ref().unwrap().last_good_frame().unwrap();
            assert_eq!(frame.key, key);
            assert_eq!(frame.tick, tick);
            let input = frame.input.as_ref().unwrap();
            assert_eq!(input.receipt.origin, InputOrigin::Native);
            assert_eq!(input.frame.0["move_z"], ActionValue::Axis1d { value: axis });
            let [x, _, actual_z] =
                frame.component_transforms.as_ref().unwrap()[player_index].translation;
            assert!(
                x.abs() < 0.001 && (actual_z - z).abs() < 0.001,
                "{x}, {actual_z} vs {z}"
            );
        };

        let (second, release_second) = gate(&runtime);
        release_first.send(()).unwrap();
        second.recv_timeout(Duration::from_secs(5)).unwrap();
        inspect(&runtime, 1, -step, -1.);
        let (third, release_third) = gate(&runtime);
        release_second.send(()).unwrap();
        third.recv_timeout(Duration::from_secs(5)).unwrap();
        // One key event stays held across fixed ticks until the real input path releases it.
        inspect(&runtime, 2, -2. * step, -1.);
        draw(&mut runtime, vec![walk_key(false)]);
        assert!(runtime.input_owned(), "{}", runtime.status);
        let (fourth, release_fourth) = gate(&runtime);
        release_third.send(()).unwrap();
        fourth.recv_timeout(Duration::from_secs(5)).unwrap();
        inspect(&runtime, 3, -2. * step, 0.);
        release_fourth.send(()).unwrap();
    }

    // This is the distinct editor boundary: its worker runs independently and
    // early outside cancellation must not turn a Release click into a new claim.
    #[test]
    fn real_control_gesture_releases_across_frames_and_survives_layout_replay() {
        // An action-map edit must not consume another row of the ordinary
        // toolbar and therefore resize the real remaining viewport Response.
        // This layout check needs no worker or GPU resources.
        fn remaining_viewport(
            session: &Session,
            stale: bool,
            size: egui::Vec2,
            queries: bool,
        ) -> egui::Rect {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            let mut runtime = RuntimeUi {
                stale,
                ..Default::default()
            };
            if queries {
                use rot_behavior::{
                    spatial::{OverlapResult, SweepOutcome, SweepResult},
                    QueryObservation, QueryResult,
                };
                let mut snapshot = session.scene().clone();
                snapshot.objects = ["probe", "wall", "sensor"]
                    .map(|id| rot_scene::Object::cube(id, Some("n".repeat(128))))
                    .into();
                runtime.visible = true;
                runtime.frame = Some(Frame {
                    variables: Default::default(),
                    scene_visit: None,
                    commit_revision: 0,
                    last_step_commit_revision: None,
                    physics_revision: None,
                    commit_revision_required: false,
                    draw_frame: None,
                    audio_enabled: false,
                    audio_sources: None,
                    audio_mix: None,
                    component_scene: None,
                    component_transforms: None,
                    component_world_matrices: None,
                    component_visual_overrides: None,
                    component_animators: None,
                    component_ai_controller_states: None,
                    component_behavior_tree_states: None,
                    component_sprite_states: None,
                    net_owners: None,
                    net_row: None,
                    quality: None,
                    window_request: None,
                    resolved_transform_camera: None,
                    command_schema_hash: None,
                    authoring: std::sync::Arc::new(Default::default()),
                    state: std::sync::Arc::new(rot_behavior::RuntimeState::default()),
                    key: RunKey::default(),
                    tick: 1,
                    scene: Arc::new(snapshot),
                    input: None,
                    recording: None,
                    cursor: Default::default(),
                    ui_session: Default::default(),
                    capture_active: false,
                    active_bindings: None,
                    script_profile: None,
                    physics_debug: None,
                    query_observations: Some(Arc::from([
                        QueryObservation {
                            binding_id: "motion".into(),
                            snapshot_tick: 0,
                            scene_revision: 0,
                            query: QueryResult::Sweep {
                                probe_id: "probe".into(),
                                delta: [1.0, 0.0, 0.0],
                                result: SweepResult {
                                    outcome: SweepOutcome::Blocked,
                                    suggested_translation: Some([0.0; 3]),
                                    fraction: 0.0,
                                    target_id: Some("wall".into()),
                                    point: None,
                                    normal: None,
                                    clearance: 0.0001,
                                },
                            },
                        },
                        QueryObservation {
                            binding_id: "motion".into(),
                            snapshot_tick: 0,
                            scene_revision: 0,
                            query: QueryResult::Overlap {
                                result: OverlapResult {
                                    probe_id: "probe".into(),
                                    sensor_id: "sensor".into(),
                                    position: [0.0; 3],
                                    overlapping: true,
                                    signed_distance: Some(0.0),
                                },
                            },
                        },
                    ])),
                });
            }
            let mut viewport = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    runtime.controls(ui, session, 1, false, "Ctrl+Shift+P");
                    let (_, response) =
                        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                    viewport = Some(response.rect);
                },
            );
            output.textures_delta.clear();
            viewport.unwrap()
        }
        for size in [egui::vec2(1000., 800.), egui::vec2(640., 480.)] {
            let mut layout = Session::new(rot_scene::Scene::empty("input-layout")).unwrap();
            let empty = remaining_viewport(&layout, false, size, false);
            layout
                .set_action(0, "home", Some(ActionDefinition::default()))
                .unwrap();
            let first = remaining_viewport(&layout, false, size, false);
            let stale = remaining_viewport(&layout, true, size, false);
            layout.set_action(1, "home", None).unwrap();
            let last = remaining_viewport(&layout, false, size, false);
            assert_eq!(
                remaining_viewport(&layout, false, size, true),
                empty,
                "long movement/occupancy feedback preserves the viewport footprint"
            );
            assert_eq!(
                remaining_viewport(&layout, true, size, true),
                empty,
                "stale query feedback preserves the viewport footprint"
            );
            assert_eq!(
                first, empty,
                "first action must preserve the viewport footprint"
            );
            assert_eq!(
                stale, first,
                "Reset-required status stays within the existing Control row"
            );
            assert_eq!(
                last, empty,
                "last action removal must preserve the viewport footprint"
            );
        }

        let mut session = Session::new(rot_scene::Scene::empty("input-focus")).unwrap();
        session
            .set_action(
                0,
                "home",
                Some(ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: None,
                    kind: ActionKind::Button {
                        keys: vec![InputKey::Space],
                        mouse_buttons: vec![],
                        gamepad_buttons: vec![],
                    },
                }),
            )
            .unwrap();
        for id in ["fine", "raise", "lower"] {
            session
                .set_action(
                    session.scene().revision,
                    id,
                    Some(ActionDefinition::default()),
                )
                .unwrap();
        }
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut runtime = RuntimeUi::default();
        let key = runtime.reset(&ctx, &session, 1).unwrap();
        let wait = |runtime: &mut RuntimeUi, playing| {
            let until = Instant::now() + Duration::from_secs(5);
            while !runtime.ready
                || runtime.playing != playing
                || runtime.awaiting.is_some()
                || runtime.pending.is_some()
            {
                assert!(
                    Instant::now() < until,
                    "runtime acknowledgement deadline: {}",
                    runtime.status
                );
                runtime.poll(&ctx);
                std::thread::yield_now();
            }
        };
        wait(&mut runtime, false);
        // The focus/gesture contract must not compete with tick admission's
        // intentionally fail-closed input mutex. Keep Playing real, but park
        // the first tick before it acquires that mutex, using the worker gate.
        let (tick_reached, resume_tick) =
            runtime.worker.as_ref().unwrap().gate_input_tick_for_test();
        runtime.pending = Some(Request::Play(key));
        runtime.flush();
        wait(&mut runtime, true);
        tick_reached.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut text = String::new();
        let mut time = 0.;
        let width = std::cell::Cell::new(1000.0);
        let height = std::cell::Cell::new(800.0);
        ctx.enable_accesskit();
        let rendered = std::cell::RefCell::new(Vec::new());
        let accessible_buttons = std::cell::RefCell::new(std::collections::BTreeMap::new());
        let controls_blocked = std::cell::Cell::new(false);
        let reset_admissions = std::cell::RefCell::new(Vec::new());
        let surface_focused_before_finish = std::cell::Cell::new(false);
        let surface_center = std::cell::Cell::new(egui::Pos2::ZERO);
        let mut draw = |runtime: &mut RuntimeUi, events, discard: bool| {
            time += 0.1;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width.get(), height.get()),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::Panel::right("input-test-inspector")
                        .default_size(100.)
                        .resizable(true)
                        .show(ui, |ui| {
                            ui.button("Inspector control").clicked();
                        });
                    let help = runtime.game_controls_menu_item(ui);
                    runtime.input_help_menu_response(&help);
                    runtime.input_begin(&ctx, false);
                    if let Some(key) =
                        runtime.controls(ui, &session, 1, controls_blocked.get(), "Ctrl+Shift+P")
                    {
                        reset_admissions.borrow_mut().push(key);
                    }
                    ui.text_edit_singleline(&mut text);
                    let (_, surface) = ui
                        .allocate_exact_size(egui::vec2(900., 500.), egui::Sense::click_and_drag());
                    surface_focused_before_finish.set(surface.has_focus());
                    surface_center.set(surface.rect.center());
                    // S-05: clicking the running game view claims the keyboard.
                    runtime.input_control_click(&ctx, false, true, surface.clicked());
                    runtime.input_finish(&ctx, &surface, false, true, None);
                    if discard && ctx.current_pass_index() == 0 {
                        ctx.request_discard("control activation replay");
                    }
                },
            );
            output.textures_delta.clear();
            // The click target is the game view itself (S-05).
            let button = surface_center.get();
            *accessible_buttons.borrow_mut() = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
                .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.bounds()?)))
                .collect();
            *rendered.borrow_mut() = output.shapes;
            button
        };
        let mut button = egui::Pos2::ZERO;
        for _ in 0..3 {
            button = draw(&mut runtime, vec![], false);
        }
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut runtime,
            vec![
                egui::Event::PointerMoved(button),
                pointer(button, true),
                pointer(button, false),
            ],
            true,
        );
        assert!(
            runtime.input_owned(),
            "discarded activation cannot toggle ownership off"
        );
        assert!(
            runtime
                .worker
                .as_ref()
                .unwrap()
                .current_input_meta(key)
                .unwrap()
                .claimed
        );
        for arrow in [egui::Key::ArrowRight, egui::Key::ArrowUp] {
            // Capture UI-owned state only: a new worker read here can race the
            // publication under investigation and cannot explain its result.
            let focus_before = ctx.memory(|memory| memory.focused());
            let lease_before = runtime.input_control.lease;
            let status_before = runtime.status.clone();
            draw(
                &mut runtime,
                vec![egui::Event::Key {
                    key: arrow,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                false,
            );
            assert!(
                runtime.input_owned(),
                "gameplay arrow ownership lost: arrow={arrow:?} status_before={status_before:?} status={:?} focus_before={focus_before:?} focus_after={:?} surface={:?} lease_before={lease_before:?} lease_after={:?} intent={:?} playing={} pending={:?} awaiting={:?} ready={} visible={} stale={} shutdown={} activation_frame={:?} last_frame={:?} frame={}",
                runtime.status,
                ctx.memory(|memory| memory.focused()),
                runtime.input_control.surface,
                runtime.input_control.lease,
                runtime.input_control.intent,
                runtime.playing,
                runtime.pending.is_some(),
                runtime.awaiting,
                runtime.ready,
                runtime.visible,
                runtime.stale,
                runtime.shutdown,
                runtime.input_control.activation_frame,
                runtime.input_control.last_frame,
                ctx.cumulative_frame_nr(),
            );
            assert!(
                surface_focused_before_finish.get(),
                "{arrow:?} retains the genuine viewport Response before publication"
            );
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                runtime.input_control.surface.map(|(id, _)| id),
                "{arrow:?} must not focus the inspector splitter"
            );
            draw(
                &mut runtime,
                vec![egui::Event::Key {
                    key: arrow,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                false,
            );
            assert!(
                runtime.input_owned(),
                "{arrow:?} key-up lost ownership: {}",
                runtime.status
            );
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                runtime.input_control.surface.map(|(id, _)| id)
            );
        }
        // A deliberately contended key-up is NOT a focus-navigation failure.
        // Assert the real pre-finish Response still owns focus, then require
        // fail-closed cancellation and rejection of the old lease. No retry.
        let space = |pressed| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut runtime, vec![space(true)], false);
        assert!(runtime.input_owned());
        let old_lease = runtime.input_control.lease.unwrap();
        let (resume_slot, slot_holder) = runtime
            .worker
            .as_ref()
            .unwrap()
            .contend_input_slot_for_test();
        draw(&mut runtime, vec![space(false)], false);
        assert!(
            surface_focused_before_finish.get(),
            "contention starts with the genuine viewport focus owner"
        );
        assert!(!runtime.input_owned(), "a busy key-up must fail closed");
        assert_eq!(runtime.status, "Busy Click the game view again.");
        assert_eq!(ctx.memory(|memory| memory.focused()), None);
        resume_slot.send(()).unwrap();
        slot_holder.join().unwrap();
        let worker = runtime.worker.as_ref().unwrap();
        assert!(!worker.current_input_meta(key).unwrap().claimed);
        assert_eq!(
            worker.publish_key_event(old_lease, InputKey::Space, false),
            Err(crate::behavior_worker::InputError::StaleLease)
        );
        // A fresh explicit ordinary activation is allowed; never replay a failed
        // input mutation or silently restore the revoked lease.
        button = draw(&mut runtime, vec![], false);
        draw(
            &mut runtime,
            vec![
                egui::Event::PointerMoved(button),
                pointer(button, true),
                pointer(button, false),
            ],
            true,
        );
        assert!(runtime.input_owned());
        for modifiers in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
            button = draw(
                &mut runtime,
                vec![egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                false,
            );
            assert!(
                !runtime.input_owned(),
                "Tab must release gameplay ownership"
            );
            draw(
                &mut runtime,
                vec![egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                }],
                false,
            );
            assert!(
                ctx.memory(|memory| memory.focused()).is_some(),
                "Tab retains ordinary widget traversal after the next pass"
            );
            draw(
                &mut runtime,
                vec![
                    egui::Event::PointerMoved(button),
                    pointer(button, true),
                    pointer(button, false),
                ],
                true,
            );
            assert!(runtime.input_owned());
        }
        // A press outside the game view (here the toolbar row) releases.
        let outside = egui::pos2(4.0, 4.0);
        draw(
            &mut runtime,
            vec![egui::Event::PointerMoved(outside), pointer(outside, true)],
            false,
        );
        assert!(!runtime.input_owned(), "outside press releases immediately");
        draw(&mut runtime, vec![pointer(outside, false)], true);
        assert!(
            !runtime.input_owned(),
            "release gesture cannot reacquire on pointer-up or discarded pass"
        );
        assert!(
            !runtime
                .worker
                .as_ref()
                .unwrap()
                .current_input_meta(key)
                .unwrap()
                .claimed
        );
        resume_tick.send(()).unwrap();
        // The actual floating help must consume Escape after egui clears
        // focused() at begin_pass, including the compact window footprint.
        fn label_point(shapes: &[egui::epaint::ClippedShape], label: &str) -> egui::Pos2 {
            fn find(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    egui::epaint::Shape::Vec(shapes) => {
                        shapes.iter().find_map(|shape| find(shape, label))
                    }
                    _ => None,
                }
            }
            shapes
                .iter()
                .find_map(|shape| find(&shape.shape, label))
                .unwrap_or_else(|| panic!("visible input help control {label:?}"))
        }
        fn visible_label(shapes: &[egui::epaint::ClippedShape], label: &str) -> bool {
            fn find(shape: &egui::epaint::Shape, clip: egui::Rect, label: &str) -> bool {
                match shape {
                    egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                        // Allow a pixel of subpixel rounding at the clip edge.
                        clip.expand(1.0)
                            .contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
                    }
                    egui::epaint::Shape::Vec(shapes) => {
                        shapes.iter().any(|shape| find(shape, clip, label))
                    }
                    _ => false,
                }
            }
            shapes
                .iter()
                .any(|shape| find(&shape.shape, shape.clip_rect, label))
        }
        for size in [egui::vec2(1000.0, 800.0), egui::vec2(640.0, 480.0)] {
            width.set(size.x);
            height.set(size.y);
            for _ in 0..3 {
                draw(&mut runtime, vec![], false);
            }
            for close_key in [egui::Key::Escape, egui::Key::Enter] {
                let item = label_point(&rendered.borrow(), "Game Controls…");
                draw(&mut runtime, vec![egui::Event::PointerMoved(item)], false);
                draw(&mut runtime, vec![pointer(item, true)], false);
                draw(&mut runtime, vec![pointer(item, false)], false);
                draw(&mut runtime, vec![], false);
                let close = label_point(&rendered.borrow(), "Close input help");
                let focused = ctx
                    .memory(|memory| memory.focused())
                    .and_then(|id| ctx.read_response(id))
                    .expect("opening Game Controls must hand keyboard focus to Close");
                assert!(
                    focused.has_focus() && focused.rect.contains(close),
                    "genuine opening focuses the visible Close button"
                );
                assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains(close));
                let close_id = focused.id;
                for navigation in [
                    egui::Key::Home,
                    egui::Key::End,
                    egui::Key::PageUp,
                    egui::Key::PageDown,
                    egui::Key::Home,
                ] {
                    draw(
                        &mut runtime,
                        [true, false]
                            .into_iter()
                            .map(|pressed| egui::Event::Key {
                                key: navigation,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            })
                            .collect(),
                        false,
                    );
                    draw(&mut runtime, vec![], false);
                    let owner = ctx.read_response(close_id).unwrap();
                    assert!(
                        owner.enabled()
                            && owner.has_focus()
                            && owner.interact_rect.contains_rect(owner.rect),
                        "help scrolling retains the actual visible Close owner at {size:?}"
                    );
                    assert!(visible_label(
                        &rendered.borrow(),
                        "Page Up/Down scroll · Home/End jump."
                    ));
                    if navigation == egui::Key::Home {
                        assert!(visible_label(&rendered.borrow(), "Scene controls"));
                    }
                    if navigation == egui::Key::End {
                        assert!(visible_label(&rendered.borrow(), "Object Transforms"));
                    }
                    if navigation == egui::Key::PageDown && size.y == 480.0 {
                        assert!(
                            !visible_label(&rendered.borrow(), "Scene controls"),
                            "Page Down moves actual compact help content"
                        );
                    }
                }
                draw(
                    &mut runtime,
                    vec![egui::Event::Key {
                        key: close_key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    false,
                );
                assert!(
                    !runtime.input_control.help_open,
                    "{close_key:?} closes actual owned help at {size:?}"
                );
                draw(
                    &mut runtime,
                    vec![egui::Event::Key {
                        key: close_key,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    false,
                );
            }
        }
        // Exercise the actual toolbar/worker boundary. The blocked argument
        // models component-level asset retirement without a GPU fixture. Real
        // acknowledgements are polled separately, while disabled frames are
        // rendered first so fast worker completion cannot hide focus loss.
        let authored = session.snapshot_bytes().unwrap();
        let key_event = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let focused_control = |label: &str| {
            // Transport icons preserve real named button bounds, not painted
            // text glyphs. Keep the same enabled/focus/clipping ownership checks.
            let bounds = *accessible_buttons.borrow().get(label).unwrap_or_else(|| {
                panic!(
                    "no accessible button {label}: {:?}",
                    accessible_buttons.borrow().keys().collect::<Vec<_>>()
                )
            });
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            assert!(ctx.content_rect().contains_rect(rect));
            let point = rect.center();
            let response = ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id))
                .unwrap_or_else(|| panic!("{label} must retain actual widget focus"));
            assert!(
                response.enabled() && response.has_focus() && response.rect.contains(point),
                "{label} must own its enabled, visible Response after acknowledgement"
            );
            assert!(response.interact_rect.contains_rect(response.rect));
            response.id
        };
        // The focus shortcut lands on Play. The separate Pause control pauses
        // the current run without another reset.
        if runtime.playing {
            let current = runtime.worker.as_ref().unwrap().current_key();
            runtime.pending = Some(Request::Pause(current));
            runtime.flush();
            wait(&mut runtime, false);
        }
        runtime.focus_controls = true;
        for _ in 0..2 {
            draw(&mut runtime, vec![], false);
        }
        let play_id = focused_control("Play");
        let reset_key = runtime.worker.as_ref().unwrap().current_key();
        let admitted = reset_admissions.borrow().len();
        for playing in [true, false] {
            let (label, button) = if playing {
                ("Play", play_id)
            } else {
                draw(&mut runtime, vec![key_event(egui::Key::Tab, true)], false);
                draw(&mut runtime, vec![key_event(egui::Key::Tab, false)], false);
                ("Pause", focused_control("Pause"))
            };
            draw(&mut runtime, vec![key_event(egui::Key::Enter, true)], false);
            assert!(runtime.awaiting.is_some() || runtime.pending.is_some());
            controls_blocked.set(true);
            draw(
                &mut runtime,
                vec![key_event(egui::Key::Enter, false)],
                false,
            );
            for _ in 0..2 {
                draw(&mut runtime, vec![], false);
            }
            wait(&mut runtime, playing);
            controls_blocked.set(false);
            for _ in 0..2 {
                draw(&mut runtime, vec![], false);
            }
            assert_eq!(
                focused_control(label),
                button,
                "Playback acknowledgement must preserve the activated button identity"
            );
            assert_eq!(runtime.worker.as_ref().unwrap().current_key(), reset_key);
            assert_eq!(
                runtime.playing, playing,
                "Enter release cannot toggle again"
            );
            assert_eq!(reset_admissions.borrow().len(), admitted);
        }
        draw(&mut runtime, vec![key_event(egui::Key::Tab, true)], false);
        draw(&mut runtime, vec![key_event(egui::Key::Tab, false)], false);
        let step_id = focused_control("Step");
        let tick = runtime.frame.as_ref().unwrap().tick;
        draw(&mut runtime, vec![key_event(egui::Key::Enter, true)], false);
        controls_blocked.set(true);
        draw(
            &mut runtime,
            vec![key_event(egui::Key::Enter, false)],
            false,
        );
        draw(&mut runtime, vec![], false);
        wait(&mut runtime, false);
        controls_blocked.set(false);
        for _ in 0..2 {
            draw(&mut runtime, vec![], false);
        }
        assert_eq!(focused_control("Step"), step_id);
        assert_eq!(
            runtime.frame.as_ref().unwrap().tick,
            tick + 1,
            "one genuine Enter admits exactly one paused Step"
        );
        assert_eq!(runtime.worker.as_ref().unwrap().current_key(), reset_key);
        draw(&mut runtime, vec![key_event(egui::Key::Tab, true)], false);
        draw(&mut runtime, vec![key_event(egui::Key::Tab, false)], false);
        let stop_id = focused_control("Stop");
        draw(&mut runtime, vec![key_event(egui::Key::Enter, true)], false);
        controls_blocked.set(true);
        draw(
            &mut runtime,
            vec![key_event(egui::Key::Enter, false)],
            false,
        );
        let until = Instant::now() + Duration::from_secs(5);
        while runtime.ready || runtime.pending.is_some() || runtime.awaiting.is_some() {
            assert!(
                Instant::now() < until,
                "Stop acknowledgement deadline: {}",
                runtime.status
            );
            runtime.poll(&ctx);
            std::thread::yield_now();
        }
        let stop_key = runtime.worker.as_ref().unwrap().current_key();
        controls_blocked.set(false);
        for _ in 0..2 {
            draw(&mut runtime, vec![], false);
        }
        assert_eq!(focused_control("Stop"), stop_id);
        assert_eq!(runtime.worker.as_ref().unwrap().current_key(), stop_key);
        assert_eq!(runtime.frame.as_ref().unwrap().tick, tick + 1);
        assert!(!runtime.playing);
        assert_eq!(session.snapshot_bytes().unwrap(), authored);

        // Genuine Tab traversal to the Inspector cancels the outstanding
        // continuity request. Completion must not reclaim the old focus.
        // After Stop, Play resets from the scene and then plays (S-05).
        runtime.focus_controls = true;
        for _ in 0..2 {
            draw(&mut runtime, vec![], false);
        }
        focused_control("Play");
        draw(&mut runtime, vec![key_event(egui::Key::Enter, true)], false);
        controls_blocked.set(true);
        draw(
            &mut runtime,
            vec![key_event(egui::Key::Enter, false)],
            false,
        );
        draw(&mut runtime, vec![key_event(egui::Key::Tab, true)], false);
        draw(&mut runtime, vec![key_event(egui::Key::Tab, false)], false);
        let inspector_id = focused_control("Inspector control");
        wait(&mut runtime, true);
        controls_blocked.set(false);
        for _ in 0..2 {
            draw(&mut runtime, vec![], false);
        }
        assert_eq!(
            focused_control("Inspector control"),
            inspector_id,
            "a completed operation cannot restore stale focus over a genuine new owner"
        );
        assert_eq!(reset_admissions.borrow().len(), admitted + 1);
        assert_eq!(session.snapshot_bytes().unwrap(), authored);
        runtime.shutdown();
        let until = Instant::now() + Duration::from_secs(5);
        while !runtime.finished() {
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
    }
}
