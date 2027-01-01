//! The ticked files in Window → Version Control: the message, Commit and
//! its questions, and the work that runs. The commit itself is made in
//! `version_control`, on a thread of its own; Discard is in
//! `version_control_discard.rs`.
use super::super::{project_directory, ComponentWorkspace};
use super::discard::{self, KeptList, Question};
use super::{wrapped, VersionControlPane};
use crate::scene_editor::version_control::{
    Agreed, Committed, Failure, FileStatus, Gate, Hooks, Kept, Row, Status, Task, LONGEST_STOP,
    MAX_MESSAGE,
};
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Files and a message, as they were when Commit was pressed.
#[derive(Clone)]
pub(super) struct Wanted {
    files: Vec<String>,
    /// What the person looked at.
    listed: Arc<Status>,
    message: String,
}

pub(super) enum Dialog {
    /// Scenes with unsaved work, by file name.
    Unsaved(Wanted, Vec<String>),
    Hooks(Wanted, Hooks),
    Discard(Question),
    /// The copies of discarded files.
    Kept(KeptList),
}

pub(super) enum Work {
    Commit {
        wanted: Wanted,
        task: Task<Result<Committed, Failure>>,
        /// Closes when nobody waits for the commit any more.
        gate: Arc<Gate>,
        /// When Stop was pressed.
        stopped: Option<Instant>,
    },
    /// Files are taken back, or put back from a copy.
    Files {
        files: Vec<String>,
        /// The open scenes and their revisions when it began.
        open: Vec<(String, u64)>,
        /// What is said when it is done, and when there was nothing to do.
        done: String,
        nothing: String,
        task: Task<Result<Option<Kept>, Failure>>,
        /// Closes when nobody waits for the copies any more.
        gate: Arc<Gate>,
        /// When Stop was pressed.
        stopped: Option<Instant>,
    },
}

/// How long a copy may take to notice that it was stopped. After that it is
/// left alone: a drive that is gone can hold it for ever.
const STOP_WAIT: Duration = Duration::from_secs(2);
/// The same for a commit, whose hooks get some seconds to end by themselves.
const COMMIT_STOP_WAIT: Duration = LONGEST_STOP;

fn waited(stopped: Option<Instant>, longest: Duration) -> bool {
    stopped.is_some_and(|stopped| stopped.elapsed() >= longest)
}

/// What a tick was put on: the kind of change, the earlier name of a file
/// that moved, and whether the file stays when Git lets go of it.
type Seen = (FileStatus, Option<String>, bool);

fn seen(row: &Row) -> Seen {
    (row.kind, row.from.clone(), row.stays)
}

#[derive(Default)]
pub(super) struct Working {
    /// The ticked rows, by path.
    pub ticked: BTreeMap<String, Seen>,
    pub message: String,
    pub dialog: Option<Dialog>,
    focused: bool,
    pub work: Option<Work>,
    /// What came of the last one.
    pub outcome: Option<Result<String, String>>,
    /// The project's settings were replaced: it has to be opened again.
    pub reopen: bool,
    /// Where discarded files are kept, for tests.
    #[cfg(test)]
    pub store: Option<std::path::PathBuf>,
}

impl Working {
    pub fn running(&self) -> bool {
        self.work.is_some()
    }

    /// Stands for a commit that goes on until the test ends it.
    #[cfg(test)]
    pub fn hold(&mut self, task: Task<Result<Committed, Failure>>, gate: Arc<Gate>) {
        self.work = Some(Work::Commit {
            wanted: Wanted {
                files: Vec::new(),
                listed: Arc::default(),
                message: String::new(),
            },
            task,
            gate,
            stopped: None,
        });
    }

    pub fn ask(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
        self.focused = false;
    }

    /// Only a row on the list can be ticked: one that is gone does not come
    /// back ticked. One that stands for another change by now is ticked
    /// anew: a file that was only modified can be a deleted one.
    pub fn keep_listed(&mut self, status: &Status) {
        if !self.ticked.is_empty() {
            let listed: HashMap<&str, &Row> = status
                .rows
                .iter()
                .map(|row| (row.path.as_str(), row))
                .collect();
            self.ticked.retain(|path, ticked| {
                listed
                    .get(path.as_str())
                    .is_some_and(|row| seen(row) == *ticked)
            });
        }
    }

    pub fn tick(&mut self, row: &Row, ticked: bool) {
        if !ticked || row.folder {
            self.ticked.remove(&row.path);
        } else {
            self.ticked.insert(row.path.clone(), seen(row));
        }
    }

    /// Every file the ticked rows stand for.
    pub fn files(&self, status: &Status) -> Vec<String> {
        let ticked = status
            .rows
            .iter()
            .filter(|row| self.ticked.contains_key(&row.path) && !row.folder);
        let mut files: Vec<String> = ticked.flat_map(|row| row.files.clone()).collect();
        files.sort();
        files.dedup();
        files
    }
}

/// What the person pressed below the list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pressed {
    Commit,
    Stop,
    Discard,
    Discarded,
}

impl VersionControlPane {
    /// The ticked files, the message and the buttons, below the list.
    pub(super) fn footer(
        &mut self,
        ui: &mut egui::Ui,
        status: &Status,
        blocked: bool,
    ) -> Option<Pressed> {
        let mut pressed = None;
        let files = self.working.files(status).len();
        let running = self.working.work.is_some();
        ui.horizontal_wrapped(|ui| {
            let can = status.rows.iter().filter(|row| !row.folder).count();
            let mut all = can > 0 && self.working.ticked.len() == can;
            let tick = ui
                .add_enabled(
                    !running && can > 0,
                    egui::Checkbox::new(&mut all, Text::VersionControlAll.plain()),
                )
                .on_hover_text(Text::VersionControlAllTip.plain());
            #[cfg(test)]
            self.drawn.insert("all".into(), tick.id);
            if tick.changed() {
                for row in &status.rows {
                    self.working.tick(row, all);
                }
            }
            let count = Text::VersionControlTicked
                .plain()
                .replace("{count}", &files.to_string());
            ui.weak(count)
                .on_hover_text(Text::VersionControlTickedTip.plain());
        });
        let edit = ui
            .add_enabled(
                !running,
                egui::TextEdit::multiline(&mut self.working.message)
                    .hint_text(Text::VersionControlMessage.plain())
                    .desired_rows(2)
                    .char_limit(MAX_MESSAGE / 4)
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text(Text::VersionControlMessageTip.plain());
        ui_kit::name_control(
            &edit,
            egui::Role::TextInput,
            Text::VersionControlMessage.plain(),
            None,
        );
        #[cfg(test)]
        self.drawn.insert("message".into(), edit.id);
        ui.horizontal_wrapped(|ui| {
            let needs = |text: Text| {
                if running {
                    Text::VersionControlWorking.plain()
                } else {
                    text.plain()
                }
            };
            let ready = files > 0
                && !running
                && !self.working.message.trim().is_empty()
                && status.busy.is_none()
                && !blocked;
            let commit = ui
                .add_enabled_ui(ready, |ui| {
                    editor_theme::primary_button(ui, Text::VersionControlCommit.plain())
                })
                .inner
                .on_hover_text(Text::VersionControlCommitTip.plain())
                .on_disabled_hover_text(needs(Text::VersionControlCommitNeeds));
            #[cfg(test)]
            self.drawn.insert("commit".into(), commit.id);
            if commit.clicked() {
                pressed = Some(Pressed::Commit);
            }
            let discard = ui
                .add_enabled_ui(
                    files > 0 && !running && status.busy.is_none() && !blocked,
                    |ui| ui_kit::button(ui, Text::VersionControlDiscard.plain()),
                )
                .inner
                .on_hover_text(Text::VersionControlDiscardTip.plain())
                .on_disabled_hover_text(needs(Text::VersionControlDiscardNeeds));
            #[cfg(test)]
            self.drawn.insert("discard".into(), discard.id);
            if discard.clicked() {
                pressed = Some(Pressed::Discard);
            }
        });
        if status.detached {
            ui_kit::status_warning(ui, Text::VersionControlDetachedWarning.plain());
        }
        self.outcome(ui);
        pressed
    }

    /// Says that a commit runs, above everything else. True when the person
    /// pressed Stop.
    pub(super) fn commit_runs(&mut self, ui: &mut egui::Ui) -> bool {
        if !matches!(self.working.work, Some(Work::Commit { .. })) {
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak(Text::VersionControlWorking.plain());
            let stop = ui_kit::button(ui, Text::VersionControlStop.plain())
                .on_hover_text(Text::VersionControlStopTip.plain());
            #[cfg(test)]
            self.drawn.insert("stop".into(), stop.id);
            stop.clicked()
        })
        .inner
    }

    /// What came of the last commit or discard.
    pub(super) fn outcome(&self, ui: &mut egui::Ui) {
        match &self.working.outcome {
            Some(Ok(text)) => wrapped(ui, text),
            Some(Err(text)) => {
                egui::ScrollArea::vertical()
                    .id_salt("version_control_outcome")
                    .max_height(110.0)
                    .show(ui, |ui| ui_kit::status_warning(ui, text));
            }
            None => {}
        }
    }
}

impl ComponentWorkspace {
    /// A question of the Version Control pane is open.
    pub(in crate::scene_editor) fn version_control_asks(&self) -> bool {
        let working = &self.version_control_pane.working;
        working.dialog.is_some() || matches!(working.work, Some(Work::Files { .. }))
    }

    pub(super) fn version_control_pressed(&mut self, ctx: &egui::Context, pressed: Pressed) {
        match pressed {
            Pressed::Discard => self.ask_to_discard(),
            Pressed::Discarded => self.show_discarded_files(ctx),
            // Git and the hooks it started end; the task then says what
            // became of the commit.
            Pressed::Stop => {
                let work = &mut self.version_control_pane.working.work;
                if let Some(Work::Commit { task, stopped, .. }) = work {
                    task.stop();
                    stopped.get_or_insert_with(Instant::now);
                }
            }
            Pressed::Commit => {
                let Some(status) = self.version_control.status().cloned() else {
                    return;
                };
                let working = &mut self.version_control_pane.working;
                working.outcome = None;
                let wanted = Wanted {
                    files: working.files(&status),
                    listed: status,
                    message: working.message.clone(),
                };
                let unsaved = self.unsaved_documents();
                if unsaved.is_empty() {
                    self.start_commit(ctx, wanted, None);
                } else {
                    self.version_control_pane
                        .working
                        .ask(Dialog::Unsaved(wanted, unsaved));
                }
            }
        }
    }

    /// The open scenes with unsaved work, and the prefab being edited.
    pub(super) fn unsaved_documents(&self) -> Vec<String> {
        let mut unsaved = self.unsaved_scenes();
        if let Some(stage) = &self.prefab_stage {
            if self.session.is_dirty() {
                unsaved.push(stage.name().to_owned());
            }
        }
        unsaved
    }

    /// `agreed` is the fingerprint of the hooks the person just said yes to.
    fn start_commit(&mut self, ctx: &egui::Context, wanted: Wanted, agreed: Option<String>) {
        let Some(git) = self.version_control.git.clone() else {
            return;
        };
        let project = project_directory(&self.path).to_path_buf();
        let before = self.workspace.approved_hooks(&project);
        let ask = wanted.clone();
        let gate = Arc::new(Gate::default());
        let own = gate.clone();
        let task = Task::start("git-commit", ctx, move |cancelled| {
            git.commit(
                &project,
                &ask.files,
                Some(&ask.listed),
                &ask.message,
                Agreed {
                    before: before.as_deref(),
                    now: agreed.as_deref(),
                },
                cancelled,
                &own,
            )
        });
        self.version_control_pane.working.work = Some(Work::Commit {
            wanted,
            task,
            gate,
            stopped: None,
        });
    }

    /// Files of the project are being replaced. Nothing may edit, save or
    /// close a scene until the editor has read them again.
    pub(in crate::scene_editor) fn version_control_replaces_files(&self) -> bool {
        let working = &self.version_control_pane.working;
        matches!(working.work, Some(Work::Files { .. }))
    }

    /// As above, or the project is about to open again.
    pub(in crate::scene_editor) fn version_control_holds_the_project(&self) -> bool {
        self.version_control_replaces_files() || self.version_control_pane.working.reopen
    }

    /// Why the project cannot be left now: that would end the commit half
    /// way and drop its message. The pane with Stop is shown. One that does
    /// not stop, on a drive that is gone, holds nobody back.
    pub(in crate::scene_editor) fn commit_in_the_way(&mut self) -> Option<String> {
        let working = &self.version_control_pane.working;
        match working.work {
            Some(Work::Commit { stopped, .. }) if !waited(stopped, COMMIT_STOP_WAIT) => {}
            _ => return None,
        }
        self.show_pane(super::super::Pane::VersionControl, false);
        Some(Text::VersionControlCommitRuns.plain().into())
    }

    /// The editor ends: Git and its hooks must not go on without it, and get
    /// the same time to put files back.
    pub(in crate::scene_editor) fn end_version_control_work(&mut self) {
        let work = &mut self.version_control_pane.working.work;
        if let Some(Work::Commit { task, stopped, .. }) = work {
            task.stop();
            if !waited(*stopped, COMMIT_STOP_WAIT) {
                task.wait(COMMIT_STOP_WAIT);
            }
        }
    }

    /// Takes the result of the work that ended.
    pub(in crate::scene_editor) fn poll_version_control_work(&mut self) {
        let working = &mut self.version_control_pane.working;
        let Some(work) = &mut working.work else {
            return;
        };
        match work {
            Work::Commit {
                wanted,
                task,
                gate,
                stopped,
            } => {
                let Some(result) = task.poll() else {
                    if waited(*stopped, COMMIT_STOP_WAIT) && gate.give_up() {
                        working.work = None;
                        working.outcome = Some(Err(Text::VersionControlStopped.plain().into()));
                        self.version_control.request();
                    }
                    return;
                };
                let wanted = wanted.clone();
                working.work = None;
                match result.unwrap_or_else(|| {
                    Err(Failure::Failed(Text::VersionControlEnded.plain().into()))
                }) {
                    Ok(Committed::Ask(hooks)) => working.ask(Dialog::Hooks(wanted, hooks)),
                    Ok(Committed::Made { id, note }) => {
                        working.ticked.clear();
                        // Not what was typed since.
                        if working.message == wanted.message {
                            working.message.clear();
                        }
                        let id = id.get(..7).unwrap_or(&id);
                        let made = Text::VersionControlMade.plain().replace("{id}", id);
                        working.outcome = Some(match note.filter(|note| !note.is_empty()) {
                            None => Ok(made),
                            Some(note) => Err(format!(
                                "{made} {}\n{note}",
                                Text::VersionControlMadeBut.plain()
                            )),
                        });
                    }
                    Err(failure) => working.outcome = Some(Err(failure.text())),
                }
            }
            Work::Files {
                files,
                open,
                done,
                nothing,
                task,
                gate,
                stopped,
            } => {
                let Some(result) = task.poll() else {
                    if waited(*stopped, STOP_WAIT) && gate.give_up() {
                        working.work = None;
                        working.outcome = Some(Err(Text::VersionControlStopped.plain().into()));
                        self.version_control.request();
                    }
                    return;
                };
                let (files, open) = (std::mem::take(files), std::mem::take(open));
                let (done, nothing) = (std::mem::take(done), std::mem::take(nothing));
                working.work = None;
                match discard::ended(result) {
                    // No file of the project was touched.
                    Ok(None) => {
                        working.ticked.clear();
                        working.outcome = Some(Ok(nothing));
                    }
                    Ok(Some(kept)) => {
                        working.ticked.clear();
                        working.outcome = Some(match kept.left {
                            None => Ok(done),
                            Some(folder) => Err(format!(
                                "{done}\n{}",
                                Text::VersionControlLeft
                                    .plain()
                                    .replace("{folder}", &folder.display().to_string())
                            )),
                        });
                        self.files_replaced(&files, &open);
                    }
                    Err(failure) => working.outcome = Some(Err(failure.text())),
                }
            }
        }
        self.version_control.request();
    }

    /// The questions, drawn above everything else.
    pub(in crate::scene_editor) fn version_control_dialogs(&mut self, ctx: &egui::Context) {
        self.poll_version_control_work();
        if let Some(Work::Files { task, stopped, .. }) = &mut self.version_control_pane.working.work
        {
            if discard::wait(ctx) {
                task.stop();
                stopped.get_or_insert_with(Instant::now);
            }
            if stopped.is_some() {
                ctx.request_repaint_after(STOP_WAIT / 4);
            }
            return;
        }
        if let Some(Work::Commit {
            stopped: Some(_), ..
        }) = &self.version_control_pane.working.work
        {
            ctx.request_repaint_after(COMMIT_STOP_WAIT / 8);
        }
        let Some(dialog) = self.version_control_pane.working.dialog.take() else {
            return;
        };
        let focus = !std::mem::replace(&mut self.version_control_pane.working.focused, true);
        match dialog {
            Dialog::Discard(question) => self.discard_question(ctx, question, focus),
            Dialog::Kept(list) => self.discarded_files(ctx, list, focus),
            Dialog::Unsaved(wanted, scenes) => {
                let labels = [
                    Text::VersionControlCancel,
                    Text::VersionControlCommitSaved,
                    Text::VersionControlSaveAll,
                ];
                let shown = ask(ctx, "version_control_unsaved", labels, focus, |ui| {
                    ui_kit::dialog_heading(ui, Text::VersionControlUnsaved.plain());
                    ui.label(Text::VersionControlUnsavedBody.plain());
                    names(ui, "version_control_unsaved_names", &scenes);
                });
                #[cfg(test)]
                self.version_control_pane.drawn.extend(shown.drawn);
                match shown.answer {
                    Some(Answer::Close) => {}
                    Some(Answer::Second) => self.start_commit(ctx, wanted, None),
                    Some(Answer::Primary) => {
                        let saved = self.save_open_scenes() && self.unsaved_documents().is_empty();
                        self.version_control_pane.working.outcome = Some(if saved {
                            Ok(Text::VersionControlSaved.plain().into())
                        } else {
                            Err(Text::VersionControlNotSaved.plain().into())
                        });
                        self.version_control.request();
                    }
                    None => {
                        self.version_control_pane.working.dialog =
                            Some(Dialog::Unsaved(wanted, scenes));
                    }
                }
            }
            Dialog::Hooks(wanted, hooks) => {
                let labels = [
                    Text::VersionControlCancel,
                    Text::VersionControlRunHooks,
                    Text::VersionControlRunHooks,
                ];
                let list: Vec<String> = hooks
                    .names
                    .iter()
                    .map(|(event, runs)| format!("{event}: {runs}"))
                    .collect();
                let shown = ask(ctx, "version_control_hooks", labels, focus, |ui| {
                    ui_kit::dialog_heading(ui, Text::VersionControlHooks.plain());
                    ui.label(Text::VersionControlHooksBody.plain());
                    names(ui, "version_control_hook_names", &list);
                    let again = if hooks.lasting {
                        Text::VersionControlHooksAgain
                    } else {
                        Text::VersionControlHooksEach
                    };
                    ui.weak(again.plain());
                });
                #[cfg(test)]
                self.version_control_pane.drawn.extend(shown.drawn);
                match shown.answer {
                    Some(Answer::Close) => {
                        self.version_control_pane.working.outcome =
                            Some(Ok(Text::VersionControlNoHooksRun.plain().into()));
                    }
                    Some(_) => {
                        let project = project_directory(&self.path).to_path_buf();
                        // An answer that cannot be kept holds this once.
                        if hooks.lasting {
                            if let Err(error) =
                                self.workspace.approve_hooks(&project, &hooks.fingerprint)
                            {
                                self.error = Some(error);
                            }
                        }
                        self.start_commit(ctx, wanted, Some(hooks.fingerprint));
                    }
                    None => {
                        self.version_control_pane.working.dialog =
                            Some(Dialog::Hooks(wanted, hooks));
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scene_editor) enum Answer {
    /// Cancel, Escape or a click beside the question.
    Close,
    Second,
    Primary,
}

pub(in crate::scene_editor) struct Shown {
    pub answer: Option<Answer>,
    #[cfg(test)]
    pub drawn: Vec<(String, egui::Id)>,
}

/// A list of names in a question, scrolling when it is long.
pub(in crate::scene_editor) fn names(ui: &mut egui::Ui, id: &str, names: &[String]) {
    ui.add_space(4.0);
    let height = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(180.0)
        .auto_shrink([false, true])
        .show_rows(ui, height, names.len(), |ui, range| {
            for name in &names[range] {
                ui.add(egui::Label::new(name).truncate());
            }
        });
    ui.add_space(4.0);
}

/// A question with Cancel, a second answer when it differs from the first,
/// and the first answer.
pub(in crate::scene_editor) fn ask(
    ctx: &egui::Context,
    id: &str,
    labels: [Text; 3],
    focus: bool,
    body: impl FnOnce(&mut egui::Ui),
) -> Shown {
    ask_with_tips(ctx, id, labels, [None; 3], focus, body)
}

/// The same, with a hover tip for each answer that has one.
pub(in crate::scene_editor) fn ask_with_tips(
    ctx: &egui::Context,
    id: &str,
    [cancel, second, primary]: [Text; 3],
    [cancel_tip, second_tip, primary_tip]: [Option<Text>; 3],
    focus: bool,
    body: impl FnOnce(&mut egui::Ui),
) -> Shown {
    let mut answer = None;
    #[cfg(test)]
    let mut drawn = Vec::new();
    let modal = egui::Modal::new(egui::Id::unique(id))
        .frame(editor_theme::dialog_frame(ctx))
        .show(ctx, |ui| {
            let room = ctx.content_rect().width() - 2.0 * ui_kit::tokens::SPACE_XL;
            ui.set_width(room.clamp(260.0, 460.0));
            body(ui);
            let mut labels = vec![cancel.plain()];
            let mut tips = vec![cancel_tip];
            if second.plain() != primary.plain() {
                labels.push(second.plain());
                tips.push(second_tip);
            }
            labels.push(primary.plain());
            tips.push(primary_tip);
            let count = labels.len();
            ui_kit::dialog_footer(ui, &labels.clone(), |ui| {
                for (index, label) in labels.into_iter().enumerate() {
                    let last = index + 1 == count;
                    let button = if last {
                        ui_kit::primary_button(ui, label)
                    } else {
                        ui_kit::button(ui, label)
                    };
                    let button = match tips[index] {
                        Some(tip) => button.on_hover_text(tip.plain()),
                        None => button,
                    };
                    // Enter gives the answer that changes nothing.
                    if index == 0 && focus {
                        button.request_focus();
                        ctx.request_repaint();
                    }
                    #[cfg(test)]
                    drawn.push((label.to_owned(), button.id));
                    if button.clicked() {
                        answer = Some(match index {
                            0 => Answer::Close,
                            _ if last => Answer::Primary,
                            _ => Answer::Second,
                        });
                    }
                }
            });
        });
    if answer.is_none() && modal.should_close() {
        answer = Some(Answer::Close);
    }
    Shown {
        answer,
        #[cfg(test)]
        drawn,
    }
}
