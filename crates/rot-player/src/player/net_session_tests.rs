//! Two players of the net-session sample on one thread, over loopback. The
//! games search only 127.0.0.1, on a port the OS handed out, so no
//! datagram leaves this computer.
use std::{fs, net::TcpStream, path::Path, time::Instant};

use rot_scene::component_scene::{
    Component, ComponentScene, PrefabSource, RuntimePrefab, ScriptFile,
};
use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
use rot_scene::PropertyValue;

use super::{step_with_input, PlayerApp};

/// The sample on a port the OS just handed out, so parallel runs never
/// share one.
fn sample_scene(port: u16) -> (ComponentScene, rot_assets::AssetStore, tempfile::TempDir) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/net-session");
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("session.scene.json")).unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    let (prefabs, issues) = assets.read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in prefabs {
        let source = PrefabSource::read_json(&file.bytes).unwrap();
        let prefab = RuntimePrefab::new(&file.id, source.scene().clone()).unwrap();
        scene.runtime_prefabs.insert(file.id.clone(), prefab);
    }
    let session = scene
        .objects
        .iter_mut()
        .find(|o| o.id == "session")
        .unwrap();
    for component in &mut session.components {
        if let Component::Script { binding, .. } = &mut component.kind {
            binding
                .properties
                .insert("port".into(), PropertyValue::Number(f64::from(port)));
        }
    }
    (scene, assets, temp)
}

/// Searches go only to this computer, on a discovery port no other test
/// uses.
fn discovery(port: u16) -> rot_app::Discovery {
    let target = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    rot_app::Discovery::with_targets("Net Session", port, vec![target])
}

fn player(
    scene: &ComponentScene,
    assets: &rot_assets::AssetStore,
    network: Option<u16>,
) -> rot_app::Runtime<PlayerApp> {
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let mut app = PlayerApp::from_component_scene(
        "Net Session".into(),
        Box::new(scene.clone()),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    if let Some(port) = network {
        app.enable_network(discovery(port));
    }
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn frame(press: Option<&str>, move_x: f64) -> ActionFrame {
    let mut frame = ActionFrame::default();
    if let Some(action) = press {
        frame.0.insert(
            action.into(),
            ActionValue::Button(ButtonState {
                held: true,
                pressed: true,
                released: false,
            }),
        );
    }
    frame
        .0
        .insert("move_x".into(), ActionValue::Axis1d { value: move_x });
    frame
}

fn step(runtime: &mut rot_app::Runtime<PlayerApp>, frame: ActionFrame) {
    let tick = runtime.tick();
    step_with_input(runtime, tick, frame).unwrap();
}

fn game(runtime: &rot_app::Runtime<PlayerApp>) -> &rot_behavior::Runtime {
    runtime.app().runtime.as_ref().unwrap()
}

/// X of this game's own capsule, and of each capsule another game plays,
/// as the sample script decides: the host plays capsule 1, and a capsule
/// the host gave to a peer is that peer's.
fn capsules(runtime: &rot_app::Runtime<PlayerApp>) -> (f32, Vec<f32>) {
    let game = game(runtime);
    let owners = game.net_owners().unwrap();
    let x = |id: &str| game.object_translation(id).unwrap()[0];
    let ids = ["capsule-1", "capsule-2", "capsule-3", "capsule-4"];
    let mut own = None;
    let mut remote = Vec::new();
    for (number, id) in (1..).zip(ids) {
        match owners.get(id) {
            None if number == 1 => own = Some(x(id)),
            Some(&(peer, mine)) if number == 1 || peer != 1 => {
                if mine {
                    own = Some(x(id));
                } else {
                    remote.push(x(id));
                }
            }
            _ => {}
        }
    }
    (own.unwrap_or(f32::NAN), remote)
}

fn ui_text(runtime: &rot_app::Runtime<PlayerApp>, id: &str) -> String {
    let ui = game(runtime).draw_frame().ui().unwrap();
    let text = ui.overrides.get(id).and_then(|e| e.text.as_deref());
    text.unwrap_or_default().to_owned()
}

fn status(runtime: &rot_app::Runtime<PlayerApp>) -> String {
    ui_text(runtime, "status-text")
}

fn scores(runtime: &rot_app::Runtime<PlayerApp>) -> String {
    ui_text(runtime, "scores-text")
}

fn walk_z(move_z: f64) -> ActionFrame {
    let mut frame = frame(None, 0.0);
    frame
        .0
        .insert("move_z".into(), ActionValue::Axis1d { value: move_z });
    frame
}

type Player = rot_app::Runtime<PlayerApp>;

/// Runs both games a tick at a time, as two windows would, until `done`.
fn run(
    a: &mut Player,
    b: &mut Player,
    input: impl Fn(u32) -> (ActionFrame, ActionFrame),
    done: impl Fn(&Player, &Player) -> bool,
) {
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    let mut tick = 0;
    while !done(a, b) {
        assert!(
            Instant::now() < deadline,
            "timed out: {:?} / {:?}",
            capsules(a),
            capsules(b)
        );
        let (fa, fb) = input(tick);
        step(a, fa);
        step(b, fb);
        tick += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Looks nothing up: each join waits until the test sends it a port, then
/// reaches that port on this computer.
#[derive(Default)]
struct StalledLookup {
    ports: std::sync::Mutex<Option<std::sync::mpsc::Receiver<u16>>>,
    resolved: std::sync::atomic::AtomicUsize,
}

impl rot_app::Dialer for StalledLookup {
    fn resolve(&self, _: &str, _: u16) -> std::io::Result<Vec<std::net::SocketAddr>> {
        let port = self.ports.lock().unwrap().as_ref().unwrap().recv();
        self.resolved
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let port = port.map_err(|_| std::io::Error::other("the test ended"))?;
        Ok(vec![std::net::SocketAddr::from(([127, 0, 0, 1], port))])
    }

    fn connect(
        &self,
        addr: std::net::SocketAddr,
        timeout: std::time::Duration,
    ) -> std::io::Result<TcpStream> {
        assert!(addr.ip().is_loopback(), "tests connect only to loopback");
        TcpStream::connect_timeout(&addr, timeout)
    }
}

fn stalled_player(
    scene: &ComponentScene,
    assets: &rot_assets::AssetStore,
    udp: u16,
    dialer: &std::sync::Arc<StalledLookup>,
) -> Player {
    let mut runtime = player(scene, assets, Some(udp));
    let app = runtime.app_mut();
    app.net = app.net.take().map(|net| net.with_dialer(dialer.clone()));
    runtime
}

#[test]
fn a_stalled_join_keeps_the_game_ticking_and_a_new_scene_abandons_it() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (scene, assets, _temp) = sample_scene(port);
    let (release, ports) = std::sync::mpsc::channel();
    let dialer = std::sync::Arc::new(StalledLookup {
        ports: std::sync::Mutex::new(Some(ports)),
        ..StalledLookup::default()
    });
    let mut a = player(&scene, &assets, Some(udp));
    let mut b = stalled_player(&scene, &assets, udp, &dialer);
    run(
        &mut a,
        &mut b,
        |tick| (frame((tick == 0).then_some("host"), 0.0), frame(None, 0.0)),
        |a, _| status(a).starts_with("Hosting as peer 1."),
    );

    // B presses J and its lookup hangs for two seconds of ticks: every
    // tick still runs, as quickly as the host's.
    let first = b.tick();
    let (mut slowest_a, mut slowest_b) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for tick in 0..120 {
        let started = Instant::now();
        step(&mut a, frame(None, 0.0));
        slowest_a = slowest_a.max(started.elapsed());
        let started = Instant::now();
        step(&mut b, frame((tick == 0).then_some("join"), 1.0));
        slowest_b = slowest_b.max(started.elapsed());
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    eprintln!("slowest of 120 steps: host {slowest_a:?}, stalled joiner {slowest_b:?}");
    assert_eq!(b.tick() - first, 120);
    assert_eq!(status(&b), "Joining...");
    assert!(
        slowest_b < std::time::Duration::from_millis(500),
        "{slowest_b:?}"
    );
    assert!(status(&a).ends_with("Others here: 0."), "{}", status(&a));

    // The lookup answers and B joins A's session.
    release.send(port).unwrap();
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 0.0), frame(None, 0.0)),
        |a, b| capsules(a).1.len() == 1 && capsules(b).1.len() == 1,
    );
    assert!(
        status(&b).starts_with("Connected as peer 2."),
        "{}",
        status(&b)
    );

    // C presses J and, while its lookup hangs, starts its scene again. The
    // lookup answering later joins nobody to A's session.
    let mut c = stalled_player(&scene, &assets, udp, &dialer);
    for tick in 0..5 {
        step(&mut c, frame((tick == 0).then_some("join"), 0.0));
    }
    assert_eq!(status(&c), "Joining...");
    c.reset().unwrap();
    step(&mut c, frame(None, 0.0));
    assert!(status(&c).starts_with("Offline."), "{}", status(&c));
    release.send(port).unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    while dialer.resolved.load(std::sync::atomic::Ordering::SeqCst) < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for _ in 0..30 {
        step(&mut a, frame(None, 0.0));
        step(&mut b, frame(None, 0.0));
        step(&mut c, frame(None, 0.0));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(status(&a).ends_with("Others here: 1."), "{}", status(&a));
    assert!(status(&c).starts_with("Offline."), "{}", status(&c));
    assert_eq!(capsules(&a).1.len(), 1);
}

#[test]
fn two_players_host_join_and_see_each_others_capsule_follow() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (scene, assets, _temp) = sample_scene(port);
    // A headless player has no driver: pressing H changes nothing.
    let mut offline = player(&scene, &assets, None);
    for tick in 0..5 {
        step(&mut offline, frame((tick == 0).then_some("host"), 0.0));
    }
    assert!(
        status(&offline).starts_with("Offline."),
        "{}",
        status(&offline)
    );
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    drop(offline);

    let mut a = player(&scene, &assets, Some(udp));
    let mut b = player(&scene, &assets, Some(udp));

    run(
        &mut a,
        &mut b,
        |tick| match tick {
            // B finds A's announced game and joins the first result.
            0 => (frame(Some("host"), 0.0), frame(None, 0.0)),
            2 => (frame(None, 0.0), frame(Some("find"), 0.0)),
            _ => (frame(None, 0.0), frame(None, 0.0)),
        },
        |a, b| capsules(a).1.len() == 1 && capsules(b).1.len() == 1,
    );
    assert!(
        status(&a).starts_with("Hosting as peer 1."),
        "{}",
        status(&a)
    );
    assert!(
        status(&b).starts_with("Connected as peer 2."),
        "{}",
        status(&b)
    );

    // A walks right and B walks left for a second. Net Sync sends 20
    // poses a second, yet each copy moves on most ticks: it is smoothed
    // between sends, not moved only when one arrives.
    let seen = std::cell::RefCell::new((Vec::new(), Vec::new()));
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 1.0), frame(None, -1.0)),
        |a, b| {
            let mut seen = seen.borrow_mut();
            seen.0.extend(capsules(b).1);
            seen.1.extend(capsules(a).1);
            capsules(a).0 >= 3.0
        },
    );
    let (b_sees_a, a_sees_b) = seen.into_inner();
    for (copy, name) in [(&b_sees_a, "B's copy of A"), (&a_sees_b, "A's copy of B")] {
        // From its first step to its last, the copy moves on almost every
        // tick; moved only on arrival it would move on one in three.
        let steps: Vec<bool> = copy.windows(2).map(|pair| pair[0] != pair[1]).collect();
        let first = steps.iter().position(|&moved| moved).unwrap();
        let last = steps.iter().rposition(|&moved| moved).unwrap();
        let span = &steps[first..=last];
        let moved = span.iter().filter(|&&moved| moved).count();
        assert!(
            span.len() >= 30 && moved * 10 >= span.len() * 9,
            "{name} moved on {moved} of {} ticks: {copy:?}",
            span.len()
        );
    }
    // Standing still, each copy catches up with the capsule it follows.
    let settled = |a: &Player, b: &Player| {
        let (a_me, a_remote) = capsules(a);
        let (b_me, b_remote) = capsules(b);
        a_remote == [b_me] && b_remote == [a_me]
    };
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 0.0), frame(None, 0.0)),
        settled,
    );
    let (a_me, a_remote) = capsules(&a);
    let (b_me, b_remote) = capsules(&b);
    assert!(a_me >= 3.0 && b_me <= -2.0, "{a_me} {b_me}");
    assert_eq!((a_remote, b_remote), (vec![b_me], vec![a_me]));

    // B rolls a ball: both games show it under one ID, A's copy follows
    // B's rolling through Net Sync, and when B destroys it, it goes from
    // both games.
    let z = |player: &Player| {
        game(player)
            .object_translation("rot-net-2-1")
            .map(|pose| pose[2])
    };
    run(
        &mut a,
        &mut b,
        |tick| (frame(None, 0.0), frame((tick == 0).then_some("ball"), 0.0)),
        |a, b| z(a).is_some() && z(b).is_some(),
    );
    let start = z(&a).unwrap();
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 0.0), frame(None, 0.0)),
        |a, _| z(a).is_some_and(|z| z < start - 1.0),
    );
    // The ball is a Dynamic body that B simulates: it comes to rest on the
    // floor, and A shows it resting in the same place.
    let ball = |player: &Player| game(player).object_translation("rot-net-2-1");
    let last = std::cell::Cell::new(None);
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 0.0), frame(None, 0.0)),
        |a, b| {
            let now = ball(b);
            now.is_some() && last.replace(now) == now && ball(a) == now
        },
    );
    let rest = ball(&b).unwrap();
    assert!(
        (rest[1] - 0.25).abs() < 0.01 && rest[2] < start - 1.0,
        "{rest:?} from {start}"
    );
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 0.0), frame(None, 0.0)),
        |a, b| z(a).is_none() && z(b).is_none(),
    );
    assert_eq!(scores(&a), "Capsule 1: 0    Capsule 2: 0");

    // B rolls another and chases it: catching it raises the score on B's
    // capsule, a shared value both games show.
    let scored = "Capsule 1: 0    Capsule 2: 1";
    run(
        &mut a,
        &mut b,
        |tick| {
            let mut chase = walk_z(-1.0);
            if tick == 0 {
                chase = frame(Some("ball"), 0.0);
                chase
                    .0
                    .insert("move_z".into(), ActionValue::Axis1d { value: -1.0 });
            }
            (frame(None, 0.0), chase)
        },
        |a, b| scores(a) == scored && scores(b) == scored,
    );
    assert!(z(&b).is_none(), "the caught ball is gone");

    // C finds the game later and sees the same score.
    let mut c = player(&scene, &assets, Some(udp));
    let both = "Capsule 1: 0    Capsule 2: 1    Capsule 3: 0";
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    let mut tick = 0;
    while !(scores(&a) == both && scores(&b) == both && scores(&c) == both) {
        assert!(
            Instant::now() < deadline,
            "{} / {} / {}",
            scores(&a),
            scores(&b),
            scores(&c)
        );
        step(&mut a, frame(None, 0.0));
        step(&mut b, frame(None, 0.0));
        step(&mut c, frame((tick == 0).then_some("find"), 0.0));
        tick += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    drop(c);

    // When B's game ends, its capsule returns to A, which hides it.
    drop(b);
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    while !capsules(&a).1.is_empty() {
        assert!(Instant::now() < deadline);
        step(&mut a, frame(None, 0.0));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(status(&a).ends_with("Others here: 0."), "{}", status(&a));
}

/// A game whose network driver reads `time` instead of the system clock.
fn clocked(mut runtime: Player, time: &std::sync::Arc<std::sync::Mutex<Instant>>) -> Player {
    let app = runtime.app_mut();
    let time = time.clone();
    app.net = app
        .net
        .take()
        .map(|net| net.with_clock(move || *time.lock().unwrap()));
    runtime
}

#[test]
fn a_paused_host_stays_in_its_session() {
    use rot_app::Application;

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (scene, assets, _temp) = sample_scene(port);
    let time = std::sync::Arc::new(std::sync::Mutex::new(Instant::now()));
    let mut a = clocked(player(&scene, &assets, Some(udp)), &time);
    let mut b = clocked(player(&scene, &assets, Some(udp)), &time);
    // Offline, the native host has nothing to service.
    assert!(!a.app_mut().service_network());
    run(
        &mut a,
        &mut b,
        |tick| match tick {
            0 => (frame(Some("host"), 0.0), frame(None, 0.0)),
            2 => (frame(None, 0.0), frame(Some("join"), 0.0)),
            _ => (frame(None, 0.0), frame(None, 0.0)),
        },
        |a, b| capsules(a).1.len() == 1 && capsules(b).1.len() == 1,
    );

    // A pauses for 30 seconds of the drivers' time, six times the idle
    // timeout: it does not tick, and the native host services it each
    // frame, while B plays on.
    let pause = |a: &mut Player, b: &mut Player, seconds: u32, serviced: bool| {
        let paused = a.tick();
        for _ in 0..seconds {
            *time.lock().unwrap() += std::time::Duration::from_secs(1);
            for _ in 0..20 {
                if serviced {
                    assert!(a.app_mut().service_network());
                }
                step(b, frame(None, 0.0));
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        assert_eq!(a.tick(), paused);
    };
    pause(&mut a, &mut b, 30, true);
    assert!(
        status(&b).starts_with("Connected as peer 2."),
        "{}",
        status(&b)
    );
    assert!(status(&a).ends_with("Others here: 1."), "{}", status(&a));

    // A plays again and still sees B, and B still sees A.
    for _ in 0..10 {
        step(&mut a, frame(None, 0.0));
        step(&mut b, frame(None, 0.0));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(status(&a).ends_with("Others here: 1."), "{}", status(&a));
    assert_eq!((capsules(&a).1.len(), capsules(&b).1.len()), (1, 1));
    assert!(
        status(&b).starts_with("Connected as peer 2."),
        "{}",
        status(&b)
    );

    // Paused without servicing, A is lost to B at the timeout.
    pause(&mut a, &mut b, 6, false);
    assert!(status(&b).starts_with("Offline."), "{}", status(&b));
}

// P5B-242: Start "auto" hosts in player 1 and joins in player 2, with no
// key press, as editor Play with two players runs the sample.
#[test]
fn start_auto_hosts_in_player_one_and_joins_in_player_two() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (mut scene, assets, _temp) = sample_scene(port);
    let session = scene
        .objects
        .iter_mut()
        .find(|o| o.id == "session")
        .unwrap();
    for component in &mut session.components {
        if let Component::Script { binding, .. } = &mut component.kind {
            binding
                .properties
                .insert("start".into(), PropertyValue::Text("auto".into()));
        }
    }
    let numbered = |play: Option<(u8, u8)>| {
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Net Session".into(),
            Box::new(scene.clone()),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            dt,
        )
        .unwrap();
        app.enable_network(discovery(udp));
        if let Some((player, players)) = play {
            app.set_play_players(player, players);
        }
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime
    };
    // An ordinary game is player 1: "auto" hosts.
    let mut a = numbered(None);
    let mut b = numbered(Some((2, 2)));
    run(
        &mut a,
        &mut b,
        |_| (frame(None, 0.0), frame(None, 0.0)),
        |a, b| {
            capsules(a).1.len() == 1
                && capsules(b).1.len() == 1
                && scores(a).contains("Capsule 2")
                && scores(b).contains("Capsule 2")
        },
    );
    assert!(
        status(&a).starts_with("Hosting as peer 1."),
        "{}",
        status(&a)
    );
    assert!(
        status(&b).starts_with("Connected as peer 2."),
        "{}",
        status(&b)
    );
    assert_eq!(scores(&a), "Capsule 1: 0    Capsule 2: 0");
    assert_eq!(scores(&b), "Capsule 1: 0    Capsule 2: 0");
}

// P5B-242: an ordinary game is player 1 of 1; one the editor starts as an
// extra player (`--play-player 2 --play-players 3`) reads its own number.
#[test]
fn an_extra_player_reads_its_number_and_an_ordinary_game_reads_one() {
    use rot_scene::component_scene::ComponentInstance;
    let (mut scene, assets, _temp) = sample_scene(7777);
    let session = scene
        .objects
        .iter_mut()
        .find(|o| o.id == "session")
        .unwrap();
    session.components.push(ComponentInstance {
        id: "players-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: rot_scene::BehaviorBinding {
                target: rot_scene::BindingTarget::Object("session".into()),
                commands: Default::default(),
                state_defaults: Default::default(),
                source_id: "players".into(),
                enabled: true,
                properties: Default::default(),
            },
            source_kind: None,
            movement: Default::default(),
        },
    });
    scene.script_files.insert(
        "players".into(),
        ScriptFile {
            asset_id: "players".into(),
            path: "Assets/Players.lua".into(),
            text: "return {on_update=function(_, _, _, host) host.log('player ' .. host.net.play_player .. ' of ' .. host.net.play_players) end}".into(),
        },
    );
    for (play, expected) in [(None, "player 1 of 1"), (Some((2, 3)), "player 2 of 3")] {
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Net Session".into(),
            Box::new(scene.clone()),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            dt,
        )
        .unwrap();
        if let Some((player, players)) = play {
            app.set_play_players(player, players);
        }
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        step(&mut runtime, frame(None, 0.0));
        let logs: Vec<_> = game(&runtime)
            .script_logs()
            .iter()
            .map(|log| log.message.as_str())
            .filter(|message| message.starts_with("player "))
            .collect();
        assert_eq!(logs, [expected]);
    }
}
