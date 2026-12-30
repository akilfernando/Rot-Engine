//! Objects the running game has and the scene does not: script and network
//! spawns, prefab instances and additively loaded scenes. In Play, with
//! Play Values shown, the Hierarchy lists them under their parents. They
//! are read-only and go when the game destroys them or Play stops.
use super::{hierarchy_key, ComponentWorkspace, DeferredSelection};
use crate::editor_theme;
use crate::scene_editor::toolbar_icons::Icon;
use crate::strings::Text;
use crate::ui_kit::tokens::{
    CONTROL_HEIGHT, ICON, RADIUS_CONTROL, ROW_HEIGHT, SPACE_XS, TREE_INDENT,
};
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{ComponentScene, ObjectNode};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Runtime rows listed before one row counts the rest.
pub(super) const MAX_SHOWN: usize = 2_000;

/// One Hierarchy row while runtime objects or folders are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    /// The authored row at this visible position.
    Authored(usize),
    /// The folder at this position in [`Layout::folders`].
    Folder(usize),
    /// The runtime row at this position in [`RuntimeRows::shown`].
    Runtime(usize),
    /// The count of runtime objects past the limit.
    More,
}

/// A listed runtime object: its index in the running scene and its depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub index: usize,
    pub depth: usize,
}

/// The authored Hierarchy the runtime rows are placed in.
pub(super) struct Layout<'a> {
    pub objects: &'a [ObjectNode],
    pub rows: &'a [(usize, usize)],
    pub visible: Option<&'a [usize]>,
    pub collapsed: &'a HashSet<String>,
    /// The listed folders, and how much deeper each visible row is in them.
    pub folders: &'a [super::component_hierarchy_folders::FolderRow],
    pub deeper: &'a [usize],
    pub revision: u64,
    /// Changes whenever `rows` or `visible` change.
    pub layout: u64,
}

#[derive(Default)]
pub(super) struct RuntimeRows {
    scene: Option<Arc<ComponentScene>>,
    /// See [`RuntimeRows::previous_scene`]; shared, not copied.
    previous: Option<Arc<ComponentScene>>,
    show: bool,
    key: Option<(u64, u64)>,
    authored_revision: Option<u64>,
    authored: HashMap<String, usize>,
    /// Every runtime object, listed or not: its index in the running scene.
    ids: HashMap<String, usize>,
    /// Every runtime object's index, in running-scene order.
    all: Vec<usize>,
    /// Authored objects a script gave a component or took one from: the
    /// authored index, then the index in the running scene.
    changed: HashMap<usize, usize>,
    pub(super) shown: Vec<Shown>,
    /// Runtime objects past [`MAX_SHOWN`].
    pub(super) hidden: usize,
    /// Empty when nothing runtime and no folder is listed: the Hierarchy is
    /// the authored rows.
    display: Vec<Row>,
    display_of_visible: Vec<usize>,
    /// Changes with each rebuild, for search.
    pub(super) generation: u64,
    /// A runtime row to focus next frame, and whether to scroll to it.
    pub(super) focus: Option<(String, bool)>,
    /// Runtime siblings are listed by name, as the Hierarchy is (P5B-260).
    by_name: bool,
    #[cfg(test)]
    pub(super) rebuilds: usize,
}

impl RuntimeRows {
    /// List runtime siblings by name; a change rebuilds the rows.
    pub(super) fn set_by_name(&mut self, by_name: bool) {
        if self.by_name != by_name {
            self.by_name = by_name;
            self.key = None;
        }
    }

    /// Rebuild when the running scene, the Play Values choice or the
    /// authored layout changed. A quiet frame compares a pointer and
    /// returns false.
    pub(super) fn update(
        &mut self,
        scene: Option<&Arc<ComponentScene>>,
        show: bool,
        layout: &Layout,
    ) -> bool {
        let same_scene = match (&self.scene, scene) {
            (None, None) => {
                self.update_folders(layout);
                return false;
            }
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        if same_scene && self.show == show && self.key == Some((layout.revision, layout.layout)) {
            return false;
        }
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
        self.generation += 1;
        if !same_scene && self.scene.is_some() {
            self.previous = self.scene.take();
        }
        self.scene = scene.cloned();
        self.show = show;
        self.key = Some((layout.revision, layout.layout));
        self.ids.clear();
        self.all.clear();
        self.changed.clear();
        self.shown.clear();
        self.hidden = 0;
        self.display.clear();
        self.display_of_visible.clear();
        if self.authored_revision != Some(layout.revision) {
            self.authored = layout
                .objects
                .iter()
                .enumerate()
                .map(|(index, object)| (object.id.clone(), index))
                .collect();
            self.authored_revision = Some(layout.revision);
        }
        let Some(scene) = scene else {
            if !layout.folders.is_empty() {
                self.place(None, layout);
            }
            return true;
        };
        for (index, object) in scene.objects.iter().enumerate() {
            let Some(&authored) = self.authored.get(&object.id) else {
                self.ids.insert(object.id.clone(), index);
                self.all.push(index);
                continue;
            };
            let parts = &object.components;
            if parts.len() != layout.objects[authored].components.len()
                || parts
                    .iter()
                    .any(|part| rot_behavior::is_added_component(&part.id))
            {
                self.changed.insert(authored, index);
            }
        }
        if show && !self.all.is_empty() || !layout.folders.is_empty() {
            self.place(show.then_some(scene), layout);
        }
        true
    }

    /// With no game running only the folders are placed, and nothing here
    /// has to know the objects.
    fn update_folders(&mut self, layout: &Layout) {
        let key = Some((layout.revision, layout.layout));
        if layout.folders.is_empty() && self.display.is_empty() || self.key == key {
            return;
        }
        self.key = key;
        self.display.clear();
        self.display_of_visible.clear();
        if !layout.folders.is_empty() {
            self.place(None, layout);
        }
    }

    /// Fill `display`: the authored rows with the folders between them, and
    /// the runtime objects of `scene`.
    fn place(&mut self, scene: Option<&ComponentScene>, layout: &Layout) {
        let mut under_runtime: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut under_authored: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut roots = Vec::new();
        for (scene, &index) in scene
            .iter()
            .flat_map(|scene| self.all.iter().map(move |index| (scene, index)))
        {
            let parent = scene.objects[index].parent.as_deref();
            if let Some(&parent) = parent.and_then(|id| self.ids.get(id)) {
                under_runtime.entry(parent).or_default().push(index);
            } else if let Some(&parent) = parent.and_then(|id| self.authored.get(id)) {
                under_authored.entry(parent).or_default().push(index);
            } else {
                roots.push(index);
            }
        }
        if let Some(scene) = scene.filter(|_| self.by_name) {
            // Under each parent the runtime objects are A to Z, after the
            // authored children, which keep their own Name order.
            let name = |index: &usize| display_name(&scene.objects[*index]);
            super::component_hierarchy_sort::sort_by_name(&mut roots, name);
            for list in under_runtime
                .values_mut()
                .chain(under_authored.values_mut())
            {
                super::component_hierarchy_sort::sort_by_name(list, name);
            }
        }
        let count = layout.visible.map_or(layout.rows.len(), <[usize]>::len);
        // Each open row: its object, its depth in the scene and as listed.
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        let mut folders = layout.folders.iter().enumerate().peekable();
        for row in 0..count {
            let full = layout.visible.map_or(row, |visible| visible[row]);
            let (index, depth) = layout.rows[full];
            while let Some(&(parent, parent_depth, listed)) = open.last() {
                if depth > parent_depth {
                    break;
                }
                open.pop();
                self.close(parent, listed, layout, &under_authored, &under_runtime);
            }
            while let Some((folder, _)) = folders.next_if(|(_, folder)| folder.before == row) {
                self.display.push(Row::Folder(folder));
            }
            self.display_of_visible.push(self.display.len());
            self.display.push(Row::Authored(row));
            let deeper = layout.deeper.get(row).copied().unwrap_or(0);
            open.push((index, depth, depth + deeper));
        }
        while let Some((parent, _, listed)) = open.pop() {
            self.close(parent, listed, layout, &under_authored, &under_runtime);
        }
        self.display
            .extend(folders.map(|(folder, _)| Row::Folder(folder)));
        self.emit(&roots, 0, &under_runtime);
        if self.hidden > 0 {
            self.display.push(Row::More);
        }
    }

    /// After an authored row's own branch: its runtime children, unless it
    /// is collapsed.
    fn close(
        &mut self,
        parent: usize,
        depth: usize,
        layout: &Layout,
        under_authored: &HashMap<usize, Vec<usize>>,
        under_runtime: &HashMap<usize, Vec<usize>>,
    ) {
        if let Some(children) = under_authored.get(&parent) {
            if !layout.collapsed.contains(&layout.objects[parent].id) {
                self.emit(children, depth + 1, under_runtime);
            }
        }
    }

    fn emit(&mut self, roots: &[usize], depth: usize, under_runtime: &HashMap<usize, Vec<usize>>) {
        let mut stack: Vec<(usize, usize)> =
            roots.iter().rev().map(|&index| (index, depth)).collect();
        while let Some((index, depth)) = stack.pop() {
            if self.shown.len() < MAX_SHOWN {
                self.display.push(Row::Runtime(self.shown.len()));
                self.shown.push(Shown { index, depth });
            } else {
                self.hidden += 1;
            }
            if let Some(children) = under_runtime.get(&index) {
                stack.extend(children.iter().rev().map(|&child| (child, depth + 1)));
            }
        }
    }

    /// Whether the Hierarchy is listing runtime rows.
    pub(super) fn active(&self) -> bool {
        !self.shown.is_empty()
    }

    /// Whether rows other than the authored objects' are listed.
    pub(super) fn mixed(&self) -> bool {
        !self.display.is_empty()
    }

    /// The Hierarchy row of a listed folder.
    pub(super) fn display_of_folder(&self, folder: usize) -> Option<usize> {
        let row = Row::Folder(folder);
        self.display.iter().position(|listed| *listed == row)
    }

    /// Whether the Hierarchy and its search list runtime objects now: Play
    /// Values shown and the game has some.
    pub(super) fn listing(&self) -> bool {
        self.show && !self.all.is_empty()
    }

    /// The running copy of the authored object at `index`, when Play Values
    /// are shown and a script changed which components it has.
    pub(super) fn changed(&self, index: usize) -> Option<&ObjectNode> {
        let &live = self.changed.get(&index).filter(|_| self.show)?;
        self.scene.as_ref()?.objects.get(live)
    }

    pub(super) fn scene(&self) -> Option<&Arc<ComponentScene>> {
        self.scene.as_ref()
    }

    /// The running scene before the current one (or the last one, after
    /// Stop): a log from an object as it is destroyed is named from it.
    pub(super) fn previous_scene(&self) -> Option<&Arc<ComponentScene>> {
        self.previous.as_ref()
    }

    /// Rows in the Hierarchy given the authored visible row count.
    pub(super) fn count(&self, authored: usize) -> usize {
        if self.mixed() {
            self.display.len()
        } else {
            authored
        }
    }

    pub(super) fn row(&self, display: usize) -> Row {
        if self.mixed() {
            self.display[display]
        } else {
            Row::Authored(display)
        }
    }

    /// The Hierarchy row of an authored visible row.
    pub(super) fn display_of(&self, visible: usize) -> usize {
        self.display_of_visible
            .get(visible)
            .copied()
            .unwrap_or(visible)
    }

    /// The Hierarchy row of a listed runtime object.
    pub(super) fn display_of_runtime(&self, id: &str) -> Option<usize> {
        let index = *self.ids.get(id)?;
        let shown = self.shown.iter().position(|item| item.index == index)?;
        self.display
            .iter()
            .position(|row| *row == Row::Runtime(shown))
    }

    /// The running-scene index of a runtime object, listed or not.
    pub(super) fn index_of(&self, id: &str) -> Option<usize> {
        self.ids.get(id).copied()
    }

    pub(super) fn is_runtime(&self, id: &str) -> bool {
        self.ids.contains_key(id)
    }

    /// Whether `id` is an authored object, as of the last rebuild.
    fn is_authored(&self, id: &str) -> bool {
        self.authored.contains_key(id)
    }

    /// Every runtime object's running-scene index, for search.
    pub(super) fn all(&self) -> &[usize] {
        &self.all
    }

    pub(super) fn object(&self, shown: usize) -> Option<&ObjectNode> {
        let scene = self.scene.as_deref()?;
        scene.objects.get(self.shown.get(shown)?.index)
    }

    /// The names of a runtime object's parents, nearest last, at most four.
    pub(super) fn parent_names(&self, index: usize) -> (Vec<&str>, bool) {
        let Some(scene) = self.scene.as_deref() else {
            return (Vec::new(), false);
        };
        let mut path = Vec::new();
        let mut parent = scene.objects[index].parent.as_deref();
        while let Some(id) = parent {
            if path.len() == 4 {
                break;
            }
            let object = match (self.ids.get(id), self.authored.get(id)) {
                (Some(&index), _) => &scene.objects[index],
                (None, Some(_)) => match scene.objects.iter().find(|object| object.id == id) {
                    Some(object) => object,
                    None => break,
                },
                (None, None) => break,
            };
            path.push(display_name(object));
            parent = object.parent.as_deref();
        }
        path.reverse();
        (path, parent.is_some())
    }
}

/// The name a runtime row shows: the object's name, or its ID without one.
pub(super) fn display_name(object: &ObjectNode) -> &str {
    if object.name.trim().is_empty() {
        &object.id
    } else {
        &object.name
    }
}

/// What a runtime row asks for after it is drawn.
pub(super) enum RowAction {
    /// Select this runtime object, scrolling to it when true.
    Select(String, bool),
    /// Select an authored row reached by the arrow keys.
    Authored {
        row: usize,
        modifiers: egui::Modifiers,
        focus: (usize, bool),
    },
    /// Go to a folder by the arrow keys: whether to scroll to it, and to
    /// keep the selection instead of selecting what is in it.
    Folder(String, bool, bool),
    Frame(String),
    /// Rename, drag or another edit was tried on a runtime row.
    Refuse,
}

impl ComponentWorkspace {
    /// Bring the runtime rows up to date with the frame Play shows.
    pub(super) fn sync_runtime_rows(&mut self) {
        let scene = self
            .runtime
            .in_play_mode()
            .then(|| {
                self.runtime
                    .displayed_frame()
                    .and_then(|frame| frame.component_scene.as_ref())
            })
            .flatten();
        let layout = Layout {
            objects: &self.session.scene().objects,
            rows: &self.rows,
            visible: self.visible_rows.as_deref(),
            collapsed: &self.collapsed_objects,
            folders: &self.arranged.folders,
            deeper: &self.arranged.deeper,
            revision: self.session.revision(),
            layout: self.hierarchy_layout,
        };
        self.runtime_rows.set_by_name(self.hierarchy_by_name());
        if self
            .runtime_rows
            .update(scene, !self.edit_scene_during_play, &layout)
        {
            self.drop_missing_runtime_selection();
        }
    }

    /// A selected runtime object the game destroyed, or every one after
    /// Stop, leaves the selection.
    fn drop_missing_runtime_selection(&mut self) {
        let rows = &self.runtime_rows;
        let gone = |id: &String| !rows.is_authored(id) && !rows.is_runtime(id);
        let mut changed = false;
        if self.selection.iter().any(gone) {
            self.selection.retain(|id| !gone(id));
            changed = true;
        }
        if self.selection_anchor.as_ref().is_some_and(gone) {
            self.selection_anchor = None;
        }
        if let Some(lock) = &mut self.inspector_lock {
            if lock.iter().any(gone) {
                lock.retain(|id| !gone(id));
                if lock.is_empty() {
                    self.inspector_lock = None;
                }
                changed = true;
            }
        }
        if self
            .runtime_rows
            .focus
            .as_ref()
            .is_some_and(|(id, _)| !self.runtime_rows.is_runtime(id))
        {
            self.runtime_rows.focus = None;
        }
        if changed {
            self.rebuild_draft();
        }
    }

    /// Whether the selection holds an object only the running game has.
    pub(super) fn runtime_selected(&self) -> bool {
        self.runtime.in_play_mode()
            && self
                .selection
                .iter()
                .any(|id| self.runtime_rows.is_runtime(id))
    }

    /// Edits that act on the selected objects refuse a runtime selection.
    pub(super) fn refuse_runtime_edit(&mut self, action: Action) -> bool {
        let edits = matches!(
            action,
            Action::Rename
                | Action::Duplicate
                | Action::Delete
                | Action::Cut
                | Action::Copy
                | Action::Paste
                | Action::SaveAsPrefab
                | Action::GroupSelection
                | Action::FolderFromSelection
                | Action::PlaceSelectionOnGround
                | Action::MoveToView
                | Action::AlignWithView
        );
        if edits && self.runtime_selected() {
            self.error = Some(Text::HierarchyRuntimeRefused.plain().into());
            true
        } else {
            false
        }
    }

    /// The running-scene index of the one inspected runtime object.
    pub(super) fn inspected_runtime_index(&self) -> Option<usize> {
        let inspected = self.inspector_lock.as_ref().unwrap_or(&self.selection);
        if inspected.len() != 1 || self.inspected_index.is_some() {
            return None;
        }
        self.runtime_rows.index_of(inspected.iter().next()?)
    }

    /// Selected runtime objects and the runtime objects listed under them,
    /// for Frame Selected in Play.
    pub(super) fn selected_runtime_branches(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        let mut root_depth = None;
        for (shown, item) in self.runtime_rows.shown.iter().enumerate() {
            if root_depth.is_some_and(|root| item.depth <= root) {
                root_depth = None;
            }
            let Some(object) = self.runtime_rows.object(shown) else {
                continue;
            };
            if root_depth.is_none() && self.selection.contains(&object.id) {
                root_depth = Some(item.depth);
            }
            if root_depth.is_some() {
                ids.insert(object.id.clone());
            }
        }
        ids
    }

    pub(super) fn apply_runtime_row_action(&mut self, ctx: &egui::Context, action: RowAction) {
        match action {
            RowAction::Select(id, scroll) => {
                self.runtime_rows.focus = Some((id.clone(), scroll));
                self.select_from_panel(ctx, DeferredSelection::Object(Some(id)));
            }
            RowAction::Authored {
                row,
                modifiers,
                focus,
            } => self.select_from_panel(
                ctx,
                DeferredSelection::Row {
                    row,
                    modifiers,
                    focus: Some(focus),
                },
            ),
            RowAction::Folder(id, scroll, keep) => {
                if !keep {
                    self.select_from_panel(ctx, DeferredSelection::Folder(id.clone(), false));
                }
                self.folder_focus = Some((id, scroll));
            }
            RowAction::Frame(id) => {
                self.select_from_panel(ctx, DeferredSelection::Object(Some(id)));
                self.error = self.frame_objects(None, None).err().map(str::to_owned);
            }
            RowAction::Refuse => {
                self.error = Some(Text::HierarchyRuntimeRefused.plain().into());
            }
        }
        ctx.request_repaint();
    }

    /// Draw the runtime row at Hierarchy row `display`.
    pub(super) fn runtime_row_ui(
        &mut self,
        ui: &mut egui::Ui,
        display: usize,
        shown: usize,
        range: &std::ops::Range<usize>,
    ) -> Option<RowAction> {
        let scene = Arc::clone(self.runtime_rows.scene()?);
        let item = *self.runtime_rows.shown.get(shown)?;
        let object = scene.objects.get(item.index)?;
        let name = display_name(object);
        let focus_request = self
            .runtime_rows
            .focus
            .as_ref()
            .filter(|(id, _)| *id == object.id)
            .is_some();
        if focus_request {
            self.runtime_rows.focus = None;
        }
        let mut action = None;
        ui.push_id(("runtime_row", &object.id), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                let row_rect = egui::Rect::from_min_size(
                    ui.next_widget_position() - egui::vec2(0.0, ROW_HEIGHT / 2.0),
                    egui::vec2(ui.available_width(), ROW_HEIGHT),
                );
                let active = self.selection.contains(&object.id);
                let hovered = ui.rect_contains_pointer(row_rect);
                if active || hovered {
                    let palette = editor_theme::colors(ui);
                    ui.painter().rect_filled(
                        row_rect,
                        RADIUS_CONTROL,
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
                let indent = (TREE_INDENT * item.depth as f32)
                    .min((row_rect.width() - 4.0 * CONTROL_HEIGHT).max(0.0));
                if indent > 0.0 {
                    ui.add_space(indent);
                }
                ui.add_space(CONTROL_HEIGHT);
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(ICON, ROW_HEIGHT), egui::Sense::hover());
                Icon::for_object(object).paint(
                    ui.painter(),
                    icon_rect.center(),
                    egui::Stroke::new(1.2, editor_theme::colors(ui).secondary),
                );
                let (name_rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width().max(0.0), ROW_HEIGHT),
                    egui::Sense::click_and_drag(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), active, name)
                });
                let tag = Text::HierarchyRuntimeTag.plain();
                let tip = Text::HierarchyRuntimeTip.plain();
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_description(format!("{tag}. {tip}"));
                });
                if ui.is_rect_visible(name_rect) {
                    let name_rect = super::prefab_marks::paint_tag(ui, name_rect, tag);
                    let galley = egui::WidgetText::from(egui::RichText::new(name).italics())
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            (name_rect.width() - SPACE_XS).max(0.0),
                            egui::TextStyle::Body,
                        );
                    ui.painter().galley(
                        name_rect.left_center() + egui::vec2(0.0, -galley.size().y / 2.0),
                        galley,
                        ui.visuals().weak_text_color(),
                    );
                }
                let response = response.on_hover_text(format!("{name}\n{tip}"));
                if focus_request {
                    response.request_focus();
                }
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        row_rect.shrink(1.0),
                        RADIUS_CONTROL,
                        ui.visuals().selection.stroke,
                        egui::StrokeKind::Inside,
                    );
                    if !egui::Popup::is_any_open(ui.ctx())
                        && self.workspace.consume_hierarchy_rename(ui.ctx())
                    {
                        action = Some(RowAction::Refuse);
                    }
                    let key = (!egui::Popup::is_any_open(ui.ctx()))
                        .then(|| hierarchy_key(ui, response.id))
                        .flatten();
                    if let Some((key, modifiers)) = key {
                        let target = match key {
                            egui::Key::ArrowUp => display.checked_sub(1),
                            egui::Key::ArrowDown => Some(display + 1),
                            egui::Key::ArrowLeft => self.runtime_parent_row(object),
                            _ => None,
                        };
                        if let Some(target) = target {
                            action = self.row_target(target, modifiers, range);
                        }
                    }
                }
                if response.drag_started() {
                    action = Some(RowAction::Refuse);
                }
                if response.double_clicked() {
                    action = Some(RowAction::Frame(object.id.clone()));
                } else if response.clicked() {
                    response.request_focus();
                    action = Some(RowAction::Select(object.id.clone(), false));
                }
                response.context_menu(|ui| {
                    ui.weak(Text::HierarchyRuntimeRefused.plain());
                    ui.separator();
                    if ui
                        .add(
                            egui::Button::new(Action::Frame.label())
                                .shortcut_text(self.workspace.shortcut_hint(Action::Frame)),
                        )
                        .clicked()
                    {
                        action = Some(RowAction::Frame(object.id.clone()));
                        ui.close();
                    }
                    for refused in [
                        Action::Rename,
                        Action::SaveAsPrefab,
                        Action::Duplicate,
                        Action::Delete,
                    ] {
                        ui.add_enabled(
                            false,
                            egui::Button::new(refused.label())
                                .shortcut_text(self.workspace.shortcut_hint(refused)),
                        )
                        .on_disabled_hover_text(Text::HierarchyRuntimeRefused.plain());
                    }
                });
            });
        });
        action
    }

    /// The Hierarchy row to scroll to for a runtime row awaiting focus.
    pub(super) fn runtime_focus_scroll(&mut self) -> Option<usize> {
        let (id, scroll) = self.runtime_rows.focus.as_mut()?;
        if !std::mem::take(scroll) {
            return None;
        }
        let id = id.clone();
        self.runtime_rows.display_of_runtime(&id)
    }

    /// The Hierarchy row of a runtime object's parent.
    fn runtime_parent_row(&self, object: &ObjectNode) -> Option<usize> {
        let parent = object.parent.as_deref()?;
        if let Some(row) = self.runtime_rows.display_of_runtime(parent) {
            return Some(row);
        }
        let index = self.runtime_rows.authored.get(parent).copied()?;
        self.visible_row_of(index)
            .map(|row| self.runtime_rows.display_of(row))
    }

    /// What moving to Hierarchy row `target` selects.
    pub(super) fn row_target(
        &self,
        target: usize,
        modifiers: egui::Modifiers,
        range: &std::ops::Range<usize>,
    ) -> Option<RowAction> {
        if target >= self.runtime_rows.count(self.visible_row_count()) {
            return None;
        }
        let scroll = !range.contains(&target);
        match self.runtime_rows.row(target) {
            Row::Authored(row) => Some(RowAction::Authored {
                row,
                modifiers,
                focus: (self.row_at(row).0, scroll),
            }),
            Row::Folder(row) => {
                let folder = self.arranged.folders.get(row)?.folder;
                let folder = self.session.scene().folders.list.get(folder)?;
                // Shift goes past it: a range is of objects.
                let keep = modifiers.shift;
                Some(RowAction::Folder(folder.id.clone(), scroll, keep))
            }
            Row::Runtime(shown) => self
                .runtime_rows
                .object(shown)
                .map(|object| RowAction::Select(object.id.clone(), scroll)),
            Row::More => None,
        }
    }

    /// Add a page of the objects only the running game has to a
    /// `behavior_runtime_inspect` result: ID, name and parent, 16 from the
    /// same `offset` as its other pages.
    pub(super) fn report_runtime_objects(
        &self,
        report: &mut serde_json::Value,
        args: &serde_json::Value,
    ) {
        const PAGE: usize = 16;
        let offset = args
            .get("offset")
            .and_then(serde_json::Value::as_str)
            .and_then(|offset| offset.parse::<usize>().ok())
            .unwrap_or(0);
        let rows = &self.runtime_rows;
        let Some(scene) = rows.scene() else {
            report["runtime_object_count"] = serde_json::json!(0);
            return;
        };
        let page: Vec<_> = rows
            .all()
            .iter()
            .skip(offset)
            .take(PAGE)
            .map(|&index| {
                let object = &scene.objects[index];
                serde_json::json!({
                    "id": object.id,
                    "name": object.name,
                    "parent": object.parent,
                })
            })
            .collect();
        let total = rows.all().len();
        report["runtime_objects"] = serde_json::json!(page);
        report["runtime_object_count"] = serde_json::json!(total);
        report["next_runtime_object_offset"] = serde_json::json!((offset.saturating_add(PAGE)
            < total)
            .then(|| offset.saturating_add(PAGE).to_string()));
    }

    /// The row after the listed runtime objects that counts the rest.
    pub(super) fn runtime_more_row(&self, ui: &mut egui::Ui) {
        let text = Text::HierarchyRuntimeMore
            .plain()
            .replace("{count}", &self.runtime_rows.hidden.to_string());
        ui.horizontal(|ui| {
            ui.add_space(CONTROL_HEIGHT + SPACE_XS);
            ui.add_sized(
                [ui.available_width(), ROW_HEIGHT],
                egui::Label::new(egui::RichText::new(text).weak()).truncate(),
            )
            .on_hover_text(Text::HierarchyRuntimeMoreTip.plain());
        });
    }
}

#[cfg(test)]
#[path = "component_hierarchy_runtime_tests.rs"]
pub(in crate::scene_editor) mod tests;
