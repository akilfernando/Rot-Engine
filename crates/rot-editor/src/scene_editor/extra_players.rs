//! Play with several players, like Unity's Multiplayer Play Mode or
//! Unreal's Number of Players: one `rot-player` for each player after the
//! first, running the open project cooked into `.rot-cache/play-players/`.
//! The editor keeps each child and ends it when Play stops, restarts or
//! fails to start, and when the editor closes. A player the creator closes
//! is forgotten. Only `std::process::Child` is used, on Linux and Windows
//! alike: a child is ended with `kill`, then waited for.
use super::component_build::play_players::{Cooked, PlayCook};
use crate::strings::Text;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

/// The most players Play starts, the editor's game included.
pub(super) const MAX_PLAYERS: u8 = 4;
/// Set to run every extra player without a window, as tests always do.
/// `scripts/ui_drive.py` sets it, so a driven editor never opens one.
pub(super) const HEADLESS_ENV: &str = "ROT_EDITOR_HEADLESS_PLAYERS";
/// How long a headless extra player runs: the player's largest `--ticks`,
/// or 15 seconds in tests, which then read its report.
const HEADLESS_TICKS: u64 = if cfg!(test) { 900 } else { 10_000 };

/// Whether an extra player opens a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Window {
    Native,
    /// No window, a fixed number of ticks in real time; the report and
    /// script logs go to `player-N.json` and `player-N.log` beside the game.
    Headless {
        ticks: u64,
    },
}

impl Window {
    /// What an extra player gets on this desktop: no window in tests or
    /// when [`HEADLESS_ENV`] is set.
    pub(super) fn for_desktop() -> Self {
        if cfg!(test) || std::env::var_os(HEADLESS_ENV).is_some() {
            Self::Headless {
                ticks: HEADLESS_TICKS,
            }
        } else {
            Self::Native
        }
    }
}

/// How Play starts its extra players.
#[derive(Clone, Debug)]
pub(super) struct Launch {
    /// The `rot-player` beside the editor, as Build finds it.
    pub(super) player: PathBuf,
    /// Every player, the editor's game included: 2 to 4.
    pub(super) players: u8,
    pub(super) mute: bool,
    pub(super) window: Window,
    /// The Connection beside Players, passed on as the player's flags.
    pub(super) conditions: Option<rot_app::NetConditions>,
}

/// The command that starts player `number`. A test build can never open a
/// window: whatever `launch` asks for, it runs headless and muted.
pub(super) fn command(launch: &Launch, descriptor: &Path, number: u8) -> Command {
    let window = match launch.window {
        Window::Native if cfg!(test) => Window::Headless {
            ticks: HEADLESS_TICKS,
        },
        window => window,
    };
    let folder = descriptor.parent().unwrap_or(Path::new("."));
    let mut command = Command::new(&launch.player);
    command
        .arg("--creation")
        .arg(descriptor)
        .arg("--play-player")
        .arg(number.to_string())
        .arg("--play-players")
        .arg(launch.players.to_string())
        .current_dir(folder)
        .stdin(Stdio::null());
    if launch.mute || cfg!(test) {
        command.arg("--mute");
    }
    if let Some(conditions) = launch.conditions {
        command
            .arg("--net-delay")
            .arg(conditions.delay_ms.to_string())
            .arg("--net-jitter")
            .arg(conditions.jitter_ms.to_string())
            .arg("--net-stall")
            .arg(conditions.stall_percent.to_string());
        for (flag, percent) in [
            ("--net-loss", conditions.loss_percent),
            ("--net-reorder", conditions.reorder_percent),
        ] {
            if percent > 0.0 {
                command.arg(flag).arg(percent.to_string());
            }
        }
    }
    match window {
        Window::Native => {
            let title = Text::PlayExtraPlayerTitle
                .plain()
                .replace("{number}", &number.to_string());
            command.arg("--title-suffix").arg(title);
        }
        Window::Headless { ticks } => {
            command
                .arg("--headless")
                .arg("--ticks")
                .arg(ticks.to_string());
            let output = |extension: &str| {
                let path = folder
                    .parent()
                    .unwrap_or(folder)
                    .join(format!("player-{number}.{extension}"));
                std::fs::File::create(path).map_or_else(|_| Stdio::null(), Stdio::from)
            };
            command.stdout(output("json")).stderr(output("log"));
        }
    }
    command
}

/// A cook on its own thread; its players start when it finishes.
struct Job {
    result: mpsc::Receiver<Result<Cooked, String>>,
    cancel: Arc<AtomicBool>,
    launch: Launch,
}

/// The extra players of the current Play, and the cook that starts them.
#[derive(Default)]
pub(super) struct ExtraPlayers {
    job: Option<Job>,
    children: Vec<(u8, Child)>,
    /// A start that failed before its cook, reported by the next update.
    failed: Option<String>,
    /// The last cook, for tests: whether it reused the folder.
    #[cfg(test)]
    pub(super) last_cook: Option<Cooked>,
    /// For tests: how often Play asked for extra players, and how many
    /// processes it tried to spawn, whether or not they started.
    #[cfg(test)]
    pub(super) start_attempts: usize,
    #[cfg(test)]
    pub(super) spawn_attempts: usize,
}

impl ExtraPlayers {
    /// End any players and start a cook for `launch`; its players start
    /// from [`Self::update`] once it is done.
    pub(super) fn start(
        &mut self,
        cook: PlayCook,
        launch: Launch,
        repaint: impl Fn() + Send + 'static,
    ) -> Result<(), String> {
        self.end();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("rot-play-players".into())
            .spawn(move || {
                let _ = sender.send(cook.run(&worker_cancel));
                repaint();
            })
            .map_err(|error| error.to_string())?;
        self.job = Some(Job {
            result,
            cancel,
            launch,
        });
        Ok(())
    }

    /// Call every frame. While `playing` is false nothing runs. Returns
    /// why Play could not start its players; they are ended then.
    pub(super) fn update(&mut self, playing: bool) -> Option<String> {
        // Reported even if Play has not shown its first frame yet.
        if let Some(error) = self.failed.take() {
            self.end();
            return Some(error);
        }
        if !playing {
            self.end();
            return None;
        }
        // A player the creator closed is forgotten.
        self.children
            .retain_mut(|(_, child)| matches!(child.try_wait(), Ok(None)));
        let job = self.job.as_ref()?;
        let cooked = match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(Text::BuildFailed.plain().to_owned()),
            Ok(result) => result,
        };
        let job = self.job.take().expect("checked above");
        let cooked = match cooked {
            Ok(cooked) => cooked,
            Err(error) => {
                self.end();
                return Some(error);
            }
        };
        for number in 2..=job.launch.players.min(MAX_PLAYERS) {
            #[cfg(test)]
            {
                self.spawn_attempts += 1;
            }
            match command(&job.launch, &cooked.descriptor, number).spawn() {
                Ok(child) => self.children.push((number, child)),
                Err(error) => {
                    self.end();
                    return Some(
                        Text::PlayExtraPlayerFailed
                            .plain()
                            .replace("{number}", &number.to_string())
                            .replace(
                                "{error}",
                                &format!("{}: {error}", job.launch.player.display()),
                            ),
                    );
                }
            }
        }
        #[cfg(test)]
        {
            self.last_cook = Some(cooked);
        }
        None
    }

    /// Play could not prepare its players: end any, and report `error`
    /// from the next update so Play stops with it.
    pub(super) fn fail(&mut self, error: String) {
        self.end();
        self.failed = Some(error);
    }

    /// End every player and give up a cook in progress.
    pub(super) fn end(&mut self) {
        self.failed = None;
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        for (_, mut child) in self.children.drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The running players' numbers.
    #[cfg(test)]
    pub(super) fn running(&self) -> Vec<u8> {
        self.children.iter().map(|(number, _)| *number).collect()
    }

    /// A cook is running.
    #[cfg(test)]
    pub(super) fn cooking(&self) -> bool {
        self.job.is_some()
    }

    #[cfg(test)]
    pub(super) fn process_ids(&self) -> Vec<u32> {
        self.children.iter().map(|(_, child)| child.id()).collect()
    }

    #[cfg(test)]
    pub(super) fn adopt(&mut self, number: u8, child: Child) {
        self.children.push((number, child));
    }
}

impl Drop for ExtraPlayers {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
#[path = "extra_players_tests.rs"]
mod tests;
