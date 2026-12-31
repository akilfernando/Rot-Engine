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
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use rot_scene::component_scene::ComponentScene;
use rot_scene::input::ActionValue;
use serde::Serialize;

use crate::addressed::Addressed;
use crate::play_check::ScriptLocation;
use crate::scene_change::{start_next_scene, NextScene};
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
    /// The game script and line of a script error in the game. A script that
    /// came along with a kept object is named as in the scene it came from.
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
    /// What scripts can load by address, in every scene of the game.
    pub addressed: Option<Arc<Addressed>>,
    /// Followed as Play follows it, whichever scene the test starts in.
    pub start_button: Option<StartButton>,
    pub tick_nanos: u64,
}

/// The Start Button of Project Settings: a press in one scene goes to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartButton {
    /// The scene file it works in.
    pub scene: String,
    pub action: String,
    /// The scene file it leads to, listed in Scenes in Build or not, or why
    /// that cannot be used.
    pub destination: Result<String, String>,
}

/// Gives the scene a game loads, by its file in Scenes in Build or as the
/// [`StartButton`] names it, as Play would prepare it. It is not asked for the
/// file a test starts in.
pub type LoadScene<'a> =
    dyn FnMut(&str) -> Result<(Arc<ComponentScene>, PlayTestAssets), String> + 'a;

#[derive(Clone, Copy)]
struct Budget {
    ticks: u64,
    time: Duration,
}

impl Budget {
    fn most_ticks(self) -> String {
        format!("A test takes at most {} ticks.", self.ticks)
    }

    fn most_time(self) -> String {
        format!("A test takes at most {} seconds.", self.time.as_secs())
    }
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
    /// names the scene when the game has left the one it started in, and
    /// `brought` the scripts other scenes brought to it.
    fn game(
        mut failure: Diagnostic,
        line: Option<u32>,
        mut scene_file: Option<String>,
        brought: &Brought,
    ) -> Self {
        if failure.code == DiagnosticCode::Cancelled {
            return Self::cancelled(line);
        }
        let origin = failure.source_id.as_ref().and_then(|id| brought.get(&**id));
        if let Some((file, id)) = origin {
            let here = failure
                .source_id
                .replace(id.as_str().into())
                .unwrap_or_default();
            let place = |id: &str| format!("rot/{id}:");
            failure.message = failure.message.replace(&place(&here), &place(id));
            scene_file = Some(file.clone());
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

/// Scripts that came with kept objects, by their ID in the running scene:
/// the scene file they are from and their ID there.
type Brought = BTreeMap<String, (String, String)>;

struct Game {
    engine: Engine,
    runtime: Runtime,
    /// Counts the scenes the game has been in; an object belongs to one.
    visit: u64,
    brought: Brought,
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
        engine.set_addressed(start.addressed.clone());
        let runtime =
            engine.reset_component_with_session(&start.scene, 0, false, start.session.clone())?;
        Ok(Self {
            engine,
            runtime,
            visit: 0,
            brought: Brought::new(),
        })
    }

    /// An error of the scene the game is in.
    fn failed(&self, failure: Diagnostic, line: Option<u32>) -> End {
        let file = (self.visit > 0).then(|| self.runtime.scene_file().to_owned());
        End::game(failure, line, file, &self.brought)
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

/// The scene load or Quit the game asked for. `start` is set when a script
/// called `host.ui.start()`, which works like the Start Button.
fn asked(game: &mut Game, start: &mut bool) -> Option<(SceneRequest, bool)> {
    let request = game.runtime.take_scene_request();
    let effect = game.runtime.take_ui_effect();
    *start |= effect.start;
    let quit = effect.quit.then_some(SceneRequest::Quit);
    request.or(quit).map(|request| (request, true))
}

/// Do what the game asked for between two ticks. Only a load the game asked
/// for `keeps` its kept objects; the Start Button leaves them behind.
fn follow(
    game: &mut Game,
    (request, keeps): (SceneRequest, bool),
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
    let (scene, mut assets) = if file == first_file {
        (Arc::clone(&run.start.scene), run.start.assets.clone())
    } else {
        (run.load)(&file).map_err(|error| stuck(format!("Couldn't load {file}. {error}")))?
    };
    let next = if keeps {
        match NextScene::with_kept(&game.runtime, &scene) {
            Ok(next) => next,
            Err(message) => return Ok(Followed::Refused(message)),
        }
    } else {
        NextScene::alone(&scene)
    };
    if next.kept.is_some() {
        // The clips kept objects play come with them, as in Play.
        for (id, clip) in game.engine.clips.iter() {
            let clips = &mut assets.clips;
            clips.entry(id.clone()).or_insert_with(|| Arc::clone(clip));
        }
    }
    let brought = (next.brought(&scene).into_iter())
        .map(|(id, old)| {
            let from = game.brought.get(&old).cloned();
            let here = || (game.runtime.scene_file().to_owned(), old);
            (id, from.unwrap_or_else(here))
        })
        .collect();
    let next = start_next_scene(&game.engine, &game.runtime, file.clone(), next, assets);
    let (engine, runtime) =
        next.map_err(|failure| End::game(failure, line, Some(file), &brought))?;
    game.close(line)?;
    *game = Game {
        engine,
        runtime,
        visit: game.visit + 1,
        brought,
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
    let game = Game::start(run.start, cancel)
        .map_err(|error| End::game(error, None, None, &Brought::new()))?;
    let first_file = game.runtime.scene_file().to_owned();
    *shared.borrow_mut() = Some(game);
    let start_button = run.start.start_button.as_ref();
    let mut menu_start = false;
    loop {
        let turn = test.resume();
        report.output.append(&mut test.take_output());
        let wait = match turn {
            // Startup and code without a wait may have gone over the time.
            Ok(Turn::Done) if Instant::now() >= deadline => {
                let ended = format!("Took too long and ended at tick {}.", report.tick);
                let message = format!("{ended} {}", budget.most_time());
                return Err(End::new(PlayTestStatus::TimedOut, None, message));
            }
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
            if report.tick >= budget.ticks {
                return Err(still_in(&wait, report.tick, budget.most_ticks()));
            }
            if Instant::now() >= deadline {
                return Err(still_in(&wait, report.tick, budget.most_time()));
            }
            // After Quit the test's ticks go on without a game.
            let Some(game) = shared.as_mut() else {
                report.tick += 1;
                test.set_tick(report.tick);
                continue;
            };
            // A scene asked for while this one started takes this tick, and
            // neither scene is stepped. The test's input waits for the next.
            let mut request = asked(game, &mut menu_start);
            let first = request.is_none();
            if first {
                // Of a paused game only a scene load or Quit goes on, as in
                // Play. `host.ui.start()` waits for the end of the pause, and
                // only a menu can end it, which a test cannot use.
                if game.runtime.ui_session().paused {
                    let message = format!(
                        "The game is paused, so {} cannot go on at tick {}. A test cannot use a menu.",
                        wait.call, report.tick
                    );
                    return Err(End::new(PlayTestStatus::Failed, wait.line, message));
                }
                let frame = test.next_frame();
                let menu = std::mem::take(&mut menu_start);
                let button = start_button.filter(|button| {
                    let value = frame.0.get(&button.action);
                    let pressed =
                        matches!(value, Some(ActionValue::Button(state)) if state.pressed);
                    (pressed || menu) && game.runtime.scene_file() == button.scene
                });
                if let Some(button) = button {
                    // The press takes the tick too.
                    let destination = button.destination.clone().map_err(|error| {
                        let message = format!("Couldn't follow the Start Button. {error}");
                        End::new(PlayTestStatus::ScriptError, wait.line, message)
                    })?;
                    request = Some((SceneRequest::Load(destination), false));
                } else {
                    if let Err(error) = game.engine.step_with_input(&mut game.runtime, &frame) {
                        return Err(game.failed(error, wait.line));
                    }
                    request = asked(game, &mut menu_start);
                }
            }
            report.tick += 1;
            test.set_tick(report.tick);
            let Some(request) = request else { continue };
            match follow(game, request, &first_file, &mut run, wait.line)? {
                Followed::Changed => {
                    menu_start = false;
                    if first {
                        test.let_go();
                    }
                }
                Followed::Refused(message) => {
                    test.note(format!("Scene load refused. {message}"));
                    report.output.append(&mut test.take_output());
                }
                Followed::Quit => *shared = None,
            }
        }
        // The last tick may have gone over the time.
        if Instant::now() >= deadline {
            return Err(still_in(&wait, report.tick, budget.most_time()));
        }
    }
}

/// The test met a limit while it waited.
fn still_in(wait: &Wait, tick: u64, limit: String) -> End {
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
