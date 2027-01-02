//! Persistent file-backed Lua instances for authored Script components.
use super::navigation::{NavAgentSlot, NavCommand, NavQueries, NavStates, NavStatus};
use super::timeline::{TimelineCommand, TimelineStates};
use crate::asset_loads::{Answer, AssetWrite};
use crate::net_share::{Limit, Shares, Work};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use glam::{DMat4, DQuat, EulerRot};
use mlua::prelude::LuaThreadStatus as ThreadStatus;
use mlua::{
    AnyUserData, Function, IntoLuaMulti, Lua, LuaString, MetaMethod, Table, Thread, UserData,
    UserDataFields, UserDataMethods, Value,
};
use rot_scene::component_scene::{Component, ComponentScene, RigidBodyType, TransformLens};
use rot_scene::input::{
    BindingChange, BindingCommand, CaptureTarget, CursorSettings, ValidatedActionFrame,
};
use rot_scene::{
    BehaviorSource, Light, LightRuntimeOverride, MeshRuntimeOverride, PropertyValue,
    RuntimeVisualOverrides, Transform,
};

use super::animator::{
    apply_animator_write, evaluate_transitions, AnimatorWrite, ResolvedAnimatorMode,
    ResolvedComponentAnimation, RuntimeAnimatorState, RuntimeParamValue,
};
use super::audio::{has_sound_cue, CueContext};
use super::component_topology::{ObjectSession, TopologyEdits};
use super::physics::{
    CastShapeSpec, CharacterMoveWrite, CollisionLayers, ContactEventKind, LayerOverrides,
    PhysicsHit, PhysicsQueryFilter, PhysicsState, RigidBodyWrite,
};
use super::runtime_camera::{CameraSwitch, CameraWrites};
use super::script_profile::{
    BatchOwner, Callback as Profile, Owner as ProfileOwner, Source as ProfileSource,
};
use super::spatial_host::QueryInvocation;
use super::{
    action_axis, action_axis2d, action_button, property_value, raw_key, read_transform,
    same_transform, transform_table, Diagnostic, DiagnosticCode, Engine, Phase, RawKeyPart,
    ScriptLog, ScriptLogLevel, INPUT_HOST_API_VERSION, LANGUAGE_ID,
};

const MAX_EVENT_NAME_BYTES: usize = 128;
const MAX_EVENT_SUBSCRIPTIONS: usize = 8192;
const MAX_EVENT_DEPTH: usize = 8;
const MAX_EVENTS_PER_TICK: usize = 4096;
const MAX_PAYLOAD_DEPTH: usize = 4;
const MAX_PAYLOAD_KEYS: usize = 64;
const MAX_PAYLOAD_STRING_BYTES: usize = 4096;
const MAX_COROUTINES_PER_MODULE: usize = 64;
const MAX_COROUTINES_TOTAL: usize = 4096;
const MAX_LOGS_PER_TICK: usize = 64;
const MAX_LOG_MESSAGE_BYTES: usize = 512;
const MAX_PHYSICS_QUERIES_PER_TICK: usize = 1024;

/// Before baked files carried explicit provenance, these were identified by
/// their generated ID and label. Keep old packages on that admission path.
pub(super) fn legacy_file_source(id: &str, source: &BehaviorSource) -> bool {
    source.language_id == LANGUAGE_ID
        && source.host_api_version == INPUT_HOST_API_VERSION
        && id.starts_with("asset-lua-")
        && source
            .label
            .as_deref()
            .is_some_and(|path| path.ends_with(".lua"))
}

pub(super) struct ModuleProbe<'a> {
    pub(super) source_id: &'a str,
    pub(super) target: &'a mut Option<Module>,
    pub(super) session: &'a Rc<ObjectSession>,
    pub(super) kinematic: bool,
    pub(super) active: bool,
}

pub(super) struct ComponentEngineCache {
    math_ro: Table,
    random_seed: Function,
    table_ro: Table,
    string_ro: Table,
    coroutine_ro: Table,
    vec3_ro: Table,
    euler_ro: Table,
    pairs: Function,
    ipairs: Function,
    next: Function,
    select: Function,
    tonumber: Function,
    tostring: Function,
    type_fn: Function,
    assert_fn: Function,
    error_fn: Function,
    pcall_fn: Function,
    /// `on[1]` is true while a script profile capture runs: `host.profile`
    /// reads it and does nothing else while it is false.
    profile_on: Table,
    /// Script file paths by source id, for the messages `pcall` returns.
    pub(super) chunk_paths: Rc<RefCell<HashMap<String, String>>>,
    k_math: LuaString,
    k_table: LuaString,
    k_string: LuaString,
    k_coroutine: LuaString,
    k_vec3: LuaString,
    k_euler: LuaString,
    k_pairs: LuaString,
    k_ipairs: LuaString,
    k_next: LuaString,
    k_select: LuaString,
    k_tonumber: LuaString,
    k_tostring: LuaString,
    k_type: LuaString,
    k_assert: LuaString,
    k_error: LuaString,
    k_pcall: LuaString,
    empty_props: Table,
    host_tables: [Table; 4],
    pub(super) batch_runner: Function,
    pub(super) transform_scratch: TransformScratch,
}

pub(super) struct TransformScratch {
    pub(super) table: Table,
    tr: Table,
    rot: Table,
    sc: Table,
    pub(super) k_tr: LuaString,
    pub(super) k_rot: LuaString,
    pub(super) k_sc: LuaString,
    dirty_structure: Cell<bool>,
}

impl TransformScratch {
    fn new(lua: &Lua) -> mlua::Result<Self> {
        let tr = lua.create_sequence_from([0.0f64, 0.0, 0.0])?;
        let rot = lua.create_sequence_from([0.0f64, 0.0, 0.0])?;
        let sc = lua.create_sequence_from([1.0f64, 1.0, 1.0])?;
        let k_tr = lua.create_string("translation")?;
        let k_rot = lua.create_string("rotation")?;
        let k_sc = lua.create_string("scale")?;
        let table = lua.create_table_with_capacity(0, 3)?;
        table.raw_set(&k_tr, &tr)?;
        table.raw_set(&k_rot, &rot)?;
        table.raw_set(&k_sc, &sc)?;
        Ok(Self {
            table,
            tr,
            rot,
            sc,
            k_tr,
            k_rot,
            k_sc,
            dirty_structure: Cell::new(false),
        })
    }

    fn load(&self, transform: &Transform) -> mlua::Result<()> {
        if self.dirty_structure.take() {
            self.table.raw_set(&self.k_tr, &self.tr)?;
            self.table.raw_set(&self.k_rot, &self.rot)?;
            self.table.raw_set(&self.k_sc, &self.sc)?;
        }
        write_vec3(&self.tr, transform.translation)?;
        write_vec3(&self.rot, transform.rotation)?;
        write_vec3(&self.sc, transform.scale)?;
        Ok(())
    }

    fn read_if_changed(&self, original: &Transform) -> mlua::Result<Option<Transform>> {
        let tr: Table = self.table.raw_get(&self.k_tr)?;
        let rot: Table = self.table.raw_get(&self.k_rot)?;
        let sc: Table = self.table.raw_get(&self.k_sc)?;
        let structure_changed = !same_table(&tr, &self.tr)
            || !same_table(&rot, &self.rot)
            || !same_table(&sc, &self.sc);
        if structure_changed {
            self.dirty_structure.set(true);
            let parsed = read_transform(&self.table)?;
            return Ok((!same_transform(original, &parsed)).then_some(parsed));
        }
        let translation = read_vec3_fast(&self.tr)?;
        let rotation = read_vec3_fast(&self.rot)?;
        let scale = read_vec3_fast(&self.sc)?;
        let next = Transform {
            translation,
            rotation,
            scale,
        };
        if same_transform(original, &next) {
            return Ok(None);
        }
        next.validate()
            .map_err(|e| mlua::Error::runtime(e.to_string()))?;
        Ok(Some(next))
    }
}

fn same_table(left: &Table, right: &Table) -> bool {
    left.to_pointer() == right.to_pointer()
}

fn write_vec3(table: &Table, values: [f32; 3]) -> mlua::Result<()> {
    table.raw_set(1i64, f64::from(values[0]))?;
    table.raw_set(2i64, f64::from(values[1]))?;
    table.raw_set(3i64, f64::from(values[2]))?;
    Ok(())
}

fn read_vec3_fast(table: &Table) -> mlua::Result<[f32; 3]> {
    let x = read_fast_num(table.raw_get(1i64)?)?;
    let y = read_fast_num(table.raw_get(2i64)?)?;
    let z = read_fast_num(table.raw_get(3i64)?)?;
    if table.raw_len() != 3 {
        return Err(mlua::Error::runtime(
            "transform vector requires exactly3 components",
        ));
    }
    Ok([x as f32, y as f32, z as f32])
}

fn read_fast_num(value: Value) -> mlua::Result<f64> {
    let n = match value {
        Value::Number(n) => n,
        Value::Integer(n) => n as f64,
        _ => return Err(mlua::Error::runtime("transform vector requires numbers")),
    };
    if !n.is_finite() {
        return Err(mlua::Error::runtime("transform vector must be finite"));
    }
    Ok(n)
}

pub(super) fn read_only_table(lua: &Lua, template: &Table) -> mlua::Result<Table> {
    let proxy = lua.create_table()?;
    let meta = lua.create_table_with_capacity(0, 2)?;
    meta.raw_set("__index", template.clone())?;
    meta.raw_set(
        "__newindex",
        lua.create_function(|_, ()| -> mlua::Result<()> {
            Err(mlua::Error::runtime("library table is read-only"))
        })?,
    )?;
    proxy.set_metatable(Some(meta))?;
    Ok(proxy)
}

impl ComponentEngineCache {
    pub(super) fn new(lua: &Lua) -> mlua::Result<Self> {
        Self::with_guard(lua, crate::lua_pcall::PcallGuard::default())
    }

    pub(super) fn with_guard(lua: &Lua, guard: crate::lua_pcall::PcallGuard) -> mlua::Result<Self> {
        let globals = lua.globals();

        let orig_math: Table = globals.raw_get("math")?;
        let math_tpl = lua.create_table()?;
        for name in [
            "min",
            "max",
            "abs",
            "sqrt",
            "sin",
            "cos",
            "tan",
            "asin",
            "acos",
            "atan",
            "floor",
            "ceil",
            "fmod",
            "deg",
            "rad",
            "exp",
            "log",
            "random",
            "randomseed",
        ] {
            math_tpl.raw_set(name, orig_math.raw_get::<Function>(name)?)?;
        }
        for constant in ["huge", "pi"] {
            math_tpl.raw_set(constant, orig_math.raw_get::<f64>(constant)?)?;
        }
        let math_ro = read_only_table(lua, &math_tpl)?;
        let random_seed = orig_math.raw_get::<Function>("randomseed")?;

        let orig_table: Table = globals.raw_get("table")?;
        let table_tpl = lua.create_table()?;
        for name in ["insert", "remove", "sort", "concat", "move", "unpack"] {
            table_tpl.raw_set(name, orig_table.raw_get::<Function>(name)?)?;
        }
        let table_ro = read_only_table(lua, &table_tpl)?;

        let orig_string: Table = globals.raw_get("string")?;
        let string_tpl = lua.create_table()?;
        for name in [
            "sub", "len", "lower", "upper", "find", "format", "byte", "char", "rep", "reverse",
            "gsub",
        ] {
            string_tpl.raw_set(name, orig_string.raw_get::<Function>(name)?)?;
        }
        let string_ro = read_only_table(lua, &string_tpl)?;

        let orig_co: Table = globals.raw_get("coroutine")?;
        let co_tpl = lua.create_table()?;
        let co_yield: Function = orig_co.raw_get("yield")?;
        let co_resume: Function = orig_co.raw_get("resume")?;
        let co_resume = crate::lua_pcall::checked_resume(lua, co_resume, &guard)?;
        co_tpl.raw_set("yield", &co_yield)?;
        co_tpl.raw_set("resume", &co_resume)?;
        for name in ["status", "isyieldable", "running"] {
            co_tpl.raw_set(name, orig_co.raw_get::<Function>(name)?)?;
        }
        let co_create =
            lua.create_function(|lua, func: Function| crate::coroutine_hooks::create(lua, func))?;
        co_tpl.raw_set("create", &co_create)?;
        let co_wrap: Function = lua
            .load(
                r#"
                local create, resume = ...
                return function(fn)
                    local co = create(fn)
                    return function(...)
                        local ok, a, b, c, d = resume(co, ...)
                        if not ok then error(a, 2) end
                        return a, b, c, d
                    end
                end
                "#,
            )
            .call((co_create, co_resume))?;
        co_tpl.raw_set("wrap", co_wrap)?;
        let coroutine_ro = read_only_table(lua, &co_tpl)?;
        let (vec3_ro, euler_ro) = crate::lua_vector::libraries(lua)?;

        let (wait_fn, wait_frames_fn, wait_unscaled_fn): (Function, Function, Function) = lua
            .load(
                r#"
                local yield, type = ...
                local function wait(seconds)
                    if type(seconds) ~= "number" or seconds ~= seconds or seconds < 0 or seconds == 1/0 then
                        error("host.wait requires a finite non-negative number of seconds", 2)
                    end
                    return yield("seconds", seconds)
                end
                local function wait_frames(frames)
                    if type(frames) ~= "number" or frames ~= frames or frames < 0 or frames == 1/0 or frames % 1 ~= 0 then
                        error("host.wait_frames requires a non-negative integer frame count", 2)
                    end
                    return yield("frames", frames)
                end
                local function wait_unscaled(seconds)
                    if type(seconds) ~= "number" or seconds ~= seconds or seconds < 0 or seconds == 1/0 then
                        error("host.wait_unscaled requires a finite non-negative number", 2)
                    end
                    return yield("unscaled", seconds)
                end
                return wait, wait_frames, wait_unscaled
                "#,
            )
            .call((co_yield, globals.raw_get::<Function>("type")?))?;

        let empty_props = read_only_table(lua, &lua.create_table()?)?;
        let profile_on = lua.create_table()?;
        let profile = read_only_table(lua, &crate::script_markers::namespace(lua, &profile_on)?)?;
        let host_tables = [
            build_host_table(
                lua,
                false,
                false,
                &wait_fn,
                &wait_frames_fn,
                &wait_unscaled_fn,
                &profile,
            )?,
            build_host_table(
                lua,
                false,
                true,
                &wait_fn,
                &wait_frames_fn,
                &wait_unscaled_fn,
                &profile,
            )?,
            build_host_table(
                lua,
                true,
                false,
                &wait_fn,
                &wait_frames_fn,
                &wait_unscaled_fn,
                &profile,
            )?,
            build_host_table(
                lua,
                true,
                true,
                &wait_fn,
                &wait_frames_fn,
                &wait_unscaled_fn,
                &profile,
            )?,
        ];

        let batch_runner: Function = lua
            .load(
                r#"
                return function(state, count, cbs, props, hosts, trs, dt, shared_props_without_host)
                    if shared_props_without_host then
                        local p = props[1]
                        for k = 1, count do
                            state[1] = k
                            cbs[k](trs[k], p, dt)
                        end
                        return
                    end
                    for k = 1, count do
                        state[1] = k
                        cbs[k](trs[k], props[k], dt, hosts[k])
                    end
                end
                "#,
            )
            .eval()?;

        Ok(Self {
            math_ro,
            random_seed,
            table_ro,
            string_ro,
            coroutine_ro,
            vec3_ro,
            euler_ro,
            pairs: globals.raw_get("pairs")?,
            ipairs: globals.raw_get("ipairs")?,
            next: globals.raw_get("next")?,
            select: globals.raw_get("select")?,
            tonumber: globals.raw_get("tonumber")?,
            tostring: globals.raw_get("tostring")?,
            type_fn: globals.raw_get("type")?,
            assert_fn: globals.raw_get("assert")?,
            error_fn: globals.raw_get("error")?,
            chunk_paths: guard.paths.clone(),
            pcall_fn: crate::lua_pcall::create(lua, guard)?,
            profile_on,
            k_math: lua.create_string("math")?,
            k_table: lua.create_string("table")?,
            k_string: lua.create_string("string")?,
            k_coroutine: lua.create_string("coroutine")?,
            k_vec3: lua.create_string("vec3")?,
            k_euler: lua.create_string("euler")?,
            k_pairs: lua.create_string("pairs")?,
            k_ipairs: lua.create_string("ipairs")?,
            k_next: lua.create_string("next")?,
            k_select: lua.create_string("select")?,
            k_tonumber: lua.create_string("tonumber")?,
            k_tostring: lua.create_string("tostring")?,
            k_type: lua.create_string("type")?,
            k_assert: lua.create_string("assert")?,
            k_error: lua.create_string("error")?,
            k_pcall: lua.create_string("pcall")?,
            empty_props,
            host_tables,
            batch_runner,
            transform_scratch: TransformScratch::new(lua)?,
        })
    }

    /// Whether `host.profile` times markers: on while a capture runs.
    pub(super) fn set_profiling(&self, on: bool) {
        // A write to an existing table slot fails only out of memory.
        let _ = self.profile_on.raw_set(1, on);
    }

    pub(super) fn seed_random(&self) -> mlua::Result<()> {
        self.random_seed.call((0_i64, 0_i64))
    }

    pub(super) fn new_environment(&self, lua: &Lua) -> mlua::Result<Table> {
        let env = lua.create_table_with_capacity(0, 16)?;
        env.raw_set(&self.k_math, &self.math_ro)?;
        env.raw_set(&self.k_table, &self.table_ro)?;
        env.raw_set(&self.k_string, &self.string_ro)?;
        env.raw_set(&self.k_coroutine, &self.coroutine_ro)?;
        env.raw_set(&self.k_pairs, &self.pairs)?;
        env.raw_set(&self.k_ipairs, &self.ipairs)?;
        env.raw_set(&self.k_next, &self.next)?;
        env.raw_set(&self.k_select, &self.select)?;
        env.raw_set(&self.k_tonumber, &self.tonumber)?;
        env.raw_set(&self.k_tostring, &self.tostring)?;
        env.raw_set(&self.k_type, &self.type_fn)?;
        env.raw_set(&self.k_assert, &self.assert_fn)?;
        env.raw_set(&self.k_error, &self.error_fn)?;
        env.raw_set(&self.k_pcall, &self.pcall_fn)?;
        env.raw_set(&self.k_vec3, &self.vec3_ro)?;
        env.raw_set(&self.k_euler, &self.euler_ro)?;
        Ok(env)
    }

    pub(super) fn host_table(&self, kinematic: bool, has_sound: bool) -> &Table {
        &self.host_tables[usize::from(kinematic) * 2 + usize::from(has_sound)]
    }
}

pub(super) struct BatchGuard<'a>(&'a Engine);

impl Drop for BatchGuard<'_> {
    fn drop(&mut self) {
        self.0.batch_active.set(false);
        *self.0.batch_state.borrow_mut() = None;
    }
}

impl Engine {
    pub(super) fn lua_host_table(&self, kinematic: bool, has_sound: bool) -> &Table {
        self.component_cache.host_table(kinematic, has_sound)
    }

    pub(super) fn enter_batch(&self, state: &Table) -> BatchGuard<'_> {
        *self.batch_state.borrow_mut() = Some(state.clone());
        self.batch_last_cursor.set(0);
        self.batch_active.set(true);
        BatchGuard(self)
    }
}

fn build_host_table(
    lua: &Lua,
    kinematic: bool,
    has_sound: bool,
    wait_fn: &Function,
    wait_frames_fn: &Function,
    wait_unscaled_fn: &Function,
    profile: &Table,
) -> mlua::Result<Table> {
    let host = lua.create_table()?;
    host.raw_set("profile", profile)?;
    host.raw_set(
        "commands",
        crate::component_runtime::component_commands::namespace(lua)?,
    )?;
    host.raw_set(
        "button",
        lua.create_function(|lua, id: LuaString| {
            action_button(lua, &current_callback(lua)?.input, &id)
        })?,
    )?;
    host.raw_set(
        "axis",
        lua.create_function(|lua, id: LuaString| action_axis(&current_callback(lua)?.input, &id))?,
    )?;
    host.raw_set(
        "axis2d",
        lua.create_function(|lua, id: LuaString| {
            action_axis2d(&current_callback(lua)?.input, &id)
        })?,
    )?;
    for (name, change) in [
        ("enable_control_set", ControlSetChange::Enable),
        ("disable_control_set", ControlSetChange::Disable),
        ("use_only_control_set", ControlSetChange::Only),
    ] {
        host.raw_set(
            name,
            lua.create_function(move |lua, set: LuaString| {
                let set = set.to_str()?;
                let snapshot = current_callback(lua)?;
                let mut stage = snapshot.control_sets.borrow_mut();
                let stage = stage.as_mut().ok_or_else(|| {
                    mlua::Error::runtime("control sets can change only during a tick")
                })?;
                match change {
                    ControlSetChange::Enable => stage.enable(&set),
                    ControlSetChange::Disable => stage.disable(&set),
                    ControlSetChange::Only => stage.only(&set),
                }
                .map_err(mlua::Error::runtime)
            })?,
        )?;
    }
    host.raw_set(
        "gamepad_rumble",
        lua.create_function(|lua, (low, high, seconds): (f64, f64, f64)| {
            let rumble =
                rot_scene::input::Rumble::new(low, high, seconds).map_err(mlua::Error::runtime)?;
            current_callback(lua)?
                .rumble
                .set(Some(rot_scene::input::RumbleCommand::Start(rumble)));
            Ok(())
        })?,
    )?;
    host.raw_set(
        "gamepad_rumble_stop",
        lua.create_function(|lua, ()| {
            current_callback(lua)?
                .rumble
                .set(Some(rot_scene::input::RumbleCommand::Stop));
            Ok(())
        })?,
    )?;
    host.raw_set(
        "control_set_enabled",
        lua.create_function(|lua, set: LuaString| {
            let set = set.to_str()?;
            let snapshot = current_callback(lua)?;
            let stage = snapshot.control_sets.borrow();
            let stage = stage.as_ref().ok_or_else(|| {
                mlua::Error::runtime("control sets can be read only during a tick")
            })?;
            stage.enabled(&set).map_err(mlua::Error::runtime)
        })?,
    )?;
    for (name, part) in [
        ("key_down", RawKeyPart::Held),
        ("key_pressed", RawKeyPart::Pressed),
        ("key_released", RawKeyPart::Released),
    ] {
        host.raw_set(
            name,
            lua.create_function(move |lua, key: LuaString| {
                raw_key(&current_callback(lua)?.input, &key, part)
            })?,
        )?;
    }
    host.raw_set(
        "active_camera",
        lua.create_function(|lua, ()| {
            let snapshot = current_callback(lua)?;
            snapshot
                .lookup
                .active_camera
                .as_ref()
                .map(|id| {
                    lua.create_userdata(CameraHandle {
                        session: Rc::downgrade(&snapshot.lookup.session),
                        id: id.clone(),
                    })
                })
                .transpose()
        })?,
    )?;
    host.raw_set(
        "set_active_camera",
        lua.create_function(|lua, (camera, options): (AnyUserData, Option<Table>)| {
            let snapshot = current_callback(lua)?;
            let handle = camera.borrow::<CameraHandle>()?;
            let index = handle.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime(
                    "set_active_camera requires a Camera from the current Play session",
                )
            })?;
            let blend = match options
                .map(|table| table.raw_get::<Value>("blend"))
                .transpose()?
                .unwrap_or(Value::Nil)
            {
                Value::Nil => 0.0,
                Value::Integer(n) => n as f64,
                Value::Number(n) => n,
                _ => {
                    return Err(mlua::Error::runtime(
                        "camera blend must be a number of seconds",
                    ))
                }
            };
            if !blend.is_finite() || blend < 0.0 {
                return Err(mlua::Error::runtime(
                    "camera blend must be finite and non-negative",
                ));
            }
            snapshot.set_active_camera(index, blend)
        })?,
    )?;
    host.raw_set(
        "gamepad_connected",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.input.gamepad_connected()))?,
    )?;
    crate::lua_gamepad::install(lua, &host)?;
    crate::lua_touch::install(lua, &host)?;
    crate::lua_screen::install(lua, &host)?;
    input_device::install(lua, &host)?;
    host.raw_set(
        "bindings",
        lua.create_function(|lua, action: LuaString| {
            let snapshot = current_callback(lua)?;
            let action = action.to_str()?;
            let sources = snapshot
                .input
                .binding_view()
                .and_then(|bindings| bindings.sources(action.as_ref()))
                .ok_or_else(|| mlua::Error::runtime(format!("unknown input action '{action}'")))?;
            lua.create_sequence_from(sources.into_iter().map(|source| source.id()))
        })?,
    )?;
    host.raw_set(
        "binding_names",
        lua.create_function(|lua, action: LuaString| {
            let snapshot = current_callback(lua)?;
            let action = action.to_str()?;
            let sources = snapshot
                .input
                .binding_view()
                .and_then(|bindings| bindings.sources(action.as_ref()))
                .ok_or_else(|| mlua::Error::runtime(format!("unknown input action '{action}'")))?;
            lua.create_sequence_from(sources.into_iter().map(|source| source.name()))
        })?,
    )?;
    host.raw_set(
        "capture_binding",
        lua.create_function(|lua, (action, slot): (LuaString, usize)| {
            let snapshot = current_callback(lua)?;
            let action = action.to_str()?;
            if !snapshot
                .input
                .binding_view()
                .is_some_and(|bindings| bindings.can_capture(action.as_ref(), slot))
            {
                return Err(mlua::Error::runtime(
                    "capture_binding needs an action and a valid one-based source slot",
                ));
            }
            *snapshot.binding_command.borrow_mut() = Some(BindingCommand::Capture(CaptureTarget {
                action: action.to_string(),
                slot,
            }));
            Ok(())
        })?,
    )?;
    host.raw_set(
        "reset_bindings",
        lua.create_function(|lua, ()| {
            *current_callback(lua)?.binding_command.borrow_mut() = Some(BindingCommand::Reset);
            Ok(())
        })?,
    )?;
    host.raw_set(
        "mouse_position",
        lua.create_function(|lua, ()| {
            use mlua::{MultiValue, Value};
            let Some(position) = current_callback(lua)?.input.mouse_position() else {
                return Ok(MultiValue::from_vec(vec![Value::Nil]));
            };
            Ok(MultiValue::from_vec(
                position
                    .pixels
                    .into_iter()
                    .chain(position.normalized)
                    .map(|coordinate| Value::Number(f64::from(coordinate)))
                    .collect(),
            ))
        })?,
    )?;
    host.raw_set(
        "set_cursor_locked",
        lua.create_function(|lua, locked: bool| {
            let snapshot = current_callback(lua)?;
            let mut cursor = snapshot.cursor.get();
            cursor.locked = Some(locked);
            snapshot.cursor.set(cursor);
            Ok(())
        })?,
    )?;
    host.raw_set(
        "set_cursor_visible",
        lua.create_function(|lua, visible: bool| {
            let snapshot = current_callback(lua)?;
            let mut cursor = snapshot.cursor.get();
            cursor.visible = Some(visible);
            snapshot.cursor.set(cursor);
            Ok(())
        })?,
    )?;
    host.raw_set(
        "find",
        lua.create_function(|lua, key: LuaString| {
            let snapshot = current_callback(lua)?;
            if key.as_bytes().len() > 128 {
                return Ok(None);
            }
            let Ok(key) = key.to_str() else {
                return Ok(None);
            };
            let key = key.as_ref();
            snapshot
                .lookup
                .ids
                .get(key)
                .or_else(|| snapshot.lookup.names.get(key))
                .map(|&index| {
                    lua.create_userdata(ObjectHandle {
                        session: Rc::downgrade(&snapshot.lookup.session),
                        id: snapshot.lookup.scene.objects[index].id.clone(),
                    })
                })
                .transpose()
        })?,
    )?;
    host.raw_set(
        "find_all",
        lua.create_function(|lua, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let name = name.to_str()?;
            let matches = snapshot
                .lookup
                .scene
                .objects
                .iter()
                .filter(|object| object.name == name.as_ref());
            let list = lua.create_table()?;
            for (index, object) in matches.enumerate() {
                let handle = lua.create_userdata(ObjectHandle {
                    session: Rc::downgrade(&snapshot.lookup.session),
                    id: object.id.clone(),
                })?;
                list.raw_set(index + 1, handle)?;
            }
            Ok(list)
        })?,
    )?;
    host.raw_set(
        "find_with_tag",
        lua.create_function(|lua, tag: LuaString| {
            let snapshot = current_callback(lua)?;
            let tag = tag.to_str()?;
            snapshot
                .lookup
                .tags
                .get(tag.as_ref())
                .and_then(|matches| matches.first())
                .map(|&index| snapshot.lookup.object_handle(lua, index))
                .transpose()
        })?,
    )?;
    host.raw_set(
        "find_all_with_tag",
        lua.create_function(|lua, tag: LuaString| {
            let snapshot = current_callback(lua)?;
            let tag = tag.to_str()?;
            let matches = snapshot
                .lookup
                .tags
                .get(tag.as_ref())
                .map_or(&[][..], Vec::as_slice);
            let list = lua.create_table_with_capacity(matches.len(), 0)?;
            for (row, &index) in matches.iter().enumerate() {
                list.raw_set(row + 1, snapshot.lookup.object_handle(lua, index)?)?;
            }
            Ok(list)
        })?,
    )?;
    let math: Table = lua.globals().raw_get("math")?;
    let random_seed: Function = math.raw_get("randomseed")?;
    host.raw_set(
        "randomize",
        lua.create_function(move |lua, ()| {
            if let Some(run) = lua.app_data_ref::<crate::recording::Repeatable>() {
                run.0.set(run.0.get() + 1);
                return random_seed.call::<()>((run.0.get(), 0_i64));
            }
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(mlua::Error::external)?;
            let (first, second) = bytes.split_at(8);
            random_seed.call::<()>((
                i64::from_ne_bytes(first.try_into().unwrap()),
                i64::from_ne_bytes(second.try_into().unwrap()),
            ))
        })?,
    )?;
    host.raw_set(
        "time",
        lua.create_function(|lua, ()| {
            let snapshot = current_callback(lua)?;
            Ok(snapshot.scene.time)
        })?,
    )?;
    host.raw_set(
        "frame",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.fixed_frame))?,
    )?;
    host.raw_set(
        "dt",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.fixed_dt))?,
    )?;
    host.raw_set(
        "unscaled_dt",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.unscaled_dt))?,
    )?;
    host.raw_set(
        "time_scale",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.time_scale))?,
    )?;
    host.raw_set(
        "set_time_scale",
        lua.create_function(|lua, value: f64| current_callback(lua)?.scene.set_scale(value))?,
    )?;
    host.raw_set(
        "shake_scale",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.shake_scale()))?,
    )?;
    host.raw_set(
        "set_shake_scale",
        lua.create_function(|lua, value: Value| {
            let value = match value {
                Value::Integer(value) => Some(value as f64),
                Value::Number(value) => Some(value),
                _ => None,
            };
            current_callback(lua)?.scene.set_shake_scale(value)
        })?,
    )?;
    let audio = lua.create_table()?;
    audio.raw_set(
        "set_bus_volume",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let volume = match value {
                Value::Integer(value) => value as f64,
                Value::Number(value) => value,
                _ => return Err(mlua::Error::runtime("Audio bus volume must be a number")),
            };
            current_callback(lua)?
                .scene
                .set_bus_volume(name.as_ref(), volume)
        })?,
    )?;
    audio.raw_set(
        "set_bus_reverb",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let amount = match value {
                Value::Integer(value) => value as f64,
                Value::Number(value) => value,
                _ => return Err(mlua::Error::runtime("Audio bus reverb must be a number")),
            };
            current_callback(lua)?
                .scene
                .set_bus_reverb(name.as_ref(), amount)
        })?,
    )?;
    audio.raw_set(
        "bus_reverb",
        lua.create_function(|lua, name: LuaString| {
            current_callback(lua)?
                .scene
                .bus_reverb(name.to_str()?.as_ref())
        })?,
    )?;
    audio.raw_set(
        "set_bus_echo",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let amount = match value {
                Value::Integer(value) => value as f64,
                Value::Number(value) => value,
                _ => return Err(mlua::Error::runtime("Audio bus echo must be a number")),
            };
            current_callback(lua)?
                .scene
                .set_bus_echo(name.as_ref(), amount)
        })?,
    )?;
    audio.raw_set(
        "bus_echo",
        lua.create_function(|lua, name: LuaString| {
            current_callback(lua)?
                .scene
                .bus_echo(name.to_str()?.as_ref())
        })?,
    )?;
    bus_tuning::register(lua, &audio)?;
    audio.raw_set(
        "set_bus_low_pass",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let cutoff = match value {
                Value::Nil => None,
                Value::Integer(value) => Some(value as f64),
                Value::Number(value) => Some(value),
                _ => {
                    return Err(mlua::Error::runtime(
                        "Audio bus low-pass cutoff must be a number or nil",
                    ))
                }
            };
            current_callback(lua)?
                .scene
                .set_bus_low_pass(name.as_ref(), cutoff)
        })?,
    )?;
    audio.raw_set(
        "set_bus_high_pass",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let cutoff = match value {
                Value::Nil => None,
                Value::Integer(value) => Some(value as f64),
                Value::Number(value) => Some(value),
                _ => {
                    return Err(mlua::Error::runtime(
                        "Audio bus high-pass cutoff must be a number or nil",
                    ))
                }
            };
            current_callback(lua)?
                .scene
                .set_bus_high_pass(name.as_ref(), cutoff)
        })?,
    )?;
    audio.raw_set(
        "bus_high_pass",
        lua.create_function(|lua, name: LuaString| {
            current_callback(lua)?
                .scene
                .bus_high_pass(name.to_str()?.as_ref())
        })?,
    )?;
    audio.raw_set(
        "bus_low_pass",
        lua.create_function(|lua, name: LuaString| {
            current_callback(lua)?
                .scene
                .bus_low_pass(name.to_str()?.as_ref())
        })?,
    )?;
    audio.raw_set(
        "bus_volume",
        lua.create_function(|lua, name: LuaString| {
            current_callback(lua)?
                .scene
                .bus_volume(name.to_str()?.as_ref())
        })?,
    )?;
    audio.raw_set(
        "set_paused",
        lua.create_function(|lua, value: Value| {
            let Value::Boolean(paused) = value else {
                return Err(mlua::Error::runtime("Audio pause requires a boolean"));
            };
            current_callback(lua)?.scene.set_mixer_paused(paused);
            Ok(())
        })?,
    )?;
    source_audio::add_audio_fades(lua, &audio)?;
    beat::install(lua, &audio)?;
    host.raw_set("audio", read_only_table(lua, &audio)?)?;
    let locale = lua.create_table()?;
    locale.raw_set(
        "add",
        lua.create_function(|lua, (language, strings): (LuaString, Table)| {
            let mut entries = std::collections::BTreeMap::new();
            for pair in strings.pairs::<Value, Value>() {
                let (Value::String(key), Value::String(text)) = pair? else {
                    return Err(mlua::Error::runtime(
                        "host.locale.add takes a table of key = string",
                    ));
                };
                let (key, text) = (key.to_str()?, text.to_str()?);
                if key.is_empty() || key.len() > rot_scene::game_ui::MAX_UI_KEY_BYTES {
                    return Err(mlua::Error::runtime(
                        "A localization key must be 1 to 128 bytes",
                    ));
                }
                if text.len() > rot_scene::game_ui::MAX_UI_TEXT_BYTES || text.contains('\0') {
                    return Err(mlua::Error::runtime(format!(
                        "The string for {:?} is longer than a Text allows",
                        &*key
                    )));
                }
                entries.insert(key.to_owned(), text.to_owned());
            }
            current_callback(lua)?
                .scene
                .locale_add(language.to_str()?.as_ref(), entries)
        })?,
    )?;
    locale.raw_set(
        "set",
        lua.create_function(|lua, language: LuaString| {
            current_callback(lua)?
                .scene
                .locale_set(language.to_str()?.as_ref())
        })?,
    )?;
    locale.raw_set(
        "language",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.locale_language()))?,
    )?;
    locale.raw_set(
        "text",
        lua.create_function(|lua, key: LuaString| {
            Ok(current_callback(lua)?
                .scene
                .locale_text(key.to_str()?.as_ref()))
        })?,
    )?;
    crate::lua_locale::register(lua, &locale)?;
    host.raw_set("locale", read_only_table(lua, &locale)?)?;
    host.raw_set(
        "load_scene",
        lua.create_function(|lua, name: LuaString| {
            let name = name.to_str()?;
            current_callback(lua)?.scene.load(name.as_ref())
        })?,
    )?;
    crate::scene_flow::register_load(lua, &host)?;
    crate::lua_assets::install(lua, &host)?;
    host.raw_set(
        "reload_scene",
        lua.create_function(|lua, ()| {
            current_callback(lua)?.scene.reload();
            Ok(())
        })?,
    )?;
    host.raw_set(
        "quit",
        lua.create_function(|lua, ()| {
            current_callback(lua)?.scene.quit();
            Ok(())
        })?,
    )?;
    host.raw_set("spawn", lua.create_function(spawn_object)?)?;
    host.raw_set("load_additive", lua.create_function(load_additive)?)?;
    host.raw_set("destroy", lua.create_function(destroy_object)?)?;
    crate::kept::register(lua, &host)?;
    host.raw_set(
        "layer_mask",
        lua.create_function(|lua, names: Table| {
            let snapshot = current_callback(lua)?;
            layer_mask(&snapshot, names)
        })?,
    )?;
    host.raw_set(
        "raycast",
        lua.create_function(
            |lua, (origin, direction, max_distance, options): (Table, Table, f64, Option<Table>)| {
                let snapshot = current_callback(lua)?;
                raycast_lua(lua, &snapshot, &origin, &direction, max_distance, options.as_ref())
            },
        )?,
    )?;
    host.raw_set(
        "shapecast",
        lua.create_function(
            |lua,
             (shape, origin, direction, max_distance, options): (
                Table,
                Table,
                Table,
                f64,
                Option<Table>,
            )| {
                let snapshot = current_callback(lua)?;
                shapecast_lua(
                    lua,
                    &snapshot,
                    &shape,
                    &origin,
                    &direction,
                    max_distance,
                    options.as_ref(),
                )
            },
        )?,
    )?;
    host.raw_set("overlap_all", lua.create_function(overlap::overlap_all)?)?;
    host.raw_set(
        "sweep",
        lua.create_function(
            |lua, (probe, delta, options): (AnyUserData, Table, Option<Table>)| {
                let snapshot = current_callback(lua)?;
                let probe = probe.borrow::<ObjectHandle>()?;
                let binding_id = snapshot.active_binding_id();
                let layers = query_layers(&snapshot, options.as_ref())?;
                let allows = |id: &str| {
                    snapshot.lookup.ids.get(id).is_some_and(|&owner| {
                        layers
                            .is_some_and(|mask| mask & (1 << snapshot.committed_layer(owner)) != 0)
                    })
                };
                snapshot.queries.sweep_lua(
                    lua,
                    binding_id,
                    probe.query_id(&snapshot)?,
                    delta,
                    layers.map(|_| &allows as &dyn Fn(&str) -> bool),
                )
            },
        )?,
    )?;
    host.raw_set(
        "overlap",
        lua.create_function(
            |lua,
             (probe, position, sensor, options): (
                AnyUserData,
                Table,
                AnyUserData,
                Option<Table>,
            )| {
                let snapshot = current_callback(lua)?;
                let probe = probe.borrow::<ObjectHandle>()?;
                let sensor = sensor.borrow::<ObjectHandle>()?;
                let binding_id = snapshot.active_binding_id();
                let sensor_owner = sensor.index_in(&snapshot);
                let mesh_sensor = sensor_owner
                    .and_then(|owner| snapshot.physics.as_ref()?.borrow().mesh_sensor(owner));
                let layers = query_layers(&snapshot, options.as_ref())?;
                let sensor_allowed = layers.is_none_or(|mask| {
                    sensor_owner
                        .is_some_and(|owner| mask & (1 << snapshot.committed_layer(owner)) != 0)
                });
                snapshot.queries.overlap_lua(
                    lua,
                    binding_id,
                    probe.query_id(&snapshot)?,
                    position,
                    sensor.query_id(&snapshot)?,
                    mesh_sensor,
                    sensor_allowed,
                )
            },
        )?,
    )?;
    host.raw_set("wait", wait_fn.clone())?;
    host.raw_set("wait_frames", wait_frames_fn.clone())?;
    host.raw_set("wait_unscaled", wait_unscaled_fn.clone())?;
    host.raw_set("start_coroutine", lua.create_function(start_coroutine_lua)?)?;
    host.raw_set(
        "stop_coroutine",
        lua.create_function(|lua, id: Value| {
            let snapshot = current_callback(lua)?;
            let Some(coroutines) = &snapshot.coroutines else {
                return Err(mlua::Error::runtime(
                    "coroutines require an active component Play session",
                ));
            };
            let Value::Integer(id) = id else {
                return Ok(false);
            };
            let Ok(id) = u64::try_from(id) else {
                return Ok(false);
            };
            let stopped = coroutines
                .borrow_mut()
                .stop(snapshot.active_slot_index(), id);
            Ok(stopped)
        })?,
    )?;
    host.raw_set(
        "stop_all_coroutines",
        lua.create_function(|lua, ()| {
            let snapshot = current_callback(lua)?;
            let Some(coroutines) = &snapshot.coroutines else {
                return Err(mlua::Error::runtime(
                    "coroutines require an active component Play session",
                ));
            };
            coroutines
                .borrow_mut()
                .stop_all(snapshot.active_slot_index());
            Ok(())
        })?,
    )?;
    host.raw_set(
        "on",
        lua.create_function(|lua, (name, callback): (LuaString, Function)| {
            let snapshot = current_callback(lua)?;
            let Some(events) = &snapshot.events else {
                return Err(mlua::Error::runtime(
                    "events require an active component Play session",
                ));
            };
            let name = parse_event_name(&name)?;
            let id = events.borrow_mut().subscribe(
                (snapshot.active_slot_index(), snapshot.lasting_kind()),
                name,
                callback,
            )?;
            Ok(id as i64)
        })?,
    )?;
    host.raw_set(
        "off",
        lua.create_function(|lua, id: Value| {
            let snapshot = current_callback(lua)?;
            let Some(events) = &snapshot.events else {
                return Err(mlua::Error::runtime(
                    "events require an active component Play session",
                ));
            };
            let Value::Integer(id) = id else {
                return Ok(false);
            };
            let Ok(id) = u64::try_from(id) else {
                return Ok(false);
            };
            let removed = events.borrow_mut().unsubscribe(id);
            Ok(removed)
        })?,
    )?;
    host.raw_set("emit", lua.create_function(emit_event_lua)?)?;
    host.raw_set(
        "log",
        lua.create_function(|lua, value: Value| push_script_log(lua, ScriptLogLevel::Info, value))?,
    )?;
    host.raw_set(
        "warn",
        lua.create_function(|lua, value: Value| {
            push_script_log(lua, ScriptLogLevel::Warning, value)
        })?,
    )?;
    if kinematic {
        host.raw_set(
            "move_and_slide",
            lua.create_function(|lua, delta: Value| {
                let snapshot = current_callback(lua)?;
                snapshot
                    .queries
                    .move_and_slide_lua(lua, snapshot.active_binding_id(), delta)
            })?,
        )?;
        host.raw_set(
            "sensor_crossing",
            lua.create_function(|lua, name: LuaString| {
                let snapshot = current_callback(lua)?;
                let slot = snapshot.active_slot();
                snapshot.queries.sensor_crossing_lua(
                    lua,
                    &slot.component_id,
                    &slot.properties,
                    name,
                )
            })?,
        )?;
    }
    if has_sound {
        host.raw_set(
            "play_sound",
            lua.create_function(|lua, name: Value| {
                let snapshot = current_callback(lua)?;
                let audio = snapshot.audio.as_ref().ok_or_else(|| {
                    mlua::Error::runtime(
                        "sound cue queue is unavailable in the current Play session",
                    )
                })?;
                audio.play_sound(snapshot.active_binding_id(), name, &snapshot.shares)
            })?,
        )?;
        host.raw_set(
            "play_sound_at",
            lua.create_function(
                |lua, (name, position, volume): (Value, Table, Option<f64>)| {
                    let snapshot = current_callback(lua)?;
                    let audio = snapshot.audio.as_ref().ok_or_else(|| {
                        mlua::Error::runtime(
                            "sound cue queue is unavailable in the current Play session",
                        )
                    })?;
                    let position = read_vec3_fast(&position)?;
                    if position.iter().any(|axis| !axis.is_finite()) {
                        return Err(mlua::Error::runtime(
                            "play_sound_at requires a finite position",
                        ));
                    }
                    audio.play_sound_at(
                        snapshot.active_binding_id(),
                        name,
                        (position, volume.unwrap_or(1.0)),
                        &snapshot.shares,
                    )
                },
            )?,
        )?;
    }

    host.raw_set("ui", menu::namespace(lua)?)?;
    host.raw_set("save", crate::lua_save::namespace(lua)?)?;
    host.raw_set("net", crate::lua_net::namespace(lua)?)?;
    host.raw_set("quality", crate::lua_quality::namespace(lua)?)?;
    host.raw_set("window", crate::lua_window::namespace(lua)?)?;
    host.raw_set("post", crate::lua_post::namespace(lua)?)?;
    host.raw_set("wind", crate::lua_wind::namespace(lua)?)?;
    host.raw_set("shader", crate::lua_shader::namespace(lua)?)?;
    host.raw_set("debug", crate::lua_debug_draw::namespace(lua)?)?;
    host.raw_set("nav", crate::lua_nav::namespace(lua)?)?;
    host.raw_set("ai", crate::lua_ai::namespace(lua)?)?;
    host.raw_set("vars", crate::game_vars::namespace(lua)?)?;
    host.raw_set("log_path", crate::lua_debug_draw::log_path(lua)?)?;

    let get_self = lua.create_function(|lua, ()| {
        let snapshot = current_callback(lua)?;
        let owner_id = &snapshot.active_slot().owner_id;
        lua.create_userdata(ObjectHandle {
            session: Rc::downgrade(&snapshot.lookup.session),
            id: owner_id.clone(),
        })
    })?;
    let get_globals = lua.create_function(|lua, ()| current_callback(lua)?.scene.globals(lua))?;
    let get_arrived = lua.create_function(|lua, ()| crate::kept::arrived_kept(lua))?;
    let get_carried = lua.create_function(|lua, ()| crate::carried::read(lua))?;
    let index_fn: Function = lua
        .load(
            r#"
            local backing, get_self, get_globals, get_arrived, get_carried = ...
            return function(_, k)
                if k == "self" then
                    return get_self()
                elseif k == "globals" then
                    return get_globals()
                elseif k == "arrived_kept" then
                    return get_arrived()
                elseif k == "carried" then
                    return get_carried()
                end
                return backing[k]
            end
            "#,
        )
        .set_name("=rot_component_host_index")
        .call((host, get_self, get_globals, get_arrived, get_carried))?;
    let meta = lua.create_table_with_capacity(0, 2)?;
    meta.raw_set("__index", index_fn)?;
    meta.raw_set(
        "__newindex",
        lua.create_function(|_, ()| -> mlua::Result<()> {
            Err(mlua::Error::runtime("host API table is read-only"))
        })?,
    )?;
    let proxy = lua.create_table()?;
    proxy.set_metatable(Some(meta))?;
    Ok(proxy)
}

#[derive(Debug)]
pub(super) struct Module {
    start: Option<Function>,
    on_enable: Option<Function>,
    on_disable: Option<Function>,
    on_destroy: Option<Function>,
    pub(super) started: bool,
    update: Option<Function>,
    click: Option<Function>,
    value_changed: Option<Function>,
    submit: Option<Function>,
    on_collision_enter: Option<Function>,
    on_collision_exit: Option<Function>,
    on_trigger_enter: Option<Function>,
    on_trigger_exit: Option<Function>,
    on_animation_event: Option<Function>,
    on_net_message: Option<Function>,
    on_input_device_changed: Option<Function>,
    on_particle_hit: Option<Function>,
    on_joint_break: Option<Function>,
    on_break: Option<Function>,
    on_late_update: Option<Function>,
    /// `on_carry()`: this script's data for the next scene when it is kept.
    on_carry: Option<Function>,
    /// `on_load(transform, properties, data, host)`: what `on_save`
    /// returned, handed back by `host.save.restore`.
    on_load: Option<Function>,
    /// `on_save_edited(slot, host)`: a save's check value did not match.
    pub(super) on_save_edited: Option<Function>,
    /// `on_beat(transform, properties, bar, beat, host)`.
    on_beat: Option<Function>,
    /// `on_nav_changed(transform, properties, host)`.
    on_nav_changed: Option<Function>,
    /// The script has an `on_predict`, which `lua_predict.rs` loads apart.
    predicts: bool,
    pub(super) host: Table,
    pub(super) props: Table,
    /// What other scripts reach through `Script:call` and `Script.properties`.
    pub(super) call: Rc<script_calls::CallTarget>,
    pub(super) defaults: Option<super::script_properties::Defaults>,
    pub(super) last_attempt: u64,
    pub(super) source_hash: String,
}

#[path = "lua_beat.rs"]
mod beat;

#[path = "lua_breaks.rs"]
pub(super) mod breaks;
#[path = "lua_bus_tuning.rs"]
mod bus_tuning;
#[path = "lua_input_device.rs"]
pub(crate) mod input_device;
#[path = "lua_nav_changed.rs"]
mod nav_changed;
#[path = "lua_save_objects.rs"]
pub(crate) mod save_objects;
#[path = "lua_script_calls.rs"]
mod script_calls;
pub(super) use script_calls::ScriptCalls;

impl Module {
    pub(super) fn set_props(&mut self, props: Table) {
        self.call.set_props(props.clone());
        self.props = props;
    }

    pub(super) fn handles_late_update(&self) -> bool {
        self.on_late_update.is_some()
    }

    pub(super) fn handles_animation_event(&self) -> bool {
        self.on_animation_event.is_some()
    }

    pub(super) fn handles_net_message(&self) -> bool {
        self.on_net_message.is_some()
    }

    pub(super) fn handles_particle_hit(&self) -> bool {
        self.on_particle_hit.is_some()
    }

    pub(super) fn predicts(&self) -> bool {
        self.predicts
    }
    pub(super) fn carry_callback(&self) -> Option<&Function> {
        self.on_carry.as_ref()
    }

    pub(super) fn handles_contact_event(&self, kind: ContactEventKind) -> bool {
        match kind {
            ContactEventKind::CollisionEnter => self.on_collision_enter.is_some(),
            ContactEventKind::CollisionExit => self.on_collision_exit.is_some(),
            ContactEventKind::TriggerEnter => self.on_trigger_enter.is_some(),
            ContactEventKind::TriggerExit => self.on_trigger_exit.is_some(),
        }
    }
}

#[cfg(test)]
#[path = "lua_api_docs_tests.rs"]
mod docs_tests;

#[derive(Clone, Debug, Default)]
pub(super) struct SlotMeta {
    pub(super) component_id: String,
    pub(super) source_id: String,
    pub(super) owner_id: String,
    pub(super) properties: Arc<BTreeMap<String, PropertyValue>>,
}

#[derive(Debug)]
pub(super) struct BatchState {
    pub(super) state: Table,
    pub(super) count: usize,
    cbs: Table,
    props: Table,
    hosts: Table,
    trs: Table,
    pub(super) slot_index_vec: Arc<Vec<usize>>,
    pub(super) owner_index_vec: Vec<usize>,
    pub(super) resync_poses: Cell<bool>,
    shared_props_without_host: Cell<bool>,
    profile_owners: RefCell<Option<Vec<BatchOwner>>>,
}

impl BatchState {
    pub(super) fn try_build(
        engine: &Engine,
        instances: &[Option<Module>],
        slots: &[super::component_runtime::ComponentScriptSlot],
    ) -> mlua::Result<Option<Self>> {
        if instances.is_empty()
            || instances
                .iter()
                .zip(slots)
                .any(|(module, slot)| slot.active && module.is_none())
        {
            return Ok(None);
        }
        if slots
            .iter()
            .any(|s| s.movement == rot_scene::component_scene::ScriptMovement::KinematicSphere)
        {
            return Ok(None);
        }
        let mut active_indices = Vec::new();
        let mut seen_owners = HashSet::new();
        for (slot_idx, opt) in instances.iter().enumerate() {
            let Some(module) = opt.as_ref() else {
                continue;
            };
            if slots[slot_idx].active && module.update.is_some() {
                if !seen_owners.insert(slots[slot_idx].owner_index) {
                    return Ok(None);
                }
                active_indices.push(slot_idx);
            }
        }
        if active_indices.is_empty() {
            return Ok(None);
        }
        let lua = &engine.lua;
        let count = active_indices.len();
        let state = lua.create_table_with_capacity(1, 0)?;
        state.raw_set(1i64, 0usize)?;
        let cbs = lua.create_table_with_capacity(count, 0)?;
        let props = lua.create_table_with_capacity(count, 0)?;
        let hosts = lua.create_table_with_capacity(count, 0)?;
        let trs = lua.create_table_with_capacity(count, 0)?;
        let mut slot_index_vec = Vec::with_capacity(count);
        let mut owner_index_vec = Vec::with_capacity(count);
        for (k0, &slot_idx) in active_indices.iter().enumerate() {
            let k = (k0 + 1) as i64;
            let module = instances[slot_idx].as_ref().expect("checked all Some");
            let owner_idx = slots[slot_idx].owner_index;
            cbs.raw_set(k, module.update.as_ref().expect("checked update").clone())?;
            props.raw_set(k, module.props.clone())?;
            hosts.raw_set(k, module.host.clone())?;
            slot_index_vec.push(slot_idx);
            owner_index_vec.push(owner_idx);
        }
        let first = instances[active_indices[0]]
            .as_ref()
            .expect("active module");
        let shared_props_without_host = active_indices.iter().all(|&slot| {
            let module = instances[slot].as_ref().expect("active module");
            let callback = module.update.as_ref().expect("active callback").info();
            module.props == first.props
                && callback.what == "Lua"
                && !callback.is_vararg
                && callback.num_params <= 3
        });
        Ok(Some(Self {
            shared_props_without_host: Cell::new(shared_props_without_host),
            state,
            count,
            cbs,
            props,
            hosts,
            trs,
            slot_index_vec: Arc::new(slot_index_vec),
            owner_index_vec,
            resync_poses: Cell::new(true),
            profile_owners: RefCell::default(),
        }))
    }

    pub(super) fn sync_poses(
        &self,
        engine: &Engine,
        local_transforms: &[Transform],
    ) -> Result<(), Diagnostic> {
        if !self.resync_poses.get() {
            return Ok(());
        }
        let scratch = &engine.component_cache.transform_scratch;
        let poses = self.owner_index_vec.iter().map(|&owner_idx| {
            let t = &local_transforms[owner_idx];
            [
                t.translation[0],
                t.translation[1],
                t.translation[2],
                t.rotation[0],
                t.rotation[1],
                t.rotation[2],
                t.scale[0],
                t.scale[1],
                t.scale[2],
            ]
        });
        self.trs
            .write_pose_batch(&scratch.k_tr, &scratch.k_rot, &scratch.k_sc, poses)
            .map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))
    }

    pub(super) fn run(&self, engine: &Engine, dt: f64) -> mlua::Result<()> {
        let Some(capture) = engine.script_capture() else {
            return self.run_with_state(engine, dt, &self.state);
        };
        let mut owners = self.profile_owners.borrow_mut();
        if owners.is_none() {
            let snapshot = current_callback(&engine.lua)?;
            let mut sources = HashMap::<ProfileSource, (usize, Arc<ProfileSource>)>::new();
            let mut entries = Vec::with_capacity(self.count.min(super::script_profile::MAX_DETAIL));
            for (index, &slot) in self
                .slot_index_vec
                .iter()
                .take(super::script_profile::MAX_DETAIL)
                .enumerate()
            {
                let meta = &snapshot.lookup.slots[slot];
                let function = self.cbs.raw_get::<Function>(index + 1)?;
                let hash = engine
                    .cache
                    .get(&meta.source_id)
                    .map(|entry| entry.hash.as_str());
                let source = capture.source(
                    &meta.source_id,
                    hash,
                    &function,
                    Some(&snapshot.lookup.scene),
                );
                let next_group = sources.len();
                let (group, source) = sources
                    .entry(source.clone())
                    .or_insert_with(|| (next_group, Arc::new(source)));
                entries.push(BatchOwner {
                    source: source.clone(),
                    group: *group,
                    owner: ProfileOwner {
                        binding_id: meta.component_id.clone(),
                        object_id: Some(meta.owner_id.clone()),
                    },
                });
            }
            *owners = Some(entries);
        }
        let proxy = engine.lua.create_table()?;
        let meta = engine.lua.create_table()?;
        let state = self.state.clone();
        let profiler = capture.clone();
        meta.raw_set(
            "__newindex",
            engine
                .lua
                .create_function(move |_, (_, key, cursor): (Table, i64, usize)| {
                    state.raw_set(key, cursor)?;
                    profiler.next_batch_slot(cursor - 1);
                    Ok(())
                })?,
        )?;
        proxy.set_metatable(Some(meta))?;
        capture.start_batch(self.count, owners.as_deref().unwrap_or_default());
        let result = self.run_with_state(engine, dt, &proxy);
        capture.finish_batch(
            result.is_err() || engine.failure.get().is_some(),
            owners.as_deref().unwrap_or_default(),
        );
        if let Some(&slot) = self.slot_index_vec.first() {
            if let Ok(snapshot) = current_callback(&engine.lua) {
                snapshot.log_profile_warning(Some(slot));
            }
        }
        result
    }

    fn run_with_state(&self, engine: &Engine, dt: f64, state: &Table) -> mlua::Result<()> {
        engine.component_cache.batch_runner.call((
            state,
            self.count,
            &self.cbs,
            &self.props,
            &self.hosts,
            &self.trs,
            dt,
            self.shared_props_without_host.get(),
        ))
    }

    pub(super) fn update_slot_props(&self, slot_index: usize, props: &Table) -> mlua::Result<()> {
        if let Some(pos) = self
            .slot_index_vec
            .iter()
            .position(|&idx| idx == slot_index)
        {
            self.props.raw_set((pos + 1) as i64, props.clone())?;
            self.shared_props_without_host.set(false);
        }
        Ok(())
    }

    fn visit_dirty(
        &self,
        engine: &Engine,
        mut on_pose: impl FnMut(usize, usize, Transform) -> Option<Diagnostic>,
    ) -> Result<(), (usize, Diagnostic)> {
        let scratch = &engine.component_cache.transform_scratch;
        let mut invalid: Option<(usize, Diagnostic)> = None;
        let read_res = self.trs.read_pose_batch(
            &scratch.k_tr,
            &scratch.k_rot,
            &scratch.k_sc,
            self.count,
            |cursor, raw| {
                if invalid.is_some() {
                    return;
                }
                let owner_idx = self.owner_index_vec[cursor - 1];
                let pose = Transform {
                    translation: [raw[0], raw[1], raw[2]],
                    rotation: [raw[3], raw[4], raw[5]],
                    scale: [raw[6], raw[7], raw[8]],
                };
                if let Some(err) = on_pose(cursor, owner_idx, pose) {
                    let failing_slot = self.slot_index_vec.get(cursor - 1).copied().unwrap_or(0);
                    invalid = Some((failing_slot, err));
                }
            },
        );
        if let Err((cursor, err)) = read_res {
            let failing_slot = cursor
                .checked_sub(1)
                .and_then(|idx| self.slot_index_vec.get(idx).copied())
                .unwrap_or(0);
            return Err((
                failing_slot,
                engine.error(err, Phase::Output, DiagnosticCode::InvalidOutput),
            ));
        }
        if let Some(err) = invalid {
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn collect_dirty_direct(
        &self,
        engine: &Engine,
        committed: &[Transform],
        staged: &mut Option<Vec<Transform>>,
        mut clone_staged: impl FnMut(&[Transform]) -> Vec<Transform>,
    ) -> Result<(), (usize, Diagnostic)> {
        self.visit_dirty(engine, |_cursor, owner_idx, pose| {
            let current = match staged.as_deref() {
                Some(s) => &s[owner_idx],
                None => &committed[owner_idx],
            };
            // Most movers only translate. The other six channels already passed
            // validation in the committed or staged pose.
            let same_basis = current.rotation.map(f32::to_bits) == pose.rotation.map(f32::to_bits)
                && current.scale.map(f32::to_bits) == pose.scale.map(f32::to_bits);
            if !same_basis
                || current.translation.map(f32::to_bits) != pose.translation.map(f32::to_bits)
            {
                if !same_basis || !pose.has_valid_translation() {
                    if let Err(err) = pose.validate() {
                        return Some(Diagnostic::plain(
                            DiagnosticCode::InvalidOutput,
                            Phase::Output,
                            &err.to_string(),
                        ));
                    }
                }
                match staged.as_mut() {
                    Some(s) => s[owner_idx] = pose,
                    None => {
                        let mut v = clone_staged(committed);
                        v[owner_idx] = pose;
                        *staged = Some(v);
                    }
                }
            }
            None
        })
    }

    pub(super) fn collect_dirty(
        &self,
        engine: &Engine,
        base_transforms: &[Transform],
        out: &mut Vec<(usize, usize, Transform)>,
    ) -> Result<(), (usize, Diagnostic)> {
        out.clear();
        self.visit_dirty(engine, |cursor, owner_idx, pose| {
            if !same_transform(&base_transforms[owner_idx], &pose) {
                if let Err(err) = pose.validate() {
                    return Some(Diagnostic::plain(
                        DiagnosticCode::InvalidOutput,
                        Phase::Output,
                        &err.to_string(),
                    ));
                }
                out.push((cursor, owner_idx, pose));
            }
            None
        })
    }
}

/// Cloned Runtime snapshots still own their committed Rust values. Only the
/// current tick may advance the shared VM instances for that run.
#[derive(Debug)]
pub(super) struct Modules {
    owner: Rc<Cell<u64>>,
    pub(super) tick: u64,
    pub(super) stopped: bool,
    pub(super) max_attempt: u64,
    pub(super) instances: Vec<Option<Module>>,
    pub(super) host_per_slot: Rc<Vec<Option<Table>>>,
    pub(super) batch: Option<BatchState>,
    pub(super) lookup: Rc<ObjectLookup>,
    pub(super) events: Rc<RefCell<EventBus>>,
    pub(super) coroutines: Rc<RefCell<CoroutineScheduler>>,
    pub(super) calls: Rc<ScriptCalls>,
    pub(super) pending_spawn_start: Vec<usize>,
}

impl Modules {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        engine: &Engine,
        instances: Vec<Option<Module>>,
        host_per_slot: Rc<Vec<Option<Table>>>,
        slots: &[super::component_runtime::ComponentScriptSlot],
        lookup: Rc<ObjectLookup>,
        events: Rc<RefCell<EventBus>>,
        coroutines: Rc<RefCell<CoroutineScheduler>>,
        calls: Rc<ScriptCalls>,
    ) -> Option<Rc<RefCell<Self>>> {
        // The scripts of scenes open beside this one come in at the start.
        // So do those of World Parts, now or later.
        (lookup.scene.brings_scenes() || instances.iter().any(Option::is_some)).then(|| {
            let batch = BatchState::try_build(engine, &instances, slots)
                .ok()
                .flatten();
            Rc::new(RefCell::new(Self {
                owner: engine.binding_count.clone(),
                tick: 0,
                stopped: false,
                max_attempt: 0,
                instances,
                host_per_slot,
                batch,
                lookup,
                events,
                coroutines,
                calls,
                pending_spawn_start: Vec::new(),
            }))
        })
    }

    /// Mark the slots whose Lua ran outside their own callback in a tick
    /// that failed, so the next step is refused until they are replaced.
    pub(super) fn mark_ran(&mut self, ran: &[usize], attempt: u64) {
        for &index in ran {
            if let Some(Some(module)) = self.instances.get_mut(index) {
                module.last_attempt = module.last_attempt.max(attempt);
                self.max_attempt = self.max_attempt.max(attempt);
            }
        }
    }

    pub(super) fn validate(&self, engine: &Engine, tick: u64) -> Result<(), Diagnostic> {
        if !Rc::ptr_eq(&self.owner, &engine.binding_count) || self.tick != tick || self.stopped {
            return Err(Diagnostic::plain(
                DiagnosticCode::StaleCommit,
                Phase::Setup,
                "Lua components require the current Play session",
            ));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct EventSubscription {
    id: u64,
    module_index: usize,
    /// Whose share it counts to.
    kind: usize,
    callback: Function,
}

#[derive(Debug, Default)]
pub(super) struct EventBus {
    next_id: u64,
    subscriptions: HashMap<String, Vec<EventSubscription>>,
    /// By the kind of work they count to, as the events of this tick are.
    total: [usize; Work::KINDS],
    depth: usize,
    dispatched_this_tick: [usize; Work::KINDS],
    /// `host.commands` handlers, which go with their script as listeners do.
    pub(super) commands: crate::component_runtime::component_commands::Registry,
    /// The `host.save.on_upgrade` function, which goes the same way.
    pub(super) save_upgrade: crate::save_upgrade::Registered,
}

impl EventBus {
    pub(super) fn new_trial(next_id: u64) -> Self {
        Self {
            next_id,
            ..Self::default()
        }
    }

    pub(super) fn next_id(&self) -> u64 {
        self.next_id
    }

    pub(super) fn begin_tick(&mut self) {
        self.depth = 0;
        self.dispatched_this_tick = Default::default();
    }

    pub(super) fn merge_from(&mut self, trial: Self) {
        self.next_id = self.next_id.max(trial.next_id);
        self.commands.merge_from(trial.commands);
        self.save_upgrade.merge_from(trial.save_upgrade);
        for (name, subs) in trial.subscriptions {
            for sub in &subs {
                self.total[sub.kind] += 1;
            }
            self.subscriptions.entry(name).or_default().extend(subs);
        }
    }

    fn subscribe(
        &mut self,
        (module_index, kind): (usize, usize),
        event_name: String,
        callback: Function,
    ) -> mlua::Result<u64> {
        if self.total[kind] >= MAX_EVENT_SUBSCRIPTIONS {
            return Err(mlua::Error::runtime(
                "event subscription limit exceeded for current Play session",
            ));
        }
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| mlua::Error::runtime("event subscription IDs exhausted"))?;
        let id = self.next_id;
        self.subscriptions
            .entry(event_name)
            .or_default()
            .push(EventSubscription {
                id,
                module_index,
                kind,
                callback,
            });
        self.total[kind] += 1;
        Ok(id)
    }

    fn unsubscribe(&mut self, id: u64) -> bool {
        let mut removed = false;
        self.subscriptions.retain(|_, list| {
            list.retain(|item| {
                let goes = item.id == id;
                self.total[item.kind] -= usize::from(goes);
                removed |= goes;
                !goes
            });
            !list.is_empty()
        });
        removed
    }

    pub(super) fn subscribers(&self, name: &str) -> impl Iterator<Item = usize> + '_ {
        self.subscriptions
            .get(name)
            .into_iter()
            .flatten()
            .map(|entry| entry.module_index)
    }

    pub(super) fn prune_module(&mut self, module_index: usize) {
        self.commands.prune_module(module_index);
        self.save_upgrade.prune_module(module_index);
        self.subscriptions.retain(|_, list| {
            list.retain(|item| {
                let goes = item.module_index == module_index;
                self.total[item.kind] -= usize::from(goes);
                !goes
            });
            !list.is_empty()
        });
    }
}

#[derive(Clone, Debug)]
enum SafePayload {
    Nil,
    Bool(bool),
    Integer(i64),
    Number(f64),
    String(String),
    Object(String),
    Table(Vec<(SafePayload, SafePayload)>),
}

impl SafePayload {
    fn from_lua(
        value: &Value,
        snapshot: &CallbackSnapshot,
        depth: usize,
        budget: &mut usize,
    ) -> mlua::Result<Self> {
        Self::from_lua_as(value, snapshot, depth, budget, "event payload")
    }

    /// Copy a value under the payload rules; `what` names it in errors.
    fn from_lua_as(
        value: &Value,
        snapshot: &CallbackSnapshot,
        depth: usize,
        budget: &mut usize,
        what: &str,
    ) -> mlua::Result<Self> {
        let fail = |problem: &str| mlua::Error::runtime(format!("{what} {problem}"));
        if depth > MAX_PAYLOAD_DEPTH {
            return Err(fail("nesting exceeds maximum depth (4)"));
        }
        match value {
            Value::Nil => Ok(Self::Nil),
            Value::Boolean(b) => Ok(Self::Bool(*b)),
            Value::Integer(i) => Ok(Self::Integer(*i)),
            Value::Number(n) => {
                if !n.is_finite() {
                    return Err(fail("number must be finite"));
                }
                Ok(Self::Number(*n))
            }
            Value::String(s) => {
                if s.as_bytes().len() > MAX_PAYLOAD_STRING_BYTES {
                    return Err(fail("string exceeds 4096 bytes"));
                }
                let text = s.to_str()?.to_owned();
                Ok(Self::String(text))
            }
            Value::UserData(ud) => {
                let handle = ud
                    .borrow::<ObjectHandle>()
                    .map_err(|_| fail("only accepts Object handles as userdata"))?;
                if handle.index_in(snapshot).is_none() {
                    return Err(fail(
                        "Object handle must belong to the current Play session",
                    ));
                }
                Ok(Self::Object(handle.id.clone()))
            }
            Value::Table(tbl) => {
                if tbl.metatable().is_some() {
                    return Err(fail("tables must not have metatables"));
                }
                let mut entries = Vec::new();
                for pair in tbl.pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    if *budget >= MAX_PAYLOAD_KEYS {
                        return Err(fail("exceeds 64 keys across nested tables"));
                    }
                    *budget += 1;
                    let sk = Self::from_lua_as(&k, snapshot, depth + 1, budget, what)?;
                    let sv = Self::from_lua_as(&v, snapshot, depth + 1, budget, what)?;
                    entries.push((sk, sv));
                }
                Ok(Self::Table(entries))
            }
            _ => Err(fail(
                "only supports nil, booleans, numbers, strings, plain tables, and Object handles",
            )),
        }
    }

    fn to_lua(&self, lua: &Lua, session: &Rc<ObjectSession>) -> mlua::Result<Value> {
        match self {
            Self::Nil => Ok(Value::Nil),
            Self::Bool(b) => Ok(Value::Boolean(*b)),
            Self::Integer(i) => Ok(Value::Integer(*i)),
            Self::Number(n) => Ok(Value::Number(*n)),
            Self::String(s) => Ok(Value::String(lua.create_string(s)?)),
            Self::Object(id) => Ok(Value::UserData(lua.create_userdata(ObjectHandle {
                session: Rc::downgrade(session),
                id: id.clone(),
            })?)),
            Self::Table(entries) => {
                let tbl = lua.create_table_with_capacity(0, entries.len())?;
                for (k, v) in entries {
                    tbl.raw_set(k.to_lua(lua, session)?, v.to_lua(lua, session)?)?;
                }
                Ok(Value::Table(tbl))
            }
        }
    }
}

fn parse_event_name(name: &LuaString) -> mlua::Result<String> {
    if name.as_bytes().is_empty() || name.as_bytes().len() > MAX_EVENT_NAME_BYTES {
        return Err(mlua::Error::runtime(
            "event name must be 1..=128 UTF-8 bytes",
        ));
    }
    Ok(name.to_str()?.to_owned())
}

struct EventDepthGuard<'a>(&'a Rc<RefCell<EventBus>>);
impl Drop for EventDepthGuard<'_> {
    fn drop(&mut self) {
        let mut bus = self.0.borrow_mut();
        bus.depth = bus.depth.saturating_sub(1);
    }
}

/// Puts back what the scripts worked for before.
pub(super) struct WorkGuard<'a>(&'a CallbackSnapshot, Work, Option<Rc<str>>);
impl Drop for WorkGuard<'_> {
    fn drop(&mut self) {
        self.0.nav_queries.work_for(self.1);
        self.0.shares.begin(self.1);
        self.0.work_on.replace(self.2.take());
    }
}

pub(super) struct ActiveSlotGuard<'a> {
    slot: &'a Cell<usize>,
    prev_slot: usize,
    override_depth: &'a Cell<u32>,
    prev_depth: u32,
}
impl Drop for ActiveSlotGuard<'_> {
    fn drop(&mut self) {
        self.slot.set(self.prev_slot);
        self.override_depth.set(self.prev_depth);
    }
}

pub(super) fn push_slot_override<'a>(
    snapshot: &'a CallbackSnapshot,
    module_index: usize,
) -> ActiveSlotGuard<'a> {
    let prev_slot = snapshot.active_slot.replace(module_index);
    let prev_depth = snapshot.batch_override_depth.get();
    snapshot.batch_override_depth.set(prev_depth + 1);
    ActiveSlotGuard {
        slot: &snapshot.active_slot,
        prev_slot,
        override_depth: &snapshot.batch_override_depth,
        prev_depth,
    }
}

pub(super) fn emit_event_lua(lua: &Lua, event: (LuaString, Value)) -> mlua::Result<()> {
    emit_event_to_all(lua, event, |_, error| Err(error))
}

/// Calls every listener of an event. `failed` is asked about each that
/// fails, by its script's slot: an error is this call's, and `false` leaves
/// the listeners after it out.
pub(super) fn emit_event_to_all(
    lua: &Lua,
    (name, payload): (LuaString, Value),
    mut failed: impl FnMut(usize, mlua::Error) -> mlua::Result<bool>,
) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let Some(events_rc) = snapshot.events.as_ref() else {
        return Err(mlua::Error::runtime(
            "events require an active component Play session",
        ));
    };
    let Some(hosts) = snapshot.host_per_slot.as_ref() else {
        return Err(mlua::Error::runtime(
            "events require active Lua module hosts",
        ));
    };
    let name = parse_event_name(&name)?;
    let mut budget = 0usize;
    let payload = SafePayload::from_lua(&payload, &snapshot, 0, &mut budget)?;
    let listeners: Vec<(usize, Function)> = {
        let mut bus = events_rc.borrow_mut();
        if bus.depth >= MAX_EVENT_DEPTH {
            return Err(mlua::Error::runtime(
                "nested event emit depth exceeded limit (8)",
            ));
        }
        let kind = snapshot.shares.work().kind();
        if bus.dispatched_this_tick[kind] >= MAX_EVENTS_PER_TICK {
            return Err(mlua::Error::runtime(
                "per-tick event dispatch limit (4096) exceeded",
            ));
        }
        bus.dispatched_this_tick[kind] += 1;
        bus.depth += 1;
        bus.subscriptions
            .get(&name)
            .map(|subs| {
                subs.iter()
                    .map(|sub| (sub.module_index, sub.callback.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let _depth_guard = EventDepthGuard(events_rc);
    let session = &snapshot.lookup.session;
    for (module_index, callback) in listeners {
        let Some(sub_host) = hosts.get(module_index).and_then(|h| h.as_ref()) else {
            continue;
        };
        if let Some(calls) = &snapshot.calls {
            calls.note_ran(module_index);
        }
        let _slot_guard = push_slot_override(&snapshot, module_index);
        let _debug = debug_script(lua, &snapshot, module_index);
        let arg = payload.to_lua(lua, session)?;
        let told = snapshot.profile(
            module_index,
            Profile::Listener,
            &callback,
            None,
            Some(&name),
            || callback.call::<()>((arg, sub_host.clone())),
        );
        if let Err(error) = told {
            if !failed(module_index, error)? {
                break;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum CoroutineWait {
    Frames(u64),
    Seconds(f64),
    Unscaled(f64),
}

#[derive(Debug)]
struct ActiveCoroutine {
    id: u64,
    module_index: usize,
    thread: Thread,
    profile_source: Option<ProfileSource>,
    wait: CoroutineWait,
    /// What it was started for, and whose share it counts to.
    work: Work,
    work_on: Option<Rc<str>>,
    kind: usize,
    /// It starts when this load by address is answered, and is told how it
    /// went.
    load: Option<(u64, AnyUserData)>,
}

#[derive(Debug, Default)]
pub(super) struct CoroutineScheduler {
    next_id: u64,
    active: Vec<ActiveCoroutine>,
    module_epochs: Vec<u64>,
    stopped_ids: HashSet<u64>,
}

impl CoroutineScheduler {
    pub(super) fn new(slot_count: usize) -> Self {
        Self::new_trial(slot_count, 0)
    }

    pub(super) fn new_trial(slot_count: usize, next_id: u64) -> Self {
        Self {
            next_id,
            active: Vec::new(),
            module_epochs: vec![0; slot_count],
            stopped_ids: HashSet::new(),
        }
    }

    pub(super) fn resize_slots(&mut self, size: usize) {
        self.module_epochs.resize(size, 0);
    }

    pub(super) fn next_id(&self) -> u64 {
        self.next_id
    }

    pub(super) fn merge_from(&mut self, trial: Self) {
        self.next_id = self.next_id.max(trial.next_id);
        self.active.extend(trial.active);
    }

    pub(super) fn prune_module(&mut self, module_index: usize) {
        self.active.retain(|co| co.module_index != module_index);
        if let Some(epoch) = self.module_epochs.get_mut(module_index) {
            *epoch = epoch.wrapping_add(1);
        }
    }

    fn stop(&mut self, module_index: usize, id: u64) -> bool {
        let before = self.active.len();
        self.active
            .retain(|co| !(co.module_index == module_index && co.id == id));
        let removed = self.active.len() != before;
        if removed {
            return true;
        }
        self.stopped_ids.insert(id)
    }

    /// Every coroutine that has begun. What waits for a load by address has
    /// not.
    fn stop_all(&mut self, module_index: usize) {
        self.active
            .retain(|co| co.module_index != module_index || co.load.is_some());
        if let Some(epoch) = self.module_epochs.get_mut(module_index) {
            *epoch = epoch.wrapping_add(1);
        }
    }

    /// The loads by address that scripts wait for.
    pub(super) fn waiting_assets(&self) -> std::collections::BTreeSet<u64> {
        let loads = self.active.iter().filter_map(|co| co.load.as_ref());
        loads.map(|(handle, _)| *handle).collect()
    }

    pub(super) fn step(
        scheduler_rc: &Rc<RefCell<Self>>,
        engine: &Engine,
        snapshot: &CallbackSnapshot,
        resumed: &mut Vec<usize>,
        slots: &[SlotMeta],
        authoring: &rot_scene::Authoring,
        faults: &mut crate::component_runtime::component_net_stand::PeerFaults,
    ) -> Result<(), Diagnostic> {
        let mut ready = Vec::new();
        {
            let mut scheduler = scheduler_rc.borrow_mut();
            if scheduler.active.is_empty() {
                return Ok(());
            }
            let mut idx = 0;
            while idx < scheduler.active.len() {
                let co = &mut scheduler.active[idx];
                let answer = co.load.as_ref();
                let answer = answer.map(|(handle, _)| snapshot.scene.asset_answer(*handle));
                if answer == Some(Answer::Gone) {
                    scheduler.active.swap_remove(idx);
                    continue;
                }
                let due = match &mut co.wait {
                    _ if answer.is_some() => answer != Some(Answer::Waiting),
                    CoroutineWait::Frames(n) => {
                        *n = n.saturating_sub(1);
                        *n == 0
                    }
                    CoroutineWait::Seconds(rem) => {
                        *rem -= snapshot.fixed_dt;
                        snapshot.fixed_dt > 0.0 && *rem <= 1e-9
                    }
                    CoroutineWait::Unscaled(rem) => {
                        *rem -= snapshot.scene.unscaled_dt;
                        *rem <= 1e-9
                    }
                };
                if due {
                    ready.push(scheduler.active.swap_remove(idx));
                } else {
                    idx += 1;
                }
            }
        }
        // Loads are answered in the order a script asked for them, after the
        // waits, whose own order stays as it is.
        let (mut loads, mut ready): (Vec<_>, Vec<_>) =
            ready.into_iter().partition(|co| co.load.is_some());
        loads.sort_by_key(|co| co.load.as_ref().map(|(handle, _)| *handle));
        ready.append(&mut loads);
        for co in ready {
            let module_index = co.module_index;
            // One that a message started has instructions apart as well.
            let own = co.work.is_own();
            if !own && !faults.wait_begins(engine) {
                let wait = CoroutineWait::Frames(1);
                let later = ActiveCoroutine { wait, ..co };
                scheduler_rc.borrow_mut().active.push(later);
                continue;
            }
            let _work = snapshot.work_for(co.work, co.work_on.as_deref());
            resumed.push(module_index);
            let start_epoch = scheduler_rc.borrow().module_epochs[module_index];
            let _slot_guard = push_slot_override(snapshot, module_index);
            engine.binding_count.set(0);
            let _debug = debug_script(&engine.lua, snapshot, module_index).resumes(&co.thread);
            let told = co.load.map(|(handle, asset)| {
                let answer = snapshot.scene.asset_answer(handle);
                snapshot.scene.stage_asset(AssetWrite::Told(handle));
                match answer {
                    Answer::Failed(problem) => (None, Some(problem)),
                    _ => (Some(asset), None),
                }
            });
            let outcome = snapshot
                .profile_coroutine(module_index, co.profile_source.as_ref(), || match told {
                    Some(told) => resume_coroutine_once(&co.thread, told),
                    None => resume_coroutine_once(&co.thread, ()),
                })
                .map_err(|e| {
                    let slot = &slots[module_index];
                    let binding = &authoring.bindings[&slot.component_id];
                    engine
                        .error(e, Phase::Update, DiagnosticCode::Runtime)
                        .context(
                            &slot.component_id,
                            binding,
                            authoring.sources.get(&binding.source_id),
                        )
                });
            let outcome = match (outcome, co.work.peer()) {
                (Ok(outcome), _) => outcome,
                (Err(fault), Some(peer)) if !faults.stop(engine, &fault) => {
                    let event = co.work_on.as_deref().unwrap_or("a wait");
                    let about = (&*slots[module_index].source_id, format!("{event} later"));
                    faults.tell(engine, peer, about, event, &fault);
                    None
                }
                (Err(fault), _) => return Err(fault),
            };
            if !own {
                faults.wait_ends(engine);
            }
            if let Some(wait) = outcome {
                let mut scheduler = scheduler_rc.borrow_mut();
                if scheduler.module_epochs[module_index] == start_epoch
                    && !scheduler.stopped_ids.remove(&co.id)
                {
                    scheduler.active.push(ActiveCoroutine {
                        id: co.id,
                        module_index,
                        thread: co.thread,
                        profile_source: co.profile_source,
                        wait,
                        work: co.work,
                        work_on: co.work_on,
                        kind: co.kind,
                        load: None,
                    });
                }
            }
        }
        Ok(())
    }
}

fn resume_coroutine_once(
    thread: &Thread,
    with: impl IntoLuaMulti,
) -> mlua::Result<Option<CoroutineWait>> {
    let (kind, amount): (Option<LuaString>, Option<f64>) = thread.resume(with)?;
    match thread.status() {
        ThreadStatus::Resumable => {
            let wait = match (kind.as_ref().and_then(|s| s.to_str().ok()), amount) {
                (Some(tag), Some(val)) if tag.as_ref() == "seconds" => {
                    if !val.is_finite() || val < 0.0 {
                        return Err(mlua::Error::runtime(
                            "host.wait requires a finite non-negative number",
                        ));
                    }
                    CoroutineWait::Seconds(val)
                }
                (Some(tag), Some(val)) if tag.as_ref() == "unscaled" => {
                    if !val.is_finite() || val < 0.0 {
                        return Err(mlua::Error::runtime(
                            "host.wait_unscaled requires a finite non-negative number",
                        ));
                    }
                    CoroutineWait::Unscaled(val)
                }
                (Some(tag), Some(val)) if tag.as_ref() == "frames" => {
                    if !val.is_finite() || val < 0.0 || val.fract() != 0.0 {
                        return Err(mlua::Error::runtime(
                            "host.wait_frames requires a non-negative integer frame count",
                        ));
                    }
                    let frames = if val >= (u64::MAX as f64) {
                        u64::MAX
                    } else {
                        val as u64
                    };
                    CoroutineWait::Frames(frames)
                }
                _ => CoroutineWait::Frames(1),
            };
            Ok(Some(wait))
        }
        ThreadStatus::Finished
        | ThreadStatus::Error
        | ThreadStatus::Running
        | ThreadStatus::Normal => Ok(None),
    }
}

fn start_coroutine_lua(lua: &Lua, func: Function) -> mlua::Result<i64> {
    let snapshot = current_callback(lua)?;
    let Some(scheduler_rc) = snapshot.coroutines.as_ref() else {
        return Err(mlua::Error::runtime(
            "coroutines require an active component Play session",
        ));
    };
    let module_index = snapshot.active_slot_index();
    let (work, kind) = (snapshot.shares.work(), snapshot.lasting_kind());
    let (id, start_epoch) = {
        let mut scheduler = scheduler_rc.borrow_mut();
        // Handles limit the loads by address.
        let begun = scheduler.active.iter().filter(|co| co.load.is_none());
        let shared = || begun.clone().filter(|co| co.kind == kind);
        if shared().count() >= MAX_COROUTINES_TOTAL {
            return Err(mlua::Error::runtime(
                "total coroutine limit (4096) exceeded",
            ));
        }
        let own_count = shared()
            .filter(|co| co.module_index == module_index)
            .count();
        if own_count >= MAX_COROUTINES_PER_MODULE {
            return Err(mlua::Error::runtime(
                "per-script coroutine limit (64) exceeded",
            ));
        }
        scheduler.next_id = scheduler
            .next_id
            .checked_add(1)
            .ok_or_else(|| mlua::Error::runtime("coroutine IDs exhausted"))?;
        let epoch = scheduler.module_epochs[module_index];
        (scheduler.next_id, epoch)
    };
    let profile_source = snapshot.capture.as_ref().map(|capture| {
        capture.source(
            &snapshot.lookup.slots[module_index].source_id,
            None,
            &func,
            Some(&snapshot.lookup.scene),
        )
    });
    let thread = crate::coroutine_hooks::create(lua, func)?;
    if let Some(wait) = snapshot.profile_coroutine(module_index, profile_source.as_ref(), || {
        resume_coroutine_once(&thread, ())
    })? {
        let mut scheduler = scheduler_rc.borrow_mut();
        if scheduler.module_epochs[module_index] == start_epoch
            && !scheduler.stopped_ids.remove(&id)
        {
            scheduler.active.push(ActiveCoroutine {
                id,
                module_index,
                thread,
                profile_source,
                wait,
                work,
                work_on: snapshot.work_on.borrow().clone(),
                kind,
                load: None,
            });
        }
    } else {
        scheduler_rc.borrow_mut().stopped_ids.remove(&id);
    }
    Ok(id as i64)
}

/// Run `done(asset, err)` as a coroutine of the calling script once the load
/// `handle` is answered.
pub(super) fn wait_for_asset(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    done: Function,
    handle: u64,
    asset: AnyUserData,
) -> mlua::Result<()> {
    let Some(scheduler) = snapshot.coroutines.as_ref() else {
        return Err(mlua::Error::runtime(
            "host.assets.load requires an active component Play session",
        ));
    };
    let module_index = snapshot.active_slot_index();
    let profile_source = snapshot.capture.as_ref().map(|capture| {
        capture.source(
            &snapshot.lookup.slots[module_index].source_id,
            None,
            &done,
            Some(&snapshot.lookup.scene),
        )
    });
    let thread = crate::coroutine_hooks::create(lua, done)?;
    let mut scheduler = scheduler.borrow_mut();
    scheduler.next_id = scheduler
        .next_id
        .checked_add(1)
        .ok_or_else(|| mlua::Error::runtime("coroutine IDs exhausted"))?;
    let id = scheduler.next_id;
    scheduler.active.push(ActiveCoroutine {
        id,
        module_index,
        thread,
        profile_source,
        wait: CoroutineWait::Frames(1),
        work: snapshot.shares.work(),
        work_on: snapshot.work_on.borrow().clone(),
        kind: snapshot.lasting_kind(),
        load: Some((handle, asset)),
    });
    Ok(())
}

fn format_lua_log(value: Value) -> mlua::Result<String> {
    let text = match value {
        Value::Nil => "nil".to_owned(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Number(n) => {
            if !n.is_finite() {
                return Err(mlua::Error::runtime("log number must be finite"));
            }
            n.to_string()
        }
        Value::String(s) => s.to_str()?.to_owned(),
        _ => {
            return Err(mlua::Error::runtime(
                "host.log/warn supports strings, numbers, booleans, and nil",
            ))
        }
    };
    if text.len() <= MAX_LOG_MESSAGE_BYTES {
        return Ok(text);
    }
    let end = text
        .char_indices()
        .map(|(idx, _)| idx)
        .take_while(|&idx| idx <= MAX_LOG_MESSAGE_BYTES)
        .last()
        .unwrap_or(0);
    Ok(text[..end].to_owned())
}

/// The project script and line of the Lua code calling into the host.
pub(super) fn script_location(lua: &Lua) -> Option<(String, u32)> {
    script_location_from(lua, 1)
}

/// [`script_location`], looking from `depth` on: 0 inside a hook, whose
/// innermost function is the script's own.
pub(super) fn script_location_from(lua: &Lua, depth: usize) -> Option<(String, u32)> {
    (depth..=depth + 7)
        .map_while(|depth| {
            lua.inspect_stack(depth, |frame| {
                let source = frame.source().source?;
                let source = source.strip_prefix("@rot/").or_else(|| {
                    source
                        .strip_prefix('@')
                        .filter(|path| path.starts_with("Assets/"))
                })?;
                let line = u32::try_from(frame.current_line()?).ok()?;
                Some((source.to_owned(), line))
            })
        })
        .flatten()
        .next()
}

pub(super) fn push_script_log(lua: &Lua, level: ScriptLogLevel, value: Value) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let mut logs = snapshot.logs.borrow_mut();
    if snapshot.shares.used(Limit::Logs, logs.len()) >= MAX_LOGS_PER_TICK {
        return Ok(());
    }
    let slot = snapshot.active_slot();
    let message = format_lua_log(value)?;
    let location = script_location(lua);
    snapshot.shares.note(Limit::Logs, 1);
    logs.push(ScriptLog {
        binding_id: slot.component_id.clone(),
        object_id: slot.owner_id.clone(),
        level,
        message,
        location,
    });
    snapshot.logs_dirty.set(true);
    Ok(())
}

#[derive(Debug)]
pub(super) struct ObjectLookup {
    pub(super) session: Rc<ObjectSession>,
    pub(super) scene: Arc<ComponentScene>,
    ui_components: HashSet<String>,
    pub(super) ids: Arc<HashMap<String, usize>>,
    names: HashMap<String, usize>,
    tags: HashMap<String, Vec<usize>>,
    parents: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    wind_zones: std::cell::OnceCell<rot_scene::wind_zone::WindZones>,
    /// Measured Paths for `Path` handles, by component ID.
    path_caches: RefCell<HashMap<String, Arc<rot_scene::path::PathCache>>>,
    raw_protections: Protections,
    protected: HashMap<usize, String>,
    lights: Vec<LightSlot>,
    light_indices: HashMap<String, usize>,
    first_light_indices: HashMap<usize, usize>,
    meshes: Vec<MeshSlot>,
    mesh_indices: HashMap<String, usize>,
    first_mesh_indices: HashMap<usize, usize>,
    cameras: Vec<CameraSlot>,
    active_camera: Option<String>,
    camera_indices: HashMap<String, usize>,
    first_camera_indices: HashMap<usize, usize>,
    rigid_bodies: Vec<RigidBodySlot>,
    rigid_body_indices: HashMap<String, usize>,
    first_rigid_body_indices: HashMap<usize, usize>,
    character_controllers: Vec<CharacterControllerSlotMeta>,
    cc_indices: HashMap<String, usize>,
    first_cc_indices: HashMap<usize, usize>,
    animators: Vec<AnimatorSlotMeta>,
    animator_indices: HashMap<String, usize>,
    first_animator_indices: HashMap<usize, usize>,
    pub(super) nav_agents: Arc<[NavAgentSlot]>,
    nav_indices: HashMap<String, usize>,
    first_nav_indices: HashMap<usize, usize>,
    /// Timelines and Animation Players, which share the Timeline handle.
    timelines: Vec<TimelineSlotMeta>,
    timeline_indices: HashMap<String, usize>,
    first_timeline_indices: HashMap<usize, usize>,
    first_player_indices: HashMap<usize, usize>,
    joints: Vec<JointSlotMeta>,
    joint_indices: HashMap<String, usize>,
    first_joint_indices: HashMap<usize, usize>,
    pub(super) slots: Arc<Vec<SlotMeta>>,
    slot_indices: std::cell::OnceCell<HashMap<String, usize>>,
    runtime_rows: std::cell::OnceCell<[usize; 2]>,
}

#[derive(Debug)]
struct JointSlotMeta {
    id: String,
    owner: usize,
    enabled: bool,
    kind: rot_scene::component_scene::JointKind,
    motor: Option<rot_scene::component_scene::JointMotor>,
}

#[derive(Debug)]
struct TimelineSlotMeta {
    id: String,
    owner: usize,
    /// An Animation Player rather than a Timeline.
    player: bool,
    enabled: bool,
    duration: f32,
    looping: bool,
    speed: f32,
    play_on_start: bool,
}

#[derive(Debug)]
struct LightSlot {
    id: String,
    owner: usize,
    authored_enabled: bool,
    authored_intensity: f32,
    authored_color: [f32; 3],
    /// Any light's range but a directional one's.
    authored_range: Option<f32>,
    /// A spot light's outer half-angle.
    authored_spot_angle: Option<f32>,
    authored_affects_layers: u32,
    authored_light_shafts: bool,
    /// An area light's shape.
    authored_shape: Option<rot_scene::AreaShape>,
}

#[derive(Debug)]
struct MeshSlot {
    id: String,
    owner: usize,
    authored_enabled: bool,
    authored_tint: [f32; 4],
    authored_cast_shadows: rot_scene::CastShadows,
    authored_material: Option<String>,
}

#[derive(Debug)]
struct CameraSlot {
    id: String,
    owner: usize,
    authored_enabled: bool,
    authored_fov: Option<f32>,
    authored_priority: i32,
    primary: bool,
    /// A Transform view's clip planes (`far` infinite when the view has a
    /// clip without one) and an orthographic view's size.
    authored_lens: Option<AuthoredLens>,
    /// The Third Person Follow view, which `look_yaw` and `look_pitch` turn.
    follow: Option<Box<rot_scene::component_scene::ThirdPersonFollowView>>,
}

#[derive(Clone, Copy, Debug)]
struct AuthoredLens {
    near: f32,
    far: f32,
    size: Option<f32>,
}

impl AuthoredLens {
    fn of(view: &rot_scene::component_scene::CameraView) -> Option<Self> {
        let rot_scene::component_scene::CameraView::Transform(lens) = view else {
            return None;
        };
        let (near, far) = rot_scene::DEFAULT_CLIP;
        Some(match lens {
            TransformLens::Perspective(lens) => match lens.clip {
                None => Self {
                    near,
                    far,
                    size: None,
                },
                Some(clip) => Self {
                    near: clip.near,
                    far: clip.far.unwrap_or(f32::INFINITY),
                    size: None,
                },
            },
            TransformLens::Orthographic(lens) => Self {
                near: lens.clip.near,
                far: lens.clip.far,
                size: Some(lens.vertical_size),
            },
        })
    }
}

#[derive(Debug)]
struct RigidBodySlot {
    id: String,
    owner: usize,
    authored_enabled: bool,
    body_type: RigidBodyType,
    mass: f32,
    linear_damping: f32,
    angular_damping: f32,
    gravity_scale: f32,
}

#[derive(Debug)]
struct CharacterControllerSlotMeta {
    id: String,
    owner: usize,
    authored_enabled: bool,
    radius: f32,
    height: f32,
    slope_limit_degrees: f32,
    step_height: f32,
}

#[derive(Debug)]
struct AnimatorSlotMeta {
    id: String,
    owner: usize,
    authored_enabled: bool,
}

impl ObjectLookup {
    fn object_handle(&self, lua: &Lua, index: usize) -> mlua::Result<AnyUserData> {
        lua.create_userdata(ObjectHandle {
            session: Rc::downgrade(&self.session),
            id: self.scene.objects[index].id.clone(),
        })
    }

    pub(super) fn contains_ui(&self, id: &str) -> bool {
        self.ui_components.contains(id)
    }

    pub(super) fn new(
        session: Rc<ObjectSession>,
        scene: Arc<ComponentScene>,
        hierarchy: &rot_scene::component_scene::ObjectHierarchy,
        ids: Arc<HashMap<String, usize>>,
        protections: Protections,
        slots: Arc<Vec<SlotMeta>>,
    ) -> Self {
        let objects = &scene.objects;
        let mut ui_components = HashSet::new();
        let mut names = HashMap::with_capacity(objects.len());
        let mut tags = HashMap::<String, Vec<usize>>::new();
        let mut children = vec![Vec::new(); objects.len()];
        let mut lights = Vec::new();
        let mut light_indices = HashMap::new();
        let mut first_light_indices = HashMap::new();
        let mut meshes = Vec::new();
        let mut mesh_indices = HashMap::new();
        let mut first_mesh_indices = HashMap::new();
        let mut cameras = Vec::new();
        let mut camera_indices = HashMap::new();
        let mut first_camera_indices = HashMap::new();
        let mut rigid_bodies = Vec::new();
        let mut rigid_body_indices = HashMap::new();
        let mut first_rigid_body_indices = HashMap::new();
        let mut character_controllers = Vec::new();
        let mut cc_indices = HashMap::new();
        let mut first_cc_indices = HashMap::new();
        let mut animators = Vec::new();
        let mut animator_indices = HashMap::new();
        let mut first_animator_indices = HashMap::new();
        let mut nav_agents = Vec::new();
        let mut nav_indices = HashMap::new();
        let mut first_nav_indices = HashMap::new();
        let mut timelines = Vec::new();
        let mut timeline_indices = HashMap::new();
        let mut first_timeline_indices = HashMap::new();
        let mut first_player_indices = HashMap::new();
        let mut joints = Vec::new();
        let mut joint_indices = HashMap::new();
        let mut first_joint_indices = HashMap::new();
        for (index, object) in objects.iter().enumerate() {
            names.entry(object.name.clone()).or_insert(index);
            for tag in &object.tags {
                tags.entry(tag.clone()).or_default().push(index);
            }
            if let Some(parent) = hierarchy.parents[index] {
                children[parent].push(index);
            }
            for component in &object.components {
                match &component.kind {
                    Component::UiText(_)
                    | Component::UiImage(_)
                    | Component::UiButton(_)
                    | Component::UiSlider(_)
                    | Component::UiToggle(_)
                    | Component::UiInputField(_)
                    | Component::UiLayout(_)
                    | Component::UiDropdown(_)
                    | Component::UiRect(_) => {
                        ui_components.insert(component.id.clone());
                    }
                    Component::Light {
                        color,
                        intensity,
                        kind,
                        affects_layers,
                        // A script cannot change the picture.
                        cookie: _,
                        light_shafts,
                    } => {
                        first_light_indices.entry(index).or_insert(lights.len());
                        light_indices.insert(component.id.clone(), lights.len());
                        lights.push(LightSlot {
                            id: component.id.clone(),
                            owner: index,
                            authored_enabled: component.enabled,
                            authored_intensity: *intensity,
                            authored_color: *color,
                            authored_affects_layers: *affects_layers,
                            authored_light_shafts: *light_shafts,
                            authored_range: match kind {
                                rot_scene::LightKind::Directional { .. } => None,
                                rot_scene::LightKind::Point { range, .. }
                                | rot_scene::LightKind::Spot { range, .. }
                                | rot_scene::LightKind::Area { range, .. } => Some(*range),
                            },
                            authored_spot_angle: match kind {
                                rot_scene::LightKind::Spot { outer_degrees, .. } => {
                                    Some(*outer_degrees)
                                }
                                rot_scene::LightKind::Directional { .. }
                                | rot_scene::LightKind::Point { .. }
                                | rot_scene::LightKind::Area { .. } => None,
                            },
                            authored_shape: match kind {
                                rot_scene::LightKind::Area { shape, .. } => Some(*shape),
                                rot_scene::LightKind::Directional { .. }
                                | rot_scene::LightKind::Point { .. }
                                | rot_scene::LightKind::Spot { .. } => None,
                            },
                        });
                    }
                    Component::MeshRenderer {
                        tint,
                        cast_shadows,
                        material,
                        ..
                    } => {
                        first_mesh_indices.entry(index).or_insert(meshes.len());
                        mesh_indices.insert(component.id.clone(), meshes.len());
                        meshes.push(MeshSlot {
                            id: component.id.clone(),
                            owner: index,
                            authored_enabled: component.enabled,
                            authored_tint: *tint,
                            authored_cast_shadows: *cast_shadows,
                            authored_material: material.clone(),
                        });
                    }
                    Component::Camera {
                        view,
                        priority,
                        output,
                        ..
                    } => {
                        let fov = match view {
                            rot_scene::component_scene::CameraView::Transform(
                                TransformLens::Perspective(lens),
                            ) => Some(lens.vertical_fov_degrees),
                            rot_scene::component_scene::CameraView::ThirdPersonFollow(view) => {
                                Some(view.vertical_fov_degrees)
                            }
                            _ => None,
                        };
                        first_camera_indices.entry(index).or_insert(cameras.len());
                        camera_indices.insert(component.id.clone(), cameras.len());
                        cameras.push(CameraSlot {
                            id: component.id.clone(),
                            owner: index,
                            authored_enabled: component.enabled,
                            authored_fov: fov,
                            authored_priority: *priority,
                            authored_lens: AuthoredLens::of(view),
                            primary: rot_scene::camera_output::CameraOutput::is_primary(
                                output.as_ref(),
                            ),
                            follow: match view {
                                rot_scene::component_scene::CameraView::ThirdPersonFollow(view) => {
                                    Some(Box::new(view.clone()))
                                }
                                _ => None,
                            },
                        });
                    }
                    Component::RigidBody {
                        body_type,
                        mass,
                        linear_damping,
                        angular_damping,
                        gravity_scale,
                        ..
                    } => {
                        first_rigid_body_indices
                            .entry(index)
                            .or_insert(rigid_bodies.len());
                        rigid_body_indices.insert(component.id.clone(), rigid_bodies.len());
                        rigid_bodies.push(RigidBodySlot {
                            id: component.id.clone(),
                            owner: index,
                            authored_enabled: component.enabled,
                            body_type: *body_type,
                            mass: *mass,
                            linear_damping: *linear_damping,
                            angular_damping: *angular_damping,
                            gravity_scale: *gravity_scale,
                        });
                    }
                    Component::CharacterController {
                        radius,
                        height,
                        slope_limit_degrees,
                        step_height,
                        ..
                    } => {
                        first_cc_indices
                            .entry(index)
                            .or_insert(character_controllers.len());
                        cc_indices.insert(component.id.clone(), character_controllers.len());
                        character_controllers.push(CharacterControllerSlotMeta {
                            id: component.id.clone(),
                            owner: index,
                            authored_enabled: component.enabled,
                            radius: *radius,
                            height: *height,
                            slope_limit_degrees: *slope_limit_degrees,
                            step_height: *step_height,
                        });
                    }
                    Component::Joint { kind, motor, .. } => {
                        first_joint_indices.entry(index).or_insert(joints.len());
                        joint_indices.insert(component.id.clone(), joints.len());
                        joints.push(JointSlotMeta {
                            id: component.id.clone(),
                            owner: index,
                            enabled: component.enabled,
                            kind: *kind,
                            motor: *motor,
                        });
                    }
                    Component::Timeline(timeline) => {
                        first_timeline_indices
                            .entry(index)
                            .or_insert(timelines.len());
                        timeline_indices.insert(component.id.clone(), timelines.len());
                        timelines.push(TimelineSlotMeta {
                            id: component.id.clone(),
                            owner: index,
                            player: false,
                            enabled: component.enabled,
                            // A Timeline file's length is the file's, as
                            // `resolve_timeline` plays it.
                            duration: rot_scene::timeline_sequence::played_duration(
                                timeline,
                                &scene.timeline_sequences,
                            ),
                            looping: timeline.looping,
                            speed: timeline.speed,
                            play_on_start: timeline.play_on_start,
                        });
                    }
                    Component::AnimationPlayer(player) => {
                        // A player with no clip in the scene plays nothing;
                        // its handle still answers, with a zero duration.
                        let duration = scene
                            .animation_clips
                            .get(&player.clip)
                            .map_or(0.0, |clip| clip.duration);
                        first_player_indices.entry(index).or_insert(timelines.len());
                        timeline_indices.insert(component.id.clone(), timelines.len());
                        timelines.push(TimelineSlotMeta {
                            id: component.id.clone(),
                            owner: index,
                            player: true,
                            enabled: component.enabled,
                            duration,
                            looping: player.looping,
                            speed: player.speed,
                            play_on_start: player.play_on_start,
                        });
                    }
                    Component::NavAgent(agent) => {
                        first_nav_indices.entry(index).or_insert(nav_agents.len());
                        nav_indices.insert(component.id.clone(), nav_agents.len());
                        nav_agents.push(NavAgentSlot {
                            id: component.id.clone(),
                            owner: index,
                            enabled: component.enabled,
                            agent: agent.clone(),
                        });
                    }
                    Component::Animator { .. } => {
                        first_animator_indices
                            .entry(index)
                            .or_insert(animators.len());
                        animator_indices.insert(component.id.clone(), animators.len());
                        animators.push(AnimatorSlotMeta {
                            id: component.id.clone(),
                            owner: index,
                            authored_enabled: component.enabled,
                        });
                    }
                    _ => {}
                }
            }
        }
        let protected = protections
            .iter()
            .map(|(&index, reason)| {
                let id = &objects[index].id;
                (index, format!("cannot set Transform of {id:?}: {reason}"))
            })
            .collect();
        let active_camera = (!cameras.is_empty())
            .then(|| scene.camera_selection(hierarchy))
            .flatten()
            .map(|camera| camera.component.id.clone());
        Self {
            session,
            scene,
            ui_components,
            ids,
            names,
            tags,
            parents: hierarchy.parents.clone(),
            children,
            wind_zones: Default::default(),
            path_caches: RefCell::default(),
            raw_protections: protections,
            protected,
            lights,
            light_indices,
            first_light_indices,
            meshes,
            mesh_indices,
            first_mesh_indices,
            cameras,
            active_camera,
            camera_indices,
            first_camera_indices,
            rigid_bodies,
            rigid_body_indices,
            first_rigid_body_indices,
            character_controllers,
            cc_indices,
            first_cc_indices,
            animators,
            animator_indices,
            first_animator_indices,
            nav_agents: nav_agents.into(),
            nav_indices,
            first_nav_indices,
            timelines,
            timeline_indices,
            first_timeline_indices,
            first_player_indices,
            joints,
            joint_indices,
            first_joint_indices,
            slots,
            slot_indices: std::cell::OnceCell::new(),
            runtime_rows: std::cell::OnceCell::new(),
        }
    }

    /// The script slot of a Script component, built on first use.
    pub(super) fn slot_index(&self, component_id: &str) -> Option<usize> {
        self.slot_indices
            .get_or_init(|| {
                self.slots
                    .iter()
                    .enumerate()
                    .map(|(index, slot)| (slot.component_id.clone(), index))
                    .collect()
            })
            .get(component_id)
            .copied()
    }

    /// Spawned objects and components and added components in the scene.
    fn runtime_rows(&self) -> [usize; 2] {
        *self
            .runtime_rows
            .get_or_init(|| self.session.runtime_rows(&self.scene))
    }

    pub(super) fn raw_protections(&self) -> Protections {
        self.raw_protections.clone()
    }

    pub(super) fn contains_light(&self, id: &str) -> bool {
        self.light_indices.contains_key(id)
    }

    pub(super) fn authored_light(&self, id: &str) -> (&str, f32, [f32; 3], bool) {
        let slot = &self.lights[self.light_indices[id]];
        (
            &slot.id,
            slot.authored_intensity,
            slot.authored_color,
            slot.authored_enabled,
        )
    }

    pub(super) fn contains_camera(&self, id: &str) -> bool {
        self.camera_indices.contains_key(id)
    }

    pub(super) fn contains_mesh(&self, id: &str) -> bool {
        self.mesh_indices.contains_key(id)
    }

    pub(super) fn authored_mesh(&self, id: &str) -> ([f32; 4], bool) {
        let slot = &self.meshes[self.mesh_indices[id]];
        (slot.authored_tint, slot.authored_enabled)
    }

    pub(super) fn authored_cast_shadows(&self, id: &str) -> rot_scene::CastShadows {
        self.meshes[self.mesh_indices[id]].authored_cast_shadows
    }

    pub(super) fn authored_material(&self, id: &str) -> Option<&str> {
        self.meshes[self.mesh_indices[id]]
            .authored_material
            .as_deref()
    }
}

/// Objects whose Transform scripts may not set, with the reason they are told.
pub(super) type Protections = HashMap<usize, std::borrow::Cow<'static, str>>;

/// Retained host functions and object handles read the active snapshot. The
/// guard shares its flat transform array without retaining it in the VM.
pub(super) struct CurrentCallback(Lua);

/// Stage off the Toggles of `group`, other than component `id`, that show
/// on. Returns their owner objects in scene order.
pub(super) fn stage_group_off(
    snapshot: &CallbackSnapshot,
    writes: &mut CallbackWrites,
    id: &str,
    group: &str,
) -> Vec<String> {
    let mut switched_off = Vec::new();
    for object in &snapshot.lookup.scene.objects {
        for component in &object.components {
            let Component::UiToggle(other) = &component.kind else {
                continue;
            };
            if component.id == id || other.group != group {
                continue;
            }
            // What it shows: staged, else the Play value, else authored.
            let shown = writes
                .ui
                .get(&component.id)
                .and_then(|entry| entry.value)
                .or_else(|| {
                    snapshot
                        .visual_overrides
                        .ui
                        .get(&component.id)
                        .and_then(|entry| entry.value)
                })
                .map_or(other.is_on, |value| value >= 0.5);
            if shown {
                writes.ui.entry(component.id.clone()).or_default().value = Some(0.0);
                switched_off.push(object.id.clone());
            }
        }
    }
    switched_off
}

#[derive(Default)]
pub(super) struct CallbackWrites {
    pub(super) transforms: BTreeMap<usize, Transform>,
    pub(super) transform_log: Vec<(usize, usize, Transform)>,
    pub(super) object_enabled: BTreeMap<usize, bool>,
    pub(super) object_layers: BTreeMap<usize, rot_scene::physics_settings::LayerAssignment>,
    pub(super) lights: BTreeMap<String, LightRuntimeOverride>,
    pub(super) flares: BTreeMap<String, rot_scene::lens_flare::FlareRuntimeOverride>,
    pub(super) lights_2d: BTreeMap<String, rot_scene::light_2d::Light2dRuntimeOverride>,
    pub(super) meshes: BTreeMap<String, MeshRuntimeOverride>,
    /// Blend shape weights scripts set.
    pub(super) shapes: crate::animator::shapes::ShapeSet,
    pub(super) ui: BTreeMap<String, rot_scene::game_ui::UiOverride>,
    pub(super) ui_controls: menu::UiWrites,
    pub(super) cameras: CameraWrites,
    pub(super) rigid_bodies: BTreeMap<String, RigidBodyWrite>,
    pub(super) character_moves: Vec<CharacterMoveWrite>,
    pub(super) cc_staged_transforms: HashMap<usize, Transform>,
    pub(super) nav_commands: Vec<(String, NavCommand)>,
    pub(super) nav_area_commands: Vec<(String, crate::navigation::AreaCommand)>,
    pub(super) timeline_commands: Vec<(String, TimelineCommand)>,
    pub(super) joint_motors: Vec<(String, f32)>,
    /// Joints `host.save.restore` puts back broken (true) or whole, by
    /// component ID.
    pub(super) joint_restores: Vec<(String, bool)>,
    /// Breakables scripts broke, by component ID.
    pub(super) breaks: Vec<String>,
    /// Force Volume changes scripts made, by component ID, in call order.
    pub(super) force_volumes: Vec<(String, crate::physics::force_volume::VolumeCommand)>,
    pub(super) animator_writes: Vec<AnimatorWrite>,
    pub(super) audio: Vec<rot_scene::component_audio::AudioCommand>,
    pub(super) particles: Vec<crate::particles::Command>,
    pub(super) sprites: Vec<crate::sprite_animation::Command>,
    pub(super) two_bone_ik_weights: crate::two_bone_ik::Weights,
    /// Targets scripts set and turns restores put back on Look At
    /// components, by component ID.
    pub(super) look_at: crate::look_at::Writes,
    /// Blackboard keys scripts set or cleared, in call order.
    pub(super) blackboard: Vec<crate::behavior_tree::BoardWrite>,
    /// Noises scripts made, in call order.
    pub(super) noises: Vec<crate::hearing::Noise>,
    /// Throttle, brake and steer scripts gave Vehicles, by component ID.
    pub(super) vehicle_inputs: BTreeMap<String, crate::physics::vehicle::VehicleInputWrite>,
    /// Rigid Body types scripts switched, by component ID; applied with one
    /// rebuild at the commit.
    pub(super) body_types: BTreeMap<String, RigidBodyType>,
    /// Animators scripts switched on or off, by component ID.
    pub(super) animators_enabled: BTreeMap<String, bool>,
    /// Animators `play_from_pose` starts from the pose last drawn, by
    /// component ID.
    pub(super) animators_from_pose: BTreeMap<String, crate::animator_from_pose::Request>,
    /// Bones `set_loose` and restores give to physics or back, in call order.
    pub(super) loose: Vec<crate::loose_bones::Ask>,
    /// Rigid Bodies and Character Controllers scripts dropped through
    /// one-way platforms, by component ID, with the seconds.
    pub(super) drops: BTreeMap<String, f64>,
    /// Tilemap cells scripts set this tick, by component ID, in order:
    /// `(layer, x, y, tile)`. At most `lua_tilemap::MAX_SCRIPT_TILES` in all.
    pub(super) tiles: BTreeMap<String, Vec<(usize, u32, u32, u16)>>,
    /// Target Group member changes scripts made, by component ID, in call
    /// order; they count from the next tick.
    pub(super) target_groups: Vec<(String, crate::target_group::GroupCommand)>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct CursorWrites {
    locked: Option<bool>,
    visible: Option<bool>,
}

impl CursorWrites {
    pub(super) fn apply(self, settings: &mut CursorSettings) {
        if let Some(locked) = self.locked {
            settings.locked = locked;
        }
        if let Some(visible) = self.visible {
            settings.visible = visible;
        }
    }
}

pub(super) struct CallbackSnapshot {
    pub(super) input: Rc<ValidatedActionFrame>,
    cursor: Cell<CursorWrites>,
    binding_command: RefCell<Option<BindingCommand>>,
    /// Control sets scripts can turn off and on; None outside a tick.
    control_sets: RefCell<Option<crate::control_sets::ControlSetStage>>,
    /// The last rumble request this tick; output only.
    rumble: Cell<Option<rot_scene::input::RumbleCommand>>,
    pub(super) lookup: Rc<ObjectLookup>,
    pub(super) capture: Option<super::script_profile::Capture>,
    transforms: Arc<Vec<Transform>>,
    world_matrices: Arc<Vec<DMat4>>,
    world_rotations: Arc<Vec<DQuat>>,
    visual_overrides: Arc<RuntimeVisualOverrides>,
    layer_overrides: Option<Arc<LayerOverrides>>,
    animations: Arc<Vec<ResolvedComponentAnimation>>,
    animator_states: Arc<Vec<RuntimeAnimatorState>>,
    physics: Option<Rc<RefCell<PhysicsState>>>,
    nav: Arc<NavStates>,
    pub(super) nav_queries: Rc<NavQueries>,
    timelines: Arc<TimelineStates>,
    fixed_dt: f64,
    fixed_frame: u64,
    pub(super) scene: crate::scene_flow::SceneCallback,
    physics_queries: Cell<usize>,
    /// Whose share of each limit the running code uses.
    pub(super) shares: Shares,
    /// The network event it handles.
    work_on: RefCell<Option<Rc<str>>>,
    queries: Rc<QueryInvocation>,
    audio: Option<CueContext>,
    audio_sources: Arc<crate::source_audio::SourceStates>,
    /// The beat clock where this tick has brought it.
    beat_clock: Option<rot_scene::audio_beat::BeatClock>,
    playing_particles: Option<Arc<BTreeSet<String>>>,
    ribbon_states: Option<Arc<crate::particles::RibbonStates>>,
    sprite_states: Option<Arc<crate::sprite_animation::SpriteStates>>,
    two_bone_ik_weights: Arc<crate::two_bone_ik::Weights>,
    look_at: Arc<crate::look_at::Shared>,
    loose: Arc<crate::loose_bones::LooseBones>,
    blackboards: Arc<crate::behavior_tree::Boards>,
    pub(super) noise_room: crate::hearing::NoiseRoom,
    /// Target Groups' members as the tick began, by component ID.
    target_groups: Arc<crate::target_group::GroupMembers>,
    /// The blackboard of the tree whose Script Task or Script Check is
    /// running, by component ID; that tree reads and sets it directly.
    pub(super) tree_board: RefCell<Option<(String, Vec<Option<crate::behavior_tree::Value>>)>>,
    pub(super) events: Option<Rc<RefCell<EventBus>>>,
    coroutines: Option<Rc<RefCell<CoroutineScheduler>>>,
    host_per_slot: Option<Rc<Vec<Option<Table>>>>,
    pub(super) calls: Option<Rc<ScriptCalls>>,
    /// The batch cursor of the outermost `Script:call` from a batched update.
    call_cursor: Cell<Option<usize>>,
    batch_state: Option<Table>,
    batch_slots: Option<Arc<Vec<usize>>>,
    chase_cameras: Option<Arc<[rot_scene::ChaseCameraSample]>>,
    batch_override_depth: Cell<u32>,
    pub(super) active_slot: Cell<usize>,
    writes_dirty: Cell<bool>,
    transforms_dirty: Cell<bool>,
    pub(super) topology_dirty: Cell<bool>,
    logs_dirty: Cell<bool>,
    writes: RefCell<CallbackWrites>,
    /// Objects the session's host does not send this game.
    net_hidden: RefCell<Option<crate::net_sync::NetHidden>>,
    pub(super) topology: RefCell<TopologyEdits>,
    logs: RefCell<Vec<ScriptLog>>,
}

impl CallbackSnapshot {
    fn write_input_text(&self, id: &str, text: &str, scripted: bool) {
        let previous = self
            .visual_overrides
            .ui
            .get(id)
            .and_then(|entry| entry.input_text_change);
        let revision = previous.map_or(1, |change| change.revision.saturating_add(1));
        let mut writes = self.writes.borrow_mut();
        let entry = writes.ui.entry(id.to_owned()).or_default();
        entry.text = Some(Arc::from(text));
        entry.input_text_change =
            Some(rot_scene::game_ui::UiInputTextChange { revision, scripted });
        self.writes_dirty.set(true);
    }

    fn collision_layers(&self) -> CollisionLayers<'_> {
        CollisionLayers {
            settings: self.scene.physics_settings(),
            overrides: self.layer_overrides.as_deref(),
        }
    }

    fn committed_layer(&self, index: usize) -> u8 {
        self.collision_layers()
            .effective_layer(&self.lookup.scene.objects[index])
    }

    pub(super) fn active_slot_index(&self) -> usize {
        if self.batch_override_depth.get() == 0 {
            if let (Some(state), Some(slots)) = (&self.batch_state, &self.batch_slots) {
                if let Ok(cursor) = state.raw_get::<usize>(1i64) {
                    if let Some(&slot) = cursor.checked_sub(1).and_then(|i| slots.get(i)) {
                        return slot;
                    }
                }
            }
        }
        self.active_slot.get()
    }

    pub(super) fn current_cursor(&self) -> usize {
        if self.batch_override_depth.get() == 0 {
            if let Some(state) = &self.batch_state {
                if let Ok(cursor) = state.raw_get::<usize>(1i64) {
                    return cursor;
                }
            }
        }
        self.active_slot.get() + 1
    }

    fn active_slot(&self) -> &SlotMeta {
        &self.lookup.slots[self.active_slot_index()]
    }

    /// A message of the engine's own, such as a typed command's reply,
    /// shown with this tick's script logs.
    pub(super) fn push_host_log(&self, log: ScriptLog) {
        let mut logs = self.logs.borrow_mut();
        if self.shares.used(Limit::Logs, logs.len()) < MAX_LOGS_PER_TICK {
            self.shares.note(Limit::Logs, 1);
            logs.push(log);
            self.logs_dirty.set(true);
        }
    }

    /// Show a waiting `host.profile` warning as the script at `slot`'s, or
    /// the running script's. Only a profiled callback has one.
    pub(super) fn log_profile_warning(&self, slot: Option<usize>) {
        let Some(message) = self.capture.as_ref().and_then(|c| c.take_warning()) else {
            return;
        };
        let meta = &self.lookup.slots[slot.unwrap_or_else(|| self.active_slot_index())];
        let mut logs = self.logs.borrow_mut();
        if self.shares.used(Limit::Logs, logs.len()) < MAX_LOGS_PER_TICK {
            self.shares.note(Limit::Logs, 1);
            logs.push(ScriptLog {
                binding_id: meta.component_id.clone(),
                object_id: meta.owner_id.clone(),
                level: ScriptLogLevel::Warning,
                message,
                location: None,
            });
            self.logs_dirty.set(true);
        }
    }

    /// Stage a noise for the trees; false when the tick has no room for it.
    pub(super) fn stage_noise(&self, noise: crate::hearing::Noise) -> bool {
        let mut writes = self.writes.borrow_mut();
        let made = self.shares.used(Limit::Noises, writes.noises.len());
        if !self.noise_room.fits(made) {
            return false;
        }
        self.shares.note(Limit::Noises, 1);
        writes.noises.push(noise);
        self.writes_dirty.set(true);
        true
    }

    /// Scripts run for `work` until the guard goes, on the network event
    /// `event`.
    pub(super) fn work_for(&self, work: Work, event: Option<&str>) -> WorkGuard<'_> {
        self.nav_queries.work_for(work);
        let event = event.map(Rc::from);
        WorkGuard(self, self.shares.begin(work), self.work_on.replace(event))
    }

    /// Whose share something counts to that the running code keeps after
    /// this tick. A script on an object another game spawned counts to
    /// messages: that game chose how many there are.
    fn lasting_kind(&self) -> usize {
        let work = self.shares.work();
        if work.is_own() && self.lookup.session.is_for_others(self.active_owner_id()) {
            return Work::Message(0).kind();
        }
        work.kind()
    }

    /// Whether the running code spawns for another game, and how many
    /// objects and components it still may.
    pub(super) fn spawn_room(&self, topology: &TopologyEdits) -> (bool, usize) {
        let for_others = self.lasting_kind() != Work::Own.kind();
        let mut room = topology.remaining_queue_rows(for_others);
        if for_others {
            // Refused here, where the script that asks can be told.
            room = room.saturating_sub(self.lookup.runtime_rows()[1]);
        }
        (for_others, room)
    }

    pub(super) fn active_binding_id(&self) -> &str {
        &self.active_slot().component_id
    }

    pub(super) fn active_owner_id(&self) -> &str {
        &self.active_slot().owner_id
    }

    pub(super) fn owns(&self, session: &Weak<ObjectSession>) -> bool {
        session
            .upgrade()
            .is_some_and(|owner| Rc::ptr_eq(&owner, &self.lookup.session))
    }

    fn light_state(&self, light: &LightSlot) -> (f32, [f32; 3], bool) {
        let ov = self.visual_overrides.lights.get(&light.id);
        let intensity = ov
            .and_then(|o| o.intensity)
            .unwrap_or(light.authored_intensity);
        let color = ov.and_then(|o| o.color).unwrap_or(light.authored_color);
        let enabled = ov.and_then(|o| o.enabled).unwrap_or(light.authored_enabled);
        (intensity, color, enabled)
    }

    /// A Transform camera's clip plane or orthographic size after the last
    /// tick: `None` on a view without it.
    fn camera_lens(&self, index: usize, part: LensPart) -> Option<f32> {
        let camera = &self.lookup.cameras[index];
        let authored = camera.authored_lens?;
        let staged = self.visual_overrides.camera_lenses.get(&camera.id);
        let (authored, staged) = match part {
            LensPart::Near => (Some(authored.near), staged.and_then(|lens| lens.near)),
            LensPart::Far => (Some(authored.far), staged.and_then(|lens| lens.far)),
            LensPart::Size => (authored.size, staged.and_then(|lens| lens.size)),
        };
        authored.map(|authored| staged.unwrap_or(authored))
    }

    fn mesh_state(&self, mesh: &MeshSlot) -> ([f32; 4], bool) {
        let ov = self.visual_overrides.meshes.get(&mesh.id);
        let tint = ov.and_then(|o| o.tint).unwrap_or(mesh.authored_tint);
        let enabled = ov.and_then(|o| o.enabled).unwrap_or(mesh.authored_enabled);
        (tint, enabled)
    }

    /// A renderer's Cast Shadows after this Play session's committed writes.
    fn mesh_cast_shadows(&self, mesh: &MeshSlot) -> rot_scene::CastShadows {
        self.visual_overrides
            .meshes
            .get(&mesh.id)
            .and_then(|o| o.cast_shadows)
            .unwrap_or(mesh.authored_cast_shadows)
    }

    fn set_active_camera(&self, index: usize, seconds: f64) -> mlua::Result<()> {
        let camera = &self.lookup.cameras[index];
        if !camera.primary {
            return Err(mlua::Error::runtime(
                "set_active_camera requires a gameplay Camera. Auxiliary cameras have independent outputs.",
            ));
        }
        let mut writes = self.writes.borrow_mut();
        let enabled = writes
            .cameras
            .enabled
            .get(&camera.id)
            .copied()
            .unwrap_or(camera.authored_enabled);
        let mut owner = Some(camera.owner);
        while let Some(index) = owner {
            if !writes
                .object_enabled
                .get(&index)
                .copied()
                .unwrap_or_else(|| self.object_enabled(index))
            {
                return Err(mlua::Error::runtime(
                    "set_active_camera requires an enabled Camera and object hierarchy",
                ));
            }
            owner = self.lookup.parents[index];
        }
        if !enabled {
            return Err(mlua::Error::runtime(
                "set_active_camera requires an enabled Camera",
            ));
        }
        crate::runtime_camera::raise_camera(
            &camera.id,
            self.lookup
                .cameras
                .iter()
                .filter(|other| other.primary)
                .map(|other| (other.id.as_str(), other.authored_priority)),
            &mut writes.cameras.priorities,
        );
        writes.cameras.switch = Some(CameraSwitch {
            target: camera.id.clone(),
            seconds,
        });
        self.writes_dirty.set(true);
        Ok(())
    }

    /// Stages an object's enabled flag. One the session hides stays off, and
    /// takes the flag when it comes back.
    fn stage_object_enabled(&self, index: usize, enabled: bool) {
        if let Some(own) = self
            .net_hidden
            .borrow_mut()
            .as_mut()
            .and_then(|hidden| hidden.after.get_mut(&index))
        {
            *own = enabled;
            return;
        }
        self.writes_dirty.set(true);
        self.writes
            .borrow_mut()
            .object_enabled
            .insert(index, enabled);
    }

    /// The wind at a world point: the scene's and that of the zones there.
    pub(super) fn wind_at(&self, point: [f64; 3]) -> [f32; 3] {
        let lookup = &self.lookup;
        let zones = lookup
            .wind_zones
            .get_or_init(|| rot_scene::wind_zone::WindZones::of(&lookup.scene));
        let shown = |index| {
            crate::wind_air::shown(&lookup.parents, index, |index| self.object_enabled(index))
        };
        let placed = zones.placed(&lookup.scene, shown, &self.world_matrices);
        rot_scene::wind_zone::WindField::over(self.scene.wind_now(), &placed, self.scene.wind_time)
            .at(point.map(|axis| axis as f32))
    }

    fn object_enabled(&self, index: usize) -> bool {
        let own = self
            .net_hidden
            .borrow()
            .as_ref()
            .and_then(|hidden| hidden.before.get(&index).copied());
        if let Some(own) = own {
            return own;
        }
        self.visual_overrides
            .object_enabled
            .get(&index)
            .copied()
            .unwrap_or(self.lookup.scene.objects[index].enabled)
    }
}

pub(super) struct CallbackContext<'a> {
    pub(super) input: Rc<ValidatedActionFrame>,
    pub(super) lookup: &'a Rc<ObjectLookup>,
    pub(super) capture: Option<super::script_profile::Capture>,
    pub(super) transforms: &'a Arc<Vec<Transform>>,
    pub(super) world_matrices: &'a Arc<Vec<DMat4>>,
    pub(super) world_rotations: &'a Arc<Vec<DQuat>>,
    pub(super) visual_overrides: &'a Arc<RuntimeVisualOverrides>,
    pub(super) layer_overrides: Option<Arc<LayerOverrides>>,
    pub(super) animations: &'a Arc<Vec<ResolvedComponentAnimation>>,
    pub(super) animator_states: Arc<Vec<RuntimeAnimatorState>>,
    pub(super) physics: Option<Rc<RefCell<PhysicsState>>>,
    pub(super) nav: Arc<NavStates>,
    /// Path queries from scripts over the ground at the tick's start.
    pub(super) nav_queries: Rc<NavQueries>,
    pub(super) timelines: Arc<TimelineStates>,
    pub(super) fixed_dt: f64,
    pub(super) fixed_frame: u64,
    pub(super) scene: crate::scene_flow::SceneCallback,
    pub(super) queries: &'a Rc<QueryInvocation>,
    pub(super) audio: Option<CueContext>,
    pub(super) audio_sources: Arc<crate::source_audio::SourceStates>,
    pub(super) beat_clock: Option<rot_scene::audio_beat::BeatClock>,
    pub(super) playing_particles: Option<Arc<BTreeSet<String>>>,
    /// Line points scripts set, as committed at the tick's start.
    pub(super) ribbon_states: Option<Arc<crate::particles::RibbonStates>>,
    pub(super) sprite_states: Option<Arc<crate::sprite_animation::SpriteStates>>,
    /// Committed weights scripts gave Two Bone IK components.
    pub(super) two_bone_ik_weights: Arc<crate::two_bone_ik::Weights>,
    /// Committed Look At targets scripts set and turns, by component ID.
    pub(super) look_at: Arc<crate::look_at::Shared>,
    /// Bones physics had as the tick began.
    pub(super) loose: Arc<crate::loose_bones::LooseBones>,
    /// Committed Behavior Tree blackboards, by component ID.
    pub(super) blackboards: Arc<crate::behavior_tree::Boards>,
    /// How many more noises the tick takes.
    pub(super) noise_room: crate::hearing::NoiseRoom,
    /// Target Groups' members as the tick began, by component ID.
    pub(super) target_groups: Arc<crate::target_group::GroupMembers>,
    pub(super) events: Option<Rc<RefCell<EventBus>>>,
    pub(super) coroutines: Option<Rc<RefCell<CoroutineScheduler>>>,
    pub(super) host_per_slot: Option<Rc<Vec<Option<Table>>>>,
    /// Call targets by slot, for `Script:call`.
    pub(super) calls: Option<Rc<ScriptCalls>>,
    pub(super) batch_state: Option<Table>,
    pub(super) batch_slots: Option<Arc<Vec<usize>>>,
    /// Committed follow camera samples, for `Camera.look_yaw` and `look_pitch`.
    pub(super) chase_cameras: Option<Arc<[rot_scene::ChaseCameraSample]>>,
}

impl CurrentCallback {
    pub(super) fn new(lua: &Lua, ctx: CallbackContext<'_>) -> Self {
        let previous = lua.set_app_data(CallbackSnapshot {
            input: ctx.input,
            cursor: Cell::default(),
            binding_command: RefCell::default(),
            control_sets: RefCell::default(),
            rumble: Cell::default(),
            lookup: Rc::clone(ctx.lookup),
            capture: ctx.capture,
            transforms: Arc::clone(ctx.transforms),
            world_matrices: Arc::clone(ctx.world_matrices),
            world_rotations: Arc::clone(ctx.world_rotations),
            visual_overrides: Arc::clone(ctx.visual_overrides),
            layer_overrides: ctx.layer_overrides,
            animations: Arc::clone(ctx.animations),
            animator_states: ctx.animator_states,
            physics: ctx.physics,
            nav: ctx.nav,
            nav_queries: ctx.nav_queries,
            timelines: ctx.timelines,
            fixed_dt: ctx.fixed_dt,
            fixed_frame: ctx.fixed_frame,
            scene: ctx.scene,
            physics_queries: Cell::new(0),
            shares: Shares::default(),
            work_on: RefCell::default(),
            queries: Rc::clone(ctx.queries),
            audio: ctx.audio,
            audio_sources: ctx.audio_sources,
            beat_clock: ctx.beat_clock,
            playing_particles: ctx.playing_particles,
            ribbon_states: ctx.ribbon_states,
            sprite_states: ctx.sprite_states,
            two_bone_ik_weights: ctx.two_bone_ik_weights,
            look_at: ctx.look_at,
            loose: ctx.loose,
            blackboards: ctx.blackboards,
            noise_room: ctx.noise_room,
            target_groups: ctx.target_groups,
            tree_board: RefCell::default(),
            events: ctx.events,
            coroutines: ctx.coroutines,
            host_per_slot: ctx.host_per_slot,
            calls: ctx.calls,
            call_cursor: Cell::new(None),
            batch_state: ctx.batch_state,
            batch_slots: ctx.batch_slots,
            chase_cameras: ctx.chase_cameras,
            batch_override_depth: Cell::new(0),
            active_slot: Cell::new(0),
            writes_dirty: Cell::new(false),
            transforms_dirty: Cell::new(false),
            topology_dirty: Cell::new(false),
            logs_dirty: Cell::new(false),
            writes: RefCell::default(),
            net_hidden: RefCell::default(),
            topology: RefCell::default(),
            logs: RefCell::default(),
        });
        debug_assert!(previous.is_none());
        Self(lua.clone())
    }

    pub(super) fn emit_ui(&self, name: &str, object: Option<&str>) -> mlua::Result<()> {
        let payload = if let Some(id) = object {
            let snapshot = self.snapshot();
            Value::UserData(self.0.create_userdata(ObjectHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: id.to_owned(),
            })?)
        } else {
            Value::Nil
        };
        emit_event_lua(&self.0, (self.0.create_string(name)?, payload))
    }

    /// Stage a player's change to a Slider or Toggle on `owner` before its
    /// callbacks run. `None` when the object has neither. Turning on a
    /// toggle in a group also stages off the others of that group that
    /// show on; their owner objects are returned, in scene order.
    pub(super) fn stage_slider_value(&self, owner: &str, value: f32) -> Option<Vec<String>> {
        let snapshot = self.snapshot();
        let &index = snapshot.lookup.ids.get(owner)?;
        // A slider keeps the value in its range; a toggle keeps on or off.
        let (id, value, group) = snapshot.lookup.scene.objects[index]
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::UiSlider(slider) => {
                    Some((component.id.clone(), slider.clamp(value), None))
                }
                Component::UiToggle(toggle) => {
                    let on = value >= 0.5;
                    let group = (on && !toggle.group.is_empty()).then_some(&toggle.group);
                    Some((component.id.clone(), f32::from(u8::from(on)), group))
                }
                // A dropdown keeps the value an option of the ones it shows.
                Component::UiDropdown(dropdown) => {
                    let count = snapshot
                        .visual_overrides
                        .ui
                        .get(&component.id)
                        .and_then(|entry| entry.options.as_ref())
                        .map_or(dropdown.options.len(), |options| options.len());
                    let last = count.saturating_sub(1) as f32;
                    Some((component.id.clone(), value.round().clamp(0.0, last), None))
                }
                _ => None,
            })?;
        let mut writes = snapshot.writes.borrow_mut();
        let switched_off = group.map_or_else(Vec::new, |group| {
            stage_group_off(&snapshot, &mut writes, &id, group)
        });
        writes.ui.entry(id).or_default().value = Some(value);
        snapshot.writes_dirty.set(true);
        Some(switched_off)
    }

    /// Stage a player's typing into an Input Field on `owner` before its
    /// callbacks run. False when the object has no field that accepts it.
    pub(super) fn stage_input_text(&self, owner: &str, text: &str) -> bool {
        let snapshot = self.snapshot();
        let Some(&index) = snapshot.lookup.ids.get(owner) else {
            return false;
        };
        let Some(id) = snapshot.lookup.scene.objects[index]
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::UiInputField(field) if field.accepts(text) => {
                    Some(component.id.as_str())
                }
                _ => None,
            })
        else {
            return false;
        };
        snapshot.write_input_text(id, text, false);
        true
    }

    /// Stage a player's scroll of the Layout Group on `owner`, from 0 to 1,
    /// before its event runs. False when the object has no Layout Group.
    pub(super) fn stage_scroll(&self, owner: &str, position: f32) -> bool {
        let snapshot = self.snapshot();
        let Some(&index) = snapshot.lookup.ids.get(owner) else {
            return false;
        };
        let Some(id) = snapshot.lookup.scene.objects[index]
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::UiLayout(_) => Some(component.id.clone()),
                _ => None,
            })
        else {
            return false;
        };
        snapshot.writes.borrow_mut().ui.entry(id).or_default().value =
            Some(position.clamp(0.0, 1.0));
        snapshot.writes_dirty.set(true);
        true
    }

    pub(super) fn set_active_slot(&self, slot_index: usize) {
        self.0
            .app_data_ref::<CallbackSnapshot>()
            .expect("live callback snapshot")
            .active_slot
            .set(slot_index);
    }

    pub(super) fn take_binding_command(&self) -> Option<BindingCommand> {
        self.snapshot().binding_command.take()
    }

    pub(super) fn begin_control_sets(&self, stage: crate::control_sets::ControlSetStage) {
        *self.snapshot().control_sets.borrow_mut() = Some(stage);
    }

    pub(super) fn take_control_sets(&self) -> Option<crate::control_sets::ControlSetStage> {
        self.snapshot().control_sets.take()
    }

    pub(super) fn take_rumble(&self) -> Option<rot_scene::input::RumbleCommand> {
        self.snapshot().rumble.take()
    }

    pub(super) fn dispatch_net(
        &self,
        telling: &mut impl crate::lua_net::Telling,
    ) -> mlua::Result<()> {
        crate::lua_net::dispatch(&self.0, telling)
    }

    pub(super) fn dispatch_binding_change(&self, change: &BindingChange) -> mlua::Result<()> {
        let event = self.0.create_table()?;
        event.raw_set("action", change.target.action.as_str())?;
        event.raw_set("slot", change.target.slot)?;
        event.raw_set("source", change.source.id())?;
        let name = self.0.create_string("binding_changed")?;
        emit_event_lua(&self.0, (name, Value::Table(event)))
    }

    pub(super) fn cursor_writes(&self) -> CursorWrites {
        self.snapshot().cursor.get()
    }

    pub(super) fn has_pending_transforms(&self) -> bool {
        self.0
            .app_data_ref::<CallbackSnapshot>()
            .is_some_and(|s| s.transforms_dirty.get())
    }

    pub(super) fn take_explicit_transform_log(&self) -> Vec<(usize, usize, Transform)> {
        if !self
            .0
            .app_data_ref::<CallbackSnapshot>()
            .is_some_and(|s| s.transforms_dirty.get())
        {
            return Vec::new();
        }
        let snapshot = self
            .0
            .app_data_ref::<CallbackSnapshot>()
            .expect("live callback snapshot");
        snapshot.transforms_dirty.set(false);
        let mut writes = snapshot.writes.borrow_mut();
        std::mem::take(&mut writes.transform_log)
    }

    pub(super) fn flush_transform_writes(
        &self,
        committed: &[Transform],
        staged: &mut Option<Vec<Transform>>,
        owner_index: usize,
        implicit: Option<Transform>,
    ) {
        if self
            .0
            .app_data_ref::<CallbackSnapshot>()
            .is_some_and(|s| s.transforms_dirty.get())
        {
            let snapshot = self
                .0
                .app_data_ref::<CallbackSnapshot>()
                .expect("live callback snapshot");
            snapshot.transforms_dirty.set(false);
            let transforms = std::mem::take(&mut snapshot.writes.borrow_mut().transforms);
            for (index, pose) in transforms {
                let current = staged.as_deref().unwrap_or(committed);
                if !same_transform(&current[index], &pose) {
                    staged.get_or_insert_with(|| committed.to_vec())[index] = pose;
                }
            }
        }
        if let Some(pose) = implicit {
            if !same_transform(&committed[owner_index], &pose) {
                staged.get_or_insert_with(|| committed.to_vec())[owner_index] = pose;
            }
        }
    }

    /// Stage every explicit transform write still pending, whichever
    /// callback made it. True when there was one.
    pub(super) fn flush_pending_transforms(
        &self,
        committed: &[Transform],
        staged: &mut Option<Vec<Transform>>,
    ) -> bool {
        let snapshot = self.snapshot();
        snapshot.transforms_dirty.set(false);
        let transforms = std::mem::take(&mut snapshot.writes.borrow_mut().transforms);
        let pending = !transforms.is_empty();
        for (index, pose) in transforms {
            let current = staged.as_deref().unwrap_or(committed);
            if !same_transform(&current[index], &pose) {
                staged.get_or_insert_with(|| committed.to_vec())[index] = pose;
            }
        }
        pending
    }

    pub(super) fn finish_writes(
        &self,
        committed: &[Transform],
        staged: &mut Option<Vec<Transform>>,
    ) -> Option<CallbackWrites> {
        let snapshot = self
            .0
            .app_data_ref::<CallbackSnapshot>()
            .expect("live callback snapshot");
        if !snapshot.writes_dirty.get() {
            return None;
        }
        let mut writes = snapshot.writes.take();
        #[cfg(test)]
        crate::visual_script_runtime_fields_tests::record(&writes);
        for (index, pose) in std::mem::take(&mut writes.transforms) {
            let current = staged.as_deref().unwrap_or(committed);
            if !same_transform(&current[index], &pose) {
                staged.get_or_insert_with(|| committed.to_vec())[index] = pose;
            }
        }
        let has_other = !writes.object_enabled.is_empty()
            || !writes.object_layers.is_empty()
            || !writes.lights.is_empty()
            || !writes.flares.is_empty()
            || !writes.lights_2d.is_empty()
            || !writes.meshes.is_empty()
            || !writes.shapes.is_empty()
            || !writes.ui.is_empty()
            || !writes.ui_controls.is_empty()
            || !writes.cameras.is_empty()
            || !writes.cameras.looks.is_empty()
            || !writes.cameras.shakes.is_empty()
            || !writes.rigid_bodies.is_empty()
            || !writes.character_moves.is_empty()
            || !writes.nav_commands.is_empty()
            || !writes.nav_area_commands.is_empty()
            || !writes.timeline_commands.is_empty()
            || !writes.joint_motors.is_empty()
            || !writes.joint_restores.is_empty()
            || !writes.breaks.is_empty()
            || !writes.force_volumes.is_empty()
            || !writes.animator_writes.is_empty()
            || !writes.audio.is_empty()
            || !writes.particles.is_empty()
            || !writes.sprites.is_empty()
            || !writes.two_bone_ik_weights.is_empty()
            || !writes.look_at.is_empty()
            || !writes.blackboard.is_empty()
            || !writes.noises.is_empty()
            || !writes.body_types.is_empty()
            || !writes.vehicle_inputs.is_empty()
            || !writes.animators_enabled.is_empty()
            || !writes.animators_from_pose.is_empty()
            || !writes.loose.is_empty()
            || !writes.drops.is_empty()
            || !writes.tiles.is_empty()
            || !writes.target_groups.is_empty();
        has_other.then_some(writes)
    }

    pub(super) fn pending_lifecycle(
        &self,
        hierarchy: &rot_scene::component_scene::ObjectHierarchy,
        indices: &HashMap<String, usize>,
        force: bool,
    ) -> Option<(Vec<bool>, Vec<bool>)> {
        let snapshot = self.snapshot();
        if !force && !snapshot.topology_dirty.get() && !snapshot.writes_dirty.get() {
            return None;
        }
        let topology = snapshot.topology.borrow();
        let writes = snapshot.writes.borrow();
        if !force && !topology.has_destroyed() && writes.object_enabled.is_empty() {
            return None;
        }
        let scene = &snapshot.lookup.scene;
        let removed = topology.removed_indices(scene, hierarchy, indices);
        let mut enabled = hierarchy.effectively_enabled.clone();
        if !writes.object_enabled.is_empty() {
            for &index in &hierarchy.order {
                enabled[index] = writes
                    .object_enabled
                    .get(&index)
                    .copied()
                    .unwrap_or(scene.objects[index].enabled)
                    && hierarchy.parents[index].is_none_or(|parent| enabled[parent]);
            }
        }
        Some((enabled, removed))
    }

    pub(super) fn take_scene_writes(&self) -> crate::scene_flow::SceneWrites {
        self.snapshot().scene.take()
    }

    /// Change what this tick does to the population, beside the scripts.
    pub(super) fn change_topology(&self, change: impl FnOnce(&mut TopologyEdits)) {
        let snapshot = self.snapshot();
        snapshot.topology_dirty.set(true);
        change(&mut snapshot.topology.borrow_mut());
    }

    pub(super) fn take_topology(&self) -> TopologyEdits {
        let snapshot = self
            .0
            .app_data_ref::<CallbackSnapshot>()
            .expect("live callback snapshot");
        if !snapshot.topology_dirty.get() {
            return TopologyEdits::default();
        }
        snapshot.topology.take()
    }

    pub(super) fn take_logs(&self) -> Vec<ScriptLog> {
        let snapshot = self
            .0
            .app_data_ref::<CallbackSnapshot>()
            .expect("live callback snapshot");
        if !snapshot.logs_dirty.get() {
            return Vec::new();
        }
        snapshot.logs.take()
    }

    pub(super) fn snapshot(&self) -> mlua::AppDataRef<'_, CallbackSnapshot> {
        self.0
            .app_data_ref::<CallbackSnapshot>()
            .expect("live callback snapshot")
    }

    /// The blackboard writes, noises and object toggles scripts made so far
    /// this tick, for Behavior Trees staged while scripts can still run.
    pub(super) fn tree_inputs(
        &self,
    ) -> (
        Vec<crate::behavior_tree::BoardWrite>,
        Vec<crate::hearing::Noise>,
        BTreeMap<usize, bool>,
    ) {
        let snapshot = self.snapshot();
        let writes = snapshot.writes.borrow();
        (
            writes.blackboard.clone(),
            writes.noises.clone(),
            writes.object_enabled.clone(),
        )
    }

    /// Run a Script Task's or Script Check's function as its own script,
    /// with the tree's blackboard in reach of `BehaviorTree:get` and `set`.
    /// None when no started Script on the object offers the function.
    pub(super) fn run_tree_function(
        &self,
        call: crate::behavior_tree::ScriptCall<'_>,
    ) -> Option<mlua::Result<Value>> {
        let snapshot = self.snapshot();
        let found = match script_calls::tree_function(&snapshot, call.owner, call.function) {
            Ok(Some(found)) => found,
            Ok(None) => return None,
            Err(error) => return Some(Err(error)),
        };
        *snapshot.tree_board.borrow_mut() =
            Some((call.tree.to_owned(), std::mem::take(call.board)));
        let args = call.task.then_some(Value::Number(call.seconds));
        let result =
            script_calls::call_tree_function(&self.0, &snapshot, &found, call.function, args);
        if let Some((_, board)) = snapshot.tree_board.borrow_mut().take() {
            *call.board = board;
        }
        Some(result)
    }

    /// Stage writes made outside a script, before scripts run, so a script's
    /// own write in the same tick replaces them.
    pub(super) fn stage_writes(&self, stage: impl FnOnce(&mut CallbackWrites) -> bool) {
        let snapshot = self.snapshot();
        if stage(&mut snapshot.writes.borrow_mut()) {
            snapshot.writes_dirty.set(true);
        }
    }

    /// What the session hides this tick, for the scripts that run in it.
    pub(super) fn begin_net_hidden(&self, hidden: Option<crate::net_sync::NetHidden>) {
        *self.snapshot().net_hidden.borrow_mut() = hidden;
    }

    /// The same once the scripts have run, with the flags they set.
    pub(super) fn take_net_hidden(&self) -> Option<crate::net_sync::NetHidden> {
        self.snapshot().net_hidden.borrow_mut().take()
    }

    /// Replace the local and world poses `Object` reads see, returning the
    /// ones they replace.
    pub(super) fn swap_poses(&self, poses: Poses) -> Poses {
        let mut snapshot = self
            .0
            .app_data_mut::<CallbackSnapshot>()
            .expect("live callback snapshot");
        Poses {
            local: std::mem::replace(&mut snapshot.transforms, poses.local),
            world: std::mem::replace(&mut snapshot.world_matrices, poses.world),
            rotations: std::mem::replace(&mut snapshot.world_rotations, poses.rotations),
        }
    }
}

/// The poses a callback snapshot reads objects from.
pub(super) struct Poses {
    pub(super) local: Arc<Vec<Transform>>,
    pub(super) world: Arc<Vec<DMat4>>,
    pub(super) rotations: Arc<Vec<DQuat>>,
}

impl Drop for CurrentCallback {
    fn drop(&mut self) {
        self.0.remove_app_data::<CallbackSnapshot>();
    }
}

pub(super) fn current_callback(lua: &Lua) -> mlua::Result<mlua::AppDataRef<'_, CallbackSnapshot>> {
    lua.app_data_ref::<CallbackSnapshot>()
        .ok_or_else(|| mlua::Error::runtime("host access requires an active Script callback"))
}

/// The ID of a live object handle from this Play session.
pub(super) fn live_object_id(lua: &Lua, object: &Value, call: &str) -> mlua::Result<String> {
    let snapshot = current_callback(lua)?;
    match object {
        Value::UserData(object) => object
            .borrow::<ObjectHandle>()
            .ok()
            .filter(|handle| handle.index_in(&snapshot).is_some())
            .map(|handle| handle.id.clone()),
        _ => None,
    }
    .ok_or_else(|| {
        mlua::Error::runtime(format!("{call} requires an Object from this Play session"))
    })
}

/// The name of a live object handle, for the debugger's values.
pub(super) fn object_name(lua: &Lua, object: &AnyUserData) -> Option<String> {
    let snapshot = current_callback(lua).ok()?;
    let index = object.borrow::<ObjectHandle>().ok()?.index_in(&snapshot)?;
    Some(snapshot.lookup.scene.objects[index].name.clone())
}

/// Debug the script at a slot while the guard lives, for Lua that runs
/// outside its own callback: an event's listener or a wait that ended.
pub(super) fn debug_script(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    index: usize,
) -> crate::debug::CalledScript {
    crate::debug::CalledScript::enter(lua, |phase| {
        let slot = &snapshot.lookup.slots[index];
        crate::debug::Context {
            source_id: slot.source_id.clone(),
            source_hash: snapshot
                .calls
                .as_ref()
                .and_then(|calls| calls.ready(index))
                .map(|target| target.source_hash())
                .unwrap_or_default(),
            binding_id: slot.component_id.clone(),
            object_id: Some(slot.owner_id.clone()),
            phase,
        }
    })
}

pub(super) struct ObjectHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
}

impl ObjectHandle {
    fn index_in(&self, snapshot: &CallbackSnapshot) -> Option<usize> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        snapshot.lookup.ids.get(&self.id).copied()
    }

    fn query_id(&self, snapshot: &CallbackSnapshot) -> mlua::Result<&str> {
        self.index_in(snapshot)
            .map(|_| self.id.as_str())
            .ok_or_else(|| {
                mlua::Error::runtime(
                    "spatial query requires live Object handles from the current Play session",
                )
            })
    }
}

pub(super) fn world_pose_to_transform(world: DMat4, rotation: DQuat) -> Transform {
    let translation = world.w_axis.truncate().as_vec3().to_array();
    let (z, y, x) = rotation.normalize().to_euler(EulerRot::ZYX);
    let rotation = [x as f32, y as f32, z as f32];
    let scale = [
        world.x_axis.truncate().length() as f32,
        world.y_axis.truncate().length() as f32,
        world.z_axis.truncate().length() as f32,
    ];
    Transform {
        translation,
        rotation,
        scale,
    }
}

fn component_index_for_object(
    owner: usize,
    id: Option<LuaString>,
    by_id: &HashMap<String, usize>,
    first_by_owner: &HashMap<usize, usize>,
    owner_of: impl Fn(usize) -> usize,
) -> Option<usize> {
    let index = if let Some(id) = id {
        if id.as_bytes().len() > 128 {
            return None;
        }
        let Ok(id) = id.to_str() else {
            return None;
        };
        by_id.get(id.as_ref()).copied()
    } else {
        first_by_owner.get(&owner).copied()
    };
    index.filter(|&idx| owner_of(idx) == owner)
}

impl UserData for ObjectHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("id", |lua, object| {
            let snapshot = current_callback(lua)?;
            Ok(object.index_in(&snapshot).map(|_| object.id.clone()))
        });
        fields.add_field_method_get("name", |lua, object| {
            let snapshot = current_callback(lua)?;
            Ok(object
                .index_in(&snapshot)
                .map(|index| snapshot.lookup.scene.objects[index].name.clone()))
        });
        fields.add_field_method_get("transform", |lua, object| {
            let snapshot = current_callback(lua)?;
            object
                .index_in(&snapshot)
                .and_then(|index| snapshot.transforms.get(index))
                .map(|transform| transform_table(lua, transform))
                .transpose()
        });
        fields.add_field_method_get("world_transform", |lua, object| {
            let snapshot = current_callback(lua)?;
            let Some(index) = object.index_in(&snapshot) else {
                return Ok(None);
            };
            let world = snapshot.world_matrices[index];
            let rot = snapshot.world_rotations[index];
            transform_table(lua, &world_pose_to_transform(world, rot)).map(Some)
        });
        fields.add_field_method_get("enabled", |lua, object| {
            let snapshot = current_callback(lua)?;
            Ok(object
                .index_in(&snapshot)
                .map(|index| snapshot.object_enabled(index)))
        });
        fields.add_field_method_get("layer", |lua, object| {
            let snapshot = current_callback(lua)?;
            let Some(index) = object.index_in(&snapshot) else {
                return Ok(None);
            };
            let layer = snapshot
                .writes
                .borrow()
                .object_layers
                .get(&index)
                .map_or_else(
                    || snapshot.committed_layer(index),
                    |assignment| {
                        snapshot
                            .scene
                            .physics_settings()
                            .effective_layer(*assignment)
                    },
                );
            snapshot
                .scene
                .physics_settings()
                .name(layer)
                .map(|name| lua.create_string(name))
                .transpose()
        });
        fields.add_field_method_get("parent", |lua, object| {
            let snapshot = current_callback(lua)?;
            let Some(index) = object.index_in(&snapshot) else {
                return Ok(None);
            };
            let Some(parent_index) = snapshot.lookup.parents[index] else {
                return Ok(None);
            };
            lua.create_userdata(ObjectHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: snapshot.lookup.scene.objects[parent_index].id.clone(),
            })
            .map(Some)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("has_tag", |lua, object, tag: LuaString| {
            let snapshot = current_callback(lua)?;
            let tag = tag.to_str()?;
            Ok(object.index_in(&snapshot).is_some_and(|index| {
                snapshot.lookup.scene.objects[index]
                    .tags
                    .iter()
                    .any(|value| value == tag.as_ref())
            }))
        });

        methods.add_method("set_transform", |lua, object, pose: Table| {
            let snapshot = current_callback(lua)?;
            let index = object.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime(
                    "set_transform requires an object from the current Play session",
                )
            })?;
            let transform = read_transform(&pose)?;
            if let Some(reason) = snapshot.lookup.protected.get(&index) {
                if same_transform(&snapshot.transforms[index], &transform) {
                    return Ok(());
                }
                return Err(mlua::Error::runtime(reason.as_str()));
            }
            snapshot.stage_object_transform(index, transform);
            Ok(())
        });
        methods.add_method("set_enabled", |lua, object, enabled: bool| {
            let snapshot = current_callback(lua)?;
            let index = object.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("set_enabled requires an object from the current Play session")
            })?;
            snapshot.stage_object_enabled(index, enabled);
            Ok(())
        });
        methods.add_method("set_layer", |lua, object, name: Value| {
            let snapshot = current_callback(lua)?;
            let index = object.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("set_layer requires an object from the current Play session")
            })?;
            let Value::String(name) = name else {
                return Err(mlua::Error::runtime("set_layer requires a layer name"));
            };
            let name = name.to_str()?;
            let settings = snapshot.scene.physics_settings();
            let assignment = settings
                .layer_by_name(&name)
                .and_then(|layer| settings.assignment(layer))
                .ok_or_else(|| {
                    mlua::Error::runtime(format!("unknown collision layer {:?}", name.as_ref()))
                })?;
            let committed = snapshot
                .collision_layers()
                .assignment(&snapshot.lookup.scene.objects[index]);
            let mut writes = snapshot.writes.borrow_mut();
            if committed == assignment {
                writes.object_layers.remove(&index);
            } else {
                writes.object_layers.insert(index, assignment);
                snapshot.writes_dirty.set(true);
            }
            Ok(())
        });
        methods.add_method("children", |lua, object, ()| {
            let snapshot = current_callback(lua)?;
            let index = object.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("children requires an object from the current Play session")
            })?;
            let child_indices = &snapshot.lookup.children[index];
            let tbl = lua.create_table_with_capacity(child_indices.len(), 0)?;
            for (pos, &child) in child_indices.iter().enumerate() {
                let handle = lua.create_userdata(ObjectHandle {
                    session: Rc::downgrade(&snapshot.lookup.session),
                    id: snapshot.lookup.scene.objects[child].id.clone(),
                })?;
                tbl.raw_set((pos + 1) as i64, handle)?;
            }
            Ok(tbl)
        });
        methods.add_method(
            "component",
            |lua, object, (kind, id): (LuaString, Option<LuaString>)| {
                let snapshot = current_callback(lua)?;
                let Some(owner) = object.index_in(&snapshot) else {
                    return Ok(None);
                };
                let lookup = &snapshot.lookup;
                match kind.as_bytes().as_ref() {
                    b"Light" => component_index_for_object(
                        owner,
                        id,
                        &lookup.light_indices,
                        &lookup.first_light_indices,
                        |idx| lookup.lights[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(LightHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.lights[idx].id.clone(),
                            owner: object.id.clone(),
                        })
                    })
                    .transpose(),
                    b"MeshRenderer" => component_index_for_object(
                        owner,
                        id,
                        &lookup.mesh_indices,
                        &lookup.first_mesh_indices,
                        |idx| lookup.meshes[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(MeshRendererHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.meshes[idx].id.clone(),
                            owner: object.id.clone(),
                        })
                    })
                    .transpose(),
                    b"Camera" => component_index_for_object(
                        owner,
                        id,
                        &lookup.camera_indices,
                        &lookup.first_camera_indices,
                        |idx| lookup.cameras[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(CameraHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.cameras[idx].id.clone(),
                        })
                    })
                    .transpose(),
                    b"RigidBody" => component_index_for_object(
                        owner,
                        id,
                        &lookup.rigid_body_indices,
                        &lookup.first_rigid_body_indices,
                        |idx| lookup.rigid_bodies[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(RigidBodyHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.rigid_bodies[idx].id.clone(),
                            owner: object.id.clone(),
                        })
                    })
                    .transpose(),
                    b"CharacterController" => component_index_for_object(
                        owner,
                        id,
                        &lookup.cc_indices,
                        &lookup.first_cc_indices,
                        |idx| lookup.character_controllers[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(CharacterControllerHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.character_controllers[idx].id.clone(),
                        })
                    })
                    .transpose(),
                    b"Joint" => component_index_for_object(
                        owner,
                        id,
                        &lookup.joint_indices,
                        &lookup.first_joint_indices,
                        |idx| lookup.joints[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(JointHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.joints[idx].id.clone(),
                        })
                    })
                    .transpose(),
                    name @ (b"Timeline" | b"AnimationPlayer") => {
                        let player = name == b"AnimationPlayer";
                        component_index_for_object(
                            owner,
                            id,
                            &lookup.timeline_indices,
                            if player {
                                &lookup.first_player_indices
                            } else {
                                &lookup.first_timeline_indices
                            },
                            // A Timeline's ID does not open an Animation
                            // Player's handle, nor the other way round.
                            |idx| {
                                let slot = &lookup.timelines[idx];
                                if slot.player == player {
                                    slot.owner
                                } else {
                                    usize::MAX
                                }
                            },
                        )
                        .map(|idx| {
                            lua.create_userdata(TimelineHandle {
                                session: Rc::downgrade(&lookup.session),
                                id: lookup.timelines[idx].id.clone(),
                            })
                        })
                        .transpose()
                    }
                    b"NavAgent" => component_index_for_object(
                        owner,
                        id,
                        &lookup.nav_indices,
                        &lookup.first_nav_indices,
                        |idx| lookup.nav_agents[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(NavAgentHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.nav_agents[idx].id.clone(),
                        })
                    })
                    .transpose(),
                    b"Animator" => component_index_for_object(
                        owner,
                        id,
                        &lookup.animator_indices,
                        &lookup.first_animator_indices,
                        |idx| lookup.animators[idx].owner,
                    )
                    .map(|idx| {
                        lua.create_userdata(AnimatorHandle {
                            session: Rc::downgrade(&lookup.session),
                            id: lookup.animators[idx].id.clone(),
                        })
                    })
                    .transpose(),
                    b"AudioSource" => {
                        let object = &snapshot.lookup.scene.objects[owner];
                        let requested = id.as_ref().map(LuaString::to_str).transpose()?;
                        object
                            .components
                            .iter()
                            .find(|component| {
                                requested
                                    .as_ref()
                                    .is_none_or(|id| id.as_ref() == component.id)
                                    && matches!(component.kind, Component::AudioSource(_))
                            })
                            .map(|component| {
                                lua.create_userdata(source_audio::AudioSourceHandle {
                                    session: Rc::downgrade(&snapshot.lookup.session),
                                    id: component.id.clone(),
                                    owner: object.id.clone(),
                                })
                            })
                            .transpose()
                    }
                    b"Collider" => {
                        component_edits::plain_component(lua, &snapshot, owner, "collider", id)
                    }
                    b"Decal" => {
                        component_edits::plain_component(lua, &snapshot, owner, "decal", id)
                    }
                    b"Light2D" => {
                        component_edits::plain_component(lua, &snapshot, owner, "light_2d", id)
                    }
                    b"LensFlare" => {
                        component_edits::plain_component(lua, &snapshot, owner, "lens_flare", id)
                    }
                    b"ParticleSystem" => particles::component(lua, &snapshot, owner, id),
                    b"LineRenderer" => ribbons::line(lua, &snapshot, owner, id),
                    b"TrailRenderer" => ribbons::trail(lua, &snapshot, owner, id),
                    b"SpriteRenderer" => sprites::component(lua, &snapshot, owner, id),
                    b"Tilemap" => tilemap::component(lua, &snapshot, owner, id),
                    b"NavArea" => nav_area::component(lua, &snapshot, owner, id),
                    b"NavObstacle" => nav_area::obstacle(lua, &snapshot, owner, id),
                    b"Water" => water::component(lua, &snapshot, owner, id),
                    b"ForceVolume" => force_volume::component(lua, &snapshot, owner, id),
                    b"Breakable" => breaks::component(lua, &snapshot, owner, id),
                    b"Path" => path::component(lua, &snapshot, owner, id),
                    b"TargetGroup" => target_group::component(lua, &snapshot, owner, id),
                    b"TwoBoneIk" => two_bone_ik::component(lua, &snapshot, owner, id),
                    b"LookAt" => look_at::component(lua, &snapshot, owner, id),
                    b"BehaviorTree" => behavior_tree::component(lua, &snapshot, owner, id),
                    b"Vehicle" => vehicle::component(lua, &snapshot, owner, id),
                    b"UiText" | b"UiImage" | b"UiButton" | b"UiSlider" | b"UiToggle"
                    | b"UiInputField" | b"UiLayout" | b"UiDropdown" | b"UiRect" => {
                        game_ui::component(lua, &snapshot, owner, kind.as_bytes().as_ref(), id)
                    }
                    _ => Ok(None),
                }
            },
        );
        methods.add_method("add_component", component_edits::add_component);
        methods.add_method("remove_component", component_edits::remove_component);
        methods.add_method(
            "script",
            |lua, object, (name, id): (LuaString, Option<LuaString>)| {
                let snapshot = current_callback(lua)?;
                let Some(owner) = object.index_in(&snapshot) else {
                    return Ok(None);
                };
                script_calls::find(lua, &snapshot, owner, &name, id.as_ref())
            },
        );
        methods.add_method("script_with_function", |lua, object, name: LuaString| {
            let snapshot = current_callback(lua)?;
            match object.index_in(&snapshot) {
                Some(owner) => script_calls::find_offering(lua, &snapshot, owner, &name),
                None => Ok((None, Some("the object was destroyed".into()))),
            }
        });
    }
}

#[path = "lua_component_edits.rs"]
pub(crate) mod component_edits;
#[path = "lua_particles.rs"]
mod particles;
#[path = "lua_ribbons.rs"]
mod ribbons;

#[path = "lua_camera_view.rs"]
mod camera_view;

#[path = "lua_sprites.rs"]
mod sprites;
#[path = "lua_tilemap.rs"]
mod tilemap;

#[path = "lua_water.rs"]
mod water;

#[path = "lua_force_volume.rs"]
pub(super) mod force_volume;

#[path = "lua_path.rs"]
pub(super) mod path;

#[path = "lua_target_group.rs"]
pub(super) mod target_group;

#[path = "lua_overlap.rs"]
mod overlap;

#[path = "lua_material.rs"]
mod material;

#[path = "lua_shapes.rs"]
mod shapes;

#[path = "lua_nav_area.rs"]
pub(super) mod nav_area;

#[path = "lua_two_bone_ik.rs"]
mod two_bone_ik;

#[path = "lua_animator_loose.rs"]
mod animator_loose;
#[path = "lua_animator_pose.rs"]
mod animator_pose;

#[path = "lua_look_at.rs"]
mod look_at;

#[path = "lua_behavior_tree.rs"]
mod behavior_tree;

#[path = "lua_vehicle.rs"]
pub(super) mod vehicle;

#[path = "lua_source_audio.rs"]
mod source_audio;

#[path = "lua_menu.rs"]
mod menu;

#[path = "lua_area_light.rs"]
mod area_light;

#[path = "lua_lens_flare.rs"]
mod lens_flare;

#[path = "lua_light_2d.rs"]
mod light_2d;

#[path = "lua_game_ui.rs"]
mod game_ui;

struct LightHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

impl LightHandle {
    /// `None` once the object is gone; an error while the object is there
    /// and the component is not.
    fn index_in(&self, snapshot: &CallbackSnapshot) -> mlua::Result<Option<usize>> {
        if !snapshot.owns(&self.session) {
            return Ok(None);
        }
        match snapshot.lookup.light_indices.get(&self.id) {
            Some(&index) => Ok(Some(index)),
            None => {
                component_edits::missing(snapshot, &self.session, &self.owner, &self.id, "Light")
                    .map_or(Ok(None), Err)
            }
        }
    }
}

impl UserData for LightHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("intensity", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|index| snapshot.light_state(&snapshot.lookup.lights[index]).0))
        });
        fields.add_field_method_get("color", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(index) = handle.index_in(&snapshot)? else {
                return Ok(None);
            };
            let rgb = snapshot.light_state(&snapshot.lookup.lights[index]).1;
            lua.create_sequence_from(rgb.map(f64::from)).map(Some)
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|index| snapshot.light_state(&snapshot.lookup.lights[index]).2))
        });
        fields.add_field_method_get("range", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.and_then(|index| {
                let light = &snapshot.lookup.lights[index];
                let ov = snapshot.visual_overrides.lights.get(&light.id);
                light
                    .authored_range
                    .map(|range| ov.and_then(|o| o.range).unwrap_or(range))
            }))
        });
        fields.add_field_method_get("spot_angle", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.and_then(|index| {
                let light = &snapshot.lookup.lights[index];
                let ov = snapshot.visual_overrides.lights.get(&light.id);
                light
                    .authored_spot_angle
                    .map(|angle| ov.and_then(|o| o.spot_angle).unwrap_or(angle))
            }))
        });
        fields.add_field_method_get("affects_layers", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.map(|index| {
                let light = &snapshot.lookup.lights[index];
                let ov = snapshot.visual_overrides.lights.get(&light.id);
                ov.and_then(|o| o.affects_layers)
                    .unwrap_or(light.authored_affects_layers)
            }))
        });
        fields.add_field_method_get("light_shafts", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.map(|index| {
                let light = &snapshot.lookup.lights[index];
                let ov = snapshot.visual_overrides.lights.get(&light.id);
                ov.and_then(|o| o.light_shafts)
                    .unwrap_or(light.authored_light_shafts)
            }))
        });
        area_light::add_fields(fields);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        area_light::add_methods(methods);
        methods.add_method("set_intensity", |lua, handle, value: Value| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime("set_intensity requires a Light from the current Play session")
            })?;
            let intensity = match value {
                Value::Number(value) => value,
                Value::Integer(value) => value as f64,
                _ => return Err(mlua::Error::runtime("light intensity requires a number")),
            };
            Light::validate_intensity(intensity)
                .map_err(|error| mlua::Error::runtime(error.to_string()))?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .intensity = Some(intensity as f32);
            Ok(())
        });
        methods.add_method("set_color", |lua, handle, table: Table| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime("set_color requires a Light from the current Play session")
            })?;
            let rgb = read_color3(&table)?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .color = Some(rgb);
            Ok(())
        });
        methods.add_method("set_range", |lua, handle, range: f64| {
            let snapshot = current_callback(lua)?;
            let index = handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime("set_range requires a Light from the current Play session")
            })?;
            if snapshot.lookup.lights[index].authored_range.is_none() {
                return Err(mlua::Error::runtime(
                    "set_range requires a point, spot or area Light",
                ));
            }
            let (low, high) = rot_scene::LIGHT_RANGE;
            if !(f64::from(low)..=f64::from(high)).contains(&range) {
                return Err(mlua::Error::runtime(
                    "light range must be between 0.1 and 10000",
                ));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .range = Some(range as f32);
            Ok(())
        });
        methods.add_method("set_spot_angle", |lua, handle, degrees: f64| {
            let snapshot = current_callback(lua)?;
            let index = handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_spot_angle requires a Light from the current Play session",
                )
            })?;
            if snapshot.lookup.lights[index].authored_spot_angle.is_none() {
                return Err(mlua::Error::runtime("set_spot_angle requires a spot Light"));
            }
            let (low, high) = rot_scene::SPOT_ANGLE;
            if !(f64::from(low)..=f64::from(high)).contains(&degrees) {
                return Err(mlua::Error::runtime(
                    "spot angle must be between 1 and 90 degrees",
                ));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .spot_angle = Some(degrees as f32);
            Ok(())
        });
        methods.add_method("set_affects_layers", |lua, handle, layers: Value| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_affects_layers requires a Light from the current Play session",
                )
            })?;
            let layers = read_layers(&snapshot, layers)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_affects_layers requires layer names or a 32-bit layer mask",
                )
            })?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .affects_layers = Some(layers);
            Ok(())
        });
        methods.add_method("set_light_shafts", |lua, handle, on: bool| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_light_shafts requires a Light from the current Play session",
                )
            })?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .light_shafts = Some(on);
            Ok(())
        });
        methods.add_method("set_enabled", |lua, handle, enabled: bool| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime("set_enabled requires a Light from the current Play session")
            })?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .lights
                .entry(handle.id.clone())
                .or_default()
                .enabled = Some(enabled);
            Ok(())
        });
    }
}

struct MeshRendererHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

impl MeshRendererHandle {
    /// `None` once the object is gone; an error while the object is there
    /// and the component is not.
    fn index_in(&self, snapshot: &CallbackSnapshot) -> mlua::Result<Option<usize>> {
        if !snapshot.owns(&self.session) {
            return Ok(None);
        }
        match snapshot.lookup.mesh_indices.get(&self.id) {
            Some(&index) => Ok(Some(index)),
            None => component_edits::missing(
                snapshot,
                &self.session,
                &self.owner,
                &self.id,
                "MeshRenderer",
            )
            .map_or(Ok(None), Err),
        }
    }
}

impl UserData for MeshRendererHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("tint", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(index) = handle.index_in(&snapshot)? else {
                return Ok(None);
            };
            let rgba = snapshot.mesh_state(&snapshot.lookup.meshes[index]).0;
            lua.create_sequence_from(rgba.map(f64::from)).map(Some)
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|index| snapshot.mesh_state(&snapshot.lookup.meshes[index]).1))
        });
        fields.add_field_method_get("cast_shadows", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.map(|index| {
                snapshot
                    .mesh_cast_shadows(&snapshot.lookup.meshes[index])
                    .name()
            }))
        });
        material::add_fields(fields);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_tint", |lua, handle, table: Table| {
            let snapshot = current_callback(lua)?;
            let index = handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_tint requires a MeshRenderer from the current Play session",
                )
            })?;
            let current_alpha = snapshot.mesh_state(&snapshot.lookup.meshes[index]).0[3];
            let rgba = read_color4(&table, current_alpha)?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .meshes
                .entry(handle.id.clone())
                .or_default()
                .tint = Some(rgba);
            Ok(())
        });
        methods.add_method("set_enabled", |lua, handle, enabled: bool| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_enabled requires a MeshRenderer from the current Play session",
                )
            })?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .meshes
                .entry(handle.id.clone())
                .or_default()
                .enabled = Some(enabled);
            Ok(())
        });
        methods.add_method("set_cast_shadows", |lua, handle, mode: Value| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_cast_shadows requires a MeshRenderer from the current Play session",
                )
            })?;
            let mode = match &mode {
                Value::String(text) => rot_scene::CastShadows::from_name(&text.to_string_lossy()),
                _ => None,
            }
            .ok_or_else(|| {
                mlua::Error::runtime("set_cast_shadows expects \"on\", \"off\" or \"shadows_only\"")
            })?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .meshes
                .entry(handle.id.clone())
                .or_default()
                .cast_shadows = Some(mode);
            Ok(())
        });
        material::add_methods(methods);
        shapes::add_methods(methods);
    }
}

struct CameraHandle {
    session: Weak<ObjectSession>,
    id: String,
}

impl CameraHandle {
    fn index_in(&self, snapshot: &CallbackSnapshot) -> Option<usize> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        snapshot.lookup.camera_indices.get(&self.id).copied()
    }

    /// The follow view and its look at the committed tick; rest when the
    /// camera has no sample yet.
    fn committed_look<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> Option<(
        &'a rot_scene::component_scene::ThirdPersonFollowView,
        rot_scene::component_scene::ChaseLook,
    )> {
        let view = snapshot.lookup.cameras[self.index_in(snapshot)?]
            .follow
            .as_deref()?;
        let look = snapshot
            .chase_cameras
            .as_deref()
            .and_then(|samples| rot_scene::chase_sample(samples, &self.id))
            .map(|sample| sample.look)
            .unwrap_or_default();
        Some((view, look))
    }

    fn stage_look(
        &self,
        lua: &Lua,
        name: &str,
        degrees: f64,
        slot: impl FnOnce(&mut super::runtime_chase_camera::LookWrite) -> &mut Option<f64>,
    ) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        let index = self.index_in(&snapshot).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "{name} requires a Camera from the current Play session"
            ))
        })?;
        if snapshot.lookup.cameras[index].follow.is_none() {
            return Err(mlua::Error::runtime(format!(
                "{name} requires a Third Person Follow camera"
            )));
        }
        if !degrees.is_finite() {
            return Err(mlua::Error::runtime(format!(
                "Camera {name} must be a finite number of degrees"
            )));
        }
        snapshot.writes_dirty.set(true);
        let mut writes = snapshot.writes.borrow_mut();
        *slot(writes.cameras.looks.entry(self.id.clone()).or_default()) = Some(degrees);
        Ok(())
    }
}

/// A camera lens value scripts read and set.
#[derive(Clone, Copy)]
enum LensPart {
    Near,
    Far,
    Size,
}

impl LensPart {
    fn range(self) -> (f32, f32) {
        match self {
            Self::Near => rot_scene::NEAR_CLIP,
            Self::Far => rot_scene::FAR_CLIP,
            Self::Size => rot_scene::ORTHOGRAPHIC_SIZE,
        }
    }

    fn slot(self, lens: &mut rot_scene::CameraLensOverride) -> &mut Option<f32> {
        match self {
            Self::Near => &mut lens.near,
            Self::Far => &mut lens.far,
            Self::Size => &mut lens.size,
        }
    }
}

impl UserData for CameraHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("fov", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot).and_then(|index| {
                let camera = &snapshot.lookup.cameras[index];
                snapshot
                    .visual_overrides
                    .camera_fovs
                    .get(&camera.id)
                    .copied()
                    .or(camera.authored_fov)
            }))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|index| snapshot.lookup.cameras[index].authored_enabled))
        });
        fields.add_field_method_get("priority", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|index| snapshot.lookup.cameras[index].authored_priority))
        });
        for (name, part) in [
            ("near_clip", LensPart::Near),
            ("far_clip", LensPart::Far),
            ("orthographic_size", LensPart::Size),
        ] {
            fields.add_field_method_get(name, move |lua, handle| {
                let snapshot = current_callback(lua)?;
                Ok(handle
                    .index_in(&snapshot)
                    .and_then(|index| snapshot.camera_lens(index, part)))
            });
        }
        fields.add_field_method_get("look_yaw", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .committed_look(&snapshot)
                .map(|(_, look)| look.yaw_degrees))
        });
        fields.add_field_method_get("look_pitch", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .committed_look(&snapshot)
                .map(|(view, look)| view.look_pitch(look)))
        });
        fields.add_field_method_set("look_yaw", |lua, handle, degrees: f64| {
            handle.stage_look(lua, "look_yaw", degrees, |write| &mut write.yaw)
        });
        fields.add_field_method_set("look_pitch", |lua, handle, degrees: f64| {
            handle.stage_look(lua, "look_pitch", degrees, |write| &mut write.pitch)
        });
        path::add_camera_fields(fields);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, handle, other: AnyUserData| {
            Ok(other.borrow::<CameraHandle>().is_ok_and(|other| {
                handle.id == other.id && Weak::ptr_eq(&handle.session, &other.session)
            }))
        });
        methods.add_method("set_fov", |lua, handle, value: Value| {
            let snapshot = current_callback(lua)?;
            let index = handle.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("set_fov requires a Camera from the current Play session")
            })?;
            let cam = &snapshot.lookup.cameras[index];
            if cam.authored_fov.is_none() {
                return Err(mlua::Error::runtime(
                    "set_fov requires a Transform Perspective Camera component",
                ));
            }
            let fov = match value {
                Value::Number(v) => v as f32,
                Value::Integer(v) => v as f32,
                _ => return Err(mlua::Error::runtime("camera FOV requires a number")),
            };
            if !fov.is_finite() || !(10.0..=120.0).contains(&fov) {
                return Err(mlua::Error::runtime(
                    "camera FOV must be finite and between 10 and 120 degrees",
                ));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .cameras
                .fovs
                .insert(handle.id.clone(), fov);
            Ok(())
        });
        methods.add_method("set_enabled", |lua, handle, enabled: bool| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("set_enabled requires a Camera from the current Play session")
            })?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .cameras
                .enabled
                .insert(handle.id.clone(), enabled);
            Ok(())
        });
        for (name, part) in [
            ("set_near_clip", LensPart::Near),
            ("set_far_clip", LensPart::Far),
            ("set_orthographic_size", LensPart::Size),
        ] {
            methods.add_method(name, move |lua, handle, value: f64| {
                let snapshot = current_callback(lua)?;
                let index = handle.index_in(&snapshot).ok_or_else(|| {
                    mlua::Error::runtime(format!(
                        "{name} requires a Camera from the current Play session"
                    ))
                })?;
                if snapshot.camera_lens(index, part).is_none() {
                    return Err(mlua::Error::runtime(match part {
                        LensPart::Size => {
                            format!("{name} requires an orthographic Transform Camera")
                        }
                        _ => format!("{name} requires a Transform Camera"),
                    }));
                }
                let (low, high) = part.range();
                if !(f64::from(low)..=f64::from(high)).contains(&value) {
                    return Err(mlua::Error::runtime(format!(
                        "{name} takes a number from {low} to {high}"
                    )));
                }
                snapshot.writes_dirty.set(true);
                let mut writes = snapshot.writes.borrow_mut();
                let lens = writes.cameras.lenses.entry(handle.id.clone()).or_default();
                *part.slot(lens) = Some(value as f32);
                Ok(())
            });
        }
        methods.add_method("set_priority", |lua, handle, value: Value| {
            let snapshot = current_callback(lua)?;
            let index = handle.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("set_priority requires a Camera from the current Play session")
            })?;
            let invalid =
                || mlua::Error::runtime("camera priority must be a signed 32-bit whole number");
            let priority = match value {
                Value::Integer(n) => i32::try_from(n).map_err(|_| invalid())?,
                Value::Number(n)
                    if n.fract() == 0.0
                        && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n) =>
                {
                    n as i32
                }
                _ => return Err(invalid()),
            };
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            if priority == snapshot.lookup.cameras[index].authored_priority {
                writes.cameras.priorities.remove(&handle.id);
            } else {
                writes
                    .cameras
                    .priorities
                    .insert(handle.id.clone(), priority);
            }
            Ok(())
        });
        camera_view::add_methods(methods);
        path::add_camera_methods(methods);
    }
}

struct RigidBodyHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

impl RigidBodyHandle {
    /// `None` once the object is gone; an error while the object is there
    /// and the component is not.
    fn index_in(&self, snapshot: &CallbackSnapshot) -> mlua::Result<Option<usize>> {
        if !snapshot.owns(&self.session) {
            return Ok(None);
        }
        match snapshot.lookup.rigid_body_indices.get(&self.id) {
            Some(&index) => Ok(Some(index)),
            None => component_edits::missing(
                snapshot,
                &self.session,
                &self.owner,
                &self.id,
                "RigidBody",
            )
            .map_or(Ok(None), Err),
        }
    }

    fn current_velocity(&self, snapshot: &CallbackSnapshot) -> [f32; 3] {
        if let Some(Some(v)) = snapshot
            .writes
            .borrow()
            .rigid_bodies
            .get(&self.id)
            .map(|w| w.velocity)
        {
            return v;
        }
        snapshot
            .physics
            .as_ref()
            .and_then(|p| p.borrow().component_velocities(&self.id))
            .map(|(v, _)| v)
            .unwrap_or([0.0; 3])
    }

    fn current_angular_velocity(&self, snapshot: &CallbackSnapshot) -> [f32; 3] {
        if let Some(Some(w)) = snapshot
            .writes
            .borrow()
            .rigid_bodies
            .get(&self.id)
            .map(|w| w.angular_velocity)
        {
            return w;
        }
        snapshot
            .physics
            .as_ref()
            .and_then(|p| p.borrow().component_velocities(&self.id))
            .map(|(_, w)| w)
            .unwrap_or([0.0; 3])
    }
}

impl UserData for RigidBodyHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("body_type", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.map(|idx| {
                let staged = snapshot.writes.borrow().body_types.get(&handle.id).copied();
                match staged.unwrap_or(snapshot.lookup.rigid_bodies[idx].body_type) {
                    RigidBodyType::Dynamic => "dynamic",
                    RigidBodyType::Kinematic => "kinematic",
                    RigidBodyType::Static => "static",
                }
            }))
        });
        // Switching between Dynamic and Kinematic rebuilds the physics world
        // once at the commit, however many bodies switch in the tick; the
        // body keeps its velocity.
        fields.add_field_method_set("body_type", |lua, handle, value: LuaString| {
            let snapshot = current_callback(lua)?;
            let idx = handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime("body_type requires a RigidBody from the current Play session")
            })?;
            let body_type = match value.to_str()?.as_ref() {
                "dynamic" => RigidBodyType::Dynamic,
                "kinematic" => RigidBodyType::Kinematic,
                other => {
                    return Err(mlua::Error::runtime(format!(
                        "body_type must be \"dynamic\" or \"kinematic\", not {other:?}"
                    )))
                }
            };
            let authored = snapshot.lookup.rigid_bodies[idx].body_type;
            if authored == RigidBodyType::Static {
                return Err(mlua::Error::runtime(format!(
                    "RigidBody {:?} is Static; only Dynamic and Kinematic bodies switch in Play",
                    handle.id
                )));
            }
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            if body_type == authored {
                writes.body_types.remove(&handle.id);
            } else {
                writes.body_types.insert(handle.id.clone(), body_type);
            }
            Ok(())
        });
        fields.add_field_method_get("simulated", |lua, handle| {
            let snapshot = current_callback(lua)?;
            if handle.index_in(&snapshot)?.is_none() {
                return Ok(None);
            }
            // False while another game controls this Net Sync Dynamic body.
            Ok(Some(!snapshot.physics.as_ref().is_some_and(|physics| {
                physics.borrow().is_driven(&handle.id)
            })))
        });
        fields.add_field_method_get("mass", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|idx| snapshot.lookup.rigid_bodies[idx].mass))
        });
        fields.add_field_method_get("linear_damping", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|idx| snapshot.lookup.rigid_bodies[idx].linear_damping))
        });
        fields.add_field_method_get("angular_damping", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|idx| snapshot.lookup.rigid_bodies[idx].angular_damping))
        });
        fields.add_field_method_get("gravity_scale", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|idx| snapshot.lookup.rigid_bodies[idx].gravity_scale))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)?
                .map(|idx| snapshot.lookup.rigid_bodies[idx].authored_enabled))
        });
        fields.add_field_method_get("velocity", |lua, handle| {
            let snapshot = current_callback(lua)?;
            if handle.index_in(&snapshot)?.is_none() {
                return Ok(None);
            }
            let vel = handle.current_velocity(&snapshot);
            lua.create_sequence_from(vel.map(f64::from)).map(Some)
        });
        fields.add_field_method_get("angular_velocity", |lua, handle| {
            let snapshot = current_callback(lua)?;
            if handle.index_in(&snapshot)?.is_none() {
                return Ok(None);
            }
            let vel = handle.current_angular_velocity(&snapshot);
            lua.create_sequence_from(vel.map(f64::from)).map(Some)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_velocity", |lua, handle, table: Table| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_velocity requires a RigidBody from the current Play session",
                )
            })?;
            let vec = read_physics_vec3(&table, "velocity")?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .rigid_bodies
                .entry(handle.id.clone())
                .or_default()
                .velocity = Some([vec[0] as f32, vec[1] as f32, vec[2] as f32]);
            Ok(())
        });
        methods.add_method("set_angular_velocity", |lua, handle, table: Table| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "set_angular_velocity requires a RigidBody from the current Play session",
                )
            })?;
            let vec = read_physics_vec3(&table, "angular_velocity")?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .rigid_bodies
                .entry(handle.id.clone())
                .or_default()
                .angular_velocity = Some([vec[0] as f32, vec[1] as f32, vec[2] as f32]);
            Ok(())
        });
        methods.add_method("add_force", |lua, handle, table: Table| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime("add_force requires a RigidBody from the current Play session")
            })?;
            let vec = read_physics_vec3(&table, "force")?;
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            let entry = writes.rigid_bodies.entry(handle.id.clone()).or_default();
            entry.force_accum[0] += vec[0];
            entry.force_accum[1] += vec[1];
            entry.force_accum[2] += vec[2];
            entry.has_force = true;
            Ok(())
        });
        methods.add_method("add_impulse", |lua, handle, table: Table| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "add_impulse requires a RigidBody from the current Play session",
                )
            })?;
            let vec = read_physics_vec3(&table, "impulse")?;
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            let entry = writes.rigid_bodies.entry(handle.id.clone()).or_default();
            entry.impulse_accum[0] += vec[0];
            entry.impulse_accum[1] += vec[1];
            entry.impulse_accum[2] += vec[2];
            entry.has_impulse = true;
            Ok(())
        });
        methods.add_method("drop_through", |lua, handle, seconds: Option<f64>| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(
                    "drop_through requires a RigidBody from the current Play session",
                )
            })?;
            stage_drop(&snapshot, &handle.id, seconds)
        });
    }
}

/// Stage a fall through every one-way platform, from the next step.
fn stage_drop(snapshot: &CallbackSnapshot, id: &str, seconds: Option<f64>) -> mlua::Result<()> {
    use crate::physics::one_way::{DEFAULT_DROP_SECONDS, MAX_DROP_SECONDS};
    let seconds = seconds.unwrap_or(DEFAULT_DROP_SECONDS);
    if !(seconds.is_finite() && seconds > 0.0 && seconds <= MAX_DROP_SECONDS) {
        return Err(mlua::Error::runtime(format!(
            "drop_through seconds must be above 0 and at most {MAX_DROP_SECONDS}"
        )));
    }
    snapshot.writes_dirty.set(true);
    snapshot
        .writes
        .borrow_mut()
        .drops
        .insert(id.to_owned(), seconds);
    Ok(())
}

fn read_physics_vec3(table: &Table, name: &str) -> mlua::Result<[f64; 3]> {
    if table.raw_len() != 3 {
        return Err(mlua::Error::runtime(format!(
            "{name} requires 3 finite numbers {{x, y, z}}"
        )));
    }
    let mut out = [0.0f64; 3];
    for (idx, slot) in out.iter_mut().enumerate() {
        let num = match table.raw_get::<Value>((idx + 1) as i64)? {
            Value::Number(v) => v,
            Value::Integer(v) => v as f64,
            _ => return Err(mlua::Error::runtime(format!("{name} requires numbers"))),
        };
        if !num.is_finite() {
            return Err(mlua::Error::runtime(format!("{name} must be finite")));
        }
        *slot = num;
    }
    Ok(out)
}

struct CharacterControllerHandle {
    session: Weak<ObjectSession>,
    id: String,
}

pub(super) struct JointHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
}

impl JointHandle {
    fn slot<'a>(&self, snapshot: &'a CallbackSnapshot) -> Option<&'a JointSlotMeta> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        let index = *snapshot.lookup.joint_indices.get(&self.id)?;
        Some(&snapshot.lookup.joints[index])
    }
}

impl UserData for JointHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        breaks::joint_fields(fields);
        fields.add_field_method_get("kind", |lua, handle| {
            use rot_scene::component_scene::JointKind;
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| match slot.kind {
                JointKind::Fixed => "fixed",
                JointKind::Hinge => "hinge",
                JointKind::Slider => "slider",
                JointKind::Ball => "ball",
                JointKind::Spring => "spring",
            }))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| slot.enabled))
        });
        fields.add_field_method_get("motor_velocity", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(motor) = handle.slot(&snapshot).and_then(|slot| slot.motor) else {
                return Ok(None);
            };
            // The latest request this tick, then the motor's own target.
            if let Some((_, velocity)) = snapshot
                .writes
                .borrow()
                .joint_motors
                .iter()
                .rev()
                .find(|(id, _)| id == &handle.id)
            {
                return Ok(Some(*velocity));
            }
            Ok(Some(
                snapshot
                    .physics
                    .as_ref()
                    .and_then(|physics| physics.borrow().joint_motor_velocity(&handle.id))
                    .unwrap_or(motor.target_velocity),
            ))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_motor_velocity", |lua, handle, velocity: f64| {
            let snapshot = current_callback(lua)?;
            let slot = handle.slot(&snapshot).ok_or_else(|| {
                mlua::Error::runtime(
                    "set_motor_velocity requires a Joint from the current Play session",
                )
            })?;
            if slot.motor.is_none() {
                return Err(mlua::Error::runtime(
                    "set_motor_velocity requires a Joint with a Motor",
                ));
            }
            let most = f64::from(rot_scene::component_scene::JointMotor::MAX_VELOCITY);
            if !(-most..=most).contains(&velocity) {
                return Err(mlua::Error::runtime(format!(
                    "set_motor_velocity requires a number in -{most}..={most}"
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .joint_motors
                .push((handle.id.clone(), velocity as f32));
            Ok(())
        });
    }
}

pub(super) struct TimelineHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
}

impl TimelineHandle {
    fn slot<'a>(&self, snapshot: &'a CallbackSnapshot) -> Option<&'a TimelineSlotMeta> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        let index = *snapshot.lookup.timeline_indices.get(&self.id)?;
        Some(&snapshot.lookup.timelines[index])
    }

    fn stage(&self, lua: &Lua, name: &str, command: TimelineCommand) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.slot(&snapshot).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "{name} requires a Timeline from the current Play session"
            ))
        })?;
        snapshot.writes_dirty.set(true);
        snapshot
            .writes
            .borrow_mut()
            .timeline_commands
            .push((self.id.clone(), command));
        Ok(())
    }
}

impl UserData for TimelineHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("time", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|_| {
                snapshot
                    .timelines
                    .get(&handle.id)
                    .map_or(0.0, |state| state.time)
            }))
        });
        fields.add_field_method_get("playing", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| {
                snapshot
                    .timelines
                    .get(&handle.id)
                    .map_or(slot.play_on_start, |state| state.playing)
            }))
        });
        fields.add_field_method_get("speed", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| {
                snapshot
                    .timelines
                    .get(&handle.id)
                    .and_then(|state| state.speed)
                    .unwrap_or(slot.speed)
            }))
        });
        fields.add_field_method_get("duration", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| slot.duration))
        });
        fields.add_field_method_get("looping", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| slot.looping))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| slot.enabled))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("play", |lua, handle, ()| {
            handle.stage(lua, "play", TimelineCommand::Play)
        });
        methods.add_method("pause", |lua, handle, ()| {
            handle.stage(lua, "pause", TimelineCommand::Pause)
        });
        methods.add_method("stop", |lua, handle, ()| {
            handle.stage(lua, "stop", TimelineCommand::Stop)
        });
        methods.add_method("set_time", |lua, handle, seconds: f64| {
            let duration = {
                let snapshot = current_callback(lua)?;
                handle.slot(&snapshot).map(|slot| f64::from(slot.duration))
            };
            if !duration.is_some_and(|duration| (0.0..=duration).contains(&seconds)) {
                return Err(mlua::Error::runtime(
                    "set_time requires seconds from 0 to the Timeline's duration",
                ));
            }
            handle.stage(lua, "set_time", TimelineCommand::Time(seconds as f32))
        });
        methods.add_method("set_speed", |lua, handle, speed: f64| {
            let most = f64::from(rot_scene::timeline::MAX_TIMELINE_SPEED);
            if !(0.0..=most).contains(&speed) {
                return Err(mlua::Error::runtime(format!(
                    "set_speed requires a number in 0..={most}"
                )));
            }
            handle.stage(lua, "set_speed", TimelineCommand::Speed(speed as f32))
        });
    }
}

pub(super) struct NavAgentHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
}

impl NavAgentHandle {
    /// The agent's authored settings, for a path query that copies them.
    pub(super) fn settings(
        &self,
        snapshot: &CallbackSnapshot,
    ) -> Option<rot_scene::navigation::NavAgent> {
        self.slot(snapshot).map(|slot| slot.agent.clone())
    }

    fn slot<'a>(&self, snapshot: &'a CallbackSnapshot) -> Option<&'a NavAgentSlot> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        let index = *snapshot.lookup.nav_indices.get(&self.id)?;
        Some(&snapshot.lookup.nav_agents[index])
    }

    fn stage(&self, lua: &Lua, name: &str, command: NavCommand) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        let slot = self.slot(&snapshot).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "{name} requires a NavAgent from the current Play session"
            ))
        })?;
        if matches!(command, NavCommand::Destination(_)) {
            if let Some(reason) = snapshot.lookup.protected.get(&slot.owner) {
                return Err(mlua::Error::runtime(reason.clone()));
            }
        }
        snapshot.writes_dirty.set(true);
        snapshot
            .writes
            .borrow_mut()
            .nav_commands
            .push((self.id.clone(), command));
        Ok(())
    }
}

impl UserData for NavAgentHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("speed", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| {
                snapshot
                    .nav
                    .get(&handle.id)
                    .and_then(|state| state.speed)
                    .unwrap_or(slot.agent.speed)
            }))
        });
        fields.add_field_method_get("stopping_distance", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .slot(&snapshot)
                .map(|slot| slot.agent.stopping_distance))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| slot.enabled))
        });
        fields.add_field_method_get("status", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|_| {
                snapshot
                    .nav
                    .get(&handle.id)
                    .map_or(NavStatus::Idle, |state| state.status)
                    .name()
            }))
        });
        fields.add_field_method_get("remaining_distance", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot(&snapshot).map(|slot| {
                snapshot.nav.get(&handle.id).map_or(0.0, |state| {
                    let at = snapshot.world_matrices[slot.owner].w_axis;
                    state.remaining([at.x, at.y, at.z])
                })
            }))
        });
        fields.add_field_method_get("destination", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let goal = handle
                .slot(&snapshot)
                .and_then(|_| snapshot.nav.get(&handle.id)?.destination);
            goal.map(|goal| lua.create_sequence_from(goal)).transpose()
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_destination", |lua, handle, position: Table| {
            let goal = read_physics_vec3(&position, "set_destination")?;
            handle.stage(lua, "set_destination", NavCommand::Destination(goal))
        });
        methods.add_method("stop", |lua, handle, ()| {
            handle.stage(lua, "stop", NavCommand::Stop)
        });
        methods.add_method("set_speed", |lua, handle, speed: f64| {
            if !(0.0..=f64::from(rot_scene::navigation::NavAgent::MAX_SPEED)).contains(&speed) {
                return Err(mlua::Error::runtime(format!(
                    "set_speed requires a number in 0..={}",
                    rot_scene::navigation::NavAgent::MAX_SPEED
                )));
            }
            handle.stage(lua, "set_speed", NavCommand::Speed(speed as f32))
        });
    }
}

impl CharacterControllerHandle {
    fn index_in(&self, snapshot: &CallbackSnapshot) -> Option<usize> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        snapshot.lookup.cc_indices.get(&self.id).copied()
    }
}

impl UserData for CharacterControllerHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("grounded", |lua, handle| {
            let snapshot = current_callback(lua)?;
            if handle.index_in(&snapshot).is_none() {
                return Ok(None);
            }
            if let Some(last) = snapshot
                .writes
                .borrow()
                .character_moves
                .iter()
                .rev()
                .find(|m| m.component_id == handle.id)
            {
                return Ok(Some(last.grounded));
            }
            Ok(Some(
                snapshot
                    .physics
                    .as_ref()
                    .and_then(|p| p.borrow().character_info(&handle.id))
                    .is_some_and(|info| info.grounded),
            ))
        });
        fields.add_field_method_get("is_sliding", |lua, handle| {
            let snapshot = current_callback(lua)?;
            if handle.index_in(&snapshot).is_none() {
                return Ok(None);
            }
            if let Some(last) = snapshot
                .writes
                .borrow()
                .character_moves
                .iter()
                .rev()
                .find(|m| m.component_id == handle.id)
            {
                return Ok(Some(last.is_sliding));
            }
            Ok(Some(
                snapshot
                    .physics
                    .as_ref()
                    .and_then(|p| p.borrow().character_info(&handle.id))
                    .is_some_and(|info| info.is_sliding),
            ))
        });
        fields.add_field_method_get("radius", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|idx| snapshot.lookup.character_controllers[idx].radius))
        });
        fields.add_field_method_get("height", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|idx| snapshot.lookup.character_controllers[idx].height))
        });
        fields.add_field_method_get("slope_limit_degrees", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|idx| snapshot.lookup.character_controllers[idx].slope_limit_degrees))
        });
        fields.add_field_method_get("step_height", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|idx| snapshot.lookup.character_controllers[idx].step_height))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .index_in(&snapshot)
                .map(|idx| snapshot.lookup.character_controllers[idx].authored_enabled))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("drop_through", |lua, handle, seconds: Option<f64>| {
            let snapshot = current_callback(lua)?;
            handle.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime(
                    "drop_through requires a CharacterController from the current Play session",
                )
            })?;
            stage_drop(&snapshot, &handle.id, seconds)
        });
        methods.add_method("move", |lua, handle, delta_table: Table| {
            let snapshot = current_callback(lua)?;
            let idx = handle.index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime(
                    "move requires a CharacterController from the current Play session",
                )
            })?;
            let owner = snapshot.lookup.character_controllers[idx].owner;
            if let Some(reason) = snapshot.lookup.protected.get(&owner) {
                return Err(mlua::Error::runtime(reason.clone()));
            }
            let desired = read_physics_vec3(&delta_table, "character move")?;
            let Some(physics_rc) = snapshot.physics.as_ref() else {
                return Err(mlua::Error::runtime(
                    "CharacterController requires an enabled component",
                ));
            };
            let current_local = {
                let writes = snapshot.writes.borrow();
                writes
                    .cc_staged_transforms
                    .get(&owner)
                    .or_else(|| writes.transforms.get(&owner))
                    .cloned()
                    .unwrap_or_else(|| snapshot.transforms[owner].clone())
            };
            let (world_pos, world_rot, parent_inv) = match snapshot.lookup.parents[owner] {
                None => {
                    let [rx, ry, rz] = current_local.rotation.map(f64::from);
                    let q = DQuat::from_euler(EulerRot::ZYX, rz, ry, rx).normalize();
                    (current_local.translation.map(f64::from), q.to_array(), None)
                }
                Some(parent) => {
                    let parent_mat = snapshot.world_matrices[parent];
                    let parent_rot = snapshot.world_rotations[parent].normalize();
                    let local_pos =
                        glam::DVec3::from_array(current_local.translation.map(f64::from));
                    let [rx, ry, rz] = current_local.rotation.map(f64::from);
                    let local_q = DQuat::from_euler(EulerRot::ZYX, rz, ry, rx).normalize();
                    let world_pos = parent_mat.transform_point3(local_pos).to_array();
                    let world_q = (parent_rot * local_q).normalize();
                    (world_pos, world_q.to_array(), Some(parent_mat.inverse()))
                }
            };
            let result = physics_rc
                .borrow()
                .move_character(&handle.id, world_pos, world_rot, desired, snapshot.fixed_dt)
                .map_err(mlua::Error::runtime)?;

            let next_local_tr = match parent_inv {
                None => result.next_world_translation.map(|v| v as f32),
                Some(inv) => inv
                    .transform_point3(glam::DVec3::from_array(result.next_world_translation))
                    .as_vec3()
                    .to_array(),
            };
            let mut next_pose = current_local;
            next_pose.translation = next_local_tr;
            next_pose
                .validate()
                .map_err(|e| mlua::Error::runtime(e.to_string()))?;

            snapshot.writes_dirty.set(true);
            snapshot.transforms_dirty.set(true);
            let cursor = snapshot.current_cursor();
            {
                let mut writes = snapshot.writes.borrow_mut();
                writes.cc_staged_transforms.insert(owner, next_pose.clone());
                if snapshot.batch_state.is_some() && snapshot.batch_override_depth.get() == 0 {
                    writes.transform_log.push((cursor, owner, next_pose));
                } else {
                    writes.transforms.insert(owner, next_pose);
                }
                writes.character_moves.push(CharacterMoveWrite {
                    component_id: handle.id.clone(),
                    world_translation: result.next_world_translation,
                    world_rotation: world_rot,
                    grounded: result.grounded,
                    is_sliding: result.is_sliding,
                    collisions: result.collisions,
                });
            }

            let out = lua.create_table_with_capacity(0, 4)?;
            out.raw_set(
                "translation",
                lua.create_sequence_from(result.delta.map(f64::from))?,
            )?;
            out.raw_set("grounded", result.grounded)?;
            out.raw_set("sliding", result.is_sliding)?;
            let hits = lua.create_table_with_capacity(result.hit_owners.len(), 0)?;
            for (pos, &hit_owner) in result.hit_owners.iter().enumerate() {
                if let Some(obj) = snapshot.lookup.scene.objects.get(hit_owner) {
                    let h = lua.create_userdata(ObjectHandle {
                        session: Rc::downgrade(&snapshot.lookup.session),
                        id: obj.id.clone(),
                    })?;
                    hits.raw_set((pos + 1) as i64, h)?;
                }
            }
            out.raw_set("hits", hits)?;
            Ok(out)
        });
    }
}

struct AnimatorHandle {
    session: Weak<ObjectSession>,
    id: String,
}

impl AnimatorHandle {
    fn slot_index_in(&self, snapshot: &CallbackSnapshot) -> Option<usize> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        snapshot.lookup.animator_indices.get(&self.id).copied()
    }

    fn active_index_in(&self, snapshot: &CallbackSnapshot) -> mlua::Result<usize> {
        let _ = self.slot_index_in(snapshot).ok_or_else(|| {
            mlua::Error::runtime("Animator handle is no longer valid in this Play session")
        })?;
        snapshot
            .animations
            .iter()
            .position(|anim| anim.component_id == self.id)
            .ok_or_else(|| {
                mlua::Error::runtime(format!("Animator {:?} is disabled or inactive", self.id))
            })
    }

    fn effective_state<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
        anim_idx: usize,
    ) -> std::borrow::Cow<'a, RuntimeAnimatorState> {
        let writes = snapshot.writes.borrow();
        if !writes
            .animator_writes
            .iter()
            .any(|write| animator_write_index(write) == anim_idx)
        {
            return std::borrow::Cow::Borrowed(&snapshot.animator_states[anim_idx]);
        }
        let resolved = &snapshot.animations[anim_idx];
        let mut state = snapshot.animator_states[anim_idx].clone();
        let mut params_dirty = false;
        let mut explicit_play = false;
        for write in &writes.animator_writes {
            if animator_write_index(write) == anim_idx {
                let (p, played) = apply_animator_write(resolved, &mut state, write);
                params_dirty |= p;
                explicit_play |= played;
            }
        }
        if params_dirty && !explicit_play {
            if let ResolvedAnimatorMode::StateMachine(sm) = &resolved.mode {
                evaluate_transitions(sm, &mut state);
            }
        }
        std::borrow::Cow::Owned(state)
    }

    fn param_info<'a>(
        resolved: &'a ResolvedComponentAnimation,
        name: &str,
    ) -> mlua::Result<(
        &'a super::animator::ResolvedStateMachine,
        usize,
        RuntimeParamValue,
    )> {
        let ResolvedAnimatorMode::StateMachine(sm) = &resolved.mode else {
            return Err(mlua::Error::runtime(format!(
                "Animator {:?} has no state machine configured",
                resolved.component_id
            )));
        };
        let &param_idx = sm.param_indices.get(name).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "Animator {:?} has no parameter {:?}",
                resolved.component_id, name
            ))
        })?;
        Ok((sm, param_idx, sm.param_defaults[param_idx]))
    }
}

fn animator_write_index(write: &AnimatorWrite) -> usize {
    write.animator_index()
}

impl UserData for AnimatorHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        let state_getter = |lua: &Lua, handle: &Self| {
            let snapshot = current_callback(lua)?;
            if handle.slot_index_in(&snapshot).is_none() {
                return Ok(None);
            }
            let Some(anim_idx) = snapshot
                .animations
                .iter()
                .position(|anim| anim.component_id == handle.id)
            else {
                return Ok(None);
            };
            let resolved = &snapshot.animations[anim_idx];
            match &resolved.mode {
                ResolvedAnimatorMode::SingleClip { .. } => Ok(None),
                ResolvedAnimatorMode::StateMachine(sm) => {
                    let st = handle.effective_state(&snapshot, anim_idx);
                    Ok(Some(sm.states[st.current_state].name.clone()))
                }
            }
        };
        fields.add_field_method_get("state", state_getter);
        fields.add_field_method_get("current_state", state_getter);
        fields.add_field_method_get("normalized_time", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(anim_idx) = handle.slot_index_in(&snapshot).and_then(|_| {
                snapshot
                    .animations
                    .iter()
                    .position(|a| a.component_id == handle.id)
            }) else {
                return Ok(None);
            };
            let st = handle.effective_state(&snapshot, anim_idx);
            Ok(Some(st.normalized_time(&snapshot.animations[anim_idx])))
        });
        fields.add_field_method_get("is_transitioning", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(anim_idx) = handle.slot_index_in(&snapshot).and_then(|_| {
                snapshot
                    .animations
                    .iter()
                    .position(|a| a.component_id == handle.id)
            }) else {
                return Ok(None);
            };
            let st = handle.effective_state(&snapshot, anim_idx);
            Ok(Some(st.blend.is_some()))
        });
        fields.add_field_method_get("speed", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(anim_idx) = handle.slot_index_in(&snapshot).and_then(|_| {
                snapshot
                    .animations
                    .iter()
                    .position(|a| a.component_id == handle.id)
            }) else {
                return Ok(None);
            };
            let st = handle.effective_state(&snapshot, anim_idx);
            Ok(Some(st.playback_speed as f32))
        });
        fields.add_field_method_set("speed", |lua, handle, value: f64| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let speed = value as f32;
            if !rot_scene::component_scene::valid_animator_playback_speed(speed) {
                return Err(mlua::Error::runtime(
                    "Animator speed must be finite and positive",
                ));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetSpeed {
                    animator_index: anim_idx,
                    speed: f64::from(speed),
                });
            Ok(())
        });
        fields.add_field_method_get("root_motion", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(anim_idx) = handle.slot_index_in(&snapshot).and_then(|_| {
                snapshot
                    .animations
                    .iter()
                    .position(|a| a.component_id == handle.id)
            }) else {
                return Ok(None);
            };
            Ok(Some(
                handle.effective_state(&snapshot, anim_idx).root_motion,
            ))
        });
        fields.add_field_method_set("root_motion", |lua, handle, enabled: bool| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            if enabled && snapshot.animations[anim_idx].root_motion.is_none() {
                return Err(mlua::Error::runtime(format!(
                    "Animator {:?} has no Root Motion node; choose one in its Inspector first",
                    handle.id
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetRootMotion {
                    animator_index: anim_idx,
                    enabled,
                });
            Ok(())
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.slot_index_in(&snapshot).map(|idx| {
                let staged = snapshot
                    .writes
                    .borrow()
                    .animators_enabled
                    .get(&handle.id)
                    .copied();
                staged.unwrap_or(snapshot.lookup.animators[idx].authored_enabled)
            }))
        });
        // Off, the Animator stops posing at the commit and its bones are
        // free for physics and scripts; on, it starts again from its start.
        fields.add_field_method_set("enabled", |lua, handle, enabled: bool| {
            let snapshot = current_callback(lua)?;
            let idx = handle.slot_index_in(&snapshot).ok_or_else(|| {
                mlua::Error::runtime("Animator handle is no longer valid in this Play session")
            })?;
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            if !enabled {
                writes.animators_from_pose.remove(&handle.id);
            }
            if enabled == snapshot.lookup.animators[idx].authored_enabled {
                writes.animators_enabled.remove(&handle.id);
            } else {
                writes.animators_enabled.insert(handle.id.clone(), enabled);
            }
            Ok(())
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("state_weight", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let Some(anim_idx) = handle.slot_index_in(&snapshot).and_then(|_| {
                snapshot
                    .animations
                    .iter()
                    .position(|a| a.component_id == handle.id)
            }) else {
                return Ok(0.0);
            };
            let resolved = &snapshot.animations[anim_idx];
            let ResolvedAnimatorMode::StateMachine(sm) = &resolved.mode else {
                return Ok(0.0);
            };
            let name = name.to_str()?;
            let &state_index = sm.state_indices.get(name.as_ref()).ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "Animator {:?} has no state {:?}",
                    resolved.component_id,
                    name.as_ref()
                ))
            })?;
            Ok(handle
                .effective_state(&snapshot, anim_idx)
                .weight(state_index))
        });
        methods.add_method("get_bool", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Bool(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not a Bool",
                    name.as_ref()
                )));
            }
            let st = handle.effective_state(&snapshot, anim_idx);
            let RuntimeParamValue::Bool(val) = st.params[pid] else {
                unreachable!();
            };
            Ok(val)
        });
        methods.add_method("set_bool", |lua, handle, (name, val): (LuaString, bool)| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Bool(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not a Bool",
                    name.as_ref()
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetBool {
                    animator_index: anim_idx,
                    param_index: pid,
                    value: val,
                });
            Ok(())
        });
        methods.add_method("get_float", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Float(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not a Float",
                    name.as_ref()
                )));
            }
            let st = handle.effective_state(&snapshot, anim_idx);
            let RuntimeParamValue::Float(val) = st.params[pid] else {
                unreachable!();
            };
            Ok(val)
        });
        methods.add_method("set_float", |lua, handle, (name, val): (LuaString, f64)| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Float(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not a Float",
                    name.as_ref()
                )));
            }
            let val = val as f32;
            if !val.is_finite() {
                return Err(mlua::Error::runtime(
                    "Animator float parameter value must be finite",
                ));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetFloat {
                    animator_index: anim_idx,
                    param_index: pid,
                    value: val,
                });
            Ok(())
        });
        methods.add_method("get_int", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Int(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not an Int",
                    name.as_ref()
                )));
            }
            let st = handle.effective_state(&snapshot, anim_idx);
            let RuntimeParamValue::Int(val) = st.params[pid] else {
                unreachable!();
            };
            Ok(val)
        });
        methods.add_method("set_int", |lua, handle, (name, val): (LuaString, i32)| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Int(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not an Int",
                    name.as_ref()
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetInt {
                    animator_index: anim_idx,
                    param_index: pid,
                    value: val,
                });
            Ok(())
        });
        methods.add_method("set_trigger", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Trigger(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not a Trigger",
                    name.as_ref()
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetTrigger {
                    animator_index: anim_idx,
                    param_index: pid,
                    active: true,
                });
            Ok(())
        });
        methods.add_method("reset_trigger", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let anim_idx = handle.active_index_in(&snapshot)?;
            let resolved = &snapshot.animations[anim_idx];
            let name = name.to_str()?;
            let (_, pid, default) = AnimatorHandle::param_info(resolved, name.as_ref())?;
            if !matches!(default, RuntimeParamValue::Trigger(_)) {
                return Err(mlua::Error::runtime(format!(
                    "Animator parameter {:?} is not a Trigger",
                    name.as_ref()
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .animator_writes
                .push(AnimatorWrite::SetTrigger {
                    animator_index: anim_idx,
                    param_index: pid,
                    active: false,
                });
            Ok(())
        });
        methods.add_method(
            "play",
            |lua, handle, (state_name, crossfade): (LuaString, Option<f64>)| {
                let snapshot = current_callback(lua)?;
                let anim_idx = handle.active_index_in(&snapshot)?;
                let resolved = &snapshot.animations[anim_idx];
                let ResolvedAnimatorMode::StateMachine(sm) = &resolved.mode else {
                    return Err(mlua::Error::runtime(format!(
                        "Animator {:?} has no state machine configured",
                        resolved.component_id
                    )));
                };
                let state_name = state_name.to_str()?;
                let &state_index = sm.state_indices.get(state_name.as_ref()).ok_or_else(|| {
                    mlua::Error::runtime(format!(
                        "Animator {:?} has no state {:?}",
                        resolved.component_id,
                        state_name.as_ref()
                    ))
                })?;
                let crossfade = crossfade.unwrap_or(0.0);
                if !crossfade.is_finite()
                    || !(0.0..=f64::from(rot_scene::MAX_TRANSITION_DURATION_SECS))
                        .contains(&crossfade)
                {
                    return Err(mlua::Error::runtime(format!(
                        "Animator crossfade must be in 0..={} seconds",
                        rot_scene::MAX_TRANSITION_DURATION_SECS
                    )));
                }
                snapshot.writes_dirty.set(true);
                snapshot
                    .writes
                    .borrow_mut()
                    .animator_writes
                    .push(AnimatorWrite::Play {
                        animator_index: anim_idx,
                        state_index,
                        crossfade,
                    });
                Ok(())
            },
        );
        animator_pose::add_methods(methods);
        animator_loose::add_methods(methods);
    }
}

fn check_physics_query_budget(snapshot: &CallbackSnapshot) -> mlua::Result<()> {
    let count = snapshot.physics_queries.get();
    if snapshot.shares.used(Limit::Queries, count) >= MAX_PHYSICS_QUERIES_PER_TICK {
        return Err(mlua::Error::runtime(format!(
            "physics queries exceeded per-tick budget ({MAX_PHYSICS_QUERIES_PER_TICK})"
        )));
    }
    snapshot.shares.note(Limit::Queries, 1);
    snapshot.physics_queries.set(count + 1);
    Ok(())
}

fn layer_mask(snapshot: &CallbackSnapshot, names: Table) -> mlua::Result<u32> {
    let mut mask = 0;
    let mut count = 0;
    let len = names.raw_len();
    for pair in names.pairs::<Value, Value>() {
        let (index, name) = pair?;
        if !matches!(index, Value::Integer(index) if index >= 1 && index as usize <= len) {
            return Err(mlua::Error::runtime("layer names must be a sequence"));
        }
        let Value::String(name) = name else {
            return Err(mlua::Error::runtime("layer names must be strings"));
        };
        let name = name.to_str()?;
        let slot = snapshot
            .scene
            .physics_settings()
            .layer_by_name(&name)
            .ok_or_else(|| {
                mlua::Error::runtime(format!("unknown collision layer {:?}", name.as_ref()))
            })?;
        mask |= 1 << slot;
        count += 1;
    }
    if count != len {
        return Err(mlua::Error::runtime("layer names must be a sequence"));
    }
    Ok(mask)
}

fn query_layers(snapshot: &CallbackSnapshot, options: Option<&Table>) -> mlua::Result<Option<u32>> {
    let Some(options) = options else {
        return Ok(None);
    };
    match options.raw_get("layers")? {
        Value::Nil => Ok(None),
        layers => read_layers(snapshot, layers)?.map(Some).ok_or_else(|| {
            mlua::Error::runtime("options.layers requires layer names or a 32-bit layer mask")
        }),
    }
}

/// Layer names or a mask as a script passes them; none for any other value.
fn read_layers(snapshot: &CallbackSnapshot, layers: Value) -> mlua::Result<Option<u32>> {
    match layers {
        Value::Table(names) => layer_mask(snapshot, names).map(Some),
        Value::Integer(mask) => Ok(u32::try_from(mask).ok()),
        _ => Ok(None),
    }
}

fn parse_query_options(
    snapshot: &CallbackSnapshot,
    options: Option<&Table>,
) -> mlua::Result<(PhysicsQueryFilter, bool)> {
    let mut include_sensors = false;
    let mut exclude_self = true;
    let mut explicit_exclude: Option<usize> = None;
    let mut solid = true;
    if let Some(opts) = options {
        if let Value::Boolean(b) = opts.raw_get::<Value>("include_sensors")? {
            include_sensors = b;
        }
        if let Value::Boolean(b) = opts.raw_get::<Value>("exclude_self")? {
            exclude_self = b;
        }
        if let Value::Boolean(b) = opts.raw_get::<Value>("solid")? {
            solid = b;
        }
        match opts.raw_get::<Value>("exclude")? {
            Value::Nil => {}
            Value::UserData(ud) => {
                let obj = ud.borrow::<ObjectHandle>()?;
                explicit_exclude = obj.index_in(snapshot);
            }
            Value::String(s) => {
                if let Ok(key) = s.to_str() {
                    explicit_exclude = snapshot.lookup.ids.get(key.as_ref()).copied();
                }
            }
            _ => {
                return Err(mlua::Error::runtime(
                    "options.exclude must be an ObjectHandle or ID",
                ))
            }
        }
    }
    let exclude_owner = explicit_exclude.or_else(|| {
        if exclude_self {
            snapshot
                .lookup
                .ids
                .get(&snapshot.active_slot().owner_id)
                .copied()
        } else {
            None
        }
    });
    Ok((
        PhysicsQueryFilter {
            include_sensors,
            exclude_owner,
            layers: query_layers(snapshot, options)?,
        },
        solid,
    ))
}

fn hit_to_lua(lua: &Lua, snapshot: &CallbackSnapshot, hit: PhysicsHit) -> mlua::Result<Table> {
    let tbl = lua.create_table_with_capacity(0, 6)?;
    let obj_id = &snapshot.lookup.scene.objects[hit.owner_index].id;
    let handle = lua.create_userdata(ObjectHandle {
        session: Rc::downgrade(&snapshot.lookup.session),
        id: obj_id.clone(),
    })?;
    tbl.raw_set("object", handle)?;
    tbl.raw_set("object_id", obj_id.as_str())?;
    tbl.raw_set("distance", hit.distance)?;
    tbl.raw_set("point", lua.create_sequence_from(hit.point)?)?;
    tbl.raw_set("normal", lua.create_sequence_from(hit.normal)?)?;
    tbl.raw_set("is_sensor", hit.is_sensor)?;
    Ok(tbl)
}

fn raycast_lua(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    origin: &Table,
    direction: &Table,
    max_distance: f64,
    options: Option<&Table>,
) -> mlua::Result<Option<Table>> {
    check_physics_query_budget(snapshot)?;
    let origin = read_physics_vec3(origin, "raycast origin")?;
    let direction = read_physics_vec3(direction, "raycast direction")?;
    let (query, solid) = parse_query_options(snapshot, options)?;
    let Some(physics_rc) = snapshot.physics.as_ref() else {
        return Ok(None);
    };
    let hit = physics_rc
        .borrow()
        .raycast(origin, direction, max_distance, query, solid)
        .map_err(mlua::Error::runtime)?;
    hit.map(|h| hit_to_lua(lua, snapshot, h)).transpose()
}

fn shapecast_lua(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    shape: &Table,
    origin: &Table,
    direction: &Table,
    max_distance: f64,
    options: Option<&Table>,
) -> mlua::Result<Option<Table>> {
    check_physics_query_budget(snapshot)?;
    let origin = read_physics_vec3(origin, "shapecast origin")?;
    let direction = read_physics_vec3(direction, "shapecast direction")?;
    let spec = read_query_shape(shape, "shapecast")?;
    let (query, _) = parse_query_options(snapshot, options)?;
    let Some(physics_rc) = snapshot.physics.as_ref() else {
        return Ok(None);
    };
    let hit = physics_rc
        .borrow()
        .shapecast(spec, origin, direction, max_distance, query)
        .map_err(mlua::Error::runtime)?;
    hit.map(|h| hit_to_lua(lua, snapshot, h)).transpose()
}

/// A `{type = "sphere" | "box" | "capsule", ...}` query shape table, for
/// the call `what` names in errors.
fn read_query_shape(shape: &Table, what: &str) -> mlua::Result<CastShapeSpec> {
    let kind: LuaString = shape
        .raw_get("type")
        .map_err(|_| mlua::Error::runtime(format!("{what} shape requires a 'type' field")))?;
    let rotation = || match shape.raw_get::<Value>("rotation")? {
        Value::Nil => Ok([0.0; 3]),
        Value::Table(rot) => read_physics_vec3(&rot, "rotation"),
        _ => Err(mlua::Error::runtime(format!(
            "{what} rotation must be {{rx, ry, rz}}"
        ))),
    };
    Ok(match kind.to_str()?.as_ref() {
        "sphere" => CastShapeSpec::Sphere {
            radius: shape.raw_get("radius")?,
        },
        "box" => {
            let ext: Table = shape.raw_get("half_extents")?;
            CastShapeSpec::Box {
                half_extents: read_physics_vec3(&ext, "half_extents")?,
                rotation: rotation()?,
            }
        }
        "capsule" => {
            let r: f64 = shape.raw_get("radius")?;
            let half_height = match shape.raw_get::<Value>("half_height")? {
                Value::Number(v) => v,
                Value::Integer(v) => v as f64,
                Value::Nil => {
                    let h: f64 = shape.raw_get("height")?;
                    ((h - 2.0 * r) * 0.5).max(0.0)
                }
                _ => {
                    return Err(mlua::Error::runtime(
                        "capsule requires half_height or height",
                    ))
                }
            };
            CastShapeSpec::Capsule {
                radius: r,
                half_height,
                rotation: rotation()?,
            }
        }
        other => {
            return Err(mlua::Error::runtime(format!(
                "unsupported {what} shape type {other:?}"
            )));
        }
    })
}

fn read_unit_channel(value: Value, name: &str) -> mlua::Result<f32> {
    let n = match value {
        Value::Number(n) => n,
        Value::Integer(n) => n as f64,
        _ => return Err(mlua::Error::runtime(format!("{name} requires numbers"))),
    };
    if !n.is_finite() || !(0.0..=1.0).contains(&n) {
        return Err(mlua::Error::runtime(format!(
            "{name} channels must be finite within 0..=1"
        )));
    }
    Ok(n as f32)
}

fn read_color3(table: &Table) -> mlua::Result<[f32; 3]> {
    if table.raw_len() != 3 {
        return Err(mlua::Error::runtime("color requires 3 numbers {r, g, b}"));
    }
    Ok([
        read_unit_channel(table.raw_get(1i64)?, "color")?,
        read_unit_channel(table.raw_get(2i64)?, "color")?,
        read_unit_channel(table.raw_get(3i64)?, "color")?,
    ])
}

fn read_color4(table: &Table, default_alpha: f32) -> mlua::Result<[f32; 4]> {
    let len = table.raw_len();
    if len != 3 && len != 4 {
        return Err(mlua::Error::runtime(
            "tint requires 3 or 4 numbers {r, g, b[, a]}",
        ));
    }
    let a = if len == 4 {
        read_unit_channel(table.raw_get(4i64)?, "tint")?
    } else {
        default_alpha
    };
    Ok([
        read_unit_channel(table.raw_get(1i64)?, "tint")?,
        read_unit_channel(table.raw_get(2i64)?, "tint")?,
        read_unit_channel(table.raw_get(3i64)?, "tint")?,
        a,
    ])
}

pub(super) fn spawn_object(
    lua: &Lua,
    (template, pose, parent): (AnyUserData, Table, Option<AnyUserData>),
) -> mlua::Result<AnyUserData> {
    if let Ok(prefab) = template.borrow::<PrefabHandle>() {
        let pose = read_transform(&pose)?;
        return spawn_group(lua, &prefab.session, &prefab.asset, pose, parent, "prefab");
    }
    let snapshot = current_callback(lua)?;
    let session = &snapshot.lookup.session;
    let parent = checked_parent(&snapshot, parent.as_ref())?;
    let binding_id = snapshot.active_binding_id().to_owned();
    let pose = read_transform(&pose)?;
    let mut topology = snapshot.topology.borrow_mut();
    let (for_others, remaining) = snapshot.spawn_room(&topology);
    let template = template.borrow::<ObjectHandle>()?;
    let index = template
        .index_in(&snapshot)
        .and_then(|_| session.template_index(&template.id))
        .ok_or_else(|| {
            mlua::Error::runtime(
                "spawn requires an authored template from the current Play session",
            )
        })?;
    let objects = session
        .spawn(index, pose, parent.as_deref(), remaining)
        .map_err(mlua::Error::runtime)?;
    let id = objects[0].id.clone();
    topology.spawn(objects, for_others);
    finish_spawn(lua, &snapshot, &mut topology, binding_id, id)
}

/// `host.load_additive(scene, [pose, [parent]])`: queue the scene a Script
/// property names, baked into this scene as a group, and return its root.
pub(super) fn load_additive(
    lua: &Lua,
    (scene, pose, parent): (AnyUserData, Option<Table>, Option<AnyUserData>),
) -> mlua::Result<AnyUserData> {
    let scene = scene
        .borrow::<SceneHandle>()
        .map_err(|_| mlua::Error::runtime("load_additive requires a scene reference property"))?;
    let pose = pose
        .as_ref()
        .map(read_transform)
        .transpose()?
        .unwrap_or_default();
    spawn_group(lua, &scene.session, &scene.asset, pose, parent, "scene").map_err(|error| {
        if error.to_string().contains("is unavailable") {
            mlua::Error::runtime(format!(
                "Scene {} is not part of this game: only scenes a Script property names when Play starts can be loaded",
                scene.file
            ))
        } else {
            error
        }
    })
}

fn checked_parent(
    snapshot: &CallbackSnapshot,
    parent: Option<&AnyUserData>,
) -> mlua::Result<Option<String>> {
    let Some(parent) = parent else {
        return Ok(None);
    };
    let parent = parent.borrow::<ObjectHandle>()?;
    let topology = snapshot.topology.borrow();
    if !snapshot.owns(&parent.session)
        || (!snapshot.lookup.ids.contains_key(&parent.id) && !topology.is_pending(&parent.id))
    {
        return Err(mlua::Error::runtime(
            "spawn parent must be a live or pending object from the current Play session",
        ));
    }
    Ok(Some(parent.id.clone()))
}

/// Queue one baked group (a prefab or a scene) and return its root object.
fn spawn_group(
    lua: &Lua,
    owner: &Weak<ObjectSession>,
    asset: &str,
    pose: Transform,
    parent: Option<AnyUserData>,
    noun: &str,
) -> mlua::Result<AnyUserData> {
    let snapshot = current_callback(lua)?;
    let session = &snapshot.lookup.session;
    if !snapshot.owns(owner) {
        return Err(mlua::Error::runtime(format!(
            "spawn requires a {noun} from the current Play session"
        )));
    }
    let parent = checked_parent(&snapshot, parent.as_ref())?;
    let binding_id = snapshot.active_binding_id().to_owned();
    let mut topology = snapshot.topology.borrow_mut();
    let (for_others, remaining) = snapshot.spawn_room(&topology);
    let instance = session
        .spawn_prefab(asset, pose, parent.as_deref(), remaining)
        .map_err(mlua::Error::runtime)?;
    let id = instance.objects[0].id.clone();
    topology.spawn_prefab(instance, for_others);
    finish_spawn(lua, &snapshot, &mut topology, binding_id, id)
}

fn finish_spawn(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    topology: &mut TopologyEdits,
    binding_id: String,
    id: String,
) -> mlua::Result<AnyUserData> {
    let handle = lua.create_userdata(ObjectHandle {
        session: Rc::downgrade(&snapshot.lookup.session),
        id,
    })?;
    snapshot.topology_dirty.set(true);
    topology.attribute(&binding_id);
    Ok(handle)
}

fn destroy_object(lua: &Lua, object: AnyUserData) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let object = object.borrow::<ObjectHandle>()?;
    let mut topology = snapshot.topology.borrow_mut();
    let live = object.index_in(&snapshot).is_some();
    let pending = snapshot.owns(&object.session) && topology.is_pending(&object.id);
    if !live && !pending {
        return Err(mlua::Error::runtime(
            "destroy requires a live or pending object from the current Play session",
        ));
    }
    crate::net_spawn::stage_destroy(&snapshot, &object.id)?;
    snapshot.topology_dirty.set(true);
    topology.destroy(&object.id);
    Ok(())
}

pub(super) fn build_props_table(
    lua: &Lua,
    cache: &ComponentEngineCache,
    properties: &BTreeMap<String, PropertyValue>,
    defaults: Option<&super::script_properties::Defaults>,
    session: &Rc<ObjectSession>,
) -> mlua::Result<Table> {
    let size = defaults.map_or(properties.len(), |defaults| defaults.values.len());
    if size == 0 {
        return Ok(cache.empty_props.clone());
    }
    let table = lua.create_table_with_capacity(0, size)?;
    let hints = defaults.map(|defaults| &defaults.hints);
    for (name, default) in defaults.map_or(properties, |defaults| &defaults.values) {
        let hint = hints.and_then(|hints| hints.get(name));
        let fitted = super::script_properties::fitted_property(properties.get(name), default, hint);
        let value = script_value(lua, fitted.as_deref().unwrap_or(default), session)?;
        table.raw_set(name.as_str(), value)?;
    }
    Ok(table)
}

/// A property value as a script reads it: references as handles, and a
/// group as a table of its fields read the same way.
fn script_value(
    lua: &Lua,
    value: &PropertyValue,
    session: &Rc<ObjectSession>,
) -> mlua::Result<Value> {
    Ok(match value {
        PropertyValue::Group(fields) => {
            let table = lua.create_table_with_capacity(0, fields.len())?;
            for (name, field) in fields {
                table.raw_set(name.as_str(), script_value(lua, field, session)?)?;
            }
            Value::Table(table)
        }
        PropertyValue::ObjectRef(Some(id)) => {
            Value::UserData(lua.create_userdata(ObjectHandle {
                session: Rc::downgrade(session),
                id: id.clone(),
            })?)
        }
        PropertyValue::PrefabRef(Some(asset)) => {
            Value::UserData(lua.create_userdata(PrefabHandle {
                session: Rc::downgrade(session),
                asset: asset.clone(),
            })?)
        }
        PropertyValue::SceneRef(Some(file)) => {
            Value::UserData(lua.create_userdata(SceneHandle {
                session: Rc::downgrade(session),
                asset: rot_scene::component_scene::scene_part_key(file),
                file: file.clone(),
            })?)
        }
        PropertyValue::SoundRef(sound) if sound.asset_id.is_none() => Value::Nil,
        PropertyValue::ObjectList(entries)
        | PropertyValue::AssetList(entries)
        | PropertyValue::PrefabList(entries)
        | PropertyValue::SceneList(entries) => {
            Value::Table(reference_list_table(lua, value, entries, session)?)
        }
        _ => property_value(lua, value)?,
    })
}

/// A list of references as Lua sees it: an array with an Object, prefab or
/// scene handle, or an asset ID, per assigned entry and `false` per empty
/// one, so the array keeps its length.
fn reference_list_table(
    lua: &Lua,
    kind: &PropertyValue,
    entries: &[Option<String>],
    session: &Rc<ObjectSession>,
) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(entries.len(), 0)?;
    for (index, entry) in entries.iter().enumerate() {
        let value = match (kind, entry) {
            (_, None) => Value::Boolean(false),
            (PropertyValue::ObjectList(_), Some(id)) => {
                Value::UserData(lua.create_userdata(ObjectHandle {
                    session: Rc::downgrade(session),
                    id: id.clone(),
                })?)
            }
            (PropertyValue::PrefabList(_), Some(asset)) => {
                Value::UserData(lua.create_userdata(PrefabHandle {
                    session: Rc::downgrade(session),
                    asset: asset.clone(),
                })?)
            }
            (PropertyValue::SceneList(_), Some(file)) => {
                Value::UserData(lua.create_userdata(SceneHandle {
                    session: Rc::downgrade(session),
                    asset: rot_scene::component_scene::scene_part_key(file),
                    file: file.clone(),
                })?)
            }
            (_, Some(id)) => Value::String(lua.create_string(id)?),
        };
        table.raw_set(index + 1, value)?;
    }
    Ok(table)
}

pub(super) struct PrefabHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) asset: String,
}
impl UserData for PrefabHandle {}

/// A scene named by a Script property: the key its baked group has in
/// `runtime_prefabs`.
pub(super) struct SceneHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) asset: String,
    pub(super) file: String,
}
impl UserData for SceneHandle {}

impl Engine {
    pub(super) fn component_module(
        &self,
        module: &Table,
        properties: &BTreeMap<String, PropertyValue>,
        kinematic: bool,
        session: &Rc<ObjectSession>,
    ) -> Result<Option<Module>, Diagnostic> {
        let parse = || -> mlua::Result<Option<Module>> {
            if !matches!(module.raw_get::<Value>("update")?, Value::Nil) {
                return Ok(None);
            }
            let start: Option<Function> = module.raw_get("on_start")?;
            let on_enable: Option<Function> = module.raw_get("on_enable")?;
            let on_disable: Option<Function> = module.raw_get("on_disable")?;
            let on_destroy: Option<Function> = module.raw_get("on_destroy")?;
            let update: Option<Function> = module.raw_get("on_update")?;
            let click: Option<Function> = module.raw_get("on_click")?;
            let value_changed: Option<Function> = module.raw_get("on_value_changed")?;
            let submit: Option<Function> = module.raw_get("on_submit")?;
            let on_collision_enter: Option<Function> = module.raw_get("on_collision_enter")?;
            let on_collision_exit: Option<Function> = module.raw_get("on_collision_exit")?;
            let on_trigger_enter: Option<Function> = module.raw_get("on_trigger_enter")?;
            let on_trigger_exit: Option<Function> = module.raw_get("on_trigger_exit")?;
            let on_animation_event: Option<Function> = module.raw_get("on_animation_event")?;
            let on_net_message: Option<Function> = module.raw_get("on_net_message")?;
            let on_input_device_changed: Option<Function> =
                module.raw_get("on_input_device_changed")?;
            let on_particle_hit: Option<Function> = module.raw_get("on_particle_hit")?;
            let on_joint_break: Option<Function> = module.raw_get("on_joint_break")?;
            let on_break: Option<Function> = module.raw_get("on_break")?;
            let on_late_update: Option<Function> = module.raw_get("on_late_update")?;
            let on_carry: Option<Function> = module.raw_get("on_carry")?;
            let on_save: Option<Function> = module.raw_get("on_save")?;
            let on_load: Option<Function> = module.raw_get("on_load")?;
            let on_save_edited: Option<Function> = module.raw_get("on_save_edited")?;
            let on_beat: Option<Function> = module.raw_get("on_beat")?;
            let on_nav_changed: Option<Function> = module.raw_get("on_nav_changed")?;
            let predicts = module.raw_get::<Option<Function>>("on_predict")?.is_some();
            let functions = script_calls::offered_functions(&self.lua, module)?;
            if start.is_none()
                && on_enable.is_none()
                && on_disable.is_none()
                && on_destroy.is_none()
                && update.is_none()
                && click.is_none()
                && value_changed.is_none()
                && submit.is_none()
                && on_collision_enter.is_none()
                && on_collision_exit.is_none()
                && on_trigger_enter.is_none()
                && on_trigger_exit.is_none()
                && on_animation_event.is_none()
                && on_net_message.is_none()
                && on_input_device_changed.is_none()
                && on_particle_hit.is_none()
                && on_joint_break.is_none()
                && on_break.is_none()
                && on_late_update.is_none()
                && on_carry.is_none()
                && on_save.is_none()
                && on_load.is_none()
                && on_save_edited.is_none()
                && on_beat.is_none()
                && on_nav_changed.is_none()
                && !predicts
                && functions.is_none()
            {
                return Ok(None);
            }
            let has_sound = has_sound_cue(properties);
            let host = self
                .component_cache
                .host_table(kinematic, has_sound)
                .clone();
            let defaults = super::script_properties::defaults(module)?;
            let props = build_props_table(
                &self.lua,
                &self.component_cache,
                properties,
                defaults.as_ref(),
                session,
            )?;
            let call =
                script_calls::CallTarget::new(functions, host.clone(), props.clone(), on_save);
            if predicts {
                self.predicts.set(true);
            }
            Ok(Some(Module {
                start,
                on_enable,
                on_disable,
                on_destroy,
                started: false,
                update,
                click,
                value_changed,
                submit,
                on_collision_enter,
                on_collision_exit,
                on_trigger_enter,
                on_trigger_exit,
                on_animation_event,
                on_net_message,
                on_input_device_changed,
                on_particle_hit,
                on_joint_break,
                on_break,
                on_late_update,
                on_carry,
                on_load,
                on_save_edited,
                on_beat,
                on_nav_changed,
                predicts,
                host,
                props,
                call,
                defaults,
                last_attempt: 0,
                source_hash: String::new(),
            }))
        };
        parse().map_err(|e| self.error(e, Phase::Module, DiagnosticCode::Runtime))
    }

    /// Remember a script file's path by source id, so a message `pcall`
    /// returns names the file rather than the source id.
    pub(super) fn note_script_path(&self, id: &str, path: &str) {
        let mut paths = self.component_cache.chunk_paths.borrow_mut();
        if paths.get(id).is_none_or(|known| known != path) {
            paths.insert(id.to_owned(), path.to_owned());
        }
    }

    pub(super) fn load_component_instance(
        &mut self,
        id: &str,
        source: &BehaviorSource,
        properties: &BTreeMap<String, PropertyValue>,
        kinematic: bool,
        session: &Rc<ObjectSession>,
    ) -> Result<Option<Module>, Diagnostic> {
        self.binding_count.set(0);
        if let Some(path) = source
            .label
            .as_deref()
            .filter(|path| path.ends_with(".lua"))
        {
            self.note_script_path(id, path);
        }
        let main = self.compile_lua(id, &source.text)?;
        let environment = self
            .component_cache
            .new_environment(&self.lua)
            .map_err(|e| self.error(e, Phase::Module, DiagnosticCode::Runtime))?;
        self.install_component_require(&environment, id)?;
        main.set_environment(environment)
            .map_err(|e| self.error(e, Phase::Module, DiagnosticCode::Runtime))?;
        let result = main
            .call::<Table>(())
            .map_err(|e| self.error(e, Phase::Module, DiagnosticCode::Runtime))
            .and_then(|module| self.component_module(&module, properties, kinematic, session));
        let cleanup = self
            .lua
            .create_table()
            .and_then(|empty| main.set_environment(empty));
        if let Err(error) = cleanup {
            self.cache.remove(id);
            return Err(self.error(error, Phase::Module, DiagnosticCode::Runtime));
        }
        result
    }
}

#[derive(Clone, Copy)]
pub(super) enum Lifecycle {
    Enable,
    Disable,
    Destroy,
}

impl Module {
    pub(super) fn handles_lifecycle(&self, event: Lifecycle) -> bool {
        match event {
            Lifecycle::Enable => {
                self.on_enable.is_some() || (!self.started && self.start.is_some())
            }
            Lifecycle::Disable => self.on_disable.is_some(),
            Lifecycle::Destroy => self.on_destroy.is_some(),
        }
    }

    pub(super) fn lifecycle(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        event: Lifecycle,
    ) -> Result<Option<Transform>, Diagnostic> {
        let (handler, kind) = match event {
            Lifecycle::Enable => (self.on_enable.as_ref(), Profile::Enable),
            Lifecycle::Disable => (self.on_disable.as_ref(), Profile::Disable),
            Lifecycle::Destroy => (self.on_destroy.as_ref(), Profile::Destroy),
        };
        let mut output = handler
            .map(|callback| self.invoke_alloc(engine, callback, transform, Phase::Initialize, kind))
            .transpose()?;
        if matches!(event, Lifecycle::Enable) && !self.started {
            self.started = true;
            if let Some(callback) = &self.start {
                output = Some(self.invoke_alloc(
                    engine,
                    callback,
                    output.as_ref().unwrap_or(transform),
                    Phase::Initialize,
                    Profile::Start,
                )?);
            }
        }
        if matches!(event, Lifecycle::Enable) {
            // Other scripts may call it once its first enable and start return.
            self.call.mark_started();
        }
        Ok(output)
    }

    pub(super) fn handles_click(&self) -> bool {
        self.click.is_some()
    }

    pub(super) fn handles_value_changed(&self) -> bool {
        self.value_changed.is_some()
    }

    pub(super) fn invoke_value_changed(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        attempt: u64,
    ) -> Result<Option<Transform>, Diagnostic> {
        let Some(callback) = &self.value_changed else {
            return Ok(None);
        };
        self.last_attempt = attempt;
        self.invoke_alloc(
            engine,
            callback,
            transform,
            Phase::Update,
            Profile::ValueChanged,
        )
        .map(Some)
    }

    pub(super) fn handles_submit(&self) -> bool {
        self.submit.is_some()
    }

    pub(super) fn invoke_submit(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        attempt: u64,
    ) -> Result<Option<Transform>, Diagnostic> {
        let Some(callback) = &self.submit else {
            return Ok(None);
        };
        self.last_attempt = attempt;
        self.invoke_alloc(engine, callback, transform, Phase::Update, Profile::Submit)
            .map(Some)
    }

    pub(super) fn invoke_click(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        attempt: u64,
    ) -> Result<Option<Transform>, Diagnostic> {
        let Some(callback) = &self.click else {
            return Ok(None);
        };
        self.last_attempt = attempt;
        self.invoke_alloc(engine, callback, transform, Phase::Update, Profile::Click)
            .map(Some)
    }

    pub(super) fn invoke_animation_event(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        name: &str,
        value: Option<&rot_scene::timeline::TimelineEventValue>,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        use rot_scene::timeline::TimelineEventValue;
        let callback = self
            .on_animation_event
            .as_ref()
            .expect("checked animation callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let pose = transform_table(&engine.lua, transform)?;
            let value = match value {
                None => mlua::Value::Nil,
                Some(TimelineEventValue::Number(number)) => mlua::Value::Number(*number),
                Some(TimelineEventValue::Text(text)) => {
                    mlua::Value::String(engine.lua.create_string(text)?)
                }
            };
            engine.profile_callback(
                Profile::AnimationEvent,
                callback,
                Some(&self.source_hash),
                || callback.call::<()>((&pose, &self.props, name, &self.host, value)),
            )?;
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

    /// `on_net_message(transform, properties, message, host)`, where
    /// `message` is `{name, from, data, object}` and `object` is this
    /// script's object.
    pub(super) fn invoke_net_message(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        message: (u32, &str, &str, &serde_json::Value),
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let (from, object, name, payload) = message;
        let callback = self
            .on_net_message
            .as_ref()
            .expect("checked net message callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let lua = &engine.lua;
            let pose = transform_table(lua, transform)?;
            let table = lua.create_table_with_capacity(0, 4)?;
            table.raw_set("name", name)?;
            table.raw_set("from", from)?;
            table.raw_set("data", crate::lua_json::to_lua(lua, payload, None)?)?;
            let session = Rc::downgrade(&current_callback(lua)?.lookup.session);
            let handle = lua.create_userdata(ObjectHandle {
                session,
                id: object.to_owned(),
            })?;
            table.raw_set("object", handle)?;
            engine.profile_callback(
                Profile::NetMessage,
                callback,
                Some(&self.source_hash),
                || callback.call::<()>((&pose, &self.props, &table, &self.host)),
            )?;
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

    /// `on_particle_hit(transform, properties, hit, host)`, where `hit` is
    /// `{position, normal, object, object_id}`: the world point and surface
    /// normal of the hit and the object hit, as a handle and an ID. Both
    /// are `nil` when the object is gone.
    pub(super) fn invoke_particle_hit(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        contact: &crate::particles::Contact,
        object: Option<&str>,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self
            .on_particle_hit
            .as_ref()
            .expect("checked particle hit callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let lua = &engine.lua;
            let pose = transform_table(lua, transform)?;
            let table = lua.create_table_with_capacity(0, 4)?;
            let vector = |value: glam::Vec3| lua.create_sequence_from(value.as_dvec3().to_array());
            table.raw_set("position", vector(contact.point)?)?;
            table.raw_set("normal", vector(contact.normal)?)?;
            if let Some(object) = object {
                let session = Rc::downgrade(&current_callback(lua)?.lookup.session);
                let handle = lua.create_userdata(ObjectHandle {
                    session,
                    id: object.to_owned(),
                })?;
                table.raw_set("object", handle)?;
                table.raw_set("object_id", object)?;
            }
            engine.profile_callback(
                Profile::ParticleHit,
                callback,
                Some(&self.source_hash),
                || callback.call::<()>((&pose, &self.props, &table, &self.host)),
            )?;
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

    pub(super) fn invoke_contact_event(
        &mut self,
        engine: &Engine,
        kind: ContactEventKind,
        transform: &Transform,
        other_object_id: &str,
        contact: Option<super::physics::ContactDetails>,
        attempted_tick: u64,
    ) -> Result<Option<Transform>, Diagnostic> {
        let (callback, profile_kind) = match kind {
            ContactEventKind::CollisionEnter => {
                (self.on_collision_enter.as_ref(), Profile::CollisionEnter)
            }
            ContactEventKind::CollisionExit => {
                (self.on_collision_exit.as_ref(), Profile::CollisionExit)
            }
            ContactEventKind::TriggerEnter => {
                (self.on_trigger_enter.as_ref(), Profile::TriggerEnter)
            }
            ContactEventKind::TriggerExit => (self.on_trigger_exit.as_ref(), Profile::TriggerExit),
        };
        let Some(callback) = callback else {
            return Ok(None);
        };
        self.last_attempt = attempted_tick;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let tr = transform_table(&engine.lua, transform)?;
            let other_handle = {
                let snapshot = current_callback(&engine.lua)?;
                engine.lua.create_userdata(ObjectHandle {
                    session: Rc::downgrade(&snapshot.lookup.session),
                    id: other_object_id.to_owned(),
                })?
            };
            if kind == ContactEventKind::CollisionEnter {
                let details = contact
                    .map(|contact| -> mlua::Result<Table> {
                        let details = engine.lua.create_table_with_capacity(0, 3)?;
                        details
                            .raw_set("point", engine.lua.create_sequence_from(contact.point)?)?;
                        details
                            .raw_set("normal", engine.lua.create_sequence_from(contact.normal)?)?;
                        details.raw_set("impulse", contact.impulse)?;
                        Ok(details)
                    })
                    .transpose()?;
                engine.profile_callback(profile_kind, callback, Some(&self.source_hash), || {
                    callback.call::<()>((
                        tr.clone(),
                        &self.props,
                        other_handle,
                        &self.host,
                        details,
                    ))
                })?;
            } else {
                engine.profile_callback(profile_kind, callback, Some(&self.source_hash), || {
                    callback.call::<()>((tr.clone(), &self.props, other_handle, &self.host))
                })?;
            }
            Ok(tr)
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
            .map(Some)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }

    pub(super) fn update_fast(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        dt: f64,
        attempted_tick: u64,
    ) -> Result<Option<Transform>, Diagnostic> {
        let Some(callback) = &self.update else {
            return Ok(None);
        };
        self.last_attempt = attempted_tick;
        engine.debug_phase(Phase::Update);
        let scratch = &engine.component_cache.transform_scratch;
        scratch
            .load(transform)
            .map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        engine
            .profile_callback(Profile::Update, callback, Some(&self.source_hash), || {
                callback.call::<()>((&scratch.table, &self.props, dt, &self.host))
            })
            .map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        scratch
            .read_if_changed(transform)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }

    /// `on_late_update(transform, properties, dt, host)`; the pose when the
    /// callback changed its transform table.
    pub(super) fn late_update(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        dt: f64,
        attempted_tick: u64,
    ) -> Result<Option<Transform>, Diagnostic> {
        let Some(callback) = &self.on_late_update else {
            return Ok(None);
        };
        self.last_attempt = attempted_tick;
        engine.debug_phase(Phase::Update);
        let scratch = &engine.component_cache.transform_scratch;
        scratch
            .load(transform)
            .map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        engine
            .profile_callback(
                Profile::LateUpdate,
                callback,
                Some(&self.source_hash),
                || callback.call::<()>((&scratch.table, &self.props, dt, &self.host)),
            )
            .map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        scratch
            .read_if_changed(transform)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }

    fn invoke_alloc(
        &self,
        engine: &Engine,
        callback: &Function,
        transform: &Transform,
        phase: Phase,
        kind: Profile,
    ) -> Result<Transform, Diagnostic> {
        engine.debug_phase(phase);
        let invoke = || -> mlua::Result<Table> {
            let transform = transform_table(&engine.lua, transform)?;
            engine.profile_callback(kind, callback, Some(&self.source_hash), || {
                callback.call::<()>((transform.clone(), &self.props, &self.host))
            })?;
            Ok(transform)
        };
        let output = invoke().map_err(|e| engine.error(e, phase, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                phase,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        read_transform(&output)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }
}

#[derive(Clone, Copy)]
enum ControlSetChange {
    Enable,
    Disable,
    Only,
}
