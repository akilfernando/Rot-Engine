//! The panes of several Scene views (P5B-298). A child of `component_dock`,
//! which owns the trees and the file.
//!
//! The first Scene view is a pane like the others: closing it hides its tab.
//! The second to fourth are in the dock only while they are open, and
//! `layout.json` keeps them beside the layouts, under `views`: an editor
//! that does not know them reads the layouts without them.
use super::*;
use crate::scene_editor::component_workspace::scene_views::COUNT;

impl Pane {
    /// The Scene views' panes, by number.
    pub(in crate::scene_editor) const SCENES: [Self; COUNT] =
        [Self::Scene, Self::Scene2, Self::Scene3, Self::Scene4];

    /// The number of the Scene view this pane shows.
    pub(in crate::scene_editor) fn scene_view(self) -> Option<usize> {
        Self::SCENES.iter().position(|pane| *pane == self)
    }

    /// A pane that is in the dock only while it is open.
    pub(super) fn opens_on_request(self) -> bool {
        self.scene_view().is_some_and(|slot| slot > 0)
    }
}

/// Take a second to fourth Scene view out of `tree`. Its room goes to the
/// dock before it, which is the one it was split from.
pub(super) fn remove_view(tree: &mut Tree<Pane>, pane: Pane) {
    let Some(mut gone) = tile_of(tree, pane) else {
        return;
    };
    // A dock or split that holds nothing else goes with it.
    while let Some(parent) = tree.tiles.parent_of(gone) {
        let Some(Tile::Container(container)) = tree.tiles.get_mut(parent) else {
            break;
        };
        if container.num_children() > 1 {
            if let Container::Linear(split) = container {
                let at = split.children.iter().position(|child| *child == gone);
                let at = at.expect("a child of its parent");
                let heir = split.children[if at == 0 { 1 } else { at - 1 }];
                split.shares[heir] += split.shares[gone];
            }
            break;
        }
        gone = parent;
    }
    tree.remove_recursively(gone);
}

fn has_views(tree: &Tree<Pane>) -> bool {
    Pane::SCENES[1..]
        .iter()
        .any(|pane| tile_of(tree, *pane).is_some())
}

/// `tree` as an editor with one Scene view knows it.
pub(super) fn without_views(tree: &Tree<Pane>) -> Tree<Pane> {
    let mut tree = tree.clone();
    if has_views(&tree) {
        for pane in &Pane::SCENES[1..] {
            remove_view(&mut tree, *pane);
        }
        tree.simplify(&SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        });
    }
    tree
}

/// Put `new` beside `old` in `tree`, in a split of its own.
fn split_beside(
    tree: &mut Tree<Pane>,
    old: TileId,
    split: impl FnOnce(&mut Tiles<Pane>) -> TileId,
) {
    let parent = tree.tiles.parent_of(old);
    let split = split(&mut tree.tiles);
    match parent.and_then(|id| tree.tiles.get_mut(id)) {
        Some(Tile::Container(container)) => {
            let _ = container.replace_child(old, split);
        }
        _ => tree.root = Some(split),
    }
}

/// The dock a pane's tab is in, or the pane itself.
fn dock_of(tree: &Tree<Pane>, pane: Pane) -> Option<TileId> {
    let tile = tile_of(tree, pane)?;
    Some(match tree.tiles.parent_of(tile) {
        Some(parent)
            if matches!(
                tree.tiles.get(parent),
                Some(Tile::Container(Container::Tabs(_)))
            ) =>
        {
            parent
        }
        _ => tile,
    })
}

/// Open `pane` in a dock of its own beside `beside`, along the longer side.
pub(super) fn insert_view(tree: &mut Tree<Pane>, pane: Pane, beside: Pane) {
    if tile_of(tree, pane).is_some() {
        return;
    }
    let Some(dock) = dock_of(tree, beside).or_else(|| dock_of(tree, Pane::Scene)) else {
        return;
    };
    let tall = tree
        .tiles
        .rect(dock)
        .is_some_and(|rect| rect.height() > rect.width());
    let tile = tree.tiles.insert_pane(pane);
    let new = tree.tiles.insert_tab_tile(vec![tile]);
    split_beside(tree, dock, |tiles| {
        let children = vec![dock, new];
        if tall {
            tiles.insert_vertical_tile(children)
        } else {
            tiles.insert_horizontal_tile(children)
        }
    });
}

/// Top and the first view over Front and Right, in the first view's place.
fn arrange_four(tree: &mut Tree<Pane>) {
    for pane in &Pane::SCENES[1..] {
        remove_view(tree, *pane);
    }
    let Some(dock) = dock_of(tree, Pane::Scene) else {
        return;
    };
    split_beside(tree, dock, |tiles| {
        let [top, front, side] = [Pane::Scene2, Pane::Scene3, Pane::Scene4].map(|pane| {
            let tile = tiles.insert_pane(pane);
            tiles.insert_tab_tile(vec![tile])
        });
        let upper = tiles.insert_horizontal_tile(vec![top, dock]);
        let lower = tiles.insert_horizontal_tile(vec![front, side]);
        tiles.insert_vertical_tile(vec![upper, lower])
    });
}

/// `layout.json`'s `views`: each layout that has more Scene views, whole,
/// and those views' windows.
pub(super) fn views_json(
    layouts: [(LayoutKind, &Tree<Pane>); 2],
    custom: &[NamedLayout],
    popped: &[PoppedPane],
) -> Option<serde_json::Value> {
    let mut trees = serde_json::Map::new();
    for (kind, tree) in layouts {
        if has_views(tree) {
            trees.insert(kind.key().into(), serde_json::to_value(tree).ok()?);
        }
    }
    let custom: Vec<_> = custom
        .iter()
        .filter(|layout| has_views(&layout.tree))
        .map(|layout| serde_json::json!({ "name": layout.name, "tree": layout.tree }))
        .collect();
    (!trees.is_empty() || !custom.is_empty()).then(|| {
        serde_json::json!({
            "layouts": trees,
            "custom": custom,
            "popped": popped_json(popped),
        })
    })
}

/// Put back what `views_json` wrote. A damaged entry leaves its layout with
/// one Scene view.
pub(super) fn read_views(value: &serde_json::Value, saved: &mut SavedLayouts) {
    for (kind, tree) in [
        (LayoutKind::Default, &mut saved.default),
        (LayoutKind::SideBySide, &mut saved.side_by_side),
    ] {
        if let Some(whole) = repair_tree(&value["layouts"][kind.key()]) {
            *tree = whole;
        }
    }
    let (custom, _) = dock_layouts::read_saved(&value["custom"]);
    for layout in custom {
        if let Some(known) = saved
            .custom
            .iter_mut()
            .find(|known| known.name == layout.name)
        {
            known.tree = layout.tree;
        }
    }
    let active = match saved.active {
        LayoutKind::Default => &saved.default,
        LayoutKind::SideBySide => &saved.side_by_side,
    };
    let (popped, _) = read_popped(&value["popped"]);
    saved.popped.extend(
        popped.into_iter().filter(|popped| {
            popped.pane.opens_on_request() && tile_of(active, popped.pane).is_some()
        }),
    );
}

/// The Scene view the commands use if it is shown, else one that is.
pub(super) fn shown_view(used: usize, shown: impl Fn(Pane) -> bool) -> Option<Pane> {
    std::iter::once(Pane::SCENES[used])
        .chain(Pane::SCENES)
        .find(|pane| shown(*pane))
}

impl ComponentWorkspace {
    pub(in crate::scene_editor::component_workspace) fn view_docked(&self, slot: usize) -> bool {
        self.dock
            .as_ref()
            .is_some_and(|tree| tile_of(tree, Pane::SCENES[slot]).is_some())
    }

    pub(in crate::scene_editor::component_workspace) fn extra_view_docked(&self) -> bool {
        self.dock.as_ref().is_some_and(has_views)
    }

    /// The second to fourth Scene views that are open.
    fn extra_views(&self) -> impl Iterator<Item = Pane> + '_ {
        (1..COUNT)
            .filter(|slot| self.view_docked(*slot))
            .map(|slot| Pane::SCENES[slot])
    }

    /// Window → Add Scene View: one more, beside the view in use.
    pub(in crate::scene_editor::component_workspace) fn add_scene_view(&mut self) {
        if self.defer_dock(DockRequest::AddView) {
            return;
        }
        self.ensure_dock();
        let Some(slot) = (1..COUNT).find(|slot| !self.view_docked(*slot)) else {
            self.error = Some(Text::SceneViewLimit.plain().into());
            return;
        };
        self.dock_layouts.clear_maximized();
        let beside = Pane::SCENES[self.views.used];
        let tree = self.dock.as_mut().unwrap();
        insert_view(tree, Pane::SCENES[slot], beside);
        self.show_pane(Pane::SCENES[slot], true);
    }

    /// Four Views is on: all four are open.
    pub(in crate::scene_editor::component_workspace) fn four_views(&self) -> bool {
        self.extra_views().count() == COUNT - 1
    }

    /// Window → Four Views: the first Scene view with Top, Front and Right,
    /// or back to the first alone.
    pub(in crate::scene_editor::component_workspace) fn toggle_four_views(&mut self) {
        if self.defer_dock(DockRequest::FourViews) {
            return;
        }
        self.ensure_dock();
        self.dock_layouts.clear_maximized();
        let close = self.four_views();
        for pane in &Pane::SCENES[1..] {
            self.popped.remove(*pane);
        }
        self.dock_in(Pane::Scene);
        self.show_pane(Pane::Scene, false);
        let tree = self.dock.as_mut().unwrap();
        if close {
            for pane in &Pane::SCENES[1..] {
                remove_view(tree, *pane);
            }
        } else {
            arrange_four(tree);
            self.remember_view_cameras();
            self.start_views_afresh();
        }
        self.dock_dirty = true;
    }

    /// The panes in their own windows need a tile in the dock now drawn.
    pub(super) fn dock_popped_views(&self, tree: &mut Tree<Pane>) {
        for popped in &self.popped.panes {
            if popped.pane.opens_on_request() {
                insert_view(tree, popped.pane, Pane::Scene);
            }
        }
    }

    /// Window: Add Scene View, Four Views, and a check mark for each view
    /// opened beyond the first.
    pub(super) fn scene_view_items(&mut self, ui: &mut egui::Ui) {
        self.ensure_dock();
        let full = self.four_views();
        ui.add_enabled_ui(!full, |ui| self.menu_action(ui, Action::AddSceneView))
            .response
            .on_disabled_hover_text(Text::SceneViewLimit.plain());
        let mut four = full;
        let item = ui
            .checkbox(&mut four, Action::FourViews.label())
            .on_hover_text(Text::FourViewsHint.plain());
        if item.clicked() {
            self.command_from_ui(ui.ctx(), Action::FourViews);
            ui.close();
        }
        let open: Vec<Pane> = self.extra_views().collect();
        for pane in open {
            let mut shown = true;
            if ui.checkbox(&mut shown, pane.title()).clicked() {
                self.hide_pane(pane);
                ui.close();
            }
        }
    }
}
