//! Shared values on Net Sync objects: `host.net.set_value` and
//! `host.net.value`.
//!
//! The game that controls an object sets small named values on it; the
//! host keeps the session's table and gives it to games that join. A set
//! is staged like every `host.net` call: the setter reads it at once, and
//! a failed tick sends nothing. Outside a session values stay in this game.
use crate::net_share::Limit;
use mlua::{Lua, Value};
use rot_scene::component_scene::Component;
use serde_json::{Number, Value as Json};

use crate::lua_component::{current_callback, live_object_id};
use crate::lua_json::to_lua;
use crate::net::{
    check_value_key, same_net_value, NetCommand, FOR_OTHERS, MAX_COMMANDS_PER_TICK,
    MAX_VALUES_PER_OBJECT, MAX_VALUE_NUMBERS, MAX_VALUE_SETS_PER_TICK, MAX_VALUE_TEXT_BYTES,
};

/// The ID of an object with Net Sync, or an error naming `call`.
pub(super) fn synced_object(lua: &Lua, object: &Value, call: &str) -> mlua::Result<String> {
    let id = live_object_id(lua, object, call)?;
    let snapshot = current_callback(lua)?;
    let synced = snapshot.lookup.ids.get(&id).is_some_and(|&index| {
        snapshot.lookup.scene.objects[index]
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::NetSync(_)))
    });
    if !synced {
        return Err(mlua::Error::runtime(format!(
            "{call} requires an object with Net Sync"
        )));
    }
    Ok(id)
}

fn key_text(key: &Value, call: &str) -> mlua::Result<String> {
    let key = match key {
        Value::String(key) => key.to_str()?.to_owned(),
        _ => {
            return Err(mlua::Error::runtime(format!(
                "{call} requires a key string"
            )))
        }
    };
    check_value_key(&key)
        .map(|()| key)
        .map_err(|error| mlua::Error::runtime(format!("{call}: {error}")))
}

fn number(value: f64) -> mlua::Result<Json> {
    Number::from_f64(value)
        .map(Json::Number)
        .ok_or_else(|| mlua::Error::runtime("host.net.set_value numbers must be finite"))
}

/// A script's value as JSON: nil, a boolean, a finite number, a string up
/// to 256 bytes or a sequence of 1 to 4 numbers.
fn to_value(value: &Value) -> mlua::Result<Json> {
    let shape = || {
        mlua::Error::runtime(format!(
            "host.net.set_value takes nil, a boolean, a number, a string or a list of 1 to {MAX_VALUE_NUMBERS} numbers"
        ))
    };
    Ok(match value {
        Value::Nil => Json::Null,
        Value::Boolean(value) => Json::Bool(*value),
        Value::Integer(value) => Json::from(*value),
        Value::Number(value) => number(*value)?,
        Value::String(text) => {
            if text.as_bytes().len() > MAX_VALUE_TEXT_BYTES {
                return Err(mlua::Error::runtime(format!(
                    "host.net.set_value strings are at most {MAX_VALUE_TEXT_BYTES} bytes"
                )));
            }
            Json::String(text.to_str()?.to_owned())
        }
        Value::Table(table) => {
            if table.metatable().is_some() {
                return Err(shape());
            }
            let mut numbers = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let Value::Integer(index) = key else {
                    return Err(shape());
                };
                if !(1..=MAX_VALUE_NUMBERS as i64).contains(&index) {
                    return Err(shape());
                }
                let value = match value {
                    Value::Integer(value) => Json::from(value),
                    Value::Number(value) => number(value)?,
                    _ => return Err(shape()),
                };
                numbers.push((index, value));
            }
            numbers.sort_unstable_by_key(|(index, _)| *index);
            let gapless = numbers
                .iter()
                .enumerate()
                .all(|(at, (index, _))| *index == at as i64 + 1);
            if numbers.is_empty() || !gapless {
                return Err(shape());
            }
            Json::Array(numbers.into_iter().map(|(_, value)| value).collect())
        }
        _ => return Err(shape()),
    })
}

/// `host.net.set_value(object, key, value)`.
pub(super) fn set_value(
    lua: &Lua,
    (object, key, value): (Value, Value, Value),
) -> mlua::Result<()> {
    const CALL: &str = "host.net.set_value";
    let object = synced_object(lua, &object, CALL)?;
    let key = key_text(&key, CALL)?;
    let value = to_value(&value)?;
    let snapshot = current_callback(lua)?;
    let state = &snapshot.scene.net().state;
    if let Some(owner) = state
        .owner(&object)
        .filter(|owner| Some(*owner) != state.id)
    {
        return Err(mlua::Error::runtime(format!(
            "{CALL}: peer {owner} controls this object; only that game can set its values"
        )));
    }
    let committed = state.values.get(&object);
    let shares = &snapshot.shares;
    // Keys that other games set do not count, nor do those this game set
    // for their messages: a player cannot use up the rest.
    let for_others = !shares.work().is_own();
    let setter = if for_others { FOR_OTHERS } else { state.me() };
    snapshot.scene.net_writes(|writes| {
        let commands = &mut writes.commands;
        // This tick's sets of the object, in order, over the committed ones.
        let mut keys: Vec<&str> = committed
            .into_iter()
            .flatten()
            .filter(|(_, (_, by))| *by == setter)
            .map(|(key, _)| key.as_str())
            .collect();
        let mut current = committed
            .and_then(|keys| keys.get(&key))
            .map(|(value, _)| value);
        let mut staged = None;
        let mut sets = 0;
        for (at, command) in commands.iter().enumerate() {
            let NetCommand::Value {
                object: queued,
                key: queued_key,
                value: queued_value,
            } = command
            else {
                continue;
            };
            sets += 1;
            if *queued != object {
                continue;
            }
            match keys.iter().position(|known| known == queued_key) {
                Some(index) if queued_value.is_null() => {
                    keys.swap_remove(index);
                }
                None if !queued_value.is_null()
                    && writes
                        .for_others
                        .iter()
                        .any(|(set, key)| *set == object && key == queued_key)
                        == for_others =>
                {
                    keys.push(queued_key);
                }
                _ => {}
            }
            if *queued_key == key {
                current = Some(queued_value).filter(|value| !value.is_null());
                staged = Some(at);
            }
        }
        if current.is_some_and(|current| same_net_value(current, &value))
            || (current.is_none() && value.is_null())
        {
            return Ok(());
        }
        if current.is_none() && keys.len() >= MAX_VALUES_PER_OBJECT {
            return Err(mlua::Error::runtime(format!(
                "{CALL}: an object holds at most {MAX_VALUES_PER_OBJECT} values"
            )));
        }
        // A second set of a key this tick replaces the first.
        if let Some(at) = staged {
            let NetCommand::Value { value: queued, .. } = &mut commands[at] else {
                unreachable!("staged index names a Value");
            };
            *queued = value;
            writes.note_value(object, key, for_others);
            return Ok(());
        }
        if shares.used(Limit::ValueSets, sets) >= MAX_VALUE_SETS_PER_TICK {
            return Err(mlua::Error::runtime(format!(
                "{CALL} sets at most {MAX_VALUE_SETS_PER_TICK} values a tick"
            )));
        }
        if shares.used(Limit::NetCalls, commands.len()) >= MAX_COMMANDS_PER_TICK {
            return Err(mlua::Error::runtime(
                "host.net accepts at most 256 calls per tick",
            ));
        }
        shares.note(Limit::NetCalls, 1);
        shares.note(Limit::ValueSets, 1);
        commands.push(NetCommand::Value {
            object: object.clone(),
            key: key.clone(),
            value,
        });
        writes.note_value(object, key, for_others);
        Ok(())
    })
}

/// `host.net.value(object, key)`: this tick's set, else the value at the
/// start of the tick.
pub(super) fn value(lua: &Lua, (object, key): (Value, Value)) -> mlua::Result<Value> {
    const CALL: &str = "host.net.value";
    let object = synced_object(lua, &object, CALL)?;
    let key = key_text(&key, CALL)?;
    let snapshot = current_callback(lua)?;
    let staged = snapshot.scene.net_commands(|commands| {
        commands.iter().rev().find_map(|command| match command {
            NetCommand::Value {
                object: queued,
                key: queued_key,
                value,
            } if *queued == object && *queued_key == key => Some(value.clone()),
            _ => None,
        })
    });
    match staged {
        Some(value) => to_lua(lua, &value, None),
        None => match snapshot.scene.net().state.value(&object, &key) {
            Some(value) => to_lua(lua, value, None),
            None => Ok(Value::Nil),
        },
    }
}
