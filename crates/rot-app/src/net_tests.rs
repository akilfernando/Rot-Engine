//! The driver over loopback. Every test listens on port 0 and reads the
//! port it got, so parallel runs never collide.
use super::*;
use serde_json::json;
use std::time::Instant;

fn status(status: NetStatus, id: Option<u32>) -> NetEvent {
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

fn host() -> (NetDriver, u16) {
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
fn pump<const N: usize>(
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

fn has(events: &[NetEvent], event: &NetEvent) -> bool {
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
    })
    .unwrap();
    let deep = frame(&Wire::Msg {
        from: None,
        to: None,
        name: "deep".into(),
        data: json!({"a": {"b": {"c": {"d": 1}}}}),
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
    let events = a.poll();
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
    pump([&mut h, &mut a], |[h, _]| !h.is_empty());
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

#[test]
fn net_sync_frames_relay_and_only_the_host_hands_out_objects() {
    let (mut h, mut a, mut b, _) = session();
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
fn net_sync_frames_have_their_own_tick_limit() {
    let (mut h, mut a, mut b, _) = session();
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
            },
        ],
        vec![
            Wire::Welcome { v: PROTOCOL, id: 2 },
            Wire::Sync {
                from: Some(1),
                tick: 1,
                objects: vec![("cube".into(), [0.0; 3], [0.0; 4])],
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

#[test]
fn the_host_table_holds_at_most_1024_client_spawns() {
    let (mut h, port) = host();
    h.apply(vec![prefabs()]);
    let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
    pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(2)));
    let frames: Vec<u8> = (1..=MAX_SPAWNED as u64 + 1)
        .flat_map(|n| {
            let wire = spawn_wire(None, format!("rot-net-2-{n}"), "ball".into(), &at(0.0));
            frame(&wire).unwrap()
        })
        .collect();
    // Written beside the polls, so a full socket buffer cannot stall it.
    let writer = std::thread::spawn(move || {
        raw.write_all(&frames).unwrap();
        raw
    });
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !has(&seen, &NetEvent::PeerLeft(2)) {
        assert!(Instant::now() < deadline, "{}", seen.len());
        let events = h.poll();
        assert!(spawning(&events).len() <= MAX_SPAWN_EVENTS_PER_TICK);
        seen.extend(events);
        std::thread::sleep(Duration::from_millis(1));
    }
    let spawns = seen
        .iter()
        .filter(|e| matches!(e, NetEvent::Spawn { .. }))
        .count();
    assert_eq!(spawns, MAX_SPAWNED);
    drop(writer.join().unwrap());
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
