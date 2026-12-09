//! `host.gamepad_count()` and `host.gamepad(n)`: each gamepad slot on its
//! own, for games with several players on one machine.
use mlua::{Lua, LuaString, Table, UserData, UserDataFields, UserDataMethods};
use rot_scene::input::MAX_GAMEPADS;

use crate::lua_component::current_callback;
use crate::{action_axis2d_in, action_axis_in, action_button_in, ActionSource};

/// One gamepad slot. It reads the current tick's input whenever it is
/// used, so a script may keep it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GamepadHandle {
    pub(crate) slot: usize,
}

impl UserData for GamepadHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("slot", |_, pad| Ok(pad.slot + 1));
        fields.add_field_method_get("connected", |lua, pad| {
            Ok(current_callback(lua)?.input.pads().connected(pad.slot))
        });
        fields.add_field_method_get("changed", |lua, pad| {
            Ok(current_callback(lua)?
                .input
                .pad_readings(pad.slot)
                .is_some_and(|readings| readings.changed))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("button", |lua, pad, id: LuaString| {
            action_button_in(
                lua,
                &current_callback(lua)?.input,
                ActionSource::Pad(pad.slot),
                &id,
            )
        });
        methods.add_method("axis", |lua, pad, id: LuaString| {
            action_axis_in(
                &current_callback(lua)?.input,
                ActionSource::Pad(pad.slot),
                &id,
            )
        });
        methods.add_method("axis2d", |lua, pad, id: LuaString| {
            action_axis2d_in(
                &current_callback(lua)?.input,
                ActionSource::Pad(pad.slot),
                &id,
            )
        });
    }
}

pub(crate) fn install(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.raw_set(
        "gamepad_count",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.input.pads().count()))?,
    )?;
    host.raw_set(
        "gamepad",
        lua.create_function(|lua, slot: mlua::Value| {
            let slot = match slot {
                mlua::Value::Integer(slot) => Some(slot),
                mlua::Value::Number(slot) if slot.fract() == 0.0 => Some(slot as i64),
                _ => None,
            }
            .filter(|slot| (1..=MAX_GAMEPADS as i64).contains(slot))
            .ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "host.gamepad takes a slot number from 1 to {MAX_GAMEPADS}"
                ))
            })?;
            current_callback(lua)?;
            lua.create_userdata(GamepadHandle {
                slot: slot as usize - 1,
            })
        })?,
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "lua_gamepad_tests.rs"]
mod tests;
