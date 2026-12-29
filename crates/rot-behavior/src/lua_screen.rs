//! `host.screen()`: the size of the screen and the part of it a phone's
//! notch and system bars leave free.
use mlua::{Lua, Table};

use crate::lua_component::current_callback;

pub(crate) fn install(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.raw_set(
        "screen",
        lua.create_function(|lua, ()| {
            let snapshot = current_callback(lua)?;
            let Some([width, height]) = snapshot.input.game_screen() else {
                return Ok(None);
            };
            // Edges that leave no room are no edges, as on the Canvas.
            let area = snapshot.input.safe_area().fitted([width, height]);
            let safe = lua.create_table_with_capacity(0, 4)?;
            safe.raw_set("left", area.left)?;
            safe.raw_set("top", area.top)?;
            safe.raw_set("right", width - area.right)?;
            safe.raw_set("bottom", height - area.bottom)?;
            let screen = lua.create_table_with_capacity(0, 3)?;
            screen.raw_set("width", width)?;
            screen.raw_set("height", height)?;
            screen.raw_set("safe", safe)?;
            Ok(Some(screen))
        })?,
    )
}

#[cfg(test)]
#[path = "lua_screen_tests.rs"]
mod tests;
