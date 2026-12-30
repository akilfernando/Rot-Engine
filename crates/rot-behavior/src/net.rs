//! Network sessions as seen by a running game.
//!
//! The engine never opens a socket. A host owns a driver: before a step it
//! hands the driver's events to [`crate::Runtime::set_net_inbox`], and after
//! the host accepts a committed step it gives
//! [`crate::Runtime::take_net_outbox`] back to the driver. Without a driver
//! the inbox stays empty, the status stays `offline` and runs stay
//! deterministic.
use rot_scene::Transform;
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use crate::component_runtime::component_predict::PredictedStates;
use crate::net_predict::{PredictInput, PredictState};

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
/// A received velocity component, linear (units a second) or angular
/// (radians a second).
pub const MAX_SYNC_VELOCITY: f32 = 10_000.0;
/// Animator states, parameters or triggers in one `Anim` entry: the most a
/// state machine has.
pub const MAX_ANIM_ITEMS: usize = 256;
/// A received Animator clock, in normalized cycles or seconds.
pub const MAX_ANIM_TIME: f64 = 1.0e9;
/// Events other than `Sync` kept for later ticks while ticks fail. Past
/// this the oldest are folded into the session state and dropped.
const MAX_RETAINED_EVENTS: usize = 4 * MAX_EVENTS_PER_TICK;
/// Objects `host.net.spawn` keeps alive in one session.
pub const MAX_SPAWNED: usize = 1024;
/// `host.net.spawn` calls, and network objects destroyed, in one tick.
pub const MAX_SPAWNS_PER_TICK: usize = 64;
/// `Spawn`, `Despawn` and `Value` events a tick handles, apart from the
/// other limits. They share one lane so a value never overtakes the spawn
/// of its object.
pub const MAX_SPAWN_EVENTS_PER_TICK: usize = 4 * MAX_SPAWNS_PER_TICK;
/// Spawned objects a game tracks: [`MAX_SPAWNED`] with room for spawns that
/// crossed on the wire. Past this a received spawn is ignored.
pub const MAX_TRACKED_SPAWNED: usize = 3 * MAX_SPAWNED;
/// Distinct network warnings one session writes to the Console.
const MAX_WARNINGS: usize = 64;
/// How long after one of them there is room for another.
const WARNING_SECONDS: f64 = 10.0;
/// `host.net.set_value` keys are 1 to 32 bytes.
pub const MAX_VALUE_KEY_BYTES: usize = 32;
/// A shared string value.
pub const MAX_VALUE_TEXT_BYTES: usize = 256;
/// Numbers in a shared list value.
pub const MAX_VALUE_NUMBERS: usize = 4;
/// Shared values one object holds.
pub const MAX_VALUES_PER_OBJECT: usize = 16;
/// Values one game may add to an object as the host counts them: its
/// scripts' own, and those they set while they handled messages. The
/// players of a host share one such part.
pub const MAX_SENT_VALUES: usize = 2 * MAX_VALUES_PER_OBJECT;
/// Values a game keeps for an object: the host's part and the players'.
pub const MAX_TRACKED_VALUES: usize = 2 * MAX_SENT_VALUES;
/// Who added a value that this game set while it handled a message.
pub(crate) const FOR_OTHERS: u32 = 0;
/// The shared values of an object by key, each with who added it.
pub(crate) type ObjectValues = BTreeMap<String, (Json, u32)>;
/// `host.net.set_value` calls that stage a change in one tick.
pub const MAX_VALUE_SETS_PER_TICK: usize = 256;
/// `host.net.announce` names are 1 to 48 bytes of text.
pub const MAX_ANNOUNCE_NAME_BYTES: usize = 48;
/// Hosts one `host.net.search` reports.
pub const MAX_SEARCH_RESULTS: usize = 32;
/// How long `host.net.search` listens without an argument.
pub const DEFAULT_SEARCH: Duration = Duration::from_secs(2);
/// The shortest and longest search.
pub const MIN_SEARCH: Duration = Duration::from_millis(500);
pub const MAX_SEARCH: Duration = Duration::from_secs(10);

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
    /// `host.net.send` with `unreliable`: like `Send`, but it may be lost,
    /// or dropped for a newer one, rather than hold up anything.
    SendUnreliable {
        to: Option<u32>,
        name: String,
        payload: Json,
    },
    /// A message for the scripts on `object` in the other games: an object
    /// whose ID is the same in every game. `to: None` reaches every other
    /// peer.
    SendTo {
        object: String,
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
    /// Animators of Net Sync objects this game owns that have **Sync
    /// Animator**. Staged by the engine, never by a script; at most
    /// [`MAX_SYNC_OBJECTS`].
    Anim {
        tick: u64,
        objects: Vec<AnimPose>,
    },
    /// This game spawned a prefab with `host.net.spawn`.
    Spawn {
        object: String,
        asset: String,
        pose: Transform,
    },
    /// This game destroyed a spawned object.
    Despawn {
        object: String,
    },
    /// This game, the object's controller or the host, set a shared value;
    /// `null` removes it.
    Value {
        object: String,
        key: String,
        value: Json,
    },
    /// The host takes every game in the session to the scene with this ID
    /// in Scenes in Build (`host.net.load_scene`). Only a host's driver
    /// acts on it.
    LoadScene {
        scene: String,
    },
    /// The host found objects whose Net Sync is not sent to everyone: each
    /// game but the one that controls it starts with it hidden. Staged by
    /// the engine, before the [`Self::Show`] and [`Self::Hide`] of its tick.
    Limit {
        objects: Vec<String>,
    },
    /// The host found objects whose Net Sync has **Host Decides**, or no
    /// longer has it: where another game says they are counts no more.
    /// Staged by the engine.
    Decides {
        objects: Vec<(String, bool)>,
    },
    /// The input this game gave an object it plays and the host decides
    /// about, in its last ticks up to `number`. Staged by the engine, at
    /// most [`crate::net_predict::MAX_INPUT_TICKS`]; it may be lost.
    Input {
        object: String,
        number: u64,
        inputs: Vec<PredictInput>,
    },
    /// The host's answer to the peer that plays an object: its state in the
    /// host's tick `tick`, after input `used`, 0 before the first. Staged by
    /// the engine; it may be lost.
    Answer {
        peer: u32,
        object: String,
        tick: u64,
        used: u64,
        state: Arc<PredictState>,
    },
    /// The host lets `peer` see objects again, as they are now. Staged by
    /// the engine; the driver adds the shared values that changed meanwhile.
    Show {
        peer: u32,
        shown: Vec<Shown>,
    },
    /// The host stops sending `peer` these objects, which it hides.
    Hide {
        peer: u32,
        objects: Vec<String>,
    },
    /// `host.net.set_visible`: always send `peer` an object, never send it,
    /// or with `None` go by its Net Sync again. The engine keeps it; a
    /// driver never gets one.
    SetVisible {
        object: String,
        peer: u32,
        visible: Option<bool>,
    },
    /// The prefab assets this scene can spawn. The engine stages it before a
    /// `Host`, so the host can check what clients spawn.
    Prefabs(Arc<BTreeSet<String>>),
    /// While hosting, answer searches on the local network with this name;
    /// `None` stops answering.
    Announce(Option<String>),
    /// Search the local network for announcing hosts for this long,
    /// restarting any search under way.
    Search {
        duration: Duration,
    },
}

/// One Net Sync object's local position and rotation (a unit quaternion,
/// x y z w), and for a Dynamic body its linear and angular velocity.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncPose {
    pub object: String,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub velocity: Option<([f32; 3], [f32; 3])>,
}

/// An object as a game that starts seeing it finds it, from the peer that
/// controls it. The ticks are that peer's.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub from: u32,
    pub tick: u64,
    pub pose: SyncPose,
    /// Its Animator, with every parameter, when it is synced.
    pub anim: Option<(u64, AnimPose)>,
}

/// A parameter value in an `Anim` update. The receiving Animator reads a
/// number as its own Float or Int parameter.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum AnimValue {
    Bool(bool),
    Number(f64),
}

/// One Net Sync object's Animator, from the game that owns it: its state
/// machine's current state, clocks and any transition in progress, the
/// parameters that changed since the last update (every one when `full`)
/// and the triggers set since then. Indices are the Animator's own order
/// of states and parameters, the same in every game built from the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimPose {
    pub object: String,
    pub state: u16,
    /// Unwrapped normalized time in the current state.
    pub time: f64,
    /// Seconds on the layers' shared clock.
    pub layer_time: f64,
    pub speed: f64,
    /// From state, its normalized time, seconds elapsed and the length.
    pub blend: Option<(u16, f64, f64, f64)>,
    pub params: Vec<(u16, AnimValue)>,
    pub triggers: Vec<u16>,
    pub full: bool,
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
    /// A message for the scripts on `object`, which hear it as
    /// `on_net_message`. Dropped and counted when this game has no such
    /// object with Net Sync or from `host.net.spawn`.
    ObjectMessage {
        from: u32,
        object: String,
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
    /// Animators from the peer that sent them. Never delivered to scripts.
    Anim {
        from: u32,
        tick: u64,
        objects: Vec<AnimPose>,
    },
    /// The host lets this game see an object again. Never delivered to
    /// scripts.
    Show(Shown),
    /// The host stops sending this game an object: it is hidden here, with
    /// everything below it, until a `Show`. Never delivered to scripts.
    Hide {
        object: String,
    },
    /// On the host: what `from` did with an object it plays, in its ticks
    /// up to `number`. Never delivered to scripts.
    Input {
        from: u32,
        object: String,
        number: u64,
        inputs: Vec<Arc<PredictInput>>,
    },
    /// The host's word on an object this game plays; see
    /// [`NetCommand::Answer`]. Never delivered to scripts.
    Answer {
        object: String,
        tick: u64,
        used: u64,
        state: Arc<PredictState>,
    },
    /// `from` spawned a prefab as `object`. Never delivered to scripts.
    Spawn {
        from: u32,
        object: String,
        asset: String,
        pose: Transform,
    },
    /// `from` destroyed a spawned object. Never delivered to scripts.
    Despawn {
        from: u32,
        object: String,
    },
    /// `from` set a shared value on a Net Sync object; `null` removed it.
    /// Scripts hear it as `net_value`.
    Value {
        from: u32,
        object: String,
        key: String,
        value: Json,
    },
    /// The session's host chose a scene for every game: this game loads it
    /// once the tick that hears this commits, keeping the session.
    /// `generation` numbers the session's loads. Scripts hear it as
    /// `net_scene_loading` in the scene they are leaving.
    LoadScene {
        generation: u32,
        scene: String,
    },
    /// On the host: `peer` has loaded `scene`. Scripts hear `net_scene_ready`.
    SceneReady {
        peer: u32,
        scene: String,
    },
    /// On the host: `peer` could not load `scene` and left the session.
    /// Scripts hear `net_scene_failed`.
    SceneFailed {
        peer: u32,
        scene: String,
        error: String,
    },
    /// Every game has loaded `scene`, or the wait ended with `waiting` still
    /// loading. Scripts hear `net_scene_loaded`.
    SceneLoaded {
        scene: String,
        waiting: Vec<u32>,
    },
    /// Gameplay messages the driver dropped because they were sent for a
    /// scene that was no longer loaded. Never delivered to scripts.
    Dropped(u32),
    /// A search heard from an announcing host. `address` is where its
    /// answer came from, never text from the packet. Scripts hear it as
    /// `net_found`.
    Found {
        address: String,
        port: u16,
        name: String,
        peers: u32,
        max_peers: u32,
    },
    /// The search ended. Scripts hear it as `net_search_done`.
    SearchDone,
    /// The driver's latest measure of its connections, about once a second
    /// while in a session. Never delivered to scripts; `host.net.ping()` and
    /// `host.net.stats()` read it.
    Quality(NetQuality),
    /// Something the driver could not do or ignored, for the Console.
    Warning(String),
}

impl NetEvent {
    /// Whether the event serves Net Sync rather than scripts.
    pub fn is_replication(&self) -> bool {
        matches!(
            self,
            Self::Sync { .. }
                | Self::Input { .. }
                | Self::Answer { .. }
                | Self::Owner { .. }
                | Self::Anim { .. }
                | Self::Show(_)
                | Self::Hide { .. }
        )
    }

    /// Whether the event creates or removes a spawned object, or sets a
    /// value on an object: one ordered lane.
    pub fn is_spawning(&self) -> bool {
        matches!(
            self,
            Self::Spawn { .. } | Self::Despawn { .. } | Self::Value { .. }
        )
    }
}

/// 128 bits from the system's random number source, for a session's keys;
/// `None` when it has none to give.
pub fn random_key() -> Option<[u8; 16]> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}

/// How well this game's direct connections are doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetQuality {
    /// Round-trip time to each directly connected peer in milliseconds,
    /// sorted by peer: a host's clients, or a client's host.
    pub pings: Vec<(u32, f64)>,
    /// Bytes this game sent and received a second, over the last second.
    pub sent_per_second: f64,
    pub received_per_second: f64,
    /// Peers this game sends poses to by the fast path (UDP) rather than TCP.
    pub fast_peers: usize,
    /// The share, 0 to 1, of what they sent by it that did not arrive here;
    /// `None` without one.
    pub loss: Option<f64>,
}

/// A session at a glance: what `host.net.stats()` returns and the Stats
/// overlay's Network row shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetStats {
    pub status: NetStatus,
    /// Other games in the session.
    pub peers: usize,
    /// A client's round-trip time to the host; a host's mean over its
    /// clients. `None` before the first measurement.
    pub ping_ms: Option<f64>,
    pub sent_per_second: f64,
    pub received_per_second: f64,
    /// How poses go out: `"udp"`, `"tcp"`, or on a host `"mixed"`; `None`
    /// before the first measurement.
    pub path: Option<&'static str>,
    /// Per cent of the UDP datagrams sent here that did not arrive.
    pub loss: Option<f64>,
    /// How often in the last second the host's answer moved an object this
    /// game plays; `None` when it plays none with **Host Decides**.
    pub corrections: Option<u32>,
}

impl NetStats {
    /// `"host"`, `"client"` (joining or connected) or `"offline"`.
    pub fn role(&self) -> &'static str {
        match self.status {
            NetStatus::Offline => "offline",
            NetStatus::Hosting => "host",
            NetStatus::Joining | NetStatus::Connected => "client",
        }
    }

    /// The Stats overlay's Network row, such as "Host · 3 peers · 24 ms ·
    /// 1.8 kB/s · UDP · 2% lost"; none while offline.
    pub fn row(&self) -> Option<String> {
        let role = match self.status {
            NetStatus::Offline => return None,
            NetStatus::Joining => return Some("Joining".into()),
            NetStatus::Hosting => "Host",
            NetStatus::Connected => "Client",
        };
        let mut row = match self.peers {
            1 => format!("{role} · 1 peer"),
            count => format!("{role} · {count} peers"),
        };
        if let Some(ping) = self.ping_ms {
            row += &format!(" · {ping:.0} ms");
        }
        let rate = self.sent_per_second + self.received_per_second;
        row += &match rate {
            rate if rate < 1_000.0 => format!(" · {rate:.0} B/s"),
            rate if rate < 1_000_000.0 => format!(" · {:.1} kB/s", rate / 1.0e3),
            rate => format!(" · {:.1} MB/s", rate / 1.0e6),
        };
        row += match self.path {
            Some("udp") => " · UDP",
            Some("tcp") => " · TCP",
            Some(_) => " · UDP and TCP",
            None => "",
        };
        if let Some(loss) = self.loss {
            row += &format!(" · {loss:.0}% lost");
        }
        if let Some(count) = self.corrections {
            row += &format!(" · {count} corrected/s");
        }
        Some(row)
    }
}

/// A spawned object a session tracks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spawned {
    pub(crate) asset: String,
    /// The peer that moves and may destroy it: the spawner until the host
    /// hands it on.
    pub(crate) controller: u32,
}

/// What a tick's events do to this game's objects.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpawnAction {
    Spawn {
        object: String,
        asset: String,
        pose: Transform,
    },
    Destroy(String),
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
    /// Objects spawned in this session, by any peer.
    pub(crate) spawned: Arc<BTreeMap<String, Spawned>>,
    /// The prefab assets this scene can spawn.
    pub(crate) spawnable: Arc<BTreeSet<String>>,
    /// The number in this game's last network object ID. Never reset, so an
    /// ID is never reused in one run.
    pub(crate) next_spawn: u64,
    /// Shared values by object and key, at most [`MAX_VALUES_PER_OBJECT`]
    /// each. Only objects with Net Sync hold them.
    /// that this game added and more from others, each with who added it.
    pub(crate) values: Arc<BTreeMap<String, ObjectValues>>,
    /// On a client, the objects the host said it shows (`true`) or hides
    /// here. Only shared objects are kept, so the host cannot grow it.
    pub(crate) told: Arc<BTreeMap<String, bool>>,
    /// On the host, `host.net.set_visible` by object and peer.
    pub(crate) forced: Arc<BTreeMap<String, BTreeMap<u32, bool>>>,
    /// The driver's last measure of the session's connections.
    pub(crate) quality: NetQuality,
    /// Object messages dropped in this session because this game has no
    /// such object.
    pub(crate) dropped_messages: u64,
    /// See [`NetStats::corrections`].
    corrections: Option<u32>,
}

impl NetState {
    /// The measured round-trip time to `peer` in milliseconds, if this game
    /// connects to it directly and has measured it.
    pub(crate) fn ping(&self, peer: u32) -> Option<f64> {
        self.quality
            .pings
            .iter()
            .find(|(id, _)| *id == peer)
            .map(|(_, ping)| *ping)
    }

    pub(crate) fn stats(&self) -> NetStats {
        let pings = &self.quality.pings;
        let ping_ms = match self.status {
            NetStatus::Connected => self.ping(HOST_PEER),
            NetStatus::Hosting if !pings.is_empty() => {
                Some(pings.iter().map(|(_, ping)| ping).sum::<f64>() / pings.len() as f64)
            }
            _ => None,
        };
        // The first measurement has a ping.
        let path = (self.live() && !pings.is_empty()).then(|| match self.quality.fast_peers {
            0 => "tcp",
            fast if self.status == NetStatus::Connected || fast >= pings.len() => "udp",
            _ => "mixed",
        });
        NetStats {
            path,
            loss: self.quality.loss.map(|loss| loss * 100.0),
            status: self.status,
            peers: self.peers.len(),
            ping_ms,
            sent_per_second: self.quality.sent_per_second,
            received_per_second: self.quality.received_per_second,
            corrections: self.corrections,
        }
    }

    /// Whether `object` has the same ID in every game: it has Net Sync in
    /// this scene or came from `host.net.spawn`.
    pub(crate) fn shared_object(&self, object: &str) -> bool {
        self.synced.contains(object) || self.spawned.contains_key(object)
    }

    /// The session as a scene the host chose starts: the peers, IDs, pings
    /// and counts stay; owners, spawned objects and shared values end with
    /// the old scene, so the host owns every Net Sync object again.
    pub(crate) fn continued(&self) -> Self {
        Self {
            status: self.status,
            id: self.id,
            peers: self.peers.clone(),
            next_spawn: self.next_spawn,
            quality: self.quality.clone(),
            dropped_messages: self.dropped_messages,
            ..Self::default()
        }
    }

    /// Hosting or connected: a session that Net Sync serves.
    pub(crate) fn live(&self) -> bool {
        matches!(self.status, NetStatus::Hosting | NetStatus::Connected)
    }

    /// The peer that sends `object`'s pose, while in a session.
    pub(crate) fn owner(&self, object: &str) -> Option<u32> {
        if !self.live() {
            return None;
        }
        if let Some(spawned) = self.spawned.get(object) {
            return Some(spawned.controller);
        }
        self.synced
            .contains(object)
            .then(|| self.owners.get(object).copied().unwrap_or(HOST_PEER))
    }

    /// Whether this game decides where `object` is: it owns it, there is no
    /// session, or the object is not synced.
    pub(crate) fn is_owner(&self, object: &str) -> bool {
        self.owner(object)
            .is_none_or(|owner| Some(owner) == self.id)
    }

    /// Whether this game is not being sent `object`, and so hides it.
    /// `limited` is whether its Net Sync is sent to fewer than everyone:
    /// such an object starts hidden. The game that controls it, and the
    /// host, never hide it.
    pub(crate) fn hides(&self, object: &str, limited: bool) -> bool {
        self.status == NetStatus::Connected
            && !self.is_owner(object)
            && !self.told.get(object).copied().unwrap_or(!limited)
    }

    fn tell(&mut self, object: &str, shown: bool) {
        if self.shared_object(object) && self.told.get(object) != Some(&shown) {
            Arc::make_mut(&mut self.told).insert(object.to_owned(), shown);
        }
    }

    /// Keeps `host.net.set_visible` for `peer`, or with `None` forgets it.
    fn force(&mut self, object: &str, peer: u32, visible: Option<bool>) {
        let forced = Arc::make_mut(&mut self.forced);
        match visible {
            Some(visible) => {
                forced
                    .entry(object.to_owned())
                    .or_default()
                    .insert(peer, visible);
            }
            None => {
                if let Some(peers) = forced.get_mut(object) {
                    peers.remove(&peer);
                    if peers.is_empty() {
                        forced.remove(object);
                    }
                }
            }
        }
    }

    /// A shared value of `object`.
    pub(crate) fn value(&self, object: &str, key: &str) -> Option<&Json> {
        self.values.get(object)?.get(key).map(|(value, _)| value)
    }

    /// This game's ID; outside a session it is its own host.
    pub(crate) fn me(&self) -> u32 {
        self.id.unwrap_or(HOST_PEER)
    }

    /// The objects from `host.net.spawn` that `peer` spawned.
    pub(crate) fn spawned_by(&self, peer: u32) -> impl Iterator<Item = &str> {
        // No other ID sorts between the two.
        let ids = format!("rot-net-{peer}-")..format!("rot-net-{peer}.");
        self.spawned.range(ids).map(|(object, _)| object.as_str())
    }

    /// Sets or, with `null`, removes a shared value.
    pub(crate) fn set_value(&mut self, object: &str, key: &str, value: &Json, from: u32) {
        let values = Arc::make_mut(&mut self.values);
        if value.is_null() {
            if let Some(keys) = values.get_mut(object) {
                keys.remove(key);
                if keys.is_empty() {
                    values.remove(object);
                }
            }
        } else {
            values
                .entry(object.to_owned())
                .or_default()
                .entry(key.to_owned())
                .and_modify(|(known, _)| known.clone_from(value))
                .or_insert_with(|| (value.clone(), from));
        }
    }

    /// Drops the values and the visibility of an object that is gone.
    fn forget_object(&mut self, object: &str) {
        if self.told.contains_key(object) {
            Arc::make_mut(&mut self.told).remove(object);
        }
        if self.forced.contains_key(object) {
            Arc::make_mut(&mut self.forced).remove(object);
        }
        if self.values.contains_key(object) {
            Arc::make_mut(&mut self.values).remove(object);
        }
    }

    pub(crate) fn set_owner(&mut self, object: &str, peer: u32) {
        if self.spawned.contains_key(object) {
            if let Some(spawned) = Arc::make_mut(&mut self.spawned).get_mut(object) {
                spawned.controller = peer;
            }
            return;
        }
        if !self.synced.contains(object) {
            return;
        }
        if peer == HOST_PEER {
            self.owners.remove(object);
        } else {
            self.owners.insert(object.to_owned(), peer);
        }
    }

    /// Applies one event. What it does to objects goes to `actions`, and
    /// anything ignored from a peer to `warnings`.
    fn apply(
        &mut self,
        event: &NetEvent,
        actions: &mut Vec<SpawnAction>,
        warnings: &mut Vec<String>,
    ) {
        match event {
            NetEvent::Status { status, id, .. } => {
                self.status = *status;
                self.id = *id;
                // Every status starts or ends a session, and with it the
                // objects spawned in it and the values set in it.
                self.owners.clear();
                self.quality = NetQuality::default();
                self.dropped_messages = 0;
                self.told = Arc::default();
                self.forced = Arc::default();
                if !self.values.is_empty() {
                    self.values = Arc::default();
                }
                if !self.spawned.is_empty() {
                    actions.extend(self.spawned.keys().cloned().map(SpawnAction::Destroy));
                    self.spawned = Arc::default();
                }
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
                self.quality.pings.retain(|(id, _)| id != peer);
                if self.forced.values().any(|peers| peers.contains_key(peer)) {
                    let forced = Arc::make_mut(&mut self.forced);
                    forced.retain(|_, peers| {
                        peers.remove(peer);
                        !peers.is_empty()
                    });
                }
            }
            NetEvent::Quality(quality) => {
                if self.live() {
                    self.quality = quality.clone();
                }
            }
            NetEvent::Owner { object, peer } => {
                self.set_owner(object, *peer);
                // A game always has what it controls, and keeps it when
                // control moves on until the host says otherwise.
                if Some(*peer) == self.id {
                    self.tell(object, true);
                }
            }
            NetEvent::Show(shown) => self.tell(&shown.pose.object, true),
            NetEvent::Hide { object } => self.tell(object, false),
            NetEvent::Spawn {
                from,
                object,
                asset,
                pose,
            } => {
                if let Err(warning) = self.check_received_spawn(*from, object, asset, pose) {
                    warnings.push(warning);
                    return;
                }
                Arc::make_mut(&mut self.spawned).insert(
                    object.clone(),
                    Spawned {
                        asset: asset.clone(),
                        controller: *from,
                    },
                );
                actions.push(SpawnAction::Spawn {
                    object: object.clone(),
                    asset: asset.clone(),
                    pose: pose.clone(),
                });
            }
            NetEvent::Despawn { from, object } => {
                // Two games can remove an object at once; the second is moot.
                let Some(spawned) = self.spawned.get(object) else {
                    return;
                };
                if *from != HOST_PEER && *from != spawned.controller {
                    warnings.push(format!(
                        "Ignored peer {from} removing an object peer {} controls",
                        spawned.controller
                    ));
                    return;
                }
                Arc::make_mut(&mut self.spawned).remove(object);
                self.forget_object(object);
                actions.push(SpawnAction::Destroy(object.clone()));
            }
            NetEvent::Value {
                from,
                object,
                key,
                value,
            } => {
                if let Err(warning) = self.check_received_value(*from, object, key, value) {
                    warnings.push(warning);
                    return;
                }
                self.set_value(object, key, value, *from);
            }
            NetEvent::Warning(warning) => warnings.push(warning.clone()),
            NetEvent::Dropped(count) => {
                self.dropped_messages += u64::from(*count);
            }
            NetEvent::Message { .. }
            | NetEvent::ObjectMessage { .. }
            | NetEvent::Sync { .. }
            | NetEvent::Input { .. }
            | NetEvent::Answer { .. }
            | NetEvent::Anim { .. }
            | NetEvent::LoadScene { .. }
            | NetEvent::SceneReady { .. }
            | NetEvent::SceneFailed { .. }
            | NetEvent::SceneLoaded { .. }
            | NetEvent::Found { .. }
            | NetEvent::SearchDone => {}
        }
    }

    /// Why a value from a peer is ignored, if it is. The host has already
    /// checked that the sender controlled the object.
    pub(crate) fn check_received_value(
        &self,
        from: u32,
        object: &str,
        key: &str,
        value: &Json,
    ) -> Result<(), String> {
        if !self.live() || Some(from) == self.id {
            return Err(format!(
                "Ignored a network value claiming to come from peer {from}"
            ));
        }
        check_value_key(key)
            .and_then(|()| check_net_value(value))
            .map_err(|error| format!("Ignored a network value from peer {from}: {error}"))?;
        if !self.synced.contains(object) && !self.spawned.contains_key(object) {
            return Err(format!(
                "Ignored a network value from peer {from} for an object without Net Sync in this game"
            ));
        }
        let full = self
            .values
            .get(object)
            .is_some_and(|keys| keys.len() >= MAX_TRACKED_VALUES && !keys.contains_key(key));
        if full && !value.is_null() {
            return Err(format!(
                "Ignored network values past {MAX_TRACKED_VALUES} on one object"
            ));
        }
        Ok(())
    }

    /// Why a peer's spawn is ignored, if it is.
    fn check_received_spawn(
        &self,
        from: u32,
        object: &str,
        asset: &str,
        pose: &Transform,
    ) -> Result<(), String> {
        if !self.live() || Some(from) == self.id {
            return Err(format!(
                "Ignored a network spawn claiming to come from peer {from}"
            ));
        }
        check_spawn(from, object, asset, pose)
            .map_err(|error| format!("Ignored a network spawn from peer {from}: {error}"))?;
        if !self.spawnable.contains(asset) {
            return Err(format!(
                "Skipped a network spawn of prefab {asset:?}: no Script property in this scene references it"
            ));
        }
        if self.spawned.contains_key(object) {
            return Err(format!(
                "Ignored a network spawn from peer {from} of an object that already exists"
            ));
        }
        if self.spawned.len() >= MAX_TRACKED_SPAWNED {
            return Err(format!(
                "Ignored network spawns past {MAX_TRACKED_SPAWNED} objects"
            ));
        }
        Ok(())
    }
}

/// One tick's view: the state after this tick's events, and the events.
#[derive(Clone, Debug, Default)]
pub(crate) struct NetView {
    pub(crate) state: Arc<NetState>,
    pub(crate) events: Arc<[NetEvent]>,
    /// The last tick's `Value` events that came together with their object,
    /// which scripts can be handed now. The state has them already.
    pub(crate) late: Arc<[NetEvent]>,
    /// Objects this tick creates and removes for other games, in order.
    pub(crate) spawns: Arc<[SpawnAction]>,
    /// Peer data this tick ignored, for the Console.
    pub(crate) warnings: Arc<[String]>,
    /// What the last tick's `on_predict` runs left, by object.
    pub(crate) predicted: PredictedStates,
    /// How many inbox events this view covers.
    consumed: usize,
    /// Whether `spawns` starts with the backlog of folded events.
    backlog: bool,
}

impl NetView {
    /// The `Value` events for objects that appear with this tick's end.
    fn values_with_their_object(&self) -> Arc<[NetEvent]> {
        let mut spawned = BTreeSet::new();
        let mut values = Vec::new();
        for event in self.events.iter() {
            match event {
                NetEvent::Spawn { object, .. } => {
                    spawned.insert(object);
                }
                NetEvent::Value { object, .. } if spawned.contains(object) => {
                    values.push(event.clone());
                }
                _ => {}
            }
        }
        values.into()
    }
}

/// Staged by one callback pass; committed with the rest of the tick.
#[derive(Debug, Default)]
pub(crate) struct NetWrites {
    pub(crate) commands: Vec<NetCommand>,
    /// The values among them, by object and key, that were set while a
    /// script handled what another game sent.
    pub(crate) for_others: BTreeSet<(String, String)>,
}

impl NetWrites {
    pub(crate) fn note_value(&mut self, object: String, key: String, for_others: bool) {
        if for_others {
            self.for_others.insert((object, key));
        } else if !self.for_others.is_empty() {
            self.for_others.remove(&(object, key));
        }
    }
}

/// What the Console was told that other games can bring about: each thing
/// once, at most [`MAX_WARNINGS`] at a time, and later one more every
/// [`WARNING_SECONDS`]. A player who joins again and again can neither flood
/// the log nor silence it.
#[derive(Clone, Debug)]
struct Told<K> {
    /// The latest, oldest first.
    keys: std::collections::VecDeque<K>,
    room: usize,
    /// When `room` last grew.
    since: f64,
}

impl<K> Default for Told<K> {
    fn default() -> Self {
        Self {
            keys: Default::default(),
            room: MAX_WARNINGS,
            since: 0.0,
        }
    }
}

impl<K: PartialEq> Told<K> {
    /// Whether to tell of `key` now. What there is no room for is told
    /// when it comes up again later.
    fn is_news(&mut self, key: K, now: f64) -> bool {
        let more = ((now - self.since) / WARNING_SECONDS).max(0.0) as usize;
        if self.room.saturating_add(more) >= MAX_WARNINGS {
            (self.room, self.since) = (MAX_WARNINGS, now);
        } else if more > 0 {
            self.room += more;
            self.since += more as f64 * WARNING_SECONDS;
        }
        if self.room == 0 || self.keys.contains(&key) {
            return false;
        }
        self.room -= 1;
        if self.keys.len() >= MAX_WARNINGS {
            self.keys.pop_front();
        }
        self.keys.push_back(key);
        true
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct NetSession {
    state: Arc<NetState>,
    /// Events no committed tick has handled yet, oldest first.
    inbox: Arc<[NetEvent]>,
    outbox: Vec<NetCommand>,
    /// See [`NetView::late`].
    late: Arc<[NetEvent]>,
    /// Object changes of events folded while ticks failed, for the next
    /// tick that commits. A destroy cancels a spawn still waiting here, so
    /// the backlog stays within the tracked objects.
    backlog: Vec<SpawnAction>,
    /// Warnings already written this run.
    warned: Told<String>,
    /// Peers named in the Console, each with what for.
    warned_peers: Told<(u32, &'static str)>,
    /// Scripts named there for a fault, each with the event.
    warned_scripts: Told<(String, String)>,
    /// The scene a committed tick heard the host choose, for the game to
    /// load; see [`crate::Runtime::take_scene_request`].
    load: Option<String>,
    predicted: PredictedStates,
}

impl NetSession {
    /// What a committed tick's `on_predict` runs left, and the corrections
    /// of the last second.
    pub(crate) fn set_predicted(&mut self, predicted: PredictedStates, corrections: Option<u32>) {
        self.predicted = predicted;
        if self.state.corrections != corrections {
            Arc::make_mut(&mut self.state).corrections = corrections;
        }
    }

    /// The session of a scene the host chose, continuing `state`'s.
    pub(crate) fn continuing(state: &NetState) -> Self {
        Self {
            state: Arc::new(state.continued()),
            ..Self::default()
        }
    }

    /// The scene a committed tick heard the host choose, once.
    pub(crate) fn take_load(&mut self) -> Option<String> {
        self.load.take()
    }

    pub(crate) fn has_load(&self) -> bool {
        self.load.is_some()
    }

    /// Starts the scene's session with its Net Sync object IDs.
    pub(crate) fn set_synced(&mut self, synced: BTreeSet<String>) {
        Arc::make_mut(&mut self.state).synced = Arc::new(synced);
    }

    /// The prefab assets the scene can spawn, which peers may spawn too.
    pub(crate) fn set_spawnable(&mut self, assets: BTreeSet<String>) {
        Arc::make_mut(&mut self.state).spawnable = Arc::new(assets);
    }

    /// What this game hides, with the events of the next tick when this pass
    /// is one (`advance`); `None` in every game but a client that is not
    /// sent some object.
    pub(crate) fn hidden(
        &self,
        world: &crate::component_runtime::ComponentWorld,
        advance: bool,
    ) -> Option<crate::net_sync::NetHidden> {
        let connected = self.state.status == NetStatus::Connected;
        let changes = advance
            && self
                .inbox
                .iter()
                .any(|event| matches!(event, NetEvent::Status { .. }));
        if world.net_sync.is_empty() || !(connected || changes) {
            return None;
        }
        let state = if advance {
            self.view().state
        } else {
            Arc::clone(&self.state)
        };
        world
            .net_sync
            .hidden(&state, &world.scene, &world.object_indices)
    }

    /// Whether objects can be spawned in this scene's sessions.
    pub(crate) fn spawns(&self) -> bool {
        !self.state.spawnable.is_empty()
    }

    /// Adds a driver poll after the events failed ticks left behind. A
    /// scene without Net Sync objects or prefabs drops replication events
    /// here.
    pub(crate) fn set_inbox(&mut self, mut events: Vec<NetEvent>) {
        if self.state.synced.is_empty() && self.state.spawnable.is_empty() {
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
                let mut actions = Vec::new();
                Arc::make_mut(&mut self.state).apply(event, &mut actions, &mut Vec::new());
                for action in actions {
                    push_backlog(&mut self.backlog, action);
                }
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
        self.inbox.is_empty()
            && self.late.is_empty()
            && self.backlog.is_empty()
            && self.state.peers.is_empty()
    }

    /// The next tick's events, at most a tick's worth for scripts, for
    /// Net Sync and for spawns each, and the state after them.
    pub(crate) fn view(&self) -> NetView {
        if self.inbox.is_empty() && self.backlog.is_empty() {
            return NetView {
                state: Arc::clone(&self.state),
                predicted: Arc::clone(&self.predicted),
                late: Arc::clone(&self.late),
                ..NetView::default()
            };
        }
        let (mut scripts, mut replication, mut spawning) = (0, 0, 0);
        // A tick that hears a scene load is the scene's last: what follows
        // belongs to the next scene.
        let mut loading = false;
        let consumed = self
            .inbox
            .iter()
            .position(|event| {
                if loading {
                    return true;
                }
                loading = matches!(event, NetEvent::LoadScene { .. });
                let count = if event.is_replication() {
                    &mut replication
                } else if event.is_spawning() {
                    &mut spawning
                } else {
                    &mut scripts
                };
                *count += 1;
                scripts > MAX_EVENTS_PER_TICK
                    || replication > MAX_SYNC_EVENTS_PER_TICK
                    || spawning > MAX_SPAWN_EVENTS_PER_TICK
            })
            .unwrap_or(self.inbox.len());
        let mut state = NetState::clone(&self.state);
        let mut actions = self.backlog.clone();
        let mut warnings = Vec::new();
        for event in &self.inbox[..consumed] {
            state.apply(event, &mut actions, &mut warnings);
        }
        NetView {
            state: Arc::new(state),
            events: if consumed == self.inbox.len() {
                Arc::clone(&self.inbox)
            } else {
                self.inbox[..consumed].into()
            },
            late: Arc::clone(&self.late),
            spawns: actions.into(),
            warnings: warnings.into(),
            predicted: Arc::clone(&self.predicted),
            consumed,
            backlog: !self.backlog.is_empty(),
        }
    }

    /// A committed tick handled `view`'s events: its state becomes the
    /// session's and the events leave the inbox.
    pub(crate) fn consume(&mut self, view: NetView) {
        if view.backlog {
            self.backlog.clear();
        }
        self.late = view.values_with_their_object();
        if view.consumed == 0 {
            return;
        }
        for event in view.events.iter() {
            if let NetEvent::LoadScene { scene, .. } = event {
                self.load = Some(scene.clone());
            }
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

    /// After the population changes: values stay only on objects still in
    /// it with Net Sync.
    pub(crate) fn retain_values(&mut self, keep: impl Fn(&str) -> bool) {
        if self.state.values.keys().all(|object| keep(object)) {
            return;
        }
        let state = Arc::make_mut(&mut self.state);
        Arc::make_mut(&mut state.values).retain(|object, _| keep(object));
    }

    pub(crate) fn commit(&mut self, mut writes: NetWrites) {
        // The last scene a tick chose for the session wins.
        let loads = writes
            .commands
            .iter()
            .filter(|command| matches!(command, NetCommand::LoadScene { .. }))
            .count();
        if loads > 1 {
            let mut skip = loads - 1;
            writes.commands.retain(|command| {
                let earlier = matches!(command, NetCommand::LoadScene { .. }) && skip > 0;
                skip -= usize::from(earlier);
                !earlier
            });
        }
        let mut hosts = false;
        let mut values = false;
        let mut forces = false;
        for command in &writes.commands {
            match command {
                NetCommand::Owner { object, peer } => {
                    Arc::make_mut(&mut self.state).set_owner(object, *peer);
                }
                NetCommand::Spawn { object, asset, .. } => {
                    let state = Arc::make_mut(&mut self.state);
                    if let Some(id) = state.id {
                        Arc::make_mut(&mut state.spawned).insert(
                            object.clone(),
                            Spawned {
                                asset: asset.clone(),
                                controller: id,
                            },
                        );
                    }
                    if state.status == NetStatus::Connected {
                        state.tell(object, true);
                    }
                    if let Some((_, number)) = parse_net_object_id(object) {
                        state.next_spawn = state.next_spawn.max(number);
                    }
                }
                NetCommand::Despawn { object } => {
                    if self.state.spawned.contains_key(object) {
                        let state = Arc::make_mut(&mut self.state);
                        Arc::make_mut(&mut state.spawned).remove(object);
                        state.forget_object(object);
                    }
                }
                NetCommand::Value { object, key, value } => {
                    values = true;
                    let for_others = !writes.for_others.is_empty()
                        && writes.for_others.contains(&(object.clone(), key.clone()));
                    let state = Arc::make_mut(&mut self.state);
                    let from = if for_others { FOR_OTHERS } else { state.me() };
                    state.set_value(object, key, value, from);
                }
                NetCommand::SetVisible {
                    object,
                    peer,
                    visible,
                } => {
                    forces = true;
                    if self.state.shared_object(object) {
                        Arc::make_mut(&mut self.state).force(object, *peer, *visible);
                    }
                }
                NetCommand::Host { .. } => hosts = true,
                _ => {}
            }
        }
        // Outside a session a value stays in this game.
        if values && !self.state.live() {
            writes
                .commands
                .retain(|command| !matches!(command, NetCommand::Value { .. }));
        }
        // The engine acts on these itself, after the tick.
        if forces {
            writes
                .commands
                .retain(|command| !matches!(command, NetCommand::SetVisible { .. }));
        }
        if !hosts || self.state.spawnable.is_empty() {
            self.push(writes.commands);
            return;
        }
        // The host's driver checks clients' spawns against these.
        let mut commands = Vec::with_capacity(writes.commands.len() + 1);
        for command in writes.commands {
            if matches!(command, NetCommand::Host { .. }) {
                commands.push(NetCommand::Prefabs(Arc::clone(&self.state.spawnable)));
            }
            commands.push(command);
        }
        self.push(commands);
    }

    /// Each warning once, as [`Told`] has room; `now` is in seconds.
    pub(crate) fn new_warnings(&mut self, warnings: &[String], now: f64) -> Vec<String> {
        warnings
            .iter()
            .filter(|warning| self.warned.is_news((*warning).clone(), now))
            .cloned()
            .collect()
    }

    /// One warning for each peer and kind, and one for each script and
    /// event, as [`Told`] has room for each; `now` is in seconds.
    pub(crate) fn new_peer_warnings(
        &mut self,
        warnings: Vec<crate::net_sync::PeerWarning>,
        now: f64,
    ) -> Vec<String> {
        use crate::net_sync::About;
        warnings
            .into_iter()
            .filter_map(|warning| {
                let news = match warning.about {
                    About::Peer(peer, kind) => self.warned_peers.is_news((peer, kind), now),
                    About::Script(source, event) => {
                        self.warned_scripts.is_news((source, event), now)
                    }
                };
                news.then_some(warning.text)
            })
            .collect()
    }

    /// Which games the host shows objects to. A game handed an object that
    /// was hidden from it hears of the object before it controls it, so it
    /// never sends the pose it last had: such an object has its own `Show`.
    pub(crate) fn push_relevance(&mut self, commands: Vec<NetCommand>) {
        let mut rest = Vec::with_capacity(commands.len());
        for command in commands {
            let handed = match &command {
                NetCommand::Show { peer, shown } if shown.len() == 1 => {
                    self.outbox.iter().position(|queued| {
                        matches!(queued, NetCommand::Owner { object, peer: to }
                            if to == peer && *object == shown[0].pose.object)
                    })
                }
                _ => None,
            };
            match handed {
                Some(index) => self.outbox.insert(index, command),
                None => rest.push(command),
            }
        }
        self.push(rest);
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

/// Queues a folded event's object change; a destroy cancels the spawn of
/// the same object if it still waits.
fn push_backlog(backlog: &mut Vec<SpawnAction>, action: SpawnAction) {
    if let SpawnAction::Destroy(object) = &action {
        let waiting = backlog.iter().position(
            |queued| matches!(queued, SpawnAction::Spawn { object: spawned, .. } if spawned == object),
        );
        if let Some(index) = waiting {
            backlog.remove(index);
            return;
        }
    }
    backlog.push(action);
}

/// The ID of `peer`'s `number`th spawned object, the same in every game.
pub fn net_object_id(peer: u32, number: u64) -> String {
    format!("rot-net-{peer}-{number}")
}

/// The peer and number of a network object ID in its one canonical form.
pub fn parse_net_object_id(id: &str) -> Option<(u32, u64)> {
    if id.len() > 64 {
        return None;
    }
    let (peer, number) = id.strip_prefix("rot-net-")?.split_once('-')?;
    let peer: u32 = peer.parse().ok()?;
    let number: u64 = number.parse().ok()?;
    (peer > 0 && number > 0 && net_object_id(peer, number) == id).then_some((peer, number))
}

/// Checks a spawn from `from`: the ID is one of its own, the asset ID is
/// well formed and the pose is a valid transform.
pub fn check_spawn(from: u32, object: &str, asset: &str, pose: &Transform) -> Result<(), String> {
    match parse_net_object_id(object) {
        Some((peer, _)) if peer == from => {}
        _ => return Err("the object ID is not one of that peer's".into()),
    }
    rot_scene::validate_id(asset).map_err(|_| "the prefab asset ID is malformed".to_owned())?;
    pose.validate().map_err(|error| error.to_string())
}

/// Checks an `Anim` from a peer: bounded counts, indices and finite clocks.
pub fn check_anim(objects: &[AnimPose]) -> Result<(), String> {
    if objects.is_empty() || objects.len() > MAX_SYNC_OBJECTS {
        return Err(format!("an Anim carries 1 to {MAX_SYNC_OBJECTS} objects"));
    }
    let time = |value: f64| value.is_finite() && value.abs() <= MAX_ANIM_TIME;
    for pose in objects {
        check_object_id(&pose.object)?;
        let index = |value: u16| usize::from(value) < MAX_ANIM_ITEMS;
        if !index(pose.state)
            || pose.params.len() > MAX_ANIM_ITEMS
            || pose.triggers.len() > MAX_ANIM_ITEMS
            || !pose.params.iter().all(|(param, value)| {
                index(*param) && !matches!(value, AnimValue::Number(n) if !time(*n))
            })
            || !pose.triggers.iter().all(|param| index(*param))
        {
            return Err(format!(
                "an Anim names states and parameters below {MAX_ANIM_ITEMS}, at most {MAX_ANIM_ITEMS} of each"
            ));
        }
        let blend_ok = pose.blend.is_none_or(|(from, phase, elapsed, length)| {
            index(from) && time(phase) && time(elapsed) && time(length) && length > 0.0
        });
        if !time(pose.time) || !time(pose.layer_time) || !time(pose.speed) || !blend_ok {
            return Err(format!(
                "an Anim clock must be finite within ±{MAX_ANIM_TIME}"
            ));
        }
    }
    Ok(())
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
        if let Some((linear, angular)) = pose.velocity {
            if !linear
                .iter()
                .chain(&angular)
                .all(|value| value.is_finite() && value.abs() <= MAX_SYNC_VELOCITY)
            {
                return Err(format!(
                    "a Sync velocity must be finite within ±{MAX_SYNC_VELOCITY}"
                ));
            }
        }
    }
    Ok(())
}

/// Checks a shared value's key from a script or a peer.
pub fn check_value_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_VALUE_KEY_BYTES {
        return Err(format!(
            "network value keys are 1 to {MAX_VALUE_KEY_BYTES} bytes"
        ));
    }
    Ok(())
}

/// Checks a shared value from a script or a peer: `null`, a boolean, a
/// finite number, a string up to 256 bytes or a list of 1 to 4 numbers.
pub fn check_net_value(value: &Json) -> Result<(), String> {
    let finite = |value: &Json| value.as_f64().is_some_and(f64::is_finite);
    match value {
        Json::Null | Json::Bool(_) => Ok(()),
        Json::Number(_) if finite(value) => Ok(()),
        Json::String(text) if text.len() <= MAX_VALUE_TEXT_BYTES => Ok(()),
        Json::String(_) => Err(format!(
            "network value strings are at most {MAX_VALUE_TEXT_BYTES} bytes"
        )),
        Json::Array(numbers)
            if (1..=MAX_VALUE_NUMBERS).contains(&numbers.len())
                && numbers.iter().all(finite) =>
        {
            Ok(())
        }
        _ => Err(format!(
            "network values are nil, a boolean, a finite number, a string or a list of 1 to {MAX_VALUE_NUMBERS} numbers"
        )),
    }
}

/// Whether two shared values are equal, comparing numbers by value so `1`
/// and `1.0` are the same.
pub fn same_net_value(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(a), Json::Number(b)) => a.as_f64() == b.as_f64(),
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_net_value(a, b))
        }
        _ => a == b,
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

/// Checks a name a host announces, from a script or a peer: 1 to 48 bytes
/// of text without control characters.
pub fn check_announce_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_ANNOUNCE_NAME_BYTES || name.chars().any(char::is_control)
    {
        return Err(format!(
            "announced names are 1 to {MAX_ANNOUNCE_NAME_BYTES} bytes of text"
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
    fn the_network_row_shows_role_peers_ping_and_rate_only_in_a_session() {
        let stats = |status, peers, ping_ms, rate: f64| NetStats {
            status,
            peers,
            ping_ms,
            sent_per_second: rate / 2.0,
            received_per_second: rate / 2.0,
            ..NetStats::default()
        };
        let row = |stats: NetStats| stats.row();
        assert_eq!(
            row(stats(NetStatus::Hosting, 3, Some(23.6), 1_800.0)).as_deref(),
            Some("Host · 3 peers · 24 ms · 1.8 kB/s")
        );
        assert_eq!(
            row(stats(NetStatus::Hosting, 0, None, 0.0)).as_deref(),
            Some("Host · 0 peers · 0 B/s")
        );
        assert_eq!(
            row(stats(NetStatus::Connected, 1, Some(3.2), 512.0)).as_deref(),
            Some("Client · 1 peer · 3 ms · 512 B/s")
        );
        assert_eq!(
            row(stats(NetStatus::Connected, 2, Some(140.0), 2_500_000.0)).as_deref(),
            Some("Client · 2 peers · 140 ms · 2.5 MB/s")
        );
        let by = |path, loss| NetStats {
            path: Some(path),
            loss,
            ..stats(NetStatus::Connected, 1, Some(3.2), 512.0)
        };
        for (stats, end) in [
            (by("tcp", None), " · TCP"),
            (by("udp", Some(2.4)), " · UDP · 2% lost"),
            (by("mixed", None), " · UDP and TCP"),
        ] {
            assert_eq!(
                row(stats),
                Some(format!("Client · 1 peer · 3 ms · 512 B/s{end}"))
            );
        }
        assert_eq!(
            row(stats(NetStatus::Joining, 0, None, 0.0)).as_deref(),
            Some("Joining")
        );
        assert_eq!(row(stats(NetStatus::Offline, 0, None, 0.0)), None);
        assert_eq!(row(NetStats::default()), None);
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
                velocity: None,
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
            velocity: None,
        };
        let moving = |velocity: ([f32; 3], [f32; 3])| SyncPose {
            velocity: Some(velocity),
            ..pose("ball", [0.0; 3], [0.0, 0.0, 0.0, 1.0])
        };
        check_sync(&mut [moving(([1.0, -2.0, 3.0], [0.0, 10_000.0, 0.0]))]).unwrap();
        for velocity in [
            ([f32::NAN, 0.0, 0.0], [0.0; 3]),
            ([0.0; 3], [0.0, f32::INFINITY, 0.0]),
            ([0.0, 0.0, -10_001.0], [0.0; 3]),
        ] {
            assert!(check_sync(&mut [moving(velocity)]).is_err(), "{velocity:?}");
        }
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
