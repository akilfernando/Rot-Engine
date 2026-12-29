//! The fast path over loopback, on a clock the test moves. Every socket is
//! on 127.0.0.1, or for one stranger on 127.0.0.2, with a port the system
//! picks; nothing leaves this computer.
use super::super::tests::{has, pump, status};
use super::*;
use serde_json::json;
use std::sync::Mutex;

/// A clock shared by every driver of a test; it moves only when told.
#[derive(Clone)]
pub(in super::super) struct Time(Arc<Mutex<Instant>>);

impl Time {
    pub(in super::super) fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    pub(in super::super) fn driver(&self) -> NetDriver {
        let now = Arc::clone(&self.0);
        NetDriver::default().with_clock(move || *now.lock().unwrap())
    }

    pub(in super::super) fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

fn host_with(mut driver: NetDriver, port: u16) -> (NetDriver, u16) {
    driver.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port,
    }]);
    assert_eq!(driver.poll(), [status(NetStatus::Hosting, Some(1))]);
    let port = driver.local_port().unwrap();
    (driver, port)
}

fn join_with(mut driver: NetDriver, port: u16) -> NetDriver {
    driver.apply(vec![NetCommand::Join {
        address: "127.0.0.1".into(),
        port,
    }]);
    driver
}

fn pose(object: &str, x: f32) -> SyncPose {
    SyncPose {
        object: object.into(),
        translation: [x, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        velocity: None,
    }
}

fn sync(tick: u64, x: f32) -> NetCommand {
    NetCommand::Sync {
        tick,
        objects: vec![pose("crate", x)],
    }
}

fn synced(from: u32, tick: u64, x: f32) -> NetEvent {
    NetEvent::Sync {
        from,
        tick,
        objects: vec![pose("crate", x)],
    }
}

fn links(driver: &mut NetDriver) -> Vec<&mut Link> {
    match &mut driver.role {
        Role::Host(host) => {
            let links = host.peers.iter_mut().map(|peer| peer.fast.as_mut());
            links.flatten().collect()
        }
        Role::Client(client) => client.fast.iter_mut().map(|(_, link)| link).collect(),
        _ => Vec::new(),
    }
}

fn open_count(driver: &mut NetDriver) -> usize {
    links(driver).iter().filter(|link| link.open).count()
}

/// Bytes this game has queued or sent by TCP.
fn tcp_bytes(driver: &NetDriver) -> u64 {
    let total = |conn: &Conn| conn.sent + conn.write.len() as u64;
    match &driver.role {
        Role::Host(host) => host.peers.iter().map(|peer| total(&peer.conn)).sum(),
        Role::Client(client) => total(&client.conn),
        _ => 0,
    }
}

/// Polls every driver until `done`, the clock standing still.
fn settle<const N: usize>(
    mut drivers: [&mut NetDriver; N],
    done: impl Fn(&mut [&mut NetDriver; N], &[Vec<NetEvent>; N]) -> bool,
) -> [Vec<NetEvent>; N] {
    let mut seen = std::array::from_fn(|_| Vec::new());
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(&mut drivers, &seen) {
        assert!(Instant::now() < deadline, "timed out with {seen:?}");
        for (driver, seen) in drivers.iter_mut().zip(&mut seen) {
            seen.extend(driver.poll());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

/// A host and two games whose paths are open everywhere.
fn session(time: &Time) -> (NetDriver, NetDriver, NetDriver, u16) {
    let (mut h, port) = host_with(time.driver(), 0);
    let mut a = join_with(time.driver(), port);
    settle([&mut h, &mut a], |_, [h, _]| {
        has(h, &NetEvent::PeerJoined(2))
    });
    let mut b = join_with(time.driver(), port);
    settle([&mut h, &mut a, &mut b], |_, [h, _, _]| {
        has(h, &NetEvent::PeerJoined(3))
    });
    h.apply(vec![sync(1, 1.0)]);
    settle([&mut h, &mut a, &mut b], |[h, a, b], [_, sa, sb]| {
        open_count(h) == 2
            && open_count(a) == 1
            && open_count(b) == 1
            && has(sa, &synced(1, 1, 1.0))
            && has(sb, &synced(1, 1, 1.0))
    });
    (h, a, b, port)
}

/// A program that speaks the protocol by hand: a TCP connection and a
/// socket for datagrams.
struct Raw {
    tcp: TcpStream,
    udp: UdpSocket,
    key: [u8; 16],
    number: u32,
}

impl Raw {
    /// Joins `h`, waits for its key and hands it `crate`.
    fn join(h: &mut NetDriver, port: u16) -> Self {
        let mut tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut *h], |[h]| has(h, &NetEvent::PeerJoined(2)));
        h.apply(vec![
            NetCommand::Owner {
                object: "crate".into(),
                peer: 2,
            },
            NetCommand::Sync {
                tick: 1,
                objects: vec![pose("other", 0.0)],
            },
        ]);
        h.poll();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let key = loop {
            let mut length = [0; 4];
            tcp.read_exact(&mut length).unwrap();
            let mut body = vec![0; u32::from_be_bytes(length) as usize];
            tcp.read_exact(&mut body).unwrap();
            if let Wire::Fast { key } = serde_json::from_slice(&body).unwrap() {
                break key.token().unwrap();
            }
        };
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        udp.connect(("127.0.0.1", port)).unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Self {
            tcp,
            udp,
            key,
            number: 0,
        }
    }

    fn datagram(&mut self, kind: u8, rest: &[u8]) -> Vec<u8> {
        self.number += 1;
        let mut bytes = vec![MAGIC, PROTOCOL as u8, kind];
        bytes.extend(self.key);
        bytes.extend(self.number.to_be_bytes());
        bytes.extend(rest);
        bytes
    }

    fn data(&mut self, body: &Json) -> Vec<u8> {
        let mut rest = vec![0; 4];
        rest.extend(serde_json::to_vec(body).unwrap());
        self.datagram(DATA, &rest)
    }

    /// Sends a probe and returns what the host answers.
    fn probe(&mut self, h: &mut NetDriver, challenge: u64) -> u64 {
        let probe = self.datagram(PROBE, &challenge.to_be_bytes());
        self.udp.send(&probe).unwrap();
        let mut buffer = [0; 2000];
        self.udp.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            h.poll();
            if let Ok(size) = self.udp.recv(&mut buffer) {
                let reply = parse(&buffer[..size]).unwrap();
                if reply.kind == REPLY {
                    // Never more than what was sent to it.
                    assert_eq!(size, probe.len());
                    return u64::from_be_bytes(*reply.rest.first_chunk().unwrap());
                }
            }
            assert!(Instant::now() < deadline, "no reply");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether anything waits on the socket.
    fn hears(&self) -> bool {
        self.udp.set_nonblocking(true).unwrap();
        self.udp.recv(&mut [0; 2000]).is_ok()
    }

    /// The events `h` has once a mark sent by TCP, after the datagrams,
    /// arrives. Loopback has carried them by then.
    fn marked(&mut self, h: &mut NetDriver) -> Vec<NetEvent> {
        let mark = Wire::Msg {
            from: None,
            to: Some(1),
            name: "mark".into(),
            data: Json::Null,
            u: false,
        };
        self.tcp.write_all(&frame(&mark).unwrap()).unwrap();
        let is_mark = |e: &NetEvent| matches!(e, NetEvent::Message { name, .. } if name == "mark");
        let [mut events] = pump([&mut *h], |[h]| h.iter().any(is_mark));
        for _ in 0..3 {
            events.extend(h.poll());
        }
        events.retain(|event| !is_mark(event));
        events
    }
}

#[test]
fn only_whole_datagrams_of_this_protocol_are_read() {
    let key = [7; 16];
    let build = |kind: u8, rest: usize| {
        let mut bytes = vec![MAGIC, PROTOCOL as u8, kind];
        bytes.extend(key);
        bytes.extend(9u32.to_be_bytes());
        bytes.extend(vec![0; rest]);
        bytes
    };
    for (kind, rest) in [(PROBE, 8), (REPLY, 8), (DATA, 5), (DATA, MAX_BODY + 4)] {
        let bytes = build(kind, rest);
        let read = parse(&bytes).unwrap();
        assert_eq!((read.kind, read.key, read.number), (kind, &key, 9));
    }
    for (kind, rest) in [
        (PROBE, 7),
        (PROBE, 9),
        (REPLY, 0),
        (DATA, 0),
        (DATA, 4),
        (DATA, MAX_BODY + 5),
        (3, 8),
    ] {
        assert!(parse(&build(kind, rest)).is_none(), "{kind} {rest}");
    }
    let mut other = build(PROBE, 8);
    other[1] += 1;
    assert!(parse(&other).is_none());
    other = build(PROBE, 8);
    other[0] = 0;
    assert!(parse(&other).is_none());
    for size in 0..PROBE_BYTES {
        assert!(parse(&build(PROBE, 8)[..size]).is_none());
    }
}

#[test]
fn numbers_wrap_and_keys_do_not_show() {
    assert!(newer(1, 0) && newer(0, u32::MAX) && newer(5, u32::MAX - 5));
    assert!(!newer(0, 0) && !newer(0, 1) && !newer(u32::MAX, 0));
    let mut link = Link::new([1; 16], [127, 0, 0, 1].into(), Instant::now(), None);
    link.sent = u32::MAX - 1;
    for (number, taken) in [
        (u32::MAX - 1, true),
        (u32::MAX, true),
        (u32::MAX, false),
        (1, true),
        (0, false),
        (u32::MAX, false),
        (2, true),
    ] {
        assert_eq!(link.take(number), taken, "{number}");
    }
    let token = [0x0f; 16];
    let key = Key::of(&token);
    assert_eq!(key.token(), Some(token));
    assert_eq!(format!("{:?}", Wire::Fast { key }), "Fast { key: Key }");
    let long = "0".repeat(33);
    let wide = "é".repeat(16);
    for bad in ["", "0f", &long, &wide, "g0000000000000000000000000000000"] {
        assert_eq!(Key(bad.into()).token(), None, "{bad}");
    }
    let mut one = token;
    one[15] ^= 1;
    assert!(same_key(&token, &token.clone()) && !same_key(&token, &one));
}

#[test]
fn an_error_about_a_datagram_is_nothing_received() {
    // What Windows reports after sending to a closed port, and for a
    // datagram longer than the buffer.
    for kind in [
        io::ErrorKind::ConnectionReset,
        io::ErrorKind::ConnectionRefused,
        io::ErrorKind::Other,
    ] {
        assert_eq!(arrived::<()>(Err(kind.into())), Arrived::Nothing);
    }
    let empty = io::Error::from(io::ErrorKind::WouldBlock);
    assert_eq!(arrived::<()>(Err(empty)), Arrived::Empty);
}

#[test]
fn updates_split_between_objects_and_fill_their_datagrams() {
    let poses: Vec<SyncPose> = (0..500)
        .map(|n| {
            let mut pose = pose(&format!("object-{n}"), n as f32 / 7.0);
            if n % 5 == 0 {
                pose.velocity = Some(([0.123_456; 3], [-9.876_543; 3]));
            }
            pose
        })
        .collect();
    let bodies = Update::Sync(9, &poses).bodies(Some(1), &Hidden::new());
    let mut found = Vec::new();
    for body in &bodies {
        assert!(body.len() <= MAX_BODY, "{}", body.len());
        match serde_json::from_slice(body).unwrap() {
            Wire::Sync {
                from: Some(1),
                tick: 9,
                objects,
                velocities,
            } => found.extend(sync_poses(objects, velocities).ok().unwrap()),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(found, poses);
    let total: usize = bodies.iter().map(Vec::len).sum();
    assert!(
        total * 10 >= (bodies.len() - 1) * MAX_BODY * 8,
        "{} datagrams of {total} bytes",
        bodies.len()
    );
}

#[test]
fn poses_take_the_fast_path_once_it_is_open_and_settle_by_tcp() {
    let time = Time::new();
    let (mut h, mut a, mut b, _) = session(&time);
    let before = tcp_bytes(&h);
    h.apply(vec![sync(2, 2.0)]);
    settle([&mut h, &mut a, &mut b], |_, [_, a, b]| {
        has(a, &synced(1, 2, 2.0)) && has(b, &synced(1, 2, 2.0))
    });
    assert_eq!(tcp_bytes(&h), before);
    // A client's go to the host and through it to the third game.
    h.apply(vec![NetCommand::Owner {
        object: "crate".into(),
        peer: 2,
    }]);
    let owner = NetEvent::Owner {
        object: "crate".into(),
        peer: 2,
    };
    settle([&mut h, &mut a, &mut b], |_, [_, a, b]| {
        has(a, &owner) && has(b, &owner)
    });
    let before = (tcp_bytes(&h), tcp_bytes(&a));
    a.apply(vec![sync(40, 4.0)]);
    settle([&mut h, &mut a, &mut b], |_, [h, _, b]| {
        has(h, &synced(2, 40, 4.0)) && has(b, &synced(2, 40, 4.0))
    });
    assert_eq!((tcp_bytes(&h), tcp_bytes(&a)), before);
    // Nothing newer follows, so it goes once more, by TCP.
    time.advance(SETTLE_QUIET);
    settle([&mut h, &mut a, &mut b], |_, [h, _, b]| {
        has(h, &synced(2, 40, 4.0)) && has(b, &synced(2, 40, 4.0))
    });
    // Sent again unchanged, it has arrived already.
    a.apply(vec![sync(100, 4.0)]);
    settle([&mut h, &mut a, &mut b], |_, [h, _, b]| {
        has(h, &synced(2, 100, 4.0)) && has(b, &synced(2, 100, 4.0))
    });
    let Role::Client(client) = &a.role else {
        panic!("a left");
    };
    assert!(client.settling.poses["crate"].since.is_none());
}

#[test]
fn a_taken_or_blocked_port_leaves_the_game_on_tcp() {
    let time = Time::new();
    // Another program has the port number for datagrams.
    let (taken, mut h, port) = loop {
        let taken = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let mut h = time.driver();
        h.apply(vec![NetCommand::Host {
            address: "127.0.0.1".into(),
            port,
        }]);
        // The same number may be in use for TCP; then try another.
        if h.poll() == [status(NetStatus::Hosting, Some(1))] {
            break (taken, h, port);
        }
    };
    let mut a = join_with(time.driver(), port);
    settle([&mut h, &mut a], |_, [h, _]| {
        has(h, &NetEvent::PeerJoined(2))
    });
    for tick in 1..40 {
        h.apply(vec![sync(tick, tick as f32)]);
        settle([&mut h, &mut a], |_, [_, a]| {
            has(a, &synced(1, tick, tick as f32))
        });
        time.advance(Duration::from_millis(100));
    }
    assert!(links(&mut h).is_empty() && links(&mut a).is_empty());
    drop(taken);

    // The host has the port, but no datagram gets through.
    let (mut h, port) = host_with(time.driver(), 0);
    let mut a = join_with(time.driver(), port);
    settle([&mut h, &mut a], |_, [h, _]| {
        has(h, &NetEvent::PeerJoined(2))
    });
    h.apply(vec![sync(1, 1.0)]);
    for link in links(&mut h) {
        link.cut = true;
    }
    for tick in 2..80 {
        h.apply(vec![sync(tick, tick as f32)]);
        settle([&mut h, &mut a], |_, [_, a]| {
            has(a, &synced(1, tick, tick as f32))
        });
        time.advance(Duration::from_millis(100));
    }
    assert_eq!((open_count(&mut h), open_count(&mut a)), (0, 0));
    assert!(links(&mut a)[0].unanswered >= EAGER_PROBES);
}

#[test]
fn a_path_that_dies_goes_back_to_tcp_in_three_seconds_and_may_return() {
    let time = Time::new();
    let (mut h, mut a, mut b, _) = session(&time);
    links(&mut a)[0].cut = true;
    links(&mut h)[0].cut = true;
    h.apply(vec![sync(5, 5.0)]);
    settle([&mut h, &mut a, &mut b], |_, [_, _, b]| {
        has(b, &synced(1, 5, 5.0))
    });
    // Lost on the way to a, and there by TCP a moment later.
    time.advance(SETTLE_QUIET);
    settle([&mut h, &mut a, &mut b], |_, [_, a, _]| {
        has(a, &synced(1, 5, 5.0))
    });
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    let mut tick = 5;
    while open_count(&mut a) == 1 || open_count(&mut h) == 2 {
        tick += 1;
        h.apply(vec![sync(tick, tick as f32)]);
        time.advance(step);
        waited += step;
        for driver in [&mut h, &mut a, &mut b] {
            driver.poll();
        }
        assert!(waited <= PATH_TIMEOUT + step, "{waited:?}");
    }
    // Only a lost its path; both games get every pose again.
    assert_eq!((open_count(&mut h), open_count(&mut b)), (1, 1));
    for _ in 0..5 {
        tick += 1;
        h.apply(vec![sync(tick, tick as f32)]);
        settle([&mut h, &mut a, &mut b], |_, [_, a, b]| {
            has(a, &synced(1, tick, tick as f32)) && has(b, &synced(1, tick, tick as f32))
        });
    }
    links(&mut a)[0].cut = false;
    links(&mut h)[0].cut = false;
    let deadline = Instant::now() + Duration::from_secs(30);
    while open_count(&mut a) == 0 || open_count(&mut h) == 1 {
        assert!(Instant::now() < deadline, "the path stayed closed");
        time.advance(step);
        for driver in [&mut h, &mut a, &mut b] {
            driver.poll();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let before = tcp_bytes(&h);
    h.apply(vec![sync(900, 9.0)]);
    settle([&mut h, &mut a, &mut b], |_, [_, a, _]| {
        has(a, &synced(1, 900, 9.0))
    });
    assert_eq!(tcp_bytes(&h), before);
}

#[test]
fn an_address_gets_only_replies_until_it_brings_the_number_back() {
    let time = Time::new();
    let (mut h, port) = host_with(time.driver(), 0);
    let mut raw = Raw::join(&mut h, port);
    let other = |tick: u64| NetCommand::Sync {
        tick,
        objects: vec![pose("other", 1.0)],
    };
    let challenge = raw.probe(&mut h, 0);
    assert_ne!(challenge, 0);
    // Asked again, the number is the same; a wrong one proves nothing.
    assert_eq!(raw.probe(&mut h, challenge ^ 1), challenge);
    h.apply(vec![other(2)]);
    raw.marked(&mut h);
    assert!(!raw.hears() && open_count(&mut h) == 0);
    assert_eq!(raw.probe(&mut h, challenge), challenge);
    assert_eq!(open_count(&mut h), 1);
    h.apply(vec![other(3)]);
    raw.udp.set_nonblocking(false).unwrap();
    let mut buffer = [0; 2000];
    let size = raw.udp.recv(&mut buffer).unwrap();
    assert_eq!(parse(&buffer[..size]).unwrap().kind, DATA);
    // Another address of the same game starts over.
    let moved = UdpSocket::bind("127.0.0.1:0").unwrap();
    moved.connect(("127.0.0.1", port)).unwrap();
    let before = std::mem::replace(&mut raw.udp, moved);
    assert_ne!(raw.probe(&mut h, challenge), challenge);
    assert_eq!(open_count(&mut h), 0);
    // And the one it had is a stranger again.
    let datagram = raw.data(&json!({"t": "sync", "tick": 9,
        "objects": [["crate", [1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]]]}));
    before.send(&datagram).unwrap();
    assert_eq!(raw.marked(&mut h), []);
}

#[test]
fn forged_repeated_and_broken_datagrams_are_dropped_and_drop_nobody() {
    let time = Time::new();
    let (mut h, port) = host_with(time.driver(), 0);
    let mut raw = Raw::join(&mut h, port);
    let challenge = raw.probe(&mut h, 0);
    raw.probe(&mut h, challenge);
    let good = |tick: u64| {
        json!({"t": "sync", "tick": tick,
            "objects": [["crate", [1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]]]})
    };
    let first = raw.data(&good(3));
    let second = raw.data(&good(4));
    // Out of order: the later one counts, the earlier and a copy do not.
    for datagram in [&second, &first, &second, &second] {
        raw.udp.send(datagram).unwrap();
    }
    assert_eq!(raw.marked(&mut h), [synced(2, 4, 1.0)]);

    // Another key, address, version or length.
    let mut bad_key = raw.data(&good(5));
    bad_key[3 + 15] ^= 1;
    raw.udp.send(&bad_key).unwrap();
    let mut old = raw.data(&good(5));
    old[1] -= 1;
    raw.udp.send(&old).unwrap();
    let forger = UdpSocket::bind("127.0.0.1:0").unwrap();
    let forged = raw.data(&good(5));
    forger.send_to(&forged, ("127.0.0.1", port)).unwrap();
    let mut long = raw.data(&good(5));
    long.resize(MAX_DATAGRAM + 1, b' ');
    raw.udp.send(&long).unwrap();
    long.resize(30_000, b' ');
    raw.udp.send(&long).unwrap();
    raw.udp.send(&[]).unwrap();
    raw.udp.send(&first[..HEAD]).unwrap();
    // Every loopback address is this computer; a probe from another one
    // than the game's TCP connection has gets no answer either.
    #[cfg(target_os = "linux")]
    {
        let stranger = UdpSocket::bind("127.0.0.2:0").unwrap();
        let probe = raw.datagram(PROBE, &challenge.to_be_bytes());
        stranger.send_to(&probe, ("127.0.0.1", port)).unwrap();
        assert_eq!(raw.marked(&mut h), []);
        stranger.set_nonblocking(true).unwrap();
        assert!(stranger.recv(&mut [0; 100]).is_err());
    }
    // The right key, and contents that break a rule: another scene, not
    // JSON, frames that belong on TCP, an object it does not control or
    // that is not there, no number, too far, no rotation, too many layers.
    let mut elsewhere = raw.data(&good(6));
    elsewhere[HEAD + 3] = 1;
    raw.udp.send(&elsewhere).unwrap();
    let mut rest = vec![0; 4];
    rest.extend([0xff; 40]);
    let not_json = raw.datagram(DATA, &rest);
    raw.udp.send(&not_json).unwrap();
    rest.truncate(4);
    rest.extend([b'['; 1000]);
    let deep = raw.datagram(DATA, &rest);
    raw.udp.send(&deep).unwrap();
    let still = json!([0.0, 0.0, 0.0, 1.0]);
    for body in [
        json!({"t": "ping", "nonce": 1}),
        json!({"t": "value", "id": "crate", "key": "hp", "data": 1}),
        json!({"t": "msg", "name": "sure"}),
        json!({"t": "msg", "name": "", "u": true}),
        json!({"t": "msg", "name": "x", "u": true, "data": {"a": {"b": {"c": {"d": 1}}}}}),
        json!({"t": "sync", "tick": 6, "objects": []}),
        json!({"t": "sync", "tick": 6, "objects": [["other", [1.0, 0.0, 0.0], still]]}),
        json!({"t": "sync", "tick": 6, "objects": [["none", [1.0, 0.0, 0.0], still]]}),
        json!({"t": "sync", "tick": 6, "objects": [["crate", [null, 0.0, 0.0], still]]}),
        json!({"t": "sync", "tick": 6, "objects": [["crate", [1.0e30, 0.0, 0.0], still]]}),
        json!({"t": "sync", "tick": 6, "objects": [["crate", [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]]]}),
        json!({"t": "anim", "tick": 6, "objects": [{"o": "crate", "s": 300, "t": 0.0, "l": 0.0, "v": 1.0}]}),
    ] {
        let datagram = raw.data(&body);
        raw.udp.send(&datagram).unwrap();
    }
    assert_eq!(raw.marked(&mut h), []);
    // The game that sent them is still in the session, and is heard.
    let datagram = raw.data(&good(7));
    raw.udp.send(&datagram).unwrap();
    assert_eq!(raw.marked(&mut h), [synced(2, 7, 1.0)]);
    // Gone, its key is worth nothing.
    drop(raw.tcp);
    pump([&mut h], |[h]| has(h, &NetEvent::PeerLeft(2)));
    raw.udp.send(&second).unwrap();
    raw.number += 1;
    let mut probe = vec![MAGIC, PROTOCOL as u8, PROBE];
    probe.extend(raw.key);
    probe.extend(raw.number.to_be_bytes());
    probe.extend(challenge.to_be_bytes());
    raw.udp.send(&probe).unwrap();
    for _ in 0..20 {
        assert_eq!(h.poll(), []);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(links(&mut h).is_empty());
}

#[test]
fn a_game_that_leaves_and_a_host_that_goes_close_their_paths() {
    let time = Time::new();
    let (mut h, mut a, mut b, _) = session(&time);
    a.apply(vec![NetCommand::Leave]);
    h.apply(vec![sync(2, 2.0)]);
    settle([&mut h, &mut b], |_, [h, b]| {
        has(h, &NetEvent::PeerLeft(2)) && has(b, &synced(1, 2, 2.0))
    });
    assert_eq!(open_count(&mut h), 1);
    // Datagrams to the closed host come back as errors, which are nothing.
    drop(h);
    settle([&mut b], |_, [b]| {
        b.iter().any(|event| {
            matches!(
                event,
                NetEvent::Status {
                    status: NetStatus::Offline,
                    ..
                }
            )
        })
    });
}

#[cfg(target_os = "linux")]
#[test]
fn sending_to_a_closed_port_reads_as_nothing() {
    let closed = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.connect(("127.0.0.1", port)).unwrap();
    socket.set_nonblocking(true).unwrap();
    socket.send(b"x").unwrap();
    assert_eq!(arrived(socket.recv(&mut [0; 10])), Arrived::Nothing);
    assert_eq!(arrived(socket.recv(&mut [0; 10])), Arrived::Empty);
}

#[test]
fn a_fifth_lost_and_some_out_of_order_still_ends_in_the_right_place() {
    let time = Time::new();
    let conditions = NetConditions::new(20, 10, 0.0)
        .unwrap()
        .with_loss(20.0, 10.0)
        .unwrap();
    let (mut h, port) = host_with(time.driver().with_conditions(conditions.with_seed(5)), 0);
    let mut a = join_with(time.driver().with_conditions(conditions.with_seed(6)), port);
    let mut seen: [Vec<NetEvent>; 2] = Default::default();
    let (mut tick, mut opened) = (0u64, 0);
    // Ten seconds of movement, then rest.
    let deadline = Instant::now() + Duration::from_secs(60);
    let last = |seen: &[NetEvent]| {
        seen.iter()
            .filter_map(|event| match event {
                NetEvent::Sync { tick, objects, .. } => Some((*tick, objects[0].translation[0])),
                _ => None,
            })
            .max_by_key(|(tick, _)| *tick)
    };
    let end = 900;
    while last(&seen[1]).is_none_or(|(tick, _)| tick < end) {
        assert!(Instant::now() < deadline, "the last pose never arrived");
        time.advance(rot_behavior::DEFAULT_FIXED_TICK);
        if tick < end {
            tick += 1;
            h.apply(vec![sync(tick, tick as f32)]);
        }
        for (driver, seen) in [&mut h, &mut a].into_iter().zip(&mut seen) {
            seen.extend(driver.poll());
        }
        opened += open_count(&mut h);
        std::thread::sleep(Duration::from_micros(200));
    }
    assert_eq!(last(&seen[1]), Some((end, end as f32)));
    // Most of the time by the fast path, where about a fifth were lost.
    assert!(opened > 600, "{opened}");
    let mut ticks: Vec<u64> = seen[1]
        .iter()
        .filter_map(|event| match event {
            NetEvent::Sync { tick, .. } => Some(*tick),
            _ => None,
        })
        .collect();
    ticks.dedup();
    assert!((550..850).contains(&ticks.len()), "{}", ticks.len());
}

#[test]
fn a_message_that_may_be_lost_takes_the_fast_path_and_others_never_do() {
    let time = Time::new();
    let (mut h, port) = host_with(time.driver(), 0);
    let mut a = join_with(time.driver(), port);
    settle([&mut h, &mut a], |_, [h, _]| {
        has(h, &NetEvent::PeerJoined(2))
    });
    let mut b = join_with(time.driver(), port);
    settle([&mut h, &mut a, &mut b], |_, [h, _, _]| {
        has(h, &NetEvent::PeerJoined(3))
    });
    let send = |name: &str, to: Option<u32>, payload: Json, unreliable: bool| {
        let name = name.into();
        if unreliable {
            NetCommand::SendUnreliable { to, name, payload }
        } else {
            NetCommand::Send { to, name, payload }
        }
    };
    let got = |from: u32, name: &str, payload: Json| NetEvent::Message {
        from,
        name: name.into(),
        payload,
    };
    // A session with ordinary messages alone never offers the path.
    a.apply(vec![send("plain", None, json!(1), false)]);
    settle([&mut h, &mut a, &mut b], |_, [_, _, b]| {
        has(b, &got(2, "plain", json!(1)))
    });
    assert!(links(&mut h).is_empty() && links(&mut a).is_empty());
    // The first that may be lost goes by TCP and opens it.
    a.apply(vec![send("quick", None, json!(1), true)]);
    settle([&mut h, &mut a, &mut b], |[h, a, b], [sh, _, sb]| {
        open_count(h) == 2
            && open_count(a) == 1
            && open_count(b) == 1
            && has(sh, &got(2, "quick", json!(1)))
            && has(sb, &got(2, "quick", json!(1)))
    });
    let before = (tcp_bytes(&h), tcp_bytes(&a));
    a.apply(vec![send("quick", None, json!(2), true)]);
    h.apply(vec![send("quick", Some(3), json!(3), true)]);
    let [hs, as_, _] = settle([&mut h, &mut a, &mut b], |_, [h, _, b]| {
        has(h, &got(2, "quick", json!(2)))
            && has(b, &got(2, "quick", json!(2)))
            && has(b, &got(1, "quick", json!(3)))
    });
    assert_eq!((hs.len(), as_.len()), (1, 0));
    assert_eq!((tcp_bytes(&h), tcp_bytes(&a)), before);
    // Too long for one datagram, it goes by TCP.
    let long = json!("x".repeat(2000));
    a.apply(vec![send("quick", Some(3), long.clone(), true)]);
    settle([&mut h, &mut a, &mut b], |_, [_, _, b]| {
        has(b, &got(2, "quick", long.clone()))
    });
    assert!(tcp_bytes(&a) > before.1 + 2000);
}

#[test]
fn an_animators_changes_go_by_tcp_and_its_clocks_and_numbers_settle() {
    let mut settling = Settling::default();
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let anim = |time: f64| AnimPose {
        object: "rig".into(),
        state: 1,
        time,
        layer_time: time,
        speed: 1.0,
        blend: None,
        params: Vec::new(),
        triggers: Vec::new(),
        full: false,
    };
    let mut sure = |tick: u64, pose: AnimPose, ms: u64| {
        let (fast, sure) = settling.note_anims(None, tick, &[pose], at(ms));
        assert_eq!(fast.len() + sure.len(), 1);
        !sure.is_empty()
    };
    let with = |change: fn(&mut AnimPose), time: f64| {
        let mut pose = anim(time);
        change(&mut pose);
        pose
    };
    // The first, and every kind of change, must arrive.
    assert!(sure(1, with(|p| p.full = true, 0.0), 0));
    assert!(sure(2, with(|p| p.state = 2, 0.0), 0));
    assert!(sure(3, anim(0.0), 0));
    assert!(sure(4, with(|p| p.speed = 2.0, 0.0), 0));
    assert!(sure(
        5,
        with(|p| p.blend = Some((0, 0.0, 0.0, 0.5)), 0.0),
        0
    ));
    assert!(sure(6, anim(0.0), 0));
    assert!(sure(7, with(|p| p.triggers = vec![3], 0.0), 0));
    assert!(sure(
        8,
        with(|p| p.params = vec![(1, AnimValue::Bool(true))], 0.0),
        0
    ));
    // Clocks and numbers may be lost.
    let number = |p: &mut AnimPose| p.params = vec![(2, AnimValue::Number(0.5))];
    assert!(!sure(9, with(number, 0.1), 0));
    assert!(!sure(10, anim(0.2), 100));
    // A quarter of a second later the newest goes by TCP, with the number.
    assert!(settling.due(at(300)).is_empty());
    let due = settling.due(at(350));
    let [Wire::Anim {
        tick: 10, objects, ..
    }] = &due[..]
    else {
        panic!("{due:?}");
    };
    assert_eq!(objects[0].t, 0.2);
    assert_eq!(objects[0].p, [(2, AnimValue::Number(0.5))]);
    assert!(settling.due(at(9000)).is_empty());
}
