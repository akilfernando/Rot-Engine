//! The editor's script debugger on a built game: pauses between ticks, Reset
//! and scene loads. The port is asked without a link, so no socket opens.
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use rot_app::creation::{BuildScene, SceneCatalog};
use rot_app::debug_link::{Debugger, Port, Run};
use rot_app::{Application, ResourceRoot};
use rot_behavior::debug::{Breakpoint, Resume, StopSnapshot};
use rot_behavior::source_hash;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, Object, Scene, Session};
use serde_json::json;

use super::PlayerApp;

const WAIT: Duration = Duration::from_secs(60);
const PATH: &str = "Assets/Mover.lua";
const LUA: &str = r#"local util = require("Scripts/util")
return {
    on_start = function(_, _, host)
        host.commands.add("go", "Load the other scene", function()
            host.load_scene("second.scene.json")
        end)
    end,
    on_update = function(transform)
        local x = transform.translation[1]
        transform.translation[1] = util.add(x, 1)
    end,
}
"#;
const UTIL: &str = "local util = {}
function util.add(a, b)
    return a + b
end
return util
";

/// One scene; `file` is its own name for the script.
fn scene(id: &str, file: &str) -> ComponentScene {
    let mut base = Scene::empty(id);
    base.objects.push(Object::cube("mover", None));
    let mut scene = ComponentScene::from_legacy(&Session::new(base).unwrap()).unwrap();
    let script = |asset: &str, path: &str, text: &str| ScriptFile {
        asset_id: asset.into(),
        path: path.into(),
        text: text.into(),
    };
    scene
        .script_files
        .insert(file.into(), script("mover-asset", PATH, LUA));
    let util = script("util-asset", "Assets/Scripts/util.lua", UTIL);
    scene.script_modules.insert(util.path.clone(), util);
    scene.objects[0].components.push(ComponentInstance {
        id: "mover-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("mover".into()),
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

fn build(root: &Path) -> rot_app::Runtime<PlayerApp> {
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let mut listed = Vec::new();
    for (id, name, folder) in [("first", "mover-a", ""), ("second", "mover-b", "scenes/1/")] {
        fs::create_dir_all(root.join(folder)).unwrap();
        let at = |file: &str| root.join(format!("{folder}{file}"));
        scene(id, name).save_new(at("scene.json")).unwrap();
        let manifest = json!({
            "format": "rot-application", "version": 5, "title": id,
            "scene": "scene.json", "meshes": {}, "texture_roles": {},
            "tick_nanos": dt.as_nanos() as u64,
        });
        fs::write(at("app.json"), manifest.to_string()).unwrap();
        listed.push(BuildScene {
            scene_id: id.into(),
            file: format!("{id}.scene.json"),
            manifest: format!("{folder}app.json"),
        });
    }
    let mut app = PlayerApp::from_component_scene(
        "Built Game".into(),
        Box::new(scene("first", "mover-a")),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    app.set_catalog(
        ResourceRoot::new(root).unwrap(),
        SceneCatalog::new(listed).unwrap(),
    );
    app.allow_commands(true);
    app.allow_debugger(true);
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime.set_running(true);
    runtime
}

type Job = Box<dyn FnOnce(&mut rot_app::Runtime<PlayerApp>) + Send>;

/// The game on its own thread, advancing as its window does.
struct Game {
    port: Arc<Port>,
    jobs: Option<mpsc::Sender<Job>>,
    /// Frames the window drew, also while no tick runs.
    frames: Arc<AtomicU64>,
    ticks: Arc<AtomicU64>,
    quit: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Game {
    fn new() -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (send, port) = mpsc::channel();
        let (frames, ticks) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let quit = Arc::new(AtomicBool::new(false));
        let (drawn, ticked, asked) = (frames.clone(), ticks.clone(), quit.clone());
        let thread = thread::spawn(move || {
            let temp = tempfile::tempdir().unwrap();
            let mut runtime = build(&temp.path().canonicalize().unwrap());
            send.send(runtime.app().debugger().unwrap()).unwrap();
            while !asked.load(Ordering::Acquire) {
                for job in queue.try_iter() {
                    job(&mut runtime);
                }
                let count = runtime.advance(rot_behavior::DEFAULT_FIXED_TICK).unwrap();
                ticked.fetch_add(count as u64, Ordering::AcqRel);
                drawn.fetch_add(1, Ordering::AcqRel);
                thread::sleep(Duration::from_millis(1));
            }
        });
        Self {
            port: port.recv_timeout(WAIT).expect("the game starts"),
            jobs: Some(jobs),
            frames,
            ticks,
            quit,
            thread: Some(thread),
        }
    }

    /// Run on the game's thread before its next frame.
    fn run(&self, job: impl FnOnce(&mut rot_app::Runtime<PlayerApp>) + Send + 'static) {
        self.jobs.as_ref().unwrap().send(Box::new(job)).unwrap();
    }

    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut rot_app::Runtime<PlayerApp>) -> T + Send + 'static,
    ) -> T {
        let (send, answer) = mpsc::channel();
        self.run(move |runtime| send.send(job(runtime)).unwrap());
        answer.recv_timeout(WAIT).unwrap()
    }

    fn attach(&self) -> Debugger {
        Debugger::direct(&self.port).unwrap().unwrap()
    }

    fn after(&self, counter: &AtomicU64, more: u64) {
        let before = counter.load(Ordering::Acquire);
        wait(|| (counter.load(Ordering::Acquire) >= before + more).then_some(()));
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        // A game left stopped by a failed test goes on and ends.
        self.quit.store(true, Ordering::Release);
        self.port.engine_replaced();
        let ended = self.thread.take().unwrap().join();
        if !thread::panicking() {
            ended.unwrap();
        }
    }
}

fn wait<T>(mut done: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = done() {
            return found;
        }
        assert!(start.elapsed() < WAIT, "it never happened");
        thread::sleep(Duration::from_millis(2));
    }
}

/// A breakpoint as the editor sends it: by the project file.
fn point(path: &str, text: &str, line: u32) -> Breakpoint {
    Breakpoint {
        source_id: path.into(),
        source_hash: source_hash(text),
        line,
        binding_id: None,
    }
}

fn stopped(debugger: &mut Debugger) -> StopSnapshot {
    wait(|| match debugger.status().unwrap().run {
        Run::Stopped(id) => debugger.stop(id).unwrap(),
        _ => None,
    })
}

#[test]
fn a_built_game_pauses_after_a_step_past_the_end_and_continues() {
    let game = Game::new();
    game.after(&game.ticks, 3);
    let mut debugger = game.attach();
    debugger
        .set_breakpoints(&[point(PATH, LUA, 10)], &[])
        .unwrap();
    let stop = stopped(&mut debugger);
    assert_eq!((stop.source_id.as_str(), stop.line), ("mover-a", Some(10)));
    assert!(stop.committed_tick >= 3, "attached in mid-run");
    let step = |debugger: &mut Debugger| {
        wait(|| match debugger.status().unwrap().run {
            Run::Stopped(id) => {
                debugger.resume(Some(id), Resume::Next).unwrap();
                None
            }
            run => (run == Run::Paused).then_some(()),
        });
    };
    step(&mut debugger);
    // The window draws on, no tick runs and the game says it is paused.
    game.after(&game.frames, 1);
    let ticks = game.ticks.load(Ordering::Acquire);
    game.after(&game.frames, 5);
    assert_eq!(game.ticks.load(Ordering::Acquire), ticks);
    let state = |runtime: &mut rot_app::Runtime<PlayerApp>| {
        // Its own Step button does not run a tick past the editor either.
        let tick = runtime.tick();
        runtime.step().unwrap();
        assert_eq!(runtime.tick(), tick);
        (runtime.is_running(), runtime.app().host_running)
    };
    assert_eq!(game.ask(state), (false, false));
    assert!(debugger.resume(None, Resume::Continue).unwrap());
    let next = stopped(&mut debugger);
    assert_eq!(next.committed_tick, stop.committed_tick + 1);
    assert!(game.port.held());

    // Detach from the pause: the game runs on by itself.
    step(&mut debugger);
    debugger.detach();
    game.after(&game.ticks, 3);
    let running = |runtime: &mut rot_app::Runtime<PlayerApp>| {
        (runtime.is_running(), runtime.app().host_running)
    };
    assert_eq!(game.ask(running), (true, true));
}

#[test]
fn a_built_games_breakpoints_stay_through_reset_and_a_scene_load() {
    let game = Game::new();
    let mut debugger = game.attach();
    let points = [
        point(PATH, LUA, 9),
        point("Assets/Scripts/util.lua", UTIL, 3),
    ];
    debugger.set_breakpoints(&points, &[]).unwrap();
    let first = stopped(&mut debugger);
    assert_eq!(first.source_id, "mover-a");
    debugger
        .resume(Some(first.stop.get()), Resume::Continue)
        .unwrap();
    let module = stopped(&mut debugger);
    assert_eq!(module.source_id, "Assets/Scripts/util.lua");

    // Each new run stops in its very first tick.
    let mut last = module;
    for (reset, source) in [(true, "mover-a"), (false, "mover-b"), (true, "mover-b")] {
        game.run(move |runtime| {
            if reset {
                runtime.reset().unwrap();
                runtime.set_running(true);
            } else {
                runtime.app_mut().type_command("go".into()).unwrap();
            }
        });
        let started = wait(|| {
            debugger
                .resume(Some(last.stop.get()), Resume::Continue)
                .unwrap();
            last = stopped(&mut debugger);
            // A scene load starts the count anew; so does Reset.
            (last.source_id == source && last.committed_tick == 0).then(|| last.clone())
        });
        assert_eq!(started.line, Some(9), "{source}");
    }
    let revision = debugger.status().unwrap().scripts;
    let scripts = debugger.scripts(revision).unwrap().unwrap();
    let paths: Vec<_> = scripts
        .iter()
        .map(|script| (script.id.as_str(), script.path.as_str()))
        .collect();
    assert!(paths.contains(&("mover-b", PATH)), "{paths:?}");
    assert!(!paths.iter().any(|(id, _)| *id == "mover-a"), "{paths:?}");
    debugger.detach();
    game.after(&game.ticks, 3);
    // Typed commands reach the scene that was loaded too.
    let typed = |runtime: &mut rot_app::Runtime<PlayerApp>| {
        assert_eq!(runtime.app().scene_id(), "second");
        runtime.app_mut().type_command("help".into())
    };
    assert_eq!(game.ask(typed), Ok(()));
}
