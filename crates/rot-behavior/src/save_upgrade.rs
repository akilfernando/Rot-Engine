//! `host.save.on_upgrade`: a script's function that brings an old save up
//! to the project's Save Version.
//!
//! It runs inside the tick, from the call that first reads the slot, as the
//! script that registered it. What it saves commits with that tick and the
//! slot is then at the project's version, so it runs once. An error takes
//! back everything it saved and is raised from the call that read the slot;
//! the slot stays old and the next read tries again.
use mlua::{Function, Lua, Value};

use crate::lua_component::{current_callback, push_slot_override, CallbackSnapshot};
use crate::script_profile::Callback;

/// Slots one upgrade may bring along by reading them in turn.
const MAX_NESTED: usize = 16;

/// The scene's upgrade function, kept with its event bus. The latest one
/// registered counts.
#[derive(Debug, Default)]
pub(crate) struct Registered(Option<(usize, Function)>);

impl Registered {
    pub(crate) fn prune_module(&mut self, module_index: usize) {
        self.0.take_if(|(index, _)| *index == module_index);
    }

    pub(crate) fn merge_from(&mut self, trial: Self) {
        if trial.0.is_some() {
            self.0 = trial.0;
        }
    }
}

pub(crate) fn register(lua: &Lua, handler: Value) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let Value::Function(handler) = handler else {
        return Err(mlua::Error::runtime(
            "host.save.on_upgrade takes a function",
        ));
    };
    let Some(events) = &snapshot.events else {
        return Err(mlua::Error::runtime(
            "host.save.on_upgrade requires an active component Play session",
        ));
    };
    events.borrow_mut().save_upgrade.0 = Some((snapshot.active_slot_index(), handler));
    Ok(())
}

/// Upgrade `id` if it is older than the project and has not been, before a
/// script reads or changes it.
pub(crate) fn before_use(lua: &Lua, id: &str) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let Some(from) = snapshot.scene.upgrade_due(id)? else {
        return Ok(());
    };
    let handler = snapshot
        .events
        .as_ref()
        .and_then(|events| events.borrow().save_upgrade.0.clone());
    let Some((module_index, handler)) = handler else {
        snapshot.scene.upgrade_problem(
            id,
            format!("Save slot {id:?} (version {from}) was read with no on_upgrade function."),
        );
        return Ok(());
    };
    if snapshot.scene.upgrades_running() >= MAX_NESTED {
        return Err(mlua::Error::runtime(format!(
            "host.save.on_upgrade: more than {MAX_NESTED} slots upgrade inside each other"
        )));
    }
    let upgrade = snapshot.scene.begin_upgrade(id);
    let result = run(&snapshot, module_index, &handler, id, from);
    match result.and_then(|()| upgrade.finish()) {
        Ok(()) => Ok(()),
        Err(error) => {
            snapshot.scene.upgrade_problem(
                id,
                format!("Save slot {id:?} was not upgraded: its on_upgrade function failed."),
            );
            Err(error)
        }
    }
}

fn run(
    snapshot: &CallbackSnapshot,
    module_index: usize,
    handler: &Function,
    id: &str,
    from: u32,
) -> mlua::Result<()> {
    if let Some(calls) = &snapshot.calls {
        calls.note_ran(module_index);
    }
    let _slot_guard = push_slot_override(snapshot, module_index);
    snapshot.profile(
        module_index,
        Callback::SaveUpgrade,
        handler,
        None,
        Some(id),
        || handler.call::<()>((id, from)),
    )
}
