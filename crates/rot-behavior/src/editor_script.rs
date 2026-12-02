//! Editor scripts: project Lua files in `Editor/` that edit the open scene
//! when the creator runs them from the Tools menu. They use the gameplay
//! sandbox (no `io`, `os`, `load`, `require` or `debug`), plus `print` and an
//! `editor` table that reaches the scene only through an allowlist of the
//! operations AI apps use. The instruction budget is the only stop, because
//! a script runs on the editor's UI thread.
use std::cell::{Cell, RefCell};

use mlua::{Function, MultiValue, Value};
use serde_json::Value as Json;

use crate::lua_json::{to_json, to_lua, JsonLimits};
use crate::{DiagnosticCode, Engine, Limits, Phase};

/// Scene operations an editor script may call. Anything that writes a file,
/// saves, builds, plays or undoes is absent and refused by name.
pub const EDITOR_SCRIPT_OPERATIONS: [&str; 15] = [
    "scene_inspect",
    "scene_components_inspect",
    "asset_inspect",
    "scene_create",
    "scene_group_create",
    "scene_duplicate",
    "scene_transform",
    "scene_transform_many",
    "scene_rename",
    "scene_reparent",
    "scene_delete",
    "scene_delete_many",
    "scene_components_edit",
    "scene_mesh",
    "scene_model_place",
];

const INSTRUCTIONS: u64 = 10_000_000;
const MEMORY_BYTES: usize = 64 * 1024 * 1024;
const MAX_CALLS: usize = 1_024;
const MAX_NAME_CHARS: usize = 80;
const MAX_PRINT_LINES: usize = 1_000;
const MAX_PRINT_BYTES: usize = 4_096;
const MAX_SELECTION: usize = 65_536;
const ARGUMENT_LIMITS: JsonLimits = JsonLimits {
    noun: "editor.call argument",
    depth: 32,
    entries: 1_000_000,
    string_bytes: 1024 * 1024,
};

/// What a running editor script can reach in the editor.
pub trait EditorScriptHost {
    /// Selected object ids, the active object first.
    fn selection(&mut self) -> Vec<String>;
    /// Replace the selection. The first id becomes the active object.
    fn select(&mut self, ids: Vec<String>) -> Result<(), String>;
    /// Run an allowed operation. The editor fills the session guards.
    fn call(&mut self, operation: &str, args: Json) -> Result<Json, String>;
    fn print(&mut self, line: String);
}

fn limits() -> Limits {
    Limits {
        binding_instructions: INSTRUCTIONS,
        tick_instructions: INSTRUCTIONS,
        memory_bytes: MEMORY_BYTES,
        ..Limits::default()
    }
}

/// Evaluate a script file and return the command name it declares, without
/// running it. `chunk` names the file in error messages.
pub fn editor_script_name(chunk: &str, source: &str) -> Result<String, String> {
    let mut engine = Engine::new(limits()).map_err(|error| error.message)?;
    engine.begin().map_err(|error| error.message)?;
    let main = engine
        .compile_lua(chunk, source)
        .map_err(|error| short(&error.message))?;
    let evaluate = || -> mlua::Result<String> {
        let environment = engine.component_cache.new_environment(&engine.lua)?;
        environment.raw_set(
            "print",
            engine.lua.create_function(|_, _: MultiValue| Ok(()))?,
        )?;
        main.set_environment(environment)?;
        let (name, _) = declaration(main.call::<Value>(())?)?;
        Ok(name)
    };
    evaluate().map_err(|error| {
        short(
            &engine
                .error(error, Phase::Module, DiagnosticCode::Runtime)
                .message,
        )
    })
}

/// Run a script's `run(editor)` function against `host`. An error, a refused
/// operation or the instruction budget ends the run with a message; the
/// caller rolls back what the run changed.
pub fn run_editor_script(
    chunk: &str,
    source: &str,
    host: &mut dyn EditorScriptHost,
) -> Result<(), String> {
    let mut engine = Engine::new(limits()).map_err(|error| error.message)?;
    engine.begin().map_err(|error| error.message)?;
    let main = engine
        .compile_lua(chunk, source)
        .map_err(|error| short(&error.message))?;
    let host = RefCell::new(host);
    let lines = Cell::new(0usize);
    let calls = Cell::new(0usize);
    let lua = &engine.lua;
    let result = lua.scope(|scope| {
        let environment = engine.component_cache.new_environment(lua)?;
        environment.raw_set(
            "print",
            scope.create_function(|_, values: MultiValue| {
                let count = lines.get() + 1;
                lines.set(count);
                if count > MAX_PRINT_LINES + 1 {
                    return Ok(());
                }
                let line = if count > MAX_PRINT_LINES {
                    format!("Further output dropped after {MAX_PRINT_LINES} lines.")
                } else {
                    let parts = values
                        .iter()
                        .map(Value::to_string)
                        .collect::<mlua::Result<Vec<_>>>()?;
                    truncate(parts.join("\t"))
                };
                host.borrow_mut().print(line);
                Ok(())
            })?,
        )?;
        main.set_environment(environment)?;
        let (_, run) = declaration(main.call::<Value>(())?)?;

        let editor = lua.create_table_with_capacity(0, 3)?;
        editor.raw_set(
            "selection",
            scope.create_function(|lua, ()| {
                lua.create_sequence_from(host.borrow_mut().selection())
            })?,
        )?;
        editor.raw_set(
            "select",
            scope.create_function(|_, ids: Value| {
                let ids = id_list(ids)?;
                host.borrow_mut()
                    .select(ids)
                    .map_err(|error| mlua::Error::runtime(format!("editor.select: {error}")))
            })?,
        )?;
        editor.raw_set(
            "call",
            scope.create_function(|lua, (operation, args): (Value, Value)| {
                let Value::String(operation) = operation else {
                    return Err(mlua::Error::runtime(
                        "editor.call needs an operation name string",
                    ));
                };
                let operation = operation.to_str()?.to_owned();
                if !EDITOR_SCRIPT_OPERATIONS.contains(&operation.as_str()) {
                    return Err(mlua::Error::runtime(format!(
                        "editor.call: {} is not available to editor scripts",
                        printable(&operation)
                    )));
                }
                let count = calls.get() + 1;
                calls.set(count);
                if count > MAX_CALLS {
                    return Err(mlua::Error::runtime(format!(
                        "editor scripts make at most {MAX_CALLS} editor.call calls per run"
                    )));
                }
                let args = match args {
                    Value::Nil => Json::Object(Default::default()),
                    Value::Table(_) => match to_json(&args, &ARGUMENT_LIMITS)? {
                        Json::Array(items) if items.is_empty() => Json::Object(Default::default()),
                        args @ Json::Object(_) => args,
                        _ => return Err(arguments_error()),
                    },
                    _ => return Err(arguments_error()),
                };
                let result = host.borrow_mut().call(&operation, args);
                match result {
                    Ok(value) => to_lua(lua, &value, None),
                    Err(error) => Err(mlua::Error::runtime(format!("{operation}: {error}"))),
                }
            })?,
        )?;
        run.call::<()>(editor)
    });
    result.map_err(|error| {
        short(
            &engine
                .error(error, Phase::Module, DiagnosticCode::Runtime)
                .message,
        )
    })
}

fn arguments_error() -> mlua::Error {
    mlua::Error::runtime("editor.call arguments are a table with string keys")
}

/// The `{ name = ..., run = function(editor) ... end }` table a file returns.
fn declaration(value: Value) -> mlua::Result<(String, Function)> {
    let Value::Table(module) = value else {
        return Err(mlua::Error::runtime(
            "an editor script returns { name = \"...\", run = function(editor) ... end }",
        ));
    };
    let name = match module.raw_get::<Value>("name")? {
        Value::String(name) => name.to_str()?.trim().to_owned(),
        _ => String::new(),
    };
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(mlua::Error::runtime(format!(
            "an editor script needs a name of 1 to {MAX_NAME_CHARS} characters"
        )));
    }
    let Value::Function(run) = module.raw_get::<Value>("run")? else {
        return Err(mlua::Error::runtime(
            "an editor script needs run = function(editor) ... end",
        ));
    };
    Ok((name, run))
}

fn id_list(ids: Value) -> mlua::Result<Vec<String>> {
    let invalid = || mlua::Error::runtime("editor.select takes a list of object ids");
    let Value::Table(table) = ids else {
        return Err(invalid());
    };
    let length = table.raw_len();
    if length > MAX_SELECTION {
        return Err(invalid());
    }
    let mut list = Vec::with_capacity(length);
    for pair in table.pairs::<Value, Value>() {
        match pair? {
            (Value::Integer(index), Value::String(id))
                if index >= 1 && index as usize <= length =>
            {
                list.push((index, id.to_str()?.to_owned()));
            }
            _ => return Err(invalid()),
        }
    }
    if list.len() != length {
        return Err(invalid());
    }
    list.sort_unstable_by_key(|(index, _)| *index);
    Ok(list.into_iter().map(|(_, id)| id).collect())
}

fn printable(name: &str) -> String {
    if name.len() <= 64 && name.chars().all(|c| c.is_ascii_graphic()) {
        name.to_owned()
    } else {
        "this operation".into()
    }
}

fn truncate(mut line: String) -> String {
    if line.len() > MAX_PRINT_BYTES {
        let mut end = MAX_PRINT_BYTES;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
        line.push('…');
    }
    line
}

/// The message without Lua's stack traceback, which names engine internals.
fn short(message: &str) -> String {
    let message = message
        .split("\nstack traceback:")
        .next()
        .unwrap_or(message)
        .trim();
    message
        .strip_prefix("runtime error: ")
        .unwrap_or(message)
        .to_owned()
}

#[cfg(test)]
#[path = "editor_script_tests.rs"]
mod tests;
