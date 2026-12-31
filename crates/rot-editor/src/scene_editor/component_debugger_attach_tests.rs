//! P5B-313: the pane on a running Development Build. Each scenario runs over
//! the game's real link (`profiler_attach_debugger_*`) and, where a computer
//! lets tests open no socket, by asking the game's port (`debugged_game_*`).
use super::super::tests::{open, project, Rig, LIFT};
use super::*;
use rot_app::{debug_link::Port, profile_link};
use rot_behavior::{debug_scripts::RunningScripts, source_hash, Engine, Limits};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, Object, Scene, Session};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;

/// Generous: tests wait on conditions, and this machine is often loaded.
const WAIT: Duration = Duration::from_secs(60);
const PATH: &str = "Assets/Lift.lua";

#[derive(Clone, Copy, PartialEq)]
enum By {
    Link,
    Port,
}

/// A built scene that has its own name for the project's script.
fn built(file: &str, text: &str) -> ComponentScene {
    let mut base = Scene::empty("level");
    base.objects.push(Object::cube("lift", None));
    let mut scene = ComponentScene::from_legacy(&Session::new(base).unwrap()).unwrap();
    scene.script_files.insert(
        file.into(),
        ScriptFile {
            asset_id: "built-lift".into(),
            path: PATH.into(),
            text: text.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "lift-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("lift".into()),
                source_id: file.into(),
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

/// A Development Build without a window. It ticks an engine on its own
/// thread as the player does, and loads another scene when told to.
struct Build {
    root: tempfile::TempDir,
    link: Option<profile_link::Link>,
    port: Arc<Port>,
    ticks: Arc<AtomicU64>,
    quit: Arc<AtomicBool>,
    scenes: mpsc::Sender<ComponentScene>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Build {
    fn start(by: By, first: ComponentScene) -> Self {
        let root = tempfile::tempdir().unwrap();
        let port = Arc::new(Port::default());
        let logs = root.path().join("Sample").join("logs");
        let link = (by == By::Link).then(|| {
            profile_link::Link::open_with(&logs, "Sample", None, Some(port.clone())).unwrap()
        });
        let (ticks, quit) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (scenes, loads) = mpsc::channel();
        scenes.send(first).unwrap();
        let (own, ticked, asked) = (port.clone(), ticks.clone(), quit.clone());
        let thread = thread::spawn(move || {
            let mut running = None;
            while !asked.load(Ordering::Acquire) {
                if let Ok(scene) = loads.try_recv() {
                    let mut engine = Engine::new(Limits::default()).unwrap();
                    let runtime = engine.reset_component(&scene, 0).unwrap();
                    own.engine_replaced();
                    let mut scripts = RunningScripts::default();
                    scripts.update(&engine, &runtime, &scene);
                    let named = scripts.list().into_iter().map(|script| Script {
                        id: script.id,
                        path: script.path,
                        hash: script.hash,
                    });
                    own.publish_scripts(named.collect());
                    running = Some((engine, runtime));
                }
                let (engine, runtime) = running.as_mut().unwrap();
                own.sync(engine).unwrap();
                if !own.paused() {
                    engine.step(runtime).unwrap();
                    own.after_tick(engine);
                    ticked.fetch_add(1, Ordering::AcqRel);
                }
                thread::sleep(Duration::from_millis(1));
            }
        });
        Self {
            root,
            link,
            port,
            ticks,
            quit,
            scenes,
            thread: Some(thread),
        }
    }

    fn load(&self, scene: ComponentScene) {
        self.scenes.send(scene).unwrap();
    }

    /// The game runs whole ticks more, by itself.
    fn goes_on(&self) {
        let before = self.ticks.load(Ordering::Acquire);
        let start = Instant::now();
        while self.ticks.load(Ordering::Acquire) < before + 3 {
            assert!(start.elapsed() < WAIT, "the game stands still");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn let_go(&self) {
        let start = Instant::now();
        while self.port.held() {
            assert!(start.elapsed() < WAIT, "the game is still held");
            thread::sleep(Duration::from_millis(2));
        }
        self.goes_on();
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        drop(self.link.take());
        // A game left stopped by a failed test goes on and ends.
        self.quit.store(true, Ordering::Release);
        self.port.engine_replaced();
        let ended = self.thread.take().unwrap().join();
        if !thread::panicking() {
            ended.unwrap();
        }
    }
}

/// The editor with the pane open on a project whose Lift.lua has a breakpoint
/// at line 8, and a running build of it.
struct Desk {
    editor: ComponentWorkspace,
    rig: Rig,
    build: Build,
    path: std::path::PathBuf,
    _project: tempfile::TempDir,
}

impl Desk {
    fn new(by: By, text: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = project(dir.path());
        let mut desk = Self {
            editor: open(&path),
            rig: Rig {
                ctx: egui::Context::default(),
                time: 0.0,
            },
            build: Build::start(by, built("lift-a", text)),
            path,
            _project: dir,
        };
        crate::editor_theme::configure(&desk.rig.ctx);
        desk.until(|editor| {
            editor
                .assets
                .as_ref()
                .is_some_and(|assets| assets.ready_script("lift").is_some())
        });
        desk.editor.command(Action::ScriptDebugger);
        desk.frame();
        desk.build.goes_on();
        desk.attach();
        desk
    }

    fn attach(&mut self) {
        if self.build.link.is_some() {
            self.editor.debugger.menu.root = Some(self.build.root.path().to_owned());
            self.click(Text::ProfileAttach.plain());
            self.click(&format!("Sample · process {}", std::process::id()));
        } else {
            let link = Link::direct(&self.build.port);
            let ctx = self.rig.ctx.clone();
            self.editor.take_debugger(link, "Sample".into(), &ctx);
        }
        assert!(
            self.editor.debugger.game.is_some(),
            "{:?}",
            self.editor.debugger.game_note
        );
    }

    fn frame(&mut self) -> Vec<String> {
        self.rig
            .frame(&mut self.editor, Vec::new())
            .into_iter()
            .filter_map(|shape| match shape.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    fn click(&mut self, label: &str) {
        self.rig.click(&mut self.editor, label);
    }

    #[track_caller]
    fn until(&mut self, done: impl Fn(&ComponentWorkspace) -> bool) {
        let start = Instant::now();
        while !done(&self.editor) {
            assert!(
                start.elapsed() < WAIT,
                "{:?}",
                self.editor.debugger.game_note
            );
            self.frame();
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait for a stop of the game other than `previous`.
    #[track_caller]
    fn stopped(&mut self, previous: Option<StopId>) -> Arc<StopSnapshot> {
        let stop = |editor: &ComponentWorkspace| {
            let stop = editor.debugger.game.as_ref()?.stop()?;
            (Some(stop.stop) != previous).then_some(stop)
        };
        self.until(|editor| stop(editor).is_some());
        let stop = stop(&self.editor).unwrap();
        self.frame();
        stop
    }

    fn drawn(&mut self, text: &str) -> bool {
        self.frame();
        self.frame().iter().any(|drawn| drawn == text)
    }
}

fn steps_a_headless_build(by: By) {
    let mut desk = Desk::new(by, LIFT);
    let first = desk.stopped(None);
    assert_eq!((first.source_id.as_str(), first.line), ("lift-a", Some(8)));
    assert!(first.committed_tick > 0, "attached in mid-run");
    // The game's own name for the file is not shown: its path is.
    for text in [
        "Stopped at Assets/Lift.lua:8",
        "Sample · Stopped",
        "= 2",
        "Detach",
    ] {
        assert!(desk.drawn(text), "{text}: {:?}", desk.frame());
    }
    assert!(!desk.drawn(Text::StopPlay.plain()));
    assert!(!desk.drawn(Text::DebuggerChanged.plain()));

    // The keys and the buttons step the game.
    desk.rig.key(&mut desk.editor, egui::Key::F11, false);
    let into = desk.stopped(Some(first.stop));
    assert_eq!(into.line, Some(2));
    assert_eq!(desk.editor.watch_text(Some(&into), "level"), "10");
    let frames = desk.frame();
    let caller = |text: &String| text.ends_with("Assets/Lift.lua:8");
    assert!(frames.iter().any(caller), "{frames:?}");
    desk.click("Step Out");
    let out = desk.stopped(Some(into.stop));
    assert_eq!(out.line, Some(8));
    desk.click("Step");
    let last = desk.stopped(Some(out.stop));
    assert_eq!(last.line, Some(9));

    // Lua stops at the function's `end` too; a step past it leaves the game
    // between two ticks.
    desk.click("Step");
    let last = desk.stopped(Some(last.stop));
    assert_eq!(last.line, Some(10));
    desk.click("Step");
    desk.until(|editor| editor.debugger.game.as_ref().unwrap().run() == Run::Paused);
    assert!(desk.drawn("Sample · Paused"));
    assert_eq!(desk.editor.debugger_commands(), (true, false, true));
    desk.click("Continue");
    let next = desk.stopped(Some(last.stop));
    assert_eq!(next.line, Some(8));
    assert_eq!(next.committed_tick, last.committed_tick + 1);

    // Detach, and the game goes on.
    desk.click("Detach");
    assert!(desk.editor.debugger.game.is_none());
    desk.build.let_go();
    assert!(desk.drawn(Text::StopPlay.plain()));

    // So it does when the editor closes while a script is stopped.
    desk.attach();
    desk.stopped(None);
    let Desk { editor, build, .. } = desk;
    drop(editor);
    build.let_go();
}

fn marks_changed_files(by: By) {
    let older = LIFT.replace("height = 2", "height = 1");
    let mut desk = Desk::new(by, &older);
    let mark = Text::DebuggerChanged.plain();
    desk.until(|editor| editor.changed_since_build("lift"));
    assert!(desk.drawn(mark));
    desk.build.goes_on();
    assert!(desk.editor.debugger.game.as_ref().unwrap().stop().is_none());
    // A breakpoint that is off is not waited for.
    desk.editor.edit_breakpoint("lift", 8, Some(false)).unwrap();
    assert!(!desk.drawn(mark));
    desk.editor.edit_breakpoint("lift", 8, Some(true)).unwrap();
    assert!(desk.drawn(mark));

    // The next scene has the file as it is now.
    desk.build.load(built("lift-b", LIFT));
    let stop = desk.stopped(None);
    assert_eq!(stop.source_hash, source_hash(LIFT));
    assert!(!desk.drawn(mark));
}

fn survives_a_scene_load(by: By) {
    let mut desk = Desk::new(by, LIFT);
    let first = desk.stopped(None);
    assert_eq!(first.source_id, "lift-a");
    desk.build.load(built("lift-b", LIFT));
    desk.click("Continue");
    let mut last = desk.stopped(Some(first.stop));
    while last.source_id != "lift-b" {
        desk.click("Continue");
        last = desk.stopped(Some(last.stop));
    }
    assert_eq!((last.line, last.committed_tick), (Some(8), 0));
    assert!(desk.drawn("Stopped at Assets/Lift.lua:8"));

    // The editor's own scene may change too: the game stays attached.
    let other = desk.path.with_file_name("other.scene.json");
    std::fs::copy(&desk.path, &other).unwrap();
    let session = rot_scene::component_scene::ComponentSession::open(&other).unwrap();
    desk.editor = ComponentWorkspace::open_in_project(other, session, Some(&mut desk.editor));
    desk.editor.command(Action::ScriptDebugger);
    desk.frame();
    let held = desk.stopped(None);
    assert_eq!(held.stop, last.stop);
    desk.click("Continue");
    assert_eq!(desk.stopped(Some(held.stop)).line, Some(8));
}

fn leaves_play_state_alone(by: By) {
    let mut desk = Desk::new(by, LIFT);
    desk.stopped(None);
    assert!(desk.editor.runtime.debug_snapshot().is_none());
    assert!(!desk.editor.runtime.in_play_mode());
    let context = serde_json::json!({
        "expected_session_token": "scene",
        "expected_revision": desk.editor.session.revision().to_string(),
    });
    let seen = desk
        .editor
        .ai_command("scene", "script_debugger_inspect", &context);
    assert!(seen["result"]["stop"].is_null(), "{seen}");

    // Play takes the debugger back. The game goes on, and Play has its stops.
    desk.editor.command(Action::Play);
    desk.until(|editor| editor.runtime.debug_snapshot().is_some());
    assert!(desk.editor.debugger.game.is_none());
    desk.build.let_go();
    assert!(desk.drawn(Text::DebuggerPlayDetached.plain()));
    assert!(desk.drawn("Stopped at Assets/Lift.lua:8"));
    assert!(desk.drawn(Text::StopPlay.plain()));
    // No game can be chosen until Play stops.
    desk.click(Text::ProfileAttach.plain());
    assert!(!desk.drawn(Text::ProfileRefresh.plain()));
    desk.click(Text::StopPlay.plain());
    desk.until(|editor| {
        editor.runtime.debug_snapshot().is_none() && !editor.runtime.play_view_continues()
    });
    desk.attach();
    desk.stopped(None);
    assert!(!desk.editor.runtime.in_play_mode());
}

/// A refused or lost game is said in the pane, and a second one can come.
fn says_why_a_game_is_not_debugged(by: By) {
    let mut desk = Desk::new(by, LIFT);
    desk.stopped(None);
    let other = Link::direct(&desk.build.port).unwrap();
    assert!(other.is_err(), "one editor at a time");
    let ctx = desk.rig.ctx.clone();
    desk.editor.take_debugger(Ok(other), "Other".into(), &ctx);
    let refused = "Couldn't attach to the game. Another editor is debugging this game.";
    assert!(desk.drawn(refused));
    assert_eq!(desk.editor.debugger.game.as_ref().unwrap().name, "Sample");
}

macro_rules! scenarios {
    ($($link:ident $port:ident $scenario:ident;)+) => {$(
        #[test]
        fn $link() {
            $scenario(By::Link);
        }
        #[test]
        fn $port() {
            $scenario(By::Port);
        }
    )+};
}

scenarios! {
    profiler_attach_debugger_steps_a_headless_build
        debugged_game_steps_a_headless_build steps_a_headless_build;
    profiler_attach_debugger_marks_changed_files
        debugged_game_marks_changed_files marks_changed_files;
    profiler_attach_debugger_survives_a_scene_load
        debugged_game_survives_a_scene_load survives_a_scene_load;
    profiler_attach_debugger_leaves_play_state_alone
        debugged_game_leaves_play_state_alone leaves_play_state_alone;
    profiler_attach_debugger_says_why_a_game_is_refused
        debugged_game_says_why_a_game_is_refused says_why_a_game_is_not_debugged;
}

#[test]
fn debugged_game_that_lets_go_says_why_and_one_that_ended_says_so() {
    let refusal = std::io::Error::new(std::io::ErrorKind::InvalidData, "The debugger is detached.");
    assert_eq!(ending(&refusal), "Lost the game. The debugger is detached.");
    // What the link gives when the other end closed.
    for closed in [
        std::io::Error::other("closed writer"),
        std::io::ErrorKind::UnexpectedEof.into(),
        std::io::ErrorKind::BrokenPipe.into(),
    ] {
        assert_eq!(ending(&closed), Text::DebuggerGameEnded.plain());
    }
}

/// The link closes when the game ends or its Profiler goes off.
#[test]
fn profiler_attach_debugger_says_that_the_game_ended() {
    let mut desk = Desk::new(By::Link, LIFT);
    desk.stopped(None);
    desk.build.link = None;
    desk.until(|editor| editor.debugger.game.is_none());
    assert!(desk.drawn(Text::DebuggerGameEnded.plain()));
    desk.build.goes_on();
}
