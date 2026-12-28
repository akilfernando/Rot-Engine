//! Typed commands as tick input: the lines a Console or a Development
//! Build's Profiler link sent since the last tick, under [`COMMANDS_ID`]
//! in a frame. They run at the start of the tick that takes the frame, so
//! a recorded session replays each at the same tick.
use crate::SceneError;

/// The frame entry that carries typed command lines. `$` cannot start an
/// action ID, so it never names an action and frames without it are unchanged.
pub const COMMANDS_ID: &str = "$commands";
/// Lines one tick takes; more wait for the next tick.
pub const MAX_COMMAND_LINES: usize = 16;
/// Longest command line, in bytes.
pub const MAX_COMMAND_BYTES: usize = 256;

/// Why `line` cannot be a typed command, if it cannot.
pub fn command_line_problem(line: &str) -> Option<&'static str> {
    if line.trim().is_empty() {
        Some("A command needs a name")
    } else if line.len() > MAX_COMMAND_BYTES {
        Some("A command line is at most 256 bytes")
    } else if line.chars().any(char::is_control) {
        Some("A command line is one line of text")
    } else {
        None
    }
}

pub(super) fn validate(lines: &[String]) -> Result<(), SceneError> {
    if lines.len() > MAX_COMMAND_LINES {
        return Err(SceneError::Invalid(format!(
            "input frame entry '{COMMANDS_ID}' holds at most {MAX_COMMAND_LINES} lines"
        )));
    }
    for line in lines {
        if let Some(problem) = command_line_problem(line) {
            return Err(SceneError::Invalid(format!(
                "input frame entry '{COMMANDS_ID}': {problem}"
            )));
        }
    }
    Ok(())
}
