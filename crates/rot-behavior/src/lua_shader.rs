//! `host.shader`: read and set the project's Shader Values, which every
//! material shader reads as `shared.name`. A set shows from the next frame
//! drawn, holds across ticks and scene loads, and is never saved; each value
//! is back at its default when Play starts.
use std::sync::Arc;

use mlua::{Lua, Table, Value};
use rot_scene::shader_values::{pack, ShaderValue, ShaderValueKind, ShaderValues};

use crate::lua_component::{current_callback, read_only_table};

/// The session's values; none in a project without any.
#[derive(Clone, Debug, Default)]
pub(super) struct ShaderState(Option<Arc<ShaderValues>>);

/// Sets staged by a callback pass, in order; a later one wins.
pub(super) type StagedShader = Vec<(usize, [f32; 4])>;

impl ShaderState {
    pub(super) fn new(list: &[ShaderValue]) -> Self {
        Self((!list.is_empty()).then(|| Arc::new(ShaderValues::new(list))))
    }

    pub(super) fn commit(&mut self, staged: StagedShader) {
        if let Some(values) = self.0.as_mut().filter(|_| !staged.is_empty()) {
            let values = Arc::make_mut(values);
            for (index, row) in staged {
                values.set(index, row);
            }
        }
    }

    pub(super) fn publish(&self, frame: &mut rot_scene::SceneDrawFrame) {
        let shown = frame.shader_values().map(Arc::as_ptr);
        if shown != self.0.as_ref().map(Arc::as_ptr) {
            frame.set_shader_values(self.0.clone());
        }
    }

    fn find(&self, method: &str, name: &str) -> mlua::Result<(&ShaderValues, usize)> {
        let known = self.0.as_deref();
        if let Some(found) = known.and_then(|values| Some((values, values.index(name)?))) {
            return Ok(found);
        }
        let hint = known.map_or_else(
            || "this project has none; add one in Project Settings › Shader Values".into(),
            |values| {
                let names: Vec<_> = values.declared().iter().map(|v| v.name.as_str()).collect();
                format!("use {}", names.join(", "))
            },
        );
        Err(mlua::Error::runtime(format!(
            "{method}: {name:?} is not a Shader Value; {hint}"
        )))
    }

    /// The numbers a value holds, counting sets staged in this pass.
    fn numbers(
        &self,
        staged: &StagedShader,
        name: &str,
    ) -> mlua::Result<(ShaderValueKind, [f32; 4])> {
        let (values, index) = self.find("host.shader.get", name)?;
        let row = staged
            .iter()
            .rev()
            .find(|(known, _)| *known == index)
            .map_or(values.rows()[index], |(_, row)| *row);
        Ok((values.declared()[index].kind, row))
    }

    fn stage(&self, staged: &mut StagedShader, name: &str, numbers: &[f32]) -> mlua::Result<()> {
        let (values, index) = self.find("host.shader.set", name)?;
        let row = pack(name, values.declared()[index].kind, numbers)
            .map_err(|error| mlua::Error::runtime(format!("host.shader.set: {error}")))?;
        staged.retain(|(known, _)| *known != index);
        staged.push((index, row));
        Ok(())
    }
}

/// The number a script wrote, not its nearest `f64`: 0.3 reads back as 0.3.
fn lua_number(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

fn name_of(method: &str, name: Value) -> mlua::Result<String> {
    match name {
        Value::String(name) => Ok(name.to_str()?.to_owned()),
        _ => Err(mlua::Error::runtime(format!(
            "host.shader.{method} takes a Shader Value's name first"
        ))),
    }
}

fn number(name: &str, value: &Value) -> mlua::Result<f32> {
    match value {
        Value::Integer(value) => Ok(*value as f32),
        Value::Number(value) => Ok(*value as f32),
        other => Err(mlua::Error::runtime(format!(
            "host.shader.set: {name:?} takes a number or a table of 2 to 4 numbers, not a {}",
            other.type_name()
        ))),
    }
}

/// `host.shader`.
pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let shader = lua.create_table_with_capacity(0, 2)?;
    shader.raw_set(
        "get",
        lua.create_function(|lua, name: Value| {
            let name = name_of("get", name)?;
            let (kind, row) = current_callback(lua)?
                .scene
                .shader_value(|state, staged| state.numbers(staged, &name))?;
            if kind == ShaderValueKind::Number {
                return Ok(Value::Number(lua_number(row[0])));
            }
            let table =
                lua.create_sequence_from(row[..kind.lanes()].iter().map(|v| lua_number(*v)))?;
            Ok(Value::Table(table))
        })?,
    )?;
    shader.raw_set(
        "set",
        lua.create_function(|lua, (name, value): (Value, Value)| {
            let name = name_of("set", name)?;
            let numbers = match &value {
                Value::Table(table) => {
                    // One past the most a value has, so a longer table is
                    // refused by its size.
                    let count = table.raw_len().min(5);
                    let mut numbers = Vec::with_capacity(count);
                    for index in 1..=count {
                        numbers.push(number(&name, &table.raw_get(index)?)?);
                    }
                    numbers
                }
                value => vec![number(&name, value)?],
            };
            current_callback(lua)?
                .scene
                .shader_value(|state, staged| state.stage(staged, &name, &numbers))
        })?,
    )?;
    read_only_table(lua, &shader)
}
