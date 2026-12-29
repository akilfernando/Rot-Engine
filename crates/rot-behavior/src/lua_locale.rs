//! `host.locale` functions added after `add`, `set`, `language` and `text`:
//! the system's languages, strings with values, numbers for the language and
//! text made safe for a Rich Text. Dates and money are in
//! [`crate::lua_locale_dates`].
use mlua::{Lua, LuaString, Table, Value};
use rot_scene::localization::format::{self, FormatValue, FormatValues};
use rot_scene::localization::number;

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
    locale.raw_set(
        "number",
        lua.create_function(|lua, (value, options): (Value, Option<Table>)| {
            let value = match value {
                Value::Integer(value) => number::Value::Integer(value),
                Value::Number(value) => number::Value::Float(value),
                _ => return Err(mlua::Error::runtime("host.locale.number needs a number")),
            };
            let (style, decimals) = number_options(options)?;
            let language = current_callback(lua)?.scene.locale_language();
            Ok(number::write(value, style, decimals, &language))
        })?,
    )?;
    locale.raw_set(
        "escape",
        lua.create_function(|_, text: LuaString| {
            let text = text.to_str()?;
            Ok(rot_scene::game_ui::rich::escape(text.as_ref()).into_owned())
        })?,
    )?;
    crate::lua_locale_dates::register(lua, locale)
}

/// `host.locale.number`'s options: `style` and `decimals`.
fn number_options(options: Option<Table>) -> mlua::Result<(number::Style, Option<u8>)> {
    let mut style = number::Style::Number;
    let mut decimals = None;
    let Some(options) = options else {
        return Ok((style, decimals));
    };
    for pair in options.pairs::<Value, Value>() {
        let (name, value) = pair?;
        let name = match name {
            Value::String(name) => name.to_str()?.to_string(),
            _ => return Err(mlua::Error::runtime("Option names must be strings")),
        };
        match (name.as_str(), value) {
            ("style", Value::String(value)) => {
                style = number::Style::parse(value.to_str()?.as_ref()).ok_or_else(|| {
                    mlua::Error::runtime("style must be \"number\", \"percent\" or \"duration\"")
                })?;
            }
            ("decimals", Value::Integer(count))
                if (0..=i64::from(number::MAX_DECIMALS)).contains(&count) =>
            {
                decimals = Some(count as u8);
            }
            ("style", _) => {
                return Err(mlua::Error::runtime(
                    "style must be \"number\", \"percent\" or \"duration\"",
                ))
            }
            ("decimals", _) => {
                return Err(mlua::Error::runtime(
                    "decimals must be a whole number from 0 to 9",
                ))
            }
            (other, _) => {
                return Err(mlua::Error::runtime(format!(
                    "Unknown option {other:?}; use style or decimals"
                )))
            }
        }
    }
    if style == number::Style::Duration && decimals.is_some() {
        return Err(mlua::Error::runtime(
            "decimals does not apply to a duration",
        ));
    }
    Ok((style, decimals))
}

/// Values given from a script: names to strings, numbers or date parts.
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
            Value::Table(parts) => {
                let moment = crate::lua_locale_dates::moment_from_parts(&parts)
                    .map_err(|error| mlua::Error::runtime(format!("Value {name}: {error}")))?;
                FormatValue::Moment(moment)
            }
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
                    "Value {name} must be a string, a finite number or date parts"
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
