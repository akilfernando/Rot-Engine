//! `host.window`: the game window's mode, size and vertical sync.
use mlua::{Lua, Table, Value};
use rot_scene::window_settings::{WindowChange, WindowMode, MAX_SIZE_ARGUMENT};

use crate::lua_component::{current_callback, read_only_table};

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let window = lua.create_table_with_capacity(0, 5)?;
    window.raw_set(
        "get",
        lua.create_function(|lua, ()| {
            let state = current_callback(lua)?.scene.window();
            let table = lua.create_table_with_capacity(0, 7)?;
            table.raw_set("mode", state.mode.name())?;
            table.raw_set("width", state.width)?;
            table.raw_set("height", state.height)?;
            table.raw_set("display_width", state.display_width)?;
            table.raw_set("display_height", state.display_height)?;
            table.raw_set("refresh_rate", state.refresh_rate)?;
            table.raw_set("vsync", state.vsync)?;
            Ok(table)
        })?,
    )?;
    window.raw_set(
        "resolutions",
        lua.create_function(|lua, ()| {
            let display = current_callback(lua)?.scene.window().display();
            let sizes = rot_scene::window_settings::resolutions(display);
            let list = lua.create_table_with_capacity(sizes.len(), 0)?;
            for [width, height] in sizes {
                let size = lua.create_table_with_capacity(0, 2)?;
                size.raw_set("width", width)?;
                size.raw_set("height", height)?;
                list.raw_push(size)?;
            }
            Ok(list)
        })?,
    )?;
    window.raw_set(
        "set",
        lua.create_function(|lua, value: Value| {
            let change = parse_change(value)?;
            current_callback(lua)?.scene.window_set(change);
            Ok(())
        })?,
    )?;
    window.raw_set(
        "reset",
        lua.create_function(|lua, ()| {
            current_callback(lua)?.scene.window_reset();
            Ok(())
        })?,
    )?;
    read_only_table(lua, &window)
}

const SET_USAGE: &str =
    "host.window.set takes a table such as {mode = \"Windowed\", width = 1280, height = 720, vsync = true}";

fn size_field(table: &Table, name: &str) -> mlua::Result<Option<u32>> {
    let refuse = || {
        mlua::Error::runtime(format!(
            "host.window.set: {name} must be a whole number from 1 to {MAX_SIZE_ARGUMENT}"
        ))
    };
    let value = match table.raw_get::<Value>(name)? {
        Value::Nil => return Ok(None),
        Value::Integer(value) => value as f64,
        Value::Number(value) => value,
        _ => return Err(refuse()),
    };
    if value.is_finite()
        && value.fract() == 0.0
        && (1.0..=f64::from(MAX_SIZE_ARGUMENT)).contains(&value)
    {
        Ok(Some(value as u32))
    } else {
        Err(refuse())
    }
}

/// Read a `host.window.set` table. Every refusal names what is wrong and
/// a refused call changes nothing.
fn parse_change(value: Value) -> mlua::Result<WindowChange> {
    let Value::Table(table) = value else {
        return Err(mlua::Error::runtime(SET_USAGE));
    };
    for pair in table.clone().pairs::<Value, Value>() {
        let (key, _) = pair?;
        let known = match &key {
            Value::String(key) => matches!(
                key.to_str()?.as_ref(),
                "mode" | "width" | "height" | "vsync"
            ),
            _ => false,
        };
        if !known {
            let name = match &key {
                Value::String(key) => key.to_str()?.to_owned(),
                other => format!("{other:?}"),
            };
            return Err(mlua::Error::runtime(format!(
                "host.window.set: unknown field {name:?}; use mode, width, height or vsync"
            )));
        }
    }
    let mode = match table.raw_get::<Value>("mode")? {
        Value::Nil => None,
        Value::String(name) => {
            let name = name.to_str()?.to_owned();
            Some(WindowMode::parse(&name).ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "Unknown window mode {name:?}; use Windowed or Borderless"
                ))
            })?)
        }
        _ => {
            return Err(mlua::Error::runtime(
                "host.window.set: mode must be \"Windowed\" or \"Borderless\"",
            ))
        }
    };
    let size = match (size_field(&table, "width")?, size_field(&table, "height")?) {
        (Some(width), Some(height)) => Some([width, height]),
        (None, None) => None,
        _ => {
            return Err(mlua::Error::runtime(
                "host.window.set: give width and height together",
            ))
        }
    };
    let vsync = match table.raw_get::<Value>("vsync")? {
        Value::Nil => None,
        Value::Boolean(on) => Some(on),
        _ => {
            return Err(mlua::Error::runtime(
                "host.window.set: vsync must be true or false",
            ))
        }
    };
    Ok(WindowChange { mode, size, vsync })
}
