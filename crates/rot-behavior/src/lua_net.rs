//! `host.net`: hosting, joining and messages between running games.
use crate::net_share::Work;
use std::rc::Rc;
use std::sync::Arc;

use mlua::{Lua, Table, Value};

use crate::lua_component::{
    current_callback, emit_event_to_all, live_object_id, read_only_table, ObjectHandle,
};
use crate::lua_json::{to_json, to_lua, JsonLimits};
use crate::net::{
    check_announce_name, check_name, check_net_value, check_payload, check_value_key, NetCommand,
    NetEvent, NetStatus, DEFAULT_SEARCH, HOST_PEER, MAX_ANNOUNCE_NAME_BYTES, MAX_PAYLOAD_BYTES,
    MAX_PAYLOAD_DEPTH, MAX_PAYLOAD_KEYS, MAX_SEARCH, MAX_STRING_BYTES, MIN_SEARCH,
};

const DEFAULT_ADDRESS: &str = "127.0.0.1";
const MAX_ADDRESS_BYTES: usize = 255;
/// A script value must meet the same limits as a peer's payload.
const PAYLOAD_LIMITS: JsonLimits = JsonLimits {
    noun: "network payload",
    depth: MAX_PAYLOAD_DEPTH,
    entries: MAX_PAYLOAD_KEYS,
    string_bytes: MAX_STRING_BYTES,
};

/// Which player of an editor Play with several players this game is, and
/// how many there are: `(1, 1)` in an ordinary game. Fixed for a run.
#[derive(Clone, Copy)]
pub(super) struct PlayPlayers {
    pub(super) player: u8,
    pub(super) players: u8,
}

impl Default for PlayPlayers {
    fn default() -> Self {
        Self {
            player: 1,
            players: 1,
        }
    }
}

/// Where the namespace's backing table waits for `set_play_players`.
const BACKING: &str = "rot_net_backing";

/// Publish `host.net.play_player` and `host.net.play_players`.
pub(super) fn set_play_players(lua: &Lua, play: PlayPlayers) -> mlua::Result<()> {
    lua.set_app_data(play);
    if let Ok(table) = lua.named_registry_value::<Table>(BACKING) {
        write_play_players(&table, play)?;
    }
    Ok(())
}

/// Whether this game is a server with no window (`rot-player --server`).
#[derive(Clone, Copy, Default)]
pub(super) struct NetServer(pub(super) bool);

/// Publish `host.net.server`.
pub(super) fn set_server(lua: &Lua, server: bool) -> mlua::Result<()> {
    lua.set_app_data(NetServer(server));
    if let Ok(table) = lua.named_registry_value::<Table>(BACKING) {
        table.raw_set("server", server)?;
    }
    Ok(())
}

fn write_play_players(table: &Table, play: PlayPlayers) -> mlua::Result<()> {
    table.raw_set("play_player", play.player)?;
    table.raw_set("play_players", play.players)
}

/// `host.net.state(object)`: a copy of what the object's `on_predict` left
/// in its state last tick, or nil in a game that does not run it.
fn predicted_state(lua: &Lua, object: Value) -> mlua::Result<Value> {
    let object = live_object_id(lua, &object, "host.net.state")?;
    let predicted = Arc::clone(&current_callback(lua)?.scene.net().predicted);
    match predicted.get(&object) {
        Some(state) => crate::lua_predict::state_to_lua(lua, state).map(Value::Table),
        None => Ok(Value::Nil),
    }
}

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    // Every host table shares one backing table, so `set_play_players`
    // reaches each of them.
    if let Ok(table) = lua.named_registry_value::<Table>(BACKING) {
        return read_only_table(lua, &table);
    }
    let table = lua.create_table_with_capacity(0, 24)?;
    let play = lua
        .app_data_ref::<PlayPlayers>()
        .map(|play| *play)
        .unwrap_or_default();
    write_play_players(&table, play)?;
    let server = lua.app_data_ref::<NetServer>().map(|server| server.0);
    table.raw_set("server", server.unwrap_or_default())?;
    lua.set_named_registry_value(BACKING, &table)?;
    table.raw_set("spawn", lua.create_function(crate::net_spawn::spawn)?)?;
    table.raw_set(
        "set_value",
        lua.create_function(crate::net_value::set_value)?,
    )?;
    table.raw_set("value", lua.create_function(crate::net_value::value)?)?;
    table.raw_set("state", lua.create_function(predicted_state)?)?;
    table.raw_set(
        "host",
        lua.create_function(|lua, (port, address): (Value, Value)| {
            let port = port_number(port)?;
            let address = match address {
                Value::Nil => DEFAULT_ADDRESS.to_owned(),
                address => address_text(address)?,
            };
            stage(lua, NetCommand::Host { address, port })
        })?,
    )?;
    table.raw_set(
        "join",
        lua.create_function(|lua, (address, port): (Value, Value)| {
            let address = address_text(address)?;
            let port = port_number(port)?;
            stage(lua, NetCommand::Join { address, port })
        })?,
    )?;
    table.raw_set(
        "announce",
        lua.create_function(|lua, name: Value| {
            let name = match name {
                Value::Nil => None,
                Value::String(text) => {
                    let text = String::from_utf8(text.as_bytes().to_vec())
                        .map_err(|_| mlua::Error::runtime(announce_name_error()))?;
                    check_announce_name(&text).map_err(mlua::Error::runtime)?;
                    Some(text)
                }
                _ => return Err(mlua::Error::runtime(announce_name_error())),
            };
            let status = current_callback(lua)?.scene.net().state.status;
            if matches!(status, NetStatus::Joining | NetStatus::Connected) {
                return Err(mlua::Error::runtime(
                    "only the host can call host.net.announce",
                ));
            }
            stage(lua, NetCommand::Announce(name))
        })?,
    )?;
    table.raw_set(
        "search",
        lua.create_function(|lua, seconds: Value| {
            let seconds = match seconds {
                Value::Nil => DEFAULT_SEARCH.as_secs_f64(),
                Value::Integer(seconds) => seconds as f64,
                Value::Number(seconds) => seconds,
                _ => f64::NAN,
            };
            if !(MIN_SEARCH.as_secs_f64()..=MAX_SEARCH.as_secs_f64()).contains(&seconds) {
                return Err(mlua::Error::runtime(
                    "host.net.search takes 0.5 to 10 seconds",
                ));
            }
            let duration = std::time::Duration::from_secs_f64(seconds);
            stage(lua, NetCommand::Search { duration })
        })?,
    )?;
    table.raw_set(
        "leave",
        lua.create_function(|lua, ()| stage(lua, NetCommand::Leave))?,
    )?;
    table.raw_set(
        "send",
        lua.create_function(
            |lua, (name, payload, to, options): (Value, Value, Value, Value)| {
                let (name, payload, to) = message_parts("host.net.send", name, payload, to)?;
                let command = if unreliable(&options)? {
                    NetCommand::SendUnreliable { to, name, payload }
                } else {
                    NetCommand::Send { to, name, payload }
                };
                stage(lua, command)
            },
        )?,
    )?;
    table.raw_set(
        "send_to",
        lua.create_function(
            |lua, (object, name, payload, to): (Value, Value, Value, Value)| {
                let object = live_object_id(lua, &object, "host.net.send_to")?;
                let (name, payload, to) = message_parts("host.net.send_to", name, payload, to)?;
                let state = Arc::clone(&current_callback(lua)?.scene.net().state);
                // Outside a session nothing is sent, so any object will do.
                if state.live() && !state.shared_object(&object) {
                    return Err(mlua::Error::runtime(
                        "host.net.send_to requires a scene object with Net Sync or one from host.net.spawn: other objects have different IDs in each game",
                    ));
                }
                stage(
                    lua,
                    NetCommand::SendTo {
                        object,
                        to,
                        name,
                        payload,
                    },
                )
            },
        )?,
    )?;
    table.raw_set(
        "load_scene",
        lua.create_function(|lua, scene: Value| {
            let Value::String(scene) = scene else {
                return Err(mlua::Error::runtime(
                    "host.net.load_scene requires a scene name or filename from Scenes in Build",
                ));
            };
            let scene = scene.to_str()?.to_owned();
            let callback = current_callback(lua)?;
            if callback.scene.net().state.status != NetStatus::Hosting {
                return Err(mlua::Error::runtime(
                    "only the host can call host.net.load_scene; use host.load_scene to leave the session and load a scene alone",
                ));
            }
            let scene = callback.scene.scene_id(&scene)?;
            drop(callback);
            stage(lua, NetCommand::LoadScene { scene })
        })?,
    )?;
    table.raw_set(
        "status",
        lua.create_function(|lua, ()| {
            Ok(current_callback(lua)?.scene.net().state.status.as_str())
        })?,
    )?;
    table.raw_set(
        "id",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.net().state.id))?,
    )?;
    table.raw_set(
        "peers",
        lua.create_function(|lua, ()| {
            let peers = current_callback(lua)?.scene.net().state.peers.clone();
            lua.create_sequence_from(peers)
        })?,
    )?;
    table.raw_set(
        "ping",
        lua.create_function(|lua, peer: Value| {
            let peer =
                match peer {
                    Value::Nil => None,
                    peer => Some(peer_id(peer).ok_or_else(|| {
                        mlua::Error::runtime("host.net.ping takes nil or a peer id")
                    })?),
                };
            let state = Arc::clone(&current_callback(lua)?.scene.net().state);
            Ok(match peer {
                None => state.stats().ping_ms,
                Some(peer) => state.ping(peer),
            })
        })?,
    )?;
    table.raw_set(
        "stats",
        lua.create_function(|lua, ()| {
            let stats = current_callback(lua)?.scene.net().state.stats();
            let table = lua.create_table_with_capacity(0, 8)?;
            table.raw_set("role", stats.role())?;
            table.raw_set("peers", stats.peers)?;
            table.raw_set("ping_ms", stats.ping_ms)?;
            table.raw_set("sent_per_second", stats.sent_per_second)?;
            table.raw_set("received_per_second", stats.received_per_second)?;
            table.raw_set("path", stats.path)?;
            table.raw_set("loss", stats.loss)?;
            table.raw_set("corrections", stats.corrections)?;
            let dropped = current_callback(lua)?.scene.net().state.dropped_messages;
            table.raw_set("dropped", dropped)?;
            Ok(table)
        })?,
    )?;
    table.raw_set(
        "set_owner",
        lua.create_function(|lua, (object, peer): (Value, Value)| {
            let object = live_object_id(lua, &object, "host.net.set_owner")?;
            let peer = peer_id(peer)
                .ok_or_else(|| mlua::Error::runtime("host.net.set_owner peer must be a peer id"))?;
            let state = Arc::clone(&current_callback(lua)?.scene.net().state);
            if state.status != NetStatus::Hosting {
                return Err(mlua::Error::runtime(
                    "only the host can call host.net.set_owner",
                ));
            }
            if !state.synced.contains(&object) && !state.spawned.contains_key(&object) {
                return Err(mlua::Error::runtime(
                    "host.net.set_owner requires a scene object with Net Sync or one from host.net.spawn",
                ));
            }
            if peer != HOST_PEER && state.peers.binary_search(&peer).is_err() {
                return Err(mlua::Error::runtime(format!(
                    "host.net.set_owner: peer {peer} is not in the session"
                )));
            }
            stage(lua, NetCommand::Owner { object, peer })
        })?,
    )?;
    table.raw_set(
        "set_visible",
        lua.create_function(|lua, (object, peer, visible): (Value, Value, Value)| {
            let object = visible_object(lua, &object)?;
            let peer = peer_id(peer).ok_or_else(|| {
                mlua::Error::runtime("host.net.set_visible peer must be a peer id")
            })?;
            let visible = match visible {
                Value::Nil => None,
                Value::Boolean(visible) => Some(visible),
                _ => {
                    return Err(mlua::Error::runtime(
                        "host.net.set_visible takes true, false or nil",
                    ))
                }
            };
            let state = Arc::clone(&current_callback(lua)?.scene.net().state);
            if state.status != NetStatus::Hosting {
                return Err(mlua::Error::runtime(
                    "only the host can call host.net.set_visible",
                ));
            }
            if peer == HOST_PEER {
                return Err(mlua::Error::runtime(
                    "host.net.set_visible: the host always has every object",
                ));
            }
            if state.peers.binary_search(&peer).is_err() {
                return Err(mlua::Error::runtime(format!(
                    "host.net.set_visible: peer {peer} is not in the session"
                )));
            }
            stage(
                lua,
                NetCommand::SetVisible {
                    object,
                    peer,
                    visible,
                },
            )
        })?,
    )?;
    table.raw_set(
        "owner",
        lua.create_function(|lua, object: Value| {
            let object = live_object_id(lua, &object, "host.net.owner")?;
            Ok(current_callback(lua)?.scene.net().state.owner(&object))
        })?,
    )?;
    table.raw_set(
        "is_owner",
        lua.create_function(|lua, object: Value| {
            let object = live_object_id(lua, &object, "host.net.is_owner")?;
            Ok(current_callback(lua)?.scene.net().state.is_owner(&object))
        })?,
    )?;
    read_only_table(lua, &table)
}

/// A message's name, payload and optional peer, checked as `send` checks
/// them; `call` names the function in errors.
fn message_parts(
    call: &str,
    name: Value,
    payload: Value,
    to: Value,
) -> mlua::Result<(String, serde_json::Value, Option<u32>)> {
    let Value::String(name) = name else {
        return Err(mlua::Error::runtime(format!(
            "{call} requires a message name string"
        )));
    };
    let name = name.to_str()?.to_owned();
    check_name(&name).map_err(mlua::Error::runtime)?;
    let peer_error = || mlua::Error::runtime(format!("{call} peer must be a peer id"));
    let to = match to {
        Value::Nil => None,
        Value::Integer(peer) => Some(
            u32::try_from(peer)
                .ok()
                .filter(|peer| *peer > 0)
                .ok_or_else(peer_error)?,
        ),
        _ => return Err(peer_error()),
    };
    let payload = to_json(&payload, &PAYLOAD_LIMITS)?;
    let bytes = serde_json::to_vec(&payload).map_err(mlua::Error::external)?;
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(mlua::Error::runtime(
            "network payloads are at most 60 KiB as JSON",
        ));
    }
    Ok((name, payload, to))
}

/// The options of `host.net.send`: whether the message may be lost.
fn unreliable(options: &Value) -> mlua::Result<bool> {
    let wrong = || {
        mlua::Error::runtime("host.net.send options take unreliable, true or false, and no other")
    };
    let options = match options {
        Value::Nil => return Ok(false),
        Value::Table(options) if options.metatable().is_none() => options,
        _ => return Err(wrong()),
    };
    let mut unreliable = false;
    for pair in options.pairs::<Value, Value>() {
        match pair? {
            (Value::String(key), Value::Boolean(on)) if key.as_bytes() == b"unreliable" => {
                unreliable = on;
            }
            _ => return Err(wrong()),
        }
    }
    Ok(unreliable)
}

/// The object `host.net.set_visible` names: one with Net Sync, or one this
/// callback just spawned, which has it once the tick commits.
fn visible_object(lua: &Lua, object: &Value) -> mlua::Result<String> {
    const CALL: &str = "host.net.set_visible";
    let id = live_object_id(lua, object, CALL)?;
    let spawned = current_callback(lua)?.scene.net_commands(|commands| {
        commands.iter().any(
            |command| matches!(command, NetCommand::Spawn { object: spawned, .. } if *spawned == id),
        )
    });
    if spawned {
        return Ok(id);
    }
    crate::net_value::synced_object(lua, object, CALL)
}

fn stage(lua: &Lua, command: NetCommand) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    snapshot.scene.stage_net(command, &snapshot.shares)
}

/// A peer id: a whole number from 1, as an integer or a float.
fn peer_id(value: Value) -> Option<u32> {
    match value {
        Value::Integer(peer) => u32::try_from(peer).ok(),
        Value::Number(peer) if peer.fract() == 0.0 && peer >= 1.0 => {
            u32::try_from(peer as i64).ok()
        }
        _ => None,
    }
    .filter(|peer| *peer > 0)
}

fn port_number(value: Value) -> mlua::Result<u16> {
    match value {
        Value::Integer(port) => u16::try_from(port).ok().filter(|port| *port > 0),
        // A number Script property arrives as a float.
        Value::Number(port) if port.fract() == 0.0 && (1.0..=65535.0).contains(&port) => {
            Some(port as u16)
        }
        _ => None,
    }
    .ok_or_else(|| mlua::Error::runtime("network ports are integers from 1 to 65535"))
}

fn announce_name_error() -> String {
    format!("host.net.announce takes nil or a name of 1 to {MAX_ANNOUNCE_NAME_BYTES} bytes of text")
}

fn address_text(value: Value) -> mlua::Result<String> {
    match value {
        Value::String(text) if !text.as_bytes().is_empty() => {
            let text = text.to_str()?.to_owned();
            (text.len() <= MAX_ADDRESS_BYTES)
                .then_some(text)
                .ok_or_else(|| mlua::Error::runtime("network addresses are at most 255 bytes"))
        }
        _ => Err(mlua::Error::runtime(
            "network addresses are strings such as \"127.0.0.1\"",
        )),
    }
}

/// What the tick does around the events that [`dispatch`] delivers.
pub(super) trait Telling {
    /// Before the listeners of `name` run. A failed tick is attributed to
    /// them. Only messages and shared values share their instructions.
    fn begin(&mut self, name: &str, shares: bool);

    /// After they ran.
    fn end(&mut self);

    /// About an error in the script at `slot`, in a handler of what `peer`
    /// did: whether there are instructions left, or an error that ends the
    /// tick.
    fn failed(
        &mut self,
        peer: u32,
        name: &str,
        slot: usize,
        error: mlua::Error,
    ) -> mlua::Result<bool>;
}

/// What the listeners of an event run for.
fn work_of(event: &NetEvent, me: Option<u32>) -> Work {
    let work = match event {
        NetEvent::Message { from: peer, .. } | NetEvent::Value { from: peer, .. } => {
            Work::Message(*peer)
        }
        NetEvent::PeerJoined(peer)
        | NetEvent::PeerLeft(peer)
        | NetEvent::SceneReady { peer, .. }
        | NetEvent::SceneFailed { peer, .. } => Work::Coming(*peer),
        NetEvent::LoadScene { .. } | NetEvent::SceneLoaded { .. } => Work::Coming(HOST_PEER),
        _ => Work::Own,
    };
    if work.peer() == me {
        Work::Own
    } else {
        work
    }
}

/// Delivers this tick's network events to `host.on` listeners, in order.
/// Once messages and shared values have used up their instructions, the
/// rest of the tick's are left out; every other event is still told.
pub(super) fn dispatch(lua: &Lua, telling: &mut impl Telling) -> mlua::Result<()> {
    let view = current_callback(lua)?.scene.net().clone();
    let mut spent = false;
    for event in view.late.iter().chain(view.events.iter()) {
        let shares = matches!(event, NetEvent::Message { .. } | NetEvent::Value { .. });
        if spent && shares {
            continue;
        }
        let table = lua.create_table_with_capacity(0, 2)?;
        let name = match event {
            NetEvent::Status { status, error, .. } => {
                table.raw_set("status", status.as_str())?;
                table.raw_set("error", error.as_deref())?;
                "net_status".to_owned()
            }
            NetEvent::PeerJoined(peer) => {
                table.raw_set("peer", *peer)?;
                "net_peer_joined".to_owned()
            }
            NetEvent::PeerLeft(peer) => {
                table.raw_set("peer", *peer)?;
                "net_peer_left".to_owned()
            }
            NetEvent::Message {
                from,
                name,
                payload,
            } => {
                // The driver checked these; a message that still fails is
                // dropped so a peer can never fail this game's tick.
                if check_name(name).is_err() || check_payload(payload).is_err() {
                    continue;
                }
                table.raw_set("from", *from)?;
                table.raw_set("data", to_lua(lua, payload, None)?)?;
                format!("net:{name}")
            }
            NetEvent::Value {
                from,
                object,
                key,
                value,
            } => {
                // A value the session state ignored, with a warning, is
                // not heard either.
                let state = &view.state;
                if Some(*from) == state.id
                    || check_value_key(key).is_err()
                    || check_net_value(value).is_err()
                    || !state.synced.contains(object) && !state.spawned.contains_key(object)
                {
                    continue;
                }
                let snapshot = current_callback(lua)?;
                // It comes with its object, and is told in the next tick,
                // or its object could not appear or has gone.
                if !snapshot.lookup.ids.contains_key(object) {
                    continue;
                }
                let handle = lua.create_userdata(ObjectHandle {
                    session: Rc::downgrade(&snapshot.lookup.session),
                    id: object.clone(),
                })?;
                drop(snapshot);
                table.raw_set("object", handle)?;
                table.raw_set("key", key.as_str())?;
                table.raw_set("value", to_lua(lua, value, None)?)?;
                table.raw_set("from", *from)?;
                "net_value".to_owned()
            }
            NetEvent::Found {
                address,
                port,
                name,
                peers,
                max_peers,
            } => {
                table.raw_set("address", address.as_str())?;
                table.raw_set("port", *port)?;
                table.raw_set("name", name.as_str())?;
                table.raw_set("peers", *peers)?;
                table.raw_set("max_peers", *max_peers)?;
                "net_found".to_owned()
            }
            NetEvent::SearchDone => "net_search_done".to_owned(),
            NetEvent::LoadScene { scene, .. } => {
                table.raw_set("scene", scene.as_str())?;
                "net_scene_loading".to_owned()
            }
            NetEvent::SceneReady { peer, scene } => {
                table.raw_set("peer", *peer)?;
                table.raw_set("scene", scene.as_str())?;
                "net_scene_ready".to_owned()
            }
            NetEvent::SceneFailed { peer, scene, error } => {
                table.raw_set("peer", *peer)?;
                table.raw_set("scene", scene.as_str())?;
                table.raw_set("error", error.as_str())?;
                "net_scene_failed".to_owned()
            }
            NetEvent::SceneLoaded { scene, waiting } => {
                table.raw_set("scene", scene.as_str())?;
                table.raw_set(
                    "waiting",
                    lua.create_sequence_from(waiting.iter().copied())?,
                )?;
                "net_scene_loaded".to_owned()
            }
            // Net Sync and spawning handle these, and warnings go to the
            // Console; they never reach Lua.
            // Object messages go to the scripts on their object instead.
            NetEvent::ObjectMessage { .. }
            | NetEvent::Input { .. }
            | NetEvent::Answer { .. }
            | NetEvent::Sync { .. }
            | NetEvent::Anim { .. }
            | NetEvent::Owner { .. }
            | NetEvent::Spawn { .. }
            | NetEvent::Despawn { .. }
            | NetEvent::Show(_)
            | NetEvent::Hide { .. }
            | NetEvent::Quality(_)
            | NetEvent::Dropped(_)
            | NetEvent::Warning(_) => continue,
        };
        let work = work_of(event, view.state.id);
        let snapshot = current_callback(lua)?;
        let _work = snapshot.work_for(work, Some(&name));
        telling.begin(&name, shares);
        let payload = (lua.create_string(&name)?, Value::Table(table));
        let told = emit_event_to_all(lua, payload, |slot, error| match work.peer() {
            Some(peer) => {
                let left = telling.failed(peer, &name, slot, error)?;
                spent |= shares && !left;
                Ok(left)
            }
            None => Err(error),
        });
        telling.end();
        told?;
    }
    Ok(())
}
