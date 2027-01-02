//! Rename, Duplicate and Delete act on the pane in use: the objects from the
//! Hierarchy and the Scene, the asset from Assets. The shortcuts, the Edit
//! menu and the command palette all ask here.
use super::component_dock::Pane;
use super::ComponentWorkspace;
use crate::strings::Text;
use crate::workspace::{Action, AssetKeys};
use eframe::egui;

/// What the pane in use edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum EditTarget {
    #[default]
    Objects,
    Assets,
    /// A pane with neither, such as the Inspector.
    Other,
}

impl EditTarget {
    fn of(pane: Pane) -> Self {
        match pane {
            Pane::Assets => Self::Assets,
            Pane::Hierarchy | Pane::Scene | Pane::Scene2 | Pane::Scene3 | Pane::Scene4 => {
                Self::Objects
            }
            _ => Self::Other,
        }
    }
}

impl ComponentWorkspace {
    /// Notice which pane a press or the keyboard focus is in. Call at the
    /// start of a window's frame, before its shortcuts; `window` is the pane
    /// a popped-out window shows. Menus, toolbars and dialogs belong to no
    /// pane and change nothing, so the Edit menu finds the pane, and the
    /// outlined asset, left for it.
    pub(super) fn note_edit_target(&mut self, ctx: &egui::Context, window: Option<Pane>) {
        let (active, pressed, pointer) = ctx.input(|input| {
            let pressed = input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos, pressed: true, ..
                } => Some(*pos),
                _ => None,
            });
            let pointer = input.pointer.any_down() || input.pointer.any_released();
            (input.focused, pressed, pointer)
        });
        if !active || ctx.memory(egui::Memory::top_modal_layer).is_some() {
            return;
        }
        let focused = ctx.memory(egui::Memory::focused);
        let place = match pressed {
            Some(pos) => Some((ctx.layer_id_at(pos), pos)),
            None => focused.and_then(|id| {
                // `read_response` would register the widget again.
                ctx.viewport(|viewport| {
                    let widget = viewport.prev_pass.widgets.get(id)?;
                    Some((Some(widget.layer_id), widget.interact_rect.center()))
                })
            }),
        };
        let pane = place
            .filter(|(layer, _)| layer.is_none_or(|layer| layer.order == egui::Order::Background))
            .and_then(|(_, pos)| window.or_else(|| self.pane_at(pos)));
        if let Some(pane) = pane {
            self.edit_target = EditTarget::of(pane);
        }
        // Only the window that draws Assets knows where its focus went.
        let draws_assets = match window {
            Some(window) => window == Pane::Assets,
            None => !self.popped.contains(Pane::Assets),
        };
        // A press on a menu takes the focus before the menu opens.
        let borrowed = pointer || egui::Popup::is_any_open(ctx) || self.palette.is_some();
        // A tile that keeps its focus through a press is noted again when drawn.
        let left = if pane.is_some() {
            pressed.is_some() || !self.asset_browser.focused_tile_is(ctx)
        } else {
            !borrowed && !self.asset_browser.focused_tile_is(ctx)
        };
        if draws_assets && left {
            self.asset_browser.forget_focused_tile();
        }
    }

    /// Objects become the selection: no asset is, and the edit keys are theirs.
    pub(super) fn leave_assets(&mut self) {
        self.asset_browser.selected = None;
        self.edit_target = EditTarget::Objects;
    }

    /// Assets is not drawn: its asset no longer takes the edit keys.
    pub(super) fn assets_hidden(&mut self) {
        self.asset_browser.hide();
        if self.edit_target == EditTarget::Assets {
            self.edit_target = EditTarget::Other;
        }
    }

    /// The configured keys, for the menus of an asset.
    pub(super) fn set_asset_shortcuts(&mut self) {
        self.asset_browser.file_shortcuts = [Action::Rename, Action::Duplicate, Action::Delete]
            .map(|action| self.workspace.shortcut_hint(action));
    }

    /// Which keys the asset may take in this window.
    pub(super) fn asset_keys(&self, ctx: &egui::Context) -> AssetKeys {
        if self.edit_target != EditTarget::Assets {
            AssetKeys::None
        } else if self.asset_browser.focused_tile_is(ctx) {
            AssetKeys::Tile
        } else {
            AssetKeys::Pane
        }
    }

    /// Why Rename, Duplicate or Delete can't act, or whether an asset takes
    /// it. `None`: the command is for the objects.
    fn asset_edit(&self, action: Action) -> Option<Result<(), Text>> {
        if !matches!(action, Action::Rename | Action::Duplicate | Action::Delete) {
            return None;
        }
        match self.edit_target {
            EditTarget::Objects => None,
            EditTarget::Assets => Some(self.asset_browser.file_command_refusal(action)),
            EditTarget::Other if self.asset_browser.has_several() => {
                Some(Err(Text::AssetsSelectedNoCommand))
            }
            // The Inspector shows the asset, so the objects are not meant.
            EditTarget::Other => self
                .asset_browser
                .selected
                .is_some()
                .then_some(Err(Text::AssetCommandChoose)),
        }
    }

    /// Run `action` on the asset in use. True when it is not for the
    /// objects, also when it was refused.
    pub(super) fn command_for_asset(&mut self, action: Action) -> bool {
        match self.asset_edit(action) {
            None => false,
            Some(result) => {
                self.error = result.err().map(|why| why.plain().into());
                if self.error.is_none() {
                    self.asset_browser.queue_file_command(action);
                }
                true
            }
        }
    }

    /// Whether the palette offers `action` where the asset decides it.
    pub(super) fn asset_edit_enabled(&self, action: Action) -> Option<bool> {
        self.asset_edit(action).map(|result| result.is_ok())
    }

    /// An Edit menu item for the pane in use; `objects` is whether the
    /// objects can take it.
    pub(super) fn edit_menu_action(&mut self, ui: &mut egui::Ui, action: Action, objects: bool) {
        let asset = self.asset_edit(action);
        let enabled = asset.map_or(objects, |result| result.is_ok());
        let item = ui.add_enabled_ui(enabled, |ui| self.menu_action(ui, action));
        if let Some(Err(why)) = asset {
            item.response.on_disabled_hover_text(why.plain());
        }
    }
}
