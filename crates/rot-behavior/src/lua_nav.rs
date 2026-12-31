//! `host.nav`: ask for a path, the nearest walkable point, points about a
//! place or whether a point can be reached, without moving an agent. Bad arguments raise an
//! error that names the call and the argument. A query that cannot run
//! returns nil, with one warning per script that names the script.
//! `up_to_date` says whether the ground has followed a level that changed.
use mlua::{AnyUserData, Lua, Table, Value};
use rot_scene::navigation::NavAgent;

use crate::lua_component::{
    current_callback, push_script_log, read_only_table, script_location, NavAgentHandle,
};
use crate::navigation::{NavPath, QuerySkipped, MAX_SAMPLES, MAX_SAMPLE_RADIUS, MIN_SAMPLES};
use crate::ScriptLogLevel;

/// Points are within this many units of 0, as `host.debug` points are.
const MAX_COORDINATE: f64 = 1_000_000.0;

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let nav = lua.create_table_with_capacity(0, 5)?;
    nav.raw_set(
        "path",
        lua.create_function(|lua, (from, to, options): (Value, Value, Value)| {
            let from = point(&from, "host.nav.path", "from")?;
            let to = point(&to, "host.nav.path", "to")?;
            let agent = settings(lua, &options, "path")?;
            let result = {
                let snapshot = current_callback(lua)?;
                snapshot.nav_queries.path(from, to, &agent)
            };
            match result {
                Ok(path) => path_table(lua, &path).map(Value::Table),
                Err(skipped) => skip(lua, "path", skipped).map(|()| Value::Nil),
            }
        })?,
    )?;
    nav.raw_set(
        "nearest",
        lua.create_function(|lua, (at, max_distance, options): (Value, Value, Value)| {
            let at = point(&at, "host.nav.nearest", "point")?;
            let max_distance = match max_distance {
                Value::Integer(value) => Some(value as f64),
                Value::Number(value) => Some(value),
                _ => None,
            }
            .filter(|value| (0.0..=crate::navigation::MAX_NEAREST).contains(value))
            .ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "host.nav.nearest: max_distance must be a number from 0 to {}",
                    crate::navigation::MAX_NEAREST
                ))
            })?;
            let agent = settings(lua, &options, "nearest")?;
            let result = {
                let snapshot = current_callback(lua)?;
                snapshot.nav_queries.nearest(at, max_distance, &agent)
            };
            match result {
                Ok(Some(found)) => Ok(Value::Table(lua.create_sequence_from(found)?)),
                Ok(None) => Ok(Value::Nil),
                Err(skipped) => skip(lua, "nearest", skipped).map(|()| Value::Nil),
            }
        })?,
    )?;
    nav.raw_set(
        "reachable",
        lua.create_function(|lua, (from, to, options): (Value, Value, Value)| {
            let from = point(&from, "host.nav.reachable", "from")?;
            let to = point(&to, "host.nav.reachable", "to")?;
            let agent = settings(lua, &options, "reachable")?;
            let result = {
                let snapshot = current_callback(lua)?;
                snapshot.nav_queries.reachable(from, to, &agent)
            };
            match result {
                Ok(reachable) => Ok(Value::Boolean(reachable)),
                Err(skipped) => skip(lua, "reachable", skipped).map(|()| Value::Nil),
            }
        })?,
    )?;
    nav.raw_set(
        "sample",
        lua.create_function(
            |lua, (center, radius, count, options): (Value, Value, Value, Value)| {
                let center = point(&center, "host.nav.sample", "center")?;
                let error =
                    |message: String| mlua::Error::runtime(format!("host.nav.sample: {message}"));
                let radius = match radius {
                    Value::Integer(value) => Some(value as f64),
                    Value::Number(value) => Some(value),
                    _ => None,
                }
                .filter(|value| *value > 0.0 && *value <= MAX_SAMPLE_RADIUS)
                .ok_or_else(|| {
                    error(format!(
                        "radius must be a number above 0 and at most {MAX_SAMPLE_RADIUS}"
                    ))
                })?;
                let count = match count {
                    Value::Integer(value) => usize::try_from(value).ok(),
                    Value::Number(value) if value.fract() == 0.0 && value >= 0.0 => {
                        Some(value as usize)
                    }
                    _ => None,
                }
                .filter(|value| (MIN_SAMPLES..=MAX_SAMPLES).contains(value))
                .ok_or_else(|| {
                    error(format!(
                        "count must be a whole number from {MIN_SAMPLES} to {MAX_SAMPLES}"
                    ))
                })?;
                let agent = settings(lua, &options, "sample")?;
                let result = {
                    let snapshot = current_callback(lua)?;
                    snapshot
                        .nav_queries
                        .sample(center, radius, count, 0, &agent)
                };
                match result {
                    Ok(sample) => {
                        let points = lua.create_table_with_capacity(sample.points.len(), 0)?;
                        for (index, point) in sample.points.iter().enumerate() {
                            points.raw_set(index + 1, lua.create_sequence_from(*point)?)?;
                        }
                        Ok(Value::Table(points))
                    }
                    Err(skipped) => skip(lua, "sample", skipped).map(|()| Value::Nil),
                }
            },
        )?,
    )?;
    nav.raw_set(
        "up_to_date",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.nav_queries.up_to_date()))?,
    )?;
    read_only_table(lua, &nav)
}

fn path_table(lua: &Lua, path: &NavPath) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, 3)?;
    table.raw_set("status", path.status.name())?;
    let points = lua.create_table_with_capacity(path.points.len(), 0)?;
    for (index, point) in path.points.iter().enumerate() {
        points.raw_set(index + 1, lua.create_sequence_from(*point)?)?;
    }
    table.raw_set("points", points)?;
    table.raw_set("length", path.length)?;
    Ok(table)
}

/// `{x, y, z}` of finite numbers within [`MAX_COORDINATE`] of 0.
pub(crate) fn point(value: &Value, call: &str, what: &str) -> mlua::Result<[f64; 3]> {
    let wrong = || {
        mlua::Error::runtime(format!(
            "{call}: {what} must be a table {{x, y, z}} of finite numbers \
             within {MAX_COORDINATE} of 0"
        ))
    };
    let Value::Table(table) = value else {
        return Err(wrong());
    };
    if table.raw_len() != 3 {
        return Err(wrong());
    }
    let mut point = [0.0; 3];
    for (index, axis) in point.iter_mut().enumerate() {
        *axis = match table.raw_get::<Value>(index + 1)? {
            Value::Integer(value) => value as f64,
            Value::Number(value) => value,
            _ => return Err(wrong()),
        };
        if !axis.is_finite() || axis.abs() > MAX_COORDINATE {
            return Err(wrong());
        }
    }
    Ok(point)
}

/// The agent settings a query uses: the default Nav Agent's, a `radius`,
/// or those of an `agent` (a NavAgent handle).
fn settings(lua: &Lua, options: &Value, call: &str) -> mlua::Result<NavAgent> {
    let error = |message: &str| mlua::Error::runtime(format!("host.nav.{call}: {message}"));
    let table = match options {
        Value::Nil => return Ok(NavAgent::default()),
        Value::Table(table) => table,
        _ => return Err(error("options must be a table such as { radius = 0.4 }")),
    };
    for pair in table.clone().pairs::<Value, Value>() {
        let (key, _) = pair?;
        let known = matches!(&key, Value::String(name) if matches!(name.as_bytes().as_ref(), b"radius" | b"agent"));
        if !known {
            return Err(error("options take radius or agent"));
        }
    }
    let radius: Value = table.raw_get("radius")?;
    let agent: Value = table.raw_get("agent")?;
    match (radius, agent) {
        (Value::Nil, Value::Nil) => Ok(NavAgent::default()),
        (Value::Nil, Value::UserData(handle)) => agent_settings(lua, &handle)
            .ok_or_else(|| error("agent must be a NavAgent from the current Play session")),
        (Value::Nil, _) => Err(error("agent must be a NavAgent")),
        (radius, Value::Nil) => {
            let radius = match radius {
                Value::Integer(value) => Some(value as f64),
                Value::Number(value) => Some(value),
                _ => None,
            }
            .filter(|value| (0.05..=100.0).contains(value))
            .ok_or_else(|| error("radius must be a number from 0.05 to 100"))?;
            Ok(NavAgent {
                radius: radius as f32,
                ..NavAgent::default()
            })
        }
        _ => Err(error("options take radius or agent, not both")),
    }
}

fn agent_settings(lua: &Lua, handle: &AnyUserData) -> Option<NavAgent> {
    let handle = handle.borrow::<NavAgentHandle>().ok()?;
    let snapshot = current_callback(lua).ok()?;
    handle.settings(&snapshot)
}

/// One warning per script and Play for a query that did not run.
fn skip(lua: &Lua, call: &str, skipped: QuerySkipped) -> mlua::Result<()> {
    let (script, warned) = {
        let snapshot = current_callback(lua)?;
        let script = script_location(lua).map_or_else(
            || "this script".into(),
            |(source, _)| {
                snapshot
                    .lookup
                    .scene
                    .script_files
                    .get(&source)
                    .map_or(source, |file| file.path.clone())
            },
        );
        let warned = std::rc::Rc::clone(&snapshot.nav_queries.warned);
        (script, warned)
    };
    if !warned.borrow_mut().insert(script.clone()) {
        return Ok(());
    }
    push_script_log(
        lua,
        ScriptLogLevel::Warning,
        Value::String(lua.create_string(format!(
            "host.nav.{call} returned nil: {}. Later skipped queries from {script} \
             return nil without a message.",
            skipped.reason()
        ))?),
    )
}
