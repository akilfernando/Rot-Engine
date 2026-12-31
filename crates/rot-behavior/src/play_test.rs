//! Play tests: project Lua files in `Tests/` that play the game. A test is a
//! coroutine in a Lua state of its own (`script.rs`), apart from the game's.
//! Each wait gives back how many ticks to step; this module steps the game
//! that often with the input the test holds (`input.rs`) and goes on with the
//! test. The test never runs inside a tick, so it sees committed state only.
//!
//! Ticks decide every result. Clock time only ends a test that takes too long.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use rot_scene::component_scene::ComponentScene;
use serde::Serialize;

use crate::play_check::ScriptLocation;
use crate::{
    Clips, CollisionMeshes, Diagnostic, DiagnosticCode, Engine, Limits, Runtime, SceneRequest,
    SceneSession, SoundBeats, SoundDurations,
};

mod check;
mod input;
mod read;
mod script;
pub use script::{inspect_play_tests, PlayTestError, PlayTestFile};
use script::{Turn, Wait};

/// Most ticks one test steps: ten minutes at the standard fixed tick.
pub const MAX_PLAY_TEST_TICKS: u64 = 36_000;
/// Most time one test takes, looked at between ticks.
pub const MAX_PLAY_TEST_TIME: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayTestStatus {
    Passed,
    /// Something the test said must be true was not.
    Failed,
    /// The test's own code or a game script went wrong.
    ScriptError,
    TimedOut,
    Cancelled,
}

/// How one test ended.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlayTestReport {
    pub name: String,
    pub status: PlayTestStatus,
    /// The ticks the test stepped the game.
    pub tick: u64,
    /// The line of the test file it ended at, unless it passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Both values of a check that was not true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<String>,
    /// The game script and line of a script error in the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptLocation>,
    /// What the test printed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<String>,
}

/// The accepted assets Play would give the scene.
#[derive(Clone, Debug, Default)]
pub struct PlayTestAssets {
    pub clips: Clips,
    pub meshes: CollisionMeshes,
    pub sound_durations: SoundDurations,
    pub sound_beats: SoundBeats,
}

/// Where a test starts. Every test gets a copy, so none sees another's game.
#[derive(Clone, Debug)]
pub struct PlayTestStart {
    pub scene: Arc<ComponentScene>,
    pub assets: PlayTestAssets,
    /// The session Play would start with. Its saves stay in memory.
    pub session: SceneSession,
    pub tick_nanos: u64,
}

#[derive(Clone, Copy)]
struct Budget {
    ticks: u64,
    time: Duration,
}

/// Play the test `name` of the file `chunk`, such as `Tests/doors.lua`, whose
/// text is `source`. Cancelling ends it within a tick.
pub fn run_play_test(
    chunk: &str,
    source: &str,
    name: &str,
    start: &PlayTestStart,
    cancel: &Arc<AtomicBool>,
) -> PlayTestReport {
    let budget = Budget {
        ticks: MAX_PLAY_TEST_TICKS,
        time: MAX_PLAY_TEST_TIME,
    };
    run_within(chunk, source, name, start, cancel, budget).0
}

/// [`run_play_test`], with the game as the test left it for this crate's
/// tests to look at.
fn run_within(
    chunk: &str,
    source: &str,
    name: &str,
    start: &PlayTestStart,
    cancel: &Arc<AtomicBool>,
    budget: Budget,
) -> (PlayTestReport, Option<Runtime>) {
    let mut report = PlayTestReport {
        name: name.to_owned(),
        status: PlayTestStatus::Passed,
        tick: 0,
        line: None,
        message: None,
        expected: None,
        actual: None,
        script: None,
        output: Vec::new(),
    };
    let game = Rc::default();
    let ended = play(&mut report, &game, chunk, source, start, cancel, budget);
    if let Err(end) = ended {
        report.status = end.status;
        report.line = end.line;
        report.message = Some(end.message);
        report.script = end.script.map(|script| *script);
        (report.expected, report.actual) = end.values.map(|values| *values).unzip();
    }
    let game = game.take();
    (report, game.map(|game| game.runtime))
}

/// Why a test did not pass.
struct End {
    status: PlayTestStatus,
    line: Option<u32>,
    message: String,
    /// The expected and the actual value of a check, as text.
    values: Option<Box<(String, String)>>,
    script: Option<Box<ScriptLocation>>,
}

impl End {
    fn new(status: PlayTestStatus, line: Option<u32>, message: impl Into<String>) -> Self {
        Self {
            status,
            line,
            message: message.into(),
            values: None,
            script: None,
        }
    }

    fn cancelled(line: Option<u32>) -> Self {
        Self::new(PlayTestStatus::Cancelled, line, "The test was cancelled.")
    }

    /// A game script went wrong while the test waited at `line`.
    fn game(failure: Diagnostic, line: Option<u32>) -> Self {
        if failure.code == DiagnosticCode::Cancelled {
            return Self::cancelled(line);
        }
        let script = failure
            .source_id
            .as_deref()
            .map(|source_id| ScriptLocation {
                source_id: source_id.to_owned(),
                line: failure.line,
                scene_file: None,
            });
        Self {
            script: script.map(Box::new),
            ..Self::new(PlayTestStatus::ScriptError, line, failure.to_string())
        }
    }
}

struct Game {
    engine: Engine,
    runtime: Runtime,
    /// Counts the scenes the game has been in; an object belongs to one.
    visit: u64,
}

impl Game {
    fn start(start: &PlayTestStart, cancel: &Arc<AtomicBool>) -> Result<Self, Diagnostic> {
        let limits = Limits {
            fixed_dt: Duration::from_nanos(start.tick_nanos).as_secs_f64(),
            ..Limits::default()
        };
        let mut engine = Engine::with_cancellation(limits, Arc::clone(cancel))?;
        // As in the editor's Play.
        engine.set_commands_enabled(true);
        engine.set_clips(start.assets.clips.clone());
        engine.set_collision_meshes(Arc::clone(&start.assets.meshes));
        engine.set_sound_durations(start.assets.sound_durations.clone());
        engine.set_sound_beats(start.assets.sound_beats.clone());
        let runtime =
            engine.reset_component_with_session(&start.scene, 0, false, start.session.clone())?;
        Ok(Self {
            engine,
            runtime,
            visit: 0,
        })
    }
}

fn play(
    report: &mut PlayTestReport,
    shared: &Rc<RefCell<Option<Game>>>,
    chunk: &str,
    source: &str,
    start: &PlayTestStart,
    cancel: &Arc<AtomicBool>,
    budget: Budget,
) -> Result<(), End> {
    let deadline = Instant::now() + budget.time;
    let mut test = script::Test::load(chunk, source, &report.name, start, shared, cancel)?;
    *shared.borrow_mut() =
        Some(Game::start(start, cancel).map_err(|error| End::game(error, None))?);
    loop {
        let turn = test.resume();
        report.output.append(&mut test.take_output());
        let wait = match turn {
            Ok(Turn::Done) => return Ok(()),
            Ok(Turn::Wait(wait)) => wait,
            // A cancel can also show as a read that was refused.
            Err(end) if cancel.load(Ordering::Acquire) => return Err(End::cancelled(end.line)),
            Err(end) => return Err(end),
        };
        let mut game = shared.borrow_mut();
        let game = game.as_mut().expect("the game started");
        for _ in 0..wait.ticks {
            if cancel.load(Ordering::Acquire) {
                return Err(End::cancelled(wait.line));
            }
            if report.tick >= budget.ticks || Instant::now() >= deadline {
                return Err(timed_out(&wait, report.tick, budget));
            }
            let frame = test.next_frame();
            game.engine
                .step_with_input(&mut game.runtime, &frame)
                .map_err(|error| End::game(error, wait.line))?;
            report.tick += 1;
            test.set_tick(report.tick);
            if let Some(request) = game.runtime.take_scene_request() {
                return Err(End::new(
                    PlayTestStatus::Failed,
                    wait.line,
                    unsupported(&request),
                ));
            }
        }
    }
}

fn timed_out(wait: &Wait, tick: u64, budget: Budget) -> End {
    let limit = if tick >= budget.ticks {
        format!("A test takes at most {} ticks.", budget.ticks)
    } else {
        format!("A test takes at most {} seconds.", budget.time.as_secs())
    };
    End::new(
        PlayTestStatus::TimedOut,
        wait.line,
        format!("Still in {} at tick {tick}. {limit}", wait.call),
    )
}

/// Tests stay in the scene they start.
fn unsupported(request: &SceneRequest) -> String {
    match request {
        SceneRequest::Load(file) => {
            format!("The game loaded {file}; a test cannot follow it there yet.")
        }
        SceneRequest::NetLoad(_) => "A test has no network session to load a scene from.".into(),
        SceneRequest::Quit => "The game quit.".into(),
    }
}

#[cfg(test)]
#[path = "play_test_read_tests.rs"]
mod read_tests;
#[cfg(test)]
#[path = "play_test_tests.rs"]
mod tests;
