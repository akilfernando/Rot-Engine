//! Pings, silent peers and data rates over loopback, with a clock the test
//! moves: no test waits for a timeout in real time.
use super::tests::{has, pump, status};
use super::*;
use std::sync::Mutex;

/// A clock shared by every driver of a test; it moves only when told.
struct Time(Arc<Mutex<Instant>>);

impl Time {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    fn clock(&self) -> Clock {
        let now = Arc::clone(&self.0);
        Clock(Arc::new(move || *now.lock().unwrap()))
    }

    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

fn driver(time: &Time) -> NetDriver {
    NetDriver {
        clock: time.clock(),
        ..NetDriver::default()
    }
}

fn hosting(time: &Time) -> (NetDriver, u16) {
    let mut driver = driver(time);
    driver.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port: 0,
    }]);
    let port = driver.local_port().unwrap();
    assert_eq!(driver.poll(), [status(NetStatus::Hosting, Some(1))]);
    (driver, port)
}

fn joining(time: &Time, port: u16) -> NetDriver {
    let mut driver = driver(time);
    driver.apply(vec![NetCommand::Join {
        address: "127.0.0.1".into(),
        port,
    }]);
    driver
}

fn peer_conn(driver: &NetDriver, id: u32) -> Option<&Conn> {
    match &driver.role {
        Role::Host(host) => host
            .peers
            .iter()
            .find(|peer| peer.id == id)
            .map(|peer| &peer.conn),
        _ => None,
    }
}

fn host_conn(driver: &NetDriver) -> Option<&Conn> {
    match &driver.role {
        Role::Client(client) => Some(&client.conn),
        _ => None,
    }
}

/// Polls until `done`, on loopback's own time; the test clock stands still.
fn settle(
    drivers: &mut [&mut NetDriver],
    done: impl Fn(&[&mut NetDriver]) -> bool,
) -> Vec<Vec<NetEvent>> {
    let mut seen = vec![Vec::new(); drivers.len()];
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(drivers) {
        assert!(Instant::now() < deadline, "timed out with {seen:?}");
        for (driver, seen) in drivers.iter_mut().zip(&mut seen) {
            seen.extend(driver.poll());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

fn qualities(events: &[NetEvent]) -> Vec<&NetQuality> {
    events
        .iter()
        .filter_map(|event| match event {
            NetEvent::Quality(quality) => Some(quality),
            _ => None,
        })
        .collect()
}

#[test]
fn round_trip_time_is_measured_on_both_sides() {
    let time = Time::new();
    let (mut h, port) = hosting(&time);
    let mut a = joining(&time, port);
    // Each side pings as soon as the connection is up; with the clock still,
    // those round trips take no time.
    let answered = |count: usize| {
        move |drivers: &[&mut NetDriver]| {
            peer_conn(drivers[0], 2).is_some_and(|conn| conn.round_trips.len() == count)
                && host_conn(drivers[1]).is_some_and(|conn| conn.round_trips.len() == count)
        }
    };
    settle(&mut [&mut h, &mut a], answered(1));
    assert_eq!(peer_conn(&h, 2).unwrap().ping_ms(), Some(0.0));
    assert_eq!(host_conn(&a).unwrap().ping_ms(), Some(0.0));

    // A second later each pings again, and the answers take 40 ms.
    time.advance(PING_INTERVAL);
    h.poll();
    a.poll();
    time.advance(Duration::from_millis(40));
    let [hs, as_] =
        <[Vec<NetEvent>; 2]>::try_from(settle(&mut [&mut h, &mut a], answered(2))).unwrap();
    for conn in [peer_conn(&h, 2).unwrap(), host_conn(&a).unwrap()] {
        assert_eq!(conn.round_trips.back(), Some(&Duration::from_millis(40)));
        // The median of 0 and 40 ms.
        assert_eq!(conn.ping_ms(), Some(20.0));
    }
    assert!(hs
        .iter()
        .chain(&as_)
        .all(|event| !matches!(event, NetEvent::PeerLeft(_))));

    // Once a second each side reports its connections' round trips and
    // what it sent and received.
    time.advance(QUALITY_INTERVAL);
    let [hs, as_] = pump([&mut h, &mut a], |[h, a]| {
        !qualities(h).is_empty() && !qualities(a).is_empty()
    });
    let (hq, aq) = (qualities(&hs)[0], qualities(&as_)[0]);
    assert_eq!(hq.pings, [(2, 20.0)]);
    assert_eq!(aq.pings, [(HOST_ID, 20.0)]);
    for quality in [hq, aq] {
        assert!(quality.sent_per_second > 0.0 && quality.received_per_second > 0.0);
    }
}

#[test]
fn a_silent_peer_is_dropped_and_the_others_hear_it_left() {
    let time = Time::new();
    let (mut h, port) = hosting(&time);
    let mut a = joining(&time, port);
    pump([&mut h, &mut a], |[h, _]| has(h, &NetEvent::PeerJoined(2)));
    let mut b = joining(&time, port);
    pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &NetEvent::PeerJoined(3)) && has(b, &NetEvent::PeerJoined(2))
    });
    // `a` stops answering, as a game whose machine sleeps does; the host
    // and `b` go on pinging each other every second.
    let mut left = Vec::new();
    for second in 1..=6 {
        time.advance(PING_INTERVAL);
        let now = time.now();
        let seen = settle(&mut [&mut h, &mut b], |drivers| {
            peer_conn(drivers[0], 3).is_some_and(|conn| conn.heard == now)
                && host_conn(drivers[1]).is_some_and(|conn| conn.heard == now)
        });
        let dropped = seen
            .concat()
            .into_iter()
            .filter(|event| matches!(event, NetEvent::PeerLeft(_)));
        left.extend(dropped.map(|event| (second, event)));
    }
    // Dropped at the timeout, five seconds after it was last heard, and the
    // host told `b`; `b` itself, which kept answering, stayed.
    assert_eq!(
        left,
        [(5, NetEvent::PeerLeft(2)), (5, NetEvent::PeerLeft(2))]
    );
    assert!(peer_conn(&h, 2).is_none() && peer_conn(&h, 3).is_some());
}

#[test]
fn a_client_whose_host_stops_answering_goes_offline() {
    let time = Time::new();
    let (mut h, port) = hosting(&time);
    let mut a = joining(&time, port);
    pump([&mut h, &mut a], |[_, a]| {
        has(a, &status(NetStatus::Connected, Some(2)))
    });
    settle(&mut [&mut h, &mut a], |drivers| {
        host_conn(drivers[1]).is_some_and(|conn| conn.round_trips.len() == 1)
    });
    time.advance(IDLE_TIMEOUT - Duration::from_millis(1));
    // Just short of the timeout it still reports its connection.
    let events = a.poll();
    assert!(matches!(&events[..], [NetEvent::Quality(_)]), "{events:?}");
    time.advance(Duration::from_millis(1));
    let events = a.poll();
    assert!(
        matches!(
            &events[..],
            [NetEvent::Status { status: NetStatus::Offline, id: None, error: Some(error) }]
                if error == "the host stopped answering"
        ),
        "{events:?}"
    );
}

#[test]
fn a_busy_connection_is_never_dropped() {
    let time = Time::new();
    let (mut h, port) = hosting(&time);
    // A peer that never answers a ping but keeps sending: every frame
    // counts as hearing from it.
    let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
    pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(2)));
    let message = frame(&Wire::Msg {
        from: None,
        to: None,
        name: "m".into(),
        data: Json::Null,
        u: false,
    })
    .unwrap();
    for _ in 0..10 {
        time.advance(Duration::from_secs(2));
        raw.write_all(&message).unwrap();
        let [hs] = pump([&mut h], |[h]| {
            !qualities(h).is_empty() && h.iter().any(|e| matches!(e, NetEvent::Message { .. }))
        });
        assert!(!has(&hs, &NetEvent::PeerLeft(2)), "{hs:?}");
    }

    // More frames than a tick takes all arrive at once; the host is still
    // reading them, so the peer is not silent however long they take.
    let count = 8 * MAX_EVENTS_PER_TICK;
    raw.write_all(&message.repeat(count)).unwrap();
    let total = peer_conn(&h, 2).unwrap().received + (count * message.len()) as u64;
    let mut seen = settle(&mut [&mut h], |drivers| {
        peer_conn(drivers[0], 2).is_some_and(|conn| conn.received == total)
    })
    .concat();
    time.advance(2 * IDLE_TIMEOUT);
    loop {
        let events = h.poll();
        assert!(!events.is_empty(), "the backlog drained without a drop");
        let dropped = has(&events, &NetEvent::PeerLeft(2));
        seen.extend(events);
        if dropped {
            // Silent only once every frame it sent has been read.
            let messages = seen
                .iter()
                .filter(|e| matches!(e, NetEvent::Message { .. }));
            assert_eq!(messages.count(), count);
            assert!(peer_conn(&h, 2).is_none());
            break;
        }
    }
}

#[test]
fn a_protocol_5_host_is_refused() {
    // Protocol 5 had no Ping and Pong.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = joining(&Time::new(), port);
    let (mut raw, _) = listener.accept().unwrap();
    raw.write_all(&frame(&Wire::Welcome { v: 5, id: 2 }).unwrap())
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
fn the_reported_ping_is_the_median_of_the_last_eight() {
    let time = Time::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut conn = Conn::new(stream, time.now()).unwrap();
    assert_eq!(conn.ping_ms(), None);
    for millis in [500, 10, 20, 30, 40, 50, 60, 70, 80, 90] {
        conn.heard = time.now();
        conn.tend(time.now(), true).ok().unwrap();
        let nonce = conn.nonce;
        time.advance(Duration::from_millis(millis));
        conn.pong(nonce, time.now());
        time.advance(PING_INTERVAL);
    }
    // 500 and 10 ms have gone; the median of 20 to 90 ms.
    assert_eq!(conn.round_trips.len(), PING_SAMPLES);
    assert_eq!(conn.ping_ms(), Some(55.0));
    // A pong for a ping never sent, or answered already, changes nothing.
    conn.pong(conn.nonce, time.now());
    conn.pong(9_999, time.now());
    assert_eq!(conn.ping_ms(), Some(55.0));
}

fn say(to: Option<u32>, name: &str) -> NetCommand {
    NetCommand::Send {
        to,
        name: name.into(),
        payload: Json::Null,
    }
}

fn messages(events: &[NetEvent]) -> Vec<(u32, &str)> {
    events
        .iter()
        .filter_map(|event| match event {
            NetEvent::Message { from, name, .. } => Some((*from, name.as_str())),
            _ => None,
        })
        .collect()
}

fn dropped(events: &[NetEvent]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            NetEvent::PeerLeft(_)
                | NetEvent::Status {
                    status: NetStatus::Offline,
                    ..
                }
        )
    })
}

#[test]
fn a_host_that_is_only_serviced_keeps_its_clients_and_they_keep_it() {
    let time = Time::new();
    let (mut h, port) = hosting(&time);
    let mut a = joining(&time, port);
    pump([&mut h, &mut a], |[h, _]| has(h, &NetEvent::PeerJoined(2)));
    let mut b = joining(&time, port);
    pump([&mut h, &mut a, &mut b], |[h, _, b]| {
        has(h, &NetEvent::PeerJoined(3)) && has(b, &NetEvent::PeerJoined(2))
    });

    // The host pauses for 30 seconds: it is serviced, never polled, while
    // its clients tick. Meanwhile they send it messages.
    let mut held = Vec::new();
    let (mut seen_a, mut seen_b) = (Vec::new(), Vec::new());
    for second in 1..=30 {
        time.advance(PING_INTERVAL);
        match second {
            10 => a.apply(vec![say(None, "first")]),
            11 => b.apply(vec![say(Some(HOST_ID), "second")]),
            12 => a.apply(vec![say(None, "third")]),
            _ => {}
        }
        let now = time.now();
        let deadline = Instant::now() + Duration::from_secs(10);
        // Every side has heard from every other at this second.
        while !(peer_conn(&h, 2).is_some_and(|conn| conn.heard == now)
            && peer_conn(&h, 3).is_some_and(|conn| conn.heard == now)
            && host_conn(&a).is_some_and(|conn| conn.heard == now)
            && host_conn(&b).is_some_and(|conn| conn.heard == now))
        {
            assert!(Instant::now() < deadline, "second {second}");
            h.service();
            seen_a.extend(a.poll());
            seen_b.extend(b.poll());
            std::thread::sleep(Duration::from_millis(1));
        }
        held.push(h.events.queue.len());
    }
    assert!(
        !dropped(&seen_a) && !dropped(&seen_b),
        "{seen_a:?} {seen_b:?}"
    );
    assert!(peer_conn(&h, 2).is_some() && peer_conn(&h, 3).is_some());
    // The paused host still relayed `a`'s messages to `b`.
    assert_eq!(messages(&seen_b), [(2, "first"), (2, "third")]);
    // It held every event for its scripts, which see them in order at the
    // next poll.
    assert!(held.windows(2).all(|pair| pair[0] <= pair[1]), "{held:?}");
    let events = h.poll();
    assert!(!dropped(&events), "{events:?}");
    assert_eq!(
        messages(&events),
        [(2, "first"), (3, "second"), (2, "third")]
    );
    assert_eq!(qualities(&events).len(), 30);
    assert!(h.events.queue.is_empty() && h.events.bytes == 0);

    // Without servicing, the same pause loses both clients' host.
    for _ in 0..5 {
        time.advance(PING_INTERVAL);
        seen_a.extend(a.poll());
        seen_b.extend(b.poll());
    }
    assert!(host_conn(&a).is_none() && host_conn(&b).is_none());
}

#[test]
fn a_serviced_backlog_past_its_limit_closes_the_session_with_an_error() {
    let time = Time::new();
    let (mut h, port) = hosting(&time);
    let mut a = joining(&time, port);
    pump([&mut h, &mut a], |[h, a]| {
        has(h, &NetEvent::PeerJoined(2)) && has(a, &status(NetStatus::Connected, Some(2)))
    });
    h.events.limit = 256 * 1024;
    let text = Json::String("x".repeat(4000));
    let shout = |count: usize| -> Vec<NetCommand> {
        (0..count)
            .map(|index| NetCommand::Send {
                to: None,
                name: format!("m{index}"),
                payload: text.clone(),
            })
            .collect()
    };
    // Under the limit, a paused host holds what arrives.
    a.apply(shout(32));
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.events.queue.len() < 32 {
        assert!(Instant::now() < deadline);
        h.service();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(h.in_session());

    // Past it the session closes, and the held events go with it.
    a.apply(shout(64));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while h.in_session() {
        assert!(Instant::now() < deadline);
        h.service();
        seen.extend(a.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        h.poll(),
        [NetEvent::Status {
            status: NetStatus::Offline,
            id: None,
            error: Some(PAUSED_OVERFLOW.into()),
        }]
    );
    if !dropped(&seen) {
        let [events] = pump([&mut a], |[a]| dropped(a));
        seen.extend(events);
    }
    assert!(
        has(
            &seen,
            &NetEvent::Status {
                status: NetStatus::Offline,
                id: None,
                error: Some("the host closed the session".into()),
            }
        ),
        "{seen:?}"
    );
}
