//! Deliver `host.net.send_to` messages to the scripts on their object, as
//! `on_net_message`, in the fixed-step transaction after `host.on` events.
use super::component_net_stand::PeerFaults;
use super::*;
use crate::net::NetEvent;
use crate::net_share::Work;

/// Calls `on_net_message` on each active script of each message's object.
/// Returns whether a callback moved its object, and how many messages
/// named an object this game does not have: one that is missing, or that
/// has neither Net Sync nor an ID from `host.net.spawn`. Those are dropped.
#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch(
    engine: &Engine,
    view: &crate::net::NetView,
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
    faults: &mut PeerFaults,
) -> Result<(bool, u64), Diagnostic> {
    faults.begin(engine);
    let mut dropped = 0;
    let mut had_transform_writes = false;
    // Each object's scripts that listen, found once a tick that has messages.
    let mut listeners: Option<HashMap<usize, Vec<usize>>> = None;
    'messages: for event in view.events.iter() {
        let NetEvent::ObjectMessage {
            from,
            object,
            name,
            payload,
        } = event
        else {
            continue;
        };
        // The driver checked these; a message that still fails is dropped
        // so a peer can never fail this game's tick.
        if crate::net::check_name(name).is_err() || crate::net::check_payload(payload).is_err() {
            dropped += 1;
            continue;
        }
        let Some(&owner) = world
            .object_indices
            .get(object.as_str())
            .filter(|_| view.state.shared_object(object))
        else {
            dropped += 1;
            continue;
        };
        if !world.hierarchy.effectively_enabled[owner] {
            continue;
        }
        let listeners = listeners.get_or_insert_with(|| {
            let mut found = HashMap::<usize, Vec<usize>>::new();
            for (index, slot) in world.scripts.iter().enumerate() {
                if slot.active
                    && modules.instances[index]
                        .as_ref()
                        .is_some_and(Module::handles_net_message)
                {
                    found.entry(slot.owner_index).or_default().push(index);
                }
            }
            found
        });
        for &index in listeners.get(&owner).map_or(&[][..], Vec::as_slice) {
            let slot = &world.scripts[index];
            let binding = &authoring.bindings[&slot.component_id];
            let module = modules.instances[index]
                .as_mut()
                .expect("checked net message callback");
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
                let _work = snapshot.work_for(Work::Message(*from), Some(name));
                let _slot_guard = lua_component::push_slot_override(&snapshot, index);
                module.invoke_net_message(engine, &before, (*from, object, name, payload), attempt)
            };
            if let Some(session) = engine.debugger.borrow_mut().as_mut() {
                session.clear();
            }
            let result = result.map_err(|error| {
                error.context(
                    &slot.component_id,
                    binding,
                    authoring.sources.get(&binding.source_id),
                )
            });
            let pose = match result {
                Ok(pose) => pose,
                Err(error) if faults.stop(engine, &error) => return Err(error),
                Err(error) => {
                    // What it did before it failed stays, but not its pose.
                    callback.flush_transform_writes(
                        &world.local_transforms,
                        transforms,
                        slot.owner_index,
                        None,
                    );
                    if faults.tell(
                        engine,
                        *from,
                        (&binding.source_id, "on_net_message".into()),
                        name,
                        &error,
                    ) {
                        continue;
                    }
                    break 'messages;
                }
            };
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
    faults.finish(engine);
    Ok((had_transform_writes, dropped))
}
