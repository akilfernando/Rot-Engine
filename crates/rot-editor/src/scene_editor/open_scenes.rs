//! The other scenes open beside the one being edited (P5B-290).
//!
//! `ComponentWorkspace::session` and `path` are the active scene's, as with
//! one scene. The others wait in [`OpenScenes`], each with its own
//! document. With none open the list is empty and nothing here runs.
use super::component_hierarchy_folders::{self, FolderRow};
use super::parked_document::ParkedDocument;
use super::*;
use crate::workspace::MAX_OPEN_SCENES;
use rot_scene::component_scene::{scene_part_document, ComponentScene, SceneBeside};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

/// How often the files of the other open scenes are looked at.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// What the project folder holds for an open scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OnDisk {
    Same,
    /// Something else wrote the file since it was opened or saved, and the
    /// scene has edits that are not saved or the new file does not open.
    Changed(Option<String>),
    Missing,
}

/// A scene shown in the Scene view beside the active one.
struct Drawn {
    revision: u64,
    by_name: bool,
    beside: SceneBeside,
    rows: Vec<(usize, usize)>,
    /// What is listed: rows under no closed one, and the folders.
    listed: Vec<Listed>,
    /// Locked by the folder they are in, by object index.
    locked: HashSet<usize>,
    /// Why Play cannot load the scene beside another.
    refusal: Option<String>,
}

/// A line under the scene's heading.
#[derive(Clone, Copy)]
pub(super) enum Listed {
    Folder(FolderRow),
    /// A place in `rows`, and how much deeper it is in folders.
    Object(usize, usize),
}

/// A listed object: its place in the scene, its depth and whether it has
/// children.
pub(super) struct ListedObject {
    pub index: usize,
    pub depth: usize,
    pub parent: bool,
}

pub(super) struct OpenScene {
    /// Names this scene's drawn objects; no other scene ever has it.
    number: u64,
    pub(super) path: PathBuf,
    pub(super) document: ParkedDocument,
    pub(super) expanded: bool,
    pub(super) on_disk: OnDisk,
    /// The file's size and time when it was last compared; `None` compares
    /// it again.
    stamp: Option<Option<(u64, Option<SystemTime>)>>,
    drawn: Option<Drawn>,
    /// It has been the active scene since it was opened.
    pub(super) visited: bool,
}

fn next_number() -> u64 {
    crate::scene_editor::GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
}

/// Rows under no closed row, by position in `rows`.
fn visible_rows(
    rows: &[(usize, usize)],
    objects: &[ObjectNode],
    closed: &HashSet<String>,
) -> Vec<usize> {
    let mut under = None;
    let mut visible = Vec::with_capacity(rows.len());
    for (row, &(index, depth)) in rows.iter().enumerate() {
        if under.is_some_and(|closed| depth > closed) {
            continue;
        }
        under = closed.contains(&objects[index].id).then_some(depth);
        visible.push(row);
    }
    visible
}

impl OpenScene {
    fn new(path: PathBuf, session: ComponentSession) -> Self {
        Self {
            number: next_number(),
            path,
            document: ParkedDocument::opened(session),
            expanded: true,
            on_disk: OnDisk::Same,
            stamp: None,
            drawn: None,
            visited: false,
        }
    }

    pub(super) fn number(&self) -> u64 {
        self.number
    }

    /// Another document is in this place now.
    pub(super) fn renumber(&mut self) {
        self.number = next_number();
        self.on_disk = OnDisk::Same;
        self.stamp = None;
        self.expanded = true;
        self.changed();
    }

    /// Write the scene to its own file. A file something else wrote since
    /// is not replaced.
    pub(super) fn save(&mut self) -> Result<(), String> {
        self.document
            .session
            .save_recorded(&self.path)
            .map_err(|error| error.to_string())?;
        self.stamp = None;
        self.on_disk = OnDisk::Same;
        Ok(())
    }

    pub(super) fn file(&self) -> &str {
        file_name(&self.path)
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.document.session.is_dirty()
    }

    /// Draw and list the scene again: its document or its folds changed.
    pub(super) fn changed(&mut self) {
        self.drawn = None;
    }

    fn prefix(&self) -> String {
        format!("beside.{}.", self.number)
    }

    /// Prepare what is drawn and listed, if it is not up to date.
    fn prepare(&mut self, by_name: bool) {
        let session = &self.document.session;
        if self
            .drawn
            .as_ref()
            .is_some_and(|drawn| drawn.revision == session.revision() && drawn.by_name == by_name)
        {
            return;
        }
        let scene = session.scene();
        let (rows, parents) = hierarchy_rows(&scene.objects);
        // Hide in Viewport passes to children, as in the active scene.
        let view = &self.document.scene_view;
        let flags = component_hierarchy_folders::folder_flags(&scene.folders, view);
        let from_folder = component_hierarchy_folders::from_folder(&scene.folders, &flags);
        let mut hidden: HashSet<&str> = HashSet::new();
        if !view.hidden.is_empty() || !from_folder.is_empty() {
            for &(index, _) in &rows {
                let id = scene.objects[index].id.as_str();
                if view.hidden.contains(id)
                    || from_folder.get(id).is_some_and(|flags| flags.eye)
                    || parents[index]
                        .is_some_and(|parent| hidden.contains(scene.objects[parent].id.as_str()))
                {
                    hidden.insert(id);
                }
            }
        }
        let beside = SceneBeside::new(scene, &self.prefix(), &|id| hidden.contains(id));
        let rows = if by_name {
            component_hierarchy_sort::NameOrder::build(0, &scene.objects, &rows, &parents)
                .rows
                .into_iter()
                .map(|row| rows[row])
                .collect()
        } else {
            rows
        };
        let collapsed = &self.document.collapsed_objects;
        let listed = if scene.folders.list.is_empty() {
            let visible = visible_rows(&rows, &scene.objects, collapsed);
            visible
                .into_iter()
                .map(|row| Listed::Object(row, 0))
                .collect()
        } else {
            let closed = &view.closed_folders;
            component_hierarchy_folders::arrange(
                &scene.folders,
                closed,
                &scene.objects,
                &rows,
                None,
                collapsed,
                by_name,
            )
            .listed()
        };
        let locked = rows
            .iter()
            .map(|&(index, _)| index)
            .filter(|&index| {
                let flags = from_folder.get(&scene.objects[index].id);
                flags.is_some_and(|flags| flags.locked)
            })
            .collect();
        self.drawn = Some(Drawn {
            revision: session.revision(),
            by_name,
            beside,
            rows,
            listed,
            locked,
            refusal: scene_part_document(self.file(), scene.clone())
                .err()
                .map(super::open_scenes_move::plain),
        });
    }

    /// The objects listed under the heading: index and depth.
    pub(super) fn listed(&mut self, by_name: bool) -> usize {
        self.prepare(by_name);
        if !self.expanded {
            return 0;
        }
        self.drawn.as_ref().map_or(0, |drawn| drawn.listed.len())
    }

    pub(super) fn row(&self, row: usize) -> Option<Listed> {
        self.drawn.as_ref()?.listed.get(row).copied()
    }

    /// The object of a line [`Listed::Object`].
    pub(super) fn object_at(&self, at: usize, deeper: usize) -> Option<ListedObject> {
        let rows = &self.drawn.as_ref()?.rows;
        let (index, depth) = *rows.get(at)?;
        Some(ListedObject {
            index,
            depth: depth + deeper,
            parent: rows.get(at + 1).is_some_and(|&(_, next)| next > depth),
        })
    }

    /// Why Play cannot start with this scene open, when it cannot.
    pub(super) fn refusal(&self) -> Option<&str> {
        self.drawn.as_ref()?.refusal.as_deref()
    }

    pub(super) fn toggle(&mut self, id: &str) {
        if !self.document.collapsed_objects.remove(id) {
            self.document.collapsed_objects.insert(id.to_owned());
        }
        self.changed();
    }

    /// Take what the file says now, unsaved changes or not. The Undo steps
    /// end there; folds and the Agent pane stay.
    fn read_again(&mut self, ended: &mut Vec<ComponentSession>) -> Result<(), String> {
        let session = ComponentSession::open(&self.path).map_err(|error| error.to_string())?;
        let old = std::mem::replace(&mut self.document, ParkedDocument::opened(session));
        self.document.collapsed_objects = old.collapsed_objects;
        self.document.scene_view = old.scene_view;
        #[cfg(any(target_os = "linux", windows))]
        {
            self.document.agent = old.agent;
        }
        ended.push(old.session);
        // Steps recorded with the old document do not fit this one.
        self.number = next_number();
        self.on_disk = OnDisk::Same;
        self.changed();
        Ok(())
    }

    /// Compare the file with the document. A scene without unsaved edits
    /// takes what the file says now; its Undo steps end there. Newer prefab
    /// copies are no edit: they are made again from the prefab files.
    fn look_at_file(&mut self, ended: &mut Vec<ComponentSession>) -> bool {
        let stamp = std::fs::metadata(&self.path)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|file| (file.len(), file.modified().ok()));
        if self.stamp.as_ref() == Some(&stamp) {
            return false;
        }
        let before = self.on_disk.clone();
        self.stamp = Some(stamp);
        if stamp.is_none() {
            self.on_disk = OnDisk::Missing;
            return before != self.on_disk;
        }
        let same = self
            .document
            .session
            .recovery_snapshot()
            .is_some_and(|(_, digest, _)| {
                std::fs::read(&self.path)
                    .is_ok_and(|bytes| <[u8; 32]>::from(Sha256::digest(bytes)) == digest)
            });
        if same {
            self.on_disk = OnDisk::Same;
            return before != self.on_disk;
        }
        if self.is_dirty() && !self.document.session.only_refreshed() {
            self.on_disk = OnDisk::Changed(None);
            return before != self.on_disk;
        }
        match self.read_again(ended) {
            Ok(()) => true,
            Err(error) => {
                // Perhaps half written: read it again next time.
                self.stamp = None;
                self.on_disk = OnDisk::Changed(Some(error));
                before != self.on_disk
            }
        }
    }
}

/// What the project's files changed in a scene.
#[derive(Default)]
struct Settled {
    changed: bool,
    /// Copies of a prefab among it.
    prefabs: bool,
}

#[derive(Default)]
pub(super) struct OpenScenes {
    pub(super) others: Vec<OpenScene>,
    /// The active scene with what the others draw, as last projected.
    pub(super) view: Option<Box<ComponentScene>>,
    /// Why the others are not drawn, when they are not.
    pub(super) not_drawn: Option<String>,
    looked: Option<Instant>,
    /// The project's prefabs or materials changed since the others took them.
    pub(super) linked_files_changed: bool,
    /// An unsaved scene the person asked to close.
    pub(super) closing: Option<super::open_scenes_switch::Closing>,
    /// A move to another open scene that empties references.
    pub(super) moving: Option<super::open_scenes_move::Moving>,
    /// The new file Save Scene As opens in place of the active scene.
    pub(super) keep_for: Option<String>,
}

impl OpenScenes {
    pub(super) fn is_empty(&self) -> bool {
        self.others.is_empty()
    }

    /// What Play loads beside the active scene: each as it is shown.
    pub(super) fn play_parts(&self) -> Vec<crate::behavior_ui::OpenPart> {
        self.others
            .iter()
            .map(|scene| crate::behavior_ui::OpenPart {
                file: scene.file().to_owned(),
                version: (scene.number, scene.document.session.revision()),
                scene: scene.document.session.shared_scene(),
            })
            .collect()
    }

    /// The other scenes for an AI app, which works with the active one.
    pub(super) fn status(&self) -> serde_json::Value {
        self.others
            .iter()
            .map(|scene| serde_json::json!({"file": scene.file(), "dirty": scene.is_dirty()}))
            .collect()
    }

    pub(super) fn position(&self, number: u64) -> Option<usize> {
        self.others.iter().position(|scene| scene.number == number)
    }

    pub(super) fn number_of(&self, path: &Path) -> Option<u64> {
        let same = |open: &Path| {
            open == path
                || open
                    .canonicalize()
                    .is_ok_and(|open| path.canonicalize().is_ok_and(|path| path == open))
        };
        self.others
            .iter()
            .find(|scene| same(&scene.path))
            .map(|scene| scene.number)
    }

    /// The scene and object drawn as `shown`, when another scene's.
    pub(super) fn object_shown(&self, shown: &str) -> Option<(u64, String)> {
        self.others.iter().find_map(|scene| {
            let index = scene.drawn.as_ref()?.beside.index_of(shown)?;
            let object = scene.document.session.scene().objects.get(index)?;
            Some((scene.number, object.id.clone()))
        })
    }

    /// The scene the Scene view's projection was made from.
    pub(super) fn projected<'a>(&'a self, active: &'a ComponentScene) -> &'a ComponentScene {
        self.view.as_deref().unwrap_or(active)
    }

    /// Add the drawn names of the others' objects that Lock Picking keeps
    /// from being clicked, on the object or an ancestor.
    fn lock_objects(&self, locked: &mut BTreeSet<String>) {
        for scene in &self.others {
            let flags = &scene.document.scene_view.locked;
            let Some(drawn) = scene
                .drawn
                .as_ref()
                .filter(|drawn| !flags.is_empty() || !drawn.locked.is_empty())
            else {
                continue;
            };
            let objects = &scene.document.session.scene().objects;
            // Rows list parents first: a deeper row below a locked one is
            // under it.
            let mut under = None;
            for &(index, depth) in &drawn.rows {
                if under.is_some_and(|locked| depth <= locked) {
                    under = None;
                }
                if under.is_none()
                    && (flags.contains(&objects[index].id) || drawn.locked.contains(&index))
                {
                    under = Some(depth);
                }
                if under.is_some() {
                    locked.extend(drawn.beside.id_of(index).map(str::to_owned));
                }
            }
        }
    }

    /// What the Scene view draws: `active` and the others after it.
    fn compose(&mut self, active: &ComponentScene, by_name: bool) -> Option<Box<ComponentScene>> {
        if self.others.is_empty() {
            return None;
        }
        for scene in &mut self.others {
            // An ID that already starts so would name two objects.
            while active.uses_id_prefix(&scene.prefix()) {
                scene.number = next_number();
                scene.changed();
            }
            scene.prepare(by_name);
        }
        let drawn = self
            .others
            .iter()
            .filter_map(|scene| scene.drawn.as_ref())
            .map(|drawn| &drawn.beside);
        Some(Box::new(active.with_beside(drawn)))
    }
}

#[cfg(test)]
thread_local! {
    /// How often this thread projected a scene for a Scene view.
    pub(super) static PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Scene view's projection and the world poses of the active scene.
pub(super) type Projection = Result<
    (
        rot_render::component_preview::ComponentPreview,
        Vec<glam::DMat4>,
    ),
    SceneError,
>;

impl ComponentWorkspace {
    /// Project the active scene and the others for the Scene view. World
    /// poses are the active scene's alone. Another scene that cannot be
    /// drawn beside it never keeps the active scene from being drawn.
    pub(super) fn project_open_scenes(
        &mut self,
        hidden: &BTreeSet<String>,
        lights_only: &BTreeSet<String>,
        locked: BTreeSet<String>,
    ) -> Projection {
        let (projection, view, not_drawn) = self.project_beside(None, hidden, lights_only, locked);
        self.open_scenes.view = view;
        self.open_scenes.not_drawn = not_drawn;
        projection
    }

    /// Project `edited`, a copy of the active scene with a value that is
    /// still being dragged, as the last refresh projected the scene itself.
    pub(super) fn project_edited(&mut self, edited: &ComponentScene) -> Projection {
        let filter = std::mem::take(&mut self.view_filter);
        let locked = filter.locked.clone();
        let (projection, ..) =
            self.project_beside(Some(edited), &filter.hidden, &filter.lights_only, locked);
        self.view_filter = filter;
        projection
    }

    /// The projection, the composed scene it was made from when others were
    /// drawn with it, and why they could not be.
    fn project_beside(
        &mut self,
        edited: Option<&ComponentScene>,
        hidden: &BTreeSet<String>,
        lights_only: &BTreeSet<String>,
        locked: BTreeSet<String>,
    ) -> (Projection, Option<Box<ComponentScene>>, Option<String>) {
        #[cfg(test)]
        PROJECTIONS.with(|count| count.set(count.get() + 1));
        use rot_render::component_preview::project_editor_keeping_lights as project;
        let layers = self.physics_settings.sorting_layers();
        let by_name = !self.open_scenes.is_empty() && self.hierarchy_by_name();
        let active = edited.unwrap_or_else(|| self.session.scene());
        // Prefab Mode and Isolation View show their own objects alone.
        let composed = if self.prefab_stage.is_some() || self.isolation.is_some() {
            None
        } else {
            self.open_scenes.compose(active, by_name)
        };
        let mut not_drawn = None;
        if let Some(view) = composed {
            let own = active.objects.len();
            let mut unpickable = locked.clone();
            self.open_scenes.lock_objects(&mut unpickable);
            match project(&view, hidden, lights_only, unpickable, layers) {
                Ok((mut preview, mut world)) => {
                    // Only a missing parent fails here, and that refused above.
                    let _ = preview.set_ground(&view, &self.meshes);
                    world.truncate(own);
                    let preview = preview.with_object_layers(&view, &self.physics_settings);
                    return (Ok((preview, world)), Some(view), None);
                }
                Err(error) => not_drawn = Some(error.to_string()),
            }
        }
        let alone =
            project(active, hidden, lights_only, locked, layers).map(|(mut preview, world)| {
                let _ = preview.set_ground(active, &self.meshes);
                if self.prefab_stage.is_some() {
                    preview = preview.with_own_sprite_colors();
                }
                (
                    preview.with_object_layers(active, &self.physics_settings),
                    world,
                )
            });
        (alone, None, not_drawn)
    }

    pub(super) fn active_file(&self) -> &str {
        file_name(&self.path)
    }

    /// Whether `path` is the active scene or one of the others.
    pub(super) fn scene_is_open(&self, path: &Path) -> bool {
        self.path == path
            || self
                .path
                .canonicalize()
                .is_ok_and(|open| path.canonicalize().is_ok_and(|path| path == open))
            || self.open_scenes.number_of(path).is_some()
    }

    /// Show the opened scene at `path` beside the active one. A scene is
    /// open once: two copies could overwrite each other's work.
    pub(super) fn open_beside(
        &mut self,
        path: PathBuf,
        session: ComponentSession,
    ) -> Result<(), String> {
        if self.prefab_stage.is_some() {
            return Err(Text::OpenScenesPrefabMode.plain().into());
        }
        // The path the session saves to, with no links or `..` in it.
        let path = session.path().map_or(path, Path::to_owned);
        if self.scene_is_open(&path) {
            return Err(Text::OpenScenesAlready
                .plain()
                .replace("{file}", file_name(&path)));
        }
        if self.open_scenes.others.len() + 1 >= MAX_OPEN_SCENES {
            return Err(Text::OpenScenesLimit.plain().into());
        }
        if !self
            .startup_project
            .as_ref()
            .is_ok_and(|project| project.direct_sibling(&path))
        {
            return Err(Text::OpenScenesOtherProject.plain().into());
        }
        let mut scene = OpenScene::new(path, session);
        if let Ok(view) = self.workspace.scene_view(&scene.path) {
            scene.document.scene_view = view;
        }
        self.settle_scene(&mut scene);
        self.open_scenes.others.push(scene);
        self.open_scenes_changed();
        Ok(())
    }

    /// Show a scene read by the scene picker.
    pub(super) fn show_opened_beside(
        &mut self,
        opened: super::super::OpenedScene,
    ) -> Result<(), String> {
        match opened {
            super::super::OpenedScene::Components(path, session) => {
                self.open_beside(path, *session)
            }
            // The picker lists this project's scene files only.
            _ => Err(Text::OpenScenesOtherProject.plain().into()),
        }
    }

    /// Stop showing another scene. Nothing is written.
    pub(super) fn close_beside(&mut self, index: usize) {
        if index < self.open_scenes.others.len() {
            let gone = self.open_scenes.others.remove(index);
            Self::end_moves_with(
                &gone.document.session,
                &mut self.session,
                &mut self.open_scenes.others,
            );
            self.open_scenes_changed();
        }
    }

    fn open_scenes_changed(&mut self) {
        self.remember_open_scenes();
        self.refresh_view();
    }

    /// Keep the set for the next time the project opens. A failure is not
    /// worth a dialog: the scenes are open now.
    pub(super) fn remember_open_scenes(&self) {
        let files: Vec<String> = std::iter::once(&self.path)
            .chain(self.open_scenes.others.iter().map(|open| &open.path))
            .map(|path| file_name(path).to_owned())
            .collect();
        let _ = self
            .workspace
            .set_open_scenes(project_directory(&self.path), &files);
    }

    /// Open the scenes that were open together with this one. When it was
    /// not among them, a single scene was chosen and the set ends.
    pub(super) fn restore_open_scenes(&mut self) {
        let root = project_directory(&self.path).to_path_buf();
        let files = self.workspace.open_scenes(&root);
        if files.is_empty() {
            return;
        }
        if files.iter().any(|file| file == self.active_file()) {
            for file in files {
                let path = root.join(&file);
                if file == self.active_file() {
                    continue;
                }
                let opened = ComponentSession::open(&path)
                    .map_err(|error| error.to_string())
                    .and_then(|session| self.open_beside(path, session));
                if let Err(error) = opened {
                    self.console.push(
                        crate::console::Level::Warning,
                        Text::OpenScenes.plain(),
                        format!("{file}: {error}"),
                    );
                }
            }
        }
        self.remember_open_scenes();
    }

    /// Bring a scene no one has edited yet up to date with the project's
    /// prefabs and materials, as opening it does. It gets no Undo step, and
    /// the unsaved mark only for a prefab; a scene with Undo steps is brought
    /// up to date when it is the active one.
    /// Changed prefab fields that the prefab no longer has are added to
    /// `drops`.
    fn settle_linked_files(
        &self,
        document: &mut ParkedDocument,
        drops: &mut Vec<String>,
    ) -> Settled {
        let session = &mut document.session;
        let Some(pin) = session.pin_opened() else {
            return Settled::default();
        };
        let before = session.revision();
        let library = self.prefab_library();
        let assets: BTreeSet<String> = session
            .scene()
            .prefabs
            .values()
            .filter(|instance| library.contains(&instance.asset))
            .map(|instance| instance.asset.clone())
            .collect();
        for (id, resolved) in library.resolve_many(assets.iter().map(String::as_str)) {
            let Ok(resolved) = resolved else { continue };
            if session
                .scene()
                .prefabs
                .values()
                .any(|link| link.asset == id && link.source_hash != resolved.hash)
            {
                let _ = session.refresh_prefab(
                    session.revision(),
                    id,
                    &resolved.hash,
                    &resolved.source,
                );
                let prefab = self.prefab_display_name(id);
                let dropped = session.take_prefab_drops().into_iter();
                drops.extend(dropped.map(|field| format!("{prefab}: {field}")));
            }
        }
        let prefabs = session.revision() != before;
        for (id, resolved) in &self.material_resolved {
            if session.scene().materials.contains_key(id)
                && document.material_hashes.get(id) != Some(&resolved.hash)
                && session
                    .refresh_material(session.revision(), id, resolved.material.clone())
                    .is_ok()
            {
                document
                    .material_hashes
                    .insert(id.clone(), resolved.hash.clone());
            }
        }
        let changed = session.revision() != before;
        session.keep_opened(pin);
        Settled { changed, prefabs }
    }

    /// Say in the Console that `file` has newer prefab copies than it holds.
    pub(super) fn suggest_saving_copies(&mut self, file: &str) {
        self.console.push(
            crate::console::Level::Info,
            Text::Prefab.plain(),
            Text::PrefabRefreshSave.plain().replace("{file}", file),
        );
    }

    /// [`Self::settle_linked_files`], saying in the Console what it updated
    /// and dropped.
    fn settle_scene(&mut self, scene: &mut OpenScene) -> bool {
        let mut drops = Vec::new();
        let settled = self.settle_linked_files(&mut scene.document, &mut drops);
        let file = scene.file();
        if settled.prefabs && scene.is_dirty() {
            self.suggest_saving_copies(file);
        }
        let drops: Vec<_> = drops
            .iter()
            .map(|field| format!("{file}: {field}"))
            .collect();
        self.warn_prefabs(&drops);
        settled.changed
    }

    /// The project's prefabs or materials changed: show them in the others.
    pub(super) fn settle_open_scenes(&mut self) {
        self.open_scenes.linked_files_changed = false;
        let mut others = std::mem::take(&mut self.open_scenes.others);
        let mut changed = false;
        for scene in &mut others {
            changed |= self.settle_scene(scene);
        }
        self.open_scenes.others = others;
        if changed {
            self.refresh_view();
        }
    }

    /// Once a second, take in what else wrote the other scenes' files.
    pub(super) fn look_at_open_scenes(&mut self, ctx: &egui::Context) {
        if self.open_scenes.is_empty() {
            return;
        }
        if self.open_scenes.linked_files_changed && !self.authored_edit_pending() {
            self.settle_open_scenes();
        }
        ctx.request_repaint_after(LOOK_AGAIN);
        if self
            .open_scenes
            .looked
            .is_some_and(|looked| looked.elapsed() < LOOK_AGAIN)
            || self.authored_edit_pending()
        {
            return;
        }
        self.open_scenes.looked = Some(Instant::now());
        self.look_at_open_files();
    }

    /// Read the other open scenes among `files` again, with their unsaved
    /// changes gone: a person was asked. Returns what went wrong.
    pub(super) fn read_open_scenes_again(&mut self, files: &[String]) -> Vec<String> {
        let mut others = std::mem::take(&mut self.open_scenes.others);
        let (mut ended, mut problems, mut changed) = (Vec::new(), Vec::new(), false);
        for scene in &mut others {
            if !files.iter().any(|file| file == scene.file()) {
                continue;
            }
            changed = true;
            match scene.read_again(&mut ended) {
                Ok(()) => {
                    self.settle_scene(scene);
                }
                Err(error) => {
                    scene.stamp = None;
                    problems.push(format!("{}: {error}", scene.file()));
                }
            }
        }
        for gone in &ended {
            Self::end_moves_with(gone, &mut self.session, &mut others);
        }
        self.open_scenes.others = others;
        if changed {
            self.refresh_view();
        }
        problems
    }

    pub(super) fn look_at_open_files(&mut self) {
        let mut others = std::mem::take(&mut self.open_scenes.others);
        let mut changed = false;
        let mut ended = Vec::new();
        for scene in &mut others {
            if scene.look_at_file(&mut ended) {
                changed = true;
                self.settle_scene(scene);
            }
        }
        for gone in &ended {
            Self::end_moves_with(gone, &mut self.session, &mut others);
        }
        self.open_scenes.others = others;
        if changed {
            self.refresh_view();
        }
    }
}

#[cfg(test)]
#[path = "open_scenes_tests.rs"]
pub(super) mod tests;
