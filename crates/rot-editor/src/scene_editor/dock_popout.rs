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
    /// When a window last changed size or place: `layout.json` is written
    /// once it settles, not on every frame of a drag.
    moved_at: Option<f64>,
}

impl PoppedPanes {
    pub(super) fn contains(&self, pane: Pane) -> bool {
        self.panes.iter().any(|popped| popped.pane == pane)
    }

    /// Forget `pane`'s window; true when it had one.
    pub(super) fn remove(&mut self, pane: Pane) -> bool {
        let before = self.panes.len();
        self.panes.retain(|popped| popped.pane != pane);
        self.panes.len() != before
    }

    fn get_mut(&mut self, pane: Pane) -> Option<&mut PoppedPane> {
        self.panes.iter_mut().find(|popped| popped.pane == pane)
    }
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
                self.popped_pane_ui(ui, class, pane, env);
            });
        }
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

    /// One popped-out window's pass.
    fn popped_pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        class: egui::ViewportClass,
        pane: Pane,
        env: PaneEnv,
    ) {
        let ctx = ui.ctx().clone();
        // Without native windows the pane is drawn in an egui window.
        let own_window = class == egui::ViewportClass::Immediate;
        if own_window {
            if ctx.input(|input| input.viewport().close_requested()) {
                self.dock_in(pane);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                return;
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
        }
        let palette = editor_theme::colors(ui);
        let draw = PaneDraw {
            palette,
            env,
            draw_viewport: false,
            #[cfg(any(target_os = "linux", windows))]
            agent_listening: false,
            viewport_ai: None,
        };
        // The Inspector's camera preview paints through the main window.
        let camera_preview = std::mem::replace(&mut self.draw_camera_preview, false);
        if own_window {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(palette.surface))
                .show(ui, |ui| self.draw_pane(ui, pane, draw));
        } else {
            self.draw_pane(ui, pane, draw);
        }
        self.draw_camera_preview = camera_preview;
    }
}
