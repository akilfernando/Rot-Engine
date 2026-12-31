//! The Lua side of a play test: what a file in `Tests/` declares, and one
//! test's coroutine with the `t` it is called with. The Lua state has an
//! editor script's globals and limits and no `host`: a test reaches the game
//! only through `t`.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{atomic::AtomicBool, Arc};

use mlua::{Function, MultiValue, Table, Thread, Value};
use rot_scene::input::ActionFrame;

use super::input::{Given, Input};
use super::{check, read, End, Game, PlayTestStart, PlayTestStatus};
use crate::editor_script::{self as editor, short, truncate};
use crate::lua_component::script_location;
use crate::lua_debug_draw::number;
use crate::{DiagnosticCode, Engine, Phase};

const MAX_NAME_CHARS: usize = 120;
/// Longest action name or message text shown back.
const MAX_TEXT_BYTES: usize = 512;

/// What a file in `Tests/` declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayTestFile {
    /// The scene file every test starts, such as `level-1.scene.json`.
    pub scene: String,
    /// The tests' names, in the order they run.
    pub tests: Vec<String>,
    /// Entries of `tests` that are no test. The others still run.
    pub problems: Vec<String>,
}

/// Why a file in `Tests/` cannot be used, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayTestError {
    pub line: Option<u32>,
    pub message: String,
}

const SHAPE: &str = "a test file returns { scene = \"level-1.scene.json\", tests = { [\"The door opens\"] = function(t) ... end } }";

/// Read what a test file declares, without running a test. `chunk` names the
/// file, such as `Tests/doors.lua`. Cancelling stops the file's own code.
pub fn inspect_play_tests(
    chunk: &str,
    source: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<PlayTestFile, PlayTestError> {
    let mut engine =
        Engine::with_cancellation(editor::limits(), Arc::clone(cancel)).map_err(|error| {
            PlayTestError {
                line: None,
                message: error.message,
            }
        })?;
    let read = |engine: &mut Engine| -> Result<PlayTestFile, crate::Diagnostic> {
        let module = evaluate(engine, chunk, source, |_| ())?;
        declared(module)
            .map_err(|error| engine.error(error, Phase::Module, DiagnosticCode::Runtime))
    };
    read(&mut engine).map_err(|error| {
        let end = ended(&engine, chunk, &error);
        PlayTestError {
            line: end.line,
            message: end.message,
        }
    })
}

/// Run the file itself, in an editor script's environment.
fn evaluate(
    engine: &mut Engine,
    chunk: &str,
    source: &str,
    print: impl Fn(String) + 'static,
) -> Result<Table, crate::Diagnostic> {
    engine.begin()?;
    let main = engine.compile_lua(chunk, source)?;
    let run = || -> mlua::Result<Table> {
        let lua = &engine.lua;
        engine.component_cache.seed_random()?;
        let environment = engine.component_cache.new_environment(lua)?;
        environment.raw_set(
            "print",
            lua.create_function(move |_, values: MultiValue| {
                let values: Vec<_> = values
                    .iter()
                    .map(Value::to_string)
                    .collect::<mlua::Result<_>>()?;
                print(values.join("\t"));
                Ok(())
            })?,
        )?;
        main.set_environment(environment)?;
        match main.call::<Value>(())? {
            Value::Table(module) => Ok(module),
            _ => Err(mlua::Error::runtime(SHAPE)),
        }
    };
    run().map_err(|error| engine.error(error, Phase::Module, DiagnosticCode::Runtime))
}

fn declared(module: Table) -> mlua::Result<PlayTestFile> {
    let scene = match module.raw_get::<Value>("scene")? {
        Value::String(scene) => scene.to_str()?.to_owned(),
        _ => String::new(),
    };
    if scene.trim().is_empty() {
        return Err(mlua::Error::runtime(format!(
            "scene needs the name of a scene file; {SHAPE}"
        )));
    }
    let Value::Table(entries) = module.raw_get::<Value>("tests")? else {
        return Err(mlua::Error::runtime(format!(
            "tests needs a table of functions; {SHAPE}"
        )));
    };
    let mut file = PlayTestFile {
        scene,
        tests: Vec::new(),
        problems: Vec::new(),
    };
    for entry in entries.pairs::<Value, Value>() {
        let (name, test) = entry?;
        let Value::String(name) = &name else {
            let name = truncate(name.to_string()?, MAX_TEXT_BYTES);
            file.problems.push(format!(
                "Test {name} has no name; write [\"The door opens\"] = function(t) ... end"
            ));
            continue;
        };
        let name = name.to_string_lossy();
        let shown = truncate(name.clone(), MAX_TEXT_BYTES);
        if name.trim() != name
            || name.is_empty()
            || name.chars().count() > MAX_NAME_CHARS
            || name.contains(|c: char| c.is_control() || c == char::REPLACEMENT_CHARACTER)
        {
            file.problems.push(format!(
                "Test {shown:?} needs a name of 1 to {MAX_NAME_CHARS} characters with no spaces around it"
            ));
        } else if !matches!(test, Value::Function(_)) {
            file.problems.push(format!(
                "Test {shown:?} needs a function such as function(t) ... end"
            ));
        } else {
            file.tests.push(name);
        }
    }
    // Lua's own order changes from run to run.
    file.tests.sort();
    file.problems.sort();
    Ok(file)
}

/// Split a Lua message into the line of the test file it names and the text
/// after that place.
fn located(chunk: &str, message: &str) -> (Option<u32>, String) {
    let prefix = format!("rot/{chunk}:");
    let start = message
        .find(&prefix)
        .map(|start| start + prefix.len())
        .or_else(|| crate::shortened_chunk_end(message, &prefix));
    let place = start.and_then(|start| {
        let (line, text) = message[start..].split_once(':')?;
        Some((line.parse().ok()?, text))
    });
    match place {
        Some((line, text)) => (Some(line), short(text)),
        None => (None, short(message)),
    }
}

/// What a test waits for: the game steps this many ticks.
pub(super) struct Wait {
    /// The call as the test wrote it, for a message.
    pub(super) call: String,
    pub(super) line: Option<u32>,
    pub(super) ticks: u64,
}

pub(super) enum Turn {
    Done,
    Wait(Wait),
}

/// What the test's Lua functions and the runner share. It holds no Lua
/// value, which would keep the state alive from inside itself.
pub(super) struct Shared {
    /// The game, while there is one. The test reads it between its ticks.
    game: Rc<RefCell<Option<Game>>>,
    fixed_dt: f64,
    input: RefCell<Input>,
    tick: Cell<u64>,
    wait: RefCell<Option<Wait>>,
    /// While the function of `t:wait_until` runs. An error in it ends the
    /// test, so nothing has to clear this then.
    checking: Cell<bool>,
    failure: RefCell<Option<End>>,
    /// The engine's own flag: once set, no `pcall` holds the test back.
    stop: Rc<Cell<Option<DiagnosticCode>>>,
    /// `t` and the test's coroutine, by address.
    table: Cell<usize>,
    thread: Cell<usize>,
    output: RefCell<Vec<String>>,
    printed: Cell<usize>,
}

impl Shared {
    fn print(&self, line: String) {
        let count = self.printed.get() + 1;
        self.printed.set(count);
        let most = editor::MAX_PRINT_LINES;
        match count {
            count if count <= most => self
                .output
                .borrow_mut()
                .push(truncate(line, editor::MAX_PRINT_BYTES)),
            count if count == most + 1 => self
                .output
                .borrow_mut()
                .push(format!("Further output dropped after {most} lines.")),
            _ => {}
        }
    }

    /// End the test here. The first reason counts, and `pcall` in the test
    /// cannot catch it.
    fn end(
        &self,
        lua: &mlua::Lua,
        status: PlayTestStatus,
        message: impl Into<String>,
    ) -> mlua::Error {
        let message = message.into();
        let mut failure = self.failure.borrow_mut();
        if failure.is_none() {
            let line = script_location(lua).map(|(_, line)| line);
            *failure = Some(End::new(status, line, message.clone()));
        }
        self.stop.set(Some(DiagnosticCode::Runtime));
        mlua::Error::runtime(message)
    }

    pub(super) fn misuse(&self, lua: &mlua::Lua, message: impl Into<String>) -> mlua::Error {
        self.end(lua, PlayTestStatus::ScriptError, message)
    }

    /// Refuse `t.wait(1)`, which leaves out the `t` of `t:wait(1)`.
    pub(super) fn check_self(&self, lua: &mlua::Lua, this: &Value, name: &str) -> mlua::Result<()> {
        match this {
            Value::Table(table) if table.to_pointer() as usize == self.table.get() => Ok(()),
            _ => Err(self.misuse(lua, format!("write t:{name}(...) with a colon"))),
        }
    }

    /// A check that was not true, with both values as text.
    pub(super) fn unequal(
        &self,
        lua: &mlua::Lua,
        label: Option<String>,
        expected: String,
        actual: String,
    ) -> mlua::Error {
        let values = format!("expected {expected}, got {actual}");
        let message = match label {
            Some(label) => format!("{label}: {values}"),
            None => values,
        };
        let error = self.end(lua, PlayTestStatus::Failed, message);
        if let Some(end) = self.failure.borrow_mut().as_mut() {
            end.values.get_or_insert(Box::new((expected, actual)));
        }
        error
    }

    /// The scene file the game is in; none once it quit.
    pub(super) fn scene_file(&self) -> Option<String> {
        let game = self.game.borrow();
        game.as_ref()
            .map(|game| game.runtime.scene_file().to_owned())
    }

    /// Read or refuse with the message `read` gives.
    pub(super) fn game<T>(
        &self,
        lua: &mlua::Lua,
        read: impl FnOnce(&mut Game) -> Result<T, String>,
    ) -> mlua::Result<T> {
        let result = match self.game.borrow_mut().as_mut() {
            Some(game) => read(game),
            None => Err("the game has quit".into()),
        };
        result.map_err(|message| self.misuse(lua, message))
    }

    pub(super) fn text(&self, lua: &mlua::Lua, value: &Value, needs: &str) -> mlua::Result<String> {
        match value {
            Value::String(text) => Ok(text.to_string_lossy()),
            _ => Err(self.misuse(lua, needs)),
        }
    }

    fn action(&self, lua: &mlua::Lua, action: &Value, name: &str) -> mlua::Result<String> {
        match action {
            Value::String(action) => Ok(truncate(action.to_string_lossy(), MAX_TEXT_BYTES)),
            _ => Err(self.misuse(lua, format!("t:{name} needs the name of an action"))),
        }
    }

    /// The ticks a time in seconds takes: whole ticks, at least one.
    fn ticks(&self, lua: &mlua::Lua, seconds: &Value, name: &str) -> mlua::Result<(f64, u64)> {
        match number(seconds).filter(|seconds| seconds.is_finite() && *seconds >= 0.0) {
            // A tick is not a whole part of a second, so allow for rounding.
            Some(seconds) => {
                let ticks = (seconds / self.fixed_dt * (1.0 - 1e-6)).ceil().max(1.0);
                Ok((seconds, ticks as u64))
            }
            None => Err(self.misuse(
                lua,
                format!("t:{name} needs a number of seconds, 0 or more"),
            )),
        }
    }

    /// Refuse a wait where the test cannot stop.
    fn can_wait(
        &self,
        lua: &mlua::Lua,
        name: &str,
        (running, can_yield): (Thread, bool),
    ) -> mlua::Result<()> {
        if running.to_pointer() as usize != self.thread.get() {
            return Err(self.misuse(
                lua,
                format!("t:{name} cannot run inside a coroutine the test made"),
            ));
        }
        if !can_yield {
            return Err(self.misuse(lua, format!("t:{name} cannot run inside pcall")));
        }
        if self.checking.get() {
            return Err(self.misuse(
                lua,
                format!("t:{name} cannot run inside the function of t:wait_until"),
            ));
        }
        Ok(())
    }

    /// Ask the runner for `ticks` ticks. The caller yields next.
    fn pause(
        &self,
        lua: &mlua::Lua,
        name: &str,
        call: String,
        ticks: u64,
        place: (Thread, bool),
    ) -> mlua::Result<()> {
        self.can_wait(lua, name, place)?;
        *self.wait.borrow_mut() = Some(Wait {
            call,
            line: script_location(lua).map(|(_, line)| line),
            ticks,
        });
        Ok(())
    }
}

/// The waits are Lua because only Lua code can yield. `pause` checks and
/// notes the wait first.
const WAITS: &str = r#"
local t, yield, running, can_yield, wait, wait_ticks, begin, checking, again = ...
function t.wait(self, seconds)
    wait(self, seconds, (running()), can_yield())
    yield()
end
function t.wait_ticks(self, ticks)
    wait_ticks(self, ticks, (running()), can_yield())
    yield()
end
function t.wait_until(self, check, seconds)
    local last = begin(self, check, seconds, (running()), can_yield())
    while true do
        checking(true)
        local value = check()
        checking(false)
        if value then return value end
        again(last, seconds, (running()), can_yield())
        yield()
    end
end
"#;

/// One running test.
pub(super) struct Test {
    engine: Engine,
    shared: Rc<Shared>,
    thread: Thread,
    table: Option<Table>,
    chunk: String,
}

impl Test {
    pub(super) fn load(
        chunk: &str,
        source: &str,
        name: &str,
        start: &PlayTestStart,
        game: &Rc<RefCell<Option<Game>>>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Self, End> {
        let mut engine = Engine::with_cancellation(editor::limits(), Arc::clone(cancel))
            .map_err(|error| End::new(PlayTestStatus::ScriptError, None, error.message))?;
        let shared = Rc::new(Shared {
            game: Rc::clone(game),
            fixed_dt: std::time::Duration::from_nanos(start.tick_nanos).as_secs_f64(),
            input: RefCell::default(),
            tick: Cell::new(0),
            wait: RefCell::default(),
            checking: Cell::new(false),
            failure: RefCell::default(),
            stop: Rc::clone(&engine.failure),
            table: Cell::new(0),
            thread: Cell::new(0),
            output: RefCell::default(),
            printed: Cell::new(0),
        });
        let print = {
            let shared = Rc::clone(&shared);
            move |line| shared.print(line)
        };
        let ready = evaluate(&mut engine, chunk, source, print).and_then(|module| {
            let prepare = || -> mlua::Result<(Thread, Table)> {
                let test = match module.raw_get::<Value>("tests")? {
                    Value::Table(tests) => tests.raw_get::<Value>(name)?,
                    _ => Value::Nil,
                };
                let Value::Function(test) = test else {
                    return Err(mlua::Error::runtime(format!(
                        "this file has no test named {name:?}"
                    )));
                };
                let table = calls(&engine.lua, &shared)?;
                let thread = engine.lua.create_thread(test)?;
                shared.table.set(table.to_pointer() as usize);
                shared.thread.set(thread.to_pointer() as usize);
                Ok((thread, table))
            };
            prepare().map_err(|error| engine.error(error, Phase::Module, DiagnosticCode::Runtime))
        });
        match ready {
            Ok((thread, table)) => Ok(Self {
                engine,
                shared,
                thread,
                table: Some(table),
                chunk: chunk.to_owned(),
            }),
            Err(error) => Err(ended(&engine, chunk, &error)),
        }
    }

    /// Run the test up to its next wait. Each part between two waits has an
    /// editor script's instructions.
    pub(super) fn resume(&mut self) -> Result<Turn, End> {
        self.engine
            .begin()
            .map_err(|error| ended(&self.engine, &self.chunk, &error))?;
        // The first turn hands the test its `t`; later ones answer a yield.
        let result = match self.table.take() {
            Some(table) => self.thread.resume::<MultiValue>(table),
            None => self.thread.resume::<MultiValue>(()),
        };
        if let Some(failure) = self.shared.failure.take() {
            return Err(failure);
        }
        if let Err(error) = result {
            let error = self
                .engine
                .error(error, Phase::Update, DiagnosticCode::Runtime);
            return Err(ended(&self.engine, &self.chunk, &error));
        }
        if !self.thread.is_resumable() {
            return Ok(Turn::Done);
        }
        match self.shared.wait.take() {
            Some(wait) => Ok(Turn::Wait(wait)),
            None => Err(End::new(
                PlayTestStatus::ScriptError,
                None,
                "The test called coroutine.yield; wait with t:wait or t:wait_ticks.",
            )),
        }
    }

    pub(super) fn next_frame(&self) -> ActionFrame {
        self.shared.input.borrow_mut().next_frame()
    }

    /// The game changed scenes: what is held counts as let go, as in Play,
    /// where a control held across the change must be pressed again.
    pub(super) fn let_go(&self) {
        self.shared.input.take();
    }

    /// Add a line of the runner's own to what the test printed.
    pub(super) fn note(&self, line: String) {
        self.shared.print(line);
    }

    pub(super) fn set_tick(&self, tick: u64) {
        self.shared.tick.set(tick);
    }

    pub(super) fn take_output(&self) -> Vec<String> {
        self.shared.output.take()
    }
}

/// An error in the test's own code.
fn ended(engine: &Engine, chunk: &str, error: &crate::Diagnostic) -> End {
    let (line, message) = located(chunk, &error.message);
    match error.code {
        DiagnosticCode::Cancelled => End::cancelled(line),
        DiagnosticCode::InstructionLimit => End::new(
            PlayTestStatus::TimedOut,
            engine.stopped_line.get(),
            "The test ran too long without a wait. Put t:wait or t:wait_ticks in its loop.",
        ),
        DiagnosticCode::MemoryLimit => End::new(
            PlayTestStatus::ScriptError,
            line,
            "The test used too much memory.",
        ),
        _ => End::new(PlayTestStatus::ScriptError, line, message),
    }
}

/// The table a test gets as `t`.
fn calls(lua: &mlua::Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    read::register(lua, &t, shared)?;
    check::register(lua, &t, shared)?;
    let with = || Rc::clone(shared);
    for (name, tap) in [("press", false), ("tap", true)] {
        let shared = with();
        t.raw_set(
            name,
            lua.create_function(move |lua, (this, action, value): (Value, Value, Value)| {
                shared.check_self(lua, &this, name)?;
                let action = shared.action(lua, &action, name)?;
                let given = given(&value).ok_or_else(|| {
                    shared.misuse(lua, format!("t:{name} takes a number or {{x, y}}"))
                })?;
                shared.game(lua, |game| {
                    let bindings = game.runtime.input_bindings();
                    let mut input = shared.input.borrow_mut();
                    input.press(bindings.actions(), &action, given, tap)
                })
            })?,
        )?;
    }
    let state = with();
    t.raw_set(
        "release",
        lua.create_function(move |lua, (this, action): (Value, Value)| {
            state.check_self(lua, &this, "release")?;
            let action = state.action(lua, &action, "release")?;
            // A test may let go of what it held when the game quit.
            if state.game.borrow().is_none() {
                return Ok(());
            }
            state.game(lua, |game| {
                let bindings = game.runtime.input_bindings();
                state
                    .input
                    .borrow_mut()
                    .release(bindings.actions(), &action)
            })
        })?,
    )?;
    let state = with();
    t.raw_set(
        "tick",
        lua.create_function(move |lua, this: Value| {
            state.check_self(lua, &this, "tick")?;
            Ok(state.tick.get())
        })?,
    )?;

    let state = with();
    let wait = lua.create_function(
        move |lua, (this, seconds, running, can): (Value, Value, Thread, bool)| {
            state.check_self(lua, &this, "wait")?;
            let (seconds, ticks) = state.ticks(lua, &seconds, "wait")?;
            let call = format!("t:wait({seconds})");
            state.pause(lua, "wait", call, ticks, (running, can))
        },
    )?;
    let state = with();
    let wait_ticks = lua.create_function(
        move |lua, (this, ticks, running, can): (Value, Value, Thread, bool)| {
            state.check_self(lua, &this, "wait_ticks")?;
            let ticks = number(&ticks)
                .filter(|ticks| *ticks >= 1.0 && ticks.is_finite() && ticks.fract() == 0.0)
                .ok_or_else(|| state.misuse(lua, "t:wait_ticks needs a whole number, 1 or more"))?;
            let call = format!("t:wait_ticks({ticks})");
            state.pause(lua, "wait_ticks", call, ticks as u64, (running, can))
        },
    )?;
    let state = with();
    let begin = lua.create_function(
        move |lua, (this, check, seconds, running, can): (Value, Value, Value, Thread, bool)| {
            state.check_self(lua, &this, "wait_until")?;
            if !matches!(check, Value::Function(_)) {
                return Err(state.misuse(
                    lua,
                    "t:wait_until needs a function, then a number of seconds",
                ));
            }
            let (_, ticks) = state.ticks(lua, &seconds, "wait_until")?;
            state.can_wait(lua, "wait_until", (running, can))?;
            Ok(state.tick.get().saturating_add(ticks))
        },
    )?;
    let state = with();
    let checking = lua.create_function(move |_, now: bool| {
        state.checking.set(now);
        Ok(())
    })?;
    let state = with();
    let again = lua.create_function(
        move |lua, (last, seconds, running, can): (u64, f64, Thread, bool)| {
            if state.tick.get() >= last {
                return Err(state.end(
                    lua,
                    PlayTestStatus::Failed,
                    format!("t:wait_until was not true within {seconds} seconds"),
                ));
            }
            let call = format!("t:wait_until(..., {seconds})");
            state.pause(lua, "wait_until", call, 1, (running, can))
        },
    )?;
    let coroutine: Table = lua.globals().raw_get("coroutine")?;
    let own = |name: &str| coroutine.raw_get::<Function>(name);
    lua.load(WAITS).set_name("=play_test").call::<()>((
        &t,
        own("yield")?,
        own("running")?,
        own("isyieldable")?,
        wait,
        wait_ticks,
        begin,
        checking,
        again,
    ))?;
    Ok(t)
}

/// An action's value as a test writes it: nothing, a number or `{x, y}`.
fn given(value: &Value) -> Option<Given> {
    match value {
        Value::Nil => Some(Given::Nothing),
        Value::Table(pair) if pair.raw_len() == 2 => {
            let part = |index: i64| number(&pair.raw_get::<Value>(index).ok()?);
            Some(Given::Pair(part(1)?, part(2)?))
        }
        value => number(value).map(Given::Number),
    }
}
