//! A Development Build's live Profiler link.
//!
//! While its Profiler is on, a Development Build listens on a same-user local
//! endpoint (a Unix socket, or a named pipe on Windows) and writes a locator
//! naming the game, its process and the endpoint in `logs/profiler/`. The
//! editor's Profiler finds the locator, connects and asks for frames, which
//! arrive in the capture's own frame form ([`crate::profile_capture`]).
//!
//! The frame thread only hands finished frames to a bounded queue. A thread
//! of the link's own answers the readers; a reader that falls behind loses
//! its oldest frames, never the game's time.
//!
//! A reader may also send a typed command line for the game's
//! `host.commands`. The link only queues it, at most [`MAX_COMMANDS`] at a
//! time; the game takes the lines between frames and runs them at the start
//! of its next tick, then the link sends back what those ticks logged. One
//! reader may hold the script debugger ([`crate::debug_link`]). A build that
//! is not a Development Build opens no link at all.

use crate::debug_link::Port;
use crate::profile_capture;
use rot_render::profiler::Frame;
/// The frame recorder a host keeps while profiling, for hosts without
/// `rot_render` of their own.
pub use rot_render::profiler::Recorder;
use rot_support::connection::{self, Framing, Stream};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, PoisonError,
    },
    thread,
    time::Instant,
};

/// The link's message format and the version a reader must know.
pub const FORMAT: &str = "rot-profile-link";
pub const VERSION: u64 = 1;
/// Frames a reader may fall behind by before its oldest are dropped.
pub const QUEUE: usize = rot_render::profiler::CAPACITY;
/// The folder in the game's logs folder that holds the locator.
pub const FOLDER: &str = "profiler";
/// Readers one game serves at once; more are refused.
const MAX_READERS: usize = 4;
/// A reply stops adding frames past this size, under the pipe's buffer.
const BATCH_BYTES: usize = 12 * 1024;
const LOCATOR_BYTES: u64 = 4096;
/// Typed lines waiting for the game to take them; more are refused.
pub const MAX_COMMANDS: usize = 16;
/// Reply lines a reader may fall behind by; older ones are dropped.
const MAX_MESSAGES: usize = 64;

/// What a locator file says. Public identity only: the endpoint itself
/// admits only the same user.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Locator {
    format: String,
    version: u64,
    game: String,
    pid: u32,
    /// The process's start time, which tells a reused process ID apart.
    started: String,
    /// When the link opened, in milliseconds since 1970.
    opened_ms: u64,
    /// The socket's file name beside the locator, or the pipe's name.
    endpoint: String,
}

#[cfg(unix)]
type Listener = std::os::unix::net::UnixListener;
#[cfg(windows)]
type Listener = connection::Listener;

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    queue: Mutex<Queue>,
    readers: AtomicUsize,
    /// Typed lines readers sent, oldest first.
    commands: Mutex<VecDeque<String>>,
    /// What the game logged for typed lines, for every reader.
    messages: Mutex<Vec<String>>,
}

#[derive(Default)]
struct Queue {
    frames: VecDeque<Frame>,
    dropped: u64,
}

/// The game's end of the link, open while the Profiler is on. Dropping it
/// stops the link's thread and removes the locator.
pub struct Link {
    shared: Arc<Shared>,
    thread: Option<thread::JoinHandle<()>>,
    locator: PathBuf,
    #[cfg(unix)]
    socket: PathBuf,
    /// The last frame handed to the queue.
    sent: Option<u64>,
}

impl Link {
    /// Listen for the editor and write the locator in `logs/profiler/`.
    pub fn open(logs: &Path, game: &str, adapter: Option<&str>) -> io::Result<Self> {
        Self::open_with(logs, game, adapter, None)
    }

    /// [`Self::open`], offering the script debugger too.
    pub fn open_with(
        logs: &Path,
        game: &str,
        adapter: Option<&str>,
        debugger: Option<Arc<Port>>,
    ) -> io::Result<Self> {
        let folder = logs.join(FOLDER);
        fs::create_dir_all(logs)?;
        #[cfg(unix)]
        rot_support::platform::ipc::create_private_dir(&folder)?;
        #[cfg(not(unix))]
        fs::create_dir_all(&folder)?;
        let pid = std::process::id();
        let started = rot_support::discovery::process_start(pid)
            .ok_or_else(|| io::Error::other("this process's start time is unknown"))?;
        let locator = folder.join(format!("{pid}.json"));
        // Files under this process ID belong to an exited game that had it.
        let _ = fs::remove_file(&locator);
        #[cfg(unix)]
        let (listener, endpoint, socket) = {
            use std::os::unix::fs::PermissionsExt;
            let name = format!("{pid}.sock");
            let socket = folder.join(&name);
            let _ = fs::remove_file(&socket);
            let listener = connection::bind_socket(&socket)?;
            let ready = fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))
                .and_then(|()| listener.set_nonblocking(true));
            if let Err(error) = ready {
                let _ = fs::remove_file(&socket);
                return Err(error);
            }
            (listener, name, socket)
        };
        #[cfg(windows)]
        let (listener, endpoint) = {
            let name = format!("profiler-{}", connection::unpredictable()?);
            (connection::Listener::bind(&name)?, name)
        };
        let record = Locator {
            format: FORMAT.into(),
            version: VERSION,
            game: game.into(),
            pid,
            started,
            opened_ms: now_ms(),
            endpoint,
        };
        let shared = Arc::new(Shared::default());
        let mut link = Self {
            shared: shared.clone(),
            thread: None,
            locator,
            #[cfg(unix)]
            socket,
            sent: None,
        };
        write_locator(&link.locator, &record)?;
        let hello = json!({
            "format": FORMAT, "version": VERSION, "game": game, "adapter": adapter,
            "frames": profile_capture::FORMAT, "frames_version": profile_capture::VERSION,
            "commands": true, "debugger": debugger.is_some(),
        });
        link.thread = Some(
            thread::Builder::new()
                .name("rot-profiler-link".into())
                .spawn(move || serve(listener, &shared, &hello, debugger.as_deref()))?,
        );
        Ok(link)
    }

    /// The locator file this link wrote.
    pub fn locator(&self) -> &Path {
        &self.locator
    }

    /// Readers attached now.
    pub fn readers(&self) -> usize {
        self.shared.readers.load(Ordering::Acquire)
    }

    /// The typed lines readers sent since the last call, oldest first.
    pub fn take_commands(&self) -> Vec<String> {
        let mut commands = self
            .shared
            .commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        commands.drain(..).collect()
    }

    /// Send `lines`, what the game logged for typed commands, to readers.
    pub fn post_messages(&self, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        let mut messages = self
            .shared
            .messages
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        messages.extend(lines);
        let over = messages.len().saturating_sub(MAX_MESSAGES);
        messages.drain(..over);
    }

    /// Hand the recorder's finished frames to the queue, oldest first. A
    /// frame waits while its GPU time is still being read back. Never waits
    /// on a reader: past [`QUEUE`] frames the oldest are dropped.
    pub fn offer(&mut self, recorder: &Recorder) {
        let frames = &recorder.frames;
        let start = self
            .sent
            .map_or(0, |sent| frames.partition_point(|frame| frame.id <= sent));
        let mut ready = Vec::new();
        for frame in frames.range(start..) {
            if recorder.gpu_pending.iter().any(|(id, _)| *id == frame.id) {
                break;
            }
            ready.push(frame.clone());
        }
        let Some(last) = ready.last() else {
            return;
        };
        self.sent = Some(last.id);
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for frame in ready {
            if queue.frames.len() == QUEUE {
                queue.frames.pop_front();
                queue.dropped += 1;
            }
            queue.frames.push_back(frame);
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.locator);
        #[cfg(unix)]
        let _ = fs::remove_file(&self.socket);
    }
}

/// The end of a Development Build's profiled frame, after its ticks and UI
/// work: the ticks' systems and Lua rows, Process Resident, then the link.
pub fn end_frame<A: crate::Application>(
    recorder: &mut Recorder,
    app: &mut A,
    id: u64,
    link: Option<&mut Link>,
) {
    if let Some(reports) = app.take_script_reports() {
        let time = reports.iter().map(|(_, report)| report.totals.time).sum();
        recorder.add_lua(time);
        let labels: Vec<Vec<String>> = reports
            .iter()
            .map(|(_, report)| {
                let label = |row: &rot_behavior::script_profile::Row| {
                    app.script_path(&row.source_id)
                        .unwrap_or_else(|| profile_capture::script_label(row).to_owned())
                };
                report.rows.iter().map(label).collect()
            })
            .collect();
        let cpu = profile_capture::cpu_frame_labelled(
            reports
                .iter()
                .zip(&labels)
                .map(|((tick, report), labels)| (Some(*tick), report, labels.as_slice())),
        );
        if let Some(cpu) = cpu {
            recorder.set_cpu(Arc::new(cpu));
        }
    }
    recorder.arm(id, crate::resident_bytes);
    if let Some(link) = link {
        link.post_messages(app.take_command_output());
        link.offer(recorder);
    }
}

/// Before a Development Build's ticks: hand the lines readers typed to the
/// game, and tell them of any it refused.
pub fn take_commands<A: crate::Application>(app: &mut A, link: &Link) {
    let refused: Vec<String> = link
        .take_commands()
        .into_iter()
        .filter_map(|line| {
            let shown = line.clone();
            app.type_command(line)
                .err()
                .map(|problem| format!("{shown}: {problem}"))
        })
        .collect();
    link.post_messages(refused);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

fn write_locator(path: &Path, locator: &Locator) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let written = serde_json::to_vec(locator)
        .map_err(io::Error::other)
        .and_then(|bytes| file.write_all(&bytes));
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

/// Read a locator; on Unix it must be a private file of this user.
fn read_locator(path: &Path) -> io::Result<Locator> {
    let link = fs::symlink_metadata(path)?;
    if !link.is_file() || link.len() > LOCATOR_BYTES {
        return Err(io::Error::other("not a locator"));
    }
    let file = fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        if (meta.dev(), meta.ino()) != (link.dev(), link.ino())
            || meta.mode() & 0o777 != 0o600
            || meta.uid() != rot_support::platform::ipc::current_uid()
        {
            return Err(io::Error::other("not a private locator"));
        }
    }
    let mut bytes = Vec::new();
    file.take(LOCATOR_BYTES + 1).read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn accept(listener: &Listener) -> io::Result<Option<Stream>> {
    #[cfg(unix)]
    return match listener.accept() {
        Ok((stream, _)) => Ok(Some(stream)),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    };
    #[cfg(windows)]
    listener.try_accept()
}

/// One attached reader and the frames it has not been sent yet.
struct Peer {
    /// Tells the readers of this link apart.
    id: u64,
    stream: Stream,
    framing: Framing,
    queue: VecDeque<Frame>,
    dropped: u64,
    /// The last frame it was given on attaching. Those recent frames make
    /// room for new ones without counting as dropped.
    backfill: Option<u64>,
    /// Typed command replies not sent yet.
    messages: VecDeque<String>,
}

fn push_bounded(
    queue: &mut VecDeque<Frame>,
    frames: &[Frame],
    dropped: &mut u64,
    backfill: Option<u64>,
) {
    for frame in frames {
        if queue.len() == QUEUE {
            let old = queue.pop_front();
            if old.is_some_and(|old| backfill.is_none_or(|last| old.id > last)) {
                *dropped += 1;
            }
        }
        queue.push_back(frame.clone());
    }
}

/// The link's thread: admit readers of this user, move frames from the
/// frame thread's queue to each reader's, and answer each request with a
/// batch. Every wait is bounded by the local connection's poll interval.
fn serve(listener: Listener, shared: &Shared, hello: &Value, debugger: Option<&Port>) {
    let mut admitted = 0;
    let mut peers: Vec<Peer> = Vec::new();
    // The latest frames, so a reader that attaches sees some at once.
    let mut recent = VecDeque::new();
    while !shared.stop.load(Ordering::Acquire) {
        if let Ok(Some(mut stream)) = accept(&listener) {
            // The endpoint admits only this user; check the peer as well.
            if peers.len() < MAX_READERS
                && connection::peer_pid(&stream).is_ok()
                && connection::send(&mut stream, hello).is_ok()
            {
                admitted += 1;
                peers.push(Peer {
                    id: admitted,
                    stream,
                    framing: Framing::default(),
                    backfill: recent.back().map(|frame: &Frame| frame.id),
                    queue: recent.clone(),
                    dropped: 0,
                    messages: VecDeque::new(),
                });
            }
        }
        let (frames, dropped) = {
            let mut queue = shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
            (
                Vec::from(std::mem::take(&mut queue.frames)),
                std::mem::take(&mut queue.dropped),
            )
        };
        let messages = std::mem::take(
            &mut *shared
                .messages
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        push_bounded(&mut recent, &frames, &mut 0, None);
        for peer in &mut peers {
            peer.dropped += dropped;
            push_bounded(&mut peer.queue, &frames, &mut peer.dropped, peer.backfill);
            peer.messages.extend(messages.iter().cloned());
            let over = peer.messages.len().saturating_sub(MAX_MESSAGES);
            peer.messages.drain(..over);
        }
        peers.retain_mut(|peer| {
            let stays = peer.answer(shared, debugger);
            if let Some(debugger) = debugger.filter(|_| !stays) {
                debugger.release(Some(peer.id));
            }
            stays
        });
        if let Some(debugger) = debugger {
            debugger.drop_silent();
        }
        shared.readers.store(peers.len(), Ordering::Release);
        if peers.is_empty() {
            thread::sleep(connection::POLL);
        }
    }
    if let Some(debugger) = debugger {
        debugger.release(None);
    }
}

impl Peer {
    /// Answer a pending request. False when the reader left or misbehaved.
    fn answer(&mut self, shared: &Shared, debugger: Option<&Port>) -> bool {
        match self.framing.poll(&mut self.stream) {
            Ok(None) => true,
            Ok(Some(request)) => match request.get("ask").and_then(Value::as_str) {
                Some("frames") => {
                    let reply = self.batch();
                    connection::send(&mut self.stream, &reply).is_ok()
                }
                Some("command") => {
                    let reply = match queue_command(shared, request.get("line")) {
                        Ok(()) => json!({"queued": true}),
                        Err(problem) => json!({"refused": problem}),
                    };
                    connection::send(&mut self.stream, &reply).is_ok()
                }
                Some("debug") => {
                    let reply = match debugger {
                        Some(debugger) => debugger.answer(self.id, &request),
                        None => json!({"refused": "This game has no script debugger."}),
                    };
                    connection::send(&mut self.stream, &reply).is_ok()
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn batch(&mut self) -> Value {
        let mut frames = Vec::new();
        let mut bytes = 0;
        while let Some(frame) = self.queue.front() {
            let value = profile_capture::frame_value(frame);
            let size = serde_json::to_vec(&value).map_or(usize::MAX, |text| text.len() + 1);
            if !frames.is_empty() && bytes + size > BATCH_BYTES {
                break;
            }
            self.queue.pop_front();
            if size > connection::LIMIT / 2 {
                // Too large for one message; counted as dropped.
                self.dropped += 1;
                continue;
            }
            bytes += size;
            frames.push(value);
        }
        let mut reply = json!({
            "frames": frames,
            "dropped": self.dropped,
            "more": !self.queue.is_empty(),
        });
        if !self.messages.is_empty() {
            reply["messages"] = self.messages.drain(..).collect();
        }
        self.dropped = 0;
        reply
    }
}

/// Queue one typed line for the game, or say why not. Only the line's text
/// travels: the game splits it into words for its own handler.
fn queue_command(shared: &Shared, line: Option<&Value>) -> Result<(), String> {
    let line = line
        .and_then(Value::as_str)
        .ok_or("A command is a line of text")?;
    if let Some(problem) = rot_scene::input::command_line_problem(line) {
        return Err(problem.into());
    }
    let mut commands = shared
        .commands
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if commands.len() >= MAX_COMMANDS {
        return Err("Too many commands are waiting; try again.".into());
    }
    commands.push_back(line.to_owned());
    Ok(())
}

/// A running Development Build with its Profiler on, read from its locator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub game: String,
    pub pid: u32,
    /// When its link opened, in milliseconds since 1970.
    pub opened_ms: u64,
    pub locator: PathBuf,
    endpoint: String,
}

impl Running {
    /// The game's logs folder, where its own captures go.
    pub fn logs_folder(&self) -> Option<&Path> {
        self.locator.parent()?.parent()
    }
}

/// Where games keep their logs: `<data>/<game>/logs`.
pub fn default_root() -> Option<PathBuf> {
    rot_support::platform::dirs::data_dir()
}

/// Running Development Builds under `root` (see [`default_root`]), newest
/// first. A locator left by a game that has exited is removed.
pub fn list(root: &Path) -> Vec<Running> {
    let mut running = Vec::new();
    let Ok(games) = fs::read_dir(root) else {
        return running;
    };
    for game in games.flatten() {
        let folder = game.path().join("logs").join(FOLDER);
        #[cfg(unix)]
        if rot_support::platform::ipc::check_private_dir_writable_only_by_owner(&folder).is_err() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(pid) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".json"))
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(locator) = read_locator(&path) else {
                continue;
            };
            if locator.pid != pid || locator.format != FORMAT || locator.version != VERSION {
                continue;
            }
            let alive = rot_support::discovery::process_start(pid).as_deref()
                == Some(locator.started.as_str());
            if !alive {
                // Remove it only if it is still the record just read.
                if read_locator(&path).is_ok_and(|current| current == locator) {
                    #[cfg(unix)]
                    let _ = fs::remove_file(path.with_extension("sock"));
                    let _ = fs::remove_file(&path);
                }
                continue;
            }
            running.push(Running {
                game: locator.game,
                pid,
                opened_ms: locator.opened_ms,
                locator: path,
                endpoint: locator.endpoint,
            });
        }
    }
    running.sort_by(|a, b| (b.opened_ms, b.pid, &b.locator).cmp(&(a.opened_ms, a.pid, &a.locator)));
    running
}

/// The first message a game sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub game: String,
    pub adapter: Option<String>,
}

/// Read the game's first message, refusing a version this reader does not know.
pub fn read_hello(value: &Value) -> Result<Hello, String> {
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a Rot Profiler link".into());
    }
    let version = value.get("version").and_then(Value::as_u64);
    if version != Some(VERSION) {
        return Err(format!(
            "link version {} is not supported",
            version.map_or_else(|| "?".to_owned(), |v| v.to_string())
        ));
    }
    if value.get("frames").and_then(Value::as_str) != Some(profile_capture::FORMAT)
        || value.get("frames_version").and_then(Value::as_u64) != Some(profile_capture::VERSION)
    {
        return Err("its frame version is not supported".into());
    }
    Ok(Hello {
        game: value
            .get("game")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        adapter: value
            .get("adapter")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// Frames received in one reply, oldest first.
#[derive(Clone, Default)]
pub struct Batch {
    pub frames: Vec<Frame>,
    /// Frames the game dropped for this reader since the last reply.
    pub dropped: u64,
    /// The game has more frames ready now.
    pub more: bool,
    /// What the game logged for typed commands since the last reply.
    pub messages: Vec<String>,
}

/// The editor's end of the link.
pub struct Reader {
    stream: Stream,
    hello: Hello,
    /// Whether the game takes typed commands; a build before them does not.
    commands: bool,
    /// Whether the game offers its script debugger.
    debugger: bool,
}

impl Reader {
    /// Connect to a running game and read its first message. Fails if
    /// another process or user answers, or the version is unknown.
    pub fn connect(running: &Running) -> io::Result<Self> {
        #[cfg(unix)]
        let mut stream = {
            if Path::new(&running.endpoint).file_name()
                != Some(std::ffi::OsStr::new(&running.endpoint))
            {
                return Err(io::Error::other("invalid endpoint"));
            }
            let folder = running
                .locator
                .parent()
                .ok_or_else(|| io::Error::other("invalid locator"))?;
            connection::connect_socket(&folder.join(&running.endpoint))?
        };
        #[cfg(windows)]
        let mut stream = connection::Stream::connect(&running.endpoint)?;
        if connection::peer_pid(&stream)? != running.pid {
            return Err(io::Error::other("another process answered"));
        }
        let value = receive(&mut stream)?;
        let hello = read_hello(&value).map_err(io::Error::other)?;
        let offers = |key: &str| value.get(key).and_then(Value::as_bool) == Some(true);
        let (commands, debugger) = (offers("commands"), offers("debugger"));
        Ok(Self {
            stream,
            hello,
            commands,
            debugger,
        })
    }

    /// Whether the game takes typed commands over this link.
    pub fn takes_commands(&self) -> bool {
        self.commands
    }

    /// Whether the game offers its script debugger over this link.
    pub fn takes_debugger(&self) -> bool {
        self.debugger
    }

    /// One question and its answer.
    pub(crate) fn request(&mut self, request: &Value) -> io::Result<Value> {
        connection::send(&mut self.stream, request)?;
        receive(&mut self.stream)
    }

    pub fn hello(&self) -> &Hello {
        &self.hello
    }

    /// Ask for the next frames. An error means the game ended or left.
    pub fn ask(&mut self) -> io::Result<Batch> {
        connection::send(&mut self.stream, &json!({"ask": "frames"}))?;
        let reply = receive(&mut self.stream)?;
        let frames = reply
            .get("frames")
            .and_then(Value::as_array)
            .ok_or_else(|| io::Error::other("a reply without frames"))?
            .iter()
            .map(profile_capture::read_frame)
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?;
        Ok(Batch {
            frames,
            dropped: reply.get("dropped").and_then(Value::as_u64).unwrap_or(0),
            more: reply.get("more").and_then(Value::as_bool).unwrap_or(false),
            messages: reply
                .get("messages")
                .and_then(Value::as_array)
                .map(|lines| {
                    lines
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Send a typed command line. The outer error means the game ended or
    /// left; the inner one is the game's refusal. A queued line runs at the
    /// game's next tick, and what it logged arrives in a later [`Batch`].
    pub fn command(&mut self, line: &str) -> io::Result<Result<(), String>> {
        if !self.commands {
            return Ok(Err("This game does not take typed commands.".into()));
        }
        connection::send(&mut self.stream, &json!({"ask": "command", "line": line}))?;
        let reply = receive(&mut self.stream)?;
        if reply.get("queued").and_then(Value::as_bool) == Some(true) {
            return Ok(Ok(()));
        }
        Ok(Err(reply
            .get("refused")
            .and_then(Value::as_str)
            .unwrap_or("The game refused the command.")
            .to_owned()))
    }
}

fn receive(stream: &mut Stream) -> io::Result<Value> {
    let mut framing = Framing::default();
    let start = Instant::now();
    while start.elapsed() < connection::DEADLINE + connection::POLL {
        if let Some(value) = framing.poll(stream)? {
            return Ok(value);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "the game did not answer",
    ))
}

/// Wait up to `limit` for `done`, checking every few milliseconds.
#[cfg(test)]
pub(crate) fn wait_for(limit: std::time::Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        thread::sleep(std::time::Duration::from_millis(5));
    }
    done()
}

#[cfg(test)]
#[path = "profile_link_tests.rs"]
mod tests;
