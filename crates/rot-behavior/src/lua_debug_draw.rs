//! `host.debug`: draw lines, rays, boxes, spheres and labels to see what a
//! script is doing. Calls never raise an error and never change the game:
//! a bad value skips the shape with one warning naming the script, and a
//! full frame skips it with one warning naming the cap. With debug drawing
//! off a call returns at once.
use std::sync::Arc;

use mlua::{Lua, Table, Value};
use rot_scene::debug_draw::{
    DebugShape, DebugShapeKind, MAX_COORDINATE, MAX_DURATION, MAX_SHAPES, MAX_TEXT_BYTES,
};

use crate::debug_draw::Staged;
use crate::lua_component::{current_callback, push_script_log, read_only_table, script_location};
use crate::ScriptLogLevel;

/// One `host.debug` call. Editor script gizmos (`editor_gizmos.rs`) read
/// their shapes with the same rules.
#[derive(Clone, Copy)]
pub(super) enum Call {
    Line,
    Ray,
    Box,
    Sphere,
    Text,
}

impl Call {
    pub(super) const ALL: [Self; 5] = [Self::Line, Self::Ray, Self::Box, Self::Sphere, Self::Text];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Ray => "ray",
            Self::Box => "box",
            Self::Sphere => "sphere",
            Self::Text => "text",
        }
    }
}

/// The built game's log file path, set by the player.
pub(super) struct LogPath(pub(super) Option<String>);

/// `host.log_path()`: the log file's path, or nil when there is none.
pub(super) fn log_path(lua: &Lua) -> mlua::Result<mlua::Function> {
    lua.create_function(|lua, ()| {
        Ok(lua
            .app_data_ref::<LogPath>()
            .and_then(|path| path.0.clone()))
    })
}

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let debug = lua.create_table_with_capacity(0, 5)?;
    for call in Call::ALL {
        debug.raw_set(
            call.name(),
            lua.create_function(move |lua, (a, b, options): (Value, Value, Value)| {
                draw(lua, call, a, b, options)
            })?,
        )?;
    }
    read_only_table(lua, &debug)
}

fn draw(lua: &Lua, call: Call, a: Value, b: Value, options: Value) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let Some(view) = snapshot.scene.debug() else {
        return Ok(());
    };
    let warned = std::rc::Rc::clone(&view.warned);
    let problem = match shape(call, &a, &b, &options) {
        Ok(staged) => {
            if snapshot.scene.stage_debug(staged) || !warned.first_cap() {
                return Ok(());
            }
            drop(snapshot);
            return warn(
                lua,
                format!(
                    "host.debug: {MAX_SHAPES} shapes are showing this frame; \
                     further shapes are not drawn. Shown once per Play."
                ),
            );
        }
        Err(problem) => problem,
    };
    // Name the script by its project path, as the Console does.
    let script = script_location(lua).map_or_else(
        || "this script".into(),
        |(source, _)| {
            snapshot
                .lookup
                .scene
                .script_files
                .get(&source)
                .map_or(source, |file| file.path.clone())
        },
    );
    drop(snapshot);
    if !warned.first_for(&script) {
        return Ok(());
    }
    warn(
        lua,
        format!(
            "host.debug.{}: {problem}. The shape is not drawn, and later bad \
             shapes from {script} are skipped without a message.",
            call.name()
        ),
    )
}

fn warn(lua: &Lua, message: String) -> mlua::Result<()> {
    push_script_log(
        lua,
        ScriptLogLevel::Warning,
        Value::String(lua.create_string(message)?),
    )
}

/// The shape a call asks for, or what is wrong with its values.
pub(super) fn shape(call: Call, a: &Value, b: &Value, options: &Value) -> Result<Staged, String> {
    let (color, seconds, depth_test) = read_options(options)?;
    let kind = match call {
        Call::Line => DebugShapeKind::Line {
            from: point(a, "the start")?,
            to: point(b, "the end")?,
        },
        Call::Ray => DebugShapeKind::Ray {
            origin: point(a, "the origin")?,
            direction: point(b, "the direction")?,
        },
        Call::Box => {
            let size = point(b, "the size")?;
            if size.iter().any(|axis| *axis < 0.0) {
                return Err("the size has a negative value".into());
            }
            DebugShapeKind::Box {
                center: point(a, "the centre")?,
                size,
            }
        }
        Call::Sphere => {
            let radius = number(b).ok_or("the radius is not a number")?;
            if !(0.0..=MAX_COORDINATE).contains(&radius) {
                return Err("the radius is not between 0 and 1000000".into());
            }
            DebugShapeKind::Sphere {
                center: point(a, "the centre")?,
                radius: radius as f32,
            }
        }
        Call::Text => DebugShapeKind::Text {
            position: point(a, "the position")?,
            text: text(b)?,
        },
    };
    Ok(Staged {
        shape: DebugShape {
            kind,
            color,
            depth_test,
        },
        seconds,
    })
}

pub(super) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(value) => Some(*value as f64),
        Value::Number(value) => Some(*value),
        _ => None,
    }
}

/// `{x, y, z}`, or `{x, y}` on the 2D plane at z 0.
pub(super) fn point(value: &Value, what: &str) -> Result<[f32; 3], String> {
    let Value::Table(table) = value else {
        return Err(format!("{what} is not a table such as {{x, y, z}}"));
    };
    let mut point = [0.0f32; 3];
    let length = table.raw_len();
    if !(2..=3).contains(&length) {
        return Err(format!("{what} is not a table such as {{x, y, z}}"));
    }
    for (index, axis) in point.iter_mut().enumerate().take(length) {
        let value = table
            .raw_get::<Value>(index + 1)
            .ok()
            .and_then(|value| number(&value))
            .ok_or_else(|| format!("{what} has a value that is not a number"))?;
        if !value.is_finite() {
            return Err(format!("{what} has a value that is not a finite number"));
        }
        if value.abs() > MAX_COORDINATE {
            return Err(format!("{what} is more than 1000000 units from 0"));
        }
        *axis = value as f32;
    }
    Ok(point)
}

fn read_options(options: &Value) -> Result<([f32; 4], f64, bool), String> {
    let mut color = [1.0f32; 4];
    let mut seconds = 0.0;
    let mut depth_test = false;
    let table = match options {
        Value::Nil => return Ok((color, seconds, depth_test)),
        Value::Table(table) => table,
        _ => return Err("the options are not a table".into()),
    };
    match table.raw_get::<Value>("color").unwrap_or(Value::Nil) {
        Value::Nil => {}
        Value::Table(rgba) => {
            let length = rgba.raw_len();
            if !(3..=4).contains(&length) {
                return Err("color is not a table such as {1, 0, 0}".into());
            }
            for (index, channel) in color.iter_mut().enumerate().take(length) {
                let value = rgba
                    .raw_get::<Value>(index + 1)
                    .ok()
                    .and_then(|value| number(&value))
                    .filter(|value| value.is_finite())
                    .ok_or("color has a value that is not a finite number")?;
                *channel = value.clamp(0.0, 1.0) as f32;
            }
        }
        _ => return Err("color is not a table such as {1, 0, 0}".into()),
    }
    match table.raw_get::<Value>("duration").unwrap_or(Value::Nil) {
        Value::Nil => {}
        value => {
            seconds = number(&value)
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                .ok_or("duration is not a number of seconds of 0 or more")?
                .min(MAX_DURATION);
        }
    }
    match table.raw_get::<Value>("depth_test").unwrap_or(Value::Nil) {
        Value::Nil => {}
        Value::Boolean(value) => depth_test = value,
        _ => return Err("depth_test is not true or false".into()),
    }
    Ok((color, seconds, depth_test))
}

fn text(value: &Value) -> Result<Arc<str>, String> {
    let text = match value {
        Value::String(text) => text.to_string_lossy(),
        Value::Integer(value) => value.to_string(),
        Value::Number(value) if value.is_finite() => value.to_string(),
        Value::Boolean(value) => value.to_string(),
        _ => return Err("the text is not a string".into()),
    };
    if text.len() <= MAX_TEXT_BYTES {
        return Ok(text.into());
    }
    let end = (0..=MAX_TEXT_BYTES)
        .rev()
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(0);
    Ok(text[..end].into())
}
