//! Objects spawned over the network: `host.net.spawn`, who may destroy
//! them, and creating what other games spawned.
//!
//! A spawn in a session takes the ID `rot-net-{peer}-{n}`, from a counter
//! that commits with the tick, so the prefab's root, descendants and
//! components have the same IDs in every game. The spawn and its removal
//! are staged like every `host.net` call: a failed tick creates and sends
//! nothing.
use crate::net_share::Limit;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use mlua::{AnyUserData, Lua, Table};
use rot_scene::component_scene::{ComponentScene, ObjectNode};

use crate::component_topology::{ObjectSession, TopologyEdits, MAX_RUNTIME_ROWS};
use crate::lua_component::{
    current_callback, spawn_object, CallbackSnapshot, ObjectHandle, PrefabHandle,
};
use crate::net::{
    net_object_id, parse_net_object_id, NetCommand, SpawnAction, HOST_PEER, MAX_COMMANDS_PER_TICK,
    MAX_SPAWNED, MAX_SPAWNS_PER_TICK,
};

/// `host.net.spawn(prefab, pose)`: `host.spawn` outside a session.
pub(super) fn spawn(lua: &Lua, (prefab, pose): (AnyUserData, Table)) -> mlua::Result<AnyUserData> {
    let snapshot = current_callback(lua)?;
    let state = Arc::clone(&snapshot.scene.net().state);
    let Some(me) = state.id.filter(|_| state.live()) else {
        drop(snapshot);
        return spawn_object(lua, (prefab, pose, None));
    };
    let asset = {
        let handle = prefab.borrow::<PrefabHandle>().map_err(|_| {
            mlua::Error::runtime("host.net.spawn requires a prefab from a Script property")
        })?;
        if !snapshot.owns(&handle.session) {
            return Err(mlua::Error::runtime(
                "host.net.spawn requires a prefab from the current Play session",
            ));
        }
        handle.asset.clone()
    };
    let pose = crate::read_transform(&pose)?;
    let shares = &snapshot.shares;
    let (calls, spawns, last) = snapshot.scene.net_commands(|commands| {
        let mut spawns = 0;
        let mut last = 0;
        for command in commands.iter() {
            if let NetCommand::Spawn { object, .. } = command {
                spawns += 1;
                last = parse_net_object_id(object).map_or(last, |(_, number)| number);
            }
        }
        (commands.len(), spawns, last)
    });
    if shares.used(Limit::NetCalls, calls) >= MAX_COMMANDS_PER_TICK {
        return Err(mlua::Error::runtime(
            "host.net accepts at most 256 calls per tick",
        ));
    }
    let spawns = shares.used(Limit::Spawns, spawns);
    if spawns >= MAX_SPAWNS_PER_TICK {
        return Err(mlua::Error::runtime(format!(
            "host.net.spawn creates at most {MAX_SPAWNS_PER_TICK} objects a tick"
        )));
    }
    let session = &snapshot.lookup.session;
    let mut topology = snapshot.topology.borrow_mut();
    let (for_others, room) = snapshot.spawn_room(&topology);
    // What other games spawned does not count, nor do the spawns that this
    // game made for their messages: a player cannot use up the rest.
    let live = state
        .spawned_by(me)
        .filter(|object| session.is_for_others(object) == for_others)
        .count();
    if live + spawns >= MAX_SPAWNED {
        return Err(mlua::Error::runtime(format!(
            "a game holds at most {MAX_SPAWNED} objects from host.net.spawn"
        )));
    }
    // An ID from an earlier session can still be leaving this tick.
    let mut number = state.next_spawn.max(last);
    let object = loop {
        number = number
            .checked_add(1)
            .ok_or_else(|| mlua::Error::runtime("network object IDs exhausted"))?;
        let id = net_object_id(me, number);
        if !snapshot.lookup.ids.contains_key(&id)
            && !topology.is_pending(&id)
            && !topology.is_destroyed(&id)
            && !state.spawned.contains_key(&id)
        {
            break id;
        }
    };
    let instance = session
        .spawn_prefab_as(&asset, &object, pose.clone(), room)
        .map_err(mlua::Error::runtime)?;
    let handle = lua.create_userdata(ObjectHandle {
        session: Rc::downgrade(session),
        id: object.clone(),
    })?;
    // Nothing below can fail, so the object and its Spawn stage together.
    topology.spawn_prefab(instance, for_others);
    topology.attribute(snapshot.active_binding_id());
    snapshot.topology_dirty.set(true);
    shares.note(Limit::NetCalls, 1);
    shares.note(Limit::Spawns, 1);
    drop(topology);
    snapshot.scene.net_commands(|commands| {
        commands.push(NetCommand::Spawn {
            object,
            asset,
            pose,
        });
    });
    Ok(handle)
}

/// Before `host.destroy` removes `object`: in a session, an object from
/// `host.net.spawn` is destroyed only by the game that controls it or the
/// host, and every other game is told.
pub(super) fn stage_destroy(snapshot: &CallbackSnapshot, object: &str) -> mlua::Result<()> {
    let state = &snapshot.scene.net().state;
    if !state.live() {
        return Ok(());
    }
    let controller = match state.spawned.get(object) {
        Some(spawned) => spawned.controller,
        None => {
            let staged = snapshot.scene.net_commands(|commands| {
                commands.iter().any(
                    |command| matches!(command, NetCommand::Spawn { object: spawned, .. } if spawned == object),
                )
            });
            if !staged {
                return Ok(());
            }
            state.id.unwrap_or(HOST_PEER)
        }
    };
    if Some(controller) != state.id && state.id != Some(HOST_PEER) {
        return Err(mlua::Error::runtime(format!(
            "host.destroy: peer {controller} controls this network object; only that game or the host can destroy it"
        )));
    }
    snapshot.scene.net_commands(|commands| {
        let mut despawns = 0;
        for command in commands.iter() {
            if let NetCommand::Despawn { object: queued } = command {
                if queued == object {
                    return Ok(());
                }
                despawns += 1;
            }
        }
        let shares = &snapshot.shares;
        if shares.used(Limit::Despawns, despawns) >= MAX_SPAWNS_PER_TICK {
            return Err(mlua::Error::runtime(format!(
                "host.destroy removes at most {MAX_SPAWNS_PER_TICK} network objects a tick"
            )));
        }
        if shares.used(Limit::NetCalls, commands.len()) >= MAX_COMMANDS_PER_TICK {
            return Err(mlua::Error::runtime(
                "host.net accepts at most 256 calls per tick",
            ));
        }
        shares.note(Limit::NetCalls, 1);
        shares.note(Limit::Despawns, 1);
        commands.push(NetCommand::Despawn {
            object: object.to_owned(),
        });
        Ok(())
    })
}

/// Writes network warnings to the Console beside the tick's script logs.
pub(super) fn log_warnings(logs: &mut Vec<crate::ScriptLog>, warnings: Vec<String>) {
    logs.extend(warnings.into_iter().map(|message| crate::ScriptLog {
        binding_id: String::new(),
        object_id: String::new(),
        level: crate::ScriptLogLevel::Warning,
        message,
        location: None,
    }));
}

/// Queues what other games spawned and removed this tick beside the
/// scripts' own edits. A spawn this game cannot create is skipped with a
/// warning instead of failing the tick.
#[allow(clippy::too_many_arguments)]
pub(super) fn receive(
    topology: &mut TopologyEdits,
    actions: &[SpawnAction],
    session: &ObjectSession,
    scene: &ComponentScene,
    indices: &HashMap<String, usize>,
    warnings: &mut Vec<String>,
    // Whether a new object starts hidden here, and where each that does
    // goes with the enabled flag it would have had.
    starts_hidden: impl Fn(&ObjectNode) -> bool,
    hidden: &mut Vec<(String, bool)>,
) {
    let mut live_rows = None;
    for action in actions {
        match action {
            SpawnAction::Spawn {
                object,
                asset,
                pose,
            } => {
                if indices.contains_key(object) || topology.is_pending(object) {
                    warnings.push(format!(
                        "Skipped a network spawn of prefab {asset:?}: its ID is already in use"
                    ));
                    continue;
                }
                let mut instance = match session.spawn_prefab_as(
                    asset,
                    object,
                    pose.clone(),
                    topology.remaining_queue_rows(true),
                ) {
                    Ok(instance) => instance,
                    Err(error) => {
                        warnings.push(format!(
                            "Skipped a network spawn of prefab {asset:?}: {error}"
                        ));
                        continue;
                    }
                };
                let rows: usize = instance
                    .objects
                    .iter()
                    .map(|object| 1 + object.components.len())
                    .sum();
                let live = *live_rows.get_or_insert_with(|| session.runtime_rows(scene)[1]);
                let queued = MAX_RUNTIME_ROWS - topology.remaining_queue_rows(true);
                if live + queued + rows > MAX_RUNTIME_ROWS {
                    warnings.push(format!(
                        "Skipped a network spawn of prefab {asset:?}: the runtime population is full"
                    ));
                    continue;
                }
                if let Some(root) = instance.objects.first_mut() {
                    if starts_hidden(root) {
                        hidden.push((root.id.clone(), root.enabled));
                        root.enabled = false;
                    }
                }
                topology.spawn_prefab(instance, true);
            }
            SpawnAction::Destroy(object) => {
                if indices.contains_key(object) || topology.is_pending(object) {
                    topology.destroy(object);
                }
            }
        }
    }
}
