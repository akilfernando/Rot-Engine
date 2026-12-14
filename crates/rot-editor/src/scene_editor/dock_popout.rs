//! Pop a pane out into its own native window (P5B-200). A child of
//! `component_dock`, which owns the trees and `layout.json`.
//!
//! A popped-out pane keeps its tile in the dock, hidden, so closing the
//! window shows it again in the same place. The window is an immediate
//! viewport drawn during the main window's pass, so the pane borrows the
//! editor exactly as it does in the dock. Nothing opens a window except the
//! creator choosing Pop Out, or `layout.json` remembering that choice.
use super::*;

/// A popped-out window never opens smaller than this.
const MIN_SIZE: egui::Vec2 = egui::vec2(240.0, 160.0);
/// The size when the pane's size in the dock is unknown.
const DEFAULT_SIZE: egui::Vec2 = egui::vec2(420.0, 560.0);
/// How long a window keeps its size and place before it is saved.
const SETTLE_SECONDS: f64 = 0.5;

/// One pane in its own window.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor) struct PoppedPane {
    pub(super) pane: Pane,
    /// What the window opened with. The builder keeps these constant:
    /// egui resizes or moves the window whenever its builder changes.
    open_size: egui::Vec2,
    open_position: Option<egui::Pos2>,
    /// The window's size and outer position as last drawn, for
    /// `layout.json`. No position where the platform reports none.
    pub(super) size: egui::Vec2,
    pub(super) position: Option<egui::Pos2>,
}

impl PoppedPane {
    pub(super) fn new(pane: Pane, size: egui::Vec2, position: Option<egui::Pos2>) -> Self {
        let size = size.max(MIN_SIZE);
        Self {
            pane,
            open_size: size,
            open_position: position,
            size,
            position,
        }
    }
}

#[derive(Default)]
pub(in crate::scene_editor) struct PoppedPanes {
    /// In the order they were popped out.
    pub(super) panes: Vec<PoppedPane>,
    /// The panes whose tiles popping out hid in the dock now drawn; the
    /// others were already hidden in that layout.
    hid: Vec<Pane>,
    /// When a window last changed size or place: `layout.json` is written
    /// once it settles, not on every frame of a drag.
    moved_at: Option<f64>,
    /// From the windows' last passes, for the main window's own checks.
    pub(in crate::scene_editor::component_workspace) input: PoppedInput,
}

/// What the popped-out windows' last passes saw. The main window's pass
/// runs before theirs, so it reads these one frame late.
#[derive(Default)]
pub(in crate::scene_editor) struct PoppedInput {
    /// One of them has keyboard focus.
    pub(in crate::scene_editor::component_workspace) focused: bool,
    /// A field in one holds an edit to apply or cancel before closing.
    pub(in crate::scene_editor::component_workspace) field_pending: bool,
    /// A field in one owns typing; a selection change waits for it.
    pub(in crate::scene_editor::component_workspace) owns_input: bool,
    /// The Inspector field being edited there, for recovery.
    pub(in crate::scene_editor::component_workspace) field: Option<crate::recovery::FieldDraft>,
}

impl PoppedPanes {
    pub(super) fn contains(&self, pane: Pane) -> bool {
        self.panes.iter().any(|popped| popped.pane == pane)
    }

    /// Forget `pane`'s window; true when it had one.
    pub(super) fn remove(&mut self, pane: Pane) -> bool {
        let before = self.panes.len();
        self.panes.retain(|popped| popped.pane != pane);
        self.hid.retain(|hid| *hid != pane);
        self.panes.len() != before
    }

    fn get_mut(&mut self, pane: Pane) -> Option<&mut PoppedPane> {
        self.panes.iter_mut().find(|popped| popped.pane == pane)
    }

    /// Hide each popped-out pane's tile in `tree`, the dock now drawn, and
    /// remember which were shown there.
    pub(super) fn hide_in(&mut self, tree: &mut Tree<Pane>) {
        self.hid.clear();
        for popped in &self.panes {
            if let Some(tile) = tile_of(tree, popped.pane) {
                if tree.is_visible(tile) {
                    self.hid.push(popped.pane);
                }
                tree.set_visible(tile, false);
            }
        }
    }

    /// `tree` is no longer drawn: show the tiles `hide_in` hid, so the
    /// layout keeps the panes docked where they were.
    pub(super) fn restore_in(&mut self, tree: &mut Tree<Pane>) {
        for pane in std::mem::take(&mut self.hid) {
            if let Some(tile) = tile_of(tree, pane) {
                tree.set_visible(tile, true);
            }
        }
    }

    /// Show the tiles `hide_in` hid in a copy of the dock now drawn, as if
    /// the panes were docked: how a layout is saved.
    pub(super) fn show_in(&self, tree: &mut Tree<Pane>) {
        for pane in &self.hid {
            if let Some(tile) = tile_of(tree, *pane) {
                tree.set_visible(tile, true);
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.panes.clear();
        self.hid.clear();
    }
}

/// The largest window size or coordinate `layout.json` may hold.
const MAX_EXTENT: f32 = 16384.0;

/// `layout.json`'s `popped` list: each pane with its window size, and its
/// position only where the platform reported one.
pub(super) fn popped_json(panes: &[PoppedPane]) -> serde_json::Value {
    panes
        .iter()
        .map(|popped| {
            let mut entry = serde_json::json!({
                "pane": popped.pane,
                "size": [popped.size.x, popped.size.y],
            });
            if let Some(position) = popped.position {
                entry["position"] = serde_json::json!([position.x, position.y]);
            }
            entry
        })
        .collect()
}

/// The panes to reopen from `popped`, and how many entries were damaged:
/// unreadable, a pane that cannot pop out, repeated, or a bad size or
/// position. A damaged entry's pane stays docked.
pub(super) fn read_popped(value: &serde_json::Value) -> (Vec<PoppedPane>, usize) {
    let Some(entries) = value.as_array() else {
        return (Vec::new(), usize::from(!value.is_null()));
    };
    let pair = |value: &serde_json::Value| -> Option<[f32; 2]> {
        let [x, y] = value.as_array()?.as_slice() else {
            return None;
        };
        let [x, y] = [x.as_f64()? as f32, y.as_f64()? as f32];
        (x.is_finite() && y.is_finite() && x.abs() <= MAX_EXTENT && y.abs() <= MAX_EXTENT)
            .then_some([x, y])
    };
    let mut panes: Vec<PoppedPane> = Vec::new();
    let mut damaged = 0;
    for entry in entries {
        let pane = serde_json::from_value::<Pane>(entry["pane"].clone())
            .ok()
            .filter(|pane| can_pop_out(*pane) && !panes.iter().any(|popped| popped.pane == *pane));
        let size = pair(&entry["size"])
            .filter(|[width, height]| *width > 0.0 && *height > 0.0)
            .map(|[width, height]| egui::vec2(width, height));
        let position = match &entry["position"] {
            serde_json::Value::Null => Some(None),
            value => pair(value).map(|[x, y]| Some(egui::pos2(x, y))),
        };
        match (pane, size, position) {
            (Some(pane), Some(size), Some(position)) => {
                panes.push(PoppedPane::new(pane, size, position))
            }
            _ => damaged += 1,
        }
    }
    (panes, damaged)
}

/// Scene, Game and Agent stay in the main window for now.
pub(super) fn can_pop_out(pane: Pane) -> bool {
    match pane {
        Pane::Scene | Pane::Game => false,
        #[cfg(any(target_os = "linux", windows))]
        Pane::Agent => false,
        _ => true,
    }
}

/// One window per pane, so a pane reopens as the same window.
pub(super) fn viewport_id(pane: Pane) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("rot_popped_pane", pane))
}

impl ComponentWorkspace {
    /// Open `pane` in its own window. Its tile stays in the dock, hidden.
    pub(in crate::scene_editor::component_workspace) fn pop_out(&mut self, pane: Pane) {
        if !can_pop_out(pane) || self.popped.contains(pane) {
            return;
        }
        if self.defer_dock(DockRequest::PopOut(pane)) {
            return;
        }
        self.ensure_dock();
        let tree = self.dock.as_mut().unwrap();
        let Some(tile) = tile_of(tree, pane) else {
            return;
        };
        // Open at the size the pane had in the dock.
        let size = tree
            .tiles
            .rect(tile)
            .map(|rect| rect.size())
            .filter(|size| size.x >= MIN_SIZE.x && size.y >= MIN_SIZE.y)
            .unwrap_or(DEFAULT_SIZE);
        if tree.is_visible(tile) {
            self.popped.hid.push(pane);
        }
        tree.set_visible(tile, false);
        self.dock_layouts.clear_maximized();
        if self.dock_layouts.recent == Some(pane) {
            self.dock_layouts.recent = None;
        }
        self.popped.panes.push(PoppedPane::new(pane, size, None));
        self.dock_dirty = true;
    }

    /// Close `pane`'s window and show it again in the dock it came from.
    pub(in crate::scene_editor::component_workspace) fn dock_in(&mut self, pane: Pane) {
        if !self.popped.contains(pane) {
            return;
        }
        if self.defer_dock(DockRequest::DockIn(pane)) {
            return;
        }
        self.popped.remove(pane);
        self.show_pane(pane, false);
        self.dock_dirty = true;
    }

    /// Window → Pop Out: the pane under the pointer, else the one with
    /// keyboard focus, else the last one used, else the focused view.
    fn pop_out_target(&self, ctx: Option<&egui::Context>) -> Option<Pane> {
        let tree = self.dock.as_ref()?;
        Some(
            ctx.and_then(|ctx| self.pane_in_use(ctx, true))
                .or(self.dock_layouts.recent)
                .unwrap_or_else(|| focused_view(tree, self.focused_view)),
        )
    }

    pub(in crate::scene_editor::component_workspace) fn pop_out_in_use(
        &mut self,
        ctx: Option<&egui::Context>,
    ) {
        self.ensure_dock();
        if let Some(pane) = self.pop_out_target(ctx) {
            self.pop_out(pane);
        }
    }

    /// Pop Out for `pane`, or for the pane Window → Pop Out would choose;
    /// true when chosen. Scene, Game and Agent show why it is off.
    pub(in crate::scene_editor::component_workspace) fn pop_out_menu_item(
        &self,
        ui: &mut egui::Ui,
        pane: Option<Pane>,
    ) -> bool {
        let pane = pane.or_else(|| self.pop_out_target(None));
        let enabled = pane.is_some_and(|pane| can_pop_out(pane) && !self.popped.contains(pane));
        let mut item = egui::Button::new(Text::PopOutPanelItem.plain());
        // No shortcut by default; one the creator binds is shown.
        let shortcut = self.workspace.shortcut_hint(Action::PopOutPanel);
        if !shortcut.is_empty() {
            item = item.shortcut_text(shortcut);
        }
        let mut response = ui.add_enabled(enabled, item);
        if let Some(pane) = pane.filter(|pane| !can_pop_out(*pane)) {
            response = response.on_disabled_hover_text(
                Text::PopOutStaysDocked
                    .plain()
                    .replace("{pane}", pane.title()),
            );
        }
        let clicked = response.clicked();
        if clicked {
            ui.close();
        }
        clicked
    }

    /// The window title: the pane and the project.
    fn popped_title(&self, pane: Pane) -> String {
        match project_directory(&self.path)
            .file_name()
            .and_then(|name| name.to_str())
        {
            Some(project) => Text::PopOutWindowTitle
                .plain()
                .replace("{pane}", pane.title())
                .replace("{project}", project),
            None => pane.title().to_owned(),
        }
    }

    /// Each popped-out pane's window, drawn during the main window's pass
    /// after the dock. A window not shown in a pass closes.
    pub(in crate::scene_editor::component_workspace) fn popped_panes_ui(
        &mut self,
        ctx: &egui::Context,
        env: PaneEnv,
    ) {
        let panes: Vec<Pane> = self.popped.panes.iter().map(|popped| popped.pane).collect();
        // Read in the main window's pass: a dialog there holds every pane.
        let main_modal = env.blocked
            || env.asset_dialog
            || self.project_settings.is_some()
            || self.palette.is_some()
            || ctx.memory(egui::Memory::top_modal_layer).is_some();
        let mut input = PoppedInput::default();
        for pane in panes {
            let Some(popped) = self.popped.panes.iter().find(|popped| popped.pane == pane) else {
                continue;
            };
            let mut builder = egui::ViewportBuilder::default()
                .with_title(self.popped_title(pane))
                .with_inner_size(popped.open_size)
                .with_min_inner_size(MIN_SIZE)
                .with_app_id(crate::scene_editor::editor_app_id())
                .with_icon(rot_render::window_icon());
            if let Some(position) = popped.open_position {
                builder = builder.with_position(position);
            }
            ctx.show_viewport_immediate(viewport_id(pane), builder, |ui, class| {
                self.popped_pane_ui(ui, class, pane, env, main_modal, &mut input);
            });
        }
        self.popped.input = input;
        if let Some(moved) = self.popped.moved_at {
            let now = ctx.input(|input| input.time);
            if now - moved >= SETTLE_SECONDS {
                self.popped.moved_at = None;
                self.dock_dirty = true;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(SETTLE_SECONDS));
            }
        }
    }

    /// One popped-out window's pass: its own focus, keys and close button,
    /// then the pane.
    fn popped_pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        class: egui::ViewportClass,
        pane: Pane,
        env: PaneEnv,
        main_modal: bool,
        input: &mut PoppedInput,
    ) {
        let ctx = ui.ctx().clone();
        let blocked = env.blocked || main_modal;
        // Without native windows the pane is drawn in an egui window, and
        // the main window's pass already handled the keys.
        if class != egui::ViewportClass::Immediate {
            let env = PaneEnv { blocked, ..env };
            ui.add_enabled_ui(!main_modal, |ui| self.draw_popped_pane(ui, pane, env));
            return;
        }
        rot_app::rot_set_clipboard_key_routing(&ctx, false);
        crate::focus::track_focus(&ctx);
        if ctx.input(|input| input.viewport().close_requested()) {
            if component_field::needs_resolution_before_close(&ctx) {
                // The window stays until the edit is applied or cancelled.
                self.error = Some(Text::FinishPendingEditBeforeClose.plain().into());
            } else {
                self.dock_in(pane);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                return;
            }
        }
        let size = ctx.viewport_rect().size();
        let position = ctx.input(|input| input.viewport().outer_rect.map(|rect| rect.min));
        if let Some(popped) = self.popped.get_mut(pane) {
            if popped.size != size || popped.position != position {
                popped.size = size;
                popped.position = position;
                self.popped.moved_at = Some(ctx.input(|input| input.time));
            }
        }
        let focused = ctx.input(|input| input.focused);
        let env = PaneEnv {
            blocked,
            popup_was_open: egui::Popup::is_any_open(&ctx),
            escape_pressed: ctx.input(|input| input.key_pressed(egui::Key::Escape)),
            ..env
        };
        // The same shortcuts, and the same command path, as the main window.
        let shortcuts_blocked = blocked
            || env.asset_dialog
            || env.transform_active
            || self.project_settings.is_some()
            || self.runtime.input_owned()
            || self.palette.is_some();
        if !shortcuts_blocked && pane == Pane::Console {
            self.console.search_shortcut(&ctx);
        }
        if !blocked && !env.asset_dialog && pane == Pane::FrameDebugger {
            self.frame_debugger.handle_keys(&ctx);
        }
        let object_clipboard = self.object_clipboard_shortcuts(&ctx, shortcuts_blocked);
        let action = self
            .focused_panel_history(&ctx, shortcuts_blocked)
            .or_else(|| {
                self.workspace
                    .component_shortcuts(&ctx, shortcuts_blocked, object_clipboard)
            });
        // Panel moves, Maximize and Pop Out act on the main window's dock.
        if let Some(action) = action.filter(|action| {
            !matches!(
                action,
                Action::NextPanel
                    | Action::PreviousPanel
                    | Action::MaximizePanel
                    | Action::PopOutPanel
            )
        }) {
            self.command_from_ui(&ctx, action);
        }
        self.editor_script_shortcuts(&ctx, shortcuts_blocked);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(editor_theme::colors(ui).surface))
            .show(ui, |ui| {
                ui.add_enabled_ui(!main_modal, |ui| self.draw_popped_pane(ui, pane, env));
            });
        input.focused |= focused;
        input.field_pending |= component_field::needs_resolution_before_close(&ctx);
        input.owns_input |= component_field::owns_input(&ctx);
        if input.field.is_none() {
            input.field = self.unfinished_field(&ctx);
        }
        let route_clipboard_keys = focused
            && !shortcuts_blocked
            && !egui::Popup::is_any_open(&ctx)
            && (self.workspace.capturing_shortcut()
                || self.object_clipboard_shortcuts(&ctx, shortcuts_blocked));
        rot_app::rot_set_clipboard_key_routing(&ctx, route_clipboard_keys);
    }

    fn draw_popped_pane(&mut self, ui: &mut egui::Ui, pane: Pane, env: PaneEnv) {
        if pane == Pane::Hierarchy {
            // Object Copy and Paste follow the Hierarchy into its window.
            self.hierarchy_clipboard_focus = None;
        }
        let draw = PaneDraw {
            palette: editor_theme::colors(ui),
            env,
            draw_viewport: false,
            #[cfg(any(target_os = "linux", windows))]
            agent_listening: false,
            viewport_ai: None,
        };
        // The Inspector's camera preview paints through the main window.
        let camera_preview = std::mem::replace(&mut self.draw_camera_preview, false);
        self.draw_pane(ui, pane, draw);
        self.draw_camera_preview = camera_preview;
    }
}
