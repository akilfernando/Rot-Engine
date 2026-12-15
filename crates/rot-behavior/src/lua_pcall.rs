//! `pcall` for scripts. It catches an error a script raises and never a
//! limit: an instruction, time, memory or cancel breach is raised again, so
//! it still fails the tick however deeply it is wrapped.
//!
//! Host changes a failed call staged before it failed are kept; `pcall`
//! undoes nothing, and they commit with the tick as any other change.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Value};

use crate::{debug::DebugSession, DiagnosticCode};

/// How deep `pcall` may nest inside itself.
pub(crate) const MAX_PCALL_DEPTH: u32 = 32;

/// What `pcall` reads to tell a script error from a limit.
#[derive(Clone, Default)]
pub(crate) struct PcallGuard {
    pub(crate) failure: Rc<Cell<Option<DiagnosticCode>>>,
    pub(crate) debugger: Rc<RefCell<Option<DebugSession>>>,
    /// Script file paths by source id, to name the file in a caught message.
    pub(crate) paths: Rc<RefCell<HashMap<String, String>>>,
    pub(crate) depth: Rc<Cell<u32>>,
}

struct DepthGuard<'a>(&'a Cell<u32>);

impl Drop for DepthGuard<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

pub(crate) fn create(lua: &Lua, guard: PcallGuard) -> mlua::Result<Function> {
    lua.create_function(move |lua, mut args: MultiValue| {
        let target = args.pop_front().unwrap_or(Value::Nil);
        let Value::Function(function) = target else {
            let kind = match target {
                Value::Integer(_) => "number",
                _ => target.type_name(),
            };
            let message = format!("pcall needs a function, got {kind}");
            return failed(lua, &message);
        };
        if guard.depth.get() >= MAX_PCALL_DEPTH {
            return Err(mlua::Error::runtime(format!(
                "pcall nests deeper than {MAX_PCALL_DEPTH}"
            )));
        }
        guard.depth.set(guard.depth.get() + 1);
        let _depth = DepthGuard(&guard.depth);
        let debug_depth = guard
            .debugger
            .borrow()
            .as_ref()
            .map(DebugSession::call_depth);
        let result = function.call::<MultiValue>(args);
        // A limit or cancel breach is raised again even when the wrapped
        // call returned, such as a coroutine it resumed hitting the limit.
        if let Some(code) = guard.failure.get() {
            return Err(match result {
                Err(error) => error,
                Ok(_) => mlua::Error::runtime(limit_message(code)),
            });
        }
        match result {
            Ok(mut values) => {
                values.push_front(Value::Boolean(true));
                Ok(values)
            }
            Err(error) if memory(&error) => Err(error),
            Err(error) => {
                let message = guard.message(&error);
                if message.contains("attempt to yield across a C-call boundary") {
                    return Err(mlua::Error::runtime(
                        "host.wait and coroutine.yield cannot run inside pcall",
                    ));
                }
                // The error skipped the return events of the frames it left.
                if let (Some(depth), Some(session)) =
                    (debug_depth, guard.debugger.borrow_mut().as_mut())
                {
                    session.restore_call_depth(depth);
                }
                failed(lua, &message)
            }
        }
    })
}

/// `coroutine.resume` that raises a limit or memory breach inside the
/// coroutine again instead of returning it as `false`, so neither it nor a
/// `pcall` around it can swallow one.
pub(crate) fn checked_resume(
    lua: &Lua,
    resume: Function,
    guard: &PcallGuard,
) -> mlua::Result<Function> {
    let failure = Rc::clone(&guard.failure);
    let check = lua.create_function(move |_, values: MultiValue| {
        if let Some(code) = failure.get() {
            return Err(match values.get(1) {
                Some(Value::Error(error)) => (**error).clone(),
                _ => mlua::Error::runtime(limit_message(code)),
            });
        }
        if matches!(values.front(), Some(Value::Boolean(false))) {
            match values.get(1) {
                Some(Value::Error(error)) if memory(error) => return Err((**error).clone()),
                Some(Value::String(text)) if *text == MEMORY_MESSAGE => {
                    return Err(mlua::Error::MemoryError(MEMORY_MESSAGE.into()))
                }
                _ => {}
            }
        }
        Ok(values)
    })?;
    lua.load(
        r#"
        local resume, check = ...
        return function(co, ...) return check(resume(co, ...)) end
        "#,
    )
    .set_name("=rot_resume")
    .call((resume, check))
}

fn failed(lua: &Lua, message: &str) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_iter([
        Value::Boolean(false),
        Value::String(lua.create_string(message)?),
    ]))
}

fn limit_message(code: DiagnosticCode) -> &'static str {
    match code {
        DiagnosticCode::InstructionLimit => "behavior instruction budget exhausted",
        DiagnosticCode::Cancelled => "behavior cancelled",
        _ => "behavior limit reached",
    }
}

/// Lua's own message for a memory breach.
const MEMORY_MESSAGE: &str = "not enough memory";

/// A memory breach, also when a host function hit it.
pub(crate) fn memory(error: &mlua::Error) -> bool {
    match error {
        mlua::Error::MemoryError(_) => true,
        // A breach inside a coroutine reaches its resumer as this message.
        mlua::Error::RuntimeError(message) => without_traceback(message) == MEMORY_MESSAGE,
        mlua::Error::CallbackError { cause, .. } | mlua::Error::WithContext { cause, .. } => {
            memory(cause)
        }
        _ => false,
    }
}

impl PcallGuard {
    /// The caught message as text, led by the file and line it came from.
    fn message(&self, error: &mlua::Error) -> String {
        message(&self.paths.borrow(), error)
    }
}

/// An error as one line of text led by its file and line, with a script's
/// source id replaced by its path from `paths`.
pub(crate) fn message(paths: &HashMap<String, String>, error: &mlua::Error) -> String {
    let text = text(error);
    let Some(rest) = text.strip_prefix("rot/") else {
        return text;
    };
    let Some((id, tail)) = rest.split_once(':') else {
        return text;
    };
    match paths.get(id) {
        Some(path) => format!("{path}:{tail}"),
        None => text,
    }
}

fn text(error: &mlua::Error) -> String {
    match error {
        mlua::Error::CallbackError { traceback, cause } => {
            let inner = text(cause);
            match location(traceback) {
                Some(place) if !located(&inner) => format!("{place}: {inner}"),
                _ => inner,
            }
        }
        mlua::Error::RuntimeError(message) => without_traceback(message).to_owned(),
        other => without_traceback(&other.to_string()).to_owned(),
    }
}

fn without_traceback(message: &str) -> &str {
    message
        .split_once("\nstack traceback:")
        .map_or(message, |(head, _)| head)
        .trim_end()
}

/// Whether a message already starts with `source:line: `.
fn located(message: &str) -> bool {
    message
        .split_once(": ")
        .and_then(|(place, _)| place.rsplit_once(':'))
        .is_some_and(|(_, number)| number.parse::<u32>().is_ok())
}

/// The first script frame of a traceback, as `source:line`.
fn location(traceback: &str) -> Option<&str> {
    traceback
        .lines()
        .skip_while(|line| !line.starts_with("stack traceback:"))
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.starts_with("[C]"))
        .find_map(|line| {
            let (place, _) = line.split_once(": ")?;
            let (_, number) = place.rsplit_once(':')?;
            number.parse::<u32>().is_ok().then_some(place)
        })
}
