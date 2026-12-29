//! The second path: Net Sync's poses and Animators, and messages sent with
//! `unreliable`, as UDP datagrams on the host's own port number. A lost
//! datagram holds up nothing behind it, unlike a lost TCP packet. Everything
//! else, and all of it for a game this path does not reach, stays on TCP.
//!
//! **Opening it.** With the first frame that could use it, the host sends a
//! game a 128-bit key over TCP (`Wire::Fast`). The game then sends *probes*
//! from a port of its own to the host's. The host answers each valid one
//! with a *reply* of the same length that carries a number the game cannot
//! guess, and sends nothing else to an address until a probe brings that
//! number back. The game uses the path once a reply arrives. Probes go on
//! twice a second; [`PATH_TIMEOUT`] without one, or without a reply, and
//! that side is back on TCP until they get through again.
//!
//! **What a datagram must pass.** At most [`MAX_DATAGRAM`] bytes, this
//! protocol's version, a key the host gave out (compared without an early
//! exit), the IP address of that game's TCP connection, for poses the very
//! address that proved itself, and a number newer than the last one taken.
//! Then the scene load it was sent in, and the checks a TCP frame gets:
//! form, finite numbers, names, control of the object. Anything else is
//! dropped without an answer, and drops nobody.
//!
//! **What must arrive.** The last pose of an object goes by TCP as well,
//! [`SETTLE_QUIET`] after nothing newer was sent, and at least every
//! [`SETTLE_LONGEST`] while it keeps moving. An Animator's state changes,
//! triggers and Booleans always go by TCP; its clocks and numbers use the
//! fast path and settle the same way.
use super::*;
use std::net::{IpAddr, UdpSocket};

/// The most one datagram holds, which every ordinary network carries whole.
pub(super) const MAX_DATAGRAM: usize = 1200;
/// First byte, protocol, kind, key and number.
const HEAD: usize = 3 + 16 + 4;
/// A probe or a reply: the head and the host's number.
const PROBE_BYTES: usize = HEAD + 8;
/// The head and the scene load, before a frame's JSON.
const DATA_HEAD: usize = HEAD + 4;
const MAX_BODY: usize = MAX_DATAGRAM - DATA_HEAD;
const MAGIC: u8 = 0xD7;
const PROBE: u8 = 0;
const REPLY: u8 = 1;
const DATA: u8 = 2;
/// Datagrams, or errors, taken from the socket in one poll.
const MAX_PER_POLL: usize = 1024;
/// Between probes while the path is opening, open, and after
/// [`EAGER_PROBES`] without a reply.
const PROBE_OPENING: Duration = Duration::from_millis(250);
const PROBE_OPEN: Duration = Duration::from_millis(500);
const PROBE_CLOSED: Duration = Duration::from_secs(2);
const EAGER_PROBES: u32 = 20;
/// A side that hears nothing on the path for this long is back on TCP.
pub const PATH_TIMEOUT: Duration = Duration::from_secs(3);
/// How long after the last update of an object it is sent by TCP as well.
const SETTLE_QUIET: Duration = Duration::from_millis(250);
/// The longest an object that keeps changing goes without that.
const SETTLE_LONGEST: Duration = Duration::from_secs(1);
/// Loss is measured over this many reports, one a second.
const LOSS_REPORTS: usize = 5;

/// A key as it travels in `Wire::Fast`: 32 hexadecimal digits. Its `Debug`
/// does not say them, so that no log can.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Key(String);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key")
    }
}

impl Key {
    fn of(token: &[u8; 16]) -> Self {
        Self(token.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    fn token(&self) -> Option<[u8; 16]> {
        let digits = self.0.as_bytes();
        if digits.len() != 32 {
            return None;
        }
        let mut token = [0; 16];
        for (byte, pair) in token.iter_mut().zip(digits.as_chunks::<2>().0) {
            let digit = |c: u8| char::from(c).to_digit(16);
            *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
        }
        Some(token)
    }
}

/// Whether two keys are the same, in a time that does not depend on where
/// they differ.
fn same_key(a: &[u8; 16], b: &[u8; 16]) -> bool {
    let differs = a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b));
    std::hint::black_box(differs) == 0
}

/// Whether number `a` comes after `b`, as they wrap around.
fn newer(a: u32, b: u32) -> bool {
    a.wrapping_sub(b).cast_signed() > 0
}

struct Datagram<'a> {
    kind: u8,
    key: &'a [u8; 16],
    number: u32,
    rest: &'a [u8],
}

fn parse(bytes: &[u8]) -> Option<Datagram<'_>> {
    if bytes.len() > MAX_DATAGRAM || bytes.len() < HEAD {
        return None;
    }
    if bytes[0] != MAGIC || u32::from(bytes[1]) != PROTOCOL {
        return None;
    }
    let (kind, rest) = (bytes[2], &bytes[3..]);
    let (key, rest) = rest.split_first_chunk::<16>()?;
    let (number, rest) = rest.split_first_chunk::<4>()?;
    let sized = match kind {
        PROBE | REPLY => bytes.len() == PROBE_BYTES,
        DATA => bytes.len() > DATA_HEAD,
        _ => false,
    };
    sized.then_some(Datagram {
        kind,
        key,
        number: u32::from_be_bytes(*number),
        rest,
    })
}

/// What reading a socket brought.
#[derive(Debug, PartialEq)]
enum Arrived<T> {
    Datagram(T),
    /// An error about one datagram: Windows reports one that is too long,
    /// and an earlier one that reached a closed port, this way.
    Nothing,
    /// Nothing waits.
    Empty,
}

fn arrived<T>(result: io::Result<T>) -> Arrived<T> {
    match result {
        Ok(got) => Arrived::Datagram(got),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Arrived::Empty,
        Err(_) => Arrived::Nothing,
    }
}

/// One game's side of the path to another.
pub(super) struct Link {
    key: [u8; 16],
    /// The other game's IP address, from its TCP connection.
    ip: IpAddr,
    /// On the host, where that game's probes come from.
    at: Option<SocketAddr>,
    /// The host's number: on the host what a probe must bring back, in the
    /// other game what the last reply said, 0 before one.
    challenge: u64,
    /// Whether this side sends its updates here.
    open: bool,
    sent: u32,
    /// The newest number taken.
    taken: Option<u32>,
    heard: Instant,
    next_probe: Instant,
    /// Probes since the last reply.
    unanswered: u32,
    hold: Option<conditions::DatagramHold>,
    /// Bytes sent and received since the driver last took them.
    pub(super) bytes_sent: u64,
    pub(super) bytes_received: u64,
    /// Datagrams received, and the newest number, since the last report.
    received: u32,
    reported: Option<u32>,
    /// Received and expected, in the last reports.
    reports: VecDeque<(u32, u32)>,
    /// A test has pulled the cable.
    #[cfg(test)]
    pub(super) cut: bool,
}

impl Link {
    fn new(
        key: [u8; 16],
        ip: IpAddr,
        now: Instant,
        hold: Option<conditions::DatagramHold>,
    ) -> Self {
        Self {
            key,
            ip: ip.to_canonical(),
            at: None,
            challenge: 0,
            open: false,
            sent: 0,
            taken: None,
            heard: now,
            next_probe: now,
            unanswered: 0,
            hold,
            bytes_sent: 0,
            bytes_received: 0,
            received: 0,
            reported: None,
            reports: VecDeque::new(),
            #[cfg(test)]
            cut: false,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a datagram numbered so is newer than any before it. The loss
    /// it shows is counted either way.
    fn take(&mut self, number: u32) -> bool {
        if self.taken != Some(number) {
            self.received += 1;
        }
        let new = self.taken.is_none_or(|taken| newer(number, taken));
        if new {
            self.taken = Some(number);
            self.reported.get_or_insert(number.wrapping_sub(1));
        }
        new
    }

    /// The share of datagrams that did not arrive over the last few
    /// reports, of which this is one.
    pub(super) fn loss(&mut self) -> Option<f64> {
        let (taken, reported) = (self.taken?, self.reported?);
        let expected = taken.wrapping_sub(reported);
        self.reported = Some(taken);
        let received = std::mem::take(&mut self.received);
        self.reports.push_back((received, expected));
        if self.reports.len() > LOSS_REPORTS {
            self.reports.pop_front();
        }
        let sum = |of: fn(&(u32, u32)) -> u32| self.reports.iter().map(of).sum::<u32>();
        let (received, expected) = (sum(|r| r.0), sum(|r| r.1));
        (expected > 0).then(|| (1.0 - f64::from(received) / f64::from(expected)).max(0.0))
    }

    fn send(&mut self, socket: &UdpSocket, now: Instant, kind: u8, parts: [&[u8]; 2]) {
        self.sent = self.sent.wrapping_add(1);
        let mut bytes = Vec::with_capacity(HEAD + parts[0].len() + parts[1].len());
        bytes.extend([MAGIC, PROTOCOL as u8, kind]);
        bytes.extend(self.key);
        bytes.extend(self.sent.to_be_bytes());
        bytes.extend(parts[0]);
        bytes.extend(parts[1]);
        match &mut self.hold {
            Some(hold) => hold.push(now, bytes),
            None => self.transmit(socket, &bytes),
        }
    }

    /// One that cannot be sent is lost, as any datagram may be.
    fn transmit(&mut self, socket: &UdpSocket, bytes: &[u8]) {
        #[cfg(test)]
        if self.cut {
            return;
        }
        let sent = match self.at {
            Some(at) => socket.send_to(bytes, at),
            None => socket.send(bytes),
        };
        self.bytes_sent += sent.unwrap_or(0) as u64;
    }

    /// Sends what test conditions held until now.
    fn release(&mut self, socket: &UdpSocket, now: Instant) {
        while let Some(bytes) = self.hold.as_mut().and_then(|hold| hold.due(now)) {
            self.transmit(socket, &bytes);
        }
    }

    fn data(&mut self, socket: &UdpSocket, now: Instant, generation: u32, bodies: &[Vec<u8>]) {
        for body in bodies {
            self.send(socket, now, DATA, [&generation.to_be_bytes(), body]);
        }
    }
}

/// An update some game was sent by the fast path, until it goes by TCP too.
struct Unsettled<T> {
    from: Option<u32>,
    tick: u64,
    pose: T,
    /// When it was last updated, and the first update not yet settled.
    last: Instant,
    since: Option<Instant>,
}

impl<T> Unsettled<T> {
    fn due(&self, now: Instant) -> bool {
        let past = |since: Instant, wait| now.saturating_duration_since(since) >= wait;
        self.since
            .is_some_and(|since| past(self.last, SETTLE_QUIET) || past(since, SETTLE_LONGEST))
    }
}

/// The latest update of each object that went by the fast path.
#[derive(Default)]
pub(super) struct Settling {
    poses: BTreeMap<String, Unsettled<SyncPose>>,
    anims: BTreeMap<String, Unsettled<AnimPose>>,
}

impl Settling {
    pub(super) fn clear(&mut self) {
        self.poses.clear();
        self.anims.clear();
    }

    pub(super) fn forget(&mut self, object: &str) {
        self.poses.remove(object);
        self.anims.remove(object);
    }

    fn note_poses(&mut self, from: Option<u32>, tick: u64, poses: &[SyncPose], now: Instant) {
        for pose in poses {
            let before = self.poses.get(&pose.object);
            let since = match before {
                // Sent again as it was, and it has arrived.
                Some(before)
                    if before.since.is_none() && before.from == from && before.pose == *pose =>
                {
                    None
                }
                Some(before) => before.since.or(Some(now)),
                None => Some(now),
            };
            let entry = Unsettled {
                from,
                tick,
                pose: pose.clone(),
                last: now,
                since,
            };
            self.poses.insert(pose.object.clone(), entry);
        }
    }

    /// Notes Animators that are about to be sent, and splits them into those
    /// that may be lost on the way and those that may not.
    fn note_anims(
        &mut self,
        from: Option<u32>,
        tick: u64,
        poses: &[AnimPose],
        now: Instant,
    ) -> (Vec<AnimPose>, Vec<AnimPose>) {
        let blending = |pose: &AnimPose| pose.blend.map(|(from, _, _, length)| (from, length));
        let numbers = |pose: &AnimPose| {
            let mut values = pose.params.iter();
            values.all(|(_, value)| matches!(value, AnimValue::Number(_)))
        };
        poses.iter().cloned().partition(|pose| {
            let before = self.anims.get(&pose.object).filter(|b| b.from == from);
            let small = !pose.full
                && pose.triggers.is_empty()
                && numbers(pose)
                && before.is_some_and(|before| {
                    before.pose.state == pose.state
                        && before.pose.speed == pose.speed
                        && blending(&before.pose) == blending(pose)
                })
                && body(&anim_wire(from, tick, std::slice::from_ref(pose))).is_some();
            // The numbers that changed since it last settled.
            let mut params: BTreeMap<u16, AnimValue> = before
                .filter(|before| before.since.is_some())
                .map(|before| before.pose.params.iter().copied().collect())
                .unwrap_or_default();
            let unsettled = before.and_then(|before| before.since);
            for (index, value) in &pose.params {
                if small {
                    params.insert(*index, *value);
                } else {
                    params.remove(index);
                }
            }
            let mut kept = pose.clone();
            kept.params = params.into_iter().collect();
            kept.triggers = Vec::new();
            kept.full = false;
            let entry = Unsettled {
                from,
                tick,
                pose: kept,
                last: now,
                since: unsettled.or(small.then_some(now)),
            };
            self.anims.insert(pose.object.clone(), entry);
            small
        })
    }

    /// Frames for the updates `which` picks, marked settled if `settle`.
    fn frames(
        &mut self,
        which: impl Fn(Option<Instant>, bool) -> bool,
        now: Instant,
        settle: bool,
    ) -> Vec<Wire> {
        type Group<T> = BTreeMap<(Option<u32>, u64), Vec<T>>;
        let (mut poses, mut anims) = (Group::new(), Group::new());
        for entry in self.poses.values_mut() {
            if which(entry.since, entry.due(now)) {
                let group: &mut Vec<_> = poses.entry((entry.from, entry.tick)).or_default();
                group.push(entry.pose.clone());
                entry.since = entry.since.filter(|_| !settle);
            }
        }
        for entry in self.anims.values_mut() {
            if which(entry.since, entry.due(now)) {
                let group: &mut Vec<_> = anims.entry((entry.from, entry.tick)).or_default();
                group.push(entry.pose.clone());
                entry.since = entry.since.filter(|_| !settle);
            }
        }
        // At most 128 poses, or 6 Animators of under 8 KB, fit any frame.
        let poses = poses.iter().flat_map(|((from, tick), poses)| {
            poses.chunks(128).map(|some| sync_wire(*from, *tick, some))
        });
        let anims = anims.iter().flat_map(|((from, tick), anims)| {
            anims.chunks(6).map(|some| anim_wire(*from, *tick, some))
        });
        poses.chain(anims).collect()
    }

    fn due(&mut self, now: Instant) -> Vec<Wire> {
        self.frames(|_, due| due, now, true)
    }

    /// Everything that may have been lost, for a game back on TCP.
    fn unsettled(&mut self, now: Instant) -> Vec<Wire> {
        self.frames(|since, _| since.is_some(), now, false)
    }
}

/// A frame's JSON if it fits one datagram.
fn body(wire: &Wire) -> Option<Vec<u8>> {
    let body = serde_json::to_vec(wire).ok()?;
    (body.len() <= MAX_BODY).then_some(body)
}

/// Bodies for `items`, whole items each, as full as they go. An item that
/// fits none by itself is left out: the callers send those by TCP.
fn bodies<T>(items: &[T], wire: impl Fn(&[T]) -> Wire) -> Vec<Vec<u8>> {
    let size = |items: &[T]| serde_json::to_vec(&wire(items)).map_or(usize::MAX, |b| b.len());
    let mut bodies = Vec::new();
    let empty = size(&[]);
    let (mut start, mut total) = (0, empty);
    for (index, item) in items.iter().enumerate() {
        // Two commas at most join it to what is there.
        let own = size(std::slice::from_ref(item)).saturating_sub(empty) + 2;
        if total.saturating_add(own) > MAX_BODY && index > start {
            bodies.extend(body(&wire(&items[start..index])));
            (start, total) = (index, empty);
        }
        total = total.saturating_add(own);
    }
    if start < items.len() {
        bodies.extend(body(&wire(&items[start..])));
    }
    bodies
}

/// The host's socket, on the TCP listener's own address and port. Without
/// one, as when another program has the port, every game stays on TCP.
pub(super) fn listen(listener: &TcpListener) -> Option<Arc<UdpSocket>> {
    let socket = UdpSocket::bind(listener.local_addr().ok()?).ok()?;
    socket.set_nonblocking(true).ok()?;
    Some(Arc::new(socket))
}

impl Hosting {
    fn any_open(&self) -> bool {
        self.peers.iter().any(|peer| peer.is_open())
    }
}

impl Peer {
    pub(super) fn is_open(&self) -> bool {
        self.fast.as_ref().is_some_and(Link::is_open)
    }
}

/// An update on its way out or through the host.
pub(super) enum Update<'a> {
    Sync(u64, &'a [SyncPose]),
    Anim(u64, &'a [AnimPose]),
}

impl Update<'_> {
    fn wire(&self, from: Option<u32>) -> Wire {
        match self {
            Self::Sync(tick, poses) => sync_wire(from, *tick, poses),
            Self::Anim(tick, poses) => anim_wire(from, *tick, poses),
        }
    }

    /// Bodies without what is hidden.
    fn bodies(&self, from: Option<u32>, hidden: &Hidden) -> Vec<Vec<u8>> {
        fn seen<T: Clone>(items: &[T], hidden: &Hidden, id: impl Fn(&T) -> &String) -> Vec<T> {
            let seen = items.iter().filter(|item| !hidden.contains_key(id(item)));
            seen.cloned().collect()
        }
        match self {
            Self::Sync(tick, poses) => bodies(&seen(poses, hidden, |p| &p.object), |some| {
                sync_wire(from, *tick, some)
            }),
            Self::Anim(tick, poses) => bodies(&seen(poses, hidden, |p| &p.object), |some| {
                anim_wire(from, *tick, some)
            }),
        }
    }

    fn touches(&self, hidden: &Hidden) -> bool {
        !hidden.is_empty()
            && match self {
                Self::Sync(_, poses) => poses.iter().any(|p| hidden.contains_key(&p.object)),
                Self::Anim(_, poses) => poses.iter().any(|p| hidden.contains_key(&p.object)),
            }
    }
}

impl NetDriver {
    /// The hold for the fast path of the connection numbered `stream`.
    fn datagram_hold(&self, stream: u32) -> Option<conditions::DatagramHold> {
        self.conditions
            .map(|conditions| conditions::DatagramHold::new(conditions, stream.into()))
    }

    /// Gives every game that has none a key, now that there is something
    /// for the fast path. One that is still loading its first scene gets it
    /// with a later update.
    fn offer(&mut self, host: &mut Hosting, now: Instant) {
        if host.socket.is_none() {
            return;
        }
        let without = host.peers.iter().filter(|peer| peer.fast.is_none());
        let ids: Vec<u32> = without
            .map(|peer| peer.id)
            .filter(|id| !host.admitting.contains(id))
            .collect();
        for id in ids {
            let Some(key) = rot_behavior::net::random_key() else {
                host.socket = None;
                return;
            };
            let hold = self.datagram_hold(id);
            let Some(peer) = host.peers.iter_mut().find(|peer| peer.id == id) else {
                continue;
            };
            let Ok(address) = peer.conn.stream.peer_addr() else {
                continue;
            };
            peer.fast = Some(Link::new(key, address.ip(), now, hold));
            let wire = Wire::Fast { key: Key::of(&key) };
            if peer
                .conn
                .queue(&frame(&wire).expect("small frame"))
                .is_err()
            {
                drop_peer(host, &mut self.events, id);
            }
        }
    }

    /// The host sends `from`'s update to every other game, each by the path
    /// it has open.
    pub(super) fn spread(&mut self, host: &mut Hosting, from: u32, update: &Update<'_>) {
        let now = self.clock.now();
        self.offer(host, now);
        let route = Some((from, None));
        let whole = update.wire(Some(from));
        if !host.any_open() {
            host.settling.clear();
            broadcast(host, &mut self.events, &whole, route);
            return;
        }
        broadcast_to(host, &mut self.events, &whole, route, |peer| {
            !peer.is_open()
        });
        match update {
            Update::Sync(tick, poses) => {
                host.settling.note_poses(Some(from), *tick, poses, now);
                self.spread_fast(host, from, update, now);
            }
            Update::Anim(tick, poses) => {
                let (fast, sure) = host.settling.note_anims(Some(from), *tick, poses, now);
                if !sure.is_empty() {
                    let wire = anim_wire(Some(from), *tick, &sure);
                    broadcast_to(host, &mut self.events, &wire, route, Peer::is_open);
                }
                if !fast.is_empty() {
                    self.spread_fast(host, from, &Update::Anim(*tick, &fast), now);
                }
            }
        }
    }

    fn spread_fast(&mut self, host: &mut Hosting, from: u32, update: &Update<'_>, now: Instant) {
        let Some(socket) = host.socket.clone() else {
            return;
        };
        let generation = self.load.generation;
        let mut shared = None;
        for peer in &mut host.peers {
            if peer.id == from || host.admitting.contains(&peer.id) || !peer.is_open() {
                continue;
            }
            let own;
            let bodies: &[Vec<u8>] = if update.touches(&peer.hidden) {
                own = update.bodies(Some(from), &peer.hidden);
                &own
            } else {
                shared.get_or_insert_with(|| update.bodies(Some(from), &Hidden::new()))
            };
            if let Some(link) = &mut peer.fast {
                link.data(&socket, now, generation, bodies);
            }
        }
    }

    /// The host sends or passes on a message that may be lost.
    pub(super) fn spread_message(
        &mut self,
        host: &mut Hosting,
        wire: &Wire,
        route: (u32, Option<u32>),
    ) {
        let now = self.clock.now();
        self.offer(host, now);
        let Some((body, socket)) = body(wire).zip(host.socket.clone()) else {
            broadcast(host, &mut self.events, wire, Some(route));
            return;
        };
        broadcast_to(host, &mut self.events, wire, Some(route), |peer| {
            !peer.is_open()
        });
        let (from, to) = route;
        for peer in &mut host.peers {
            let named = peer.id != from && to.is_none_or(|to| to == peer.id);
            if !named || host.admitting.contains(&peer.id) || !peer.is_open() {
                continue;
            }
            if let Some(link) = &mut peer.fast {
                link.data(
                    &socket,
                    now,
                    self.load.generation,
                    std::slice::from_ref(&body),
                );
            }
        }
    }

    /// A client's update for the host, by the path that is open.
    pub(super) fn update_host(&mut self, update: &Update<'_>) {
        if self.load.loading() {
            return;
        }
        let (now, generation) = (self.clock.now(), self.load.generation);
        let Role::Client(client) = &mut self.role else {
            return;
        };
        let Some((socket, link)) = client.fast.as_mut().filter(|(_, link)| link.open) else {
            client.settling.clear();
            self.send_to_host(&update.wire(None));
            return;
        };
        let none = Hidden::new();
        match update {
            Update::Sync(tick, poses) => {
                client.settling.note_poses(None, *tick, poses, now);
                link.data(socket, now, generation, &update.bodies(None, &none));
            }
            Update::Anim(tick, poses) => {
                let (fast, sure) = client.settling.note_anims(None, *tick, poses, now);
                if !fast.is_empty() {
                    let fast = Update::Anim(*tick, &fast).bodies(None, &none);
                    link.data(socket, now, generation, &fast);
                }
                if !sure.is_empty() {
                    self.send_to_host(&anim_wire(None, *tick, &sure));
                }
            }
        }
    }

    /// A client's message that may be lost.
    pub(super) fn message_host(&mut self, wire: &Wire) {
        let (now, generation) = (self.clock.now(), self.load.generation);
        let loading = self.load.loading();
        if let Role::Client(client) = &mut self.role {
            let open = client
                .fast
                .as_mut()
                .filter(|(_, link)| link.open && !loading);
            if let Some(((socket, link), body)) = open.zip(body(wire)) {
                link.data(socket, now, generation, &[body]);
                return;
            }
        }
        self.send_to_host(wire);
    }

    /// Reads the host's socket. What arrives while this game is paused, or
    /// past a tick's worth, is passed on but not kept for its scripts.
    pub(super) fn read_fast_peers(&mut self, host: &mut Hosting, now: Instant) {
        let Some(socket) = host.socket.clone() else {
            return;
        };
        let mut buffer = [0; MAX_DATAGRAM + 1];
        self.events.lossy = true;
        for _ in 0..MAX_PER_POLL {
            match arrived(socket.recv_from(&mut buffer)) {
                Arrived::Datagram((size, from)) => {
                    self.fast_from_peer(host, &socket, &buffer[..size], from, now);
                }
                Arrived::Nothing => {}
                Arrived::Empty => break,
            }
        }
        self.events.lossy = false;
    }

    /// One datagram on the host's port, from anyone.
    fn fast_from_peer(
        &mut self,
        host: &mut Hosting,
        socket: &UdpSocket,
        bytes: &[u8],
        address: SocketAddr,
        now: Instant,
    ) {
        let Some(datagram) = parse(bytes) else {
            return;
        };
        // Every key is compared, whichever matches.
        let mut whose = None;
        for (index, peer) in host.peers.iter().enumerate() {
            let link = peer.fast.as_ref();
            if link.is_some_and(|link| same_key(&link.key, datagram.key)) {
                whose = Some(index);
            }
        }
        let Some(peer) = whose.map(|index| &mut host.peers[index]) else {
            return;
        };
        let (id, scene) = (peer.id, peer.generation);
        let Some(link) = &mut peer.fast else {
            return;
        };
        #[cfg(test)]
        if link.cut {
            return;
        }
        if address.ip().to_canonical() != link.ip {
            return;
        }
        match datagram.kind {
            PROBE if link.take(datagram.number) => {
                link.bytes_received += bytes.len() as u64;
                let was_open = link.open;
                if link.at != Some(address) {
                    // A new address proves itself first.
                    let Some(key) = rot_behavior::net::random_key() else {
                        return;
                    };
                    let (number, _) = key.split_first_chunk().expect("16 bytes");
                    link.challenge = u64::from_be_bytes(*number).max(1);
                    link.at = Some(address);
                }
                link.heard = now;
                link.open = datagram.rest == link.challenge.to_be_bytes();
                let challenge = link.challenge.to_be_bytes();
                link.send(socket, now, REPLY, [&challenge, &[]]);
                if was_open && !link.open {
                    self.resend(host, id, now);
                }
            }
            DATA if link.at == Some(address) && link.take(datagram.number) => {
                link.bytes_received += bytes.len() as u64;
                let Some((sent_in, body)) = datagram.rest.split_first_chunk::<4>() else {
                    return;
                };
                let current = self.load.generation;
                if u32::from_be_bytes(*sent_in) != current || scene != current {
                    return;
                }
                let size = bytes.len();
                // One that breaks a rule is dropped, and nobody with it: an
                // observer of the traffic can forge datagrams.
                let _ = match serde_json::from_slice(body) {
                    Ok(Wire::Sync {
                        tick,
                        objects,
                        velocities,
                        ..
                    }) => self.peer_sync(host, id, tick, (objects, velocities), size),
                    Ok(Wire::Anim { tick, objects, .. }) => {
                        self.peer_anim(host, id, tick, objects, size)
                    }
                    Ok(Wire::Input { o, k, i }) => {
                        self.peer_input(host, id, (o, k, &i), size);
                        Ok(())
                    }
                    Ok(Wire::Msg {
                        to,
                        name,
                        data,
                        u: true,
                        ..
                    }) => self.peer_message(host, id, to, (name, data, true), size),
                    _ => Ok(()),
                };
            }
            _ => {}
        }
    }

    /// Closes paths that went quiet, and sends what is due by TCP.
    pub(super) fn tend_fast_peers(&mut self, host: &mut Hosting, now: Instant) {
        let mut closed = Vec::new();
        for peer in &mut host.peers {
            if let Some(link) = &mut peer.fast {
                if link.open && now.saturating_duration_since(link.heard) >= PATH_TIMEOUT {
                    link.open = false;
                    closed.push(peer.id);
                }
            }
        }
        for id in closed {
            self.resend(host, id, now);
        }
        for wire in host.settling.due(now) {
            let from = match &wire {
                Wire::Sync { from, .. } | Wire::Anim { from, .. } => from.unwrap_or(HOST_ID),
                _ => HOST_ID,
            };
            let route = Some((from, None));
            broadcast_to(host, &mut self.events, &wire, route, Peer::is_open);
        }
    }

    /// Sends a game that is back on TCP what it may have missed.
    fn resend(&mut self, host: &mut Hosting, to: u32, now: Instant) {
        for wire in host.settling.unsettled(now) {
            let from = match &wire {
                Wire::Sync { from, .. } | Wire::Anim { from, .. } => from.unwrap_or(HOST_ID),
                _ => HOST_ID,
            };
            let route = Some((from, Some(to)));
            broadcast(host, &mut self.events, &wire, route);
        }
    }

    /// The host gave this game a key. A socket that cannot be had leaves
    /// the game on TCP.
    pub(super) fn open_fast(
        &mut self,
        client: &mut Joined,
        key: &Key,
        now: Instant,
    ) -> Result<(), Closed> {
        let key = key.token().ok_or(Closed::Bad)?;
        if client.fast.is_some() {
            return Err(Closed::Bad);
        }
        let stream = &client.conn.stream;
        let socket = || {
            let (own, host) = (stream.local_addr()?, stream.peer_addr()?);
            let socket = UdpSocket::bind((own.ip(), 0))?;
            socket.connect(host)?;
            socket.set_nonblocking(true)?;
            io::Result::Ok((socket, host.ip()))
        };
        if let Ok((socket, ip)) = socket() {
            let link = Link::new(key, ip, now, self.datagram_hold(0));
            client.fast = Some((Arc::new(socket), link));
        }
        Ok(())
    }

    /// Reads a client's socket, which only the host's address reaches, and
    /// keeps its path open.
    pub(super) fn tend_fast_host(&mut self, client: &mut Joined, now: Instant) {
        let Some((socket, mut link)) = client.fast.take() else {
            return;
        };
        let mut buffer = [0; MAX_DATAGRAM + 1];
        self.events.lossy = true;
        for _ in 0..MAX_PER_POLL {
            match arrived(socket.recv(&mut buffer)) {
                Arrived::Datagram(size) => {
                    self.fast_from_host(&mut link, client.id, &buffer[..size], now);
                }
                Arrived::Nothing => {}
                Arrived::Empty => break,
            }
        }
        self.events.lossy = false;
        let mut missed = Vec::new();
        if link.open && now.saturating_duration_since(link.heard) >= PATH_TIMEOUT {
            link.open = false;
            // The next probe tells the host.
            link.challenge = 0;
            missed = client.settling.unsettled(now);
        } else if link.open {
            missed = client.settling.due(now);
        }
        if now >= link.next_probe {
            let challenge = link.challenge.to_be_bytes();
            link.send(&socket, now, PROBE, [&challenge, &[]]);
            link.unanswered = link.unanswered.saturating_add(1);
            link.next_probe = now
                + match link.unanswered {
                    _ if link.open => PROBE_OPEN,
                    count if count < EAGER_PROBES => PROBE_OPENING,
                    _ => PROBE_CLOSED,
                };
        }
        client.fast = Some((socket, link));
        // What the game sent in a scene it is leaving goes with that scene.
        if !self.load.loading() {
            for wire in missed {
                if let Some(bytes) = frame(&wire) {
                    // A host that stops reading is found out by the flush.
                    let _ = client.conn.queue(&bytes);
                }
            }
        }
    }

    fn fast_from_host(&mut self, link: &mut Link, own: Option<u32>, bytes: &[u8], now: Instant) {
        let Some(datagram) = parse(bytes).filter(|d| same_key(&link.key, d.key)) else {
            return;
        };
        #[cfg(test)]
        if link.cut {
            return;
        }
        match datagram.kind {
            REPLY if link.take(datagram.number) => {
                link.bytes_received += bytes.len() as u64;
                let Some(challenge) = datagram.rest.first_chunk() else {
                    return;
                };
                let challenge = u64::from_be_bytes(*challenge);
                if challenge != link.challenge {
                    // The host waits to see it.
                    link.challenge = challenge;
                    link.next_probe = now;
                }
                link.heard = now;
                link.open = true;
                link.unanswered = 0;
            }
            DATA if link.take(datagram.number) => {
                link.bytes_received += bytes.len() as u64;
                let Some((sent_in, body)) = datagram.rest.split_first_chunk::<4>() else {
                    return;
                };
                let (Some(own), true) = (own, u32::from_be_bytes(*sent_in) == self.load.generation)
                else {
                    return;
                };
                let event = match serde_json::from_slice(body) {
                    Ok(wire @ (Wire::Sync { .. } | Wire::Anim { .. })) => update_event(own, wire),
                    Ok(wire @ Wire::Msg { u: true, .. }) => update_event(own, wire),
                    Ok(Wire::Answer { o, k, u, s }) => {
                        // One that breaks a rule is dropped alone here too.
                        let _ = self.take_answer((o, k, u, s), bytes.len());
                        return;
                    }
                    _ => return,
                };
                if let Ok(event) = event {
                    self.events.push_frame(event, bytes.len());
                }
            }
            _ => {}
        }
    }

    /// Sends the datagrams test conditions held until now.
    pub(super) fn release_fast(&mut self) {
        let now = self.clock.now();
        match &mut self.role {
            Role::Host(host) => {
                let Some(socket) = &host.socket else {
                    return;
                };
                for link in host.peers.iter_mut().filter_map(|peer| peer.fast.as_mut()) {
                    link.release(socket, now);
                }
            }
            Role::Client(client) => {
                if let Some((socket, link)) = &mut client.fast {
                    link.release(socket, now);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "net_fast_tests.rs"]
pub(super) mod tests;
