//! Folders in the Hierarchy. They sort the objects at the top of the scene
//! and are not objects: `rows` never holds one. The list shows them between
//! the authored rows, first among what is in one place.
use super::component_dock::release_modifiers;
use super::component_hierarchy_runtime::RowAction;
use super::*;
use crate::scene_editor::toolbar_icons::Icon;
use crate::ui_kit::tokens::{CONTROL_HEIGHT, ICON, RADIUS_CONTROL, SPACE_XXS, TREE_INDENT};
use rot_scene::component_scene::{FolderPlace, SceneFolder, SceneFolders};
use std::collections::HashMap;

/// A listed folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FolderRow {
    /// Its place in the scene's list.
    pub folder: usize,
    pub depth: usize,
    /// The objects a click selects.
    pub count: usize,
    /// Whether something can be shown under it.
    pub holds: bool,
    /// The visible object row it is listed before.
    pub before: usize,
}

/// What the Hierarchy lists for a scene with folders.
#[derive(Default)]
pub(super) struct Arranged {
    /// Places in the rows given, under no closed row or folder.
    pub visible: Vec<usize>,
    /// How much deeper each visible row is than its depth in the scene.
    pub deeper: Vec<usize>,
    pub folders: Vec<FolderRow>,
}

impl Arranged {
    /// Folders and objects as one list.
    pub(super) fn listed(self) -> Vec<open_scenes::Listed> {
        use open_scenes::Listed;
        let mut lines = Vec::with_capacity(self.visible.len() + self.folders.len());
        let mut folders = self.folders.into_iter().peekable();
        for (row, (at, deeper)) in self.visible.into_iter().zip(self.deeper).enumerate() {
            while let Some(folder) = folders.next_if(|folder| folder.before == row) {
                lines.push(Listed::Folder(folder));
            }
            lines.push(Listed::Object(at, deeper));
        }
        lines.extend(folders.map(Listed::Folder));
        lines
    }
}

/// Sort the scene's rows into its folders: in each place first the folders,
/// then the objects in the order given. `order` is a sorted list of places
/// in `rows`; with it the folders are listed by name too.
pub(super) fn arrange(
    folders: &SceneFolders,
    closed: &BTreeSet<String>,
    objects: &[ObjectNode],
    rows: &[(usize, usize)],
    order: Option<&[usize]>,
    collapsed: &HashSet<String>,
    by_name: bool,
) -> Arranged {
    let top = folders.list.len();
    let indices = folders.indices();
    let place = |id: Option<&str>| id.and_then(|id| indices.get(id).copied()).unwrap_or(top);
    let at = |position: usize| order.map_or(position, |order| order[position]);
    // The branches of the objects at the top, by the folder each is in. The
    // last place is none.
    let mut branches: Vec<Vec<std::ops::Range<usize>>> = vec![Vec::new(); top + 1];
    let mut open: Option<(usize, usize)> = None;
    for position in 0..rows.len() {
        let (index, depth) = rows[at(position)];
        if depth == 0 {
            if let Some((folder, start)) = open {
                branches[folder].push(start..position);
            }
            open = Some((place(folders.folder_of(&objects[index].id)), position));
        }
    }
    if let Some((folder, start)) = open {
        branches[folder].push(start..rows.len());
    }
    let mut inside: Vec<Vec<usize>> = vec![Vec::new(); top + 1];
    for (index, folder) in folders.list.iter().enumerate() {
        inside[place(folder.parent.as_deref())].push(index);
    }
    if by_name {
        for list in &mut inside {
            component_hierarchy_sort::sort_by_name(list, |&index| &folders.list[index].name);
        }
    }
    // Each folder before those in it, so that counts add up from the end.
    let mut order_down = inside[top].clone();
    let mut next = 0;
    while let Some(&folder) = order_down.get(next) {
        order_down.extend(&inside[folder]);
        next += 1;
    }
    let mut counts: Vec<usize> = branches.iter().map(Vec::len).collect();
    for &folder in order_down.iter().rev() {
        counts[place(folders.list[folder].parent.as_deref())] += counts[folder];
    }

    enum Step {
        Folder(usize, usize),
        Objects(usize, usize),
    }
    let mut listed = Arranged::default();
    let under = |steps: &mut Vec<Step>, folder: usize, depth: usize| {
        steps.push(Step::Objects(folder, depth));
        steps.extend(
            inside[folder]
                .iter()
                .rev()
                .map(|&inner| Step::Folder(inner, depth)),
        );
    };
    let mut steps = Vec::new();
    under(&mut steps, top, 0);
    while let Some(step) = steps.pop() {
        match step {
            Step::Folder(folder, depth) => {
                listed.folders.push(FolderRow {
                    folder,
                    depth,
                    count: counts[folder],
                    holds: !branches[folder].is_empty() || !inside[folder].is_empty(),
                    before: listed.visible.len(),
                });
                if !closed.contains(&folders.list[folder].id) {
                    under(&mut steps, folder, depth + 1);
                }
            }
            Step::Objects(folder, deeper) => {
                for branch in &branches[folder] {
                    let mut hidden_below = None;
                    for position in branch.clone() {
                        let row = at(position);
                        let (index, depth) = rows[row];
                        if hidden_below.is_some_and(|parent| depth > parent) {
                            continue;
                        }
                        listed.visible.push(row);
                        listed.deeper.push(deeper);
                        hidden_below = collapsed.contains(&objects[index].id).then_some(depth);
                    }
                }
            }
        }
    }
    listed
}

/// What Hide in Viewport and Lock Picking on the folders come to, by place
/// in the scene's list: a folder's own or that of one it is in.
pub(super) fn folder_flags(folders: &SceneFolders, view: &SceneViewState) -> Vec<ViewFlags> {
    let mut flags: Vec<Option<ViewFlags>> = vec![None; folders.list.len()];
    if view.hidden_folders.is_empty() && view.locked_folders.is_empty() {
        return vec![ViewFlags::default(); flags.len()];
    }
    let indices = folders.indices();
    for start in 0..flags.len() {
        let mut path = Vec::new();
        let mut at = Some(start);
        let mut above = ViewFlags::default();
        while let Some(index) = at {
            if let Some(known) = flags[index] {
                above = known;
                break;
            }
            path.push(index);
            let parent = folders.list[index].parent.as_deref();
            at = parent.and_then(|parent| indices.get(parent).copied());
        }
        for index in path.into_iter().rev() {
            let id = &folders.list[index].id;
            above.hidden |= view.hidden_folders.contains(id);
            above.eye = above.hidden;
            above.locked |= view.locked_folders.contains(id);
            flags[index] = Some(above);
        }
    }
    flags.into_iter().map(Option::unwrap_or_default).collect()
}

/// The flags an object at the top takes from its folder.
pub(super) fn from_folder(
    folders: &SceneFolders,
    flags: &[ViewFlags],
) -> HashMap<String, ViewFlags> {
    if flags.iter().all(|flags| !flags.eye && !flags.locked) {
        return HashMap::new();
    }
    let indices = folders.indices();
    folders
        .objects
        .iter()
        .filter_map(|(object, folder)| {
            let flags = *flags.get(*indices.get(folder.as_str())?)?;
            (flags.eye || flags.locked).then(|| (object.clone(), flags))
        })
        .collect()
}

/// A folder ID no scene had before: a deleted folder's settings in the
/// editor, and a folder made in another copy of the scene, stay apart.
pub(super) fn fresh_id(folders: &SceneFolders) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    (0_u128..)
        .map(|more| format!("folder-{:x}", stamp + more))
        .find(|id| folders.get(id).is_none())
        .expect("finite folder IDs")
}

pub(super) struct FolderDrag {
    revision: u64,
    folder: String,
}

/// What a folder row asks for after it is drawn.
pub(super) enum FolderAction {
    /// Select what is in the folder, or add it to the selection.
    Select(String, bool),
    /// Go to another row by the arrow keys.
    Step(RowAction),
    Fold(String, bool),
    Flag(Flag, bool, String),
    Rename(String),
    Delete(String),
    /// A new folder in this one.
    New(String),
    /// Put the dragged object, and the selection it is of, in the folder.
    Put(String, String),
    Move(String, FolderPlace),
}

/// What the panel tells and hears from a folder row.
pub(super) struct FolderRowUi<'a> {
    pub display: usize,
    pub range: &'a std::ops::Range<usize>,
    pub blocked: bool,
    pub can_rename: bool,
    pub by_name: bool,
    pub rename: &'a mut Option<HierarchyRename>,
    pub step: &'a mut RenameStep,
    pub clipboard_focus: &'a mut Option<egui::Id>,
}

/// A folder dropped on the scene's own row goes to the top.
pub(super) fn dropped_at_top(
    ui: &egui::Ui,
    root: &egui::Response,
    revision: u64,
) -> Option<FolderAction> {
    root.dnd_hover_payload::<FolderDrag>()
        .filter(|drag| drag.revision == revision)?;
    let stroke = egui::Stroke::new(1.0, editor_theme::colors(ui).accent);
    ui.painter()
        .rect_stroke(root.rect, 3.0, stroke, egui::StrokeKind::Inside);
    let drag = root.dnd_release_payload::<FolderDrag>()?;
    Some(FolderAction::Move(
        drag.folder.clone(),
        FolderPlace::In(None),
    ))
}

fn count_text(count: usize) -> String {
    match count {
        0 => Text::FolderEmpty.plain().into(),
        1 => Text::FolderCountOne.plain().into(),
        count => Text::FolderCount
            .plain()
            .replace("{count}", &count.to_string()),
    }
}

impl ComponentWorkspace {
    /// The folder a click chose, while what is in it is what is selected.
    pub(super) fn folder(&self) -> Option<&str> {
        self.current_folder.as_deref()
    }

    /// The flags the object `id` takes from the folder it is in itself.
    pub(super) fn flags_of_folder(&self, id: &str) -> Option<ViewFlags> {
        let folders = &self.session.scene().folders;
        let folder = folders.folder_of(id)?;
        let index = folders.list.iter().position(|item| item.id == folder)?;
        self.folder_flags.get(index).copied()
    }

    /// The objects in a folder and in those in it, in scene order.
    fn in_folder(&self, id: &str) -> Vec<String> {
        let scene = self.session.scene();
        let folders = &scene.folders;
        let within = folders.within(id);
        scene
            .objects
            .iter()
            .filter(|object| {
                folders
                    .folder_of(&object.id)
                    .is_some_and(|folder| within.contains(folder))
            })
            .map(|object| object.id.clone())
            .collect()
    }

    /// After the selection or the scene changed: a folder stays chosen only
    /// while it is there and what is in it is selected.
    pub(super) fn check_folder(&mut self) {
        let Some(id) = &self.current_folder else {
            return;
        };
        let objects = self.in_folder(id);
        if self.session.scene().folders.get(id).is_none()
            || objects.len() != self.selection.len()
            || objects
                .iter()
                .any(|object| !self.selection.contains(object))
        {
            self.current_folder = None;
        }
    }

    pub(super) fn select_folder(&mut self, id: String, additive: bool) {
        let objects = self.in_folder(&id);
        self.asset_browser.selected = None;
        if !additive {
            self.selection.clear();
        }
        self.selection.extend(objects);
        self.selection_anchor = None;
        self.current_folder = (!additive).then(|| id.clone());
        self.folder_focus = Some((id, false));
        self.rebuild_draft();
    }

    /// Finish an edit of the folders: its name in Undo History, and the
    /// rows as they are now.
    fn folders_edited(
        &mut self,
        before: u64,
        label: Text,
        result: Result<u64, SceneError>,
    ) -> bool {
        match result {
            Ok(_) => {
                self.session.label_edit(before, label.plain());
                self.error = None;
                self.refresh();
                true
            }
            Err(error) => {
                self.error = Some(match error {
                    SceneError::Invalid(message) => message,
                    error => error.to_string(),
                });
                false
            }
        }
    }

    /// New Folder, or Folder from Selection with `objects`.
    fn new_folder(&mut self, parent: Option<&str>, objects: &[String], label: Text) {
        let id = fresh_id(&self.session.scene().folders);
        let objects: Vec<_> = objects.iter().map(String::as_str).collect();
        let revision = self.session.revision();
        let made = self.session.create_folder(
            revision,
            &id,
            Text::FolderNewName.plain(),
            parent,
            &objects,
        );
        if self.folders_edited(revision, label, made) {
            self.select_folder(id.clone(), false);
            self.reveal_folder(&id);
            self.begin_folder_rename(&id, true);
        }
    }

    /// New Folder and Folder from Selection, in a menu.
    pub(super) fn folder_menu(&mut self, ui: &mut egui::Ui) {
        for (action, tip) in [
            (Action::NewFolder, Text::NewFolderTip),
            (Action::FolderFromSelection, Text::FolderFromSelectionTip),
        ] {
            let ready = self.prefab_stage.is_none()
                && (action == Action::NewFolder || !self.selection.is_empty());
            ui.add_enabled_ui(ready, |ui| self.menu_action(ui, action))
                .response
                .on_hover_text(tip.plain());
        }
    }

    /// A folder in the chosen one, or at the top.
    pub(super) fn new_folder_from_ui(&mut self) {
        let parent = self.current_folder.clone();
        self.new_folder(parent.as_deref(), &[], Text::LabelNewFolder);
    }

    /// Put the selected objects in a new folder. It is in the folder they
    /// are all in, or at the top.
    pub(super) fn folder_from_selection(&mut self, hit: Option<&str>) {
        let ids = self.target_ids(hit);
        if ids.is_empty() {
            return;
        }
        let folders = &self.session.scene().folders;
        // A selected child comes along with its parent and is in no folder.
        let chosen: HashSet<_> = ids.iter().map(String::as_str).collect();
        let mut places = self
            .session
            .scene()
            .objects
            .iter()
            .filter(|object| object.parent.is_none() && chosen.contains(object.id.as_str()))
            .map(|object| folders.folder_of(&object.id));
        let first = places.next().flatten();
        let shared = first.filter(|_| places.all(|place| place == first));
        let parent = shared.map(str::to_owned);
        self.new_folder(parent.as_deref(), &ids, Text::LabelFolderFromSelection);
    }

    pub(super) fn delete_folder(&mut self, id: &str) {
        let revision = self.session.revision();
        let deleted = self.session.delete_folder(revision, id);
        self.folders_edited(revision, Text::HistoryDeleteFolder, deleted);
    }

    pub(super) fn put_in_folder(&mut self, ids: &[String], folder: Option<&str>) {
        let ids: Vec<_> = ids.iter().map(String::as_str).collect();
        let revision = self.session.revision();
        let put = self.session.put_in_folder(revision, &ids, folder);
        self.folders_edited(revision, Text::HistoryMoveToFolder, put);
    }

    pub(super) fn move_folder(&mut self, id: &str, place: &FolderPlace) {
        let revision = self.session.revision();
        let moved = self.session.move_folder(revision, id, place);
        self.folders_edited(revision, Text::HistoryMoveFolder, moved);
    }

    pub(super) fn begin_folder_rename(&mut self, id: &str, scroll: bool) {
        if !self.hierarchy_rename_available() {
            return;
        }
        let Some(folder) = self.session.scene().folders.get(id) else {
            return;
        };
        self.hierarchy_rename = Some(HierarchyRename {
            index: usize::MAX,
            folder: true,
            id: folder.id.clone(),
            revision: self.session.revision(),
            name: folder.name.clone(),
            focus: true,
            field_id: None,
            error: None,
        });
        if scroll {
            self.folder_focus = Some((id.to_owned(), true));
        }
        self.hierarchy_name_click = None;
    }

    /// Put the keyboard back on the row that was renamed.
    pub(super) fn focus_renamed(&mut self, draft: &HierarchyRename) {
        if draft.folder {
            self.folder_focus = Some((draft.id.clone(), false));
        } else {
            self.hierarchy_focus = Some((draft.index, false));
        }
    }

    /// Change which folders are hidden, locked or closed, in the editor's
    /// settings for this scene.
    fn change_folder_view(&mut self, change: impl FnOnce(&mut SceneViewState)) -> bool {
        let changed = self
            .workspace
            .change_scene_view(&self.path, &mut self.scene_view, change);
        self.error = changed.err();
        self.error.is_none()
    }

    pub(super) fn set_folders_closed(&mut self, ids: Vec<String>, closed: bool) {
        self.change_folder_view(|view| {
            for id in ids {
                if closed {
                    view.closed_folders.insert(id);
                } else {
                    view.closed_folders.remove(&id);
                }
            }
        });
        self.refresh_disclosure();
    }

    pub(super) fn set_folder_flag(&mut self, flag: Flag, set: bool, id: String) {
        if self.change_folder_view(|view| {
            let flags = match flag {
                Flag::Hidden => &mut view.hidden_folders,
                Flag::Locked => &mut view.locked_folders,
            };
            if set {
                flags.insert(id);
            } else {
                flags.remove(&id);
            }
        }) {
            self.refresh_view();
        }
    }

    /// Open or close a folder of another open scene.
    pub(super) fn fold_folder_beside(&mut self, scene: usize, id: &str) {
        let scene = &mut self.open_scenes.others[scene];
        let changed =
            self.workspace
                .change_scene_view(&scene.path, &mut scene.document.scene_view, |view| {
                    if !view.closed_folders.remove(id) {
                        view.closed_folders.insert(id.to_owned());
                    }
                });
        scene.changed();
        self.error = changed.err();
    }

    /// Open the folders above `id`.
    pub(super) fn reveal_folder(&mut self, id: &str) {
        let folders = &self.session.scene().folders;
        let above = folders.outward(id).into_iter().skip(1);
        let closed: Vec<_> = above
            .filter(|folder| self.scene_view.closed_folders.contains(&folder.id))
            .map(|folder| folder.id.clone())
            .collect();
        if !closed.is_empty() {
            self.set_folders_closed(closed, false);
        }
    }

    /// Open the folder of the object `id` and those above it.
    pub(super) fn reveal_folder_of(&mut self, id: &str) {
        let Some(folder) = self.session.scene().folder_of(id).map(str::to_owned) else {
            return;
        };
        self.reveal_folder(&folder);
        if self.scene_view.closed_folders.contains(&folder) {
            self.set_folders_closed(vec![folder], false);
        }
    }

    /// The list's place of a folder, when it is shown.
    pub(super) fn display_of_folder(&self, id: &str) -> Option<usize> {
        let list = &self.session.scene().folders.list;
        let listed = &self.arranged.folders;
        let row = listed.iter().position(|row| list[row.folder].id == id)?;
        self.runtime_rows.display_of_folder(row)
    }

    /// The row to scroll to for a folder awaiting focus.
    pub(super) fn folder_focus_scroll(&mut self) -> Option<usize> {
        let (id, scroll) = self.folder_focus.as_mut()?;
        if !std::mem::take(scroll) {
            return None;
        }
        let id = id.clone();
        self.display_of_folder(&id)
    }

    pub(super) fn apply_folder_action(&mut self, ctx: &egui::Context, action: FolderAction) {
        // The eye, the lock and the arrow change no scene.
        let of_view = matches!(action, FolderAction::Fold(..) | FolderAction::Flag(..));
        if !of_view && self.authored_edit_pending() {
            return;
        }
        match action {
            FolderAction::Select(id, additive) => {
                self.select_from_panel(ctx, DeferredSelection::Folder(id, additive));
            }
            FolderAction::Step(action) => self.apply_runtime_row_action(ctx, action),
            FolderAction::Fold(id, closed) => self.set_folders_closed(vec![id], closed),
            FolderAction::Flag(flag, set, id) => self.set_folder_flag(flag, set, id),
            FolderAction::Rename(id) => self.begin_folder_rename(&id, false),
            FolderAction::Delete(id) => self.delete_folder(&id),
            FolderAction::New(parent) => {
                self.new_folder(Some(&parent), &[], Text::LabelNewFolder);
            }
            FolderAction::Put(object, folder) => {
                let ids = self.target_ids(Some(&object));
                self.put_in_folder(&ids, Some(&folder));
            }
            FolderAction::Move(id, place) => self.move_folder(&id, &place),
        }
        ctx.request_repaint();
    }

    /// Draw the folder listed at `row`.
    pub(super) fn folder_row_ui(
        &mut self,
        ui: &mut egui::Ui,
        row: usize,
        with: FolderRowUi,
    ) -> Option<FolderAction> {
        let row = *self.arranged.folders.get(row)?;
        let folder = self.session.scene().folders.list.get(row.folder)?.clone();
        let closed = self.scene_view.closed_folders.contains(&folder.id);
        let focus_request = self
            .folder_focus
            .take_if(|(id, _)| *id == folder.id)
            .is_some();
        ui.push_id(("hierarchy_folder", &folder.id), |ui| {
            ui.horizontal(|ui| self.folder_row(ui, &row, &folder, closed, focus_request, with))
                .inner
        })
        .inner
    }

    fn folder_row(
        &mut self,
        ui: &mut egui::Ui,
        row: &FolderRow,
        folder: &SceneFolder,
        closed: bool,
        focus_request: bool,
        with: FolderRowUi,
    ) -> Option<FolderAction> {
        let mut action = None;
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        let row_rect = egui::Rect::from_min_size(
            ui.next_widget_position() - egui::vec2(0.0, ROW_HEIGHT / 2.0),
            egui::vec2(ui.available_width(), ROW_HEIGHT),
        );
        let active = self.current_folder.as_ref() == Some(&folder.id);
        let hovered = ui.rect_contains_pointer(row_rect);
        let palette = editor_theme::colors(ui);
        if active || hovered {
            let fill = if active {
                palette.selection
            } else {
                palette.raised
            };
            ui.painter().rect_filled(row_rect, RADIUS_CONTROL, fill);
            if active {
                let accent = egui::Rect::from_min_size(
                    row_rect.left_top() + egui::vec2(0.0, SPACE_XS),
                    egui::vec2(SPACE_XXS, ROW_HEIGHT - 2.0 * SPACE_XS),
                );
                ui.painter().rect_filled(accent, 1.0, palette.accent);
            }
        }
        let flags = |index: Option<usize>| {
            index
                .and_then(|index| self.folder_flags.get(index).copied())
                .unwrap_or_default()
        };
        let own = flags(Some(row.folder));
        let above = flags(folder.parent.as_deref().and_then(|parent| {
            let list = &self.session.scene().folders.list;
            list.iter().position(|folder| folder.id == parent)
        }));
        let flag_states = [
            (Flag::Hidden, own.eye, above.eye),
            (Flag::Locked, own.locked, above.locked),
        ];
        let focused_here = ui.memory(|memory| memory.has_focus(ui.scope_id().with("folder")));
        let show_actions = hovered || focused_here;
        let shown_flags = flag_states
            .iter()
            .filter(|(_, set, inherited)| show_actions || *set || *inherited)
            .count();
        let reserved = shown_flags as f32 * (CONTROL_HEIGHT + SPACE_XS);
        let indent = (TREE_INDENT * row.depth as f32)
            .min((row_rect.width() - reserved - 4.0 * CONTROL_HEIGHT).max(0.0));
        if indent > 0.0 {
            ui.add_space(indent);
        }
        if row.holds {
            let disclosure = hierarchy_disclosure(ui, &folder.name, closed);
            if disclosure.clicked() {
                disclosure.request_focus();
                action = Some(FolderAction::Fold(folder.id.clone(), !closed));
            }
        } else {
            ui.add_space(CONTROL_HEIGHT);
        }
        let (icon, _) = ui.allocate_exact_size(egui::vec2(ICON, ROW_HEIGHT), egui::Sense::hover());
        Icon::Folder.paint(
            ui.painter(),
            icon.center(),
            egui::Stroke::new(1.2, palette.secondary),
        );
        if let Some(draft) = with
            .rename
            .as_mut()
            .filter(|draft| draft.folder && draft.id == folder.id)
        {
            *with.step = draft.show(ui);
            return action;
        }
        let name_size = egui::vec2((ui.available_width() - reserved).max(0.0), ROW_HEIGHT);
        let (name_rect, _) = ui.allocate_exact_size(name_size, egui::Sense::hover());
        let response = ui.interact(
            name_rect,
            ui.scope_id().with("folder"),
            egui::Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), active, &folder.name)
        });
        let count = count_text(row.count);
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(format!("{}. {count}", Text::FolderTag.plain()));
        });
        if ui.is_rect_visible(name_rect) {
            let name_rect = super::prefab_marks::paint_tag(ui, name_rect, &row.count.to_string());
            let galley = egui::WidgetText::from(&folder.name).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                (name_rect.width() - SPACE_XS).max(0.0),
                egui::TextStyle::Body,
            );
            ui.painter().galley(
                name_rect.left_center() + egui::vec2(0.0, -galley.size().y / 2.0),
                galley,
                ui.visuals().text_color(),
            );
        }
        let response = response.on_hover_text(format!(
            "{}\n{count}\n{}",
            folder.name,
            Text::FolderTip.plain()
        ));
        for (flag, set, inherited) in flag_states {
            if (show_actions || set || inherited) && flag.button(ui, &folder.name, set, inherited) {
                action = Some(FolderAction::Flag(flag, !set, folder.id.clone()));
            }
        }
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
            *with.clipboard_focus = Some(response.id);
            if !egui::Popup::is_any_open(ui.ctx()) {
                if with.can_rename && self.workspace.consume_hierarchy_rename(ui.ctx()) {
                    action = Some(FolderAction::Rename(folder.id.clone()));
                }
                if let Some((key, modifiers)) = hierarchy_key(ui, response.id) {
                    let opens = row.holds && key == egui::Key::ArrowRight && closed;
                    let closes = row.holds && key == egui::Key::ArrowLeft && !closed;
                    let step = |to: Option<usize>| {
                        let action = self.row_target(to?, modifiers, with.range)?;
                        Some(FolderAction::Step(action))
                    };
                    let next = match key {
                        _ if opens || closes => Some(FolderAction::Fold(folder.id.clone(), closes)),
                        egui::Key::ArrowUp => step(with.display.checked_sub(1)),
                        egui::Key::ArrowDown => step(Some(with.display + 1)),
                        egui::Key::ArrowRight if row.holds => step(Some(with.display + 1)),
                        egui::Key::ArrowLeft => step(
                            folder
                                .parent
                                .as_deref()
                                .and_then(|parent| self.display_of_folder(parent)),
                        ),
                        _ => None,
                    };
                    action = next.or(action);
                }
            }
        }
        let revision = self.session.revision();
        if response.drag_started() {
            response.dnd_set_drag_payload(FolderDrag {
                revision,
                folder: folder.id.clone(),
            });
        }
        if let Some(drop) = folder_drop(ui, &response, folder, revision, with.by_name) {
            action = Some(drop);
        }
        if response.clicked() {
            response.request_focus();
            let modifiers = ui.input(|input| release_modifiers(input).unwrap_or(input.modifiers));
            action = Some(FolderAction::Select(
                folder.id.clone(),
                modifiers.command || modifiers.ctrl,
            ));
        }
        response.context_menu(|ui| {
            for (flag, set, inherited) in flag_states {
                if ui
                    .add_enabled(!inherited, egui::Button::new(flag.action(!set).plain()))
                    .clicked()
                {
                    action = Some(FolderAction::Flag(flag, !set, folder.id.clone()));
                    ui.close();
                }
            }
            ui.separator();
            let can_edit = !with.blocked && self.hierarchy_rename_available();
            for (choice, chosen) in [
                (Action::NewFolder, FolderAction::New as fn(String) -> _),
                (Action::Rename, FolderAction::Rename),
                (Action::Delete, FolderAction::Delete),
            ] {
                if action_menu_item(ui, &self.workspace, choice, can_edit) {
                    action = Some(chosen(folder.id.clone()));
                }
            }
        });
        action
    }
}

/// An object or a folder dropped on a folder's row.
fn folder_drop(
    ui: &egui::Ui,
    row: &egui::Response,
    folder: &SceneFolder,
    revision: u64,
    by_name: bool,
) -> Option<FolderAction> {
    let stroke = egui::Stroke::new(1.0, editor_theme::colors(ui).accent);
    let into = |painter: &egui::Painter| {
        painter.rect_stroke(row.rect, 3.0, stroke, egui::StrokeKind::Inside);
    };
    if row
        .dnd_hover_payload::<HierarchyDrag>()
        .is_some_and(|drag| drag.revision == revision)
    {
        into(ui.painter());
        let drag = row.dnd_release_payload::<HierarchyDrag>()?;
        return Some(FolderAction::Put(drag.object_id.clone(), folder.id.clone()));
    }
    row.dnd_hover_payload::<FolderDrag>()
        .filter(|drag| drag.revision == revision && drag.folder != folder.id)?;
    let rect = row.rect;
    let y = ui
        .input(|input| input.pointer.interact_pos())
        .map_or(rect.center().y, |pos| pos.y);
    let edge = rect.height() * 0.25;
    // Sorted by name, a place between folders means nothing in the scene.
    let before = match () {
        () if by_name => None,
        () if y < rect.top() + edge => Some(true),
        () if y > rect.bottom() - edge => Some(false),
        () => None,
    };
    let place = match before {
        Some(before) => {
            let y = if before { rect.top() } else { rect.bottom() };
            ui.painter().hline(rect.x_range(), y, stroke);
            FolderPlace::Beside {
                folder: folder.id.clone(),
                before,
            }
        }
        None => {
            into(ui.painter());
            FolderPlace::In(Some(folder.id.clone()))
        }
    };
    let drag = row.dnd_release_payload::<FolderDrag>()?;
    Some(FolderAction::Move(drag.folder.clone(), place))
}

#[cfg(all(test, unix))]
#[path = "component_hierarchy_folders_tests.rs"]
mod tests;
