//! `host.wind`: read and change the scene's Wind while the game runs. The
//! `at` reads it at a point, with the Wind Zones there. The
//! names and ranges are the scene file's, as in Scene Display and
//! `scene_display_set`. A change lasts until the scene is left, Reset or
//! Play stops, and is never saved.
use mlua::{Lua, Table, Value};
use rot_scene::wind::Wind;

use crate::lua_component::{current_callback, read_only_table};

const USAGE: &str = "host.wind.set takes a table such as {strength = 0.3}";

/// The scene's own Wind and what scripts set over it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WindState {
    scene: Option<Wind>,
    set: Option<Wind>,
}

impl WindState {
    pub(super) fn new(scene: Option<Wind>) -> Self {
        Self { scene, set: None }
    }

    /// The Wind now: a script's, or the scene's own.
    pub(super) fn now(&self) -> Wind {
        self.set.or(self.scene).unwrap_or_default()
    }

    pub(super) fn commit(&mut self, wind: Wind) {
        self.set = Some(wind);
    }

    /// Follow the scene's own Wind, which the Inspector can change during
    /// Play, and give the frame what a script set over it.
    pub(super) fn publish(&mut self, frame: &mut rot_scene::SceneDrawFrame) {
        self.scene = frame.scene().wind;
        if frame.wind_override() != self.set {
            frame.set_wind_override(self.set);
        }
    }
}

/// The number a script wrote, not its nearest `f64`: 0.3 reads back as 0.3.
fn lua_number(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let wind = lua.create_table_with_capacity(0, 3)?;
    wind.raw_set(
        "get",
        lua.create_function(|lua, ()| {
            let now = current_callback(lua)?.scene.wind_now();
            let table = lua.create_table_with_capacity(0, 3)?;
            table.raw_set("direction", lua_number(now.direction))?;
            table.raw_set("strength", lua_number(now.strength))?;
            table.raw_set("speed", lua_number(now.speed))?;
            Ok(table)
        })?,
    )?;
    wind.raw_set(
        "at",
        lua.create_function(|lua, point: Value| {
            let point = crate::lua_nav::point(&point, "host.wind.at", "position")?;
            let table = lua.create_table_with_capacity(3, 0)?;
            for value in current_callback(lua)?.wind_at(point) {
                table.raw_push(f64::from(value))?;
            }
            Ok(table)
        })?,
    )?;
    wind.raw_set(
        "set",
        lua.create_function(|lua, values: Value| {
            let Value::Table(values) = values else {
                return Err(mlua::Error::runtime(USAGE));
            };
            let callback = current_callback(lua)?;
            let mut wind = callback.scene.wind_now();
            for pair in values.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let Value::String(key) = key else {
                    return Err(mlua::Error::runtime(USAGE));
                };
                let key = key.to_str()?.to_owned();
                let number = match value {
                    Value::Integer(value) => Some(value as f32),
                    Value::Number(value) => Some(value as f32),
                    _ => None,
                };
                let field = match key.as_str() {
                    "direction" => &mut wind.direction,
                    "strength" => &mut wind.strength,
                    "speed" => &mut wind.speed,
                    _ => {
                        return Err(mlua::Error::runtime(format!(
                            "host.wind.set: unknown value {key:?}; use direction, strength or speed"
                        )))
                    }
                };
                *field = number.ok_or_else(|| {
                    mlua::Error::runtime(format!("host.wind.set: {key} must be a number"))
                })?;
            }
            wind.validate().map_err(|error| {
                let message = error.to_string();
                let message = message.strip_prefix("invalid scene: ").unwrap_or(&message);
                mlua::Error::runtime(format!("host.wind.set: {message}"))
            })?;
            callback.scene.wind_stage(wind);
            Ok(())
        })?,
    )?;
    read_only_table(lua, &wind)
}
