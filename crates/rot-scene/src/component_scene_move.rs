//! Move objects from one open scene to another as one step in both.
//!
//! The plan is made first and changes nothing: it lists the references that
//! would cross between the scenes. Undo of a move runs in both scenes or in
//! neither. A session refuses to undo its half alone unless the other scene
//! went away without the move ([`ComponentSession::end_move`]).
use super::{no_prefab_publisher, visit, ComponentSession, Named, SceneChange};
use crate::camera_output::{CameraOutput, RenderTextureName};
use crate::component_scene::references::Gone;
use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use crate::hierarchy::{close, Pose};
use crate::timeline_property::component_type;
use crate::{SceneError, Transform};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
#[path = "component_scene_move_tests.rs"]
mod tests;

/// The half of a move one scene holds.
#[derive(Clone, Copy, Debug)]
pub(super) struct MoveHalf {
    id: u64,
    /// The other scene went away and its file is as before the move.
    alone: bool,
}

/// Something that names an object of the other scene, and is emptied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Crossing {
    Field {
        /// What the object holding the field is called.
        object: String,
        /// The component's ID in the scene the objects leave.
        component: String,
        /// Empty for a Timeline, which loses its tracks and entries.
        field: String,
        /// The object moves; otherwise it stays.
        moves: bool,
    },
    /// The scene's gameplay camera moves away.
    GameCamera { object: String },
    /// The material shows the picture of a camera in the other scene.
    RenderTexture { material: String },
}

/// A move ready to be made, for exactly the scenes it was planned with.
pub struct SceneMove {
    revisions: [u64; 2],
    leave: Vec<SceneChange>,
    arrive: Vec<SceneChange>,
    /// The moved top objects by their IDs in the scene they move to.
    pub roots: Vec<String>,
    /// How many objects move, children included.
    pub objects: usize,
    pub crossing: Vec<Crossing>,
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

/// The scene material a component draws with, to read or rewrite.
fn material_of(kind: &mut Component) -> Option<&mut String> {
    match kind {
        Component::MeshRenderer { material, .. } => material.as_mut(),
        Component::Foliage(foliage) => foliage.material.as_mut(),
        _ => None,
    }
}

/// The scene script source a component runs, to read or rewrite.
fn source_of(kind: &mut Component) -> Option<&mut String> {
    match kind {
        Component::Script {
            binding,
            source_kind: None,
            ..
        } => Some(&mut binding.source_id),
        _ => None,
    }
}

/// Every ID `scene` uses or names.
fn used_ids(scene: &ComponentScene) -> HashSet<&str> {
    let mut used = HashSet::new();
    for object in &scene.objects {
        used.insert(object.id.as_str());
        for component in &object.components {
            used.insert(component.id.as_str());
            if let Component::Script { binding, .. } = &component.kind {
                // A script may name an object that is not there. Moving one
                // in must not give that name a meaning.
                used.extend(binding.properties.values().flat_map(|v| v.object_ids()));
            }
        }
    }
    for part in scene
        .prefabs
        .values()
        .flat_map(|link| link.removed_objects.values())
        .flat_map(BTreeMap::values)
    {
        used.insert(part.object.as_str());
        used.extend(part.components.values().map(String::as_str));
    }
    used
}

/// New names for the IDs that are taken where they go.
#[derive(Default)]
struct Renamed(HashMap<String, String>);

impl Renamed {
    fn apply(&self, id: &mut String) {
        if let Some(new) = self.0.get(id.as_str()) {
            id.clone_from(new);
        }
    }

    fn get(&self, id: &str) -> String {
        self.0.get(id).cloned().unwrap_or_else(|| id.to_owned())
    }

    fn set(&self, ids: &BTreeSet<String>) -> BTreeSet<String> {
        ids.iter().map(|id| self.get(id)).collect()
    }
}

/// Take `component`'s references to what is gone out of it, and list them.
fn release(
    gone: &Gone,
    object: &ObjectNode,
    component: &mut ComponentInstance,
    moves: bool,
    name: &dyn Fn(&str) -> String,
    crossing: &mut Vec<Crossing>,
) -> Result<bool, SceneError> {
    let names = gone.named_by(component);
    let Some(first) = names.first() else {
        return Ok(false);
    };
    let kind = component_type(&component.kind);
    for cleared in gone.clear_component(component)? {
        if cleared.fallback.is_some() {
            return Err(invalid(format!(
                "{}'s {} needs {}. Move both, or change it first.",
                object.name,
                kind.replace('_', " "),
                name(first)
            )));
        }
        crossing.push(Crossing::Field {
            object: object.name.clone(),
            component: component.id.clone(),
            field: cleared.field,
            moves,
        });
    }
    Ok(true)
}

/// Plan the move of `ids`, with their children, from `from` to the top of
/// `to`. `shared_material` tells whether a material ID names a project
/// file: both scenes then hold a copy of the same material.
pub fn plan_scene_move(
    from: &ComponentSession,
    to: &ComponentSession,
    ids: &[&str],
    shared_material: &dyn Fn(&str) -> bool,
) -> Result<SceneMove, SceneError> {
    if from.prefab_root.is_some() || to.prefab_root.is_some() {
        return Err(invalid("Finish editing the prefab first."));
    }
    let scene = &*from.scene;
    let target = &*to.scene;
    let roots = from.selection_roots(ids)?;
    if roots.is_empty() {
        return Err(invalid("Select an object to move."));
    }
    let hierarchy = super::ObjectHierarchy::build(&scene.objects)?;
    let mut moves = vec![false; scene.objects.len()];
    for &index in &roots {
        moves[index] = true;
    }
    for &index in &hierarchy.order {
        moves[index] |= hierarchy.parents[index].is_some_and(|parent| moves[parent]);
    }
    let going = || {
        scene
            .objects
            .iter()
            .zip(&moves)
            .filter_map(|(object, &moves)| moves.then_some(object))
    };
    let going_ids: HashSet<&str> = going().map(|object| object.id.as_str()).collect();
    let going_parts: HashSet<&str> = going()
        .flat_map(|object| &object.components)
        .map(|component| component.id.as_str())
        .collect();
    for (root, link) in &scene.prefabs {
        if going_ids.contains(root.as_str()) {
            continue;
        }
        if let Some(object) =
            going().find(|object| link.parts.values().any(|part| part.object == object.id))
        {
            return Err(invalid(format!(
                "{} is part of a prefab instance. Move the whole instance.",
                object.name
            )));
        }
    }

    // Names for what is taken in the other scene.
    let taken = used_ids(target);
    let mut own: Vec<&str> = Vec::new();
    for object in going() {
        own.push(&object.id);
        own.extend(object.components.iter().map(|item| item.id.as_str()));
    }
    for link in going().filter_map(|object| scene.prefabs.get(&object.id)) {
        for part in link.removed_objects.values().flat_map(BTreeMap::values) {
            own.push(&part.object);
            own.extend(part.components.values().map(String::as_str));
        }
    }
    let own_set: HashSet<&str> = own.iter().copied().collect();
    let mut fresh = (1_u64..)
        .map(|n| format!("moved-{n}"))
        .filter(|id| !taken.contains(id.as_str()) && !own_set.contains(id.as_str()));
    let mut renamed = Renamed::default();
    for id in own {
        if taken.contains(id) && !renamed.0.contains_key(id) {
            let new = fresh.next().expect("finite scene IDs");
            renamed.0.insert(id.to_owned(), new);
        }
    }

    // References, both ways.
    let mut crossing = Vec::new();
    let name = |scene: &ComponentScene, id: &str| {
        scene
            .objects
            .iter()
            .find(|object| object.id == id || object.components.iter().any(|item| item.id == id))
            .map_or_else(|| id.to_owned(), |object| object.name.clone())
    };
    let source_ids: HashSet<&str> = scene
        .objects
        .iter()
        .map(|object| object.id.as_str())
        .collect();
    let source_parts: HashSet<&str> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .map(|component| component.id.as_str())
        .collect();
    // A name with nothing behind it stays as it is, unless the other scene
    // would give it a meaning.
    let left = Gone {
        object: &|id| !going_ids.contains(id) && (source_ids.contains(id) || taken.contains(id)),
        component: &|id| {
            !going_parts.contains(id) && (source_parts.contains(id) || taken.contains(id))
        },
        fallback: &|id| id.to_owned(),
    };
    let world = roots
        .iter()
        .any(|&index| scene.objects[index].parent.is_some())
        .then(|| scene.world_matrices())
        .transpose()?;
    let mut arriving: Vec<ObjectNode> = Vec::with_capacity(going_ids.len());
    let mut placed: HashMap<usize, glam::DMat4> = HashMap::new();
    let mut transforms: HashMap<usize, Transform> = HashMap::new();
    if let Some(world) = &world {
        for &index in &roots {
            if scene.objects[index].parent.is_some() {
                let transform = Transform::try_from_affine(world[index])
                    .map_err(|_| SceneError::CannotPreserveWorldTransform)?;
                transforms.insert(index, transform);
            }
        }
        // A small error at the top can grow further down: check every child.
        for &index in &hierarchy.order {
            if !moves[index] {
                continue;
            }
            let local = Pose::from_local(
                transforms
                    .get(&index)
                    .unwrap_or(&scene.objects[index].transform),
            )
            .matrix();
            let matrix = hierarchy.parents[index]
                .and_then(|parent| placed.get(&parent))
                .map_or(local, |parent| *parent * local);
            if !close(world[index], matrix) {
                return Err(SceneError::CannotPreserveWorldTransform);
            }
            placed.insert(index, matrix);
        }
    }
    let mut materials: BTreeSet<String> = BTreeSet::new();
    let mut sources: BTreeSet<String> = BTreeSet::new();
    for (index, object) in scene.objects.iter().enumerate() {
        if !moves[index] {
            continue;
        }
        let mut object = object.clone();
        if roots.contains(&index) {
            object.parent = None;
        }
        if let Some(transform) = transforms.remove(&index) {
            object.transform = transform;
        }
        let holder = object.clone();
        for component in &mut object.components {
            release(
                &left,
                &holder,
                component,
                true,
                &|id| name(scene, id),
                &mut crossing,
            )?;
            materials.extend(material_of(&mut component.kind).cloned());
            sources.extend(source_of(&mut component.kind).cloned());
        }
        arriving.push(object);
    }
    let gone = Gone {
        object: &|id| going_ids.contains(id),
        component: &|id| going_parts.contains(id),
        fallback: &|id| id.to_owned(),
    };
    let mut leave = Vec::new();
    for (index, object) in scene.objects.iter().enumerate() {
        if moves[index] {
            continue;
        }
        let mut copy: Option<ObjectNode> = None;
        for (at, component) in object.components.iter().enumerate() {
            if gone.named_by(component).is_empty() {
                continue;
            }
            let copy = copy.get_or_insert_with(|| object.clone());
            release(
                &gone,
                object,
                &mut copy.components[at],
                false,
                &|id| name(scene, id),
                &mut crossing,
            )?;
        }
        leave.extend(copy.map(|object| SceneChange::Replace { index, object }));
    }
    if let Some(camera) = scene
        .gameplay_camera
        .as_deref()
        .filter(|id| going_parts.contains(id))
    {
        crossing.push(Crossing::GameCamera {
            object: name(scene, camera),
        });
    }

    // What the moved objects draw with and run goes along.
    let links: Vec<_> = going()
        .filter_map(|object| Some((&object.id, scene.prefabs.get(&object.id)?)))
        .collect();
    for (_, link) in &links {
        materials.extend(link.materials.values().cloned());
        materials.extend(
            link.parts
                .values()
                .flat_map(|part| part.material_overrides.values().cloned()),
        );
        sources.extend(link.sources.values().cloned());
    }
    let pictures = |object: &ObjectNode| -> Vec<RenderTextureName> {
        object
            .components
            .iter()
            .filter_map(|component| match &component.kind {
                Component::Camera {
                    output: Some(CameraOutput::Texture { name, .. }),
                    ..
                } => Some(name.clone()),
                _ => None,
            })
            .collect()
    };
    let moved_pictures: BTreeSet<RenderTextureName> = going().flat_map(pictures).collect();
    let mut arrive = Vec::new();
    let mut new_materials = Renamed::default();
    for id in &materials {
        let Some(material) = scene.materials.get(id) else {
            return Err(invalid(format!("Material {id} is missing.")));
        };
        let mut material = material.clone();
        let shows = material.base_color_render_texture.as_ref();
        if shows.is_some_and(|name| !moved_pictures.contains(name)) {
            material.base_color_render_texture = None;
            crossing.push(Crossing::RenderTexture {
                material: material.name.clone().unwrap_or_else(|| id.clone()),
            });
        }
        if let Some(there) = target.materials.get(id) {
            if there == &material || shared_material(id) {
                continue;
            }
            let new = (1_u64..)
                .map(|n| format!("moved-material-{n}"))
                .find(|new| {
                    !target.materials.contains_key(new)
                        && !scene.materials.contains_key(new)
                        && !new_materials.0.values().any(|made| made == new)
                })
                .expect("finite scene IDs");
            new_materials.0.insert(id.clone(), new);
        }
        arrive.push(SceneChange::Material {
            id: new_materials.get(id),
            value: Some(Box::new(material)),
        });
    }
    let mut new_sources = Renamed::default();
    for id in &sources {
        let Some(source) = scene.sources.get(id) else {
            return Err(invalid(format!("Script source {id} is missing.")));
        };
        if let Some(there) = target.sources.get(id) {
            if there == source {
                continue;
            }
            let new = (1_u64..)
                .map(|n| format!("moved-source-{n}"))
                .find(|new| {
                    !target.sources.contains_key(new)
                        && !scene.sources.contains_key(new)
                        && !new_sources.0.values().any(|made| made == new)
                })
                .expect("finite scene IDs");
            new_sources.0.insert(id.clone(), new);
        }
        arrive.push(SceneChange::Source {
            id: new_sources.get(id),
            value: Some(source.clone()),
        });
    }
    // A material that stays cannot show a camera that left.
    let mut staying: HashSet<String> = HashSet::new();
    for (object, &moves) in scene.objects.iter().zip(&moves) {
        if !moves {
            for component in &object.components {
                staying.extend(material_of(&mut component.kind.clone()).cloned());
            }
        }
    }
    for (id, material) in &scene.materials {
        let shows = material.base_color_render_texture.as_ref();
        if shows.is_some_and(|name| moved_pictures.contains(name)) {
            let mut material = material.clone();
            material.base_color_render_texture = None;
            if staying.contains(id) {
                crossing.push(Crossing::RenderTexture {
                    material: material.name.clone().unwrap_or_else(|| id.clone()),
                });
            }
            leave.push(SceneChange::Material {
                id: id.clone(),
                value: Some(Box::new(material)),
            });
        }
    }

    // Give the moved objects their names in the other scene.
    for object in &mut arriving {
        renamed.apply(&mut object.id);
        if let Some(parent) = &mut object.parent {
            renamed.apply(parent);
        }
        for component in &mut object.components {
            renamed.apply(&mut component.id);
            visit(&mut component.kind, &mut |named| match named {
                Named::Object(id) | Named::Component(id) => renamed.apply(id),
            });
            if let Some(id) = material_of(&mut component.kind) {
                new_materials.apply(id);
            }
            if let Some(id) = source_of(&mut component.kind) {
                new_sources.apply(id);
            }
        }
    }
    let live: HashMap<&str, &ObjectNode> = arriving
        .iter()
        .map(|object| (object.id.as_str(), object))
        .collect();
    for (root, link) in links {
        let mut link = link.clone();
        for part in link.parts.values_mut() {
            renamed.apply(&mut part.object);
            part.components
                .values_mut()
                .for_each(|id| renamed.apply(id));
            part.added_components = renamed.set(&part.added_components);
            part.material_overrides
                .values_mut()
                .for_each(|id| new_materials.apply(id));
            if let Some(object) = live.get(part.object.as_str()) {
                part.sync_script_overrides(object);
            }
        }
        for part in link
            .removed_objects
            .values_mut()
            .flat_map(BTreeMap::values_mut)
        {
            renamed.apply(&mut part.object);
            part.components
                .values_mut()
                .for_each(|id| renamed.apply(id));
        }
        link.added_objects = renamed.set(&link.added_objects);
        link.materials
            .values_mut()
            .for_each(|id| new_materials.apply(id));
        link.sources
            .values_mut()
            .for_each(|id| new_sources.apply(id));
        arrive.push(SceneChange::Prefab {
            root: renamed.get(root),
            value: Some(link),
        });
    }
    let top = roots
        .iter()
        .map(|&index| renamed.get(&scene.objects[index].id))
        .collect();
    let objects = arriving.len();
    let end = target.objects.len();
    arrive.push(SceneChange::InsertObjects(
        arriving
            .into_iter()
            .enumerate()
            .map(|(at, object)| (end + at, object))
            .collect(),
    ));
    // An object at the top keeps its folder: one of the same name is used,
    // or made.
    let mut across = super::folders::FoldersAcross::new(scene, target);
    let in_folders: Vec<_> = roots
        .iter()
        .filter_map(|&index| {
            let id = &scene.objects[index].id;
            let folder = across.folder(scene.folders.folder_of(id)?)?;
            Some((renamed.get(id), Some(folder)))
        })
        .collect();
    if !in_folders.is_empty() {
        if across.list != target.folders.list {
            arrive.push(SceneChange::FolderList(across.list));
        }
        arrive.push(SceneChange::InFolder(in_folders));
    }
    leave.push(SceneChange::RemoveObjects(
        moves
            .iter()
            .enumerate()
            .filter_map(|(index, &moves)| moves.then_some(index))
            .collect(),
    ));
    Ok(SceneMove {
        revisions: [from.revision, to.revision],
        leave,
        arrive,
        roots: top,
        objects,
        crossing,
    })
}

static NEXT_MOVE: AtomicU64 = AtomicU64::new(1);

impl SceneMove {
    /// Make the planned move: one Undo step in each scene, or no change in
    /// either. `labels` name the step in the scene left and the one reached.
    pub fn make(
        self,
        from: &mut ComponentSession,
        to: &mut ComponentSession,
        labels: [String; 2],
    ) -> Result<(), SceneError> {
        from.check_revision(self.revisions[0])?;
        to.check_revision(self.revisions[1])?;
        // Keep the other scene's Redo until both halves are in.
        to.hold_redo();
        let arrived = to.commit_with_file(self.arrive, None, no_prefab_publisher);
        let result = arrived.and_then(|_| {
            from.commit(self.leave).map(|_| ()).inspect_err(|_| {
                let back = to.undo(to.revision);
                debug_assert!(back.is_ok(), "a step without files undoes");
            })
        });
        to.release_redo();
        result?;
        let half = MoveHalf {
            id: NEXT_MOVE.fetch_add(1, Ordering::Relaxed),
            alone: false,
        };
        for (session, label) in [from, to].into_iter().zip(labels) {
            let entry = session.undo.last_mut().expect("the step just made");
            entry.moved = Some(half);
            entry.label = Some(label);
        }
        Ok(())
    }
}

/// Where a move's step is in a scene's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveStep {
    /// The next Undo.
    NextUndo,
    /// The next Redo.
    NextRedo,
    /// Later steps are in the way.
    Buried,
    /// A prefab refresh ended this scene's Undo steps.
    Ended,
}

impl ComponentSession {
    /// The move the next Undo or Redo is half of. `None` for any other step
    /// and for a move this scene may undo alone.
    pub fn pending_move(&self, undo: bool) -> Option<u64> {
        let history = if undo { &self.undo } else { &self.redo };
        let half = history.last()?.moved?;
        (!(undo && half.alone)).then_some(half.id)
    }

    pub fn move_step(&self, id: u64) -> Option<MoveStep> {
        if self.pending_move(true) == Some(id) {
            Some(MoveStep::NextUndo)
        } else if self.pending_move(false) == Some(id) {
            Some(MoveStep::NextRedo)
        } else if self.moves().any(|half| half.id == id) {
            Some(MoveStep::Buried)
        } else {
            self.ended_moves
                .iter()
                .any(|(ended, _)| *ended == id)
                .then_some(MoveStep::Ended)
        }
    }

    /// The Undo steps are about to end, but what they moved stays: another
    /// scene must still learn whether this scene's file has it.
    pub(super) fn remember_moves(&mut self) {
        let done = self
            .undo
            .iter()
            .filter_map(|entry| Some((entry.moved?.id, entry.creation_revision)));
        self.ended_moves.extend(done);
    }

    fn moves(&self) -> impl Iterator<Item = MoveHalf> + '_ {
        self.history_entries().filter_map(|entry| entry.moved)
    }

    /// The moves this scene holds a half of, and whether its file has them.
    /// A state is named by the revision that made it, and a step stays in the
    /// history only below what was made after it: the file has a step when
    /// the state it was saved in is not older than the step.
    pub fn saved_moves(&self) -> Vec<(u64, bool)> {
        self.history_entries()
            .filter_map(|entry| Some((entry.moved?.id, entry.creation_revision)))
            .chain(self.ended_moves.iter().copied())
            .map(|(id, step)| (id, self.saved_state.is_some_and(|saved| saved >= step)))
            .collect()
    }

    /// The moves in or out since the scene was saved.
    pub fn unsaved_moves(&self) -> Vec<u64> {
        self.undo
            .iter()
            .filter_map(|entry| Some((entry.moved?.id, entry.creation_revision)))
            .chain(self.ended_moves.iter().copied())
            .filter(|(_, step)| self.saved_state.is_none_or(|saved| saved < *step))
            .map(|(id, _)| id)
            .collect()
    }

    /// The other scene of move `id` closed. With `alone`, its file is as it
    /// was before the move, so this scene may take its half back by itself.
    pub fn end_move(&mut self, id: u64, alone: bool) {
        for entry in self.undo.iter_mut().chain(&mut self.redo) {
            if let Some(half) = entry.moved.as_mut().filter(|half| half.id == id) {
                half.alone = alone;
            }
        }
    }

    /// Refuse to take back or make again one half of a move.
    pub(super) fn check_move(&self, undo: bool) -> Result<(), SceneError> {
        match self.pending_move(undo) {
            None => Ok(()),
            Some(_) => Err(invalid(
                "This step moved objects between two scenes. Undo it in the editor.",
            )),
        }
    }
}

/// Undo or Redo a move in both scenes. Each must have it as its next step.
pub fn step_scene_move(
    one: &mut ComponentSession,
    other: &mut ComponentSession,
    undo: bool,
) -> Result<(), SceneError> {
    let id = one.pending_move(undo);
    if id.is_none() || other.pending_move(undo) != id {
        return Err(invalid("The other scene was changed since the move."));
    }
    one.revision
        .checked_add(1)
        .and(other.revision.checked_add(1))
        .ok_or(SceneError::RevisionOverflow)?;
    for session in [one, other] {
        // A move writes no file: nothing in its step can fail.
        session.step_history(
            undo,
            |_| unreachable!("a move has no prefab file"),
            |_| unreachable!("a move has no project file"),
        )?;
    }
    Ok(())
}
