//! Joining off the tick, through a dialer the test scripts. The dialer
//! looks nothing up and connects only to this computer's loopback hosts,
//! so no test here depends on DNS or reaches another machine.
use super::tests::{has, host, pump, status};
use super::*;
use std::sync::Mutex;

/// What a scripted address does when the join tries it.
enum Reach {
    /// Refused at once, without touching the network.
    Refuse,
    /// Never answers: the attempt waits out its timeout.
    Silent,
    /// Connects to the loopback host at this address.
    Connect,
    /// Connects, then holds the connection back until released.
    ConnectAfter(mpsc::Receiver<()>),
}

#[derive(Default)]
struct Scripted {
    /// Each lookup in turn waits here for its answer.
    lookups: Mutex<VecDeque<mpsc::Receiver<io::Result<Vec<SocketAddr>>>>>,
    reach: Mutex<BTreeMap<SocketAddr, Reach>>,
    /// Every connection attempt: address and the timeout it was given.
    tried: Mutex<Vec<(SocketAddr, Duration)>>,
    /// Attempts that have returned, connected or not.
    finished: AtomicUsize,
    budget: Option<Duration>,
}

impl Dialer for Scripted {
    fn resolve(&self, _: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        let answer = self.lookups.lock().unwrap().pop_front();
        answer
            .expect("a lookup the test did not script")
            .recv()
            .unwrap_or_else(|_| Err(io::Error::other("the test ended")))
    }

    fn connect(&self, addr: SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
        self.tried.lock().unwrap().push((addr, timeout));
        let reach = self.reach.lock().unwrap().remove(&addr);
        let result = match reach.expect("an address the test did not script") {
            Reach::Refuse => Err(io::Error::from(io::ErrorKind::ConnectionRefused)),
            Reach::Silent => {
                std::thread::sleep(timeout);
                Err(io::Error::from(io::ErrorKind::TimedOut))
            }
            Reach::Connect => loopback(addr),
            Reach::ConnectAfter(release) => {
                let stream = loopback(addr);
                let _ = release.recv();
                stream
            }
        };
        self.finished.fetch_add(1, Ordering::SeqCst);
        result
    }

    fn budget(&self) -> Duration {
        self.budget.unwrap_or(JOIN_TIMEOUT)
    }
}

fn loopback(addr: SocketAddr) -> io::Result<TcpStream> {
    assert!(addr.ip().is_loopback(), "tests connect only to loopback");
    TcpStream::connect_timeout(&addr, Duration::from_secs(5))
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

impl Scripted {
    fn new(budget: Option<Duration>) -> Arc<Self> {
        Arc::new(Self {
            budget,
            ..Self::default()
        })
    }

    /// The next lookup; it waits until the returned sender answers.
    fn lookup(&self) -> mpsc::Sender<io::Result<Vec<SocketAddr>>> {
        let (send, receive) = mpsc::channel();
        self.lookups.lock().unwrap().push_back(receive);
        send
    }

    /// The next lookup, answered at once.
    fn answer(&self, addrs: Vec<SocketAddr>) {
        self.lookup().send(Ok(addrs)).unwrap();
    }

    fn reach(&self, addr: SocketAddr, reach: Reach) {
        self.reach.lock().unwrap().insert(addr, reach);
    }

    fn finished(&self) -> usize {
        self.finished.load(Ordering::SeqCst)
    }
}

fn joining(dialer: &Arc<Scripted>) -> NetDriver {
    NetDriver::default().with_dialer(dialer.clone())
}

fn join_command(address: &str) -> NetCommand {
    NetCommand::Join {
        address: address.into(),
        port: 7777,
    }
}

fn in_flight(driver: &NetDriver) -> usize {
    driver.dialing.in_flight.load(Ordering::SeqCst)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn failed(events: &[NetEvent]) -> Option<&str> {
    events.iter().find_map(|event| match event {
        NetEvent::Status {
            status: NetStatus::Offline,
            error,
            ..
        } => Some(error.as_deref().unwrap_or("")),
        _ => None,
    })
}

#[test]
fn a_stalled_lookup_never_holds_up_a_poll_and_then_joins() {
    let (mut h, port) = host();
    let dialer = Scripted::new(None);
    let answer = dialer.lookup();
    dialer.reach(local(port), Reach::Connect);
    let mut a = joining(&dialer);
    let started = Instant::now();
    a.apply(vec![join_command("game.example")]);
    let apply = started.elapsed();
    // A second of 60 Hz ticks while the lookup hangs.
    let mut slowest = Duration::ZERO;
    let mut seen = Vec::new();
    for _ in 0..60 {
        let started = Instant::now();
        seen.extend(a.poll());
        slowest = slowest.max(started.elapsed());
        std::thread::sleep(Duration::from_millis(16));
    }
    eprintln!("join apply {apply:?}; slowest of 60 polls while stalled {slowest:?}");
    assert!(apply < Duration::from_millis(100), "{apply:?}");
    assert!(slowest < Duration::from_millis(100), "{slowest:?}");
    assert_eq!(seen, [status(NetStatus::Joining, None)]);
    assert!(h.poll().is_empty(), "nothing connected yet");

    answer.send(Ok(vec![local(port)])).unwrap();
    let [hs, as_] = pump([&mut h, &mut a], |[h, a]| {
        has(h, &NetEvent::PeerJoined(2)) && has(a, &NetEvent::PeerJoined(1))
    });
    assert_eq!(hs, [NetEvent::PeerJoined(2)]);
    assert_eq!(
        as_,
        [
            status(NetStatus::Connected, Some(2)),
            NetEvent::PeerJoined(1)
        ]
    );
}

#[test]
fn a_join_tries_each_address_in_turn_within_one_budget() {
    let (mut h, port) = host();
    let dialer = Scripted::new(None);
    let (refused, silent) = (local(1), local(2));
    dialer.answer(vec![refused, silent, local(port)]);
    dialer.reach(refused, Reach::Refuse);
    dialer.reach(silent, Reach::Silent);
    dialer.reach(local(port), Reach::Connect);
    let mut a = joining(&dialer);
    a.apply(vec![join_command("game.example")]);
    let [_, as_] = pump([&mut h, &mut a], |[_, a]| has(a, &NetEvent::PeerJoined(1)));
    assert_eq!(as_[1], status(NetStatus::Connected, Some(2)));
    let tried = dialer.tried.lock().unwrap().clone();
    let order: Vec<_> = tried.iter().map(|(addr, _)| *addr).collect();
    assert_eq!(order, [refused, silent, local(port)]);
    assert!(tried.iter().all(|(_, timeout)| *timeout <= CONNECT_TIMEOUT));
}

#[test]
fn a_join_gives_up_when_its_budget_runs_out() {
    // Every address stays silent: the attempts stop at the budget, not
    // after a full timeout for each.
    let budget = Duration::from_millis(300);
    let dialer = Scripted::new(Some(budget));
    let addrs: Vec<_> = (1..=5).map(local).collect();
    dialer.answer(addrs.clone());
    for addr in &addrs {
        dialer.reach(*addr, Reach::Silent);
    }
    let mut a = joining(&dialer);
    let started = Instant::now();
    a.apply(vec![join_command("game.example")]);
    let [events] = pump([&mut a], |[a]| failed(a).is_some());
    let elapsed = started.elapsed();
    let error = failed(&events).unwrap();
    assert!(
        error.starts_with("could not join game.example:7777: "),
        "{error}"
    );
    assert!(elapsed >= budget && elapsed < budget * 4, "{elapsed:?}");
    let tried = dialer.tried.lock().unwrap().clone();
    let given: Duration = tried.iter().map(|(_, timeout)| *timeout).sum();
    assert!(given <= budget, "{tried:?}");
    assert!(tried.len() == 1, "{tried:?}");

    // A lookup that never answers ends at the budget too.
    let hung = dialer.lookup();
    a.apply(vec![join_command("game.example")]);
    let started = Instant::now();
    let [events] = pump([&mut a], |[a]| failed(a).is_some());
    let elapsed = started.elapsed();
    assert_eq!(
        failed(&events),
        Some("could not join game.example:7777: timed out")
    );
    assert!(elapsed >= budget / 2 && elapsed < budget * 4, "{elapsed:?}");
    drop(hung);
}

#[test]
fn a_failed_lookup_or_refusal_reports_why() {
    let dialer = Scripted::new(None);
    dialer
        .lookup()
        .send(Err(io::Error::other("no such host")))
        .unwrap();
    let mut a = joining(&dialer);
    a.apply(vec![join_command("nowhere")]);
    let [events] = pump([&mut a], |[a]| failed(a).is_some());
    assert_eq!(events[0], status(NetStatus::Joining, None));
    assert_eq!(
        failed(&events),
        Some("could not join nowhere:7777: no such host")
    );

    dialer.answer(vec![local(1)]);
    dialer.reach(local(1), Reach::Refuse);
    a.apply(vec![join_command("nowhere")]);
    let [events] = pump([&mut a], |[a]| failed(a).is_some());
    let error = failed(&events).unwrap();
    assert!(
        error.starts_with("could not join nowhere:7777: "),
        "{error}"
    );
    assert!(error.to_lowercase().contains("refused"), "{error}");
}

#[test]
fn an_older_attempt_that_finishes_late_cannot_change_the_newer_session() {
    let (mut first, first_port) = host();
    let (mut second, second_port) = host();
    let dialer = Scripted::new(None);
    // The first join reaches the first host but is held back; the second
    // join reaches the second host at once.
    let (release, held) = mpsc::channel();
    dialer.answer(vec![local(first_port)]);
    dialer.reach(local(first_port), Reach::ConnectAfter(held));
    let mut a = joining(&dialer);
    a.apply(vec![join_command("first")]);
    pump([&mut first], |[h]| has(h, &NetEvent::PeerJoined(2)));
    dialer.answer(vec![local(second_port)]);
    dialer.reach(local(second_port), Reach::Connect);
    a.apply(vec![join_command("second")]);
    let [_, as_] = pump([&mut second, &mut a], |[_, a]| {
        has(a, &NetEvent::PeerJoined(1))
    });
    assert_eq!(
        as_,
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Joining, None),
            status(NetStatus::Connected, Some(2)),
            NetEvent::PeerJoined(1)
        ]
    );

    // The first attempt now completes: its connection is closed unused,
    // and the session with the second host carries on.
    release.send(()).unwrap();
    wait_until("the first attempt", || dialer.finished() == 2);
    let [fs, as_] = pump([&mut first, &mut a], |[h, _]| {
        has(h, &NetEvent::PeerLeft(2))
    });
    assert_eq!(fs, [NetEvent::PeerLeft(2)]);
    assert!(as_.is_empty(), "{as_:?}");
    second.apply(vec![NetCommand::Send {
        to: None,
        name: "still".into(),
        payload: Json::Null,
    }]);
    let still = NetEvent::Message {
        from: 1,
        name: "still".into(),
        payload: Json::Null,
    };
    let [as_] = pump([&mut a], |[a]| has(a, &still));
    assert_eq!(as_, [still]);
    wait_until("the threads", || in_flight(&a) == 0);
}

#[test]
fn leave_abandons_a_pending_join() {
    let (mut h, port) = host();
    let dialer = Scripted::new(None);
    let (release, held) = mpsc::channel();
    dialer.answer(vec![local(port)]);
    dialer.reach(local(port), Reach::ConnectAfter(held));
    let mut a = joining(&dialer);
    a.apply(vec![join_command("game.example")]);
    pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(2)));
    a.apply(vec![NetCommand::Leave]);
    assert_eq!(
        a.poll(),
        [
            status(NetStatus::Joining, None),
            status(NetStatus::Offline, None)
        ]
    );
    release.send(()).unwrap();
    wait_until("the attempt", || dialer.finished() == 1);
    let [hs, as_] = pump([&mut h, &mut a], |[h, _]| has(h, &NetEvent::PeerLeft(2)));
    assert_eq!(hs, [NetEvent::PeerLeft(2)]);
    assert!(as_.is_empty(), "{as_:?}");
    wait_until("the thread", || in_flight(&a) == 0);
    assert!(a.poll().is_empty());

    // An address not yet tried is never tried after Leave.
    let answer = dialer.lookup();
    a.apply(vec![join_command("game.example"), NetCommand::Leave]);
    answer.send(Ok(vec![local(port)])).unwrap();
    wait_until("the thread", || in_flight(&a) == 0);
    assert_eq!(dialer.tried.lock().unwrap().len(), 1);
}

#[test]
fn a_new_scene_abandons_its_old_scenes_join() {
    let (mut h, port) = host();
    let dialer = Scripted::new(None);
    let (release, held) = mpsc::channel();
    dialer.answer(vec![local(port)]);
    dialer.reach(local(port), Reach::ConnectAfter(held));
    let mut old = joining(&dialer);
    old.apply(vec![join_command("game.example")]);
    pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(2)));
    // The player restarts the driver for a new scene; the old one goes
    // with the old scene.
    let mut new = old.restarted();
    drop(old);
    release.send(()).unwrap();
    wait_until("the attempt", || dialer.finished() == 1);
    let [hs, ns] = pump([&mut h, &mut new], |[h, _]| has(h, &NetEvent::PeerLeft(2)));
    assert_eq!(hs, [NetEvent::PeerLeft(2)]);
    assert!(ns.is_empty(), "{ns:?}");
    wait_until("the thread", || in_flight(&new) == 0);
    assert!(new.poll().is_empty());
}

#[test]
fn abandoned_lookups_still_running_are_bounded() {
    let dialer = Scripted::new(None);
    let mut a = joining(&dialer);
    let hung: Vec<_> = (0..MAX_JOINS_IN_FLIGHT).map(|_| dialer.lookup()).collect();
    for _ in 0..MAX_JOINS_IN_FLIGHT {
        a.apply(vec![join_command("slow"), NetCommand::Leave]);
    }
    a.poll();
    a.apply(vec![join_command("slow")]);
    let events = a.poll();
    assert_eq!(events[0], status(NetStatus::Joining, None));
    assert_eq!(
        failed(&events),
        Some("could not join slow:7777: earlier joins are still looking for their host")
    );
    // Once they finish, joining works again, and the count survives a
    // scene restart.
    drop(hung);
    let mut a = a.restarted();
    wait_until("the threads", || in_flight(&a) == 0);
    let (mut h, port) = host();
    dialer.answer(vec![local(port)]);
    dialer.reach(local(port), Reach::Connect);
    a.apply(vec![join_command("slow")]);
    pump([&mut h, &mut a], |[_, a]| has(a, &NetEvent::PeerJoined(1)));
}
