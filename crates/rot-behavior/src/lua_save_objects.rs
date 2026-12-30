//! `host.save.objects` and `host.save.restore`: the state of chosen objects
//! in a save slot, and putting it back.
//!
//! A save is one plain value under a key, so it is staged and committed
//! like any other `host.save.set`. For each object it holds the local
//! transform, the enabled switch, a Dynamic Rigid Body's velocity and spin,
//! each Force Volume's switch, Force and Drag and the table each script's
//! `on_save()` returns. An authored object is
//! named by its ID; a spawned root by what it was spawned from, its parent
//! and pose, since its ID differs every run. An object also holds the
//! weight, target and turn of each Look At on it or below it, so a head
//! carries on turning from where it was, and every bone there that physics
//! has (`Animator:set_loose`), with its pose and speed. A restore stages transform,
//! switch, velocity, spawn and destroy writes in the calling tick; scripts'
//! `on_load` and a respawned body's velocity follow at the start of the
//! next tick, once spawned objects exist.
//!
//! An object a World Part brought keeps its ID, so it is named by it, with
//! the World Part. One whose part is away waits in the session's ledger
//! (`part_ledger.rs`) and is put back when the part comes ([`put_back`]).
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value as Json};

use super::*;

#[path = "lua_save_loose.rs"]
mod loose;
use crate::component_topology::SpawnOrigin;
use crate::lua_save::{capture, ObjectLoad};

/// The `format` field of a saved object list.
pub const OBJECTS_FORMAT: &str = "rot-objects";
/// The newest saved object list this engine reads. A list without objects
/// of World Parts is written as version 1.
pub const OBJECTS_VERSION: u64 = 2;
/// The version that holds no `part`.
const VERSION_WITHOUT_PARTS: u64 = 1;
/// Most objects one `host.save.objects` call saves.
pub const MAX_SAVED_OBJECTS: usize = 10_000;
/// Most bytes one `host.save.objects` call writes, as JSON.
pub const MAX_SAVED_BYTES: usize = 4 * 1024 * 1024;

thread_local! {
    /// Set while `host.save.objects` runs scripts' `on_save`.
    static SAVING: Cell<bool> = const { Cell::new(false) };
}

struct SavingGuard;

impl SavingGuard {
    fn enter() -> mlua::Result<Self> {
        if SAVING.with(Cell::get) {
            return Err(mlua::Error::runtime(
                "host.save.objects cannot run inside on_save",
            ));
        }
        SAVING.with(|saving| saving.set(true));
        Ok(Self)
    }
}

impl Drop for SavingGuard {
    fn drop(&mut self) {
        SAVING.with(|saving| saving.set(false));
    }
}

fn refuse(message: String) -> mlua::Error {
    mlua::Error::runtime(message)
}

fn numbers(values: &[f32]) -> Json {
    Json::Array(
        values
            .iter()
            .map(|value| {
                serde_json::Number::from_f64(f64::from(*value)).map_or(Json::Null, Json::Number)
            })
            .collect(),
    )
}

/// The objects a call names: a tag, or a list of Object handles.
struct Chosen {
    tag: Option<String>,
    ids: Vec<String>,
}

fn choose(snapshot: &CallbackSnapshot, what: Value) -> mlua::Result<Chosen> {
    let too_many = |count: usize| {
        refuse(format!(
            "host.save.objects: {count} objects; a call saves at most {MAX_SAVED_OBJECTS}"
        ))
    };
    match what {
        Value::String(tag) => {
            let tag = tag.to_str()?.to_owned();
            let session = &snapshot.lookup.session;
            let mut ids = session.authored_with_tag(&tag);
            ids.extend(session.parts.with_tag(&tag));
            if let Some(live) = snapshot.lookup.tags.get(&tag) {
                let mut spawned: Vec<usize> = live
                    .iter()
                    .copied()
                    .filter(|&index| {
                        session
                            .spawn_origin(&snapshot.lookup.scene.objects[index].id)
                            .is_some()
                    })
                    .collect();
                spawned.sort_unstable();
                ids.extend(
                    spawned
                        .into_iter()
                        .map(|index| snapshot.lookup.scene.objects[index].id.clone()),
                );
            }
            if ids.len() > MAX_SAVED_OBJECTS {
                return Err(too_many(ids.len()));
            }
            Ok(Chosen {
                tag: Some(tag),
                ids,
            })
        }
        Value::Table(list) => {
            let count = list.raw_len();
            if count > MAX_SAVED_OBJECTS {
                return Err(too_many(count));
            }
            let mut seen = HashSet::with_capacity(count);
            let mut ids = Vec::with_capacity(count);
            for item in 1..=count {
                let handle = match list.raw_get::<Value>(item)? {
                    Value::UserData(data) => {
                        data.borrow::<ObjectHandle>().ok().and_then(|handle| {
                            snapshot.owns(&handle.session).then(|| handle.id.clone())
                        })
                    }
                    _ => None,
                };
                let Some(id) = handle else {
                    return Err(refuse(format!(
                        "host.save.objects: item {item} is not an object from this game"
                    )));
                };
                if seen.insert(id.clone()) {
                    ids.push(id);
                }
            }
            Ok(Chosen { tag: None, ids })
        }
        _ => Err(mlua::Error::runtime(
            "host.save.objects takes a list of objects or a tag",
        )),
    }
}

/// The key each script on an object saves under: its file's name, with
/// `#2`, `#3` for a second and third script of the same name.
fn script_keys(scene: &ComponentScene, object: usize) -> Vec<(usize, String)> {
    let mut seen = HashMap::<&str, usize>::new();
    let mut keys = Vec::new();
    for (column, component) in scene.objects[object].components.iter().enumerate() {
        let Component::Script { binding, .. } = &component.kind else {
            continue;
        };
        let name = script_calls::script_name(scene, &binding.source_id);
        let count = seen.entry(name).or_insert(0);
        *count += 1;
        let key = if *count == 1 {
            name.to_owned()
        } else {
            format!("{name}#{count}")
        };
        keys.push((column, key));
    }
    keys
}

/// Every Look At in the scene: its object and component ID. One a script
/// added is left to that script, as every added component is.
fn look_ats(snapshot: &CallbackSnapshot) -> Vec<(usize, &str)> {
    let mut looks = Vec::new();
    for (index, object) in snapshot.lookup.scene.objects.iter().enumerate() {
        for component in &object.components {
            if matches!(component.kind, Component::LookAt(_))
                && !crate::is_added_component(&component.id)
            {
                looks.push((index, component.id.as_str()));
            }
        }
    }
    looks
}

/// The weight, target and turn of each Look At on the object at `index` or
/// below it, as this callback sees them.
fn look_state(
    snapshot: &CallbackSnapshot,
    index: usize,
    looks: &[(usize, &str)],
) -> Map<String, Json> {
    let parents = &snapshot.lookup.parents;
    let under = |object: usize| {
        std::iter::successors(Some(object), |&row| parents[row]).any(|row| row == index)
    };
    let writes = snapshot.writes.borrow();
    let mut saved = Map::new();
    for &(owner, id) in looks.iter().filter(|(owner, _)| under(*owner)) {
        let Some(Component::LookAt(look)) = snapshot.lookup.scene.objects[owner]
            .components
            .iter()
            .find(|component| component.id == id)
            .map(|component| &component.kind)
        else {
            continue;
        };
        let weight = writes
            .two_bone_ik_weights
            .get(id)
            .or_else(|| snapshot.two_bone_ik_weights.get(id))
            .copied()
            .unwrap_or(look.weight);
        let write = writes.look_at.get(id);
        let target = match write.and_then(|write| write.target.as_ref()) {
            Some(set) => set.as_ref().map(|(id, _)| id.clone()),
            None => match snapshot.look_at.targets.get(id) {
                Some(set) => set.clone(),
                None => look.target.clone(),
            },
        };
        let aim = write
            .and_then(|write| write.aim)
            .or_else(|| snapshot.look_at.aims.get(id).copied())
            .unwrap_or([0.0, 0.0]);
        let number =
            |value: f64| serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number);
        let mut entry = Map::new();
        entry.insert("weight".into(), number(f64::from(weight)));
        entry.insert("target".into(), target.map_or(Json::Null, Json::String));
        entry.insert("aim".into(), Json::Array(aim.map(number).to_vec()));
        saved.insert(id.to_owned(), Json::Object(entry));
    }
    saved
}

/// The live state of the object at `index` into `record`, running each of
/// its scripts' `on_save`.
fn fill(
    snapshot: &CallbackSnapshot,
    index: usize,
    record: &mut Map<String, Json>,
    remaining: &mut usize,
    looks: &[(usize, &str)],
) -> mlua::Result<()> {
    let transform = &snapshot.transforms[index];
    record.insert("position".into(), numbers(&transform.translation));
    record.insert("rotation".into(), numbers(&transform.rotation));
    record.insert("scale".into(), numbers(&transform.scale));
    record.insert("enabled".into(), Json::Bool(snapshot.object_enabled(index)));
    if let Some(&body) = snapshot.lookup.first_rigid_body_indices.get(&index) {
        let body = &snapshot.lookup.rigid_bodies[body];
        let velocities = (body.body_type == RigidBodyType::Dynamic)
            .then(|| {
                snapshot
                    .physics
                    .as_ref()
                    .and_then(|physics| physics.borrow().component_velocities(&body.id))
            })
            .flatten();
        if let Some((velocity, spin)) = velocities {
            record.insert("velocity".into(), numbers(&velocity));
            record.insert("spin".into(), numbers(&spin));
        }
    }
    let scene = &snapshot.lookup.scene;
    let object = &scene.objects[index];
    let volumes = force_volumes(snapshot, object);
    if !volumes.is_empty() {
        record.insert("force_volumes".into(), Json::Object(volumes));
    }
    let broken = broken_joints(snapshot, object);
    if !broken.is_empty() {
        record.insert("broken_joints".into(), Json::Array(broken));
    }
    let mut scripts = Map::new();
    for (column, key) in script_keys(scene, index) {
        let component = &object.components[column];
        let Some(slot) = snapshot.lookup.slot_index(&component.id) else {
            continue;
        };
        let Some(calls) = snapshot.calls.as_ref() else {
            continue;
        };
        let Some(target) = calls.ready(slot) else {
            continue;
        };
        let Some(function) = target.save_callback().cloned() else {
            continue;
        };
        calls.note_ran(slot);
        let value = {
            let _slot = push_slot_override(snapshot, slot);
            function.call::<Value>(())?
        };
        let place = || format!("on_save of {key} on \"{}\"", object.name);
        match value {
            Value::Nil => {}
            value @ Value::Table(_) => {
                let data = capture(value, 0, &mut HashSet::new(), remaining).map_err(|error| {
                    let problem = match error {
                        mlua::Error::RuntimeError(problem) => problem,
                        other => other.to_string(),
                    };
                    refuse(format!("{}: {problem}", place()))
                })?;
                scripts.insert(key, data);
            }
            other => {
                return Err(refuse(format!(
                    "{} returns a table or nil, not {}",
                    place(),
                    other.type_name()
                )))
            }
        }
    }
    if !scripts.is_empty() {
        record.insert("scripts".into(), Json::Object(scripts));
    }
    if !snapshot.loose.is_empty() {
        let bones = loose::state(snapshot, index);
        if !bones.is_empty() {
            record.insert("loose".into(), Json::Object(bones));
        }
    }
    if !looks.is_empty() {
        let state = look_state(snapshot, index, looks);
        if !state.is_empty() {
            record.insert("look_at".into(), Json::Object(state));
        }
    }
    Ok(())
}

/// The IDs of the Joints on `object` that have let go this Play.
fn broken_joints(
    snapshot: &CallbackSnapshot,
    object: &rot_scene::component_scene::ObjectNode,
) -> Vec<Json> {
    let Some(physics) = snapshot.physics.as_ref() else {
        return Vec::new();
    };
    joints(object)
        .filter(|id| physics.borrow().joint_broken(id))
        .map(|id| Json::String(id.to_owned()))
        .collect()
}

/// The authored Joints on `object`, by component ID.
fn joints(object: &rot_scene::component_scene::ObjectNode) -> impl Iterator<Item = &str> {
    object
        .components
        .iter()
        .filter(|component| matches!(component.kind, Component::Joint { .. }))
        .map(|component| component.id.as_str())
        .filter(|id| !crate::is_added_component(id))
}

/// Each Force Volume on `object` as it is now, by component ID: whether it
/// is on, its Force and its Drag, counting what scripts set this Play.
fn force_volumes(
    snapshot: &CallbackSnapshot,
    object: &rot_scene::component_scene::ObjectNode,
) -> Map<String, Json> {
    let mut volumes = Map::new();
    for component in &object.components {
        let Component::ForceVolume(volume) = &component.kind else {
            continue;
        };
        if crate::is_added_component(&component.id) {
            continue;
        }
        let (enabled, force, drag) = match snapshot.physics.as_ref() {
            Some(physics) => {
                let now =
                    physics
                        .borrow()
                        .force_volume_values(&component.id, component.enabled, volume);
                (now.enabled, now.force, now.drag)
            }
            None => (component.enabled, volume.force, volume.drag),
        };
        let mut saved = Map::new();
        saved.insert("enabled".into(), Json::Bool(enabled));
        saved.insert("force".into(), numbers(&force));
        saved.insert(
            "drag".into(),
            serde_json::Number::from_f64(f64::from(drag)).map_or(Json::Null, Json::Number),
        );
        volumes.insert(component.id.clone(), Json::Object(saved));
    }
    volumes
}

/// One saved object, or `None` for a spawned object that is gone.
fn record(
    snapshot: &CallbackSnapshot,
    id: &str,
    remaining: &mut usize,
    looks: &[(usize, &str)],
) -> mlua::Result<Option<Json>> {
    let session = &snapshot.lookup.session;
    let live = snapshot.lookup.ids.get(id).copied();
    let mut record = Map::new();
    if session.template_index(id).is_some() {
        record.insert("id".into(), Json::String(id.to_owned()));
        match live {
            Some(index) => fill(snapshot, index, &mut record, remaining, looks)?,
            None => {
                record.insert("destroyed".into(), Json::Bool(true));
            }
        }
        return Ok(Some(Json::Object(record)));
    }
    if let Some(part) = session.parts.owner(id) {
        record.insert("id".into(), Json::String(id.to_owned()));
        record.insert("part".into(), Json::String(part));
        match live {
            Some(index) => fill(snapshot, index, &mut record, remaining, looks)?,
            None => {
                record.insert("destroyed".into(), Json::Bool(true));
            }
        }
        return Ok(Some(Json::Object(record)));
    }
    let Some(index) = live else {
        return Ok(None);
    };
    let name = &snapshot.lookup.scene.objects[index].name;
    let Some(origin) = session.spawn_origin(id) else {
        let mut parent = snapshot.lookup.parents[index];
        while let Some(above) = parent {
            let above_id = &snapshot.lookup.scene.objects[above].id;
            if session.spawn_origin(above_id).is_some() {
                return Err(refuse(format!(
                    "host.save.objects: \"{name}\" is part of a spawned object; save its root"
                )));
            }
            parent = snapshot.lookup.parents[above];
        }
        return Err(refuse(format!(
            "host.save.objects: \"{name}\" came from host.net.spawn, which a save cannot hold"
        )));
    };
    record.insert("spawn".into(), Json::String(id.to_owned()));
    match origin {
        SpawnOrigin::Prefab(asset) => {
            record.insert("prefab".into(), Json::String(asset.to_string()))
        }
        SpawnOrigin::Template(template) => record.insert("template".into(), Json::String(template)),
    };
    if let Some(parent) = snapshot.lookup.parents[index] {
        let parent = &snapshot.lookup.scene.objects[parent].id;
        if session.template_index(parent).is_none() {
            // Below an object of a World Part it comes and goes with that.
            let Some(part) = session.parts.owner(parent) else {
                return Err(refuse(format!(
                    "host.save.objects: \"{name}\" was spawned under a spawned object"
                )));
            };
            record.insert("part".into(), Json::String(part));
        }
        record.insert("parent".into(), Json::String(parent.clone()));
    }
    fill(snapshot, index, &mut record, remaining, looks)?;
    Ok(Some(Json::Object(record)))
}

/// `host.save.objects(key, objects)`: stage the state of `objects` (a list
/// of Object handles, or a tag) under `key`. Returns how many were saved.
pub(crate) fn save(lua: &Lua, slot: &str, key: String, what: Value) -> mlua::Result<usize> {
    let snapshot = current_callback(lua)?;
    let guard = SavingGuard::enter()?;
    let chosen = choose(&snapshot, what)?;
    // The value rules allow up to a slot's 16 MiB; the call's own limit
    // is checked on the whole save below.
    let mut remaining = rot_support::save_data::MAX_SAVE_BYTES;
    let mut records = Vec::with_capacity(chosen.ids.len());
    let looks = look_ats(&snapshot);
    for id in &chosen.ids {
        if let Some(record) = record(&snapshot, id, &mut remaining, &looks)? {
            records.push(record);
        }
    }
    drop(guard);
    let count = records.len();
    // What an earlier save or restore holds of parts that are away stays.
    let ledger = &snapshot.lookup.session.parts;
    let place = (slot.to_owned(), key.clone());
    // One of them that was kept when its part left is among the chosen.
    let away = ledger.away(&place).into_iter();
    let chosen_ids: HashSet<&str> = chosen.ids.iter().map(String::as_str).collect();
    records.extend(away.filter(|record| {
        let spawn = record.get("spawn").and_then(Json::as_str);
        spawn.is_none_or(|id| !chosen_ids.contains(id))
    }));
    if records.len() > MAX_SAVED_OBJECTS {
        return Err(refuse(format!(
            "host.save.objects: {} objects with those of World Parts that are away; a call saves at most {MAX_SAVED_OBJECTS}",
            records.len()
        )));
    }
    let of_parts = part_records(&records);
    let mut saved = Map::new();
    saved.insert("format".into(), Json::String(OBJECTS_FORMAT.into()));
    let version = if of_parts.is_empty() {
        VERSION_WITHOUT_PARTS
    } else {
        OBJECTS_VERSION
    };
    saved.insert("version".into(), Json::from(version));
    if let Some(tag) = &chosen.tag {
        saved.insert("tag".into(), Json::String(tag.clone()));
    }
    saved.insert("objects".into(), Json::Array(records));
    let saved = Json::Object(saved);
    let bytes = serde_json::to_vec(&saved)
        .map_err(mlua::Error::external)?
        .len();
    if bytes > MAX_SAVED_BYTES {
        return Err(refuse(format!(
            "host.save.objects: {bytes} bytes; a call saves at most 4 MiB"
        )));
    }
    snapshot.scene.update_save(slot, move |data| {
        data.insert(key, saved);
    })?;
    ledger.remember(place, chosen.tag, of_parts.into_iter());
    Ok(count)
}

/// The records of World Parts' objects, by part and object ID.
fn part_records(records: &[Json]) -> Vec<(String, String, Json)> {
    let text =
        |record: &Json, field: &str| record.get(field).and_then(Json::as_str).map(str::to_owned);
    records
        .iter()
        .filter_map(|record| {
            let id = text(record, "id").or_else(|| text(record, "spawn"))?;
            Some((text(record, "part")?, id, record.clone()))
        })
        .collect()
}

/// A saved spawn to make again.
pub(crate) struct Respawn {
    /// Its ID when it was saved.
    pub(crate) id: String,
    origin: SpawnOrigin,
    parent: Option<String>,
    pose: Transform,
    enabled: bool,
    velocity: Option<([f32; 3], [f32; 3])>,
    scripts: Vec<(String, Json)>,
}

impl Respawn {
    /// Make its objects, of at most `remaining` rows.
    fn make(self, session: &ObjectSession, remaining: usize) -> mlua::Result<Made> {
        let parent = self.parent.as_deref();
        let refused = |error: String| refuse(format!("host.save.restore: {error}"));
        let mut objects = match &self.origin {
            SpawnOrigin::Prefab(asset) => MadeObjects::Prefab(
                session
                    .spawn_prefab(asset, self.pose, parent, remaining)
                    .map_err(refused)?,
            ),
            SpawnOrigin::Template(template) => {
                let index = session.template_index(template).expect("checked template");
                MadeObjects::Template(
                    session
                        .spawn(index, self.pose, parent, remaining)
                        .map_err(refused)?,
                )
            }
        };
        let rows = match &mut objects {
            MadeObjects::Prefab(instance) => &mut instance.objects,
            MadeObjects::Template(objects) => objects,
        };
        rows[0].enabled = self.enabled;
        let rows = rows.iter().map(|object| 1 + object.components.len()).sum();
        Ok(Made {
            saved: self.id,
            objects,
            rows,
            velocity: self.velocity,
            scripts: self.scripts,
        })
    }

    /// Why this game cannot make it, if it cannot.
    fn missing(&self, session: &ObjectSession) -> Option<String> {
        let (known, name) = match &self.origin {
            SpawnOrigin::Prefab(asset) => (session.has_runtime_prefab(asset), &**asset),
            SpawnOrigin::Template(template) => {
                (session.template_index(template).is_some(), &**template)
            }
        };
        (!known).then(|| format!("host.save.restore: \"{name}\" is not in this game to spawn"))
    }

    /// Queue it beside the part it stands in. `Err` says why it cannot be.
    pub(crate) fn queue(
        self,
        topology: &mut TopologyEdits,
        session: &ObjectSession,
    ) -> Result<Option<ObjectLoad>, String> {
        if let Some(problem) = self.missing(session) {
            return Err(problem);
        }
        let made = self.make(session, topology.remaining_queue_rows(false));
        let made = made.map_err(|error| match error {
            mlua::Error::RuntimeError(problem) => problem,
            other => other.to_string(),
        })?;
        Ok(made.queue(topology, session, false))
    }
}

/// A spawn a restore made and has yet to queue.
struct Made {
    /// Its ID when it was saved.
    saved: String,
    objects: MadeObjects,
    rows: usize,
    velocity: Option<([f32; 3], [f32; 3])>,
    scripts: Vec<(String, Json)>,
}

enum MadeObjects {
    Prefab(rot_scene::component_scene::RuntimePrefabInstance),
    Template(Vec<rot_scene::component_scene::ObjectNode>),
}

impl Made {
    /// Queue it, and return what follows once it exists.
    fn queue(
        self,
        topology: &mut TopologyEdits,
        session: &ObjectSession,
        for_others: bool,
    ) -> Option<ObjectLoad> {
        let root = match self.objects {
            MadeObjects::Prefab(instance) => {
                let root = instance.objects[0].id.clone();
                topology.spawn_prefab(instance, for_others);
                root
            }
            MadeObjects::Template(objects) => {
                let root = objects[0].id.clone();
                topology.spawn(objects, for_others);
                root
            }
        };
        session.parts.renamed(&self.saved, &root);
        (self.velocity.is_some() || !self.scripts.is_empty()).then_some(ObjectLoad {
            object: root,
            velocity: self.velocity,
            broken_joints: Vec::new(),
            scripts: self.scripts,
        })
    }
}

/// Put a World Part's objects as `records` have them before they join the
/// scene, so nobody sees them otherwise. Returns what follows once they
/// exist (velocities, broken joints and the scripts' data) and the spawns
/// to make again below them.
pub(crate) fn put_back(
    records: &[Json],
    objects: &mut Vec<rot_scene::component_scene::ObjectNode>,
) -> (Vec<ObjectLoad>, Vec<Respawn>) {
    let mut loads = Vec::new();
    let mut spawns = Vec::new();
    let mut gone = HashSet::new();
    for record in records
        .iter()
        .filter_map(|record| Record::read(record).ok())
    {
        let id = match record.who {
            Who::Part { id, .. } => id,
            Who::Spawn {
                id, origin, parent, ..
            } => {
                let pose = record.pose.filter(|pose| pose.validate().is_ok());
                if let (Some(pose), Some(enabled)) = (pose, record.enabled) {
                    spawns.push(Respawn {
                        id,
                        origin,
                        parent,
                        pose,
                        enabled,
                        velocity: record.velocity,
                        scripts: record.scripts,
                    });
                }
                continue;
            }
            Who::Authored(_) => continue,
        };
        let Some(object) = objects.iter_mut().find(|object| object.id == id) else {
            continue;
        };
        if record.destroyed {
            gone.insert(id);
            continue;
        }
        if let Some(pose) = record.pose.filter(|pose| pose.validate().is_ok()) {
            object.transform = pose;
        }
        object.enabled = record.enabled.unwrap_or(object.enabled);
        for component in &mut object.components {
            let here = component.id.as_str();
            match &mut component.kind {
                Component::ForceVolume(volume) => {
                    let saved = record.force_volumes.iter().find(|(id, _)| id == here);
                    if let Some((_, saved)) = saved {
                        component.enabled = saved.enabled;
                        volume.force = saved.force;
                        volume.drag = saved.drag;
                    }
                }
                Component::LookAt(look) => {
                    let saved = record.looks.iter().find(|(id, _)| id == here);
                    if let Some((_, saved)) = saved {
                        look.weight = saved.weight;
                    }
                }
                _ => {}
            }
        }
        if record.velocity.is_some()
            || !record.broken_joints.is_empty()
            || !record.scripts.is_empty()
        {
            loads.push(ObjectLoad {
                object: id,
                velocity: record.velocity,
                broken_joints: record.broken_joints,
                scripts: record.scripts,
            });
        }
    }
    while !gone.is_empty() {
        let before = objects.len();
        objects.retain(|object| {
            let goes = gone.contains(&object.id)
                || object.parent.as_ref().is_some_and(|id| gone.contains(id));
            if goes {
                gone.insert(object.id.clone());
            }
            !goes
        });
        if objects.len() == before {
            break;
        }
    }
    // One below an object that has gone, or that was kept, has no place.
    spawns.retain(|spawn| {
        let parent = spawn.parent.as_deref();
        parent.is_some_and(|parent| objects.iter().any(|object| object.id == parent))
    });
    (loads, spawns)
}

/// Who a saved record names.
enum Who {
    Authored(String),
    /// An object a World Part brings.
    Part {
        id: String,
        part: String,
    },
    Spawn {
        id: String,
        origin: SpawnOrigin,
        parent: Option<String>,
        /// The World Part whose object is the parent.
        part: Option<String>,
    },
}

/// One saved object, read back and checked.
struct Record {
    who: Who,
    destroyed: bool,
    pose: Option<Transform>,
    enabled: Option<bool>,
    velocity: Option<([f32; 3], [f32; 3])>,
    force_volumes: Vec<(String, SavedVolume)>,
    broken_joints: Vec<String>,
    scripts: Vec<(String, Json)>,
    looks: Vec<(String, SavedLook)>,
    loose: Vec<loose::SavedBone>,
}

/// A Force Volume's saved switch, Force and Drag.
#[derive(Clone, Copy)]
struct SavedVolume {
    enabled: bool,
    force: [f32; 3],
    drag: f32,
}

impl SavedVolume {
    fn read(id: &str, value: &Json) -> Result<Self, String> {
        let bad = || format!("force volume {id:?} is not a switch, force and drag");
        let Json::Object(saved) = value else {
            return Err(bad());
        };
        if saved
            .keys()
            .any(|key| !matches!(key.as_str(), "enabled" | "force" | "drag"))
        {
            return Err(bad());
        }
        let Some(Json::Bool(enabled)) = saved.get("enabled") else {
            return Err(bad());
        };
        let force = three(saved, "force")?.ok_or_else(bad)?;
        let drag = saved.get("drag").and_then(Json::as_f64).ok_or_else(bad)? as f32;
        if !force
            .iter()
            .all(|axis| rot_scene::force_volume::ForceVolume::force_in_range(*axis))
            || !rot_scene::force_volume::ForceVolume::drag_in_range(drag)
        {
            return Err(bad());
        }
        Ok(Self {
            enabled: *enabled,
            force,
            drag,
        })
    }
}

/// One Look At's saved weight, target and turn.
struct SavedLook {
    weight: f32,
    target: Option<String>,
    aim: [f64; 2],
}

impl SavedLook {
    fn read(value: &Json) -> Result<Self, String> {
        let bad = || "a look_at entry needs weight 0..1, target and aim [a, b]".to_owned();
        let Json::Object(entry) = value else {
            return Err(bad());
        };
        if entry
            .keys()
            .any(|key| !matches!(key.as_str(), "weight" | "target" | "aim"))
        {
            return Err(bad());
        }
        let weight = entry
            .get("weight")
            .and_then(Json::as_f64)
            .filter(|weight| (0.0..=1.0).contains(weight))
            .ok_or_else(bad)? as f32;
        let target = match entry.get("target") {
            Some(Json::Null) => None,
            Some(Json::String(id)) => Some(id.clone()),
            _ => return Err(bad()),
        };
        let aim = match entry.get("aim") {
            Some(Json::Array(values)) if values.len() == 2 => {
                let mut aim = [0.0; 2];
                for (slot, value) in aim.iter_mut().zip(values) {
                    *slot = value
                        .as_f64()
                        .filter(|value| value.is_finite())
                        .ok_or_else(bad)?;
                }
                aim
            }
            _ => return Err(bad()),
        };
        Ok(Self {
            weight,
            target,
            aim,
        })
    }
}

const FIELDS: [&str; 18] = [
    "id",
    "part",
    "destroyed",
    "spawn",
    "prefab",
    "template",
    "parent",
    "position",
    "rotation",
    "scale",
    "enabled",
    "velocity",
    "spin",
    "force_volumes",
    "broken_joints",
    "scripts",
    "look_at",
    "loose",
];

fn text(record: &Map<String, Json>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None => Ok(None),
        Some(Json::String(value)) if !value.is_empty() => Ok(Some(value.clone())),
        Some(_) => Err(format!("{field} is not text")),
    }
}

fn three(record: &Map<String, Json>, field: &str) -> Result<Option<[f32; 3]>, String> {
    let Some(value) = record.get(field) else {
        return Ok(None);
    };
    let bad = || format!("{field} is not three numbers");
    let Json::Array(values) = value else {
        return Err(bad());
    };
    if values.len() != 3 {
        return Err(bad());
    }
    let mut out = [0.0f32; 3];
    for (slot, value) in out.iter_mut().zip(values) {
        let number = value.as_f64().ok_or_else(bad)? as f32;
        if !number.is_finite() {
            return Err(bad());
        }
        *slot = number;
    }
    Ok(Some(out))
}

impl Record {
    fn read(value: &Json) -> Result<Self, String> {
        let Json::Object(record) = value else {
            return Err("an entry is not a table".into());
        };
        if let Some(field) = record.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!("unknown field {field:?}"));
        }
        let destroyed = match record.get("destroyed") {
            None => false,
            Some(Json::Bool(true)) => true,
            Some(_) => return Err("destroyed is not true".into()),
        };
        let part = text(record, "part")?;
        let who = match (text(record, "id")?, text(record, "spawn")?) {
            (Some(id), None) => match part {
                Some(part) => Who::Part { id, part },
                None => Who::Authored(id),
            },
            (None, Some(id)) if !destroyed => {
                let origin = match (text(record, "prefab")?, text(record, "template")?) {
                    (Some(asset), None) => SpawnOrigin::Prefab(asset.into()),
                    (None, Some(template)) => SpawnOrigin::Template(template),
                    _ => return Err(format!("spawn {id:?} needs one prefab or template")),
                };
                Who::Spawn {
                    id,
                    origin,
                    parent: text(record, "parent")?,
                    part,
                }
            }
            _ => return Err("an entry needs one id or spawn".into()),
        };
        if destroyed {
            if record.len() > 2 + usize::from(record.contains_key("part")) {
                return Err("a destroyed entry holds only its id".into());
            }
            return Ok(Self {
                who,
                destroyed,
                pose: None,
                enabled: None,
                velocity: None,
                force_volumes: Vec::new(),
                broken_joints: Vec::new(),
                scripts: Vec::new(),
                looks: Vec::new(),
                loose: Vec::new(),
            });
        }
        let pose = match (
            three(record, "position")?,
            three(record, "rotation")?,
            three(record, "scale")?,
        ) {
            (Some(translation), Some(rotation), Some(scale)) => Some(Transform {
                translation,
                rotation,
                scale,
            }),
            _ => return Err("an entry needs position, rotation and scale".into()),
        };
        let enabled = match record.get("enabled") {
            Some(Json::Bool(enabled)) => Some(*enabled),
            _ => return Err("enabled is not true or false".into()),
        };
        let velocity = match (three(record, "velocity")?, three(record, "spin")?) {
            (Some(velocity), Some(spin)) => Some((velocity, spin)),
            (None, None) => None,
            _ => return Err("velocity and spin go together".into()),
        };
        let force_volumes = match record.get("force_volumes") {
            None => Vec::new(),
            Some(Json::Object(volumes)) => volumes
                .iter()
                .map(|(id, saved)| Ok((id.clone(), SavedVolume::read(id, saved)?)))
                .collect::<Result<_, String>>()?,
            Some(_) => return Err("force_volumes is not a table".into()),
        };
        let broken_joints = match record.get("broken_joints") {
            None => Vec::new(),
            Some(Json::Array(joints)) => joints
                .iter()
                .map(|id| id.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or("broken_joints is not a list of IDs")?,
            Some(_) => return Err("broken_joints is not a list of IDs".into()),
        };
        let scripts = match record.get("scripts") {
            None => Vec::new(),
            Some(Json::Object(scripts)) => scripts
                .iter()
                .map(|(key, data)| match data {
                    Json::Object(_) | Json::Array(_) => Ok((key.clone(), data.clone())),
                    _ => Err(format!("script data for {key:?} is not a table")),
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err("scripts is not a table".into()),
        };
        let looks = match record.get("look_at") {
            None => Vec::new(),
            Some(Json::Object(looks)) => looks
                .iter()
                .map(|(id, entry)| Ok((id.clone(), SavedLook::read(entry)?)))
                .collect::<Result<_, String>>()?,
            Some(_) => return Err("look_at is not a table".into()),
        };
        Ok(Self {
            who,
            destroyed,
            pose,
            enabled,
            velocity,
            force_volumes,
            broken_joints,
            scripts,
            looks,
            loose: loose::read(record.get("loose"))?,
        })
    }
}

/// A saved object list, checked before anything is changed.
struct Saved {
    tag: Option<String>,
    records: Vec<Record>,
}

impl Saved {
    fn read(value: &Json) -> Result<Self, String> {
        let Json::Object(saved) = value else {
            return Err("it is not a saved object list".into());
        };
        if saved.get("format").and_then(Json::as_str) != Some(OBJECTS_FORMAT) {
            return Err("it is not a saved object list".into());
        }
        match saved.get("version").and_then(Json::as_u64) {
            Some(VERSION_WITHOUT_PARTS..=OBJECTS_VERSION) => {}
            Some(version) if version > OBJECTS_VERSION => {
                return Err(format!(
                    "it was saved by a newer version ({version}); this game reads {OBJECTS_VERSION}"
                ))
            }
            _ => return Err("its version is damaged".into()),
        }
        if let Some(field) = saved
            .keys()
            .find(|key| !matches!(key.as_str(), "format" | "version" | "tag" | "objects"))
        {
            return Err(format!("it is damaged: unknown field {field:?}"));
        }
        let tag = match saved.get("tag") {
            None => None,
            Some(Json::String(tag)) => Some(tag.clone()),
            Some(_) => return Err("it is damaged: tag is not text".into()),
        };
        let Some(Json::Array(objects)) = saved.get("objects") else {
            return Err("it is damaged: objects is not a list".into());
        };
        if objects.len() > MAX_SAVED_OBJECTS {
            return Err(format!(
                "it is damaged: more than {MAX_SAVED_OBJECTS} objects"
            ));
        }
        let records = objects
            .iter()
            .map(Record::read)
            .collect::<Result<_, _>>()
            .map_err(|error| format!("it is damaged: {error}"))?;
        Ok(Self { tag, records })
    }
}

/// What a restore does to one live object.
struct Set {
    index: usize,
    pose: Transform,
    enabled: bool,
    velocity: Option<([f32; 3], [f32; 3])>,
    force_volumes: Vec<(String, SavedVolume)>,
    broken_joints: Vec<String>,
    scripts: Vec<(String, Json)>,
    looks: Vec<(String, SavedLook)>,
    loose: Vec<loose::SavedBone>,
}

/// `host.save.restore(key)`: put the objects saved under `key` back.
/// Returns false when nothing is saved under it.
pub(crate) fn restore(lua: &Lua, slot: &str, key: &str) -> mlua::Result<bool> {
    let snapshot = current_callback(lua)?;
    let Some(held) = snapshot
        .scene
        .with_save_data(slot, |data| data.get(key).cloned())?
    else {
        return Ok(false);
    };
    let saved = Saved::read(&held)
        .map_err(|problem| refuse(format!("host.save.restore: {key:?}: {problem}")))?;
    let lookup = &snapshot.lookup;
    let session = &lookup.session;
    let mut warnings = Vec::new();
    let mut destroy = Vec::<String>::new();
    let mut sets = Vec::new();
    let mut matched = HashSet::new();
    let mut spawns = Vec::new();
    for record in saved.records {
        let Record {
            who,
            destroyed,
            pose,
            enabled,
            velocity,
            force_volumes,
            broken_joints,
            scripts,
            looks,
            loose,
        } = record;
        let live = match &who {
            Who::Authored(id) | Who::Part { id, .. } => lookup.ids.get(id).copied(),
            Who::Spawn { id, origin, .. } => lookup
                .ids
                .get(id)
                .copied()
                .filter(|_| !matched.contains(id))
                .filter(|_| session.spawn_origin(id).as_ref() == Some(origin)),
        };
        if destroyed {
            if let (Some(_), Who::Authored(id) | Who::Part { id, .. }) = (live, &who) {
                destroy.push(id.clone());
            }
            continue;
        }
        let pose = pose.expect("a kept entry has a pose");
        let enabled = enabled.expect("a kept entry has a switch");
        if let Some(index) = live {
            if let Some(reason) = lookup.protected.get(&index) {
                if !same_transform(&snapshot.transforms[index], &pose) {
                    return Err(refuse(format!("host.save.restore: {reason}")));
                }
            }
            if let Who::Spawn { id, .. } = &who {
                matched.insert(id.clone());
            }
            sets.push(Set {
                index,
                pose,
                enabled,
                velocity,
                force_volumes,
                broken_joints,
                scripts,
                looks,
                loose,
            });
            continue;
        }
        match who {
            Who::Authored(id) if session.template_index(&id).is_some() => warnings.push(format!(
                "host.save.restore: \"{id}\" was destroyed and does not come back"
            )),
            // It waits for its part, unless it went before the save.
            Who::Part { part, .. } if !session.parts.is_placed(&part) => {}
            Who::Part { id, .. } => warnings.push(format!(
                "host.save.restore: \"{id}\" was destroyed and comes back with its World Part"
            )),
            Who::Authored(id) => warnings.push(format!(
                "host.save.restore: saved object \"{id}\" is not in this scene"
            )),
            Who::Spawn {
                id,
                origin,
                parent,
                part,
            } => {
                let lives = parent.as_ref().is_none_or(|id| lookup.ids.contains_key(id));
                // It waits for the part it stands in.
                if !lives && part.is_some_and(|part| !session.parts.is_placed(&part)) {
                    continue;
                }
                let spawn = Respawn {
                    id,
                    origin,
                    parent,
                    pose,
                    enabled,
                    velocity,
                    scripts,
                };
                if let Some(problem) = spawn.missing(session) {
                    warnings.push(problem);
                    continue;
                }
                if let Some(parent) = &spawn.parent {
                    if !lives || destroy.contains(parent) {
                        let name = match &spawn.origin {
                            SpawnOrigin::Prefab(asset) => &**asset,
                            SpawnOrigin::Template(template) => template,
                        };
                        warnings.push(format!(
                            "host.save.restore: \"{name}\" has no parent \"{parent}\" to spawn under"
                        ));
                        continue;
                    }
                }
                spawns.push(spawn);
            }
        }
    }
    // A tag save also covers spawns made since: those it does not hold go.
    if let Some(tag) = &saved.tag {
        if let Some(live) = lookup.tags.get(tag) {
            let mut covered: Vec<usize> = live.clone();
            covered.sort_unstable();
            for index in covered {
                let id = &lookup.scene.objects[index].id;
                if session.spawn_origin(id).is_some() && !matched.contains(id) {
                    destroy.push(id.clone());
                }
            }
        }
    }
    // Make every spawn before staging anything, so a refusal stages none.
    let mut topology = snapshot.topology.borrow_mut();
    let (for_others, mut remaining) = snapshot.spawn_room(&topology);
    let mut made = Vec::with_capacity(spawns.len());
    for spawn in spawns {
        let spawn = spawn.make(session, remaining)?;
        remaining = remaining.saturating_sub(spawn.rows);
        made.push(spawn);
    }
    // What the save has of parts is what they come back with, by the IDs
    // its spawns have from now on.
    let of_parts = held.get("objects").and_then(Json::as_array);
    session.parts.remember(
        (slot.to_owned(), key.to_owned()),
        saved.tag.clone(),
        part_records(of_parts.map_or(&[], Vec::as_slice)).into_iter(),
    );
    let mut loads = Vec::new();
    if !made.is_empty() || !destroy.is_empty() {
        for id in &destroy {
            topology.destroy(id);
        }
        for spawn in made {
            loads.extend(spawn.queue(&mut topology, session, for_others));
        }
        topology.attribute(snapshot.active_binding_id());
        snapshot.topology_dirty.set(true);
    }
    drop(topology);
    let look_ids = look_ats(&snapshot);
    for set in sets {
        let Set {
            index,
            pose,
            enabled,
            velocity,
            force_volumes,
            broken_joints,
            scripts,
            looks,
            loose,
        } = set;
        snapshot.stage_object_transform(index, pose);
        snapshot.stage_object_enabled(index, enabled);
        snapshot.writes_dirty.set(true);
        let mut writes = snapshot.writes.borrow_mut();
        if let (Some((velocity, spin)), Some(&body)) =
            (velocity, lookup.first_rigid_body_indices.get(&index))
        {
            let write = writes
                .rigid_bodies
                .entry(lookup.rigid_bodies[body].id.clone())
                .or_default();
            write.velocity = Some(velocity);
            write.angular_velocity = Some(spin);
        }
        for (id, saved) in force_volumes {
            let here = lookup.scene.objects[index]
                .components
                .iter()
                .any(|component| {
                    component.id == id && matches!(component.kind, Component::ForceVolume(_))
                });
            if here {
                use crate::physics::force_volume::VolumeCommand;
                writes.force_volumes.extend([
                    (id.clone(), VolumeCommand::Enabled(saved.enabled)),
                    (id.clone(), VolumeCommand::Force(saved.force)),
                    (id, VolumeCommand::Drag(saved.drag)),
                ]);
            }
        }
        // A joint that broke since the save is whole again.
        let object = &lookup.scene.objects[index];
        writes.joint_restores.extend(
            joints(object).map(|id| (id.to_owned(), broken_joints.iter().any(|saved| saved == id))),
        );
        for (id, look) in looks {
            let known = look_ids.iter().any(|&(_, known)| known == id);
            if !known {
                warnings.push(format!(
                    "host.save.restore: saved Look At \"{id}\" is not in this scene"
                ));
                continue;
            }
            let target = look.target.and_then(|target| match lookup.ids.get(&target) {
                Some(&row) => Some((target, row)),
                None => {
                    warnings.push(format!(
                        "host.save.restore: Look At \"{id}\" target \"{target}\" is not in this scene"
                    ));
                    None
                }
            });
            writes.two_bone_ik_weights.insert(id.clone(), look.weight);
            let entry = writes.look_at.entry(id).or_default();
            entry.target = Some(target);
            entry.aim = Some(look.aim);
        }
        if !loose.is_empty() || !snapshot.loose.is_empty() || !writes.loose.is_empty() {
            warnings.extend(loose::stage(&snapshot, &mut writes, index, loose));
        }
        if !scripts.is_empty() {
            loads.push(ObjectLoad {
                object: lookup.scene.objects[index].id.clone(),
                velocity: None,
                broken_joints: Vec::new(),
                scripts,
            });
        }
    }
    if !loads.is_empty() {
        snapshot.scene.stage_loads(loads);
    }
    drop(snapshot);
    for warning in warnings {
        push_script_log(
            lua,
            ScriptLogLevel::Warning,
            Value::String(lua.create_string(warning)?),
        )?;
    }
    Ok(true)
}

impl CallbackSnapshot {
    /// Stage a local transform for the object at `index`, in call order
    /// when a batched update is running, as `Object:set_transform` does.
    pub(super) fn stage_object_transform(&self, index: usize, transform: Transform) {
        self.writes_dirty.set(true);
        self.transforms_dirty.set(true);
        let cursor = self.current_cursor();
        let mut writes = self.writes.borrow_mut();
        if self.batch_state.is_some() && self.batch_override_depth.get() == 0 {
            writes.transform_log.push((cursor, index, transform));
        } else if let Some(cursor) = self.call_cursor.get() {
            // A callee of a batched update writes at its caller's place.
            writes.transform_log.push((cursor, index, transform));
        } else {
            writes.transforms.insert(index, transform);
        }
    }

    /// Let go of joints that had broken when their object was saved.
    pub(crate) fn stage_broken_joints(&self, joints: &[String]) {
        self.writes_dirty.set(true);
        let broken = joints.iter().map(|id| (id.clone(), true));
        self.writes.borrow_mut().joint_restores.extend(broken);
    }

    /// Stage a respawned body's saved velocity and spin, at the tick after
    /// its restore, when it exists.
    pub(crate) fn stage_loaded_velocity(&self, object: usize, velocity: ([f32; 3], [f32; 3])) {
        let Some(&body) = self.lookup.first_rigid_body_indices.get(&object) else {
            return;
        };
        let body = &self.lookup.rigid_bodies[body];
        if body.body_type != RigidBodyType::Dynamic {
            return;
        }
        self.writes_dirty.set(true);
        let mut writes = self.writes.borrow_mut();
        let write = writes.rigid_bodies.entry(body.id.clone()).or_default();
        write.velocity = Some(velocity.0);
        write.angular_velocity = Some(velocity.1);
    }
}

/// The Script component on the object at `index` each saved table goes
/// to, with the table, in the object's component order.
pub(crate) fn load_targets<'a>(
    scene: &ComponentScene,
    index: usize,
    scripts: &'a [(String, Json)],
) -> Vec<(String, &'a Json)> {
    script_keys(scene, index)
        .into_iter()
        .filter_map(|(column, key)| {
            scripts
                .iter()
                .find(|(saved, _)| *saved == key)
                .map(|(_, data)| (scene.objects[index].components[column].id.clone(), data))
        })
        .collect()
}

impl Module {
    pub(crate) fn handles_load(&self) -> bool {
        self.on_load.is_some()
    }

    /// `on_load(transform, properties, data, host)`, where `data` is a
    /// fresh copy of what this script's `on_save` returned.
    pub(crate) fn invoke_load(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        data: &Json,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self.on_load.as_ref().expect("checked load callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let lua = &engine.lua;
            let pose = transform_table(lua, transform)?;
            let data = crate::lua_json::to_lua(lua, data, None)?;
            engine.profile_callback(Profile::Load, callback, Some(&self.source_hash), || {
                callback.call::<()>((&pose, &self.props, data, &self.host))
            })?;
            Ok(pose)
        };
        let output =
            invoke().map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        read_transform(&output)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }
}
