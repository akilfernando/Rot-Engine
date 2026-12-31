//! Play tests: project Lua files in `Tests/` that play the game. A test is a
//! coroutine in a Lua state of its own (`script.rs`), apart from the game's.
//! Each wait gives back how many ticks to step; this module steps the game
//! that often with the input the test holds (`input.rs`) and goes on with the
//! test. The test never runs inside a tick, so it sees committed state only.
//!
//! The game may load other scenes and quit, as in Play. A change of scene
//! happens at a tick's end and shares its code with Play Checks
//! (`scene_change.rs`).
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
use crate::scene_change::{start_next_scene, SceneChangeError};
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
    /// The scene as Play would start it, with the project's Input Actions.
    pub scene: Arc<ComponentScene>,
    pub assets: PlayTestAssets,
    /// The session Play would start with, listing Scenes in Build. Give it no
    /// save store: a test's saves stay in memory.
    pub session: SceneSession,
    pub tick_nanos: u64,
}

/// Gives the scene a game loads, by its file in Scenes in Build, as Play would
/// prepare it. It is not asked for the file a test starts in.
pub type LoadScene<'a> =
    dyn FnMut(&str) -> Result<(Arc<ComponentScene>, PlayTestAssets), String> + 'a;

#[derive(Clone, Copy)]
struct Budget {
    ticks: u64,
    time: Duration,
}

/// What a test plays with.
struct Run<'a, 'scenes> {
    start: &'a PlayTestStart,
    load: &'a mut LoadScene<'scenes>,
    cancel: &'a Arc<AtomicBool>,
    budget: Budget,
}

/// Play the test `name` of the file `chunk`, such as `Tests/doors.lua`, whose
/// text is `source`. Cancelling ends it within a tick.
pub fn run_play_test(
    chunk: &str,
    source: &str,
    name: &str,
    start: &PlayTestStart,
    load: &mut LoadScene<'_>,
    cancel: &Arc<AtomicBool>,
) -> PlayTestReport {
    let budget = Budget {
        ticks: MAX_PLAY_TEST_TICKS,
        time: MAX_PLAY_TEST_TIME,
    };
    let run = Run {
        start,
        load,
        cancel,
        budget,
    };
    run_within(chunk, source, name, run).0
}

/// [`run_play_test`], with the game as the test left it for this crate's
/// tests to look at. It is gone when the game quit.
fn run_within(
    chunk: &str,
    source: &str,
    name: &str,
    run: Run<'_, '_>,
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
    let ended = play(&mut report, &game, chunk, source, run);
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

    /// A game script went wrong while the test waited at `line`. `scene_file`
    /// names the scene when the game has left the one it started in.
    fn game(failure: Diagnostic, line: Option<u32>, scene_file: Option<String>) -> Self {
        if failure.code == DiagnosticCode::Cancelled {
            return Self::cancelled(line);
        }
        let script = failure
            .source_id
            .as_deref()
            .map(|source_id| ScriptLocation {
                source_id: source_id.to_owned(),
                line: failure.line,
                scene_file,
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

    /// An error of the scene the game is in.
    fn failed(&self, failure: Diagnostic, line: Option<u32>) -> End {
        let file = (self.visit > 0).then(|| self.runtime.scene_file().to_owned());
        End::game(failure, line, file)
    }

    /// Run the scene's `on_disable` and `on_destroy`, as Play does when it
    /// leaves a scene.
    fn close(&self, line: Option<u32>) -> Result<(), End> {
        match self.engine.stop_components(&self.runtime).1 {
            Some(failure) => Err(self.failed(failure, line)),
            None => Ok(()),
        }
    }
}

/// What a scene request did.
enum Followed {
    Changed,
    /// The kept objects cannot join the scene; the game goes on where it is.
    Refused(String),
    Quit,
}

/// Do what the game asked for between two ticks.
fn follow(
    game: &mut Game,
    request: SceneRequest,
    first_file: &str,
    run: &mut Run<'_, '_>,
    line: Option<u32>,
) -> Result<Followed, End> {
    let stuck = |message: String| End::new(PlayTestStatus::ScriptError, line, message);
    let file = match request {
        SceneRequest::Load(file) => file,
        SceneRequest::NetLoad(_) => {
            return Err(stuck(
                "A test has no network session to load a scene from.".into(),
            ))
        }
        SceneRequest::Quit => {
            game.close(line)?;
            return Ok(Followed::Quit);
        }
    };
    // As in Play, the scene the game started in is the one the run captured.
    let (scene, assets) = if file == first_file {
        (Arc::clone(&run.start.scene), run.start.assets.clone())
    } else {
        (run.load)(&file).map_err(|error| stuck(format!("Couldn't load {file}. {error}")))?
    };
    let next = start_next_scene(&game.engine, &game.runtime, file.clone(), &scene, assets);
    let (engine, runtime) = match next {
        Ok(next) => next,
        Err(SceneChangeError::Refused(message)) => return Ok(Followed::Refused(message)),
        Err(SceneChangeError::Start(failure)) => return Err(End::game(failure, line, Some(file))),
    };
    game.close(line)?;
    *game = Game {
        engine,
        runtime,
        visit: game.visit + 1,
    };
    Ok(Followed::Changed)
}

fn play(
    report: &mut PlayTestReport,
    shared: &Rc<RefCell<Option<Game>>>,
    chunk: &str,
    source: &str,
    mut run: Run<'_, '_>,
) -> Result<(), End> {
    let (cancel, budget) = (run.cancel, run.budget);
    let deadline = Instant::now() + budget.time;
    let mut test = script::Test::load(chunk, source, &report.name, run.start, shared, cancel)?;
    let game = Game::start(run.start, cancel).map_err(|error| End::game(error, None, None))?;
    let first_file = game.runtime.scene_file().to_owned();
    *shared.borrow_mut() = Some(game);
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
        let mut shared = shared.borrow_mut();
        for _ in 0..wait.ticks {
            if cancel.load(Ordering::Acquire) {
                return Err(End::cancelled(wait.line));
            }
            if report.tick >= budget.ticks || Instant::now() >= deadline {
                return Err(timed_out(&wait, report.tick, budget));
            }
            // After Quit the test's ticks go on without a game.
            let Some(game) = shared.as_mut() else {
                report.tick += 1;
                test.set_tick(report.tick);
                continue;
            };
            // A scene asked for while this one started takes this tick, and
            // neither scene is stepped. The test's input waits for the next.
            let mut request = game.runtime.take_scene_request();
            let stepped = request.is_none();
            if stepped {
                let frame = test.next_frame();
                if let Err(error) = game.engine.step_with_input(&mut game.runtime, &frame) {
                    return Err(game.failed(error, wait.line));
                }
                request = game.runtime.take_scene_request();
            }
            report.tick += 1;
            test.set_tick(report.tick);
            let Some(request) = request else { continue };
            match follow(game, request, &first_file, &mut run, wait.line)? {
                Followed::Changed if stepped => test.let_go(),
                Followed::Changed => {}
                Followed::Refused(message) => {
                    test.note(format!("Scene load refused. {message}"));
                    report.output.append(&mut test.take_output());
                }
                Followed::Quit => *shared = None,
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

#[cfg(test)]
#[path = "play_test_read_tests.rs"]
mod read_tests;
#[cfg(test)]
#[path = "play_test_scene_tests.rs"]
mod scene_tests;
#[cfg(test)]
#[path = "play_test_tests.rs"]
mod tests;
