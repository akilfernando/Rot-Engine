//! The script debugger in a running Play scene: stops inside scripts run
//! through `Script:call`, Step Into and Step Out, and watches.
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use rot_scene::component_scene::ComponentScene;

use crate::debug::{
    resolve_watch, Breakpoint, DebugError, DebugHandle, DebugRunId, DebugSession, Resume,
    StopReason, StopSnapshot, ValueNode, WatchValue,
};
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{source_hash, DiagnosticCode, Engine, Limits};

pub(super) const UTIL: &str = "local util = {}
function util.add(a, b)
    return a + b
end
return util
";

pub(super) fn scene(scripts: &[(&str, &str)]) -> ComponentScene {
    let mut scene = empty_component_scene("debug");
    for (id, code) in scripts {
        scene.objects.push(simple_object(id, None));
        let path = format!("Assets/{}.lua", capitalised(id));
        attach_file_script(
            &mut scene,
            id,
            &format!("{id}-script"),
            &format!("{id}-file"),
            &path,
            code,
            BTreeMap::new(),
        );
    }
    let util = rot_scene::component_scene::ScriptFile {
        asset_id: "util".into(),
        path: "Assets/Scripts/util.lua".into(),
        text: UTIL.into(),
    };
    scene.script_modules.insert(util.path.clone(), util);
    scene
}

fn capitalised(id: &str) -> String {
    let mut chars = id.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// A breakpoint on an attached script (`id`) or on the shared module.
pub(super) fn point(id: &str, code: &str, line: u32) -> Breakpoint {
    Breakpoint {
        source_id: if id == "util" {
            "util".into()
        } else {
            format!("{id}-file")
        },
        source_hash: source_hash(code),
        line,
        binding_id: None,
    }
}

struct Report {
    result: Result<(), DiagnosticCode>,
    pause: bool,
    translation: f32,
}

/// One Play step on its own thread, so the test can stop and resume it.
struct Run {
    handle: Option<DebugHandle>,
    wakes: Receiver<()>,
    start: SyncSender<()>,
    done: Receiver<Report>,
    /// Set once the step finished. The engine, and with it the debugger's
    /// side of the session, stays until `release` is dropped, so what a
    /// handle answers does not depend on which thread is quicker.
    stepped: Arc<AtomicBool>,
    release: Option<SyncSender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Run {
    fn spawn(scene: ComponentScene, points: Vec<Breakpoint>, limits: Limits, object: &str) -> Self {
        let object = object.to_owned();
        let (created_tx, created) = mpsc::sync_channel(1);
        let (wake, wakes) = mpsc::sync_channel(1);
        let (start, start_rx) = mpsc::sync_channel(1);
        let (done_tx, done) = mpsc::sync_channel(1);
        let (release, released) = mpsc::sync_channel::<()>(1);
        let stepped = Arc::new(AtomicBool::new(false));
        let finished = stepped.clone();
        let thread = thread::spawn(move || {
            let cancel = Arc::new(AtomicBool::new(false));
            let mut engine = Engine::with_cancellation(limits, cancel.clone()).unwrap();
            let (session, handle) = DebugSession::new(
                DebugRunId::new(3),
                cancel,
                points,
                Some(Arc::new(move || {
                    let _ = wake.try_send(());
                })),
            )
            .unwrap();
            engine.set_debugger(Some(session)).unwrap();
            let runtime = engine.reset_component(&scene, 0);
            created_tx.send(handle).unwrap();
            let mut runtime = runtime.unwrap();
            if start_rx.recv().is_err() {
                return;
            }
            let result = engine.step(&mut runtime).map_err(|error| error.code);
            let _ = done_tx.send(Report {
                result,
                pause: engine.take_debug_pause_requested(),
                translation: runtime.object_translation(&object).unwrap()[0],
            });
            finished.store(true, Ordering::SeqCst);
            let _ = released.recv();
        });
        let handle = created.recv_timeout(Duration::from_secs(10)).unwrap();
        let run = Self {
            handle: Some(handle),
            wakes,
            start,
            done,
            stepped,
            release: Some(release),
            thread: Some(thread),
        };
        run.start.send(()).unwrap();
        run
    }

    fn handle(&self) -> &DebugHandle {
        self.handle.as_ref().unwrap()
    }

    /// Whether the Play step has finished.
    fn stepped(&self) -> bool {
        // A thread that ended without saying so has panicked.
        self.stepped.load(Ordering::SeqCst) || self.thread.as_ref().is_some_and(|t| t.is_finished())
    }

    /// The next stop, or None once the step finished.
    fn next(&self) -> Option<Arc<StopSnapshot>> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(stop) = self.handle().stop() {
                return Some(stop);
            }
            if self.stepped() {
                return None;
            }
            assert!(Instant::now() < deadline, "no stop and no finish");
            let _ = self.wakes.recv_timeout(Duration::from_millis(20));
        }
    }

    fn stop(&self) -> Arc<StopSnapshot> {
        self.next().expect("a stop")
    }

    fn resume(&self, stop: &StopSnapshot, resume: Resume) {
        self.handle().resume(stop.stop, resume).unwrap();
    }

    /// Resume, then return the next stop.
    fn go(&self, stop: &StopSnapshot, resume: Resume) -> Arc<StopSnapshot> {
        self.resume(stop, resume);
        self.stop()
    }

    fn finish(mut self) -> Report {
        let report = self.done.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(self.release.take());
        self.thread.take().unwrap().join().unwrap();
        report
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        drop(self.handle.take());
        drop(self.release.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn at(stop: &StopSnapshot) -> (&str, Option<u32>, StopReason) {
    (stop.source_id.as_str(), stop.line, stop.reason)
}

const DOOR: &str = r#"return {
    functions = {
        open = function(properties, host, by)
            local who = by .. "!"
            return who
        end,
        fail = function()
            error("jammed")
        end,
    },
}
"#;

const LEVER: &str = r#"local util = require("Scripts/util")
local door
return {
    on_start = function(_, _, host)
        door = host.find("door"):script("Door")
    end,
    on_update = function(transform, _, _, host)
        local who = door:call("open", "lever")
        local n = util.add(1, 2)
        local ok = pcall(function() return door:call("fail") end)
        local m = util.add(n, 3)
        transform.translation[1] = ok and 1 or m + #who
    end,
}
"#;

#[test]
fn a_breakpoint_in_a_called_script_stops_there_and_the_caller_returns() {
    let points = vec![point("door", DOOR, 4), point("util", UTIL, 3)];
    let run = Run::spawn(
        scene(&[("door", DOOR), ("lever", LEVER)]),
        points,
        Limits::default(),
        "lever",
    );
    let first = run.stop();
    assert_eq!(at(&first), ("door-file", Some(4), StopReason::Breakpoint));
    assert_eq!(first.binding_id, "door-script");
    assert_eq!(first.object_id.as_deref(), Some("door"));
    assert_eq!(first.frames[0].source.as_deref(), Some("@rot/door-file"));
    // The call stack shows the caller beneath the called function.
    let caller = first
        .frames
        .iter()
        .position(|frame| frame.source.as_deref() == Some("@rot/lever-file"))
        .expect("caller frame");
    assert!(caller > 0);
    assert_eq!(first.frames[caller].line, Some(8));
    // The module the caller runs next is reached under the caller's context
    // after a normal return...
    let second = run.go(&first, Resume::Continue);
    assert_eq!(
        at(&second),
        ("Assets/Scripts/util.lua", Some(3), StopReason::Breakpoint)
    );
    assert_eq!(second.binding_id, "lever-script");
    assert_eq!(second.object_id.as_deref(), Some("lever"));
    // ...and after the called script raised an error that pcall caught.
    let third = run.go(&second, Resume::Continue);
    assert_eq!(third.line, Some(3));
    assert_eq!(third.binding_id, "lever-script");
    assert_eq!(third.frames[1].line, Some(11));
    run.handle().resume(third.stop, Resume::Continue).unwrap();
    let report = run.finish();
    assert_eq!(report.result, Ok(()));
    assert_eq!(report.translation, 12.0);
}

#[test]
fn step_into_and_out_of_a_called_script() {
    let run = Run::spawn(
        scene(&[("door", DOOR), ("lever", LEVER)]),
        vec![point("lever", LEVER, 8)],
        Limits::default(),
        "lever",
    );
    let first = run.stop();
    assert_eq!(at(&first), ("lever-file", Some(8), StopReason::Breakpoint));
    let into = run.go(&first, Resume::StepInto);
    assert_eq!(at(&into), ("door-file", Some(4), StopReason::StepInto));
    assert_eq!(into.binding_id, "door-script");
    let out = run.go(&into, Resume::StepOut);
    assert_eq!(at(&out), ("lever-file", Some(8), StopReason::StepOut));
    assert_eq!(out.binding_id, "lever-script");
    assert_eq!(out.frames[0].source.as_deref(), Some("@rot/lever-file"));
    let next = run.go(&out, Resume::Next);
    assert_eq!(at(&next), ("lever-file", Some(9), StopReason::Next));
    run.handle().resume(next.stop, Resume::Continue).unwrap();
    assert_eq!(run.finish().result, Ok(()));
}

const STEPS: &str = r#"local util = require("Scripts/util")
local function helper(x)
    local doubled = x * 2
    return doubled + 1
end
local function outer(x)
    return helper(x)
end
return {
    on_update = function(transform)
        local a = helper(1)
        local b = util.add(a, 2)
        local c = outer(b)
        transform.translation[1] = c
    end,
}
"#;

#[test]
fn step_into_local_and_module_functions_and_out_to_the_line_of_the_call() {
    let run = Run::spawn(
        scene(&[("steps", STEPS)]),
        vec![point("steps", STEPS, 11)],
        Limits::default(),
        "steps",
    );
    let stop = run.stop();
    assert_eq!(at(&stop), ("steps-file", Some(11), StopReason::Breakpoint));
    // A local function.
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(at(&stop), ("steps-file", Some(3), StopReason::StepInto));
    assert_eq!(stop.frames[1].line, Some(11));
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("steps-file", Some(11), StopReason::StepOut));
    assert_eq!(
        stop.frames[0].line,
        Some(11),
        "the returned function is not shown"
    );
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(at(&stop), ("steps-file", Some(12), StopReason::Next));
    // A module function.
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(
        at(&stop),
        ("Assets/Scripts/util.lua", Some(3), StopReason::StepInto)
    );
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("steps-file", Some(12), StopReason::StepOut));
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(stop.line, Some(13));
    // A tail call: Step Into enters the replacement; Step Out from it
    // returns past the replaced function to the original caller.
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(at(&stop), ("steps-file", Some(7), StopReason::StepInto));
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(at(&stop), ("steps-file", Some(3), StopReason::StepInto));
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("steps-file", Some(13), StopReason::StepOut));
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    let report = run.finish();
    assert_eq!(report.result, Ok(()));
    assert_eq!(report.translation, 11.0);
    assert!(!report.pause);
}

#[test]
fn step_out_of_the_outermost_function_continues_and_a_stale_stop_is_refused() {
    for (resume, other) in [
        (Resume::StepOut, Resume::StepInto),
        (Resume::StepInto, Resume::StepOut),
    ] {
        let run = Run::spawn(
            scene(&[("steps", STEPS)]),
            vec![point("steps", STEPS, 14)],
            Limits::default(),
            "steps",
        );
        let stop = run.stop();
        run.handle().resume(stop.stop, resume).unwrap();
        // The step is over before the stale stop is tried again.
        if resume == Resume::StepOut {
            assert!(run.next().is_none(), "Step Out paused again");
        }
        assert_eq!(
            run.handle().resume(stop.stop, other),
            Err(DebugError::StaleStop)
        );
        assert_eq!(
            run.handle().resume(stop.stop, resume),
            Err(DebugError::StaleStop)
        );
        // Step Into may stop on the callback's closing line first.
        while let Some(stop) = run.next() {
            assert_eq!(resume, Resume::StepInto);
            assert_eq!(stop.reason, StopReason::StepInto);
            run.resume(&stop, Resume::StepInto);
        }
        let report = run.finish();
        assert_eq!(report.result, Ok(()));
        assert_eq!(report.translation, 11.0);
        // Step Out from the outermost function acts as Continue; Step Into
        // pauses Play after the tick, as Step Over does.
        assert_eq!(report.pause, resume == Resume::StepInto);
    }
}

const NESTED: &str = r#"local function inner()
    local x = 1
    return x
end
local function middle()
    local y = inner()
    return y + 1
end
return {
    on_update = function(transform)
        local z = middle()
        transform.translation[1] = z
    end,
}
"#;

#[test]
fn a_breakpoint_met_during_step_out_stops_there() {
    let points = vec![point("nested", NESTED, 6), point("nested", NESTED, 2)];
    let run = Run::spawn(
        scene(&[("nested", NESTED)]),
        points,
        Limits::default(),
        "nested",
    );
    let stop = run.stop();
    assert_eq!(stop.line, Some(6));
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("nested-file", Some(2), StopReason::Breakpoint));
    // The breakpoint ended the step; a new Step Out starts from inner.
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("nested-file", Some(6), StopReason::StepOut));
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("nested-file", Some(11), StopReason::StepOut));
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    assert_eq!(run.finish().translation, 2.0);
}

const COROUTINE: &str = r#"return {
    on_update = function(transform)
        local co = coroutine.create(function(start)
            local value = start + 1
            coroutine.yield(value)
            return value + 1
        end)
        local _, first = coroutine.resume(co, 1)
        local _, second = coroutine.resume(co)
        transform.translation[1] = first + second
    end,
}
"#;

#[test]
fn a_coroutine_resumed_on_the_stepped_line() {
    let start = || {
        Run::spawn(
            scene(&[("co", COROUTINE)]),
            vec![point("co", COROUTINE, 8)],
            Limits::default(),
            "co",
        )
    };
    // Step Over runs the coroutine to its yield.
    let run = start();
    let stop = run.stop();
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(at(&stop), ("co-file", Some(9), StopReason::Next));
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(at(&stop), ("co-file", Some(10), StopReason::Next));
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    assert_eq!(run.finish().translation, 5.0);
    // Step Into enters it; Step Over at its yield stops at the resumer's next
    // line; Step Into resumes it after the yield.
    let run = start();
    let stop = run.stop();
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(at(&stop), ("co-file", Some(4), StopReason::StepInto));
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(stop.line, Some(5));
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(at(&stop), ("co-file", Some(9), StopReason::Next));
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(at(&stop), ("co-file", Some(6), StopReason::StepInto));
    // Step Out of the finished coroutine stops on the line that resumed it.
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("co-file", Some(9), StopReason::StepOut));
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    assert_eq!(run.finish().translation, 5.0);
    // Step Out at a yield stops on the line that resumed it.
    let run = start();
    let stop = run.stop();
    let stop = run.go(&stop, Resume::StepInto);
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("co-file", Some(8), StopReason::StepOut));
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    assert_eq!(run.finish().translation, 5.0);
}

const SUSPENDED: &str = r#"return {
    on_update = function(transform)
        local co = coroutine.create(function() coroutine.yield(1) end)
        coroutine.resume(co)
        transform.translation[1] = 1
    end,
}
"#;

#[test]
fn stepping_past_the_end_pauses_even_with_a_coroutine_left_suspended() {
    for resume in [Resume::Next, Resume::StepInto] {
        let run = Run::spawn(
            scene(&[("suspended", SUSPENDED)]),
            vec![point("suspended", SUSPENDED, 5)],
            Limits::default(),
            "suspended",
        );
        let mut stop = run.stop();
        loop {
            run.resume(&stop, resume);
            match run.next() {
                Some(next) => stop = next,
                None => break,
            }
        }
        let report = run.finish();
        assert_eq!(report.result, Ok(()));
        assert!(report.pause, "{resume:?}");
    }
}

const CAUGHT: &str = r#"local function boom()
    error("caught")
end
local function helper()
    return 1
end
return {
    on_update = function(transform)
        local ok = pcall(boom)
        local v = helper()
        transform.translation[1] = v
    end,
}
"#;

#[test]
fn stepping_stays_right_after_a_caught_error() {
    let run = Run::spawn(
        scene(&[("caught", CAUGHT)]),
        vec![point("caught", CAUGHT, 9)],
        Limits::default(),
        "caught",
    );
    let stop = run.stop();
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(at(&stop), ("caught-file", Some(10), StopReason::Next));
    let stop = run.go(&stop, Resume::StepInto);
    assert_eq!(at(&stop), ("caught-file", Some(5), StopReason::StepInto));
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("caught-file", Some(10), StopReason::StepOut));
    let mut stop = run.go(&stop, Resume::Next);
    assert_eq!(stop.line, Some(11));
    // Step Over to the callback's end: the restored call depth still sees
    // the outermost return and pauses after the tick.
    loop {
        run.resume(&stop, Resume::Next);
        match run.next() {
            Some(next) => stop = next,
            None => break,
        }
    }
    let report = run.finish();
    assert_eq!(report.result, Ok(()));
    assert!(report.pause);
    // A caught error inside a Step Out keeps the step's frame count right.
    let run = Run::spawn(
        scene(&[("caught", CAUGHT)]),
        vec![point("caught", CAUGHT, 2)],
        Limits::default(),
        "caught",
    );
    let stop = run.stop();
    assert_eq!(stop.line, Some(2));
    // The error leaves boom without a return; Step Out stops on the line of
    // the pcall that caught it.
    let stop = run.go(&stop, Resume::StepOut);
    assert_eq!(at(&stop), ("caught-file", Some(9), StopReason::StepOut));
    let stop = run.go(&stop, Resume::Next);
    assert_eq!(at(&stop), ("caught-file", Some(10), StopReason::Next));
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    assert_eq!(run.finish().result, Ok(()));
}

const LOOP: &str = r#"return {
    on_update = function(transform)
        local s = 0
        for i = 1, 200 do s = s + i end
        transform.translation[1] = s
    end,
}
"#;

#[test]
fn stepping_keeps_the_budget_and_the_whole_tick_rollback() {
    for budget in [100, 100_000] {
        let limits = Limits {
            binding_instructions: budget,
            hook_interval: 10,
            ..Limits::default()
        };
        let scene = scene(&[("loop", LOOP)]);
        let plain = {
            let mut engine = Engine::new(limits.clone()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            engine.step(&mut runtime).map_err(|error| error.code)
        };
        for resume in [Resume::StepInto, Resume::StepOut, Resume::Next] {
            let run = Run::spawn(
                scene.clone(),
                vec![point("loop", LOOP, 3)],
                limits.clone(),
                "loop",
            );
            let mut stop = run.stop();
            loop {
                run.resume(&stop, resume);
                match run.next() {
                    Some(next) => stop = next,
                    None => break,
                }
            }
            assert_eq!(run.finish().result, plain, "budget {budget} {resume:?}");
        }
    }
    // Cancelling at a Step Into or Step Out stop discards the whole tick.
    for resume in [Resume::StepInto, Resume::StepOut] {
        let run = Run::spawn(
            scene(&[("nested", NESTED)]),
            vec![point("nested", NESTED, 2)],
            Limits::default(),
            "nested",
        );
        let stop = run.stop();
        let stop = run.go(&stop, resume);
        assert!(stop.line.is_some());
        run.handle().cancel();
        let report = run.finish();
        assert_eq!(report.result, Err(DiagnosticCode::Cancelled));
        assert_eq!(report.translation, 0.0);
    }
}

const WATCHED: &str = r#"return {
    on_update = function(transform, props)
        local speed = 4
        local self = { target = { name = "gate", deep = { x = 1 } }, list = { 10, 20 } }
        local wide = {}
        for i = 1, 40 do wide["k" .. i] = i end
        transform.translation[1] = speed
    end,
}
"#;

#[test]
fn watches_read_the_stop_without_running_code() {
    let run = Run::spawn(
        scene(&[("watched", WATCHED)]),
        vec![point("watched", WATCHED, 7)],
        Limits::default(),
        "watched",
    );
    let stop = run.stop();
    let value = |path: &str| match resolve_watch(&stop, 0, path) {
        WatchValue::Value(node) => Ok(stop.nodes[node as usize].clone()),
        other => Err(other),
    };
    assert!(matches!(value("speed"), Ok(ValueNode::Integer(4))));
    assert!(matches!(value("self.target.name"), Ok(ValueNode::Text(name)) if name == "gate"));
    assert!(matches!(value("self.list.2"), Ok(ValueNode::Integer(20))));
    assert_eq!(value("missing").unwrap_err(), WatchValue::NotFound);
    assert_eq!(value("self.nothing").unwrap_err(), WatchValue::NotFound);
    assert_eq!(value("speed.x").unwrap_err(), WatchValue::NotFound);
    // Two table levels are kept; the third is past the limits.
    assert_eq!(
        value("self.target.deep").unwrap_err(),
        WatchValue::PastLimits
    );
    assert_eq!(
        value("self.target.deep.x").unwrap_err(),
        WatchValue::PastLimits
    );
    // Sixteen entries are kept; the rest are past the limits, never "not found".
    let kept = (1..=40)
        .filter(|i| value(&format!("wide.k{i}")).is_ok())
        .count();
    assert_eq!(kept, 16);
    assert!((1..=40).all(|i| value(&format!("wide.k{i}")).err() != Some(WatchValue::NotFound)));
    // Code is not a watch.
    assert_eq!(value("speed + 1").unwrap_err(), WatchValue::NotFound);
    assert_eq!(value("f()").unwrap_err(), WatchValue::NotFound);
    // The list follows the picked frame: frame 1 has no `speed`.
    assert_ne!(
        resolve_watch(&stop, 1, "speed"),
        resolve_watch(&stop, 0, "speed")
    );
    run.handle().resume(stop.stop, Resume::Continue).unwrap();
    let report = run.finish();
    assert_eq!(report.result, Ok(()));
    assert_eq!(report.translation, 4.0);
}
