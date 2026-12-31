//! Objects a game keeps across a scene change: `host.keep`, `host.release`,
//! `host.is_kept` and the Keep Across Scenes component.
//!
//! At a scene change the host takes [`Runtime::kept_objects`] from the
//! running scene: each kept object with its children, its components as they
//! are at that tick, a kept root's pose in world space, Rigid Body velocities
//! and the scripts, modules, materials and baked prefabs they use. Before the
//! destination starts the host merges them with [`KeptObjects::carry_into`]
//! and starts it with [`crate::SceneSession::with_kept`]. Scripts start again
//! in the destination's new Lua VM; their properties are what the scene held.
use crate::lua_component::{current_callback, push_script_log, ObjectHandle};
use crate::source_audio::{BeatState, SourceStates};
use crate::{Runtime, ScriptLogLevel};
use mlua::{AnyUserData, Lua, Table, Value};
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_scene::{
    Component, ComponentScene, ObjectNode, RuntimePrefab, ScriptFile,
};
use rot_scene::{BehaviorSource, BindingTarget, OpaqueMaterial, Transform};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// What a scene marks to keep, committed with the tick.
#[derive(Clone, Debug, Default)]
pub(super) struct KeptMarks {
    /// Objects marked by Keep Across Scenes, `host.keep`, or because they
    /// arrived kept. Their children go with them.
    pub(super) marked: Arc<BTreeSet<String>>,
    /// Every object that arrived kept in this scene, roots and children.
    pub(super) arrived: Arc<BTreeSet<String>>,
    /// What arrived scripts carried, by Script component ID (`host.carried`).
    pub(super) carried: crate::carried::CarriedData,
}

impl KeptMarks {
    /// Start a scene: what arrived stays kept, and objects with an enabled
    /// Keep Across Scenes component are marked.
    pub(super) fn new(scene: &ComponentScene, arrival: Option<&KeptArrival>) -> Self {
        let mut marked = BTreeSet::new();
        let mut arrived = BTreeSet::new();
        let mut carried = crate::carried::CarriedData::default();
        if let Some(arrival) = arrival {
            marked.extend(arrival.roots.iter().cloned());
            arrived.extend(arrival.objects.iter().cloned());
            carried = Arc::clone(&arrival.carried);
        }
        for object in &scene.objects {
            if object.components.iter().any(|component| {
                component.enabled && matches!(component.kind, Component::KeepAcrossScenes)
            }) {
                marked.insert(object.id.clone());
            }
        }
        Self {
            marked: Arc::new(marked),
            arrived: Arc::new(arrived),
            carried,
        }
    }

    /// Apply `host.keep` (true) and `host.release` (false) from one pass.
    pub(super) fn commit(&mut self, changes: BTreeMap<String, bool>) {
        if changes.is_empty() {
            return;
        }
        let marked = Arc::make_mut(&mut self.marked);
        for (id, keep) in changes {
            if keep {
                marked.insert(id);
            } else {
                marked.remove(&id);
            }
        }
    }
}

/// What arrived kept, handed to the destination's runtime through its
/// [`crate::SceneSession`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptArrival {
    roots: BTreeSet<String>,
    objects: BTreeSet<String>,
    /// Rigid Body velocities by component ID: linear, then angular.
    pub(super) velocities: BTreeMap<String, ([f32; 3], [f32; 3])>,
    /// What each kept script's `on_carry` returned, by component ID.
    pub(super) carried: crate::carried::CarriedData,
    /// Kept Audio Sources' playback, by component ID.
    pub(super) audio: Arc<SourceStates>,
    /// The beat clock, when a kept source uses it.
    pub(super) beat: BeatState,
<<<<<<< HEAD
    /// Script source IDs that changed on the way: the new one, then the one
    /// in the scene they left.
    pub(super) renamed: BTreeMap<String, String>,
||||||| dc7681ef2
=======
    /// What the scene has only because the objects brought it, and they only
    /// by its address.
    pub(super) joined: crate::addressed::Joined,
>>>>>>> 9566a567e688f04375435bc1aabaa405bfca09d5
}

impl KeptArrival {
    /// Every object that arrived, roots and children.
    pub fn objects(&self) -> &BTreeSet<String> {
        &self.objects
    }
}

/// Kept objects taken from a running scene at a change, by value.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptObjects {
    /// The scene they leave, for messages.
    source: String,
    /// Kept objects in the source scene's order. A root has no parent and
    /// its world pose.
    objects: Vec<ObjectNode>,
    roots: BTreeSet<String>,
    velocities: BTreeMap<String, ([f32; 3], [f32; 3])>,
    sources: BTreeMap<String, BehaviorSource>,
    script_files: BTreeMap<String, ScriptFile>,
    script_modules: BTreeMap<String, ScriptFile>,
    materials: BTreeMap<String, OpaqueMaterial>,
    runtime_prefabs: BTreeMap<String, RuntimePrefab>,
    /// What each kept script's `on_carry` returned, by component ID.
    carried: crate::carried::CarriedData,
    /// Kept Audio Sources' playback at the last committed tick, by
    /// component ID: transport, seconds, variation, fade and volume.
    audio: Arc<SourceStates>,
    /// The beat clock, when a kept source uses it.
    beat: BeatState,
    /// Of the materials and prefabs, those that were there only by address.
    joined: Arc<crate::addressed::Joined>,
}

impl KeptObjects {
    /// The kept objects, roots and children, in the source scene's order.
    pub fn objects(&self) -> &[ObjectNode] {
        &self.objects
    }

    /// Merge the kept objects into `destination` before it starts.
    ///
    /// A destination object with the ID of a kept root is not created, nor
    /// are its children, so returning to the scene that first held the
    /// object makes no second copy. A kept child with the ID of another
    /// destination object, or a component ID both use, refuses the change
    /// with both names; `destination` is then unchanged.
    pub fn carry_into(&self, destination: &mut ComponentScene) -> Result<KeptArrival, String> {
        let kept: HashSet<&str> = self.objects.iter().map(|o| o.id.as_str()).collect();
        let index: HashMap<&str, usize> = destination
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        let mut children = vec![Vec::new(); destination.objects.len()];
        for (child, object) in destination.objects.iter().enumerate() {
            if let Some(&parent) = object.parent.as_deref().and_then(|id| index.get(id)) {
                children[parent].push(child);
            }
        }
        let mut dropped = vec![false; destination.objects.len()];
        for root in &self.roots {
            let Some(&start) = index.get(root.as_str()) else {
                continue;
            };
            let mut stack = vec![start];
            while let Some(at) = stack.pop() {
                if !std::mem::replace(&mut dropped[at], true) {
                    stack.extend(&children[at]);
                }
            }
        }
        let name_of = |id: &str| -> String {
            self.objects
                .iter()
                .find(|object| object.id == id)
                .map_or_else(|| id.to_owned(), |object| object.name.clone())
        };
        for (at, object) in destination.objects.iter().enumerate() {
            if !dropped[at] && kept.contains(object.id.as_str()) {
                return Err(format!(
                    "Kept object \"{}\" from {} has the ID {:?} of \"{}\" in {}. Rename one of them.",
                    name_of(&object.id),
                    self.source,
                    object.id,
                    object.name,
                    destination.id
                ));
            }
        }
        let kept_components: HashMap<&str, &str> = self
            .objects
            .iter()
            .flat_map(|object| {
                object
                    .components
                    .iter()
                    .map(move |component| (component.id.as_str(), object.name.as_str()))
            })
            .collect();
        for (at, object) in destination.objects.iter().enumerate() {
            if dropped[at] {
                continue;
            }
            for component in &object.components {
                if let Some(kept_name) = kept_components.get(component.id.as_str()) {
                    return Err(format!(
                        "Kept object \"{kept_name}\" from {} and \"{}\" in {} both have a component with the ID {:?}. Rename one of them.",
                        self.source, object.name, destination.id, component.id
                    ));
                }
            }
        }
        let mut merged = destination.clone();
        let mut at = 0;
        merged.objects.retain(|_| {
            at += 1;
            !dropped[at - 1]
        });
        merged
            .prefabs
            .retain(|id, _| index.get(id.as_str()).is_none_or(|&at| !dropped[at]));
        // Script source IDs are per scene (a build names baked files
        // `file-lua-1`, `file-lua-2`, ... in each scene), so a kept script
        // whose ID means another script here takes the matching one or a
        // free ID.
        let mut renamed = BTreeMap::new();
        let mut used: HashSet<String> = merged
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script { binding, .. } => Some(binding.source_id.clone()),
                _ => None,
            })
            .chain(merged.sources.keys().cloned())
            .chain(merged.script_files.keys().cloned())
            .chain(self.sources.keys().cloned())
            .chain(self.script_files.keys().cloned())
            .collect();
        let free = |used: &mut HashSet<String>| {
            let id = (1..)
                .map(|n| format!("file-lua-{n}"))
                .find(|id| !used.contains(id))
                .expect("a free source ID");
            used.insert(id.clone());
            id
        };
        for (id, source) in &self.sources {
            let id = match merged.sources.get(id) {
                Some(same) if same == source => continue,
                None if !merged.script_files.contains_key(id) => id.clone(),
                _ => {
                    let new = merged
                        .sources
                        .iter()
                        .find(|(_, same)| *same == source)
                        .map(|(key, _)| key.clone())
                        .unwrap_or_else(|| free(&mut used));
                    renamed.insert(id.clone(), new.clone());
                    new
                }
            };
            merged.sources.insert(id, source.clone());
        }
        for (id, file) in &self.script_files {
            let id = match merged.script_files.get(id) {
                Some(same) if same == file => continue,
                None if !merged.sources.contains_key(id) => id.clone(),
                _ => {
                    let new = merged
                        .script_files
                        .iter()
                        .find(|(_, same)| *same == file)
                        .map(|(key, _)| key.clone())
                        .unwrap_or_else(|| free(&mut used));
                    renamed.insert(id.clone(), new.clone());
                    new
                }
            };
            merged.script_files.insert(id, file.clone());
        }
        merged
            .objects
            .extend(self.objects.iter().cloned().map(|mut object| {
                for component in &mut object.components {
                    if let Component::Script { binding, .. } = &mut component.kind {
                        if let Some(new) = renamed.get(&binding.source_id) {
                            binding.source_id = new.clone();
                        }
                    }
                }
                object
            }));
        for (id, file) in &self.script_modules {
            merged
                .script_modules
                .entry(id.clone())
                .or_insert_with(|| file.clone());
        }
        for (id, material) in &self.materials {
            merged
                .materials
                .entry(id.clone())
                .or_insert_with(|| material.clone());
        }
        for (id, prefab) in &self.runtime_prefabs {
            merged
                .runtime_prefabs
                .entry(id.clone())
                .or_insert_with(|| prefab.clone());
        }
        merged.validate().map_err(|error| {
            format!(
                "Couldn't add the kept objects from {} to {}: {error}",
                self.source, destination.id
            )
        })?;
        let joined = self.joined.missing_in(destination);
        *destination = merged;
        Ok(KeptArrival {
            joined,
            roots: self.roots.clone(),
            objects: kept.into_iter().map(str::to_owned).collect(),
            velocities: self.velocities.clone(),
            carried: Arc::clone(&self.carried),
            audio: Arc::clone(&self.audio),
            beat: self.beat.clone(),
            renamed: renamed.into_iter().map(|(old, new)| (new, old)).collect(),
        })
    }
}

/// Every object a component refers to, with what refers to it.
fn references(component: &Component) -> Vec<&str> {
    let mut ids = Vec::new();
    match component {
        Component::Script { binding, .. } => {
            if let BindingTarget::Group(id) = &binding.target {
                ids.push(id.as_str());
            }
            for value in binding.properties.values() {
                ids.extend(value.object_ids());
            }
        }
        Component::Camera { view, output, .. } => {
            ids.extend(view.followed_target());
            ids.extend(view.look_at_target());
            ids.extend(view.follow_2d_target());
            ids.extend(view.confine_object());
            if let Some(CameraOutput::Texture {
                excluded_objects, ..
            }) = output
            {
                ids.extend(excluded_objects.iter().map(String::as_str));
            }
        }
        Component::Animator {
            binding,
            root_motion,
            ..
        } => {
            ids.extend(binding.targets.values().map(String::as_str));
            ids.extend(root_motion.as_ref().and_then(|root| root.target.as_deref()));
        }
        Component::Joint {
            connected_body: Some(id),
            ..
        } => ids.push(id.as_str()),
        Component::Skin { joints, .. } => ids.extend(joints.iter().map(String::as_str)),
        Component::TwoBoneIk(ik) => {
            ids.extend(ik.target.as_deref());
            ids.extend(ik.pole.as_deref());
        }
        Component::CameraArea(area) => ids.extend(area.target.as_deref()),
        Component::Vehicle(vehicle) => {
            ids.extend(
                vehicle
                    .wheels
                    .iter()
                    .filter_map(|wheel| wheel.object.as_deref()),
            );
        }
        Component::Timeline(timeline) => ids.extend(timeline.object_ids().map(String::as_str)),
        _ => {}
    }
    ids
}

/// Why a kept set cannot leave its scene, naming both objects: a Net Sync,
/// or a reference to an object or component that stays behind.
fn refusal(scene: &ComponentScene, kept: &[bool], source: &str) -> Option<String> {
    let index: HashMap<&str, usize> = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.as_str(), index))
        .collect();
    let kept_components: HashSet<&str> = scene
        .objects
        .iter()
        .zip(kept)
        .filter(|(_, kept)| **kept)
        .flat_map(|(object, _)| object.components.iter().map(|c| c.id.as_str()))
        .collect();
    for (object, _) in scene.objects.iter().zip(kept).filter(|(_, kept)| **kept) {
        for component in &object.components {
            if matches!(component.kind, Component::NetSync(_)) {
                return Some(format!(
                    "Kept object \"{}\" has a Net Sync, which stays with its scene in {source}. Remove the Net Sync or release the object.",
                    object.name
                ));
            }
            for id in references(&component.kind) {
                if let Some(&other) = index.get(id) {
                    if !kept[other] {
                        return Some(format!(
                            "Kept object \"{}\" refers to \"{}\", which stays in {source}. Keep \"{}\" too or clear the reference.",
                            object.name, scene.objects[other].name, scene.objects[other].name
                        ));
                    }
                }
            }
            // Components named on other objects: a Timeline's, a Camera
            // Area's camera.
            let named: Vec<&String> = match &component.kind {
                Component::Timeline(timeline) => timeline.component_ids().collect(),
                Component::CameraArea(area) => area.camera.iter().collect(),
                _ => Vec::new(),
            };
            if let Some(id) = named
                .into_iter()
                .find(|id| !kept_components.contains(id.as_str()))
            {
                let owner = scene
                    .objects
                    .iter()
                    .find(|o| o.components.iter().any(|c| &c.id == id))
                    .map_or(id.as_str(), |o| o.name.as_str());
                return Some(format!(
                    "Kept object \"{}\" refers to \"{owner}\", which stays in {source}. Keep \"{owner}\" too or clear the reference.",
                    object.name
                ));
            }
        }
    }
    None
}

/// Mark kept objects: an object is kept when it or an ancestor is marked.
pub(crate) fn kept_flags(scene: &ComponentScene, marked: &BTreeSet<String>) -> Vec<bool> {
    let index: HashMap<&str, usize> = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.as_str(), index))
        .collect();
    let mut flags: Vec<Option<bool>> = vec![None; scene.objects.len()];
    fn resolve(
        at: usize,
        scene: &ComponentScene,
        index: &HashMap<&str, usize>,
        marked: &BTreeSet<String>,
        flags: &mut [Option<bool>],
    ) -> bool {
        let mut chain = Vec::new();
        let mut cursor = Some(at);
        let mut answer = false;
        while let Some(i) = cursor {
            if let Some(known) = flags[i] {
                answer = known;
                break;
            }
            if marked.contains(&scene.objects[i].id) {
                answer = true;
                chain.push(i);
                break;
            }
            chain.push(i);
            cursor = scene.objects[i]
                .parent
                .as_deref()
                .and_then(|id| index.get(id).copied());
            if chain.len() > scene.objects.len() {
                break;
            }
        }
        for i in chain {
            flags[i] = Some(answer);
        }
        answer
    }
    (0..scene.objects.len())
        .map(|at| resolve(at, scene, &index, marked, &mut flags))
        .collect()
}

impl Runtime {
    /// The objects this scene keeps, as they are at the last committed
    /// tick, ready for [`KeptObjects::carry_into`]. `None` when nothing is
    /// kept. An error names a kept object that cannot leave and the object
    /// it refers to; the running scene is unchanged.
    pub fn kept_objects(&self) -> Result<Option<Arc<KeptObjects>>, String> {
        let marks = &self.scene_flow.kept;
        if marks.marked.is_empty() {
            return Ok(None);
        }
        let Some(world) = self.component_world.as_ref() else {
            return Ok(None);
        };
        let Some(scene) = self.updated_component_scene() else {
            return Ok(None);
        };
        let kept = kept_flags(&scene, &marks.marked);
        if !kept.contains(&true) {
            return Ok(None);
        }
        let source = self.scene_flow.current_scene_name();
        if let Some(message) = refusal(&scene, &kept, &source) {
            return Err(message);
        }
        let index: HashMap<&str, usize> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        let mut roots = BTreeSet::new();
        let mut objects = Vec::new();
        for (at, object) in scene.objects.iter().enumerate() {
            if !kept[at] {
                continue;
            }
            let parent_kept = object
                .parent
                .as_deref()
                .and_then(|id| index.get(id))
                .is_some_and(|&parent| kept[parent]);
            let mut object = object.clone();
            if !parent_kept {
                if object.parent.is_some() {
                    object.transform = Transform::try_from_affine(world.world_matrices[at])
                        .map_err(|error| {
                            format!(
                                "Kept object \"{}\" can't keep its world pose: {error}",
                                object.name
                            )
                        })?;
                    object.parent = None;
                }
                roots.insert(object.id.clone());
            }
            objects.push(object);
        }
        let mut velocities = BTreeMap::new();
        if let Some(physics) = world.physics.as_ref() {
            let physics = physics.borrow();
            for component in objects.iter().flat_map(|object| &object.components) {
                if matches!(component.kind, Component::RigidBody { .. }) {
                    if let Some(velocity) = physics.component_velocities(&component.id) {
                        velocities.insert(component.id.clone(), velocity);
                    }
                }
            }
        }
        let used: BTreeSet<&str> = objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script { binding, .. } => Some(binding.source_id.as_str()),
                _ => None,
            })
            .collect();
        let components: BTreeSet<&str> = objects
            .iter()
            .flat_map(|object| &object.components)
            .map(|component| component.id.as_str())
            .collect();
        let carry = &self.scene_flow.carry;
        let carried = if carry.keys().all(|id| components.contains(id.as_str())) {
            Arc::clone(carry)
        } else {
            Arc::new(
                carry
                    .iter()
                    .filter(|(id, _)| components.contains(id.as_str()))
                    .map(|(id, value)| (id.clone(), Arc::clone(value)))
                    .collect(),
            )
        };
        let audio = Arc::new(
            self.source_audio
                .states
                .iter()
                .filter(|(id, _)| components.contains(id.as_str()))
                .map(|(id, state)| (id.clone(), state.clone()))
                .collect(),
        );
        let pick = |map: &BTreeMap<String, ScriptFile>| -> BTreeMap<String, ScriptFile> {
            map.iter()
                .filter(|(id, _)| used.contains(id.as_str()))
                .map(|(id, file)| (id.clone(), file.clone()))
                .collect()
        };
        Ok(Some(Arc::new(KeptObjects {
            source,
            roots,
            velocities,
            sources: scene
                .sources
                .iter()
                .filter(|(id, _)| used.contains(id.as_str()))
                .map(|(id, source)| (id.clone(), source.clone()))
                .collect(),
            script_files: pick(&scene.script_files),
            script_modules: if used.is_empty() {
                BTreeMap::new()
            } else {
                scene.script_modules.clone()
            },
            materials: scene.materials.clone(),
            runtime_prefabs: scene.runtime_prefabs.clone(),
            objects,
            carried,
            joined: Arc::clone(self.scene_flow.assets.joined()),
            beat: self.source_audio.beat.kept(&audio),
            audio,
        })))
    }

    /// Report a scene load the host refused because of kept objects. The
    /// running scene goes on; the message reaches the Console with the
    /// tick's script logs.
    pub fn refuse_scene_load(&mut self, message: String) {
        self.script_logs.push(crate::ScriptLog {
            binding_id: String::new(),
            object_id: String::new(),
            level: ScriptLogLevel::Warning,
            message: format!("Scene load refused. {message}"),
            location: None,
        });
    }

    /// The Audio Sources that arrived on kept objects and still play or are
    /// paused, by component ID. A host keeps their voices when this scene
    /// replaces the one they came from and retires every other voice.
    pub fn kept_sounds(&self) -> BTreeSet<String> {
        let Some(arrival) = self.scene_flow.arrival.as_ref() else {
            return BTreeSet::new();
        };
        arrival
            .audio
            .keys()
            .filter(|id| {
                self.source_audio
                    .states
                    .get(*id)
                    .is_some_and(|state| state.is_started())
            })
            .cloned()
            .collect()
    }

    /// Kept objects and merge them into `destination`: one call for hosts
    /// that hold both at once. See [`Self::kept_objects`].
    pub fn carry_kept_into(
        &self,
        destination: &mut ComponentScene,
    ) -> Result<Option<KeptArrival>, String> {
        self.kept_objects()?
            .map(|kept| kept.carry_into(destination))
            .transpose()
    }
}

/// Register `host.keep`, `host.release` and `host.is_kept`.
pub(super) fn register(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.raw_set(
        "keep",
        lua.create_function(|lua, object: AnyUserData| {
            let id = owned_id(lua, &object, "host.keep")?;
            let warning = {
                let snapshot = current_callback(lua)?;
                snapshot.scene.stage_keep(id.clone(), true);
                let scene = &snapshot.lookup.scene;
                if scene.objects.iter().any(|object| object.id == id) {
                    let mut marked = (*snapshot.scene.kept_marks().marked).clone();
                    marked.insert(id);
                    let kept = kept_flags(scene, &marked);
                    refusal(scene, &kept, "this scene")
                } else {
                    None
                }
            };
            if let Some(message) = warning {
                push_script_log(
                    lua,
                    ScriptLogLevel::Warning,
                    Value::String(
                        lua.create_string(format!("{message} A scene load will be refused."))?,
                    ),
                )?;
            }
            Ok(())
        })?,
    )?;
    host.raw_set(
        "release",
        lua.create_function(|lua, object: AnyUserData| {
            let id = owned_id(lua, &object, "host.release")?;
            current_callback(lua)?.scene.stage_keep(id, false);
            Ok(())
        })?,
    )?;
    host.raw_set(
        "is_kept",
        lua.create_function(|lua, object: AnyUserData| {
            let id = owned_id(lua, &object, "host.is_kept")?;
            let snapshot = current_callback(lua)?;
            let scene = &snapshot.lookup.scene;
            let mut cursor = Some(id);
            let mut steps = 0;
            while let Some(id) = cursor {
                if snapshot.scene.is_marked(&id) {
                    return Ok(true);
                }
                steps += 1;
                if steps > scene.objects.len() {
                    break;
                }
                cursor = scene
                    .objects
                    .iter()
                    .find(|object| object.id == id)
                    .and_then(|object| object.parent.clone());
            }
            Ok(false)
        })?,
    )?;
    Ok(())
}

/// The ID of an Object handle from this Play session, including one spawned
/// earlier in this tick.
fn owned_id(lua: &Lua, object: &AnyUserData, call: &str) -> mlua::Result<String> {
    let snapshot = current_callback(lua)?;
    object
        .borrow::<ObjectHandle>()
        .ok()
        .filter(|handle| snapshot.owns(&handle.session))
        .map(|handle| handle.id.clone())
        .ok_or_else(|| {
            mlua::Error::runtime(format!("{call} requires an Object from this Play session"))
        })
}

/// Whether the active script's object arrived kept in this scene.
pub(super) fn arrived_kept(lua: &Lua) -> mlua::Result<bool> {
    let snapshot = current_callback(lua)?;
    Ok(snapshot
        .scene
        .kept_marks()
        .arrived
        .contains(snapshot.active_owner_id()))
}
