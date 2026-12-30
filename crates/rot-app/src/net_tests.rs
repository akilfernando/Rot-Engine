//! The driver over loopback. Every test listens on port 0 and reads the
//! port it got, so parallel runs never collide.
use super::*;
use serde_json::json;
use std::time::Instant;

pub(super) fn status(status: NetStatus, id: Option<u32>) -> NetEvent {
    NetEvent::Status {
        status,
        id,
        error: None,
    }
}

fn message(from: u32, name: &str, payload: Json) -> NetEvent {
    NetEvent::Message {
        from,
        name: name.into(),
        payload,
    }
}

fn send(to: Option<u32>, name: &str, payload: Json) -> NetCommand {
    NetCommand::Send {
        to,
        name: name.into(),
        payload,
    }
}

pub(super) fn host() -> (NetDriver, u16) {
    let mut driver = NetDriver::default();
    driver.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port: 0,
    }]);
    let port = driver.local_port().unwrap();
    assert_eq!(driver.poll(), [status(NetStatus::Hosting, Some(1))]);
    (driver, port)
}

fn join(port: u16) -> NetDriver {
    let mut driver = NetDriver::default();
    driver.apply(vec![NetCommand::Join {
        address: "127.0.0.1".into(),
        port,
    }]);
    driver
}

/// Polls every driver until `done` holds for what each has seen.
pub(super) fn pump<const N: usize>(
    drivers: [&mut NetDriver; N],
    done: impl Fn(&[Vec<NetEvent>; N]) -> bool,
) -> [Vec<NetEvent>; N] {
    let mut seen = std::array::from_fn(|_| Vec::new());
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut drivers = drivers;
    while !done(&seen) {
        assert!(Instant::now() < deadline, "timed out with {seen:?}");
        for (driver, seen) in drivers.iter_mut().zip(&mut seen) {
            let events = driver.poll();
            assert!(events.len() <= MAX_EVENTS_PER_TICK);
            seen.extend(events);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

pub(super) fn has(events: &[NetEvent], event: &NetEvent) -> bool {
    events.contains(event)
}

#[test]
fn joining_numbers_peers_and_messages_reach_everyone_or_one() {
    let (mut h, port) = host();
    let mut a = join(port);
    let [hs, as_] = pump([&mut h, &mut a], |[h, a]| {
        has(h, &NetEvent::PeerJoined(2)) && has(a, &NetEvent::PeerJoined(1))
    });
    assert_eq!(hs, [NetEvent::PeerJoined(2)]);
    assert_eq!(
        as_,
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Connected, Some(2)),
            NetEvent::PeerJoined(1),
        ]
    );
    let mut b = join(port);
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        has(h, &NetEvent::PeerJoined(3))
            && has(a, &NetEvent::PeerJoined(3))
            && has(b, &NetEvent::PeerJoined(2))
    });
    assert_eq!(hs, [NetEvent::PeerJoined(3)]);
    assert_eq!(as_, [NetEvent::PeerJoined(3)]);
    assert_eq!(
        bs,
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Connected, Some(3)),
            NetEvent::PeerJoined(1),
            NetEvent::PeerJoined(2),
        ]
    );

    a.apply(vec![
        send(None, "pos", json!({"x": 1.5, "tags": ["a"]})),
        send(Some(3), "a-to-b", json!(3)),
        send(None, "end", Json::Null),
    ]);
    b.apply(vec![
        send(Some(1), "b-to-host", json!("hi")),
        send(None, "end", Json::Null),
    ]);
    h.apply(vec![
        send(Some(3), "host-to-b", json!(2)),
        send(None, "end", Json::Null),
    ]);
    // Each connection keeps its order, so once "end" from a sender arrives,
    // anything that sender meant for this peer has arrived too.
    let ended = |events: &[NetEvent], from: &[u32]| {
        from.iter()
            .all(|from| has(events, &message(*from, "end", Json::Null)))
    };
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        ended(h, &[2, 3]) && ended(a, &[1, 3]) && ended(b, &[1, 2])
    });
    let names = |events: &[NetEvent]| {
        let mut names: Vec<_> = events
            .iter()
            .map(|event| match event {
                NetEvent::Message { from, name, .. } => format!("{name} from {from}"),
                other => format!("{other:?}"),
            })
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        names(&hs),
        ["b-to-host from 3", "end from 2", "end from 3", "pos from 2"]
    );
    assert_eq!(names(&as_), ["end from 1", "end from 3"]);
    assert_eq!(
        names(&bs),
        [
            "a-to-b from 2",
            "end from 1",
            "end from 2",
            "host-to-b from 1",
            "pos from 2"
        ]
    );
    assert!(has(
        &bs,
        &message(2, "pos", json!({"x": 1.5, "tags": ["a"]}))
    ));
}

#[test]
fn leaving_is_announced_and_a_closed_host_ends_the_session() {
    let (mut h, port) = host();
    let mut a = join(port);
    let mut b = join(port);
    pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        h.len() == 2 && has(a, &NetEvent::PeerJoined(1)) && has(b, &NetEvent::PeerJoined(1))
    });
    b.apply(vec![NetCommand::Leave]);
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        !h.is_empty() && !a.is_empty() && !b.is_empty()
    });
    // Whichever of a and b joined second has id 3.
    let left = match &hs[..] {
        [NetEvent::PeerLeft(id)] => *id,
        other => panic!("{other:?}"),
    };
    assert_eq!(as_, [NetEvent::PeerLeft(left)]);
    assert_eq!(bs, [status(NetStatus::Offline, None)]);

    h.apply(vec![NetCommand::Leave]);
    let [hs, as_] = pump([&mut h, &mut a], |[h, a]| !h.is_empty() && !a.is_empty());
    assert_eq!(hs, [status(NetStatus::Offline, None)]);
    assert!(matches!(
        &as_[..],
        [NetEvent::Status { status: NetStatus::Offline, id: None, error: Some(error) }]
            if error.contains("closed")
    ));
}

#[test]
fn a_peer_that_breaks_the_protocol_is_dropped() {
    let (mut h, port) = host();
    let oversized = (MAX_FRAME_BYTES as u32 + 1).to_be_bytes().to_vec();
    let mut not_json = 3u32.to_be_bytes().to_vec();
    not_json.extend(b"{x}");
    let welcome = frame(&Wire::Welcome { v: 1, id: 9 }).unwrap();
    let long_name = frame(&Wire::Msg {
        from: None,
        to: None,
        name: "n".repeat(65),
        data: Json::Null,
        u: false,
    })
    .unwrap();
    let deep = frame(&Wire::Msg {
        from: None,
        to: None,
        name: "deep".into(),
        data: json!({"a": {"b": {"c": {"d": 1}}}}),
        u: false,
    })
    .unwrap();
    for (id, bytes) in (2..).zip([oversized, not_json, welcome, long_name, deep]) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| !h.is_empty());
        assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
    }
}

#[test]
fn a_host_that_breaks_the_protocol_ends_the_session() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = join(port);
    let (mut raw, _) = listener.accept().unwrap();
    let mut bytes = frame(&Wire::Welcome { v: PROTOCOL, id: 2 }).unwrap();
    // A message claiming to come from this game itself.
    bytes.extend(
        frame(&Wire::Msg {
            from: Some(2),
            to: None,
            name: "x".into(),
            data: Json::Null,
            u: false,
        })
        .unwrap(),
    );
    raw.write_all(&bytes).unwrap();
    let [events] = pump([&mut a], |[a]| a.len() == 3);
    assert_eq!(
        events[..2],
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Connected, Some(2))
        ]
    );
    assert!(matches!(
        &events[2],
        NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }
            if error.contains("does not understand")
    ));
}

#[test]
fn joining_nobody_reports_why() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut a = join(port);
    // The refusal arrives on a later poll, from the joining thread.
    let [events] = pump([&mut a], |[a]| a.len() == 2);
    assert_eq!(events[0], status(NetStatus::Joining, None));
    assert!(matches!(
        &events[1],
        NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }
            if error.contains("could not join")
    ));
}

#[test]
fn a_full_session_turns_newcomers_away() {
    let (mut h, port) = host();
    let mut raws: Vec<_> = (0..MAX_PEERS - 1)
        .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
        .collect();
    let [hs] = pump([&mut h], |[h]| h.len() == MAX_PEERS - 1);
    assert!(hs
        .iter()
        .all(|event| matches!(event, NetEvent::PeerJoined(_))));
    let mut extra = TcpStream::connect(("127.0.0.1", port)).unwrap();
    extra
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut byte = [0; 1];
    loop {
        assert!(h.poll().is_empty());
        extra.set_nonblocking(true).unwrap();
        match extra.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => panic!("a refused peer was greeted"),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    raws.clear();
}

#[test]
fn a_flood_arrives_a_tick_at_a_time() {
    let (mut h, port) = host();
    let mut a = join(port);
    pump([&mut h, &mut a], |[h, a]| {
        !h.is_empty() && has(a, &status(NetStatus::Connected, Some(2)))
    });
    a.apply((0..300).map(|i| send(None, "n", json!(i))).collect());
    let [hs] = pump([&mut h], |[h]| h.len() == 300);
    let order: Vec<_> = hs
        .iter()
        .map(|event| match event {
            NetEvent::Message { payload, .. } => payload.as_i64().unwrap(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(order, (0..300).collect::<Vec<_>>());
}

fn pose(object: &str, x: f32) -> SyncPose {
    SyncPose {
        object: object.into(),
        translation: [x, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        velocity: None,
    }
}

fn synced(from: u32, tick: u64, objects: Vec<SyncPose>) -> NetEvent {
    NetEvent::Sync {
        from,
        tick,
        objects,
    }
}

/// A host with clients 2 and 3, every greeting read.
fn session() -> (NetDriver, NetDriver, NetDriver, u16) {
    let (mut h, port) = host();
    let mut a = join(port);
    pump([&mut h, &mut a], |[_, a]| has(a, &NetEvent::PeerJoined(1)));
    let mut b = join(port);
    pump([&mut h, &mut a, &mut b], |[_, a, b]| {
        has(a, &NetEvent::PeerJoined(3)) && has(b, &NetEvent::PeerJoined(2))
    });
    (h, a, b, port)
}

/// The host hands `object` to `peer`; both clients hear it.
fn hand(h: &mut NetDriver, a: &mut NetDriver, b: &mut NetDriver, object: &str, peer: u32) {
    let owner = NetEvent::Owner {
        object: object.into(),
        peer,
    };
    h.apply(vec![NetCommand::Owner {
        object: object.into(),
        peer,
    }]);
    pump([h, a, b], |[_, a, b]| has(a, &owner) && has(b, &owner));
}

#[test]
fn net_sync_frames_relay_and_only_the_host_hands_out_objects() {
    let (mut h, mut a, mut b, _) = session();
    hand(&mut h, &mut a, &mut b, "cube", 2);
    // A client's poses reach the host and are relayed to the others.
    a.apply(vec![NetCommand::Sync {
        tick: 7,
        objects: vec![pose("cube", 1.5)],
    }]);
    // A client cannot hand out objects: its Owner never leaves the game.
    a.apply(vec![NetCommand::Owner {
        object: "cube".into(),
        peer: 2,
    }]);
    a.apply(vec![send(None, "end", Json::Null)]);
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &message(2, "end", Json::Null)) && has(b, &message(2, "end", Json::Null))
    });
    let from_a = synced(2, 7, vec![pose("cube", 1.5)]);
    assert_eq!(hs, [from_a.clone(), message(2, "end", Json::Null)]);
    assert_eq!(bs, [from_a, message(2, "end", Json::Null)]);
    assert!(as_.is_empty(), "{as_:?}");

    h.apply(vec![
        NetCommand::Owner {
            object: "cube".into(),
            peer: 3,
        },
        NetCommand::Sync {
            tick: 9,
            objects: vec![pose("ball", -2.0)],
        },
    ]);
    let [as_, bs] = pump([&mut a, &mut b], |[a, b]| a.len() == 2 && b.len() == 2);
    let expected = [
        NetEvent::Owner {
            object: "cube".into(),
            peer: 3,
        },
        synced(1, 9, vec![pose("ball", -2.0)]),
    ];
    assert_eq!(as_, expected);
    assert_eq!(bs, expected);
}

#[test]
fn net_sync_velocities_relay_with_their_poses() {
    let (mut h, mut a, mut b, _) = session();
    hand(&mut h, &mut a, &mut b, "ball", 2);
    let thrown = |x: f32| SyncPose {
        velocity: Some(([x, 2.0, 0.0], [0.0, 0.5, 0.0])),
        ..pose("ball", x)
    };
    // A client's velocities reach the host and the other client, beside
    // poses that carry none.
    a.apply(vec![NetCommand::Sync {
        tick: 7,
        objects: vec![thrown(3.0)],
    }]);
    let [hs, bs] = pump([&mut h, &mut b], |[h, b]| !h.is_empty() && !b.is_empty());
    assert_eq!(hs, [synced(2, 7, vec![thrown(3.0)])]);
    assert_eq!(bs, [synced(2, 7, vec![thrown(3.0)])]);
    h.apply(vec![NetCommand::Sync {
        tick: 9,
        objects: vec![pose("cube", 1.0), thrown(-1.0)],
    }]);
    let [as_] = pump([&mut a], |[a]| !a.is_empty());
    assert_eq!(as_, [synced(1, 9, vec![pose("cube", 1.0), thrown(-1.0)])]);
    // On the wire, velocities are a separate list, left out when empty.
    let text = String::from_utf8(frame(&sync_wire(None, 1, &[thrown(3.0)])).unwrap()[4..].to_vec())
        .unwrap();
    assert!(
        text.contains(r#""velocities":[["ball",[3.0,2.0,0.0],[0.0,0.5,0.0]]]"#),
        "{text}"
    );
    let text =
        String::from_utf8(frame(&sync_wire(None, 1, &[pose("cube", 1.0)])).unwrap()[4..].to_vec())
            .unwrap();
    assert!(!text.contains("velocities"), "{text}");
}

#[test]
fn a_peer_with_bad_net_sync_velocities_is_dropped() {
    let (mut h, port) = host();
    let raw_sync = |velocities: Json| {
        let body = serde_json::to_vec(&json!({"t": "sync", "tick": 1,
            "objects": [["ball", [0, 0, 0], [0, 0, 0, 1]]], "velocities": velocities}))
        .unwrap();
        let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
        bytes.extend(body);
        bytes
    };
    let cases = [
        raw_sync(json!([["ball", [1e30, 0, 0], [0, 0, 0]]])),
        raw_sync(json!([["ball", [0, 0, 0], [0, 20000, 0]]])),
        raw_sync(json!([["ball", [0, 0], [0, 0, 0]]])),
        raw_sync(json!([
            ["ball", [0, 0, 0], [0, 0, 0]],
            ["ball", [0, 0, 0], [0, 0, 0]]
        ])),
    ];
    for (id, bytes) in (2..).zip(cases) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| !h.is_empty());
        assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
    }
}

#[test]
fn net_sync_frames_have_their_own_tick_limit() {
    let (mut h, mut a, mut b, _) = session();
    hand(&mut h, &mut a, &mut b, "cube", 2);
    a.apply((0..300).map(|i| send(None, "n", json!(i))).collect());
    a.apply(
        (0..300)
            .map(|i| NetCommand::Sync {
                tick: i,
                objects: vec![pose("cube", i as f32)],
            })
            .collect(),
    );
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen.len() < 600 {
        assert!(Instant::now() < deadline, "{}", seen.len());
        let events = h.poll();
        let replication = events.iter().filter(|e| e.is_replication()).count();
        assert!(replication <= MAX_SYNC_EVENTS_PER_TICK);
        assert!(events.len() - replication <= MAX_EVENTS_PER_TICK);
        seen.extend(events);
        let _ = (a.poll(), b.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    let messages: Vec<_> = seen.iter().filter(|e| !e.is_replication()).collect();
    assert_eq!(messages.len(), 300);
}

#[test]
fn a_peer_with_bad_net_sync_frames_is_dropped() {
    let (mut h, port) = host();
    let raw_sync = |objects: Json| {
        let body =
            serde_json::to_vec(&json!({"t": "sync", "tick": 1, "objects": objects})).unwrap();
        let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
        bytes.extend(body);
        bytes
    };
    let cases = [
        // Clients never change ownership.
        frame(&Wire::Owner {
            object: "cube".into(),
            peer: 2,
        })
        .unwrap(),
        raw_sync(json!([])),
        raw_sync(json!([["bad id", [0, 0, 0], [0, 0, 0, 1]]])),
        raw_sync(json!([["", [0, 0, 0], [0, 0, 0, 1]]])),
        raw_sync(json!([["cube", [1e30, 0, 0], [0, 0, 0, 1]]])),
        raw_sync(json!([["cube", [20000, 0, 0], [0, 0, 0, 1]]])),
        raw_sync(json!([["cube", [0, 0, 0], [0, 0, 0, 0]]])),
        raw_sync(json!([["cube", [0, 0, 0], [0, 0, 1]]])),
        raw_sync(json!([["cube", [0, 0, null], [0, 0, 0, 1]]])),
        raw_sync(Json::Array(
            (0..=256)
                .map(|_| json!(["cube", [0, 0, 0], [0, 0, 0, 1]]))
                .collect(),
        )),
    ];
    for (id, bytes) in (2..).zip(cases) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| !h.is_empty());
        assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
    }
}

#[test]
fn a_host_with_bad_net_sync_frames_or_the_old_protocol_ends_the_session() {
    let cases: [Vec<Wire>; 4] = [
        vec![Wire::Welcome { v: 1, id: 2 }],
        vec![
            Wire::Welcome { v: PROTOCOL, id: 2 },
            Wire::Owner {
                object: "cube".into(),
                peer: 0,
            },
        ],
        vec![
            Wire::Welcome { v: PROTOCOL, id: 2 },
            // Poses claiming to come from this game itself.
            Wire::Sync {
                from: Some(2),
                tick: 1,
                objects: vec![("cube".into(), [0.0; 3], [0.0, 0.0, 0.0, 1.0])],
                velocities: Vec::new(),
            },
        ],
        vec![
            Wire::Welcome { v: PROTOCOL, id: 2 },
            Wire::Sync {
                from: Some(1),
                tick: 1,
                objects: vec![("cube".into(), [0.0; 3], [0.0; 4])],
                velocities: Vec::new(),
            },
        ],
    ];
    for wires in cases {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut a = join(port);
        let (mut raw, _) = listener.accept().unwrap();
        let bytes: Vec<u8> = wires.iter().flat_map(|w| frame(w).unwrap()).collect();
        raw.write_all(&bytes).unwrap();
        let [events] = pump([&mut a], |[a]| {
            a.iter().any(|e| {
                matches!(
                    e,
                    NetEvent::Status {
                        status: NetStatus::Offline,
                        ..
                    }
                )
            })
        });
        assert!(
            matches!(
                events.last().unwrap(),
                NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }
                    if error.contains("does not understand")
            ),
            "{events:?}"
        );
        assert!(!events.iter().any(NetEvent::is_replication), "{events:?}");
    }
}

fn at(x: f32) -> Transform {
    Transform {
        translation: [x, 0.0, 0.0],
        ..Transform::default()
    }
}

fn spawn(object: &str, x: f32) -> NetCommand {
    NetCommand::Spawn {
        object: object.into(),
        asset: "ball".into(),
        pose: at(x),
    }
}

fn spawned(from: u32, object: &str, x: f32) -> NetEvent {
    NetEvent::Spawn {
        from,
        object: object.into(),
        asset: "ball".into(),
        pose: at(x),
    }
}

fn despawned(from: u32, object: &str) -> NetEvent {
    NetEvent::Despawn {
        from,
        object: object.into(),
    }
}

fn despawn(object: &str) -> NetCommand {
    NetCommand::Despawn {
        object: object.into(),
    }
}

fn prefabs() -> NetCommand {
    NetCommand::Prefabs(Arc::new(["ball".to_owned()].into()))
}

fn spawning(events: &[NetEvent]) -> Vec<NetEvent> {
    events.iter().filter(|e| e.is_spawning()).cloned().collect()
}

#[test]
fn spawns_relay_and_only_the_controller_or_host_removes_them() {
    let (mut h, mut a, mut b, _) = session();
    h.apply(vec![prefabs()]);
    // A client's spawn reaches the host and is relayed with its sender.
    a.apply(vec![spawn("rot-net-2-1", 1.5)]);
    h.apply(vec![spawn("rot-net-1-1", -1.0)]);
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        h.len() == 1 && a.len() == 1 && b.len() == 2
    });
    assert_eq!(hs, [spawned(2, "rot-net-2-1", 1.5)]);
    assert_eq!(as_, [spawned(1, "rot-net-1-1", -1.0)]);
    assert!(has(&bs, &spawned(2, "rot-net-2-1", 1.5)));
    assert!(has(&bs, &spawned(1, "rot-net-1-1", -1.0)));

    // B controls neither, so the host ignores its removals. A removes its own.
    b.apply(vec![
        despawn("rot-net-2-1"),
        despawn("rot-net-1-1"),
        send(None, "end", Json::Null),
    ]);
    a.apply(vec![despawn("rot-net-2-1"), send(None, "end", Json::Null)]);
    let [hs, _, bs] = pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &message(2, "end", Json::Null))
            && has(h, &message(3, "end", Json::Null))
            && has(b, &message(2, "end", Json::Null))
    });
    assert_eq!(spawning(&hs), [despawned(2, "rot-net-2-1")]);
    assert_eq!(spawning(&bs), [despawned(2, "rot-net-2-1")]);

    // Once the host hands its object to B, B may remove it.
    h.apply(vec![NetCommand::Owner {
        object: "rot-net-1-1".into(),
        peer: 3,
    }]);
    b.apply(vec![despawn("rot-net-1-1")]);
    let [hs, as_] = pump([&mut h, &mut a], |[h, a]| {
        has(h, &despawned(3, "rot-net-1-1")) && has(a, &despawned(3, "rot-net-1-1"))
    });
    assert_eq!(spawning(&hs), [despawned(3, "rot-net-1-1")]);
    assert_eq!(spawning(&as_), [despawned(3, "rot-net-1-1")]);
}

#[test]
fn a_peer_with_a_forged_or_unknown_spawn_is_dropped() {
    let (mut h, port) = host();
    h.apply(vec![prefabs()]);
    let raw_spawn = |object: &str, asset: &str, pose: Json| {
        let body = serde_json::to_vec(
            &json!({"t": "spawn", "object": object, "asset": asset, "pose": pose}),
        )
        .unwrap();
        let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
        bytes.extend(body);
        bytes
    };
    let still = json!([[0, 0, 0], [0, 0, 0], [1, 1, 1]]);
    // Case n connects as peer n + 2.
    let cases = [
        // Another peer's ID, the host's, and other spellings of its own.
        raw_spawn("rot-net-9-1", "ball", still.clone()),
        raw_spawn("rot-net-1-1", "ball", still.clone()),
        raw_spawn("rot-net-04-1", "ball", still.clone()),
        raw_spawn("rot-net-5-0", "ball", still.clone()),
        raw_spawn("rot-net-+6-1", "ball", still.clone()),
        raw_spawn("ball", "ball", still.clone()),
        // A prefab the scene cannot spawn, and a malformed asset ID.
        raw_spawn("rot-net-8-1", "rocket", still.clone()),
        raw_spawn("rot-net-9-1", "bad asset", still.clone()),
        // Poses outside the transform limits or not numbers.
        raw_spawn(
            "rot-net-10-1",
            "ball",
            json!([[1e30, 0, 0], [0, 0, 0], [1, 1, 1]]),
        ),
        raw_spawn(
            "rot-net-11-1",
            "ball",
            json!([[0, 0, 0], [0, 0, 0], [0, 1, 1]]),
        ),
        raw_spawn(
            "rot-net-12-1",
            "ball",
            json!([[0, 0, null], [0, 0, 0], [1, 1, 1]]),
        ),
        raw_spawn("rot-net-13-1", "ball", json!([[0, 0, 0], [0, 0, 0]])),
        // A removal naming no valid ID.
        frame(&Wire::Despawn {
            from: None,
            object: "bad id".into(),
        })
        .unwrap(),
        // The same object twice.
        [
            raw_spawn("rot-net-15-1", "ball", still.clone()),
            raw_spawn("rot-net-15-1", "ball", still.clone()),
        ]
        .concat(),
    ];
    for (id, bytes) in (2..).zip(cases) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| has(h, &NetEvent::PeerLeft(id)));
        if id == 15 {
            // The first twin arrived; the peer leaving removed it again.
            let first = NetEvent::Spawn {
                from: 15,
                object: "rot-net-15-1".into(),
                asset: "ball".into(),
                pose: Transform::default(),
            };
            let gone = despawned(1, "rot-net-15-1");
            assert_eq!(hs, [first, NetEvent::PeerLeft(15), gone]);
        } else {
            assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
        }
    }
}

/// The players share 1,024. Past it a spawn is taken back, and its player
/// stays: another one may have filled the table.
#[test]
fn the_host_table_holds_at_most_1024_client_spawns() {
    let (mut h, mut a, mut b, _) = session();
    h.apply(vec![prefabs()]);
    let mut seen = Vec::new();
    for first in (1..=MAX_SPAWNED).step_by(64) {
        let spawns = (first..first + 64).map(|n| spawn(&format!("rot-net-2-{n}"), 0.0));
        a.apply(spawns.collect());
        let [hs, _, _] = pump([&mut h, &mut a, &mut b], |[h, _, _]| {
            spawning(h).len() == 64
        });
        seen.extend(hs);
    }
    assert_eq!(spawning(&seen).len(), MAX_SPAWNED);
    b.apply(vec![spawn("rot-net-3-1", 0.0)]);
    a.apply(vec![spawn("rot-net-2-1025", 0.0)]);
    let [hs, _, _] = pump([&mut h, &mut a, &mut b], |[_, a, b]| {
        has(a, &despawned(1, "rot-net-2-1025")) && has(b, &despawned(1, "rot-net-3-1"))
    });
    assert_eq!(hs, []);
    // The host has room of its own, and a player again once one is gone.
    h.apply(vec![spawn("rot-net-1-1", 0.0)]);
    a.apply(vec![despawn("rot-net-2-1")]);
    pump([&mut h, &mut a, &mut b], |[h, a, _]| {
        has(h, &despawned(2, "rot-net-2-1")) && has(a, &spawned(1, "rot-net-1-1", 0.0))
    });
    b.apply(vec![spawn("rot-net-3-2", 0.0)]);
    pump([&mut h, &mut a, &mut b], |[h, _, _]| {
        has(h, &spawned(3, "rot-net-3-2", 0.0))
    });
}

#[test]
fn a_late_joiner_gets_every_spawn_and_a_leaving_peers_objects_go() {
    let (mut h, port) = host();
    h.apply(vec![prefabs()]);
    let mut a = join(port);
    pump([&mut h, &mut a], |[_, a]| has(a, &NetEvent::PeerJoined(1)));
    a.apply(vec![spawn("rot-net-2-1", 2.0)]);
    h.apply(vec![
        spawn("rot-net-1-1", 1.0),
        spawn("rot-net-1-2", 3.0),
        despawn("rot-net-1-2"),
        NetCommand::Owner {
            object: "rot-net-1-1".into(),
            peer: 2,
        },
    ]);
    pump([&mut h, &mut a], |[h, a]| {
        has(h, &spawned(2, "rot-net-2-1", 2.0)) && has(a, &despawned(1, "rot-net-1-2"))
    });

    // B joins: after the peers, every live object, then the one whose
    // controller changed.
    let mut b = join(port);
    let [_, bs] = pump([&mut h, &mut b], |[_, b]| b.len() == 7);
    assert_eq!(
        bs,
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Connected, Some(3)),
            NetEvent::PeerJoined(1),
            NetEvent::PeerJoined(2),
            spawned(1, "rot-net-1-1", 1.0),
            spawned(2, "rot-net-2-1", 2.0),
            NetEvent::Owner {
                object: "rot-net-1-1".into(),
                peer: 2,
            },
        ]
    );

    // A leaves: everything it controls goes, in every game.
    drop(a);
    let gone = [
        NetEvent::PeerLeft(2),
        despawned(1, "rot-net-1-1"),
        despawned(1, "rot-net-2-1"),
    ];
    let [hs, bs] = pump([&mut h, &mut b], |[h, b]| h.len() == 3 && b.len() == 3);
    assert_eq!(hs, gone);
    assert_eq!(bs, gone);
}

#[test]
fn a_protocol_2_host_is_refused() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = join(port);
    let (mut raw, _) = listener.accept().unwrap();
    raw.write_all(&frame(&Wire::Welcome { v: 2, id: 2 }).unwrap())
        .unwrap();
    let [events] = pump([&mut a], |[a]| a.len() == 2);
    assert!(
        matches!(
            &events[1],
            NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }
                if error.contains("does not understand")
        ),
        "{events:?}"
    );
}

#[test]
fn a_protocol_4_host_is_refused() {
    // Protocol 4 had no Sync velocities.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = join(port);
    let (mut raw, _) = listener.accept().unwrap();
    raw.write_all(&frame(&Wire::Welcome { v: 4, id: 2 }).unwrap())
        .unwrap();
    let [events] = pump([&mut a], |[a]| a.len() == 2);
    assert!(
        matches!(
            &events[1],
            NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }
                if error.contains("does not understand")
        ),
        "{events:?}"
    );
}

#[test]
fn a_client_hands_a_hosts_spawns_to_the_engine_to_check() {
    // The engine ignores a bad spawn with one warning; the driver drops
    // only a host whose frames it cannot read or that name no sender.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = join(port);
    let (mut raw, _) = listener.accept().unwrap();
    let wires = [
        Wire::Welcome { v: PROTOCOL, id: 2 },
        spawn_wire(Some(1), "rot-net-7-1".into(), "rocket".into(), &at(1.0)),
        Wire::Despawn {
            from: Some(1),
            object: "x".into(),
        },
        spawn_wire(None, "rot-net-1-1".into(), "ball".into(), &at(1.0)),
    ];
    let bytes: Vec<u8> = wires.iter().flat_map(|w| frame(w).unwrap()).collect();
    raw.write_all(&bytes).unwrap();
    let [events] = pump([&mut a], |[a]| a.len() == 5);
    assert_eq!(
        events[2..4],
        [
            NetEvent::Spawn {
                from: 1,
                object: "rot-net-7-1".into(),
                asset: "rocket".into(),
                pose: at(1.0),
            },
            despawned(1, "x"),
        ]
    );
    assert!(matches!(
        &events[4],
        NetEvent::Status {
            status: NetStatus::Offline,
            ..
        }
    ));
}

fn set(object: &str, key: &str, value: Json) -> NetCommand {
    NetCommand::Value {
        object: object.into(),
        key: key.into(),
        value,
    }
}

fn valued(from: u32, object: &str, key: &str, value: Json) -> NetEvent {
    NetEvent::Value {
        from,
        object: object.into(),
        key: key.into(),
        value,
    }
}

fn values(events: &[NetEvent]) -> Vec<NetEvent> {
    events
        .iter()
        .filter(|e| matches!(e, NetEvent::Value { .. }))
        .cloned()
        .collect()
}

#[test]
fn values_reach_everyone_and_a_late_joiner_after_the_spawns() {
    let (mut h, mut a, mut b, port) = session();
    h.apply(vec![prefabs()]);
    // A sets a value on the ball it spawned; the host on a scene object.
    a.apply(vec![
        spawn("rot-net-2-1", 1.0),
        set("rot-net-2-1", "score", json!(3)),
    ]);
    h.apply(vec![set("capsule-1", "colour", json!([1, 0, 0.5]))]);
    let from_a = valued(2, "rot-net-2-1", "score", json!(3));
    let from_h = valued(1, "capsule-1", "colour", json!([1, 0, 0.5]));
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        has(h, &from_a) && has(a, &from_h) && has(b, &from_a) && has(b, &from_h)
    });
    assert_eq!(hs, [spawned(2, "rot-net-2-1", 1.0), from_a.clone()]);
    assert_eq!(as_, std::slice::from_ref(&from_h));
    // Each sender's frames keep their order: the spawn before its value.
    let spawn_at = bs.iter().position(|e| matches!(e, NetEvent::Spawn { .. }));
    let value_at = bs.iter().position(|e| *e == from_a);
    assert!(spawn_at < value_at, "{bs:?}");

    // Handed to B, the scene object keeps its value and B may add one.
    hand(&mut h, &mut a, &mut b, "capsule-1", 3);
    b.apply(vec![set("capsule-1", "name", json!("Blue"))]);
    let from_b = valued(3, "capsule-1", "name", json!("Blue"));
    pump([&mut h, &mut a, &mut b], |[h, a, _]| {
        has(h, &from_b) && has(a, &from_b)
    });

    // A late joiner hears every value after every spawn and handoff.
    let mut c = join(port);
    let [_, cs] = pump([&mut h, &mut c], |[_, c]| c.len() == 9);
    assert_eq!(
        cs[5..],
        [
            spawned(2, "rot-net-2-1", 1.0),
            from_h,
            from_b,
            from_a.clone(),
        ]
    );

    // Removing a value reaches everyone; a despawned object's values go.
    a.apply(vec![set("rot-net-2-1", "score", Json::Null)]);
    let removed = valued(2, "rot-net-2-1", "score", Json::Null);
    pump([&mut h, &mut b, &mut c], |[h, b, c]| {
        has(h, &removed) && has(b, &removed) && has(c, &removed)
    });
    a.apply(vec![
        set("rot-net-2-1", "lives", json!(2)),
        despawn("rot-net-2-1"),
    ]);
    pump([&mut h, &mut c], |[h, c]| {
        has(h, &despawned(2, "rot-net-2-1")) && has(c, &despawned(2, "rot-net-2-1"))
    });
    let mut d = join(port);
    let [_, ds] = pump([&mut h, &mut d], |[_, d]| d.len() == 8);
    assert_eq!(
        values(&ds),
        [
            valued(1, "capsule-1", "colour", json!([1, 0, 0.5])),
            valued(3, "capsule-1", "name", json!("Blue")),
        ]
    );
}

#[test]
fn a_peer_setting_a_value_it_does_not_control_is_dropped() {
    let (mut h, mut a, mut b, _) = session();
    // Sent after control moved back to the host: ignored, not forged.
    h.apply(vec![
        NetCommand::Owner {
            object: "capsule-2".into(),
            peer: 2,
        },
        NetCommand::Owner {
            object: "capsule-2".into(),
            peer: 1,
        },
    ]);
    a.apply(vec![
        set("capsule-2", "score", json!(1)),
        send(None, "end", Json::Null),
    ]);
    let [hs, _, bs] = pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &message(2, "end", Json::Null)) && has(b, &message(2, "end", Json::Null))
    });
    assert!(values(&hs).is_empty() && values(&bs).is_empty());
    // An object it never controlled: A is dropped and nothing is relayed.
    a.apply(vec![set("capsule-1", "score", json!(1))]);
    let [hs, bs] = pump([&mut h, &mut b], |[h, b]| {
        has(h, &NetEvent::PeerLeft(2)) && has(b, &NetEvent::PeerLeft(2))
    });
    assert_eq!(hs, [NetEvent::PeerLeft(2)]);
    assert_eq!(bs, [NetEvent::PeerLeft(2)]);
}

#[test]
fn a_peer_with_bad_values_is_dropped() {
    let (mut h, port) = host();
    h.apply(vec![prefabs()]);
    let raw_value = |id: &str, key: &str, data: Json| {
        let body =
            serde_json::to_vec(&json!({"t": "value", "id": id, "key": key, "data": data})).unwrap();
        let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
        bytes.extend(body);
        bytes
    };
    let long_key = "k".repeat(33);
    // Peer n spawns its own ball, then sends a bad value for it.
    let cases: Vec<(u32, &str, Json)> = vec![
        (2, "", json!(1)),
        (3, &long_key, json!(1)),
        (4, "k", json!("x".repeat(257))),
        (5, "k", json!([1, 2, 3, 4, 5])),
        (6, "k", json!([])),
        (7, "k", json!(["a"])),
        (8, "k", json!({"a": 1})),
        (9, "k", json!([[1]])),
    ];
    for (id, key, data) in cases {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        let object = format!("rot-net-{id}-1");
        let wire = spawn_wire(None, object.clone(), "ball".into(), &at(0.0));
        let mut bytes = frame(&wire).unwrap();
        bytes.extend(raw_value(&object, key, data));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| has(h, &NetEvent::PeerLeft(id)));
        assert!(values(&hs).is_empty(), "peer {id}: {hs:?}");
    }
    // A malformed object ID, and one key too many on one object.
    let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
    pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(10)));
    raw.write_all(&raw_value("bad id", "k", json!(1))).unwrap();
    pump([&mut h], |[h]| has(h, &NetEvent::PeerLeft(10)));
    let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
    pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(11)));
    let wire = spawn_wire(None, "rot-net-11-1".into(), "ball".into(), &at(0.0));
    let mut bytes = frame(&wire).unwrap();
    for key in 0..=MAX_SENT_VALUES {
        bytes.extend(raw_value("rot-net-11-1", &key.to_string(), json!(key)));
    }
    raw.write_all(&bytes).unwrap();
    let [hs] = pump([&mut h], |[h]| has(h, &NetEvent::PeerLeft(11)));
    assert_eq!(values(&hs).len(), MAX_SENT_VALUES);
}

/// The players share 32 values on an object, also with those who left. One
/// past that is taken back from its player, who stays, and the host keeps
/// room of its own.
#[test]
fn values_other_players_added_leave_the_host_room_and_drop_nobody() {
    let (mut h, mut a, mut b, port) = session();
    hand(&mut h, &mut a, &mut b, "cube", 2);
    let keys = |first: &str| -> Vec<NetCommand> {
        let key = |n: usize| set("cube", &format!("{first}{n}"), json!(n));
        (0..MAX_SENT_VALUES).map(key).collect()
    };
    a.apply(keys("a"));
    let full = valued(2, "cube", "a31", json!(31));
    pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &full) && has(b, &full)
    });
    drop(a);
    let mut c = join(port);
    pump([&mut h, &mut b, &mut c], |[h, _, c]| {
        has(h, &NetEvent::PeerLeft(2)) && has(c, &full)
    });
    hand(&mut h, &mut b, &mut c, "cube", 3);
    // A key that is there can be changed.
    b.apply(vec![
        set("cube", "b", json!(1)),
        set("cube", "a0", json!("b")),
    ]);
    let changed = valued(3, "cube", "a0", json!("b"));
    let [hs, _, cs] = pump([&mut h, &mut b, &mut c], |[h, b, c]| {
        has(h, &changed) && has(c, &changed) && has(b, &valued(1, "cube", "b", Json::Null))
    });
    assert_eq!((hs, cs), (vec![changed.clone()], vec![changed]));
    hand(&mut h, &mut b, &mut c, "cube", 1);
    h.apply(keys("h"));
    let own = valued(1, "cube", "h31", json!(31));
    pump([&mut h, &mut b, &mut c], |[_, b, c]| {
        has(b, &own) && has(c, &own)
    });
    // One less of theirs, and a player may add one again.
    h.apply(vec![set("cube", "a1", Json::Null)]);
    hand(&mut h, &mut b, &mut c, "cube", 4);
    c.apply(vec![set("cube", "c", json!(2))]);
    let added = valued(4, "cube", "c", json!(2));
    pump([&mut h, &mut b, &mut c], |[h, b, _]| {
        has(h, &added) && has(b, &added)
    });
}

/// A player who sets a refused key again, before it hears of the refusal,
/// has the value that the others have in the end.
#[test]
fn a_value_accepted_after_a_refusal_reaches_its_player_too() {
    let (mut h, mut a, mut b, _) = session();
    hand(&mut h, &mut a, &mut b, "cube", 2);
    let key = |n: usize| set("cube", &format!("a{n}"), json!(n));
    a.apply((0..MAX_SENT_VALUES).map(key).collect());
    let full = valued(2, "cube", "a31", json!(31));
    pump([&mut h, &mut a, &mut b], |[_, _, b]| has(b, &full));
    drop(a);
    pump([&mut h, &mut b], |[_, b]| has(b, &NetEvent::PeerLeft(2)));
    h.apply(vec![NetCommand::Owner {
        object: "cube".into(),
        peer: 3,
    }]);
    pump([&mut h, &mut b], |[_, b]| {
        has(
            b,
            &NetEvent::Owner {
                object: "cube".into(),
                peer: 3,
            },
        )
    });
    // All of it is under way before the first answer.
    b.apply(vec![
        set("cube", "x", json!(1)),
        set("cube", "a0", Json::Null),
        set("cube", "x", json!(2)),
        set("cube", "x", json!(3)),
    ]);
    let last = valued(3, "cube", "x", json!(3));
    let [hs, bs] = pump([&mut h, &mut b], |[h, b]| {
        has(h, &last) && values(b).len() >= 3
    });
    assert_eq!(values(&hs).last(), Some(&last));
    let own = |value| valued(1, "cube", "x", value);
    assert_eq!(values(&bs), [own(Json::Null), own(json!(2)), own(json!(3))]);
    // Once it has read all that, its values are not sent back any more: it
    // may have set another meanwhile.
    let echoes = |h: &mut NetDriver| match &mut h.role {
        Role::Host(host) => host.conn(3).unwrap().refused.len(),
        _ => unreachable!("it hosts"),
    };
    // The next ping is due.
    let later = h.clock.now() + PING_INTERVAL;
    h.clock = Clock(Arc::new(move || later));
    let deadline = Instant::now() + Duration::from_secs(60);
    while echoes(&mut h) > 0 {
        assert!(Instant::now() < deadline, "it never stopped");
        h.poll();
        b.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    b.apply(vec![
        set("cube", "x", json!(4)),
        send(None, "end", Json::Null),
    ]);
    pump([&mut h, &mut b], |[h, _]| {
        has(h, &message(3, "end", Json::Null))
    });
    h.apply(vec![send(None, "end", Json::Null)]);
    let [_, bs] = pump([&mut h, &mut b], |[_, b]| {
        has(b, &message(1, "end", Json::Null))
    });
    assert_eq!(values(&bs), []);
}

#[test]
fn a_sync_from_a_peer_that_does_not_control_the_object_is_not_relayed() {
    let (mut h, mut a, mut b, _) = session();
    a.apply(vec![
        NetCommand::Sync {
            tick: 1,
            objects: vec![pose("cube", 1.0), pose("ball", 2.0)],
        },
        send(None, "end", Json::Null),
    ]);
    let [hs, _, bs] = pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &message(2, "end", Json::Null)) && has(b, &message(2, "end", Json::Null))
    });
    // Ignored, not dropped: the message after it still arrived.
    assert_eq!(hs, [message(2, "end", Json::Null)]);
    assert_eq!(bs, [message(2, "end", Json::Null)]);
    // Handed the cube, A's poses of it pass and the ball's still do not.
    hand(&mut h, &mut a, &mut b, "cube", 2);
    a.apply(vec![NetCommand::Sync {
        tick: 2,
        objects: vec![pose("cube", 1.0), pose("ball", 2.0)],
    }]);
    let expected = synced(2, 2, vec![pose("cube", 1.0)]);
    let [hs, bs] = pump([&mut h, &mut b], |[h, b]| !h.is_empty() && !b.is_empty());
    assert_eq!(hs, std::slice::from_ref(&expected));
    assert_eq!(bs, [expected]);
}

// Discovery. Every test announces on a port the system hands out and
// searches only 127.0.0.1, so no datagram leaves this computer.

use discovery::{
    decode_answer, decode_request, encode_answer, encode_request, Announcer, Answer, Reply,
    Request, MAX_ANSWERS_PER_SECOND, MAX_ANSWER_BYTES, REQUEST_BYTES,
};
use std::net::UdpSocket;

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn request(protocol: u32, key: u64) -> Vec<u8> {
    encode_request(&Request {
        protocol,
        key,
        search: 7,
    })
}

fn answer(name: &str) -> Answer {
    Answer {
        protocol: PROTOCOL,
        key: game_key("Game"),
        search: 7,
        host: 9,
        port: 7777,
        peers: 2,
        max_peers: 32,
        name: name.into(),
    }
}

/// A host of `game` on loopback that announces as `name`, its TCP port and
/// the UDP port it answers on.
fn announcing(game: &str, name: &str) -> (NetDriver, u16, u16) {
    let mut driver = NetDriver::new(Discovery::with_targets(game, 0, Vec::new()));
    driver.apply(vec![
        NetCommand::Host {
            address: "127.0.0.1".into(),
            port: 0,
        },
        NetCommand::Announce(Some(name.into())),
    ]);
    assert_eq!(driver.poll(), [status(NetStatus::Hosting, Some(1))]);
    let tcp = driver.local_port().unwrap();
    let udp = driver.announce_port().unwrap();
    (driver, tcp, udp)
}

fn searcher(game: &str, targets: &[u16]) -> NetDriver {
    let targets = targets.iter().map(|&port| loopback(port)).collect();
    NetDriver::new(Discovery::with_targets(game, 0, targets))
}

fn search(driver: &mut NetDriver, seconds: f32) {
    driver.apply(vec![NetCommand::Search {
        duration: Duration::from_secs_f32(seconds),
    }]);
}

fn found(events: &[NetEvent]) -> Vec<&NetEvent> {
    events
        .iter()
        .filter(|event| matches!(event, NetEvent::Found { .. }))
        .collect()
}

#[test]
fn discovery_datagrams_round_trip_and_reject_every_malformed_case() {
    let key = game_key("Game");
    let wanted = Request {
        protocol: PROTOCOL,
        key,
        search: 7,
    };
    let bytes = encode_request(&wanted);
    assert_eq!(bytes.len(), REQUEST_BYTES);
    assert_eq!(decode_request(&bytes), Some(wanted));
    // Wrong length, magic or kind; an answer is not a request.
    let mut longer = bytes.clone();
    longer.push(0);
    let mut magic = bytes.clone();
    magic[0] ^= 1;
    let mut kind = bytes.clone();
    kind[4] = 2;
    for bad in [
        &bytes[..0],
        &bytes[..20],
        &bytes[..31],
        &longer,
        &magic,
        &kind,
    ] {
        assert_eq!(decode_request(bad), None, "{bad:?}");
    }
    assert_eq!(
        decode_request(&encode_answer(&answer("Room")).unwrap()),
        None
    );

    let longest = answer(&"n".repeat(48));
    let bytes = encode_answer(&longest).unwrap();
    assert_eq!(bytes.len(), MAX_ANSWER_BYTES);
    assert!(bytes.len() <= 3 * REQUEST_BYTES && bytes.len() <= 256);
    assert_eq!(decode_answer(&bytes), Some(longest));
    assert_eq!(
        decode_answer(&encode_answer(&answer("é")).unwrap()),
        Some(answer("é"))
    );
    // Answers outside the limits are never built.
    for bad in [
        answer(""),
        answer(&"n".repeat(49)),
        answer("a\nb"),
        Answer {
            port: 0,
            ..answer("Room")
        },
        Answer {
            peers: 0,
            ..answer("Room")
        },
        Answer {
            peers: 33,
            ..answer("Room")
        },
    ] {
        assert_eq!(encode_answer(&bad), None, "{bad:?}");
    }
    // Every field of a received answer is checked.
    let good = encode_answer(&answer("Room")).unwrap();
    let name_at = good.len() - 4;
    let edit = |at: usize, value: u8| {
        let mut bytes = good.clone();
        bytes[at] = value;
        bytes
    };
    let mut longer = good.clone();
    longer.push(b'x');
    let mut oversized = encode_answer(&answer(&"n".repeat(48))).unwrap();
    oversized.push(b'x');
    oversized[name_at - 1] = 49;
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("header only", good[..21].to_vec()),
        ("no name", good[..name_at].to_vec()),
        ("truncated name", good[..good.len() - 1].to_vec()),
        ("trailing byte", longer),
        ("past the size bound", oversized),
        ("magic", edit(1, b'x')),
        ("kind", edit(4, 1)),
        ("port zero", {
            let mut bytes = edit(25, 0);
            bytes[26] = 0;
            bytes
        }),
        ("no peers", edit(27, 0)),
        ("more peers than room", edit(27, 33)),
        ("name length zero", edit(name_at - 1, 0)),
        ("name length too long", edit(name_at - 1, 5)),
        ("name not UTF-8", edit(name_at, 0xff)),
        ("control character", edit(name_at, b'\n')),
        ("a request", request(PROTOCOL, key)),
    ];
    for (case, bytes) in cases {
        assert_eq!(decode_answer(&bytes), None, "{case}");
    }
}

#[test]
fn a_search_finds_an_announcing_host_with_its_port_name_and_counts() {
    let (mut h, tcp, udp) = announcing("Game", "Ada's room");
    let mut a = join(tcp);
    pump([&mut h, &mut a], |[h, _]| has(h, &NetEvent::PeerJoined(2)));
    let mut s = searcher("Game", &[udp]);
    search(&mut s, 1.0);
    let [_, _, seen] = pump([&mut h, &mut a, &mut s], |[_, _, s]| {
        has(s, &NetEvent::SearchDone)
    });
    // Three requests went out; the host is reported once, then the end.
    assert_eq!(
        seen,
        [
            NetEvent::Found {
                address: "127.0.0.1".into(),
                port: tcp,
                name: "Ada's room".into(),
                peers: 2,
                max_peers: MAX_PEERS as u32,
            },
            NetEvent::SearchDone,
        ]
    );
    // A second search reports it again, under its new name.
    h.apply(vec![NetCommand::Announce(Some("Renamed".into()))]);
    search(&mut s, 0.5);
    let [_, _, seen] = pump([&mut h, &mut a, &mut s], |[_, _, s]| {
        has(s, &NetEvent::SearchDone)
    });
    assert!(
        matches!(&found(&seen)[..], [NetEvent::Found { name, .. }] if name == "Renamed"),
        "{seen:?}"
    );

    // Announcing stops on request and when the session ends.
    h.apply(vec![NetCommand::Announce(None)]);
    assert_eq!(h.announce_port(), None);
    h.apply(vec![NetCommand::Announce(Some("Again".into()))]);
    assert!(h.announce_port().is_some());
    h.apply(vec![NetCommand::Leave]);
    assert_eq!(h.announce_port(), None);
    // Only a host announces.
    a.apply(vec![NetCommand::Announce(Some("Client".into()))]);
    assert_eq!(a.announce_port(), None);
}

#[test]
fn a_search_skips_other_games_other_protocols_and_bad_answers() {
    let (mut other, _, udp) = announcing("Other Game", "Elsewhere");
    let mut s = searcher("Game", &[udp]);
    search(&mut s, 0.5);
    let [_, seen] = pump([&mut other, &mut s], |[_, s]| has(s, &NetEvent::SearchDone));
    assert_eq!(seen, [NetEvent::SearchDone]);

    // A fake host answers each request with another protocol, another
    // search's number, another game's key and two bad datagrams.
    let fake = UdpSocket::bind("127.0.0.1:0").unwrap();
    fake.set_nonblocking(true).unwrap();
    let mut s = searcher("Game", &[fake.local_addr().unwrap().port()]);
    search(&mut s, 0.5);
    let mut seen = Vec::new();
    let mut asked_count = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !has(&seen, &NetEvent::SearchDone) {
        assert!(Instant::now() < deadline);
        let mut buffer = [0; 64];
        if let Ok((length, from)) = fake.recv_from(&mut buffer) {
            asked_count += 1;
            let asked = decode_request(&buffer[..length]).unwrap();
            assert_eq!((asked.protocol, asked.key), (PROTOCOL, game_key("Game")));
            let reply = |answer: Answer| encode_answer(&answer).unwrap();
            for bytes in [
                reply(Answer {
                    protocol: PROTOCOL + 1,
                    search: asked.search,
                    ..answer("Future")
                }),
                reply(Answer {
                    search: asked.search.wrapping_add(1),
                    ..answer("Stale")
                }),
                reply(Answer {
                    key: game_key("Other Game"),
                    search: asked.search,
                    ..answer("Elsewhere")
                }),
                b"hello".to_vec(),
                vec![0; MAX_ANSWER_BYTES + 1],
            ] {
                fake.send_to(&bytes, from).unwrap();
            }
        }
        seen.extend(s.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    // The request went out three times, 300 ms apart; one warning covers
    // the whole search, however many bad datagrams came back.
    assert!(asked_count >= 2, "{asked_count}");
    assert_eq!(
        seen,
        [
            NetEvent::Warning(
                "Ignored network search answers this game does not understand".into()
            ),
            NetEvent::SearchDone,
        ]
    );
}

#[test]
fn a_loopback_host_answers_only_loopback_and_at_most_20_a_second() {
    let mut announcer = Announcer::bind(true, 0, "Room".into()).unwrap();
    let key = game_key("Game");
    // Past the window that began with the host, so that the first answer
    // begins one at exactly this moment.
    let now = Instant::now() + Duration::from_secs(1);
    let ask = |announcer: &mut Announcer, bytes: &[u8], from: SocketAddr, at: Instant| {
        announcer.answer(bytes, from, key, 7777, 3, at)
    };
    let stranger = SocketAddr::from(([192, 168, 1, 9], 5000));
    let good = request(PROTOCOL, key);
    assert_eq!(ask(&mut announcer, &good, stranger, now), Reply::Ignore);
    assert_eq!(
        ask(
            &mut announcer,
            &request(PROTOCOL + 1, key),
            loopback(5000),
            now
        ),
        Reply::Ignore
    );
    assert_eq!(
        ask(
            &mut announcer,
            &request(PROTOCOL, game_key("Other")),
            loopback(5000),
            now
        ),
        Reply::Ignore
    );
    assert_eq!(
        ask(&mut announcer, b"junk", loopback(5000), now),
        Reply::Bad
    );
    let Reply::Send(bytes) = ask(&mut announcer, &good, loopback(5000), now) else {
        panic!("a loopback request is answered");
    };
    assert!(bytes.len() <= 3 * good.len());
    let reply = decode_answer(&bytes).unwrap();
    assert_eq!((reply.port, reply.peers, reply.search), (7777, 3, 7));
    // A flood within one second gets 20 answers in all, then none.
    let sent = (0..100)
        .filter(|_| {
            matches!(
                ask(&mut announcer, &good, loopback(5000), now),
                Reply::Send(_)
            )
        })
        .count();
    assert_eq!(sent + 1, MAX_ANSWERS_PER_SECOND as usize);
    let later = now + Duration::from_millis(999);
    assert_eq!(
        ask(&mut announcer, &good, loopback(5000), later),
        Reply::Ignore
    );
    let next = now + Duration::from_secs(1);
    assert!(matches!(
        ask(&mut announcer, &good, loopback(5000), next),
        Reply::Send(_)
    ));
}

#[test]
fn a_second_announcer_on_a_taken_port_warns_and_keeps_its_session() {
    let (_first, _, udp) = announcing("Game", "First");
    let mut second = NetDriver::new(Discovery::with_targets("Game", udp, Vec::new()));
    second.apply(vec![
        NetCommand::Host {
            address: "127.0.0.1".into(),
            port: 0,
        },
        NetCommand::Announce(Some("Second".into())),
    ]);
    let events = second.poll();
    assert_eq!(events[0], status(NetStatus::Hosting, Some(1)));
    assert!(
        matches!(&events[1..], [NetEvent::Warning(text)] if text.contains("Only one game")),
        "{events:?}"
    );
    assert!(second.local_port().is_some());
    assert_eq!(second.announce_port(), None);
}

#[test]
fn a_driver_without_a_game_cannot_announce_the_empty_key() {
    let mut driver = NetDriver::default();
    driver.apply(vec![
        NetCommand::Host {
            address: "127.0.0.1".into(),
            port: 0,
        },
        NetCommand::Announce(Some("Untitled".into())),
    ]);
    assert_eq!(driver.poll(), [status(NetStatus::Hosting, Some(1))]);
    assert!(driver.local_port().is_some());
    assert_eq!(driver.announce_port(), None);
    search(&mut driver, 0.5);
    assert_eq!(driver.poll(), [NetEvent::SearchDone]);
    assert!(driver.search.is_none());
}

#[test]
fn a_driver_without_targets_sends_nothing_and_still_ends_its_search() {
    let mut driver = NetDriver::default();
    assert!(driver.poll().is_empty());
    search(&mut driver, 0.5);
    let [seen] = pump([&mut driver], |[seen]| has(seen, &NetEvent::SearchDone));
    assert_eq!(seen, [NetEvent::SearchDone]);
}
