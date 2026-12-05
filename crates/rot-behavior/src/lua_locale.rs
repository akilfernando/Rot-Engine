//! `host.locale` functions added after `add`, `set`, `language` and `text`:
//! the system's languages and strings with values.
use mlua::{Lua, LuaString, Table, Value};
use rot_scene::localization::format::{self, FormatValue, FormatValues};

use crate::lua_component::{current_callback, push_script_log};
use crate::ScriptLogLevel;

pub(super) fn register(lua: &Lua, locale: &Table) -> mlua::Result<()> {
    locale.raw_set(
        "system",
        lua.create_function(|lua, ()| {
            let system = current_callback(lua)?.scene.locale_system();
            lua.create_sequence_from(system.iter().map(String::as_str))
        })?,
    )?;
    locale.raw_set(
        "format",
        lua.create_function(|lua, (key, values): (LuaString, Option<Table>)| {
            let key = key.to_str()?;
            let values = format_values(values)?;
            let snapshot = current_callback(lua)?;
            let Some(template) = snapshot.scene.locale_text(key.as_ref()) else {
                return Ok(None);
            };
            let language = snapshot.scene.locale_language();
            drop(snapshot);
            let done = format::format(&template, &values, &language);
            report(lua, key.as_ref(), &language, &done.problems)?;
            lua.create_string(done.text.as_ref()).map(Some)
        })?,
    )?;
    Ok(())
}

/// Values given from a script: names to strings or numbers.
pub(crate) fn format_values(table: Option<Table>) -> mlua::Result<FormatValues> {
    let mut values = FormatValues::new();
    let Some(table) = table else {
        return Ok(values);
    };
    for pair in table.pairs::<Value, Value>() {
        let (name, value) = pair?;
        let Value::String(name) = name else {
            return Err(mlua::Error::runtime("Value names must be strings"));
        };
        let name = name.to_str()?.to_string();
        if !format::valid_name(&name) {
            return Err(mlua::Error::runtime(format!(
                "Value name {name:?} must be 1 to 64 letters, digits, _ or ."
            )));
        }
        if values.len() >= format::MAX_VALUES {
            return Err(mlua::Error::runtime("A string takes at most 64 values"));
        }
        let value = match value {
            Value::Integer(number) => FormatValue::Integer(number),
            Value::Number(number) if number.is_finite() => FormatValue::Number(number),
            Value::String(text) => {
                let text = text.to_str()?;
                if text.len() > format::MAX_OUTPUT_BYTES {
                    return Err(mlua::Error::runtime(format!(
                        "Value {name} is longer than 16 KiB"
                    )));
                }
                FormatValue::Text(text.to_string())
            }
            _ => {
                return Err(mlua::Error::runtime(format!(
                    "Value {name} must be a string or a finite number"
                )))
            }
        };
        values.insert(name, value);
    }
    Ok(values)
}

/// Report a string's problems as Console warnings, once each per key,
/// language and problem for the session.
pub(crate) fn report(
    lua: &Lua,
    key: &str,
    language: &str,
    problems: &[String],
) -> mlua::Result<()> {
    for problem in problems {
        let message = format!("String {key} ({language}): {problem}");
        if current_callback(lua)?.scene.locale_report(&message) {
            push_script_log(
                lua,
                ScriptLogLevel::Warning,
                Value::String(lua.create_string(&message)?),
            )?;
        }
    }
    Ok(())
}
