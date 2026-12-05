//! The built game's log file: a small writer the player owns.
//!
//! One plain UTF-8 line per entry, `<seconds since start>s <LEVEL> <text>`.
//! The file starts with the start-up facts. When it would grow past
//! [`MAX_BYTES`] it is written again as the facts, one line saying how many
//! lines were left out, and the most recent lines, so it stays bounded and
//! keeps both ends of a run. The previous run's file is kept as
//! [`OLDER_FILE_NAME`]; older runs are replaced.
//!
//! Warnings and errors are flushed at once, other lines at most
//! [`FLUSH_INTERVAL`] later, and everything at exit. A panic writes its
//! message and location before the usual terminal report. The log never
//! stops the game: if the folder or the disk cannot be written, one message
//! says so on the terminal and the game carries on with the terminal only.
//! The terminal output is unchanged; the log is a copy.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const FILE_NAME: &str = "player.log";
pub const OLDER_FILE_NAME: &str = "player.old.log";
/// The most the file holds.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Lines unflushed for longer than this are flushed with the next tick.
pub const FLUSH_INTERVAL: Duration = Duration::from_secs(1);
/// A longer entry is cut, on a character boundary.
pub const MAX_LINE_BYTES: usize = 4096;
/// The start-up facts never take more than this.
const MAX_FACT_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARN",
            Self::Error => "ERROR",
        }
    }
}

pub struct LogFile {
    path: PathBuf,
    file: BufWriter<File>,
    start: Instant,
    max_bytes: usize,
    /// The start-up facts, written first again after a trim.
    facts: String,
    /// The most recent lines, at most half the bound in all.
    recent: VecDeque<String>,
    recent_bytes: usize,
    /// Bytes in the file.
    written: usize,
    /// Lines other than facts written this run.
    lines: u64,
    unflushed_since: Option<Instant>,
}

impl LogFile {
    /// Opens `folder/player.log`, keeping the previous one as
    /// `player.old.log`.
    pub fn open(folder: &Path) -> io::Result<Self> {
        Self::open_bounded(folder, MAX_BYTES)
    }

    fn open_bounded(folder: &Path, max_bytes: usize) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let path = folder.join(FILE_NAME);
        if path.exists() {
            let older = folder.join(OLDER_FILE_NAME);
            // Windows does not rename over a file.
            match fs::remove_file(&older) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            fs::rename(&path, &older)?;
        }
        Ok(Self {
            file: BufWriter::new(File::create(&path)?),
            path,
            start: Instant::now(),
            max_bytes,
            facts: String::new(),
            recent: VecDeque::new(),
            recent_bytes: 0,
            written: 0,
            lines: 0,
            unflushed_since: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn format(&self, level: Level, text: &str) -> String {
        let mut text = text.trim_end();
        if text.len() > MAX_LINE_BYTES {
            text = &text[..text.floor_char_boundary(MAX_LINE_BYTES)];
        }
        // One line per entry: a multi-line message keeps its lines with " | ".
        let text = text.replace("\r\n", " | ").replace(['\n', '\r'], " | ");
        format!(
            "{:.3}s {} {text}\n",
            self.start.elapsed().as_secs_f64(),
            level.label()
        )
    }

    /// A start-up fact, such as the game's name, kept at the top of the file.
    pub fn fact(&mut self, name: &str, value: &str) -> io::Result<()> {
        let line = self.format(Level::Info, &format!("{name}: {value}"));
        if self.facts.len() + line.len() <= MAX_FACT_BYTES {
            self.facts.push_str(&line);
        }
        self.append(line, true, false)
    }

    pub fn line(&mut self, level: Level, text: &str) -> io::Result<()> {
        let line = self.format(level, text);
        self.append(line, level != Level::Info, true)
    }

    fn append(&mut self, line: String, flush: bool, recent: bool) -> io::Result<()> {
        if self.written + line.len() > self.max_bytes {
            self.trim(line.len())?;
        }
        self.file.write_all(line.as_bytes())?;
        self.written += line.len();
        if recent {
            self.lines += 1;
            self.recent_bytes += line.len();
            self.recent.push_back(line);
            while self.recent_bytes > self.max_bytes / 2 {
                let Some(old) = self.recent.pop_front() else {
                    break;
                };
                self.recent_bytes -= old.len();
            }
        }
        if flush {
            self.flush()
        } else {
            self.unflushed_since.get_or_insert_with(Instant::now);
            Ok(())
        }
    }

    /// Writes the file again as the facts, a note, and the recent lines that
    /// leave room for `incoming` bytes.
    fn trim(&mut self, incoming: usize) -> io::Result<()> {
        let budget = self.max_bytes / 2;
        while self.recent_bytes + incoming > budget {
            let Some(old) = self.recent.pop_front() else {
                break;
            };
            self.recent_bytes -= old.len();
        }
        let note = self.format(
            Level::Info,
            &format!(
                "{} earlier lines were left out to keep this file under {} KiB.",
                self.lines - self.recent.len() as u64,
                self.max_bytes / 1024
            ),
        );
        self.file.flush()?;
        let file = self.file.get_mut();
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        self.written = 0;
        for part in std::iter::once(&self.facts)
            .chain(std::iter::once(&note))
            .chain(self.recent.iter())
        {
            self.file.write_all(part.as_bytes())?;
            self.written += part.len();
        }
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.unflushed_since = None;
        self.file.flush()
    }

    /// Flushes lines that have waited [`FLUSH_INTERVAL`].
    pub fn flush_due(&mut self) -> io::Result<()> {
        match self.unflushed_since {
            Some(since) if since.elapsed() >= FLUSH_INTERVAL => self.flush(),
            _ => Ok(()),
        }
    }

    /// The panic's message and place, written without building a string.
    fn panic(&mut self, info: &std::panic::PanicHookInfo<'_>) -> io::Result<()> {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("(no message)");
        write!(
            self.file,
            "{:.3}s ERROR The game stopped: {message}",
            self.start.elapsed().as_secs_f64()
        )?;
        if let Some(location) = info.location() {
            write!(self.file, " ({}:{})", location.file(), location.line())?;
        }
        self.file.write_all(b"\n")?;
        self.flush()
    }
}

/// The running game's log, if it could be opened.
static LOG: Mutex<Option<LogFile>> = Mutex::new(None);

fn log() -> MutexGuard<'static, Option<LogFile>> {
    LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Says once why the log stopped and turns it off.
fn give_up(log: &mut Option<LogFile>, error: &io::Error) {
    if let Some(file) = log.take() {
        eprintln!(
            "[Log] Cannot write {}: {error}. Messages go to the terminal only.",
            file.path.display()
        );
    }
}

/// Opens the log in `folder` and returns its path, or says once on the
/// terminal why there is none.
pub fn start(folder: Option<&Path>) -> Option<PathBuf> {
    let Some(folder) = folder else {
        eprintln!(
            "[Log] No per-user application data folder is available. \
             Messages go to the terminal only."
        );
        return None;
    };
    match LogFile::open(folder) {
        Ok(file) => {
            let path = file.path().to_owned();
            *log() = Some(file);
            Some(path)
        }
        Err(error) => {
            eprintln!(
                "[Log] Cannot write {}: {error}. Messages go to the terminal only.",
                folder.join(FILE_NAME).display()
            );
            None
        }
    }
}

fn with_log(write: impl FnOnce(&mut LogFile) -> io::Result<()>) {
    let mut log = log();
    if let Some(file) = log.as_mut() {
        if let Err(error) = write(file) {
            give_up(&mut log, &error);
        }
    }
}

pub fn fact(name: &str, value: &str) {
    with_log(|file| file.fact(name, value));
}

pub fn line(level: Level, text: &str) {
    with_log(|file| file.line(level, text));
}

pub fn flush_due() {
    with_log(LogFile::flush_due);
}

pub fn flush() {
    with_log(LogFile::flush);
}

/// Writes a panic's message to the log, then reports it as before.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A panic while the log is held skips the file rather than waiting.
        let mut log = match LOG.try_lock() {
            Ok(log) => Some(log),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        if let Some(file) = log.as_deref_mut().and_then(Option::as_mut) {
            let _ = file.panic(info);
        }
        drop(log);
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The text after the time and level.
    fn text(line: &str) -> &str {
        line.splitn(3, ' ').nth(2).unwrap()
    }

    #[test]
    fn lines_are_written_in_order_with_time_and_level() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Game").join("logs");
        let mut log = LogFile::open(&folder).unwrap();
        log.fact("Game", "Debug Draw").unwrap();
        log.line(Level::Info, "[Script][probe] one").unwrap();
        log.line(Level::Warning, "[Script][probe] two").unwrap();
        log.line(Level::Error, "first\nsecond").unwrap();
        // A warning is on disk at once, before any flush or exit.
        let lines = read(&folder.join(FILE_NAME));
        assert_eq!(lines.len(), 4);
        for line in &lines {
            let (time, rest) = line.split_once("s ").unwrap();
            assert!(time.parse::<f64>().unwrap() >= 0.0, "{line}");
            assert!(["INFO ", "WARN ", "ERROR "]
                .iter()
                .any(|l| rest.starts_with(l)));
        }
        assert_eq!(
            lines.iter().map(|line| text(line)).collect::<Vec<_>>(),
            [
                "Game: Debug Draw",
                "[Script][probe] one",
                "[Script][probe] two",
                "first | second"
            ]
        );
        assert!(lines[2].contains(" WARN ") && lines[3].contains(" ERROR "));
    }

    #[test]
    fn info_lines_wait_for_the_interval_and_warnings_do_not() {
        let temp = tempfile::tempdir().unwrap();
        let mut log = LogFile::open(temp.path()).unwrap();
        log.line(Level::Info, "quiet").unwrap();
        log.flush_due().unwrap();
        assert_eq!(fs::read_to_string(log.path()).unwrap(), "");
        log.unflushed_since = Some(Instant::now() - FLUSH_INTERVAL);
        log.flush_due().unwrap();
        assert_eq!(read(log.path()).len(), 1);
    }

    #[test]
    fn the_file_stays_bounded_and_keeps_the_facts_and_the_latest_lines() {
        let temp = tempfile::tempdir().unwrap();
        let mut log = LogFile::open_bounded(temp.path(), 4096).unwrap();
        log.fact("Game", "Bounded").unwrap();
        log.fact("Graphics adapter", "Test").unwrap();
        for index in 0..2000 {
            log.line(Level::Info, &format!("line {index}")).unwrap();
            assert!(log.written <= 4096);
        }
        log.flush().unwrap();
        let bytes = fs::metadata(log.path()).unwrap().len();
        assert!(bytes <= 4096, "{bytes}");
        let lines = read(log.path());
        assert_eq!(text(&lines[0]), "Game: Bounded");
        assert_eq!(text(&lines[1]), "Graphics adapter: Test");
        let note = text(&lines[2]);
        assert!(
            note.ends_with("earlier lines were left out to keep this file under 4 KiB."),
            "{note}"
        );
        assert_eq!(text(lines.last().unwrap()), "line 1999");
        // The kept lines run in order up to the last one.
        let numbers: Vec<u32> = lines[3..]
            .iter()
            .map(|line| text(line)["line ".len()..].parse().unwrap())
            .collect();
        assert!(numbers.windows(2).all(|pair| pair[1] == pair[0] + 1));
        let left_out: u64 = note.split(' ').next().unwrap().parse().unwrap();
        assert_eq!(left_out + numbers.len() as u64, 2000);
    }

    #[test]
    fn one_older_file_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        for run in 1..=3 {
            let mut log = LogFile::open(temp.path()).unwrap();
            log.line(Level::Warning, &format!("run {run}")).unwrap();
        }
        let mut names: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [FILE_NAME, OLDER_FILE_NAME]);
        assert_eq!(text(&read(&temp.path().join(FILE_NAME))[0]), "run 3");
        assert_eq!(text(&read(&temp.path().join(OLDER_FILE_NAME))[0]), "run 2");
    }

    #[test]
    fn long_lines_are_cut_on_a_character_boundary() {
        let temp = tempfile::tempdir().unwrap();
        let mut log = LogFile::open(temp.path()).unwrap();
        log.line(Level::Warning, &"é".repeat(MAX_LINE_BYTES))
            .unwrap();
        let line = &read(log.path())[0];
        assert_eq!(text(line).len(), MAX_LINE_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn an_unwritable_folder_falls_back_without_failing() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("locked");
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        // A folder that cannot be written, and one below a file.
        assert!(LogFile::open(&folder.join("logs")).is_err());
        assert!(LogFile::open(&folder).is_err());
        let file = temp.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(LogFile::open(&file.join("logs")).is_err());
        // The game's calls carry on without a log.
        let mut none = None;
        give_up(&mut none, &io::Error::other("full"));
        assert!(none.is_none());
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_failed_write_turns_the_log_off_once() {
        let temp = tempfile::tempdir().unwrap();
        let mut log = Some(LogFile::open(temp.path()).unwrap());
        give_up(&mut log, &io::Error::other("No space left on device"));
        assert!(log.is_none());
        // Later calls do nothing.
        give_up(&mut log, &io::Error::other("again"));
    }

    #[test]
    fn a_panic_leaves_its_message() {
        let temp = tempfile::tempdir().unwrap();
        let path = start(Some(temp.path())).unwrap();
        line(Level::Info, "before");
        install_panic_hook();
        let result = std::panic::catch_unwind(|| panic!("the bridge has no floor"));
        assert!(result.is_err());
        // Back to the test harness's own report for any other test.
        let _ = std::panic::take_hook();
        *log() = None;
        // Other tests may log meanwhile; this test's lines are in order.
        let lines = read(&path);
        let before = lines.iter().position(|line| text(line) == "before");
        let stopped = lines.iter().position(|line| {
            text(line).starts_with(
                "The game stopped: the bridge has no floor (crates/rot-player/src/log_file.rs:",
            )
        });
        assert!(before.is_some() && stopped > before, "{lines:?}");
    }
}
