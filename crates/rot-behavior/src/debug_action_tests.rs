//! Stopping and stepping by Visual Script action in a running Play scene:
//! events, branches, loops, functions and waits, and Lua a script calls.
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver};
use std::sync::{atomic::AtomicBool, Arc};
use std::thread;
use std::time::{Duration, Instant};

use rot_assets::visual_script::{ActionLines, VisualScript};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiRect};
use rot_scene::input::InputDevices;
use rot_scene::{ColliderRole, RigidBodyType};

use crate::debug::{
    resolve_watch, ActionSource, Breakpoint, DebugHandle, DebugRunId, DebugSession, Resume,
    StopReason, StopSnapshot, ValueNode, WatchValue,
};
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::physics::tests::{box_object, rb_component};
use crate::visual_script_flow_tests::attach_visual;
use crate::{source_hash, Engine, Limits, Runtime};

struct Script {
    json: String,
    hash: String,
    lines: ActionLines,
}

impl Script {
    fn new(json: &str) -> Self {
        let (text, lines) = VisualScript::parse(json)
            .and_then(|script| script.compile_with_lines())
            .unwrap_or_else(|error| panic!("{json}\n{error}"));
        Self {
            json: json.into(),
            hash: source_hash(&text),
            lines,
        }
    }

    fn point(&self, object: &str, path: &str) -> Breakpoint {
        Breakpoint {
            source_id: format!("{object}-vscript"),
            source_hash: self.hash.clone(),
            line: self
                .lines
                .path(path)
                .unwrap_or_else(|| panic!("{path}"))
                .stop,
            binding_id: None,
        }
    }

    fn actions(&self) -> ActionSource {
        ActionSource {
            source_hash: self.hash.clone(),
            stops: self.lines.stops(),
        }
    }

    /// The path of the action a stop is on, checked to be its first line.
    fn at(&self, stop: &StopSnapshot) -> &str {
        assert_eq!(stop.source_hash, self.hash);
        let line = stop.line.expect("a line");
        let action = self.lines.at_line(line).expect("a line of an action");
        assert_eq!(action.stop, line, "{} stops on its first line", action.path);
        &action.path
    }
}

/// What a Play session left behind.
#[derive(Debug, Default)]
struct Done {
    logs: Vec<String>,
    /// The steps after which the debugger asked Play to pause.
    paused: Vec<usize>,
}

/// Play steps on their own thread, so the test can stop and resume them.
struct Play {
    handle: Option<DebugHandle>,
    wakes: Receiver<()>,
    thread: Option<thread::JoinHandle<Done>>,
}

impl Play {
    fn new(
        scene: ComponentScene,
        points: Vec<Breakpoint>,
        actions: Vec<ActionSource>,
        steps: usize,
    ) -> Self {
        Self::with(scene, points, actions, steps, |_, _, _| {})
    }

    fn with(
        scene: ComponentScene,
        points: Vec<Breakpoint>,
        actions: Vec<ActionSource>,
        steps: usize,
        before: impl Fn(&mut Engine, &mut Runtime, usize) + Send + 'static,
    ) -> Self {
        let (wake, wakes) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let (created_tx, created) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || {
            let mut engine = Engine::with_cancellation(Limits::default(), cancel.clone()).unwrap();
            let (session, handle) = DebugSession::new(
                DebugRunId::new(1),
                cancel,
                points,
                Some(Arc::new(move || {
                    let _ = wake.try_send(());
                })),
            )
            .unwrap();
            handle.set_actions(actions);
            engine.set_debugger(Some(session)).unwrap();
            created_tx.send(handle).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            let mut done = Done::default();
            for step in 0..steps {
                before(&mut engine, &mut runtime, step);
                engine.step(&mut runtime).unwrap();
                if engine.take_debug_pause_requested() {
                    done.paused.push(step);
                }
                done.logs.extend(
                    runtime
                        .take_script_logs()
                        .into_iter()
                        .map(|log| log.message),
                );
            }
            done
        });
        Self {
            handle: Some(created.recv_timeout(Duration::from_secs(10)).unwrap()),
            wakes,
            thread: Some(thread),
        }
    }

    /// The next stop, or None once every step finished.
    fn next(&self) -> Option<Arc<StopSnapshot>> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(stop) = self.handle.as_ref().unwrap().stop() {
                return Some(stop);
            }
            if self.thread.as_ref().is_some_and(|t| t.is_finished()) {
                return None;
            }
            assert!(Instant::now() < deadline, "no stop and no finish");
            let _ = self.wakes.recv_timeout(Duration::from_millis(20));
        }
    }

    fn resume(&self, stop: &StopSnapshot, resume: Resume) {
        self.handle
            .as_ref()
            .unwrap()
            .resume(stop.stop, resume)
            .unwrap();
    }

    fn go(&self, stop: &StopSnapshot, resume: Resume) -> Arc<StopSnapshot> {
        self.resume(stop, resume);
        self.next().expect("another stop")
    }

    /// Each action a step from the next stop visits, until Play ends.
    fn walk(&self, script: &Script, resume: Resume) -> Vec<String> {
        let mut visited = Vec::new();
        while let Some(stop) = self.next() {
            visited.push(script.at(&stop).to_owned());
            self.resume(&stop, resume);
        }
        visited
    }

    fn finish(mut self) -> Done {
        self.thread.take().unwrap().join().unwrap()
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        drop(self.handle.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn scene_of(scripts: &[(&str, &Script)]) -> ComponentScene {
    let mut scene = empty_component_scene("visual-debug");
    for (object, script) in scripts {
        scene.objects.push(simple_object(object, None));
        attach_visual(&mut scene, object, &script.json);
    }
    scene
}

fn lua(scene: &mut ComponentScene, object: &str, code: &str) {
    attach_file_script(
        scene,
        object,
        &format!("{object}-lua"),
        &format!("{object}-lua-file"),
        "Assets/Door.lua",
        code,
        BTreeMap::new(),
    );
}

fn value(stop: &StopSnapshot, frame: usize, path: &str) -> String {
    match resolve_watch(stop, frame, path) {
        WatchValue::Value(node) => match &stop.nodes[node as usize] {
            ValueNode::Number(value) => format!("{value}"),
            ValueNode::Integer(value) => format!("{value}"),
            ValueNode::Text(value) => format!("{value:?}"),
            ValueNode::Object(name) => format!("object {name}"),
            node => format!("{node:?}"),
        },
        other => format!("{other:?}"),
    }
}

/// An event with a branch, both loops, a function and actions after them.
const TOUR: &str = r#"{
    "variables": [{ "name": "count", "value": 0 }, { "name": "aim", "value": [0, 0, 0] }],
    "functions": [{ "name": "tally", "inputs": [{ "name": "by", "type": "number" }], "actions": [
        { "do": "add", "var": "count", "value": { "input": "by" } },
        { "do": "log", "message": "tallied" }] }],
    "events": [{ "on": "update", "actions": [
        { "do": "set", "var": "aim", "value": [1, 2, 3] },
        { "do": "if", "condition": { "left": { "var": "count" }, "op": ">", "right": 5 },
          "then": [{ "do": "log", "message": "high" }],
          "else": [{ "do": "log", "message": "low" }, { "do": "move", "by": [1, 0, 0] }] },
        { "do": "repeat", "times": 2, "actions": [{ "do": "log", "message": { "get": "index" } }] },
        { "do": "while", "condition": { "left": { "var": "count" }, "op": "<", "right": 1 },
          "actions": [{ "do": "add", "var": "count", "value": 1 }] },
        { "do": "run_function", "function": "tally", "inputs": [{ "name": "by", "value": 4 }] },
        { "do": "if", "condition": true, "then": [{ "do": "log", "message": "always" }] },
        { "do": "log", "message": "end" }] }]
}"#;

const TOUR_ORDER: &[&str] = &[
    "events[0].actions[0]",
    "events[0].actions[1]",
    "events[0].actions[1].else[0]",
    "events[0].actions[1].else[1]",
    // A loop is visited before each run and when it ends.
    "events[0].actions[2]",
    "events[0].actions[2].actions[0]",
    "events[0].actions[2]",
    "events[0].actions[2].actions[0]",
    "events[0].actions[2]",
    "events[0].actions[3]",
    "events[0].actions[3].actions[0]",
    "events[0].actions[3]",
    "events[0].actions[4]",
    "functions[0].actions[0]",
    "functions[0].actions[1]",
    // An If that is always true starts with its first action.
    "events[0].actions[5].then[0]",
    "events[0].actions[6]",
];

#[test]
fn a_step_visits_each_action_in_the_order_it_runs() {
    let script = Script::new(TOUR);
    for resume in [Resume::Next, Resume::StepInto] {
        let play = Play::new(
            scene_of(&[("runner", &script)]),
            vec![script.point("runner", "events[0].actions[0]")],
            vec![script.actions()],
            1,
        );
        assert_eq!(play.walk(&script, resume), TOUR_ORDER, "{resume:?}");
        let done = play.finish();
        assert_eq!(done.logs, ["low", "1", "2", "tallied", "always", "end"]);
        // Past the last action the tick finishes, then Play pauses.
        assert_eq!(done.paused.len(), 1);
    }
}

#[test]
fn a_breakpoint_on_any_action_stops_before_it_runs() {
    let script = Script::new(TOUR);
    for path in [
        "events[0].actions[1]",
        "events[0].actions[1].else[1]",
        "events[0].actions[2].actions[0]",
        "events[0].actions[3].actions[0]",
        "functions[0].actions[1]",
        "events[0].actions[5].then[0]",
    ] {
        let play = Play::new(
            scene_of(&[("runner", &script)]),
            vec![script.point("runner", path)],
            vec![script.actions()],
            1,
        );
        let visited = play.walk(&script, Resume::Continue);
        let runs = TOUR_ORDER.iter().filter(|known| **known == path).count();
        assert_eq!(visited, vec![path; runs]);
        let done = play.finish();
        assert_eq!(done.logs.len(), 6);
        assert!(done.paused.is_empty(), "Continue never pauses");
    }
    // An action that does not run does not stop.
    let play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![script.point("runner", "events[0].actions[1].then[0]")],
        vec![script.actions()],
        1,
    );
    assert!(play.next().is_none());
}

#[test]
fn step_out_of_a_function_returns_to_the_action_that_ran_it() {
    let script = Script::new(TOUR);
    let play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![script.point("runner", "functions[0].actions[0]")],
        vec![script.actions()],
        1,
    );
    let inside = play.next().unwrap();
    assert_eq!(inside.reason, StopReason::Breakpoint);
    assert_eq!(value(&inside, 0, "v.count"), "1");
    assert_eq!(value(&inside, 0, "in_by"), "4");
    let out = play.go(&inside, Resume::StepOut);
    assert_eq!(script.at(&out), "events[0].actions[4]");
    assert_eq!(out.reason, StopReason::StepOut);
    assert_eq!(value(&out, 0, "v.count"), "5");
    let next = play.go(&out, Resume::Next);
    assert_eq!(script.at(&next), "events[0].actions[5].then[0]");
    // Step Out at the top of an event goes on, as Continue does.
    play.resume(&next, Resume::StepOut);
    assert!(play.next().is_none());
    assert!(play.finish().paused.is_empty());
}

/// Stops start with the first tick, so On Start is met after its first wait.
const WAITING: &str = r#"{
    "variables": [{ "name": "count", "value": 0 }],
    "events": [
        { "on": "start", "actions": [
            { "do": "wait", "seconds": 0.01 },
            { "do": "log", "message": "first" },
            { "do": "wait", "seconds": 0.05 },
            { "do": "add", "var": "count", "value": 10 },
            { "do": "wait", "seconds": 0.05 },
            { "do": "log", "message": { "var": "count" } }] },
        { "on": "update", "actions": [{ "do": "add", "var": "count", "value": 1 }] }]
}"#;

#[test]
fn a_step_over_a_wait_stops_at_the_action_after_it() {
    let script = Script::new(WAITING);
    for resume in [Resume::Next, Resume::StepInto] {
        let play = Play::new(
            scene_of(&[("runner", &script)]),
            vec![script.point("runner", "events[0].actions[1]")],
            vec![script.actions()],
            12,
        );
        // On Update runs in between and is passed over.
        assert_eq!(
            play.walk(&script, resume),
            [
                "events[0].actions[1]",
                "events[0].actions[2]",
                "events[0].actions[3]",
                "events[0].actions[4]",
                "events[0].actions[5]",
            ]
        );
        let done = play.finish();
        assert_eq!(done.logs.len(), 2);
        assert_eq!(done.paused.len(), 1, "after the event's last action");
        assert!(done.paused[0] > 3);
    }
}

#[test]
fn a_waiting_action_stops_once_and_an_action_after_it_shows_the_variables() {
    let script = Script::new(WAITING);
    let play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![
            script.point("runner", "events[0].actions[2]"),
            script.point("runner", "events[0].actions[5]"),
        ],
        vec![script.actions()],
        12,
    );
    let wait = play.next().unwrap();
    assert_eq!(script.at(&wait), "events[0].actions[2]");
    // On Update has run once by the time the first wait ends.
    assert_eq!(value(&wait, 0, "v.count"), "1");
    let after = play.go(&wait, Resume::Continue);
    assert_eq!(script.at(&after), "events[0].actions[5]");
    let count: f64 = value(&after, 0, "v.count").parse().unwrap();
    assert!(count > 10.0, "{count}");
    assert_eq!(after.binding_id, "runner-visual");
    assert_eq!(after.object_id.as_deref(), Some("runner"));
    play.resume(&after, Resume::Continue);
    assert!(play.next().is_none());
}

/// `sender` emits to `hearer`, whose event waits.
const SENDER: &str = r#"{ "events": [{ "on": "update", "actions": [
    { "do": "emit", "event": "ping", "payload": "hello" }, { "do": "log", "message": "sent" }] }] }"#;
const HEARER: &str = r#"{ "variables": [{ "name": "heard", "value": 0 }], "events": [
    { "on": "event", "name": "ping", "actions": [
        { "do": "add", "var": "heard", "value": 1 },
        { "do": "wait", "seconds": 0.01 },
        { "do": "log", "message": { "var": "heard" } }] }] }"#;

#[test]
fn an_events_listener_stops_and_keeps_its_values_after_a_wait() {
    let (sender, hearer) = (Script::new(SENDER), Script::new(HEARER));
    let scene = scene_of(&[("sender", &sender), ("hearer", &hearer)]);
    let play = Play::new(
        scene,
        vec![
            hearer.point("hearer", "events[0].actions[0]"),
            hearer.point("hearer", "events[0].actions[2]"),
        ],
        vec![sender.actions(), hearer.actions()],
        2,
    );
    let stop = play.next().unwrap();
    assert_eq!(hearer.at(&stop), "events[0].actions[0]");
    assert_eq!(stop.binding_id, "hearer-visual");
    assert_eq!(value(&stop, 0, "payload"), "\"hello\"");
    // The wait ends within the tick, and the next one hears the event again.
    let stop = play.go(&stop, Resume::Continue);
    assert_eq!(hearer.at(&stop), "events[0].actions[2]");
    assert_eq!(value(&stop, 0, "payload"), "\"hello\"");
    assert_eq!(value(&stop, 0, "v.heard"), "1");
    let stop = play.go(&stop, Resume::Continue);
    assert_eq!(hearer.at(&stop), "events[0].actions[0]");
    let stop = play.go(&stop, Resume::Continue);
    assert_eq!(hearer.at(&stop), "events[0].actions[2]");
    assert_eq!(value(&stop, 0, "v.heard"), "2");
    play.resume(&stop, Resume::Continue);
    assert!(play.next().is_none());
    drop(play);

    // A step passes over another object's listener; Step Into enters it, and
    // Step Out returns to the action that sent the event.
    let hearer = Script::new(
        r#"{ "events": [{ "on": "event", "name": "ping", "actions": [
            { "do": "log", "message": "a" }, { "do": "log", "message": "b" }] }] }"#,
    );
    let scene = scene_of(&[("sender", &sender), ("hearer", &hearer)]);
    let points = vec![sender.point("sender", "events[0].actions[0]")];
    let actions = vec![sender.actions(), hearer.actions()];
    let play = Play::new(scene.clone(), points.clone(), actions.clone(), 1);
    let stop = play.next().unwrap();
    let next = play.go(&stop, Resume::Next);
    assert_eq!(sender.at(&next), "events[0].actions[1]");
    drop(play);
    let play = Play::new(scene, points, actions, 1);
    let stop = play.next().unwrap();
    let into = play.go(&stop, Resume::StepInto);
    assert_eq!(hearer.at(&into), "events[0].actions[0]");
    let out = play.go(&into, Resume::StepOut);
    assert_eq!(sender.at(&out), "events[0].actions[0]");
}

const DOOR: &str = r#"local health = 100
return {
    functions = {
        take_damage = function(_, host, amount)
            health = health - amount
            return health
        end,
    },
}
"#;
const HITTER: &str = r#"{ "variables": [{ "name": "left", "value": 0 }], "events": [{ "on": "update", "actions": [
    { "do": "call_script_function", "function": "take_damage", "args": [10], "result": "left" },
    { "do": "log", "message": { "var": "left" } }] }] }"#;

#[test]
fn a_called_lua_function_stops_steps_by_line_and_returns_to_the_actions() {
    let script = Script::new(HITTER);
    let mut scene = scene_of(&[("door", &script)]);
    lua(&mut scene, "door", DOOR);
    let in_lua = |line| Breakpoint {
        source_id: "door-lua-file".into(),
        source_hash: source_hash(DOOR),
        line,
        binding_id: None,
    };
    // A breakpoint in the called function, with the calling action beneath.
    let play = Play::new(scene.clone(), vec![in_lua(5)], vec![script.actions()], 1);
    let stop = play.next().unwrap();
    assert_eq!(
        (stop.source_id.as_str(), stop.line),
        ("door-lua-file", Some(5))
    );
    let caller = stop
        .frames
        .iter()
        .filter(|frame| frame.source.as_deref() == Some("@rot/door-vscript"))
        .find_map(|frame| script.lines.at_line(frame.line?))
        .expect("the calling action is on the call stack");
    assert_eq!(caller.path, "events[0].actions[0]");
    // Stepping goes line by line in Lua, then to the next action.
    let stop = play.go(&stop, Resume::Next);
    assert_eq!(
        (stop.source_id.as_str(), stop.line),
        ("door-lua-file", Some(6))
    );
    let stop = play.go(&stop, Resume::Next);
    assert_eq!(script.at(&stop), "events[0].actions[1]");
    assert_eq!(value(&stop, 0, "v.left"), "90");
    drop(play);

    // From the action: a step passes over the Lua function, Step Into enters
    // it, and Step Out returns to the action.
    let points = vec![script.point("door", "events[0].actions[0]")];
    let play = Play::new(scene.clone(), points.clone(), vec![script.actions()], 1);
    let stop = play.next().unwrap();
    let next = play.go(&stop, Resume::Next);
    assert_eq!(script.at(&next), "events[0].actions[1]");
    drop(play);
    let play = Play::new(scene, points, vec![script.actions()], 1);
    let stop = play.next().unwrap();
    let into = play.go(&stop, Resume::StepInto);
    assert_eq!(
        (into.source_id.as_str(), into.line),
        ("door-lua-file", Some(5))
    );
    let out = play.go(&into, Resume::StepOut);
    assert_eq!(script.at(&out), "events[0].actions[0]");
    let next = play.go(&out, Resume::Next);
    assert_eq!(script.at(&next), "events[0].actions[1]");
}

#[test]
fn a_step_past_a_wait_that_never_ends_lets_the_game_run_on() {
    let script = Script::new(
        r#"{ "variables": [{ "name": "ticks", "value": 0 }], "events": [
            { "on": "start", "actions": [
                { "do": "wait", "seconds": 0.01 }, { "do": "log", "message": "waited" },
                { "do": "wait", "seconds": 1 }, { "do": "log", "message": "never" }] },
            { "on": "update", "actions": [{ "do": "add", "var": "ticks", "value": 1 },
                { "do": "if", "condition": { "left": { "var": "ticks" }, "op": ">", "right": 4 },
                  "then": [{ "do": "destroy" }] }] }] }"#,
    );
    let play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![script.point("runner", "events[0].actions[2]")],
        vec![script.actions()],
        12,
    );
    assert_eq!(play.walk(&script, Resume::Next), ["events[0].actions[2]"]);
    let done = play.finish();
    assert_eq!(done.logs, ["waited"]);
    assert!(done.paused.is_empty(), "{done:?}");
}

#[test]
fn dropping_the_handle_at_a_stop_ends_play_instead_of_waiting() {
    let script = Script::new(TOUR);
    let mut play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![script.point("runner", "events[0].actions[2]")],
        vec![script.actions()],
        1,
    );
    assert!(play.next().is_some());
    drop(play.handle.take());
    // The step reports the cancellation, which the test's thread unwraps.
    assert!(play.thread.take().unwrap().join().is_err());
}

/// The file is saved during a stop: the tick goes on in the text it started.
#[test]
fn an_edit_at_a_stop_leaves_the_stopped_script_stepping_by_action() {
    let script = Script::new(TOUR);
    let edited = Script::new(HITTER);
    let play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![script.point("runner", "events[0].actions[3]")],
        vec![script.actions()],
        1,
    );
    let stop = play.next().unwrap();
    let handle = play.handle.as_ref().unwrap();
    handle.set_actions(vec![edited.actions()]);
    handle
        .set_breakpoints(vec![edited.point("runner", "events[0].actions[0]")])
        .unwrap();
    let next = play.go(&stop, Resume::Next);
    assert_eq!(script.at(&next), "events[0].actions[3].actions[0]");
    play.resume(&next, Resume::Continue);
    assert!(play.next().is_none());
}

/// Two copies of one file: a mark stops both, and a step stays with the
/// object it is in.
#[test]
fn a_step_stays_with_the_object_it_stopped_on() {
    let script = Script::new(
        r#"{ "events": [{ "on": "update", "actions": [
            { "do": "log", "message": "a" }, { "do": "log", "message": "b" }] }] }"#,
    );
    let mut scene = scene_of(&[("one", &script), ("two", &script)]);
    let shared = scene.script_files.remove("two-vscript").unwrap();
    scene.script_files.insert("two-vscript".into(), shared);
    let play = Play::new(
        scene,
        vec![
            script.point("one", "events[0].actions[0]"),
            script.point("two", "events[0].actions[0]"),
        ],
        vec![script.actions()],
        1,
    );
    let first = play.next().unwrap();
    assert_eq!(first.binding_id, "one-visual");
    let second = play.go(&first, Resume::Next);
    assert_eq!(second.binding_id, "one-visual");
    assert_eq!(script.at(&second), "events[0].actions[1]");
    let third = play.go(&second, Resume::Continue);
    assert_eq!(third.binding_id, "two-visual");
}

#[test]
fn a_click_stops_and_play_goes_on() {
    let script = Script::new(
        r#"{ "variables": [{ "name": "clicks", "value": 0 }], "events": [{ "on": "click", "actions": [
            { "do": "add", "var": "clicks", "value": 1 },
            { "do": "log", "message": { "var": "clicks" } }] }] }"#,
    );
    let mut scene = empty_component_scene("visual-click");
    scene.objects.push(simple_object("canvas", None));
    scene.objects.push(simple_object("press", Some("canvas")));
    let component = |id: &str, kind| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    };
    scene.objects[0].components.push(component(
        "canvas-ui",
        Component::UiCanvas(UiCanvas::default()),
    ));
    scene.objects[1].components.extend([
        component("press-rect", Component::UiRect(UiRect::default())),
        component("press-button", Component::UiButton(UiButton::default())),
    ]);
    attach_visual(&mut scene, "press", &script.json);
    let play = Play::with(
        scene,
        vec![script.point("press", "events[0].actions[0]")],
        vec![script.actions()],
        2,
        |engine, runtime, step| {
            if step == 1 {
                engine
                    .dispatch_game_ui(
                        runtime,
                        &UiInput::Click("press".into()),
                        &InputDevices::default(),
                    )
                    .unwrap();
                let logs = runtime.take_script_logs();
                assert_eq!(logs.last().unwrap().message, "1");
            }
        },
    );
    let stop = play.next().unwrap();
    assert_eq!(script.at(&stop), "events[0].actions[0]");
    assert_eq!(stop.object_id.as_deref(), Some("press"));
    let stop = play.go(&stop, Resume::Next);
    assert_eq!(script.at(&stop), "events[0].actions[1]");
    assert_eq!(value(&stop, 0, "v.clicks"), "1");
    play.resume(&stop, Resume::Continue);
    assert!(play.next().is_none());
    play.finish();
}

#[test]
fn an_events_other_object_is_shown_by_name_before_and_after_a_wait() {
    let script = Script::new(
        r#"{ "events": [{ "on": "trigger_enter", "actions": [
            { "do": "log", "message": "in" }, { "do": "wait", "seconds": 0.01 },
            { "do": "log", "message": "later" }] }] }"#,
    );
    let mut scene = empty_component_scene("visual-trigger");
    scene.gravity = Some([0.0; 3]);
    let mut zone = box_object("zone", [0.0; 3], [1.0; 3], None);
    if let Component::Collider { role, .. } = &mut zone.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    scene.objects.push(zone);
    scene.objects.push(box_object(
        "visitor",
        [0.0; 3],
        [0.25; 3],
        Some(rb_component("visitor-rb", RigidBodyType::Dynamic)),
    ));
    let name = scene.objects[1].name.clone();
    attach_visual(&mut scene, "zone", &script.json);
    let play = Play::new(
        scene,
        vec![script.point("zone", "events[0].actions[0]")],
        vec![script.actions()],
        6,
    );
    let mut stop = play.next().unwrap();
    for path in [
        "events[0].actions[0]",
        "events[0].actions[1]",
        "events[0].actions[2]",
    ] {
        assert_eq!(script.at(&stop), path);
        assert_eq!(value(&stop, 0, "other"), format!("object {name}"));
        play.resume(&stop, Resume::Next);
        if let Some(next) = play.next() {
            stop = next;
        }
    }
    assert_eq!(play.finish().logs, ["in", "later"]);
}

/// Startup runs while Play is being made, before there is a tick to stop in.
#[test]
fn on_start_runs_without_stopping_until_its_first_wait() {
    let script = Script::new(WAITING);
    let play = Play::new(
        scene_of(&[("runner", &script)]),
        vec![
            script.point("runner", "events[0].actions[0]"),
            script.point("runner", "events[0].actions[1]"),
        ],
        vec![script.actions()],
        4,
    );
    assert_eq!(
        play.walk(&script, Resume::Continue),
        ["events[0].actions[1]"]
    );
}

#[test]
fn without_breakpoints_no_line_hook_or_context_is_made() {
    let script = Script::new(TOUR);
    let scene = scene_of(&[("runner", &script)]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(!engine.debugger_armed.get());
    assert_eq!(runtime.take_script_logs().len(), 6);
    let _none = crate::debug::CalledScript::enter(&engine.lua, |_| {
        panic!("a context is only made for a debugger")
    });
}

/// A debugger attached to a running game never saw On Start. The variables
/// show once a callback of the script has run; a script that only listens to
/// events shows what the event passed, not its variables (follow-ups.csv).
#[test]
fn attach_mid_run_shows_a_visual_scripts_variables() {
    let (sender, hearer) = (Script::new(SENDER), Script::new(HEARER));
    let script = Script::new(WAITING);
    let scene = scene_of(&[
        ("runner", &script),
        ("sender", &sender),
        ("hearer", &hearer),
    ]);
    let points = vec![
        script.point("runner", "events[0].actions[5]"),
        hearer.point("hearer", "events[0].actions[0]"),
    ];
    let actions = vec![script.actions(), hearer.actions()];
    let (attached_tx, attached) = mpsc::channel();
    let mut play = Play::with(scene, vec![], vec![], 12, move |engine, _, step| {
        if step == 2 {
            engine.set_debugger(None).unwrap();
            let (session, handle) = DebugSession::new(
                DebugRunId::new(2),
                engine.cancellation(),
                points.clone(),
                None,
            )
            .unwrap();
            handle.set_actions(actions.clone());
            engine.set_debugger(Some(session)).unwrap();
            attached_tx.send(handle).unwrap();
        }
    });
    play.handle = Some(attached.recv_timeout(Duration::from_secs(30)).unwrap());
    let mut waited = false;
    while let Some(stop) = play.next() {
        if stop.binding_id == "hearer-visual" {
            assert_eq!(hearer.at(&stop), "events[0].actions[0]");
            assert_eq!(value(&stop, 0, "payload"), "\"hello\"");
        } else {
            assert_eq!(script.at(&stop), "events[0].actions[5]");
            let count: f64 = value(&stop, 0, "v.count").parse().unwrap();
            assert!(count > 10.0, "{count}");
            waited = true;
        }
        play.resume(&stop, Resume::Continue);
    }
    assert!(waited);
}
