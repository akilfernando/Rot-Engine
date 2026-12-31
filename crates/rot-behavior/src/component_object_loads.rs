//! Hand `host.save.restore` data to its objects at the start of the tick
//! after the restore, once spawned objects exist: a respawned body's
//! velocity, and `on_load` on each script whose `on_save` table was saved.
use super::*;

/// Runs `on_load` for each staged load in saved order, and stages the
/// velocities. Returns whether a callback moved its object. An object
/// that has gone since the restore is skipped.
pub(super) fn dispatch(
    engine: &Engine,
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<bool, Diagnostic> {
    let loads = callback.snapshot().scene.pending_loads();
    callback.snapshot().scene.take_loads();
    let mut had_transform_writes = false;
    let slots: HashMap<&str, usize> = world
        .scripts
        .iter()
        .enumerate()
        .map(|(index, slot)| (slot.component_id.as_str(), index))
        .collect();
    for load in loads.iter() {
        let Some(&owner) = world.object_indices.get(load.object.as_str()) else {
            continue;
        };
        if let Some(velocity) = load.velocity {
            callback.snapshot().stage_loaded_velocity(owner, velocity);
        }
        if !load.broken_joints.is_empty() {
            callback.snapshot().stage_broken_joints(&load.broken_joints);
        }
        for (component, data) in
            lua_component::save_objects::load_targets(&world.scene, owner, &load.scripts)
        {
            let Some(&index) = slots.get(component.as_str()) else {
                continue;
            };
            if !modules.instances[index]
                .as_ref()
                .is_some_and(Module::handles_load)
            {
                continue;
            }
            let slot = &world.scripts[index];
            let binding = &authoring.bindings[&slot.component_id];
            let module = modules.instances[index]
                .as_mut()
                .expect("checked load callback");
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
                module.invoke_load(engine, &before, data, attempt)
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
