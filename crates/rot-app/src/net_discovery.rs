//! Finding games on the local network over UDP.
//!
//! A searcher sends a small request a few times; a host that announces
//! answers a request for the same protocol and game with one datagram
//! holding its TCP port, name and peer counts. The address a script sees is
//! the answer's source address, never text from the packet. Answers are at
//! most three times the request and a host sends at most 20 a second, so a
//! forged source cannot use it to amplify traffic. Nothing is sent until a
//! script announces or searches.
use super::{Events, Hosting, NetEvent, PROTOCOL};
use rot_behavior::net::{
    check_announce_name, MAX_ANNOUNCE_NAME_BYTES, MAX_PEERS, MAX_SEARCH_RESULTS,
};
use std::collections::hash_map::RandomState;
use std::collections::BTreeSet;
use std::hash::BuildHasher;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

/// The UDP port hosts answer searches on.
pub const DISCOVERY_PORT: u16 = 47_777;
const MAGIC: [u8; 4] = *b"RotD";
const REQUEST: u8 = 1;
const ANSWER: u8 = 2;
/// Every request is this long, so an answer is never more than three times
/// its size.
pub(super) const REQUEST_BYTES: usize = 32;
/// Magic, kind, protocol, game key and search number.
const HEADER_BYTES: usize = 4 + 1 + 4 + 8 + 4;
/// Header, host number, TCP port, peers, most peers and the name's length.
const ANSWER_FIXED_BYTES: usize = HEADER_BYTES + 4 + 2 + 1 + 1 + 1;
pub(super) const MAX_ANSWER_BYTES: usize = ANSWER_FIXED_BYTES + MAX_ANNOUNCE_NAME_BYTES;
const _: () = assert!(MAX_ANSWER_BYTES <= 3 * REQUEST_BYTES && MAX_ANSWER_BYTES <= 256);
/// Answers a host sends in one second.
pub(super) const MAX_ANSWERS_PER_SECOND: u32 = 20;
/// A search sends its request this many times, this far apart.
const SEARCH_SENDS: u32 = 3;
const SEND_INTERVAL: Duration = Duration::from_millis(300);
/// Datagrams one socket reads in one poll; the rest wait.
const MAX_READS_PER_POLL: usize = 64;
/// A host warns about datagrams it does not understand at most this often.
const WARNING_INTERVAL: Duration = Duration::from_secs(60);

/// Where a driver announces and searches: the game's key, the UDP port and
/// the addresses a search sends to. The default keeps discovery off until
/// a driver has a game identity. Direct connections still work. Games use
/// [`Discovery::for_game`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    key: u64,
    port: Option<u16>,
    targets: Vec<SocketAddr>,
}

impl Default for Discovery {
    fn default() -> Self {
        Self {
            key: game_key(""),
            port: None,
            targets: Vec::new(),
        }
    }
}

impl Discovery {
    /// A game's discovery on the local network: requests go to the IPv4
    /// broadcast address and to this computer.
    pub fn for_game(game: &str) -> Self {
        let at = |ip| SocketAddr::V4(SocketAddrV4::new(ip, DISCOVERY_PORT));
        Self {
            key: game_key(game),
            port: Some(DISCOVERY_PORT),
            targets: vec![at(Ipv4Addr::BROADCAST), at(Ipv4Addr::LOCALHOST)],
        }
    }

    /// Announces on `port` (0 lets the system choose) and searches only
    /// `targets`, as tests on loopback do.
    pub fn with_targets(game: &str, port: u16, targets: Vec<SocketAddr>) -> Self {
        Self {
            key: game_key(game),
            port: Some(port),
            targets,
        }
    }
}

/// A game's key: FNV-1a of its name, the same in every copy of a game and
/// on every platform.
pub fn game_key(game: &str) -> u64 {
    game.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) protocol: u32,
    pub(super) key: u64,
    pub(super) search: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Answer {
    pub(super) protocol: u32,
    pub(super) key: u64,
    pub(super) search: u32,
    /// A number the host picked, so a host heard on two addresses, such as
    /// loopback and the local network, is reported once.
    pub(super) host: u32,
    pub(super) port: u16,
    pub(super) peers: u8,
    pub(super) max_peers: u8,
    pub(super) name: String,
}

fn header(kind: u8, protocol: u32, key: u64, search: u32, bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(&MAGIC);
    bytes.push(kind);
    bytes.extend_from_slice(&protocol.to_be_bytes());
    bytes.extend_from_slice(&key.to_be_bytes());
    bytes.extend_from_slice(&search.to_be_bytes());
}

/// The kind, protocol, key and search number of a datagram of `kind`.
fn read_header(bytes: &[u8], kind: u8) -> Option<(u32, u64, u32)> {
    let (head, _) = bytes.split_first_chunk::<HEADER_BYTES>()?;
    if head[..4] != MAGIC || head[4] != kind {
        return None;
    }
    let protocol = u32::from_be_bytes(head[5..9].try_into().ok()?);
    let key = u64::from_be_bytes(head[9..17].try_into().ok()?);
    let search = u32::from_be_bytes(head[17..21].try_into().ok()?);
    Some((protocol, key, search))
}

pub(super) fn encode_request(request: &Request) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(REQUEST_BYTES);
    header(
        REQUEST,
        request.protocol,
        request.key,
        request.search,
        &mut bytes,
    );
    bytes.resize(REQUEST_BYTES, 0);
    bytes
}

/// A request of exactly [`REQUEST_BYTES`]; the padding is not read, so a
/// later version may use it.
pub(super) fn decode_request(bytes: &[u8]) -> Option<Request> {
    if bytes.len() != REQUEST_BYTES {
        return None;
    }
    let (protocol, key, search) = read_header(bytes, REQUEST)?;
    Some(Request {
        protocol,
        key,
        search,
    })
}

/// `None` for counts or a name outside the limits.
pub(super) fn encode_answer(answer: &Answer) -> Option<Vec<u8>> {
    check_announce_name(&answer.name).ok()?;
    if answer.port == 0 || answer.peers == 0 || answer.peers > answer.max_peers {
        return None;
    }
    let mut bytes = Vec::with_capacity(ANSWER_FIXED_BYTES + answer.name.len());
    header(
        ANSWER,
        answer.protocol,
        answer.key,
        answer.search,
        &mut bytes,
    );
    bytes.extend_from_slice(&answer.host.to_be_bytes());
    bytes.extend_from_slice(&answer.port.to_be_bytes());
    bytes.push(answer.peers);
    bytes.push(answer.max_peers);
    bytes.push(answer.name.len() as u8);
    bytes.extend_from_slice(answer.name.as_bytes());
    Some(bytes)
}

pub(super) fn decode_answer(bytes: &[u8]) -> Option<Answer> {
    if !(ANSWER_FIXED_BYTES + 1..=MAX_ANSWER_BYTES).contains(&bytes.len()) {
        return None;
    }
    let (protocol, key, search) = read_header(bytes, ANSWER)?;
    let fixed = &bytes[HEADER_BYTES..ANSWER_FIXED_BYTES];
    let host = u32::from_be_bytes([fixed[0], fixed[1], fixed[2], fixed[3]]);
    let port = u16::from_be_bytes([fixed[4], fixed[5]]);
    let (peers, max_peers, length) = (fixed[6], fixed[7], usize::from(fixed[8]));
    if port == 0 || peers == 0 || peers > max_peers || bytes.len() != ANSWER_FIXED_BYTES + length {
        return None;
    }
    let name = std::str::from_utf8(&bytes[ANSWER_FIXED_BYTES..]).ok()?;
    check_announce_name(name).ok()?;
    Some(Answer {
        protocol,
        key,
        search,
        host,
        port,
        peers,
        max_peers,
        name: name.to_owned(),
    })
}

/// A number no other game is likely to pick.
fn random(now: Instant) -> u32 {
    RandomState::new().hash_one(now) as u32
}

/// A hosting game's answers to searches.
pub(super) struct Announcer {
    socket: UdpSocket,
    pub(super) name: String,
    /// This host's number in its answers.
    host: u32,
    /// A host on loopback answers only this computer.
    loopback_only: bool,
    window: Instant,
    answered: u32,
    warned: Option<Instant>,
}

/// What [`Announcer::answer`] makes of one datagram.
#[derive(Debug, PartialEq)]
pub(super) enum Reply {
    Send(Vec<u8>),
    /// Another game, another protocol, a stranger to a loopback host, or
    /// past the rate limit.
    Ignore,
    /// Not a request at all.
    Bad,
}

impl Announcer {
    /// Binds the discovery port on loopback for a loopback host, or on
    /// every IPv4 interface.
    pub(super) fn bind(loopback_only: bool, port: u16, name: String) -> io::Result<Self> {
        let ip = if loopback_only {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let socket = UdpSocket::bind((ip, port))?;
        socket.set_nonblocking(true)?;
        let now = Instant::now();
        Ok(Self {
            socket,
            name,
            host: random(now),
            loopback_only,
            window: now,
            answered: 0,
            warned: None,
        })
    }

    pub(super) fn port(&self) -> Option<u16> {
        self.socket.local_addr().ok().map(|addr| addr.port())
    }

    /// The answer to one datagram from `from`, counted against the rate
    /// limit when it is sent.
    pub(super) fn answer(
        &mut self,
        bytes: &[u8],
        from: SocketAddr,
        key: u64,
        tcp_port: u16,
        peers: usize,
        now: Instant,
    ) -> Reply {
        let Some(request) = decode_request(bytes) else {
            return Reply::Bad;
        };
        if (self.loopback_only && !from.ip().is_loopback())
            || request.protocol != PROTOCOL
            || request.key != key
        {
            return Reply::Ignore;
        }
        if now.duration_since(self.window) >= Duration::from_secs(1) {
            self.window = now;
            self.answered = 0;
        }
        if self.answered >= MAX_ANSWERS_PER_SECOND {
            return Reply::Ignore;
        }
        let answer = Answer {
            protocol: PROTOCOL,
            key,
            search: request.search,
            host: self.host,
            port: tcp_port,
            peers: peers.clamp(1, MAX_PEERS) as u8,
            max_peers: MAX_PEERS as u8,
            name: self.name.clone(),
        };
        match encode_answer(&answer) {
            Some(bytes) => {
                self.answered += 1;
                Reply::Send(bytes)
            }
            None => Reply::Ignore,
        }
    }

    /// Answers the requests that have arrived, a bounded number per poll.
    fn poll(&mut self, key: u64, tcp_port: u16, peers: usize, events: &mut Events) {
        let mut buffer = [0; REQUEST_BYTES + 1];
        let mut bad = false;
        for _ in 0..MAX_READS_PER_POLL {
            let (length, from) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                // Would block, or an error a datagram socket can carry on
                // after; nothing more to read this poll.
                Err(_) => break,
            };
            let now = Instant::now();
            match self.answer(&buffer[..length], from, key, tcp_port, peers, now) {
                Reply::Send(answer) => {
                    let _ = self.socket.send_to(&answer, from);
                }
                Reply::Ignore => {}
                Reply::Bad => bad = true,
            }
        }
        if bad
            && self
                .warned
                .is_none_or(|at| at.elapsed() >= WARNING_INTERVAL)
        {
            self.warned = Some(Instant::now());
            events.push(NetEvent::Warning(
                "Ignored network search datagrams this game does not understand".into(),
            ));
        }
    }
}

/// A search under way.
pub(super) struct Search {
    socket: UdpSocket,
    request: Vec<u8>,
    number: u32,
    key: u64,
    targets: Vec<SocketAddr>,
    sent: u32,
    next_send: Instant,
    deadline: Instant,
    /// Hosts already reported, by number and TCP port.
    found: BTreeSet<(u32, u16)>,
    warned: bool,
}

impl Search {
    fn start(discovery: &Discovery, duration: Duration, now: Instant) -> io::Result<Self> {
        // A search that only asks this computer never leaves it.
        let local = discovery
            .targets
            .iter()
            .all(|target| target.ip().is_loopback());
        let ip = if local {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let socket = UdpSocket::bind((ip, 0))?;
        socket.set_nonblocking(true)?;
        if !local {
            socket.set_broadcast(true)?;
        }
        // A fresh number, so answers to an earlier search are not counted.
        let number = random(now);
        Ok(Self {
            socket,
            request: encode_request(&Request {
                protocol: PROTOCOL,
                key: discovery.key,
                search: number,
            }),
            number,
            key: discovery.key,
            targets: discovery.targets.clone(),
            sent: 0,
            next_send: now,
            deadline: now + duration,
            found: BTreeSet::new(),
            warned: false,
        })
    }

    /// Sends when a send is due, reads answers, and says whether the
    /// search is over.
    fn poll(&mut self, events: &mut Events, now: Instant) -> bool {
        if self.sent < SEARCH_SENDS && now >= self.next_send {
            self.sent += 1;
            self.next_send = now + SEND_INTERVAL;
            let mut failure = None;
            let mut delivered = self.targets.is_empty();
            for target in &self.targets {
                match self.socket.send_to(&self.request, target) {
                    Ok(_) => delivered = true,
                    Err(error) => failure = Some(error),
                }
            }
            if let (false, Some(error)) = (delivered, failure) {
                self.warn(events, format!("Could not send a network search: {error}"));
            }
        }
        let mut buffer = [0; MAX_ANSWER_BYTES + 1];
        let mut bad = false;
        for _ in 0..MAX_READS_PER_POLL {
            if events.full() || self.found.len() >= MAX_SEARCH_RESULTS {
                break;
            }
            let (length, from) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let Some(answer) = decode_answer(&buffer[..length]) else {
                bad = true;
                continue;
            };
            if answer.protocol != PROTOCOL || answer.key != self.key || answer.search != self.number
            {
                continue;
            }
            if self.found.insert((answer.host, answer.port)) {
                events.push(NetEvent::Found {
                    address: from.ip().to_string(),
                    port: answer.port,
                    name: answer.name,
                    peers: u32::from(answer.peers),
                    max_peers: u32::from(answer.max_peers),
                });
            }
        }
        if bad {
            self.warn(
                events,
                "Ignored network search answers this game does not understand".into(),
            );
        }
        now >= self.deadline || self.found.len() >= MAX_SEARCH_RESULTS
    }

    /// One warning per search.
    fn warn(&mut self, events: &mut Events, warning: String) {
        if !self.warned {
            self.warned = true;
            events.push(NetEvent::Warning(warning));
        }
    }
}

impl super::NetDriver {
    /// Starts answering searches with `name`, renames, or with `None`
    /// stops. Only a host announces.
    pub(super) fn announce(&mut self, name: Option<String>) {
        let super::Role::Host(host) = &mut self.role else {
            return;
        };
        let Some(name) = name else {
            host.announcer = None;
            return;
        };
        if check_announce_name(&name).is_err() {
            return;
        }
        if let Some(announcer) = &mut host.announcer {
            announcer.name = name;
            return;
        }
        let loopback_only = host
            .listener
            .local_addr()
            .is_ok_and(|addr| addr.ip().is_loopback());
        let Some(port) = self.discovery.port else {
            return;
        };
        match Announcer::bind(loopback_only, port, name) {
            Ok(announcer) => host.announcer = Some(announcer),
            Err(error) => {
                let shared = if error.kind() == io::ErrorKind::AddrInUse {
                    " Only one game on a computer can announce at a time."
                } else {
                    ""
                };
                self.events.push(NetEvent::Warning(format!(
                    "Could not announce this game on UDP port {port}: {error}.{shared}"
                )));
            }
        }
    }

    /// Starts a search, ending any under way.
    pub(super) fn search(&mut self, duration: Duration) {
        if self.discovery.port.is_none() {
            self.events.push(NetEvent::SearchDone);
            return;
        }
        match Search::start(&self.discovery, duration, Instant::now()) {
            Ok(search) => self.search = Some(search),
            Err(error) => {
                self.search = None;
                self.events.push(NetEvent::Warning(format!(
                    "Could not search for games on the local network: {error}"
                )));
                self.events.push(NetEvent::SearchDone);
            }
        }
    }

    /// Answers searches while announcing and moves a search along.
    pub(super) fn poll_discovery(&mut self) {
        if let super::Role::Host(host) = &mut self.role {
            answer_searches(host, self.discovery.key, &mut self.events);
        }
        if let Some(search) = &mut self.search {
            if search.poll(&mut self.events, Instant::now()) {
                self.search = None;
                self.events.push(NetEvent::SearchDone);
            }
        }
    }

    /// The UDP port this host answers searches on, while it announces.
    pub fn announce_port(&self) -> Option<u16> {
        match &self.role {
            super::Role::Host(host) => host.announcer.as_ref()?.port(),
            _ => None,
        }
    }
}

fn answer_searches(host: &mut Hosting, key: u64, events: &mut Events) {
    let Some(announcer) = &mut host.announcer else {
        return;
    };
    let Ok(addr) = host.listener.local_addr() else {
        return;
    };
    announcer.poll(key, addr.port(), host.peers.len() + 1, events);
}
