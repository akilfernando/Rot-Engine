//! Starting `git` (P5B-304). Arguments are passed as they are, never
//! through a shell. Nothing here asks for input, a password or an editor,
//! and nothing fetches.
use super::Failure;
use crate::platform::process_group::{Grace, ProcessGroup};
use crate::strings::Text;
use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc, Arc, Mutex,
};
use std::time::{Duration, Instant};

/// Bytes of output kept when a call names no limit of its own.
const MAX_OUTPUT: usize = 256 * 1024 * 1024;
/// Bytes of messages kept.
const MAX_MESSAGES: usize = 64 * 1024;
/// How long Git may take to put its files in order when it is stopped.
const GRACE: Grace = Grace {
    interrupt: Duration::from_secs(2),
    terminate: Duration::from_secs(1),
};
/// The same for hooks. Some put the changes that do not go in aside while
/// they check, and need time to put them back.
const HOOK_GRACE: Grace = Grace {
    interrupt: Duration::from_secs(12),
    terminate: Duration::from_secs(4),
};
/// The longest a commit takes to stop, with some time for what follows.
pub(crate) const LONGEST_STOP: Duration =
    Duration::from_secs(HOOK_GRACE.interrupt.as_secs() + HOOK_GRACE.terminate.as_secs() + 6);
/// How long to wait for the last output after Git ended. A program a hook
/// left running can hold the pipe open for ever, so a commit waits less.
const LAST_OUTPUT: Duration = Duration::from_secs(20);
const LAST_HOOK_OUTPUT: Duration = Duration::from_secs(1);

/// Settings of the calling process that point Git at another repository, or
/// change which files a name stands for. `git rev-parse --local-env-vars`
/// lists the first group.
const NOT_INHERITED: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_LITERAL_PATHSPECS",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
    "GIT_EXTERNAL_DIFF",
];

/// Turns off every hook in the hooks folder for one command, as `git help
/// config` describes under `core.hooksPath`.
pub(super) const NO_HOOKS: &str = "core.hooksPath=/dev/null";

/// How the editor starts `git`. Tests point it at an isolated configuration.
#[derive(Clone)]
pub(crate) struct Git {
    pub(super) program: OsString,
    pub(super) env: Vec<(OsString, OsString)>,
    pub(super) timeout: Duration,
    /// How long a commit may take, with the hooks it runs.
    pub(super) commit_timeout: Duration,
    /// How long its hooks may take to end when they are stopped.
    pub(super) hook_grace: Grace,
}

impl Default for Git {
    fn default() -> Self {
        Self {
            program: "git".into(),
            env: Vec::new(),
            timeout: Duration::from_secs(5),
            commit_timeout: Duration::from_secs(600),
            hook_grace: HOOK_GRACE,
        }
    }
}

/// One run of `git`.
#[derive(Default)]
pub(super) struct Call<'a> {
    pub args: &'a [&'a str],
    /// Given to Git on its standard input.
    pub input: Option<Vec<u8>>,
    /// Output past this many bytes is left out, and the result says so.
    pub limit: Option<usize>,
    pub timeout: Option<Duration>,
    /// Hooks may run: they see Git's usual language and file name rules.
    pub hooks: bool,
    /// Variables for this run alone.
    pub env: &'a [(&'a str, OsString)],
    /// Settings for this run alone, whatever their names hold.
    pub settings: &'a [(String, String)],
    /// Written here instead of returned.
    pub output: Option<File>,
}

pub(super) struct Output {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub messages: String,
    /// The output was longer than the limit.
    pub longer: bool,
}

impl Output {
    /// The first line that says what went wrong.
    pub fn problem(&self) -> String {
        let lines = || self.messages.lines().map(str::trim);
        lines()
            .find(|line| line.starts_with("fatal:") || line.starts_with("error:"))
            .or_else(|| lines().find(|line| !line.is_empty()))
            .unwrap_or_default()
            .to_owned()
    }

    pub fn failure(&self) -> Failure {
        if self.messages.contains("not a git repository") {
            Failure::NotRepository
        } else if self.messages.contains("dubious ownership") {
            Failure::OtherOwner
        } else {
            Failure::Failed(self.problem())
        }
    }
}

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    longer: bool,
}

/// What happens to output past the limit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Past {
    /// The pipe is closed.
    Close,
    /// It is read and dropped.
    Drop,
    /// It is kept, and the start is dropped: a program that fails says why
    /// at the end.
    KeepEnd,
}

/// Reads `pipe` to its end on a thread of its own.
fn reader(
    mut pipe: impl Read + Send + 'static,
    limit: usize,
    past: Past,
    ended: mpsc::Sender<()>,
) -> Arc<Mutex<Kept>> {
    let kept = Arc::new(Mutex::new(Kept::default()));
    let write = kept.clone();
    let _ = std::thread::Builder::new()
        .name("rot-version-control-pipe".into())
        .spawn(move || {
            let mut chunk = vec![0; 64 * 1024];
            loop {
                let read = match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                let mut kept = write.lock().unwrap();
                if past == Past::KeepEnd {
                    kept.bytes.extend_from_slice(&chunk[..read]);
                    let over = kept.bytes.len().saturating_sub(limit);
                    kept.bytes.drain(..over);
                    kept.longer |= over > 0;
                    continue;
                }
                let room = limit - kept.bytes.len();
                kept.bytes.extend_from_slice(&chunk[..read.min(room)]);
                if read > room {
                    kept.longer = true;
                    if past == Past::Close {
                        break;
                    }
                }
            }
            drop(pipe);
            let _ = ended.send(());
        });
    kept
}

impl Git {
    /// Runs one read-only command and returns what it printed.
    pub(super) fn read(
        &self,
        project: &Path,
        args: &[&str],
        cancelled: &AtomicBool,
    ) -> Result<Vec<u8>, Failure> {
        let output = self.call(
            project,
            Call {
                args,
                ..Call::default()
            },
            cancelled,
        )?;
        if output.longer {
            return Err(Failure::Failed(Text::VersionControlTooMuch.plain().into()));
        }
        if output.ok {
            Ok(output.stdout)
        } else {
            Err(output.failure())
        }
    }

    pub(super) fn call(
        &self,
        project: &Path,
        call: Call<'_>,
        cancelled: &AtomicBool,
    ) -> Result<Output, Failure> {
        if cancelled.load(Relaxed) {
            return Err(Failure::Failed(Text::VersionControlStopped.plain().into()));
        }
        let mut command = Command::new(&self.program);
        command.args([
            "--no-optional-locks",
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotePath=false",
        ]);
        if !call.hooks {
            command.args(["-c", NO_HOOKS]);
        }
        let to_file = call.output.is_some();
        command
            .args(call.args)
            .current_dir(project)
            .stdin(if call.input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(call.output.map_or_else(Stdio::piped, Stdio::from))
            .stderr(Stdio::piped());
        for name in NOT_INHERITED {
            command.env_remove(name);
        }
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            // A partial clone would fetch what it lacks, with the programs
            // the repository names for that.
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_EDITOR", ":")
            .env("GIT_ADVICE", "0");
        if !call.hooks {
            command
                .env("LC_ALL", "C")
                // Git LFS downloads nothing for the editor.
                .env("GIT_LFS_SKIP_SMUDGE", "1")
                // A file name is a name, not a pattern.
                .env("GIT_LITERAL_PATHSPECS", "1");
        }
        if !call.settings.is_empty() {
            command.env("GIT_CONFIG_COUNT", call.settings.len().to_string());
            for (index, (key, value)) in call.settings.iter().enumerate() {
                command.env(format!("GIT_CONFIG_KEY_{index}"), key);
                command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
            }
        }
        command.envs(self.env.iter().map(|(key, value)| (key, value)));
        command.envs(call.env.iter().map(|(key, value)| (key, value)));
        let mut child = ProcessGroup::spawn(command).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound && project.is_dir() {
                Failure::Missing
            } else {
                Failure::Failed(error.to_string())
            }
        })?;
        let (stdin, stdout, stderr) = child.pipes();
        if let (Some(mut stdin), Some(input)) = (stdin, call.input) {
            let _ = std::thread::Builder::new()
                .name("rot-version-control-pipe".into())
                .spawn(move || {
                    // Git may end before it read everything and still say why.
                    let _ = stdin.write_all(&input);
                });
        }
        let (ended, readers) = mpsc::channel();
        let limit = call.limit.unwrap_or(MAX_OUTPUT);
        let (past, past_messages) = if call.hooks {
            (Past::Drop, Past::KeepEnd)
        } else {
            (Past::Close, Past::Drop)
        };
        let stdout = stdout.map(|pipe| reader(pipe, limit, past, ended.clone()));
        let messages = stderr.map(|pipe| reader(pipe, MAX_MESSAGES, past_messages, ended.clone()));
        let pipes = usize::from(stdout.is_some()) + usize::from(messages.is_some());
        drop(ended);
        let timeout = call.timeout.unwrap_or(self.timeout);
        let started = Instant::now();
        let mut pause = Duration::from_micros(200);
        loop {
            let stopped = match child.ended() {
                Ok(true) => break,
                Ok(false) if cancelled.load(Relaxed) => {
                    Failure::Failed(Text::VersionControlStopped.plain().into())
                }
                Ok(false) if started.elapsed() >= timeout => Failure::TimedOut(timeout),
                Ok(false) => {
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_millis(10));
                    continue;
                }
                Err(error) => Failure::Failed(error.to_string()),
            };
            let willing = child.stop(if call.hooks { self.hook_grace } else { GRACE });
            return Err(if call.hooks && !willing {
                Failure::HooksKilled(stopped.text())
            } else {
                stopped
            });
        }
        let result = child
            .result()
            .map_err(|error| Failure::Failed(error.to_string()))?;
        let deadline = Instant::now()
            + if call.hooks {
                LAST_HOOK_OUTPUT
            } else {
                LAST_OUTPUT
            };
        for _ in 0..pipes {
            let left = deadline.saturating_duration_since(Instant::now());
            if readers.recv_timeout(left).is_err() && !call.hooks && !to_file {
                return Err(Failure::Failed(Text::VersionControlHeldOpen.plain().into()));
            }
        }
        let take = |kept: Option<Arc<Mutex<Kept>>>| {
            kept.map(|kept| std::mem::take(&mut *kept.lock().unwrap()))
                .unwrap_or_default()
        };
        let (stdout, messages) = (take(stdout), take(messages));
        Ok(Output {
            // Closing the pipe at the limit ends Git with an error.
            ok: result.success() || stdout.longer,
            stdout: stdout.bytes,
            messages: String::from_utf8_lossy(&messages.bytes).into_owned(),
            longer: stdout.longer,
        })
    }
}
