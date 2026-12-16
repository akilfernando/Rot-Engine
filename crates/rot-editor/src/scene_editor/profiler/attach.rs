//! Attach to Running Game: the Profiler watches a running Development
//! Build's frames over the game's local link (`rot_app::profile_link`).
//!
//! A thread of its own reads the game; the pane takes what arrived each
//! time it draws. A pane that is not drawn stops asking, and the game then
//! drops its oldest frames rather than waiting.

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

/// The Attach to Running Game menu.
#[derive(Default)]
pub(super) struct Menu {
    /// Where games keep their logs; tests use a folder of their own.
    pub(super) root: Option<PathBuf>,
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
    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Option<Running> {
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
                        if ui
                            .button(label)
                            .on_hover_text(Text::ProfileAttachGameTip.plain())
                            .clicked()
                        {
                            chosen = Some(running.clone());
                            ui.close();
                        }
                    }
                });
        response.on_hover_text(Text::ProfileAttachTip.plain());
        if inner.is_none() {
            // Closed: list again when it next opens.
            self.games = None;
        }
        chosen
    }
}

enum Event {
    Frames(Batch),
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
}

impl Live {
    /// Connect and start reading. The game answers at once or fails.
    pub(super) fn attach(running: &Running) -> std::io::Result<Self> {
        let mut reader = Reader::connect(running)?;
        let hello = reader.hello().clone();
        // A full channel holds the reader back; the game then drops frames.
        let (sender, receiver) = mpsc::sync_channel(16);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        thread::Builder::new()
            .name("rot-profiler-attach".into())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    let Ok(batch) = reader.ask() else {
                        let _ = sender.send(Event::Ended);
                        return;
                    };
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

    /// Whether frames still arrive, and the last save.
    pub(super) fn status_ui(&self, ui: &mut egui::Ui) {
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
