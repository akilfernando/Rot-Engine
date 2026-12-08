//! Game Variables during Play: the project's typed values that every script
//! shares (`host.vars`). The session holds the committed values; a callback
//! pass stages sets, read back by later sets and gets in the same pass, and
//! the pass commits them with its other scene writes. A value a commit
//! changed reads as `changed` during the next tick.
use mlua::{Lua, Table, Value};
use rot_scene::game_variables::{GameValue, GameVariable};
use std::{collections::BTreeMap, sync::Arc};

use crate::lua_component::{current_callback, read_only_table};

/// The committed values, in the project's order.
#[derive(Clone, Debug, Default)]
pub(crate) struct GameVars {
    variables: Arc<[GameVariable]>,
    values: Vec<GameValue>,
    /// Altered by a commit since the last tick began.
    changed: Vec<bool>,
}

/// Sets staged by a callback pass, by variable index; a later set wins.
pub(crate) type StagedVars = BTreeMap<usize, GameValue>;

impl GameVars {
    /// Every variable at its default.
    pub(crate) fn new(variables: &[GameVariable]) -> Self {
        Self {
            values: variables
                .iter()
                .map(|variable| variable.default.clone())
                .collect(),
            changed: vec![false; variables.len()],
            variables: variables.into(),
        }
    }

    fn index(&self, name: &str) -> mlua::Result<usize> {
        self.variables
            .iter()
            .position(|variable| variable.name == name)
            .ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "Game Variable {name:?} does not exist; add it in Project Settings › Game Variables"
                ))
            })
    }

    /// The committed value of a variable, by name.
    pub(crate) fn value(&self, name: &str) -> Option<&GameValue> {
        let index = self.index(name).ok()?;
        self.values.get(index)
    }

    pub(crate) fn get(&self, staged: &StagedVars, name: &str) -> mlua::Result<GameValue> {
        let index = self.index(name)?;
        Ok(staged.get(&index).unwrap_or(&self.values[index]).clone())
    }

    /// Check a value against the variable's type and stage it.
    pub(crate) fn stage(
        &self,
        staged: &mut StagedVars,
        name: &str,
        value: GameValue,
    ) -> mlua::Result<()> {
        let index = self.index(name)?;
        let ty = self.variables[index].ty;
        if value.ty() != ty {
            return Err(mlua::Error::runtime(format!(
                "Game Variable {name:?} is {}, not {}",
                ty.described(),
                value.ty().described()
            )));
        }
        staged.insert(index, value);
        Ok(())
    }

    pub(crate) fn changed(&self, name: &str) -> mlua::Result<bool> {
        Ok(self.changed[self.index(name)?])
    }

    pub(crate) fn any_changed(&self) -> bool {
        self.changed.contains(&true)
    }

    /// A new tick began: what earlier commits altered has been seen.
    pub(crate) fn begin_tick(&mut self) {
        self.changed.fill(false);
    }

    /// Commit a pass's sets, marking each value that differs.
    pub(crate) fn commit(&mut self, staged: StagedVars) {
        for (index, value) in staged {
            if self.values[index] != value {
                self.values[index] = value;
                self.changed[index] = true;
            }
        }
    }
}

fn from_lua(name: &str, value: Value) -> mlua::Result<GameValue> {
    Ok(match value {
        Value::Boolean(flag) => GameValue::Boolean(flag),
        Value::Integer(number) => GameValue::Number(number as f64),
        Value::Number(number) if number.is_finite() => GameValue::Number(number),
        Value::Number(_) => {
            return Err(mlua::Error::runtime(format!(
                "Game Variable {name:?} needs a finite number"
            )))
        }
        Value::String(text) => GameValue::Text(text.to_str()?.to_owned()),
        other => {
            return Err(mlua::Error::runtime(format!(
                "Game Variable {name:?} holds a number, Boolean or text, not a {}",
                other.type_name()
            )))
        }
    })
}

fn to_lua(lua: &Lua, value: GameValue) -> mlua::Result<Value> {
    Ok(match value {
        GameValue::Boolean(flag) => Value::Boolean(flag),
        // A whole number reads as a Lua integer, so `"Presses: " .. n`
        // shows `3`, not `3.0`.
        GameValue::Number(number)
            if number.fract() == 0.0 && number.abs() < 9.007_199_254_740_992e15 =>
        {
            Value::Integer(number as i64)
        }
        GameValue::Number(number) => Value::Number(number),
        GameValue::Text(text) => Value::String(lua.create_string(text)?),
    })
}

fn name_of(function: &str, name: Value) -> mlua::Result<String> {
    match name {
        Value::String(name) => Ok(name.to_str()?.to_owned()),
        _ => Err(mlua::Error::runtime(format!(
            "host.vars.{function} takes a Game Variable name"
        ))),
    }
}

/// `host.vars`.
pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let vars = lua.create_table_with_capacity(0, 3)?;
    vars.raw_set(
        "get",
        lua.create_function(|lua, name: Value| {
            let name = name_of("get", name)?;
            to_lua(lua, current_callback(lua)?.scene.game_var(&name)?)
        })?,
    )?;
    vars.raw_set(
        "set",
        lua.create_function(|lua, (name, value): (Value, Value)| {
            let name = name_of("set", name)?;
            let value = from_lua(&name, value)?;
            current_callback(lua)?.scene.set_game_var(&name, value)
        })?,
    )?;
    vars.raw_set(
        "changed",
        lua.create_function(|lua, name: Value| {
            let name = name_of("changed", name)?;
            current_callback(lua)?.scene.game_var_changed(&name)
        })?,
    )?;
    read_only_table(lua, &vars)
}
