//! Discard and Discarded Files in Window → Version Control. Discard takes
//! the ticked files back to the last commit after a question that names
//! them; Discarded Files lists the copies it kept and puts one back. The
//! exchange is in `version_control/kept.rs`.
use super::super::parked_document::ParkedDocument;
use super::super::{project_directory, ComponentWorkspace};
use super::work::{ask, names, Answer, Dialog, Work};
use super::{history::when, wrapped};
use crate::scene_editor::version_control::{
    self, Discard, Failure, FileStatus, Kept, Status, Task,
};
use crate::{build_size, editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ComponentSession;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// What the question before a discard names.
#[derive(Clone)]
pub(super) struct Question {
    files: Vec<String>,
    listed: Arc<Status>,
    /// The ticked rows in words.
    lines: Vec<String>,
    /// Open scenes among the files with unsaved work.
    unsaved: Vec<String>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

impl ComponentWorkspace {
    /// Where this project's discarded files are kept.
    fn discarded_folder(&self) -> Result<PathBuf, String> {
        #[cfg(test)]
        if let Some(store) = &self.version_control_pane.working.store {
            return Ok(store.clone());
        }
        let root = crate::recovery_ui::RecoveryUi::directory()?;
        version_control::kept_folder(&root, project_directory(&self.path))
            .map_err(|error| error.to_string())
    }

    pub(super) fn ask_to_discard(&mut self) {
        let Some(status) = self.version_control.status().cloned() else {
            return;
        };
        let working = &mut self.version_control_pane.working;
        working.outcome = None;
        let files = working.files(&status);
        // Prefab Mode, Play, a window with work of its own: each holds
        // something that the files would change under.
        if !self.can_switch_scenes() {
            let text = Text::VersionControlFinishFirst.plain().into();
            self.version_control_pane.working.outcome = Some(Err(text));
            return;
        }
        let open = self.open_files();
        let chosen: HashSet<&str> = files.iter().map(String::as_str).collect();
        // A scene without a file in the last commit, also one that Git was
        // told has moved, has nothing to open again.
        let gone = status.changes.iter().find(|change| {
            matches!(change.kind, FileStatus::New | FileStatus::Renamed)
                && chosen.contains(change.path.as_str())
                && open.contains(&change.path)
        });
        if let Some(gone) = gone {
            let text = Text::VersionControlCloseScene
                .plain()
                .replace("{file}", &gone.path);
            self.version_control_pane.working.outcome = Some(Err(text));
            return;
        }
        let mut unsaved = self.unsaved_scenes();
        // The project opens again after its settings went back, and then
        // every open scene is read from its file.
        if !files.iter().any(|file| file == SETTINGS) {
            unsaved.retain(|file| chosen.contains(file.as_str()));
        } else if unsaved.iter().any(|file| !chosen.contains(file.as_str())) {
            let text = Text::VersionControlSaveFirst.plain().into();
            self.version_control_pane.working.outcome = Some(Err(text));
            return;
        }
        let mut lines = Vec::new();
        for change in &status.changes {
            if !chosen.contains(change.path.as_str()) {
                continue;
            }
            let mut line =
                |text: Text, path: &str| lines.push(text.plain().replace("{file}", path));
            match change.kind {
                FileStatus::New | FileStatus::Renamed => {
                    line(Text::VersionControlWillGo, &change.path);
                }
                FileStatus::Deleted => line(Text::VersionControlWillReturn, &change.path),
                _ => line(Text::VersionControlWillRevert, &change.path),
            }
            if let Some(from) = &change.from {
                line(Text::VersionControlWillReturn, from);
            }
        }
        self.version_control_pane
            .working
            .ask(Dialog::Discard(Question {
                files,
                listed: status,
                lines,
                unsaved,
            }));
    }

    /// The files of the open scenes, the active one first.
    fn open_files(&self) -> Vec<String> {
        let others = self.open_scenes.others.iter();
        std::iter::once(self.active_file().to_owned())
            .chain(others.map(|scene| scene.file().to_owned()))
            .collect()
    }

    /// Every open scene with its revision.
    fn open_revisions(&self) -> Vec<(String, u64)> {
        let others = self.open_scenes.others.iter();
        std::iter::once((self.active_file().to_owned(), self.session.revision()))
            .chain(others.map(|scene| (scene.file().to_owned(), scene.document.session.revision())))
            .collect()
    }

    pub(super) fn discard_question(
        &mut self,
        ctx: &egui::Context,
        question: Question,
        focus: bool,
    ) {
        let labels = [
            Text::VersionControlCancel,
            Text::VersionControlDiscardNow,
            Text::VersionControlDiscardNow,
        ];
        let shown = ask(ctx, "version_control_discard", labels, focus, |ui| {
            ui_kit::dialog_heading(ui, Text::VersionControlDiscardTitle.plain());
            ui.label(Text::VersionControlDiscardBody.plain());
            names(ui, "version_control_discard_names", &question.lines);
            if !question.unsaved.is_empty() {
                ui_kit::status_warning(ui, Text::VersionControlDiscardUnsaved.plain());
                names(ui, "version_control_discard_unsaved", &question.unsaved);
            }
            ui.weak(Text::VersionControlDiscardKept.plain());
        });
        #[cfg(test)]
        self.version_control_pane.drawn.extend(shown.drawn);
        match shown.answer {
            Some(Answer::Close) => {}
            Some(_) => {
                if let Err(error) = self.start_discard(ctx, question) {
                    self.version_control_pane.working.outcome = Some(Err(error));
                }
            }
            None => self.version_control_pane.working.dialog = Some(Dialog::Discard(question)),
        }
    }

    fn start_discard(&mut self, ctx: &egui::Context, question: Question) -> Result<(), String> {
        let git = self.version_control.git.clone().ok_or_else(String::new)?;
        // Another scene may have been edited while the question was open.
        let mut unsaved_now = self.unsaved_scenes();
        unsaved_now.retain(|file| question.files.contains(file));
        if !self.can_switch_scenes() || unsaved_now != question.unsaved {
            return Err(Text::VersionControlFinishFirst.plain().into());
        }
        let mut unsaved = Vec::new();
        for file in &question.unsaved {
            let scene = if file == self.active_file() {
                self.session.shared_scene()
            } else {
                let other = self.open_scenes.others.iter();
                other
                    .into_iter()
                    .find(|scene| scene.file() == file)
                    .map(|scene| scene.document.session.shared_scene())
                    .ok_or_else(|| Text::VersionControlFinishFirst.plain().to_owned())?
            };
            let mut text = Vec::new();
            scene
                .write_json(&mut text)
                .map_err(|error| error.to_string())?;
            unsaved.push((file.clone(), text));
        }
        let store = self.discarded_folder()?;
        let project = project_directory(&self.path).to_path_buf();
        let request = Discard {
            files: question.files.clone(),
            listed: Some(question.listed),
            unsaved,
            time: now(),
        };
        let task = Task::start("git-discard", ctx, move |cancelled| {
            git.discard(&project, &store, &request, cancelled)
        });
        self.version_control_pane.working.work = Some(Work::Files {
            files: question.files,
            open: self.open_revisions(),
            done: Text::VersionControlDiscarded,
            task,
        });
        Ok(())
    }

    pub(super) fn show_discarded_files(&mut self) {
        let working = &mut self.version_control_pane.working;
        working.outcome = None;
        match self.discarded_folder() {
            Ok(folder) => self
                .version_control_pane
                .working
                .ask(Dialog::Kept(version_control::kept_list(&folder))),
            Err(error) => self.version_control_pane.working.outcome = Some(Err(error)),
        }
    }

    pub(super) fn discarded_files(&mut self, ctx: &egui::Context, all: Vec<Kept>, focus: bool) {
        let labels = [
            Text::VersionControlClose,
            Text::VersionControlOpenFolder,
            Text::VersionControlOpenFolder,
        ];
        let mut chosen = None;
        #[cfg(test)]
        let mut drawn = Vec::new();
        let shown = ask(ctx, "version_control_kept", labels, focus, |ui| {
            ui_kit::dialog_heading(ui, Text::VersionControlKept.plain());
            ui.label(Text::VersionControlKeptBody.plain());
            if all.is_empty() {
                wrapped(ui, Text::VersionControlKeptNone.plain());
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("version_control_kept_list")
                .max_height(320.0)
                .show(ui, |ui| {
                    for (index, kept) in all.iter().enumerate() {
                        ui.separator();
                        ui.horizontal(|ui| {
                            let count = kept.files.len() + kept.unsaved.len() + kept.staged.len();
                            let line = Text::VersionControlKeptLine
                                .plain()
                                .replace("{time}", &when(kept.time))
                                .replace("{count}", &count.to_string())
                                .replace("{size}", &build_size::size(kept.bytes()));
                            ui.label(line);
                            let restore = ui_kit::button(ui, Text::VersionControlRestore.plain())
                                .on_hover_text(Text::VersionControlRestoreTip.plain());
                            #[cfg(test)]
                            drawn.push((format!("restore {index}"), restore.id));
                            if restore.clicked() {
                                chosen = Some(index);
                            }
                        });
                        let files = kept.files.iter().map(|file| file.path.clone());
                        let unsaved = kept.unsaved.iter().map(|file| {
                            Text::VersionControlKeptUnsaved
                                .plain()
                                .replace("{file}", file)
                        });
                        let staged = kept.staged.iter().map(|file| {
                            Text::VersionControlKeptStaged
                                .plain()
                                .replace("{file}", file)
                        });
                        let returned = kept.returned.iter().map(|file| {
                            Text::VersionControlKeptReturned
                                .plain()
                                .replace("{file}", &file.path)
                        });
                        let mut lines: Vec<String> =
                            files.chain(returned).chain(unsaved).chain(staged).collect();
                        let more = lines.len().saturating_sub(8);
                        lines.truncate(8);
                        for line in lines {
                            ui.add(egui::Label::new(egui::RichText::new(line).weak()).truncate());
                        }
                        if more > 0 {
                            let text = Text::VersionControlKeptMore.plain();
                            ui.weak(text.replace("{count}", &more.to_string()));
                        }
                    }
                });
        });
        #[cfg(test)]
        {
            self.version_control_pane.drawn.extend(shown.drawn);
            self.version_control_pane.drawn.extend(drawn);
        }
        if let Some(index) = chosen {
            if let Err(error) = self.start_restore(ctx, all[index].clone()) {
                self.version_control_pane.working.outcome = Some(Err(error));
            }
            return;
        }
        match shown.answer {
            Some(Answer::Close) => {}
            Some(_) => {
                // The folder is there once something was discarded.
                let opened = self.discarded_folder().and_then(|folder| {
                    std::fs::create_dir_all(&folder)
                        .and_then(|()| crate::platform::build::open_folder(&folder))
                        .map_err(|error| error.to_string())
                });
                if let Err(error) = opened {
                    self.version_control_pane.working.outcome = Some(Err(error));
                }
            }
            None => self.version_control_pane.working.dialog = Some(Dialog::Kept(all)),
        }
    }

    fn start_restore(&mut self, ctx: &egui::Context, kept: Kept) -> Result<(), String> {
        let mut files: Vec<String> = kept.files.iter().map(|file| file.path.clone()).collect();
        let open = self.open_files();
        if let Some(gone) = kept.returned.iter().find(|file| open.contains(&file.path)) {
            return Err(Text::VersionControlCloseScene
                .plain()
                .replace("{file}", &gone.path));
        }
        files.extend(kept.returned.iter().map(|file| file.path.clone()));
        let unsaved = self.unsaved_scenes();
        let settings = files.iter().any(|file| file == SETTINGS);
        // Restoring asks nothing, so it never takes the place of unsaved work.
        if unsaved.iter().any(|file| settings || files.contains(file)) {
            return Err(Text::VersionControlSaveFirst.plain().into());
        }
        if !self.can_switch_scenes() {
            return Err(Text::VersionControlFinishFirst.plain().into());
        }
        let store = self.discarded_folder()?;
        let project = project_directory(&self.path).to_path_buf();
        let time = now();
        let task = Task::start("git-restore", ctx, move |cancelled| {
            version_control::restore(&project, &store, &kept, time, cancelled)
        });
        self.version_control_pane.working.work = Some(Work::Files {
            files,
            open: self.open_revisions(),
            done: Text::VersionControlRestored,
            task,
        });
        Ok(())
    }

    /// Files of the project were replaced: what the editor holds of them is
    /// read again.
    pub(super) fn files_replaced(&mut self, files: &[String], open: &[(String, u64)]) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(watcher) = &self.asset_watcher {
            if let Err(error) = watcher.refresh() {
                self.asset_error = Some(error);
            }
        }
        // An edit made since is in no copy, so its scene stays as it is here.
        let mut edited = self.open_revisions();
        edited.retain(|scene| !open.contains(scene));
        let edited: Vec<String> = edited.into_iter().map(|(file, _)| file).collect();
        let mut problems: Vec<String> = edited
            .iter()
            .map(|file| {
                Text::VersionControlEditedMeanwhile
                    .plain()
                    .replace("{file}", file)
            })
            .collect();
        if problems.is_empty() && files.iter().any(|file| file == SETTINGS) {
            self.version_control_pane.working.reopen = true;
            return;
        }
        let files: Vec<String> = files
            .iter()
            .filter(|file| !edited.contains(file))
            .cloned()
            .collect();
        if files.iter().any(|file| file == self.active_file()) {
            if let Err(error) = self.read_active_scene_again() {
                problems.push(format!("{}: {error}", self.active_file()));
            }
        }
        problems.extend(self.read_open_scenes_again(&files));
        if !problems.is_empty() {
            self.version_control_pane.working.outcome = Some(Err(format!(
                "{}\n{}",
                Text::VersionControlNotReopened.plain(),
                problems.join("\n")
            )));
        }
    }

    /// Open the active scene's file again in its place. Its Undo ends there;
    /// folds, camera and the Agent pane stay.
    fn read_active_scene_again(&mut self) -> Result<(), String> {
        let session = ComponentSession::open(&self.path).map_err(|error| error.to_string())?;
        let past = self.session.revision();
        self.leave_document();
        let mut old = ParkedDocument::opened(session);
        self.swap_document(&mut old);
        #[cfg(any(target_os = "linux", windows))]
        std::mem::swap(&mut self.agent_panel, &mut old.agent);
        std::mem::swap(&mut self.collapsed_objects, &mut old.collapsed_objects);
        std::mem::swap(&mut self.scene_view, &mut old.scene_view);
        self.session.continue_past(past);
        let mut others = std::mem::take(&mut self.open_scenes.others);
        Self::end_moves_with(&old.session, &mut self.session, &mut others);
        self.open_scenes.others = others;
        self.reset_document_views();
        #[cfg(any(target_os = "linux", windows))]
        self.settle_active_scene();
        Ok(())
    }

    /// The project's settings were replaced: open the project again.
    pub(in crate::scene_editor) fn version_control_reopens(&mut self) -> bool {
        std::mem::take(&mut self.version_control_pane.working.reopen)
    }
}

/// The project's settings, which the editor holds in many places.
const SETTINGS: &str = rot_scene::input::PROJECT_SETTINGS_FILE;

pub(super) fn ended(
    result: Option<Result<Option<Kept>, Failure>>,
) -> Result<Option<Kept>, Failure> {
    result.unwrap_or_else(|| Err(Failure::Failed(Text::VersionControlEnded.plain().into())))
}

/// Drawn over everything while files are exchanged. True when the person
/// pressed Stop, which ends the work as long as no file was replaced.
pub(super) fn wait(ctx: &egui::Context) -> bool {
    egui::Modal::new(egui::Id::unique("version_control_wait"))
        .frame(editor_theme::dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(260.0);
            ui.label(Text::VersionControlExchanging.plain());
            ui_kit::button(ui, Text::VersionControlStop.plain())
                .on_hover_text(Text::VersionControlStopFilesTip.plain())
                .clicked()
        })
        .inner
}
