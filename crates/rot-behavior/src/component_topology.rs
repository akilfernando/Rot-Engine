//! Runtime-only population changes for persistent Lua callbacks.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use rot_scene::component_edit::CarriedAssets;
use rot_scene::component_scene::{
    CameraView, Component, ComponentScene, ObjectHierarchy, ObjectNode, RuntimePrefabInstance,
};
use rot_scene::{PropertyValue, Transform};

use crate::component_changes::{added_id, added_kind, ComponentChanges};

/// Separate limits for queued and committed runtime objects plus components.
/// Authored population is outside this budget. Static templates stay bounded
/// even when Lua can issue many native calls under its instruction limit.
pub(super) const MAX_RUNTIME_ROWS: usize = 100_000;

/// What a spawned root was made from, so a save can spawn it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SpawnOrigin {
    /// `host.spawn` of a prefab (or a scene part), by asset key.
    Prefab(Arc<str>),
    /// `host.spawn` of an authored template object, by its ID.
    Template(String),
}

#[derive(Debug)]
pub(super) struct ObjectSession {
    authored: RefCell<Arc<ComponentScene>>,
    authored_indices: HashMap<String, usize>,
    hierarchy: Arc<ObjectHierarchy>,
    next_id: Cell<u64>,
    children: OnceCell<Vec<Vec<usize>>>,
    reserved: OnceCell<HashSet<String>>,
    /// Roots `host.spawn` queued this session, by object ID. A root a
    /// failed tick queued stays listed; its ID is never used again.
    spawned: RefCell<HashMap<String, SpawnOrigin>>,
    /// Objects other games spawned, or scripts for a message of theirs:
    /// they have a limit of their own. By ID, with all parts below a root.
    for_others: RefCell<HashSet<String>>,
    /// The assets an added component can name, found on first use.
    carried: OnceCell<crate::part_ledger::Carried>,
    /// What World Parts placed and what saves hold of it.
    pub(super) parts: crate::part_ledger::PartLedger,
    /// The meshes Play holds, to tell whether one can take a texture.
    pub(super) meshes: RefCell<crate::CollisionMeshes>,
    /// The assets with an address, and which of them are loaded.
    pub(super) assets: crate::asset_loads::SessionAssets,
}

impl ObjectSession {
    pub(super) fn new(authored: Arc<ComponentScene>, hierarchy: Arc<ObjectHierarchy>) -> Self {
        let authored_indices = authored
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        Self {
            authored: RefCell::new(authored),
            authored_indices,
            hierarchy,
            next_id: Cell::new(1),
            children: OnceCell::new(),
            reserved: OnceCell::new(),
            spawned: RefCell::default(),
            for_others: RefCell::default(),
            carried: OnceCell::new(),
            parts: Default::default(),
            meshes: Default::default(),
            assets: Default::default(),
        }
    }

    pub(super) fn with_assets(self, assets: crate::asset_loads::SessionAssets) -> Self {
        Self { assets, ..self }
    }

    pub(super) fn with_meshes(self, meshes: crate::CollisionMeshes) -> Self {
        Self {
            meshes: RefCell::new(meshes),
            ..self
        }
    }

    /// What the game holds now that `scene` runs, whether or not it reads
    /// World Parts' assets when they come: so Play and a build agree.
    pub(super) fn carried_assets(&self, scene: &ComponentScene) -> std::rc::Rc<CarriedAssets> {
        self.carried
            .get_or_init(|| {
                let on_demand = &self.assets.joined.prefabs;
                crate::part_ledger::Carried::of(&self.authored.borrow(), on_demand)
            })
            .now(scene, &self.parts)
    }

    /// Whether a World Part that is away has what `component` names.
    pub(super) fn a_part_carries(&self, component: &Component) -> bool {
        self.carried
            .get()
            .is_some_and(|carried| carried.in_a_part(component))
    }

    /// An ID for a component a script adds: no authored, spawned or earlier
    /// added component has it.
    pub(super) fn next_added_id(&self, for_others: bool) -> Result<String, String> {
        loop {
            let nonce = self.next_id.get();
            self.next_id
                .set(nonce.checked_add(1).ok_or("runtime object IDs exhausted")?);
            let id = added_id(nonce, for_others);
            if !self.reserve_ids().contains(&id) {
                return Ok(id);
            }
        }
    }

    /// Objects and components in `scene` that scripts made, those of the
    /// game's own accord and those for other games. [`MAX_RUNTIME_ROWS`]
    /// limits each.
    pub(super) fn runtime_rows(&self, scene: &ComponentScene) -> [usize; 2] {
        self.rows_of(scene.objects.iter())
    }

    fn rows_of<'a>(&self, objects: impl Iterator<Item = &'a ObjectNode>) -> [usize; 2] {
        let for_others = self.for_others.borrow();
        let mut rows = [0; 2];
        for object in objects {
            let theirs = !for_others.is_empty() && for_others.contains(&object.id);
            let authored = self.authored_indices.contains_key(&object.id);
            rows[usize::from(theirs)] += usize::from(!authored);
            for component in &object.components {
                // One a script added counts to who it did that for, and one
                // that came with the object to whoever spawned that.
                match added_kind(&component.id) {
                    Some(kind) => rows[kind] += 1,
                    None => rows[usize::from(theirs)] += usize::from(!authored),
                }
            }
        }
        rows
    }

    /// Whether `object` was spawned by or for another game.
    pub(super) fn is_for_others(&self, object: &str) -> bool {
        self.for_others.borrow().contains(object)
    }

    /// Whether the scene Play started with gave `object` this component.
    pub(super) fn is_authored(&self, object: &str, component: &str) -> bool {
        self.authored_indices.get(object).is_some_and(|&index| {
            self.authored.borrow().objects[index]
                .components
                .iter()
                .any(|authored| authored.id == component)
        })
    }

    /// What the spawned root `id` was made from; `None` for authored
    /// objects, parts below a spawned root and `host.net.spawn` objects.
    pub(super) fn spawn_origin(&self, id: &str) -> Option<SpawnOrigin> {
        self.spawned.borrow().get(id).cloned()
    }

    /// Forget spawned roots that left the scene.
    pub(super) fn forget_spawns<'a>(&self, ids: impl Iterator<Item = &'a str>) {
        let mut spawned = self.spawned.borrow_mut();
        let mut for_others = self.for_others.borrow_mut();
        if spawned.is_empty() && for_others.is_empty() {
            return;
        }
        for id in ids {
            spawned.remove(id);
            for_others.remove(id);
        }
    }

    /// IDs of the authored objects with `tag`, in scene order, whether or
    /// not they are still in the scene.
    pub(super) fn authored_with_tag(&self, tag: &str) -> Vec<String> {
        self.authored
            .borrow()
            .objects
            .iter()
            .filter(|object| object.tags.iter().any(|value| value == tag))
            .map(|object| object.id.clone())
            .collect()
    }

    /// Whether this session can spawn the prefab or scene part `asset`.
    pub(super) fn has_runtime_prefab(&self, asset: &str) -> bool {
        self.authored.borrow().runtime_prefabs.contains_key(asset)
    }

    /// The script session and slots a population rebuild carries over. A
    /// scene without scripts (a timeline switching objects) has none, so it
    /// gets an empty one.
    pub(super) fn for_rebuild(
        modules: Option<&crate::lua_component::Modules>,
        scene: &Arc<ComponentScene>,
        hierarchy: &Arc<ObjectHierarchy>,
    ) -> (std::rc::Rc<Self>, Arc<Vec<crate::lua_component::SlotMeta>>) {
        match modules {
            Some(modules) => (
                std::rc::Rc::clone(&modules.lookup.session),
                Arc::clone(&modules.lookup.slots),
            ),
            None => (
                std::rc::Rc::new(Self::new(Arc::clone(scene), Arc::clone(hierarchy))),
                Arc::default(),
            ),
        }
    }

    pub(super) fn update_templates(&self, scene: &ComponentScene) {
        let mut authored = self.authored.borrow_mut();
        let authored = Arc::make_mut(&mut authored);
        for object in &scene.objects {
            if let Some(&index) = self.authored_indices.get(&object.id) {
                // A template keeps the components it was authored with,
                // whatever scripts added to or removed from this object.
                let template = &mut authored.objects[index];
                let mut components = std::mem::take(&mut template.components);
                for component in &mut components {
                    if let Some(live) = object.components.iter().find(|c| c.id == component.id) {
                        component.clone_from(live);
                    }
                }
                *template = ObjectNode {
                    components,
                    ..object.clone()
                };
            }
        }
    }

    pub(super) fn template_index(&self, id: &str) -> Option<usize> {
        self.authored_indices.get(id).copied()
    }

    fn reserve_ids(&self) -> &HashSet<String> {
        self.reserved.get_or_init(|| {
            let authored = self.authored.borrow();
            let mut ids = HashSet::new();
            for object in &authored.objects {
                ids.insert(object.id.clone());
                for component in &object.components {
                    ids.insert(component.id.clone());
                    if let Component::Script { binding, .. } = &component.kind {
                        for value in binding.properties.values() {
                            ids.extend(value.object_ids().map(str::to_owned));
                        }
                    }
                }
            }
            ids
        })
    }

    pub(super) fn spawn_prefab(
        &self,
        asset: &str,
        pose: Transform,
        parent: Option<&str>,
        remaining: usize,
    ) -> Result<RuntimePrefabInstance, String> {
        loop {
            let nonce = self.next_id.get();
            self.next_id
                .set(nonce.checked_add(1).ok_or("runtime object IDs exhausted")?);
            let root = format!("rot-prefab-{nonce}");
            // Without scripts a new session counts from the start again.
            if self.reserve_ids().contains(&root) {
                continue;
            }
            if let Some(instance) =
                self.instantiate(asset, &root, pose.clone(), parent, remaining)?
            {
                self.spawned
                    .borrow_mut()
                    .insert(root, SpawnOrigin::Prefab(asset.into()));
                return Ok(instance);
            }
        }
    }

    /// Queue the scenes the editor has open beside this one, each as
    /// `host.load_additive` adds it: at the origin, under its own root.
    pub(super) fn load_open_parts(
        &self,
        scene: &ComponentScene,
        topology: &mut TopologyEdits,
    ) -> Result<(), String> {
        for key in &scene.open_parts {
            let room = topology.remaining_queue_rows(false);
            let part = self.spawn_prefab(key, Transform::default(), None, room)?;
            topology.spawn_prefab(part, false);
        }
        Ok(())
    }

    /// A prefab instance whose root has the ID `root`, the same in every
    /// game, as `host.net.spawn` needs.
    pub(super) fn spawn_prefab_as(
        &self,
        asset: &str,
        root: &str,
        pose: Transform,
        remaining: usize,
    ) -> Result<RuntimePrefabInstance, String> {
        self.instantiate(asset, root, pose, None, remaining)?
            .ok_or_else(|| format!("the object ID {root:?} is already used in this scene"))
    }

    /// `None` when an ID in the instance is one the scene reserves.
    fn instantiate(
        &self,
        asset: &str,
        root: &str,
        pose: Transform,
        parent: Option<&str>,
        remaining: usize,
    ) -> Result<Option<RuntimePrefabInstance>, String> {
        let authored = self.authored.borrow();
        let prefab = authored
            .runtime_prefabs
            .get(asset)
            .ok_or_else(|| format!("Prefab asset {asset:?} is unavailable"))?;
        let size = prefab
            .scene()
            .objects
            .iter()
            .map(|object| 1 + object.components.len())
            .sum::<usize>();
        if size > remaining {
            return Err(format!("runtime spawn queue permits at most {MAX_RUNTIME_ROWS} objects and components combined per tick"));
        }
        self.assets.bring(asset)?;
        let instance = prefab
            .instantiate(asset, root, pose, parent.map(str::to_owned))
            .map_err(|error| error.to_string())?;
        let reserved = self.reserve_ids();
        let collides = instance.objects.iter().any(|object| {
            reserved.contains(&object.id)
                || object
                    .components
                    .iter()
                    .any(|component| reserved.contains(&component.id))
        });
        Ok((!collides).then_some(instance))
    }

    pub(super) fn spawn(
        &self,
        template: usize,
        pose: Transform,
        parent: Option<&str>,
        remaining: usize,
    ) -> Result<Vec<ObjectNode>, String> {
        let authored = self.authored.borrow();
        let children = self.children.get_or_init(|| {
            let mut children = vec![Vec::new(); authored.objects.len()];
            for (index, &parent) in self.hierarchy.parents.iter().enumerate() {
                if let Some(parent) = parent {
                    children[parent].push(index);
                }
            }
            children
        });
        let mut indices = vec![template];
        let mut current = 0;
        let mut rows = 0;
        while let Some(&index) = indices.get(current) {
            let object = &authored.objects[index];
            rows += 1 + object.components.len();
            if rows > remaining || indices.len() + children[index].len() > remaining {
                return Err(format!("runtime spawn queue permits at most {MAX_RUNTIME_ROWS} objects and components combined per tick"));
            }
            for component in &object.components {
                let kind = match component.kind {
                    Component::Script { .. } => "Script",
                    Component::Camera { .. } => "Camera",
                    Component::Animator { .. } => "Animator",
                    Component::Joint { .. } => "Joint",
                    Component::TwoBoneIk(_) => "TwoBoneIk",
                    Component::LookAt(_) => "LookAt",
                    Component::CameraArea(_) => "CameraArea",
                    Component::TargetGroup(_) => "TargetGroup",
                    Component::WorldPart(_) => "WorldPart",
                    Component::Vehicle(_) => "Vehicle",
                    Component::CharacterController { .. } => "CharacterController",
                    Component::MeshRenderer { .. }
                    | Component::Foliage(_)
                    | Component::Light { .. }
                    | Component::Collider { .. }
                    | Component::RigidBody { .. }
                    | Component::Skin { .. }
                    | Component::UiCanvas(_)
                    | Component::UiRect(_)
                    | Component::UiText(_)
                    | Component::UiButton(_)
                    | Component::UiSlider(_)
                    | Component::UiToggle(_)
                    | Component::UiDropdown(_)
                    | Component::UiOnScreenControl(_)
                    | Component::UiInputField(_)
                    | Component::NavAgent(_)
                    | Component::NavLink(_)
                    | Component::NavArea(_)
                    | Component::NavObstacle(_)
                    | Component::AiController(_)
                    | Component::BehaviorTree(_)
                    | Component::NetSync(_)
                    | Component::Timeline(_)
                    | Component::UiLayout(_)
                    | Component::UiImage(_)
                    | Component::AudioSource(_)
                    | Component::AudioListener
                    | Component::KeepAcrossScenes
                    | Component::AudioReverbZone(_)
                    | Component::PostProcessVolume(_)
                    | Component::AnimationPlayer(_)
                    | Component::ParticleSystem(_)
                    | Component::LineRenderer(_)
                    | Component::TrailRenderer(_)
                    | Component::SpriteRenderer(_)
                    | Component::ReflectionProbe(_)
                    | Component::LightProbe(_)
                    | Component::LightProbeVolume(_)
                    | Component::Tilemap(_)
                    | Component::Water(_)
                    | Component::ForceVolume(_)
                    | Component::WindZone(_)
                    | Component::Breakable(_)
                    | Component::Path(_)
                    | Component::PathMesh(_)
                    | Component::LensFlare(_)
                    | Component::Light2d(_)
                    | Component::Decal(_) => continue,
                };
                return Err(format!(
                    "cannot spawn template containing {kind} {} on {}",
                    component.id, object.id
                ));
            }
            indices.extend_from_slice(&children[index]);
            current += 1;
        }

        let reserved = self.reserve_ids();
        let nonce = loop {
            let nonce = self.next_id.get();
            self.next_id
                .set(nonce.checked_add(1).ok_or("runtime object IDs exhausted")?);
            let collision = indices.iter().enumerate().any(|(row, &index)| {
                let object_id = format!("rot-spawn-{nonce}-o{row}");
                reserved.contains(&object_id)
                    || (0..authored.objects[index].components.len())
                        .any(|column| reserved.contains(&format!("{object_id}-c{column}")))
            });
            if !collision {
                break nonce;
            }
        };
        let mut assigned = HashMap::<usize, String>::with_capacity(indices.len());
        let mut id_remap = HashMap::<String, String>::with_capacity(indices.len());
        let mut objects = Vec::with_capacity(indices.len());
        for (row, index) in indices.into_iter().enumerate() {
            let mut object = authored.objects[index].clone();
            let old_id = std::mem::replace(&mut object.id, format!("rot-spawn-{nonce}-o{row}"));
            id_remap.insert(old_id, object.id.clone());
            for (column, component) in object.components.iter_mut().enumerate() {
                component.id = format!("{}-c{column}", object.id);
            }
            if index == template {
                object.parent = parent.map(str::to_owned);
                object.transform = pose.clone();
                object.enabled = true;
            } else {
                let parent = self.hierarchy.parents[index].expect("template descendant parent");
                object.parent = Some(assigned[&parent].clone());
            }
            assigned.insert(index, object.id.clone());
            objects.push(object);
        }
        self.spawned.borrow_mut().insert(
            objects[0].id.clone(),
            SpawnOrigin::Template(authored.objects[template].id.clone()),
        );
        for object in &mut objects {
            for component in &mut object.components {
                let ids: Box<dyn Iterator<Item = &mut String>> = match &mut component.kind {
                    Component::Skin { joints, .. } => Box::new(joints.iter_mut()),
                    // A spawned rocket bursts into its own copy of the burst.
                    Component::ParticleSystem(system) => {
                        Box::new(system.sub_emitters.iter_mut().map(|sub| &mut sub.target))
                    }
                    // A spawned bar follows its own copy of the character.
                    Component::UiRect(rect) => {
                        Box::new(rect.follow.iter_mut().map(|follow| &mut follow.object))
                    }
                    _ => continue,
                };
                for id in ids {
                    if let Some(mapped) = id_remap.get(id.as_str()) {
                        id.clone_from(mapped);
                    }
                }
            }
        }
        Ok(objects)
    }
}

#[derive(Clone)]
struct Spawn {
    objects: Vec<ObjectNode>,
    prefab: Option<RuntimePrefabInstance>,
    binding: String,
    for_others: bool,
    /// The root of the World Part's scene these objects are or come with,
    /// which the tick goes on without when the population cannot take it.
    part: Option<String>,
}

#[derive(Clone, Default)]
pub(super) struct TopologyEdits {
    spawns: Vec<Spawn>,
    pending: HashSet<String>,
    destroyed: HashSet<String>,
    attributed: usize,
    /// Of the game's own, and for other games.
    queued_rows: [usize; 2],
    pub(super) changes: ComponentChanges,
    /// A World Part's scene leaves in this tick.
    parts_leave: bool,
    /// Objects that stay, at the top and where they are, when what is above
    /// them goes.
    stay: HashSet<String>,
}

pub(super) struct Population {
    pub(super) scene: ComponentScene,
    pub(super) local: Vec<Transform>,
    /// The originating callback for each appended subtree, in scene order.
    pub(super) origins: Vec<(Range<usize>, String)>,
    /// The script whose component changes these are; empty without any.
    pub(super) changed_by: String,
}

impl TopologyEdits {
    pub(super) fn is_empty(&self) -> bool {
        self.spawns.is_empty() && self.destroyed.is_empty() && self.changes.is_empty()
    }

    /// A part of an object spawned this tick.
    pub(super) fn pending_object(&self, id: &str) -> Option<&ObjectNode> {
        self.spawns
            .iter()
            .flat_map(|spawn| &spawn.objects)
            .find(|object| object.id == id)
    }

    pub(super) fn is_pending(&self, id: &str) -> bool {
        self.pending.contains(id)
    }

    /// How much more this tick may spawn, by itself or `for_others`.
    pub(super) fn remaining_queue_rows(&self, for_others: bool) -> usize {
        let kind = usize::from(for_others);
        MAX_RUNTIME_ROWS.saturating_sub(self.queued_rows[kind] + self.changes.rows()[kind])
    }

    pub(super) fn spawn(&mut self, objects: Vec<ObjectNode>, for_others: bool) {
        self.queue(objects, None, for_others);
    }

    pub(super) fn spawn_prefab(&mut self, mut prefab: RuntimePrefabInstance, for_others: bool) {
        let objects = std::mem::take(&mut prefab.objects);
        self.queue(objects, Some(prefab), for_others);
    }

    fn queue(
        &mut self,
        objects: Vec<ObjectNode>,
        prefab: Option<RuntimePrefabInstance>,
        for_others: bool,
    ) {
        self.queued_rows[usize::from(for_others)] += objects
            .iter()
            .map(|object| 1 + object.components.len())
            .sum::<usize>();
        self.pending.insert(objects[0].id.clone());
        self.spawns.push(Spawn {
            objects,
            prefab,
            binding: String::new(),
            for_others,
            part: None,
        });
    }

    /// Queue a World Part's scene.
    pub(super) fn place_part(&mut self, instance: RuntimePrefabInstance) {
        if instance.objects.is_empty() {
            return;
        }
        let root = instance.objects[0].id.clone();
        self.spawn_prefab(instance, false);
        self.goes_with_part(&root);
    }

    /// Have the last queued spawn come with the part under `root`, and only
    /// with it.
    pub(super) fn goes_with_part(&mut self, root: &str) {
        if let Some(spawn) = self.spawns.last_mut() {
            spawn.part = Some(root.to_owned());
        }
        self.attribute("");
    }

    /// Change the objects queued for the part under `root`. Without any
    /// left there is nothing to place.
    pub(super) fn change_part<T>(
        &mut self,
        root: &str,
        change: impl FnOnce(&mut Vec<ObjectNode>) -> T,
    ) -> Option<T> {
        let mut spawns = self.spawns.iter();
        let row = spawns.position(|spawn| spawn.part.as_deref() == Some(root))?;
        let changed = change(&mut self.spawns[row].objects);
        if self.spawns[row].objects.is_empty() {
            self.spawns.remove(row);
            self.attributed -= 1;
        }
        Some(changed)
    }

    /// The roots of the World Parts' scenes these changes bring, in order.
    pub(super) fn part_roots(&self) -> Vec<String> {
        let mut roots = Vec::new();
        for root in self.spawns.iter().filter_map(|spawn| spawn.part.as_ref()) {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        roots
    }

    /// Take a World Part's scene away again, by its root.
    pub(super) fn take_part_away(&mut self, root: &str) {
        self.destroy(root);
        self.parts_leave = true;
    }

    /// Let these objects stay when the part above them leaves.
    pub(super) fn keep_at_top(&mut self, ids: &[String]) {
        self.stay.extend(ids.iter().cloned());
    }

    /// These changes with the World Parts' scenes under `roots` alone.
    pub(super) fn with_parts(&self, roots: &[String]) -> Self {
        let spawns = self.spawns.iter().filter(|spawn| {
            let mut part = spawn.part.iter();
            part.all(|root| roots.contains(root))
        });
        let spawns: Vec<_> = spawns.cloned().collect();
        Self {
            attributed: spawns.len(),
            spawns,
            pending: self.pending.clone(),
            destroyed: self.destroyed.clone(),
            queued_rows: self.queued_rows,
            changes: self.changes.clone(),
            parts_leave: self.parts_leave,
            stay: self.stay.clone(),
        }
    }

    pub(super) fn has_destroyed(&self) -> bool {
        !self.destroyed.is_empty()
    }

    pub(super) fn is_destroyed(&self, id: &str) -> bool {
        self.destroyed.contains(id)
    }

    pub(super) fn destroy(&mut self, id: &str) {
        self.destroyed.insert(id.to_owned());
    }

    pub(super) fn attribute(&mut self, binding: &str) {
        for spawn in &mut self.spawns[self.attributed..] {
            spawn.binding = binding.to_owned();
        }
        self.attributed = self.spawns.len();
    }

    pub(super) fn removed_indices(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        indices: &HashMap<String, usize>,
    ) -> Vec<bool> {
        if !self.destroyed.iter().any(|id| indices.contains_key(id)) {
            return Vec::new();
        }
        let mut removed = vec![false; scene.objects.len()];
        for &index in &hierarchy.order {
            let id = &scene.objects[index].id;
            removed[index] = self.destroyed.contains(id)
                || (!self.stay.contains(id)
                    && hierarchy.parents[index].is_some_and(|parent| removed[parent]));
        }
        removed
    }

    pub(super) fn materialize(
        self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        object_indices: &HashMap<String, usize>,
        local: &[Transform],
        session: &ObjectSession,
    ) -> Result<Option<Population>, (String, String)> {
        if self.is_empty() {
            return Ok(None);
        }
        let removed = self.removed_indices(scene, hierarchy, object_indices);
        let removed_count = removed.iter().filter(|&&removed| removed).count();
        if removed_count > 0 {
            session.forget_spawns(
                removed
                    .iter()
                    .zip(&scene.objects)
                    .filter(|(removed, _)| **removed)
                    .map(|(_, object)| object.id.as_str()),
            );
        }
        let top: Vec<(usize, Transform)> = if self.stay.is_empty() || removed_count == 0 {
            Vec::new()
        } else {
            let rows = (0..scene.objects.len()).filter(|&row| {
                self.stay.contains(&scene.objects[row].id)
                    && hierarchy.parents[row].is_some_and(|parent| removed[parent])
            });
            rows.map(|row| (row, world_place(hierarchy, local, row)))
                .collect()
        };
        let mut accepted = HashSet::new();
        // Only what a save brings back stands below other objects of a part.
        let below_parts = self.spawns.iter().any(|spawn| {
            let mut part = spawn.part.iter();
            part.any(|root| *root != spawn.objects[0].id)
        });
        let mut additions = Vec::new();
        let mut origins = Vec::new();
        let mut prefabs = Vec::new();
        let stays = scene.objects.iter().enumerate();
        let stays = stays.filter(|(index, _)| !removed.get(*index).copied().unwrap_or(false));
        let mut live_rows = session.rows_of(stays.map(|(_, object)| object));
        let changes = self.changes;
        for Spawn {
            objects,
            binding,
            prefab,
            for_others,
            part,
        } in self.spawns
        {
            let root = &objects[0];
            if self.destroyed.contains(&root.id) {
                continue;
            }
            if let Some(parent) = &root.parent {
                let stays = object_indices
                    .get(parent)
                    .is_some_and(|&index| !removed.get(index).copied().unwrap_or(false));
                if !stays && !accepted.contains(parent) {
                    // No script could know that the part went this tick.
                    if self.parts_leave {
                        continue;
                    }
                    return Err((
                        binding,
                        format!("cannot spawn under removed parent {parent:?}"),
                    ));
                }
            }
            let live_rows = &mut live_rows[usize::from(for_others)];
            *live_rows += objects
                .iter()
                .map(|object| 1 + object.components.len())
                .sum::<usize>();
            if for_others {
                let mut theirs = session.for_others.borrow_mut();
                theirs.extend(objects.iter().map(|object| object.id.clone()));
            }
            if *live_rows > MAX_RUNTIME_ROWS {
                return Err((binding, format!("runtime population permits at most {MAX_RUNTIME_ROWS} spawned objects and components combined")));
            }
            accepted.insert(root.id.clone());
            if part.is_some() && below_parts {
                accepted.extend(objects.iter().map(|object| object.id.clone()));
            }
            let start = scene.objects.len() - removed_count + additions.len();
            origins.push((start..start + objects.len(), binding));
            additions.extend(objects);
            if let Some(prefab) = prefab {
                prefabs.push(prefab);
            }
        }
        let mut full = false;
        for (live, added) in live_rows.iter_mut().zip(changes.rows()) {
            *live += added;
            full |= added > 0 && *live > MAX_RUNTIME_ROWS;
        }
        if full {
            return Err((
                changes.binding,
                format!("runtime population permits at most {MAX_RUNTIME_ROWS} spawned objects and components combined"),
            ));
        }
        if removed_count == 0 && additions.is_empty() && changes.is_empty() {
            return Ok(None);
        }

        let bones = if removed_count > 0 {
            rot_scene::sprite_rig::without_removed_bones(scene, &removed)
        } else {
            Vec::new()
        };
        let mut scene = scene.clone();
        for (owner, slot, skin) in bones {
            scene.objects[owner].components[slot].kind = skin;
        }
        let mut moved = std::borrow::Cow::Borrowed(local);
        for (row, place) in top {
            scene.objects[row].parent = None;
            moved.to_mut()[row] = place;
        }
        let local = &*moved;
        let mut kept = Vec::with_capacity(scene.objects.len() - removed_count + additions.len());
        let mut index = 0;
        scene.objects.retain(|_| {
            let keep = !removed.get(index).copied().unwrap_or(false);
            if keep {
                kept.push(local[index].clone());
            }
            index += 1;
            keep
        });
        kept.extend(additions.iter().map(|object| object.transform.clone()));
        scene.objects.extend(additions);
        for prefab in prefabs {
            scene.materials.extend(prefab.materials);
            scene.sources.extend(prefab.sources);
            scene.script_files.extend(prefab.script_files);
        }
        if removed_count > 0 {
            sever_destroyed_references(&mut scene);
        }
        // Prefab links are editing metadata, unpacked when their objects
        // change.
        scene.unpack_changed_prefabs();
        let changed_by = changes.binding.clone();
        changes.apply(&mut scene);
        Ok(Some(Population {
            scene,
            local: kept,
            origins,
            changed_by,
        }))
    }
}

/// The transform that leaves an object where it is without its parents. One
/// that no transform can hold, leaning under a stretched parent, keeps its
/// place and turn and loses the lean.
fn world_place(hierarchy: &ObjectHierarchy, local: &[Transform], row: usize) -> Transform {
    let above = std::iter::successors(hierarchy.parents[row], |&row| hierarchy.parents[row]);
    let world = above.fold(local[row].affine_matrix(), |world, row| {
        local[row].affine_matrix() * world
    });
    Transform::try_from_affine(world).unwrap_or_else(|_| {
        let (_, _, place) = world.to_scale_rotation_translation();
        Transform {
            translation: place.as_vec3().to_array(),
            ..local[row].clone()
        }
    })
}

fn sever_destroyed_references(scene: &mut ComponentScene) {
    let live: HashSet<_> = scene
        .objects
        .iter()
        .map(|object| object.id.clone())
        .collect();
    let components = || scene.objects.iter().flat_map(|object| &object.components);
    let live_components: HashSet<_> =
        if components().any(|component| matches!(component.kind, Component::Timeline(_))) {
            components().map(|component| component.id.clone()).collect()
        } else {
            HashSet::new()
        };
    let mut gameplay_camera_present = scene.gameplay_camera.is_none();
    for object in &mut scene.objects {
        object.components.retain_mut(|component| {
            match &mut component.kind {
                Component::UiCanvas(_)
                | Component::UiOnScreenControl(_)
                | Component::UiRect(_)
                | Component::UiText(_)
                | Component::UiButton(_)
                | Component::UiSlider(_)
                | Component::UiToggle(_)
                | Component::UiDropdown(_)
                | Component::UiInputField(_)
                | Component::NavAgent(_)
                | Component::NavLink(_)
                | Component::NavArea(_)
                | Component::NavObstacle(_)
                | Component::AiController(_)
                | Component::BehaviorTree(_)
                | Component::NetSync(_)
                | Component::UiLayout(_)
                    | Component::UiImage(_)
                    | Component::Tilemap(_) => {}
                // Tracks and moments that name what was destroyed are over.
                Component::Timeline(timeline) => {
                    timeline.drop_references(
                        |id| !live.contains(id),
                        |id| !live_components.contains(id),
                    );
                }
                Component::Camera { view, .. } => {
                    if view.followed_target().is_some_and(|id| !live.contains(id)) {
                        return false;
                    }
                    // A destroyed Look At target leaves the camera facing
                    // where it last looked (see runtime_look_at.rs).
                    if let CameraView::Transform(lens) = view {
                        if lens.look_at().is_some_and(|look| !live.contains(&look.target)) {
                            *lens.look_at_mut() = None;
                        }
                    }
                    // A destroyed follow target leaves the view where it
                    // last was (see runtime_follow_2d.rs).
                    if view.follow_2d_target().is_some_and(|id| !live.contains(id)) {
                        view.clear_follow_2d();
                    }
                    // A destroyed box frees the camera.
                    if view.confine_object().is_some_and(|id| !live.contains(id)) {
                        *view.confine_mut() = None;
                    }
                    gameplay_camera_present |= scene.gameplay_camera.as_deref() == Some(component.id.as_str());
                }
                Component::Joint { connected_body, .. } => {
                    if connected_body.as_ref().is_some_and(|id| !live.contains(id)) {
                        return false;
                    }
                }
                Component::Skin { joints, .. } => {
                    if joints.iter().any(|joint| !live.contains(joint)) {
                        return false;
                    }
                }
                // A destroyed target leaves the area holding nothing.
                Component::CameraArea(area) => {
                    if area.target.as_ref().is_some_and(|id| !live.contains(id)) {
                        area.target = None;
                    }
                }
                Component::TwoBoneIk(ik) => {
                    // A destroyed target or pole leaves the chain as animated.
                    let hips = ik.stick_to_ground.as_mut().map(|ground| &mut ground.hips);
                    for id in [&mut ik.target, &mut ik.pole].into_iter().chain(hips) {
                        if id.as_ref().is_some_and(|id| !live.contains(id)) {
                            *id = None;
                        }
                    }
                }
                // A destroyed target leaves the bone as animated.
                Component::LookAt(look) => {
                    if look.target.as_ref().is_some_and(|id| !live.contains(id)) {
                        look.target = None;
                    }
                }
                Component::Vehicle(vehicle) => {
                    // A destroyed wheel object leaves its wheel unseen.
                    for wheel in &mut vehicle.wheels {
                        if wheel.object.as_ref().is_some_and(|id| !live.contains(id)) {
                            wheel.object = None;
                        }
                    }
                }
                Component::Animator {
                    binding,
                    state_machine,
                    ..
                } => {
                    binding.targets.retain(|_, target| live.contains(target));
                    if binding.targets.is_empty() {
                        return false;
                    }
                    if let Some(machine) = state_machine {
                        machine
                            .layers
                            .retain(|layer| binding.targets.contains_key(&layer.mask_root));
                    }
                }
                Component::Script { binding, .. } => {
                    binding.properties.retain(|_, value| !matches!(value, PropertyValue::SensorRef(id) if !live.contains(id)));
                }
                // A destroyed target's sub emitters fire nothing more.
                Component::ParticleSystem(system) => {
                    system.sub_emitters.retain(|sub| live.contains(&sub.target));
                }
                Component::MeshRenderer { .. }
                    | Component::Foliage(_)
                | Component::Light { .. }
                | Component::Collider { .. }
                | Component::RigidBody { .. }
                | Component::AudioSource(_)
                | Component::AudioListener
                | Component::KeepAcrossScenes
                | Component::AudioReverbZone(_)
                | Component::PostProcessVolume(_)
                | Component::AnimationPlayer(_)
                | Component::LineRenderer(_)
                | Component::TrailRenderer(_)
                | Component::SpriteRenderer(_)
                | Component::ReflectionProbe(_)
                | Component::LightProbe(_)
                | Component::LightProbeVolume(_)
                    | Component::Water(_)
                    | Component::ForceVolume(_)
                    | Component::WindZone(_)
                    | Component::Breakable(_)
                | Component::Path(_)
                | Component::PathMesh(_)
                // The runtime list leaves out a destroyed member by itself.
                | Component::TargetGroup(_)
                // Without its object a World Part measures from the camera.
                | Component::WorldPart(_)
                | Component::Decal(_)
                | Component::LensFlare(_)
                | Component::Light2d(_)
                | Component::CharacterController { .. } => {}
            }
            true
        });
    }
    if !gameplay_camera_present {
        scene.gameplay_camera = None;
    }
    // A Camera Area whose camera was destroyed with its object shows
    // nothing more.
    let cameras: HashSet<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|component| matches!(component.kind, Component::Camera { .. }))
        .map(|component| component.id.clone())
        .collect();
    for component in scene
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
    {
        if let Component::CameraArea(area) = &mut component.kind {
            if area.camera.as_ref().is_some_and(|id| !cameras.contains(id)) {
                area.camera = None;
            }
        }
    }
}
