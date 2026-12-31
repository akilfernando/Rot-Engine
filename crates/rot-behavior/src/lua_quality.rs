//! `host.quality`: the player's graphics level and render scale.
use mlua::{Lua, Table, Value};

use crate::lua_component::{current_callback, read_only_table};

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let quality = lua.create_table_with_capacity(0, 3)?;
    quality.raw_set(
        "get",
        lua.create_function(|lua, ()| {
            let (choice, resolved) = current_callback(lua)?.scene.quality();
            let table = lua.create_table_with_capacity(0, 7)?;
            table.raw_set("level", choice.level.name())?;
            table.raw_set("render_scale", resolved.render_scale.get())?;
            table.raw_set("anti_aliasing", resolved.anti_aliasing)?;
            table.raw_set("shadow_resolution", resolved.shadow_resolution)?;
            table.raw_set("lod_bias", resolved.lod_bias.get())?;
            let shafts = resolved.light_shafts.map(rot_scene::ShaftLimit::name);
            table.raw_set("light_shafts", shafts)?;
            let reflections = (resolved.screen_reflections).map(rot_scene::ReflectionLimit::name);
            table.raw_set("screen_reflections", reflections)?;
            Ok(table)
        })?,
    )?;
    quality.raw_set(
        "set",
        lua.create_function(|lua, name: Value| {
            let name = match &name {
                Value::String(name) => Some(name.to_str()?.to_owned()),
                _ => None,
            };
            current_callback(lua)?.scene.quality_set(name.as_deref())
        })?,
    )?;
    quality.raw_set(
        "set_render_scale",
        lua.create_function(|lua, value: Value| {
            let value = match value {
                Value::Integer(value) => Some(value as f64),
                Value::Number(value) => Some(value),
                _ => None,
            };
            current_callback(lua)?.scene.quality_set_render_scale(value)
        })?,
    )?;
    read_only_table(lua, &quality)
}
