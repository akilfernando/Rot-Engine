//! `host.locale.date`, `date_parts` and `currency`: dates, times and money
//! written for the current language. A script says which zone it means; the
//! player's own is what the host gave the session, and UTC when it gave
//! none, so a Play Check never depends on the machine.
use mlua::{Lua, LuaString, Table, Value};
use rot_scene::localization::currency::{self, CurrencyCode};
use rot_scene::localization::date::{self, DateStyle, Moment};
use rot_scene::localization::number;

use crate::lua_component::current_callback;

const DATE_NEEDS: &str =
    "A date needs a number of seconds since 1970 or a table with year, month and day";
const ZONE: &str = "The zone must be \"utc\", \"local\" or whole minutes from -1440 to 1440";

pub(super) fn register(lua: &Lua, locale: &Table) -> mlua::Result<()> {
    locale.raw_set(
        "date",
        lua.create_function(
            |lua, (value, style, zone): (Value, Option<LuaString>, Value)| {
                let style = match style {
                    None => DateStyle::Short,
                    Some(style) => DateStyle::parse(style.to_str()?.as_ref()).ok_or_else(|| {
                        mlua::Error::runtime(
                            "The date style must be \"short\", \"long\", \"time\" or \
                             \"date and time\"",
                        )
                    })?,
                };
                let moment = match value {
                    Value::Table(_) if !zone.is_nil() => {
                        return Err(mlua::Error::runtime(
                            "A table of date parts is written as it is and takes no zone",
                        ))
                    }
                    Value::Table(parts) => {
                        moment_from_parts(&parts).map_err(mlua::Error::runtime)?
                    }
                    value => moment_from_seconds(lua, &value, &zone)?,
                };
                let language = current_callback(lua)?.scene.locale_language();
                Ok(date::write(moment, style, &language))
            },
        )?,
    )?;
    locale.raw_set(
        "date_parts",
        lua.create_function(|lua, (seconds, zone): (Value, Value)| {
            let moment = moment_from_seconds(lua, &seconds, &zone)?;
            lua.create_table_from(moment.parts())
        })?,
    )?;
    locale.raw_set(
        "currency",
        lua.create_function(|lua, (amount, code): (Value, LuaString)| {
            let amount = match amount {
                Value::Integer(amount) => number::Value::Integer(amount),
                Value::Number(amount) if amount.is_finite() => number::Value::Float(amount),
                _ => {
                    return Err(mlua::Error::runtime(
                        "host.locale.currency needs a finite number",
                    ))
                }
            };
            let code = CurrencyCode::parse(code.to_str()?.as_ref()).ok_or_else(|| {
                mlua::Error::runtime("A currency code is three letters, such as \"EUR\"")
            })?;
            let language = current_callback(lua)?.scene.locale_language();
            Ok(currency::write(amount, code, &language))
        })?,
    )
}

/// The clock in `zone` this many seconds after 1970-01-01 00:00 UTC.
fn moment_from_seconds(lua: &Lua, value: &Value, zone: &Value) -> mlua::Result<Moment> {
    let seconds = match value {
        Value::Integer(seconds) => *seconds,
        // `as` saturates, which is out of range either way.
        Value::Number(seconds) if seconds.is_finite() => seconds.floor() as i64,
        _ => return Err(mlua::Error::runtime(DATE_NEEDS)),
    };
    let offset = match zone {
        Value::Nil => 0,
        Value::String(zone) => match zone.to_str()?.as_ref() {
            "utc" => 0,
            "local" => current_callback(lua)?.scene.local_offset(seconds),
            _ => return Err(mlua::Error::runtime(ZONE)),
        },
        Value::Integer(minutes) if (-1440..=1440).contains(minutes) => *minutes as i32 * 60,
        _ => return Err(mlua::Error::runtime(ZONE)),
    };
    seconds
        .checked_add(offset.into())
        .and_then(Moment::from_seconds)
        .ok_or_else(|| mlua::Error::runtime("A date must be in the years 1 to 9999"))
}

/// A table with `year`, `month` and `day`, and `hour`, `minute` and `second`
/// that are 0 when left out.
pub(crate) fn moment_from_parts(table: &Table) -> Result<Moment, String> {
    const NAMES: [&str; 6] = ["year", "month", "day", "hour", "minute", "second"];
    let mut parts = [None; 6];
    for pair in table.pairs::<Value, Value>() {
        let (name, value) = pair.map_err(|error| error.to_string())?;
        let index = match &name {
            Value::String(name) => NAMES.iter().position(|known| name == known),
            _ => None,
        };
        let Some(index) = index else {
            return Err("A date's parts are year, month, day, hour, minute and second".into());
        };
        parts[index] = Some(match value {
            Value::Integer(value) => value,
            Value::Number(value) if value.fract() == 0.0 => value as i64,
            _ => return Err(format!("{} must be a whole number", NAMES[index])),
        });
    }
    let [Some(year), Some(month), Some(day), hour, minute, second] = parts else {
        return Err(DATE_NEEDS.into());
    };
    let clock = [hour, minute, second].map(|part| part.unwrap_or(0));
    Moment::new([year, month, day], clock)
}
