//! Typed commands: `host.commands.add(name, help, fn)` registers a handler
//! for the scene's life, and each line typed into the editor's Console in
//! Play, or sent to a Development Build over its Profiler link, runs its
//! handler at the start of the next tick. The lines travel in the tick's
//! input frame (`$commands`), so a recorded session replays each at the
//! same tick with the same result.
//!
//! A handler gets the rest of the line as a table of words: plain strings,
//! never evaluated. `help` is the one built-in command. A runtime with
//! commands turned off (a built game that is not a Development Build)
//! refuses every line with a message and runs no handler.
use super::*;
use crate::{ScriptLog, ScriptLogLevel};
use mlua::{Function, Lua, Table, Value};

/// Commands one Play session may register.
pub(crate) const MAX_COMMANDS: usize = 128;
const MAX_NAME_BYTES: usize = 32;
const MAX_HELP_BYTES: usize = 120;

#[derive(Debug)]
struct Entry {
    module_index: usize,
    help: String,
    handler: Function,
}

/// The registered commands by name, kept with the scene's event bus.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    entries: BTreeMap<String, Entry>,
}

impl Registry {
    pub(crate) fn prune_module(&mut self, module_index: usize) {
        self.entries
            .retain(|_, entry| entry.module_index != module_index);
    }

    pub(crate) fn merge_from(&mut self, trial: Self) {
        self.entries.extend(trial.entries);
    }

    fn add(
        &mut self,
        module_index: usize,
        name: String,
        help: String,
        handler: Function,
    ) -> mlua::Result<()> {
        if !self.entries.contains_key(&name) && self.entries.len() >= MAX_COMMANDS {
            return Err(mlua::Error::runtime(format!(
                "host.commands.add: at most {MAX_COMMANDS} commands"
            )));
        }
        // A later add of the same name replaces the earlier one.
        self.entries.insert(
            name,
            Entry {
                module_index,
                help,
                handler,
            },
        );
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

/// `host.commands`: `add(name, help, fn)`.
pub(crate) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set(
        "add",
        lua.create_function(|lua, (name, help, handler): (Value, Value, Value)| {
            let snapshot = lua_component::current_callback(lua)?;
            let (Value::String(name), Value::String(help), Value::Function(handler)) =
                (name, help, handler)
            else {
                return Err(mlua::Error::runtime(
                    "host.commands.add takes a name, a help text and a function",
                ));
            };
            let name = name.to_str()?.to_owned();
            if !valid_name(&name) || name == "help" {
                return Err(mlua::Error::runtime(format!(
                    "host.commands.add: {name:?} is not a command name: use 1 to \
                     {MAX_NAME_BYTES} letters, digits, _ . or -, other than help"
                )));
            }
            let help = help.to_str()?.to_owned();
            if help.len() > MAX_HELP_BYTES || help.chars().any(char::is_control) {
                return Err(mlua::Error::runtime(format!(
                    "host.commands.add: help is one line of at most {MAX_HELP_BYTES} bytes"
                )));
            }
            let Some(events) = snapshot.events.clone() else {
                return Err(mlua::Error::runtime(
                    "commands require an active component Play session",
                ));
            };
            let slot = snapshot.active_slot_index();
            let added = events.borrow_mut().commands.add(slot, name, help, handler);
            added
        })?,
    )?;
    lua_component::read_only_table(lua, &table)
}

fn refused(line: &str) -> String {
    let name = line.split_whitespace().next().unwrap_or_default();
    format!("Commands run only in a Development Build; \"{name}\" was not run.")
}

fn unknown(name: &str) -> String {
    format!("Unknown command \"{name}\". Type help to list commands.")
}

fn log(level: ScriptLogLevel, message: String) -> ScriptLog {
    ScriptLog {
        binding_id: String::new(),
        object_id: String::new(),
        level,
        message,
        location: None,
    }
}

/// The messages for lines that reached a tick with no scripts to run
/// them: each is refused or unknown.
pub(super) fn unheard(input: &ValidatedActionFrame, enabled: bool) -> Vec<ScriptLog> {
    input
        .commands()
        .iter()
        .map(|line| {
            let name = line.split_whitespace().next().unwrap_or_default();
            if !enabled {
                log(ScriptLogLevel::Warning, refused(line))
            } else if name == "help" {
                unheard_help()
            } else {
                log(ScriptLogLevel::Warning, unknown(name))
            }
        })
        .collect()
}

/// Run each typed line in arrival order. Returns whether a handler moved
/// its object.
pub(super) fn dispatch(
    engine: &Engine,
    world: &ComponentWorld,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<bool, Diagnostic> {
    let snapshot = callback.snapshot();
    let input = Rc::clone(&snapshot.input);
    let lua = &engine.lua;
    let mut moved = false;
    for line in input.commands() {
        if !engine.commands_enabled {
            snapshot.push_host_log(log(ScriptLogLevel::Warning, refused(line)));
            continue;
        }
        let mut words = line.split_whitespace();
        let name = words.next().unwrap_or_default();
        let found = {
            let events = modules.events.borrow();
            if name == "help" {
                let lines: Vec<String> = events
                    .commands
                    .entries
                    .iter()
                    .map(|(name, entry)| match entry.help.as_str() {
                        "" => name.clone(),
                        help => format!("{name}: {help}"),
                    })
                    .collect();
                drop(events);
                if lines.is_empty() {
                    snapshot.push_host_log(unheard_help());
                }
                for text in lines {
                    snapshot.push_host_log(log(ScriptLogLevel::Info, text));
                }
                continue;
            }
            events
                .commands
                .entries
                .get(name)
                .map(|entry| (entry.module_index, entry.handler.clone()))
        };
        let Some((index, handler)) = found else {
            snapshot.push_host_log(log(ScriptLogLevel::Warning, unknown(name)));
            continue;
        };
        let (Some(slot), Some(Some(host))) = (
            world.scripts.get(index).filter(|slot| {
                slot.active
                    && modules.instances.get(index).is_some_and(Option::is_some)
                    && world.hierarchy.effectively_enabled[slot.owner_index]
            }),
            modules.host_per_slot.get(index),
        ) else {
            snapshot.push_host_log(log(
                ScriptLogLevel::Warning,
                format!("Command \"{name}\" belongs to a script that is not active."),
            ));
            continue;
        };
        let arguments = lua
            .create_sequence_from(words)
            .map_err(|error| engine.error(error, Phase::Update, DiagnosticCode::Runtime))?;
        engine.binding_count.set(0);
        modules.max_attempt = modules.max_attempt.max(attempt);
        if let Some(module) = modules.instances[index].as_mut() {
            module.last_attempt = attempt;
        }
        if let Some(calls) = &snapshot.calls {
            calls.note_ran(index);
        }
        let result = {
            let _slot_guard = lua_component::push_slot_override(&snapshot, index);
            snapshot.profile(
                index,
                crate::script_profile::Callback::TypedCommand,
                &handler,
                None,
                Some(name),
                || handler.call::<()>((arguments, host.clone())),
            )
        };
        result.map_err(|error| engine.error(error, Phase::Update, DiagnosticCode::Runtime))?;
        moved |= callback.has_pending_transforms();
        callback.flush_transform_writes(
            &world.local_transforms,
            transforms,
            slot.owner_index,
            None,
        );
    }
    Ok(moved)
}

fn unheard_help() -> ScriptLog {
    log(
        ScriptLogLevel::Info,
        "No commands are added. Scripts add them with host.commands.add.".into(),
    )
}
