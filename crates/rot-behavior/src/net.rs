//! Network sessions as seen by a running game.
//!
//! The engine never opens a socket. A host owns a driver: before a step it
//! hands the driver's events to [`crate::Runtime::set_net_inbox`], and after
//! the host accepts a committed step it gives
//! [`crate::Runtime::take_net_outbox`] back to the driver. Without a driver
//! the inbox stays empty, the status stays `offline` and runs stay
//! deterministic.
use serde_json::Value as Json;
use std::sync::Arc;

/// Message names are 1 to 64 bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// Commands a game can stage in one tick.
pub const MAX_COMMANDS_PER_TICK: usize = 256;
/// Events a tick delivers to scripts; a driver keeps the rest for later ticks.
pub const MAX_EVENTS_PER_TICK: usize = 256;
/// A message payload serialized as JSON.
pub const MAX_PAYLOAD_BYTES: usize = 60 * 1024;
/// Nested tables inside a payload, so the delivered `{from, data}` table
/// stays inside the event payload limits.
pub const MAX_PAYLOAD_DEPTH: usize = 3;
/// Table entries across a payload, leaving two for `{from, data}`.
pub const MAX_PAYLOAD_KEYS: usize = 62;
/// One string or table key in a payload.
pub const MAX_STRING_BYTES: usize = 4096;
/// Peers in one session, the host included.
pub const MAX_PEERS: usize = 32;
/// Committed commands waiting for a host that never takes them, as in Play
/// Checks and headless runs. The oldest are dropped first.
const MAX_OUTBOX: usize = 4 * MAX_COMMANDS_PER_TICK;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetStatus {
    #[default]
    Offline,
    Hosting,
    Joining,
    Connected,
}

impl NetStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Hosting => "hosting",
            Self::Joining => "joining",
            Self::Connected => "connected",
        }
    }
}

/// What a game asked its host to do, in the order it asked.
#[derive(Clone, Debug, PartialEq)]
pub enum NetCommand {
    Host {
        address: String,
        port: u16,
    },
    Join {
        address: String,
        port: u16,
    },
    Leave,
    /// `to: None` reaches every other peer.
    Send {
        to: Option<u32>,
        name: String,
        payload: Json,
    },
}

/// What happened on the network since the last tick.
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    /// `id` is this game's peer number while hosting (1) or connected.
    Status {
        status: NetStatus,
        id: Option<u32>,
        error: Option<String>,
    },
    PeerJoined(u32),
    PeerLeft(u32),
    Message {
        from: u32,
        name: String,
        payload: Json,
    },
}

/// The committed session: what `host.net.status()`, `id()` and `peers()` read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NetState {
    pub(crate) status: NetStatus,
    pub(crate) id: Option<u32>,
    /// Sorted; never this game's own id.
    pub(crate) peers: Vec<u32>,
}

impl NetState {
    fn apply(&mut self, event: &NetEvent) {
        match event {
            NetEvent::Status { status, id, .. } => {
                self.status = *status;
                self.id = *id;
                if matches!(status, NetStatus::Offline | NetStatus::Joining) {
                    self.peers.clear();
                }
            }
            NetEvent::PeerJoined(peer) => {
                if Some(*peer) != self.id && self.peers.len() < MAX_PEERS {
                    if let Err(at) = self.peers.binary_search(peer) {
                        self.peers.insert(at, *peer);
                    }
                }
            }
            NetEvent::PeerLeft(peer) => {
                if let Ok(at) = self.peers.binary_search(peer) {
                    self.peers.remove(at);
                }
            }
            NetEvent::Message { .. } => {}
        }
    }
}

/// One tick's view: the state after this tick's events, and the events.
#[derive(Clone, Debug, Default)]
pub(crate) struct NetView {
    pub(crate) state: Arc<NetState>,
    pub(crate) events: Arc<[NetEvent]>,
}

/// Staged by one callback pass; committed with the rest of the tick.
#[derive(Debug, Default)]
pub(crate) struct NetWrites {
    pub(crate) commands: Vec<NetCommand>,
    /// Set when the pass delivered the view's events.
    pub(crate) delivered: Option<Arc<NetState>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct NetSession {
    state: Arc<NetState>,
    inbox: Arc<[NetEvent]>,
    outbox: Vec<NetCommand>,
}

impl NetSession {
    pub(crate) fn set_inbox(&mut self, mut events: Vec<NetEvent>) {
        events.truncate(MAX_EVENTS_PER_TICK);
        self.inbox = events.into();
    }

    pub(crate) fn take_outbox(&mut self) -> Vec<NetCommand> {
        std::mem::take(&mut self.outbox)
    }

    pub(crate) fn view(&self) -> NetView {
        let state = if self.inbox.is_empty() {
            Arc::clone(&self.state)
        } else {
            let mut state = NetState::clone(&self.state);
            for event in self.inbox.iter() {
                state.apply(event);
            }
            Arc::new(state)
        };
        NetView {
            state,
            events: Arc::clone(&self.inbox),
        }
    }

    pub(crate) fn commit(&mut self, writes: NetWrites) {
        if let Some(state) = writes.delivered {
            self.state = state;
            self.inbox = Arc::default();
        }
        if writes.commands.is_empty() {
            return;
        }
        self.outbox.extend(writes.commands);
        let excess = self.outbox.len().saturating_sub(MAX_OUTBOX);
        self.outbox.drain(..excess);
    }
}

/// Checks a message name from a script or a peer.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err(format!(
            "network message names must be 1 to {MAX_NAME_BYTES} bytes"
        ));
    }
    Ok(())
}

/// Checks a payload from a script or a peer against the payload limits.
/// The serialized size is checked by the caller, which has the bytes.
pub fn check_payload(payload: &Json) -> Result<(), String> {
    let mut keys = 0;
    check_value(payload, 0, &mut keys)
}

fn check_value(value: &Json, depth: usize, keys: &mut usize) -> Result<(), String> {
    let entry = |keys: &mut usize| {
        *keys += 1;
        if *keys > MAX_PAYLOAD_KEYS {
            return Err(format!(
                "network payloads hold at most {MAX_PAYLOAD_KEYS} table entries"
            ));
        }
        if depth >= MAX_PAYLOAD_DEPTH {
            return Err(format!(
                "network payloads nest at most {MAX_PAYLOAD_DEPTH} tables deep"
            ));
        }
        Ok(())
    };
    match value {
        Json::Null | Json::Bool(_) => Ok(()),
        Json::Number(number) => {
            if number.as_f64().is_some_and(f64::is_finite) {
                Ok(())
            } else {
                Err("network payload numbers must be finite".into())
            }
        }
        Json::String(text) => check_string(text),
        Json::Array(values) => values.iter().try_for_each(|value| {
            entry(keys)?;
            check_value(value, depth + 1, keys)
        }),
        Json::Object(fields) => fields.iter().try_for_each(|(key, value)| {
            entry(keys)?;
            check_string(key)?;
            check_value(value, depth + 1, keys)
        }),
    }
}

fn check_string(text: &str) -> Result<(), String> {
    if text.len() > MAX_STRING_BYTES {
        return Err(format!(
            "network payload strings are at most {MAX_STRING_BYTES} bytes"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn payload_limits_match_the_delivered_event_table() {
        assert!(check_payload(&json!({"a": {"b": {"c": 1}}})).is_ok());
        assert!(check_payload(&json!({"a": {"b": {"c": {"d": 1}}}})).is_err());
        let wide = (0..MAX_PAYLOAD_KEYS).map(|i| (i.to_string(), json!(i)));
        assert!(check_payload(&Json::Object(wide.collect())).is_ok());
        let wider = (0..=MAX_PAYLOAD_KEYS).map(|i| (i.to_string(), json!(i)));
        assert!(check_payload(&Json::Object(wider.collect())).is_err());
        assert!(check_payload(&json!("x".repeat(MAX_STRING_BYTES + 1))).is_err());
        assert!(check_name("").is_err());
        assert!(check_name(&"n".repeat(MAX_NAME_BYTES)).is_ok());
        assert!(check_name(&"n".repeat(MAX_NAME_BYTES + 1)).is_err());
    }

    #[test]
    fn the_view_applies_this_ticks_events_and_commit_keeps_them() {
        let mut session = NetSession::default();
        session.set_inbox(vec![
            NetEvent::Status {
                status: NetStatus::Connected,
                id: Some(2),
                error: None,
            },
            NetEvent::PeerJoined(1),
            NetEvent::PeerJoined(2),
            NetEvent::PeerJoined(3),
            NetEvent::PeerLeft(3),
        ]);
        let view = session.view();
        assert_eq!(view.state.status, NetStatus::Connected);
        assert_eq!(view.state.peers, [1]);
        // Undelivered events leave the committed state alone.
        session.commit(NetWrites::default());
        assert_eq!(session.state.status, NetStatus::Offline);
        session.commit(NetWrites {
            delivered: Some(view.state),
            ..NetWrites::default()
        });
        assert_eq!(session.state.id, Some(2));
        assert!(session.view().events.is_empty());
    }
}
