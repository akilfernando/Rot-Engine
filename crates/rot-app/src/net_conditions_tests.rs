//! P5B-251: test conditions over loopback, on a clock the test moves. A
//! held frame is seen in its connection's hold, so nothing waits for a
//! delay in real time.
use super::conditions::Hold;
use super::tests::{has, status};
use super::*;
use serde_json::json;
use std::sync::Mutex;

/// A clock shared by every driver of a test; it moves only when told.
#[derive(Clone)]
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

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

fn driver(time: &Time, conditions: Option<NetConditions>) -> NetDriver {
    let driver = NetDriver {
        clock: time.clock(),
        ..NetDriver::default()
    };
    match conditions {
        Some(conditions) => driver.with_conditions(conditions),
        None => driver,
    }
}

fn hosting(time: &Time, conditions: Option<NetConditions>) -> (NetDriver, u16) {
    let mut driver = driver(time, conditions);
    driver.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port: 0,
    }]);
    let port = driver.local_port().unwrap();
    assert_eq!(driver.poll(), [status(NetStatus::Hosting, Some(1))]);
    (driver, port)
}

fn joining(time: &Time, port: u16, conditions: Option<NetConditions>) -> NetDriver {
    let mut driver = driver(time, conditions);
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

/// Polls every driver on loopback's own time, the test clock standing
/// still, until `done` holds for what each has seen.
fn settle<const N: usize>(
    drivers: [&mut NetDriver; N],
    seen: &mut [Vec<NetEvent>; N],
    done: impl Fn(&[&mut NetDriver; N], &[Vec<NetEvent>; N]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut drivers = drivers;
    while !done(&drivers, seen) {
        assert!(Instant::now() < deadline, "timed out with {seen:?}");
        for (driver, seen) in drivers.iter_mut().zip(seen.iter_mut()) {
            seen.extend(driver.poll());
        }
        std::thread::sleep(ms(1));
    }
}

/// One poll of each driver, then a moment for loopback to carry what they
/// sent; the callers loop until what they wait for has arrived.
fn poll_once(h: &mut NetDriver, a: &mut NetDriver, seen: &mut [Vec<NetEvent>; 2]) {
    seen[0].extend(h.poll());
    seen[1].extend(a.poll());
    std::thread::sleep(ms(1));
}

fn message(name: &str, n: u64) -> NetCommand {
    NetCommand::Send {
        to: None,
        name: name.into(),
        payload: json!(n),
    }
}

fn messages(events: &[NetEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|event| match event {
            NetEvent::Message { payload, .. } => payload.as_u64(),
            _ => None,
        })
        .collect()
}

fn delay(delay_ms: u32) -> NetConditions {
    NetConditions::new(delay_ms, 0, 0.0).unwrap()
}

#[test]
fn a_message_arrives_no_sooner_than_the_delay_in_order_and_ping_reads_twice_it() {
    let time = Time::new();
    let start = time.now();
    let (mut h, port) = hosting(&time, Some(delay(100)));
    let mut a = joining(&time, port, Some(delay(100)));
    let mut seen = [Vec::new(), Vec::new()];
    // The host accepts at once; its Welcome waits 100 ms in the hold.
    settle([&mut h, &mut a], &mut seen, |[h, _], _| {
        peer_conn(h, 2).is_some()
    });
    let held = |h: &NetDriver| {
        let conn = peer_conn(h, 2).unwrap();
        (conn.hold.as_ref().unwrap().schedule(), conn.sent)
    };
    let (schedule, sent) = held(&h);
    assert!(!schedule.is_empty() && schedule.iter().all(|due| *due == start + ms(100)));
    assert_eq!(sent, 0);
    time.advance(ms(99));
    h.poll();
    a.poll();
    assert_eq!(held(&h).1, 0, "sent before the delay");
    time.advance(ms(1));
    settle([&mut h, &mut a], &mut seen, |_, [_, a]| {
        has(a, &status(NetStatus::Connected, Some(2)))
    });

    // The host pinged as it accepted, and the client as it was welcomed:
    // each answer takes a delay each way.
    time.advance(ms(100));
    settle([&mut h, &mut a], &mut seen, |[h, _], _| {
        peer_conn(h, 2).is_some_and(|conn| {
            conn.round_trips.len() == 1
                && conn
                    .hold
                    .as_ref()
                    .unwrap()
                    .schedule()
                    .contains(&(start + ms(300)))
        })
    });
    time.advance(ms(100));
    settle([&mut h, &mut a], &mut seen, |[_, a], _| {
        host_conn(a).is_some_and(|conn| conn.round_trips.len() == 1)
    });
    assert_eq!(peer_conn(&h, 2).unwrap().ping_ms(), Some(200.0));
    assert_eq!(host_conn(&a).unwrap().ping_ms(), Some(200.0));

    // Three messages 10 ms apart arrive in order, each 100 ms after it was
    // sent and not before.
    for n in 0..3 {
        a.apply(vec![message("n", n)]);
        time.advance(ms(10));
    }
    let schedule = host_conn(&a).unwrap().hold.as_ref().unwrap().schedule();
    let now = time.now();
    assert_eq!(schedule, [now + ms(70), now + ms(80), now + ms(90)]);
    time.advance(ms(70));
    settle([&mut h, &mut a], &mut seen, |_, [h, _]| messages(h) == [0]);
    time.advance(ms(20));
    settle([&mut h, &mut a], &mut seen, |_, [h, _]| {
        messages(h) == [0, 1, 2]
    });
}

/// The due times of frames pushed `gap` apart under `conditions`.
fn schedule(conditions: NetConditions, frames: usize, gap: Duration) -> Vec<Duration> {
    let time = Time::new();
    let start = time.now();
    let mut hold = Hold::new(conditions, time.clock(), 2);
    for _ in 0..frames {
        assert!(hold.push(b"frame"));
        time.advance(gap);
    }
    hold.schedule().into_iter().map(|due| due - start).collect()
}

#[test]
fn jitter_and_stalls_keep_order_repeat_for_a_seed_and_a_stall_holds_what_follows() {
    let uneven = NetConditions::new(40, 200, 10.0).unwrap().with_seed(7);
    let gap = ms(5);
    let first = schedule(uneven, 400, gap);
    // The same seed, the same schedule; another seed, another.
    assert_eq!(first, schedule(uneven, 400, gap));
    assert_ne!(first, schedule(uneven.with_seed(8), 400, gap));
    // Never earlier than the one before it, never before the delay, and
    // never later than the longest wait.
    for (index, due) in first.iter().enumerate() {
        let sent = gap * index as u32;
        assert!(*due >= sent + ms(40), "frame {index} due at {due:?}");
        if index > 0 {
            assert!(*due >= first[index - 1], "frame {index} overtook");
        }
    }
    // A stalled frame is late by more than delay and jitter can make it,
    // and the frames sent while it waits are released with it.
    let longest = ms(40 + 200);
    let stalled = (0..first.len())
        .find(|&index| first[index] > gap * index as u32 + longest)
        .expect("a stall in 400 frames at 10%");
    let behind = first[stalled + 1..]
        .iter()
        .take_while(|due| **due == first[stalled])
        .count();
    assert!(behind > 0, "nothing waited behind the stall");
    assert!(first[stalled] <= gap * stalled as u32 + longest + STALL_TIME);

    // Over a session the messages arrive in the order they were sent.
    let time = Time::new();
    let (mut h, port) = hosting(&time, Some(uneven));
    let mut a = joining(&time, port, Some(uneven.with_seed(9)));
    let mut seen = [Vec::new(), Vec::new()];
    let step = |time: &Time, h: &mut NetDriver, a: &mut NetDriver, seen: &mut [_; 2]| {
        time.advance(ms(5));
        poll_once(h, a, seen);
    };
    while !has(&seen[1], &status(NetStatus::Connected, Some(2))) {
        step(&time, &mut h, &mut a, &mut seen);
    }
    for n in 0..200 {
        a.apply(vec![message("n", n)]);
        h.apply(vec![message("n", n)]);
        step(&time, &mut h, &mut a, &mut seen);
    }
    let all: Vec<u64> = (0..200).collect();
    while messages(&seen[0]) != all || messages(&seen[1]) != all {
        let (got_h, got_a) = (messages(&seen[0]), messages(&seen[1]));
        assert!(
            all.starts_with(&got_h) && all.starts_with(&got_a),
            "out of order"
        );
        step(&time, &mut h, &mut a, &mut seen);
    }
    assert!(!seen.concat().iter().any(|event| matches!(
        event,
        NetEvent::PeerLeft(_) | NetEvent::Status { error: Some(_), .. }
    )));
}

/// What each side heard of the other's messages and values, and the
/// host's shared values, after an exchange between two players.
fn exchange(conditions: Option<NetConditions>) -> (Vec<NetEvent>, Vec<NetEvent>, String) {
    let time = Time::new();
    let (mut h, port) = hosting(&time, conditions);
    let mut a = joining(&time, port, conditions.map(|c| c.with_seed(3)));
    let mut seen = [Vec::new(), Vec::new()];
    let step = |time: &Time, h: &mut NetDriver, a: &mut NetDriver, seen: &mut [_; 2]| {
        time.advance(ms(16));
        poll_once(h, a, seen);
    };
    while !has(&seen[1], &status(NetStatus::Connected, Some(2))) {
        step(&time, &mut h, &mut a, &mut seen);
    }
    h.apply(vec![NetCommand::Owner {
        object: "capsule-2".into(),
        peer: 2,
    }]);
    let owned = NetEvent::Owner {
        object: "capsule-2".into(),
        peer: 2,
    };
    while !has(&seen[1], &owned) {
        step(&time, &mut h, &mut a, &mut seen);
    }
    let value = |object: &str, n: u64| NetCommand::Value {
        object: object.into(),
        key: "score".into(),
        value: json!(n),
    };
    for n in 0..60 {
        h.apply(vec![message("h", n), value("capsule-1", n)]);
        a.apply(vec![message("a", n), value("capsule-2", n * 2)]);
        step(&time, &mut h, &mut a, &mut seen);
    }
    let heard = |events: &[NetEvent]| -> Vec<NetEvent> {
        events
            .iter()
            .filter(|event| matches!(event, NetEvent::Message { .. } | NetEvent::Value { .. }))
            .cloned()
            .collect()
    };
    let done =
        |seen: &[Vec<NetEvent>; 2]| heard(&seen[0]).len() == 120 && heard(&seen[1]).len() == 120;
    while !done(&seen) {
        step(&time, &mut h, &mut a, &mut seen);
    }
    // A little longer: nothing more arrives, and nobody left.
    for _ in 0..200 {
        step(&time, &mut h, &mut a, &mut seen);
    }
    assert!(!seen.concat().iter().any(|event| matches!(
        event,
        NetEvent::PeerLeft(_) | NetEvent::Status { error: Some(_), .. }
    )));
    let Role::Host(host) = &h.role else {
        panic!("the host left");
    };
    let values = format!("{:?}", host.values);
    (heard(&seen[0]), heard(&seen[1]), values)
}

#[test]
fn two_players_under_heavy_conditions_end_in_the_same_state_as_with_none() {
    let heavy = NetConditions::new(MAX_DELAY_MS, MAX_JITTER_MS, MAX_STALL_PERCENT)
        .unwrap()
        .with_seed(11);
    let plain = exchange(None);
    assert_eq!(plain.0.len(), 120);
    assert_eq!(exchange(Some(heavy)), plain);
}

#[test]
fn conditions_are_off_unless_set_kept_on_restart_and_checked() {
    let driver = NetDriver::default();
    assert_eq!(driver.conditions(), None);
    let off = NetDriver::default().with_conditions(NetConditions::default());
    assert_eq!(off.conditions(), None);
    let slow = NetDriver::default().with_conditions(delay(80));
    assert_eq!(slow.restarted().conditions(), Some(delay(80)));
    assert!(NetConditions::new(MAX_DELAY_MS + 1, 0, 0.0).is_err());
    assert!(NetConditions::new(0, MAX_JITTER_MS + 1, 0.0).is_err());
    assert!(NetConditions::new(0, 0, MAX_STALL_PERCENT + 0.1).is_err());
    assert!(NetConditions::new(0, 0, -1.0).is_err());
    assert!(NetConditions::new(0, 0, f32::NAN).is_err());
    assert_eq!(delay(80).describe(), "delay 80 ms, jitter 0 ms, stalls 0%");
    // The longest wait each way stays well inside the silence timeout.
    let longest = ms(MAX_DELAY_MS.into()) + ms(MAX_JITTER_MS.into()) + STALL_TIME;
    assert!(PING_INTERVAL + longest * 2 < IDLE_TIMEOUT);
}
