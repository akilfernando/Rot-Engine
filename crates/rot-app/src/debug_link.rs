//! The script debugger over a Development Build's link
//! ([`crate::profile_link`]).
//!
//! The game keeps one [`Port`]. Its own thread calls [`Port::sync`] between
//! ticks, which attaches or detaches the engine's debugger, and then may wait
//! inside a tick for as long as a script is stopped. The link's thread
//! answers the editor all that time, so nothing here holds a lock while a
//! script waits.
//!
//! One reader holds the debugger at a time. When it detaches, leaves or falls
//! silent for [`LOST`], the script goes on and nothing stops any more.
//! Long texts travel in parts that fit a small message.

use crate::profile_link::{self, Reader, Running};
use rot_behavior::debug::{
    validate_breakpoints, wire, ActionSource, Breakpoint, DebugHandle, DebugRunId, DebugSession,
    Resume, StopSnapshot,
};
use rot_behavior::{Diagnostic, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    time::{Duration, Instant},
};

/// A reader that holds the debugger and asks nothing for this long is gone,
/// though its connection is open: the game may be waiting for it.
pub(crate) const LOST: Duration = Duration::from_millis(1800);
/// The most text either side takes in parts.
const MAX_TEXT: usize = 4 * 1024 * 1024;
const MAX_BREAKPOINTS: usize = 256;

/// A script of the running scene, as breakpoints name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    pub id: String,
    /// The project path, such as `Assets/Door.lua`.
    pub path: String,
    /// The SHA-256 of the text the game runs.
    pub hash: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Point {
    /// A script's id or its project path.
    id: String,
    hash: String,
    line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<String>,
}

impl Point {
    fn named(&self, id: &str) -> Breakpoint {
        Breakpoint {
            source_id: id.into(),
            source_hash: self.hash.clone(),
            line: self.line,
            binding_id: self.binding.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Points {
    points: Vec<Point>,
    /// Text hash and action lines of each Visual Script.
    actions: Vec<(String, Vec<u32>)>,
}

/// The game's end of the debugger.
#[derive(Default)]
pub struct Port {
    state: Mutex<State>,
    wake: Mutex<Option<Wake>>,
}

/// Makes the game's window run a frame soon.
type Wake = Box<dyn Fn() + Send>;

#[derive(Default)]
struct State {
    attachments: u64,
    holder: Option<Holder>,
    /// What the engine has now, with the attachment it was made for.
    live: Option<(u64, DebugHandle)>,
    scripts: Vec<Script>,
    /// The same as text, and a number that changes with them.
    listed: String,
    revision: u64,
}

struct Holder {
    /// The link's name for the reader.
    peer: u64,
    attachment: u64,
    asked: Instant,
    points: Vec<Point>,
    /// The same as this scene's scripts are named, and how many of them are
    /// over the engine's limit.
    resolved: Vec<Breakpoint>,
    left_out: usize,
    actions: Vec<ActionSource>,
    /// Breakpoints arriving in parts, and the part due next.
    incoming: (usize, String),
    /// The last stop as text.
    stop: (u64, String),
    /// A step went past the end of a callback.
    paused: bool,
    /// Why the game could not attach.
    problem: Option<String>,
}

impl State {
    /// The engine's debugger, if it is the holder's.
    fn handle(&self) -> Option<&DebugHandle> {
        let holder = self.holder.as_ref()?;
        let (attachment, handle) = self.live.as_ref()?;
        (*attachment == holder.attachment).then_some(handle)
    }

    /// The attachment the engine should have.
    fn wanted(&self) -> Option<u64> {
        let holder = self.holder.as_ref()?;
        holder.problem.is_none().then_some(holder.attachment)
    }

    /// Whether [`Port::sync`] would attach or detach.
    fn due(&self) -> bool {
        self.live.as_ref().map(|(attachment, _)| *attachment) != self.wanted()
    }

    /// The script goes on now; the game takes its debugger off at the next
    /// [`Port::sync`].
    fn release(&mut self) {
        self.holder = None;
        if let Some((_, handle)) = &self.live {
            handle.detach();
        }
    }
}

impl Port {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A paused game draws no frames, so nothing would call [`Self::sync`]
    /// when a reader attaches or leaves: `wake` asks for a frame then.
    pub fn wake_with(&self, wake: impl Fn() + Send + 'static) {
        *self.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(wake));
    }

    /// Ask for a frame if the engine has yet to attach or detach. The editor's
    /// questions repeat this until a frame came.
    fn wake_if_due(&self, state: MutexGuard<'_, State>) {
        let due = state.due();
        drop(state);
        if due {
            let wake = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(wake) = &*wake {
                wake();
            }
        }
    }

    /// Whether a reader holds the debugger, so that scripts are worth naming.
    pub fn held(&self) -> bool {
        self.lock().holder.is_some()
    }

    /// The scripts the game runs now: when a reader attaches, after a scene
    /// load, and when others come in. Breakpoints find them at once.
    pub fn publish_scripts(&self, scripts: Vec<Script>) {
        let text = serde_json::to_string(&scripts).expect("plain text");
        let mut state = self.lock();
        if state.listed != text {
            state.scripts = scripts;
            state.listed = text;
            state.revision += 1;
            state.place_points();
        }
    }

    /// A scene load replaced the engine. The next [`Self::sync`] attaches to
    /// the new one with the same breakpoints.
    pub fn engine_replaced(&self) {
        let mut state = self.lock();
        if let Some((_, handle)) = state.live.take() {
            handle.detach();
        }
        if let Some(holder) = &mut state.holder {
            holder.paused = false;
        }
    }

    /// On the engine's thread, between ticks: attach or detach what readers
    /// asked for. After an error the engine cannot run until this succeeds.
    pub fn sync(&self, engine: &mut Engine) -> Result<(), Diagnostic> {
        let (wanted, old) = {
            let mut state = self.lock();
            if !state.due() {
                return Ok(());
            }
            (state.wanted(), state.live.take())
        };
        if let Some((_, handle)) = old {
            handle.detach();
            engine.set_debugger(None)?;
        }
        let Some(attachment) = wanted else {
            return Ok(());
        };
        let made = DebugSession::new(
            DebugRunId::new(attachment),
            engine.cancellation(),
            Vec::new(),
            None,
        )
        .map_err(|error| error.to_string())
        .and_then(|(session, handle)| {
            engine
                .set_debugger(Some(session))
                .map_err(|error| error.to_string())?;
            Ok(handle)
        });
        let handle = match made {
            Ok(handle) => handle,
            Err(problem) => {
                if let Some(holder) = &mut self.lock().holder {
                    holder.problem = Some(problem);
                }
                return engine.set_debugger(None);
            }
        };
        let mut state = self.lock();
        match &state.holder {
            Some(holder) if holder.attachment == attachment => {
                handle.set_actions(holder.actions.clone());
                // Each was checked as it came.
                let _ = handle.set_breakpoints(holder.resolved.clone());
            }
            // The reader left meanwhile; the next call takes it off.
            _ => handle.detach(),
        }
        state.live = Some((attachment, handle));
        Ok(())
    }

    /// After a tick: whether a step went past the end of a callback, so that
    /// the game now waits for the editor between ticks.
    pub fn after_tick(&self, engine: &Engine) {
        if engine.take_debug_pause_requested() {
            let mut state = self.lock();
            if state.handle().is_some() {
                if let Some(holder) = &mut state.holder {
                    holder.paused = true;
                }
            }
        }
    }

    /// The game runs no tick until the editor continues or detaches.
    pub fn paused(&self) -> bool {
        self.lock()
            .holder
            .as_ref()
            .is_some_and(|holder| holder.paused)
    }

    /// The game starts over; its breakpoints stay.
    pub fn unpause(&self) {
        if let Some(holder) = &mut self.lock().holder {
            holder.paused = false;
        }
    }

    /// The reader is gone, or no reader is left when the link closes.
    pub(crate) fn release(&self, peer: Option<u64>) {
        let mut state = self.lock();
        let held = state.holder.as_ref().map(|holder| holder.peer);
        if held.is_some() && (peer.is_none() || peer == held) {
            state.release();
            self.wake_if_due(state);
        }
    }

    /// Let go of a holder that has fallen silent.
    pub(crate) fn drop_silent(&self) {
        let mut state = self.lock();
        let silent = |holder: &Holder| holder.asked.elapsed() >= LOST;
        if state.holder.as_ref().is_some_and(silent) {
            state.release();
            self.wake_if_due(state);
        }
    }

    /// Answer a reader's `debug` request, on the link's thread.
    pub(crate) fn answer(&self, peer: u64, request: &Value) -> Value {
        let mut state = self.lock();
        let answer = state.answer(peer, request);
        self.wake_if_due(state);
        answer
    }
}

impl State {
    fn answer(&mut self, peer: u64, request: &Value) -> Value {
        let text = |key: &str| request.get(key).and_then(Value::as_str);
        let action = text("do").unwrap_or_default();
        if action == "attach" {
            return self.attach(peer);
        }
        let State {
            holder: Some(holder),
            ..
        } = self
        else {
            return refused("The debugger is detached.");
        };
        if holder.peer != peer {
            return refused("The debugger is detached.");
        }
        holder.asked = Instant::now();
        if let Some(problem) = &holder.problem {
            return refused(problem);
        }
        match action {
            "state" => self.report(),
            "text" => self.text(
                text("of").unwrap_or_default(),
                text("id").unwrap_or_default(),
                number(request, "part"),
            ),
            "points" => self.points(request),
            "resume" => self.resume(text("stop"), text("how").unwrap_or_default()),
            "detach" => {
                self.release();
                json!({"detached": true})
            }
            _ => refused("This game does not know that request."),
        }
    }
}

fn refused(problem: &str) -> Value {
    json!({"refused": problem})
}

fn number(request: &Value, key: &str) -> usize {
    let number = request.get(key).and_then(Value::as_u64);
    number
        .and_then(|number| usize::try_from(number).ok())
        .unwrap_or(usize::MAX)
}

impl State {
    fn attach(&mut self, peer: u64) -> Value {
        if self.holder.is_some() {
            return refused("Another editor is debugging this game.");
        }
        self.attachments += 1;
        self.holder = Some(Holder {
            peer,
            attachment: self.attachments,
            asked: Instant::now(),
            points: Vec::new(),
            resolved: Vec::new(),
            left_out: 0,
            actions: Vec::new(),
            incoming: Default::default(),
            stop: Default::default(),
            paused: false,
            problem: None,
        });
        json!({"attached": true})
    }

    fn report(&self) -> Value {
        let paused = self.holder.as_ref().is_some_and(|holder| holder.paused);
        let left_out = self.holder.as_ref().map_or(0, |holder| holder.left_out);
        let mut report = json!({"scripts": self.revision.to_string(), "left_out": left_out});
        let run = match self.handle() {
            None => "waiting",
            Some(handle) => match handle.stop() {
                Some(stop) => {
                    report["stop"] = json!(stop.stop.get().to_string());
                    "stopped"
                }
                None if paused => "paused",
                None => "running",
            },
        };
        report["state"] = json!(run);
        report
    }

    /// One part of the current stop or of the list of scripts.
    fn text(&mut self, of: &str, id: &str, part: usize) -> Value {
        let gone = json!({"gone": true});
        let text = match of {
            // Revision 0: the game has not named its scripts yet.
            "scripts" if self.revision > 0 && id == self.revision.to_string() => &self.listed,
            "stop" => {
                let Some(stop) = self.handle().and_then(DebugHandle::stop) else {
                    return gone;
                };
                let now = stop.stop.get();
                let Some(holder) = self.holder.as_mut().filter(|_| id == now.to_string()) else {
                    return gone;
                };
                if holder.stop.0 != now {
                    holder.stop = (now, wire::write_stop(&stop));
                }
                &holder.stop.1
            }
            _ => return gone,
        };
        let parts = wire::parts(text);
        match parts.get(part) {
            Some(text) => json!({"parts": parts.len(), "text": text}),
            None => gone,
        }
    }

    /// Take one part of the breakpoints; the last puts all of them in place.
    fn points(&mut self, request: &Value) -> Value {
        let Some(holder) = &mut self.holder else {
            return refused("The debugger is detached.");
        };
        let (part, parts) = (number(request, "part"), number(request, "parts"));
        if part == 0 {
            holder.incoming = Default::default();
        }
        let (due, gathered) = &mut holder.incoming;
        let text = request.get("text").and_then(Value::as_str);
        let Some(text) = text
            .filter(|text| part == *due && part < parts && gathered.len() + text.len() <= MAX_TEXT)
        else {
            holder.incoming = Default::default();
            return refused("The breakpoints did not arrive whole.");
        };
        gathered.push_str(text);
        *due += 1;
        if *due < parts {
            return json!({"part": part});
        }
        let (_, whole) = std::mem::take(&mut holder.incoming);
        let Ok(Points { points, actions }) = serde_json::from_str(&whole) else {
            return refused("The breakpoints cannot be read.");
        };
        let sent = points.len();
        // One the engine would refuse must not keep the others from working.
        holder.points = points;
        holder.points.retain(|point| {
            let id = if point.id.is_empty() { "" } else { "any" };
            validate_breakpoints(&[point.named(id)]).is_ok()
        });
        holder.actions = actions
            .into_iter()
            .map(|(source_hash, mut stops)| {
                stops.sort_unstable();
                stops.dedup();
                ActionSource { source_hash, stops }
            })
            .collect();
        let skipped = sent - holder.points.len();
        let actions = holder.actions.clone();
        if let Some(handle) = self.handle() {
            // The actions first, so no stop at a new breakpoint misses them.
            handle.set_actions(actions);
        }
        self.place_points();
        json!({"set": true, "skipped": skipped})
    }

    /// Give each breakpoint to every script it is in: the file's own text,
    /// under each name this scene has for it.
    fn place_points(&mut self) {
        let Some(holder) = &mut self.holder else {
            return;
        };
        let mut resolved: Vec<Breakpoint> = Vec::new();
        for point in &holder.points {
            let named = self
                .scripts
                .iter()
                .filter(|script| script.hash == point.hash)
                .filter(|script| script.id == point.id || script.path == point.id)
                .map(|script| point.named(&script.id))
                .filter(|point| validate_breakpoints(std::slice::from_ref(point)).is_ok());
            for point in named {
                if !resolved.contains(&point) {
                    resolved.push(point);
                }
            }
        }
        holder.left_out = resolved.len().saturating_sub(MAX_BREAKPOINTS);
        resolved.truncate(MAX_BREAKPOINTS);
        holder.resolved.clone_from(&resolved);
        if let Some(handle) = self.handle() {
            let _ = handle.set_breakpoints(resolved);
        }
    }

    /// Go on from the stop named, or with none from a pause between ticks.
    fn resume(&mut self, stop: Option<&str>, how: &str) -> Value {
        let Some(how) = HOW.iter().find(|(name, _)| *name == how) else {
            return refused("This game does not know that step.");
        };
        let resumed = match (stop, self.handle()) {
            (Some(id), Some(handle)) => handle
                .stop()
                .filter(|stop| stop.stop.get().to_string() == id)
                .is_some_and(|stop| handle.resume(stop.stop, how.1).is_ok()),
            (None, Some(_)) => self
                .holder
                .as_mut()
                .is_some_and(|holder| std::mem::take(&mut holder.paused)),
            _ => false,
        };
        json!({"resumed": resumed})
    }
}

const HOW: [(&str, Resume); 4] = [
    ("continue", Resume::Continue),
    ("next", Resume::Next),
    ("step_into", Resume::StepInto),
    ("step_out", Resume::StepOut),
];

/// What the game is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// The game has not reached the end of its tick to attach.
    Waiting,
    Running,
    /// A script is stopped; the number names the stop.
    Stopped(u64),
    /// A step went past the end of a callback: no tick runs until Continue.
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub run: Run,
    /// Changes when [`Debugger::scripts`] would give another list.
    pub scripts: u64,
    /// Breakpoints past the most a game keeps, which never stop.
    pub left_out: usize,
}

/// The editor's end. It must ask something at least every second or the game
/// goes on without it; dropping it detaches. An error of the kind
/// [`io::ErrorKind::InvalidData`] says why the game let go of the debugger or
/// cannot be understood; any other means that the connection is gone.
pub struct Debugger {
    game: String,
    request: Box<Request>,
}

/// The game answered, but the debugger cannot go on.
fn unusable(problem: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, problem.to_string())
}

/// Sends one question to the game and waits for its answer.
type Request = dyn FnMut(&Value) -> io::Result<Value> + Send;

impl Debugger {
    /// The outer error means no game answered; the inner one is why it does
    /// not let this editor debug it.
    pub fn attach(running: &Running) -> io::Result<Result<Self, String>> {
        let mut reader = Reader::connect(running)?;
        if !reader.takes_debugger() {
            return Ok(Err("This game has no script debugger.".into()));
        }
        let game = reader.hello().game.clone();
        Self::over(game, Box::new(move |request| reader.request(request)))
    }

    /// Attach to a port of this process without a link, for tests where no
    /// socket may be opened. Nothing notices when it falls silent.
    pub fn direct(port: &Arc<Port>) -> io::Result<Result<Self, String>> {
        /// Leaves as a closed connection does.
        struct Leaves(Arc<Port>, u64);
        impl Drop for Leaves {
            fn drop(&mut self) {
                self.0.release(Some(self.1));
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1 << 32);
        let leaves = Leaves(port.clone(), NEXT.fetch_add(1, Ordering::Relaxed));
        let sent = |value: &Value| {
            let bytes = serde_json::to_vec(value)?;
            debug_assert!(bytes.len() <= 12 * 1024, "{} bytes", bytes.len());
            serde_json::from_slice::<Value>(&bytes)
        };
        let request = move |request: &Value| Ok(sent(&leaves.0.answer(leaves.1, &sent(request)?))?);
        Self::over("This game".into(), Box::new(request))
    }

    /// [`Self::attach`] to a game that `request` reaches.
    fn over(game: String, request: Box<Request>) -> io::Result<Result<Self, String>> {
        let mut debugger = Self { game, request };
        let reply = debugger.send(json!({"do": "attach"}))?;
        Ok(match reply.get("refused").and_then(Value::as_str) {
            Some(problem) => Err(problem.to_owned()),
            None => Ok(debugger),
        })
    }

    pub fn game(&self) -> &str {
        &self.game
    }

    fn send(&mut self, mut request: Value) -> io::Result<Value> {
        request["ask"] = json!("debug");
        (self.request)(&request)
    }

    fn ask(&mut self, request: Value) -> io::Result<Value> {
        let reply = self.send(request)?;
        match reply.get("refused").and_then(Value::as_str) {
            Some(problem) => Err(unusable(problem)),
            None => Ok(reply),
        }
    }

    pub fn status(&mut self) -> io::Result<Status> {
        let reply = self.ask(json!({"do": "state"}))?;
        let id = |key: &str| {
            let text = reply.get(key).and_then(Value::as_str);
            text.and_then(|text| text.parse::<u64>().ok())
                .ok_or_else(|| unusable("an unknown state"))
        };
        Ok(Status {
            run: match reply.get("state").and_then(Value::as_str) {
                Some("waiting") => Run::Waiting,
                Some("running") => Run::Running,
                Some("paused") => Run::Paused,
                Some("stopped") => Run::Stopped(id("stop")?),
                _ => return Err(unusable("an unknown state")),
            },
            scripts: id("scripts")?,
            left_out: reply.get("left_out").and_then(Value::as_u64).unwrap_or(0) as usize,
        })
    }

    /// The values and call stack of a stop. None when the script went on.
    pub fn stop(&mut self, stop: u64) -> io::Result<Option<StopSnapshot>> {
        self.text("stop", stop)?
            .map(|text| wire::read_stop(&text).map_err(unusable))
            .transpose()
    }

    /// The scripts of [`Status::scripts`]. None when they changed since.
    pub fn scripts(&mut self, revision: u64) -> io::Result<Option<Vec<Script>>> {
        self.text("scripts", revision)?
            .map(|text| serde_json::from_str(&text).map_err(unusable))
            .transpose()
    }

    fn text(&mut self, of: &str, id: u64) -> io::Result<Option<String>> {
        let mut whole = String::new();
        for part in 0.. {
            let reply =
                self.ask(json!({"do": "text", "of": of, "id": id.to_string(), "part": part}))?;
            let Some(text) = reply.get("text").and_then(Value::as_str) else {
                return Ok(None);
            };
            whole.push_str(text);
            if whole.len() > MAX_TEXT {
                break;
            }
            if part + 1 >= number(&reply, "parts") {
                return Ok(Some(whole));
            }
            if text.is_empty() {
                break;
            }
        }
        Err(unusable("the game sent too much"))
    }

    /// Replace every breakpoint. A `source_id` is a script's id or its project
    /// path; the game finds it in each scene by that and its hash. `actions` says where the actions of each
    /// Visual Script start. Returns how many the game cannot use.
    pub fn set_breakpoints(
        &mut self,
        points: &[Breakpoint],
        actions: &[ActionSource],
    ) -> io::Result<usize> {
        let whole = serde_json::to_string(&Points {
            points: points
                .iter()
                .map(|point| Point {
                    id: point.source_id.clone(),
                    hash: point.source_hash.clone(),
                    line: point.line,
                    binding: point.binding_id.clone(),
                })
                .collect(),
            actions: actions
                .iter()
                .map(|source| (source.source_hash.clone(), source.stops.clone()))
                .collect(),
        })
        .map_err(io::Error::other)?;
        let parts = wire::parts(&whole);
        let mut skipped = 0;
        for (part, text) in parts.iter().enumerate() {
            let request = json!({"do": "points", "part": part, "parts": parts.len(), "text": text});
            let reply = self.ask(request)?;
            skipped = reply.get("skipped").and_then(Value::as_u64).unwrap_or(0) as usize;
        }
        Ok(skipped)
    }

    /// Go on from a stop, or from [`Run::Paused`] with None. False when the
    /// game is not there any more.
    pub fn resume(&mut self, stop: Option<u64>, how: Resume) -> io::Result<bool> {
        let (name, _) = HOW
            .iter()
            .find(|(_, known)| *known == how)
            .expect("every step has a name");
        let mut request = json!({"do": "resume", "how": name});
        if let Some(stop) = stop {
            request["stop"] = json!(stop.to_string());
        }
        let reply = self.ask(request)?;
        Ok(reply.get("resumed").and_then(Value::as_bool) == Some(true))
    }

    /// Let the game go on without the debugger.
    pub fn detach(mut self) {
        // A game that does not answer notices the closed connection.
        let _ = self.ask(json!({"do": "detach"}));
    }
}

/// Running Development Builds whose link is open; see
/// [`profile_link::list`].
pub use profile_link::list;

#[cfg(test)]
#[path = "debug_link_tests.rs"]
mod tests;
