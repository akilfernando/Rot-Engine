//! `host.touches()`: the fingers on a touch screen this tick.
use mlua::{Lua, Table};

use crate::lua_component::current_callback;

pub(crate) fn install(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.raw_set(
        "touches",
        lua.create_function(|lua, ()| {
            let snapshot = current_callback(lua)?;
            let touches = snapshot.input.touches();
            let list = lua.create_table_with_capacity(touches.len(), 0)?;
            for touch in touches {
                let entry = lua.create_table_with_capacity(0, 10)?;
                entry.raw_set("id", touch.id)?;
                entry.raw_set("phase", touch.phase.id())?;
                for (name, value) in [
                    ("x", touch.x),
                    ("y", touch.y),
                    ("nx", touch.nx),
                    ("ny", touch.ny),
                    ("dx", touch.dx),
                    ("dy", touch.dy),
                ] {
                    entry.raw_set(name, f64::from(value))?;
                }
                entry.raw_set("ui", touch.ui)?;
                entry.raw_set("mouse", touch.mouse)?;
                list.raw_push(entry)?;
            }
            Ok(list)
        })?,
    )
}

#[cfg(test)]
#[path = "lua_touch_tests.rs"]
mod tests;
