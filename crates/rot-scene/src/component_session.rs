#[path = "component_session_activity.rs"]
mod ai_activity;
#[cfg(test)]
#[path = "component_session_bulk_tests.rs"]
mod bulk_tests;
#[path = "component_session_folders.rs"]
mod folders;
pub use folders::FolderPlace;
#[path = "component_session_history.rs"]
mod history_runs;
pub use history_runs::TERRAIN_HISTORY_BYTES;
#[path = "component_prefab_apply.rs"]
mod prefab_apply;
pub use prefab_apply::PrefabApplyLevel;
#[path = "component_prefab_chain.rs"]
mod prefab_chain;
#[path = "component_prefab_children.rs"]
mod prefab_children;
#[path = "component_prefab_children_apply.rs"]
mod prefab_children_apply;
#[path = "component_prefab_swap.rs"]
mod prefab_swap;
#[cfg(test)]
#[path = "component_session_refresh_tests.rs"]
mod refresh_tests;
pub use prefab_swap::{PrefabChange, PrefabDrop, PrefabDropChange};
#[path = "component_scene_move.rs"]
mod scene_move;
pub use scene_move::{plan_scene_move, step_scene_move, Crossing, MoveStep, SceneMove};

use super::references::{visit, Named};
use super::{
    prefab::Materialization, Component, ComponentScene, ObjectHierarchy, ObjectNode,
    PrefabInstance, PrefabLibrary, PrefabProperty, PrefabSource, SceneFolder,
};
use crate::input;
use crate::{
    validate_screen_color_size, BackgroundColor, BehaviorSource, BindingTarget, DisplayProfile,
    Fog, OpaqueMaterial, PostProcess, PropertyValue, SceneError, SceneLock, Sky, SkyImage,
    Transform,
};
use ai_activity::affected_objects;
pub use ai_activity::CommittedAiEdit;
use prefab_children::MovedChild;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// In-memory editing state for a v23 scene. History is never serialized.
#[derive(Clone)]
pub struct ComponentSession {
    scene: Arc<ComponentScene>,
    prefab_root: Option<String>,
    /// How a Prefab Variant draft's refusals name its base.
    pub(super) variant_base: Option<String>,
    revision: u64,
    state: u64,
    save_generation: u64,
    saved_state: Option<u64>,
    /// Set while a prefab refresh is all that left the document unsaved;
    /// see [`Self::only_refreshed`].
    refreshed: Option<Refreshed>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    /// Redo set aside while a guarded command runs; see `hold_redo`.
    held_redo: Option<history_runs::HeldRedo>,
    saved: Option<SavedDocument>,
    /// Changed prefab fields the last prefab refresh dropped; see
    /// [`Self::take_prefab_drops`].
    prefab_drops: Vec<String>,
    /// Moves whose Undo steps a prefab refresh ended, each with the revision
    /// that made it; see [`Self::saved_moves`].
    ended_moves: Vec<(u64, u64)>,
}

#[derive(Clone)]
struct SavedDocument {
    path: PathBuf,
    digest: [u8; 32],
    bytes: u64,
}

/// A document that prefab files changed and the creator did not.
#[derive(Clone)]
struct Refreshed {
    state: u64,
    /// The scene before the first of these refreshes, with nothing to save.
    clean: Arc<ComponentScene>,
}

/// A just-opened document's revision; see [`ComponentSession::pin_opened`].
#[must_use]
pub struct OpenedPin(u64);

/// Cheap snapshot of a clean saved scene for a background reader.
#[derive(Clone)]
pub struct SavedComponentPin {
    saved: SavedDocument,
    scene: Arc<ComponentScene>,
}

impl SavedComponentPin {
    pub fn scene(&self) -> &ComponentScene {
        &self.scene
    }

    pub fn path(&self) -> &Path {
        &self.saved.path
    }

    pub fn digest(&self) -> [u8; 32] {
        self.saved.digest
    }

    /// Check a freshly opened read-only file against this saved scene.
    /// The caller is responsible for opening the intended directory entry.
    pub fn matches_open_file(&self, file: File) -> Result<bool, SceneError> {
        let meta = file.metadata()?;
        Ok(meta.is_file()
            && meta.len() == self.saved.bytes
            && digest(file.take(self.saved.bytes.saturating_add(1)))? == self.saved.digest)
    }

    pub fn sha256(&self) -> String {
        format!(
            "{:x}",
            sha2::digest::Output::<Sha256>::from(self.saved.digest)
        )
    }

    pub fn with_verified_saved<T>(&self, run: impl FnOnce() -> T) -> Result<T, SceneError> {
        self.saved.with_verified_saved(run)
    }

    /// Resolve current linked assets into a cook-only scene. This keeps the
    /// saved bytes and their identity as the build's source of truth.
    pub fn materialize_prefabs<'a>(
        &self,
        resolve: impl Fn(&str) -> Option<(&'a str, &'a PrefabSource)>,
    ) -> Result<ComponentScene, SceneError> {
        if self.scene.prefabs.is_empty() {
            return Ok((*self.scene).clone());
        }
        let mut draft = ComponentSession::detached(Arc::clone(&self.scene), None);
        let changes = {
            let current = draft.prefab_objects();
            let mut updates = Vec::new();
            for (root, instance) in &draft.scene.prefabs {
                let (hash, source) = resolve(&instance.asset).ok_or_else(|| {
                    SceneError::Invalid(format!(
                        "Prefab asset {:?} is unavailable.",
                        instance.asset
                    ))
                })?;
                if instance.source_hash != hash {
                    let mut instance = instance.clone();
                    hash.clone_into(&mut instance.source_hash);
                    updates.push((
                        root.as_str(),
                        source.materialize(root, instance, &current, None)?,
                    ));
                }
            }
            draft.prefab_changes(updates, LinkAs::Same)?
        };
        if !changes.is_empty() {
            draft.commit_with_file(changes, None, no_prefab_publisher)?;
        }
        let mut scene = draft.into_scene();
        scene.prefabs.clear();
        Ok(scene)
    }
}

impl SavedDocument {
    fn with_verified_saved<T>(&self, run: impl FnOnce() -> T) -> Result<T, SceneError> {
        self.with_file(|saved, file| {
            if digest(file.take(saved.bytes.saturating_add(1)))? != saved.digest {
                return Err(SceneError::Conflict);
            }
            Ok(run())
        })
    }

    fn with_file<T>(
        &self,
        read: impl FnOnce(&SavedDocument, File) -> Result<T, SceneError>,
    ) -> Result<T, SceneError> {
        let lock = SceneLock::acquire(&self.path)?;
        let file = File::open(&lock.path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() != self.bytes {
            return Err(SceneError::Conflict);
        }
        read(self, file)
    }
}

/// Stable identities assigned in one duplicate transaction.
pub struct DuplicatedObjects {
    pub root_ids: Vec<String>,
    pub object_ids: BTreeMap<String, String>,
    pub component_ids: BTreeMap<String, String>,
}

/// Subtrees copied out of a scene, waiting to be pasted. Ids are the originals.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectClip {
    objects: Vec<ObjectNode>,
    roots: Vec<String>,
}

impl ObjectClip {
    pub fn objects(&self) -> &[ObjectNode] {
        &self.objects
    }
}

/// Identity of the bytes written by a successful scene publication.
pub struct SavedComponentScene {
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Clone)]
struct HistoryEntry {
    label: Option<String>,
    origin: HistoryOrigin,
    creation_revision: u64,
    changes: Vec<SceneChange>,
    state: u64,
    /// Prefab files this step changes, in the order Undo or Redo writes
    /// them. One step from a single edit has at most one; a joined editor
    /// script run can have several.
    prefab_files: Vec<PrefabFileEdit>,
    project_file: Option<ProjectFileEdit>,
    /// Set when another open scene holds the other half of this step.
    moved: Option<scene_move::MoveHalf>,
    /// The bytes of its terrain file were let go to bound memory, so the
    /// step stays in the list and cannot be undone.
    forgotten: bool,
}

/// Who committed a transaction to the scene's shared history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryOrigin {
    Editor,
    Ai,
    /// A project editor script run from the Tools menu.
    Script,
}

/// Read-only metadata for one action, independent of the current cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryAction<'a> {
    pub label: Option<&'a str>,
    pub origin: HistoryOrigin,
    pub creation_revision: u64,
}

/// The editor's serialized Player settings before and after one edit.
#[derive(Clone, Debug)]
pub struct ProjectPlayerEdit {
    pub before: Arc<[u8]>,
    pub after: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct ProjectMaterialEdit {
    pub asset: String,
    pub path: String,
    pub before: Arc<[u8]>,
    pub after: Arc<[u8]>,
}

/// Exact bytes (or absence) of a project-root table of localization.
#[derive(Clone, Debug)]
pub struct ProjectStringsEdit {
    pub before: Option<Arc<[u8]>>,
    pub after: Option<Arc<[u8]>>,
}

#[derive(Clone, Debug)]
pub enum ProjectFileEdit {
    Player(ProjectPlayerEdit),
    Material(ProjectMaterialEdit),
    Strings(ProjectStringsEdit),
    /// `localized-assets.csv`, the pictures and sounds by language.
    LanguageAssets(ProjectStringsEdit),
    /// One sculpt or paint stroke: a `.terrain` file's whole bytes before
    /// and after. `path` is relative to the project root.
    Terrain {
        path: String,
        before: Arc<[u8]>,
        after: Arc<[u8]>,
    },
    /// One edit of an Animation Clip file's keys: its whole bytes before
    /// and after. The file is found by `asset`; `path` is where it was.
    AnimationClip {
        asset: String,
        path: String,
        before: Arc<[u8]>,
        after: Arc<[u8]>,
    },
    /// A Timeline file's whole bytes before and after; `None` when the file
    /// is absent, so Undo of Save as Timeline File removes it. The file is
    /// found by `asset`; `path` is where it was.
    TimelineFile {
        asset: String,
        path: String,
        before: Option<Arc<[u8]>>,
        after: Option<Arc<[u8]>>,
    },
    /// One edit of a Material Function file: its whole bytes before and
    /// after. The scene materials that place it change in the same step.
    MaterialFunction {
        asset: String,
        path: String,
        before: Arc<[u8]>,
        after: Arc<[u8]>,
    },
    /// One edit of a Physics Material file: its whole bytes before and
    /// after. Every Collider that names it changes in the same step.
    PhysicsMaterial {
        asset: String,
        path: String,
        before: Arc<[u8]>,
        after: Arc<[u8]>,
    },
    /// A 2D rig file's whole bytes before and after; `None` when the file is
    /// absent, so Undo of a rig's first Apply removes it. The bones of the
    /// sprites that use it change in the same step.
    SpriteRig {
        asset: String,
        path: String,
        before: Option<Arc<[u8]>>,
        after: Option<Arc<[u8]>>,
    },
    /// One edit of a Sprite Atlas file: its whole bytes before and after.
    SpriteAtlas {
        asset: String,
        path: String,
        before: Arc<[u8]>,
        after: Arc<[u8]>,
    },
}

impl ProjectFileEdit {
    fn inverse(mut self) -> Self {
        match &mut self {
            Self::Player(edit) => std::mem::swap(&mut edit.before, &mut edit.after),
            Self::Material(edit) => std::mem::swap(&mut edit.before, &mut edit.after),
            Self::Strings(edit) | Self::LanguageAssets(edit) => {
                std::mem::swap(&mut edit.before, &mut edit.after)
            }
            Self::Terrain { before, after, .. }
            | Self::AnimationClip { before, after, .. }
            | Self::MaterialFunction { before, after, .. }
            | Self::PhysicsMaterial { before, after, .. }
            | Self::SpriteAtlas { before, after, .. } => std::mem::swap(before, after),
            Self::TimelineFile { before, after, .. } | Self::SpriteRig { before, after, .. } => {
                std::mem::swap(before, after)
            }
        }
        self
    }
}

/// Write `files` in order and return the path each was written at. When one
/// fails, put back those already written, newest first, so the scene, its
/// history and the files stay in step.
fn publish_files(
    files: &[PrefabFileEdit],
    mut publish: impl FnMut(&PrefabFileEdit) -> Result<String, SceneError>,
) -> Result<Vec<String>, SceneError> {
    let mut paths: Vec<String> = Vec::with_capacity(files.len());
    for edit in files {
        match publish(edit) {
            Ok(path) => paths.push(path),
            Err(error) => {
                let mut stuck = Vec::new();
                for (done, path) in files.iter().zip(&paths).rev() {
                    let mut back = done.clone().inverse();
                    back.path_hint.clone_from(path);
                    if publish(&back).is_err() {
                        stuck.push(path.as_str());
                    }
                }
                if stuck.is_empty() {
                    return Err(error);
                }
                return Err(SceneError::Invalid(format!(
                    "{error} These files could not be put back: {}.",
                    stuck.join(", ")
                )));
            }
        }
    }
    Ok(paths)
}

/// What `prefab_changes` links an instance's objects as.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkAs {
    /// A placed copy, or a refresh of one.
    Same,
    /// The selection a prefab was just made from.
    Original,
    /// A copy that takes another prefab. It may find a material it had
    /// before, kept because an object outside it uses it.
    Another,
}

/// One guarded side effect grouped with its scene transaction. The editor
/// resolves the project asset ID before comparing and publishing bytes.
#[derive(Clone, Debug)]
pub struct PrefabFileEdit {
    pub asset: String,
    pub path_hint: String,
    pub before: Option<Arc<[u8]>>,
    pub after: Option<Arc<[u8]>>,
}

fn prefab_hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn no_prefab_publisher<R>(_: &PrefabFileEdit) -> Result<R, SceneError> {
    Err(SceneError::Invalid(
        "Use prefab-aware history to edit the source file.".into(),
    ))
}

impl PrefabFileEdit {
    fn inverse(mut self) -> Self {
        std::mem::swap(&mut self.before, &mut self.after);
        self
    }
}

#[derive(Clone)]
enum SceneChange {
    Insert {
        index: usize,
        object: ObjectNode,
    },
    Remove {
        index: usize,
    },
    Replace {
        index: usize,
        object: ObjectNode,
    },
    InsertCopies(Vec<(usize, ObjectNode)>),
    RemoveCopies(Vec<usize>),
    /// Remove the objects at these ascending indices, moving each survivor once.
    RemoveObjects(Vec<usize>),
    /// Put objects back at ascending final indices, moving each survivor once.
    InsertObjects(Vec<(usize, ObjectNode)>),
    Display(
        DisplayProfile,
        Option<BackgroundColor>,
        Option<Sky>,
        Option<Fog>,
        Option<PostProcess>,
        Option<Arc<str>>,
        Option<SkyImage>,
    ),
    Hud(crate::hud::Hud),
    GameplayCamera(Option<String>),
    Material {
        id: String,
        value: Option<Box<OpaqueMaterial>>,
    },
    Source {
        id: String,
        value: Option<BehaviorSource>,
    },
    Prefab {
        root: String,
        value: Option<PrefabInstance>,
    },
    ShadowDistance(Option<f32>),
    Wind(Option<crate::wind::Wind>),
    BakedLighting(Option<crate::baked_lighting::BakedLighting>),
    LightmapTexelsPerMetre(Option<u32>),
    FolderList(Vec<SceneFolder>),
    /// Put each object in a folder, or in none.
    InFolder(Vec<(String, Option<String>)>),
}

impl SceneChange {
    fn apply(self, scene: &mut ComponentScene) -> Self {
        let objects = &mut scene.objects;
        match self {
            Self::Insert { index, object } => {
                objects.insert(index, object);
                Self::Remove { index }
            }
            Self::Remove { index } => Self::Insert {
                index,
                object: objects.remove(index),
            },
            Self::Replace { index, object } => Self::Replace {
                index,
                object: std::mem::replace(&mut objects[index], object),
            },
            Self::InsertCopies(copies) => {
                let mut original = std::mem::take(objects).into_iter();
                let mut removed = Vec::with_capacity(copies.len());
                objects.reserve(original.len() + copies.len());
                let mut consumed = 0;
                for (index, object) in copies {
                    objects.extend(original.by_ref().take(index + 1 - consumed));
                    consumed = index + 1;
                    removed.push(objects.len());
                    objects.push(object);
                }
                objects.extend(original);
                Self::RemoveCopies(removed)
            }
            Self::RemoveCopies(indices) => {
                let mut original = std::mem::take(objects).into_iter();
                let mut copies = Vec::with_capacity(indices.len());
                objects.reserve(original.len() - indices.len());
                let mut consumed = 0;
                for index in indices {
                    objects.extend(original.by_ref().take(index - consumed));
                    consumed = index + 1;
                    copies.push((objects.len() - 1, original.next().expect("copied object")));
                }
                objects.extend(original);
                Self::InsertCopies(copies)
            }
            // Objects before the first affected index stay where they are.
            Self::RemoveObjects(indices) => {
                let first = indices.first().copied().unwrap_or(objects.len());
                let tail = objects.split_off(first);
                let mut removed = Vec::with_capacity(indices.len());
                let mut next = indices.into_iter().peekable();
                for (index, object) in (first..).zip(tail) {
                    if next.next_if_eq(&index).is_some() {
                        removed.push((index, object));
                    } else {
                        objects.push(object);
                    }
                }
                debug_assert!(next.next().is_none(), "removed index out of range");
                Self::InsertObjects(removed)
            }
            Self::InsertObjects(inserted) => {
                let first = inserted.first().map_or(objects.len(), |(index, _)| *index);
                let mut tail = objects.split_off(first).into_iter();
                let mut indices = Vec::with_capacity(inserted.len());
                objects.reserve(tail.len() + inserted.len());
                for (index, object) in inserted {
                    let before = index - objects.len();
                    objects.extend(tail.by_ref().take(before));
                    debug_assert_eq!(objects.len(), index, "insert index out of range");
                    indices.push(index);
                    objects.push(object);
                }
                objects.extend(tail);
                Self::RemoveObjects(indices)
            }
            Self::Hud(value) => Self::Hud(std::mem::replace(&mut scene.hud, value)),
            Self::Display(value, background, sky, fog, post_process, screen_color, image) => {
                Self::Display(
                    std::mem::replace(&mut scene.display, value),
                    std::mem::replace(&mut scene.background, background),
                    std::mem::replace(&mut scene.sky, sky),
                    std::mem::replace(&mut scene.fog, fog),
                    std::mem::replace(&mut scene.post_process, post_process),
                    std::mem::replace(&mut scene.screen_color, screen_color),
                    std::mem::replace(&mut scene.sky_image, image),
                )
            }
            Self::GameplayCamera(value) => {
                Self::GameplayCamera(std::mem::replace(&mut scene.gameplay_camera, value))
            }
            Self::ShadowDistance(value) => {
                Self::ShadowDistance(std::mem::replace(&mut scene.shadow_distance, value))
            }
            Self::Wind(value) => Self::Wind(std::mem::replace(&mut scene.wind, value)),
            Self::BakedLighting(value) => {
                Self::BakedLighting(std::mem::replace(&mut scene.baked_lighting, value))
            }
            Self::LightmapTexelsPerMetre(value) => Self::LightmapTexelsPerMetre(std::mem::replace(
                &mut scene.lightmap_texels_per_metre,
                value,
            )),
            Self::FolderList(list) => {
                Self::FolderList(std::mem::replace(&mut scene.folders.list, list))
            }
            Self::InFolder(objects) => {
                let held = &mut scene.folders.objects;
                let mut before: Vec<_> = objects
                    .into_iter()
                    .map(|(object, folder)| {
                        let before = match folder {
                            Some(folder) => held.insert(object.clone(), folder),
                            None => held.remove(&object),
                        };
                        (object, before)
                    })
                    .collect();
                before.reverse();
                Self::InFolder(before)
            }
            Self::Material { id, value } => {
                let previous = match value {
                    Some(material) => scene.materials.insert(id.clone(), *material),
                    None => scene.materials.remove(&id),
                };
                Self::Material {
                    id,
                    value: previous.map(Box::new),
                }
            }
            Self::Source { id, value } => {
                let previous = match value {
                    Some(source) => scene.sources.insert(id.clone(), source),
                    None => scene.sources.remove(&id),
                };
                Self::Source {
                    id,
                    value: previous,
                }
            }
            Self::Prefab { root, value } => {
                let previous = match value {
                    Some(instance) => scene.prefabs.insert(root.clone(), instance),
                    None => scene.prefabs.remove(&root),
                };
                Self::Prefab {
                    root,
                    value: previous,
                }
            }
        }
    }
}

fn apply_changes(
    changes: impl IntoIterator<Item = SceneChange>,
    scene: &mut ComponentScene,
) -> Vec<SceneChange> {
    let mut inverse: Vec<_> = changes
        .into_iter()
        .map(|change| change.apply(scene))
        .collect();
    inverse.reverse();
    inverse
}

impl ComponentSession {
    pub fn new(scene: ComponentScene) -> Result<Self, SceneError> {
        scene.validate()?;
        Ok(Self {
            scene: Arc::new(scene),
            prefab_root: None,
            variant_base: None,
            revision: 0,
            state: 0,
            save_generation: 0,
            saved_state: None,
            refreshed: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held_redo: None,
            saved: None,
            prefab_drops: Vec::new(),
            ended_moves: Vec::new(),
        })
    }

    /// Edit an accepted prefab with a local history and no scene file association.
    pub fn prefab_draft(source: PrefabSource) -> Self {
        let (scene, root) = source.into_document();
        Self {
            scene,
            prefab_root: Some(root),
            variant_base: None,
            revision: 0,
            state: 0,
            save_generation: 0,
            saved_state: Some(0),
            refreshed: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held_redo: None,
            saved: None,
            prefab_drops: Vec::new(),
            ended_moves: Vec::new(),
        }
    }

    pub fn prefab_root(&self) -> Option<&str> {
        self.prefab_root.as_deref()
    }

    fn validate_prefab_draft(&self, root: &str) -> Result<(), SceneError> {
        if PrefabSource::validate_document(&self.scene)? != root {
            return Err(SceneError::Invalid(
                "The prefab root must stay in place.".into(),
            ));
        }
        Ok(())
    }

    /// A private editable copy of the current authored scene with no file or history.
    pub fn detached_copy(&self) -> Self {
        let mut copy = Self::detached(Arc::clone(&self.scene), self.prefab_root.clone());
        copy.variant_base.clone_from(&self.variant_base);
        copy
    }

    fn detached(scene: Arc<ComponentScene>, prefab_root: Option<String>) -> Self {
        Self {
            scene,
            prefab_root,
            variant_base: None,
            revision: 0,
            state: 0,
            save_generation: 0,
            saved_state: None,
            refreshed: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held_redo: None,
            saved: None,
            prefab_drops: Vec::new(),
            ended_moves: Vec::new(),
        }
    }

    pub fn into_scene(self) -> ComponentScene {
        Arc::unwrap_or_clone(self.scene)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let lock = SceneLock::acquire(path.as_ref())?;
        Self::from_open_file(&lock.path, File::open(&lock.path)?)
    }

    /// Decode a regular file opened by a caller that has pinned its pathname
    /// and identity. Later saves still verify the original content digest.
    pub fn from_open_file(path: &Path, file: File) -> Result<Self, SceneError> {
        if !path.is_absolute() || !file.metadata()?.is_file() {
            return Err(SceneError::Invalid(
                "Expected an absolute saved scene and a regular file.".into(),
            ));
        }
        let mut input = SceneInput {
            file,
            digest: Sha256::new(),
        };
        let scene = ComponentScene::read_json(&mut input)?;
        if !scene.actions.is_empty() {
            let file = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            return Err(SceneError::Invalid(input::scene_actions_refusal(&file)));
        }
        let bytes = input.file.stream_position()?;
        Ok(Self::from_saved(
            scene,
            SavedDocument {
                path: path.to_path_buf(),
                digest: input.digest.finalize().into(),
                bytes,
            },
        ))
    }

    /// Upgrade a legacy document in place once its consumers support v23.
    /// A failed conversion, interrupted write or detected file change leaves
    /// the source intact. Callers opening a scene for inspection use a reader.
    pub fn upgrade_legacy(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let lock = SceneLock::acquire(path.as_ref())?;
        let mut bytes = Vec::new();
        File::open(&lock.path)?
            .take(crate::MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        let legacy = crate::Session::from_snapshot_bytes(&bytes)?;
        let scene = ComponentScene::from_legacy(&legacy)?;
        let expected = Sha256::digest(&bytes).into();
        let (digest, bytes) = Self::publish(&scene, &lock.path, Some(expected))?;
        Ok(Self::from_saved(
            scene,
            SavedDocument {
                path: lock.path.clone(),
                digest,
                bytes,
            },
        ))
    }

    fn from_saved(scene: ComponentScene, saved: SavedDocument) -> Self {
        Self {
            scene: Arc::new(scene),
            prefab_root: None,
            variant_base: None,
            revision: 0,
            state: 0,
            save_generation: 0,
            saved_state: Some(0),
            refreshed: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held_redo: None,
            saved: Some(saved),
            prefab_drops: Vec::new(),
            ended_moves: Vec::new(),
        }
    }

    pub fn scene(&self) -> &ComponentScene {
        &self.scene
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Count on from past `revision`, so that no revision this document or
    /// the one edited before it had names its state now. The scene, its
    /// Undo steps and whether it is saved stay.
    pub fn continue_past(&mut self, revision: u64) {
        self.revision = self.revision.max(revision).saturating_add(1);
    }

    fn retained_huds(&self) -> impl Iterator<Item = &crate::hud::Hud> {
        self.history_entries()
            .flat_map(|entry| &entry.changes)
            .filter_map(|change| match change {
                SceneChange::Hud(hud) => Some(hud),
                _ => None,
            })
    }

    pub fn allocate_hud_id(
        &self,
        panel: bool,
        draft: &crate::hud::Hud,
    ) -> Result<String, SceneError> {
        let mut used = std::collections::HashSet::new();
        for hud in [&self.scene.hud, draft]
            .into_iter()
            .chain(self.retained_huds())
        {
            if panel {
                used.extend(hud.panels.iter().map(|panel| panel.id.as_str()));
            } else {
                used.extend(hud.elements().map(|label| label.id.as_str()));
            }
        }
        crate::allocate_ids(if panel { "panel" } else { "label" }, 1, 1, used)
            .map(|mut ids| ids.remove(0))
    }

    pub fn set_hud(&mut self, expected: u64, hud: crate::hud::Hud) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if self.scene.hud == hud {
            return Ok(self.revision);
        }
        for panel in &hud.panels {
            if !self.scene.hud.panels.iter().any(|old| old.id == panel.id)
                && self
                    .retained_huds()
                    .any(|old| old.panels.iter().any(|old| old.id == panel.id))
            {
                return Err(SceneError::Invalid(
                    "HUD panel ID is reserved by Undo history. Choose a fresh ID.".into(),
                ));
            }
        }
        for label in hud.elements() {
            let previous = self.scene.hud.panel_for_label(&label.id).and_then(|panel| {
                panel
                    .elements
                    .iter()
                    .find(|previous| previous.id == label.id)
            });
            if previous.is_none()
                && self
                    .retained_huds()
                    .any(|old| old.panel_for_label(&label.id).is_some())
            {
                return Err(SceneError::Invalid(
                    "HUD label ID is reserved by Undo history. Choose a fresh ID.".into(),
                ));
            }
        }
        self.commit(vec![SceneChange::Hud(hud)])
    }

    /// Cheap committed-scene pin for a background checkpoint.
    pub fn recovery_snapshot(&self) -> Option<(PathBuf, [u8; 32], Arc<ComponentScene>)> {
        let saved = self.saved.as_ref()?;
        Some((saved.path.clone(), saved.digest, Arc::clone(&self.scene)))
    }

    /// Cheap pin of the current document, including one with no file such as
    /// a prefab draft.
    pub fn shared_scene(&self) -> Arc<ComponentScene> {
        Arc::clone(&self.scene)
    }

    /// Advances only after successfully publishing the current state.
    pub fn save_generation(&self) -> u64 {
        self.save_generation
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_state != Some(self.state)
    }

    /// Whether all that Save would write anew came from prefab files: the
    /// document has linked copies newer than its file's and no edit of the
    /// creator's. What the file says can be read again and refreshed again,
    /// so nothing is lost without this document.
    pub fn only_refreshed(&self) -> bool {
        self.is_dirty()
            && self
                .refreshed
                .as_ref()
                .is_some_and(|refreshed| refreshed.state == self.state)
    }

    /// Pin a document as it was opened: with no edits, and no Undo or Redo.
    /// Pass the pin to [`Self::keep_opened`] after resolving linked assets.
    pub fn pin_opened(&self) -> Option<OpenedPin> {
        ((!self.is_dirty() || self.only_refreshed())
            && self.undo.is_empty()
            && self.redo.is_empty()
            && self.held_redo.is_none())
        .then_some(OpenedPin(self.revision))
    }

    /// Keep the refreshes of linked prefabs, and of materials after them,
    /// made since `pin` as the opened document: they add no Undo step. A
    /// refreshed prefab leaves it [`Self::only_refreshed`] until Save writes
    /// the new copies or the prefab is put back. Materials alone leave a
    /// clean document clean: a build or a fresh launch resolves the same files.
    pub fn keep_opened(&mut self, pin: OpenedPin) {
        if self.revision == pin.0 {
            return;
        }
        self.undo.clear();
        self.redo.clear();
        self.held_redo = None;
        // A clean document has this only from a refresh since `pin`: Save
        // ends it, and so does a prefab put back.
        match self.refreshed.take() {
            Some(refreshed) => self.note_refreshed(refreshed.clean),
            None => self.saved_state = Some(self.state),
        }
    }

    /// The document now differs from `clean` by refreshes alone, or not at
    /// all when they led back to it.
    fn note_refreshed(&mut self, clean: Arc<ComponentScene>) {
        if self.scene == clean {
            self.refreshed = None;
            self.saved_state = Some(self.state);
        } else {
            self.refreshed = Some(Refreshed {
                state: self.state,
                clean,
            });
        }
    }

    pub fn saved_pin(&self) -> Option<SavedComponentPin> {
        self.file_pin().filter(|_| !self.is_dirty())
    }

    /// The file of a document without edits, for what is kept beside that
    /// file. Unlike [`Self::saved_pin`] its scene may have newer prefab
    /// copies than the file it names; see [`Self::only_refreshed`].
    pub fn file_pin(&self) -> Option<SavedComponentPin> {
        let saved = self
            .saved
            .as_ref()
            .filter(|_| !self.is_dirty() || self.only_refreshed())?;
        Some(SavedComponentPin {
            saved: saved.clone(),
            scene: Arc::clone(&self.scene),
        })
    }

    /// Capture the exact bytes of the saved v23 document. The recorded length
    /// bounds the read even if the scene has since been replaced or grown.
    pub fn saved_bytes(&self) -> Result<Vec<u8>, SceneError> {
        self.with_saved_file(|saved, mut file| {
            let mut bytes = Vec::new();
            let len = usize::try_from(saved.bytes)
                .map_err(|_| SceneError::Invalid("The saved scene cannot fit in memory.".into()))?;
            bytes
                .try_reserve_exact(len)
                .map_err(|_| SceneError::Invalid("The saved scene cannot fit in memory.".into()))?;
            (&mut file)
                .take(saved.bytes.saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 != saved.bytes
                || <[u8; 32]>::from(Sha256::digest(&bytes)) != saved.digest
            {
                return Err(SceneError::Conflict);
            }
            Ok(bytes)
        })
    }

    /// Compare the file behind an in-memory draft with the bytes it was based on.
    /// The draft remains unsaved. A new, untitled scene has no file to verify.
    pub fn verify_saved_base(&self) -> Result<(), SceneError> {
        if let Some(saved) = &self.saved {
            saved.with_verified_saved(|| ())?;
        }
        Ok(())
    }

    /// Keep the saved document's cooperative lock through an adjacent publish
    /// after comparing the exact bytes without allocating a second copy.
    pub fn with_verified_saved<T>(&self, publish: impl FnOnce() -> T) -> Result<T, SceneError> {
        self.clean_saved()?.with_verified_saved(publish)
    }

    fn clean_saved(&self) -> Result<&SavedDocument, SceneError> {
        self.saved
            .as_ref()
            .filter(|_| !self.is_dirty())
            .ok_or_else(|| SceneError::Invalid("Save the scene before building.".into()))
    }

    fn with_saved_file<T>(
        &self,
        read: impl FnOnce(&SavedDocument, File) -> Result<T, SceneError>,
    ) -> Result<T, SceneError> {
        self.clean_saved()?.with_file(read)
    }

    /// Insert a new object or replace the authored data for an existing ID.
    /// Relationships are local. Supply an updated local transform if preserving
    /// a world pose during reparenting.
    pub fn put_object(&mut self, expected: u64, object: ObjectNode) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self
            .scene
            .objects
            .iter()
            .position(|node| node.id == object.id);
        let change = match index {
            Some(index) if self.scene.objects[index] == object => return Ok(self.revision),
            Some(index) => SceneChange::Replace { index, object },
            None => SceneChange::Insert {
                index: self.scene.objects.len(),
                object,
            },
        };
        self.commit([change])
    }

    /// Apply related object edits together, with one revision and Undo entry.
    /// The input supplies local transforms and may refer to other objects in
    /// this edit. Each object ID may appear at most once.
    /// Replace one object and write a project file in one Undo step, as
    /// Save as Timeline File does. Refused while a prefab is open.
    pub fn put_object_with_project_file(
        &mut self,
        expected: u64,
        object: ObjectNode,
        label: &str,
        edit: ProjectFileEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self
            .scene
            .objects
            .iter()
            .position(|node| node.id == object.id)
            .ok_or_else(|| SceneError::Invalid(format!("object {} was not found", object.id)))?;
        let next = self.commit_with_project(
            [SceneChange::Replace { index, object }],
            None,
            no_prefab_publisher,
            Some(edit),
            publish,
        )?;
        self.label_edit(expected, label);
        Ok(next)
    }

    /// Write a project file that deletes collision layer `layer`, and clear
    /// that layer from every Camera's Culling Layers and every Light's left
    /// out layers in this scene, in one Undo step. Without such a camera or
    /// light it is a project-only step.
    pub fn remove_layer_with_project_file(
        &mut self,
        expected: u64,
        layer: u8,
        label: &str,
        edit: ProjectFileEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let changes: Vec<_> = self
            .scene
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| {
                let mut object = object.clone();
                let mut cleared = false;
                for component in &mut object.components {
                    let (mask, kept) = match &mut component.kind {
                        Component::Camera { hidden_layers, .. } => {
                            let kept = crate::camera_culling::without_layer(*hidden_layers, layer);
                            (hidden_layers, kept)
                        }
                        Component::Light { affects_layers, .. } => {
                            let kept = crate::camera_culling::with_layer(*affects_layers, layer);
                            (affects_layers, kept)
                        }
                        _ => continue,
                    };
                    if let Some(kept) = kept {
                        *mask = kept;
                        cleared = true;
                    }
                }
                cleared.then_some(SceneChange::Replace { index, object })
            })
            .collect();
        let next =
            self.commit_with_project(changes, None, no_prefab_publisher, Some(edit), publish)?;
        self.label_edit(expected, label);
        Ok(next)
    }

    /// Replace and add objects and write a project file in one Undo step, as
    /// applying a 2D rig does. Refused while a prefab is open.
    pub fn put_objects_with_project_file(
        &mut self,
        expected: u64,
        objects: Vec<ObjectNode>,
        label: &str,
        edit: ProjectFileEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let mut end = self.scene.objects.len();
        let mut changes = Vec::with_capacity(objects.len());
        for object in objects {
            let held = (self.scene.objects.iter()).position(|held| held.id == object.id);
            match held {
                Some(index) if self.scene.objects[index] == object => {}
                Some(index) => changes.push(SceneChange::Replace { index, object }),
                None => {
                    changes.push(SceneChange::Insert { index: end, object });
                    end += 1;
                }
            }
        }
        let next =
            self.commit_with_project(changes, None, no_prefab_publisher, Some(edit), publish)?;
        self.label_edit(expected, label);
        Ok(next)
    }

    pub fn put_objects(
        &mut self,
        expected: u64,
        objects: Vec<ObjectNode>,
    ) -> Result<u64, SceneError> {
        self.put_objects_with_materials(expected, objects, BTreeMap::new())
    }

    /// Save a new prefab file and change an object, which may refer to it,
    /// in one step. The publisher runs after scene validation.
    pub fn put_object_with_prefab(
        &mut self,
        expected: u64,
        object: ObjectNode,
        asset: String,
        path_hint: String,
        source: &PrefabSource,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self
            .scene
            .objects
            .iter()
            .position(|existing| existing.id == object.id)
            .ok_or(SceneError::Conflict)?;
        let file = PrefabFileEdit {
            asset,
            path_hint,
            before: None,
            after: Some(source.bytes()?.into()),
        };
        self.commit_edit(
            [SceneChange::Replace { index, object }],
            Some(file),
            publish,
        )
    }

    /// Commit a hierarchy and its new material copies together.
    pub fn put_objects_with_materials(
        &mut self,
        expected: u64,
        objects: Vec<ObjectNode>,
        materials: BTreeMap<String, OpaqueMaterial>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let existing: HashMap<_, _> = self
            .scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        let mut seen = HashSet::with_capacity(objects.len());
        for object in &objects {
            if !seen.insert(object.id.as_str()) {
                return Err(SceneError::Invalid(format!(
                    "object {} occurs more than once in the edit",
                    object.id
                )));
            }
        }
        let mut end = self.scene.objects.len();
        let mut changes = Vec::new();
        for (id, material) in materials {
            if self.scene.materials.contains_key(&id) {
                return Err(SceneError::Invalid(format!("material {id} already exists")));
            }
            changes.push(SceneChange::Material {
                id,
                value: Some(Box::new(material)),
            });
        }
        for object in objects {
            match existing.get(object.id.as_str()).copied() {
                Some(index) if self.scene.objects[index] == object => {}
                Some(index) => changes.push(SceneChange::Replace { index, object }),
                None => {
                    changes.push(SceneChange::Insert { index: end, object });
                    end += 1;
                }
            }
        }
        if changes.is_empty() {
            return Ok(self.revision);
        }
        self.commit(changes)
    }

    /// Designate an existing Camera, or clear only the designation.
    pub fn set_gameplay_camera(
        &mut self,
        expected: u64,
        camera: Option<String>,
    ) -> Result<u64, SceneError> {
        self.edit_gameplay_camera(expected, camera, None)
    }

    /// Insert or update a camera owner and designate its camera in one edit.
    pub fn put_gameplay_camera(
        &mut self,
        expected: u64,
        camera: String,
        owner: ObjectNode,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if !owner.components.iter().any(|component| {
            component.id == camera && matches!(component.kind, Component::Camera { .. })
        }) {
            return Err(SceneError::Invalid(
                "Camera owner does not contain the chosen Camera.".into(),
            ));
        }
        self.edit_gameplay_camera(expected, Some(camera), Some(owner))
    }

    fn edit_gameplay_camera(
        &mut self,
        expected: u64,
        camera: Option<String>,
        owner: Option<ObjectNode>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let mut changes = Vec::new();
        if let Some(object) = owner {
            match self
                .scene
                .objects
                .iter()
                .position(|node| node.id == object.id)
            {
                Some(index) if self.scene.objects[index] == object => {}
                Some(index) => changes.push(SceneChange::Replace { index, object }),
                None => changes.push(SceneChange::Insert {
                    index: self.scene.objects.len(),
                    object,
                }),
            }
        }
        if self.scene.gameplay_camera != camera {
            changes.push(SceneChange::GameplayCamera(camera));
        }
        if changes.is_empty() {
            Ok(self.revision)
        } else {
            self.commit(changes)
        }
    }

    /// Change scene-wide display settings as one reversible authoring edit.
    #[allow(clippy::too_many_arguments)]
    pub fn set_display(
        &mut self,
        expected: u64,
        display: DisplayProfile,
        background: Option<BackgroundColor>,
        sky: Option<Sky>,
        fog: Option<Fog>,
        post_process: Option<PostProcess>,
        screen_color: Option<Arc<str>>,
        sky_image: Option<SkyImage>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if let Some(image) = &sky_image {
            image.validate()?;
        }
        if let Some(source) = &screen_color {
            validate_screen_color_size(source)?;
        }
        display.validate()?;
        if let Some(sky) = &sky {
            sky.validate()?;
        }
        if let Some(fog) = &fog {
            fog.validate()?;
        }
        if let Some(post) = &post_process {
            post.validate()?;
        }
        if display == self.scene.display
            && background == self.scene.background
            && sky == self.scene.sky
            && fog == self.scene.fog
            && post_process == self.scene.post_process
            && screen_color == self.scene.screen_color
            && sky_image == self.scene.sky_image
        {
            return Ok(self.revision);
        }
        self.commit([SceneChange::Display(
            display,
            background,
            sky,
            fog,
            post_process,
            screen_color,
            sky_image,
        )])
    }

    /// Set how far Sun shadows reach, in metres, or None for the automatic
    /// reach, as one reversible authoring edit.
    pub fn set_shadow_distance(
        &mut self,
        expected: u64,
        shadow_distance: Option<f32>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        crate::shadows::validate_shadow_distance(shadow_distance)?;
        if shadow_distance == self.scene.shadow_distance {
            return Ok(self.revision);
        }
        self.commit([SceneChange::ShadowDistance(shadow_distance)])
    }

    /// Set the scene's Wind, or None for calm, as one reversible authoring
    /// edit.
    pub fn set_wind(
        &mut self,
        expected: u64,
        wind: Option<crate::wind::Wind>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if let Some(wind) = &wind {
            wind.validate()?;
        }
        if wind == self.scene.wind {
            return Ok(self.revision);
        }
        self.commit([SceneChange::Wind(wind)])
    }

    /// Set the scene's baked lighting, or None to draw without it, as one
    /// reversible authoring edit. The texture it names is not touched.
    pub fn set_baked_lighting(
        &mut self,
        expected: u64,
        baked: Option<crate::baked_lighting::BakedLighting>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if let Some(baked) = &baked {
            baked.validate()?;
        }
        if baked == self.scene.baked_lighting {
            return Ok(self.revision);
        }
        self.commit([SceneChange::BakedLighting(baked)])
    }

    /// Set the lighting bake's Texels per Metre, or None for the default,
    /// as one reversible authoring edit.
    pub fn set_lightmap_texels_per_metre(
        &mut self,
        expected: u64,
        value: Option<u32>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        crate::baked_lighting::validate_texels_per_metre(value)?;
        if value == self.scene.lightmap_texels_per_metre {
            return Ok(self.revision);
        }
        self.commit([SceneChange::LightmapTexelsPerMetre(value)])
    }

    /// Sync one already-referenced material in the scene with an updated asset
    /// without discarding scene Undo history.
    pub fn refresh_material(
        &mut self,
        expected: u64,
        id: &str,
        value: OpaqueMaterial,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        value.validate()?;
        if !self.scene.materials.contains_key(id) || self.scene.materials.get(id) == Some(&value) {
            return Ok(self.revision);
        }
        self.commit([SceneChange::Material {
            id: id.to_owned(),
            value: Some(Box::new(value)),
        }])
    }

    /// Write a project file and replace scene materials in one Undo step,
    /// as a Material Function edit does with the materials that place it.
    /// Undo writes the file's earlier bytes and restores the materials.
    pub fn set_materials_with_project_file(
        &mut self,
        expected: u64,
        materials: BTreeMap<String, OpaqueMaterial>,
        edit: ProjectFileEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        for value in materials.values() {
            value.validate()?;
        }
        let changes = materials
            .into_iter()
            .filter(|(id, value)| {
                self.scene
                    .materials
                    .get(id)
                    .is_some_and(|current| current != value)
            })
            .map(|(id, value)| SceneChange::Material {
                id,
                value: Some(Box::new(value)),
            })
            .collect::<Vec<_>>();
        self.commit_with_project(changes, None, no_prefab_publisher, Some(edit), publish)
    }

    /// Create or replace a scene-owned material, optionally assigning a new
    /// material to one exact Mesh Renderer as part of the same transaction.
    pub fn set_material(
        &mut self,
        expected: u64,
        id: &str,
        value: OpaqueMaterial,
        assign: Option<(&str, &str)>,
    ) -> Result<u64, SceneError> {
        self.set_material_binding(expected, id, value, assign, false)
    }

    /// Replace a project material file and its scene reference in one Undo step.
    /// `dependents` are the resolved copies of the material instances that
    /// inherit from it; the scene's copies of them change in the same step.
    pub fn set_project_material(
        &mut self,
        expected: u64,
        material: OpaqueMaterial,
        dependents: BTreeMap<String, OpaqueMaterial>,
        edit: ProjectMaterialEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        material.validate()?;
        for value in dependents.values() {
            value.validate()?;
        }
        let changes = std::iter::once((edit.asset.clone(), material))
            .chain(dependents)
            .filter(|(id, value)| {
                self.scene
                    .materials
                    .get(id)
                    .is_some_and(|current| current != value)
            })
            .map(|(id, value)| SceneChange::Material {
                id,
                value: Some(Box::new(value)),
            })
            .collect::<Vec<_>>();
        self.commit_with_project(
            changes,
            None,
            no_prefab_publisher,
            Some(ProjectFileEdit::Material(edit)),
            publish,
        )
    }

    /// Create and assign a unique definition, recording exact prefab renderer
    /// ownership when the destination is a linked part.
    pub fn set_unique_material(
        &mut self,
        expected: u64,
        id: &str,
        value: OpaqueMaterial,
        owner: &str,
        component: &str,
    ) -> Result<u64, SceneError> {
        self.set_material_binding(expected, id, value, Some((owner, component)), true)
    }

    fn set_material_binding(
        &mut self,
        expected: u64,
        id: &str,
        value: OpaqueMaterial,
        assign: Option<(&str, &str)>,
        unique: bool,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let previous = self.scene.materials.get(id);
        if assign.is_none() && previous == Some(&value) {
            return Ok(self.revision);
        }
        let mut changes = vec![SceneChange::Material {
            id: id.to_owned(),
            value: Some(Box::new(value)),
        }];
        if let Some((object_id, component_id)) = assign {
            if previous.is_some() {
                return Err(SceneError::Invalid(
                    "Choose a new material ID to create and assign.".into(),
                ));
            }
            let index = self
                .scene
                .objects
                .iter()
                .position(|object| object.id == object_id)
                .ok_or_else(|| SceneError::ObjectNotFound(object_id.to_owned()))?;
            let mut object = self.scene.objects[index].clone();
            match object
                .components
                .iter_mut()
                .find(|component| component.id == component_id)
                .map(|component| &mut component.kind)
            {
                Some(Component::MeshRenderer { material, .. }) => *material = Some(id.to_owned()),
                _ => {
                    return Err(SceneError::Invalid(
                        "Choose a Mesh Renderer to assign the material.".into(),
                    ))
                }
            }
            changes.push(SceneChange::Replace { index, object });
            if unique {
                if let Some((root, instance)) = self.scene.prefabs.iter().find(|(_, instance)| {
                    instance.parts.values().any(|part| part.object == object_id)
                }) {
                    let mut instance = instance.clone();
                    let part = instance
                        .parts
                        .values_mut()
                        .find(|part| part.object == object_id)
                        .expect("instance owns the renderer");
                    let source = part
                        .components
                        .iter()
                        .find_map(|(source, actual)| {
                            (actual == component_id).then_some(source.clone())
                        })
                        .ok_or_else(|| {
                            SceneError::Invalid("The prefab renderer is missing.".into())
                        })?;
                    part.material_overrides.insert(source, id.to_owned());
                    changes.push(SceneChange::Prefab {
                        root: root.clone(),
                        value: Some(instance),
                    });
                    return self.commit_with_file(changes, None, no_prefab_publisher);
                }
            }
        }
        self.commit(changes)
    }

    /// Copy selected subtrees as siblings in one history entry.
    pub fn duplicate_selection(
        &mut self,
        expected: u64,
        ids: &[&str],
    ) -> Result<DuplicatedObjects, SceneError> {
        self.check_revision(expected)?;
        if ids.is_empty() {
            return Err(SceneError::Invalid("Select an object to duplicate.".into()));
        }
        let plan = self.copy_plan(ids, "duplicated")?;
        let objects = &self.scene.objects;
        let sources: Vec<_> = plan
            .iter()
            .map(|&(index, root)| (&objects[index], root))
            .collect();
        let (copies, result) = self.instantiate(&sources, "duplicate");
        let copies = plan
            .iter()
            .map(|&(index, _)| index)
            .zip(copies)
            .collect::<Vec<_>>();
        // A copy is beside its original, in the same folder.
        let folders: Vec<_> = plan
            .iter()
            .filter(|&&(_, root)| root)
            .filter_map(|&(index, _)| {
                let id = &objects[index].id;
                let folder = self.scene.folders.folder_of(id)?;
                Some((result.object_ids[id].clone(), Some(folder.to_owned())))
            })
            .collect();
        let folders = (!folders.is_empty()).then_some(SceneChange::InFolder(folders));
        self.commit(
            [SceneChange::InsertCopies(copies)]
                .into_iter()
                .chain(folders),
        )?;
        Ok(result)
    }

    /// Copy the selected subtrees out of the scene for a later paste. The scene
    /// does not change and nothing is written to the operating system.
    pub fn copy_objects(&self, ids: &[&str]) -> Result<ObjectClip, SceneError> {
        if ids.is_empty() {
            return Err(SceneError::Invalid("Select an object to copy.".into()));
        }
        let plan = self.copy_plan(ids, "copied")?;
        let objects = &self.scene.objects;
        Ok(ObjectClip {
            roots: plan
                .iter()
                .filter(|&&(_, root)| root)
                .map(|&(index, _)| objects[index].id.clone())
                .collect(),
            objects: plan
                .iter()
                .map(|&(index, _)| objects[index].clone())
                .collect(),
        })
    }

    /// Insert a copied clip with new identities as one history entry. The
    /// copies' top objects become children of `parent` (the scene root when
    /// `None`) and follow `after` in file order, or go last. At the root
    /// they are in the folder `after` is in.
    pub fn paste_objects(
        &mut self,
        expected: u64,
        clip: &ObjectClip,
        parent: Option<&str>,
        after: Option<&str>,
    ) -> Result<DuplicatedObjects, SceneError> {
        let folder = after
            .filter(|_| parent.is_none())
            .and_then(|after| self.scene.folders.folder_of(after))
            .map(str::to_owned);
        self.paste(expected, clip, parent, after, folder.as_deref())
    }

    /// As [`Self::paste_objects`], at the root and in `folder`.
    pub fn paste_in_folder(
        &mut self,
        expected: u64,
        clip: &ObjectClip,
        after: Option<&str>,
        folder: &str,
    ) -> Result<DuplicatedObjects, SceneError> {
        self.paste(expected, clip, None, after, Some(folder))
    }

    fn paste(
        &mut self,
        expected: u64,
        clip: &ObjectClip,
        parent: Option<&str>,
        after: Option<&str>,
        folder: Option<&str>,
    ) -> Result<DuplicatedObjects, SceneError> {
        self.check_revision(expected)?;
        if clip.objects.is_empty() {
            return Err(SceneError::Invalid("There is nothing to paste.".into()));
        }
        if let Some(parent) = parent {
            self.object_index(parent)?;
        }
        let start = match after {
            Some(id) => self.object_index(id)? + 1,
            None => self.scene.objects.len(),
        };
        let sources: Vec<_> = clip
            .objects
            .iter()
            .map(|object| (object, clip.roots.contains(&object.id)))
            .collect();
        let (mut copies, result) = self.instantiate(&sources, "paste");
        for (copy, (_, root)) in copies.iter_mut().zip(&sources) {
            if *root {
                copy.parent = parent.map(str::to_owned);
            }
        }
        let folders = folder.map(|folder| {
            let ids = result.root_ids.iter();
            SceneChange::InFolder(
                ids.map(|id| (id.clone(), Some(folder.to_owned())))
                    .collect(),
            )
        });
        self.commit(
            copies
                .into_iter()
                .enumerate()
                .map(|(n, object)| SceneChange::Insert {
                    index: start + n,
                    object,
                })
                .chain(folders),
        )?;
        Ok(result)
    }

    /// The objects a copy takes, in file order, each flagged when it is the
    /// top of a copied subtree. Refuses what cannot be copied.
    fn copy_plan(&self, ids: &[&str], done: &str) -> Result<Vec<(usize, bool)>, SceneError> {
        let objects = &self.scene.objects;
        let hierarchy = ObjectHierarchy::build(objects)?;
        let requested: HashSet<_> = ids.iter().copied().collect();
        let mut copied = vec![false; objects.len()];
        let mut roots = vec![false; objects.len()];
        let mut found = 0;
        for index in hierarchy.order {
            let selected = requested.contains(objects[index].id.as_str());
            found += usize::from(selected);
            let inherited = hierarchy.parents[index].is_some_and(|parent| copied[parent]);
            copied[index] = selected || inherited;
            roots[index] = selected && !inherited;
        }
        if found < requested.len() {
            let present: HashSet<_> = objects.iter().map(|object| object.id.as_str()).collect();
            let id = ids
                .iter()
                .find(|id| !present.contains(**id))
                .expect("missing selection");
            return Err(SceneError::ObjectNotFound((*id).into()));
        }
        let mut plan = Vec::new();
        for (index, object) in objects
            .iter()
            .enumerate()
            .filter(|(index, _)| copied[*index])
        {
            // A copy of an instance's part, or of a child it added, is an
            // ordinary object.
            if self.scene.prefabs.contains_key(&object.id) {
                return Err(SceneError::Invalid(format!(
                    "{} is a prefab instance and cannot be {done}. Place another from Assets.",
                    object.name
                )));
            }
            if object.components.iter().any(|component| {
                matches!(&component.kind,
                Component::Script { binding, .. } if binding.target == BindingTarget::Application)
            }) {
                return Err(SceneError::Invalid(format!(
                    "An Application script cannot be {done} with an object."
                )));
            }
            plan.push((index, roots[index]));
        }
        Ok(plan)
    }

    /// Copies of `sources` with unused object and component ids, references
    /// between the copied objects pointing at the copies. `prefix` starts each
    /// new id. A copy's `parent` still names the original parent.
    fn instantiate(
        &self,
        sources: &[(&ObjectNode, bool)],
        prefix: &str,
    ) -> (Vec<ObjectNode>, DuplicatedObjects) {
        let mut used = HashSet::new();
        for object in &self.scene.objects {
            used.insert(object.id.as_str());
            for component in &object.components {
                used.insert(component.id.as_str());
                if let Component::Script { binding, .. } = &component.kind {
                    // Authoring permits an unresolved script reference. Do not
                    // accidentally give an existing dangling reference meaning.
                    used.extend(
                        binding
                            .properties
                            .values()
                            .flat_map(PropertyValue::object_ids),
                    );
                }
            }
        }
        // A clip can contain paste IDs from another document or a prior Cut.
        for &(object, _) in sources {
            used.insert(object.id.as_str());
            used.extend(
                object
                    .components
                    .iter()
                    .map(|component| component.id.as_str()),
            );
        }
        let mut fresh = (1_u64..)
            .map(|n| format!("{prefix}-{n}"))
            .filter(|id| !used.contains(id.as_str()));
        let mut result = DuplicatedObjects {
            root_ids: Vec::new(),
            object_ids: BTreeMap::new(),
            component_ids: BTreeMap::new(),
        };
        for &(object, root) in sources {
            let id = fresh.next().expect("finite scene IDs");
            if root {
                result.root_ids.push(id.clone());
            }
            result.object_ids.insert(object.id.clone(), id);
            for component in &object.components {
                result.component_ids.insert(
                    component.id.clone(),
                    fresh.next().expect("finite scene IDs"),
                );
            }
        }
        let remap = |ids: &BTreeMap<String, String>, id: &mut String| {
            if let Some(copy_id) = ids.get(id) {
                id.clone_from(copy_id);
            }
        };
        let copies = sources
            .iter()
            .map(|&(object, _)| {
                let mut copy = object.clone();
                copy.id.clone_from(&result.object_ids[&object.id]);
                if let Some(parent) = &mut copy.parent {
                    remap(&result.object_ids, parent);
                }
                for component in &mut copy.components {
                    component.id = result.component_ids[&component.id].clone();
                    // A copied Timeline keeps driving the objects it named.
                    if matches!(component.kind, Component::Timeline(_)) {
                        continue;
                    }
                    visit(&mut component.kind, &mut |named| match named {
                        Named::Object(id) => remap(&result.object_ids, id),
                        Named::Component(id) => remap(&result.component_ids, id),
                    });
                }
                copy
            })
            .collect();
        (copies, result)
    }

    /// Move an object while keeping its world matrix. Reject a move whose
    /// local matrix cannot be represented by an authored transform.
    pub fn reparent(
        &mut self,
        expected: u64,
        id: &str,
        parent: Option<&str>,
    ) -> Result<u64, SceneError> {
        self.reparent_many(expected, &[id], parent)
    }

    /// Reparent the topmost objects in a selection as one Undo entry.
    pub fn reparent_many(
        &mut self,
        expected: u64,
        ids: &[&str],
        parent: Option<&str>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let mut indices = self.selection_roots(ids)?;
        indices.retain(|&index| self.scene.objects[index].parent.as_deref() != parent);
        if indices.is_empty() {
            return Ok(self.revision);
        }
        let moved = self.with_parent(&indices, parent)?;
        let changes = indices
            .into_iter()
            .zip(moved)
            .map(|(index, object)| SceneChange::Replace { index, object });
        self.commit(changes)
    }

    /// Insert an identity parent around the topmost selected objects in file order.
    pub fn group_selection(
        &mut self,
        expected: u64,
        id: &str,
        name: &str,
        ids: &[&str],
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let mut indices = self.selection_roots(ids)?;
        indices.sort_unstable();
        let Some(&first) = indices.first() else {
            return Err(SceneError::Invalid("Select an object to group.".into()));
        };
        let objects = &self.scene.objects;
        let first_parent = &objects[first].parent;
        let parent = if indices
            .iter()
            .all(|&index| &objects[index].parent == first_parent)
        {
            first_parent.as_deref()
        } else {
            None
        };
        let moved = self
            .with_parent(&indices, parent)
            .map_err(|_| SceneError::CannotPreserveWorldTransform)?;
        if indices
            .iter()
            .any(|&index| objects[index].parent.as_deref() != parent)
        {
            // A decomposition error small enough for a root can be magnified
            // by descendants. Prove the whole affected subtree before editing.
            let hierarchy = ObjectHierarchy::build(objects)?;
            let mut world = self
                .scene
                .world_matrices()
                .map_err(|_| SceneError::CannotPreserveWorldTransform)?;
            let mut changed = vec![false; objects.len()];
            let roots: HashMap<_, _> = indices.iter().copied().zip(&moved).collect();
            for index in hierarchy.order {
                let matrix = if let Some(root) = roots.get(&index) {
                    crate::hierarchy::Pose::from_local(&root.transform).matrix()
                } else if let Some(parent) = hierarchy.parents[index].filter(|&p| changed[p]) {
                    world[parent]
                        * crate::hierarchy::Pose::from_local(&objects[index].transform).matrix()
                } else {
                    continue;
                };
                if !crate::hierarchy::close(world[index], matrix) {
                    return Err(SceneError::CannotPreserveWorldTransform);
                }
                world[index] = matrix;
                changed[index] = true;
            }
        }
        let from = indices.clone();
        let changes = indices.into_iter().zip(moved).map(|(index, mut object)| {
            object.parent = Some(id.into());
            SceneChange::Replace { index, object }
        });
        let group = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: name.into(),
            parent: parent.map(str::to_owned),
            enabled: true,
            transform: Transform::default(),
            components: Vec::new(),
        };
        // The group takes the place of its objects, their folder included.
        let folder = parent
            .is_none()
            .then(|| self.scene.common_folder(&from))
            .flatten()
            .map(|folder| SceneChange::InFolder(vec![(id.into(), Some(folder.to_owned()))]));
        self.commit(
            changes
                .chain([SceneChange::Insert {
                    index: first,
                    object: group,
                }])
                .chain(folder),
        )
    }

    /// Place an object immediately before or after a sibling in file order.
    /// If needed, adopt the sibling's parent while preserving the world pose,
    /// or its folder at the top of the scene.
    pub fn place_next_to(
        &mut self,
        expected: u64,
        id: &str,
        sibling: &str,
        before: bool,
    ) -> Result<u64, SceneError> {
        self.place_many_next_to(expected, &[id], sibling, before)
    }

    /// Place the topmost selected objects beside an anchor, in selection order.
    pub fn place_many_next_to(
        &mut self,
        expected: u64,
        ids: &[&str],
        sibling: &str,
        before: bool,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let anchor = self.object_index(sibling)?;
        let indices = self.selection_roots(ids)?;
        if indices.is_empty() || ids.contains(&sibling) {
            return Ok(self.revision);
        }
        let objects = &self.scene.objects;
        let parent = objects[anchor].parent.as_deref();
        let folder = self.scene.folders.folder_of(sibling);
        // At the top, siblings are the objects of one folder.
        let sibling = |index: usize| {
            objects[index].parent.as_deref() == parent
                && self.scene.folders.folder_of(&objects[index].id) == folder
        };
        // A group already beside the anchor in the requested order is a no-op.
        let adjacent = if before {
            let mut siblings = (0..anchor).rev().filter(|&index| sibling(index));
            indices
                .iter()
                .rev()
                .all(|&index| siblings.next() == Some(index))
        } else {
            let mut siblings = (anchor + 1..objects.len()).filter(|&index| sibling(index));
            indices.iter().all(|&index| siblings.next() == Some(index))
        };
        if adjacent {
            return Ok(self.revision);
        }

        let moved = self.with_parent(&indices, parent)?;
        let folders = parent
            .is_none()
            .then(|| self.scene.to_folder(&indices, folder))
            .flatten();
        let destination =
            anchor + usize::from(!before) - indices.iter().filter(|&&index| index < anchor).count();
        let mut from_indices = indices;
        from_indices.sort_unstable();
        let remove = from_indices
            .into_iter()
            .rev()
            .map(|index| SceneChange::Remove { index });
        let insert = moved
            .into_iter()
            .enumerate()
            .map(|(offset, object)| SceneChange::Insert {
                index: destination + offset,
                object,
            });
        self.commit(remove.chain(insert).chain(folders))
    }

    fn selection_roots(&self, ids: &[&str]) -> Result<Vec<usize>, SceneError> {
        if let [id] = ids {
            return Ok(vec![self.object_index(id)?]);
        }
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let objects = &self.scene.objects;
        let indices: HashMap<_, _> = objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        let hierarchy = ObjectHierarchy::build(objects)?;
        let mut covered = vec![false; objects.len()];
        let mut ordered = Vec::with_capacity(ids.len());
        for id in ids {
            let index = indices
                .get(id)
                .copied()
                .ok_or_else(|| SceneError::ObjectNotFound((*id).into()))?;
            if !std::mem::replace(&mut covered[index], true) {
                ordered.push(index);
            }
        }
        let mut below_selection = vec![false; objects.len()];
        for index in hierarchy.order {
            below_selection[index] = hierarchy.parents[index].is_some_and(|parent| covered[parent]);
            covered[index] |= below_selection[index];
        }
        ordered.retain(|&index| !below_selection[index]);
        Ok(ordered)
    }

    fn with_parent(
        &self,
        indices: &[usize],
        parent: Option<&str>,
    ) -> Result<Vec<ObjectNode>, SceneError> {
        let objects = &self.scene.objects;
        let changed = indices
            .iter()
            .any(|&index| objects[index].parent.as_deref() != parent);
        let world = changed.then(|| self.scene.world_matrices()).transpose()?;
        let parent_inverse = match (&world, parent) {
            (Some(world), Some(parent)) => world[self.object_index(parent)?].inverse(),
            _ => glam::DMat4::IDENTITY,
        };
        indices
            .iter()
            .map(|&index| {
                let mut object = objects[index].clone();
                if let Some(world) = world
                    .as_ref()
                    .filter(|_| object.parent.as_deref() != parent)
                {
                    object.transform = Transform::try_from_affine(parent_inverse * world[index])
                        .map_err(|error| {
                            SceneError::Invalid(format!(
                        "cannot preserve the world transform under the requested parent: {error}"
                    ))
                        })?;
                    object.parent = parent.map(str::to_owned);
                }
                Ok(object)
            })
            .collect()
    }

    fn object_index(&self, id: &str) -> Result<usize, SceneError> {
        self.scene
            .objects
            .iter()
            .position(|node| node.id == id)
            .ok_or_else(|| SceneError::ObjectNotFound(id.into()))
    }

    /// Remove an object whose removal leaves all scene references valid.
    pub fn remove_object(&mut self, expected: u64, id: &str) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self.object_index(id)?;
        self.commit([SceneChange::Remove { index }])
    }

    /// Remove the object and its descendants in one edit. References from
    /// outside the subtree still have to validate after removal.
    pub fn remove_subtree(&mut self, expected: u64, id: &str) -> Result<u64, SceneError> {
        self.remove_subtrees(expected, &[id])
    }

    /// Delete the selected subtrees as one edit, even when they overlap.
    pub fn remove_subtrees(&mut self, expected: u64, ids: &[&str]) -> Result<u64, SceneError> {
        self.remove_and_release(expected, ids, false)
    }

    /// [`Self::remove_subtrees`]. With `everywhere`, Scripts on every object
    /// that stays let go of what is removed, not only on its instance.
    fn remove_and_release(
        &mut self,
        expected: u64,
        ids: &[&str],
        everywhere: bool,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let roots = self.selection_roots(ids)?;
        if roots.is_empty() {
            return Ok(self.revision);
        }
        let hierarchy = ObjectHierarchy::build(&self.scene.objects)?;
        let mut remove = vec![false; self.scene.objects.len()];
        for index in roots {
            remove[index] = true;
        }
        for index in hierarchy.order {
            remove[index] |= hierarchy.parents[index].is_some_and(|parent| remove[parent]);
        }
        // A Timeline that stays loses its tracks and entries for what goes, in
        // the same step, so one Undo brings the objects and their tracks back.
        let mut changes: Vec<_> = crate::timeline::without_removed_objects(&self.scene, &remove)
            .into_iter()
            .map(|(index, object)| SceneChange::Replace { index, object })
            .collect();
        // So do rigged sprites whose bones go, onto the bones that stay.
        for (index, slot, skin) in crate::sprite_rig::without_removed_bones(&self.scene, &remove) {
            let held = changes.iter_mut().find_map(|change| match change {
                SceneChange::Replace { index: at, object } if *at == index => Some(object),
                _ => None,
            });
            if let Some(object) = held {
                object.components[slot].kind = skin;
            } else {
                let mut object = self.scene.objects[index].clone();
                object.components[slot].kind = skin;
                changes.push(SceneChange::Replace { index, object });
            }
        }
        let held = self.release_removed_parts(&remove, &mut changes, everywhere)?;
        // One ordered batch: each survivor moves once, here and on Undo.
        changes.push(SceneChange::RemoveObjects(
            remove
                .into_iter()
                .enumerate()
                .filter_map(|(index, remove)| remove.then_some(index))
                .collect(),
        ));
        self.commit(changes).map_err(|error| match (error, held) {
            (SceneError::Invalid(_), Some(held)) => SceneError::Invalid(held),
            (error, _) => error,
        })
    }

    fn check_revision(&self, expected: u64) -> Result<(), SceneError> {
        if expected == self.revision {
            Ok(())
        } else {
            Err(SceneError::StaleRevision {
                expected,
                actual: self.revision,
            })
        }
    }

    /// Save a selection as the first instance without changing its placement.
    /// The publisher runs after scene validation and before history is advanced.
    pub fn link_prefab(
        &mut self,
        expected: u64,
        asset: String,
        path_hint: String,
        source: &PrefabSource,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let library = PrefabLibrary::default();
        self.link_prefab_with(expected, asset, path_hint, source, &library, publish)
    }

    /// [`Self::link_prefab`] for a selection that may hold whole prefab
    /// instances. Their links move into the new prefab file; `library`
    /// holds the project's other prefabs.
    pub fn link_prefab_with(
        &mut self,
        expected: u64,
        asset: String,
        path_hint: String,
        source: &PrefabSource,
        library: &PrefabLibrary,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let root = source.root();
        if &PrefabSource::from_selection(&self.scene, root)? != source {
            return Err(SceneError::Conflict);
        }
        let current = self.prefab_objects();
        let bytes: Arc<[u8]> = source.bytes()?.into();
        let resolved = library
            .with_file(&asset, &path_hint, Arc::clone(&bytes))
            .resolve(&asset)?;
        let flat = &resolved.source;
        let instance = flat.new_instance(root, asset.clone(), resolved.hash.clone(), true);
        let materialized = flat.materialize(root, instance, &current, None)?;
        let mut changes = self.prefab_changes(vec![(root, materialized)], LinkAs::Original)?;
        changes.extend(
            source
                .scene()
                .prefabs
                .keys()
                .map(|inner| SceneChange::Prefab {
                    root: inner.clone(),
                    value: None,
                }),
        );
        self.commit_with_file(
            changes,
            Some(PrefabFileEdit {
                asset,
                path_hint,
                before: None,
                after: Some(bytes),
            }),
            publish,
        )
    }

    /// Place another linked copy of a prefab from the accepted project source.
    #[allow(clippy::too_many_arguments)]
    pub fn place_prefab(
        &mut self,
        expected: u64,
        asset: String,
        hash: String,
        source: &PrefabSource,
        root: &str,
        transform: Transform,
        parent: Option<String>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let current = self.prefab_objects();
        if current.contains_key(root) {
            return Err(SceneError::Invalid(format!(
                "Object ID {root} already exists."
            )));
        }
        let instance = source.new_instance(root, asset, hash, false);
        let materialized =
            source.materialize(root, instance, &current, Some((transform, parent.clone())))?;
        let mut changes = self.prefab_changes(vec![(root, materialized)], LinkAs::Same)?;
        // Under a part of another instance it is a child that one added.
        changes.extend(parent.and_then(|parent| self.added_under(&parent, root)));
        self.commit_with_file(changes, None, no_prefab_publisher)
    }

    pub fn refresh_prefab(
        &mut self,
        expected: u64,
        asset: &str,
        hash: &str,
        source: &PrefabSource,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let (changes, dropped) = self.prefab_refresh_changes(asset, hash, source, None)?;
        if changes.is_empty() {
            return Ok(self.revision);
        }
        let clean = if !self.is_dirty() {
            Some(Arc::clone(&self.scene))
        } else if self.only_refreshed() {
            self.refreshed.as_ref().map(|old| Arc::clone(&old.clean))
        } else {
            None
        };
        let revision = self.commit_with_file(changes, None, no_prefab_publisher)?;
        if let Some(clean) = clean {
            self.note_refreshed(clean);
        }
        self.prefab_drops.extend(dropped);
        // An externally changed source is the new baseline. Historical
        // indexed object snapshots predate that source and may refer to
        // removed parts. Keep the accepted scene and start new history.
        self.remember_moves();
        self.undo.clear();
        self.redo.clear();
        self.held_redo = None;
        Ok(revision)
    }

    /// Publish an isolated draft and refresh every linked copy in one Undo step.
    /// The caller compares the observed file and sidecar before writing either.
    pub fn publish_prefab_draft(
        &mut self,
        draft: &mut Self,
        asset: String,
        path_hint: String,
        source_bytes: Arc<[u8]>,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let library = PrefabLibrary::default();
        self.publish_prefab_draft_with(draft, asset, path_hint, source_bytes, &library, publish)
    }

    /// [`Self::publish_prefab_draft`] that also refreshes, in the same Undo
    /// step, every instance of a prefab in `library` that contains this one.
    pub fn publish_prefab_draft_with(
        &mut self,
        draft: &mut Self,
        asset: String,
        path_hint: String,
        source_bytes: Arc<[u8]>,
        library: &PrefabLibrary,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let before = PrefabSource::read_json(&source_bytes)?;
        let source = PrefabSource::from_shared_document(Arc::clone(&draft.scene))?;
        if draft.prefab_root() != Some(before.root()) || source.root() != before.root() {
            return Err(SceneError::Conflict);
        }
        let changed = source != before;
        let after = if changed {
            source.bytes()?.into()
        } else {
            Arc::clone(&source_bytes)
        };
        let edit = PrefabFileEdit {
            asset,
            path_hint,
            before: Some(source_bytes),
            after: Some(after),
        };
        if changed {
            let after = edit.after.clone().expect("prefab draft bytes");
            library.check_save(&edit.asset, Arc::clone(&after))?;
            let library = library.with_file(&edit.asset, &edit.path_hint, after);
            let (changes, dropped) = self.prefab_refresh_library(&library, &[&edit.asset], None)?;
            self.commit_with_file(changes, Some(edit), publish)?;
            self.prefab_drops.extend(dropped);
        } else {
            publish(&edit)?;
        }
        draft.saved_state = Some(draft.state);
        Ok(self.revision)
    }

    pub fn revert_prefab_override(
        &mut self,
        expected: u64,
        root: &str,
        object: &str,
        property: &PrefabProperty,
        source: &PrefabSource,
        hash: &str,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let mut instance = self.prefab_instance(root, hash)?.clone();
        let current = self.prefab_objects();
        match property {
            PrefabProperty::AddedObject(id) => {
                instance.take_override(object, property)?;
                return self.remove_subtrees(expected, &[id]);
            }
            PrefabProperty::RemovedObject(source) => instance.restore_part(source, &current)?,
            _ => {
                instance.take_override(object, property)?;
            }
        }
        let materialized = source.materialize(root, instance, &current, None)?;
        let changes = self.prefab_changes(vec![(root, materialized)], LinkAs::Same)?;
        self.commit_with_file(changes, None, no_prefab_publisher)
    }

    /// Apply one property from an instance to the source and update every copy.
    /// The publisher must compare the original bytes and replace the file
    /// atomically. A failed publication rolls the scene change back.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_prefab_override(
        &mut self,
        expected: u64,
        root: &str,
        object: &str,
        property: &PrefabProperty,
        source_bytes: Arc<[u8]>,
        path_hint: String,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let library = PrefabLibrary::default();
        let target = (root, object, property);
        self.apply_prefab_override_with(
            expected,
            target,
            source_bytes,
            path_hint,
            &library,
            publish,
        )
    }

    /// [`Self::apply_prefab_override`] for a prefab that may contain other
    /// prefabs in `library`. `target` is the instance root, object and
    /// property. A property of an inner prefab's object is refused: open the
    /// inner prefab to change it.
    pub fn apply_prefab_override_with(
        &mut self,
        expected: u64,
        (root, object, property): (&str, &str, &PrefabProperty),
        source_bytes: Arc<[u8]>,
        path_hint: String,
        library: &PrefabLibrary,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let asset = self
            .scene
            .prefabs
            .get(root)
            .ok_or_else(|| SceneError::Invalid("Choose a prefab instance.".into()))?
            .asset
            .clone();
        let source = PrefabSource::read_json(&source_bytes)?;
        if source.variant_base().is_some() {
            let name = Path::new(&path_hint)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(&path_hint);
            return Err(SceneError::Invalid(format!(
                "{name} is a Prefab Variant. Open {name} to change its values."
            )));
        }
        if let PrefabProperty::AddedObject(_) | PrefabProperty::RemovedObject(_) = property {
            let library = library.with_file(&asset, &path_hint, source_bytes);
            let mut publish = Some(publish);
            return self.apply_prefab_child(
                expected,
                (object, property),
                &asset,
                &library,
                |edit| publish.take().map_or(Ok(()), |publish| publish(edit)),
            );
        }
        let hash = if source.scene().prefabs.is_empty() {
            prefab_hash(&source_bytes)
        } else {
            library
                .with_file(&asset, &path_hint, Arc::clone(&source_bytes))
                .resolve(&asset)?
                .hash
        };
        let mut instance = self.prefab_instance(root, &hash)?.clone();
        let (source_id, mut source_property) = instance.take_override(object, property)?;
        if let Some(inner) = source
            .scene()
            .prefabs
            .values()
            .find(|link| link.parts.values().any(|part| part.object == source_id))
        {
            return Err(SceneError::Invalid(format!(
                "This object comes from the inner prefab {}. Open that prefab to change it.",
                inner.asset
            )));
        }
        let object = &self.scene.objects[self.object_index(object)?];
        if super::names_scene_ids(&self.scene, object, property) {
            return Err(SceneError::Invalid(
                "An object reference can't be applied. Change it in the prefab.".into(),
            ));
        }
        if let PrefabProperty::Added(id) = property {
            // The prefab takes the component under an unused ID, and this
            // instance keeps its own.
            let used: HashSet<&str> = source
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .map(|component| component.id.as_str())
                .collect();
            let local = std::iter::once(id.clone())
                .chain((2..).map(|n| format!("{id}-{n}")))
                .find(|local| !used.contains(local.as_str()))
                .expect("an unused component ID");
            if let Some(part) = instance.parts.get_mut(&source_id) {
                part.components.insert(local.clone(), id.clone());
            }
            source_property = PrefabProperty::Added(local);
        }
        let edited = source.with_override(
            &source_id,
            source_property,
            object,
            property,
            &self.scene.materials,
        )?;
        let bytes: Arc<[u8]> = edited.bytes()?.into();
        let (changes, dropped) = if edited.scene().prefabs.is_empty() && library.is_empty() {
            let digest = prefab_hash(&bytes);
            self.prefab_refresh_changes(&asset, &digest, &edited, Some((root, instance)))?
        } else {
            let library = library.with_file(&asset, &path_hint, Arc::clone(&bytes));
            self.prefab_refresh_library(&library, &[&asset], Some((root, instance)))?
        };
        let revision = self.commit_with_file(
            changes,
            Some(PrefabFileEdit {
                asset,
                path_hint,
                before: Some(source_bytes),
                after: Some(bytes),
            }),
            publish,
        )?;
        self.prefab_drops.extend(dropped);
        Ok(revision)
    }

    /// Detach one accepted instance without changing its materialized scene data.
    pub fn unpack_prefab(
        &mut self,
        expected_revision: u64,
        root: &str,
        asset: &str,
        source_hash: &str,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected_revision)?;
        if self.prefab_instance(root, source_hash)?.asset != asset {
            return Err(SceneError::Conflict);
        }
        if self.prefab_root.as_deref() == Some(root) {
            return Err(SceneError::Invalid(
                "The root of a Prefab Variant stays linked to its base.".into(),
            ));
        }
        // All material overrides remain bound to their existing renderers.
        self.commit_with_file(
            [SceneChange::Prefab {
                root: root.to_owned(),
                value: None,
            }],
            None,
            no_prefab_publisher,
        )
    }

    fn prefab_instance(&self, root: &str, hash: &str) -> Result<&PrefabInstance, SceneError> {
        let instance = self
            .scene
            .prefabs
            .get(root)
            .ok_or_else(|| SceneError::Invalid("Choose a prefab instance.".into()))?;
        if instance.source_hash != hash {
            return Err(SceneError::Conflict);
        }
        Ok(instance)
    }

    fn prefab_objects(&self) -> HashMap<&str, &ObjectNode> {
        self.scene
            .objects
            .iter()
            .map(|object| (object.id.as_str(), object))
            .collect()
    }

    /// Refresh linked instances whose recorded hash differs from the one
    /// `resolve` gives for their asset, as one change. Used to bring the
    /// inner instances of a prefab document up to date.
    pub(super) fn refresh_resolved_prefabs<'a>(
        &mut self,
        resolve: impl Fn(&str) -> Option<(&'a str, &'a PrefabSource)>,
    ) -> Result<(), SceneError> {
        let (changes, dropped) = self.prefab_refresh_matching(resolve, None)?;
        if !changes.is_empty() {
            self.commit_with_file(changes, None, no_prefab_publisher)?;
            self.prefab_drops.extend(dropped);
        }
        Ok(())
    }

    /// Changed prefab fields that refreshes since the last call dropped
    /// because the base no longer has them, one message each.
    pub fn take_prefab_drops(&mut self) -> Vec<String> {
        std::mem::take(&mut self.prefab_drops)
    }

    /// Refresh the instances of the `edited` prefabs and every instance of
    /// another prefab that contains one. Prefabs the library cannot resolve
    /// stay as they are, unless they were edited.
    fn prefab_refresh_library(
        &self,
        library: &PrefabLibrary,
        edited: &[&str],
        changed: Option<(&str, PrefabInstance)>,
    ) -> Result<(Vec<SceneChange>, Vec<String>), SceneError> {
        let assets: BTreeSet<&str> = self
            .scene
            .prefabs
            .values()
            .map(|instance| instance.asset.as_str())
            .chain(edited.iter().copied())
            .collect();
        let mut current = BTreeMap::new();
        for (asset, result) in library.resolve_many(assets) {
            if edited.contains(&asset) {
                current.insert(asset, result?);
            } else if let Ok(other) = result {
                if edited.iter().any(|inner| other.files.contains(*inner)) {
                    current.insert(asset, other);
                }
            }
        }
        self.prefab_refresh_matching(
            |asset| {
                current
                    .get(asset)
                    .map(|own| (own.hash.as_str(), &own.source))
            },
            changed,
        )
    }

    fn prefab_refresh_changes(
        &self,
        asset: &str,
        hash: &str,
        source: &PrefabSource,
        changed: Option<(&str, PrefabInstance)>,
    ) -> Result<(Vec<SceneChange>, Vec<String>), SceneError> {
        self.prefab_refresh_matching(|other| (other == asset).then_some((hash, source)), changed)
    }

    fn prefab_refresh_matching<'a>(
        &self,
        resolve: impl Fn(&str) -> Option<(&'a str, &'a PrefabSource)>,
        changed: Option<(&str, PrefabInstance)>,
    ) -> Result<(Vec<SceneChange>, Vec<String>), SceneError> {
        let current = self.prefab_objects();
        let updates = self
            .scene
            .prefabs
            .iter()
            .filter_map(|(root, instance)| {
                let (hash, source) = resolve(&instance.asset)?;
                (instance.source_hash != hash
                    || changed
                        .as_ref()
                        .is_some_and(|(other, _)| root.as_str() == *other))
                .then_some((root, instance, hash, source))
            })
            .map(|(root, instance, hash, source)| {
                let mut instance = changed
                    .as_ref()
                    .filter(|(other, _)| root.as_str() == *other)
                    .map_or_else(|| instance.clone(), |(_, value)| value.clone());
                hash.clone_into(&mut instance.source_hash);
                Ok((
                    root.as_str(),
                    source.materialize(root, instance, &current, None)?,
                ))
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        let mut dropped: Vec<String> = updates
            .iter()
            .flat_map(|(_, update)| update.dropped.iter().cloned())
            .collect();
        let (changes, moved) = self.prefab_changes_of(updates, LinkAs::Same, &current)?;
        dropped.extend(moved.iter().map(MovedChild::message));
        Ok((changes, dropped))
    }

    fn prefab_changes(
        &self,
        updates: Vec<(&str, Materialization)>,
        link_as: LinkAs,
    ) -> Result<Vec<SceneChange>, SceneError> {
        self.prefab_changes_of(updates, link_as, &self.prefab_objects())
            .map(|(changes, _)| changes)
    }

    /// [`Self::prefab_changes`] with `live` in place of the scene's objects,
    /// and the added children that had to move to another parent.
    fn prefab_changes_of(
        &self,
        mut updates: Vec<(&str, Materialization)>,
        link_as: LinkAs,
        live: &HashMap<&str, &ObjectNode>,
    ) -> Result<(Vec<SceneChange>, Vec<MovedChild>), SceneError> {
        let link_original = link_as == LinkAs::Original;
        if updates.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let indices: HashMap<_, _> = self
            .scene
            .objects
            .iter()
            .enumerate()
            .map(|(i, object)| (object.id.as_str(), i))
            .collect();
        let (carried, moved) = self.carry_added(&mut updates, live);
        let mut changes: Vec<_> = carried
            .into_iter()
            .map(|object| SceneChange::Replace {
                index: indices[object.id.as_str()],
                object,
            })
            .collect();
        let mut remove = Vec::new();
        let mut insert = Vec::new();
        for (root, update) in updates {
            let old = self.scene.prefabs.get(root);
            let adopted = self.adopted(old, &update.instance);
            if link_original && old.is_some() {
                return Err(SceneError::Invalid(
                    "This object already belongs to a prefab.".into(),
                ));
            }
            let previous_ids: HashSet<_> = old
                .into_iter()
                .flat_map(|instance| instance.parts.values())
                .map(|part| part.object.as_str())
                .collect();
            let retained: HashSet<_> = update
                .objects
                .iter()
                .map(|object| object.id.as_str())
                .collect();
            for id in previous_ids.difference(&retained) {
                remove.push(indices[id]);
            }
            for object in update.objects {
                if let Some(&index) = indices.get(object.id.as_str()) {
                    if !link_original
                        && !previous_ids.contains(object.id.as_str())
                        && !adopted.contains(object.id.as_str())
                    {
                        return Err(SceneError::Invalid(format!(
                            "Prefab object ID {} already exists.",
                            object.id
                        )));
                    }
                    if self.scene.objects[index] != object {
                        changes.push(SceneChange::Replace { index, object });
                    }
                } else {
                    insert.push(object);
                }
            }
            for (id, value) in update.materials {
                if let Some(previous) = self.scene.materials.get(&id) {
                    if link_as != LinkAs::Another
                        && old.is_none_or(|instance| {
                            !instance.materials.values().any(|existing| existing == &id)
                        })
                    {
                        return Err(SceneError::Invalid(format!(
                            "Prefab material ID {id} already exists."
                        )));
                    }
                    if previous == &value {
                        continue;
                    }
                }
                changes.push(SceneChange::Material {
                    id,
                    value: Some(Box::new(value)),
                });
            }
            for (id, value) in update.sources {
                if let Some(previous) = self.scene.sources.get(&id) {
                    if link_as != LinkAs::Another
                        && old.is_none_or(|instance| {
                            !instance.sources.values().any(|existing| existing == &id)
                        })
                    {
                        return Err(SceneError::Invalid(format!(
                            "Prefab script source ID {id} already exists."
                        )));
                    }
                    if previous == &value {
                        continue;
                    }
                }
                changes.push(SceneChange::Source {
                    id,
                    value: Some(value),
                });
            }
            changes.push(SceneChange::Prefab {
                root: root.to_owned(),
                value: Some(update.instance),
            });
        }
        remove.sort_unstable_by(|a, b| b.cmp(a));
        let end = self.scene.objects.len() - remove.len();
        changes.extend(
            remove
                .into_iter()
                .map(|index| SceneChange::Remove { index }),
        );
        changes.extend(insert.into_iter().enumerate().map(|(offset, object)| {
            SceneChange::Insert {
                index: end + offset,
                object,
            }
        }));
        Ok((changes, moved))
    }

    fn commit(
        &mut self,
        changes: impl IntoIterator<Item = SceneChange>,
    ) -> Result<u64, SceneError> {
        self.commit_edit(changes, None, no_prefab_publisher)
    }

    /// An authored edit, with a prefab file written in the same step.
    fn commit_edit(
        &mut self,
        changes: impl IntoIterator<Item = SceneChange>,
        file: Option<PrefabFileEdit>,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let mut changes: Vec<_> = changes.into_iter().collect();
        // Removing a component drops the Timeline entries that name it.
        if !changes.iter().any(|change| {
            matches!(
                change,
                SceneChange::Remove { .. }
                    | SceneChange::RemoveCopies(_)
                    | SceneChange::RemoveObjects(_)
            )
        }) {
            let mut edited: Vec<_> = changes
                .iter_mut()
                .filter_map(|change| match change {
                    SceneChange::Replace { index, object } => Some((*index, object)),
                    _ => None,
                })
                .collect();
            let more = crate::timeline::without_removed_components(&self.scene, &mut edited);
            changes.extend(
                more.into_iter()
                    .map(|(index, object)| SceneChange::Replace { index, object }),
            );
        }
        if !self.scene.prefabs.is_empty() {
            // A Prefab Variant draft names its base in what it refuses.
            let edits = self
                .prefab_object_edits(&changes)
                .map_err(|error| self.variant_value_refusal().unwrap_or(error))?;
            changes.extend(edits);
        }
        self.commit_with_file(changes, file, publish)
    }

    fn commit_with_file(
        &mut self,
        changes: impl IntoIterator<Item = SceneChange>,
        file: Option<PrefabFileEdit>,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.commit_with_project(changes, file, publish, None, || Ok(()))
    }

    fn commit_with_project(
        &mut self,
        changes: impl IntoIterator<Item = SceneChange>,
        file: Option<PrefabFileEdit>,
        publish: impl FnOnce(&PrefabFileEdit) -> Result<(), SceneError>,
        project: Option<ProjectFileEdit>,
        publish_project: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let mut publish = Some(publish);
        self.commit_with_files(
            changes,
            file.into_iter().collect(),
            |edit| publish.take().map_or(Ok(()), |publish| publish(edit)),
            project,
            publish_project,
        )
    }

    /// Commit scene changes with any number of prefab files and at most one
    /// project file as one Undo step. The files are written once the scene
    /// is known to be valid. When one fails, those already written are put
    /// back and the scene stays as it was.
    fn commit_with_files(
        &mut self,
        changes: impl IntoIterator<Item = SceneChange>,
        files: Vec<PrefabFileEdit>,
        mut publish: impl FnMut(&PrefabFileEdit) -> Result<(), SceneError>,
        project: Option<ProjectFileEdit>,
        publish_project: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        if self.prefab_root.is_some() && (!files.is_empty() || project.is_some()) {
            return Err(SceneError::Invalid(
                "Finish editing the prefab first.".into(),
            ));
        }
        let next = self
            .revision
            .checked_add(1)
            .ok_or(SceneError::RevisionOverflow)?;
        let mut inverse = apply_changes(changes, Arc::make_mut(&mut self.scene));
        let mut released = HashSet::new();
        for change in &inverse {
            if let SceneChange::Prefab {
                root,
                value: Some(old),
            } = change
            {
                let current = self.scene.prefabs.get(root);
                for (part_id, part) in &old.parts {
                    let current_part = current.and_then(|instance| instance.parts.get(part_id));
                    for (component, material) in &part.material_overrides {
                        if current_part.and_then(|part| part.material_overrides.get(component))
                            != Some(material)
                        {
                            released.insert(material.clone());
                        }
                    }
                }
            }
        }
        if !released.is_empty() {
            for id in self
                .scene
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .filter_map(|component| component.kind.render_geometry()?.1.as_ref())
                .chain(self.scene.prefabs.values().flat_map(|instance| {
                    instance
                        .parts
                        .values()
                        .flat_map(|part| part.material_overrides.values())
                }))
            {
                released.remove(id);
            }
            let cleanup = released
                .into_iter()
                .filter(|id| self.scene.materials.contains_key(id))
                .map(|id| SceneChange::Material { id, value: None })
                .collect::<Vec<_>>();
            inverse.splice(..0, apply_changes(cleanup, Arc::make_mut(&mut self.scene)));
        }
        if self.scene.gameplay_camera.as_deref().is_some_and(|id| {
            !inverse
                .iter()
                .any(|change| matches!(change, SceneChange::GameplayCamera(_)))
                && inverse.iter().any(|change| {
                    let held = |object: &ObjectNode| {
                        object.components.iter().any(|component| {
                            component.id == id && matches!(component.kind, Component::Camera { .. })
                        })
                    };
                    match change {
                        SceneChange::Insert { object, .. }
                        | SceneChange::Replace { object, .. } => held(object),
                        SceneChange::InsertObjects(objects) => {
                            objects.iter().any(|(_, object)| held(object))
                        }
                        _ => false,
                    }
                })
                && self.scene.designated_camera().is_none()
        }) {
            inverse.insert(
                0,
                SceneChange::GameplayCamera(Arc::make_mut(&mut self.scene).gameplay_camera.take()),
            );
        }
        self.leave_folders(&mut inverse);
        let validity = match self.prefab_root() {
            Some(root) => self.validate_prefab_draft(root),
            None => self.scene.validate().map(|_| ()),
        };
        if let Err(error) = validity
            .and_then(|_| {
                publish_files(&files, |edit| {
                    publish(edit).map(|()| edit.path_hint.clone())
                })
                .map(|_| ())
            })
            .and_then(|_| publish_project())
        {
            for change in inverse {
                change.apply(Arc::make_mut(&mut self.scene));
            }
            return Err(error);
        }
        let marks_scene_dirty = (files.is_empty() && project.is_none()) || !inverse.is_empty();
        self.undo.push(HistoryEntry {
            label: None,
            origin: HistoryOrigin::Editor,
            creation_revision: next,
            changes: inverse,
            state: self.state,
            // Undo writes the opposite edits in reverse order.
            prefab_files: files
                .into_iter()
                .rev()
                .map(PrefabFileEdit::inverse)
                .collect(),
            project_file: project.map(ProjectFileEdit::inverse),
            moved: None,
            forgotten: false,
        });
        self.redo.clear();
        self.bound_terrain_history();
        if marks_scene_dirty {
            self.state = next;
        }
        self.revision = next;
        Ok(next)
    }

    /// Publish a Player settings change and give it one step in the shared history.
    /// A project-only transaction does not dirty the scene.
    pub fn edit_project_player(
        &mut self,
        expected: u64,
        label: &str,
        edit: ProjectPlayerEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.edit_project_file(expected, label, ProjectFileEdit::Player(edit), publish)
    }

    pub fn edit_project_file(
        &mut self,
        expected: u64,
        label: &str,
        edit: ProjectFileEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let next = self.commit_with_project([], None, no_prefab_publisher, Some(edit), publish)?;
        self.label_edit(expected, label);
        Ok(next)
    }

    /// Write a project file as part of the scene edit just committed after
    /// `previous`, so one Undo reverses both, as Record keying a Timeline
    /// file does. Refused when that step already writes a file, or when no
    /// step was just committed; the scene edit stays either way.
    pub fn attach_project_file(
        &mut self,
        previous: u64,
        edit: ProjectFileEdit,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        if self.prefab_root.is_some() {
            return Err(SceneError::Invalid(
                "Finish editing the prefab first.".into(),
            ));
        }
        let entry = self
            .just_committed(previous)
            .filter(|entry| entry.project_file.is_none() && entry.prefab_files.is_empty())
            .ok_or_else(|| SceneError::Invalid("The edit to add the file to is gone.".into()))?;
        publish()?;
        entry.project_file = Some(edit.inverse());
        Ok(())
    }

    /// Name a just-committed transaction for the editor's history controls.
    pub fn label_edit(&mut self, previous: u64, label: impl Into<String>) {
        if let Some(entry) = self.just_committed(previous) {
            entry.label = Some(label.into());
        }
    }

    /// Mark an accepted AI edit. Undo, Redo and unchanged edits leave the original author intact.
    pub fn mark_ai_edit(
        &mut self,
        previous: u64,
        fallback_label: &'static str,
    ) -> Option<CommittedAiEdit> {
        let history_index = self.undo.len().checked_sub(1)?;
        let entry = self.just_committed(previous)?;
        if entry.origin == HistoryOrigin::Ai {
            return None;
        }
        entry.origin = HistoryOrigin::Ai;
        let label = entry
            .label
            .get_or_insert_with(|| fallback_label.to_owned())
            .clone();
        let entry = &self.undo[history_index];
        let (object_ids, additional_objects) =
            affected_objects(&entry.changes, &self.scene.objects);
        Some(CommittedAiEdit {
            label,
            creation_revision: entry.creation_revision,
            history_index,
            object_ids,
            additional_objects,
        })
    }

    fn just_committed(&mut self, previous: u64) -> Option<&mut HistoryEntry> {
        if self.revision.checked_sub(1) != Some(previous) {
            return None;
        }
        self.undo
            .last_mut()
            .filter(|entry| entry.creation_revision == self.revision)
    }

    /// Number of applied actions and total available actions, respectively.
    pub fn history_position(&self) -> (usize, usize) {
        (self.undo.len(), self.undo.len() + self.redo.len())
    }

    /// Chronological action at a zero-based index. A state after this action is at index + 1.
    pub fn history_action(&self, index: usize) -> Option<HistoryAction<'_>> {
        let (cursor, total) = self.history_position();
        let entry = if index < cursor {
            self.undo.get(index)?
        } else {
            self.redo.get(total.checked_sub(index.checked_add(1)?)?)?
        };
        Some(HistoryAction {
            label: entry.label.as_deref(),
            origin: entry.origin,
            creation_revision: entry.creation_revision,
        })
    }

    pub fn history_label(&self, undo: bool) -> Option<&str> {
        let entries = if undo { &self.undo } else { &self.redo };
        entries.last()?.label.as_deref()
    }

    /// The project file the next history command writes, if any.
    pub fn pending_project_file(&self, undo: bool) -> Option<&ProjectFileEdit> {
        let history = if undo { &self.undo } else { &self.redo };
        history.last()?.project_file.as_ref()
    }

    pub fn undo(&mut self, expected: u64) -> Result<u64, SceneError> {
        self.move_history(expected, true, no_prefab_publisher)
    }

    pub fn redo(&mut self, expected: u64) -> Result<u64, SceneError> {
        self.move_history(expected, false, no_prefab_publisher)
    }

    pub fn move_history(
        &mut self,
        expected: u64,
        undo: bool,
        publish: impl FnMut(&PrefabFileEdit) -> Result<String, SceneError>,
    ) -> Result<u64, SceneError> {
        self.move_history_with_project(expected, undo, publish, |_| {
            Err(SceneError::Invalid(
                "Project file history requires an editor.".into(),
            ))
        })
    }

    pub fn move_history_with_project(
        &mut self,
        expected: u64,
        undo: bool,
        publish: impl FnMut(&PrefabFileEdit) -> Result<String, SceneError>,
        publish_project: impl FnOnce(&ProjectFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        self.check_move(undo)?;
        if undo && self.undo.last().is_some_and(|entry| entry.forgotten) {
            return Err(SceneError::UndoForgotten);
        }
        self.step_history(undo, publish, publish_project)
    }

    fn step_history(
        &mut self,
        undo: bool,
        mut publish: impl FnMut(&PrefabFileEdit) -> Result<String, SceneError>,
        publish_project: impl FnOnce(&ProjectFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        let next = self
            .revision
            .checked_add(1)
            .ok_or(SceneError::RevisionOverflow)?;
        let (from, to, empty) = if undo {
            (&mut self.undo, &mut self.redo, SceneError::NoUndo)
        } else {
            (&mut self.redo, &mut self.undo, SceneError::NoRedo)
        };
        let files = &from.last().ok_or(empty)?.prefab_files;
        let resolved_paths = publish_files(files, &mut publish)?;
        if let Some(edit) = from.last().and_then(|entry| entry.project_file.as_ref()) {
            publish_project(edit)?;
        }
        let mut entry = from.pop().expect("history entry checked");
        for (file, path) in entry.prefab_files.iter_mut().zip(resolved_paths) {
            file.path_hint = path;
        }
        to.push(HistoryEntry {
            label: entry.label,
            origin: entry.origin,
            creation_revision: entry.creation_revision,
            changes: apply_changes(entry.changes, Arc::make_mut(&mut self.scene)),
            state: std::mem::replace(&mut self.state, entry.state),
            // The other direction writes the opposite edits in reverse order.
            prefab_files: entry
                .prefab_files
                .into_iter()
                .rev()
                .map(PrefabFileEdit::inverse)
                .collect(),
            project_file: entry.project_file.map(ProjectFileEdit::inverse),
            moved: entry.moved,
            forgotten: false,
        });
        self.revision = next;
        Ok(next)
    }

    pub fn path(&self) -> Option<&Path> {
        self.saved.as_ref().map(|saved| saved.path.as_path())
    }

    /// Write one current scene under the cooperative lock. Saving preserves the
    /// in-memory history. A new destination must not exist.
    pub fn save(&mut self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        self.save_recorded(path).map(|_| ())
    }

    pub fn save_recorded(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<SavedComponentScene, SceneError> {
        if self.prefab_root.is_some() {
            return Err(SceneError::Invalid(
                "Save the draft to its prefab asset.".into(),
            ));
        }
        let lock = SceneLock::acquire(path.as_ref())?;
        let baseline = self
            .saved
            .as_ref()
            .filter(|saved| saved.path == lock.path)
            .map(|saved| saved.digest);
        let (digest, bytes) = Self::publish(&self.scene, &lock.path, baseline)?;
        Ok(self.record_saved(lock.path.clone(), digest, bytes))
    }

    /// Capture the current authored state for background save preparation.
    #[cfg(unix)]
    pub fn active_save(&self, expected_path: &Path) -> Result<ComponentSave, SceneError> {
        let saved = self
            .saved
            .as_ref()
            .filter(|saved| saved.path == expected_path)
            .ok_or(SceneError::Conflict)?;
        Ok(ComponentSave {
            path: saved.path.clone(),
            baseline: saved.digest,
            revision: self.revision,
            state: self.state,
            scene: self.scene.clone(),
        })
    }

    /// Publish verified, fsynced bytes under the existing cooperative lock.
    /// Reject changes to the authored state, association or disk baseline.
    #[cfg(unix)]
    pub fn publish_active_save(
        &mut self,
        prepared: PreparedComponentSave,
        authorize: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<SavedComponentScene, SceneError> {
        if self.revision != prepared.revision
            || self.state != prepared.state
            || self.saved.as_ref().is_none_or(|saved| {
                saved.path != prepared.path || saved.digest != prepared.baseline
            })
        {
            return Err(SceneError::Conflict);
        }
        let lock = SceneLock::acquire(&prepared.path)?;
        if lock.path != prepared.path {
            return Err(SceneError::Conflict);
        }
        authorize()?;
        if disk_stamp(&lock.path)? != prepared.stamp {
            return Err(SceneError::Conflict);
        }
        crate::publish_scene_write(prepared.temporary, &lock.path, false)?;
        Ok(self.record_saved(lock.path.clone(), prepared.digest, prepared.bytes))
    }

    fn record_saved(&mut self, path: PathBuf, digest: [u8; 32], bytes: u64) -> SavedComponentScene {
        self.saved = Some(SavedDocument {
            path,
            digest,
            bytes,
        });
        self.saved_state = Some(self.state);
        // Undo of a saved edit back to that state is a change of its own.
        self.refreshed = None;
        self.save_generation = self.save_generation.wrapping_add(1);
        SavedComponentScene {
            sha256: format!("{:x}", sha2::digest::Output::<Sha256>::from(digest)),
            bytes,
        }
    }

    fn write_snapshot(
        scene: &ComponentScene,
        writer: &mut File,
    ) -> Result<([u8; 32], u64), SceneError> {
        {
            let mut buffered = BufWriter::new(&mut *writer);
            scene.write_json(&mut buffered)?;
            buffered.flush()?;
        }
        let bytes = writer.stream_position()?;
        writer.rewind()?;
        Ok((digest(writer)?, bytes))
    }

    fn publish(
        scene: &ComponentScene,
        path: &Path,
        baseline: Option<[u8; 32]>,
    ) -> Result<([u8; 32], u64), SceneError> {
        let (temporary, result) =
            crate::prepare_scene_write(path, |writer| Self::write_snapshot(scene, writer))?;
        if let Some(saved) = baseline {
            crate::reject_nonregular(path)?;
            let current = match File::open(path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(SceneError::Conflict);
                }
                Err(error) => return Err(error.into()),
            };
            if digest(current)? != saved {
                return Err(SceneError::Conflict);
            }
        }
        crate::publish_scene_write(temporary, path, baseline.is_none())?;
        Ok(result)
    }
}

#[cfg(unix)]
pub struct ComponentSave {
    path: PathBuf,
    baseline: [u8; 32],
    revision: u64,
    state: u64,
    scene: Arc<ComponentScene>,
}

#[cfg(unix)]
pub struct PreparedComponentSave {
    path: PathBuf,
    baseline: [u8; 32],
    revision: u64,
    state: u64,
    stamp: DiskStamp,
    temporary: tempfile::NamedTempFile,
    // Keep the directory descriptor alive until the temporary file is dropped.
    #[cfg(target_os = "linux")]
    _staging_directory: File,
    digest: [u8; 32],
    bytes: u64,
}

#[cfg(unix)]
impl ComponentSave {
    /// Stage and sync the new file, then verify the original bytes. The disk
    /// stamp lets publication reject later changes without re-reading the file.
    pub fn prepare(self) -> Result<PreparedComponentSave, SceneError> {
        #[cfg(target_os = "linux")]
        let (staging_directory, staging_path) = {
            use std::os::fd::AsRawFd;
            let parent = self.path.parent().ok_or(SceneError::Conflict)?;
            let directory = File::open(parent)?;
            let name = self.path.file_name().ok_or(SceneError::Conflict)?;
            let path = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(name);
            (directory, path)
        };
        #[cfg(not(target_os = "linux"))]
        let staging_path = &self.path;
        let (temporary, (prepared_digest, bytes)) =
            crate::prepare_scene_write(staging_path.as_ref(), |writer| {
                ComponentSession::write_snapshot(&self.scene, writer)
            })?;
        let stamp = disk_stamp(&self.path)?;
        let current = File::open(&self.path)?;
        if DiskStamp::regular(&current.metadata()?)? != stamp
            || digest(&current)? != self.baseline
            || DiskStamp::regular(&current.metadata()?)? != stamp
            || disk_stamp(&self.path)? != stamp
        {
            return Err(SceneError::Conflict);
        }
        Ok(PreparedComponentSave {
            path: self.path,
            baseline: self.baseline,
            revision: self.revision,
            state: self.state,
            stamp,
            temporary,
            #[cfg(target_os = "linux")]
            _staging_directory: staging_directory,
            digest: prepared_digest,
            bytes,
        })
    }
}

#[cfg(unix)]
#[derive(PartialEq, Eq)]
struct DiskStamp {
    identity: (u64, u64),
    bytes: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[cfg(unix)]
impl DiskStamp {
    fn regular(metadata: &std::fs::Metadata) -> Result<Self, SceneError> {
        use std::os::unix::fs::MetadataExt;
        if !metadata.is_file() {
            return Err(SceneError::Conflict);
        }
        Ok(Self {
            identity: (metadata.dev(), metadata.ino()),
            bytes: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

#[cfg(unix)]
fn disk_stamp(path: &Path) -> Result<DiskStamp, SceneError> {
    DiskStamp::regular(&path.symlink_metadata()?)
}

struct SceneInput {
    file: File,
    digest: Sha256,
}

impl Read for SceneInput {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let len = self.file.read(bytes)?;
        self.digest.update(&bytes[..len]);
        Ok(len)
    }
}

fn digest(mut input: impl Read) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    io::copy(&mut input, &mut hash)?;
    Ok(hash.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{component_scene::CameraView, hierarchy::close, PlayerAnchor, Scene, Session};

    #[test]
    fn history_actions_index_large_stacks_and_drop_only_the_replaced_suffix() {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        let mut object = session.scene().objects[0].clone();
        for revision in 0..4096 {
            object.name = format!("Object {revision}");
            session.put_object(revision, object.clone()).unwrap();
            session.label_edit(revision, object.name.clone());
        }
        for revision in 4096..4104 {
            session.undo(revision).unwrap();
        }

        assert_eq!(session.history_position(), (4088, 4096));
        for index in [0, 4087, 4088, 4095] {
            let action = session.history_action(index).unwrap();
            assert_eq!(action.creation_revision, index as u64 + 1);
            assert_eq!(action.label, Some(format!("Object {index}").as_str()));
        }
        assert_eq!(session.history_action(4096), None);
        assert_eq!(session.history_action(usize::MAX), None);
        object.name = "Replacement".into();
        session.put_object(4104, object).unwrap();
        assert_eq!(session.history_position(), (4089, 4089));
        assert_eq!(
            session.history_action(4087).unwrap().creation_revision,
            4088
        );
        assert_eq!(
            session.history_action(4088).unwrap().creation_revision,
            4105
        );
        assert_eq!(session.history_action(4089), None);
    }

    #[test]
    fn duplicate_selection_remaps_a_whole_assembly_and_keeps_independent_history() {
        use crate::{AnimationBinding, PlayerView};
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("shot")).unwrap()).unwrap();
        // File order need not be topological. Both copies must keep sibling order.
        for (id, parent) in [
            ("wheel", Some("rig")),
            ("sign", Some("rig")),
            ("rig", Some("stage")),
            ("marker", Some("stage")),
            ("stage", None),
        ] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: id.into(),
                enabled: true,
                parent: parent.map(str::to_owned),
                transform: Transform {
                    translation: [1., 2., 3.],
                    ..Default::default()
                },
                components: Vec::new(),
            });
        }
        let component = |id: &str, kind| crate::component_scene::ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        scene.objects[2].components = vec![
            component(
                "rig-animator",
                Component::Animator {
                    start_playback: Default::default(),
                    playback_speed: 1.0,
                    state_machine: None,
                    binding: AnimationBinding {
                        clip: "bridge-lift".into(),
                        looping: true,
                        targets: BTreeMap::from([("Rig/Wheel".into(), "wheel".into())]),
                    },
                    root_motion: None,
                },
            ),
            component(
                "rig-camera",
                Component::Camera {
                    output: None,
                    priority: 0,
                    view: CameraView::Orbit(PlayerView {
                        anchor: PlayerAnchor::Follow {
                            target_id: "marker".into(),
                            offset: [0.; 3],
                        },
                        yaw: 0.,
                        pitch: 0.,
                        distance: 5.,
                        vertical_fov_degrees: 45.,
                        confine: None,
                    }),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            ),
            component(
                "rig-script",
                Component::Script {
                    binding: crate::BehaviorBinding {
                        target: BindingTarget::Object("rig".into()),
                        source_id: "script".into(),
                        enabled: true,
                        properties: BTreeMap::from([
                            ("self".into(), PropertyValue::ObjectRef(Some("rig".into()))),
                            (
                                "outside".into(),
                                PropertyValue::ObjectRef(Some("stage".into())),
                            ),
                            (
                                "missing".into(),
                                PropertyValue::ObjectRef(Some("duplicate-1".into())),
                            ),
                        ]),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                    source_kind: None,
                    movement: Default::default(),
                },
            ),
        ];
        scene.gameplay_camera = Some("rig-camera".into());
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        assert!(session.duplicate_selection(0, &["rig", "missing"]).is_err());
        assert_eq!(session.scene(), &scene);
        let result = session
            .duplicate_selection(0, &["marker", "wheel", "rig"])
            .unwrap();
        let ids = &result.object_ids;
        assert_eq!(result.root_ids, [ids["rig"].clone(), ids["marker"].clone()]);
        assert_eq!(ids.len(), 4);
        assert!(!ids.values().any(|id| id == "duplicate-1"));
        let edit = session.mark_ai_edit(0, "Duplicate").unwrap();
        assert_eq!(
            edit.object_ids,
            ["wheel", "sign", "rig", "marker"].map(|id| ids[id].as_str())
        );
        let objects = &session.scene().objects;
        assert_eq!(
            objects
                .iter()
                .map(|object| object.id.as_str())
                .collect::<Vec<_>>(),
            [
                "wheel",
                &ids["wheel"],
                "sign",
                &ids["sign"],
                "rig",
                &ids["rig"],
                "marker",
                &ids["marker"],
                "stage"
            ]
        );
        assert_eq!(objects[1].parent.as_deref(), Some(ids["rig"].as_str()));
        assert_eq!(objects[5].transform, scene.objects[2].transform);
        assert_eq!(objects[5].parent.as_deref(), Some("stage"));
        let [animator, camera, script] = objects[5].components.as_slice() else {
            panic!("copied components")
        };
        assert_eq!(animator.id, result.component_ids["rig-animator"]);
        let Component::Animator { binding, .. } = &animator.kind else {
            panic!("copied animator")
        };
        assert_eq!(binding.targets["Rig/Wheel"], ids["wheel"]);
        assert!(matches!(&camera.kind, Component::Camera { view, .. }
            if view.followed_target() == Some(ids["marker"].as_str())));
        assert_eq!(
            session.scene().gameplay_camera.as_deref(),
            Some("rig-camera")
        );
        let Component::Script { binding, .. } = &script.kind else {
            panic!("copied script")
        };
        assert_eq!(binding.target, BindingTarget::Object(ids["rig"].clone()));
        assert_eq!(
            binding.properties["self"],
            PropertyValue::ObjectRef(Some(ids["rig"].clone()))
        );
        assert_eq!(
            binding.properties["outside"],
            PropertyValue::ObjectRef(Some("stage".into()))
        );
        let copied = session.scene().clone();
        assert_eq!(session.undo(1).unwrap(), 2);
        assert_eq!(session.scene(), &scene);
        assert_eq!(session.redo(2).unwrap(), 3);
        assert_eq!(session.scene(), &copied);
        let mut edited = copied.objects[1].clone();
        edited.transform.translation[0] = 9.;
        session.put_object(3, edited).unwrap();
        assert_eq!(session.scene().objects[0], scene.objects[0]);
        assert_eq!(session.scene().objects[1].transform.translation[0], 9.);
    }

    #[test]
    fn game_camera_designation_is_atomic_and_survives_suspension_and_undo() {
        use crate::component_scene::{Component, ComponentInstance};
        use crate::{PlayerAnchor, PlayerView};
        let root = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "rig".into(),
            name: "Rig".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: Vec::new(),
        };
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("shot")).unwrap()).unwrap();
        scene.objects.push(root.clone());
        let mut session = ComponentSession::new(scene).unwrap();
        let view = PlayerView {
            anchor: PlayerAnchor::Fixed {
                position: [3., 2., 1.],
            },
            yaw: 0.2,
            pitch: 0.12,
            distance: 9.,
            vertical_fov_degrees: 45.,
            confine: None,
        };
        let camera = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "camera-owner".into(),
            name: "Camera".into(),
            parent: Some(root.id.clone()),
            enabled: true,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "shot".into(),
                enabled: true,
                kind: Component::Camera {
                    view: view.clone().into(),
                    priority: 0,
                    output: None,
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }],
        };
        assert_eq!(
            session
                .put_gameplay_camera(0, "shot".into(), camera.clone())
                .unwrap(),
            1
        );
        assert_eq!(
            session
                .put_gameplay_camera(1, "shot".into(), camera.clone())
                .unwrap(),
            1
        );
        let active = |session: &ComponentSession, expected: bool| {
            let scene = session.scene();
            assert_eq!(scene.gameplay_camera.as_deref(), Some("shot"));
            assert_eq!(
                scene
                    .effective_camera(&scene.validate().unwrap())
                    .map(|(_, view)| view.clone()),
                expected.then(|| view.clone().into())
            );
        };
        active(&session, true);
        let mut disabled = root.clone();
        disabled.enabled = false;
        session.put_object(1, disabled).unwrap();
        active(&session, false);
        session.undo(2).unwrap();
        active(&session, true);
        session.remove_subtree(3, "rig").unwrap();
        assert!(session.scene().gameplay_camera.is_none());
        session.undo(4).unwrap();
        active(&session, true);
        let mut changed = camera.clone();
        changed.components[0].kind = Component::Collider {
            role: crate::ColliderRole::Blocker,
            offset: [0.; 3],
            shape: crate::ColliderShape::default(),
            friction: crate::DEFAULT_COLLIDER_FRICTION,
            bounciness: 0.0,
            one_way: None,
            material: None,
        };
        session.put_object(5, changed).unwrap();
        assert!(session.scene().gameplay_camera.is_none());
        session.undo(6).unwrap();
        active(&session, true);
        session.set_gameplay_camera(7, None).unwrap();
        assert!(session.scene().gameplay_camera.is_none());
        assert_eq!(session.scene().objects, [root, camera]);
    }

    #[test]
    fn group_selection_preserves_hierarchy_world_pose_and_history() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("group")).unwrap()).unwrap();
        scene.objects = [
            ("stage", None, [2., 0., 1.], [0., 0.7, 0.], [2., 1., 1.]),
            ("a", Some("stage"), [1., 0., 0.], [0., 0.3, 0.], [1.; 3]),
            ("leaf", Some("a"), [0., 1., 0.], [0.; 3], [1.; 3]),
            ("b", Some("stage"), [2., 0., 0.], [0.; 3], [1.; 3]),
            ("free", None, [-2., 0., 1.], [0.; 3], [1.; 3]),
        ]
        .into_iter()
        .map(|(id, parent, translation, rotation, scale)| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Transform {
                translation,
                rotation,
                scale,
            },
            components: Vec::new(),
        })
        .collect();
        let world = scene.world_matrices().unwrap();
        for (members, parent, ordered_members) in [
            (vec!["free", "stage"], None, vec!["stage", "free"]),
            (vec!["b", "leaf", "a", "a"], Some("stage"), vec!["a", "b"]),
            (vec!["free", "b"], None, vec!["b", "free"]),
        ] {
            let mut session = ComponentSession::new(scene.clone()).unwrap();
            assert!(matches!(
                session.group_selection(1, "new-group", "Group", &members),
                Err(SceneError::StaleRevision { .. })
            ));
            assert_eq!(
                session
                    .group_selection(0, "new-group", "Group", &members)
                    .unwrap(),
                1
            );
            let grouped = session.scene().clone();
            let node = grouped
                .objects
                .iter()
                .find(|node| node.id == "new-group")
                .unwrap();
            assert_eq!(node.parent.as_deref(), parent);
            assert_eq!(node.transform, Transform::default());
            assert!(node.components.is_empty());
            assert_eq!(
                grouped
                    .objects
                    .iter()
                    .filter(|node| node.parent.as_deref() == Some("new-group"))
                    .map(|node| node.id.as_str())
                    .collect::<Vec<_>>(),
                ordered_members,
            );
            for ((node, got), (original, want)) in grouped
                .objects
                .iter()
                .zip(grouped.world_matrices().unwrap())
                .filter(|(node, _)| node.id != "new-group")
                .zip(scene.objects.iter().zip(&world))
            {
                assert_eq!(node.id, original.id);
                assert!(close(*want, got), "world pose changed on {}", node.id);
                if parent.is_some() {
                    assert_eq!(node.transform, original.transform);
                }
                if node.id == "leaf" {
                    assert_eq!(node.parent.as_deref(), Some("a"));
                }
            }
            assert_eq!(session.undo(1).unwrap(), 2);
            assert_eq!(session.scene(), &scene);
            assert_eq!(session.redo(2).unwrap(), 3);
            assert_eq!(session.scene(), &grouped);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("group.scene.json");
            session.save(&path).unwrap();
            assert_eq!(ComponentSession::open(&path).unwrap().scene(), &grouped);
        }

        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let refused = session.group_selection(0, "new-group", "Group", &["free", "a"]);
        assert!(matches!(
            refused,
            Err(SceneError::CannotPreserveWorldTransform)
        ));
        assert_eq!(session.revision(), 0);
        assert_eq!(session.scene(), &scene);
        assert!(matches!(session.undo(0), Err(SceneError::NoUndo)));
    }

    #[test]
    fn placing_beside_a_sibling_reorders_and_reparents_in_one_edit() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("order")).unwrap()).unwrap();
        scene.objects = [
            ("stage", None),
            ("red", Some("stage")),
            ("blue", None),
            ("green", Some("stage")),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (id, parent))| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Transform {
                translation: [index as f32 + 1.0, 0.0, 0.0],
                ..Transform::default()
            },
            components: Vec::new(),
        })
        .collect();
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let original_world = scene.world_matrices().unwrap();
        assert_eq!(session.place_next_to(0, "red", "green", true).unwrap(), 0);
        assert_eq!(session.place_next_to(0, "blue", "green", false).unwrap(), 1);
        let edit = session.mark_ai_edit(0, "Reorder").unwrap();
        assert_eq!(edit.object_ids, ["blue"]);
        assert_eq!(edit.additional_objects, 0);
        assert!(session.mark_ai_edit(0, "Reorder").is_none());
        let ordered = session.scene().clone();
        assert_eq!(
            ordered
                .objects
                .iter()
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>(),
            ["stage", "red", "green", "blue"]
        );
        assert_eq!(ordered.objects[3].parent.as_deref(), Some("stage"));
        assert!(close(
            ordered.world_matrices().unwrap()[3],
            original_world[2]
        ));

        assert!(session.place_next_to(1, "stage", "red", true).is_err());
        assert_eq!(session.revision(), 1);
        assert_eq!(session.scene(), &ordered);
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene);
        session.redo(2).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        session.save(&path).unwrap();
        assert_eq!(ComponentSession::open(path).unwrap().scene(), &ordered);
    }

    #[test]
    fn grouped_hierarchy_edits_keep_selected_descendants_attached() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("group")).unwrap()).unwrap();
        scene.objects = [
            ("stage", None),
            ("car", None),
            ("wheel", Some("car")),
            ("marker", None),
        ]
        .into_iter()
        .map(|(id, parent)| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Transform::default(),
            components: Vec::new(),
        })
        .collect();
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let selected = ["wheel", "car", "marker"];
        assert_eq!(
            session.reparent_many(0, &selected, Some("stage")).unwrap(),
            1
        );
        assert_eq!(session.scene().objects[2].parent.as_deref(), Some("car"));
        assert_eq!(session.scene().objects[3].parent.as_deref(), Some("stage"));
        let nested = session.scene().clone();
        assert!(session
            .reparent_many(1, &["stage", "marker"], Some("wheel"))
            .is_err());
        assert_eq!(session.scene(), &nested);
        assert_eq!(session.revision(), 1);
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene);
        session.redo(2).unwrap();
        assert_eq!(session.remove_subtrees(3, &selected).unwrap(), 4);
        assert_eq!(session.scene().objects, [scene.objects[0].clone()]);
        session.undo(4).unwrap();
        assert_eq!(session.scene(), &nested);
    }

    #[test]
    fn removing_a_tracked_object_drops_its_timeline_tracks_in_one_step() {
        use crate::component_scene::ComponentInstance;
        use crate::timeline::{Timeline, TimelineEvent, TimelineKey, TimelineTrack};
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let template = scene.objects[0].clone();
        let track = |target: &str| TimelineTrack {
            target: target.into(),
            keys: vec![TimelineKey::at(0.0, &Transform::default())],
        };
        let timeline = |targets: &[&str]| ComponentInstance {
            id: format!("timeline-{}", targets.join("-")),
            enabled: true,
            kind: Component::Timeline(Timeline {
                tracks: targets.iter().map(|target| track(target)).collect(),
                events: vec![TimelineEvent {
                    time: 1.0,
                    name: "kept".into(),
                    value: None,
                }],
                ..Timeline::default()
            }),
        };
        scene.objects = [
            (
                "director",
                None,
                vec![timeline(&["door", "handle", "lift"])],
            ),
            ("door", None, vec![timeline(&["lift"])]),
            ("handle", Some("door"), Vec::new()),
            ("lift", None, Vec::new()),
        ]
        .into_iter()
        .map(|(id, parent, components)| ObjectNode {
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_owned),
            transform: Transform::default(),
            components,
            ..template.clone()
        })
        .collect();
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        // The door goes with its child and its own Timeline.
        assert_eq!(session.remove_subtrees(0, &["door"]).unwrap(), 1);
        let after = session.scene().clone();
        let ids: Vec<_> = after
            .objects
            .iter()
            .map(|object| object.id.as_str())
            .collect();
        assert_eq!(ids, ["director", "lift"]);
        let Component::Timeline(left) = &after.objects[0].components[0].kind else {
            panic!("the Director keeps its Timeline");
        };
        let targets: Vec<_> = left
            .tracks
            .iter()
            .map(|track| track.target.as_str())
            .collect();
        assert_eq!(
            targets,
            ["lift"],
            "only the tracks for what went are dropped"
        );
        assert_eq!(left.events.len(), 1, "events stay");
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene, "one Undo restores everything");
        session.redo(2).unwrap();
        assert_eq!(session.scene(), &after);
        // An untracked object leaves every Timeline alone.
        session.undo(3).unwrap();
        let mut plain = ComponentSession::new(scene.clone()).unwrap();
        plain.remove_subtrees(0, &["handle"]).unwrap();
        let Component::Timeline(left) = &plain.scene().objects[0].components[0].kind else {
            panic!();
        };
        assert_eq!(left.tracks.len(), 2);
    }

    #[test]
    fn deleting_a_bound_object_clears_its_timeline_binding_in_one_step() {
        use crate::component_scene::ComponentInstance;
        use crate::timeline::Timeline;
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let template = scene.objects[0].clone();
        let director = ComponentInstance {
            id: "director-timeline".into(),
            enabled: true,
            kind: Component::Timeline(Timeline {
                sequence: "timeline-gate".into(),
                bindings: [("Door", "gate"), ("Lamp", "lamp")]
                    .into_iter()
                    .map(|(slot, object)| (slot.to_owned(), object.to_owned()))
                    .collect(),
                ..Timeline::default()
            }),
        };
        scene.objects = [
            ("director", vec![director]),
            ("gate", Vec::new()),
            ("lamp", Vec::new()),
        ]
        .into_iter()
        .map(|(id, components)| ObjectNode {
            id: id.into(),
            name: id.into(),
            parent: None,
            transform: Transform::default(),
            components,
            ..template.clone()
        })
        .collect();
        scene.gameplay_camera = None;
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        session.remove_subtrees(0, &["gate"]).unwrap();
        let Component::Timeline(left) = &session.scene().objects[0].components[0].kind else {
            panic!("the Director keeps its Timeline");
        };
        assert_eq!(
            left.bindings.keys().collect::<Vec<_>>(),
            ["Lamp"],
            "the slot bound to the deleted object is cleared"
        );
        assert_eq!(left.sequence, "timeline-gate");
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene, "one Undo restores the binding");
    }

    #[test]
    fn guarded_session_saves_reopens_and_restores_savepoint() {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let parent = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "root".into(),
            name: "Root".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [2.0, 1.0, 0.0],
                scale: [2.0; 3],
                ..Transform::default()
            },
            components: Vec::new(),
        };
        assert_eq!(session.put_object(0, parent.clone()).unwrap(), 1);
        let world = session.scene().world_matrices().unwrap()[0];
        assert!(matches!(
            session.reparent(0, "left", Some("root")),
            Err(SceneError::StaleRevision { .. })
        ));
        assert_eq!(session.reparent(1, "left", Some("root")).unwrap(), 2);
        assert!(close(world, session.scene().world_matrices().unwrap()[0]));

        assert!(session.reparent(2, "root", Some("left")).is_err());
        assert!(session.remove_object(2, "root").is_err());
        assert_eq!(session.revision(), 2);
        session.save(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        assert!(!session.is_dirty());

        assert_eq!(session.undo(2).unwrap(), 3);
        assert!(session.is_dirty());
        assert_eq!(session.scene().objects[0].parent, None);
        assert_eq!(session.redo(3).unwrap(), 4);
        assert!(!session.is_dirty());
        session.save(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        let mut reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(reopened.scene(), session.scene());
        assert!(!reopened.is_dirty());
        assert!(matches!(reopened.undo(0), Err(SceneError::NoUndo)));

        let mut changed = saved;
        changed.push(b' ');
        std::fs::write(&path, &changed).unwrap();
        assert!(matches!(reopened.save(&path), Err(SceneError::Conflict)));
        assert_eq!(std::fs::read(&path).unwrap(), changed);
    }

    #[test]
    fn portable_canopy_scene_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Canopy Étage");
        std::fs::create_dir(&project).unwrap();
        let path = project.join("Fougère Ledge.scene.json");
        std::fs::write(
            &path,
            include_bytes!("../../../examples/rot-platformer/level-1.scene.json"),
        )
        .unwrap();
        let mut session = ComponentSession::open(&path).unwrap();
        let original = session
            .scene()
            .objects
            .iter()
            .find(|object| object.name == "Fern Ledge")
            .unwrap()
            .clone();
        let mut moved = original.clone();
        moved.transform.translation[0] += 1.0;
        let ledge = |session: &ComponentSession| {
            session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == original.id)
                .unwrap()
                .transform
                .clone()
        };
        session
            .put_object(session.revision(), moved.clone())
            .unwrap();
        assert!(session.is_dirty());
        session.undo(session.revision()).unwrap();
        assert_eq!(ledge(&session), original.transform);
        assert!(!session.is_dirty());
        session.redo(session.revision()).unwrap();
        assert_eq!(ledge(&session), moved.transform);
        assert!(session.is_dirty());

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
            let previous = std::fs::read(&path).unwrap();
            // The other handle permits the digest read but withholds
            // FILE_SHARE_DELETE, so the final replacement must fail.
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(SHARE_READ_WRITE)
                .open(&path)
                .unwrap();
            let revision = session.revision();
            let failure = session.save(&path).unwrap_err();
            assert!(
                matches!(
                    failure,
                    SceneError::Io(ref error) if matches!(error.raw_os_error(), Some(5 | 32))
                ),
                "{failure:?}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), previous);
            assert_eq!(
                ledge(&ComponentSession::open(&path).unwrap()),
                original.transform
            );
            assert_eq!(session.revision(), revision);
            assert!(session.is_dirty());
            session.undo(session.revision()).unwrap();
            assert_eq!(ledge(&session), original.transform);
            session.redo(session.revision()).unwrap();
            assert_eq!(ledge(&session), moved.transform);
            drop(held);
        }

        session.save(&path).unwrap();
        assert!(!session.is_dirty());
        let save_as = project.join("Copie Fougère.scene.json");
        session.save(&save_as).unwrap();
        drop(session);
        for destination in [&path, &save_as] {
            let reopened = ComponentSession::open(destination).unwrap();
            assert_eq!(ledge(&reopened), moved.transform);
            assert!(!reopened.is_dirty());
        }
    }

    #[test]
    fn grouped_edits_admit_the_final_hierarchy_and_restore_order() {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let root = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "root".into(),
            name: "Root".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: Vec::new(),
        };
        let mut left = scene.objects[0].clone();
        left.parent = Some(root.id.clone());
        let mut right = scene.objects[2].clone();
        right.parent = Some(root.id.clone());
        assert!(session
            .put_objects(0, vec![left.clone(), right.clone()])
            .is_err());
        assert_eq!(session.scene(), &scene);
        assert_eq!(session.revision(), 0);
        assert!(matches!(session.undo(0), Err(SceneError::NoUndo)));

        assert_eq!(session.put_objects(0, vec![left, right, root]).unwrap(), 1);
        let grouped = session.scene().clone();
        assert_eq!(session.undo(1).unwrap(), 2);
        assert_eq!(session.scene(), &scene);
        assert_eq!(session.redo(2).unwrap(), 3);
        assert_eq!(session.scene(), &grouped);

        assert_eq!(session.remove_subtree(3, "root").unwrap(), 4);
        assert_eq!(session.scene().objects, [scene.objects[1].clone()]);
        assert_eq!(session.undo(4).unwrap(), 5);
        assert_eq!(session.scene(), &grouped);
        assert_eq!(session.redo(5).unwrap(), 6);
        assert_eq!(session.scene().objects, [scene.objects[1].clone()]);
    }

    #[test]
    fn upgrade_replaces_only_supported_unchanged_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.json");
        let mut legacy = Session::new(Scene::demo()).unwrap();
        legacy.save(&path).unwrap();

        let expected = ComponentScene::from_legacy(&legacy).unwrap();
        let session = ComponentSession::upgrade_legacy(&path).unwrap();
        assert_eq!(session.scene(), &expected);
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &expected);

        let current = std::fs::read(&path).unwrap();
        let newer = String::from_utf8(current.clone())
            .unwrap()
            .replace("\"format_version\": 23", "\"format_version\": 24");
        for unsupported in [&current[..], newer.as_bytes(), b"{"] {
            std::fs::write(&path, unsupported).unwrap();
            assert!(ComponentSession::upgrade_legacy(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), unsupported);
        }
    }

    #[test]
    fn world_preserving_move_rejects_shear() {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        let parent = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "root".into(),
            name: "Root".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                rotation: [0.0, 0.0, 0.7],
                scale: [2.0, 1.0, 1.0],
                ..Transform::default()
            },
            components: Vec::new(),
        };
        session.put_object(0, parent).unwrap();
        assert!(session.reparent(1, "left", Some("root")).is_err());
        assert_eq!(session.revision(), 1);
        assert_eq!(session.scene().objects[0].parent, None);
    }

    #[test]
    fn refresh_material_updates_referenced_material_preserving_undo() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let initial = OpaqueMaterial {
            name: Some("Steel".into()),
            tint: [0.5, 0.5, 0.5],
            ..OpaqueMaterial::default()
        };
        scene
            .materials
            .insert("material-steel".into(), initial.clone());
        let mut session = ComponentSession::new(scene).unwrap();
        assert_eq!(
            session
                .refresh_material(0, "unreferenced", initial.clone())
                .unwrap(),
            0
        );
        assert_eq!(
            session
                .refresh_material(0, "material-steel", initial.clone())
                .unwrap(),
            0
        );
        let updated = OpaqueMaterial {
            tint: [0.8, 0.2, 0.2],
            ..initial.clone()
        };
        assert_eq!(
            session
                .refresh_material(0, "material-steel", updated.clone())
                .unwrap(),
            1
        );
        assert_eq!(session.scene().materials["material-steel"], updated);
        assert!(session.is_dirty());
        assert_eq!(session.undo(1).unwrap(), 2);
        assert_eq!(session.scene().materials["material-steel"], initial);
    }

    #[test]
    fn a_parent_material_edit_refreshes_its_instances_in_one_undo_step() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let parent = OpaqueMaterial {
            name: Some("Metal".into()),
            metallic: 0.5,
            ..OpaqueMaterial::default()
        };
        let red = OpaqueMaterial {
            name: Some("Red".into()),
            tint: [0.8, 0.1, 0.1],
            ..parent.clone()
        };
        scene.materials.insert("metal".into(), parent.clone());
        scene.materials.insert("red".into(), red.clone());
        let mut session = ComponentSession::new(scene).unwrap();
        let edit = ProjectMaterialEdit {
            asset: "metal".into(),
            path: "Assets/Metal.material.json".into(),
            before: Arc::from(&b"before"[..]),
            after: Arc::from(&b"after"[..]),
        };
        let shiny = OpaqueMaterial {
            metallic: 0.9,
            ..parent.clone()
        };
        let shiny_red = OpaqueMaterial {
            metallic: 0.9,
            ..red.clone()
        };
        // A dependent not in the scene is ignored.
        let dependents = BTreeMap::from([
            ("red".to_owned(), shiny_red.clone()),
            ("blue".to_owned(), shiny.clone()),
        ]);
        let next = session
            .set_project_material(0, shiny.clone(), dependents, edit, || Ok(()))
            .unwrap();
        assert_eq!(next, 1);
        assert_eq!(session.scene().materials["metal"], shiny);
        assert_eq!(session.scene().materials["red"], shiny_red);
        assert!(!session.scene().materials.contains_key("blue"));
        let mut published = 0;
        session
            .move_history_with_project(1, true, no_prefab_publisher, |_| {
                published += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(published, 1, "one step restores the file");
        assert_eq!(session.scene().materials["metal"], parent);
        assert_eq!(session.scene().materials["red"], red);
        assert!(session.undo(2).is_err(), "nothing else to undo");
    }

    #[test]
    fn duplicating_a_look_at_camera_with_its_target_aims_the_copy_at_the_copy() {
        use crate::component_scene::{CameraLookAt, ComponentInstance, TransformLens};
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("shot")).unwrap()).unwrap();
        for id in ["turret", "cart"] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: id.into(),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: Vec::new(),
            });
        }
        let mut view = CameraView::transform_perspective(60.);
        if let CameraView::Transform(lens) = &mut view {
            *lens.look_at_mut() = Some(CameraLookAt::new("cart".into()));
        }
        scene.objects[0].components.push(ComponentInstance {
            id: "turret-camera".into(),
            enabled: true,
            kind: Component::Camera {
                view,
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        });
        let target = |session: &ComponentSession, id: &str| {
            let object = session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == id)
                .unwrap();
            match &object.components[0].kind {
                Component::Camera {
                    view: CameraView::Transform(TransformLens::Perspective(lens)),
                    ..
                } => lens.look_at.as_ref().unwrap().target.clone(),
                _ => panic!("a Transform camera"),
            }
        };
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let both = session.duplicate_selection(0, &["turret", "cart"]).unwrap();
        assert_eq!(
            target(&session, &both.object_ids["turret"]),
            both.object_ids["cart"]
        );
        let alone = session.duplicate_selection(1, &["turret"]).unwrap();
        assert_eq!(target(&session, &alone.object_ids["turret"]), "cart");
        // Deleting an aimed-at object is refused while a camera aims at it.
        let error = session.remove_subtree(2, "cart").unwrap_err().to_string();
        assert!(error.contains("Look At target cart is missing"), "{error}");
        assert_eq!(session.revision(), 2);

        let mut missing = scene;
        missing.objects.retain(|object| object.id != "cart");
        let Err(error) = ComponentSession::new(missing) else {
            panic!("a missing Look At target is refused")
        };
        let error = error.to_string();
        assert!(error.contains("Look At target cart is missing"), "{error}");
    }
}
