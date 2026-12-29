//! Scene loads the session's host chooses, over loopback. Every game
//! listens on 127.0.0.1 port 0 or joins that port; nothing announces or
//! searches.
use super::message_tests::{join, session};
use super::tests::{has, host, pump, status};
use super::*;
use std::sync::Mutex;

fn load(scene: &str) -> NetCommand {
    NetCommand::LoadScene {
        scene: scene.into(),
    }
}

fn loading(generation: u32, scene: &str) -> NetEvent {
    NetEvent::LoadScene {
        generation,
        scene: scene.into(),
    }
}

fn ready(peer: u32, scene: &str) -> NetEvent {
    NetEvent::SceneReady {
        peer,
        scene: scene.into(),
    }
}

fn loaded(scene: &str, waiting: &[u32]) -> NetEvent {
    NetEvent::SceneLoaded {
        scene: scene.into(),
        waiting: waiting.to_vec(),
    }
}

fn send(name: &str) -> NetCommand {
    NetCommand::Send {
        to: None,
        name: name.into(),
        payload: Json::Null,
    }
}

fn heard(from: u32, name: &str) -> NetEvent {
    NetEvent::Message {
        from,
        name: name.into(),
        payload: Json::Null,
    }
}

/// Like `pump`, but each game whose poll hands it a load reports it
/// loaded at once, as a game that installs the scene between two ticks.
/// `holding` games are left loading.
fn pump_loading<const N: usize>(
    drivers: [&mut NetDriver; N],
    holding: [bool; N],
    done: impl Fn(&[Vec<NetEvent>; N]) -> bool,
) -> [Vec<NetEvent>; N] {
    let mut seen = std::array::from_fn(|_| Vec::new());
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut drivers = drivers;
    while !done(&seen) {
        assert!(Instant::now() < deadline, "timed out with {seen:?}");
        for ((driver, seen), holding) in drivers.iter_mut().zip(&mut seen).zip(holding) {
            let events = driver.poll();
            let handed = matches!(events.last(), Some(NetEvent::LoadScene { .. }));
            seen.extend(events);
            if handed && !holding {
                driver.scene_ready();
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

#[test]
fn a_load_reaches_every_game_and_the_session_carries_on() {
    let (mut h, mut a, mut b, _) = session();
    h.apply(vec![load("two")]);
    let [hs, as_, bs] = pump_loading([&mut h, &mut a, &mut b], [false; 3], |[h, a, b]| {
        has(h, &loaded("two", &[])) && has(a, &loaded("two", &[])) && has(b, &loaded("two", &[]))
    });
    // Each game hears the load, then the host hears each game ready and
    // tells every game once all are.
    assert_eq!(hs[0], loading(1, "two"));
    assert!(has(&hs, &ready(2, "two")) && has(&hs, &ready(3, "two")));
    assert_eq!(hs.last(), Some(&loaded("two", &[])));
    assert_eq!(as_, [loading(1, "two"), loaded("two", &[])]);
    assert_eq!(bs, [loading(1, "two"), loaded("two", &[])]);
    // Nobody left and the session still relays.
    a.apply(vec![send("after")]);
    let [hs, _, bs] = pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &heard(2, "after")) && has(b, &heard(2, "after"))
    });
    for events in [&hs, &bs] {
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, NetEvent::PeerLeft(_) | NetEvent::Status { .. })),
            "{events:?}"
        );
    }
    // A second load is numbered 2.
    h.apply(vec![load("one")]);
    let [_, as_, _] = pump_loading([&mut h, &mut a, &mut b], [false; 3], |[h, ..]| {
        has(h, &loaded("one", &[]))
    });
    assert_eq!(as_[0], loading(2, "one"));
}

#[test]
fn messages_from_the_scene_a_game_is_leaving_are_dropped_and_counted() {
    let (mut h, mut a, mut b, _) = session();
    h.apply(vec![load("two")]);
    // `a` sends before it reads the load: the host has moved on and drops
    // it.
    a.apply(vec![send("stale")]);
    // The host itself, still in the old scene until its next tick, sends
    // nothing either.
    h.apply(vec![send("host-stale")]);
    let [hs, as_, bs] = pump_loading(
        [&mut h, &mut a, &mut b],
        [false, true, false],
        |[h, a, _]| has(h, &NetEvent::Dropped(1)) && has(a, &loading(1, "two")),
    );
    assert!(!has(&hs, &heard(2, "stale")) && !has(&bs, &heard(2, "stale")));
    assert!(!has(&as_, &heard(1, "host-stale")));
    // While it loads, `a` sends nothing from the old scene and counts it.
    a.apply(vec![send("loading")]);
    assert_eq!(a.poll(), [NetEvent::Dropped(1)]);
    // Once loaded, its messages reach the others again; the first frame
    // the others hear from it is this one.
    a.scene_ready();
    a.apply(vec![send("fresh")]);
    let [hs, _, bs] = pump_loading([&mut h, &mut a, &mut b], [false; 3], |[h, _, b]| {
        has(h, &heard(2, "fresh")) && has(b, &heard(2, "fresh"))
    });
    for events in [&hs, &bs] {
        assert!(!has(events, &heard(2, "stale")) && !has(events, &heard(2, "loading")));
    }
}

#[test]
fn a_game_that_cannot_load_leaves_with_the_reason() {
    let (mut h, mut a, mut b, _) = session();
    h.apply(vec![load("two")]);
    let [_, as_, _] = pump_loading(
        [&mut h, &mut a, &mut b],
        [false, true, false],
        |[_, a, _]| has(a, &loading(1, "two")),
    );
    assert_eq!(as_, [loading(1, "two")]);
    a.scene_failed("the scene file is missing");
    let events = a.poll();
    assert!(
        matches!(&events[..], [NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }]
            if error == "could not load the host's scene two: the scene file is missing"),
        "{events:?}"
    );
    let [hs, _] = pump_loading([&mut h, &mut b], [false; 2], |[h, b]| {
        has(h, &loaded("two", &[])) && has(b, &NetEvent::PeerLeft(2))
    });
    let failed = NetEvent::SceneFailed {
        peer: 2,
        scene: "two".into(),
        error: "the scene file is missing".into(),
    };
    let at = |event: &NetEvent| hs.iter().position(|e| e == event).unwrap();
    // Failed, then left, and the load finishes for the games that loaded.
    assert!(at(&failed) < at(&NetEvent::PeerLeft(2)));
    assert!(at(&NetEvent::PeerLeft(2)) < at(&loaded("two", &[])));
}

#[test]
fn a_game_that_joins_after_a_load_loads_the_scene_before_it_counts_as_a_peer() {
    let (mut h, port) = host();
    let mut a = join(port);
    pump([&mut h, &mut a], |[h, _]| has(h, &NetEvent::PeerJoined(2)));
    h.apply(vec![
        NetCommand::Prefabs(Arc::new(["ball".to_owned()].into())),
        NetCommand::Spawn {
            object: "rot-net-1-1".into(),
            asset: "ball".into(),
            pose: Transform::default(),
        },
        load("two"),
    ]);
    pump_loading([&mut h, &mut a], [false; 2], |[h, a]| {
        has(h, &loaded("two", &[])) && has(a, &loaded("two", &[]))
    });
    let mut b = join(port);
    let [hs, as_, bs] = pump_loading(
        [&mut h, &mut a, &mut b],
        [false, false, true],
        |[_, _, b]| has(b, &loading(1, "two")),
    );
    // `b` is told the session's scene; the others do not hear of it yet.
    assert_eq!(
        bs,
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Connected, Some(3)),
            NetEvent::PeerJoined(1),
            NetEvent::PeerJoined(2),
            loading(1, "two"),
        ]
    );
    assert!(!has(&hs, &NetEvent::PeerJoined(3)) && !has(&as_, &NetEvent::PeerJoined(3)));
    // Loaded, it joins: the host hears it ready and joined, `a` hears it
    // joined, and `b` hears the load finished. The spawn ended with the old
    // scene, so `b` hears of none.
    b.scene_ready();
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        has(h, &NetEvent::PeerJoined(3)) && has(a, &NetEvent::PeerJoined(3)) && !b.is_empty()
    });
    assert_eq!(hs, [ready(3, "two"), NetEvent::PeerJoined(3)]);
    assert_eq!(as_, [NetEvent::PeerJoined(3)]);
    assert_eq!(bs, [loaded("two", &[])]);
}

#[test]
fn a_client_cannot_start_a_load_or_finish_one_with_a_hand_built_frame() {
    let (mut h, port) = host();
    let frames = [
        frame(&Wire::Scene {
            g: 1,
            scene: "two".into(),
        })
        .unwrap(),
        frame(&Wire::Ready {
            g: 1,
            waiting: Vec::new(),
        })
        .unwrap(),
        // A load the host never started.
        frame(&Wire::Loaded { g: 1, error: None }).unwrap(),
        frame(&Wire::Loaded { g: 0, error: None }).unwrap(),
    ];
    for (id, bytes) in (2..).zip(frames) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| !h.is_empty());
        assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
    }
    // A failure reason past its limit, or a second report of one load.
    h.apply(vec![load("two")]);
    assert_eq!(h.poll(), [loading(1, "two")]);
    let long = "e".repeat(MAX_LOAD_ERROR_BYTES + 1);
    for (id, bytes) in (6..).zip([
        frame(&Wire::Loaded {
            g: 1,
            error: Some(long),
        })
        .unwrap(),
        [
            frame(&Wire::Loaded { g: 1, error: None }).unwrap(),
            frame(&Wire::Loaded { g: 1, error: None }).unwrap(),
        ]
        .concat(),
    ]) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        // It joins into a loaded session, so it is not yet a peer.
        let mut admitted = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while !admitted {
            assert!(Instant::now() < deadline);
            assert!(h.poll().is_empty());
            admitted = matches!(&h.role, Role::Host(host) if host.admitting.contains(&id));
        }
        raw.write_all(&bytes).unwrap();
        let present = |h: &NetDriver| matches!(&h.role, Role::Host(host) if host.peers.iter().any(|p| p.id == id));
        let mut hs = Vec::new();
        while present(&h) {
            assert!(Instant::now() < deadline, "{hs:?}");
            hs.extend(h.poll());
            std::thread::sleep(Duration::from_millis(1));
        }
        // The first was never a peer, so nobody hears it leave; the second
        // was admitted by its first report and dropped for the repeat.
        let expected: &[NetEvent] = if id == 6 {
            &[]
        } else {
            &[
                NetEvent::SceneReady {
                    peer: 7,
                    scene: "two".into(),
                },
                NetEvent::PeerJoined(7),
                NetEvent::PeerLeft(7),
            ]
        };
        assert_eq!(hs, expected, "peer {id}");
    }
}

#[test]
fn a_host_from_another_session_cannot_reload_an_old_scene() {
    // A load numbered no later than the one this game has is refused.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = join(port);
    let (mut raw, _) = listener.accept().unwrap();
    let mut sent = frame(&Wire::Welcome { v: PROTOCOL, id: 2 }).unwrap();
    for g in [1, 1] {
        sent.extend(
            frame(&Wire::Scene {
                g,
                scene: "two".into(),
            })
            .unwrap(),
        );
    }
    raw.write_all(&sent).unwrap();
    let [events] = pump([&mut a], |[a]| a.len() == 3);
    assert_eq!(events[2], loading(1, "two"));
    let [events] = pump([&mut a], |[a]| !a.is_empty());
    assert!(
        matches!(&events[..], [NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }]
            if error.contains("does not understand")),
        "{events:?}"
    );
}

/// A clock shared by every driver of a test; it moves only when told.
struct Time(Arc<Mutex<Instant>>);

impl Time {
    fn driver(&self) -> NetDriver {
        let now = Arc::clone(&self.0);
        NetDriver::default().with_clock(move || *now.lock().unwrap())
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

#[test]
fn a_game_loading_a_long_scene_stays_in_the_session_until_the_wait_ends() {
    let time = Time(Arc::new(Mutex::new(Instant::now())));
    let mut h = time.driver();
    h.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port: 0,
    }]);
    let port = h.local_port().unwrap();
    let mut a = time.driver();
    a.apply(vec![NetCommand::Join {
        address: "127.0.0.1".into(),
        port,
    }]);
    pump([&mut h, &mut a], |[h, a]| {
        has(h, &NetEvent::PeerJoined(2)) && has(a, &NetEvent::PeerJoined(1))
    });
    h.apply(vec![load("two")]);
    pump_loading([&mut h, &mut a], [false, true], |[_, a]| {
        has(a, &loading(1, "two"))
    });
    // `a` loads on its main thread for 20 seconds and answers no ping: the
    // host keeps it, and it keeps the host.
    for _ in 0..20 {
        time.advance(Duration::from_secs(1));
        let events = h.poll();
        assert!(
            !events.iter().any(|e| matches!(e, NetEvent::PeerLeft(_))),
            "{events:?}"
        );
    }
    // Then it services the connection while it goes on loading, as a game
    // loading on a worker does. At the wait's end the host reports the load
    // finished with `a` still loading, and `a` hears that too.
    let (mut hs, mut as_) = (Vec::new(), Vec::new());
    for _ in 0..12 {
        time.advance(Duration::from_secs(1));
        for _ in 0..3 {
            hs.extend(h.poll());
            as_.extend(a.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !has(&as_, &loaded("two", &[2])) {
        assert!(Instant::now() < deadline, "{as_:?}");
        hs.extend(h.poll());
        as_.extend(a.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(has(&hs, &loaded("two", &[2])), "{hs:?}");
    assert!(!has(&hs, &NetEvent::PeerLeft(2)), "{hs:?}");
    assert!(
        !as_.iter().any(|e| matches!(e, NetEvent::Status { .. })),
        "{as_:?}"
    );
    a.scene_ready();
    a.apply(vec![send("late")]);
    let [hs, _] = pump([&mut h, &mut a], |[h, _]| has(h, &heard(2, "late")));
    assert!(has(&hs, &ready(2, "two")));
}

#[test]
fn only_a_host_starts_a_load_and_one_at_a_time() {
    let (mut h, mut a, mut b, _) = session();
    // A client's command does nothing.
    a.apply(vec![load("two")]);
    assert!(a.poll().is_empty());
    h.apply(vec![load("two")]);
    // A second load while the first runs is refused with a warning.
    h.apply(vec![load("three")]);
    let events = h.poll();
    assert!(
        matches!(&events[..], [NetEvent::LoadScene { generation: 1, .. }]),
        "{events:?}"
    );
    let events = h.poll();
    assert!(
        matches!(&events[..], [NetEvent::Warning(w)] if w.contains("still loading")),
        "{events:?}"
    );
    h.scene_ready();
    let [_, as_, bs] = pump_loading([&mut h, &mut a, &mut b], [false; 3], |[h, ..]| {
        has(h, &loaded("two", &[]))
    });
    for events in [as_, bs] {
        assert!(!has(&events, &loading(2, "three")));
    }
}

#[test]
fn what_a_game_is_not_sent_ends_with_the_scene() {
    let (mut h, mut a, mut b, port) = session();
    let value = |hp: i32| NetCommand::Value {
        object: "crate".into(),
        key: "hp".into(),
        value: hp.into(),
    };
    let valued = |hp: i32| NetEvent::Value {
        from: 1,
        object: "crate".into(),
        key: "hp".into(),
        value: hp.into(),
    };
    let limit = || NetCommand::Limit {
        objects: vec!["crate".into()],
    };
    let hide = |peer: u32| NetCommand::Hide {
        peer,
        objects: vec!["crate".into()],
    };
    h.apply(vec![limit(), hide(2), hide(3), value(1), send("end")]);
    let [_, as_, _] = pump([&mut h, &mut a, &mut b], |[_, a, b]| {
        has(a, &heard(1, "end")) && has(b, &heard(1, "end"))
    });
    assert!(!has(&as_, &valued(1)), "{as_:?}");
    h.apply(vec![load("two")]);
    pump_loading([&mut h, &mut a, &mut b], [false; 3], |[h, a, b]| {
        [h, a, b]
            .iter()
            .all(|events| has(events, &loaded("two", &[])))
    });
    // The new scene's crate is everyone's until its engine says otherwise.
    h.apply(vec![value(2), limit(), hide(2), value(3), send("end")]);
    let [_, as_, bs] = pump([&mut h, &mut a, &mut b], |[_, a, b]| {
        has(a, &heard(1, "end")) && has(b, &heard(1, "end"))
    });
    assert!(has(&as_, &valued(2)) && has(&bs, &valued(2)));
    assert!(!has(&as_, &valued(3)) && !has(&bs, &valued(3)));
    // A game that joins after the load is not told its values either.
    let mut c = join(port);
    let [_, cs] = pump_loading([&mut h, &mut c], [false; 2], |[h, c]| {
        has(h, &NetEvent::PeerJoined(4)) && has(c, &loaded("two", &[]))
    });
    let crates = |events: &[NetEvent]| {
        let mut events = events.iter();
        events.any(|event| matches!(event, NetEvent::Value { .. }))
    };
    assert!(!crates(&cs), "{cs:?}");
}
