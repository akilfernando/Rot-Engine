//! The script debugger attached to a game that already runs, and detached
//! from it: between ticks and from a stop.
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{atomic::AtomicBool, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::debug::{
    Breakpoint, DebugError, DebugHandle, DebugRunId, DebugSession, Resume, StopReason, StopSnapshot,
};
use crate::debug_step_tests::{point, scene, UTIL};
use crate::{DiagnosticCode, Engine, Limits, Runtime};

/// How long a test waits before it is a failure and not a slow machine.
const STUCK: Duration = Duration::from_secs(60);

type Job = Box<dyn FnOnce(&mut Engine, &mut Runtime) + Send>;

/// A game on its own thread, as a player's window owns it.
struct Game {
    jobs: Option<Sender<Job>>,
    thread: Option<thread::JoinHandle<()>>,
}

/// What a tick left behind.
#[derive(Debug, PartialEq)]
struct Ticked {
    result: Result<(), DiagnosticCode>,
    x: f32,
    pause: bool,
    /// Line, call and return events the hook took in this tick.
    line_events: u64,
}

impl Game {
    fn new(scripts: &[(&'static str, &'static str)]) -> Self {
        let (scene, object) = (scene(scripts), scripts[0].0);
        let (jobs, queue) = mpsc::channel::<Job>();
        let thread = thread::Builder::new()
            .name(object.into())
            .spawn(move || {
                let cancel = Arc::new(AtomicBool::new(false));
                let mut engine = Engine::with_cancellation(Limits::default(), cancel).unwrap();
                let mut runtime = engine.reset_component(&scene, 0).unwrap();
                for job in queue {
                    job(&mut engine, &mut runtime);
                }
            })
            .unwrap();
        Self {
            jobs: Some(jobs),
            thread: Some(thread),
        }
    }

    /// Run on the game's thread; the answer comes when it is done.
    fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Engine, &mut Runtime) -> T + Send + 'static,
    ) -> Receiver<T> {
        let (answer, answered) = mpsc::channel();
        self.jobs
            .as_ref()
            .unwrap()
            .send(Box::new(move |engine, runtime| {
                let _ = answer.send(job(engine, runtime));
            }))
            .unwrap();
        answered
    }

    fn begin_tick(&self) -> Receiver<Ticked> {
        self.run(|engine, runtime| {
            let before = engine.line_events.get();
            let result = engine.step(runtime).map_err(|error| error.code);
            Ticked {
                result,
                x: runtime.object_translation("mover").unwrap()[0],
                pause: engine.take_debug_pause_requested(),
                line_events: engine.line_events.get() - before,
            }
        })
    }

    /// A tick in which nothing stops.
    fn tick(&self) -> Ticked {
        self.begin_tick().recv_timeout(STUCK).unwrap()
    }

    fn attach(&self, points: Vec<Breakpoint>) -> DebugHandle {
        self.run(|engine, _| {
            let run = DebugRunId::new(1);
            let (session, handle) =
                DebugSession::new(run, engine.cancellation(), points, None).unwrap();
            engine.set_debugger(Some(session)).unwrap();
            handle
        })
        .recv_timeout(STUCK)
        .unwrap()
    }

    /// Let go in the order a game does it.
    fn detach(&self, handle: DebugHandle) {
        handle.detach();
        self.run(|engine, _| engine.set_debugger(None).unwrap())
            .recv_timeout(STUCK)
            .unwrap();
        drop(handle);
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            // A failed test may leave the game stopped; its handle cancels it.
            if !thread::panicking() {
                thread.join().unwrap();
            }
        }
    }
}

/// The stop a tick runs into.
fn stop(handle: &DebugHandle, tick: &Receiver<Ticked>) -> Arc<StopSnapshot> {
    let deadline = Instant::now() + STUCK;
    loop {
        if let Some(stop) = handle.stop() {
            return stop;
        }
        match tick.recv_timeout(Duration::from_millis(5)) {
            Ok(ticked) => panic!("the tick ended without a stop: {ticked:?}"),
            Err(_) => assert!(Instant::now() < deadline, "no stop and no finish"),
        }
    }
}

fn next_stop(
    handle: &DebugHandle,
    last: &StopSnapshot,
    resume: Resume,
    tick: &Receiver<Ticked>,
) -> Arc<StopSnapshot> {
    handle.resume(last.stop, resume).unwrap();
    stop(handle, tick)
}

const MOVER: &str = r#"local util = require("Scripts/util")
return {
    on_update = function(transform)
        local x = transform.translation[1]
        transform.translation[1] = util.add(x, 1)
    end,
}
"#;

#[test]
fn attach_mid_run_stops_in_a_module() {
    let game = Game::new(&[("mover", MOVER)]);
    assert_eq!(game.tick().x, 1.0);
    let handle = game.attach(vec![point("util", UTIL, 3)]);
    let tick = game.begin_tick();
    let module = stop(&handle, &tick);
    assert_eq!(module.source_id, "Assets/Scripts/util.lua");
    assert_eq!(
        (module.line, module.reason),
        (Some(3), StopReason::Breakpoint)
    );
    assert_eq!(module.binding_id, "mover-script");
    assert_eq!((module.committed_tick, module.attempted_tick), (1, 2));
    let caller = next_stop(&handle, &module, Resume::StepOut, &tick);
    assert_eq!(
        (caller.source_id.as_str(), caller.line, caller.reason),
        ("mover-file", Some(5), StopReason::StepOut)
    );
    handle.resume(caller.stop, Resume::Continue).unwrap();
    assert_eq!(tick.recv_timeout(STUCK).unwrap().x, 2.0);
    game.detach(handle);
}

/// One coroutine the engine resumes, and two the script resumes itself.
const WAITER: &str = r#"local made, wrapped
return {
    on_start = function(_, _, host)
        host.start_coroutine(function()
            while true do
                host.wait_frames(1)
                local waited = 1
            end
        end)
        made = coroutine.create(function()
            while true do
                coroutine.yield()
                local own = 2
            end
        end)
        wrapped = coroutine.wrap(function()
            while true do
                coroutine.yield()
                local inside = 3
            end
        end)
    end,
    on_update = function(transform)
        coroutine.resume(made)
        wrapped()
        transform.translation[1] = transform.translation[1] + 1
    end,
}
"#;

#[test]
fn attach_mid_run_stops_in_a_waiting_coroutine() {
    for (line, name) in [(7, "host.start_coroutine"), (13, "create"), (19, "wrap")] {
        let game = Game::new(&[("mover", WAITER)]);
        game.tick();
        let x = game.tick().x;
        let handle = game.attach(vec![point("mover", WAITER, line)]);
        let tick = game.begin_tick();
        let first = stop(&handle, &tick);
        assert_eq!(first.line, Some(line), "{name}");
        assert_eq!(first.binding_id, "mover-script", "{name}");
        // A step goes on inside the coroutine.
        let next = next_stop(&handle, &first, Resume::Next, &tick);
        assert_eq!(next.reason, StopReason::Next, "{name}");
        assert!(next.line.is_some_and(|at| at.abs_diff(line) <= 2), "{name}");
        handle.resume(next.stop, Resume::Continue).unwrap();
        let ticked = tick.recv_timeout(STUCK).unwrap();
        assert_eq!((ticked.result, ticked.x), (Ok(()), x + 1.0), "{name}");
        game.detach(handle);
        // The coroutines go on with the instruction count alone.
        let after = game.tick();
        assert_eq!((after.x, after.line_events), (x + 2.0, 0), "{name}");
    }
}

#[test]
fn detach_while_stopped_finishes_the_tick() {
    let game = Game::new(&[("mover", MOVER)]);
    game.tick();
    // Every line of the callback stops, and a step is under way.
    let points = vec![
        point("mover", MOVER, 4),
        point("mover", MOVER, 5),
        point("util", UTIL, 3),
    ];
    let handle = game.attach(points);
    let tick = game.begin_tick();
    let first = stop(&handle, &tick);
    let second = next_stop(&handle, &first, Resume::StepInto, &tick);
    handle.detach();
    assert!(handle.stop().is_none());
    assert_eq!(
        handle.resume(second.stop, Resume::Continue),
        Err(DebugError::Disconnected)
    );
    assert_eq!(
        handle.set_breakpoints(vec![]),
        Err(DebugError::Disconnected)
    );
    let ticked = tick.recv_timeout(STUCK).unwrap();
    assert_eq!((ticked.result, ticked.x), (Ok(()), 2.0));
    assert!(!ticked.pause);
    // The handle may go before the engine lets go of its session.
    drop(handle);
    assert_eq!(game.tick().x, 3.0);
    game.run(|engine, _| engine.set_debugger(None).unwrap())
        .recv_timeout(STUCK)
        .unwrap();
    let after = game.tick();
    assert_eq!((after.x, after.line_events), (4.0, 0));
}

/// A step past the end of a callback asks for a pause that must not outlive
/// the client: nobody would be left to continue the game.
#[test]
fn detach_after_a_step_past_the_end_asks_for_no_pause() {
    let game = Game::new(&[("mover", MOVER)]);
    let handle = game.attach(vec![point("mover", MOVER, 5)]);
    let (stepped, wait_stepped) = mpsc::channel();
    let (go, wait_go) = mpsc::channel::<()>();
    let paused = game.run(move |engine, runtime| {
        engine.step(runtime).unwrap();
        stepped.send(()).unwrap();
        wait_go.recv().unwrap();
        engine.take_debug_pause_requested()
    });
    let deadline = Instant::now() + STUCK;
    while wait_stepped.recv_timeout(Duration::from_millis(5)).is_err() {
        assert!(Instant::now() < deadline, "the tick never ended");
        if let Some(stop) = handle.stop() {
            handle.resume(stop.stop, Resume::Next).unwrap();
        }
    }
    handle.detach();
    go.send(()).unwrap();
    assert!(!paused.recv_timeout(STUCK).unwrap());
    game.detach(handle);
}

#[test]
fn detach_then_attach_again_stops() {
    let game = Game::new(&[("mover", WAITER)]);
    game.tick();
    for round in 0..3 {
        let handle = game.attach(vec![point("mover", WAITER, 7), point("mover", WAITER, 25)]);
        let tick = game.begin_tick();
        let first = stop(&handle, &tick);
        assert_eq!(first.line, Some(25), "round {round}");
        let second = next_stop(&handle, &first, Resume::Continue, &tick);
        assert_eq!(second.line, Some(7), "round {round}");
        handle.resume(second.stop, Resume::Continue).unwrap();
        assert_eq!(tick.recv_timeout(STUCK).unwrap().result, Ok(()));
        game.detach(handle);
        assert_eq!(game.tick().line_events, 0, "round {round}");
    }
}

#[test]
fn debugger_not_attached_keeps_count_only_hooks() {
    let game = Game::new(&[("mover", WAITER)]);
    for _ in 0..3 {
        assert_eq!(game.tick().line_events, 0);
    }
    // The same count sees the events an attached debugger needs.
    let handle = game.attach(Vec::new());
    assert!(game.tick().line_events > 0);
    game.detach(handle);
}
