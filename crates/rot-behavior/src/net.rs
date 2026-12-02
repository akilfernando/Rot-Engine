//! Network sessions as seen by a running game.
//!
//! The engine never opens a socket. A host owns a driver: before a step it
//! hands the driver's events to [`crate::Runtime::set_net_inbox`], and after
//! the host accepts a committed step it gives
//! [`crate::Runtime::take_net_outbox`] back to the driver. Without a driver
//! the inbox stays empty, the status stays `offline` and runs stay
//! deterministic.
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};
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
/// The host's peer number.
pub const HOST_PEER: u32 = 1;
/// Net Sync poses in one `Sync`; more are split across several.
pub const MAX_SYNC_OBJECTS: usize = 256;
/// `Sync` and `Owner` events a tick handles, apart from the script limit.
pub const MAX_SYNC_EVENTS_PER_TICK: usize = 256;
/// A received translation, matching the scene's transform limit.
pub const MAX_SYNC_TRANSLATION: f32 = 10_000.0;
/// Events other than `Sync` kept for later ticks while ticks fail. Past
/// this the oldest are folded into the session state and dropped.
const MAX_RETAINED_EVENTS: usize = 4 * MAX_EVENTS_PER_TICK;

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
    /// Poses of Net Sync objects this game owns. Staged by the engine,
    /// never by a script; at most [`MAX_SYNC_OBJECTS`].
    Sync {
        tick: u64,
        objects: Vec<SyncPose>,
    },
    /// The host hands a Net Sync object to a peer.
    Owner {
        object: String,
        peer: u32,
    },
}

/// One Net Sync object's local position and rotation (a unit quaternion,
/// x y z w).
#[derive(Clone, Debug, PartialEq)]
pub struct SyncPose {
    pub object: String,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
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
    /// Poses from the peer that sent them. Never delivered to scripts.
    Sync {
        from: u32,
        tick: u64,
        objects: Vec<SyncPose>,
    },
    /// The host gave a Net Sync object to `peer`. Never delivered to scripts.
    Owner {
        object: String,
        peer: u32,
    },
}

impl NetEvent {
    /// Whether the event serves Net Sync rather than scripts.
    pub fn is_replication(&self) -> bool {
        matches!(self, Self::Sync { .. } | Self::Owner { .. })
    }
}

/// The committed session: what `host.net.status()`, `id()` and `peers()` read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NetState {
    pub(crate) status: NetStatus,
    pub(crate) id: Option<u32>,
    /// Sorted; never this game's own id.
    pub(crate) peers: Vec<u32>,
    /// Net Sync objects owned by a peer other than the host. Only objects
    /// in `synced` are kept, so peers cannot grow it.
    pub(crate) owners: BTreeMap<String, u32>,
    /// The scene's Net Sync object IDs.
    pub(crate) synced: Arc<BTreeSet<String>>,
}

impl NetState {
    /// Hosting or connected: a session that Net Sync serves.
    pub(crate) fn live(&self) -> bool {
        matches!(self.status, NetStatus::Hosting | NetStatus::Connected)
    }

    /// The peer that sends `object`'s pose, while in a session.
    pub(crate) fn owner(&self, object: &str) -> Option<u32> {
        (self.live() && self.synced.contains(object))
            .then(|| self.owners.get(object).copied().unwrap_or(HOST_PEER))
    }

    /// Whether this game decides where `object` is: it owns it, there is no
    /// session, or the object is not synced.
    pub(crate) fn is_owner(&self, object: &str) -> bool {
        self.owner(object)
            .is_none_or(|owner| Some(owner) == self.id)
    }

    pub(crate) fn set_owner(&mut self, object: &str, peer: u32) {
        if !self.synced.contains(object) {
            return;
        }
        if peer == HOST_PEER {
            self.owners.remove(object);
        } else {
            self.owners.insert(object.to_owned(), peer);
        }
    }

    fn apply(&mut self, event: &NetEvent) {
        match event {
            NetEvent::Status { status, id, .. } => {
                self.status = *status;
                self.id = *id;
                // Every status starts or ends a session.
                self.owners.clear();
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
                // A peer's objects return to the host when it leaves.
                self.owners.retain(|_, owner| owner != peer);
            }
            NetEvent::Owner { object, peer } => self.set_owner(object, *peer),
            NetEvent::Message { .. } | NetEvent::Sync { .. } => {}
        }
    }
}

/// One tick's view: the state after this tick's events, and the events.
#[derive(Clone, Debug, Default)]
pub(crate) struct NetView {
    pub(crate) state: Arc<NetState>,
    pub(crate) events: Arc<[NetEvent]>,
    /// How many inbox events this view covers.
    consumed: usize,
}

/// Staged by one callback pass; committed with the rest of the tick.
#[derive(Debug, Default)]
pub(crate) struct NetWrites {
    pub(crate) commands: Vec<NetCommand>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct NetSession {
    state: Arc<NetState>,
    /// Events no committed tick has handled yet, oldest first.
    inbox: Arc<[NetEvent]>,
    outbox: Vec<NetCommand>,
}

impl NetSession {
    /// Starts the scene's session with its Net Sync object IDs.
    pub(crate) fn set_synced(&mut self, synced: BTreeSet<String>) {
        Arc::make_mut(&mut self.state).synced = Arc::new(synced);
    }

    /// Adds a driver poll after the events failed ticks left behind. A
    /// scene without Net Sync objects drops replication events here.
    pub(crate) fn set_inbox(&mut self, mut events: Vec<NetEvent>) {
        if self.state.synced.is_empty() {
            events.retain(|event| !event.is_replication());
        }
        if self.inbox.is_empty() {
            self.inbox = events.into();
        } else if events.is_empty() {
            return;
        } else {
            self.inbox = self.inbox.iter().cloned().chain(events).collect();
        }
        self.retain();
    }

    /// Bounds what failed ticks leave: the newest `Sync` events, and the
    /// newest other events with the oldest folded into the state.
    fn retain(&mut self) {
        let syncs = self
            .inbox
            .iter()
            .filter(|event| matches!(event, NetEvent::Sync { .. }))
            .count();
        let others = self.inbox.len() - syncs;
        if syncs <= MAX_SYNC_EVENTS_PER_TICK && others <= MAX_RETAINED_EVENTS {
            return;
        }
        let mut drop_syncs = syncs.saturating_sub(MAX_SYNC_EVENTS_PER_TICK);
        let mut fold = others.saturating_sub(MAX_RETAINED_EVENTS);
        let mut kept = Vec::with_capacity(self.inbox.len());
        for event in self.inbox.iter() {
            if matches!(event, NetEvent::Sync { .. }) {
                if drop_syncs > 0 {
                    drop_syncs -= 1;
                    continue;
                }
            } else if fold > 0 {
                fold -= 1;
                Arc::make_mut(&mut self.state).apply(event);
                continue;
            }
            kept.push(event.clone());
        }
        self.inbox = kept.into();
    }

    pub(crate) fn take_outbox(&mut self) -> Vec<NetCommand> {
        std::mem::take(&mut self.outbox)
    }

    /// No events wait and no other game is connected, so Net Sync has
    /// nothing to send or receive.
    pub(crate) fn is_idle(&self) -> bool {
        self.inbox.is_empty() && self.state.peers.is_empty()
    }

    /// The next tick's events, at most a tick's worth for scripts and for
    /// Net Sync each, and the state after them.
    pub(crate) fn view(&self) -> NetView {
        if self.inbox.is_empty() {
            return NetView {
                state: Arc::clone(&self.state),
                events: Arc::default(),
                consumed: 0,
            };
        }
        let (mut scripts, mut replication) = (0, 0);
        let consumed = self
            .inbox
            .iter()
            .position(|event| {
                let count = if event.is_replication() {
                    &mut replication
                } else {
                    &mut scripts
                };
                *count += 1;
                scripts > MAX_EVENTS_PER_TICK || replication > MAX_SYNC_EVENTS_PER_TICK
            })
            .unwrap_or(self.inbox.len());
        let mut state = NetState::clone(&self.state);
        for event in &self.inbox[..consumed] {
            state.apply(event);
        }
        NetView {
            state: Arc::new(state),
            events: if consumed == self.inbox.len() {
                Arc::clone(&self.inbox)
            } else {
                self.inbox[..consumed].into()
            },
            consumed,
        }
    }

    /// A committed tick handled `view`'s events: its state becomes the
    /// session's and the events leave the inbox.
    pub(crate) fn consume(&mut self, view: NetView) {
        if view.consumed == 0 {
            return;
        }
        self.state = view.state;
        self.inbox = if view.consumed >= self.inbox.len() {
            Arc::default()
        } else {
            self.inbox[view.consumed..].into()
        };
    }

    /// A committed tick with no listener: its events change only the state.
    pub(crate) fn consume_unheard(&mut self) {
        if !self.inbox.is_empty() {
            self.consume(self.view());
        }
    }

    pub(crate) fn state(&self) -> &Arc<NetState> {
        &self.state
    }

    pub(crate) fn commit(&mut self, writes: NetWrites) {
        for command in &writes.commands {
            if let NetCommand::Owner { object, peer } = command {
                Arc::make_mut(&mut self.state).set_owner(object, *peer);
            }
        }
        self.push(writes.commands);
    }

    /// Commands staged once a tick has committed, such as Net Sync poses.
    pub(crate) fn push(&mut self, commands: Vec<NetCommand>) {
        if commands.is_empty() {
            return;
        }
        self.outbox.extend(commands);
        let excess = self.outbox.len().saturating_sub(MAX_OUTBOX);
        self.outbox.drain(..excess);
    }
}

/// Checks a Net Sync object ID from a peer as scene IDs are checked.
pub fn check_object_id(id: &str) -> Result<(), String> {
    rot_scene::validate_id(id).map_err(|error| error.to_string())
}

/// Checks a `Sync` from a peer and makes each rotation a unit quaternion.
pub fn check_sync(objects: &mut [SyncPose]) -> Result<(), String> {
    if objects.is_empty() || objects.len() > MAX_SYNC_OBJECTS {
        return Err(format!("a Sync carries 1 to {MAX_SYNC_OBJECTS} objects"));
    }
    for pose in objects {
        check_object_id(&pose.object)?;
        if !pose
            .translation
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MAX_SYNC_TRANSLATION)
        {
            return Err(format!(
                "a Sync translation must be finite within ±{MAX_SYNC_TRANSLATION}"
            ));
        }
        let [x, y, z, w] = pose.rotation.map(f64::from);
        let length = (x * x + y * y + z * z + w * w).sqrt();
        if !length.is_finite() || length < 1e-6 {
            return Err("a Sync rotation must be a finite, non-zero quaternion".into());
        }
        pose.rotation = [x, y, z, w].map(|value| (value / length) as f32);
    }
    Ok(())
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
        // Unconsumed events leave the committed state alone.
        session.commit(NetWrites::default());
        assert_eq!(session.state.status, NetStatus::Offline);
        session.consume(view);
        assert_eq!(session.state.id, Some(2));
        assert!(session.view().events.is_empty());
    }

    fn sync(from: u32, object: &str) -> NetEvent {
        NetEvent::Sync {
            from,
            tick: 1,
            objects: vec![SyncPose {
                object: object.into(),
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
            }],
        }
    }

    #[test]
    fn failed_ticks_keep_their_events_within_bounds() {
        let mut session = NetSession::default();
        session.set_synced(["a".to_owned(), "b".to_owned()].into());
        let connected = NetEvent::Status {
            status: NetStatus::Connected,
            id: Some(2),
            error: None,
        };
        session.set_inbox(vec![connected.clone(), NetEvent::PeerJoined(1)]);
        // A tick that fails never consumes its view; the next poll adds on.
        let _failed = session.view();
        session.set_inbox(vec![NetEvent::Owner {
            object: "a".into(),
            peer: 2,
        }]);
        let view = session.view();
        assert_eq!(view.events.len(), 3);
        assert_eq!(view.state.owner("a"), Some(2));
        assert_eq!(view.state.owner("b"), Some(HOST_PEER));
        assert!(view.state.is_owner("a") && !view.state.is_owner("b"));
        // Owners only name the scene's Net Sync objects.
        session.set_inbox(vec![NetEvent::Owner {
            object: "stranger".into(),
            peer: 2,
        }]);
        assert_eq!(session.view().state.owners.len(), 1);
        session.consume(session.view());
        assert!(session.view().events.is_empty());
        // The owner leaving hands its objects back to the host.
        session.set_inbox(vec![NetEvent::PeerLeft(2)]);
        assert_eq!(session.view().state.owner("a"), Some(HOST_PEER));
        session.consume_unheard();

        // A tick takes at most 256 script events and 256 replication ones;
        // the rest wait for the next tick.
        let messages = (0..300).map(|i| NetEvent::Message {
            from: 1,
            name: "m".into(),
            payload: Json::from(i),
        });
        session.set_inbox(messages.collect());
        let view = session.view();
        assert_eq!(view.events.len(), MAX_EVENTS_PER_TICK);
        session.consume(view);
        assert_eq!(session.view().events.len(), 300 - MAX_EVENTS_PER_TICK);
        session.consume_unheard();

        // Retained Sync events keep the newest; other events past the bound
        // fold their state in, oldest first.
        for _ in 0..3 {
            session.set_inbox((0..200).map(|_| sync(1, "a")).collect());
        }
        let syncs = session.inbox.len();
        assert_eq!(syncs, MAX_SYNC_EVENTS_PER_TICK);
        session.consume_unheard();
        session.consume_unheard();
        let mut flood: Vec<NetEvent> = vec![NetEvent::Status {
            status: NetStatus::Offline,
            id: None,
            error: None,
        }];
        flood.extend((0..MAX_RETAINED_EVENTS).map(|_| NetEvent::PeerJoined(9)));
        session.set_inbox(flood);
        assert_eq!(session.inbox.len(), MAX_RETAINED_EVENTS);
        // The folded Offline status reached the state.
        assert_eq!(session.state.status, NetStatus::Offline);
        assert_eq!(session.view().state.peers, [9]);
    }

    #[test]
    fn scenes_without_net_sync_drop_replication_events() {
        let mut session = NetSession::default();
        session.set_inbox(vec![
            sync(1, "a"),
            NetEvent::Owner {
                object: "a".into(),
                peer: 2,
            },
            NetEvent::PeerJoined(1),
        ]);
        assert_eq!(session.view().events.len(), 1);
    }

    #[test]
    fn sync_checks_reject_bad_poses_and_normalise_rotations() {
        let pose = |object: &str, translation: [f32; 3], rotation: [f32; 4]| SyncPose {
            object: object.into(),
            translation,
            rotation,
        };
        let mut good = [pose("cube", [1.0, -2.0, 3.0], [0.0, 0.0, 0.0, 2.0])];
        check_sync(&mut good).unwrap();
        assert_eq!(good[0].rotation, [0.0, 0.0, 0.0, 1.0]);
        for mut bad in [
            vec![],
            vec![pose("", [0.0; 3], [0.0, 0.0, 0.0, 1.0])],
            vec![pose("a b", [0.0; 3], [0.0, 0.0, 0.0, 1.0])],
            vec![pose(&"x".repeat(129), [0.0; 3], [0.0, 0.0, 0.0, 1.0])],
            vec![pose("a", [f32::NAN, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0])],
            vec![pose("a", [f32::INFINITY, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0])],
            vec![pose("a", [10_001.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0])],
            vec![pose("a", [0.0; 3], [0.0; 4])],
            vec![pose("a", [0.0; 3], [f32::NAN, 0.0, 0.0, 1.0])],
            vec![pose("a", [0.0; 3], [f32::INFINITY, 0.0, 0.0, 1.0])],
            vec![pose("a", [0.0; 3], [0.0, 0.0, 0.0, 1.0]); MAX_SYNC_OBJECTS + 1],
        ] {
            assert!(check_sync(&mut bad).is_err(), "{bad:?}");
        }
    }
}
