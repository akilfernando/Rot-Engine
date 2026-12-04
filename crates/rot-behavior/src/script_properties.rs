//! Properties are evaluated by Lua. Source tokens only recover the order of
//! named fields in a literal, which Lua's table iteration does not preserve.

use std::collections::BTreeMap;

use mlua::{Lua, Table, Value};
use rot_scene::component_scene::ScriptFile;
use rot_scene::{PropertyValue, SoundRef};

use crate::{Diagnostic, DiagnosticCode, Engine, Limits, Phase};

pub(super) type Defaults = BTreeMap<String, PropertyValue>;

pub(super) fn defaults(module: &Table) -> mlua::Result<Option<Defaults>> {
    let table: Option<Table> = module.raw_get("properties")?;
    table
        .map(|table| declared(table, "script property", rot_scene::MAX_PROPERTIES))
        .transpose()
}

/// Read a table of fields with the Script property rules: each field's
/// default value gives its type. `noun` names a field in errors.
pub(super) fn declared(table: Table, noun: &str, limit: usize) -> mlua::Result<Defaults> {
    let invalid = |name: &str| invalid(noun, name);
    let mut defaults = BTreeMap::new();
    for field in table.pairs::<mlua::LuaString, Value>() {
        let (name, value) = field?;
        let name = name.to_str()?.to_owned();
        rot_scene::validate_id(&name)
            .map_err(|error| mlua::Error::runtime(format!("{noun} {name:?}: {error}")))?;
        let value = match value {
            Value::Number(value) => PropertyValue::Number(value),
            Value::Integer(value) => PropertyValue::Number(value as f64),
            Value::Boolean(value) => PropertyValue::Bool(value),
            Value::String(value) => match value.to_str()?.as_ref() {
                "object" => PropertyValue::ObjectRef(None),
                "asset" => PropertyValue::AssetRef(None),
                "prefab" => PropertyValue::PrefabRef(None),
                "scene" => PropertyValue::SceneRef(None),
                "sound" => PropertyValue::SoundRef(SoundRef {
                    asset_id: None,
                    gain: 1.0,
                    playback: Default::default(),
                }),
                value => PropertyValue::Text(value.into()),
            },
            // A table of strings, indexed from 1 without gaps, is a list.
            Value::Table(table) if matches!(table.raw_get::<Value>(1)?, Value::String(_)) => {
                let length = table.raw_len();
                let mut entries = Vec::with_capacity(length);
                for pair in table.pairs::<Value, Value>() {
                    let (Value::Integer(index), Value::String(entry)) = pair? else {
                        return Err(invalid(&name));
                    };
                    if index != entries.len() as i64 + 1 {
                        return Err(invalid(&name));
                    }
                    entries.push(entry.to_str()?.to_owned());
                }
                if entries.len() != length {
                    return Err(invalid(&name));
                }
                PropertyValue::TextList(entries)
            }
            Value::Table(table) => {
                let mut vector = [0.0; 3];
                let mut count = 0;
                for pair in table.pairs::<Value, Value>() {
                    let (Value::Integer(index @ 1..=3), value) = pair? else {
                        return Err(invalid(&name));
                    };
                    vector[(index - 1) as usize] = match value {
                        Value::Integer(value) => value as f64,
                        Value::Number(value) => value,
                        _ => return Err(invalid(&name)),
                    };
                    count += 1;
                }
                if count != 3 {
                    return Err(invalid(&name));
                }
                PropertyValue::Vec3(vector)
            }
            _ => return Err(invalid(&name)),
        };
        value
            .validate()
            .map_err(|error| mlua::Error::runtime(format!("{noun} {name:?}: {error}")))?;
        defaults.insert(name, value);
        if defaults.len() > limit {
            return Err(mlua::Error::runtime(format!("{noun} limit exceeded")));
        }
    }
    Ok(defaults)
}

fn invalid(noun: &str, name: &str) -> mlua::Error {
    mlua::Error::runtime(format!(
        "{noun} {name:?} needs a number, Boolean, string, three-number vector or list of strings"
    ))
}

/// Discover properties using the same sandbox and require rules as Play.
/// Use a separate VM so evaluation cannot change a running game's state.
pub fn inspect_script_properties(
    file: &ScriptFile,
    modules: BTreeMap<String, ScriptFile>,
) -> Result<Option<Vec<(String, PropertyValue)>>, Diagnostic> {
    // Start the budget before evaluating the untrusted project file.
    let mut engine = Engine::new(Limits::default())?;
    engine.project_modules.borrow_mut().files = modules;
    engine.begin()?;
    let main = engine.compile_lua(&file.asset_id, &file.text)?;
    let evaluate = || -> mlua::Result<Option<Defaults>> {
        let environment = engine.component_cache.new_environment(&engine.lua)?;
        crate::lua_modules::install_require(
            &engine.lua,
            &environment,
            &file.path,
            &engine.project_modules,
            &engine.component_cache,
        )?;
        main.set_environment(environment)?;
        let module = main.call::<Table>(())?;
        defaults(&module)
    };
    evaluate()
        .map(|defaults| {
            defaults.map(|values| ordered(&engine.lua, &file.text, "properties", values))
        })
        .map_err(|error| engine.error(error, Phase::Module, DiagnosticCode::Runtime))
}

/// The fields in the order the `key = { ... }` literal in `source` writes
/// them. Fields built in code follow in name order.
pub(super) fn ordered(
    lua: &Lua,
    source: &str,
    key: &str,
    mut values: Defaults,
) -> Vec<(String, PropertyValue)> {
    let tokens = tokens(source);
    let mut fields = Vec::with_capacity(values.len());
    for (index, token) in tokens.iter().enumerate() {
        let opening = match *token {
            token if token == key && tokens.get(index + 1..index + 3) == Some(&["=", "{"]) => {
                index + 3
            }
            "[" if tokens
                .get(index + 1)
                .is_some_and(|token| literal(lua, token).as_deref() == Some(key))
                && tokens.get(index + 2..index + 5) == Some(&["]", "=", "{"]) =>
            {
                index + 5
            }
            _ => continue,
        };
        // Expressions inside a field can contain table literals, argument lists
        // and bracketed expressions. Only keys at the outer field level count.
        let mut nested = 0;
        let mut new_field = true;
        for (offset, &token) in tokens[opening..].iter().enumerate() {
            let rest = &tokens[opening + offset..];
            if new_field {
                let name = if rest.get(1) == Some(&"=") {
                    Some(token.to_owned())
                } else if token == "[" && rest.get(2..4) == Some(&["]", "="]) {
                    literal(lua, rest[1])
                } else {
                    None
                };
                if let Some(name) = name {
                    if let Some(value) = values.remove(&name) {
                        fields.push((name, value));
                    }
                }
            }
            new_field = false;
            match token {
                "}" if nested == 0 => break,
                "{" | "(" | "[" | "function" => nested += 1,
                "}" | ")" | "]" | "end" if nested > 0 => nested -= 1,
                "," | ";" if nested == 0 => new_field = true,
                _ => {}
            }
        }
    }
    // Programmatically constructed fields have no source declaration order.
    fields.extend(values);
    fields
}

fn literal(lua: &Lua, token: &str) -> Option<String> {
    if !token.starts_with(['"', '\'', '[']) || token.len() == 1 {
        return None;
    }
    lua.load(format!("return {token}"))
        .set_mode(crate::ChunkMode::Text)
        .eval()
        .ok()
}

fn long_string_len(text: &str) -> Option<usize> {
    let opening = text.strip_prefix('[')?;
    let equals = opening.bytes().take_while(|&byte| byte == b'=').count();
    let content = opening[equals..].strip_prefix('[')?;
    let closing = format!("]{}]", "=".repeat(equals));
    Some(
        content
            .find(&closing)
            .map_or(text.len(), |end| equals + 2 + end + closing.len()),
    )
}

fn tokens(mut remaining: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    loop {
        remaining = remaining.trim_start();
        let Some(first) = remaining.chars().next() else {
            return tokens;
        };
        if let Some(comment) = remaining.strip_prefix("--") {
            let len = long_string_len(comment)
                .unwrap_or_else(|| comment.find('\n').unwrap_or(comment.len()));
            remaining = &comment[len..];
            continue;
        }
        let len = if first == '\'' || first == '"' {
            let mut escaped = false;
            let end = remaining[1..].char_indices().find(|&(_, ch)| {
                if escaped {
                    escaped = false;
                    false
                } else if ch == '\\' {
                    escaped = true;
                    false
                } else {
                    ch == first
                }
            });
            end.map_or(remaining.len(), |(index, _)| index + 2)
        } else if let Some(len) = long_string_len(remaining) {
            len
        } else if first == '_' || first.is_ascii_alphanumeric() {
            remaining
                .bytes()
                .take_while(|&byte| byte == b'_' || byte.is_ascii_alphanumeric())
                .count()
        } else {
            first.len_utf8()
        };
        let (token, rest) = remaining.split_at(len);
        tokens.push(token);
        remaining = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_executed_but_static_fields_keep_source_order() {
        let file = ScriptFile {
            asset_id: "test".into(),
            path: "Assets/example.lua".into(),
            text: r#"
                -- properties = { boolean = false }
                local module = { ["properties"] = {
                    label = [=[Player, }, { trailing]=],
                    offset = {0, math.max(1, 2), 0},
                    ["target"] = "object"; boolean = true,
                } }
                module.properties.b = "asset"
                module.properties.a = 5 + 1
                return module
            "#
            .into(),
        };
        let fields = inspect_script_properties(&file, BTreeMap::new())
            .unwrap()
            .unwrap();
        assert_eq!(
            fields,
            [
                (
                    "label".into(),
                    PropertyValue::Text("Player, }, { trailing".into())
                ),
                ("offset".into(), PropertyValue::Vec3([0.0, 2.0, 0.0])),
                ("target".into(), PropertyValue::ObjectRef(None)),
                ("boolean".into(), PropertyValue::Bool(true)),
                ("a".into(), PropertyValue::Number(6.0)),
                ("b".into(), PropertyValue::AssetRef(None)),
            ]
        );
    }

    fn inspect(properties: &str) -> Result<Vec<(String, PropertyValue)>, String> {
        let file = ScriptFile {
            asset_id: "list".into(),
            path: "Assets/list.lua".into(),
            text: format!(
                "return {{ properties = {{ {properties} }}, on_start = function() end }}"
            ),
        };
        inspect_script_properties(&file, BTreeMap::new())
            .map(Option::unwrap)
            .map_err(|error| error.message)
    }

    #[test]
    fn a_table_of_strings_declares_a_text_list_and_three_numbers_stay_a_vector() {
        let list = |entries: &[&str]| {
            PropertyValue::TextList(entries.iter().map(|entry| (*entry).to_owned()).collect())
        };
        assert_eq!(
            inspect(r#"lines = { "Hello", "Mind the gap", "object" }, one = { "solo" }, offset = { 1, 2, 3 }"#)
                .unwrap(),
            [
                // Inside a list "object" is only a word.
                ("lines".into(), list(&["Hello", "Mind the gap", "object"])),
                ("one".into(), list(&["solo"])),
                ("offset".into(), PropertyValue::Vec3([1.0, 2.0, 3.0])),
            ]
        );
        for refused in [
            r#"mixed = { "a", 2 }"#,
            r#"keyed = { "a", extra = "b" }"#,
            r#"gap = { [1] = "a", [3] = "c" }"#,
            "empty = {}",
            "four = { 1, 2, 3, 4 }",
            r#"nested = { { "a" } }"#,
        ] {
            let error = inspect(refused).unwrap_err();
            assert!(
                error.contains("three-number vector or list of strings"),
                "{refused}: {error}"
            );
        }
        let long = format!(
            "long = {{ \"{}\" }}",
            "x".repeat(rot_scene::MAX_PROPERTY_TEXT_BYTES + 1)
        );
        assert!(inspect(&long).unwrap_err().contains("entry exceeds"));
    }
}
