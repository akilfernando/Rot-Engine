//! `host.post`: read and change the scene's post-processing while the game
//! runs. Names, kinds and ranges come from `rot_scene::post_effects`, the
//! same table the Inspector's scene checks and AI apps use. Changes last
//! until the scene is left, Reset or Play stops, and are never saved.
use std::sync::Arc;

use mlua::{Lua, Table, Value};
use rot_scene::post_effects::{
    apply_overrides, check, check_value, choice_value, post_groups, PostKind, PostOverride,
    PostValue, POST_FIELDS,
};
use rot_scene::{PostProcess, SceneDrawFrame};

use crate::lua_component::{current_callback, read_only_table};

/// The scene's own post-processing and what scripts set over it.
#[derive(Clone, Debug, Default)]
pub(super) struct PostState {
    base: Option<PostProcess>,
    overrides: Vec<PostOverride>,
}

impl PostState {
    pub(super) fn new(base: Option<PostProcess>) -> Self {
        Self {
            base,
            overrides: Vec::new(),
        }
    }

    /// The values drawn at `time`, counting every override.
    pub(super) fn at(&self, time: f64) -> PostProcess {
        let base = self.base.clone().unwrap_or_default();
        if self.overrides.is_empty() {
            base
        } else {
            apply_overrides(&base, &self.overrides, time)
        }
    }

    /// Take values set during a tick; a new value for a name replaces the
    /// one before it.
    pub(super) fn commit(&mut self, staged: Vec<PostOverride>) {
        for value in staged {
            self.overrides.retain(|old| old.field != value.field);
            self.overrides.push(value);
        }
        self.overrides.sort_by_key(|value| value.field);
    }

    /// Whether the scene's own values differ from the ones kept here.
    pub(super) fn base_differs(&self, frame: &SceneDrawFrame) -> bool {
        self.base.as_ref() != frame.scene().post_process.as_ref()
    }

    /// Follow the scene's own values: the Inspector can change them during
    /// Play. Names a script set keep the script's values.
    pub(super) fn follow_base(&mut self, frame: &SceneDrawFrame) {
        self.base.clone_from(&frame.scene().post_process);
    }

    /// Give the frame the values to draw at `time`: none while no script
    /// has set anything, so the scene's own are drawn.
    pub(super) fn publish(&self, frame: &mut SceneDrawFrame, time: f64) {
        if self.overrides.is_empty() {
            if frame.post_override().is_some() {
                frame.set_post_override(None);
            }
            return;
        }
        let post = self.at(time);
        if frame.post_override().is_none_or(|drawn| **drawn != post) {
            frame.set_post_override(Some(Arc::new(post)));
        }
    }
}

/// `values` with the staged ones applied at `time`.
pub(super) fn staged_at(base: PostProcess, staged: &[PostOverride], time: f64) -> PostProcess {
    if staged.is_empty() {
        base
    } else {
        apply_overrides(&base, staged, time)
    }
}

const USAGE: &str = "host.post.set takes a table such as {grading = {saturation = 0.5}}";

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let post = lua.create_table_with_capacity(0, 2)?;
    post.raw_set(
        "get",
        lua.create_function(|lua, ()| {
            let values = current_callback(lua)?.scene.post_now();
            to_lua(lua, &values)
        })?,
    )?;
    post.raw_set(
        "set",
        lua.create_function(|lua, (values, seconds): (Value, Value)| {
            let seconds = match seconds {
                Value::Nil => 0.0,
                Value::Integer(value) => value as f64,
                Value::Number(value) => value,
                _ => -1.0,
            };
            if !(seconds.is_finite() && seconds >= 0.0) {
                return Err(mlua::Error::runtime(
                    "host.post.set takes a blend time in seconds of 0 or more",
                ));
            }
            let Value::Table(values) = values else {
                return Err(mlua::Error::runtime(USAGE));
            };
            let wanted = read_values(&values)?;
            current_callback(lua)?.scene.post_stage(wanted, seconds)
        })?,
    )?;
    read_only_table(lua, &post)
}

/// The values as nested Lua tables keyed like the scene file.
fn to_lua(lua: &Lua, values: &PostProcess) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for group in post_groups() {
        table.raw_set(group, lua.create_table()?)?;
    }
    for field in POST_FIELDS {
        let value = match (field.get)(values) {
            PostValue::Number(value) => Value::Number(lua_number(value)),
            PostValue::Toggle(value) => Value::Boolean(value),
            PostValue::Choice(name) => Value::String(lua.create_string(name)?),
            PostValue::Texture(Some(id)) => Value::String(lua.create_string(id)?),
            PostValue::Texture(None) => Value::Nil,
        };
        if field.group.is_empty() {
            table.raw_set(field.name, value)?;
        } else {
            table
                .raw_get::<Table>(field.group)?
                .raw_set(field.name, value)?;
        }
    }
    Ok(table)
}

/// The number a script wrote, not its nearest `f64`: 0.3 reads back as 0.3.
fn lua_number(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

fn refuse(message: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(format!("host.post.set: {message}"))
}

/// Every `(field, value)` the table names, checked.
fn read_values(values: &Table) -> mlua::Result<Vec<(usize, PostValue)>> {
    let mut wanted = Vec::new();
    for pair in values.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let Value::String(key) = key else {
            return Err(mlua::Error::runtime(USAGE));
        };
        let key = key.to_str()?.to_owned();
        if post_groups().any(|group| group == key) {
            let Value::Table(group) = value else {
                return Err(refuse(format!("{key} takes a table of values")));
            };
            for pair in group.pairs::<Value, Value>() {
                let (name, value) = pair?;
                let name = match name {
                    Value::String(name) => name.to_str()?.to_owned(),
                    _ => return Err(refuse(format!("{key} has a value without a name"))),
                };
                wanted.push(read_value(&format!("{key}.{name}"), &value)?);
            }
        } else {
            wanted.push(read_value(&key, &value)?);
        }
    }
    wanted.sort_by_key(|(field, _)| *field);
    Ok(wanted)
}

fn read_value(path: &str, value: &Value) -> mlua::Result<(usize, PostValue)> {
    let Some(index) = POST_FIELDS.iter().position(|field| field.path() == path) else {
        return Err(refuse(format!(
            "unknown value {path:?}; host.post.get() lists the names"
        )));
    };
    let field = &POST_FIELDS[index];
    let read = match (field.kind, value) {
        (PostKind::Texture, _) => {
            return Err(refuse(format!(
                "{path} is chosen in the Inspector; scripts can set color_lookup.strength"
            )))
        }
        (PostKind::Choice(_), Value::String(name)) => {
            choice_value(field, &name.to_str()?).unwrap_or(PostValue::Choice(""))
        }
        (_, Value::Integer(number)) => PostValue::Number(*number as f32),
        (_, Value::Number(number)) => PostValue::Number(*number as f32),
        (_, Value::Boolean(on)) => PostValue::Toggle(*on),
        _ => PostValue::Choice(""),
    };
    check_value(field, &read).map_err(refuse)?;
    Ok((index, read))
}

/// Check the values a tick would reach together, such as exposure limits.
pub(super) fn check_targets(post: &PostProcess) -> mlua::Result<()> {
    check(post).map_err(refuse)
}
