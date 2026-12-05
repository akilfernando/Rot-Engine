//! `host.window`: the game window's mode, size and vertical sync.
use mlua::{Lua, Table};

use crate::lua_component::{current_callback, read_only_table};

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let window = lua.create_table_with_capacity(0, 2)?;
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
    read_only_table(lua, &window)
}
