//! `on_save_edited(slot, host)`: at the start of a tick, tell the scripts
//! of a save slot whose check value did not match when it was read.
use super::*;

/// Tells every script that asks to hear, in scene order. A slot is told
/// once in a run; while no script asks, it waits for one that does. Returns
/// whether a callback moved its object.
pub(super) fn dispatch(
    engine: &Engine,
    world: &ComponentWorld,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    slots: Vec<String>,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<bool, Diagnostic> {
    let mut moved = false;
    let mut told = false;
    for (index, slot) in world.scripts.iter().enumerate() {
        if !slot.active || !world.hierarchy.effectively_enabled[slot.owner_index] {
            continue;
        }
        let Some(module) = modules.instances.get_mut(index).and_then(Option::as_mut) else {
            continue;
        };
        let Some(handler) = module.on_save_edited.clone() else {
            continue;
        };
        module.last_attempt = attempt;
        modules.max_attempt = modules.max_attempt.max(attempt);
        let host = module.host.clone();
        told = true;
        let snapshot = callback.snapshot();
        if let Some(calls) = &snapshot.calls {
            calls.note_ran(index);
        }
        for name in &slots {
            engine.binding_count.set(0);
            let result = {
                let _slot_guard = lua_component::push_slot_override(&snapshot, index);
                snapshot.profile(
                    index,
                    crate::script_profile::Callback::SaveEdited,
                    &handler,
                    None,
                    Some(name),
                    || handler.call::<()>((name.as_str(), host.clone())),
                )
            };
            result.map_err(|error| engine.error(error, Phase::Update, DiagnosticCode::Runtime))?;
        }
        moved |= callback.has_pending_transforms();
        callback.flush_transform_writes(
            &world.local_transforms,
            transforms,
            slot.owner_index,
            None,
        );
    }
    if told {
        callback.snapshot().scene.save_edits_told(slots);
    }
    Ok(moved)
}
