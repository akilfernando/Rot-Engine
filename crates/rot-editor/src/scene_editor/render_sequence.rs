//! Render Sequence's work: cook the saved project as Play's extra players
//! do, then start the `rot-player` beside the editor to save a Timeline as
//! pictures and sound. The game runs in that process, so the editor stays
//! usable and a game that fails cannot take it along. The process says how
//! far it is, one line of JSON at a time, and ends itself, with whole files,
//! on a line `stop` or when the editor is gone.
use super::component_build::play_players::PlayCook;
use crate::strings::Text;
use eframe::egui;
use rot_app::sequence::{PictureRate, SequenceEvent};
use rot_assets::picture_sequence::picture_file;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Inside the project, beside the extra players' own copy: Play may cook
/// that one again while a run reads this one.
pub(super) const FOLDER: &str = ".rot-cache/render-sequence";
/// How long a stopped run may take to finish its files before it is ended.
const STOP_TIME: Duration = Duration::from_secs(20);
/// The newest picture is shown at most this often.
const PICTURE_EVERY: Duration = Duration::from_millis(1000);
/// The longer side of the shown picture, in pixels.
const PICTURE_SIDE: u32 = 640;

/// What the window asks for.
#[derive(Clone, Debug)]
pub(super) struct Request {
    pub(super) timeline: String,
    pub(super) folder: PathBuf,
    pub(super) size: [u32; 2],
    pub(super) rate: String,
    pub(super) samples: u32,
    /// None renders the whole Timeline.
    pub(super) range: Option<[f32; 2]>,
    pub(super) show_ui: bool,
    pub(super) replace: bool,
}

/// How a run ended, for its last line in the window.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Finished {
    pub(super) pictures: u64,
    pub(super) note: Option<String>,
    pub(super) error: Option<String>,
}

enum Message {
    Event(SequenceEvent),
    Picture(u64, egui::ColorImage),
    /// The process is gone; none of its own words if it never said them.
    Over(Option<String>),
}

/// The process, for the thread that reads it and the editor that stops it.
#[derive(Default)]
struct Process {
    cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
    input: Mutex<Option<ChildStdin>>,
}

impl Process {
    fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        value.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Ask the run to stop. A closed input does the same, so an editor that
    /// goes away leaves whole files too.
    fn stop(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(mut input) = Self::lock(&self.input).take() {
            let _ = writeln!(input, "stop");
        }
    }
}

/// One run, from the cook to its last file.
pub(super) struct Job {
    messages: mpsc::Receiver<Message>,
    process: Arc<Process>,
    /// Pictures the run expects, once it has started.
    pub(super) total: Option<u64>,
    pub(super) done: u64,
    began: Option<Instant>,
    stopping: Option<Instant>,
    pub(super) picture: Option<(u64, egui::ColorImage)>,
    ended: Option<Finished>,
}

/// The command that renders `request` from a cooked game.
pub(super) fn command(player: &Path, descriptor: &Path, request: &Request) -> Command {
    let mut command = Command::new(player);
    command
        .arg("--creation")
        .arg(descriptor)
        .arg("--render-sequence")
        .arg(&request.timeline)
        .arg("--output")
        .arg(&request.folder)
        .arg("--size")
        .arg(format!("{}x{}", request.size[0], request.size[1]))
        .arg("--rate")
        .arg(&request.rate)
        .arg("--samples")
        .arg(request.samples.to_string())
        .arg("--progress");
    if let Some([from, to]) = request.range {
        command
            .arg("--from")
            .arg(from.to_string())
            .arg("--to")
            .arg(to.to_string());
    }
    if !request.show_ui {
        command.arg("--no-ui");
    }
    if request.replace {
        command.arg("--overwrite");
    }
    command.current_dir(descriptor.parent().unwrap_or(Path::new(".")));
    command
}

impl Job {
    /// Start a run. The cook, and everything that waits for the process,
    /// is on a thread of its own.
    pub(super) fn start(
        cook: PlayCook,
        player: PathBuf,
        request: Request,
        repaint: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let folder = request.folder.clone();
        Self::run(folder, repaint, move |cancelled| {
            let cooked = cook.run(cancelled)?;
            // Script logs and errors, for a run that ends without a word.
            let beside = cooked.descriptor.parent().and_then(Path::parent);
            let log = beside.unwrap_or(Path::new(".")).join("render.log");
            Ok((command(&player, &cooked.descriptor, &request), log))
        })
    }

    /// Start the process `prepare` gives, and follow it.
    fn run(
        folder: PathBuf,
        repaint: impl Fn() + Send + 'static,
        prepare: impl FnOnce(&AtomicBool) -> Result<(Command, PathBuf), String> + Send + 'static,
    ) -> Result<Self, String> {
        let process = Arc::new(Process::default());
        let (send, messages) = mpsc::channel();
        let shared = Arc::clone(&process);
        std::thread::Builder::new()
            .name("rot-render-sequence".into())
            .spawn(move || {
                let tell = |message| {
                    let _ = send.send(message);
                    repaint();
                };
                let over = prepare(&shared.cancelled)
                    .and_then(|(command, log)| watch(command, &log, &folder, &shared, &tell));
                tell(Message::Over(over.err()));
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            messages,
            process,
            total: None,
            done: 0,
            began: None,
            stopping: None,
            picture: None,
            ended: None,
        })
    }

    /// Read what the run said since the last frame. Its end, once it is over.
    pub(super) fn poll(&mut self) -> Option<Finished> {
        loop {
            match self.messages.try_recv() {
                Ok(Message::Event(SequenceEvent::Started { pictures, .. })) => {
                    self.total = Some(pictures);
                    self.began = Some(Instant::now());
                }
                Ok(Message::Event(SequenceEvent::Picture { index })) => self.done = index + 1,
                Ok(Message::Event(SequenceEvent::Ended {
                    pictures,
                    note,
                    error,
                })) => {
                    self.done = pictures;
                    self.ended = Some(Finished {
                        pictures,
                        note,
                        error,
                    });
                }
                Ok(Message::Picture(index, image)) => self.picture = Some((index, image)),
                Ok(Message::Over(error)) => {
                    return Some(self.ended.take().unwrap_or_else(|| Finished {
                        pictures: self.done,
                        note: None,
                        error: Some(
                            error.unwrap_or_else(|| Text::RenderSequenceLost.plain().to_owned()),
                        ),
                    }));
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Some(Finished {
                        pictures: self.done,
                        note: None,
                        error: Some(Text::RenderSequenceLost.plain().to_owned()),
                    })
                }
            }
        }
        if self
            .stopping
            .is_some_and(|stopping| stopping.elapsed() > STOP_TIME)
        {
            if let Some(child) = Process::lock(&self.process.child).as_mut() {
                let _ = child.kill();
            }
        }
        None
    }

    pub(super) fn stop(&mut self) {
        self.stopping.get_or_insert_with(Instant::now);
        self.process.stop();
    }

    pub(super) fn stopping(&self) -> bool {
        self.stopping.is_some()
    }

    /// Seconds until the last picture, from how long those so far took.
    pub(super) fn seconds_left(&self) -> Option<f64> {
        let (total, began) = (self.total?, self.began?);
        if self.done < 2 {
            return None;
        }
        let each = began.elapsed().as_secs_f64() / self.done as f64;
        Some(each * total.saturating_sub(self.done) as f64)
    }

    /// The share of the run that is done.
    pub(super) fn fraction(&self) -> f32 {
        self.total
            .filter(|total| *total > 0)
            .map_or(0.0, |total| (self.done as f32 / total as f32).min(1.0))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.process.stop();
    }
}

/// Start the process and pass on its progress until it is gone.
fn watch(
    mut command: Command,
    log: &Path,
    folder: &Path,
    process: &Process,
    tell: &dyn Fn(Message),
) -> Result<(), String> {
    let errors = std::fs::File::create(log).map_or_else(|_| Stdio::null(), Stdio::from);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(errors)
        .spawn()
        .map_err(|error| format!("{}: {error}", command.get_program().to_string_lossy()))?;
    let output = child.stdout.take().expect("piped");
    *Process::lock(&process.input) = child.stdin.take();
    *Process::lock(&process.child) = Some(child);
    if process.cancelled.load(Ordering::Relaxed) {
        process.stop();
    }
    let mut shown: Option<Instant> = None;
    for line in BufReader::new(output).lines() {
        let Ok(line) = line else { break };
        let Ok(event) = serde_json::from_str::<SequenceEvent>(&line) else {
            continue;
        };
        let newest = match event {
            SequenceEvent::Picture { index } => Some(index),
            _ => None,
        };
        tell(Message::Event(event));
        if let Some(index) = newest {
            if shown.is_none_or(|shown| shown.elapsed() >= PICTURE_EVERY) {
                if let Some(image) = thumbnail(&folder.join(picture_file(index))) {
                    tell(Message::Picture(index, image));
                }
                shown = Some(Instant::now());
            }
        }
    }
    // The output is closed: the process is ending. Poll, so that Cancel can
    // still end one that does not.
    let status = loop {
        let mut child = Process::lock(&process.child);
        match child.as_mut().expect("set above").try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => return Err(error.to_string()),
        }
        drop(child);
        std::thread::sleep(Duration::from_millis(20));
    };
    if status.success() {
        return Ok(());
    }
    let last = std::fs::read_to_string(log).ok().and_then(|text| {
        // The player marks its reason; a crash leaves only its last line.
        let reason = (text.lines().rev())
            .find_map(|line| line.strip_prefix("Rot Engine player: "))
            .or_else(|| text.lines().rfind(|line| !line.trim().is_empty()))?;
        Some(reason.trim().to_owned())
    });
    Err(last.unwrap_or_else(|| Text::RenderSequenceLost.plain().to_owned()))
}

/// A picture of the run, small enough for the window.
fn thumbnail(path: &Path) -> Option<egui::ColorImage> {
    let file = BufReader::new(std::fs::File::open(path).ok()?);
    let mut reader = png::Decoder::new(file).read_info().ok()?;
    let mut bytes = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut bytes).ok()?;
    if info.color_type != png::ColorType::Rgb || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let (width, height) = (info.width as usize, info.height as usize);
    let step = (info.width.max(info.height)).div_ceil(PICTURE_SIDE).max(1) as usize;
    let size = [width / step, height / step];
    if size.contains(&0) {
        return None;
    }
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        for x in 0..size[0] {
            // The average of the pixels one shown pixel covers.
            let mut sum = [0usize; 3];
            for row in 0..step {
                let start = ((y * step + row) * width + x * step) * 3;
                for pixel in bytes[start..start + step * 3].as_chunks::<3>().0.iter() {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += usize::from(*value);
                    }
                }
            }
            let [red, green, blue] = sum.map(|sum| (sum / (step * step)) as u8);
            pixels.push(egui::Color32::from_rgb(red, green, blue));
        }
    }
    Some(egui::ColorImage::new(size, pixels))
}

/// Whether FFmpeg is on this computer. It is looked for, never run.
pub(super) fn has_ffmpeg() -> bool {
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|folder| folder.join(&name).is_file())
    })
}

/// How to join a run's files, as the window shows it.
pub(super) fn join_command(folder: &Path, rate: &str) -> String {
    let rate: PictureRate = rate.parse().unwrap_or_default();
    rot_app::sequence::join_command(folder, rate)
}

#[cfg(test)]
#[path = "render_sequence_tests.rs"]
mod tests;
