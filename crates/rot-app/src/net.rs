//! A game's network driver: TCP through `std::net`, polled once per tick.
//!
//! The host is peer 1. It numbers each game that joins, tells everyone who
//! joined and left, and passes a client's message on to the others or to
//! the one peer it names. Each frame is a 4-byte big-endian length and a
//! JSON object of at most 64 KiB. Peers are untrusted: anything outside the
//! protocol or its limits drops that peer.
use rot_behavior::net::{
    check_name, check_object_id, check_payload, check_sync, NetCommand, NetEvent, NetStatus,
    SyncPose, MAX_EVENTS_PER_TICK, MAX_PEERS, MAX_SYNC_EVENTS_PER_TICK,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// 2 added Net Sync's `Sync` and `Owner` frames.
const PROTOCOL: u32 = 2;
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Bytes read from one connection in one poll.
const MAX_READ_PER_POLL: usize = 4 * (MAX_FRAME_BYTES + 4);
/// Bytes queued for a peer that is not reading; past this it is dropped.
const MAX_QUEUED_BYTES: usize = 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const HOST_ID: u32 = 1;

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
    },
    /// Net Sync poses: object ID, translation, quaternion x y z w. A client
    /// leaves `from` out; the host fills it in when it relays.
    Sync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u32>,
        tick: u64,
        objects: Vec<(String, [f32; 3], [f32; 4])>,
    },
    /// The host hands a Net Sync object to a peer. Only the host sends it.
    Owner {
        object: String,
        peer: u32,
    },
}

fn sync_wire(from: Option<u32>, tick: u64, objects: &[SyncPose]) -> Wire {
    Wire::Sync {
        from,
        tick,
        objects: objects
            .iter()
            .map(|pose| (pose.object.clone(), pose.translation, pose.rotation))
            .collect(),
    }
}

/// A peer's poses, checked and normalised, or the peer is dropped.
fn sync_poses(objects: Vec<(String, [f32; 3], [f32; 4])>) -> Result<Vec<SyncPose>, Closed> {
    let mut poses: Vec<SyncPose> = objects
        .into_iter()
        .map(|(object, translation, rotation)| SyncPose {
            object,
            translation,
            rotation,
        })
        .collect();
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

/// One TCP connection with its partial reads and unsent bytes.
struct Conn {
    stream: TcpStream,
    read: Vec<u8>,
    write: VecDeque<u8>,
}

/// Why a connection ended.
enum Closed {
    Gone,
    Bad,
}

impl Conn {
    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream,
            read: Vec::new(),
            write: VecDeque::new(),
        })
    }

    fn queue(&mut self, bytes: &[u8]) -> Result<(), Closed> {
        if self.write.len() + bytes.len() > MAX_QUEUED_BYTES {
            return Err(Closed::Bad);
        }
        self.write.extend(bytes);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Closed> {
        while !self.write.is_empty() {
            let (front, _) = self.write.as_slices();
            match self.stream.write(front) {
                Ok(0) => return Err(Closed::Gone),
                Ok(sent) => {
                    self.write.drain(..sent);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Closed::Gone),
            }
        }
        Ok(())
    }

    /// Reads what has arrived, bounded per poll and by the buffer.
    fn fill(&mut self) -> Result<(), Closed> {
        let mut chunk = [0; 16 * 1024];
        let mut taken = 0;
        while taken < MAX_READ_PER_POLL && self.read.len() < MAX_READ_PER_POLL {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Closed::Gone),
                Ok(count) => {
                    self.read.extend_from_slice(&chunk[..count]);
                    taken += count;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Closed::Gone),
            }
        }
        Ok(())
    }

    /// The next whole frame, if one has arrived.
    fn next(&mut self) -> Result<Option<Wire>, Closed> {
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
        Ok(Some(wire))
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
}

struct Hosting {
    listener: TcpListener,
    peers: Vec<Peer>,
    next_id: u32,
}

impl Hosting {
    fn conn(&mut self, id: u32) -> Option<&mut Conn> {
        self.peers
            .iter_mut()
            .find(|peer| peer.id == id)
            .map(|peer| &mut peer.conn)
    }
}

struct Joined {
    conn: Conn,
    id: Option<u32>,
}

#[derive(Default)]
enum Role {
    #[default]
    Offline,
    Host(Hosting),
    Client(Joined),
}

/// Owned by a game host (the player or editor Play). Dropping it closes
/// every connection.
#[derive(Default)]
pub struct NetDriver {
    role: Role,
    events: VecDeque<NetEvent>,
    /// `Sync` and `Owner` events in `events`, which have their own limit.
    replication: usize,
}

impl NetDriver {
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
                NetCommand::Sync { tick, objects } => self.sync(tick, &objects),
                NetCommand::Owner { object, peer } => self.owner(object, peer),
            }
        }
        self.flush();
    }

    /// What happened since the last poll, at most a tick's worth; the rest
    /// waits for the next poll.
    pub fn poll(&mut self) -> Vec<NetEvent> {
        match std::mem::take(&mut self.role) {
            Role::Offline => {}
            Role::Host(mut host) => {
                self.accept(&mut host);
                self.read_peers(&mut host);
                self.role = Role::Host(host);
            }
            Role::Client(mut client) => match self.read_host(&mut client) {
                Ok(()) => self.role = Role::Client(client),
                Err(closed) => self.status(
                    NetStatus::Offline,
                    None,
                    Some(match closed {
                        Closed::Gone => "the host closed the session",
                        Closed::Bad => "the host sent data this game does not understand",
                    }),
                ),
            },
        }
        self.flush();
        let (mut scripts, mut replication) = (0, 0);
        let count = self
            .events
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
            .unwrap_or(self.events.len());
        let drained: Vec<NetEvent> = self.events.drain(..count).collect();
        self.replication -= drained
            .iter()
            .filter(|event| event.is_replication())
            .count();
        drained
    }

    /// Whether this poll holds a tick's worth of script or Net Sync events;
    /// further frames wait in the socket.
    fn full(&self) -> bool {
        self.events.len() - self.replication >= MAX_EVENTS_PER_TICK
            || self.replication >= MAX_SYNC_EVENTS_PER_TICK
    }

    fn push_replication(&mut self, event: NetEvent) {
        self.replication += 1;
        self.events.push_back(event);
    }

    fn status(&mut self, status: NetStatus, id: Option<u32>, error: Option<&str>) {
        self.events.push_back(NetEvent::Status {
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
                self.role = Role::Host(Hosting {
                    listener,
                    peers: Vec::new(),
                    next_id: HOST_ID + 1,
                });
                self.status(NetStatus::Hosting, Some(HOST_ID), None);
            }
            Err(error) => {
                let error = format!("could not host on {address}:{port}: {error}");
                self.close(Some(&error));
            }
        }
    }

    fn join(&mut self, address: &str, port: u16) {
        self.role = Role::Offline;
        self.status(NetStatus::Joining, None, None);
        let stream = resolve(address, port).and_then(|addrs| {
            let mut last = io::Error::from(io::ErrorKind::AddrNotAvailable);
            for addr in addrs {
                match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                    Ok(stream) => return Conn::new(stream),
                    Err(error) => last = error,
                }
            }
            Err(last)
        });
        match stream {
            Ok(conn) => self.role = Role::Client(Joined { conn, id: None }),
            Err(error) => {
                let error = format!("could not join {address}:{port}: {error}");
                self.close(Some(&error));
            }
        }
    }

    fn send(&mut self, to: Option<u32>, name: String, data: Json) {
        match &mut self.role {
            Role::Offline => {}
            Role::Client(client) => {
                if client.id.is_none() {
                    return;
                }
                let wire = Wire::Msg {
                    from: None,
                    to,
                    name,
                    data,
                };
                if let Some(bytes) = frame(&wire) {
                    if client.conn.queue(&bytes).is_err() {
                        self.close(Some("the host stopped reading"));
                    }
                }
            }
            Role::Host(host) => {
                let wire = Wire::Msg {
                    from: Some(HOST_ID),
                    to: None,
                    name,
                    data,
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

    fn sync(&mut self, tick: u64, objects: &[SyncPose]) {
        match &mut self.role {
            Role::Offline => {}
            Role::Client(client) => {
                if client.id.is_none() {
                    return;
                }
                if let Some(bytes) = frame(&sync_wire(None, tick, objects)) {
                    if client.conn.queue(&bytes).is_err() {
                        self.close(Some("the host stopped reading"));
                    }
                }
            }
            Role::Host(host) => {
                broadcast(
                    host,
                    &mut self.events,
                    &sync_wire(Some(HOST_ID), tick, objects),
                    None,
                );
            }
        }
    }

    /// Only a host hands out objects.
    fn owner(&mut self, object: String, peer: u32) {
        if let Role::Host(host) = &mut self.role {
            broadcast(host, &mut self.events, &Wire::Owner { object, peer }, None);
        }
    }

    fn flush(&mut self) {
        match &mut self.role {
            Role::Offline => {}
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

    fn accept(&mut self, host: &mut Hosting) {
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
            let Ok(mut conn) = Conn::new(stream) else {
                continue;
            };
            let id = host.next_id;
            host.next_id += 1;
            let mut greeting = Vec::new();
            for wire in std::iter::once(Wire::Welcome { v: PROTOCOL, id })
                .chain(std::iter::once(Wire::Joined { peer: HOST_ID }))
                .chain(host.peers.iter().map(|peer| Wire::Joined { peer: peer.id }))
            {
                greeting.extend(frame(&wire).expect("small frame"));
            }
            if conn.queue(&greeting).is_err() {
                continue;
            }
            broadcast(host, &mut self.events, &Wire::Joined { peer: id }, None);
            host.peers.push(Peer { id, conn });
            self.events.push_back(NetEvent::PeerJoined(id));
        }
    }

    fn read_peers(&mut self, host: &mut Hosting) {
        // Relaying can drop other peers, so look each one up by id.
        let ids: Vec<u32> = host.peers.iter().map(|peer| peer.id).collect();
        for id in ids {
            if self.read_peer(host, id).is_err() {
                drop_peer(host, &mut self.events, id);
            }
        }
    }

    fn read_peer(&mut self, host: &mut Hosting, from: u32) -> Result<(), Closed> {
        let Some(filled) = host.conn(from).map(Conn::fill) else {
            return Ok(());
        };
        while !self.full() {
            let Some(conn) = host.conn(from) else {
                return Ok(());
            };
            let Some(wire) = conn.next()? else {
                break;
            };
            let (to, name, data) = match wire {
                Wire::Msg { to, name, data, .. } => (to, name, data),
                // A client's poses reach the host and every other peer; the
                // receivers keep only those from the owner they know.
                Wire::Sync { tick, objects, .. } => {
                    let objects = sync_poses(objects)?;
                    let wire = sync_wire(Some(from), tick, &objects);
                    self.push_replication(NetEvent::Sync {
                        from,
                        tick,
                        objects,
                    });
                    broadcast(host, &mut self.events, &wire, Some((from, None)));
                    continue;
                }
                // Clients never change ownership.
                _ => return Err(Closed::Bad),
            };
            checked(&name, &data)?;
            if to.is_none_or(|to| to == HOST_ID) {
                self.events.push_back(NetEvent::Message {
                    from,
                    name: name.clone(),
                    payload: data.clone(),
                });
            }
            if to != Some(HOST_ID) {
                let wire = Wire::Msg {
                    from: Some(from),
                    to: None,
                    name,
                    data,
                };
                broadcast(host, &mut self.events, &wire, Some((from, to)));
            }
        }
        // Frames that arrived before the peer closed are still delivered.
        filled
    }

    fn read_host(&mut self, client: &mut Joined) -> Result<(), Closed> {
        let filled = client.conn.fill();
        while !self.full() {
            let Some(wire) = client.conn.next()? else {
                break;
            };
            let event = match (client.id, wire) {
                (None, Wire::Welcome { v: PROTOCOL, id }) if id > HOST_ID => {
                    client.id = Some(id);
                    self.status(NetStatus::Connected, Some(id), None);
                    continue;
                }
                (Some(own), Wire::Joined { peer }) if peer != own && peer > 0 => {
                    NetEvent::PeerJoined(peer)
                }
                (Some(own), Wire::Left { peer }) if peer != own && peer > 0 => {
                    NetEvent::PeerLeft(peer)
                }
                (
                    Some(own),
                    Wire::Msg {
                        from: Some(from),
                        name,
                        data,
                        ..
                    },
                ) if from != own && from > 0 => {
                    checked(&name, &data)?;
                    NetEvent::Message {
                        from,
                        name,
                        payload: data,
                    }
                }
                (
                    Some(own),
                    Wire::Sync {
                        from: Some(from),
                        tick,
                        objects,
                    },
                ) if from != own && from > 0 => {
                    let objects = sync_poses(objects)?;
                    self.push_replication(NetEvent::Sync {
                        from,
                        tick,
                        objects,
                    });
                    continue;
                }
                (Some(_), Wire::Owner { object, peer }) if peer > 0 => {
                    check_object_id(&object).map_err(|_| Closed::Bad)?;
                    self.push_replication(NetEvent::Owner { object, peer });
                    continue;
                }
                _ => return Err(Closed::Bad),
            };
            self.events.push_back(event);
        }
        filled
    }
}

fn resolve(address: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let addrs: Vec<_> = (address, port).to_socket_addrs()?.collect();
    if addrs.is_empty() {
        return Err(io::Error::from(io::ErrorKind::AddrNotAvailable));
    }
    Ok(addrs)
}

/// Sends to every peer, or with `route = (from, to)` to every peer but the
/// sender, or only to `to`. Peers that cannot take it are dropped.
fn broadcast(
    host: &mut Hosting,
    events: &mut VecDeque<NetEvent>,
    wire: &Wire,
    route: Option<(u32, Option<u32>)>,
) {
    let Some(bytes) = frame(wire) else {
        return;
    };
    let dropped: Vec<u32> = host
        .peers
        .iter_mut()
        .filter(|peer| match route {
            None => true,
            Some((from, to)) => peer.id != from && to.is_none_or(|to| to == peer.id),
        })
        .filter_map(|peer| peer.conn.queue(&bytes).is_err().then_some(peer.id))
        .collect();
    for id in dropped {
        drop_peer(host, events, id);
    }
}

fn drop_peer(host: &mut Hosting, events: &mut VecDeque<NetEvent>, id: u32) {
    let Some(index) = host.peers.iter().position(|peer| peer.id == id) else {
        return;
    };
    host.peers.remove(index);
    events.push_back(NetEvent::PeerLeft(id));
    broadcast(host, events, &Wire::Left { peer: id }, None);
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
