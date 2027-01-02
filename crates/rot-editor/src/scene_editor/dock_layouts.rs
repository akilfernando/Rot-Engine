//! Maximize one pane (Shift+Space) and named layouts saved in `layout.json`
//! (P5B-168). A child of `component_dock`, which owns the trees and the file.
//!
//! A maximized pane is drawn from a copy of the dock with every other pane
//! hidden. The copy keeps the dock's tile ids, so the pane's widgets keep
//! their egui ids: scroll positions and keyboard focus survive maximize and
//! restore. The dock itself is untouched and nothing is written.
use super::*;
use crate::ui_kit as kit;

/// The most saved layouts `layout.json` keeps.
pub(super) const MAX_SAVED_LAYOUTS: usize = 16;
/// The longest layout name, in characters.
const MAX_NAME_CHARS: usize = 40;

/// A layout saved with Save Layout As.
#[derive(Clone)]
pub(in crate::scene_editor) struct NamedLayout {
    pub(super) name: String,
    pub(super) tree: Tree<Pane>,
}

#[derive(Default)]
pub(in crate::scene_editor) struct DockLayouts {
    /// The pane filling the dock. Never saved.
    maximized: Option<Pane>,
    /// The drawn copy of the dock while `maximized` is set.
    pub(super) tree: Option<Tree<Pane>>,
    /// The pane the pointer or keyboard focus was last in, for the Window
    /// menu's Maximize, whose click is over the menu.
    pub(super) recent: Option<Pane>,
    /// In the order they were first saved.
    pub(super) saved: Vec<NamedLayout>,
    pub(super) dialog: Option<SaveLayoutDialog>,
}

#[derive(Default)]
pub(super) struct SaveLayoutDialog {
    name: String,
    focused: bool,
    pub(super) error: Option<Text>,
}

impl DockLayouts {
    /// The maximized pane, if `tree` has it.
    pub(super) fn maximized(&self, tree: &Tree<Pane>) -> Option<Pane> {
        self.maximized.filter(|pane| tile_of(tree, *pane).is_some())
    }

    pub(super) fn maximized_pane(&self) -> Option<Pane> {
        self.maximized
    }

    pub(super) fn clear_maximized(&mut self) {
        self.maximized = None;
        self.tree = None;
    }

    /// The copy to draw for `pane`, made from `tree` the first time.
    pub(super) fn take_tree(&mut self, tree: &Tree<Pane>, pane: Pane) -> Tree<Pane> {
        self.tree.take().unwrap_or_else(|| {
            let mut copy = tree.clone();
            let panes: Vec<(TileId, bool)> = copy
                .tiles
                .iter()
                .filter_map(|(id, tile)| match tile {
                    Tile::Pane(found) => Some((*id, *found == pane)),
                    Tile::Container(_) => None,
                })
                .collect();
            // A container whose children are all hidden takes no space.
            for (id, keep) in panes {
                copy.set_visible(id, keep);
            }
            activate_view(&mut copy, pane);
            copy
        })
    }

    pub(super) fn put_tree(&mut self, tree: Tree<Pane>) {
        if self.maximized.is_some() {
            self.tree = Some(tree);
        }
    }

    /// `layout.json` was read again: a maximize does not outlive it.
    pub(super) fn loaded(&mut self, saved: Vec<NamedLayout>) {
        self.clear_maximized();
        self.saved = saved;
    }
}

/// Whether `pane` is drawn: the maximized pane alone, Game alone while
/// Maximize on Play holds, otherwise the front tab of a shown dock.
pub(super) fn shown_pane(
    tree: &Tree<Pane>,
    manual: Option<Pane>,
    play_maximized: bool,
    pane: Pane,
) -> bool {
    match manual {
        Some(maximized) => maximized == pane,
        None if play_maximized => pane == Pane::Game,
        None => view_visible(tree, pane),
    }
}

/// The trimmed name, or why it cannot be used.
pub(super) fn layout_name(name: &str) -> Result<&str, Text> {
    let name = name.trim();
    match name.chars().count() {
        0 => Err(Text::LayoutNameEmpty),
        count if count > MAX_NAME_CHARS => Err(Text::LayoutNameTooLong),
        _ => Ok(name),
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The `custom` list of `layout.json` and how many entries were dropped as
/// damaged: unreadable, missing a panel, badly named, repeated or past the
/// limit.
pub(super) fn read_saved(value: &serde_json::Value) -> (Vec<NamedLayout>, usize) {
    let Some(entries) = value.as_array() else {
        return (Vec::new(), usize::from(!value.is_null()));
    };
    let mut saved: Vec<NamedLayout> = Vec::new();
    let mut damaged = 0;
    for entry in entries {
        let name = entry["name"]
            .as_str()
            .filter(|name| layout_name(name) == Ok(*name))
            .filter(|name| !saved.iter().any(|layout| same_name(&layout.name, name)));
        match (name, repair_tree(&entry["tree"])) {
            (Some(name), Some(tree)) if saved.len() < MAX_SAVED_LAYOUTS => {
                saved.push(NamedLayout {
                    name: name.to_owned(),
                    tree,
                })
            }
            _ => damaged += 1,
        }
    }
    (saved, damaged)
}

/// The front pane of the dock containing `point`; a dock's tab strip
/// counts as part of it.
fn pane_at(tree: &Tree<Pane>, point: egui::Pos2) -> Option<Pane> {
    tree.active_tiles().into_iter().find_map(|tile| {
        let Some(Tile::Pane(pane)) = tree.tiles.get(tile) else {
            return None;
        };
        let dock = tree.tiles.parent_of(tile).unwrap_or(tile);
        (tree.is_visible(tile) && tree.tiles.rect(dock)?.contains(point)).then_some(*pane)
    })
}

impl ComponentWorkspace {
    pub(in super::super) fn maximize_pane(&mut self, pane: Pane) {
        if self.defer_dock(DockRequest::Maximize(pane)) {
            return;
        }
        self.ensure_dock();
        let Some(tree) = &self.dock else {
            return;
        };
        if tile_of(tree, pane).is_some_and(|tile| tree.is_visible(tile)) {
            self.dock_layouts.maximized = Some(pane);
            self.dock_layouts.tree = None;
        }
    }

    pub(in super::super) fn restore_pane(&mut self) {
        if self.defer_dock(DockRequest::Restore) {
            return;
        }
        self.dock_layouts.clear_maximized();
    }

    /// Maximize Panel: restore a maximized pane, otherwise maximize the pane
    /// under the pointer, else the one with keyboard focus, else the last one
    /// used, else the focused view.
    pub(in crate::scene_editor) fn toggle_maximize(&mut self, ctx: Option<&egui::Context>) {
        if self.dock_layouts.maximized.is_some() {
            self.restore_pane();
            return;
        }
        self.ensure_dock();
        let Some(tree) = &self.dock else {
            return;
        };
        let target = ctx
            .and_then(|ctx| self.pane_in_use(ctx, true))
            .or(self.dock_layouts.recent)
            .unwrap_or_else(|| focused_view(tree, self.focused_view, self.views.used));
        self.maximize_pane(target);
    }

    /// The tree drawn this frame.
    pub(super) fn drawn_tree(&self) -> Option<&Tree<Pane>> {
        let tree = self.dock.as_ref()?;
        Some(if self.dock_layouts.maximized(tree).is_some() {
            self.dock_layouts.tree.as_ref().unwrap_or(tree)
        } else if self.game_should_maximize(tree) {
            self.game_view.maximized.as_ref().unwrap_or(tree)
        } else {
            tree
        })
    }

    /// Drawn this frame, in the dock or in its own window.
    pub(in super::super) fn pane_drawn(&self, pane: Pane) -> bool {
        if self.popped.contains(pane) {
            return true;
        }
        self.dock.as_ref().is_some_and(|tree| {
            shown_pane(
                tree,
                self.dock_layouts.maximized(tree),
                self.game_should_maximize(tree),
                pane,
            )
        })
    }

    /// Not drawn only because the docked Game view is maximized over it.
    pub(in super::super) fn covered_by_game(&self, pane: Pane) -> bool {
        if self.popped.contains(Pane::Game) || self.popped.contains(pane) {
            return false;
        }
        self.dock.as_ref().is_some_and(|tree| {
            let game = match self.dock_layouts.maximized(tree) {
                Some(maximized) => maximized == Pane::Game,
                None => self.game_should_maximize(tree),
            };
            game && shown_pane(tree, None, false, pane)
        })
    }

    /// The docked pane drawn at `point`, its tab bar included.
    pub(in super::super) fn pane_at(&self, point: egui::Pos2) -> Option<Pane> {
        pane_at(self.drawn_tree()?, point)
    }

    /// The pane under the pointer, else (with `focus`) the one holding
    /// keyboard focus. Popups, menus and dialogs are not part of any pane.
    /// Reading the focused widget's response registers it with egui, so
    /// only a command does that, never the per-frame pass.
    pub(super) fn pane_in_use(&self, ctx: &egui::Context, focus: bool) -> Option<Pane> {
        let tree = self.drawn_tree()?;
        let on_dock = |layer: Option<egui::LayerId>| {
            layer.is_none_or(|layer| layer.order == egui::Order::Background)
        };
        ctx.input(|input| input.pointer.hover_pos())
            .filter(|pos| on_dock(ctx.layer_id_at(*pos)))
            .and_then(|pos| pane_at(tree, pos))
            .or_else(|| {
                if !focus {
                    return None;
                }
                let focused = ctx
                    .memory(|memory| memory.focused())
                    .and_then(|id| ctx.read_response(id))?;
                on_dock(Some(focused.layer_id))
                    .then(|| pane_at(tree, focused.rect.center()))
                    .flatten()
            })
    }

    /// End of `dock_ui`: remember the pane in use for the Window menu.
    pub(super) fn dock_layouts_frame(&mut self, ctx: &egui::Context) {
        if !egui::Popup::is_any_open(ctx) {
            if let Some(pane) = self.pane_in_use(ctx, false) {
                self.dock_layouts.recent = Some(pane);
            }
        }
    }

    /// Maximize or Restore with the Maximize Panel shortcut; true when chosen.
    pub(in crate::scene_editor) fn maximize_menu_item(&self, ui: &mut egui::Ui) -> bool {
        let label = if self.dock_layouts.maximized.is_some() {
            Text::RestorePanel
        } else {
            Text::MaximizePanelItem
        };
        let clicked = ui
            .add(
                egui::Button::new(label.plain())
                    .shortcut_text(self.workspace.shortcut_hint(Action::MaximizePanel)),
            )
            .clicked();
        if clicked {
            ui.close();
        }
        clicked
    }

    /// A tab's secondary-click menu.
    pub(super) fn tab_menu(&mut self, ui: &mut egui::Ui, pane: Pane) {
        if self.maximize_menu_item(ui) {
            if self.dock_layouts.maximized.is_some() {
                self.restore_pane();
            } else {
                self.maximize_pane(pane);
            }
        }
        if self.pop_out_menu_item(ui, Some(pane)) {
            self.pop_out(pane);
        }
    }

    /// Apply a saved layout to the active layout, as if arranged by hand,
    /// so width switching and the two built-in layouts keep working.
    pub(super) fn apply_saved_layout(&mut self, index: usize) {
        if self.defer_dock(DockRequest::ApplySaved(index)) {
            return;
        }
        self.ensure_dock();
        let Some(saved) = self.dock_layouts.saved.get(index) else {
            return;
        };
        let mut tree = saved.tree.clone();
        self.dock_layouts.clear_maximized();
        if let Some(current) = &self.dock {
            if let Some(root) = tree.root {
                tree = Tree::new(current.id(), root, tree.tiles);
            }
            if self.runtime.in_play_mode() {
                activate_view(
                    &mut tree,
                    focused_view(current, self.focused_view, self.views.used),
                );
            }
        }
        // Popped-out panes stay in their windows.
        self.dock_popped_views(&mut tree);
        self.popped.hide_in(&mut tree);
        self.dock = Some(tree);
        self.dock_dirty = true;
    }

    /// Save the dock under `name`; an existing name, ignoring case, is
    /// replaced. Written at once, even while a pane is maximized.
    pub(super) fn save_named_layout(&mut self, name: &str) -> Result<(), Text> {
        let name = layout_name(name)?;
        self.ensure_dock();
        let Some(current) = &self.dock else {
            return Ok(());
        };
        let mut tree = current.clone();
        // A Play tab switch is not part of the arrangement.
        if let Some(pane) = self.game_view.before_play {
            activate_view(&mut tree, pane);
        }
        // A popped-out pane is saved where it docks.
        self.popped.show_in(&mut tree);
        let layout = NamedLayout {
            name: name.to_owned(),
            tree,
        };
        let saved = &mut self.dock_layouts.saved;
        match saved
            .iter()
            .position(|layout| same_name(&layout.name, name))
        {
            Some(index) => saved[index] = layout,
            None if saved.len() >= MAX_SAVED_LAYOUTS => return Err(Text::LayoutLimit),
            None => saved.push(layout),
        }
        self.write_layout();
        Ok(())
    }

    pub(super) fn delete_saved_layout(&mut self, index: usize) {
        if index < self.dock_layouts.saved.len() {
            self.dock_layouts.saved.remove(index);
            self.write_layout();
        }
    }

    /// Layout → Delete Layout: one item per saved layout.
    pub(super) fn delete_layout_menu(&self, ui: &mut egui::Ui) -> Option<usize> {
        let mut chosen = None;
        ui.add_enabled_ui(!self.dock_layouts.saved.is_empty(), |ui| {
            ui.menu_button(Text::DeleteLayout.plain(), |ui| {
                for (index, layout) in self.dock_layouts.saved.iter().enumerate() {
                    if ui.button(&layout.name).clicked() {
                        chosen = Some(index);
                        ui.close();
                    }
                }
            });
        });
        chosen
    }

    pub(in crate::scene_editor) fn begin_save_layout(&mut self) {
        self.dock_layouts.dialog = Some(SaveLayoutDialog::default());
    }

    pub(in crate::scene_editor) fn save_layout_open(&self) -> bool {
        self.dock_layouts.dialog.is_some()
    }

    /// The Save Layout dialog: a name, Cancel and Save. Enter saves and
    /// Escape cancels.
    /// `escape` is this frame's Escape press, read before the panels could
    /// take it.
    pub(in crate::scene_editor) fn show_save_layout(&mut self, ctx: &egui::Context, escape: bool) {
        let Some(mut dialog) = self.dock_layouts.dialog.take() else {
            return;
        };
        let response = egui::Modal::new(egui::Id::unique("rot_save_layout"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(360.0));
                kit::dialog_heading(ui, Text::SaveLayoutTitle.plain());
                let label = ui.label(Text::LayoutName.plain());
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut dialog.name)
                            .desired_width(f32::INFINITY)
                            .char_limit(MAX_NAME_CHARS * 2),
                    )
                    .labelled_by(label.id);
                if !dialog.focused {
                    edit.request_focus();
                    dialog.focused = true;
                }
                if edit.changed() {
                    dialog.error = None;
                }
                if let Some(error) = dialog.error {
                    ui.colored_label(editor_theme::colors(ui).error, error.plain());
                }
                let enter = (edit.has_focus() || edit.lost_focus())
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                let cancel = Text::ComponentCancel.plain();
                let save = Text::LabelSave.plain();
                kit::dialog_footer(ui, &[cancel, save], |ui| {
                    let cancel = kit::button(ui, cancel).clicked();
                    let save = kit::primary_button(ui, save).clicked();
                    (cancel, save || enter)
                })
            });
        let (cancel, save) = response.inner;
        if cancel
            || response.is_top_modal
                && (escape
                    || ctx.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    }))
        {
            return;
        }
        if save {
            match self.save_named_layout(&dialog.name) {
                Ok(()) => return,
                Err(error) => {
                    // Enter left the field; put the caret back for a new name.
                    dialog.error = Some(error);
                    dialog.focused = false;
                }
            }
        }
        self.dock_layouts.dialog = Some(dialog);
    }
}
