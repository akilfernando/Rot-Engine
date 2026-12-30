//! A game's network driver: TCP through `std::net`, polled once per tick
//! and serviced while the game does not tick.
//!
//! The host is peer 1. It numbers each game that joins, tells everyone who
//! joined and left, and passes a client's message on to the others or to
//! the one peer it names. Each frame is a 4-byte big-endian length and a
//! JSON object of at most 64 KiB. Peers are untrusted: anything outside the
//! protocol or its limits drops that peer.
//!
//! The host also keeps the table of objects spawned with `host.net.spawn`:
//! it relays a client's spawn only when the ID carries that client's peer
//! number and the prefab is one the scene can spawn, sends the table to a
//! game that joins, and removes a leaving peer's objects.
//!
//! It knows who controls each object, so it relays a client's poses and
//! shared values only for objects that client controls. It keeps the
//! session's shared values and sends them to a game that joins after the
//! spawned objects.
//!
//! A host can announce itself on the local network and any game can search
//! for hosts; see `net_discovery.rs`.
//!
//! Joining looks the host up and connects on a thread of its own, so a slow
//! name lookup or an unanswered address never holds up a tick. Each attempt
//! belongs to the driver that started it: a later Join, Host or Leave, or
//! dropping the driver with its scene, abandons it, and whatever it finds
//! afterwards is closed unused.
use rot_behavior::net::{
    check_anim, check_name, check_net_value, check_object_id, check_payload, check_spawn,
    check_sync, check_value_key, parse_net_object_id, AnimPose, AnimValue, NetCommand, NetEvent,
    NetQuality, NetStatus, SyncPose, MAX_EVENTS_PER_TICK, MAX_PEERS, MAX_SENT_VALUES, MAX_SPAWNED,
    MAX_SPAWN_EVENTS_PER_TICK, MAX_SYNC_EVENTS_PER_TICK, MAX_TRACKED_SPAWNED,
};
use rot_scene::Transform;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// 2 added Net Sync's `Sync` and `Owner` frames; 3 added `Spawn` and
/// `Despawn`; 4 added `Value`; 5 added `Sync` velocities; 6 added `Ping`
/// and `Pong`; 7 added `ObjectMsg`, `Scene`, `Loaded`, `Ready` and `Anim`; 8
/// added `Show`, `Hide`, `Fast` and the datagrams of `net_fast.rs`.
/// A game refuses a host whose `Welcome`
/// names another protocol, and says which.
const PROTOCOL: u32 = 8;
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Bytes read from one connection in one poll.
const MAX_READ_PER_POLL: usize = 4 * (MAX_FRAME_BYTES + 4);
/// Bytes queued for a peer that is not reading; past this it is dropped.
const MAX_QUEUED_BYTES: usize = 1024 * 1024;
/// The longest one address of a join is tried.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// The longest a whole join takes, name lookup and every address included.
pub const JOIN_TIMEOUT: Duration = Duration::from_secs(5);
/// How often each side pings each of its connections.
const PING_INTERVAL: Duration = Duration::from_secs(1);
/// A connection that sends nothing for this long is closed as if its socket
/// had closed. Pings keep a quiet session above it.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often a game that is not ticking, because it is paused or loading,
/// still services its session; see [`NetDriver::service`].
pub const SERVICE_INTERVAL: Duration = Duration::from_millis(200);
/// The most a serviced game holds for its scripts before they next run:
/// the bytes of the frames behind the waiting events, and a little for
/// each event. One poll reads at most a few ticks' worth of the largest
/// frames, well below this. Past it the session closes.
const MAX_BACKLOG_BYTES: usize = 64 * 1024 * 1024;
/// Round-trip times kept per connection; their median is reported.
const PING_SAMPLES: usize = 8;
/// How often the driver reports round-trip times and data rates.
const QUALITY_INTERVAL: Duration = Duration::from_secs(1);
/// Joins of one game still looking up a name or connecting. A lookup cannot
/// be stopped, so an abandoned one finishes on its own; past this many, a
/// further join fails at once rather than start another thread.
const MAX_JOINS_IN_FLIGHT: usize = 4;
const HOST_ID: u32 = 1;
/// How long a game may take to load a scene the host chose. The host waits
/// this long for every game before it reports the load finished, drops a
/// game that joined during the load and has not loaded it by then, and
/// neither side drops a quiet connection for this long once a load starts:
/// a game that loads on its main thread cannot answer pings meanwhile.
pub const SCENE_LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest reason a game gives the host for a failed load.
const MAX_LOAD_ERROR_BYTES: usize = 256;
/// Why a serviced game's session closed when its backlog overflowed.
const PAUSED_OVERFLOW: &str = "more arrived than this game can hold while it is paused";

#[path = "net_discovery.rs"]
mod discovery;
pub use discovery::{game_key, Discovery, DISCOVERY_PORT};
#[path = "net_conditions.rs"]
mod conditions;
pub use conditions::{
    NetConditions, MAX_DELAY_MS, MAX_JITTER_MS, MAX_LOSS_PERCENT, MAX_STALL_PERCENT, STALL_TIME,
};

#[path = "net_fast.rs"]
mod fast;
#[path = "net_relevance.rs"]
mod relevance;
use fast::{Key, Link, Settling, Update};
use relevance::{Hidden, WireShown};
use rot_behavior::net_predict::{InputRuns, PredictState};
#[path = "net_predict.rs"]
mod predict;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Wire {
    Welcome {
        v: u32,
        id: u32,
    },
    Joined {
        peer: u32,
    },
    Left {
        peer: u32,
    },
    Msg {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<u32>,
        name: String,
        #[serde(default)]
        data: Json,
        /// It may be lost: it goes by the fast path where that is open.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        u: bool,
    },
    /// The key to the fast path, from the host; see `net_fast.rs`.
    Fast {
        key: Key,
    },
    /// Net Sync poses: object ID, translation, quaternion x y z w; then
    /// for Dynamic bodies only, object ID, linear and angular velocity. A
    /// client leaves `from` out; the host fills it in when it relays.
    Sync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        tick: u64,
        objects: SyncObjects,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        velocities: SyncVelocities,
    },
    /// Sync Animator updates: per object its ID `o`, state `s`, clocks `t`
    /// and `l`, speed `v`, any transition `b`, changed parameters `p`,
    /// triggers `g`, and `f` when every parameter is there. A client leaves
    /// `from` out; the host fills it in when it relays.
    Anim {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        tick: u64,
        objects: Vec<WireAnim>,
    },
    /// The input a client gave object `o`, which it plays and the host
    /// decides about, in its ticks up to number `k`: runs of equal ticks, as
    /// [`InputRuns`] writes them. Its form is checked apart from the frame's,
    /// so that a bad one is dropped alone.
    Input {
        o: String,
        k: u64,
        i: Json,
    },
    /// The host's answer to that client: the state of `o` in the host's tick
    /// `k`, after its input number `u`. Only the host sends it.
    Answer {
        o: String,
        k: u64,
        u: u64,
        s: PredictState,
    },
    /// The host hands a Net Sync object to a peer. Only the host sends it.
    Owner {
        object: String,
        peer: u32,
    },
    /// A prefab spawned as `object`, whose ID names the spawner: position,
    /// rotation (radians) and scale. A client leaves `from` out.
    Spawn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        object: String,
        asset: String,
        pose: [[f32; 3]; 3],
    },
    /// A spawned object removed by its controller or the host.
    Despawn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        object: String,
    },
    /// The host sends this game these objects again, as they are now; the
    /// shared values that changed meanwhile follow. Only the host sends it.
    Show {
        objects: Vec<WireShown>,
    },
    /// The host sends this game nothing more about these objects until a
    /// `Show`. Only the host sends it.
    Hide {
        objects: Vec<String>,
    },
    /// A shared value on object `id`, set by its controller or the host;
    /// `null` data removes it. A client leaves `from` out.
    Value {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        id: String,
        key: String,
        #[serde(default)]
        data: Json,
    },
    /// A message for the scripts on object `id`, an object with the same
    /// ID in every game. Relayed like `Msg`; a client leaves `from` out.
    ObjectMsg {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<u32>,
        id: String,
        name: String,
        #[serde(default)]
        data: Json,
    },
    /// The host takes the session to the scene with this ID in Scenes in
    /// Build, as its load number `g` (from 1, rising). Frames the host sends
    /// after this one belong to that scene. Only the host sends it.
    Scene {
        g: u32,
        scene: String,
    },
    /// A client loaded the host's load `g`, or failed to with `error`. Its
    /// frames after this one belong to that scene; until then the host
    /// ignores its frames about objects, values and messages.
    Loaded {
        g: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Every game loaded load `g`, or the wait timed out with the peers in
    /// `waiting` still loading. Only the host sends it.
    Ready {
        g: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        waiting: Vec<u32>,
    },
    /// Asks the other side to echo `nonce` at once, to time the round trip.
    Ping {
        nonce: u32,
    },
    Pong {
        nonce: u32,
    },
}

fn spawn_wire(from: Option<u32>, object: String, asset: String, pose: &Transform) -> Wire {
    Wire::Spawn {
        from,
        object,
        asset,
        pose: [pose.translation, pose.rotation, pose.scale],
    }
}

fn pose([translation, rotation, scale]: [[f32; 3]; 3]) -> Transform {
    Transform {
        translation,
        rotation,
        scale,
    }
}

/// An object in the host's spawn table.
struct Spawned {
    asset: String,
    pose: Transform,
    /// The peer in the object's ID.
    spawner: u32,
    controller: u32,
}

/// Refused values the host remembers for one player.
const MAX_REFUSED: usize = 256;
/// Who added a value that is a player's, but in no player's own count.
const SOME_PLAYER: u32 = 0;

/// A shared value in the host's table.
#[derive(Debug)]
struct Shared {
    data: Json,
    /// The peer that set it last.
    from: u32,
    /// The one whose part of the table it is in.
    added: u32,
}

/// One Animator in an `Anim` frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct WireAnim {
    o: String,
    s: u16,
    t: f64,
    l: f64,
    v: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    b: Option<(u16, f64, f64, f64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    p: Vec<(u16, AnimValue)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    g: Vec<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    f: bool,
}

impl WireAnim {
    fn of(pose: &AnimPose) -> Self {
        Self {
            o: pose.object.clone(),
            s: pose.state,
            t: pose.time,
            l: pose.layer_time,
            v: pose.speed,
            b: pose.blend,
            p: pose.params.clone(),
            g: pose.triggers.clone(),
            f: pose.full,
        }
    }
}

fn anim_wire(from: Option<u32>, tick: u64, objects: &[AnimPose]) -> Wire {
    Wire::Anim {
        from,
        tick,
        objects: objects.iter().map(WireAnim::of).collect(),
    }
}

/// A peer's Animators, checked, or the peer is dropped.
fn anim_poses(objects: Vec<WireAnim>) -> Result<Vec<AnimPose>, Closed> {
    let poses: Vec<AnimPose> = objects
        .into_iter()
        .map(|anim| AnimPose {
            object: anim.o,
            state: anim.s,
            time: anim.t,
            layer_time: anim.l,
            speed: anim.v,
            blend: anim.b,
            params: anim.p,
            triggers: anim.g,
            full: anim.f,
        })
        .collect();
    check_anim(&poses).map_err(|_| Closed::Bad)?;
    Ok(poses)
}

fn sync_wire(from: Option<u32>, tick: u64, objects: &[SyncPose]) -> Wire {
    Wire::Sync {
        from,
        tick,
        objects: objects
            .iter()
            .map(|pose| (pose.object.clone(), pose.translation, pose.rotation))
            .collect(),
        velocities: objects
            .iter()
            .filter_map(|pose| {
                let (linear, angular) = pose.velocity?;
                Some((pose.object.clone(), linear, angular))
            })
            .collect(),
    }
}

/// The velocities a `Sync` carries: object ID, linear, angular.
type SyncVelocities = Vec<(String, [f32; 3], [f32; 3])>;

/// Net Sync poses as `Wire::Sync` carries them.
type SyncObjects = Vec<(String, [f32; 3], [f32; 4])>;

/// A peer's poses, checked and normalised, or the peer is dropped. A
/// velocity joins its object's pose; one for an object without a pose is
/// ignored, and of two for one object the later counts.
fn sync_poses(objects: SyncObjects, velocities: SyncVelocities) -> Result<Vec<SyncPose>, Closed> {
    if velocities.len() > objects.len() {
        return Err(Closed::Bad);
    }
    let mut poses: Vec<SyncPose> = objects
        .into_iter()
        .map(|(object, translation, rotation)| SyncPose {
            object,
            translation,
            rotation,
            velocity: None,
        })
        .collect();
    for (object, linear, angular) in velocities {
        for pose in poses.iter_mut().filter(|pose| pose.object == object) {
            pose.velocity = Some((linear, angular));
        }
    }
    check_sync(&mut poses).map_err(|_| Closed::Bad)?;
    Ok(poses)
}

fn frame(wire: &Wire) -> Option<Vec<u8>> {
    let body = serde_json::to_vec(wire).ok()?;
    if body.len() > MAX_FRAME_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(4 + body.len());
    bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&body);
    Some(bytes)
}

/// Where the driver reads the time for pings, timeouts and data rates: the
/// system clock, or in this crate's tests a clock that stands still until a
/// test moves it.
#[derive(Clone)]
struct Clock(Arc<dyn Fn() -> Instant + Send + Sync>);

impl Default for Clock {
    #[cfg(not(test))]
    fn default() -> Self {
        Self(Arc::new(Instant::now))
    }

    /// No test sees a ping, a timeout or a rate it did not ask for.
    #[cfg(test)]
    fn default() -> Self {
        let start = Instant::now();
        Self(Arc::new(move || start))
    }
}

impl Clock {
    fn now(&self) -> Instant {
        (self.0)()
    }
}

/// One TCP connection with its partial reads and unsent bytes, and what
/// its pings and traffic show.
struct Conn {
    stream: TcpStream,
    read: Vec<u8>,
    write: VecDeque<u8>,
    /// When anything last arrived.
    heard: Instant,
    /// While a scene load is under way, silence is not closed until this.
    patience: Option<Instant>,
    next_ping: Instant,
    nonce: u32,
    /// Pings sent and not yet answered, oldest first.
    unanswered: VecDeque<(u32, Instant)>,
    /// Values of this player that were refused, by object and key, each with
    /// the last ping before the last word about it. Until a later ping is
    /// answered the player may not have read that.
    refused: BTreeMap<(String, String), u32>,
    /// The latest round-trip times, oldest first.
    round_trips: VecDeque<Duration>,
    /// Bytes sent and received since the driver last took them.
    sent: u64,
    received: u64,
    /// With test conditions on, what is sent waits here until it is due.
    hold: Option<conditions::Hold>,
}

/// Why a connection ended.
enum Closed {
    Gone,
    Bad,
    /// Nothing arrived for [`IDLE_TIMEOUT`].
    Silent,
    /// The host's `Welcome` named this other protocol.
    Protocol(u32),
}

impl Conn {
    fn new(stream: TcpStream, now: Instant) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream,
            read: Vec::new(),
            write: VecDeque::new(),
            heard: now,
            patience: None,
            next_ping: now,
            nonce: 0,
            unanswered: VecDeque::new(),
            refused: BTreeMap::new(),
            round_trips: VecDeque::new(),
            sent: 0,
            received: 0,
            hold: None,
        })
    }

    /// Closes a connection silent for [`IDLE_TIMEOUT`], and pings when one
    /// is due if `pinging`. Frames waiting to be read are not silence: a
    /// busy game reads them on a later tick.
    fn tend(&mut self, now: Instant, pinging: bool) -> Result<(), Closed> {
        if self.read.is_empty()
            && now.saturating_duration_since(self.heard) >= IDLE_TIMEOUT
            && self.patience.is_none_or(|until| now >= until)
        {
            return Err(Closed::Silent);
        }
        if !pinging || now < self.next_ping {
            return Ok(());
        }
        self.nonce = self.nonce.wrapping_add(1);
        self.next_ping = now + PING_INTERVAL;
        if self.unanswered.len() == PING_SAMPLES {
            self.unanswered.pop_front();
        }
        self.unanswered.push_back((self.nonce, now));
        self.queue(&frame(&Wire::Ping { nonce: self.nonce }).expect("small frame"))
    }

    /// Times the answered ping; an unknown nonce is a ping long given up.
    fn pong(&mut self, nonce: u32, now: Instant) {
        let Some(index) = self.unanswered.iter().position(|(sent, _)| *sent == nonce) else {
            return;
        };
        self.refused.retain(|_, last| *last >= nonce);
        let (_, sent) = self.unanswered[index];
        self.unanswered.drain(..=index);
        if self.round_trips.len() == PING_SAMPLES {
            self.round_trips.pop_front();
        }
        self.round_trips
            .push_back(now.saturating_duration_since(sent));
    }

    /// Tells the player what became of its value: `data` is what the
    /// others have.
    fn correct(&mut self, object: String, key: String, data: Json) -> Result<(), Closed> {
        let wire = Wire::Value {
            from: Some(HOST_ID),
            id: object.clone(),
            key: key.clone(),
            data,
        };
        let value = (object, key);
        if self.refused.len() < MAX_REFUSED || self.refused.contains_key(&value) {
            self.refused.insert(value, self.nonce);
        }
        self.queue(&frame(&wire).expect("small frame"))
    }

    /// The median of the latest round-trip times, in milliseconds.
    fn ping_ms(&self) -> Option<f64> {
        let mut times: Vec<Duration> = self.round_trips.iter().copied().collect();
        times.sort_unstable();
        let middle = times.len() / 2;
        let median = match times.len() {
            0 => return None,
            count if count % 2 == 1 => times[middle],
            _ => (times[middle - 1] + times[middle]) / 2,
        };
        Some(median.as_secs_f64() * 1000.0)
    }

    fn queue(&mut self, bytes: &[u8]) -> Result<(), Closed> {
        if let Some(hold) = &mut self.hold {
            return if hold.push(bytes) {
                Ok(())
            } else {
                Err(Closed::Bad)
            };
        }
        if self.write.len() + bytes.len() > MAX_QUEUED_BYTES {
            return Err(Closed::Bad);
        }
        self.write.extend(bytes);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Closed> {
        if let Some(hold) = &mut self.hold {
            hold.release(&mut self.write);
        }
        while !self.write.is_empty() {
            let (front, _) = self.write.as_slices();
            match self.stream.write(front) {
                Ok(0) => return Err(Closed::Gone),
                Ok(sent) => {
                    self.write.drain(..sent);
                    self.sent += sent as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Closed::Gone),
            }
        }
        Ok(())
    }

    /// Reads what has arrived, bounded per poll and by the buffer.
    fn fill(&mut self, now: Instant) -> Result<(), Closed> {
        let mut chunk = [0; 16 * 1024];
        let mut taken = 0;
        while taken < MAX_READ_PER_POLL && self.read.len() < MAX_READ_PER_POLL {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Closed::Gone),
                Ok(count) => {
                    self.read.extend_from_slice(&chunk[..count]);
                    taken += count;
                    self.received += count as u64;
                    self.heard = now;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Closed::Gone),
            }
        }
        Ok(())
    }

    /// The next whole frame, if one has arrived, and its size on the wire.
    fn next(&mut self) -> Result<Option<(Wire, usize)>, Closed> {
        let Some(header) = self.read.first_chunk::<4>() else {
            return Ok(None);
        };
        let length = u32::from_be_bytes(*header) as usize;
        if length == 0 || length > MAX_FRAME_BYTES {
            return Err(Closed::Bad);
        }
        if self.read.len() < 4 + length {
            return Ok(None);
        }
        let wire = serde_json::from_slice(&self.read[4..4 + length]).map_err(|_| Closed::Bad)?;
        self.read.drain(..4 + length);
        Ok(Some((wire, 4 + length)))
    }
}

/// A message's name and payload, checked as a script's would be.
fn checked(name: &str, data: &Json) -> Result<(), Closed> {
    check_name(name).map_err(|_| Closed::Bad)?;
    check_payload(data).map_err(|_| Closed::Bad)
}

struct Peer {
    id: u32,
    conn: Conn,
    /// The host's load this peer last reported loaded: its frames belong to
    /// that scene.
    generation: u32,
    /// Objects it is not sent.
    hidden: Hidden,
    /// Its fast path, once it was given a key.
    fast: Option<Link>,
    /// `Input` frames taken from it since the last poll.
    inputs: usize,
    /// How many it may send in this poll, once it has sent many.
    input_room: usize,
}

struct Hosting {
    listener: TcpListener,
    peers: Vec<Peer>,
    next_id: u32,
    /// Live spawned objects by ID, at most [`MAX_TRACKED_SPAWNED`].
    spawned: BTreeMap<String, Spawned>,
    /// Scene objects the host handed to another peer; the host controls
    /// every other object that is not spawned.
    owners: BTreeMap<String, u32>,
    /// The controller before an object's last handoff. Its frames already
    /// on the wire are ignored rather than taken as forged.
    handed_from: BTreeMap<String, u32>,
    /// Shared values by object and key.
    values: BTreeMap<String, BTreeMap<String, Shared>>,
    /// Objects not sent to everyone, which a game that joins starts without.
    limited: BTreeSet<String>,
    /// Objects the host decides about, whose controllers' poses are ignored.
    decides: BTreeSet<String>,
    /// Where datagrams arrive, on the listener's port, if it could be had.
    socket: Option<Arc<UdpSocket>>,
    /// Updates sent by the fast path that TCP has yet to repeat.
    settling: Settling,
    /// Answers searches while the session's script announces it.
    announcer: Option<discovery::Announcer>,
    /// Peers that have not yet loaded the current scene load.
    waiting: BTreeSet<u32>,
    /// When the wait for the current load ends, while it lasts.
    deadline: Option<Instant>,
    /// Games that joined after a load and are loading its scene. The
    /// others hear of one only once it has loaded.
    admitting: BTreeSet<u32>,
}

/// What a peer's frame about an object amounts to.
#[derive(PartialEq)]
enum Claim {
    /// The peer controls the object.
    Controls,
    /// Sent before control moved on or the object went: ignored.
    Stale,
    /// The peer never controlled it: dropped.
    Forged,
}

impl Hosting {
    fn new(listener: TcpListener) -> Self {
        Self {
            socket: fast::listen(&listener),
            settling: Settling::default(),
            listener,
            peers: Vec::new(),
            next_id: HOST_ID + 1,
            spawned: BTreeMap::new(),
            owners: BTreeMap::new(),
            handed_from: BTreeMap::new(),
            values: BTreeMap::new(),
            limited: BTreeSet::new(),
            decides: BTreeSet::new(),
            announcer: None,
            waiting: BTreeSet::new(),
            deadline: None,
            admitting: BTreeSet::new(),
        }
    }

    fn conn(&mut self, id: u32) -> Option<&mut Conn> {
        self.peers
            .iter_mut()
            .find(|peer| peer.id == id)
            .map(|peer| &mut peer.conn)
    }

    /// The peer that moves `object` and may set its values.
    fn controller(&self, object: &str) -> u32 {
        match self.spawned.get(object) {
            Some(spawned) => spawned.controller,
            None => self.owners.get(object).copied().unwrap_or(HOST_ID),
        }
    }

    fn claim(&self, from: u32, object: &str) -> Claim {
        if self.controller(object) == from {
            Claim::Controls
        } else if self.handed_from.get(object) == Some(&from)
            || (parse_net_object_id(object).is_some() && !self.spawned.contains_key(object))
        {
            Claim::Stale
        } else {
            Claim::Forged
        }
    }

    /// Hands `object` to `peer`, remembering who had it.
    fn hand(&mut self, object: &str, peer: u32) {
        let before = match self.spawned.get_mut(object) {
            Some(spawned) => std::mem::replace(&mut spawned.controller, peer),
            None if peer == HOST_ID => self.owners.remove(object).unwrap_or(HOST_ID),
            None => self
                .owners
                .insert(object.to_owned(), peer)
                .unwrap_or(HOST_ID),
        };
        // What the last controller sent counts no more.
        self.settling.forget(object);
        if before != peer {
            self.handed_from.insert(object.to_owned(), before);
        }
    }

    /// Sets or removes a value, and tells whether there was room for it. It
    /// is an error for a player to add more keys than its scripts can.
    fn store_value(
        &mut self,
        object: &str,
        key: &str,
        data: &Json,
        from: u32,
    ) -> Result<bool, Closed> {
        if data.is_null() {
            if let Some(keys) = self.values.get_mut(object) {
                keys.remove(key);
                if keys.is_empty() {
                    self.values.remove(object);
                }
            }
            return Ok(true);
        }
        let keys = self.values.entry(object.to_owned()).or_default();
        if let Some(value) = keys.get_mut(key) {
            (value.data, value.from) = (data.clone(), from);
            return Ok(true);
        }
        let added = |part: &dyn Fn(u32) -> bool| {
            let mut full = keys.values().filter(|value| part(value.added));
            full.nth(MAX_SENT_VALUES - 1).is_some()
        };
        if added(&|by| by == from) {
            return Err(Closed::Bad);
        }
        // The players, also those who have left, share their part.
        if from != HOST_ID && added(&|by| by != HOST_ID) {
            return Ok(false);
        }
        let value = Shared {
            data: data.clone(),
            from,
            added: from,
        };
        keys.insert(key.to_owned(), value);
        Ok(true)
    }

    /// The player that added this value does not know that it did: its own
    /// count of what it added is without it.
    fn disown_value(&mut self, object: &str, key: &str) {
        let value = self
            .values
            .get_mut(object)
            .and_then(|keys| keys.get_mut(key));
        if let Some(value) = value.filter(|value| value.added == value.from) {
            value.added = SOME_PLAYER;
        }
    }

    /// A removed spawned object takes its values and who sees it with it.
    fn forget(&mut self, object: &str) {
        self.values.remove(object);
        self.handed_from.remove(object);
        self.limited.remove(object);
        self.decides.remove(object);
        self.settling.forget(object);
        for peer in &mut self.peers {
            peer.hidden.remove(object);
        }
    }
}

/// A shared value from a peer, checked as a script's would be.
fn checked_value(id: &str, key: &str, data: &Json) -> Result<(), Closed> {
    check_object_id(id).map_err(|_| Closed::Bad)?;
    check_value_key(key).map_err(|_| Closed::Bad)?;
    check_net_value(data).map_err(|_| Closed::Bad)
}

struct Joined {
    conn: Conn,
    id: Option<u32>,
    /// The fast path to the host, once the host gave a key.
    fast: Option<(Arc<UdpSocket>, Link)>,
    settling: Settling,
}

#[derive(Default)]
enum Role {
    #[default]
    Offline,
    Host(Box<Hosting>),
    /// Looking the host up and connecting, off the tick.
    Joining(Pending),
    Client(Box<Joined>),
}

/// How a game reaches the host it joins: the name lookup and one
/// connection attempt. The driver uses the system's resolver and TCP; a
/// test supplies its own so that it needs no lookup and no outside
/// connection.
pub trait Dialer: Send + Sync {
    /// The addresses `address` names, in the order to try them.
    fn resolve(&self, address: &str, port: u16) -> io::Result<Vec<SocketAddr>>;
    /// One attempt at `addr`, given up after `timeout`.
    fn connect(&self, addr: SocketAddr, timeout: Duration) -> io::Result<TcpStream>;
    /// The longest a whole join may take.
    fn budget(&self) -> Duration {
        JOIN_TIMEOUT
    }
}

struct SystemDialer;

impl Dialer for SystemDialer {
    fn resolve(&self, address: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        resolve(address, port)
    }

    fn connect(&self, addr: SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
        TcpStream::connect_timeout(&addr, timeout)
    }
}

/// The dialer and the count of this game's joins still in flight, kept
/// across scene restarts.
#[derive(Clone)]
struct Dialing {
    dialer: Arc<dyn Dialer>,
    in_flight: Arc<AtomicUsize>,
}

impl Default for Dialing {
    fn default() -> Self {
        Self {
            dialer: Arc::new(SystemDialer),
            in_flight: Arc::default(),
        }
    }
}

/// One join attempt in flight. Dropping it abandons the attempt: the
/// thread tries no further address, and a connection it already made is
/// closed when its send finds nobody receiving.
struct Pending {
    result: mpsc::Receiver<io::Result<TcpStream>>,
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    address: String,
    port: u16,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Counts a join thread while it lives.
struct InFlight(Arc<AtomicUsize>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Looks `address` up and tries each address in turn until one answers,
/// the attempt is abandoned, or `deadline` passes.
fn dial(
    dialer: &dyn Dialer,
    address: &str,
    port: u16,
    deadline: Instant,
    cancelled: &AtomicBool,
) -> io::Result<TcpStream> {
    let addrs = dialer.resolve(address, port)?;
    let mut last = io::Error::from(io::ErrorKind::AddrNotAvailable);
    for addr in addrs {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        match dialer.connect(addr, left.min(CONNECT_TIMEOUT)) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Events waiting for a poll, each with what it costs to hold, and a count
/// of each kind that has its own per-tick limit.
struct Events {
    queue: VecDeque<(NetEvent, usize)>,
    /// `Sync` and `Owner` events.
    replication: usize,
    /// `Spawn` and `Despawn` events.
    spawning: usize,
    /// What the queued events cost together.
    bytes: usize,
    /// Set while [`NetDriver::service`] reads: it reads everything that has
    /// arrived, up to `limit`, rather than a tick's worth.
    servicing: bool,
    /// Set while datagrams are read: what does not fit a tick, or arrives
    /// while servicing, is lost.
    lossy: bool,
    limit: usize,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            replication: 0,
            spawning: 0,
            bytes: 0,
            servicing: false,
            lossy: false,
            limit: MAX_BACKLOG_BYTES,
        }
    }
}

impl Events {
    fn push(&mut self, event: NetEvent) {
        self.push_frame(event, 0);
    }

    /// An event that a frame of `size` bytes brought.
    fn push_frame(&mut self, event: NetEvent, size: usize) {
        if self.lossy && (self.servicing || self.full()) {
            return;
        }
        if event.is_replication() {
            self.replication += 1;
        } else if event.is_spawning() {
            self.spawning += 1;
        }
        let cost = size_of::<NetEvent>() + size;
        self.bytes += cost;
        self.queue.push_back((event, cost));
    }

    /// Whether to stop reading: a tick's worth of any kind waits, or while
    /// servicing, the limit is reached. Further frames wait in the socket.
    fn full(&self) -> bool {
        if self.servicing {
            return self.overflowing();
        }
        self.queue.len() - self.replication - self.spawning >= MAX_EVENTS_PER_TICK
            || self.replication >= MAX_SYNC_EVENTS_PER_TICK
            || self.spawning >= MAX_SPAWN_EVENTS_PER_TICK
    }

    fn overflowing(&self) -> bool {
        self.bytes >= self.limit
    }

    /// Drops every waiting event.
    fn clear(&mut self) {
        self.queue.clear();
        (self.replication, self.spawning, self.bytes) = (0, 0, 0);
    }

    /// At most a tick's worth of each kind, oldest first.
    fn take_tick(&mut self) -> Vec<NetEvent> {
        let (mut scripts, mut replication, mut spawning) = (0, 0, 0);
        // A scene load ends the tick's events: the rest are for the next
        // scene, and wait here while the game loads it.
        let mut loading = false;
        let count = self
            .queue
            .iter()
            .position(|(event, _)| {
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
            .unwrap_or(self.queue.len());
        let mut drained = Vec::with_capacity(count);
        for (event, cost) in self.queue.drain(..count) {
            if event.is_replication() {
                self.replication -= 1;
            } else if event.is_spawning() {
                self.spawning -= 1;
            }
            self.bytes -= cost;
            drained.push(event);
        }
        drained
    }
}

/// Owned by a game host (the player or editor Play). Dropping it closes
/// every connection.
#[derive(Default)]
pub struct NetDriver {
    role: Role,
    events: Events,
    /// The prefab assets the scene can spawn, from the last `Prefabs`.
    prefabs: Arc<BTreeSet<String>>,
    discovery: Discovery,
    search: Option<discovery::Search>,
    dialing: Dialing,
    clock: Clock,
    /// When the current measure of round trips and traffic began.
    measuring: Option<Instant>,
    /// The session's scene loads as this game sees them.
    load: SceneLoad,
    /// Gameplay messages dropped as sent for another scene, not yet reported.
    dropped: u32,
    /// Test conditions on every connection this driver makes, if any.
    conditions: Option<NetConditions>,
}

/// Scene loads the session's host chose (`host.net.load_scene`).
#[derive(Default)]
struct SceneLoad {
    /// The latest load: on a host the one it started, on a client the one
    /// it was told of. 0 before any.
    generation: u32,
    /// That load's scene ID.
    scene: String,
    /// The load whose `LoadScene` event a poll last handed to the game.
    handed: u32,
    /// The load the game last reported loaded.
    loaded: u32,
}

impl SceneLoad {
    /// Between being told of a load and reporting it loaded: frames the
    /// game sends then come from the scene it is leaving.
    fn loading(&self) -> bool {
        self.loaded != self.generation
    }
}

impl Wire {
    /// A frame about the scene's objects, values or messages, which belongs
    /// to the scene loaded when it was sent.
    fn of_scene(&self) -> bool {
        matches!(
            self,
            Self::Msg { .. }
                | Self::ObjectMsg { .. }
                | Self::Sync { .. }
                | Self::Anim { .. }
                | Self::Input { .. }
                | Self::Answer { .. }
                | Self::Owner { .. }
                | Self::Spawn { .. }
                | Self::Despawn { .. }
                | Self::Value { .. }
                | Self::Show { .. }
                | Self::Hide { .. }
        )
    }

    /// A gameplay message, which is counted when it is dropped.
    fn is_message(&self) -> bool {
        matches!(self, Self::Msg { .. } | Self::ObjectMsg { .. })
    }
}

impl NetDriver {
    /// A driver that announces and searches as `discovery` says. The
    /// default driver skips discovery and allows direct connections.
    pub fn new(discovery: Discovery) -> Self {
        Self {
            discovery,
            ..Self::default()
        }
    }

    /// Joins through `dialer` instead of the system's resolver and TCP.
    pub fn with_dialer(mut self, dialer: Arc<dyn Dialer>) -> Self {
        self.dialing.dialer = dialer;
        self
    }

    /// Reads the time for pings, timeouts and rates from `now`, so that a
    /// test of a game can move time on rather than wait.
    #[doc(hidden)]
    pub fn with_clock(mut self, now: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        self.clock = Clock(Arc::new(now));
        self
    }

    /// Makes every connection this driver opens from now on slow and
    /// uneven, for testing; conditions that are all zero change nothing.
    pub fn with_conditions(mut self, conditions: NetConditions) -> Self {
        self.conditions = (!conditions.is_off()).then_some(conditions);
        self
    }

    /// The test conditions on this driver's connections, if any.
    pub fn conditions(&self) -> Option<NetConditions> {
        self.conditions
    }

    /// A fresh driver for the same game, as a new scene or run gets. A join
    /// still in flight is abandoned with the old driver.
    pub fn restarted(&self) -> Self {
        Self {
            dialing: self.dialing.clone(),
            clock: self.clock.clone(),
            conditions: self.conditions,
            ..Self::new(self.discovery.clone())
        }
    }

    /// The hold for a new connection numbered `stream`, with conditions on.
    fn hold(&self, stream: u32) -> Option<conditions::Hold> {
        self.conditions
            .map(|conditions| conditions::Hold::new(conditions, self.clock.clone(), stream.into()))
    }

    /// The port a hosting driver listens on, useful after hosting on port 0.
    pub fn local_port(&self) -> Option<u16> {
        match &self.role {
            Role::Host(host) => host.listener.local_addr().ok().map(|addr| addr.port()),
            _ => None,
        }
    }

    /// Carries out a committed step's commands in order.
    pub fn apply(&mut self, commands: Vec<NetCommand>) {
        for command in commands {
            match command {
                NetCommand::Host { address, port } => self.host(&address, port),
                NetCommand::Join { address, port } => self.join(&address, port),
                NetCommand::Leave => {
                    if !matches!(self.role, Role::Offline) {
                        self.close(None);
                    }
                }
                NetCommand::Send { to, name, payload } => self.send(to, name, payload),
                NetCommand::SendUnreliable { to, name, payload } => {
                    self.send_unreliable(to, name, payload);
                }
                NetCommand::SendTo {
                    object,
                    to,
                    name,
                    payload,
                } => self.send_to(object, to, name, payload),
                NetCommand::Sync { tick, objects } => self.sync(tick, &objects),
                NetCommand::Anim { tick, objects } => self.anim(tick, &objects),
                NetCommand::Owner { object, peer } => self.owner(object, peer),
                NetCommand::Spawn {
                    object,
                    asset,
                    pose,
                } => self.spawn(object, asset, pose),
                NetCommand::Despawn { object } => self.despawn(object),
                NetCommand::Value { object, key, value } => self.value(object, key, value),
                NetCommand::Limit { objects } => self.limit(objects),
                NetCommand::Decides { objects } => self.decides(objects),
                NetCommand::Input {
                    object,
                    number,
                    inputs,
                } => self.input(object, number, inputs),
                NetCommand::Answer {
                    peer,
                    object,
                    tick,
                    used,
                    state,
                } => self.answer(peer, object, (tick, used), &state),
                NetCommand::Show { peer, shown } => self.show(peer, &shown),
                NetCommand::Hide { peer, objects } => self.hide(peer, &objects),
                // The engine keeps this one.
                NetCommand::SetVisible { .. } => {}
                NetCommand::Prefabs(assets) => self.prefabs = assets,
                NetCommand::LoadScene { scene } => self.load_scene(scene),
                NetCommand::Announce(name) => self.announce(name),
                NetCommand::Search { duration } => self.search(duration),
            }
        }
        self.report_dropped();
        self.flush();
    }

    /// What happened since the last poll, at most a tick's worth; the rest
    /// waits for the next poll.
    pub fn poll(&mut self) -> Vec<NetEvent> {
        self.tend();
        let events = self.events.take_tick();
        if let Some(NetEvent::LoadScene { generation, .. }) = events.last() {
            self.load.handed = *generation;
        }
        events
    }

    /// The game installed the scene of the last `LoadScene` a poll handed
    /// it, keeping this driver: a client tells the host, and frames it
    /// sends from now on belong to the new scene.
    pub fn scene_ready(&mut self) {
        let generation = self.load.handed;
        if generation == 0 || self.load.loaded == generation {
            return;
        }
        self.load.loaded = generation;
        match &mut self.role {
            Role::Client(_) => self.send_to_host(&Wire::Loaded {
                g: generation,
                error: None,
            }),
            Role::Host(_) => {
                let now = self.clock.now();
                self.with_host(|driver, host| driver.finish_load(host, now));
            }
            Role::Offline | Role::Joining(_) => {}
        }
        self.flush();
    }

    /// The game could not load the scene of the last `LoadScene` a poll
    /// handed it: a client tells the host why and leaves the session; a host
    /// closes it.
    pub fn scene_failed(&mut self, error: &str) {
        let scene = self.load.scene.clone();
        match &self.role {
            Role::Client(_) => {
                let mut error = error.to_owned();
                if error.len() > MAX_LOAD_ERROR_BYTES {
                    let mut end = MAX_LOAD_ERROR_BYTES;
                    while !error.is_char_boundary(end) {
                        end -= 1;
                    }
                    error.truncate(end);
                }
                let reason = format!("could not load the host's scene {scene}: {error}");
                self.send_to_host(&Wire::Loaded {
                    g: self.load.handed,
                    error: Some(error),
                });
                self.flush();
                self.close(Some(&reason));
            }
            Role::Host(_) => {
                self.close(Some(&format!("could not load the scene {scene}: {error}")));
            }
            Role::Offline | Role::Joining(_) => {}
        }
    }

    /// Runs `act` on the hosting role, taken out for the call.
    fn with_host(&mut self, act: impl FnOnce(&mut Self, &mut Hosting)) {
        if let Role::Host(mut host) = std::mem::take(&mut self.role) {
            act(self, &mut host);
            if matches!(self.role, Role::Offline) {
                self.role = Role::Host(host);
            }
        }
    }

    /// Starts a load of `scene` for the whole session.
    fn load_scene(&mut self, scene: String) {
        if !matches!(self.role, Role::Host(_)) {
            return;
        }
        if self.load.loading() {
            self.events.push(NetEvent::Warning(
                "Ignored host.net.load_scene: the session is still loading a scene".into(),
            ));
            return;
        }
        let Some(generation) = self.load.generation.checked_add(1) else {
            return;
        };
        let now = self.clock.now();
        self.load.generation = generation;
        self.load.scene = scene.clone();
        self.with_host(|driver, host| {
            // The old scene's objects, owners and values end with it.
            host.spawned.clear();
            host.owners.clear();
            host.handed_from.clear();
            host.values.clear();
            host.limited.clear();
            host.decides.clear();
            host.settling.clear();
            for peer in &mut host.peers {
                peer.hidden.clear();
            }
            host.waiting = host
                .peers
                .iter()
                .map(|peer| peer.id)
                .filter(|id| !host.admitting.contains(id))
                .collect();
            host.deadline = Some(now + SCENE_LOAD_TIMEOUT);
            for peer in &mut host.peers {
                peer.conn.patience = Some(now + SCENE_LOAD_TIMEOUT);
            }
            let wire = Wire::Scene {
                g: generation,
                scene: scene.clone(),
            };
            broadcast(host, &mut driver.events, &wire, None);
        });
        self.events.push(NetEvent::LoadScene { generation, scene });
    }

    /// Ends the wait for the current load once every game has loaded it,
    /// or at its deadline: every game hears which were still loading.
    fn finish_load(&mut self, host: &mut Hosting, now: Instant) {
        let Some(deadline) = host.deadline else {
            return;
        };
        let loaded = host.waiting.is_empty() && !self.load.loading();
        if !loaded && now < deadline {
            return;
        }
        host.deadline = None;
        let mut waiting: Vec<u32> = std::mem::take(&mut host.waiting).into_iter().collect();
        if self.load.loading() {
            waiting.insert(0, HOST_ID);
        }
        let wire = Wire::Ready {
            g: self.load.generation,
            waiting: waiting.clone(),
        };
        broadcast(host, &mut self.events, &wire, None);
        self.events.push(NetEvent::SceneLoaded {
            scene: self.load.scene.clone(),
            waiting,
        });
    }

    /// Whether this game drops a frame it is about to send, because it
    /// comes from the scene the game is leaving.
    fn stale_outgoing(&mut self, wire: &Wire) -> bool {
        if !(self.load.loading() && wire.of_scene()) {
            return false;
        }
        if wire.is_message() {
            self.dropped += 1;
        }
        true
    }

    /// Hands the count of dropped messages to the engine.
    fn report_dropped(&mut self) {
        if self.dropped > 0 {
            let count = std::mem::take(&mut self.dropped);
            self.events.push(NetEvent::Dropped(count));
        }
    }

    /// Whether the game is in a session or joining one, and so should be
    /// serviced while it does not tick.
    pub fn in_session(&self) -> bool {
        !matches!(self.role, Role::Offline)
    }

    /// Keeps the session alive without handing anything to scripts, for a
    /// game that is paused or loading: reads, answers and sends pings,
    /// relays, accepts and drops peers, and sends what is queued, as a poll
    /// does. What it receives waits, in order, for the next poll. Call it at
    /// least every [`SERVICE_INTERVAL`] while the game does not tick. If
    /// more arrives than a game can hold, the session closes with an error.
    pub fn service(&mut self) {
        self.events.servicing = true;
        self.tend();
        self.events.servicing = false;
        if self.events.overflowing() && self.in_session() {
            self.events.clear();
            self.close(Some(PAUSED_OVERFLOW));
        }
    }

    /// One pass over the session: reads, pings, timeouts, rates, searches
    /// and writes.
    fn tend(&mut self) {
        let now = self.clock.now();
        let role = match std::mem::take(&mut self.role) {
            Role::Joining(pending) => self.joined(pending, now),
            role => role,
        };
        match role {
            Role::Offline => {}
            Role::Joining(pending) => self.role = Role::Joining(pending),
            Role::Host(mut host) => {
                self.accept(&mut host, now);
                self.read_peers(&mut host, now);
                self.read_fast_peers(&mut host, now);
                self.tend_peers(&mut host, now);
                self.tend_fast_peers(&mut host, now);
                self.finish_load(&mut host, now);
                self.role = Role::Host(host);
            }
            Role::Client(mut client) => {
                let read = self.read_host(&mut client, now);
                match read.and_then(|()| client.conn.tend(now, client.id.is_some())) {
                    Ok(()) => {
                        self.tend_fast_host(&mut client, now);
                        self.role = Role::Client(client);
                    }
                    Err(closed) => {
                        let protocol;
                        self.close(Some(match closed {
                            Closed::Gone => "the host closed the session",
                            Closed::Bad => "the host sent data this game does not understand",
                            Closed::Silent => "the host stopped answering",
                            Closed::Protocol(version) => {
                                protocol = format!(
                                    "the host sent data this game does not understand: it uses network protocol {version} and this game {PROTOCOL}, so the two are different versions"
                                );
                                &protocol
                            }
                        }));
                    }
                }
            }
        }
        self.measure(now);
        self.poll_discovery();
        self.report_dropped();
        self.flush();
    }

    /// Drops each peer silent too long and pings the others when due.
    fn tend_peers(&mut self, host: &mut Hosting, now: Instant) {
        let dropped: Vec<u32> = host
            .peers
            .iter_mut()
            .filter_map(|peer| peer.conn.tend(now, true).is_err().then_some(peer.id))
            .collect();
        for id in dropped {
            drop_peer(host, &mut self.events, id);
        }
        // A game that joined during or after a load and has not loaded its
        // scene in time is turned away.
        let late: Vec<u32> = host
            .peers
            .iter()
            .filter(|peer| {
                host.admitting.contains(&peer.id)
                    && peer.conn.patience.is_some_and(|until| now >= until)
            })
            .map(|peer| peer.id)
            .collect();
        for id in late {
            self.events.push(NetEvent::SceneFailed {
                peer: id,
                scene: self.load.scene.clone(),
                error: "did not load the scene in time".into(),
            });
            drop_peer(host, &mut self.events, id);
        }
    }

    /// Once a [`QUALITY_INTERVAL`] in a session, reports each connection's
    /// round-trip time and the bytes a second sent and received since the
    /// last report.
    fn measure(&mut self, now: Instant) {
        let mut conns: Vec<(u32, &mut Conn, Option<&mut Link>)> = match &mut self.role {
            Role::Host(host) => host
                .peers
                .iter_mut()
                .map(|peer| (peer.id, &mut peer.conn, peer.fast.as_mut()))
                .collect(),
            Role::Client(client) if client.id.is_some() => {
                let link = client.fast.as_mut().map(|(_, link)| link);
                vec![(HOST_ID, &mut client.conn, link)]
            }
            _ => {
                self.measuring = None;
                return;
            }
        };
        let Some(start) = self.measuring else {
            self.measuring = Some(now);
            return;
        };
        let seconds = now.saturating_duration_since(start).as_secs_f64();
        if seconds < QUALITY_INTERVAL.as_secs_f64() {
            return;
        }
        let mut quality = NetQuality::default();
        let (mut sent, mut received) = (0, 0);
        let mut losses = Vec::new();
        for (id, conn, link) in &mut conns {
            sent += std::mem::take(&mut conn.sent);
            received += std::mem::take(&mut conn.received);
            if let Some(link) = link {
                sent += std::mem::take(&mut link.bytes_sent);
                received += std::mem::take(&mut link.bytes_received);
                let loss = link.loss();
                if link.is_open() {
                    quality.fast_peers += 1;
                    losses.extend(loss);
                }
            }
            if let Some(ping) = conn.ping_ms() {
                quality.pings.push((*id, ping));
            }
        }
        quality.loss =
            (!losses.is_empty()).then(|| losses.iter().sum::<f64>() / losses.len() as f64);
        quality.sent_per_second = sent as f64 / seconds;
        quality.received_per_second = received as f64 / seconds;
        self.measuring = Some(now);
        self.events.push(NetEvent::Quality(quality));
    }

    fn status(&mut self, status: NetStatus, id: Option<u32>, error: Option<&str>) {
        // Every status starts or ends a session, and with it the measure
        // and the session's scene loads.
        self.measuring = None;
        self.load = SceneLoad::default();
        self.events.push(NetEvent::Status {
            status,
            id,
            error: error.map(str::to_owned),
        });
    }

    fn close(&mut self, error: Option<&str>) {
        self.role = Role::Offline;
        self.status(NetStatus::Offline, None, error);
    }

    fn host(&mut self, address: &str, port: u16) {
        self.role = Role::Offline;
        let listener = resolve(address, port).and_then(|addrs| {
            let listener = TcpListener::bind(&addrs[..])?;
            listener.set_nonblocking(true)?;
            Ok(listener)
        });
        match listener {
            Ok(listener) => {
                self.role = Role::Host(Box::new(Hosting::new(listener)));
                self.status(NetStatus::Hosting, Some(HOST_ID), None);
            }
            Err(error) => {
                let error = format!("could not host on {address}:{port}: {error}");
                self.close(Some(&error));
            }
        }
    }

    /// Starts joining on a thread of its own; [`Self::poll`] picks up the
    /// connection or the reason there is none.
    fn join(&mut self, address: &str, port: u16) {
        // Abandons any earlier attempt before counting this one.
        self.role = Role::Offline;
        self.status(NetStatus::Joining, None, None);
        match self.dial(address, port) {
            Ok(pending) => self.role = Role::Joining(pending),
            Err(error) => self.join_failed(address, port, &error),
        }
    }

    fn dial(&self, address: &str, port: u16) -> io::Result<Pending> {
        let in_flight = &self.dialing.in_flight;
        if in_flight.fetch_add(1, Ordering::Relaxed) >= MAX_JOINS_IN_FLIGHT {
            in_flight.fetch_sub(1, Ordering::Relaxed);
            return Err(io::Error::other(
                "earlier joins are still looking for their host",
            ));
        }
        let counted = InFlight(in_flight.clone());
        let deadline = Instant::now() + self.dialing.dialer.budget();
        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, result) = mpsc::sync_channel(1);
        let dialer = self.dialing.dialer.clone();
        let (target, flag) = (address.to_owned(), cancelled.clone());
        // A failed spawn drops the closure, and `counted` with it.
        std::thread::Builder::new()
            .name("rot-net-join".into())
            .spawn(move || {
                let _counted = counted;
                let stream = dial(&*dialer, &target, port, deadline, &flag);
                // Nobody receives once the attempt is abandoned; the stream
                // then closes here.
                let _ = send.send(stream);
            })?;
        Ok(Pending {
            result,
            cancelled,
            deadline,
            address: address.to_owned(),
            port,
        })
    }

    /// What became of a join: a client, still joining, or offline with the
    /// reason reported.
    fn joined(&mut self, pending: Pending, now: Instant) -> Role {
        let error = match pending.result.try_recv() {
            Ok(Ok(stream)) => match Conn::new(stream, now) {
                Ok(mut conn) => {
                    conn.hold = self.hold(0);
                    return Role::Client(Box::new(Joined {
                        conn,
                        id: None,
                        fast: None,
                        settling: Settling::default(),
                    }));
                }
                Err(error) => error,
            },
            Ok(Err(error)) => error,
            Err(mpsc::TryRecvError::Empty) if Instant::now() < pending.deadline => {
                return Role::Joining(pending);
            }
            Err(mpsc::TryRecvError::Empty) => io::Error::from(io::ErrorKind::TimedOut),
            Err(mpsc::TryRecvError::Disconnected) => io::Error::other("the attempt stopped"),
        };
        self.join_failed(&pending.address, pending.port, &error);
        Role::Offline
    }

    fn join_failed(&mut self, address: &str, port: u16, error: &io::Error) {
        let error = format!("could not join {address}:{port}: {error}");
        self.close(Some(&error));
    }

    /// Sends a client's frame to the host once it has been welcomed.
    fn send_to_host(&mut self, wire: &Wire) {
        let Role::Client(client) = &mut self.role else {
            return;
        };
        if client.id.is_none() {
            return;
        }
        if self.stale_outgoing(wire) {
            return;
        }
        let Role::Client(client) = &mut self.role else {
            return;
        };
        if let Some(bytes) = frame(wire) {
            if client.conn.queue(&bytes).is_err() {
                self.close(Some("the host stopped reading"));
            }
        }
    }

    fn send(&mut self, to: Option<u32>, name: String, data: Json) {
        match &mut self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.send_to_host(&Wire::Msg {
                from: None,
                to,
                name,
                data,
                u: false,
            }),
            Role::Host(_) if self.load.loading() => self.dropped += 1,
            Role::Host(host) => {
                let wire = Wire::Msg {
                    from: Some(HOST_ID),
                    to: None,
                    name,
                    data,
                    u: false,
                };
                if let Some(bytes) = frame(&wire) {
                    let mut dropped = Vec::new();
                    for peer in &mut host.peers {
                        if to.is_none_or(|to| to == peer.id) && peer.conn.queue(&bytes).is_err() {
                            dropped.push(peer.id);
                        }
                    }
                    for id in dropped {
                        drop_peer(host, &mut self.events, id);
                    }
                }
            }
        }
    }

    /// Like [`Self::send`], for a message that may be lost.
    fn send_unreliable(&mut self, to: Option<u32>, name: String, data: Json) {
        let wire = |from| Wire::Msg {
            from,
            to: to.filter(|_| from.is_none()),
            name,
            data,
            u: true,
        };
        match &self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.message_host(&wire(None)),
            Role::Host(_) if self.load.loading() => self.dropped += 1,
            Role::Host(_) => {
                let wire = wire(Some(HOST_ID));
                self.with_host(|driver, host| driver.spread_message(host, &wire, (HOST_ID, to)));
            }
        }
    }

    /// Like [`Self::send`], for the scripts on one object.
    fn send_to(&mut self, id: String, to: Option<u32>, name: String, data: Json) {
        match &mut self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.send_to_host(&Wire::ObjectMsg {
                from: None,
                to,
                id,
                name,
                data,
            }),
            Role::Host(_) if self.load.loading() => self.dropped += 1,
            Role::Host(host) => {
                let wire = Wire::ObjectMsg {
                    from: Some(HOST_ID),
                    to: None,
                    id,
                    name,
                    data,
                };
                let route = to.map(|to| (HOST_ID, Some(to)));
                broadcast(host, &mut self.events, &wire, route);
            }
        }
    }

    fn sync(&mut self, tick: u64, objects: &[SyncPose]) {
        self.update(&Update::Sync(tick, objects));
    }

    /// This game's update of the objects it controls.
    fn update(&mut self, update: &Update<'_>) {
        match &self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.update_host(update),
            Role::Host(_) if self.load.loading() => {}
            Role::Host(_) => self.with_host(|driver, host| driver.spread(host, HOST_ID, update)),
        }
    }

    fn anim(&mut self, tick: u64, objects: &[AnimPose]) {
        self.update(&Update::Anim(tick, objects));
    }

    /// Only a host hands out objects.
    fn owner(&mut self, object: String, peer: u32) {
        if self.load.loading() {
            return;
        }
        if let Role::Host(host) = &mut self.role {
            host.hand(&object, peer);
            broadcast(host, &mut self.events, &Wire::Owner { object, peer }, None);
        }
    }

    /// This game's value, which the engine has already checked.
    fn value(&mut self, id: String, key: String, data: Json) {
        match &mut self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.send_to_host(&Wire::Value {
                from: None,
                id,
                key,
                data,
            }),
            Role::Host(_) if self.load.loading() => {}
            Role::Host(host) => {
                if host
                    .store_value(&id, &key, &data, HOST_ID)
                    .is_ok_and(|kept| kept)
                {
                    let wire = Wire::Value {
                        from: Some(HOST_ID),
                        id,
                        key,
                        data,
                    };
                    broadcast(host, &mut self.events, &wire, None);
                }
            }
        }
    }

    /// This game's own spawn, which the engine has already checked.
    fn spawn(&mut self, object: String, asset: String, pose: Transform) {
        match &mut self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.send_to_host(&spawn_wire(None, object, asset, &pose)),
            Role::Host(_) if self.load.loading() => {}
            Role::Host(host) => {
                if host.spawned.len() >= MAX_TRACKED_SPAWNED || host.spawned.contains_key(&object) {
                    return;
                }
                let wire = spawn_wire(Some(HOST_ID), object.clone(), asset.clone(), &pose);
                host.spawned.insert(
                    object,
                    Spawned {
                        asset,
                        pose,
                        spawner: HOST_ID,
                        controller: HOST_ID,
                    },
                );
                broadcast(host, &mut self.events, &wire, None);
            }
        }
    }

    /// A host removes any spawned object; a client asks the host to remove
    /// one it controls.
    fn despawn(&mut self, object: String) {
        match &mut self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(_) => self.send_to_host(&Wire::Despawn { from: None, object }),
            Role::Host(_) if self.load.loading() => {}
            Role::Host(host) => {
                if host.spawned.remove(&object).is_some() {
                    host.forget(&object);
                    let wire = Wire::Despawn {
                        from: Some(HOST_ID),
                        object,
                    };
                    broadcast(host, &mut self.events, &wire, None);
                }
            }
        }
    }

    fn flush(&mut self) {
        self.release_fast();
        match &mut self.role {
            Role::Offline | Role::Joining(_) => {}
            Role::Client(client) => {
                if client.conn.flush().is_err() {
                    self.close(Some("the host closed the session"));
                }
            }
            Role::Host(host) => {
                let dropped: Vec<u32> = host
                    .peers
                    .iter_mut()
                    .filter_map(|peer| peer.conn.flush().is_err().then_some(peer.id))
                    .collect();
                for id in dropped {
                    drop_peer(host, &mut self.events, id);
                }
            }
        }
    }

    fn accept(&mut self, host: &mut Hosting, now: Instant) {
        loop {
            let stream = match host.listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            // A full session or exhausted ids turn the newcomer away.
            if host.peers.len() + 1 >= MAX_PEERS || host.next_id == u32::MAX {
                continue;
            }
            let Ok(mut conn) = Conn::new(stream, now) else {
                continue;
            };
            let id = host.next_id;
            host.next_id += 1;
            conn.hold = self.hold(id);
            // After a load, a newcomer first loads the session's scene; the
            // others hear of it, and it hears of the scene's objects, once
            // it has.
            if self.load.generation > 0 {
                let mut greeting = Vec::new();
                let announced = host
                    .peers
                    .iter()
                    .filter(|peer| !host.admitting.contains(&peer.id))
                    .map(|peer| Wire::Joined { peer: peer.id });
                for wire in [
                    Wire::Welcome { v: PROTOCOL, id },
                    Wire::Joined { peer: HOST_ID },
                ]
                .into_iter()
                .chain(announced)
                .chain(std::iter::once(Wire::Scene {
                    g: self.load.generation,
                    scene: self.load.scene.clone(),
                })) {
                    greeting.extend(frame(&wire).expect("small frame"));
                }
                if conn.queue(&greeting).is_err() {
                    continue;
                }
                conn.patience = Some(now + SCENE_LOAD_TIMEOUT);
                host.admitting.insert(id);
                host.peers.push(Peer {
                    id,
                    conn,
                    generation: 0,
                    fast: None,
                    inputs: 0,
                    input_room: 0,
                    hidden: Hidden::new(),
                });
                continue;
            }
            // Welcome, the peers, every spawned object, the spawned objects
            // whose controller changed, then every shared value; the engine
            // sends the scene's owners and poses on its next tick.
            let mut greeting = Vec::new();
            for wire in std::iter::once(Wire::Welcome { v: PROTOCOL, id })
                .chain(std::iter::once(Wire::Joined { peer: HOST_ID }))
                .chain(host.peers.iter().map(|peer| Wire::Joined { peer: peer.id }))
                .chain(scene_greeting(host))
            {
                greeting.extend(frame(&wire).expect("small frame"));
            }
            if conn.queue(&greeting).is_err() {
                continue;
            }
            broadcast(host, &mut self.events, &Wire::Joined { peer: id }, None);
            host.peers.push(Peer {
                id,
                conn,
                generation: 0,
                fast: None,
                inputs: 0,
                input_room: 0,
                hidden: host.unseen(),
            });
            self.events.push(NetEvent::PeerJoined(id));
        }
    }

    /// A client reported load `g` loaded or failed.
    fn loaded(
        &mut self,
        host: &mut Hosting,
        from: u32,
        g: u32,
        error: Option<String>,
        now: Instant,
    ) -> Result<(), Closed> {
        let current = self.load.generation;
        if g == 0 || g > current {
            return Err(Closed::Bad);
        }
        // A report on a load the session has moved past: the next one counts.
        if g < current {
            return Ok(());
        }
        let scene = self.load.scene.clone();
        if let Some(error) = error {
            self.events.push(NetEvent::SceneFailed {
                peer: from,
                scene,
                error,
            });
            return Err(Closed::Bad);
        }
        let Some(peer) = host.peers.iter_mut().find(|peer| peer.id == from) else {
            return Ok(());
        };
        if peer.generation == g {
            return Err(Closed::Bad);
        }
        peer.generation = g;
        peer.conn.patience = None;
        host.waiting.remove(&from);
        if host.admitting.remove(&from) {
            // A game that joined after a load is now a peer: it hears the
            // scene's objects and values, and the others hear of it.
            let mut greeting = Vec::new();
            for wire in scene_greeting(host) {
                greeting.extend(frame(&wire).expect("small frame"));
            }
            let unseen = host.unseen();
            if let Some(peer) = host.peers.iter_mut().find(|peer| peer.id == from) {
                peer.hidden = unseen;
                peer.conn.queue(&greeting)?;
            }
            broadcast(
                host,
                &mut self.events,
                &Wire::Joined { peer: from },
                Some((from, None)),
            );
            self.events.push(NetEvent::SceneReady { peer: from, scene });
            self.events.push(NetEvent::PeerJoined(from));
            if host.deadline.is_none() {
                let ready = Wire::Ready {
                    g,
                    waiting: Vec::new(),
                };
                if let Some(conn) = host.conn(from) {
                    conn.queue(&frame(&ready).expect("small frame"))?;
                }
            }
            return Ok(());
        }
        self.events.push(NetEvent::SceneReady { peer: from, scene });
        self.finish_load(host, now);
        Ok(())
    }
}

/// The frames that tell a game of the scene's spawned objects, their
/// controllers and the shared values of objects sent to everyone.
fn scene_greeting(host: &Hosting) -> Vec<Wire> {
    {
        let spawns = host.spawned.iter().map(|(object, spawned)| {
            spawn_wire(
                Some(spawned.spawner),
                object.clone(),
                spawned.asset.clone(),
                &spawned.pose,
            )
        });
        let handed = host
            .spawned
            .iter()
            .filter(|(_, spawned)| spawned.controller != spawned.spawner)
            .map(|(object, spawned)| Wire::Owner {
                object: object.clone(),
                peer: spawned.controller,
            });
        let sent = |(object, _): &(&String, _)| !host.limited.contains(*object);
        let values = host.values.iter().filter(sent).flat_map(|(object, keys)| {
            keys.iter().map(|(key, value)| Wire::Value {
                from: Some(value.from),
                id: object.clone(),
                key: key.clone(),
                data: value.data.clone(),
            })
        });
        spawns.chain(handed).chain(values).collect()
    }
}

impl NetDriver {
    fn read_peers(&mut self, host: &mut Hosting, now: Instant) {
        // Relaying can drop other peers, so look each one up by id.
        let ids: Vec<u32> = host.peers.iter().map(|peer| peer.id).collect();
        for peer in &mut host.peers {
            peer.inputs = 0;
        }
        for id in ids {
            if self.read_peer(host, id, now).is_err() {
                drop_peer(host, &mut self.events, id);
            }
        }
    }

    fn read_peer(&mut self, host: &mut Hosting, from: u32, now: Instant) -> Result<(), Closed> {
        let Some(filled) = host.conn(from).map(|conn| conn.fill(now)) else {
            return Ok(());
        };
        while !self.events.full() {
            let current = self.load.generation;
            let stream = host
                .peers
                .iter()
                .find(|peer| peer.id == from)
                .map_or(0, |peer| peer.generation);
            let Some(conn) = host.conn(from) else {
                return Ok(());
            };
            let Some((wire, size)) = conn.next()? else {
                break;
            };
            // Sent for a scene the session has left: the host ignores it.
            if wire.of_scene() && stream != current {
                if wire.is_message() {
                    self.dropped += 1;
                }
                continue;
            }
            match wire {
                Wire::Loaded { g, error } => {
                    if error
                        .as_ref()
                        .is_some_and(|error| error.len() > MAX_LOAD_ERROR_BYTES)
                    {
                        return Err(Closed::Bad);
                    }
                    self.loaded(host, from, g, error, now)?;
                }
                Wire::Msg {
                    to, name, data, u, ..
                } => self.peer_message(host, from, to, (name, data, u), size)?,
                Wire::Ping { nonce } => {
                    conn.queue(&frame(&Wire::Pong { nonce }).expect("small frame"))?;
                }
                Wire::Pong { nonce } => conn.pong(nonce, now),
                Wire::Sync {
                    tick,
                    objects,
                    velocities,
                    ..
                } => self.peer_sync(host, from, tick, (objects, velocities), size)?,
                Wire::Anim { tick, objects, .. } => {
                    self.peer_anim(host, from, tick, objects, size)?;
                }
                Wire::Input { o, k, i } => self.peer_input(host, from, (o, k, &i), size),
                Wire::Spawn {
                    object,
                    asset,
                    pose: values,
                    ..
                } => {
                    let pose = pose(values);
                    // Only with its own ID and a prefab the scene has.
                    check_spawn(from, &object, &asset, &pose).map_err(|_| Closed::Bad)?;
                    if !self.prefabs.contains(&asset) || host.spawned.contains_key(&object) {
                        return Err(Closed::Bad);
                    }
                    // The players share their part of the table. One that
                    // another has filled is no fault of this one, whose
                    // object goes again.
                    let theirs = host.spawned.values();
                    if theirs.filter(|other| other.spawner != HOST_ID).count() >= MAX_SPAWNED {
                        let gone = Wire::Despawn {
                            from: Some(HOST_ID),
                            object,
                        };
                        if let Some(conn) = host.conn(from) {
                            conn.queue(&frame(&gone).expect("small frame"))?;
                        }
                        continue;
                    }
                    let wire = spawn_wire(Some(from), object.clone(), asset.clone(), &pose);
                    host.spawned.insert(
                        object.clone(),
                        Spawned {
                            asset: asset.clone(),
                            pose: pose.clone(),
                            spawner: from,
                            controller: from,
                        },
                    );
                    let event = NetEvent::Spawn {
                        from,
                        object,
                        asset,
                        pose,
                    };
                    self.events.push_frame(event, size);
                    broadcast(host, &mut self.events, &wire, Some((from, None)));
                    continue;
                }
                Wire::Despawn { object, .. } => {
                    check_object_id(&object).map_err(|_| Closed::Bad)?;
                    // Only the controller removes an object. An object
                    // already gone, or handed on meanwhile, is left alone.
                    if host
                        .spawned
                        .get(&object)
                        .is_some_and(|spawned| spawned.controller == from)
                    {
                        host.spawned.remove(&object);
                        host.forget(&object);
                        let wire = Wire::Despawn {
                            from: Some(from),
                            object: object.clone(),
                        };
                        self.events
                            .push_frame(NetEvent::Despawn { from, object }, size);
                        broadcast(host, &mut self.events, &wire, Some((from, None)));
                    }
                    continue;
                }
                // Only the controller sets values. A value sent before its
                // object moved on or went is ignored; any other is forged.
                Wire::Value { id, key, data, .. } => {
                    checked_value(&id, &key, &data)?;
                    match host.claim(from, &id) {
                        Claim::Controls => {}
                        Claim::Stale => continue,
                        Claim::Forged => return Err(Closed::Bad),
                    }
                    if !host.store_value(&id, &key, &data, from)? {
                        // Others left no room: that is no fault of this
                        // player, whose game drops the value again.
                        if let Some(conn) = host.conn(from) {
                            conn.correct(id, key, Json::Null)?;
                        }
                        continue;
                    }
                    // It may drop a refused key only after it set this.
                    let refused = (id.clone(), key.clone());
                    let refused = |conn: &&mut Conn| conn.refused.contains_key(&refused);
                    if let Some(conn) = host.conn(from).filter(refused) {
                        conn.correct(id.clone(), key.clone(), data.clone())?;
                        host.disown_value(&id, &key);
                    }
                    let wire = Wire::Value {
                        from: Some(from),
                        id: id.clone(),
                        key: key.clone(),
                        data: data.clone(),
                    };
                    let event = NetEvent::Value {
                        from,
                        object: id,
                        key,
                        value: data,
                    };
                    self.events.push_frame(event, size);
                    broadcast(host, &mut self.events, &wire, Some((from, None)));
                    continue;
                }
                // Any peer may message any object; the host checks the
                // frame's form and relays it without reading the payload.
                Wire::ObjectMsg {
                    to, id, name, data, ..
                } => {
                    check_object_id(&id).map_err(|_| Closed::Bad)?;
                    checked(&name, &data)?;
                    if to.is_none_or(|to| to == HOST_ID) {
                        let event = NetEvent::ObjectMessage {
                            from,
                            object: id.clone(),
                            name: name.clone(),
                            payload: data.clone(),
                        };
                        self.events.push_frame(event, size);
                    }
                    if to != Some(HOST_ID) {
                        let wire = Wire::ObjectMsg {
                            from: Some(from),
                            to: None,
                            id,
                            name,
                            data,
                        };
                        broadcast(host, &mut self.events, &wire, Some((from, to)));
                    }
                    continue;
                }
                // Clients never change ownership.
                _ => return Err(Closed::Bad),
            }
        }
        // Frames that arrived before the peer closed are still delivered.
        filled
    }

    /// A client's poses of objects it controls reach the host and every
    /// other peer; the rest are ignored.
    fn peer_sync(
        &mut self,
        host: &mut Hosting,
        from: u32,
        tick: u64,
        (objects, velocities): (SyncObjects, SyncVelocities),
        size: usize,
    ) -> Result<(), Closed> {
        let mut objects = sync_poses(objects, velocities)?;
        objects.retain(|pose| {
            host.claim(from, &pose.object) == Claim::Controls
                && !host.decides.contains(&pose.object)
        });
        if !objects.is_empty() {
            self.spread(host, from, &Update::Sync(tick, &objects));
            let event = NetEvent::Sync {
                from,
                tick,
                objects,
            };
            self.events.push_frame(event, size);
        }
        Ok(())
    }

    /// The same for its Animators.
    fn peer_anim(
        &mut self,
        host: &mut Hosting,
        from: u32,
        tick: u64,
        objects: Vec<WireAnim>,
        size: usize,
    ) -> Result<(), Closed> {
        let mut objects = anim_poses(objects)?;
        objects.retain(|pose| host.claim(from, &pose.object) == Claim::Controls);
        if !objects.is_empty() {
            self.spread(host, from, &Update::Anim(tick, &objects));
            let event = NetEvent::Anim {
                from,
                tick,
                objects,
            };
            self.events.push_frame(event, size);
        }
        Ok(())
    }

    /// A client's message for the host, another peer or everyone.
    fn peer_message(
        &mut self,
        host: &mut Hosting,
        from: u32,
        to: Option<u32>,
        (name, data, unreliable): (String, Json, bool),
        size: usize,
    ) -> Result<(), Closed> {
        checked(&name, &data)?;
        if to.is_none_or(|to| to == HOST_ID) {
            let event = NetEvent::Message {
                from,
                name: name.clone(),
                payload: data.clone(),
            };
            self.events.push_frame(event, size);
        }
        if unreliable || to != Some(HOST_ID) {
            let wire = Wire::Msg {
                from: Some(from),
                to: None,
                name,
                data,
                u: unreliable,
            };
            let route = (from, to);
            if unreliable {
                self.spread_message(host, &wire, route);
            } else {
                broadcast(host, &mut self.events, &wire, Some(route));
            }
        }
        Ok(())
    }

    /// The events of one frame of `size` bytes.
    fn push_all(&mut self, events: Vec<NetEvent>, size: usize) {
        for (index, event) in events.into_iter().enumerate() {
            let size = if index == 0 { size } else { 0 };
            self.events.push_frame(event, size);
        }
    }

    fn read_host(&mut self, client: &mut Joined, now: Instant) -> Result<(), Closed> {
        let filled = client.conn.fill(now);
        while !self.events.full() {
            let Some((wire, size)) = client.conn.next()? else {
                break;
            };
            let event = match (client.id, wire) {
                (None, Wire::Welcome { v: PROTOCOL, id }) if id > HOST_ID => {
                    client.id = Some(id);
                    self.status(NetStatus::Connected, Some(id), None);
                    continue;
                }
                (None, Wire::Welcome { v, .. }) if v != PROTOCOL => {
                    return Err(Closed::Protocol(v));
                }
                (Some(_), Wire::Ping { nonce }) => {
                    client
                        .conn
                        .queue(&frame(&Wire::Pong { nonce }).expect("small frame"))?;
                    continue;
                }
                (Some(_), Wire::Scene { g, scene }) if g > self.load.generation => {
                    check_object_id(&scene).map_err(|_| Closed::Bad)?;
                    self.load.generation = g;
                    self.load.scene = scene.clone();
                    client.settling.clear();
                    client.conn.patience = Some(now + SCENE_LOAD_TIMEOUT);
                    NetEvent::LoadScene {
                        generation: g,
                        scene,
                    }
                }
                (Some(_), Wire::Ready { g, waiting })
                    if g == self.load.generation && g > 0 && waiting.len() <= MAX_PEERS =>
                {
                    client.conn.patience = None;
                    NetEvent::SceneLoaded {
                        scene: self.load.scene.clone(),
                        waiting,
                    }
                }
                (Some(_), Wire::Pong { nonce }) => {
                    client.conn.pong(nonce, now);
                    continue;
                }
                (Some(own), Wire::Joined { peer }) if peer != own && peer > 0 => {
                    NetEvent::PeerJoined(peer)
                }
                (Some(own), Wire::Left { peer }) if peer != own && peer > 0 => {
                    NetEvent::PeerLeft(peer)
                }
                (Some(_), Wire::Fast { key }) => {
                    self.open_fast(client, &key, now)?;
                    continue;
                }
                (Some(own), wire @ (Wire::Msg { .. } | Wire::Sync { .. } | Wire::Anim { .. })) => {
                    update_event(own, wire)?
                }
                (Some(_), Wire::Answer { o, k, u, s }) => {
                    self.take_answer((o, k, u, s), size)?;
                    continue;
                }
                (
                    Some(own),
                    Wire::ObjectMsg {
                        from: Some(from),
                        id,
                        name,
                        data,
                        ..
                    },
                ) if from != own && from > 0 => {
                    check_object_id(&id).map_err(|_| Closed::Bad)?;
                    checked(&name, &data)?;
                    NetEvent::ObjectMessage {
                        from,
                        object: id,
                        name,
                        payload: data,
                    }
                }
                (Some(_), Wire::Owner { object, peer }) if peer > 0 => {
                    check_object_id(&object).map_err(|_| Closed::Bad)?;
                    // Its own last update of it counts no more.
                    client.settling.forget(&object);
                    NetEvent::Owner { object, peer }
                }
                // The engine checks spawns from the host and ignores, with
                // a warning, any it cannot take.
                (
                    Some(_),
                    Wire::Spawn {
                        from: Some(from),
                        object,
                        asset,
                        pose: values,
                    },
                ) if from > 0 => NetEvent::Spawn {
                    from,
                    object,
                    asset,
                    pose: pose(values),
                },
                (
                    Some(_),
                    Wire::Despawn {
                        from: Some(from),
                        object,
                    },
                ) if from > 0 => NetEvent::Despawn { from, object },
                (
                    Some(own),
                    Wire::Value {
                        from: Some(from),
                        id,
                        key,
                        data,
                    },
                ) if from != own && from > 0 => {
                    checked_value(&id, &key, &data)?;
                    NetEvent::Value {
                        from,
                        object: id,
                        key,
                        value: data,
                    }
                }
                (Some(_), Wire::Show { objects }) => {
                    self.push_all(relevance::shown_events(objects)?, size);
                    continue;
                }
                (Some(_), Wire::Hide { objects }) => {
                    self.push_all(relevance::hide_events(objects)?, size);
                    continue;
                }
                _ => return Err(Closed::Bad),
            };
            self.events.push_frame(event, size);
        }
        filled
    }
}

/// What a pose, Animator or message frame from the host, by either path,
/// brings game `own`.
fn update_event(own: u32, wire: Wire) -> Result<NetEvent, Closed> {
    let (Wire::Msg { from, .. } | Wire::Sync { from, .. } | Wire::Anim { from, .. }) = &wire else {
        return Err(Closed::Bad);
    };
    let Some(from) = from.filter(|from| *from != own && *from > 0) else {
        return Err(Closed::Bad);
    };
    Ok(match wire {
        Wire::Msg { name, data, .. } => {
            checked(&name, &data)?;
            NetEvent::Message {
                from,
                name,
                payload: data,
            }
        }
        Wire::Sync {
            tick,
            objects,
            velocities,
            ..
        } => NetEvent::Sync {
            from,
            tick,
            objects: sync_poses(objects, velocities)?,
        },
        Wire::Anim { tick, objects, .. } => NetEvent::Anim {
            from,
            tick,
            objects: anim_poses(objects)?,
        },
        _ => return Err(Closed::Bad),
    })
}

fn resolve(address: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let addrs: Vec<_> = (address, port).to_socket_addrs()?.collect();
    if addrs.is_empty() {
        return Err(io::Error::from(io::ErrorKind::AddrNotAvailable));
    }
    Ok(addrs)
}

/// Sends to every peer, or with `route = (from, to)` to every peer but the
/// sender, or only to `to`, each without the objects it is not sent. Peers
/// that cannot take it are dropped.
fn broadcast(
    host: &mut Hosting,
    events: &mut Events,
    wire: &Wire,
    route: Option<(u32, Option<u32>)>,
) {
    broadcast_to(host, events, wire, route, |_| true);
}

/// [`broadcast`] to the peers that `which` picks.
fn broadcast_to(
    host: &mut Hosting,
    events: &mut Events,
    wire: &Wire,
    route: Option<(u32, Option<u32>)>,
    which: impl Fn(&Peer) -> bool,
) {
    let Some(bytes) = frame(wire) else {
        return;
    };
    // A game still loading the scene it joined into hears only of loads;
    // it hears the rest as a whole once it has loaded.
    let to_admitting = matches!(wire, Wire::Scene { .. });
    let admitting = std::mem::take(&mut host.admitting);
    let dropped: Vec<u32> = host
        .peers
        .iter_mut()
        .filter(|peer| which(peer))
        .filter(|peer| to_admitting || !admitting.contains(&peer.id))
        .filter(|peer| match route {
            None => true,
            Some((from, to)) => peer.id != from && to.is_none_or(|to| to == peer.id),
        })
        .filter_map(|peer| {
            let own = relevance::without_hidden(wire, &peer.hidden)?;
            let bytes = own.as_ref().unwrap_or(&bytes);
            peer.conn.queue(bytes).is_err().then_some(peer.id)
        })
        .collect();
    host.admitting = admitting;
    for id in dropped {
        drop_peer(host, events, id);
    }
}

/// Removes a peer, tells the others, and removes the objects it controls.
fn drop_peer(host: &mut Hosting, events: &mut Events, id: u32) {
    let Some(index) = host.peers.iter().position(|peer| peer.id == id) else {
        return;
    };
    host.peers.remove(index);
    host.waiting.remove(&id);
    // Only a game the others heard of is said to leave.
    if !host.admitting.remove(&id) {
        events.push(NetEvent::PeerLeft(id));
        broadcast(host, events, &Wire::Left { peer: id }, None);
    }
    // Its scene objects return to the host, keeping their values.
    host.owners.retain(|_, peer| *peer != id);
    host.handed_from.retain(|_, peer| *peer != id);
    let objects: Vec<String> = host
        .spawned
        .iter()
        .filter(|(_, spawned)| spawned.controller == id)
        .map(|(object, _)| object.clone())
        .collect();
    for object in objects {
        host.spawned.remove(&object);
        host.forget(&object);
        let wire = Wire::Despawn {
            from: Some(HOST_ID),
            object: object.clone(),
        };
        events.push(NetEvent::Despawn {
            from: HOST_ID,
            object,
        });
        broadcast(host, events, &wire, None);
    }
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "net_join_tests.rs"]
mod join_tests;

#[cfg(test)]
#[path = "net_ping_tests.rs"]
mod ping_tests;

#[cfg(test)]
#[path = "net_message_tests.rs"]
mod message_tests;

#[cfg(test)]
#[path = "net_scene_tests.rs"]
mod scene_tests;

#[cfg(test)]
#[path = "net_anim_tests.rs"]
mod anim_tests;

#[cfg(test)]
#[path = "net_conditions_tests.rs"]
mod conditions_tests;

#[cfg(test)]
#[path = "net_measure_tests.rs"]
mod measure_tests;
#[cfg(test)]
#[path = "net_session_tests.rs"]
mod session_tests;

#[cfg(test)]
#[path = "net_predict_tests.rs"]
mod predict_tests;

#[cfg(test)]
#[path = "net_misuse_tests.rs"]
mod misuse_tests;
#[cfg(test)]
#[path = "net_search_tests.rs"]
mod search_tests;
#[cfg(test)]
#[path = "net_share_tests.rs"]
mod share_tests;
