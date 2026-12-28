//! A kept script's own data for the next scene. At the end of a tick that
//! asks for a scene load, each script on a kept object that defines
//! `on_carry()` returns a table of plain data. It is copied out of the Lua
//! state by value, travels with [`crate::KeptObjects`], and the same script
//! reads a fresh copy as `host.carried` in the next scene.
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::sync::Arc;

use mlua::{Lua, Value};

use crate::lua_component::current_callback;
use crate::{Engine, Runtime, SceneRequest};

/// Most values one script carries: each key and each value counts.
pub const MAX_CARRIED_VALUES: usize = 4_096;
/// Most bytes of text one script carries, keys included.
pub const MAX_CARRIED_TEXT_BYTES: usize = 64 * 1024;
/// Deepest nesting of tables one script carries.
pub const MAX_CARRIED_DEPTH: usize = 16;

/// Carried data by the Script component ID that returned it.
pub(crate) type CarriedData = Arc<BTreeMap<String, Arc<Carried>>>;

/// One plain value of carried data.
#[derive(Clone, Debug, PartialEq)]
pub enum Carried {
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(Box<[u8]>),
    /// Keys are text or numbers.
    Table(Vec<(Carried, Carried)>),
}

struct Reader {
    path: Vec<String>,
    open: Vec<*const c_void>,
    values: usize,
    bytes: usize,
}

const PLAIN: &str = "on_carry returns numbers, Booleans, text and tables of them";

impl Reader {
    fn place(&self) -> String {
        let mut place = String::new();
        for key in &self.path {
            if key.starts_with('[') || place.is_empty() {
                place.push_str(key);
            } else {
                place.push('.');
                place.push_str(key);
            }
        }
        place
    }

    fn refuse(&self, problem: &str) -> String {
        if self.path.is_empty() {
            format!("on_carry's table {problem}")
        } else {
            format!("on_carry: key {:?} {problem}", self.place())
        }
    }

    fn count(&mut self, bytes: usize) -> Result<(), String> {
        self.values += 1;
        self.bytes += bytes;
        if self.values > MAX_CARRIED_VALUES {
            return Err(format!(
                "on_carry returns more than {MAX_CARRIED_VALUES} keys and values"
            ));
        }
        if self.bytes > MAX_CARRIED_TEXT_BYTES {
            return Err(format!(
                "on_carry returns more than {} KiB of text",
                MAX_CARRIED_TEXT_BYTES / 1024
            ));
        }
        Ok(())
    }

    fn key(&mut self, key: Value) -> Result<(Carried, String), String> {
        let (carried, shown) = match key {
            Value::String(text) => {
                let bytes = text.as_bytes();
                (
                    Carried::Text(bytes.as_ref().into()),
                    String::from_utf8_lossy(&bytes).into_owned(),
                )
            }
            Value::Integer(number) => (Carried::Integer(number), format!("[{number}]")),
            Value::Number(number) if number.is_finite() => {
                (Carried::Number(number), format!("[{number}]"))
            }
            _ => return Err(self.refuse("has a key that is not text or a finite number")),
        };
        let bytes = match &carried {
            Carried::Text(text) => text.len(),
            _ => 0,
        };
        self.count(bytes)?;
        Ok((carried, shown))
    }

    fn value(&mut self, value: Value) -> Result<Carried, String> {
        let carried = match value {
            Value::Boolean(value) => Carried::Bool(value),
            Value::Integer(value) => Carried::Integer(value),
            Value::Number(value) if value.is_finite() => Carried::Number(value),
            Value::Number(_) => return Err(self.refuse("holds a number that is not finite")),
            Value::String(text) => Carried::Text(text.as_bytes().as_ref().into()),
            Value::Table(table) => {
                let pointer = table.to_pointer();
                if self.open.contains(&pointer) {
                    return Err(self.refuse("refers back to a table that holds it"));
                }
                if table.metatable().is_some() {
                    return Err(self.refuse(&format!("holds a table with a metatable; {PLAIN}")));
                }
                if self.open.len() >= MAX_CARRIED_DEPTH {
                    return Err(format!(
                        "on_carry returns tables nested deeper than {MAX_CARRIED_DEPTH}"
                    ));
                }
                self.open.push(pointer);
                let mut entries = Vec::new();
                for pair in table.pairs::<Value, Value>() {
                    let (key, value) = pair.map_err(|error| self.refuse(&error.to_string()))?;
                    let (key, shown) = self.key(key)?;
                    self.path.push(shown);
                    let value = self.value(value)?;
                    self.path.pop();
                    entries.push((key, value));
                }
                self.open.pop();
                Carried::Table(entries)
            }
            Value::Function(_) => return Err(self.refuse(&format!("holds a function; {PLAIN}"))),
            Value::UserData(_) | Value::LightUserData(_) => {
                return Err(self.refuse(&format!("holds a handle; {PLAIN}")))
            }
            Value::Thread(_) => return Err(self.refuse(&format!("holds a coroutine; {PLAIN}"))),
            other => return Err(self.refuse(&format!("holds a {}; {PLAIN}", other.type_name()))),
        };
        if !matches!(carried, Carried::Table(_)) {
            let bytes = match &carried {
                Carried::Text(text) => text.len(),
                _ => 0,
            };
            self.count(bytes)?;
        }
        Ok(carried)
    }
}

impl Carried {
    /// What `on_carry` returned: a table copied by value, or `None` for nil.
    pub(crate) fn capture(value: Value) -> Result<Option<Self>, String> {
        match value {
            Value::Nil => Ok(None),
            Value::Table(_) => {
                let mut reader = Reader {
                    path: Vec::new(),
                    open: Vec::new(),
                    values: 0,
                    bytes: 0,
                };
                reader.value(value).map(Some)
            }
            other => Err(format!(
                "on_carry returns a table or nil, got {}",
                other.type_name()
            )),
        }
    }

    /// A new Lua copy.
    pub(crate) fn to_lua(&self, lua: &Lua) -> mlua::Result<Value> {
        Ok(match self {
            Self::Bool(value) => Value::Boolean(*value),
            Self::Integer(value) => Value::Integer(*value),
            Self::Number(value) => Value::Number(*value),
            Self::Text(text) => Value::String(lua.create_string(text)?),
            Self::Table(entries) => {
                let table = lua.create_table_with_capacity(0, entries.len())?;
                for (key, value) in entries {
                    table.raw_set(key.to_lua(lua)?, value.to_lua(lua)?)?;
                }
                Value::Table(table)
            }
        })
    }
}

/// `host.carried`: a fresh copy of what this script carried into this
/// scene, or nil.
pub(crate) fn read(lua: &Lua) -> mlua::Result<Value> {
    let snapshot = current_callback(lua)?;
    match snapshot
        .scene
        .kept_marks()
        .carried
        .get(snapshot.active_binding_id())
    {
        Some(carried) => carried.to_lua(lua),
        None => Ok(Value::Nil),
    }
}

impl Engine {
    /// After a tick that asks for a scene load, run `on_carry` on each
    /// script of a kept object and hold what they return for
    /// [`Runtime::kept_objects`]. A refusal names the script and the key;
    /// the load is then refused and the scene goes on.
    pub(crate) fn collect_carried(&mut self, runtime: &mut Runtime) {
        runtime.scene_flow.carry = Arc::default();
        if !matches!(runtime.scene_flow.request, Some(SceneRequest::Load(_)))
            || runtime.scene_flow.kept.marked.is_empty()
        {
            return;
        }
        let Some(world) = runtime.component_world.as_ref() else {
            return;
        };
        let Some(modules) = world.modules() else {
            return;
        };
        let kept: BTreeSet<usize> =
            crate::kept::kept_flags(&world.scene, &runtime.scene_flow.kept.marked)
                .into_iter()
                .enumerate()
                .filter_map(|(index, kept)| kept.then_some(index))
                .collect();
        let mut carried = BTreeMap::new();
        let mut refusal = None;
        {
            let modules = modules.borrow();
            for (index, slot) in world.scripts.iter().enumerate() {
                if !kept.contains(&slot.owner_index) {
                    continue;
                }
                let Some(callback) = modules.instances[index]
                    .as_ref()
                    .and_then(|module| module.carry_callback())
                else {
                    continue;
                };
                if let Err(error) = self.begin() {
                    refusal = Some(error.message.to_string());
                    break;
                }
                let result = callback.call::<Value>(());
                let result = match (self.failure.get(), result) {
                    (_, Err(error)) => Err(crate::lua_pcall::message(
                        &self.component_cache.chunk_paths.borrow(),
                        &error,
                    )),
                    (Some(_), Ok(_)) => Err("on_carry ran out of instructions".to_owned()),
                    (None, Ok(value)) => Carried::capture(value),
                };
                match result {
                    Ok(Some(value)) => {
                        carried.insert(slot.component_id.clone(), Arc::new(value));
                    }
                    Ok(None) => {}
                    Err(problem) => {
                        let object = &world.scene.objects[slot.owner_index];
                        let script = object
                            .components
                            .iter()
                            .find(|component| component.id == slot.component_id)
                            .and_then(|component| match &component.kind {
                                rot_scene::component_scene::Component::Script {
                                    binding, ..
                                } => world.scene.script_files.get(&binding.source_id),
                                _ => None,
                            })
                            .map_or("Script", |file| file.path.as_str());
                        let name = &object.name;
                        refusal = Some(format!("{script} on \"{name}\": {problem}"));
                        break;
                    }
                }
            }
        }
        match refusal {
            Some(message) => {
                runtime.scene_flow.request = None;
                runtime.refuse_scene_load(message);
            }
            None => runtime.scene_flow.carry = Arc::new(carried),
        }
    }
}
