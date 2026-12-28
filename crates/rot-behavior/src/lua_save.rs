//! Lua save namespaces and Play-session save transactions.
use mlua::{Lua, Table, Value};
use rot_support::save_data::{
    slot_id, validate_size, LoadedSlot, Recovery, SaveMap, SaveStore, SlotRevision,
    FIRST_SAVE_VERSION, MAX_SAVE_BYTES,
};
use serde_json::{Number, Value as Json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::sync::Arc;

use crate::lua_component::{current_callback, read_only_table};
use crate::lua_json::to_lua;
use crate::save_upgrade;

const SAVE_NULL: &str = "Save data contains an unsupported null value";

pub(super) const DEFAULT_SLOT: &str = "default";
pub(super) const SETTINGS_KEY: &str = "rot.settings";

#[derive(Clone, Debug, Default)]
pub(super) struct SaveSession {
    pub(super) store: Option<SaveStore>,
    slots: BTreeMap<String, SaveSlot>,
    warnings: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct SaveSlot {
    data: Arc<SaveMap>,
    /// The Save Version the slot is at; the project's once upgraded.
    version: u32,
    /// The file's check value did not match when it was read.
    edited: bool,
    /// The scripts have been told so.
    edit_told: bool,
    /// The slot was read with an older version and nothing to upgrade it,
    /// or its upgrade failed: what was last said about it.
    upgrade_problem: Option<String>,
    revision: SlotRevision,
    dirty: bool,
    needs_quarantine: bool,
    last_error: Option<String>,
}

impl SaveSession {
    /// The Save Version of the project; 1 without a store.
    pub(super) fn version(&self) -> u32 {
        self.store
            .as_ref()
            .map_or(FIRST_SAVE_VERSION, |store| store.rules().version)
    }

    /// The Save Version `id` is at, reading it if nothing has.
    pub(super) fn slot_version(&mut self, id: &str) -> io::Result<u32> {
        Ok(self.slot(id)?.version)
    }

    /// Whether `id`'s file was changed outside the game, reading it if
    /// nothing has. It stays so for the run, whatever the game writes.
    pub(super) fn slot_edited(&mut self, id: &str) -> io::Result<bool> {
        Ok(self.slot(id)?.edited)
    }

    /// Edited slots no script has been told about.
    pub(super) fn untold_edits(&self) -> Vec<String> {
        self.slots
            .iter()
            .filter(|(_, slot)| slot.edited && !slot.edit_told)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(super) fn edits_told(&mut self, ids: Vec<String>) {
        for id in ids {
            if let Some(slot) = self.slots.get_mut(&id) {
                slot.edit_told = true;
            }
        }
    }

    pub(super) fn data(&mut self, id: &str) -> io::Result<&Arc<SaveMap>> {
        Ok(&self.slot(id)?.data)
    }

    fn slot(&mut self, id: &str) -> io::Result<&mut SaveSlot> {
        use std::collections::btree_map::Entry;
        let project = self.version();
        Ok(match self.slots.entry(id.to_owned()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let Some(store) = &self.store else {
                    return Ok(entry.insert(SaveSlot {
                        version: project,
                        ..SaveSlot::default()
                    }));
                };
                let LoadedSlot {
                    data,
                    version,
                    edited,
                    revision,
                    recovery,
                    needs_quarantine,
                } = store.load(id)?;
                if let Some(recovery) = recovery {
                    let detail = match recovery {
                        Recovery::Backup => "opened the last valid backup",
                        Recovery::Empty => "started empty and retained the damaged files",
                    };
                    self.warnings.push(format!("Save slot {id:?} {detail}."));
                }
                entry.insert(SaveSlot {
                    data: Arc::new(data),
                    version,
                    edited,
                    revision,
                    needs_quarantine,
                    ..SaveSlot::default()
                })
            }
        })
    }

    /// Say once that an old slot was not upgraded, and why.
    pub(super) fn upgrade_problem(&mut self, id: &str, problem: String) {
        if let Ok(slot) = self.slot(id) {
            if slot.upgrade_problem.as_ref() != Some(&problem) {
                slot.upgrade_problem = Some(problem.clone());
                self.warn(problem);
            }
        }
    }

    pub(super) fn names(&self) -> io::Result<BTreeSet<String>> {
        let mut names = self
            .store
            .as_ref()
            .map(SaveStore::slots)
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .collect::<BTreeSet<_>>();
        names.extend(
            self.slots
                .iter()
                .filter(|(_, slot)| slot.dirty)
                .map(|(id, _)| id.clone()),
        );
        Ok(names)
    }

    pub(super) fn commit(&mut self, updates: SaveUpdates) {
        for (id, StagedSlot { data, version }) in updates {
            // Staging loaded this slot and pinned its revision even if it was new.
            let slot = self.slots.entry(id).or_default();
            if slot.version != version || slot.data != data {
                slot.data = data;
                slot.version = version;
                slot.dirty = true;
                slot.last_error = None;
            }
        }
    }

    pub(super) fn settings(&mut self) -> SaveMap {
        if self.store.is_none() {
            return SaveMap::new();
        }
        match self.data(DEFAULT_SLOT) {
            Ok(data) => data
                .get(SETTINGS_KEY)
                .and_then(Json::as_object)
                .cloned()
                .unwrap_or_default(),
            Err(error) => {
                self.warn(format!("Could not read saved settings: {error}."));
                SaveMap::new()
            }
        }
    }

    pub(super) fn update_settings(&mut self, update: impl FnOnce(&mut SaveMap)) {
        if self.store.is_none() {
            return;
        }
        let mut settings = self.settings();
        update(&mut settings);
        // The engine's own settings are written at whatever version the slot
        // is at, so they never pass an old slot off as upgraded.
        let result = self.slot(DEFAULT_SLOT).map(|slot| {
            let mut data = slot.data.as_ref().clone();
            if settings.is_empty() {
                data.remove(SETTINGS_KEY);
            } else {
                data.insert(SETTINGS_KEY.into(), Json::Object(settings));
            }
            (data, slot.version)
        });
        match result.and_then(|(data, version)| {
            validate_size(&data)?;
            Ok(StagedSlot {
                data: Arc::new(data),
                version,
            })
        }) {
            Ok(staged) => self.commit([(DEFAULT_SLOT.into(), staged)].into()),
            Err(error) => self.warn(format!("Could not stage saved settings: {error}.")),
        }
    }

    fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    pub(super) fn flush(&mut self) -> Vec<String> {
        let mut warnings = std::mem::take(&mut self.warnings);
        let Some(store) = &self.store else {
            return warnings;
        };
        for (name, slot) in self
            .slots
            .iter_mut()
            .filter(|(_, slot)| slot.dirty || slot.needs_quarantine)
        {
            let result = if slot.dirty {
                store.publish(name, &mut slot.revision, &slot.data, slot.version)
            } else {
                store
                    .quarantine_empty(name, &slot.revision)
                    .map(|revision| slot.revision = revision)
            };
            match result {
                Ok(()) => {
                    slot.dirty = false;
                    slot.needs_quarantine = false;
                    slot.last_error = None;
                }
                Err(error) => {
                    let detail = error.to_string();
                    if slot.last_error.as_ref() != Some(&detail) {
                        warnings.push(format!("Could not publish save slot {name:?}: {detail}."));
                        slot.last_error = Some(detail);
                    }
                }
            }
        }
        warnings
    }
}

/// A slot's contents as a tick leaves them, to commit with it.
#[derive(Clone, Debug)]
pub(super) struct StagedSlot {
    pub(super) data: Arc<SaveMap>,
    pub(super) version: u32,
}

pub(super) type SaveUpdates = BTreeMap<String, StagedSlot>;

/// What `host.save.restore` hands one object at the start of the next
/// tick: a respawned body's velocity and spin, and the table each of its
/// scripts' `on_save` returned, by script key (see `save_objects`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObjectLoad {
    pub(crate) object: String,
    pub(crate) velocity: Option<([f32; 3], [f32; 3])>,
    pub(crate) scripts: Vec<(String, Json)>,
}

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let table = slot_functions(lua, Arc::from(DEFAULT_SLOT))?;
    table.raw_set(
        "slot",
        lua.create_function(|lua, name: Value| {
            // Handle creation is lazy, so selecting a name creates no slot.
            current_callback(lua)?;
            let id = slot_id(&text(name, "slot name")?).map_err(mlua::Error::external)?;
            read_only_table(lua, &slot_functions(lua, id.into())?)
        })?,
    )?;
    table.raw_set(
        "slots",
        lua.create_function(|lua, ()| {
            let names = current_callback(lua)?.scene.save_names()?;
            lua.create_sequence_from(names)
        })?,
    )?;
    table.raw_set(
        "on_upgrade",
        lua.create_function(|lua, handler: Value| save_upgrade::register(lua, handler))?,
    )?;
    table.raw_set(
        "version",
        lua.create_function(|lua, name: Value| {
            let id = named_slot(name)?;
            current_callback(lua)?.scene.save_version(&id)
        })?,
    )?;
    table.raw_set(
        "edited",
        lua.create_function(|lua, name: Value| {
            let id = named_slot(name)?;
            current_callback(lua)?.scene.save_edited(&id)
        })?,
    )?;
    read_only_table(lua, &table)
}

fn slot_functions(lua: &Lua, id: Arc<str>) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, 6)?;
    let slot = id.clone();
    table.raw_set(
        "get",
        lua.create_function(move |lua, (key, default): (Value, Value)| {
            let key = save_key(&slot, key)?;
            save_upgrade::before_use(lua, &slot)?;
            let callback = current_callback(lua)?;
            callback.scene.with_save_data(&slot, |data| {
                data.get(&key)
                    .map_or(Ok(default), |value| to_lua(lua, value, Some(SAVE_NULL)))
            })?
        })?,
    )?;
    let slot = id.clone();
    table.raw_set(
        "set",
        lua.create_function(move |lua, (key, value): (Value, Value)| {
            let key = save_key(&slot, key)?;
            let mut remaining = MAX_SAVE_BYTES;
            let value = capture(value, 0, &mut HashSet::new(), &mut remaining)?;
            save_upgrade::before_use(lua, &slot)?;
            current_callback(lua)?
                .scene
                .update_save(&slot, move |data| {
                    data.insert(key, value);
                })
        })?,
    )?;
    let slot = id.clone();
    table.raw_set(
        "delete",
        lua.create_function(move |lua, key: Value| {
            let key = save_key(&slot, key)?;
            save_upgrade::before_use(lua, &slot)?;
            current_callback(lua)?
                .scene
                .update_save(&slot, move |data| {
                    data.remove(&key);
                })
        })?,
    )?;
    let slot = id.clone();
    table.raw_set(
        "objects",
        lua.create_function(move |lua, (key, objects): (Value, Value)| {
            let key = save_key(&slot, key)?;
            save_upgrade::before_use(lua, &slot)?;
            crate::lua_component::save_objects::save(lua, &slot, key, objects)
        })?,
    )?;
    let slot = id.clone();
    table.raw_set(
        "restore",
        lua.create_function(move |lua, key: Value| {
            let key = save_key(&slot, key)?;
            save_upgrade::before_use(lua, &slot)?;
            crate::lua_component::save_objects::restore(lua, &slot, &key)
        })?,
    )?;
    table.raw_set(
        "clear",
        lua.create_function(move |lua, ()| {
            current_callback(lua)?.scene.clear_save(&id, |data| {
                data.retain(|key, _| id.as_ref() == DEFAULT_SLOT && key == SETTINGS_KEY);
            })
        })?,
    )?;
    Ok(table)
}

/// A slot by name, or the default slot for none.
fn named_slot(name: Value) -> mlua::Result<String> {
    if name.is_nil() {
        return Ok(DEFAULT_SLOT.to_owned());
    }
    slot_id(&text(name, "slot name")?).map_err(mlua::Error::external)
}

fn text(value: Value, label: &str) -> mlua::Result<String> {
    let Value::String(value) = value else {
        return Err(mlua::Error::runtime(format!(
            "Save {label} must be a UTF-8 string"
        )));
    };
    let value = value.to_str()?;
    if value.len() > MAX_SAVE_BYTES {
        return Err(mlua::Error::runtime("save slot exceeds 16 MiB"));
    }
    Ok(value.to_owned())
}

fn save_key(slot: &str, value: Value) -> mlua::Result<String> {
    let key = text(value, "key")?;
    if slot == DEFAULT_SLOT && key == SETTINGS_KEY {
        return Err(mlua::Error::runtime("Save key rot.settings is reserved"));
    }
    Ok(key)
}

fn charge(remaining: &mut usize, count: usize) -> mlua::Result<()> {
    *remaining = remaining
        .checked_sub(count)
        .ok_or_else(|| mlua::Error::runtime("save slot exceeds 16 MiB"))?;
    Ok(())
}

pub(crate) fn capture(
    value: Value,
    depth: usize,
    active: &mut HashSet<*const std::ffi::c_void>,
    remaining: &mut usize,
) -> mlua::Result<Json> {
    // Keep accepted nesting inside the JSON decoder's recursion limit after
    // adding the envelope and data map. Count repeated shared references.
    if depth >= 120 {
        return Err(mlua::Error::runtime("Save tables are nested too deeply"));
    }
    charge(remaining, 1)?;
    match value {
        Value::Boolean(value) => Ok(Json::Bool(value)),
        Value::Integer(value) => Ok(Json::Number(value.into())),
        Value::Number(value) => Number::from_f64(value)
            .map(Json::Number)
            .ok_or_else(|| mlua::Error::runtime("Save numbers must be finite")),
        Value::String(value) => {
            charge(remaining, value.as_bytes().len())?;
            Ok(Json::String(value.to_str()?.to_owned()))
        }
        Value::Table(table) => {
            if table.metatable().is_some() {
                return Err(mlua::Error::runtime("Save values require plain tables"));
            }
            let identity = table.to_pointer();
            if !active.insert(identity) {
                return Err(mlua::Error::runtime("Save tables cannot contain cycles"));
            }
            let value = capture_table(table, depth, active, remaining)?;
            active.remove(&identity);
            Ok(value)
        }
        other => Err(mlua::Error::runtime(format!(
            "Save values must be booleans, finite numbers, UTF-8 strings or plain tables, not {}",
            article(other.type_name())
        ))),
    }
}

fn article(name: &str) -> String {
    match name {
        "nil" => "nil".to_owned(),
        "integer" | "userdata" => format!("an {name}"),
        _ => format!("a {name}"),
    }
}

fn capture_table(
    table: Table,
    depth: usize,
    active: &mut HashSet<*const std::ffi::c_void>,
    remaining: &mut usize,
) -> mlua::Result<Json> {
    let mut object = SaveMap::new();
    let mut array = BTreeMap::new();
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        charge(remaining, 1)?;
        match key {
            Value::String(key) if array.is_empty() => {
                charge(remaining, key.as_bytes().len())?;
                let key = key.to_str()?.to_owned();
                object.insert(key, capture(value, depth + 1, active, remaining)?);
            }
            Value::Integer(key) if key > 0 && object.is_empty() => {
                array.insert(key, capture(value, depth + 1, active, remaining)?);
            }
            _ => return Err(mlua::Error::runtime("Save tables require either all string keys or all sequential integer keys starting at 1")),
        }
    }
    if array.is_empty() {
        return Ok(Json::Object(object));
    }
    if array
        .last_key_value()
        .is_none_or(|(&last, _)| last != array.len() as i64)
    {
        return Err(mlua::Error::runtime(
            "Save array keys must be contiguous starting at 1",
        ));
    }
    Ok(Json::Array(array.into_values().collect()))
}

pub(super) fn validate(data: &SaveMap) -> mlua::Result<()> {
    validate_size(data).map_err(mlua::Error::external)
}
