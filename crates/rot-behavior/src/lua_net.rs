//! `host.net`: hosting, joining and messages between running games.
use mlua::{Lua, Table, Value};
use serde_json::{Map, Number, Value as Json};

use crate::lua_component::{current_callback, emit_event_lua, read_only_table};
use crate::net::{
    check_name, check_payload, NetCommand, NetEvent, MAX_PAYLOAD_BYTES, MAX_PAYLOAD_DEPTH,
    MAX_PAYLOAD_KEYS, MAX_STRING_BYTES,
};

const DEFAULT_ADDRESS: &str = "127.0.0.1";
const MAX_ADDRESS_BYTES: usize = 255;

pub(super) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, 7)?;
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
        "leave",
        lua.create_function(|lua, ()| stage(lua, NetCommand::Leave))?,
    )?;
    table.raw_set(
        "send",
        lua.create_function(|lua, (name, payload, to): (Value, Value, Value)| {
            let Value::String(name) = name else {
                return Err(mlua::Error::runtime(
                    "host.net.send requires a message name string",
                ));
            };
            let name = name.to_str()?.to_owned();
            check_name(&name).map_err(mlua::Error::runtime)?;
            let to = match to {
                Value::Nil => None,
                Value::Integer(peer) => Some(
                    u32::try_from(peer)
                        .ok()
                        .filter(|peer| *peer > 0)
                        .ok_or_else(|| {
                            mlua::Error::runtime("host.net.send peer must be a peer id")
                        })?,
                ),
                _ => return Err(mlua::Error::runtime("host.net.send peer must be a peer id")),
            };
            let mut keys = 0;
            let payload = to_json(&payload, 0, &mut keys)?;
            let bytes = serde_json::to_vec(&payload).map_err(mlua::Error::external)?;
            if bytes.len() > MAX_PAYLOAD_BYTES {
                return Err(mlua::Error::runtime(
                    "network payloads are at most 60 KiB as JSON",
                ));
            }
            stage(lua, NetCommand::Send { to, name, payload })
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
    read_only_table(lua, &table)
}

fn stage(lua: &Lua, command: NetCommand) -> mlua::Result<()> {
    current_callback(lua)?.scene.stage_net(command)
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

/// Converts a script value under the same limits a peer's payload must meet.
fn to_json(value: &Value, depth: usize, keys: &mut usize) -> mlua::Result<Json> {
    Ok(match value {
        Value::Nil => Json::Null,
        Value::Boolean(value) => Json::Bool(*value),
        Value::Integer(value) => Json::Number((*value).into()),
        Value::Number(value) => Json::Number(
            Number::from_f64(*value)
                .ok_or_else(|| mlua::Error::runtime("network payload numbers must be finite"))?,
        ),
        Value::String(text) => Json::String(payload_string(text)?),
        Value::Table(table) => {
            if table.metatable().is_some() {
                return Err(mlua::Error::runtime(
                    "network payload tables must not have metatables",
                ));
            }
            let mut fields = Map::new();
            let mut items = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                *keys += 1;
                if *keys > MAX_PAYLOAD_KEYS {
                    return Err(mlua::Error::runtime(
                        "network payloads hold at most 62 table entries",
                    ));
                }
                if depth >= MAX_PAYLOAD_DEPTH {
                    return Err(mlua::Error::runtime(
                        "network payloads nest at most 3 tables deep",
                    ));
                }
                let value = to_json(&value, depth + 1, keys)?;
                match key {
                    Value::String(key) if items.is_empty() => {
                        fields.insert(payload_string(&key)?, value);
                    }
                    Value::Integer(index) if fields.is_empty() && index > 0 => {
                        items.push((index, value));
                    }
                    _ => {
                        return Err(mlua::Error::runtime(
                            "network payload tables use either string keys or a sequence",
                        ))
                    }
                }
            }
            if items.is_empty() {
                Json::Object(fields)
            } else {
                items.sort_unstable_by_key(|(index, _)| *index);
                if items
                    .last()
                    .is_some_and(|(last, _)| *last != items.len() as i64)
                {
                    return Err(mlua::Error::runtime(
                        "network payload sequences must have no gaps",
                    ));
                }
                Json::Array(items.into_iter().map(|(_, value)| value).collect())
            }
        }
        Value::UserData(_) => {
            return Err(mlua::Error::runtime(
                "network payloads cannot carry Object handles; send an id or a name",
            ))
        }
        _ => {
            return Err(mlua::Error::runtime(
                "network payloads support nil, booleans, numbers, strings and plain tables",
            ))
        }
    })
}

fn payload_string(text: &mlua::LuaString) -> mlua::Result<String> {
    if text.as_bytes().len() > MAX_STRING_BYTES {
        return Err(mlua::Error::runtime(
            "network payload strings are at most 4096 bytes",
        ));
    }
    Ok(text.to_str()?.to_owned())
}

fn to_lua(lua: &Lua, value: &Json) -> mlua::Result<Value> {
    Ok(match value {
        Json::Null => Value::Nil,
        Json::Bool(value) => Value::Boolean(*value),
        Json::Number(number) => match number.as_i64() {
            Some(value) => Value::Integer(value),
            None => Value::Number(number.as_f64().unwrap_or(0.0)),
        },
        Json::String(text) => Value::String(lua.create_string(text)?),
        Json::Array(values) => {
            let table = lua.create_table_with_capacity(values.len(), 0)?;
            for (index, value) in values.iter().enumerate() {
                table.raw_set(index + 1, to_lua(lua, value)?)?;
            }
            Value::Table(table)
        }
        Json::Object(fields) => {
            let table = lua.create_table_with_capacity(0, fields.len())?;
            for (key, value) in fields {
                table.raw_set(key.as_str(), to_lua(lua, value)?)?;
            }
            Value::Table(table)
        }
    })
}

/// Delivers this tick's network events to `host.on` listeners. `attempt`
/// is told each event name so a failed tick is attributed to its listeners.
pub(super) fn dispatch(lua: &Lua, mut attempt: impl FnMut(&str)) -> mlua::Result<()> {
    let view = current_callback(lua)?.scene.net().clone();
    if view.events.is_empty() {
        return Ok(());
    }
    for event in view.events.iter() {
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
                table.raw_set("data", to_lua(lua, payload)?)?;
                format!("net:{name}")
            }
        };
        attempt(&name);
        emit_event_lua(lua, (lua.create_string(&name)?, Value::Table(table)))?;
    }
    current_callback(lua)?.scene.deliver_net(view.state);
    Ok(())
}
