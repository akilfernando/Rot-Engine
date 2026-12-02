//! Lua values to and from JSON, under limits each caller chooses. Used by
//! network payloads, Save data and editor scripts.
use mlua::{Lua, Value};
use serde_json::{Map, Number, Value as Json};

/// Bounds on a value converted from Lua, and the noun its errors use.
pub(crate) struct JsonLimits {
    /// Plural messages append "s": "network payload" becomes "network payloads".
    pub noun: &'static str,
    pub depth: usize,
    pub entries: usize,
    pub string_bytes: usize,
}

/// A plain Lua value as JSON. Tables use either string keys or a sequence
/// from 1 without gaps; an empty table is an object.
pub(crate) fn to_json(value: &Value, limits: &JsonLimits) -> mlua::Result<Json> {
    to_json_at(value, 0, &mut 0, limits)
}

fn to_json_at(
    value: &Value,
    depth: usize,
    entries: &mut usize,
    limits: &JsonLimits,
) -> mlua::Result<Json> {
    let noun = limits.noun;
    let fail = |message: String| Err(mlua::Error::runtime(message));
    Ok(match value {
        Value::Nil => Json::Null,
        Value::Boolean(value) => Json::Bool(*value),
        Value::Integer(value) => Json::Number((*value).into()),
        Value::Number(value) => match Number::from_f64(*value) {
            Some(number) => Json::Number(number),
            None => return fail(format!("{noun} numbers must be finite")),
        },
        Value::String(text) => Json::String(string(text, limits)?),
        Value::Table(table) => {
            if table.metatable().is_some() {
                return fail(format!("{noun} tables must not have metatables"));
            }
            let mut fields = Map::new();
            let mut items = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                *entries += 1;
                if *entries > limits.entries {
                    return fail(format!(
                        "{noun}s hold at most {} table entries",
                        limits.entries
                    ));
                }
                if depth >= limits.depth {
                    return fail(format!("{noun}s nest at most {} tables deep", limits.depth));
                }
                let value = to_json_at(&value, depth + 1, entries, limits)?;
                match key {
                    Value::String(key) if items.is_empty() => {
                        fields.insert(string(&key, limits)?, value);
                    }
                    Value::Integer(index) if fields.is_empty() && index > 0 => {
                        items.push((index, value));
                    }
                    _ => {
                        return fail(format!(
                            "{noun} tables use either string keys or a sequence"
                        ))
                    }
                }
            }
            if items.is_empty() {
                Json::Object(fields)
            } else {
                items.sort_unstable_by_key(|(index, _)| *index);
                if items
                    .last()
                    .is_some_and(|(last, _)| *last != items.len() as i64)
                {
                    return fail(format!("{noun} sequences must have no gaps"));
                }
                Json::Array(items.into_iter().map(|(_, value)| value).collect())
            }
        }
        Value::UserData(_) => {
            return fail(format!(
                "{noun}s cannot carry Object handles; send an id or a name"
            ))
        }
        _ => {
            return fail(format!(
                "{noun}s support nil, booleans, numbers, strings and plain tables"
            ))
        }
    })
}

fn string(text: &mlua::LuaString, limits: &JsonLimits) -> mlua::Result<String> {
    if text.as_bytes().len() > limits.string_bytes {
        return Err(mlua::Error::runtime(format!(
            "{} strings are at most {} bytes",
            limits.noun, limits.string_bytes
        )));
    }
    Ok(text.to_str()?.to_owned())
}

/// JSON as plain Lua tables. `null` becomes nil unless `null_error` names
/// why the caller cannot accept it.
pub(crate) fn to_lua(lua: &Lua, value: &Json, null_error: Option<&str>) -> mlua::Result<Value> {
    Ok(match value {
        Json::Null => match null_error {
            Some(message) => return Err(mlua::Error::runtime(message.to_owned())),
            None => Value::Nil,
        },
        Json::Bool(value) => Value::Boolean(*value),
        Json::Number(number) => match number.as_i64() {
            Some(value) => Value::Integer(value),
            None => Value::Number(number.as_f64().unwrap_or(0.0)),
        },
        Json::String(text) => Value::String(lua.create_string(text)?),
        Json::Array(values) => {
            let table = lua.create_table_with_capacity(values.len(), 0)?;
            for (index, value) in values.iter().enumerate() {
                table.raw_set(index + 1, to_lua(lua, value, null_error)?)?;
            }
            Value::Table(table)
        }
        Json::Object(fields) => {
            let table = lua.create_table_with_capacity(0, fields.len())?;
            for (key, value) in fields {
                table.raw_set(key.as_str(), to_lua(lua, value, null_error)?)?;
            }
            Value::Table(table)
        }
    })
}
