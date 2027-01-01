//! Runs an editor script's `import(asset)` for one new file. The function
//! gets plain values and returns the settings it chooses. It has no
//! `editor` table, no file and no clock. Every call has an engine of its
//! own, so what it returns depends on the file and the script alone.
use std::cell::{Cell, RefCell};
use std::sync::{atomic::AtomicBool, Arc};

use mlua::{Function, MultiValue, Value};
use serde_json::{Map, Value as Json};

use crate::editor_script::{declaration, limits, short, truncate};
use crate::lua_json::{to_json, JsonLimits};
use crate::{DiagnosticCode, Engine, Phase};

const RESULT_LIMITS: JsonLimits = JsonLimits {
    noun: "import setting",
    depth: 8,
    entries: 1_024,
    string_bytes: 4_096,
};
/// Most lines and bytes a line `print` keeps from one call.
const MAX_PRINT_LINES: usize = 100;
const MAX_PRINT_BYTES: usize = 4_096;
const MAX_MESSAGE_BYTES: usize = 1_024;

/// The new file, as `import` sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportScriptAsset<'a> {
    /// `Assets/Textures/brick.png`, with `/` on every system.
    pub path: &'a str,
    /// `texture`, `mesh`, `sound`, `script` or `model`.
    pub kind: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportScriptError {
    /// `asset.refuse(message)`, after its file and line.
    Refused(String),
    /// The script failed; the message has its file and line.
    Failed(String),
    /// It reached the instruction or memory limit.
    Limit(String),
    /// The caller stopped it.
    Cancelled,
}

/// Call `import(asset)` and return the settings it chose, under the names a
/// `.rotmeta` file uses. `cancel` ends it from another thread.
pub fn run_import_script(
    chunk: &str,
    source: &str,
    asset: &ImportScriptAsset,
    cancel: Arc<AtomicBool>,
    print: &mut dyn FnMut(String),
) -> Result<Map<String, Json>, ImportScriptError> {
    let failed = |error: crate::Diagnostic| match error.code {
        DiagnosticCode::Cancelled => ImportScriptError::Cancelled,
        DiagnosticCode::InstructionLimit | DiagnosticCode::MemoryLimit => {
            ImportScriptError::Limit(plain(&error.message))
        }
        _ => ImportScriptError::Failed(plain(&error.message)),
    };
    let mut engine = Engine::with_cancellation(limits(), cancel).map_err(failed)?;
    engine.begin().map_err(failed)?;
    let main = engine.compile_lua(chunk, source).map_err(failed)?;
    let lua = &engine.lua;
    let refusal = RefCell::new(None::<String>);
    let lines = Cell::new(0usize);
    let print = RefCell::new(print);
    let result = lua.scope(|scope| {
        let environment = engine.component_cache.new_environment(lua)?;
        environment.raw_set(
            "print",
            scope.create_function(|_, values: MultiValue| {
                if let Some(line) = printed(&lines, &values)? {
                    (print.borrow_mut())(line);
                }
                Ok(())
            })?,
        )?;
        main.set_environment(environment)?;
        let module = main.call::<Value>(())?;
        declaration(module.clone())?;
        let import = match &module {
            Value::Table(module) => module.raw_get::<Function>("import")?,
            _ => unreachable!("declaration accepts only a table"),
        };
        let (folder, file) = asset.path.rsplit_once('/').unwrap_or(("", asset.path));
        let (name, extension) = file.rsplit_once('.').unwrap_or((file, ""));
        let table = lua.create_table_with_capacity(0, 6)?;
        table.raw_set("path", asset.path)?;
        table.raw_set("folder", folder)?;
        table.raw_set("name", name)?;
        table.raw_set("extension", extension)?;
        table.raw_set("kind", asset.kind)?;
        table.raw_set(
            "refuse",
            scope.create_function(|lua, message: Value| -> mlua::Result<()> {
                let message = called_with(lua, chunk, message).ok_or_else(|| {
                    mlua::Error::runtime(
                        "asset.refuse needs a message, such as asset.refuse(\"use a .png\")",
                    )
                })?;
                // Kept here too: a pcall in the script does not undo it.
                refusal.borrow_mut().get_or_insert(message);
                Err(mlua::Error::runtime("the file was refused"))
            })?,
        )?;
        match import.call::<Value>(table)? {
            Value::Nil => Ok(Map::new()),
            value @ Value::Table(_) => match to_json(&value, &RESULT_LIMITS)? {
                Json::Object(settings) => Ok(settings),
                _ => Err(wrong_result()),
            },
            _ => Err(wrong_result()),
        }
    });
    let stopped = result
        .as_ref()
        .err()
        .map(|error| failed(engine.error(error.clone(), Phase::Module, DiagnosticCode::Runtime)));
    // Stopping wins: what the script said before then may not be all.
    if let Some(error @ (ImportScriptError::Cancelled | ImportScriptError::Limit(_))) = stopped {
        return Err(error);
    }
    if let Some(message) = refusal.into_inner() {
        return Err(ImportScriptError::Refused(message));
    }
    match (result, stopped) {
        (Ok(settings), _) => Ok(settings),
        (Err(_), error) => Err(error.expect("a failed run has its error")),
    }
}

fn wrong_result() -> mlua::Error {
    mlua::Error::runtime(
        "import returns a table of settings such as { texture_filter = \"pixel\" }, or nothing",
    )
}

/// The line one `print` call keeps, or None past the most lines. `lines`
/// counts the calls of one run.
pub(crate) fn printed(lines: &Cell<usize>, values: &MultiValue) -> mlua::Result<Option<String>> {
    let count = lines.get() + 1;
    lines.set(count);
    if count > MAX_PRINT_LINES + 1 {
        return Ok(None);
    }
    let line = if count > MAX_PRINT_LINES {
        format!("Further output dropped after {MAX_PRINT_LINES} lines.")
    } else {
        values
            .iter()
            .map(Value::to_string)
            .collect::<mlua::Result<Vec<_>>>()?
            .join("\t")
    };
    Ok(Some(truncate(line, MAX_PRINT_BYTES)))
}

/// The message a script passed to `refuse` or `stop`, after its file and the
/// line that called it. None when it is not text.
pub(crate) fn called_with(lua: &mlua::Lua, chunk: &str, message: Value) -> Option<String> {
    let Value::String(message) = message else {
        return None;
    };
    let message = truncate(message.to_string_lossy(), MAX_MESSAGE_BYTES);
    Some(at_line(lua, chunk, &message))
}

/// `message` after the script's file and the line that made this call.
pub(crate) fn at_line(lua: &mlua::Lua, chunk: &str, message: &str) -> String {
    // A pcall has no line of its own.
    let line = (1..4).find_map(|level| {
        lua.inspect_stack(level, |frame| frame.current_line())
            .flatten()
    });
    match line {
        Some(line) => format!("{chunk}:{line}: {message}"),
        None => format!("{chunk}: {message}"),
    }
}

/// The message with the script named as the creator sees it.
pub(crate) fn plain(message: &str) -> String {
    short(message).replace("rot/Editor/", "Editor/")
}

#[cfg(test)]
#[path = "editor_script_import_tests.rs"]
mod tests;
