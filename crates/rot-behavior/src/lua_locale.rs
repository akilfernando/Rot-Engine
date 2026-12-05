//! `host.locale` functions added after `add`, `set`, `language` and `text`:
//! the system's languages.
use mlua::{Lua, Table};

use crate::lua_component::current_callback;

pub(super) fn register(lua: &Lua, locale: &Table) -> mlua::Result<()> {
    locale.raw_set(
        "system",
        lua.create_function(|lua, ()| {
            let system = current_callback(lua)?.scene.locale_system();
            lua.create_sequence_from(system.iter().map(String::as_str))
        })?,
    )?;
    Ok(())
}
