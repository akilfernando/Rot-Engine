//! Deliver crossed Animator markers to scripts in the fixed-step transaction.
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch(
    engine: &Engine,
    events: &[animator::AnimationEvent<'_>],
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<bool, Diagnostic> {
    let mut callbacks = HashMap::<&str, Vec<usize>>::new();
    for (index, slot) in world.scripts.iter().enumerate() {
        if slot.active
            && world.hierarchy.effectively_enabled[slot.owner_index]
            && modules.instances[index]
                .as_ref()
                .is_some_and(Module::handles_animation_event)
        {
            callbacks.entry(&slot.owner_id).or_default().push(index);
        }
    }
    let mut had_transform_writes = false;
    for event in events {
        let Some(indices) = callbacks.get(event.owner) else {
            continue;
        };
        for &index in indices {
            let slot = &world.scripts[index];
            let binding = &authoring.bindings[&slot.component_id];
            let module = modules.instances[index]
                .as_mut()
                .expect("checked animation callback");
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
                module.invoke_animation_event(engine, &before, event.name, event.value, attempt)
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
    }
    Ok(had_transform_writes)
}
