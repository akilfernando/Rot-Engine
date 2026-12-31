//! Runs an editor script's `build.before(build)` or `build.after(build)`
//! for one build. Both get plain values about the build and `stop`; `after`
//! also adds files to it. There is no `editor` table and no clock: the date
//! and time are the build's own. Every call has an engine of its own.
use std::cell::{Cell, RefCell};
use std::sync::{atomic::AtomicBool, Arc};

use mlua::{Function, MultiValue, Table, Value};

use crate::editor_script::{declaration, limits, truncate};
use crate::editor_script_hooks::hooks;
use crate::editor_script_import::{at_line, called_with, plain, printed};
use crate::{DiagnosticCode, Engine, Phase};

/// Longest message a failed script leaves.
const MAX_ERROR_BYTES: usize = 4_096;

/// The build, as its scripts see it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildScriptInfo {
    /// The build configuration's name, `Default` when the project has none.
    pub configuration: String,
    pub development: bool,
    /// `folder` or `archive`.
    pub format: String,
    /// The scene files in the build, the first one first.
    pub scenes: Vec<String>,
    /// The game's version from Project Settings.
    pub version: Option<String>,
    /// When the build started, in UTC: `2026-12-31` and `23:59:59`.
    pub date: String,
    pub time: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildFileError {
    /// The call cannot be done and changed nothing. The script gets it as an
    /// error it may catch.
    Refused(String),
    /// A file may be incomplete. The build ends, caught or not.
    Failed(String),
}

/// Where `build.write_file` and `build.copy_file` put their files.
pub trait BuildScriptFiles {
    fn write_file(&mut self, path: &str, text: &[u8]) -> Result<(), BuildFileError>;
    /// `source` is a path in the project, `path` one in the build.
    fn copy_file(&mut self, source: &str, path: &str) -> Result<(), BuildFileError>;
}

/// Which function to call.
pub enum BuildScriptStep<'a> {
    Before,
    After(&'a mut dyn BuildScriptFiles),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildScriptError {
    /// `build.stop(message)`, an error, a limit or a file that failed. The
    /// message has the script's file and, where Lua knows it, the line.
    Stopped(String),
    /// The caller stopped it.
    Cancelled,
}

/// Call the step's function. `cancel` ends it from another thread.
pub fn run_build_script(
    chunk: &str,
    source: &str,
    step: BuildScriptStep,
    info: &BuildScriptInfo,
    cancel: Arc<AtomicBool>,
    print: &mut dyn FnMut(String),
) -> Result<(), BuildScriptError> {
    let failed = |error: crate::Diagnostic| match error.code {
        DiagnosticCode::Cancelled => BuildScriptError::Cancelled,
        _ => {
            let message = plain(&error.message);
            // Lua names the file in most messages, not in every one.
            let message = if message.contains(chunk) {
                message
            } else {
                format!("{chunk}: {message}")
            };
            BuildScriptError::Stopped(truncate(message, MAX_ERROR_BYTES))
        }
    };
    let mut engine = Engine::with_cancellation(limits(), cancel).map_err(failed)?;
    engine.begin().map_err(failed)?;
    let main = engine.compile_lua(chunk, source).map_err(failed)?;
    let lua = &engine.lua;
    // What ends the build even when the script catches the error.
    let stop = RefCell::new(None::<String>);
    let lines = Cell::new(0usize);
    let print = RefCell::new(print);
    let (name, files) = match step {
        BuildScriptStep::Before => ("before", None),
        BuildScriptStep::After(files) => ("after", Some(RefCell::new(files))),
    };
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
        let function = match &module {
            Value::Table(module) => {
                // A misspelled step fails here instead of never running.
                hooks(module)?;
                module
                .raw_get::<Option<Table>>("build")?
                .map(|build| build.raw_get::<Option<Function>>(name))
                .transpose()?
                .flatten()
            }
            _ => unreachable!("declaration accepts only a table"),
        };
        let Some(function) = function else {
            return Ok(());
        };
        let table = lua.create_table()?;
        table.raw_set("configuration", info.configuration.as_str())?;
        table.raw_set("development", info.development)?;
        table.raw_set("format", info.format.as_str())?;
        table.raw_set(
            "scenes",
            lua.create_sequence_from(info.scenes.iter().map(String::as_str))?,
        )?;
        table.raw_set("version", info.version.as_deref())?;
        table.raw_set("date", info.date.as_str())?;
        table.raw_set("time", info.time.as_str())?;
        table.raw_set(
            "stop",
            scope.create_function(|lua, message: Value| -> mlua::Result<()> {
                let message = called_with(lua, chunk, message).ok_or_else(|| {
                    mlua::Error::runtime(
                        "build.stop needs a message, such as build.stop(\"add a licence\")",
                    )
                })?;
                stop.borrow_mut().get_or_insert(message);
                Err(mlua::Error::runtime("the build was stopped"))
            })?,
        )?;
        if let Some(files) = &files {
            let done = |lua: &mlua::Lua, result: Result<(), BuildFileError>| {
                result.map_err(|error| {
                    let (BuildFileError::Refused(message) | BuildFileError::Failed(message)) =
                        &error;
                    let message = at_line(lua, chunk, message);
                    if matches!(error, BuildFileError::Failed(_)) {
                        stop.borrow_mut().get_or_insert_with(|| message.clone());
                    }
                    mlua::Error::runtime(message)
                })
            };
            table.raw_set(
                "write_file",
                scope.create_function(move |lua, (path, text): (Value, Value)| {
                    let (Value::String(path), Value::String(text)) = (&path, &text) else {
                        return Err(mlua::Error::runtime(
                            "build.write_file needs a path and a text, such as build.write_file(\"version.txt\", \"1.0\")",
                        ));
                    };
                    done(lua, files.borrow_mut().write_file(&path.to_str()?, &text.as_bytes()))
                })?,
            )?;
            table.raw_set(
                "copy_file",
                scope.create_function(move |lua, (source, path): (Value, Value)| {
                    let (Value::String(source), Value::String(path)) = (&source, &path) else {
                        return Err(mlua::Error::runtime(
                            "build.copy_file needs a project file and a path in the build, such as build.copy_file(\"LICENCE.txt\", \"licence.txt\")",
                        ));
                    };
                    done(lua, files.borrow_mut().copy_file(&source.to_str()?, &path.to_str()?))
                })?,
            )?;
        }
        match function.call::<Value>(table)? {
            Value::Nil => Ok(()),
            // `return false` would otherwise look like a failed check that
            // the build ignored.
            _ => Err(mlua::Error::runtime(format!(
                "build.{name} returns nothing; stop a build with build.stop(message)"
            ))),
        }
    });
    let error = result
        .err()
        .map(|error| failed(engine.error(error, Phase::Module, DiagnosticCode::Runtime)));
    if error == Some(BuildScriptError::Cancelled) {
        return Err(BuildScriptError::Cancelled);
    }
    if let Some(message) = stop.into_inner() {
        return Err(BuildScriptError::Stopped(message));
    }
    error.map_or(Ok(()), Err)
}

#[cfg(test)]
#[path = "editor_script_build_tests.rs"]
mod tests;
