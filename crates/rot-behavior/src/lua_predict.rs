//! Runs `on_predict(state, input, dt, host)`, a step that can run again.
//!
//! Every run loads the script anew into an environment of its own, so a
//! local, a global or a required module it changes is gone after the run:
//! only the numbers, texts, Booleans and tables left in `state` go on. That
//! environment has no random numbers and no coroutines, and its `host` has
//! nothing but a character's move, a ray and copies of the script's plain
//! properties. Each other name is refused where it is used.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3, EulerRot};
use mlua::{Function, Lua, LuaString, Table, Value};
use rapier3d_f64::control::CharacterCollision;
use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{ActionKind, ActionMap};

use crate::lua_component::{read_only_table, ComponentEngineCache};
use crate::lua_modules::{module_path, ProjectModules};
use crate::net_predict::{
    InputValue, Plain, PredictInput, PredictState, MAX_STATE_DEPTH, MAX_STATE_TEXT_BYTES,
    MAX_STATE_VALUES,
};
use crate::physics::predict::Asker;
use crate::physics::PhysicsState;
use crate::script_profile::Callback;
use crate::{ChunkMode, Engine};

/// Instructions one run may take, loading its script included.
pub(crate) const RUN_INSTRUCTIONS: u64 = 50_000;
/// Moves and rays in one run.
const MAX_QUERIES: u32 = 32;
/// The longest move along one axis: from one end of the world to the other.
const MAX_MOVE: f64 = 2.0 * crate::net::MAX_SYNC_TRANSLATION as f64;

const PLAIN: &str = "a state keeps numbers, Booleans, text and tables of them";

/// The object and the world its steps run in, the same for every run of a
/// tick.
pub(crate) struct StepWorld {
    pub(crate) physics: Option<Rc<RefCell<PhysicsState>>>,
    /// The object's enabled Character Controller.
    pub(crate) controller: Option<String>,
    pub(crate) asker: Asker,
    /// The world matrix and rotation of the object it hangs from.
    pub(crate) parent: Option<(DMat4, DQuat)>,
    pub(crate) scene: Arc<ComponentScene>,
    pub(crate) actions: Rc<ActionList>,
    /// The script's live properties.
    pub(crate) properties: Table,
    pub(crate) dt: f64,
}

/// The project's actions by name, each with its place in the sorted list.
pub(crate) struct ActionList(HashMap<String, (usize, Rest)>);

/// What an action reads as at rest.
#[derive(Clone, Copy)]
enum Rest {
    Button,
    Axis,
    Axis2,
}

impl ActionList {
    pub(crate) fn new(actions: &ActionMap) -> Self {
        Self(
            actions
                .iter()
                .enumerate()
                .map(|(index, (id, action))| {
                    let rest = match action.kind {
                        ActionKind::Button { .. } => Rest::Button,
                        ActionKind::Axis1d { .. } => Rest::Axis,
                        ActionKind::Axis2d { .. } => Rest::Axis2,
                    };
                    (id.clone(), (index, rest))
                })
                .collect(),
        )
    }
}

/// The last move of a run, for the physics world once the tick commits.
#[derive(Clone, Debug)]
pub(crate) struct Moved {
    pub(crate) grounded: bool,
    pub(crate) is_sliding: bool,
    pub(crate) collisions: Vec<CharacterCollision>,
}

/// What one run left.
#[derive(Debug)]
pub(crate) struct Ran {
    pub(crate) state: PredictState,
    pub(crate) moved: Option<Moved>,
    /// Lua instructions it took, in steps of the hook's interval.
    pub(crate) instructions: u64,
}

/// The run in progress, if there is one, as the Lua state's app data.
#[derive(Default)]
pub(crate) struct RunCell(RefCell<Option<Running>>);

/// What the functions of a run read.
struct Running {
    world: Rc<StepWorld>,
    input: Arc<PredictInput>,
    programs: Rc<RefCell<Programs>>,
    project: Rc<RefCell<ProjectModules>>,
    queries: u32,
    moved: Option<Moved>,
    properties: Option<Table>,
    /// Modules this run required, by path; `None` while one loads.
    modules: BTreeMap<String, Option<Value>>,
}

/// Scripts and modules compiled for prediction, apart from the ones that
/// run once, and what every run shares.
#[derive(Default)]
pub(crate) struct Programs {
    compiled: HashMap<String, (String, Function)>,
    shared: Option<Shared>,
}

#[derive(Clone)]
struct Shared {
    /// The metatable of every run's environment.
    environment: Table,
    host: Table,
    input: Table,
}

/// Most scripts and modules kept compiled.
const MAX_COMPILED: usize = 256;

impl Programs {
    fn compiled(&mut self, lua: &Lua, name: &str, text: &str) -> mlua::Result<Function> {
        if let Some((kept, main)) = self.compiled.get(name) {
            if kept == text {
                return Ok(main.clone());
            }
        }
        if self.compiled.len() >= MAX_COMPILED {
            self.compiled.clear();
        }
        let main = lua
            .load(text)
            .set_name(format!("@{name}"))
            .set_mode(ChunkMode::Text)
            .into_function()?;
        self.compiled
            .insert(name.to_owned(), (text.to_owned(), main.clone()));
        Ok(main)
    }

    fn shared(&mut self, lua: &Lua, sandbox: &ComponentEngineCache) -> mlua::Result<Shared> {
        if let Some(shared) = &self.shared {
            return Ok(shared.clone());
        }
        let base = sandbox.new_environment(lua)?;
        let math = lua.create_table()?;
        let refused = |name: &'static str| {
            lua.create_function(move |_, ()| -> mlua::Result<()> { Err(cannot(name)) })
        };
        math.raw_set("random", refused("math.random")?)?;
        math.raw_set("randomseed", refused("math.randomseed")?)?;
        let index = lua.create_table()?;
        index.raw_set("__index", base.raw_get::<Table>("math")?)?;
        math.set_metatable(Some(index))?;
        base.raw_set("math", read_only_table(lua, &math)?)?;
        let coroutine = lua.create_table()?;
        for (name, full) in [
            ("create", "coroutine.create"),
            ("resume", "coroutine.resume"),
            ("yield", "coroutine.yield"),
            ("wrap", "coroutine.wrap"),
            ("status", "coroutine.status"),
            ("running", "coroutine.running"),
            ("isyieldable", "coroutine.isyieldable"),
        ] {
            coroutine.raw_set(name, refused(full)?)?;
        }
        base.raw_set("coroutine", read_only_table(lua, &coroutine)?)?;
        base.raw_set("require", lua.create_function(require)?)?;
        let environment = lua.create_table()?;
        environment.raw_set("__index", base)?;
        let functions = lua.create_table()?;
        functions.raw_set("move", lua.create_function(host_move)?)?;
        functions.raw_set("raycast", lua.create_function(host_raycast)?)?;
        let shared = Shared {
            environment,
            host: named_table(lua, "host", functions, host_field)?,
            input: named_table(lua, "input", lua.create_table()?, input_field)?,
        };
        self.shared = Some(shared.clone());
        Ok(shared)
    }
}

fn cannot(name: &str) -> mlua::Error {
    mlua::Error::runtime(format!("{name} cannot be used in on_predict"))
}

/// A table nobody can write, with each field from `fixed` or else read
/// through `field`.
fn named_table(
    lua: &Lua,
    noun: &'static str,
    fixed: Table,
    field: fn(&Lua, &str) -> mlua::Result<Value>,
) -> mlua::Result<Table> {
    let meta = lua.create_table_with_capacity(0, 2)?;
    meta.raw_set(
        "__index",
        lua.create_function(move |lua, (_, name): (Table, Value)| match name {
            Value::String(name) => match fixed.raw_get(&name)? {
                Value::Nil => field(lua, &name.to_str()?),
                fixed => Ok(fixed),
            },
            _ => Err(mlua::Error::runtime(format!("{noun} is read by name"))),
        })?,
    )?;
    meta.raw_set(
        "__newindex",
        lua.create_function(move |_, ()| -> mlua::Result<()> {
            Err(mlua::Error::runtime(format!(
                "{noun} is read-only; keep what must go on in state"
            )))
        })?,
    )?;
    let table = lua.create_table()?;
    table.set_metatable(Some(meta))?;
    Ok(table)
}

fn running<T>(lua: &Lua, act: impl FnOnce(&mut Running) -> mlua::Result<T>) -> mlua::Result<T> {
    let cell = lua.try_app_data_ref::<RunCell>().ok().flatten();
    let mut running = cell.as_ref().and_then(|cell| cell.0.try_borrow_mut().ok());
    let running = running
        .as_mut()
        .and_then(|running| running.as_mut())
        .ok_or_else(|| mlua::Error::runtime("host belongs to an on_predict that has ended"))?;
    act(running)
}

fn host_field(lua: &Lua, name: &str) -> mlua::Result<Value> {
    match name {
        "properties" => {
            let (kept, live) = running(lua, |running| {
                Ok((running.properties.clone(), running.world.properties.clone()))
            })?;
            if let Some(kept) = kept {
                return Ok(Value::Table(kept));
            }
            let copy = plain_copy(lua, &live, "host.properties", 0)?;
            running(lua, |running| {
                running.properties = Some(copy.clone());
                Ok(Value::Table(copy))
            })
        }
        _ => Err(cannot(&format!("host.{name}"))),
    }
}

/// A script's properties by value. A reference has no place in a step that
/// runs in two games, so its name is left to refuse it.
fn plain_copy(lua: &Lua, from: &Table, place: &str, depth: usize) -> mlua::Result<Table> {
    let copy = lua.create_table()?;
    let mut refused = Vec::new();
    // Shared empty properties are a read-only proxy without fields.
    for pair in from.pairs::<Value, Value>() {
        let (key, value) = pair?;
        match value {
            Value::Boolean(_) | Value::Integer(_) | Value::Number(_) | Value::String(_) => {
                copy.raw_set(key, value)?;
            }
            Value::Table(table) if depth < 4 => {
                let name = key.to_string().unwrap_or_default();
                copy.raw_set(
                    key,
                    plain_copy(lua, &table, &format!("{place}.{name}"), depth + 1)?,
                )?;
            }
            _ => {
                if let Value::String(name) = key {
                    refused.push(name.to_string_lossy());
                }
            }
        }
    }
    if !refused.is_empty() {
        let place = place.to_owned();
        let meta = lua.create_table()?;
        meta.raw_set(
            "__index",
            lua.create_function(move |_, (_, name): (Table, Value)| -> mlua::Result<Value> {
                if let Value::String(name) = &name {
                    let name = name.to_string_lossy();
                    if refused.contains(&name) {
                        return Err(mlua::Error::runtime(format!(
                            "{place}.{name} is a reference; on_predict reads plain values only"
                        )));
                    }
                }
                Ok(Value::Nil)
            })?,
        )?;
        copy.set_metatable(Some(meta))?;
    }
    Ok(copy)
}

fn input_field(lua: &Lua, name: &str) -> mlua::Result<Value> {
    let (rest, value) =
        running(lua, |running| {
            let (index, rest) =
                running.world.actions.0.get(name).copied().ok_or_else(|| {
                    mlua::Error::runtime(format!("unknown input action '{name}'"))
                })?;
            Ok((rest, running.input.get(index)))
        })?;
    Ok(match (rest, value) {
        (Rest::Axis, Some(InputValue::Axis(value))) => Value::Number(value.into()),
        (Rest::Axis, _) => Value::Number(0.0),
        (Rest::Axis2, value) => {
            let value = match value {
                Some(InputValue::Axis2(value)) => value,
                _ => [0.0; 2],
            };
            Value::Table(lua.create_sequence_from(value.map(f64::from))?)
        }
        (Rest::Button, value) => {
            let (held, pressed, released) = match value {
                Some(InputValue::Button {
                    held,
                    pressed,
                    released,
                }) => (held, pressed, released),
                _ => (false, false, false),
            };
            let button = lua.create_table_with_capacity(0, 3)?;
            button.raw_set("held", held)?;
            button.raw_set("pressed", pressed)?;
            button.raw_set("released", released)?;
            Value::Table(button)
        }
    })
}

fn vector(value: &Value, what: &str) -> mlua::Result<[f64; 3]> {
    let refuse = || mlua::Error::runtime(format!("{what} needs 3 finite numbers {{x, y, z}}"));
    let Value::Table(table) = value else {
        return Err(refuse());
    };
    let mut read = [0.0; 3];
    for (index, into) in read.iter_mut().enumerate() {
        *into = match table.raw_get::<Value>(index + 1)? {
            Value::Number(value) if value.is_finite() => value,
            Value::Integer(value) => value as f64,
            _ => return Err(refuse()),
        };
    }
    Ok(read)
}

fn query(running: &mut Running) -> mlua::Result<()> {
    running.queries += 1;
    if running.queries > MAX_QUERIES {
        return Err(mlua::Error::runtime(format!(
            "on_predict makes at most {MAX_QUERIES} moves and rays in one run"
        )));
    }
    Ok(())
}

pub(crate) fn rotation_of(euler: [f64; 3]) -> DQuat {
    DQuat::from_euler(EulerRot::ZYX, euler[2], euler[1], euler[0]).normalize()
}

impl StepWorld {
    /// A local place and rotation in the world.
    pub(crate) fn to_world(&self, translation: [f64; 3], rotation: [f64; 3]) -> (DVec3, DQuat) {
        let (place, turn) = (DVec3::from_array(translation), rotation_of(rotation));
        match self.parent {
            None => (place, turn),
            Some((matrix, rotation)) => (
                matrix.transform_point3(place),
                (rotation.normalize() * turn).normalize(),
            ),
        }
    }

    fn to_local(&self, place: DVec3) -> DVec3 {
        self.parent.map_or(place, |(matrix, _)| {
            matrix.inverse().transform_point3(place)
        })
    }
}

/// `host.move(state, delta)`.
fn host_move(lua: &Lua, (state, delta): (Value, Value)) -> mlua::Result<Value> {
    let Value::Table(state) = state else {
        return Err(mlua::Error::runtime(
            "host.move takes the state, then {x, y, z}",
        ));
    };
    let translation = vector(
        &state.raw_get("translation")?,
        "host.move: state.translation",
    )?;
    let rotation = vector(&state.raw_get("rotation")?, "host.move: state.rotation")?;
    let delta = vector(&delta, "host.move")?;
    // Past this the physics world has nothing to say about it.
    if delta.iter().any(|value| value.abs() > MAX_MOVE) {
        return Err(mlua::Error::runtime(format!(
            "host.move goes at most {MAX_MOVE} units along an axis"
        )));
    }
    let result = running(lua, |running| {
        query(running)?;
        let world = Rc::clone(&running.world);
        let (Some(physics), Some(controller)) = (&world.physics, &world.controller) else {
            return Ok(None);
        };
        let (place, turn) = world.to_world(translation, rotation);
        let result = physics
            .borrow()
            .predict_move(
                controller,
                place.to_array(),
                turn.to_array(),
                delta,
                world.dt,
                &world.asker,
            )
            .map_err(mlua::Error::runtime)?;
        let local = world.to_local(DVec3::from_array(result.next_world_translation));
        running.moved = Some(Moved {
            grounded: result.grounded,
            is_sliding: result.is_sliding,
            collisions: result.collisions,
        });
        Ok(Some((
            local,
            result.delta,
            result.grounded,
            result.is_sliding,
        )))
    })?;
    let Some((local, moved, grounded, sliding)) = result else {
        return Ok(Value::Nil);
    };
    state.raw_set("translation", lua.create_sequence_from(local.to_array())?)?;
    let answer = lua.create_table_with_capacity(0, 3)?;
    answer.raw_set(
        "translation",
        lua.create_sequence_from(moved.map(f64::from))?,
    )?;
    answer.raw_set("grounded", grounded)?;
    answer.raw_set("sliding", sliding)?;
    Ok(Value::Table(answer))
}

/// `host.raycast(origin, direction, max_distance)`.
fn host_raycast(
    lua: &Lua,
    (origin, direction, max_distance, more): (Value, Value, Value, Value),
) -> mlua::Result<Value> {
    if !more.is_nil() {
        return Err(mlua::Error::runtime(
            "host.raycast takes no options in on_predict",
        ));
    }
    let origin = vector(&origin, "host.raycast origin")?;
    let direction = DVec3::from_array(vector(&direction, "host.raycast direction")?);
    let length = direction.length();
    let distance = match max_distance {
        Value::Number(distance) => distance,
        Value::Integer(distance) => distance as f64,
        _ => f64::NAN,
    };
    if !(distance.is_finite() && distance > 0.0 && length.is_finite() && length > 1.0e-6) {
        return Err(mlua::Error::runtime(
            "host.raycast needs a direction and a positive distance",
        ));
    }
    let hit = running(lua, |running| {
        query(running)?;
        let world = Rc::clone(&running.world);
        let Some(physics) = &world.physics else {
            return Ok(None);
        };
        let hit = physics.borrow().predict_ray(
            origin,
            (direction / length).to_array(),
            distance,
            &world.asker,
        );
        Ok(hit.map(|hit| {
            let object = world.scene.objects.get(hit.owner_index);
            (hit, object.map(|object| object.id.clone()))
        }))
    })?;
    let Some((hit, object)) = hit else {
        return Ok(Value::Nil);
    };
    let answer = lua.create_table_with_capacity(0, 4)?;
    answer.raw_set("object_id", object)?;
    answer.raw_set("distance", hit.distance)?;
    answer.raw_set("point", lua.create_sequence_from(hit.point)?)?;
    answer.raw_set("normal", lua.create_sequence_from(hit.normal)?)?;
    Ok(Value::Table(answer))
}

/// `require` in a run: a module of the project, loaded anew for the run.
fn require(lua: &Lua, name: LuaString) -> mlua::Result<Value> {
    let path = module_path(&name.to_str()?)?;
    let main = running(lua, |running| {
        match running.modules.get(&path) {
            Some(Some(value)) => return Ok(Err(value.clone())),
            Some(None) => {
                return Err(mlua::Error::runtime(format!(
                    "Lua module cycle through {path}"
                )))
            }
            None => {}
        }
        let project = running.project.borrow();
        let text = &project
            .files
            .get(&path)
            .ok_or_else(|| mlua::Error::runtime(format!("Lua module {path} was not found")))?
            .text;
        let mut programs = running.programs.borrow_mut();
        let main = programs.compiled(lua, &path, text)?;
        let environment = programs
            .shared
            .as_ref()
            .map(|shared| shared.environment.clone());
        drop(programs);
        drop(project);
        running.modules.insert(path.clone(), None);
        Ok(Ok((main, environment)))
    })?;
    let (main, environment) = match main {
        Ok(main) => main,
        Err(value) => return Ok(value),
    };
    let own = lua.create_table()?;
    own.set_metatable(environment)?;
    main.set_environment(own)?;
    let value = match main.call::<Value>(())? {
        Value::Nil => Value::Boolean(true),
        value => value,
    };
    running(lua, |running| {
        running.modules.insert(path, Some(value.clone()));
        Ok(value)
    })
}

fn plain_to_lua(lua: &Lua, value: &Plain) -> mlua::Result<Value> {
    Ok(match value {
        Plain::Bool(value) => Value::Boolean(*value),
        Plain::Number(value) => Value::Number(f64::from(*value)),
        Plain::Text(text) => Value::String(lua.create_string(text)?),
        Plain::List(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for (index, item) in items.iter().enumerate() {
                table.raw_set(index + 1, plain_to_lua(lua, item)?)?;
            }
            Value::Table(table)
        }
        Plain::Map(fields) => Value::Table(map_to_lua(lua, fields)?),
    })
}

fn map_to_lua(lua: &Lua, fields: &BTreeMap<String, Plain>) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, fields.len() + 2)?;
    for (name, value) in fields {
        table.raw_set(name.as_str(), plain_to_lua(lua, value)?)?;
    }
    Ok(table)
}

/// A new Lua table with everything a state holds.
pub(crate) fn state_to_lua(lua: &Lua, state: &PredictState) -> mlua::Result<Table> {
    let table = map_to_lua(lua, &state.own)?;
    for (name, value) in [
        ("translation", state.translation),
        ("rotation", state.rotation),
    ] {
        table.raw_set(name, lua.create_sequence_from(value.map(f64::from))?)?;
    }
    Ok(table)
}

/// Reads what a run left in its state, naming what cannot stay in it.
struct Reader {
    values: usize,
    open: Vec<*const c_void>,
}

impl Reader {
    fn value(&mut self, value: Value, place: &str) -> Result<Plain, String> {
        let refuse = |what: &str| Err(format!("{place} holds {what}; {PLAIN}"));
        let plain = match value {
            Value::Boolean(value) => Plain::Bool(value),
            Value::Integer(value) => {
                Plain::number(value as f64).expect("a whole number is finite in 32 bits")
            }
            Value::Number(value) => match Plain::number(value) {
                Some(value) => value,
                None => return Err(format!("{place} holds a number that is not finite")),
            },
            Value::String(text) if text.as_bytes().len() > MAX_STATE_TEXT_BYTES => {
                return Err(format!(
                    "{place} holds more than {MAX_STATE_TEXT_BYTES} bytes of text"
                ))
            }
            Value::String(text) => match text.to_str() {
                Ok(text) => Plain::Text(text.to_owned()),
                Err(_) => return refuse("text that is not UTF-8"),
            },
            Value::Table(table) => return self.table(&table, place),
            Value::Function(_) => return refuse("a function"),
            Value::UserData(_) | Value::LightUserData(_) => return refuse("a handle"),
            Value::Thread(_) => return refuse("a coroutine"),
            other => return refuse(&format!("a {}", other.type_name())),
        };
        self.values += 1;
        if self.values > MAX_STATE_VALUES {
            return Err(format!(
                "the state holds more than {MAX_STATE_VALUES} values"
            ));
        }
        Ok(plain)
    }

    fn table(&mut self, table: &Table, place: &str) -> Result<Plain, String> {
        let pointer = table.to_pointer();
        if self.open.contains(&pointer) {
            return Err(format!("{place} refers back to a table that holds it"));
        }
        if table.metatable().is_some() {
            return Err(format!("{place} holds a table with a metatable; {PLAIN}"));
        }
        // The state itself is the first level.
        if self.open.len() + 1 >= MAX_STATE_DEPTH {
            return Err(format!(
                "{place} is nested deeper than {MAX_STATE_DEPTH} tables"
            ));
        }
        self.open.push(pointer);
        let mut fields = BTreeMap::new();
        let mut items = BTreeMap::new();
        for pair in table.pairs::<Value, Value>() {
            let (key, value) = pair.map_err(|error| format!("{place}: {error}"))?;
            match key {
                Value::String(key) => {
                    let (key, value) = self.field(&key, value, place)?;
                    fields.insert(key, value);
                }
                Value::Integer(key) if key > 0 => {
                    items.insert(key, self.value(value, &format!("{place}[{key}]"))?);
                }
                _ => {
                    return Err(format!(
                        "{place} has a key that is not text or a place in a list"
                    ))
                }
            }
        }
        self.open.pop();
        let count = items.len() as i64;
        match (fields.is_empty(), items.last_key_value()) {
            (_, None) => Ok(Plain::Map(fields)),
            (true, Some((last, _))) if *last == count => {
                Ok(Plain::List(items.into_values().collect()))
            }
            _ => Err(format!(
                "{place} is neither a list from 1 without gaps nor a table of named fields"
            )),
        }
    }

    fn field(
        &mut self,
        key: &LuaString,
        value: Value,
        place: &str,
    ) -> Result<(String, Plain), String> {
        let key = key
            .to_str()
            .ok()
            .filter(|key| key.len() <= MAX_STATE_TEXT_BYTES)
            .ok_or_else(|| {
                format!("{place} has a key that is not text of up to {MAX_STATE_TEXT_BYTES} bytes")
            })?
            .to_owned();
        let value = self.value(value, &format!("{place}.{key}"))?;
        Ok((key, value))
    }
}

fn state_of(table: &Table) -> mlua::Result<PredictState> {
    let place = |name: &str| -> mlua::Result<[f32; 3]> {
        let value = vector(&table.raw_get(name)?, &format!("state.{name}"))?;
        Ok(value.map(|value| value as f32 + 0.0))
    };
    let mut state = PredictState::at(place("translation")?, place("rotation")?);
    if table.metatable().is_some() {
        return Err(mlua::Error::runtime(format!(
            "state has a metatable; {PLAIN}"
        )));
    }
    let mut reader = Reader {
        values: 0,
        open: vec![],
    };
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let Value::String(key) = key else {
            return Err(mlua::Error::runtime("state has a key that is not text"));
        };
        if key == "translation" || key == "rotation" {
            continue;
        }
        let (key, value) = reader
            .field(&key, value, "state")
            .map_err(mlua::Error::runtime)?;
        state.own.insert(key, value);
    }
    state.check().map_err(mlua::Error::runtime)?;
    Ok(state)
}

/// Takes the run away however it ends.
struct Ends<'a>(&'a Engine);

impl Ends<'_> {
    fn take(&self) -> Option<Running> {
        let cell = self.0.lua.try_app_data_ref::<RunCell>().ok().flatten()?;
        cell.0.take()
    }
}

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        self.take();
        self.0.binding_count.set(0);
    }
}

impl Engine {
    /// One run of the `on_predict` of a script by its source ID, text and
    /// hash. A breach of the instruction limit is left in `failure`.
    pub(crate) fn predict_once(
        &self,
        (source, text, hash): (&str, &str, &str),
        world: &Rc<StepWorld>,
        state: &PredictState,
        input: &Arc<PredictInput>,
    ) -> mlua::Result<Ran> {
        let lua = &self.lua;
        let (main, shared) = {
            let mut programs = self.predict_programs.borrow_mut();
            let shared = programs.shared(lua, &self.component_cache)?;
            (
                programs.compiled(lua, &format!("rot/{source}"), text)?,
                shared,
            )
        };
        let run = Running {
            world: Rc::clone(world),
            input: Arc::clone(input),
            programs: Rc::clone(&self.predict_programs),
            project: Rc::clone(&self.project_modules),
            queries: 0,
            moved: None,
            properties: None,
            modules: BTreeMap::new(),
        };
        let ends = Ends(self);
        *lua.app_data_ref::<RunCell>()
            .expect("set with the engine")
            .0
            .borrow_mut() = Some(run);
        // The limit is this step's own, below that of other callbacks.
        let start = self
            .limits
            .binding_instructions
            .saturating_sub(RUN_INSTRUCTIONS);
        self.binding_count.set(start);
        let environment = lua.create_table()?;
        environment.set_metatable(Some(shared.environment))?;
        main.set_environment(environment)?;
        let step: Function = main.call::<Table>(())?.raw_get("on_predict")?;
        let table = state_to_lua(lua, state)?;
        let answer = self.profile_callback(Callback::Predict, &step, Some(hash), || {
            step.call::<Value>((&table, shared.input, world.dt, shared.host))
        })?;
        if !answer.is_nil() {
            return Err(mlua::Error::runtime(
                "on_predict returns nothing; it changes the state it is given",
            ));
        }
        let state = state_of(&table)?;
        let moved = ends.take().and_then(|running| running.moved);
        Ok(Ran {
            state,
            moved,
            instructions: self.binding_count.get().saturating_sub(start),
        })
    }
}
