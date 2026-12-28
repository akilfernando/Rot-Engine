//! `host.ai`: tell Behavior Trees about a noise. Bad arguments raise an
//! error that names the argument; past the tick's limit a call is dropped
//! with one warning.
use mlua::{Lua, Table, Value};

use crate::hearing::{Noise, MAX_NOISES, MAX_RADIUS};
use crate::lua_component::{current_callback, push_script_log, read_only_table};
use crate::ScriptLogLevel;

/// Points are within this many units of 0, as `host.nav` points are.
const MAX_COORDINATE: f64 = 1_000_000.0;

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let ai = lua.create_table_with_capacity(0, 1)?;
    ai.raw_set(
        "noise",
        lua.create_function(|lua, (position, radius, tag): (Value, Value, Value)| {
            let noise = Noise {
                position: position_of(&position)?,
                radius: number(&radius)
                    .filter(|radius| (0.0..=MAX_RADIUS).contains(radius))
                    .ok_or_else(|| {
                        mlua::Error::runtime(format!(
                            "host.ai.noise: radius must be a number from 0 to {MAX_RADIUS}"
                        ))
                    })?,
                tag: tag_of(&tag)?,
            };
            let warn = {
                let snapshot = current_callback(lua)?;
                !snapshot.stage_noise(noise) && snapshot.noise_room.first_dropped()
            };
            if !warn {
                return Ok(());
            }
            push_script_log(
                lua,
                ScriptLogLevel::Warning,
                Value::String(lua.create_string(format!(
                    "host.ai.noise: a tick takes at most {MAX_NOISES} noises; further \
                     noises are not heard. Shown once per scene."
                ))?),
            )
        })?,
    )?;
    read_only_table(lua, &ai)
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(value) => Some(*value as f64),
        Value::Number(value) => Some(*value),
        _ => None,
    }
}

fn position_of(value: &Value) -> mlua::Result<glam::DVec3> {
    let point = || {
        let Value::Table(table) = value else {
            return None;
        };
        if table.raw_len() != 3 {
            return None;
        }
        let mut point = [0.0; 3];
        for (index, axis) in point.iter_mut().enumerate() {
            *axis = number(&table.raw_get::<Value>(index + 1).ok()?)
                .filter(|axis| axis.abs() <= MAX_COORDINATE)?;
        }
        Some(point.into())
    };
    point().ok_or_else(|| {
        mlua::Error::runtime(format!(
            "host.ai.noise: position must be a table {{x, y, z}} of finite numbers \
             within {MAX_COORDINATE} of 0"
        ))
    })
}

fn tag_of(value: &Value) -> mlua::Result<Option<std::sync::Arc<str>>> {
    let tag = match value {
        Value::Nil => return Ok(None),
        Value::String(tag) => tag.to_str().ok().map(|tag| tag.to_owned()),
        _ => None,
    };
    tag.filter(|tag| rot_scene::behavior_tree::valid_tag(tag))
        .map(|tag| Some(tag.into()))
        .ok_or_else(|| {
            mlua::Error::runtime(
                "host.ai.noise: tag must be a string of 1 to 128 bytes without \
                 surrounding spaces",
            )
        })
}
