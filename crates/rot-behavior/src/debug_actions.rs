//! Stopping and stepping by Visual Script action. A generated script's stops
//! land only on the first line of an action, and a step that meets a wait
//! goes on when the wait ends.
use super::*;

/// Where a generated script's actions start, found by the hash of its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSource {
    pub source_hash: String,
    /// The first line each action runs, in order and without repeats.
    pub stops: Vec<u32>,
}

/// The event values a stop shows after a wait, when the event's own function
/// has returned: the generated names of what each event passes.
const EVENT_VALUES: &[&str] = &["other", "contact", "event_name", "payload", "dt"];

/// Values the generated Lua keeps outside the stopped frame: the variables,
/// and what an event passed to actions that run after a wait.
#[derive(Default)]
pub(super) struct Kept {
    /// The variables by binding and source hash.
    vars: HashMap<(String, String), Value>,
    /// An event's values, read before a coroutine starts, and its thread.
    event: Option<(Thread, Named)>,
    /// The same by the coroutine that runs the event's actions.
    threads: Vec<(Thread, Named)>,
}
/// Values with their names.
pub(super) type Named = Vec<(String, Value)>;

impl Kept {
    /// At a line of a generated script outside its actions: keep what a stop
    /// inside them cannot read from the stack.
    pub(super) fn line(&mut self, lua: &Lua, debug: &Debug, key: (&str, &str)) -> mlua::Result<()> {
        let mut event = Named::new();
        let mut vars = None;
        for index in 1..=MAX_LOCALS as u32 {
            let Some((name, value)) = debug.local(index)? else {
                break;
            };
            if name == "v" {
                vars = Some(value);
            } else if EVENT_VALUES.contains(&name.as_str()) {
                event.push((name, value));
            }
        }
        if let Some(vars @ Value::Table(_)) = vars {
            self.vars.insert((key.0.into(), key.1.into()), vars);
        }
        self.event = (!event.is_empty()).then(|| (lua.current_thread(), event));
        Ok(())
    }

    /// At a call: the first function of a new coroutine takes the values of
    /// the event that started it.
    pub(super) fn call(&mut self, lua: &Lua) {
        let thread = lua.current_thread();
        let started = self
            .event
            .take_if(|(starter, _)| starter.to_pointer() != thread.to_pointer());
        if let Some((_, values)) = started {
            self.threads.retain(|(thread, _)| {
                !matches!(
                    thread.status(),
                    ThreadStatus::Finished | ThreadStatus::Error
                )
            });
            self.threads.push((thread, values));
        }
    }

    /// What the stopped frame of a generated script cannot name itself.
    pub(super) fn outer(&self, lua: &Lua, key: (&str, &str)) -> Named {
        let thread = lua.current_thread().to_pointer();
        let mut values = Named::new();
        if let Some(vars) = self.vars.get(&(key.0.into(), key.1.into())) {
            values.push(("v".into(), vars.clone()));
        }
        if let Some((_, event)) = self
            .threads
            .iter()
            .find(|(known, _)| known.to_pointer() == thread)
        {
            values.extend(event.iter().cloned());
        }
        values
    }
}
