//! `host.audio` calls for a bus's equaliser, compressor and reverb and echo
//! tuning, in the style of `set_bus_reverb` and `bus_reverb`.
use super::current_callback;
use crate::scene_flow::{compressor_values, eq_values, BusTuning};
use mlua::{Lua, LuaString, Table, Value};

fn number(value: Value, what: &str) -> mlua::Result<f64> {
    match value {
        Value::Integer(value) => Ok(value as f64),
        Value::Number(value) => Ok(value),
        _ => Err(mlua::Error::runtime(format!("{what} must be a number"))),
    }
}

/// A table of named numbers, or nil.
fn fields(value: Value, what: &str) -> mlua::Result<Option<Vec<(String, f64)>>> {
    let table = match value {
        Value::Nil => return Ok(None),
        Value::Table(table) => table,
        _ => {
            return Err(mlua::Error::runtime(format!(
                "{what} must be a table or nil"
            )))
        }
    };
    let mut fields = Vec::new();
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let Value::String(key) = key else {
            return Err(mlua::Error::runtime(format!("{what} fields are named")));
        };
        let key = key.to_str()?.to_string();
        let value = number(value, &format!("{what} {key}"))?;
        fields.push((key, value));
    }
    Ok(Some(fields))
}

fn table<const N: usize>(lua: &Lua, values: [(&str, f32); N]) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (name, value) in values {
        table.raw_set(name, f64::from(value))?;
    }
    Ok(table)
}

pub(super) fn register(lua: &Lua, audio: &Table) -> mlua::Result<()> {
    for (setter, reader, tuning, what) in [
        (
            "set_bus_reverb_size",
            "bus_reverb_size",
            BusTuning::ReverbSize,
            "Audio bus reverb size",
        ),
        (
            "set_bus_reverb_damping",
            "bus_reverb_damping",
            BusTuning::ReverbDamping,
            "Audio bus reverb damping",
        ),
        (
            "set_bus_echo_time",
            "bus_echo_time",
            BusTuning::EchoTime,
            "Audio bus echo time",
        ),
        (
            "set_bus_echo_feedback",
            "bus_echo_feedback",
            BusTuning::EchoFeedback,
            "Audio bus echo feedback",
        ),
    ] {
        audio.raw_set(
            setter,
            lua.create_function(move |lua, (name, value): (LuaString, Value)| {
                let name = name.to_str()?;
                let value = number(value, what)?;
                current_callback(lua)?
                    .scene
                    .set_bus_tuning(name.as_ref(), tuning, value)
            })?,
        )?;
        audio.raw_set(
            reader,
            lua.create_function(move |lua, name: LuaString| {
                current_callback(lua)?
                    .scene
                    .bus_tuning(name.to_str()?.as_ref(), tuning)
            })?,
        )?;
    }
    audio.raw_set(
        "set_bus_eq",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let fields = fields(value, "Audio bus EQ")?;
            current_callback(lua)?
                .scene
                .set_bus_eq(name.as_ref(), fields)
        })?,
    )?;
    audio.raw_set(
        "bus_eq",
        lua.create_function(|lua, name: LuaString| {
            let eq = current_callback(lua)?
                .scene
                .bus_eq(name.to_str()?.as_ref())?;
            eq.map(|eq| table(lua, eq_values(&eq))).transpose()
        })?,
    )?;
    audio.raw_set(
        "set_bus_compressor",
        lua.create_function(|lua, (name, value): (LuaString, Value)| {
            let name = name.to_str()?;
            let fields = fields(value, "Audio bus compressor")?;
            current_callback(lua)?
                .scene
                .set_bus_compressor(name.as_ref(), fields)
        })?,
    )?;
    audio.raw_set(
        "bus_compressor",
        lua.create_function(|lua, name: LuaString| {
            let compressor = current_callback(lua)?
                .scene
                .bus_compressor(name.to_str()?.as_ref())?;
            compressor
                .map(|compressor| table(lua, compressor_values(&compressor)))
                .transpose()
        })?,
    )?;
    Ok(())
}
