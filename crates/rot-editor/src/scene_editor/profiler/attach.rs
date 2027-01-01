//! Attach to Running Game: the Profiler watches a running Development
//! Build's frames over the game's local link (`rot_app::profile_link`).
//!
//! A thread of its own reads the game; the pane takes what arrived each
//! time it draws. A pane that is not drawn stops asking, and the game then
//! drops its oldest frames rather than waiting.
//!
//! A game that takes typed commands gets a command line under the status:
//! the thread sends each line, and the game's replies arrive with frames.

use crate::strings::Text;
use eframe::egui;
use rot_app::profile_link::{self, Batch, Reader, Running};
use rot_render::profiler::{Frame, Recorder, CAPACITY};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

/// How long the reading thread rests when the game has nothing new.
const IDLE: Duration = Duration::from_millis(50);
/// How often an attached pane redraws to show new frames.
pub(super) const REDRAW: Duration = Duration::from_millis(100);
/// Command replies the pane keeps on screen.
const REPLIES: usize = 6;

/// What the menu's button and its games say when the pointer rests on them.
pub(in crate::scene_editor) struct Tips {
    pub(in crate::scene_editor) button: Text,
    pub(in crate::scene_editor) game: Text,
}

pub(super) const PROFILER_TIPS: Tips = Tips {
    button: Text::ProfileAttachTip,
    game: Text::ProfileAttachGameTip,
};

/// The Attach to Running Game menu, in the Profiler and the Script Debugger.
#[derive(Default)]
pub(in crate::scene_editor) struct Menu {
    /// Where games keep their logs; tests use a folder of their own.
    pub(in crate::scene_editor) root: Option<PathBuf>,
    /// The builds listed when the menu opened, or on Refresh.
    games: Option<Vec<Running>>,
}

impl Menu {
    fn refresh(&mut self) {
        let root = self.root.clone().or_else(profile_link::default_root);
        self.games = Some(root.map_or_else(Vec::new, |root| profile_link::list(&root)));
    }

    /// The button and its list of running builds, newest first. Returns
    /// the build chosen.
    pub(in crate::scene_editor) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        tips: &Tips,
    ) -> Option<Running> {
        let mut chosen = None;
        // Refresh keeps the list open; choosing a game closes it.
        let config = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (response, inner) =
            egui::containers::menu::MenuButton::new(Text::ProfileAttach.plain())
                .config(config)
                .ui(ui, |ui| {
                    if self.games.is_none() {
                        self.refresh();
                    }
                    if ui
                        .button(Text::ProfileRefresh.plain())
                        .on_hover_text(Text::ProfileRefreshTip.plain())
                        .clicked()
                    {
                        self.refresh();
                    }
                    ui.separator();
                    let games = self.games.as_deref().unwrap_or_default();
                    if games.is_empty() {
                        ui.label(Text::ProfileNoRunningGames.plain());
                    }
                    for running in games {
                        let label = format!("{} · process {}", running.game, running.pid);
                        if ui.button(label).on_hover_text(tips.game.plain()).clicked() {
                            chosen = Some(running.clone());
                            ui.close();
                        }
                    }
                });
        response
            .on_hover_text(tips.button.plain())
            .on_disabled_hover_text(tips.button.plain());
        if inner.is_none() {
            // Closed: list again when it next opens.
            self.games = None;
        }
        chosen
    }
}

enum Event {
    Frames(Batch),
    /// The game's replies to typed lines, or why one was not sent.
    Messages(Vec<String>),
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Attached,
    Detached,
    Ended,
}

/// An attached game: its name and where its frames arrive.
pub(super) struct Live {
    pub(super) game: String,
    adapter: Option<String>,
    logs: Option<PathBuf>,
    pub(super) state: State,
    /// Frames the game dropped because this pane fell behind.
    pub(super) dropped: u64,
    /// Where Save Capture wrote, or why it could not.
    note: Option<String>,
    receiver: Option<mpsc::Receiver<Event>>,
    stop: Arc<AtomicBool>,
    /// Where typed lines go, when the game takes them.
    commands: Option<mpsc::Sender<String>>,
    command: String,
    replies: VecDeque<String>,
}

impl Live {
    /// Connect and start reading. The game answers at once or fails.
    pub(super) fn attach(running: &Running) -> std::io::Result<Self> {
        let mut reader = Reader::connect(running)?;
        let hello = reader.hello().clone();
        // A full channel holds the reader back; the game then drops frames.
        let (sender, receiver) = mpsc::sync_channel(16);
        let (commands, typed) = mpsc::channel::<String>();
        let takes_commands = reader.takes_commands();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        thread::Builder::new()
            .name("rot-profiler-attach".into())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    for line in typed.try_iter() {
                        let refused = match reader.command(&line) {
                            Ok(Ok(())) => continue,
                            Ok(Err(problem)) => format!("{line}: {problem}"),
                            Err(_) => {
                                let _ = sender.send(Event::Ended);
                                return;
                            }
                        };
                        if sender.send(Event::Messages(vec![refused])).is_err() {
                            return;
                        }
                    }
                    let Ok(mut batch) = reader.ask() else {
                        let _ = sender.send(Event::Ended);
                        return;
                    };
                    let messages = std::mem::take(&mut batch.messages);
                    if !messages.is_empty() && sender.send(Event::Messages(messages)).is_err() {
                        return;
                    }
                    let more = batch.more;
                    let news = !batch.frames.is_empty() || batch.dropped != 0;
                    if news && sender.send(Event::Frames(batch)).is_err() {
                        return;
                    }
                    if !more {
                        thread::sleep(IDLE);
                    }
                }
            })?;
        Ok(Self {
            game: if hello.game.is_empty() {
                running.game.clone()
            } else {
                hello.game
            },
            adapter: hello.adapter,
            logs: running.logs_folder().map(Into::into),
            state: State::Attached,
            dropped: 0,
            note: None,
            receiver: Some(receiver),
            stop,
            commands: takes_commands.then_some(commands),
            command: String::new(),
            replies: VecDeque::new(),
        })
    }

    /// The game and adapter, shown above the chart.
    pub(super) fn title(&self) -> String {
        match &self.adapter {
            Some(adapter) => format!("{} · {adapter}", self.game),
            None => self.game.clone(),
        }
    }

    pub(super) fn attached(&self) -> bool {
        self.state == State::Attached
    }

    pub(super) fn state_key(&self) -> &'static str {
        match self.state {
            State::Attached => "attached",
            State::Detached => "detached",
            State::Ended => "ended",
        }
    }

    /// Move the frames received so far into `recorder`, keeping the last 300.
    pub(super) fn drain(&mut self, recorder: &mut Recorder) {
        let Some(receiver) = &self.receiver else {
            return;
        };
        loop {
            match receiver.try_recv() {
                Ok(Event::Frames(batch)) => {
                    self.dropped += batch.dropped;
                    for frame in batch.frames {
                        if recorder.frames.len() == CAPACITY {
                            recorder.frames.pop_front();
                        }
                        recorder.frames.push_back(frame);
                    }
                }
                Ok(Event::Messages(lines)) => {
                    for line in lines {
                        if self.replies.len() == REPLIES {
                            self.replies.pop_front();
                        }
                        self.replies.push_back(line);
                    }
                }
                Ok(Event::Ended) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.end(State::Ended);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if let (Some(selected), Some(first)) = (&mut recorder.selected, recorder.frames.front()) {
            *selected = (*selected).max(first.id);
        }
        if !self.attached() {
            // No more frames are coming.
            recorder.set_recording(false);
        }
    }

    /// Stop receiving; the frames received stay.
    pub(super) fn detach(&mut self) {
        self.end(State::Detached);
    }

    fn end(&mut self, state: State) {
        if self.attached() {
            self.state = state;
        }
        self.stop.store(true, Ordering::Release);
        self.receiver = None;
        self.commands = None;
    }

    /// Send `line` to the game's `host.commands`; it runs at the game's
    /// next tick. False when the game does not take commands.
    pub(super) fn type_command(&mut self, line: &str) -> bool {
        let line = line.trim();
        !line.is_empty()
            && self
                .commands
                .as_ref()
                .is_some_and(|commands| commands.send(line.to_owned()).is_ok())
    }

    /// The command line, while attached to a game that takes commands.
    fn command_ui(&mut self, ui: &mut egui::Ui) {
        if self.commands.is_none() {
            return;
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.command)
                .hint_text(Text::ConsoleCommandHint.plain())
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY),
        );
        crate::ui_kit::name_control(
            &response,
            egui::Role::TextInput,
            Text::ConsoleCommand.plain(),
            Some(&self.command),
        );
        let response = response.on_hover_text(Text::ProfileCommandTip.plain());
        if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            let line = std::mem::take(&mut self.command);
            if self.type_command(&line) {
                self.replies.push_back(format!("> {}", line.trim()));
                if self.replies.len() > REPLIES {
                    self.replies.pop_front();
                }
            }
            response.request_focus();
        }
        for reply in &self.replies {
            ui.add(egui::Label::new(egui::RichText::new(reply).monospace().weak()).truncate());
        }
    }

    /// Detach and Save Capture, beside Close Capture.
    pub(super) fn buttons(&mut self, ui: &mut egui::Ui, frames: &VecDeque<Frame>) {
        if self.attached()
            && ui
                .button(Text::ProfileDetach.plain())
                .on_hover_text(Text::ProfileDetachTip.plain())
                .clicked()
        {
            self.detach();
        }
        let save = ui
            .add_enabled(
                self.logs.is_some() && !frames.is_empty(),
                egui::Button::new(Text::ProfileSaveCapture.plain()),
            )
            .on_hover_text(Text::ProfileSaveCaptureTip.plain())
            .on_disabled_hover_text(Text::ProfileSaveCaptureNone.plain());
        if save.clicked() {
            self.save(frames.iter().cloned().collect());
        }
    }

    /// Write the frames received as an ordinary capture in the game's logs
    /// folder, where the game's own Save Capture writes.
    pub(super) fn save(&mut self, frames: Vec<Frame>) {
        let Some(logs) = &self.logs else {
            return;
        };
        let capture = rot_app::profile_capture::Capture {
            game: self.game.clone(),
            adapter: self.adapter.clone(),
            frames,
        };
        self.note = Some(match rot_app::profile_capture::save(logs, &capture) {
            Ok(path) => format!("Saved {}", path.display()),
            Err(error) => format!("Capture not saved: {error}"),
        });
    }

    /// Whether frames still arrive, the last save and the command line.
    pub(super) fn status_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(match self.state {
                State::Attached => Text::ProfileAttached.plain(),
                State::Detached => Text::ProfileDetached.plain(),
                State::Ended => Text::ProfileGameEnded.plain(),
            });
            if self.dropped != 0 {
                let dropped = match self.dropped {
                    1 => "1 frame dropped".to_owned(),
                    count => format!("{count} frames dropped"),
                };
                ui.weak(dropped)
                    .on_hover_text(Text::ProfileDroppedTip.plain());
            }
        });
        if let Some(note) = &self.note {
            ui.add(egui::Label::new(note.as_str()).truncate());
        }
        self.command_ui(ui);
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
