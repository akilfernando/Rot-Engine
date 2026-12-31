//! What a test says must be true. The first check that is not ends the test
//! and names both values.
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value};

use super::read::{method, TestObject};
use super::script::Shared;
use crate::editor_script::truncate;
use crate::lua_debug_draw::number;

/// Deepest table a check compares or shows.
const MAX_DEPTH: usize = 16;
/// Most values one check compares, tables counted with what they hold.
const MAX_COMPARED: usize = 100_000;
/// Most entries of a table a message shows.
const MAX_SHOWN: usize = 16;
const MAX_SHOWN_BYTES: usize = 256;

/// Add the checks to `t`.
pub(super) fn register(lua: &Lua, t: &Table, shared: &Rc<Shared>) -> mlua::Result<()> {
    method(
        lua,
        t,
        shared,
        "expect",
        |lua, shared, mut args: MultiValue| {
            let [value, text] = take(lua, shared, &mut args, 1, "t:expect needs a value")?;
            let text = label(lua, shared, &text, "expect")?;
            if matches!(value, Value::Nil | Value::Boolean(false)) {
                return Err(shared.unequal(lua, text, "true".into(), show(&value)));
            }
            Ok(())
        },
    )?;
    method(
        lua,
        t,
        shared,
        "expect_equal",
        |lua, shared, mut args: MultiValue| {
            let needs = "t:expect_equal needs the actual and the expected value";
            let [actual, expected, text] = take(lua, shared, &mut args, 2, needs)?;
            let text = label(lua, shared, &text, "expect_equal")?;
            let mut left = MAX_COMPARED;
            match equal(&actual, &expected, 0, &mut left)? {
                Some(true) => Ok(()),
                Some(false) => Err(shared.unequal(lua, text, show(&expected), show(&actual))),
                None => Err(shared.misuse(
                    lua,
                    "t:expect_equal cannot compare tables this large or deep",
                )),
            }
        },
    )?;
    method(
        lua,
        t,
        shared,
        "expect_near",
        |lua, shared, mut args: MultiValue| {
            let needs = "t:expect_near needs the actual value, the expected value and a tolerance";
            let [actual, expected, tolerance, text] = take(lua, shared, &mut args, 3, needs)?;
            let text = label(lua, shared, &text, "expect_near")?;
            let Some(tolerance) =
                number(&tolerance).filter(|most| most.is_finite() && *most >= 0.0)
            else {
                return Err(shared.misuse(lua, "t:expect_near needs a tolerance of 0 or more"));
            };
            let Some(wanted) = numbers(&expected) else {
                return Err(
                    shared.misuse(lua, "t:expect_near compares numbers or lists of numbers")
                );
            };
            let near = numbers(&actual).is_some_and(|(list, actual)| {
                (list, actual.len()) == (wanted.0, wanted.1.len())
                    && actual.iter().zip(&wanted.1).all(|(actual, wanted)| {
                        actual == wanted || (actual - wanted).abs() <= tolerance
                    })
            });
            if near {
                return Ok(());
            }
            let expected = format!("{} within {tolerance}", show(&expected));
            Err(shared.unequal(lua, text, expected, show(&actual)))
        },
    )
}

/// The arguments of a check, `nil` for those left out. Leaving out one of
/// the first `needed` is an error: `t:expect_equal(a)` would compare with
/// `nil` and could pass.
fn take<const N: usize>(
    lua: &Lua,
    shared: &Shared,
    args: &mut MultiValue,
    needed: usize,
    needs: &str,
) -> mlua::Result<[Value; N]> {
    if args.len() < needed {
        return Err(shared.misuse(lua, needs));
    }
    Ok(std::array::from_fn(|_| {
        args.pop_front().unwrap_or(Value::Nil)
    }))
}

fn label(lua: &Lua, shared: &Shared, text: &Value, name: &str) -> mlua::Result<Option<String>> {
    match text {
        Value::Nil => Ok(None),
        Value::String(text) => Ok(Some(truncate(text.to_string_lossy(), MAX_SHOWN_BYTES))),
        _ => Err(shared.misuse(lua, format!("t:{name} takes a text as its last value"))),
    }
}

/// A number, or a list of them, and whether it is a list.
fn numbers(value: &Value) -> Option<(bool, Vec<f64>)> {
    match value {
        Value::Table(list) if list.raw_len() > 0 && list.raw_len() <= MAX_COMPARED => (1..=list
            .raw_len())
            .map(|index| number(&list.raw_get::<Value>(index).ok()?))
            .collect::<Option<_>>()
            .map(|numbers| (true, numbers)),
        value => number(value).map(|number| (false, vec![number])),
    }
}

/// Whether two values are the same: tables by what they hold, objects by
/// which object they are. `None` when there is too much to compare.
fn equal(a: &Value, b: &Value, depth: usize, left: &mut usize) -> mlua::Result<Option<bool>> {
    if let (Some(a), Some(b)) = (number(a), number(b)) {
        return Ok(Some(a == b));
    }
    match (a, b) {
        (Value::UserData(a), Value::UserData(b)) => {
            let (a, b) = (a.borrow::<TestObject>(), b.borrow::<TestObject>());
            Ok(Some(matches!((a, b), (Ok(a), Ok(b)) if *a == *b)))
        }
        (Value::Table(a), Value::Table(b)) if a.to_pointer() != b.to_pointer() => {
            if depth == MAX_DEPTH {
                return Ok(None);
            }
            let mut entries = 0usize;
            for pair in a.pairs::<Value, Value>() {
                let (key, value) = pair?;
                if *left == 0 {
                    return Ok(None);
                }
                *left -= 1;
                entries += 1;
                match equal(&value, &b.raw_get::<Value>(key)?, depth + 1, left)? {
                    Some(true) => {}
                    other => return Ok(other),
                }
            }
            for pair in b.pairs::<Value, Value>() {
                pair?;
                if entries == 0 {
                    return Ok(Some(false));
                }
                entries -= 1;
            }
            Ok(Some(entries == 0))
        }
        (a, b) => Ok(Some(a == b)),
    }
}

/// A value as a message shows it.
fn show(value: &Value) -> String {
    let mut text = String::new();
    write(value, 0, &mut text);
    truncate(text, MAX_SHOWN_BYTES)
}

fn write(value: &Value, depth: usize, out: &mut String) {
    // Longer text is cut off anyway.
    if out.len() > MAX_SHOWN_BYTES {
        return;
    }
    match value {
        Value::Nil => out.push_str("nil"),
        Value::Boolean(value) => out.push_str(&value.to_string()),
        Value::Integer(value) => out.push_str(&value.to_string()),
        Value::Number(value) => out.push_str(&value.to_string()),
        Value::String(value) => {
            let value = truncate(value.to_string_lossy(), MAX_SHOWN_BYTES);
            out.push_str(&format!("{value:?}"));
        }
        Value::Table(_) if depth == 3 => out.push_str("{...}"),
        Value::Table(table) => {
            out.push('{');
            let length = table.raw_len();
            for index in 1..=length.min(MAX_SHOWN) {
                if index > 1 {
                    out.push_str(", ");
                }
                let item = table.raw_get::<Value>(index).unwrap_or(Value::Nil);
                write(&item, depth + 1, out);
            }
            // Named entries in name order: Lua's own changes between runs.
            let mut named: Vec<_> = table
                .pairs::<Value, Value>()
                .take(1_000)
                .flatten()
                .filter(|(key, _)| {
                    !matches!(key, Value::Integer(index) if (1..=length as i64).contains(index))
                })
                .map(|(key, value)| (key_text(&key), value))
                .collect();
            named.sort_by(|(a, _), (b, _)| a.cmp(b));
            let more = length > MAX_SHOWN || named.len() > MAX_SHOWN;
            for (index, (key, value)) in named.into_iter().take(MAX_SHOWN).enumerate() {
                if index > 0 || length > 0 {
                    out.push_str(", ");
                }
                out.push_str(&key);
                out.push_str(" = ");
                write(&value, depth + 1, out);
            }
            out.push_str(if more { ", ...}" } else { "}" });
        }
        Value::UserData(object) => match object.borrow::<TestObject>() {
            Ok(object) => out.push_str(&object.describe()),
            Err(_) => out.push_str("userdata"),
        },
        other => out.push_str(&format!("a {}", other.type_name())),
    }
}

/// The key of a named entry. What a table used as a key holds is left out: it
/// may hold itself.
fn key_text(key: &Value) -> String {
    match key {
        Value::String(key) => truncate(key.to_string_lossy(), MAX_SHOWN_BYTES),
        Value::Table(_) => "[{...}]".into(),
        key => format!("[{}]", show(key)),
    }
}
