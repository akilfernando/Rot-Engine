//! The script debugger on a running Development Build
//! (`rot_app::debug_link`).
//!
//! A thread of its own holds the debugger and keeps asking, since the game
//! goes on by itself when the editor falls silent. The pane reads what the
//! thread found last and never waits for the game. The game's stop stays
//! here: `runtime.debug_snapshot()` is the editor's own Play and nothing
//! else.

use super::*;
use rot_app::{
    debug_link::{Debugger as Link, Run, Script, Status},
    profile_link::Running,
};
use rot_behavior::debug::ActionSource;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How often the thread asks a game that runs, well inside the time after
/// which the game counts the editor as gone.
const POLL: Duration = Duration::from_millis(50);
/// The same just after a step, so that stepping feels immediate.
const STEPPING: Duration = Duration::from_millis(5);

enum Order {
    Points(Vec<Breakpoint>, Vec<ActionSource>),
    Resume(Option<u64>, Resume),
}

/// What the thread found last.
struct Seen {
    run: Run,
    stop: Option<Arc<StopSnapshot>>,
    scripts: Arc<[Script]>,
    /// Breakpoints the game cannot use, or has no room for.
    unused: usize,
    /// Why the game cannot be debugged any more.
    ended: Option<String>,
}

/// An attached game. Dropping it detaches, and the game goes on.
pub(super) struct Game {
    pub(super) name: String,
    seen: Arc<Mutex<Seen>>,
    orders: mpsc::Sender<Order>,
    /// The breakpoints sent last.
    sent: Option<(Vec<Breakpoint>, Vec<ActionSource>)>,
    /// The stop the pane was last opened for.
    opened: Option<StopId>,
}

impl Game {
    pub(super) fn new(link: Link, name: String, ctx: egui::Context) -> std::io::Result<Self> {
        let seen = Arc::new(Mutex::new(Seen {
            run: Run::Waiting,
            stop: None,
            scripts: Arc::new([]),
            unused: 0,
            ended: None,
        }));
        let (orders, queue) = mpsc::channel();
        let shared = seen.clone();
        std::thread::Builder::new()
            .name("rot-debugger-attach".into())
            .spawn(move || follow(link, &queue, &shared, &ctx))?;
        Ok(Self {
            name,
            seen,
            orders,
            sent: None,
            opened: None,
        })
    }

    pub(super) fn run(&self) -> Run {
        lock(&self.seen).run
    }

    pub(super) fn stop(&self) -> Option<Arc<StopSnapshot>> {
        lock(&self.seen).stop.clone()
    }

    fn ended(&self) -> Option<String> {
        lock(&self.seen).ended.clone()
    }

    pub(super) fn unused(&self) -> usize {
        lock(&self.seen).unused
    }

    /// The game's script with this ID.
    pub(super) fn script(&self, id: &str) -> Option<Script> {
        let scripts = lock(&self.seen).scripts.clone();
        scripts.iter().find(|script| script.id == id).cloned()
    }

    /// Whether the game runs the file `name`, but only with other text.
    pub(super) fn changed(&self, name: &str, hash: &str) -> bool {
        let scripts = lock(&self.seen).scripts.clone();
        let mut same = scripts
            .iter()
            .filter(|script| script.path == name || script.id == name)
            .peekable();
        same.peek().is_some() && !same.any(|script| script.hash == hash)
    }

    /// Give the game these breakpoints in place of those it has.
    pub(super) fn set_points(&mut self, points: Vec<Breakpoint>, actions: Vec<ActionSource>) {
        let wanted = (points, actions);
        if self.sent.as_ref() != Some(&wanted) {
            let _ = self
                .orders
                .send(Order::Points(wanted.0.clone(), wanted.1.clone()));
            self.sent = Some(wanted);
        }
    }

    /// Go on from the stop, or from the pause a step past the end of a
    /// callback leaves, where only Continue means anything.
    pub(super) fn resume(&self, how: Resume) {
        let mut seen = lock(&self.seen);
        let from = match seen.run {
            Run::Stopped(id) => Some(id),
            Run::Paused if how == Resume::Continue => None,
            _ => return,
        };
        // At once, so that a second press does not step twice.
        seen.run = Run::Running;
        seen.stop = None;
        drop(seen);
        let _ = self.orders.send(Order::Resume(from, how));
    }
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread: pass on what the pane orders and ask how the game is, until
/// the pane lets go or the game does.
fn follow(mut link: Link, orders: &mpsc::Receiver<Order>, seen: &Mutex<Seen>, ctx: &egui::Context) {
    let mut held = Held::default();
    let mut stepped: Option<Instant> = None;
    loop {
        let quick = stepped.is_some_and(|at| at.elapsed() < Duration::from_secs(1));
        let order = match orders.recv_timeout(if quick { STEPPING } else { POLL }) {
            Ok(order) => Some(order),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return link.detach(),
        };
        let result = match order {
            Some(Order::Points(points, actions)) => link
                .set_breakpoints(&points, &actions)
                .map(|skipped| held.skipped = skipped),
            Some(Order::Resume(from, how)) => {
                stepped = Some(Instant::now());
                link.resume(from, how).map(|_| ())
            }
            None => Ok(()),
        };
        if let Err(error) = result.and_then(|()| held.ask(&mut link, seen, ctx)) {
            let mut seen = lock(seen);
            seen.stop = None;
            seen.ended = Some(ending(&error));
            drop(seen);
            ctx.request_repaint();
            return;
        }
    }
}

/// Why the debugger ended, for the creator: the game's own words, or that the
/// connection closed.
fn ending(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::InvalidData => Text::DebuggerGameLost
            .plain()
            .replace("{error}", &error.to_string()),
        _ => Text::DebuggerGameEnded.plain().into(),
    }
}

/// What the thread has read, so that nothing is read twice.
#[derive(Default)]
struct Held {
    status: Option<Status>,
    stop: Option<(u64, Arc<StopSnapshot>)>,
    scripts: u64,
    skipped: usize,
}

impl Held {
    fn ask(
        &mut self,
        link: &mut Link,
        seen: &Mutex<Seen>,
        ctx: &egui::Context,
    ) -> std::io::Result<()> {
        let status = link.status()?;
        let listed = if status.scripts == self.scripts {
            None
        } else {
            link.scripts(status.scripts)?
        };
        let stop = match status.run {
            Run::Stopped(id) => {
                if self.stop.as_ref().is_none_or(|(known, _)| *known != id) {
                    match link.stop(id)? {
                        Some(stop) => self.stop = Some((id, Arc::new(stop))),
                        // It went on meanwhile: the next question tells.
                        None => return Ok(()),
                    }
                }
                self.stop.as_ref().map(|(_, stop)| stop.clone())
            }
            _ => None,
        };
        let unused = self.skipped + status.left_out;
        let mut seen = lock(seen);
        let news = self.status != Some(status)
            || listed.is_some()
            || seen.run != status.run
            || seen.unused != unused;
        self.status = Some(status);
        seen.run = status.run;
        seen.stop = stop;
        seen.unused = unused;
        if let Some(listed) = listed {
            self.scripts = status.scripts;
            seen.scripts = listed.into();
        }
        drop(seen);
        if news {
            ctx.request_repaint();
        }
        Ok(())
    }
}

impl ComponentWorkspace {
    /// Attach to the running game chosen from the menu.
    fn attach_debugger(&mut self, running: &Running, ctx: &egui::Context) {
        let name = running.game.clone();
        self.take_debugger(Link::attach(running), name, ctx);
    }

    /// Hold the debugger a game gave, or say why it gave none.
    pub(super) fn take_debugger(
        &mut self,
        attached: std::io::Result<Result<Link, String>>,
        name: String,
        ctx: &egui::Context,
    ) {
        let game = attached
            .and_then(|link| link.map_err(std::io::Error::other))
            .and_then(|link| Game::new(link, name, ctx.clone()));
        match game {
            Ok(game) => {
                self.let_go_of_game(None);
                self.debugger.game = Some(game);
                // The next poll sends it the breakpoints.
                self.debugger.compiled_for = None;
            }
            Err(error) => {
                // The game's own refusals already end in a full stop.
                let error = error.to_string();
                self.debugger.game_note = Some(
                    Text::DebuggerAttachFailed
                        .plain()
                        .replace("{error}", error.trim_end_matches('.')),
                );
            }
        }
    }

    /// Detach, and say `note` in the pane.
    pub(super) fn let_go_of_game(&mut self, note: Option<String>) {
        self.debugger.game = None;
        self.debugger.game_note = note;
        self.debugger.stop = None;
        self.debugger.frame = 0;
    }

    /// Follow the attached game: Play takes the debugger back, a game that
    /// ended is let go, and a new stop shows the pane.
    pub(super) fn poll_debugged_game(&mut self) {
        if self.debugger.game.is_some() && self.runtime.play_view_continues() {
            self.let_go_of_game(Some(Text::DebuggerPlayDetached.plain().into()));
        }
        let Some(game) = &mut self.debugger.game else {
            return;
        };
        if let Some(note) = game.ended() {
            self.let_go_of_game(Some(note));
            return;
        }
        let stop = game.stop().map(|stop| stop.stop);
        if stop.is_some() && stop != game.opened {
            game.opened = stop;
            self.show_pane(Pane::ScriptDebugger, false);
        }
    }

    /// Send the attached game the breakpoints the editor's Play has. The game
    /// knows a file by its path, whatever the project's ID for it is.
    pub(super) fn send_game_points(&mut self, points: &[Breakpoint], actions: &[ActionSource]) {
        if self.debugger.game.is_none() {
            return;
        }
        let named: Vec<_> = points
            .iter()
            .map(|point| Breakpoint {
                source_id: self.game_file(&point.source_id),
                ..point.clone()
            })
            .collect();
        self.debugger.built = points
            .iter()
            .zip(&named)
            .map(|(point, named)| {
                let built = (named.source_id.clone(), point.source_hash.clone());
                (point.source_id.clone(), built)
            })
            .collect();
        if let Some(game) = &mut self.debugger.game {
            game.set_points(named, actions.to_vec());
        }
    }

    /// A script's project path, or its ID when it has no file.
    fn game_file(&self, id: &str) -> String {
        self.assets
            .as_ref()
            .and_then(|assets| assets.asset_info(id))
            .map(|info| info.source.clone())
            .or_else(|| {
                let file = self.session.scene().script_files.get(id)?;
                Some(file.path.clone())
            })
            .unwrap_or_else(|| id.to_owned())
    }

    /// Whether the attached game was built with other text in this file, so
    /// that its breakpoints cannot stop there.
    pub(super) fn changed_since_build(&self, source: &str) -> bool {
        let (Some(game), Some((name, hash))) =
            (&self.debugger.game, self.debugger.built.get(source))
        else {
            return false;
        };
        game.changed(name, hash)
    }

    /// The project path of a script in the attached game's stop.
    pub(super) fn game_script_path(&self, id: &str) -> Option<String> {
        let script = self.debugger.game.as_ref()?.script(id)?;
        Some(script.path).filter(|path| !path.is_empty())
    }

    /// The Visual Script action of a line in a stop of the attached game,
    /// while the project's file is the one the game was built with.
    pub(super) fn game_action_at(
        &self,
        id: &str,
        line: Option<u32>,
    ) -> Option<(&ActionScript, &rot_assets::visual_script::ActionLine)> {
        let script = self.debugger.game.as_ref()?.script(id)?;
        let assets = self.assets.as_ref()?;
        let info = assets.infos().find(|info| info.source == script.path)?;
        self.action_at(&info.id, Some(&script.hash), line)
    }

    /// The attached game and what it does, or the menu that attaches.
    pub(super) fn debugged_game_ui(&mut self, ui: &mut egui::Ui, blocked: bool) {
        if let Some(game) = &self.debugger.game {
            let state = match game.run() {
                Run::Waiting => Text::DebuggerGameWaiting,
                Run::Running => Text::DebuggerGameRunning,
                Run::Paused => Text::DebuggerGamePaused,
                Run::Stopped(_) => Text::DebuggerGameStopped,
            };
            ui.label(format!("{} · {}", game.name, state.plain()))
                .on_hover_text(Text::DebuggerGameTip.plain());
            return;
        }
        let playing = self.runtime.play_view_continues();
        let tips = crate::scene_editor::profiler::attach::Tips {
            button: if playing {
                Text::DebuggerAttachInPlay
            } else {
                Text::DebuggerAttachTip
            },
            game: Text::DebuggerAttachGameTip,
        };
        let chosen = ui
            .add_enabled_ui(!playing && !blocked, |ui| self.debugger.menu.ui(ui, &tips))
            .inner;
        if let Some(running) = chosen {
            self.attach_debugger(&running, ui.ctx());
        }
    }

    /// What the creator should know about the attached game, one line each.
    pub(super) fn debugged_game_notes(&self, ui: &mut egui::Ui) {
        if let Some(note) = &self.debugger.game_note {
            crate::ui_kit::status_warning(ui, note);
        }
        let unused = self.debugger.game.as_ref().map_or(0, Game::unused);
        if unused > 0 {
            let text = Text::DebuggerGameUnusedPoints
                .plain()
                .replace("{count}", &unused.to_string());
            crate::ui_kit::status_warning(ui, &text);
        }
    }
}

#[cfg(test)]
#[path = "component_debugger_attach_tests.rs"]
mod tests;
