//! Tell scripts about beats: `on_beat(transform, properties, bar, beat,
//! host)`, in the first tick at or after each beat of the scene's clock.
use super::*;

/// Calls one callback on each active script that has it, in script order.
/// Returns whether a call moved its object.
#[allow(clippy::too_many_arguments)]
pub(super) fn tell_scripts(
    engine: &Engine,
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
    handles: impl Fn(&Module) -> bool,
    invoke: impl Fn(&mut Module, &Transform) -> Result<Transform, Diagnostic>,
) -> Result<bool, Diagnostic> {
    let mut had_transform_writes = false;
    for (index, slot) in world.scripts.iter().enumerate() {
        if !slot.active || !world.hierarchy.effectively_enabled[slot.owner_index] {
            continue;
        }
        let Some(module) = modules.instances[index]
            .as_mut()
            .filter(|module| handles(module))
        else {
            continue;
        };
        let binding = &authoring.bindings[&slot.component_id];
        if let Some(session) = engine.debugger.borrow_mut().as_mut() {
            session.context(crate::debug::Context {
                source_id: binding.source_id.clone(),
                source_hash: module.source_hash.clone(),
                binding_id: slot.component_id.clone(),
                object_id: Some(slot.owner_id.clone()),
                phase: Phase::Update,
            });
        }
        engine.binding_count.set(0);
        modules.max_attempt = modules.max_attempt.max(attempt);
        let before =
            transforms.as_deref().unwrap_or(&world.local_transforms)[slot.owner_index].clone();
        let result = {
            let snapshot = callback.snapshot();
            let _slot_guard = lua_component::push_slot_override(&snapshot, index);
            invoke(module, &before)
        };
        if let Some(session) = engine.debugger.borrow_mut().as_mut() {
            session.clear();
        }
        let pose = result.map_err(|error| {
            error.context(
                &slot.component_id,
                binding,
                authoring.sources.get(&binding.source_id),
            )
        })?;
        had_transform_writes |= callback.has_pending_transforms();
        callback.flush_transform_writes(
            &world.local_transforms,
            transforms,
            slot.owner_index,
            None,
        );
        if !same_transform(&before, &pose) {
            had_transform_writes = true;
            stage_transform_write(&world.local_transforms, transforms, slot.owner_index, pose);
        }
    }
    Ok(had_transform_writes)
}
