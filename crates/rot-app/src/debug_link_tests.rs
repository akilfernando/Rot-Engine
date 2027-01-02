use super::*;
use crate::profile_link::{list, wait_for, Link};
use rot_behavior::debug::{resolve_watch, ValueNode, WatchValue};
use rot_behavior::{source_hash, Limits, Runtime};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, Object, Scene, Session};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread,
};

/// Generous: tests wait on conditions, and this machine is often loaded.
const WAIT: Duration = Duration::from_secs(30);

const LUA: &str = r#"return {
    on_update = function(transform)
        local wide = {}
        for i = 1, 16 do wide[i] = string.rep("x", 250) .. i end
        for i = 1, 8 do wide["row" .. i] = { string.rep('"', 250), string.rep("\1", 250) } end
        local least = 0x8000000000000000
        transform.translation[1] = transform.translation[1] + 1
    end,
}
"#;

fn scene() -> ComponentScene {
    let mut base = Scene::empty("level");
    base.objects.push(Object::cube("mover", None));
    let mut scene = ComponentScene::from_legacy(&Session::new(base).unwrap()).unwrap();
    scene.script_files.insert(
        "mover-file".into(),
        ScriptFile {
            asset_id: "mover-asset".into(),
            path: "Assets/Mover.lua".into(),
            text: LUA.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "mover-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("mover".into()),
                source_id: "mover-file".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

fn point(line: u32) -> Breakpoint {
    Breakpoint {
        source_id: "mover-file".into(),
        source_hash: source_hash(LUA),
        line,
        binding_id: None,
    }
}

/// How a test reaches its game: over the real link, or by asking the port
/// itself where a computer lets tests open no socket.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Link,
    Port,
}

/// A Development Build without a window: a link, and a thread that ticks an
/// engine as the player does.
struct Game {
    root: tempfile::TempDir,
    link: Option<Link>,
    port: Arc<Port>,
    ticks: Arc<AtomicU64>,
    quit: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Game {
    fn new(by: By) -> Self {
        let root = tempfile::tempdir().unwrap();
        let port = Arc::new(Port::default());
        let logs: PathBuf = root.path().join("Sample").join("logs");
        let link = (by == By::Link)
            .then(|| Link::open_with(&logs, "Sample", None, Some(port.clone())).unwrap());
        let (ticks, quit) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let mut threads = Vec::new();
        if by == By::Port {
            let (port, quit) = (port.clone(), quit.clone());
            threads.push(thread::spawn(move || {
                while !quit.load(Ordering::Acquire) {
                    port.drop_silent();
                    thread::sleep(Duration::from_millis(20));
                }
            }));
        }
        let (own, counted, asked) = (port.clone(), ticks.clone(), quit.clone());
        threads.push(thread::spawn(move || {
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime: Runtime = engine.reset_component(&scene(), 0).unwrap();
            own.publish_scripts(vec![Script {
                id: "mover-file".into(),
                path: "Assets/Mover.lua".into(),
                hash: source_hash(LUA),
            }]);
            while !asked.load(Ordering::Acquire) {
                own.sync(&mut engine).unwrap();
                if !own.paused() {
                    engine.step(&mut runtime).unwrap();
                    own.after_tick(&engine);
                    counted.fetch_add(1, Ordering::AcqRel);
                }
                thread::sleep(Duration::from_millis(1));
            }
        }));
        Self {
            root,
            link,
            port,
            ticks,
            quit,
            threads,
        }
    }

    fn running(&self) -> Running {
        list(self.root.path()).pop().expect("the game is listed")
    }

    fn try_attach(&self) -> Result<Debugger, String> {
        if self.link.is_some() {
            return Debugger::attach(&self.running()).unwrap();
        }
        Debugger::direct(&self.port).unwrap()
    }

    fn attach(&self) -> Debugger {
        self.try_attach().unwrap()
    }

    /// The game ran a whole tick more, and another.
    fn goes_on(&self) -> bool {
        let before = self.ticks.load(Ordering::Acquire);
        wait_for(WAIT, || self.ticks.load(Ordering::Acquire) > before + 2)
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        // Closing the link lets a stopped script go on.
        drop(self.link.take());
        self.quit.store(true, Ordering::Release);
        self.port.release(None);
        for thread in self.threads.drain(..) {
            let ended = thread.join();
            if !thread::panicking() {
                ended.unwrap();
            }
        }
    }
}

/// Ask until the game is in a state `wanted` picks.
fn until<T>(debugger: &mut Debugger, wanted: impl Fn(Run) -> Option<T>) -> T {
    let mut found = None;
    let done = wait_for(WAIT, || {
        found = wanted(debugger.status().unwrap().run);
        found.is_some()
    });
    assert!(done, "{:?}", debugger.status());
    found.unwrap()
}

fn stopped(debugger: &mut Debugger) -> StopSnapshot {
    let id = until(debugger, |run| match run {
        Run::Stopped(id) => Some(id),
        _ => None,
    });
    debugger.stop(id).unwrap().expect("the script still waits")
}

#[test]
fn profile_link_debugger_sends_a_full_stop_in_parts() {
    debugger_sends_a_full_stop_in_parts(By::Link);
}
#[test]
fn debug_port_debugger_sends_a_full_stop_in_parts() {
    debugger_sends_a_full_stop_in_parts(By::Port);
}
fn debugger_sends_a_full_stop_in_parts(by: By) {
    let game = Game::new(by);
    let mut debugger = game.attach();
    if by == By::Link {
        assert_eq!(debugger.game(), "Sample");
    }
    let mut scripts = Vec::new();
    assert!(wait_for(WAIT, || {
        let revision = debugger.status().unwrap().scripts;
        scripts = debugger.scripts(revision).unwrap().unwrap_or_default();
        !scripts.is_empty()
    }));
    assert_eq!(scripts[0].path, "Assets/Mover.lua");
    assert_eq!(scripts[0].hash, source_hash(LUA));

    assert_eq!(debugger.set_breakpoints(&[point(7)], &[]).unwrap(), 0);
    let stop = stopped(&mut debugger);
    assert_eq!(
        (stop.source_id.as_str(), stop.line),
        ("mover-file", Some(7))
    );
    assert!(wire::parts(&wire::write_stop(&stop)).len() > 1);
    let value = |path: &str| match resolve_watch(&stop, 0, path) {
        WatchValue::Value(node) => stop.nodes[node as usize].clone(),
        other => panic!("{path}: {other:?}"),
    };
    assert!(matches!(value("least"), ValueNode::Integer(i64::MIN)));
    assert!(matches!(value("wide.16"), ValueNode::Text(text) if text.ends_with("x16")));

    // The game waits; a stop that has passed is neither read nor resumed.
    let ticks = game.ticks.load(Ordering::Acquire);
    let id = stop.stop.get();
    assert!(!debugger.resume(Some(id + 1), Resume::Continue).unwrap());
    assert!(debugger.stop(id + 1).unwrap().is_none());
    assert_eq!(game.ticks.load(Ordering::Acquire), ticks);
    // Past the callback's last line the tick ends and the game pauses.
    assert!(debugger.resume(Some(id), Resume::Next).unwrap());
    let paused = wait_for(WAIT, || match debugger.status().unwrap().run {
        Run::Stopped(id) => {
            debugger.resume(Some(id), Resume::Next).unwrap();
            false
        }
        run => run == Run::Paused,
    });
    assert!(paused);
    assert_eq!(game.ticks.load(Ordering::Acquire), ticks + 1);
    // Continue runs on, to the breakpoint in the next tick.
    assert!(debugger.resume(None, Resume::Continue).unwrap());
    assert!(!debugger.resume(None, Resume::Continue).unwrap());
    let next = stopped(&mut debugger);
    assert_eq!(next.attempted_tick, stop.attempted_tick + 1);
    debugger.detach();
    assert!(game.goes_on());
}

#[test]
fn profile_link_debugger_keeps_good_breakpoints_beside_a_bad_one() {
    debugger_keeps_good_breakpoints_beside_a_bad_one(By::Link);
}
#[test]
fn debug_port_debugger_keeps_good_breakpoints_beside_a_bad_one() {
    debugger_keeps_good_breakpoints_beside_a_bad_one(By::Port);
}
fn debugger_keeps_good_breakpoints_beside_a_bad_one(by: By) {
    let game = Game::new(by);
    let mut debugger = game.attach();
    let mut bad = point(7);
    bad.source_hash = "short".into();
    let mut points = vec![bad, point(7)];
    // One in a file this scene does not run waits for one that does.
    let mut elsewhere = point(7);
    elsewhere.source_id = "Assets/Other.lua".into();
    points.push(elsewhere);
    // Enough to need parts, and to pass the limit; by path, as an editor does.
    points.extend((0..300).map(|line| Breakpoint {
        source_id: "Assets/Mover.lua".into(),
        ..point(1000 + line)
    }));
    assert_eq!(debugger.set_breakpoints(&points, &[]).unwrap(), 1);
    assert_eq!(stopped(&mut debugger).line, Some(7));
    assert_eq!(debugger.status().unwrap().left_out, 301 - 256);
}

#[test]
fn profile_link_second_debugger_is_refused() {
    second_debugger_is_refused(By::Link);
}
#[test]
fn debug_port_second_debugger_is_refused() {
    second_debugger_is_refused(By::Port);
}
fn second_debugger_is_refused(by: By) {
    let game = Game::new(by);
    let mut first = game.attach();
    let refused = |game: &Game| game.try_attach().err();
    assert_eq!(
        refused(&game).as_deref(),
        Some("Another editor is debugging this game.")
    );
    // The first goes on undisturbed, and once it lets go another may come.
    first.set_breakpoints(&[point(7)], &[]).unwrap();
    stopped(&mut first);
    assert!(refused(&game).is_some());
    first.detach();
    let mut second = game.attach();
    // It starts without the first one's breakpoints.
    until(&mut second, |run| (run == Run::Running).then_some(()));
    assert!(game.goes_on());
    second.set_breakpoints(&[point(7)], &[]).unwrap();
    stopped(&mut second);
}

#[test]
fn profile_link_lost_debugger_lets_the_game_go_on() {
    lost_debugger_lets_the_game_go_on(By::Link);
}
#[test]
fn debug_port_lost_debugger_lets_the_game_go_on() {
    lost_debugger_lets_the_game_go_on(By::Port);
}
fn lost_debugger_lets_the_game_go_on(by: By) {
    // The editor closes, or crashes, while the game is stopped.
    let game = Game::new(by);
    let mut debugger = game.attach();
    debugger.set_breakpoints(&[point(7)], &[]).unwrap();
    stopped(&mut debugger);
    drop(debugger);
    assert!(game.goes_on());

    // It hangs: the connection stays open and nothing is asked.
    let mut silent = game.attach();
    silent.set_breakpoints(&[point(7)], &[]).unwrap();
    stopped(&mut silent);
    assert!(LOST <= Duration::from_secs(2));
    assert!(game.goes_on());
    let error = silent.status().expect_err("it learns that it was let go");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
    let mut again = game.attach();
    again.set_breakpoints(&[point(7)], &[]).unwrap();
    stopped(&mut again);
}

/// A paused game syncs only in the frames it is asked to draw.
#[test]
fn debug_port_attaches_to_a_paused_game() {
    let port = Arc::new(Port::default());
    let (wake, frames) = std::sync::mpsc::channel();
    port.wake_with(move || {
        let _ = wake.send(());
    });
    port.publish_scripts(Vec::new());
    let mut debugger = Debugger::direct(&port).unwrap().unwrap();
    assert_eq!(debugger.status().unwrap().run, Run::Waiting);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut draw = |asked: bool| {
        let due = frames.try_iter().count() > 0;
        assert_eq!(due, asked, "a frame was asked for");
        port.sync(&mut engine).unwrap();
    };
    draw(true);
    assert_eq!(debugger.status().unwrap().run, Run::Running);
    // Attached, the editor's questions wake nothing: a paused game rests.
    debugger.status().unwrap();
    draw(false);
    // A scene load took the engine away.
    port.engine_replaced();
    debugger.status().unwrap();
    draw(true);
    debugger.detach();
    draw(true);
    draw(false);
}

/// The Profiler goes off in the game, or the game quits, while attached.
#[test]
fn profile_link_debugger_is_let_go_when_the_link_closes() {
    let mut game = Game::new(By::Link);
    let mut debugger = game.attach();
    debugger.set_breakpoints(&[point(7)], &[]).unwrap();
    stopped(&mut debugger);
    drop(game.link.take());
    assert!(game.goes_on());
    // The editor tells a closed game from one that let go.
    let error = debugger.status().unwrap_err();
    assert_ne!(error.kind(), io::ErrorKind::InvalidData, "{error}");
}

#[test]
fn profile_link_profiler_reads_while_stopped() {
    let game = Game::new(By::Link);
    let mut profiler = Reader::connect(&game.running()).unwrap();
    let mut debugger = game.attach();
    debugger.set_breakpoints(&[point(7)], &[]).unwrap();
    let stop = stopped(&mut debugger).stop.get();
    for _ in 0..5 {
        assert!(profiler.ask().unwrap().frames.is_empty());
        assert_eq!(profiler.command("give_key").unwrap(), Ok(()));
        assert_eq!(debugger.status().unwrap().run, Run::Stopped(stop));
    }
    // A Profiler that leaves takes nothing with it.
    drop(profiler);
    let link = game.link.as_ref().unwrap();
    assert!(wait_for(WAIT, || {
        assert_eq!(debugger.status().unwrap().run, Run::Stopped(stop));
        link.readers() == 1
    }));
}
