//! The coroutines scripts made, so that a debugger attached or detached in
//! mid-run also changes the hook of those that wait. Lua gives a coroutine
//! the hook of the moment it is made and never looks again.
use std::rc::Rc;

use mlua::debug::{Debug, HookTriggers};
use mlua::prelude::LuaThreadStatus as ThreadStatus;
use mlua::{Function, Lua, Table, Thread, VmState};

/// Where the weak table of coroutines is kept, out of reach of scripts.
const KNOWN: &str = "rot_coroutines";

pub(crate) type Hook = Rc<dyn Fn(&Lua, &Debug) -> mlua::Result<VmState>>;

/// Before the first script runs.
pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    let known = lua.create_table()?;
    let weak = lua.create_table()?;
    weak.raw_set("__mode", "k")?;
    known.set_metatable(Some(weak))?;
    lua.set_named_registry_value(KNOWN, known)
}

/// A coroutine that [`rehook`] finds for as long as something holds it.
pub(crate) fn create(lua: &Lua, function: Function) -> mlua::Result<Thread> {
    let thread = lua.create_thread(function)?;
    if let Some(known) = lua.named_registry_value::<Option<Table>>(KNOWN)? {
        known.raw_set(&thread, true)?;
    }
    Ok(thread)
}

/// Give every coroutine that can still run this hook.
pub(crate) fn rehook(lua: &Lua, triggers: HookTriggers, hook: &Hook) -> mlua::Result<()> {
    let Some(known) = lua.named_registry_value::<Option<Table>>(KNOWN)? else {
        return Ok(());
    };
    for pair in known.pairs::<Thread, bool>() {
        let (thread, _) = pair?;
        if thread.status() == ThreadStatus::Resumable {
            let hook = Rc::clone(hook);
            thread.set_hook(triggers, move |lua, event| hook(lua, event))?;
        }
    }
    Ok(())
}
