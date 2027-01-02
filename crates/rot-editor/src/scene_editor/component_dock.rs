//! Docked panels (U-01): Hierarchy, Scene, Game, Inspector, Assets and
//! Console are tabs in one `egui_tiles` tree. Ported from the Phase 1 dock
//! (`git show e106408^:crates/rot-editor/src/panels/mod.rs`) onto
//! `ComponentWorkspace`. This module is a child of `component_workspace` so
//! it can reach the editor's private state.
use super::*;
use egui_tiles::{Container, Linear, LinearDir, SimplificationOptions, Tile, TileId, Tiles, Tree};
use std::path::{Path, PathBuf};

#[path = "dock_layouts.rs"]
mod dock_layouts;
pub(super) use dock_layouts::DockLayouts;
use dock_layouts::{shown_pane, NamedLayout};
#[path = "dock_popout.rs"]
mod dock_popout;
pub(super) use dock_popout::PoppedPanes;
use dock_popout::{popped_json, read_popped, PoppedPane};
#[path = "dock_views.rs"]
mod dock_views;
use dock_views::{read_views, remove_view, shown_view, views_json, without_views};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) enum Pane {
    Hierarchy,
    Scene,
    Game,
    Inspector,
    Assets,
    Console,
    ScriptDebugger,
    Profiler,
    FrameDebugger,
    UndoHistory,
    Timeline,
    ScriptPanels,
    AudioMixer,
    Animator,
    BehaviorTree,
    VersionControl,
    Tutorials,
    #[cfg(any(target_os = "linux", windows))]
    Agent,
    /// The second to fourth Scene views, in the dock only while open. The
    /// layouts an older editor reads never name them.
    Scene2,
    Scene3,
    Scene4,
}

impl Pane {
    /// The panes every layout has.
    pub(super) const ALL: [Self; 17 + cfg!(any(target_os = "linux", windows)) as usize] = [
        Self::Hierarchy,
        Self::Scene,
        Self::Game,
        Self::Inspector,
        Self::Assets,
        Self::Console,
        Self::ScriptDebugger,
        Self::Profiler,
        Self::FrameDebugger,
        Self::UndoHistory,
        Self::Timeline,
        Self::ScriptPanels,
        Self::AudioMixer,
        Self::Animator,
        Self::BehaviorTree,
        Self::VersionControl,
        Self::Tutorials,
        #[cfg(any(target_os = "linux", windows))]
        Self::Agent,
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Hierarchy => Text::ComponentHierarchy.plain(),
            Self::Scene => Text::ScenePane.plain(),
            Self::Scene2 => Text::ScenePane2.plain(),
            Self::Scene3 => Text::ScenePane3.plain(),
            Self::Scene4 => Text::ScenePane4.plain(),
            Self::Game => Text::GamePane.plain(),
            Self::Inspector => Text::ComponentInspector.plain(),
            Self::Assets => Text::ComponentAssets.plain(),
            Self::Console => "Console",
            Self::ScriptDebugger => Text::ScriptDebugger.plain(),
            Self::Profiler => Action::ToggleProfiler.label(),
            Self::FrameDebugger => Action::ToggleFrameDebugger.label(),
            Self::Timeline => Text::SequencerTitle.plain(),
            Self::ScriptPanels => Text::ScriptPanelsTitle.plain(),
            Self::AudioMixer => Text::AudioMixerTitle.plain(),
            Self::Animator => Text::AnimatorPaneTitle.plain(),
            Self::BehaviorTree => Text::BehaviorTree.plain(),
            Self::VersionControl => Text::VersionControl.plain(),
            Self::Tutorials => Text::TutorialsTitle.plain(),
            #[cfg(any(target_os = "linux", windows))]
            Self::Agent => Text::AgentPanelTitle.plain(),
            Self::UndoHistory => Action::ToggleUndoHistory.label(),
        }
    }
}

/// Unity's default arrangement: Hierarchy | Scene, Game | Inspector over
/// Assets, Console (UX-STANDARDS section 3).
fn insert_hidden_pane(tree: &mut Tree<Pane>, pane: Pane) {
    if pane == Pane::Tutorials && insert_below_hierarchy(tree, pane) {
        return;
    }
    let parent = [Pane::Console, Pane::Assets, Pane::Scene]
        .into_iter()
        .filter_map(|pane| tree.tiles.parent_of(tile_of(tree, pane)?))
        .find(|parent| {
            matches!(
                tree.tiles.get(*parent),
                Some(Tile::Container(Container::Tabs(_)))
            )
        });
    if let Some(parent) = parent {
        let tile = tree.tiles.insert_pane(pane);
        if let Some(Tile::Container(Container::Tabs(tabs))) = tree.tiles.get_mut(parent) {
            tabs.add_child(tile);
        }
        tree.set_visible(tile, false);
    }
}

/// A hidden panel in a dock of its own under the Hierarchy's. A tutorial's
/// steps use the Hierarchy, the Inspector, Assets and Game, so it may not
/// share a dock with any of them.
fn insert_below_hierarchy(tree: &mut Tree<Pane>, pane: Pane) -> bool {
    let Some(tabs) =
        tile_of(tree, Pane::Hierarchy).and_then(|hierarchy| tree.tiles.parent_of(hierarchy))
    else {
        return false;
    };
    let is_tabs = matches!(
        tree.tiles.get(tabs),
        Some(Tile::Container(Container::Tabs(_)))
    );
    let parent = tree.tiles.parent_of(tabs);
    if !is_tabs || parent.is_none() && tree.root != Some(tabs) {
        return false;
    }
    let tile = tree.tiles.insert_pane(pane);
    let below = tree.tiles.insert_tab_tile(vec![tile]);
    let split = Linear::new_binary(LinearDir::Vertical, [tabs, below], 0.6);
    let split = tree
        .tiles
        .insert_new(Tile::Container(Container::Linear(split)));
    match parent.and_then(|parent| tree.tiles.get_mut(parent)) {
        Some(Tile::Container(container)) => {
            let _ = container.replace_child(tabs, split);
        }
        _ => tree.root = Some(split),
    }
    tree.set_visible(tile, false);
    true
}

pub(super) fn default_tree() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let hierarchy = tiles.insert_pane(Pane::Hierarchy);
    let scene = tiles.insert_pane(Pane::Scene);
    let game = tiles.insert_pane(Pane::Game);
    let inspector = tiles.insert_pane(Pane::Inspector);
    let assets = tiles.insert_pane(Pane::Assets);
    let console = tiles.insert_pane(Pane::Console);
    let left = tiles.insert_tab_tile(vec![hierarchy]);
    let views = tiles.insert_tab_tile(vec![scene, game]);
    let right = tiles.insert_tab_tile(vec![inspector]);
    let bottom = tiles.insert_tab_tile(vec![assets, console]);
    let mut center = Linear::new(LinearDir::Vertical, vec![views, bottom]);
    center.shares.set_share(views, 0.70);
    center.shares.set_share(bottom, 0.30);
    let center = tiles.insert_new(Tile::Container(Container::Linear(center)));
    let mut root = Linear::new(LinearDir::Horizontal, vec![left, center, right]);
    root.shares.set_share(left, 0.1875);
    root.shares.set_share(center, 0.5425);
    root.shares.set_share(right, 0.27);
    let root = tiles.insert_new(Tile::Container(Container::Linear(root)));
    let mut tree = Tree::new(egui::Id::unique("rot_dock"), root, tiles);
    insert_hidden_pane(&mut tree, Pane::ScriptDebugger);
    insert_hidden_pane(&mut tree, Pane::Profiler);
    insert_hidden_pane(&mut tree, Pane::FrameDebugger);
    insert_hidden_pane(&mut tree, Pane::UndoHistory);
    insert_hidden_pane(&mut tree, Pane::Timeline);
    insert_hidden_pane(&mut tree, Pane::ScriptPanels);
    insert_hidden_pane(&mut tree, Pane::AudioMixer);
    insert_hidden_pane(&mut tree, Pane::Animator);
    insert_hidden_pane(&mut tree, Pane::BehaviorTree);
    insert_hidden_pane(&mut tree, Pane::VersionControl);
    insert_hidden_pane(&mut tree, Pane::Tutorials);
    #[cfg(any(target_os = "linux", windows))]
    insert_hidden_pane(&mut tree, Pane::Agent);
    tree
}

/// A dock change asked for while `dock_ui` has the tree out for drawing.
/// Applying it to `self.dock` then would reload `layout.json` into an empty
/// slot and be overwritten when `dock_ui` puts the drawn tree back, so it
/// waits until the tree is back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DockRequest {
    Show(Pane, bool),
    Hide(Pane),
    Toggle(Pane),
    Switch(LayoutKind),
    Reset,
    SplitSceneAndGame,
    Maximize(Pane),
    Restore,
    ApplySaved(usize),
    PopOut(Pane),
    DockIn(Pane),
    AddView,
    FourViews,
}

/// The two layouts. Each keeps its own arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LayoutKind {
    Default,
    SideBySide,
}

impl LayoutKind {
    fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::SideBySide => "side_by_side",
        }
    }
    fn tree(self) -> Tree<Pane> {
        match self {
            Self::Default => default_tree(),
            Self::SideBySide => side_by_side_tree(),
        }
    }
    fn other(self) -> Self {
        match self {
            Self::Default => Self::SideBySide,
            Self::SideBySide => Self::Default,
        }
    }
}

/// Below about 1100 px: the views over Assets on the left, Inspector and
/// Hierarchy sharing one dock on the right.
pub(super) fn side_by_side_tree() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let scene = tiles.insert_pane(Pane::Scene);
    let game = tiles.insert_pane(Pane::Game);
    let assets = tiles.insert_pane(Pane::Assets);
    let console = tiles.insert_pane(Pane::Console);
    let inspector = tiles.insert_pane(Pane::Inspector);
    let hierarchy = tiles.insert_pane(Pane::Hierarchy);
    let views = tiles.insert_tab_tile(vec![scene, game]);
    let bottom = tiles.insert_tab_tile(vec![assets, console]);
    let right = tiles.insert_tab_tile(vec![inspector, hierarchy]);
    let mut left = Linear::new(LinearDir::Vertical, vec![views, bottom]);
    left.shares.set_share(views, 0.62);
    left.shares.set_share(bottom, 0.38);
    let left = tiles.insert_new(Tile::Container(Container::Linear(left)));
    let mut root = Linear::new(LinearDir::Horizontal, vec![left, right]);
    root.shares.set_share(left, 0.64);
    root.shares.set_share(right, 0.36);
    let root = tiles.insert_new(Tile::Container(Container::Linear(root)));
    let mut tree = Tree::new(egui::Id::unique("rot_dock_side_by_side"), root, tiles);
    insert_hidden_pane(&mut tree, Pane::ScriptDebugger);
    insert_hidden_pane(&mut tree, Pane::Profiler);
    insert_hidden_pane(&mut tree, Pane::FrameDebugger);
    insert_hidden_pane(&mut tree, Pane::UndoHistory);
    insert_hidden_pane(&mut tree, Pane::Timeline);
    insert_hidden_pane(&mut tree, Pane::ScriptPanels);
    insert_hidden_pane(&mut tree, Pane::AudioMixer);
    insert_hidden_pane(&mut tree, Pane::Animator);
    insert_hidden_pane(&mut tree, Pane::BehaviorTree);
    insert_hidden_pane(&mut tree, Pane::VersionControl);
    insert_hidden_pane(&mut tree, Pane::Tutorials);
    #[cfg(any(target_os = "linux", windows))]
    insert_hidden_pane(&mut tree, Pane::Agent);
    tree
}

/// What layout.json holds.
pub(super) struct SavedLayouts {
    pub(super) active: LayoutKind,
    pub(super) default: Tree<Pane>,
    pub(super) side_by_side: Tree<Pane>,
    /// Named layouts saved with Save Layout As.
    pub(super) custom: Vec<NamedLayout>,
    /// Panes to reopen in their own windows.
    pub(super) popped: Vec<PoppedPane>,
    /// The file existed and was read.
    pub(super) loaded: bool,
}

/// `layout.json` sits beside the preferences file.
pub(super) fn layout_path(state: Option<&Path>) -> Option<PathBuf> {
    Some(state?.parent()?.join("layout.json"))
}

/// Each pane exactly once, as panes, and more Scene views at most once.
fn complete(tree: &Tree<Pane>) -> bool {
    let count = |pane: &Pane| {
        tree.tiles
            .iter()
            .filter(|(_, tile)| matches!(tile, Tile::Pane(found) if found == pane))
            .count()
    };
    Pane::ALL.iter().all(|pane| count(pane) == 1)
        && Pane::SCENES[1..].iter().all(|pane| count(pane) <= 1)
}

/// The saved layouts, or the defaults with a warning when the file is
/// unreadable or damaged. A missing file is not a problem.
pub(super) fn load_layouts(path: Option<&Path>) -> (SavedLayouts, Option<String>) {
    let fresh = |loaded| SavedLayouts {
        active: LayoutKind::Default,
        default: default_tree(),
        side_by_side: side_by_side_tree(),
        custom: Vec::new(),
        popped: Vec::new(),
        loaded,
    };
    let Some(path) = path else {
        return (fresh(false), None);
    };
    let bytes = match rot_assets::read_regular_file(path, 1024 * 1024) {
        Ok(bytes) => bytes,
        Err(_) if path.symlink_metadata().is_err() => return (fresh(false), None),
        Err(error) => {
            return (
                fresh(false),
                Some(format!(
                    "Couldn't read the panel layout; using the default. {error}"
                )),
            )
        }
    };
    let value = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .filter(|value| value["format"] == "rot-editor-layout" && value["version"] == 1);
    let tree = |kind: LayoutKind| {
        value
            .as_ref()
            .and_then(|value| repair_tree(&value["layouts"][kind.key()]))
    };
    let (custom, damaged) = value
        .as_ref()
        .map(|value| dock_layouts::read_saved(&value["custom"]))
        .unwrap_or_default();
    let (popped, popped_damaged) = value
        .as_ref()
        .map(|value| read_popped(&value["popped"]))
        .unwrap_or_default();
    // One warning for the whole file.
    let custom_warning = [
        (damaged > 0).then(|| {
            Text::LayoutSavedDamaged
                .plain()
                .replace("{count}", &damaged.to_string())
        }),
        (popped_damaged > 0).then(|| {
            Text::PopOutDamaged
                .plain()
                .replace("{count}", &popped_damaged.to_string())
        }),
    ]
    .into_iter()
    .flatten()
    .reduce(|first, second| format!("{first} {second}"));
    let Some(default) = tree(LayoutKind::Default) else {
        let warning = "The saved panel layout is damaged; using the default layout.";
        return (
            SavedLayouts {
                custom,
                popped,
                ..fresh(false)
            },
            Some(match custom_warning {
                Some(custom) => format!("{warning} {custom}"),
                None => warning.into(),
            }),
        );
    };
    let active = match value.as_ref().map(|value| value["active"].clone()) {
        Some(serde_json::Value::String(name)) if name == "side_by_side" => LayoutKind::SideBySide,
        _ => LayoutKind::Default,
    };
    let mut saved = SavedLayouts {
        active,
        default,
        side_by_side: tree(LayoutKind::SideBySide).unwrap_or_else(side_by_side_tree),
        custom,
        popped,
        loaded: true,
    };
    if let Some(value) = &value {
        read_views(&value["views"], &mut saved);
    }
    (saved, custom_warning)
}

/// A saved tree with any optional panel it lacks inserted hidden, or
/// `None` when it is unreadable or lacks a panel.
fn repair_tree(value: &serde_json::Value) -> Option<Tree<Pane>> {
    serde_json::from_value::<Tree<Pane>>(value.clone())
        .ok()
        .map(|mut tree| {
            for pane in [
                Pane::ScriptDebugger,
                Pane::Profiler,
                Pane::FrameDebugger,
                Pane::UndoHistory,
                Pane::Timeline,
                Pane::ScriptPanels,
                Pane::AudioMixer,
                Pane::Animator,
                Pane::BehaviorTree,
                Pane::VersionControl,
                Pane::Tutorials,
                #[cfg(any(target_os = "linux", windows))]
                Pane::Agent,
            ] {
                if tile_of(&tree, pane).is_none() {
                    insert_hidden_pane(&mut tree, pane);
                }
            }
            tree
        })
        .filter(complete)
}

/// Write both layouts by temporary file and rename. Popped-out panes are
/// docked in the trees, so an editor that ignores `popped` docks them.
fn save_layouts(
    path: &Path,
    active: LayoutKind,
    default: &Tree<Pane>,
    side_by_side: &Tree<Pane>,
    custom: &[NamedLayout],
    popped: &[PoppedPane],
) -> std::io::Result<()> {
    let mut value = serde_json::json!({
        "format": "rot-editor-layout",
        "version": 1,
        "active": active.key(),
        "layouts": {
            "default": without_views(default),
            "side_by_side": without_views(side_by_side),
        },
    });
    let (view_windows, popped): (Vec<_>, Vec<_>) = popped
        .iter()
        .cloned()
        .partition(|popped| popped.pane.opens_on_request());
    // Older editors read by key and ignore these.
    if !custom.is_empty() {
        value["custom"] = custom
            .iter()
            .map(|layout| serde_json::json!({ "name": layout.name, "tree": without_views(&layout.tree) }))
            .collect();
    }
    if !popped.is_empty() {
        value["popped"] = popped_json(&popped);
    }
    if let Some(views) = views_json(
        [
            (LayoutKind::Default, default),
            (LayoutKind::SideBySide, side_by_side),
        ],
        custom,
        &view_windows,
    ) {
        value["views"] = views;
    }
    let bytes = serde_json::to_vec_pretty(&value)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path)
}

fn tile_of(tree: &Tree<Pane>, pane: Pane) -> Option<TileId> {
    tree.tiles.find_pane(&pane)
}

fn view_visible(tree: &Tree<Pane>, pane: Pane) -> bool {
    tile_of(tree, pane).is_some_and(|id| tree.is_visible(id) && tree.active_tiles().contains(&id))
}

/// Game or a Scene view: the one `preferred` names if it is shown. `used` is
/// the Scene view in use.
fn focused_view(tree: &Tree<Pane>, preferred: rot_render::ViewKey, used: usize) -> Pane {
    let scene = shown_view(used, |pane| view_visible(tree, pane));
    if view_visible(tree, Pane::Game) && (preferred == rot_render::ViewKey::Game || scene.is_none())
    {
        Pane::Game
    } else {
        scene.unwrap_or(Pane::Scene)
    }
}

fn activate_view(tree: &mut Tree<Pane>, pane: Pane) {
    if let Some(tile) = tile_of(tree, pane) {
        tree.make_active(|id, _| id == tile);
    }
}

fn maximized_game_tree() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let scene = tiles.insert_pane(Pane::Scene);
    let game = tiles.insert_pane(Pane::Game);
    let root = tiles.insert_tab_tile(vec![scene, game]);
    let mut tree = Tree::new(egui::Id::unique("rot_maximized_game"), root, tiles);
    activate_view(&mut tree, Pane::Game);
    tree
}

/// Frame-wide state the panels need, gathered at the top of `show_workspace`.
#[derive(Clone, Copy)]
pub(super) struct PaneEnv {
    pub(super) blocked: bool,
    pub(super) transform_active: bool,
    pub(super) popup_was_open: bool,
    pub(super) build_open: bool,
    pub(super) asset_dialog: bool,
    pub(super) escape_pressed: bool,
}

/// What drawing one pane needs besides the editor: the frame's panel state
/// and, in the dock, the views and the AI indicator.
#[derive(Clone, Copy)]
pub(super) struct PaneDraw<'a> {
    pub(super) palette: &'static editor_theme::Palette,
    pub(super) env: PaneEnv,
    /// Scene and Game paint their views; false in a popped-out window.
    pub(super) draw_viewport: bool,
    #[cfg(any(target_os = "linux", windows))]
    pub(super) agent_listening: bool,
    pub(super) viewport_ai: Option<(
        &'a crate::scene_editor::ai_indicator::AiStatus,
        rot_render::ViewKey,
    )>,
}

struct Dock<'a> {
    editor: &'a mut ComponentWorkspace,
    palette: &'static editor_theme::Palette,
    tree_id: egui::Id,
    env: PaneEnv,
    draw_viewport: bool,
    maximized: bool,
    #[cfg(any(target_os = "linux", windows))]
    agent_listening: bool,
    viewport_ai: Option<(
        &'a crate::scene_editor::ai_indicator::AiStatus,
        rot_render::ViewKey,
    )>,
}

impl egui_tiles::Behavior<Pane> for Dock<'_> {
    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        _tile_id: TileId,
        pane: &mut Pane,
    ) -> egui_tiles::UiResponse {
        self.editor.draw_pane(
            ui,
            *pane,
            PaneDraw {
                palette: self.palette,
                env: self.env,
                draw_viewport: self.draw_viewport,
                #[cfg(any(target_os = "linux", windows))]
                agent_listening: self.agent_listening,
                viewport_ai: self.viewport_ai,
            },
        );
        egui_tiles::UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        let title = pane.title();
        let errors = self.editor.console.count(crate::console::Level::Error);
        let text = if *pane == Pane::Console && errors > 0 {
            egui::RichText::new(format!("{title} ({errors})"))
        } else {
            egui::RichText::new(title)
        };
        text.font(crate::ui_kit::semibold(crate::ui_kit::tokens::TEXT_TITLE))
            .into()
    }

    fn on_tab_button(
        &mut self,
        tiles: &mut Tiles<Pane>,
        tile_id: TileId,
        response: egui::Response,
    ) -> egui::Response {
        if response.clicked() {
            match tiles.get(tile_id) {
                Some(Tile::Pane(Pane::Game)) => {
                    self.editor.focused_view = rot_render::ViewKey::Game
                }
                Some(Tile::Pane(pane)) => {
                    if let Some(slot) = pane.scene_view() {
                        self.editor.focused_view = rot_render::ViewKey::Scene;
                        self.editor.use_view(slot);
                    }
                }
                _ => {}
            }
        }
        if let Some(Tile::Pane(pane)) = tiles.get(tile_id) {
            let pane = *pane;
            tutorial::mark_tab(pane, &response);
            let editor = &mut *self.editor;
            // A chosen tab is the pane in use, also when chosen by keyboard
            // or a screen reader.
            if response.clicked() {
                editor.dock_layouts.recent = Some(pane);
            }
            response.context_menu(|ui| editor.tab_menu(ui, pane));
        }
        response
    }

    fn is_tab_closable(&self, tiles: &Tiles<Pane>, tile_id: TileId) -> bool {
        !self.maximized && matches!(tiles.get(tile_id), Some(Tile::Pane(_)))
    }

    /// Closing hides the tab in place, so Window brings it back there. The
    /// hide waits for the start of the next frame: egui_tiles asserts every
    /// tile it laid out this frame still has a rectangle.
    fn on_tab_close(&mut self, _tiles: &mut Tiles<Pane>, tile_id: TileId) -> bool {
        self.editor.closing_tabs.push(tile_id);
        self.editor.dock_dirty = true;
        false
    }

    fn on_edit(&mut self, _edit_action: egui_tiles::EditAction) {
        if !self.maximized {
            self.editor.dock_dirty = true;
        }
    }

    fn tab_bar_height(&self, _style: &egui::Style) -> f32 {
        crate::ui_kit::tokens::PANEL_TAB
    }

    fn gap_width(&self, _style: &egui::Style) -> f32 {
        crate::ui_kit::tokens::SPACE_XS
    }

    fn resize_stroke(&self, style: &egui::Style, state: egui_tiles::ResizeState) -> egui::Stroke {
        use egui_tiles::ResizeState;
        match state {
            ResizeState::Idle => egui::Stroke::NONE,
            ResizeState::Hovering => egui::Stroke::new(
                crate::ui_kit::tokens::SPACE_XXS,
                self.palette.control_border,
            ),
            ResizeState::Dragging => style.visuals.selection.stroke,
        }
    }

    fn min_size(&self) -> f32 {
        96.0
    }

    fn simplification_options(&self) -> SimplificationOptions {
        SimplificationOptions {
            all_panes_must_have_tabs: true,
            ..Default::default()
        }
    }

    fn is_tile_draggable(&self, _tiles: &Tiles<Pane>, _tile_id: TileId) -> bool {
        !self.maximized
    }

    fn tab_outline_stroke(
        &self,
        _visuals: &egui::Visuals,
        _tiles: &Tiles<Pane>,
        _tile_id: TileId,
        _state: &egui_tiles::TabState,
    ) -> egui::Stroke {
        egui::Stroke::NONE
    }

    fn tab_bar_color(&self, _visuals: &egui::Visuals) -> egui::Color32 {
        self.palette.chrome
    }

    fn tab_bg_color(
        &self,
        _visuals: &egui::Visuals,
        _tiles: &Tiles<Pane>,
        _tile_id: TileId,
        state: &egui_tiles::TabState,
    ) -> egui::Color32 {
        if state.active {
            self.palette.surface
        } else {
            egui::Color32::TRANSPARENT
        }
    }

    fn tab_text_color(
        &self,
        _visuals: &egui::Visuals,
        _tiles: &Tiles<Pane>,
        _tile_id: TileId,
        state: &egui_tiles::TabState,
    ) -> egui::Color32 {
        if state.active {
            self.palette.text
        } else {
            self.palette.secondary
        }
    }

    // This slot shares the tabs' scroll clip, so the underline and focus
    // stroke move with the tab when its strip overflows.
    fn tab_bar_trailing_ui(
        &mut self,
        tiles: &Tiles<Pane>,
        ui: &mut egui::Ui,
        _tile_id: TileId,
        tabs: &egui_tiles::Tabs,
    ) {
        use crate::ui_kit::tokens::{SPACE_S, SPACE_XL, SPACE_XXS};
        let focused = ui.memory(|memory| memory.focused());
        for tab in &tabs.children {
            let id = tab.egui_id(self.tree_id);
            let active = tabs.active == Some(*tab);
            if !tiles.is_visible(*tab)
                || (!active && focused != Some(id))
                || ui.ctx().dragged_id() == Some(id)
            {
                continue;
            }
            if let Some(response) = ui.ctx().read_response(id) {
                if active && ui.is_rect_visible(response.rect) {
                    let left = response.rect.left() + SPACE_S;
                    ui.painter().hline(
                        left..=left + SPACE_XL,
                        response.rect.bottom() - SPACE_XXS / 2.0,
                        egui::Stroke::new(SPACE_XXS, self.palette.accent),
                    );
                }
                editor_theme::paint_focus_ring(ui, &response);
            }
        }
    }
}

impl ComponentWorkspace {
    /// Draw one pane's contents into `ui`: a tab in the dock or the whole
    /// of a popped-out window.
    pub(super) fn draw_pane(&mut self, ui: &mut egui::Ui, pane: Pane, draw: PaneDraw<'_>) {
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, draw.palette.surface);
        tutorial::mark_pane(ui, pane);
        let env = draw.env;
        let margin = crate::ui_kit::tokens::SPACE_S as i8;
        // Window, Find and F6 focus a pane's first control: an anchor takes
        // focus for one frame, then Tab order moves on to the next widget.
        if let Some((target, armed)) = self.pane_focus {
            if target == pane {
                // Stages follow frames, not passes: egui may lay a frame out twice.
                let frame = ui.ctx().cumulative_frame_nr();
                // An explicit id: allocating would shift the pane's auto ids
                // and the focused control would lose focus next frame.
                let anchor = ui.interact(
                    egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO),
                    ui.scope_id().with("rot_pane_focus_anchor"),
                    egui::Sense::FOCUSABLE,
                );
                if pane.scene_view().is_some() {
                    self.scene_clipboard_anchor = Some(anchor.id);
                }
                match armed {
                    None => {
                        match pane {
                            Pane::Scene | Pane::Scene2 | Pane::Scene3 | Pane::Scene4 => {
                                self.focused_view = rot_render::ViewKey::Scene;
                                self.views.used = pane.scene_view().unwrap_or_default();
                                self.scene_clipboard_focus = true;
                            }
                            Pane::Game => {
                                self.focused_view = rot_render::ViewKey::Game;
                                self.scene_clipboard_focus = false;
                            }
                            _ => self.scene_clipboard_focus = false,
                        }
                        anchor.request_focus();
                        self.pane_focus = Some((target, Some(frame)));
                        crate::focus::move_on_next_frame(ui.ctx());
                    }
                    Some(armed_frame) if frame > armed_frame => self.pane_focus = None,
                    Some(_) => {}
                }
            }
        }
        match pane {
            Pane::Scene | Pane::Scene2 | Pane::Scene3 | Pane::Scene4 | Pane::Game => {
                if draw.draw_viewport {
                    let blocked = env.blocked
                        || env.asset_dialog
                        || self.project_settings.is_some()
                        || self.dock_dragging;
                    let slot = pane.scene_view();
                    // Every Scene view is "the Scene view" to the commands.
                    let key = match slot {
                        Some(_) => rot_render::ViewKey::Scene,
                        None => rot_render::ViewKey::Game,
                    };
                    let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
                    if !blocked
                        && ui.input(|input| {
                            input.pointer.any_pressed()
                                && input
                                    .pointer
                                    .interact_pos()
                                    .is_some_and(|pos| rect.contains(pos))
                        })
                    {
                        self.focused_view = key;
                        self.views.used = slot.unwrap_or(self.views.used);
                    }
                    self.live_views
                        .push(slot.map_or(key, |slot| rot_render::ViewKey::SCENES[slot]));
                    if let Some(slot) = slot {
                        let painted = self.draw_scene_view(ui, slot, blocked);
                        // Captures and agents see the view in use.
                        if slot == self.views.used {
                            self.painted_viewports[0] = painted;
                        }
                    } else {
                        self.painted_viewports[1] = self.game_viewport(ui, blocked);
                    }
                    let agent_view = slot.is_none_or(|slot| slot == self.views.used);
                    if let Some((ai, _)) = draw
                        .viewport_ai
                        .filter(|(_, target)| *target == key && agent_view)
                    {
                        ai.paint_viewport_activity(ui, rect);
                    }
                }
            }
            Pane::Hierarchy => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.hierarchy_panel(ui, env);
                });
            }
            Pane::Inspector => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = crate::ui_kit::tokens::SPACE_XXS;
                    self.inspector_panel(ui, env);
                });
            }
            Pane::Assets => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.assets_panel(ui, env.blocked || env.transform_active);
                });
            }
            Pane::ScriptDebugger => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.debugger_ui(ui, env.blocked);
                });
            }
            Pane::Timeline => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.sequencer_pane(ui, env.blocked || env.transform_active);
                });
            }
            Pane::ScriptPanels => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.script_panels_pane(ui, env.blocked || env.transform_active);
                });
            }
            Pane::AudioMixer => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.audio_mixer_pane(ui, env.blocked || env.transform_active);
                });
            }
            Pane::Animator => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.animator_graph_pane(ui, env.blocked || env.transform_active);
                });
            }
            Pane::BehaviorTree => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.behavior_tree_graph_pane(ui, env.blocked || env.transform_active);
                });
            }
            Pane::VersionControl => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.version_control_pane(ui, env.blocked || env.transform_active);
                });
            }
            Pane::Tutorials => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.tutorials_pane(ui, env.blocked || env.transform_active);
                });
            }
            #[cfg(any(target_os = "linux", windows))]
            Pane::Agent => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    self.agent_pane(ui, env, draw.agent_listening);
                });
            }
            Pane::UndoHistory => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    let enabled = !env.blocked
                        && !env.transform_active
                        && !env.asset_dialog
                        && self.palette.is_none()
                        && self.project_settings.is_none()
                        && !self.runtime.input_owned()
                        && !self.authored_edit_pending();
                    let target = ui
                        .add_enabled_ui(enabled, |ui| self.undo_history.show(ui, &self.session))
                        .inner;
                    if let Some(target) = target {
                        self.navigate_history(target);
                    }
                });
            }
            Pane::FrameDebugger => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    ui.add_enabled_ui(!env.blocked, |ui| self.frame_debugger_ui(ui));
                });
            }
            Pane::Profiler => {
                egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                    let action = ui
                        .add_enabled_ui(!env.blocked, |ui| {
                            self.profiler.ui_for_scene(ui, Some(self.session.scene()))
                        })
                        .inner;
                    self.runtime
                        .configure_script_profile(self.profiler.script_epoch());
                    if let Some(action) = action {
                        self.profiled_script_action(ui.ctx(), action);
                    }
                });
            }
            Pane::Console => {
                self.console.set_play(self.runtime.in_play_mode());
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| match self.console.ui(ui) {
                        Some(crate::console::Request::OpenSource(location)) => {
                            self.open_console_source(location);
                        }
                        Some(crate::console::Request::RunCommand(line)) => {
                            let result = self.runtime.type_command(&line);
                            self.console.command_sent(&line, result);
                        }
                        #[cfg(any(target_os = "linux", windows))]
                        Some(crate::console::Request::DraftInAgent(fault)) if !env.blocked => {
                            self.draft_from_console_fault(fault);
                            ui.ctx().request_repaint();
                        }
                        _ => {}
                    });
            }
        }
    }

    /// The dock below the toolbar: every panel in a tab. Returns what the
    /// viewport painted this frame.
    pub(super) fn dock_ui(
        &mut self,
        ui: &mut egui::Ui,
        env: PaneEnv,
        draw_viewport: bool,
        ai: Option<&crate::scene_editor::ai_indicator::AiStatus>,
    ) -> [Option<PaintedViewport>; 2] {
        self.ensure_dock();
        self.follow_window_width(ui.ctx().content_rect().width());
        self.update_play_view();
        // Commands that need Assets ask for its tab here.
        if std::mem::take(&mut self.asset_browser.open) {
            self.show_pane(Pane::Assets, false);
        }
        if self.hierarchy_search_reveal.is_some() {
            self.show_pane(Pane::Hierarchy, false);
        }
        self.settle_scene_views();
        let mut tree = self.dock.take().unwrap_or_else(default_tree);
        // Until the tree is back, panes' dock changes queue in `dock_requests`.
        self.dock_borrowed = true;
        for tile in std::mem::take(&mut self.closing_tabs) {
            let pane = tree.tiles.get_pane(&tile).copied();
            if pane == Some(Pane::FrameDebugger) {
                self.frame_debugger.release();
            }
            match pane {
                Some(pane) if pane.opens_on_request() => remove_view(&mut tree, pane),
                _ => tree.set_visible(tile, false),
            }
        }
        if self.frame_debugger.active()
            && !self.popped.contains(Pane::FrameDebugger)
            && tile_of(&tree, Pane::FrameDebugger).is_none_or(|tile| !tree.is_visible(tile))
        {
            self.frame_debugger.release();
        }
        self.dock_dragging = tree.dragged_id(ui.ctx()).is_some();
        self.painted_viewports = Default::default();
        self.live_views.clear();
        // A popped-out Hierarchy resets it in its own window's pass.
        if !self.popped.contains(Pane::Hierarchy) {
            self.hierarchy_clipboard_focus = None;
        }
        self.scene_clipboard_anchor = None;
        self.draw_camera_preview = draw_viewport;
        // A pane maximized by hand wins over Maximize on Play.
        let manual = self.dock_layouts.maximized(&tree);
        let maximized = self.game_should_maximize(&tree);
        let scene_visible = Pane::SCENES
            .iter()
            .any(|pane| shown_pane(&tree, manual, maximized, *pane));
        let game_visible = shown_pane(&tree, manual, maximized, Pane::Game);
        let viewport_ai = ai.map(|ai| {
            let target = if scene_visible {
                rot_render::ViewKey::Scene
            } else {
                rot_render::ViewKey::Game
            };
            (ai, target)
        });
        let frame_id = ui.ctx().cumulative_frame_nr();
        if draw_viewport && self.viewport_presentation_frame != Some(frame_id) {
            self.viewport_presentation_frame = Some(frame_id);
            self.camera_authoring
                .begin_frame(scene_visible && !self.runtime.in_play_mode());
            let frame = self.runtime.displayed_frame().cloned();
            self.observe_frame_debugger(frame.as_ref());
            if let Some(frame) = &frame {
                self.capture_play_profile(frame);
                self.runtime.present_audio(frame);
            }
        }
        let debug_game =
            game_visible && (!scene_visible || self.focused_view == rot_render::ViewKey::Game);
        let request = self.frame_debugger.request();
        self.game_view.navigation.frame_debugger = request.clone().filter(|_| debug_game);
        for (_, navigation) in self.open_navigations() {
            navigation.frame_debugger = None;
        }
        self.view.navigation.frame_debugger = request.filter(|_| !debug_game);
        let mut game_tree = maximized.then(|| {
            self.game_view
                .maximized
                .take()
                .unwrap_or_else(maximized_game_tree)
        });
        let mut pane_tree = manual.map(|pane| self.dock_layouts.take_tree(&tree, pane));
        let palette = editor_theme::colors(ui);
        let tree_to_draw = match (&mut pane_tree, &mut game_tree) {
            (Some(pane_tree), _) => pane_tree,
            (None, Some(game_tree)) => game_tree,
            (None, None) => &mut tree,
        };
        let tree_id = tree_to_draw.id();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.background)
                    .inner_margin(crate::ui_kit::tokens::SPACE_XS),
            )
            .show(ui, |ui| {
                tree_to_draw.ui(
                    &mut Dock {
                        editor: self,
                        palette,
                        tree_id,
                        env,
                        draw_viewport,
                        maximized: maximized || manual.is_some(),
                        #[cfg(any(target_os = "linux", windows))]
                        agent_listening: ai.is_some_and(|status| status.listening),
                        viewport_ai,
                    },
                    ui,
                );
            });
        #[cfg(any(target_os = "linux", windows))]
        self.agent_panel.finish_dock_pass();
        if let Some(mut game_tree) = game_tree {
            if focused_view(&game_tree, self.focused_view, 0) == Pane::Scene {
                activate_view(&mut tree, Pane::Scene);
                activate_view(&mut game_tree, Pane::Game);
                ui.ctx().request_repaint();
            }
            self.game_view.maximized = Some(game_tree);
        }
        if let Some(pane_tree) = pane_tree {
            self.dock_layouts.put_tree(pane_tree);
        }
        self.dock = Some(tree);
        self.dock_borrowed = false;
        // Changes panes asked for while drawing; egui_tiles has finished
        // this frame's layout, so hiding a tile is safe here.
        if !self.dock_requests.is_empty() {
            self.apply_dock_requests();
            ui.ctx().request_repaint();
        }
        if !ui.ctx().will_discard() {
            let shown = |pane| shown_pane(self.dock.as_ref().unwrap(), manual, maximized, pane);
            self.live_views.retain(|key| match key {
                rot_render::ViewKey::Scene => shown(Pane::Scene),
                rot_render::ViewKey::Scene2 => shown(Pane::Scene2),
                rot_render::ViewKey::Scene3 => shown(Pane::Scene3),
                rot_render::ViewKey::Scene4 => shown(Pane::Scene4),
                rot_render::ViewKey::Game => shown(Pane::Game),
                rot_render::ViewKey::CameraPreview => shown(Pane::Inspector),
                // Pushed only while the material editor draws it.
                rot_render::ViewKey::MaterialPreview | rot_render::ViewKey::ModelPreview => true,
            });
        }
        let scene_active = Pane::SCENES.map(|pane| self.pane_active(pane));
        if self.transform_tool.snap_armed() && !scene_active.contains(&true) {
            self.transform_tool.cancel_surface();
            ui.ctx().request_repaint();
        }
        if maximized && !self.popped.contains(Pane::Assets) || !self.pane_active(Pane::Assets) {
            self.assets_hidden();
            if self.asset_browser.has_thumbnail_demand() {
                self.asset_browser.hide_thumbnails();
            }
        }
        if !maximized && !self.pane_active(Pane::Game) {
            self.game_view.clear_ui_textures();
            self.focus_game_requested = false;
            self.runtime.release_input(ui.ctx());
        }
        if maximized || !scene_active[self.views.used] {
            self.camera_authoring.clear_scene_view();
        }
        for (slot, active) in scene_active.into_iter().enumerate() {
            if maximized || !active {
                if let Some(view) = self.scene_view_slot(slot) {
                    view.aspect = None;
                }
            }
        }
        if !ui.ctx().will_discard() && draw_viewport {
            if !self.live_views.contains(&self.scene_key()) {
                self.painted_viewports[0] = None;
            }
            if !self.live_views.contains(&rot_render::ViewKey::Game) {
                self.painted_viewports[1] = None;
            }
            if !self
                .live_views
                .contains(&rot_render::ViewKey::CameraPreview)
            {
                self.camera_preview.clear();
            }
        }
        if !self.closing_tabs.is_empty() {
            ui.ctx().request_repaint();
        }
        self.dock_layouts_frame(ui.ctx());
        if !ui.input(|input| input.pointer.any_down()) {
            self.flush_layout();
        }
        // A Game view in its own window finishes its frame there.
        if !self.game_in_own_window(ui.ctx()) {
            self.game_view.finish_canvas_frame(frame_id);
        }
        std::mem::take(&mut self.painted_viewports)
    }

    fn update_play_view(&mut self) {
        if self.runtime.in_play_mode() {
            self.game_view.exit_canvas_design();
        }
        let in_play = self.runtime.play_view_continues();
        let new_layout = self.runtime.take_play_view_boundary();
        let was_in_play = std::mem::replace(&mut self.game_view.was_in_play, in_play);
        if new_layout || !in_play && was_in_play {
            if let Some(pane) = self.game_view.before_play.take() {
                // A view in its own window has no tab to bring forward.
                if !self.popped.contains(pane) {
                    activate_view(self.dock.as_mut().unwrap(), pane);
                }
                self.focused_view = if pane == Pane::Game {
                    rot_render::ViewKey::Game
                } else {
                    rot_render::ViewKey::Scene
                };
                if let Some(slot) = pane.scene_view() {
                    self.use_view(slot);
                }
                self.dock_dirty = true;
            }
            self.focus_game_requested = false;
        }
        if in_play
            && (!was_in_play || new_layout)
            && self.runtime.native_play_view()
            && self.workspace.prefs.switch_to_game_on_play
        {
            self.game_view.before_play = Some(self.focused_pane(self.dock.as_ref().unwrap()));
            // A Game view in its own window takes the keyboard there.
            let game_popped = self.popped.contains(Pane::Game);
            let tree = self.dock.as_mut().unwrap();
            if !game_popped {
                activate_view(tree, Pane::Game);
            }
            self.focused_view = rot_render::ViewKey::Game;
            self.focus_game_requested = game_popped || view_visible(tree, Pane::Game);
        }
        // Simulate is watched in a Scene view: bring the last used one
        // forward when none is shown. Stop goes back, as after Play.
        if in_play && (!was_in_play || new_layout) && self.runtime.simulating() {
            let tree = self.dock.as_ref().unwrap();
            let shown = |pane| self.popped.contains(pane) || view_visible(tree, pane);
            if shown_view(self.views.used, shown).is_none() {
                self.game_view.before_play = Some(self.focused_pane(tree));
                activate_view(self.dock.as_mut().unwrap(), Pane::SCENES[self.views.used]);
            }
            self.focused_view = rot_render::ViewKey::Scene;
        }
    }

    /// Queue `request` if `dock_ui` holds the tree; true when queued.
    fn defer_dock(&mut self, request: DockRequest) -> bool {
        if self.dock_borrowed {
            self.dock_requests.push(request);
        }
        self.dock_borrowed
    }

    fn apply_dock_requests(&mut self) {
        for request in std::mem::take(&mut self.dock_requests) {
            match request {
                DockRequest::Show(pane, focus) => self.show_pane(pane, focus),
                DockRequest::Hide(pane) => self.hide_pane(pane),
                DockRequest::Toggle(pane) => self.toggle_pane(pane),
                DockRequest::Switch(kind) => self.switch_layout(kind),
                DockRequest::Reset => self.reset_layout(),
                DockRequest::SplitSceneAndGame => self.split_scene_and_game(),
                DockRequest::Maximize(pane) => self.maximize_pane(pane),
                DockRequest::Restore => self.restore_pane(),
                DockRequest::ApplySaved(index) => self.apply_saved_layout(index),
                DockRequest::PopOut(pane) => self.pop_out(pane),
                DockRequest::DockIn(pane) => self.dock_in(pane),
                DockRequest::AddView => self.add_scene_view(),
                DockRequest::FourViews => self.toggle_four_views(),
            }
        }
    }

    /// Load the saved layouts once.
    pub(super) fn ensure_dock(&mut self) {
        // While `dock_ui` draws, the tree is out, not missing.
        if self.dock.is_some() || self.dock_borrowed {
            return;
        }
        let path = layout_path(self.workspace.state_path());
        let (saved, warning) = load_layouts(path.as_deref());
        if let Some(warning) = warning {
            self.console
                .push(crate::console::Level::Warning, "Layout", warning);
        }
        self.layout_loaded = saved.loaded;
        self.active_layout = saved.active;
        self.dock_layouts.loaded(saved.custom);
        let (mut active, other) = match saved.active {
            LayoutKind::Default => (saved.default, saved.side_by_side),
            LayoutKind::SideBySide => (saved.side_by_side, saved.default),
        };
        // Panes saved in their own windows reopen there.
        self.popped.panes = saved.popped;
        self.popped.hide_in(&mut active);
        self.dock = Some(active);
        self.other_dock = Some(other);
    }

    /// Show the other layout; each keeps its own arrangement.
    pub(super) fn switch_layout(&mut self, kind: LayoutKind) {
        if self.defer_dock(DockRequest::Switch(kind)) {
            return;
        }
        self.ensure_dock();
        if kind == self.active_layout {
            return;
        }
        self.dock_layouts.clear_maximized();
        let play_view = self.runtime.in_play_mode().then(|| {
            focused_view(
                self.dock.as_ref().unwrap(),
                self.focused_view,
                self.views.used,
            )
        });
        let keep_debugger =
            self.runtime.debug_snapshot().is_some() && self.pane_active(Pane::ScriptDebugger);
        // Popped-out panes stay in their windows, out of both layouts.
        if let Some(tree) = self.dock.as_mut() {
            self.popped.restore_in(tree);
        }
        std::mem::swap(&mut self.dock, &mut self.other_dock);
        let mut tree = self.dock.take().unwrap_or_else(|| kind.tree());
        self.dock_popped_views(&mut tree);
        self.popped.hide_in(&mut tree);
        self.dock = Some(tree);
        if let Some(pane) = play_view {
            activate_view(self.dock.as_mut().unwrap(), pane);
        }
        if keep_debugger {
            self.show_pane(Pane::ScriptDebugger, false);
        }
        self.active_layout = kind;
        self.dock_dirty = true;
    }

    /// Crossing 1100 px of window width picks Side by Side below and
    /// Default above. A manual choice holds until the next crossing.
    fn follow_window_width(&mut self, width: f32) {
        let wide = width >= 1100.0;
        let first = self.layout_band.is_none();
        if self.layout_band != Some(wide) {
            self.layout_band = Some(wide);
            // At startup a saved layout keeps its own choice.
            if !(first && self.layout_loaded) {
                self.switch_layout(if wide {
                    LayoutKind::Default
                } else {
                    LayoutKind::SideBySide
                });
            }
        }
    }

    /// A Game view in its own window already fills it: the main window's
    /// dock is left as it is.
    fn game_should_maximize(&self, tree: &Tree<Pane>) -> bool {
        self.runtime.play_view_continues()
            && self.runtime.native_play_view()
            && self.runtime.debug_snapshot().is_none()
            && self.workspace.prefs.maximize_on_play
            && self.dock_layouts.maximized(tree).is_none()
            && !self.popped.contains(Pane::Game)
            && focused_view(tree, self.focused_view, self.views.used) == Pane::Game
    }

    /// Scene or Game, as `focused_view` picks it, counting a view in its
    /// own window as shown.
    fn focused_pane(&self, tree: &Tree<Pane>) -> Pane {
        let shown = |pane| self.popped.contains(pane) || view_visible(tree, pane);
        let scene = shown_view(self.views.used, shown);
        if shown(Pane::Game) && (self.focused_view == rot_render::ViewKey::Game || scene.is_none())
        {
            Pane::Game
        } else {
            scene.unwrap_or(Pane::Scene)
        }
    }

    /// Console is the front tab of a dock in the main window. A popped-out
    /// Console takes its own window's keys.
    pub(super) fn active_console(&self) -> bool {
        !self.popped.contains(Pane::Console) && self.pane_active(Pane::Console)
    }

    pub(super) fn scene_view_active(&self) -> bool {
        // The dock is borrowed out while responding to the Scene overlay menu.
        self.dock.is_none() || Pane::SCENES.iter().any(|pane| self.pane_active(*pane))
    }

    /// Drawn this frame: in its own window, or the front tab of a shown dock.
    fn pane_active(&self, pane: Pane) -> bool {
        if self.popped.contains(pane) {
            return true;
        }
        let Some(tree) = &self.dock else {
            return false;
        };
        if let Some(maximized) = self.dock_layouts.maximized(tree) {
            return maximized == pane;
        }
        tile_of(tree, pane)
            .filter(|id| tree.is_visible(*id))
            .is_some_and(|tile| tree.active_tiles().contains(&tile))
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn agent_panel_visible(&self) -> bool {
        self.dock.as_ref().is_some_and(|tree| {
            tile_of(tree, Pane::Agent)
                .is_some_and(|id| tree.is_visible(id) && !self.closing_tabs.contains(&id))
        })
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn agent_dock_displayed(&self) -> bool {
        self.pane_drawn(Pane::Agent)
    }

    pub(super) fn game_view_active(&self) -> bool {
        self.dock
            .as_ref()
            .is_some_and(|tree| match self.dock_layouts.maximized(tree) {
                Some(pane) => pane == Pane::Game,
                None => self.game_should_maximize(tree) || self.focused_pane(tree) == Pane::Game,
            })
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn assets_hidden_by_maximized_play(&self) -> bool {
        self.dock
            .as_ref()
            .is_some_and(|tree| self.game_should_maximize(tree))
    }

    /// Shown, docked or in its own window: Window's check mark.
    pub(super) fn pane_visible(&mut self, pane: Pane) -> bool {
        self.ensure_dock();
        self.popped.contains(pane)
            || self
                .dock
                .as_ref()
                .is_none_or(|tree| tile_of(tree, pane).is_some_and(|tile| tree.is_visible(tile)))
    }

    /// Whether the Inspector is drawn this frame: shown, and the front tab
    /// of its dock.
    /// Show `pane`'s tab, bring it to the front, and optionally focus its
    /// first control.
    pub(super) fn show_pane(&mut self, pane: Pane, focus: bool) {
        if self.defer_dock(DockRequest::Show(pane, focus)) {
            return;
        }
        self.ensure_dock();
        // A pane in its own window is already shown there.
        if self.popped.contains(pane) {
            if focus {
                self.pane_focus = Some((pane, None));
            }
            return;
        }
        if self.dock_layouts.maximized_pane() != Some(pane) {
            self.dock_layouts.clear_maximized();
        }
        let tree = self.dock.as_mut().unwrap();
        if let Some(tile) = tile_of(tree, pane) {
            tree.set_visible(tile, true);
            tree.make_active(|id, _| id == tile);
            self.dock_dirty = true;
            if focus {
                self.pane_focus = Some((pane, None));
            }
        }
    }

    pub(super) fn hide_pane(&mut self, pane: Pane) {
        if self.defer_dock(DockRequest::Hide(pane)) {
            return;
        }
        if pane == Pane::Timeline {
            self.sequencer.close();
        }
        if pane == Pane::FrameDebugger {
            self.frame_debugger.release();
        }
        self.ensure_dock();
        // A Scene view opened beyond the first leaves the dock.
        if pane.opens_on_request() {
            self.popped.remove(pane);
            self.dock_layouts.clear_maximized();
            remove_view(self.dock.as_mut().unwrap(), pane);
            self.dock_dirty = true;
            return;
        }
        // Its window closes; the tile stays hidden in its dock.
        if self.popped.remove(pane) {
            self.dock_dirty = true;
            return;
        }
        self.dock_layouts.clear_maximized();
        let tree = self.dock.as_mut().unwrap();
        if let Some(tile) = tile_of(tree, pane) {
            tree.set_visible(tile, false);
            self.dock_dirty = true;
        }
    }

    /// Window's check marks: show a hidden panel, hide a shown one.
    pub(super) fn toggle_pane(&mut self, pane: Pane) {
        // Decide against the tree being drawn, not the empty slot.
        if self.defer_dock(DockRequest::Toggle(pane)) {
            return;
        }
        if self.pane_visible(pane) {
            self.hide_pane(pane);
        } else {
            self.show_pane(pane, true);
        }
    }

    pub(super) fn reset_layout(&mut self) {
        if self.defer_dock(DockRequest::Reset) {
            return;
        }
        self.ensure_dock();
        self.dock_layouts.clear_maximized();
        // Popped-out windows close: each pane goes where the layout puts it.
        self.popped.clear();
        self.dock = Some(self.active_layout.tree());
        self.dock_dirty = true;
    }

    /// Write layout.json if the layout changed. A maximized pane is never
    /// saved, and the file waits until it is restored.
    pub(super) fn flush_layout(&mut self) {
        if !self.dock_dirty || self.dock_layouts.maximized_pane().is_some() {
            return;
        }
        self.write_layout();
    }

    fn write_layout(&mut self) {
        self.dock_dirty = false;
        let (Some(active), Some(path)) = (&self.dock, layout_path(self.workspace.state_path()))
        else {
            return;
        };
        let other = self
            .other_dock
            .clone()
            .unwrap_or_else(|| self.active_layout.other().tree());
        // Play tab changes are transient. Persist the pre-Play choice if
        // another dock is edited before Stop.
        let mut active = active.clone();
        if let Some(pane) = self.game_view.before_play {
            activate_view(&mut active, pane);
        }
        // Popped-out panes are saved docked, with the `popped` list.
        self.popped.show_in(&mut active);
        let (default, side_by_side) = match self.active_layout {
            LayoutKind::Default => (&active, &other),
            LayoutKind::SideBySide => (&other, &active),
        };
        if let Err(error) = save_layouts(
            &path,
            self.active_layout,
            default,
            side_by_side,
            &self.dock_layouts.saved,
            &self.popped.panes,
        ) {
            self.console.push(
                crate::console::Level::Warning,
                "Layout",
                format!("Couldn't save the panel layout: {error}"),
            );
        }
    }

    /// F6 / Shift+F6: the next visible dock in reading order, focusing the
    /// first control of its active tab.
    pub(super) fn cycle_panel(&mut self, ctx: &egui::Context, forward: bool) {
        let Some(tree) = self.drawn_tree() else {
            return;
        };
        let mut docks: Vec<(egui::Rect, Pane)> = tree
            .tiles
            .iter()
            .filter(|(id, _)| tree.is_visible(**id))
            .filter_map(|(id, tile)| match tile {
                Tile::Container(Container::Tabs(tabs)) => {
                    let active = tabs.active.filter(|active| tree.is_visible(*active))?;
                    match tree.tiles.get(active) {
                        Some(Tile::Pane(pane)) => Some((tree.tiles.rect(*id)?, *pane)),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();
        if docks.is_empty() {
            return;
        }
        docks.sort_by(|a, b| {
            (a.0.top().round(), a.0.left().round())
                .partial_cmp(&(b.0.top().round(), b.0.left().round()))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let focused = ctx
            .memory(|memory| memory.focused())
            .and_then(|id| ctx.read_response(id))
            .map(|response| response.rect.center());
        let current =
            focused.and_then(|point| docks.iter().position(|(rect, _)| rect.contains(point)));
        let count = docks.len();
        let next = match (current, forward) {
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        };
        self.pane_focus = Some((docks[next].1, None));
    }

    pub(super) fn split_scene_and_game(&mut self) {
        if self.defer_dock(DockRequest::SplitSceneAndGame) {
            return;
        }
        self.show_pane(Pane::Scene, false);
        self.show_pane(Pane::Game, false);
        let tree = self.dock.as_mut().unwrap();
        let (Some(scene), Some(game)) = (tile_of(tree, Pane::Scene), tile_of(tree, Pane::Game))
        else {
            return;
        };
        if let Some(tabs) = tree.tiles.parent_of(scene) {
            if tree.tiles.parent_of(game) == Some(tabs) {
                let parent = tree.tiles.parent_of(tabs);
                let game_tabs = tree.tiles.insert_tab_tile(Vec::new());
                tree.move_tile_to_container(game, game_tabs, 0, true);
                let split = tree.tiles.insert_horizontal_tile(vec![tabs, game_tabs]);
                if let Some(Tile::Container(container)) =
                    parent.and_then(|id| tree.tiles.get_mut(id))
                {
                    let _ = container.replace_child(tabs, split);
                } else {
                    tree.root = Some(split);
                }
            }
        }
        activate_view(tree, Pane::Scene);
        activate_view(tree, Pane::Game);
        self.dock_dirty = true;
    }

    /// Window menu: one check item per panel, then Layouts.
    pub(super) fn window_panel_items(&mut self, ui: &mut egui::Ui) {
        self.menu_action(ui, Action::SplitSceneAndGame);
        self.scene_view_items(ui);
        for (action, pane) in [
            (Action::ToggleScene, Pane::Scene),
            (Action::ToggleGame, Pane::Game),
            (Action::ToggleHierarchy, Pane::Hierarchy),
            (Action::ToggleInspector, Pane::Inspector),
            (Action::ToggleAssets, Pane::Assets),
            (Action::ToggleConsole, Pane::Console),
            (Action::ScriptDebugger, Pane::ScriptDebugger),
            (Action::ToggleProfiler, Pane::Profiler),
            (Action::ToggleFrameDebugger, Pane::FrameDebugger),
            (Action::ToggleUndoHistory, Pane::UndoHistory),
            (Action::ToggleTimeline, Pane::Timeline),
            (Action::ToggleScriptPanels, Pane::ScriptPanels),
            (Action::ToggleAudioMixer, Pane::AudioMixer),
            (Action::ToggleAnimator, Pane::Animator),
            (Action::ToggleBehaviorTree, Pane::BehaviorTree),
            (Action::ToggleVersionControl, Pane::VersionControl),
            #[cfg(any(target_os = "linux", windows))]
            (Action::ToggleAgent, Pane::Agent),
            (Action::Tutorials, Pane::Tutorials),
        ] {
            let mut shown = self.pane_visible(pane);
            let before = shown;
            let item = ui.checkbox(&mut shown, action.label());
            let shortcut = self.workspace.shortcut_hint(action);
            if !shortcut.is_empty() {
                item.on_hover_text(shortcut);
            }
            if shown != before {
                if matches!(
                    pane,
                    Pane::Scene
                        | Pane::Game
                        | Pane::Profiler
                        | Pane::FrameDebugger
                        | Pane::UndoHistory
                ) {
                    self.command_from_ui(ui.ctx(), action);
                } else {
                    self.toggle_pane(pane);
                }
                ui.close();
            }
        }
    }

    pub(super) fn layout_menu(&mut self, ui: &mut egui::Ui, label: Text) {
        ui.menu_button(label.plain(), |ui| self.layout_items(ui));
    }

    pub(super) fn layout_items(&mut self, ui: &mut egui::Ui) {
        for (action, kind) in [
            (Action::LayoutDefault, LayoutKind::Default),
            (Action::LayoutSideBySide, LayoutKind::SideBySide),
        ] {
            if ui
                .add(egui::RadioButton::new(
                    self.active_layout == kind,
                    action.label(),
                ))
                .clicked()
            {
                self.switch_layout(kind);
                ui.close();
            }
        }
        let mut apply = None;
        for (index, layout) in self.dock_layouts.saved.iter().enumerate() {
            if index == 0 {
                ui.separator();
            }
            if ui.button(&layout.name).clicked() {
                apply = Some(index);
                ui.close();
            }
        }
        if let Some(index) = apply {
            self.apply_saved_layout(index);
        }
        ui.separator();
        self.menu_action(ui, Action::SaveLayoutAs);
        let delete = self.delete_layout_menu(ui);
        if let Some(index) = delete {
            self.delete_saved_layout(index);
        }
        self.menu_action(ui, Action::ResetLayout);
    }

    pub(super) fn assets_panel(&mut self, ui: &mut egui::Ui, blocked: bool) {
        self.set_asset_shortcuts();
        let actions = self.asset_browser_actions(blocked);
        #[cfg(any(target_os = "linux", windows))]
        let actions = super::asset_panel::BrowserActions {
            script_project: self
                .startup_project
                .as_ref()
                .ok()
                .filter(|_| !blocked && self.can_start_asset_creation()),
            ..actions
        };
        #[cfg(any(target_os = "linux", windows))]
        {
            self.asset_browser.import_scripts = self.import_scripts_offer(blocked);
        }
        let (selected, place) = self.asset_browser.show(
            ui,
            &self.meshes,
            &self.textures,
            self.assets.as_ref(),
            self.asset_error.is_some(),
            actions,
        );
        if let Some(id) = selected.filter(|_| !blocked && self.apply()) {
            self.asset_browser.accept_click(id);
        }
        if let Some(place) = place {
            self.place_asset(&place, None);
        }
        if let Some(id) = self.asset_browser.take_edit_material() {
            self.begin_material_asset(&id);
        }
        if let Some((id, source)) = self.asset_browser.take_edit_visual_script() {
            self.begin_visual_script(id, source);
        }
    }

    pub(super) fn hierarchy_panel(&mut self, ui: &mut egui::Ui, env: PaneEnv) {
        let PaneEnv {
            blocked,
            transform_active,
            popup_was_open,
            ..
        } = env;
        if transform_active {
            ui.disable();
        }
        self.sync_hierarchy_order();
        ui.horizontal(|ui| {
            editor_theme::text_menu(ui, Text::ComponentCreate.plain(), |ui| self.create_menu(ui))
                .on_hover_text(Text::HierarchyCreateTip.plain());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.hierarchy_sort_control(ui);
            });
        });
        let by_name = self.hierarchy_by_name();
        // egui tracks click counts across widgets. Require both clicks on
        // this name button, including when a disclosure is nearby.
        let prior_name_click = ui
            .input(|input| input.pointer.any_released())
            .then(|| self.hierarchy_name_click.take())
            .flatten();
        self.sync_runtime_rows();
        if self.show_hierarchy_search(ui, blocked || transform_active, popup_was_open) {
            self.hierarchy_rename = None;
            return;
        }
        let can_rename = !blocked && !transform_active && !self.runtime.in_play_mode();
        let mut rename_draft = self.hierarchy_rename.take().filter(|draft| {
            can_rename
                && self.hierarchy_rename_available()
                && draft.revision == self.session.revision()
        });
        let mut rename_step = RenameStep::FocusLost;
        let mut rename = None;
        let (root_label, root_tip) = self.scene_root_label();
        let root = ui
            .selectable_label(
                self.selection.is_empty() && self.folder().is_none(),
                root_label,
            )
            .on_hover_text(root_tip);
        if self.rows.is_empty() && !self.runtime_rows.mixed() {
            ui.weak(Text::EmptyHierarchy.plain());
        }
        let mut selected = root.clicked().then_some(None);
        let mut placed = AssetDrag::released(ui, &root).map(|asset| (asset, None));
        let mut deleted = None;
        let mut child = None;
        let mut framed = None;
        let mut isolate = None;
        let mut select_and_frame = None;
        let mut name_click = None;
        let mut grouped = None;
        let mut grounded = None;
        let mut duplicated = None;
        let mut to_scene = None;
        let mut prefab = None;
        let mut view_change = None;
        let mut toggle = None;
        let mut selection_focus = None;
        let mut clipboard_focus = None;
        let mut runtime_action = None;
        let revision = self.session.revision();
        let mut folder_action = component_hierarchy_folders::dropped_at_top(ui, &root, revision);
        let mut in_folder = None;
        let mut moved = hierarchy_drop(ui, &root, None, revision, &self.selection, by_name);
        let mut scroll = egui::ScrollArea::vertical().id_salt("hierarchy_tree");
        if self.lists_open_scenes() {
            let available = ui.available_height();
            scroll = scroll.max_height(available - self.open_scenes_height(available));
        }
        let reveal = self
            .hierarchy_search_reveal
            .take()
            .and_then(|id| {
                self.session
                    .scene()
                    .objects
                    .iter()
                    .position(|object| object.id == id)
            })
            .or_else(|| self.asset_use_reveal.as_ref().map(|(index, _)| *index));
        if let Some(index) = reveal {
            self.reveal_hierarchy_ancestors(index);
            self.sync_runtime_rows();
            self.hierarchy_focus = Some((index, true));
        }
        let focus = self.hierarchy_focus.take();
        let item_spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(row) = focus
            .filter(|&(_, scroll)| scroll)
            .and_then(|(index, _)| self.visible_row_of(index))
            .map(|row| self.runtime_rows.display_of(row))
            .or_else(|| self.runtime_focus_scroll())
            .or_else(|| self.folder_focus_scroll())
        {
            scroll = scroll
                .vertical_scroll_offset(row as f32 * (ROW_HEIGHT + ui.spacing().item_spacing.y));
        }
        let keyboard_focus = ui
            .memory(|memory| memory.focused())
            .and_then(|id| ui.ctx().read_response(id))
            .filter(egui::Response::has_focus)
            .map(|response| response.rect.center());
        self.update_prefab_marks();
        let row_count = self.runtime_rows.count(self.visible_row_count());
        scroll.show_rows(ui, ROW_HEIGHT, row_count, |ui, range| {
            for display in range.clone() {
                use component_hierarchy_runtime::Row;
                let row = match self.runtime_rows.row(display) {
                    Row::Authored(row) => row,
                    Row::Folder(folder) => {
                        let row = component_hierarchy_folders::FolderRowUi {
                            display,
                            range: &range,
                            blocked,
                            can_rename,
                            by_name,
                            rename: &mut rename_draft,
                            step: &mut rename_step,
                            clipboard_focus: &mut clipboard_focus,
                        };
                        if let Some(action) = self.folder_row_ui(ui, folder, row) {
                            folder_action = Some(action);
                        }
                        continue;
                    }
                    Row::Runtime(shown) => {
                        if let Some(action) = self.runtime_row_ui(ui, display, shown, &range) {
                            runtime_action = Some(action);
                        }
                        continue;
                    }
                    Row::More => {
                        self.runtime_more_row(ui);
                        continue;
                    }
                };
                let full_row = self.full_row_at(row);
                let (index, depth) = self.rows[full_row];
                let has_children = self
                    .rows
                    .get(full_row + 1)
                    .is_some_and(|&(_, next_depth)| next_depth > depth);
                let prefab_mark = self.prefab_row_mark(index);
                let object = &self.session.scene().objects[index];
                ui.push_id(&object.id, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = SPACE_XS;
                        use crate::ui_kit::tokens::{CONTROL_HEIGHT, ICON, TREE_INDENT};
                        let row_rect = egui::Rect::from_min_size(
                            ui.next_widget_position() - egui::vec2(0.0, ROW_HEIGHT / 2.0),
                            egui::vec2(ui.available_width(), ROW_HEIGHT),
                        );
                        let active = self.selection.contains(&object.id);
                        let hovered = ui.rect_contains_pointer(row_rect);
                        let show_actions =
                            hovered || keyboard_focus.is_some_and(|point| row_rect.contains(point));
                        if active || hovered {
                            let palette = editor_theme::colors(ui);
                            ui.painter().rect_filled(
                                row_rect,
                                crate::ui_kit::tokens::RADIUS_CONTROL,
                                if active {
                                    palette.selection
                                } else {
                                    palette.raised
                                },
                            );
                            if active {
                                let accent = egui::Rect::from_min_size(
                                    row_rect.left_top() + egui::vec2(0.0, SPACE_XS),
                                    egui::vec2(
                                        crate::ui_kit::tokens::SPACE_XXS,
                                        ROW_HEIGHT - 2.0 * SPACE_XS,
                                    ),
                                );
                                ui.painter().rect_filled(accent, 1.0, palette.accent);
                            }
                        }
                        let value = self.view_flags.get(index).copied().unwrap_or_default();
                        let inherited = match self.parents[index] {
                            Some(parent) => self.view_flags.get(parent).copied(),
                            None => self.flags_of_folder(&object.id),
                        }
                        .unwrap_or_default();
                        let flag_states = [
                            (Flag::Hidden, value.eye, inherited.eye),
                            (Flag::Locked, value.locked, inherited.locked),
                        ];
                        let reserved = flag_states
                            .iter()
                            .filter(|(_, set, inherited)| show_actions || *set || *inherited)
                            .count() as f32
                            * (CONTROL_HEIGHT + SPACE_XS);
                        let minimum_name = 2.0 * CONTROL_HEIGHT;
                        let deeper = self.arranged.deeper.get(row).copied().unwrap_or(0);
                        let indent = (TREE_INDENT * (depth + deeper) as f32).min(
                            (row_rect.width() - reserved - 2.0 * CONTROL_HEIGHT - minimum_name)
                                .max(0.0),
                        );
                        if indent > 0.0 {
                            ui.add_space(indent);
                        }
                        let collapsed = has_children && self.collapsed_objects.contains(&object.id);
                        let disclosure_focused = if has_children {
                            let disclosure = hierarchy_disclosure(ui, &object.name, collapsed);
                            if disclosure.clicked() {
                                disclosure.request_focus();
                                // Alt+click opens or closes the whole branch.
                                let alt = ui.input(|input| {
                                    release_modifiers(input).unwrap_or(input.modifiers).alt
                                });
                                toggle = Some((index, alt.then_some(!collapsed)));
                            }
                            disclosure.has_focus().then_some(disclosure.id)
                        } else {
                            ui.add_space(crate::ui_kit::tokens::CONTROL_HEIGHT);
                            None
                        };
                        let (icon_rect, _) = ui.allocate_exact_size(
                            egui::vec2(ICON, ROW_HEIGHT),
                            egui::Sense::hover(),
                        );
                        // In Play, by the components it has now.
                        let shown = self.runtime_rows.changed(index).unwrap_or(object);
                        Icon::for_object(shown).paint(
                            ui.painter(),
                            icon_rect.center(),
                            egui::Stroke::new(1.2, editor_theme::colors(ui).secondary),
                        );
                        if let Some(draft) = rename_draft
                            .as_mut()
                            .filter(|draft| draft.index == index && draft.id == object.id)
                        {
                            rename_step = draft.show(ui);
                            return;
                        }
                        let name_size =
                            egui::vec2((ui.available_width() - reserved).max(0.0), ROW_HEIGHT);
                        let (name_rect, response) =
                            ui.allocate_exact_size(name_size, egui::Sense::click_and_drag());
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                response.enabled(),
                                active,
                                &object.name,
                            )
                        });
                        if let Some(mark) = &prefab_mark {
                            super::prefab_marks::describe_row(ui, response.id, mark);
                        }
                        if ui.is_rect_visible(name_rect) {
                            let name_rect = match &prefab_mark {
                                Some(mark) => {
                                    super::prefab_marks::paint_tag(ui, name_rect, &mark.tag)
                                }
                                None => name_rect,
                            };
                            let mut job = egui::text::LayoutJob::default();
                            job.append(
                                &object.name,
                                0.0,
                                egui::TextFormat {
                                    font_id: egui::TextStyle::Body.resolve(ui.style()),
                                    color: ui.visuals().text_color(),
                                    italics: prefab_mark.as_ref().is_some_and(|mark| mark.italic),
                                    ..Default::default()
                                },
                            );
                            job.wrap.max_width = (name_rect.width() - SPACE_XS).max(0.0);
                            job.wrap.max_rows = 1;
                            job.wrap.break_anywhere = true;
                            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                            ui.painter().galley(
                                name_rect.left_center() + egui::vec2(0.0, -galley.size().y / 2.0),
                                galley,
                                ui.visuals().text_color(),
                            );
                        }
                        let response = match &prefab_mark {
                            Some(mark) => {
                                response.on_hover_text(format!("{}\n{}", object.name, mark.hover))
                            }
                            None => response.on_hover_text(&object.name),
                        };
                        for (flag, set, inherited) in flag_states {
                            if (show_actions || set || inherited)
                                && flag.button(ui, &object.name, set, inherited)
                            {
                                view_change = Some((flag, !set, object.id.clone()));
                            }
                        }
                        if self.tutorial.is_some() {
                            tutorial::mark_row(&object.id, &response);
                        }
                        if focus.is_some_and(|(target, _)| index == target) {
                            response.request_focus();
                        }
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                row_rect.shrink(1.0),
                                crate::ui_kit::tokens::RADIUS_CONTROL,
                                ui.visuals().selection.stroke,
                                egui::StrokeKind::Inside,
                            );
                        }
                        let focused = if response.has_focus() {
                            Some(response.id)
                        } else {
                            disclosure_focused
                        };
                        if let Some(id) = focused {
                            clipboard_focus = Some(id);
                        }
                        if focused.is_some()
                            && can_rename
                            && !egui::Popup::is_any_open(ui.ctx())
                            && self.workspace.consume_hierarchy_rename(ui.ctx())
                        {
                            rename = Some(index);
                        }
                        let tree_key = focused
                            .filter(|_| {
                                focus.is_none_or(|(target, _)| index == target)
                                    && !transform_active
                                    && !egui::Popup::is_any_open(ui.ctx())
                            })
                            .and_then(|id| hierarchy_key(ui, id));
                        if let Some((key, modifiers)) = tree_key {
                            let runtime_step = self.runtime_rows.mixed()
                                && matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown);
                            let target = if runtime_step {
                                let next = if key == egui::Key::ArrowUp {
                                    display.checked_sub(1)
                                } else {
                                    Some(display + 1)
                                };
                                match next.and_then(|next| self.row_target(next, modifiers, &range))
                                {
                                    Some(component_hierarchy_runtime::RowAction::Authored {
                                        row,
                                        modifiers,
                                        focus,
                                    }) => {
                                        selection_focus = Some(focus);
                                        selected = Some(Some((row, modifiers)));
                                    }
                                    Some(action) => runtime_action = Some(action),
                                    None => {}
                                }
                                None
                            } else if let Some(folder) = (key == egui::Key::ArrowLeft
                                && !modifiers.alt
                                && (collapsed || !has_children)
                                && depth == 0)
                                .then(|| self.session.scene().folders.folder_of(&object.id))
                                .flatten()
                            {
                                // Up to the folder the object is in.
                                let row = self.display_of_folder(folder);
                                runtime_action =
                                    row.and_then(|row| self.row_target(row, modifiers, &range));
                                None
                            } else {
                                match key {
                                    egui::Key::ArrowLeft | egui::Key::ArrowRight
                                        if modifiers.alt =>
                                    {
                                        if has_children {
                                            let close = key == egui::Key::ArrowLeft;
                                            toggle = Some((index, Some(close)));
                                        }
                                        None
                                    }
                                    egui::Key::ArrowLeft if has_children && !collapsed => {
                                        toggle = Some((index, None));
                                        None
                                    }
                                    egui::Key::ArrowRight if collapsed => {
                                        toggle = Some((index, None));
                                        None
                                    }
                                    egui::Key::ArrowLeft => self.parents[index]
                                        .and_then(|parent| self.visible_row_of(parent)),
                                    egui::Key::ArrowRight if has_children => Some(row + 1),
                                    egui::Key::ArrowUp => row.checked_sub(1),
                                    egui::Key::ArrowDown if row + 1 < self.visible_row_count() => {
                                        Some(row + 1)
                                    }
                                    _ => None,
                                }
                            };
                            if let Some(target) = target {
                                selection_focus = Some((
                                    self.row_at(target).0,
                                    !range.contains(&self.runtime_rows.display_of(target)),
                                ));
                                selected = Some(Some((target, modifiers)));
                            }
                        }
                        if response.drag_started() {
                            response.dnd_set_drag_payload(HierarchyDrag {
                                revision,
                                object_id: object.id.clone(),
                            });
                        }
                        if let Some(asset) = AssetDrag::released(ui, &response) {
                            placed = Some((asset, Some(object.id.clone())));
                        }
                        if let Some(drop) = hierarchy_drop(
                            ui,
                            &response,
                            Some(&object.id),
                            revision,
                            &self.selection,
                            by_name,
                        ) {
                            moved = Some(drop);
                        }
                        if response.clicked() {
                            response.request_focus();
                            clipboard_focus = Some(response.id);
                            selection_focus = Some((index, false));
                            let (pointer_modifiers, modifiers) = ui.input(|input| {
                                let pointer_modifiers = release_modifiers(input);
                                (
                                    pointer_modifiers,
                                    pointer_modifiers.unwrap_or(input.modifiers),
                                )
                            });
                            if !blocked && pointer_modifiers == Some(egui::Modifiers::NONE) {
                                name_click = Some(response.id);
                                if prior_name_click == Some(response.id)
                                    && response.double_clicked()
                                {
                                    select_and_frame = Some(index);
                                }
                            }
                            selected = Some(Some((row, modifiers)));
                        }
                        response.context_menu(|ui| {
                            for (flag, set, inherited) in flag_states {
                                if ui
                                    .add_enabled(
                                        !inherited,
                                        egui::Button::new(flag.action(!set).plain()),
                                    )
                                    .clicked()
                                {
                                    view_change = Some((flag, !set, object.id.clone()));
                                    ui.close();
                                }
                            }
                            if action_menu_item(ui, &self.workspace, Action::IsolateSelection, true)
                            {
                                isolate = Some(Some(object.id.clone()));
                            }
                            if action_menu_item(
                                ui,
                                &self.workspace,
                                Action::ExitIsolation,
                                self.isolating(),
                            ) {
                                isolate = Some(None);
                            }
                            ui.separator();
                            for (text, key, close) in [
                                (Text::HierarchyExpandBranch, egui::Key::ArrowRight, false),
                                (Text::HierarchyCollapseBranch, egui::Key::ArrowLeft, true),
                            ] {
                                let keys = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(
                                    egui::Modifiers::ALT,
                                    key,
                                ));
                                if ui
                                    .add_enabled(
                                        has_children,
                                        egui::Button::new(text.plain()).shortcut_text(keys),
                                    )
                                    .clicked()
                                {
                                    toggle = Some((index, Some(close)));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if action_menu_item(
                                ui,
                                &self.workspace,
                                Action::Rename,
                                can_rename && self.hierarchy_rename_available(),
                            ) {
                                rename = Some(index);
                            }
                            if action_menu_item(
                                ui,
                                &self.workspace,
                                Action::SaveAsPrefab,
                                self.can_save_as_prefab(blocked),
                            ) {
                                prefab = Some(object.id.clone());
                            }
                            ui.menu_button(Text::ComponentCreateChild.plain(), |ui| {
                                for action in [
                                    Action::CreateEmpty,
                                    Action::CreateCube,
                                    Action::CreateSphere,
                                    Action::CreateCapsule,
                                    Action::CreateTriangularPrism,
                                    Action::CreateCylinder,
                                    Action::CreatePlane,
                                    Action::CreateLight,
                                    Action::CreateDirectionalLight,
                                    Action::CreateSpotLight,
                                    Action::CreateAreaLight,
                                ] {
                                    if action_menu_item(ui, &self.workspace, action, !blocked) {
                                        child = Some((action, object.id.clone()));
                                    }
                                }
                            });
                            if action_menu_item(
                                ui,
                                &self.workspace,
                                Action::GroupSelection,
                                !blocked,
                            ) {
                                grouped = Some(object.id.clone());
                            }
                            if action_menu_item(
                                ui,
                                &self.workspace,
                                Action::FolderFromSelection,
                                !blocked && self.prefab_stage.is_none(),
                            ) {
                                in_folder = Some(object.id.clone());
                            }
                            if action_menu_item(
                                ui,
                                &self.workspace,
                                Action::PlaceSelectionOnGround,
                                !blocked && !self.runtime.in_play_mode(),
                            ) {
                                grounded = Some(object.id.clone());
                            }
                            if action_menu_item(ui, &self.workspace, Action::Duplicate, !blocked) {
                                duplicated = Some(object.id.clone());
                            }
                            if let Some(number) = self.move_to_scene_menu(ui, blocked) {
                                to_scene = Some((number, object.id.clone()));
                            }
                            if ui
                                .add(
                                    egui::Button::new(Action::Frame.label())
                                        .shortcut_text(self.workspace.shortcut_hint(Action::Frame)),
                                )
                                .clicked()
                            {
                                framed = Some(object.id.clone());
                                ui.close();
                            }
                            if ui
                                .add(
                                    egui::Button::new(Action::Delete.label()).shortcut_text(
                                        self.workspace.shortcut_text(Action::Delete),
                                    ),
                                )
                                .clicked()
                            {
                                deleted = Some(object.id.clone());
                                ui.close();
                            }
                            if let Some(destination) = sibling_move_items(
                                ui,
                                self.session.scene(),
                                index,
                                &self.selection,
                                by_name,
                            ) {
                                moved = Some((object.id.clone(), destination));
                            }
                        });
                    })
                });
            }
        });
        self.hierarchy_clipboard_focus = clipboard_focus;
        ui.spacing_mut().item_spacing.y = item_spacing;
        self.open_scenes_ui(ui, blocked);
        if name_click.is_some() {
            self.hierarchy_name_click = name_click;
        }
        if let Some(mut draft) = rename_draft {
            match rename_step {
                RenameStep::Keep => self.hierarchy_rename = Some(draft),
                RenameStep::Commit => {
                    match self.commit_hierarchy_rename(&draft) {
                        Ok(()) => {
                            self.focus_renamed(&draft);
                        }
                        Err(error) => {
                            draft.error = Some(if draft.name.trim().is_empty() {
                                Text::HierarchyRenameNameRequired.plain().into()
                            } else {
                                error.to_string()
                            });
                            self.hierarchy_rename = Some(draft);
                        }
                    }
                    ui.ctx().request_repaint();
                }
                RenameStep::FocusLost => {}
            }
        }
        if let Some(index) = rename {
            self.begin_hierarchy_rename(index, false);
            ui.ctx().request_repaint();
        } else if let Some((index, branch)) = toggle {
            match branch {
                Some(collapsed) => self.set_branch_collapsed(index, collapsed),
                None => self.toggle_disclosure(index),
            }
            ui.ctx().request_repaint();
        } else if let Some((asset, parent)) = placed.filter(|_| !blocked) {
            self.place_asset(&asset, parent);
        } else if let Some((flag, set, id)) = view_change {
            self.set_view_flag(flag, set, vec![id]);
        } else if let Some(target) = isolate {
            self.isolate_from_hierarchy(target);
        } else if let Some(action) = folder_action {
            self.apply_folder_action(ui.ctx(), action);
        } else if let Some(id) = in_folder {
            self.folder_from_selection(Some(&id));
        } else if let Some((id, destination)) = moved {
            self.move_in_hierarchy(Some(&id), destination);
        } else if let Some((action, parent)) = child {
            self.create(action, Some(parent));
        } else if let Some(id) = grouped {
            self.group_selection_from_ui(Some(&id));
        } else if let Some(id) = grounded {
            self.ground_from_ui(Some(&id));
        } else if let Some((number, id)) = to_scene {
            self.move_to_scene(number, Some(&id));
        } else if let Some(id) = duplicated {
            self.duplicate_from_ui(Some(&id));
        } else if let Some(index) = select_and_frame {
            self.select_from_panel(ui.ctx(), DeferredSelection::Frame(index));
        } else if let Some(id) = framed {
            self.error = self.frame_objects(Some(&id), None).err().map(str::to_owned);
        } else if let Some(id) = prefab.filter(|_| self.apply()) {
            let result = self.save_prefab(&id, None);
            self.report_prefab_result(Text::PrefabSave, result);
        } else if let Some(id) = deleted {
            self.delete(Some(&id));
        } else if let Some(action) = runtime_action.filter(|_| !self.authored_edit_pending()) {
            self.apply_runtime_row_action(ui.ctx(), action);
        } else if let Some(selected) = selected.filter(|_| !self.authored_edit_pending()) {
            let selection = match selected {
                Some((row, modifiers)) => DeferredSelection::Row {
                    row,
                    modifiers,
                    focus: selection_focus,
                },
                None => DeferredSelection::Object(None),
            };
            self.select_from_panel(ui.ctx(), selection);
        }
    }

    pub(super) fn inspector_panel(&mut self, ui: &mut egui::Ui, env: PaneEnv) {
        let owner = self.inspector_owner();
        let _document = component_field::draft_document(ui, owner);
        ui.push_id(owner, |ui| self.inspector_contents(ui, env));
        if self.finish_inspector_lock_click() {
            ui.ctx().request_repaint();
        }
    }

    fn inspector_contents(&mut self, ui: &mut egui::Ui, env: PaneEnv) {
        let ctx = ui.ctx().clone();
        // An inspected Text, Input Field or Dropdown uses the project's Game
        // Fonts.
        if self
            .inspected_index
            .and_then(|index| self.session.scene().objects.get(index))
            .is_some_and(|object| {
                object.components.iter().any(|component| {
                    matches!(
                        component.kind,
                        Component::UiText(_)
                            | Component::UiInputField(_)
                            | Component::UiDropdown(_)
                    )
                })
            })
        {
            let fonts = self.game_project_fonts().fonts.clone();
            let paths = fonts.paths().map(str::to_owned).collect();
            let direction = self.preview_text_direction();
            component_text_preview::set_fonts(&ctx, fonts, direction);
            crate::scene_editor::component_workspace::component_game_ui::set_font_choices(
                &ctx, paths,
            );
        }
        self.scene_files.refresh(
            self.assets.as_ref().map(rot_assets::AssetStore::root),
            false,
        );
        let PaneEnv {
            blocked,
            transform_active,
            popup_was_open,
            build_open,
            asset_dialog,
            escape_pressed,
        } = env;
        if transform_active {
            ui.disable();
        }
        if self
            .rejected_camera_output_revision
            .is_some_and(|revision| {
                revision != self.session.revision()
                    || self.runtime.in_play_mode() && !self.edit_scene_during_play
                    || !blocked && escape_pressed && !popup_was_open
            })
        {
            self.rebuild_draft();
        }
        // A locked Inspector keeps its objects when an asset is clicked.
        if self.asset_browser.selected.is_some() && !self.inspector_locked() {
            egui::ScrollArea::both()
                .id_salt("asset_inspector")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.asset_browser.has_several() {
                        self.several_assets_inspector(ui, blocked);
                        return;
                    }
                    let actions = self.asset_browser_actions(blocked);
                    self.set_asset_shortcuts();
                    if let Some((id, kind)) = self.asset_browser.selected_usage_asset() {
                        if ui
                            .add_enabled(
                                !blocked && !self.authored_edit_pending(),
                                egui::Button::new(Text::TextureFindUses.plain()),
                            )
                            .clicked()
                        {
                            self.begin_asset_uses(id.to_owned(), kind);
                        }
                    }
                    self.update_sound_audition();
                    if let Some(asset) = self.asset_browser.inspect(
                        ui,
                        &self.meshes,
                        #[cfg(target_os = "linux")]
                        self.assets.as_ref(),
                        actions,
                    ) {
                        self.place_asset(&asset, None);
                    }
                    #[cfg(any(target_os = "linux", windows))]
                    {
                        self.asset_address_controls(ui, blocked);
                        self.asset_label_controls(ui, blocked);
                    }
                    self.sound_audition_controls(ui, blocked);
                    self.physics_material_inspector(ui, blocked);
                    self.sprite_atlas_inspector(ui, blocked);
                    self.texture_import_controls(ui, blocked);
                    #[cfg(any(target_os = "linux", windows))]
                    self.import_scale_controls(ui, blocked);
                    self.model_shape_controls(ui);
                    #[cfg(any(target_os = "linux", windows))]
                    self.model_lod_controls(ui, blocked);
                    #[cfg(any(target_os = "linux", windows))]
                    self.model_retarget_controls(ui, blocked);
                });
            return;
        }
        if self.runtime.in_play_mode() {
            let lock = (!self.inspected().is_empty()).then_some(self.inspector_lock.is_some());
            let mut lock_clicked = false;
            ui.horizontal_wrapped(|ui| {
                if let Some(locked) = lock {
                    lock_clicked = super::inspector_lock::lock_button(ui, locked, !blocked);
                }
                ui.selectable_value(
                    &mut self.edit_scene_during_play,
                    false,
                    Text::ComponentPlayValues.plain(),
                );
                ui.selectable_value(
                    &mut self.edit_scene_during_play,
                    true,
                    Text::ComponentSceneValues.plain(),
                );
            });
            self.inspector_lock_clicked |= lock_clicked;
            if !self.edit_scene_during_play {
                let frame = self.live_inspector_frame().cloned();
                let inspected_index = self.inspected_index;
                let runtime_index = self.inspected_runtime_index();
                let declared = self.script_metadata(
                    inspected_index.and_then(|index| self.session.scene().objects.get(index)),
                );
                let outcome = egui::ScrollArea::both()
                    .id_salt("play_values")
                    .show(ui, |ui| {
                        crate::focus::scroll_focus_into_view(ui);
                        self.selected_camera_preview(ui);
                        let authored = inspected_index
                            .and_then(|index| self.session.scene().objects.get(index));
                        component_live::show(
                            ui,
                            frame.as_ref(),
                            self.inspector_lock.as_ref().unwrap_or(&self.selection),
                            inspected_index,
                            authored,
                            runtime_index,
                            self.assets.as_ref(),
                            self.physics_settings.sorting_layers(),
                            (&self.editor_scripts, &declared),
                            &mut self.live_inspector,
                        )
                    })
                    .inner;
                if let Some(patch) = outcome.patch {
                    if self.runtime.submit_live_patch(patch) {
                        ui.ctx().request_repaint();
                    }
                }
                if outcome.apply_to_scene {
                    let ids = self.inspected().clone();
                    if self.apply_play_values_of(&ids) {
                        ui.ctx().request_repaint();
                    }
                }
                return;
            }
        } else {
            self.edit_scene_during_play = false;
            self.live_inspector.reset();
        }
        // The search field sits in the header row, inside the scroll area.
        let panel = ui.max_rect();
        let search = crate::ui_kit::filter::begin(ui, self.inspector_search.applied());
        if self.multi_draft.is_some() {
            let (focused, down, pressed, released) = ui.input(|input| {
                (
                    input.focused,
                    input.pointer.button_down(egui::PointerButton::Primary),
                    input.pointer.button_pressed(egui::PointerButton::Primary),
                    input.pointer.button_released(egui::PointerButton::Primary),
                )
            });
            let scrub_suppressed = self.inspector_scrub_release
                != viewport_transform::PointerRelease::Idle
                && self.inspector_scrub_release.suppress(
                    ui.ctx().cumulative_frame_nr(),
                    down,
                    pressed,
                    released,
                );
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::focus::scroll_focus_into_view(ui);
                    self.multi_inspector(
                        ui,
                        blocked,
                        scrub_suppressed,
                        focused,
                        escape_pressed,
                        panel,
                    )
                });
        } else {
            let (focused, down, pressed, released) = ui.input(|input| {
                (
                    input.focused,
                    input.pointer.button_down(egui::PointerButton::Primary),
                    input.pointer.button_pressed(egui::PointerButton::Primary),
                    input.pointer.button_released(egui::PointerButton::Primary),
                )
            });
            let scrub_suppressed = self.inspector_scrub_release
                != viewport_transform::PointerRelease::Idle
                && self.inspector_scrub_release.suppress(
                    ui.ctx().cumulative_frame_nr(),
                    down,
                    pressed,
                    released,
                );
            // Wide fields scroll within the Inspector.
            egui::ScrollArea::both()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    crate::focus::scroll_focus_into_view(ui);
                    let rejected_before = self
                        .rejected_camera_output_revision
                        .and_then(|_| self.draft.clone());
                    let mut submit = false;
                    let mut transform_edit = component_inspector::TransformEdit::default();
                    let mut transform_before = None;
                    self.settle_value_preview(ui, escape_pressed || !focused || blocked);
                    self.selected_camera_preview(ui);
                    let locked = self.inspector_lock.is_some();
                    let mut lock_clicked = false;
                    if let Some(draft) = &mut self.draft {
                        ui.horizontal(|ui| {
                            use crate::ui_kit::tokens::{CONTROL_HEIGHT, ICON};
                            lock_clicked = super::inspector_lock::lock_button(ui, locked, !blocked);
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(ICON, ROW_HEIGHT),
                                egui::Sense::hover(),
                            );
                            Icon::for_object(draft).paint(
                                ui.painter(),
                                rect.center(),
                                egui::Stroke::new(1.2, editor_theme::colors(ui).secondary),
                            );
                            let search_width = super::inspector_search::InspectorSearch::width(
                                ui.available_width(),
                            );
                            let width = (ui.available_width()
                                - CONTROL_HEIGHT
                                - search_width
                                - 2.0 * ui.spacing().item_spacing.x)
                                .max(0.0);
                            let before = draft.name.clone();
                            let _recoverable = component_field::draft_object_part(
                                ui,
                                &draft.id,
                                &before,
                                Text::ComponentName.plain(),
                            );
                            #[cfg(test)]
                            component_field::remember_test_field(
                                ui,
                                Text::ComponentName,
                                ui.next_auto_id(),
                            );
                            let name = component_field::text(ui, &mut draft.name, |edit| {
                                edit.hint_text(Text::ComponentName.plain())
                                    .desired_width(width)
                                    .min_size(egui::vec2(width, CONTROL_HEIGHT))
                            });
                            crate::ui_kit::name_control(
                                &name,
                                egui::Role::TextInput,
                                Text::ComponentName.plain(),
                                Some(&draft.name),
                            );
                            name.on_hover_text(Text::ObjectNameTip.plain());
                            if draft.name != before {
                                component_field::note(ui, Text::ComponentName);
                            }
                            let enabled = ui
                                .add_sized(
                                    [CONTROL_HEIGHT, CONTROL_HEIGHT],
                                    egui::Checkbox::without_text(&mut draft.enabled),
                                )
                                .on_hover_text(Text::ObjectEnabledTip.plain());
                            enabled.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::CheckBox,
                                    enabled.enabled(),
                                    draft.enabled,
                                    Text::ComponentEnabled.plain(),
                                )
                            });
                            self.inspector_search.show(ui, panel, search_width);
                        });
                        self.inspector_search.note(ui);
                        ui.add_enabled_ui(!blocked, |ui| {
                            let current = self
                                .physics_settings
                                .effective_layer(draft.layer_assignment());
                            if let Some(assignment) =
                                super::component_physics_settings::object_layer(
                                    ui,
                                    &self.physics_settings,
                                    Some(current),
                                )
                            {
                                draft.set_layer_assignment(assignment);
                                component_field::note(ui, Text::PhysicsLayer);
                            }
                            super::component_declared_properties::tags(ui, draft);
                        });
                        transform_before = Some(draft.transform.clone());
                        let frame = crate::ui_kit::inspector_card(ui);
                        let card = ui.make_persistent_id("inspector-transform-card");
                        transform_edit = crate::ui_kit::filter::frame_card(
                            ui,
                            frame,
                            card,
                            Text::ComponentTransform.plain(),
                            |ui| {
                                ui.set_min_width(ui.available_width());
                                component_inspector::transform(ui, draft)
                            },
                        );
                        submit |= transform_edit.submit;
                    }
                    self.inspector_lock_clicked |= lock_clicked;
                    if scrub_suppressed {
                        if let (Some(draft), Some(before)) = (&mut self.draft, transform_before) {
                            draft.transform = before;
                        }
                    } else if self.inspector_scrub.is_some()
                        && (escape_pressed
                            || !focused
                            || blocked
                            || self
                                .inspector_scrub
                                .as_ref()
                                .is_some_and(|scrub| scrub.revision() != self.session.revision()))
                    {
                        let mut restored = None;
                        if let (Some(scrub), Some(draft)) =
                            (self.inspector_scrub.take(), &mut self.draft)
                        {
                            if let Some(&(idx, ref original)) = scrub.originals().first() {
                                draft.transform = original.clone();
                                restored = Some((idx, original.clone()));
                            }
                        }
                        if let Some((idx, original)) = restored {
                            self.submit_live_transforms([(idx, original)]);
                        }
                        self.inspector_scrub_release = viewport_transform::PointerRelease::Pending;
                        if escape_pressed {
                            ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                            });
                        }
                        ui.ctx().request_repaint();
                    } else if transform_edit.dragging {
                        if self.inspector_scrub.is_none() {
                            if let Some(index) = self.inspected_index {
                                self.inspector_scrub = self.begin_inspector_scrub(vec![index]);
                            }
                        }
                        let mut staged = None;
                        if let (Some(scrub), Some(draft)) = (&mut self.inspector_scrub, &self.draft)
                        {
                            if scrub.stage(std::slice::from_ref(&draft.transform)) {
                                if let Some(idx) = self.inspected_index {
                                    staged = Some((idx, draft.transform.clone()));
                                }
                            }
                            ui.ctx().request_repaint();
                        }
                        if let Some((idx, transform)) = staged {
                            self.submit_live_transforms([(idx, transform)]);
                        }
                    } else if transform_edit.released {
                        self.inspector_scrub = None;
                        submit = true;
                        ui.ctx().request_repaint();
                    } else if self.inspector_scrub.is_some() {
                        self.inspector_scrub = None;
                        ui.ctx().request_repaint();
                    }
                    if self.inspected_index.is_some() {
                        self.local_transform_menu(ui);
                        self.parent_ui(ui);
                        self.prefab_inspector(ui, blocked);
                        self.prefab_overrides_ui(ui, blocked);
                        if self.draft.is_some() {
                            let allow_new = self.material_controls();
                            let collider_edit = self.collider_inspector_state();
                            let driven_by_layout = self
                                .inspected_index
                                .and_then(|owner| self.canvas_layout_parent(owner))
                                .is_some();
                            // A control that came or went here would take the
                            // field from under a number being dragged.
                            let allow_mesh_reveal = !self.edit_pending_beside_value();
                            let allow_inspector_actions =
                                allow_mesh_reveal && !self.runtime.in_play_mode();
                            let kept = self
                                .begin_value_drag(ui, blocked || scrub_suppressed)
                                .then(|| self.draft.clone())
                                .flatten();
                            let previewed = self.show_previewed_values();
                            let animation_preview = self
                                .animation_preview
                                .as_ref()
                                .map(component_animation_preview::AnimationPreview::controls);
                            let property_metadata = self.selected_script_metadata();
                            let script_block = self
                                .editor_script_block()
                                .or(blocked.then_some(Text::EditorScriptUnavailable.plain()));
                            let references = super::component_declared_properties::References {
                                revision: self.session.revision(),
                                audio: &self.audio_settings,
                                objects: &self.session.scene().objects,
                                assets: self.assets.as_ref(),
                                prefabs: &self.prefab_files,
                                materials: &self.material_files,
                                scenes: self.scene_files.files(),
                            };
                            #[cfg(any(target_os = "linux", windows))]
                            let probe =
                                self.probe_bake_controls(allow_inspector_actions && !blocked);
                            #[cfg(not(any(target_os = "linux", windows)))]
                            let probe = Default::default();
                            let link_bindings = self.physics_debug.current_link_bindings(
                                self.session.revision(),
                                self.material_asset_revision(),
                            );
                            let path_mesh_made = self
                                .preview
                                .as_ref()
                                .ok()
                                .and_then(|preview| preview.path_mesh(self.selected_index?));
                            let edits = component_inspector::components(
                                ui,
                                self.draft.as_mut().expect("selected draft"),
                                &self.meshes,
                                self.assets.as_ref(),
                                &self.session.scene().materials,
                                &self.material_files,
                                component_inspector::ComponentControls {
                                    card_generations: &self.card_generations,
                                    link_bindings,
                                    property_metadata: &property_metadata,
                                    references: &references,
                                    actions: &self.input_action_map,
                                    scene_objects: &self.session.scene().objects,
                                    lighting_objects: self.prefab_stage.is_none().then(|| {
                                        self.open_scenes
                                            .view
                                            .as_ref()
                                            .map_or(&self.session.scene().objects, |view| {
                                                &view.objects
                                            })
                                            .as_slice()
                                    }),
                                    driven_by_layout,
                                    asset_browser: &self.asset_browser,
                                    allow_new_material: allow_new,
                                    allow_light_aim: allow_inspector_actions,
                                    allow_sound_cues: allow_inspector_actions && !blocked,
                                    sound_audition: &mut self.sound_audition,
                                    allow_script_properties: allow_mesh_reveal && !blocked,
                                    diagnostic: self.runtime.diagnostic.as_ref(),
                                    collider_edit: &collider_edit,
                                    clipboard: self.workspace.component_clipboard.as_ref(),
                                    legacy_display: self.session.scene().display
                                        == rot_scene::DisplayProfile::LegacySdr,
                                    shafts_hidden: super::component_light_shafts::hidden_by(
                                        self.session.scene().display,
                                        self.session.scene().fog.as_ref(),
                                    ),
                                    sorting_layers: self.physics_settings.sorting_layers(),
                                    collision_layers: &self.physics_settings,
                                    allow_collider_fit: allow_inspector_actions && !blocked,
                                    allow_mesh_reveal: allow_mesh_reveal && !blocked,
                                    collider_fit_feedback: self
                                        .collider_fit_feedback
                                        .as_ref()
                                        .filter(|(revision, _, _)| {
                                            *revision == self.session.revision()
                                        })
                                        .map(|(_, id, hint)| (id.as_str(), *hint)),
                                    animation_preview,
                                    allow_animation_preview: allow_inspector_actions && !blocked,
                                    probe,
                                    animation_clips: &self.animation_clip_files,
                                    timeline_files: &self.timeline_files,
                                    timeline_sequences: &self.timeline_sequences,
                                    physics_material_files: &self.physics_material_files,
                                    path_mesh_made: path_mesh_made.as_deref(),

                                    reveal: self
                                        .asset_use_reveal
                                        .as_ref()
                                        .map(|(_, id)| id.as_str()),
                                    editor_script_buttons:
                                        super::editor_scripts::buttons::Buttons::new(
                                            &self.editor_scripts,
                                            script_block,
                                        ),
                                },
                            );
                            self.restore_previewed_values(previewed);
                            let live = kept.is_some() && component_field::end_live(ui);
                            let edits = if let (true, Some(row)) = (live, self.inspected_index) {
                                // Only the picture changes until release. What
                                // the fields asked for meanwhile goes with the
                                // draft they changed.
                                if let Some(dragged) = std::mem::replace(&mut self.draft, kept) {
                                    let started = std::time::Instant::now();
                                    let objects = vec![(row, dragged)];
                                    self.stage_value_preview(ui.ctx(), objects, started);
                                }
                                component_inspector::ComponentEdits::default()
                            } else {
                                self.finish_value_preview(ui.ctx());
                                edits
                            };
                            if let Some(id) =
                                crate::scene_editor::component_animator_rows::take_graph_request(
                                    ui.ctx(),
                                )
                            {
                                self.open_animator_graph(id);
                            }
                            if crate::scene_editor::component_behavior_tree::take_graph_request(
                                ui.ctx(),
                            ) {
                                self.open_behavior_tree_graph();
                            }
                            submit |= edits.submit;
                            if let Some((index, component_menu::Action::OpenHelp)) = edits.menu {
                                if let Some(anchor) = self
                                    .draft
                                    .as_ref()
                                    .and_then(|draft| draft.components.get(index))
                                    .map(|item| {
                                        crate::scene_editor::component_help::anchor(&item.kind)
                                    })
                                {
                                    self.documentation.open_at(
                                        crate::scene_editor::component_help::REFERENCE_PATH,
                                        Some(&anchor),
                                    );
                                }
                            } else if let Some((index, action)) = edits.menu {
                                let asset_revision = self.material_asset_revision();
                                if let Some(draft) = self.draft.as_mut() {
                                    if !matches!(action, component_menu::Action::Copy) {
                                        if let Some(item) = draft.components.get(index) {
                                            self.animator_draft_revisions
                                                .insert(item.id.clone(), asset_revision);
                                        }
                                    }
                                    component_menu::apply(
                                        action,
                                        draft,
                                        index,
                                        &mut self.workspace.component_clipboard,
                                    );
                                    component_field::note(ui, action.label());
                                }
                            }
                            if let Some((id, revision)) = edits.animator_revision {
                                self.animator_draft_revisions.insert(id, revision);
                            }
                            if !blocked
                                && !scrub_suppressed
                                && !transform_edit.dragging
                                && (submit || self.inspector_changed())
                                && rejected_before
                                    .as_ref()
                                    .is_none_or(|before| self.draft.as_ref() != Some(before))
                            {
                                self.keep_timeline_preview_across(|editor| {
                                    editor.commit_inspector(ui, None);
                                });
                            }
                            for note in edits.group_notes {
                                self.console.push(
                                    crate::console::Level::Info,
                                    Text::ComponentScript.plain(),
                                    note,
                                );
                            }
                            if let Some(target) = edits.script_reveal {
                                self.reveal_script_reference(target);
                                ui.ctx().request_repaint();
                            }
                            if let Some(file) = edits.open_beside {
                                self.open_part_beside(&file);
                                ui.ctx().request_repaint();
                            }
                            if let Some(id) = edits.mesh_reveal {
                                self.reveal_mesh_in_assets(&id);
                                ui.ctx().request_repaint();
                            }
                            if let Some(id) = edits.collider {
                                self.toggle_collider_mode(id);
                            }
                            if let Some(edit) = edits.animation_preview {
                                let owner = self.draft.as_ref().expect("selected draft").id.clone();
                                self.apply_animation_preview_ui(&owner, edit);
                            }
                            if let Some((clip, value)) = edits.animation_clip {
                                if let Err(error) = self.edit_animation_clip(&clip, &value) {
                                    self.console.push(
                                        crate::console::Level::Warning,
                                        "Animation",
                                        error.to_string(),
                                    );
                                }
                            }
                            if let Some(id) = edits.collider_fit {
                                self.begin_collider_fit(id);
                            }
                            if let Some(id) = edits.light_aim {
                                self.begin_light_aim(id);
                            }
                            #[cfg(any(target_os = "linux", windows))]
                            if let Some((component, action)) = edits.light_probe {
                                self.edit_light_probe(ui.ctx(), component, action);
                            }
                            #[cfg(any(target_os = "linux", windows))]
                            if let Some((component, action)) = edits.reflection_probe {
                                self.edit_reflection_probe(ui.ctx(), component, action);
                            }
                            self.camera_controls(ui);
                            if let Some(request) = edits.sensor_binding {
                                self.begin_sensor_binding(request);
                            }
                            if let Some(trigger) = edits.manual_property_menu_focus {
                                self.manual_property_menu_focus = Some(trigger);
                            }
                            if let Some(request) = edits.script_property {
                                self.begin_script_property(request);
                            }
                            if let Some(request) = edits.sound_cue {
                                self.begin_sound_cue(request);
                            }
                            if let Some(request) = edits.material {
                                self.begin_material(request);
                            }
                            if let Some(click) = edits.editor_script {
                                self.press_editor_script_button(click, ui.ctx());
                            }
                        }
                        self.draw_foliage_inspector(ui, blocked);
                        self.draw_tilemap_inspector(ui, blocked);
                        if let Some(error) = &self.inspector_error {
                            crate::ui_kit::status_warning(ui, error);
                        }
                        ui.add_enabled_ui(self.can_add_components(blocked), |ui| {
                            if let Some(kind) = self.draft.as_ref().and_then(|draft| {
                                self.component_picker.show(ui, draft, self.assets.as_ref())
                            }) {
                                self.add_component(kind);
                            }
                        });
                    }
                });
        }
        let matched = search.finish();
        self.inspector_search.finish(&ctx, matched);
        if !build_open
            && !asset_dialog
            && !self.play_checks.open
            && !self.close_pending
            && self.project_switch.is_none()
            && self.open_path.is_none()
            && self.scene_picker.is_none()
            && self.new_scene.is_none()
            && !self.surface_edit_pending()
            && !self.project_scripts_question_open()
            && self.project_settings.is_none()
            && self.collider_tool.mode().is_none()
            && !popup_was_open
            && !egui::Popup::is_any_open(&ctx)
            && !component_timeline::sheet_drag_active(&ctx)
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.rebuild_draft();
        }
    }
}

/// The modifiers held when the primary button was released this frame.
pub(super) fn release_modifiers(input: &egui::InputState) -> Option<egui::Modifiers> {
    input.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton {
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
            ..
        } => Some(*modifiers),
        _ => None,
    })
}

#[cfg(test)]
#[path = "dock_layouts_tests.rs"]
mod dock_layouts_tests;

#[cfg(test)]
#[path = "dock_popout_tests.rs"]
mod dock_popout_tests;
#[cfg(test)]
#[path = "dock_views_tests.rs"]
mod dock_views_tests;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "build_result_tests.rs"]
mod build_result_tests;

#[cfg(test)]
#[path = "documentation_window_tests.rs"]
mod documentation_window_tests;

#[cfg(test)]
#[path = "tooltip_audit_tests.rs"]
mod tooltip_audit_tests;

#[cfg(all(test, target_os = "linux"))]
pub(super) fn pane_rect_for_test(editor: &ComponentWorkspace, pane: Pane) -> egui::Rect {
    tests::pane_rect(editor, pane)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
    };
    use rot_scene::{Scene, Session, Transform};

    pub(super) struct Rig {
        pub(super) dir: tempfile::TempDir,
        pub(super) ctx: egui::Context,
        pub(super) time: f64,
    }

    impl Rig {
        pub(super) fn new() -> Self {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            Self {
                dir: tempfile::tempdir().unwrap(),
                ctx,
                time: 0.0,
            }
        }

        pub(super) fn state(&self) -> PathBuf {
            self.dir.path().join("editor.json")
        }

        pub(super) fn editor_with(&self, scene: ComponentScene) -> ComponentWorkspace {
            let path = self.dir.path().join("scene.scene.json");
            let _ = std::fs::remove_file(&path);
            crate::scene_editor::save_scene_in_project(&scene, &path);
            let mut editor =
                ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
            editor.adopt_workspace(Workspace::at_for_test(self.state()));
            editor
        }

        pub(super) fn editor(&self) -> ComponentWorkspace {
            self.editor_with(
                ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap(),
            )
        }

        pub(super) fn frame_at(
            &mut self,
            editor: &mut ComponentWorkspace,
            size: egui::Vec2,
            viewport: bool,
            events: Vec<egui::Event>,
        ) {
            self.time += 1.0 / 60.0;
            let mut output = self.ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, viewport);
                },
            );
            output.textures_delta.clear();
        }

        pub(super) fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
            self.frame_at(editor, egui::vec2(1280.0, 800.0), true, events);
        }
    }

    pub(super) fn pane_rect(editor: &ComponentWorkspace, pane: Pane) -> egui::Rect {
        let tree = editor.dock.as_ref().unwrap();
        tree.tiles.rect(tile_of(tree, pane).unwrap()).unwrap()
    }

    pub(super) fn parent_of(editor: &ComponentWorkspace, pane: Pane) -> Option<TileId> {
        let tree = editor.dock.as_ref().unwrap();
        tree.tiles.parent_of(tile_of(tree, pane).unwrap())
    }

    pub(super) fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn delete_and_duplicate_shortcuts_work_from_a_focused_hierarchy_row() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        let scene = editor.session.scene().clone();
        let first = scene.objects[0].id.clone();
        let key = |key, modifiers, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        };
        let chord = |k, modifiers| vec![key(k, modifiers, true), key(k, modifiers, false)];
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;

        // A row focused by the keyboard, as after arrow keys or Tab.
        editor.select(Some(first.clone()));
        editor.hierarchy_focus = Some((0, false));
        rig.frame(&mut editor, vec![]);
        assert!(editor.hierarchy_clipboard_focus.is_some());
        assert!(rig.ctx.egui_wants_keyboard_input(), "the row has focus");

        rig.frame(&mut editor, chord(egui::Key::D, ctrl));
        assert_eq!(
            editor.session.scene().objects.len(),
            scene.objects.len() + 1,
            "Ctrl+D duplicates the selected object"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        editor.select(Some(first.clone()));
        editor.hierarchy_focus = Some((0, false));
        rig.frame(&mut editor, vec![]);
        rig.frame(&mut editor, chord(egui::Key::Delete, egui::Modifiers::NONE));
        assert!(
            !editor
                .session
                .scene()
                .objects
                .iter()
                .any(|object| object.id == first),
            "Delete removes the selected object"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        // The tool keys act from a focused row as they do from the Scene.
        editor.select(Some(first.clone()));
        editor.hierarchy_focus = Some((0, false));
        rig.frame(&mut editor, vec![]);
        assert!(rig.ctx.egui_wants_keyboard_input(), "the row has focus");
        let tool = |editor: &ComponentWorkspace| {
            editor
                .transform_tool
                .enabled
                .then_some(editor.transform_tool.tool)
        };
        for (key, expected) in [
            (egui::Key::W, Some(Tool::Translate)),
            (egui::Key::E, Some(Tool::Rotate)),
            (egui::Key::R, Some(Tool::Scale)),
            (egui::Key::Q, None),
            (egui::Key::W, Some(Tool::Translate)),
        ] {
            rig.frame(&mut editor, chord(key, egui::Modifiers::NONE));
            assert_eq!(tool(&editor), expected, "{key:?} from a focused row");
        }
        // Ctrl+A from a focused row selects every listed object.
        rig.frame(&mut editor, chord(egui::Key::A, ctrl));
        assert_eq!(editor.selection.len(), scene.objects.len());
        editor.select(Some(first.clone()));
        editor.hierarchy_focus = Some((0, false));
        rig.frame(&mut editor, vec![]);
        // Frame from a focused row runs and reports nothing wrong.
        editor.error = None;
        rig.frame(&mut editor, chord(egui::Key::F, egui::Modifiers::NONE));
        assert_eq!(editor.error, None);
        assert_eq!(
            editor.session.scene(),
            &scene,
            "none of these edit the scene"
        );

        // While a row is being renamed, keys edit the text, not the scene or the tool.
        editor.select(Some(first.clone()));
        editor.begin_hierarchy_rename(0, false);
        rig.frame(&mut editor, vec![]);
        assert!(rig.ctx.text_edit_focused());
        rig.frame(&mut editor, chord(egui::Key::Delete, egui::Modifiers::NONE));
        rig.frame(&mut editor, chord(egui::Key::E, egui::Modifiers::NONE));
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(tool(&editor), Some(Tool::Translate), "E typed text");
    }

    #[test]
    fn animate_materials_gives_the_scene_view_a_clock_only_when_ticked() {
        let mut rig = Rig::new();
        let plain = rig.editor().session.scene().clone();
        let mut shaded = plain.clone();
        shaded.materials.insert(
            "striped".into(),
            rot_scene::OpaqueMaterial {
                surface_shader: Some(
                    "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base * fract(time); }"
                        .into(),
                ),
                ..Default::default()
            },
        );
        // Frames until the editor has nothing more to draw on its own.
        let settle = |rig: &mut Rig, editor: &mut ComponentWorkspace| {
            for _ in 0..8 {
                rig.frame(editor, vec![]);
            }
        };

        let mut editor = rig.editor_with(shaded.clone());
        settle(&mut rig, &mut editor);
        assert_eq!(editor.view.navigation.shader_time, None, "off by default");
        let idle = rig.ctx.has_requested_repaint();
        assert!(!idle, "a settled editor asks for no frames");

        editor.view.animate_materials = Some(std::time::Instant::now());
        rig.frame(&mut editor, vec![]);
        let first = editor
            .view
            .navigation
            .shader_time
            .expect("ticked: the view has a clock");
        assert!(
            rig.ctx.has_requested_repaint(),
            "a shader to animate asks for frames"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        rig.frame(&mut editor, vec![]);
        let second = editor.view.navigation.shader_time.unwrap();
        assert!(
            second >= first + 0.015,
            "the clock runs: {first} -> {second}"
        );

        editor.view.animate_materials = None;
        settle(&mut rig, &mut editor);
        assert_eq!(editor.view.navigation.shader_time, None, "unticked again");
        assert_eq!(
            rig.ctx.has_requested_repaint(),
            idle,
            "and as idle as before"
        );

        // With no shader source in the scene the box asks for no frames.
        let mut editor = rig.editor_with(plain);
        settle(&mut rig, &mut editor);
        let idle = rig.ctx.has_requested_repaint();
        editor.view.animate_materials = Some(std::time::Instant::now());
        settle(&mut rig, &mut editor);
        assert!(editor.view.navigation.shader_time.is_some());
        assert_eq!(
            rig.ctx.has_requested_repaint(),
            idle,
            "nothing to animate: no extra frames"
        );
    }

    #[test]
    fn object_clipboard_shortcuts_use_the_focused_row_and_scene() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        let mut scene = editor.session.scene().clone();
        let root = scene.objects[0].id.clone();
        scene.objects[1].parent = Some(root.clone());
        editor = rig.editor_with(scene.clone());
        editor.select(Some(root.clone()));
        editor.hierarchy_focus = Some((0, false));
        rig.frame(&mut editor, vec![]);
        assert!(editor.hierarchy_clipboard_focus.is_some());

        let key = |key, modifiers, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        };
        let chord = |k, modifiers| vec![key(k, modifiers, true), key(k, modifiers, false)];
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let initial_history = editor.session.history_position();
        rig.frame(&mut editor, chord(egui::Key::C, ctrl));
        assert!(editor.object_clip.is_some());
        assert_eq!(editor.session.history_position(), initial_history);

        editor.begin_hierarchy_rename(0, false);
        rig.frame(&mut editor, vec![]);
        assert!(rig.ctx.text_edit_focused());
        rig.frame(
            &mut editor,
            [
                chord(egui::Key::X, ctrl),
                vec![egui::Event::Paste("New name".into())],
            ]
            .concat(),
        );
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.history_position(), initial_history);
        rig.frame(&mut editor, chord(egui::Key::Escape, egui::Modifiers::NONE));
        rig.frame(&mut editor, vec![]);

        rig.frame(&mut editor, chord(egui::Key::X, ctrl));
        assert!(!editor
            .session
            .scene()
            .objects
            .iter()
            .any(|object| object.id == root));
        assert_eq!(editor.session.history_position().0, initial_history.0 + 1);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        // Click the Scene independently of the Hierarchy's previous focus.
        let scene_point = pane_rect(&editor, Pane::Scene).center();
        rig.frame(&mut editor, vec![egui::Event::PointerMoved(scene_point)]);
        rig.frame(&mut editor, vec![button(scene_point, true)]);
        rig.frame(&mut editor, vec![button(scene_point, false)]);
        rig.frame(&mut editor, vec![key(egui::Key::V, ctrl, true)]);
        assert_eq!(
            editor.session.scene().objects.len(),
            scene.objects.len() + 2
        );
        assert_eq!(editor.session.history_position().0, initial_history.0 + 1);
        rig.frame(&mut editor, vec![key(egui::Key::V, ctrl, true)]);
        assert_eq!(editor.session.history_position().0, initial_history.0 + 1);
        rig.frame(
            &mut editor,
            [
                vec![key(egui::Key::V, ctrl, false)],
                chord(egui::Key::Z, ctrl),
            ]
            .concat(),
        );
        assert_eq!(editor.session.scene(), &scene);

        // Use a remapped binding on the Scene.
        let paste = editor
            .workspace
            .prefs
            .bindings
            .iter_mut()
            .find(|binding| binding.action == Action::Paste)
            .unwrap();
        paste.key = Some(egui::Key::J);
        rig.frame(&mut editor, chord(egui::Key::V, ctrl));
        assert_eq!(editor.session.scene(), &scene);
        editor.show_pane(Pane::Scene, true);
        rig.frame(&mut editor, vec![]);
        assert!(editor.scene_clipboard_anchor.is_some());
        assert!(editor.object_clipboard_shortcuts(&rig.ctx, false));
        let platform_command = egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND;
        rig.frame(&mut editor, chord(egui::Key::J, platform_command));
        assert_eq!(
            editor.session.scene().objects.len(),
            scene.objects.len() + 2
        );
        assert_eq!(editor.session.history_position().0, initial_history.0 + 1);
    }

    #[test]
    fn split_without_game_camera_only_cancels_game_debug_capture() {
        let mut rig = Rig::new();
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("split")).unwrap()).unwrap();
        let mut editor = rig.editor_with(scene);
        editor.command(Action::SplitSceneAndGame);
        editor.show_pane(Pane::FrameDebugger, false);
        rig.frame(&mut editor, vec![]);

        editor.frame_debugger.arm_for_test();
        rig.frame(&mut editor, vec![]);
        assert!(editor.frame_debugger.request().is_some());

        editor.focused_view = rot_render::ViewKey::Game;
        rig.frame(&mut editor, vec![]);
        assert!(editor.frame_debugger.request().is_none());
    }

    #[test]
    fn split_view_keeps_game_focus_after_dock_reorder_and_resize() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        rig.frame(&mut editor, vec![]);
        editor.command(Action::SplitSceneAndGame);
        rig.frame(&mut editor, vec![]);
        let scene = pane_rect(&editor, Pane::Scene);
        let game = pane_rect(&editor, Pane::Game);
        assert!(scene.right() <= game.left());
        assert!(editor.live_views().contains(&rot_render::ViewKey::Scene));
        assert!(editor.live_views().contains(&rot_render::ViewKey::Game));

        rig.frame(
            &mut editor,
            vec![
                egui::Event::PointerMoved(game.center()),
                button(game.center(), true),
            ],
        );
        rig.frame(&mut editor, vec![button(game.center(), false)]);
        assert!(editor.game_view_active());

        let tree = editor.dock.as_mut().unwrap();
        let game_tabs = tree
            .tiles
            .parent_of(tile_of(tree, Pane::Game).unwrap())
            .unwrap();
        let split = tree.tiles.parent_of(game_tabs).unwrap();
        tree.move_tile_to_container(game_tabs, split, 0, true);
        rig.frame_at(&mut editor, egui::vec2(1380.0, 820.0), true, vec![]);
        assert!(pane_rect(&editor, Pane::Game).right() <= pane_rect(&editor, Pane::Scene).left());
        assert!(editor.game_view_active());

        editor.hide_pane(Pane::Game);
        rig.frame(&mut editor, vec![]);
        assert!(!editor.live_views().contains(&rot_render::ViewKey::Game));
        assert!(editor.live_views().contains(&rot_render::ViewKey::Scene));
        editor.show_pane(Pane::Game, false);
        rig.frame(&mut editor, vec![]);
        assert!(editor.live_views().contains(&rot_render::ViewKey::Game));
    }

    #[test]
    fn split_views_and_camera_preview_present_one_paused_step() {
        let mut rig = Rig::new();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let object = &mut scene.objects[0];
        let owner = object.id.clone();
        object.components.push(ComponentInstance {
            id: "preview-camera".into(),
            enabled: true,
            kind: Component::Camera {
                view: rot_scene::component_scene::CameraView::transform_perspective(40.0),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        });
        let mut editor = rig.editor_with(scene);
        editor.select(Some(owner));
        editor.command(Action::SplitSceneAndGame);
        rig.frame(&mut editor, vec![]);
        assert!(editor
            .live_views()
            .contains(&rot_render::ViewKey::CameraPreview));

        editor.command(Action::Step);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            rig.frame(&mut editor, vec![]);
            if editor
                .runtime
                .displayed_frame()
                .is_some_and(|frame| frame.tick >= 1)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                editor.runtime.status
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        for _ in 0..3 {
            rig.frame(&mut editor, vec![]);
            assert_eq!(editor.runtime.displayed_frame().unwrap().tick, 1);
            assert!(editor.live_views().contains(&rot_render::ViewKey::Scene));
            assert!(editor.live_views().contains(&rot_render::ViewKey::Game));
            assert!(editor
                .live_views()
                .contains(&rot_render::ViewKey::CameraPreview));
        }
    }

    /// The selected camera's preview follows Play when an object goes.
    #[test]
    fn a_camera_preview_outlives_an_object_that_breaks() {
        use crate::scene_editor::component_inspector::AddComponent;

        let mut rig = Rig::new();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let camera = &mut scene.objects[0];
        let owner = camera.id.clone();
        camera
            .components
            .push(AddComponent::Camera.instance("preview-camera".into()));
        // An egg inside a wall: the first contact breaks it.
        for (id, parts) in [
            ("wall", vec![AddComponent::Collider]),
            (
                "egg",
                vec![
                    AddComponent::Collider,
                    AddComponent::RigidBody,
                    AddComponent::Breakable,
                ],
            ),
        ] {
            let mut object = scene.objects[0].clone();
            object.id = id.into();
            object.name = id.into();
            object.parent = None;
            object.transform = Default::default();
            object.transform.translation = [50.0, if id == "egg" { 0.8 } else { 0.0 }, 0.0];
            object.components = parts
                .into_iter()
                .enumerate()
                .map(|(index, part)| part.instance(format!("{id}-{index}")))
                .collect();
            for part in &mut object.components {
                if let Component::Breakable(breakable) = &mut part.kind {
                    breakable.strength = 0.0;
                }
            }
            scene.objects.push(object);
        }
        let mut editor = rig.editor_with(scene);
        editor.select(Some(owner));
        rig.frame(&mut editor, vec![]);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut before = false;
        for tick in 1.. {
            editor.command(Action::Step);
            while editor
                .runtime
                .displayed_frame()
                .is_none_or(|frame| frame.tick < tick)
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "tick {tick}: {}",
                    editor.runtime.status
                );
                rig.frame(&mut editor, vec![]);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            rig.frame(&mut editor, vec![]);
            assert!(editor
                .live_views()
                .contains(&rot_render::ViewKey::CameraPreview));
            let frame = editor.runtime.displayed_frame().unwrap();
            let scene = frame.component_scene.as_ref().unwrap();
            if scene.objects.iter().any(|object| object.id == "egg") {
                before = true;
            } else {
                break;
            }
        }
        assert!(before, "the preview was drawn before the egg broke");
    }

    #[test]
    fn play_switches_to_game_and_restores_the_previous_view_on_stop() {
        use rot_scene::input::{ActionDefinition, ActionKind, InputKey};

        let mut rig = Rig::new();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.actions.insert(
            "jump".into(),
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
        );
        let mut editor = rig.editor_with(scene);
        editor.workspace.prefs.maximize_on_play = true;
        rig.frame(&mut editor, vec![]);
        let full_layout_scene = pane_rect(&editor, Pane::Scene);
        let wait = |rig: &mut Rig,
                    editor: &mut ComponentWorkspace,
                    predicate: fn(&ComponentWorkspace) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                rig.frame(editor, vec![]);
                if predicate(editor) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{}",
                    editor.runtime.status
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };

        editor.command(Action::Play);
        wait(&mut rig, &mut editor, |editor| {
            editor.runtime.is_playing() && editor.runtime.game_keyboard_focus().is_some()
        });
        assert_eq!(
            focused_view(editor.dock.as_ref().unwrap(), editor.focused_view, 0),
            Pane::Game
        );
        let tree = editor.game_view.maximized.as_ref().unwrap();
        let game_rect = tree.tiles.rect(tile_of(tree, Pane::Game).unwrap()).unwrap();
        assert!(game_rect.width() > full_layout_scene.width());
        assert!(game_rect.height() > full_layout_scene.height());

        editor.command(Action::Play);
        wait(&mut rig, &mut editor, |editor| {
            !editor.runtime.in_play_mode()
        });
        assert_eq!(
            focused_view(editor.dock.as_ref().unwrap(), editor.focused_view, 0),
            Pane::Scene
        );
        assert_eq!(pane_rect(&editor, Pane::Scene), full_layout_scene);
        assert!(editor.runtime.game_keyboard_focus().is_none());

        editor.workspace.prefs.switch_to_game_on_play = false;
        editor.command(Action::Play);
        wait(&mut rig, &mut editor, |editor| editor.runtime.is_playing());
        assert_eq!(
            focused_view(editor.dock.as_ref().unwrap(), editor.focused_view, 0),
            Pane::Scene
        );
        assert!(editor.runtime.game_keyboard_focus().is_none());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn agent_play_keeps_the_view_and_preserves_a_manual_play_return_view() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        editor.workspace.prefs.switch_to_game_on_play = true;
        editor.workspace.prefs.maximize_on_play = true;
        rig.frame(&mut editor, vec![]);

        let runtime = |editor: &mut ComponentWorkspace, op: &str, run_id: Option<&str>| {
            let mut args = serde_json::json!({
                "expected_session_token": "scene",
                "expected_revision": editor.session.revision().to_string(),
            });
            if let Some(id) = run_id {
                args["expected_run_id"] = serde_json::json!(id);
            }
            editor.ai_command("scene", op, &args)
        };
        let reset = |editor: &mut ComponentWorkspace| {
            let reply = runtime(editor, "behavior_runtime_reset", None);
            assert_eq!(reply["ok"], true, "{reply}");
            reply["result"]["run_id"].as_str().unwrap().to_owned()
        };
        let wait = |rig: &mut Rig,
                    editor: &mut ComponentWorkspace,
                    ready: fn(&ComponentWorkspace) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                rig.frame(editor, vec![]);
                if ready(editor) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{}",
                    editor.runtime.status
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        let settled = |editor: &ComponentWorkspace| !editor.runtime.play_transition_pending();

        wait(&mut rig, &mut editor, |editor| !editor.assets_loading());
        let first = reset(&mut editor);
        let second = reset(&mut editor);
        assert_ne!(first, second);
        wait(&mut rig, &mut editor, settled);
        assert!(editor.runtime.in_play_mode());
        assert!(editor.scene_view_active());
        assert!(editor.game_view.before_play.is_none());
        assert!(editor.runtime.game_keyboard_focus().is_none());

        // An explicit Game tab choice during an agent's run still works,
        // even with the automatic maximize preference enabled.
        editor.show_pane(Pane::Game, true);
        rig.frame(&mut editor, vec![]);
        assert!(editor.game_view_active());
        assert!(editor.game_view.maximized.is_none());
        assert_eq!(
            runtime(&mut editor, "behavior_runtime_stop", Some(&second))["ok"],
            true
        );
        wait(&mut rig, &mut editor, settled);
        assert!(!editor.runtime.in_play_mode());
        assert!(editor.game_view_active());

        editor.show_pane(Pane::Scene, true);
        // The last dock frame can still be in Play if a run ends and the
        // queued manual Play shortcut is handled in the next frame.
        editor.game_view.was_in_play = true;
        editor.command(Action::Play);
        wait(&mut rig, &mut editor, |editor| editor.runtime.is_playing());
        assert_eq!(editor.game_view.before_play, Some(Pane::Scene));
        assert!(editor.game_view.maximized.is_some());

        // Resetting a manually started run must not replace its original
        // return view while a committed replacement frame is pending.
        let manual_reset = reset(&mut editor);
        editor.update_play_view();
        assert_eq!(editor.game_view.before_play, Some(Pane::Scene));
        wait(&mut rig, &mut editor, settled);
        assert!(editor.runtime.in_play_mode());
        assert!(editor.game_view.maximized.is_some());
        assert_eq!(
            runtime(&mut editor, "behavior_runtime_stop", Some(&manual_reset))["ok"],
            true
        );
        wait(&mut rig, &mut editor, settled);
        assert!(!editor.runtime.in_play_mode());
        assert!(editor.scene_view_active());
        assert!(editor.runtime.game_keyboard_focus().is_none());
    }

    /// A pointer drag on the Console tab, released over the Inspector's dock,
    /// moves Console into that dock (`ui_drive` cannot drag).
    #[test]
    fn dragging_console_into_the_inspector_dock() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        rig.frame(&mut editor, vec![]);
        rig.frame(&mut editor, vec![]);
        assert_ne!(
            parent_of(&editor, Pane::Console),
            parent_of(&editor, Pane::Inspector)
        );
        let tree = editor.dock.as_ref().unwrap();
        let console = tile_of(tree, Pane::Console).unwrap();
        let tab = rig
            .ctx
            .read_response(console.egui_id(tree.id()))
            .unwrap()
            .rect
            .center();
        let target = pane_rect(&editor, Pane::Inspector).center_top() + egui::vec2(0.0, -14.0);
        rig.frame(
            &mut editor,
            vec![egui::Event::PointerMoved(tab), button(tab, true)],
        );
        for step in 1..=20 {
            let pos = tab + (target - tab) * (step as f32 / 20.0);
            rig.frame(&mut editor, vec![egui::Event::PointerMoved(pos)]);
        }
        rig.frame(&mut editor, vec![button(target, false)]);
        rig.frame(&mut editor, vec![]);
        assert_eq!(
            parent_of(&editor, Pane::Console),
            parent_of(&editor, Pane::Inspector),
            "Console now shares the Inspector's dock"
        );
        assert_ne!(
            parent_of(&editor, Pane::Console),
            parent_of(&editor, Pane::Assets)
        );
    }

    /// The tab's close button hides the panel in place; Window's check item
    /// (the toggle command) shows it again in the same dock.
    #[test]
    fn closing_hierarchy_unchecks_it_and_checking_restores_it() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        rig.frame(&mut editor, vec![]);
        assert!(editor.pane_visible(Pane::Hierarchy));
        let dock = parent_of(&editor, Pane::Hierarchy);
        let tree = editor.dock.as_ref().unwrap();
        let tile = tile_of(tree, Pane::Hierarchy).unwrap();
        // Click the tab's close button, at the right end of the tab.
        let tab = rig.ctx.read_response(tile.egui_id(tree.id())).unwrap().rect;
        let close = egui::pos2(tab.right() - 10.0, tab.center().y);
        rig.frame(&mut editor, vec![egui::Event::PointerMoved(close)]);
        rig.frame(&mut editor, vec![button(close, true)]);
        rig.frame(&mut editor, vec![button(close, false)]);
        rig.frame(&mut editor, vec![]);
        rig.frame(&mut editor, vec![]);
        assert!(!editor.pane_visible(Pane::Hierarchy), "unchecked in Window");
        editor.command(Action::ToggleHierarchy);
        rig.frame(&mut editor, vec![]);
        assert!(editor.pane_visible(Pane::Hierarchy), "checked again");
        assert_eq!(parent_of(&editor, Pane::Hierarchy), dock, "same dock");
        editor.hide_pane(Pane::Scene);
        assert!(!editor.pane_visible(Pane::Scene));
        editor.show_pane(Pane::Scene, false);
        assert!(editor.pane_visible(Pane::Scene));
    }

    /// A changed layout is written beside the preferences file and a new
    /// editor on the same path loads it; a corrupt file loads the default
    /// with one Console warning; Reset Layout restores the default.
    #[test]
    fn layout_saves_reloads_and_survives_damage() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        rig.frame(&mut editor, vec![]);
        editor.hide_pane(Pane::Console);
        rig.frame(&mut editor, vec![]);
        let layout = layout_path(Some(&rig.state())).unwrap();
        assert!(layout.is_file(), "written when the layout changed");

        drop(editor);
        let mut reopened = rig.editor();
        rig.frame(&mut reopened, vec![]);
        assert!(
            !reopened.pane_visible(Pane::Console),
            "closed after restart"
        );
        assert!(reopened.pane_visible(Pane::Hierarchy));
        reopened.command(Action::ResetLayout);
        rig.frame(&mut reopened, vec![]);
        assert!(reopened.pane_visible(Pane::Console), "Reset Layout");

        drop(reopened);
        std::fs::write(&layout, b"{not json").unwrap();
        let mut damaged = rig.editor();
        rig.frame(&mut damaged, vec![]);
        assert!(damaged.pane_visible(Pane::Console), "the default layout");
        assert_eq!(damaged.console.count(crate::console::Level::Warning), 1);

        // A file that is valid JSON but lacks a panel is also refused.
        let mut incomplete = default_tree();
        let console = tile_of(&incomplete, Pane::Console).unwrap();
        incomplete.tiles.remove(console);
        let value = serde_json::json!({
            "format": "rot-editor-layout", "version": 1,
            "layouts": { "default": incomplete },
        });
        std::fs::write(&layout, value.to_string()).unwrap();
        let (saved, warning) = load_layouts(Some(&layout));
        assert!(warning.is_some() && !saved.loaded);
    }

    /// R-DOCK: the Profiler's Select Owner runs inside `dock_ui`, which has
    /// the tree out. Its request to show a hidden Hierarchy must land on the
    /// drawn tree, not on a copy reloaded from `layout.json` that replaces
    /// the unsaved other layout and is then discarded. Edit and Play.
    #[test]
    fn profiler_owner_opens_hidden_hierarchy_and_keeps_both_layouts() {
        use crate::scene_editor::profiler::ScriptAction;
        // `invisible` is a hash set: compare it as a sorted list.
        let as_json = |tree: &Tree<Pane>| {
            let mut value = serde_json::to_value(tree).unwrap();
            if let Some(serde_json::Value::Array(hidden)) = value.pointer_mut("/tiles/invisible") {
                hidden.sort_by_key(|tile| tile.as_u64());
            }
            value
        };
        for play in [false, true] {
            let mut rig = Rig::new();
            let mut editor = rig.editor();
            rig.frame(&mut editor, vec![]);
            editor.show_pane(Pane::Profiler, false);
            editor.hide_pane(Pane::Hierarchy);
            rig.frame(&mut editor, vec![]);
            assert!(!editor.pane_visible(Pane::Hierarchy));
            if play {
                editor.command(Action::Play);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while !editor.runtime.is_playing() {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "{}",
                        editor.runtime.status
                    );
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    rig.frame(&mut editor, vec![]);
                }
            }
            assert!(editor.pane_active(Pane::Profiler), "Profiler draws");
            // The other layout has a change that is not in layout.json yet.
            let other = editor.other_dock.as_mut().unwrap();
            let console = tile_of(other, Pane::Console).unwrap();
            assert!(other.is_visible(console));
            other.set_visible(console, false);
            let other = as_json(editor.other_dock.as_ref().unwrap());

            let owner = editor.session.scene().objects[0].id.clone();
            editor.profiler.click = Some(ScriptAction::Owner(owner.clone()));
            rig.frame(&mut editor, vec![]);
            assert!(editor.profiler.click.is_none(), "the Profiler pane ran");
            assert!(editor.dock_requests.is_empty());
            rig.frame(&mut editor, vec![]);
            assert!(editor.pane_active(Pane::Hierarchy), "play: {play}");
            assert_eq!(as_json(editor.other_dock.as_ref().unwrap()), other);
            assert!(editor.selection.contains(&owner));
            rig.frame(&mut editor, vec![]);
            let focused = rig.ctx.memory(|memory| memory.focused());
            assert!(focused.is_some(), "a Hierarchy row has keyboard focus");
            assert_eq!(focused, editor.hierarchy_clipboard_focus);

            drop(editor);
            let mut reopened = rig.editor();
            rig.frame(&mut reopened, vec![]);
            assert!(reopened.pane_visible(Pane::Hierarchy), "play: {play}");
            assert_eq!(as_json(reopened.other_dock.as_ref().unwrap()), other);
        }
    }

    #[test]
    fn optional_panels_migrate_both_saved_layouts_without_moving_existing_tabs() {
        let folder = tempfile::tempdir().unwrap();
        let layout = folder.path().join("layout.json");
        let mut default = default_tree();
        let mut side_by_side = side_by_side_tree();
        for tree in [&mut default, &mut side_by_side] {
            for pane in [
                Pane::Profiler,
                Pane::UndoHistory,
                #[cfg(any(target_os = "linux", windows))]
                Pane::Agent,
            ] {
                let tile = tile_of(tree, pane).unwrap();
                tree.remove_recursively(tile);
            }
            let console = tile_of(tree, Pane::Console).unwrap();
            tree.set_visible(console, false);
        }
        let saved = serde_json::json!({
            "format": "rot-editor-layout", "version": 1, "active": "side_by_side",
            "layouts": { "default": default, "side_by_side": side_by_side },
        });
        std::fs::write(&layout, saved.to_string()).unwrap();

        let (layouts, warning) = load_layouts(Some(&layout));
        assert!(warning.is_none() && layouts.loaded);
        assert_eq!(layouts.active, LayoutKind::SideBySide);
        for tree in [layouts.default, layouts.side_by_side] {
            let console = tile_of(&tree, Pane::Console).unwrap();
            assert!(!tree.is_visible(console));
            for pane in [
                Pane::Profiler,
                Pane::UndoHistory,
                #[cfg(any(target_os = "linux", windows))]
                Pane::Agent,
            ] {
                let tile = tile_of(&tree, pane).unwrap();
                assert!(!tree.is_visible(tile));
                assert_eq!(tree.tiles.parent_of(tile), tree.tiles.parent_of(console));
            }
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn agent_panel_visibility_follows_window_toggle_and_survives_tab_switch() {
        let rig = Rig::new();
        let mut editor = rig.editor();
        assert!(!editor.agent_panel_visible());

        editor.command(Action::ToggleAgent);
        assert!(editor.agent_panel_visible());
        assert!(editor.pane_active(Pane::Agent));
        assert_eq!(editor.pane_focus, Some((Pane::Agent, None)));

        let tile = tile_of(editor.dock.as_ref().unwrap(), Pane::Agent).unwrap();
        editor.closing_tabs.push(tile);
        assert!(!editor.agent_panel_visible());
        editor.closing_tabs.clear();

        editor.show_pane(Pane::Assets, false);
        assert!(!editor.pane_active(Pane::Agent));
        assert!(editor.agent_panel_visible());
        editor.command(Action::ToggleAgent);
        assert!(!editor.agent_panel_visible());
    }

    /// A layout saved before the Tutorials panel existed gets it hidden, in a
    /// dock that holds nothing else, and keeps its own arrangement.
    #[test]
    fn an_older_layout_gets_tutorials_in_a_dock_of_its_own() {
        for kind in [LayoutKind::Default, LayoutKind::SideBySide] {
            let mut old = kind.tree();
            let tile = tile_of(&old, Pane::Tutorials).unwrap();
            old.remove_recursively(tile);
            old.simplify(&SimplificationOptions {
                all_panes_must_have_tabs: true,
                ..Default::default()
            });
            assert!(!complete(&old));
            let saved = serde_json::to_value(&old).unwrap();
            let tree = repair_tree(&saved).expect("the old layout still loads");
            let tile = tile_of(&tree, Pane::Tutorials).unwrap();
            assert!(!tree.is_visible(tile));
            let dock = tree.tiles.parent_of(tile).unwrap();
            assert!(!tree.tiles.is_visible_in_layout(dock), "it takes no space");
            let Some(Tile::Container(container)) = tree.tiles.get(dock) else {
                panic!("the panel is in a dock");
            };
            assert_eq!(container.num_children(), 1);
            for pane in [Pane::Hierarchy, Pane::Inspector, Pane::Assets, Pane::Scene] {
                let before = tile_of(&old, pane).unwrap();
                let after = tile_of(&tree, pane).unwrap();
                assert_eq!(before, after, "{pane:?}");
                assert_eq!(old.tiles.parent_of(before), tree.tiles.parent_of(after));
            }
        }
    }

    /// F6 visits each visible dock once in reading order and wraps; Shift+F6
    /// goes back.
    #[test]
    fn f6_visits_each_dock_once_and_wraps() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        rig.frame(&mut editor, vec![]);
        rig.frame(&mut editor, vec![]);
        let key = |modifiers| egui::Event::Key {
            key: egui::Key::F6,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let focused_pane = |rig: &mut Rig, editor: &mut ComponentWorkspace, shift: bool| {
            let modifiers = if shift {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            rig.frame(editor, vec![key(modifiers)]);
            for _ in 0..3 {
                rig.frame(editor, vec![]);
            }
            let center = rig
                .ctx
                .memory(|memory| memory.focused())
                .and_then(|id| rig.ctx.read_response(id))
                .expect("F6 focuses a control")
                .rect
                .center();
            Pane::ALL
                .into_iter()
                .find(|pane| {
                    let tree = editor.dock.as_ref().unwrap();
                    tile_of(tree, *pane)
                        .and_then(|tile| tree.tiles.rect(tile))
                        .is_some_and(|rect| rect.contains(center))
                })
                .unwrap_or_else(|| panic!("focus inside a pane at {center:?}"))
        };
        let forward: Vec<_> = (0..5)
            .map(|_| focused_pane(&mut rig, &mut editor, false))
            .collect();
        assert_eq!(
            forward,
            vec![
                Pane::Hierarchy,
                Pane::Scene,
                Pane::Inspector,
                Pane::Assets,
                Pane::Hierarchy
            ]
        );
        assert_eq!(
            focused_pane(&mut rig, &mut editor, true),
            Pane::Assets,
            "Shift+F6 goes back"
        );
    }

    /// The seven commands that used to do nothing now act.
    #[test]
    fn panel_and_layout_commands_act() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        rig.frame(&mut editor, vec![]);
        for (action, pane) in [
            (Action::ToggleHierarchy, Pane::Hierarchy),
            (Action::ToggleInspector, Pane::Inspector),
        ] {
            editor.command(action);
            assert!(!editor.pane_visible(pane), "{action:?} hides");
            editor.command(action);
            assert!(editor.pane_visible(pane), "{action:?} shows");
        }
        editor.command(Action::LayoutSideBySide);
        assert_eq!(editor.active_layout, LayoutKind::SideBySide);
        editor.command(Action::LayoutDefault);
        assert_eq!(editor.active_layout, LayoutKind::Default);
        editor.hide_pane(Pane::Assets);
        editor.command(Action::ResetLayout);
        assert!(editor.pane_visible(Pane::Assets));
        // Find in Content brings Assets back.
        editor.hide_pane(Pane::Assets);
        editor.command(Action::FindContent);
        assert!(editor.pane_visible(Pane::Assets));
    }

    /// Crossing 1100 px switches layouts, each keeps its arrangement, and
    /// the narrow view stays roomy.
    #[test]
    fn layouts_follow_window_width_and_keep_their_arrangement() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        let wide = egui::vec2(1280.0, 800.0);
        let narrow = egui::vec2(960.0, 1080.0);
        rig.frame_at(&mut editor, wide, true, vec![]);
        assert_eq!(editor.active_layout, LayoutKind::Default);
        let scene = pane_rect(&editor, Pane::Scene);
        let assets = pane_rect(&editor, Pane::Assets);
        assert_eq!(scene.x_range(), assets.x_range());
        assert!(scene.bottom() < assets.top());
        assert_eq!(
            pane_rect(&editor, Pane::Hierarchy).bottom(),
            assets.bottom()
        );
        assert_eq!(
            pane_rect(&editor, Pane::Inspector).bottom(),
            assets.bottom()
        );
        editor.hide_pane(Pane::Hierarchy);
        rig.frame_at(&mut editor, narrow, true, vec![]);
        rig.frame_at(&mut editor, narrow, true, vec![]);
        assert_eq!(editor.active_layout, LayoutKind::SideBySide);
        assert!(editor.pane_visible(Pane::Hierarchy), "its own arrangement");
        let view = pane_rect(&editor, Pane::Scene);
        assert!(
            view.width() >= 560.0 && view.height() >= 560.0,
            "view {view:?}"
        );
        rig.frame_at(&mut editor, wide, true, vec![]);
        assert_eq!(editor.active_layout, LayoutKind::Default);
        assert!(!editor.pane_visible(Pane::Hierarchy), "kept its change");
    }

    fn mouse_wheel(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 120.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            },
        ]
    }

    /// The wheel over Hierarchy never zooms the viewport; over the viewport
    /// it does (so the check can fail).
    #[test]
    fn wheel_over_hierarchy_does_not_zoom_the_viewport() {
        let mut rig = Rig::new();
        let mut editor = rig.editor();
        let size = egui::vec2(1280.0, 800.0);
        for _ in 0..3 {
            rig.frame_at(&mut editor, size, true, vec![]);
        }
        let before = editor.view.navigation.camera;
        let hierarchy = pane_rect(&editor, Pane::Hierarchy).center();
        for _ in 0..3 {
            rig.frame_at(&mut editor, size, true, mouse_wheel(hierarchy));
        }
        assert_eq!(
            editor.view.navigation.camera, before,
            "Hierarchy keeps the wheel"
        );
        let scene = pane_rect(&editor, Pane::Scene).center();
        for _ in 0..3 {
            rig.frame_at(&mut editor, size, true, mouse_wheel(scene));
        }
        assert_ne!(editor.view.navigation.camera, before, "the viewport zooms");
    }

    /// Clicks near each edge of the Scene tab pick the object under the
    /// pointer, computed from the tab's own rectangle.
    #[test]
    fn clicks_near_the_scene_tab_edges_pick_the_right_object() {
        let mut rig = Rig::new();
        let tile = |id: &str, x: f32, z: f32| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [x, 0.0, z],
                scale: [10.0, 0.2, 10.0],
                ..Transform::default()
            },
            components: vec![ComponentInstance {
                id: format!("{id}-mesh"),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.0; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        };
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects = vec![
            tile("a", -5.0, -5.0),
            tile("b", 5.0, -5.0),
            tile("c", -5.0, 5.0),
            tile("d", 5.0, 5.0),
        ];
        let mut editor = rig.editor_with(scene);
        let size = egui::vec2(1280.0, 800.0);
        let state = rot_render::CameraState {
            target: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: -1.5,
            distance: 7.0,
            orthographic: false,
        };
        for _ in 0..3 {
            rig.frame_at(&mut editor, size, true, vec![]);
        }
        editor.view.navigation.camera = Some(state);
        for _ in 0..3 {
            rig.frame_at(&mut editor, size, true, vec![]);
        }
        assert_eq!(editor.view.navigation.camera, Some(state), "camera held");
        let rect = pane_rect(&editor, Pane::Scene);
        let matrices = state.matrices(rect.width() / rect.height()).unwrap();
        let inset = 12.0;
        // Offsets keep every point off the seams between the four tiles.
        let points = [
            rect.left_center() + egui::vec2(inset, -90.0),
            rect.right_center() - egui::vec2(inset, -90.0),
            rect.center_top() + egui::vec2(90.0, inset),
            rect.center_bottom() - egui::vec2(90.0, inset),
            // The top corners hold the viewport's overlay controls.
            rect.left_bottom() + egui::vec2(inset, -inset),
            rect.right_bottom() - egui::vec2(inset, inset),
        ];
        let mut seen = BTreeSet::new();
        for point in points {
            let expected = editor
                .preview
                .as_ref()
                .unwrap()
                .pick_at(&editor.meshes, matrices, rect, point)
                .expect("an object under the edge point");
            editor.select(None);
            rig.frame_at(
                &mut editor,
                size,
                true,
                vec![egui::Event::PointerMoved(point)],
            );
            rig.frame_at(&mut editor, size, true, vec![button(point, true)]);
            rig.frame_at(&mut editor, size, true, vec![button(point, false)]);
            rig.frame_at(&mut editor, size, true, vec![]);
            assert_eq!(
                editor.selection,
                HashSet::from([expected.clone()]),
                "click at {point:?}"
            );
            seen.insert(expected);
        }
        assert!(seen.len() >= 2, "the points cover different objects");
    }
}
