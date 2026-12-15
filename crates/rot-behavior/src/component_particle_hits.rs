//! Deliver the last tick's particle hits to the scripts on each emitting
//! system's object, as `on_particle_hit`, in the fixed-step transaction
//! after contact callbacks and before `on_update`.
use super::*;
use crate::particles::hits::ParticleHit;

/// The scene indices, in order, of active objects with a script that
/// defines `on_particle_hit`. Empty, and found without a look at any
/// script, while no enabled Particle System collides.
pub(super) fn listeners(world: &ComponentWorld, modules: Option<&Modules>) -> Vec<usize> {
    let Some(modules) = modules else {
        return Vec::new();
    };
    if world.scripts.is_empty() || !world.particles.collides() {
        return Vec::new();
    }
    let mut owners: Vec<usize> = world
        .scripts
        .iter()
        .enumerate()
        .filter(|(index, slot)| {
            slot.active
                && world.hierarchy.effectively_enabled[slot.owner_index]
                && modules.instances[*index]
                    .as_ref()
                    .is_some_and(Module::handles_particle_hit)
        })
        .map(|(_, slot)| slot.owner_index)
        .collect();
    owners.sort_unstable();
    owners.dedup();
    owners
}

/// Calls `on_particle_hit` on each active script of each hit's emitting
/// object, hit by hit, and in script order for one hit. Returns whether a
/// callback moved its object.
#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch(
    engine: &Engine,
    hits: &[ParticleHit],
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<bool, Diagnostic> {
    let mut callbacks = HashMap::<usize, Vec<usize>>::new();
    for (index, slot) in world.scripts.iter().enumerate() {
        if slot.active
            && world.hierarchy.effectively_enabled[slot.owner_index]
            && modules.instances[index]
                .as_ref()
                .is_some_and(Module::handles_particle_hit)
        {
            callbacks.entry(slot.owner_index).or_default().push(index);
        }
    }
    let mut had_transform_writes = false;
    for hit in hits {
        let Some(indices) = callbacks.get(&hit.owner) else {
            continue;
        };
        // An object removed since the hit is left out of `object`.
        let object = world
            .scene
            .objects
            .get(hit.contact.object)
            .map(|object| object.id.as_str());
        for &index in indices {
            let slot = &world.scripts[index];
            let binding = &authoring.bindings[&slot.component_id];
            let module = modules.instances[index]
                .as_mut()
                .expect("checked particle hit callback");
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
                module.invoke_particle_hit(engine, &before, &hit.contact, object, attempt)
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
