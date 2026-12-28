//! Lines typed into the Console's command line in Play. Each waits in the
//! run's input slot and goes into the next admitted tick's input frame
//! (`$commands`), so it runs at the start of that tick and an input
//! recording keeps it at that tick for a Play Check to replay.
use super::*;
use rot_scene::input::{command_line_problem, ActionValue, COMMANDS_ID, MAX_COMMAND_LINES};

/// Lines a run keeps waiting for ticks, while paused for example.
pub(super) const MAX_WAITING: usize = 64;

impl Worker {
    /// Queue `line` for the current run's next tick.
    pub fn type_command(&self, line: &str) -> Result<(), &'static str> {
        if let Some(problem) = command_line_problem(line) {
            return Err(problem);
        }
        let mut input = self
            .shared
            .input
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let slot = input
            .as_mut()
            .filter(|slot| slot.key == self.current && self.accepts(slot.key))
            .ok_or("Commands run while the game plays")?;
        if slot.typed.len() >= MAX_WAITING {
            return Err("Too many commands are waiting; try again");
        }
        slot.typed.push_back(line.to_owned());
        Ok(())
    }
}

/// Move the waiting lines a tick takes into its frame, oldest first.
pub(super) fn admit(typed: &mut std::collections::VecDeque<String>, frame: &mut ActionFrame) {
    if typed.is_empty() {
        return;
    }
    let count = typed.len().min(MAX_COMMAND_LINES);
    frame.0.insert(
        COMMANDS_ID.into(),
        ActionValue::Commands {
            lines: typed.drain(..count).collect(),
        },
    );
}
