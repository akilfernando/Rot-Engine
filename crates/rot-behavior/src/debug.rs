//! Bounded owned inspection of an executing Lua call. No interpreter values leave the owner.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Condvar, Mutex, MutexGuard,
};

use crate::Phase;
use mlua::debug::{Debug, DebugEvent};
use mlua::prelude::LuaThreadStatus as ThreadStatus;
use mlua::{Lua, Thread, Value};

#[path = "debug_actions.rs"]
mod actions;
pub use actions::ActionSource;
#[path = "debug_wire.rs"]
pub mod wire;

const MAX_BREAKPOINTS: usize = 256;
const MAX_FRAMES: usize = 8;
const MAX_LOCALS: usize = 64;
/// Entries kept of each table, and of a Visual Script's variables.
const MAX_ENTRIES: usize = 16;
const MAX_VARIABLES: usize = 128;
const MAX_NODES: usize = 2048;
const MAX_STRINGS: usize = 64 * 1024;
static NEXT_STOP: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DebugRunId(u64);
impl DebugRunId {
    pub fn new(value: u64) -> Self {
        Self(value)
    }
    pub fn get(self) -> u64 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct StopId(u64);
impl StopId {
    pub fn get(self) -> u64 {
        self.0
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub source_id: String,
    pub source_hash: String,
    pub line: u32,
    pub binding_id: Option<String>,
}
/// How a stopped script goes on. `docs/guide/scripting.md` gives the rules
/// each step follows at tail calls, coroutines and breakpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resume {
    /// Step Over: the next line of this function or of its caller.
    Next,
    Continue,
    /// The next line that runs anywhere, inside a called function too.
    StepInto,
    /// Run until this function returns, then stop in its caller.
    StepOut,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugError {
    InvalidBreakpoints,
    StaleStop,
    Disconnected,
}
impl std::fmt::Display for DebugError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DebugError {}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Breakpoint,
    Next,
    StepInto,
    StepOut,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct StopSnapshot {
    pub run: DebugRunId,
    pub stop: StopId,
    pub source_id: String,
    pub source_hash: String,
    pub binding_id: String,
    pub object_id: Option<String>,
    pub phase: Phase,
    pub committed_tick: u64,
    pub attempted_tick: u64,
    pub commit_revision: u64,
    pub attempted_commit_revision: u64,
    pub line: Option<u32>,
    pub reason: StopReason,
    pub frames: Vec<Frame>,
    pub nodes: Vec<ValueNode>,
    pub truncated: bool,
    /// Table nodes whose entries the limits cut short.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub partial_tables: Vec<u32>,
    /// `Cycle` nodes, each with the node of the table it shows again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repeats: Vec<(u32, u32)>,
}
/// The most watches a debugger keeps.
pub const MAX_WATCHES: usize = 32;
/// The longest watch path, in bytes.
pub const MAX_WATCH_PATH: usize = 128;
/// What a watch path shows at a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", content = "node", rename_all = "snake_case")]
pub enum WatchValue {
    /// The value node in the stop.
    Value(u32),
    /// The picked frame has no such local, or a table no such entry.
    NotFound,
    /// The value lies past what the stop keeps.
    PastLimits,
}
/// A watch is a dotted path: a local's name, then entry names or integer
/// indexes, such as `self.target.name` or `list.1`. It is never code.
pub fn valid_watch(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_WATCH_PATH
        && path.split('.').all(|part| {
            let bytes = part.as_bytes();
            !bytes.is_empty()
                && (bytes.iter().all(u8::is_ascii_digit)
                    || (!bytes[0].is_ascii_digit()
                        && bytes
                            .iter()
                            .all(|c| c.is_ascii_alphanumeric() || *c == b'_')))
        })
}
/// Resolve a watch in one frame of a stop by walking the stop's own copy of
/// the values. Nothing runs: no metamethod, no code, no Lua state.
pub fn resolve_watch(stop: &StopSnapshot, frame: usize, path: &str) -> WatchValue {
    if !valid_watch(path) {
        return WatchValue::NotFound;
    }
    let Some(locals) = stop.frames.get(frame).map(|frame| &frame.locals) else {
        return WatchValue::NotFound;
    };
    let mut parts = path.split('.');
    let name = parts.next().unwrap_or_default();
    // A later local of the same name shadows an earlier one.
    let Some(local) = locals.iter().rev().find(|local| local.name == name) else {
        // Past the locals limit, later frames keep fewer locals than they have.
        let kept: usize = stop.frames.iter().map(|frame| frame.locals.len()).sum();
        let cut = stop
            .frames
            .iter()
            .rposition(|frame| !frame.locals.is_empty());
        return if kept >= MAX_LOCALS && cut.is_some_and(|cut| frame >= cut) {
            WatchValue::PastLimits
        } else {
            WatchValue::NotFound
        };
    };
    let mut node = local.node;
    for part in parts {
        // A table shown again is followed to where it was first shown.
        if let Some(&(_, first)) = stop.repeats.iter().find(|(cycle, _)| *cycle == node) {
            node = first;
        }
        let entries = match stop.nodes.get(node as usize) {
            Some(ValueNode::Table(entries)) => entries,
            Some(ValueNode::Truncated | ValueNode::Cycle | ValueNode::Opaque("userdata"))
            | None => return WatchValue::PastLimits,
            Some(_) => return WatchValue::NotFound,
        };
        let entry = entries
            .iter()
            .find(|entry| match stop.nodes.get(entry.key as usize) {
                Some(ValueNode::Text(key)) => key == part,
                Some(ValueNode::Integer(key)) => part.parse::<i64>().ok() == Some(*key),
                _ => false,
            });
        match entry {
            Some(entry) => node = entry.value,
            None if stop.partial_tables.contains(&node) => return WatchValue::PastLimits,
            None => return WatchValue::NotFound,
        }
    }
    match stop.nodes.get(node as usize) {
        Some(ValueNode::Truncated) | None => WatchValue::PastLimits,
        Some(_) => WatchValue::Value(node),
    }
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Frame {
    pub name: Option<String>,
    pub source: Option<String>,
    pub line: Option<u32>,
    pub locals: Vec<Local>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Local {
    pub ordinal: u32,
    pub name: String,
    pub node: u32,
}
#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ValueNode {
    Nil,
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(String),
    /// A live object's name.
    Object(String),
    Table(Vec<TableEntry>),
    Cycle,
    Opaque(&'static str),
    Truncated,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct TableEntry {
    pub key: u32,
    pub value: u32,
}

struct State {
    breakpoints: Vec<Breakpoint>,
    actions: Arc<ActionStops>,
    stop: Option<Arc<StopSnapshot>>,
    resume: Option<Resume>,
    disconnected: bool,
    /// The client let go: nothing stops any more and the script runs on.
    detached: bool,
}
/// Where each generated script's actions start, by the hash of its text.
type ActionStops = HashMap<String, Vec<u32>>;
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    cancel: Arc<AtomicBool>,
    local_cancel: AtomicBool,
    notify: Option<Arc<dyn Fn() + Send + Sync>>,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}
/// The client may inspect/resume from another thread while Lua is paused in its hook.
/// Dropping the sole handle disconnects and, unless it detached first, cancels, so an abandoned pause cannot strand Lua.
pub struct DebugHandle {
    shared: Arc<Shared>,
}
impl DebugHandle {
    pub fn stop(&self) -> Option<Arc<StopSnapshot>> {
        self.shared.lock().stop.clone()
    }
    pub fn resume(&self, stop: StopId, action: Resume) -> Result<(), DebugError> {
        let mut state = self.shared.lock();
        if state.disconnected || state.detached {
            return Err(DebugError::Disconnected);
        }
        if state.stop.as_ref().map(|s| s.stop) != Some(stop) {
            return Err(DebugError::StaleStop);
        }
        state.stop = None; // All inspection references cease being current at acceptance.
        state.resume = Some(action);
        self.shared.wake.notify_all();
        Ok(())
    }
    pub fn set_breakpoints(&self, points: Vec<Breakpoint>) -> Result<(), DebugError> {
        validate_breakpoints(&points)?;
        let mut state = self.shared.lock();
        if state.disconnected || state.detached {
            return Err(DebugError::Disconnected);
        }
        state.breakpoints = points;
        Ok(())
    }
    /// Which running scripts were generated from Visual Scripts, and where
    /// their actions start. In these a step stops only at an action. Text
    /// known before stays known, as a stopped tick finishes in it after an
    /// edit.
    pub fn set_actions(&self, sources: Vec<ActionSource>) {
        let sources = sources
            .into_iter()
            .map(|source| (source.source_hash, source.stops));
        Arc::make_mut(&mut self.shared.lock().actions).extend(sources);
    }
    /// Let the script go on for good, from a stop too. No breakpoint or step
    /// stops it again, and dropping this handle no longer cancels it. The
    /// owner still removes the session with `Engine::set_debugger(None)`.
    pub fn detach(&self) {
        let mut state = self.shared.lock();
        state.detached = true;
        state.breakpoints.clear();
        state.stop = None;
        state.resume = None;
        self.shared.wake.notify_all();
    }
    pub fn cancel(&self) {
        self.shared.local_cancel.store(true, Ordering::SeqCst);
        self.wake_cancelled();
    }
    /// Call after publishing the owning actor's cancellation/epoch boundary.
    pub fn wake_cancelled(&self) {
        // Serialize with the hook's condition check/wait transition to avoid a lost wake.
        let mut state = self.shared.lock();
        if self.shared.cancel.load(Ordering::SeqCst)
            || self.shared.local_cancel.load(Ordering::SeqCst)
        {
            state.stop = None;
        }
        self.shared.wake.notify_all();
    }
}
impl Drop for DebugHandle {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        if !state.detached {
            self.shared.local_cancel.store(true, Ordering::SeqCst);
        }
        state.disconnected = true;
        state.stop = None;
        self.shared.wake.notify_all();
    }
}
/// Validate bounded source/hash/line identities without creating a VM or debugger.
pub fn validate_breakpoints(points: &[Breakpoint]) -> Result<(), DebugError> {
    if points.len() > MAX_BREAKPOINTS
        || points.iter().any(|p| {
            p.line == 0
                || p.source_id.is_empty()
                || p.source_id.len() > 128
                || !p
                    .source_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                || p.source_hash.len() != 64
                || !p
                    .source_hash
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                || p.binding_id.as_ref().is_some_and(|id| {
                    id.is_empty()
                        || id.len() > 128
                        || !id
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                })
        })
    {
        return Err(DebugError::InvalidBreakpoints);
    }
    Ok(())
}
#[derive(Clone)]
pub(crate) struct Context {
    pub source_id: String,
    pub source_hash: String,
    pub binding_id: String,
    pub object_id: Option<String>,
    pub phase: Phase,
}
/// A step in progress, measured from the stopped activation.
struct Step {
    mode: Resume,
    /// The coroutine or main thread the stop was in.
    thread: Thread,
    /// Frames on that thread at the stop, the stopped function included.
    frames: usize,
    /// A tail call replaced the stopped activation.
    replaced: bool,
    /// The script instance the stop was in.
    binding_id: String,
    /// The stop was on an action of a Visual Script.
    by_action: bool,
}
/// Where the current line runs, seen from a step's stopped activation.
enum Place {
    /// On the step's thread, with this many frames.
    Same(usize),
    /// In a coroutine the step's thread resumed.
    Inside,
    /// The step's thread yielded or ended.
    Outside,
}
impl Step {
    fn place(&self, lua: &Lua) -> Place {
        if lua.current_thread().to_pointer() == self.thread.to_pointer() {
            Place::Same(stack_frames(lua))
        } else if self.thread.status() == ThreadStatus::Normal {
            Place::Inside
        } else {
            Place::Outside
        }
    }
}
impl Step {
    /// A step by action whose event waits: it goes on when the wait ends,
    /// in a later callback or tick.
    fn waiting(&self) -> bool {
        self.by_action && self.thread.status() == ThreadStatus::Resumable
    }
}
/// The frames on the running thread, found in O(log n) stack probes.
fn stack_frames(lua: &Lua) -> usize {
    let has = |level: usize| lua.inspect_stack(level, |_| ()).is_some();
    if !has(0) {
        return 0;
    }
    let mut high = 1;
    while has(high) {
        high *= 2;
    }
    let mut low = high / 2;
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if has(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low + 1
}
/// A chunk the debugger can name: its context, the ID breakpoints use and
/// the source the stop reports.
struct Located<'a> {
    context: &'a Context,
    breakpoint_id: &'a str,
    hash: &'a str,
    source: &'a str,
}
impl Located<'_> {
    fn stop_context(&self) -> Context {
        let mut context = self.context.clone();
        self.source.clone_into(&mut context.source_id);
        self.hash.clone_into(&mut context.source_hash);
        context
    }
}
/// Lua app data that lets `Script:call` reach the engine's debugger.
#[derive(Clone)]
pub(crate) struct DebugLink(pub(crate) std::rc::Weak<RefCell<Option<DebugSession>>>);
/// While `Script:call` runs a function the debugger's context is the called
/// script; dropping this puts the caller's back, after an error too. Events,
/// waits that end and other callbacks without a context of their own enter
/// their script the same way.
pub(crate) struct CalledScript(Option<Rc<RefCell<Option<DebugSession>>>>);
impl CalledScript {
    pub(crate) fn enter(lua: &Lua, make: impl FnOnce(Phase) -> Context) -> Self {
        let Some(link) = lua
            .app_data_ref::<DebugLink>()
            .and_then(|link| link.0.upgrade())
        else {
            return Self(None);
        };
        let entered = link
            .try_borrow_mut()
            .ok()
            .and_then(|mut session| session.as_mut().map(|session| session.enter_call(make)))
            .unwrap_or(false);
        Self(entered.then_some(link))
    }

    /// The script goes on in a coroutine that waited.
    pub(crate) fn resumes(self, thread: &Thread) -> Self {
        if let Some(link) = &self.0 {
            if let Ok(mut session) = link.try_borrow_mut() {
                if let Some(session) = session.as_mut() {
                    session.resumes(thread);
                }
            }
        }
        self
    }
}
impl Drop for CalledScript {
    fn drop(&mut self) {
        if let Some(link) = &self.0 {
            if let Ok(mut session) = link.try_borrow_mut() {
                if let Some(session) = session.as_mut() {
                    session.leave_call();
                }
            }
        }
    }
}
/// Move into Engine on its owning thread. The paired handle contains only owned DTOs.
pub struct DebugSession {
    run: DebugRunId,
    shared: Arc<Shared>,
    context: Option<Context>,
    /// Scripts entered through `Script:call`, innermost last.
    called: Vec<Context>,
    /// Project module chunk name to the stable asset ID and verified source hash.
    modules: HashMap<String, (String, String)>,
    suppressed: bool,
    tick: u64,
    attempted_tick: u64,
    commit_revision: u64,
    attempted_commit_revision: u64,
    /// The callback's outermost activation: its thread and frame count,
    /// taken at the first call after a context starts.
    root: Option<(Thread, usize)>,
    step: Option<Step>,
    pause_requested: bool,
    /// Values a Visual Script keeps outside the stopped frame.
    kept: RefCell<actions::Kept>,
}
impl Drop for DebugSession {
    fn drop(&mut self) {
        // Detaching or an owner-thread unwind retires every outstanding reference.
        // A former session must never cancel a later run's shared engine token.
        let mut state = self.shared.lock();
        state.disconnected = true;
        state.stop = None;
        state.resume = None;
        self.shared.wake.notify_all();
    }
}
impl DebugSession {
    /// The optional notifier must be nonblocking (for example, request a repaint).
    pub fn new(
        run: DebugRunId,
        cancel: Arc<AtomicBool>,
        breakpoints: Vec<Breakpoint>,
        notify: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(Self, DebugHandle), DebugError> {
        validate_breakpoints(&breakpoints)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                breakpoints,
                actions: Arc::default(),
                stop: None,
                resume: None,
                disconnected: false,
                detached: false,
            }),
            wake: Condvar::new(),
            cancel,
            local_cancel: AtomicBool::new(false),
            notify,
        });
        Ok((
            Self {
                run,
                shared: shared.clone(),
                context: None,
                called: Vec::new(),
                modules: HashMap::new(),
                suppressed: true,
                tick: 0,
                attempted_tick: 0,
                commit_revision: 0,
                attempted_commit_revision: 0,
                root: None,
                step: None,
                pause_requested: false,
                kept: RefCell::default(),
            },
            DebugHandle { shared },
        ))
    }
    pub(crate) fn load_modules(
        &mut self,
        files: &std::collections::BTreeMap<String, rot_scene::component_scene::ScriptFile>,
    ) {
        self.modules.clear();
        for file in files.values() {
            self.reload_module(file);
        }
    }

    pub(crate) fn reload_module(&mut self, file: &rot_scene::component_scene::ScriptFile) {
        self.modules.insert(
            file.path.clone(),
            (file.asset_id.clone(), super::source_hash(&file.text)),
        );
    }

    pub(crate) fn uses_cancellation(&self, cancel: &Arc<AtomicBool>) -> bool {
        Arc::ptr_eq(&self.shared.cancel, cancel)
    }
    pub(crate) fn begin(
        &mut self,
        tick: u64,
        attempted_tick: u64,
        commit_revision: u64,
        attempted_commit_revision: u64,
        suppressed: bool,
    ) {
        self.tick = tick;
        self.attempted_tick = attempted_tick;
        self.commit_revision = commit_revision;
        self.attempted_commit_revision = attempted_commit_revision;
        self.suppressed = suppressed;
        self.pause_requested = false;
        self.clear();
    }
    pub(crate) fn context(&mut self, context: Context) {
        self.context = Some(context);
        self.called.clear();
        self.end_callback();
    }
    /// Enter a script run by `Script:call`, an event or a wait that ended.
    fn enter_call(&mut self, make: impl FnOnce(Phase) -> Context) -> bool {
        let phase = self
            .called
            .last()
            .or(self.context.as_ref())
            .map_or(Phase::Update, |context| context.phase);
        self.called.push(make(phase));
        true
    }
    fn leave_call(&mut self) {
        self.called.pop();
        if self.context.is_none() && self.called.is_empty() {
            self.end_callback();
        }
    }
    /// The coroutine about to be resumed is the callback's outermost code.
    fn resumes(&mut self, thread: &Thread) {
        if self.context.is_none() && self.called.len() == 1 {
            self.root = Some((thread.clone(), 1));
        }
    }
    /// A callback ended or another starts: only a step that waits stays.
    fn end_callback(&mut self) {
        self.root = None;
        if !self.step.as_ref().is_some_and(Step::waiting) {
            self.step = None;
        }
    }
    /// The context of a chunk: the script entered latest first, then a
    /// module under the innermost script.
    fn locate<'a>(&'a self, chunk: &'a str) -> Option<Located<'a>> {
        let mut contexts = self.called.iter().rev().chain(self.context.iter());
        if let Some(id) = chunk.strip_prefix("@rot/") {
            let context = contexts.find(|context| context.source_id == id)?;
            return Some(Located {
                context,
                breakpoint_id: &context.source_id,
                hash: &context.source_hash,
                source: &context.source_id,
            });
        }
        let context = contexts.next()?;
        let (path, (asset_id, hash)) = self.modules.get_key_value(chunk.strip_prefix('@')?)?;
        Some(Located {
            context,
            breakpoint_id: asset_id,
            hash,
            source: path,
        })
    }
    pub(crate) fn phase(&mut self, phase: Phase) {
        if let Some(context) = &mut self.context {
            context.phase = phase;
        }
        self.root = None;
    }
    pub(crate) fn clear(&mut self) {
        self.context = None;
        self.called.clear();
        self.end_callback();
        let mut state = self.shared.lock();
        state.stop = None;
        state.resume = None;
    }
    pub(crate) fn cancelled(&self) -> bool {
        self.shared.local_cancel.load(Ordering::SeqCst) || self.shared.cancel.load(Ordering::SeqCst)
    }
    pub(crate) fn take_pause_requested(&mut self) -> bool {
        std::mem::take(&mut self.pause_requested) && !self.shared.lock().detached
    }
    pub(crate) fn hook(&mut self, lua: &Lua, debug: &Debug) -> mlua::Result<()> {
        if self.context.is_none() && self.called.is_empty() {
            return Ok(());
        }
        if self.suppressed {
            return self.keep(lua, debug);
        }
        match debug.event() {
            DebugEvent::Call => {
                if self.root.is_none() {
                    self.root = Some((lua.current_thread(), stack_frames(lua)));
                }
                self.kept.borrow_mut().call(lua);
            }
            DebugEvent::TailCall => {
                // A tail call replaces this activation at the same depth. Next
                // must finish it, rather than enter the replacement's first line.
                let replaced = self.step.as_ref().is_some_and(
                    |step| matches!(step.place(lua), Place::Same(n) if n == step.frames),
                );
                if let (true, Some(step)) = (replaced, &mut self.step) {
                    step.replaced = true;
                }
            }
            DebugEvent::Ret => {
                if self.step.as_ref().is_none_or(Step::waiting) {
                    return Ok(());
                }
                if self.step_out_returned(lua) {
                    if let Some((context, line)) = self.caller(lua) {
                        return self.pause(lua, &context, line, StopReason::StepOut, 1);
                    }
                }
                // Leaving the callback: Next and Step Into pause after the
                // tick commits; Step Out from here acts as Continue. Real
                // frames stay right after a caught error or a pending yield.
                let leaving = self.root.as_ref().is_some_and(|(thread, frames)| {
                    lua.current_thread().to_pointer() == thread.to_pointer()
                        && stack_frames(lua) <= *frames
                });
                if leaving {
                    if let Some(step) = self.step.take() {
                        self.pause_requested = step.mode != Resume::StepOut;
                    }
                }
            }
            DebugEvent::Line => {
                let line = debug.current_line().and_then(|n| u32::try_from(n).ok());
                let frame = debug.source();
                let Some(chunk) = frame.source.as_deref() else {
                    return Ok(());
                };
                let Some(found) = self.locate(chunk) else {
                    return Ok(());
                };
                let (breakpoint, actions) = {
                    let state = self.shared.lock();
                    let hit = state.breakpoints.iter().any(|p| {
                        p.source_id == found.breakpoint_id
                            && p.source_hash == found.hash
                            && Some(p.line) == line
                            && p.binding_id
                                .as_ref()
                                .is_none_or(|id| id == &found.context.binding_id)
                    });
                    (hit, state.actions.clone())
                };
                // The lines around the actions of a Visual Script are never
                // a step's end; they are where its values can be read.
                let between = actions
                    .get(found.hash)
                    .is_some_and(|stops| !starts_action(stops, line));
                if between {
                    let key = (found.context.binding_id.as_str(), found.hash);
                    self.kept.borrow_mut().line(lua, debug, key)?;
                }
                let reason = if breakpoint {
                    Some(StopReason::Breakpoint)
                } else if between {
                    None
                } else {
                    self.step_reached(lua, &found.context.binding_id)
                };
                if let Some(reason) = reason {
                    let context = found.stop_context();
                    self.pause(lua, &context, line, reason, 0)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Startup never stops, but listeners it adds use the variables it made.
    fn keep(&self, lua: &Lua, debug: &Debug) -> mlua::Result<()> {
        match debug.event() {
            DebugEvent::Call => self.kept.borrow_mut().call(lua),
            DebugEvent::Line => {
                let line = debug.current_line().and_then(|n| u32::try_from(n).ok());
                let frame = debug.source();
                let Some(found) = frame.source.as_deref().and_then(|name| self.locate(name)) else {
                    return Ok(());
                };
                let actions = self.shared.lock().actions.clone();
                if actions
                    .get(found.hash)
                    .is_some_and(|stops| !starts_action(stops, line))
                {
                    let key = (found.context.binding_id.as_str(), found.hash);
                    self.kept.borrow_mut().line(lua, debug, key)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Whether the step in progress stops at this line.
    fn step_reached(&self, lua: &Lua, binding_id: &str) -> Option<StopReason> {
        let step = self.step.as_ref().filter(|step| !step.waiting())?;
        let same = step.binding_id == binding_id;
        let reached = match (step.mode, step.place(lua)) {
            (Resume::StepInto, _) => true,
            // The next action is also one inside a function or a coroutine
            // this script runs.
            (Resume::Next, Place::Same(n)) if n > step.frames => step.by_action && same,
            (Resume::Next, Place::Same(n)) => n < step.frames || (same && !step.replaced),
            (Resume::Next, Place::Inside) => step.by_action && same,
            (Resume::Next, Place::Outside) => !step.by_action || same,
            (Resume::StepOut, Place::Same(n)) => n < step.frames,
            (Resume::StepOut, Place::Outside) => !step.by_action,
            _ => false,
        };
        reached.then_some(match step.mode {
            Resume::StepInto => StopReason::StepInto,
            Resume::StepOut => StopReason::StepOut,
            _ => StopReason::Next,
        })
    }
    /// At a return: Step Out's function, or one below it, is returning.
    fn step_out_returned(&self, lua: &Lua) -> bool {
        self.step
            .as_ref()
            .filter(|step| step.mode == Resume::StepOut)
            .is_some_and(|step| match step.place(lua) {
                Place::Same(n) => n <= step.frames,
                Place::Inside => false,
                Place::Outside => true,
            })
    }
    /// The returning function's caller, when it is a script line the
    /// debugger can name: Step Out stops there, on the line of the call.
    fn caller(&self, lua: &Lua) -> Option<(Context, Option<u32>)> {
        lua.inspect_stack(1, |debug| {
            let line = debug.current_line().and_then(|n| u32::try_from(n).ok());
            let chunk = debug.source().source?.into_owned();
            let found = self.locate(&chunk)?;
            // The Lua between a Visual Script's action and the function it
            // called is not a place to stop.
            let actions = self.shared.lock().actions.clone();
            if let Some(stops) = actions.get(found.hash) {
                starts_action(stops, line).then_some(())?;
            }
            Some((found.stop_context(), line))
        })
        .flatten()
    }
    fn pause(
        &mut self,
        lua: &Lua,
        context: &Context,
        line: Option<u32>,
        reason: StopReason,
        skip: usize,
    ) -> mlua::Result<()> {
        let id = NEXT_STOP
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |v| v.checked_add(1))
            .map_err(|_| mlua::Error::runtime("debug stop identity exhausted"))?;
        let metadata_bytes = context.source_id.len()
            + context.source_hash.len()
            + context.binding_id.len()
            + context.object_id.as_ref().map_or(0, String::len);
        let Inspection {
            frames,
            nodes,
            truncated,
            partial_tables,
            repeats,
        } = inspect(lua, metadata_bytes, skip, &|chunk| {
            let found = self.locate(chunk)?;
            self.shared
                .lock()
                .actions
                .contains_key(found.hash)
                .then(|| {
                    self.kept
                        .borrow()
                        .outer(lua, (&found.context.binding_id, found.hash))
                })
        })?;
        let snapshot = Arc::new(StopSnapshot {
            run: self.run,
            stop: StopId(id),
            source_id: context.source_id.clone(),
            source_hash: context.source_hash.clone(),
            binding_id: context.binding_id.clone(),
            object_id: context.object_id.clone(),
            phase: context.phase,
            committed_tick: self.tick,
            attempted_tick: self.attempted_tick,
            commit_revision: self.commit_revision,
            attempted_commit_revision: self.attempted_commit_revision,
            line,
            reason,
            frames,
            nodes,
            truncated,
            partial_tables,
            repeats,
        });
        let mut state = self.shared.lock();
        if self.cancelled() || (state.disconnected && !state.detached) {
            return Err(mlua::Error::runtime("behavior cancelled while debugging"));
        }
        if state.detached {
            drop(state);
            self.step = None;
            return Ok(());
        }
        state.stop = Some(snapshot);
        state.resume = None;
        drop(state);
        if let Some(notify) = &self.shared.notify {
            notify();
        }
        let mut state = self.shared.lock();
        loop {
            if self.cancelled() || (state.disconnected && !state.detached) {
                state.stop = None;
                return Err(mlua::Error::runtime("behavior cancelled while debugging"));
            }
            if state.detached {
                drop(state);
                self.step = None;
                return Ok(());
            }
            if let Some(action) = state.resume.take() {
                drop(state);
                // A stop made at a return reports the caller, so a step from
                // it is measured from the caller's frame.
                let by_action = self
                    .shared
                    .lock()
                    .actions
                    .contains_key(&context.source_hash);
                self.step = (action != Resume::Continue).then(|| Step {
                    mode: action,
                    thread: lua.current_thread(),
                    frames: stack_frames(lua).saturating_sub(skip),
                    replaced: false,
                    binding_id: context.binding_id.clone(),
                    by_action,
                });
                return Ok(());
            }
            state = self
                .shared
                .wake
                .wait(state)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Whether an action starts on this line of a generated script.
fn starts_action(stops: &[u32], line: Option<u32>) -> bool {
    line.is_some_and(|line| stops.binary_search(&line).is_ok())
}

struct Inspector {
    nodes: Vec<ValueNode>,
    bytes: usize,
    locals: usize,
    /// Tables already shown, by address, with their node.
    seen: HashMap<usize, u32>,
    repeats: Vec<(u32, u32)>,
    truncated: bool,
    partial: Vec<u32>,
}
impl Inspector {
    fn text(&mut self, bytes: &[u8]) -> String {
        // Slice borrowed Lua bytes before allocating; lossy UTF8 may expand up to 3x.
        let remaining = MAX_STRINGS.saturating_sub(self.bytes);
        let mut cap = bytes.len().min(remaining / 3).min(256);
        // Preserve a valid UTF-8 code point when the byte ceiling cuts inside it.
        while cap > 0 && bytes.get(cap).is_some_and(|byte| byte & 0xc0 == 0x80) {
            cap -= 1;
        }
        if cap < bytes.len() {
            self.truncated = true;
        }
        let result = String::from_utf8_lossy(&bytes[..cap]).into_owned();
        self.bytes += result.len();
        result
    }
    fn opaque(&mut self, label: &'static str) -> ValueNode {
        if self.bytes + label.len() > MAX_STRINGS {
            self.truncated = true;
            ValueNode::Truncated
        } else {
            self.bytes += label.len();
            ValueNode::Opaque(label)
        }
    }
    /// `entries` is how many a table at this depth keeps.
    fn node(&mut self, lua: &Lua, value: Value, depth: usize, entries: usize) -> mlua::Result<u32> {
        if self.nodes.len() >= MAX_NODES - 1 {
            self.truncated = true;
            return Ok(0);
        }
        let index = self.nodes.len() as u32;
        self.nodes.push(ValueNode::Truncated);
        let node = match value {
            Value::Nil => ValueNode::Nil,
            Value::Boolean(v) => ValueNode::Boolean(v),
            Value::Integer(v) => ValueNode::Integer(v),
            Value::Number(v) if v.is_finite() => ValueNode::Number(v),
            Value::Number(_) => self.opaque("nonfinite"),
            Value::String(v) => ValueNode::Text(self.text(&v.as_bytes())),
            Value::Table(table) => {
                let address = table.to_pointer() as usize;
                let first = self.seen.get(&address).copied();
                if first.is_none() {
                    self.seen.insert(address, index);
                }
                if let Some(first) = first {
                    self.repeats.push((index, first));
                    ValueNode::Cycle
                } else if depth >= 2 {
                    self.truncated = true;
                    ValueNode::Truncated
                } else {
                    let mut kept = Vec::new();
                    let mut partial = false;
                    // pairs uses raw lua_next, never __pairs; at most one entry
                    // past the limit is visited.
                    for (ordinal, pair) in
                        table.pairs::<Value, Value>().take(entries + 1).enumerate()
                    {
                        if ordinal == entries || self.nodes.len() >= MAX_NODES - 2 {
                            self.truncated = true;
                            partial = true;
                            break;
                        }
                        let (key, value) = pair?;
                        let entry = TableEntry {
                            key: self.node(lua, key, depth + 1, MAX_ENTRIES)?,
                            value: self.node(lua, value, depth + 1, MAX_ENTRIES)?,
                        };
                        partial |= entry.key == 0;
                        kept.push(entry);
                    }
                    if partial {
                        self.partial.push(index);
                    }
                    ValueNode::Table(kept)
                }
            }
            Value::Function(_) => self.opaque("function"),
            Value::Thread(_) => self.opaque("thread"),
            Value::UserData(object) => match crate::lua_component::object_name(lua, &object) {
                Some(name) => ValueNode::Object(self.text(name.as_bytes())),
                None => self.opaque("userdata"),
            },
            Value::LightUserData(_) => self.opaque("userdata"),
            _ => self.opaque("opaque"),
        };
        self.nodes[index as usize] = node;
        Ok(index)
    }
}
struct Inspection {
    frames: Vec<Frame>,
    nodes: Vec<ValueNode>,
    truncated: bool,
    partial_tables: Vec<u32>,
    repeats: Vec<(u32, u32)>,
}
/// Copy the stack. `outer` gives the values a frame of a Visual Script uses
/// but does not hold, by its chunk name; it is `None` for other scripts.
fn inspect(
    lua: &Lua,
    metadata_bytes: usize,
    skip: usize,
    outer: &dyn Fn(&str) -> Option<actions::Named>,
) -> mlua::Result<Inspection> {
    let mut i = Inspector {
        nodes: vec![ValueNode::Truncated],
        bytes: metadata_bytes,
        locals: 0,
        seen: HashMap::new(),
        repeats: Vec::new(),
        truncated: false,
        partial: Vec::new(),
    };
    let mut frames = Vec::new();
    for level in skip..skip + MAX_FRAMES {
        let frame = lua.inspect_stack(level, |debug| -> mlua::Result<Frame> {
            let name = debug.names().name.map(|s| i.text(s.as_bytes()));
            let chunk = debug.source().source.map(|s| s.into_owned());
            let source = chunk.as_ref().map(|s| i.text(s.as_bytes()));
            let outer = chunk.as_deref().and_then(outer);
            let entries = |name: &str| {
                if outer.is_some() && name == "v" {
                    MAX_VARIABLES
                } else {
                    MAX_ENTRIES
                }
            };
            let line = debug.current_line().and_then(|n| u32::try_from(n).ok());
            let mut locals = Vec::new();
            for ordinal in 1..=MAX_LOCALS + 1 {
                if i.locals == MAX_LOCALS {
                    i.truncated = true;
                    break;
                }
                let Some((name, value)) = debug.local(ordinal as u32)? else {
                    break;
                };
                i.locals += 1;
                let name = i.text(name.as_bytes());
                let node = i.node(lua, value, 0, entries(&name))?;
                locals.push(Local {
                    ordinal: ordinal as u32,
                    name,
                    node,
                });
            }
            for (name, value) in outer.iter().flatten() {
                if i.locals == MAX_LOCALS || locals.iter().any(|local| local.name == *name) {
                    continue;
                }
                i.locals += 1;
                let node = i.node(lua, value.clone(), 0, entries(name))?;
                locals.push(Local {
                    ordinal: locals.last().map_or(1, |local| local.ordinal + 1),
                    name: i.text(name.as_bytes()),
                    node,
                });
            }
            Ok(Frame {
                name,
                source,
                line,
                locals,
            })
        });
        let Some(frame) = frame else {
            break;
        };
        frames.push(frame?);
    }
    if frames.len() == MAX_FRAMES && lua.inspect_stack(skip + MAX_FRAMES, |_| ()).is_some() {
        i.truncated = true;
    }
    Ok(Inspection {
        frames,
        nodes: i.nodes,
        truncated: i.truncated,
        partial_tables: i.partial,
        repeats: i.repeats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stop of the Lua function that called the Rust function running this.
    fn stop_of_caller(lua: &Lua) -> mlua::Result<StopSnapshot> {
        let Inspection {
            frames,
            nodes,
            truncated,
            partial_tables,
            repeats,
        } = inspect(lua, 0, 1, &|_| None)?;
        Ok(StopSnapshot {
            run: DebugRunId::new(1),
            stop: StopId(1),
            source_id: String::new(),
            source_hash: String::new(),
            binding_id: String::new(),
            object_id: None,
            phase: Phase::Update,
            committed_tick: 0,
            attempted_tick: 0,
            commit_revision: 0,
            attempted_commit_revision: 0,
            line: None,
            reason: StopReason::Breakpoint,
            frames,
            nodes,
            truncated,
            partial_tables,
            repeats,
        })
    }

    /// The stop where `code` calls `capture()`.
    pub(super) fn stop_in(code: &str) -> StopSnapshot {
        let lua = Lua::new();
        let taken = Rc::new(RefCell::new(None));
        let sink = taken.clone();
        let capture = lua
            .create_function(move |lua, ()| {
                *sink.borrow_mut() = Some(stop_of_caller(lua)?);
                Ok(())
            })
            .unwrap();
        lua.globals().set("capture", capture).unwrap();
        lua.load(code).exec().unwrap();
        let stop = taken.borrow_mut().take();
        stop.expect("the code calls capture()")
    }

    // Scripts cannot set metatables, but host tables can carry them. A watch
    // must read through neither __index nor __pairs.
    #[test]
    fn a_watch_never_runs_a_raising_index_or_pairs() {
        let stop = stop_in(
            r#"
            local raise = function() error("ran") end
            local guarded = setmetatable({ kept = 1 }, { __index = raise, __pairs = raise })
            local self = { guarded = guarded }
            capture()
            "#,
        );
        let value = |path: &str| resolve_watch(&stop, 0, path);
        assert_eq!(value("guarded.missing"), WatchValue::NotFound);
        assert_eq!(value("self.guarded.missing"), WatchValue::NotFound);
        let WatchValue::Value(node) = value("self.guarded.kept") else {
            panic!("raw entry is read")
        };
        assert!(matches!(stop.nodes[node as usize], ValueNode::Integer(1)));
        // Code is not a watch, and nothing in the path is called.
        for code in ["guarded[1]", "raise()", "guarded:missing", "a.b.", ""] {
            assert!(!valid_watch(code), "{code}");
            assert_eq!(value(code), WatchValue::NotFound);
        }
    }
}
