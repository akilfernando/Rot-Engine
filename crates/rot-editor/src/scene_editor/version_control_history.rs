//! History in Window → Version Control: the commits of the project or of
//! one file, and what each changed. Reading only.
use super::{file_label, list, side_panel, wrapped, Shown};
use crate::scene_editor::version_control::{
    CommitFile, Details, Failure, Git, History, Now, Subject, Task,
};
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::localization::date::Moment;
use std::path::Path;

/// Commits read at a time.
const PAGE: usize = 1000;

/// Which commits are listed: of which file, how many, and up to which.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    file: Option<String>,
    most: usize,
    head: Option<String>,
}

#[derive(Default)]
pub(super) struct HistoryView {
    /// One file's commits; `None` lists the project's.
    file: Option<String>,
    pages: usize,
    asked: Option<Asked>,
    task: Option<Task<Result<History, Failure>>>,
    result: Option<Result<History, Failure>>,
    /// The chosen commit.
    chosen: Option<String>,
    details_of: Option<String>,
    details_task: Option<Task<Result<Details, Failure>>>,
    details: Option<Result<Details, Failure>>,
    file_at: Option<usize>,
    shown: Shown,
    #[cfg(test)]
    pub(super) drawn: std::collections::HashMap<String, egui::Id>,
}

/// A moment on this computer's clock, to the minute.
pub(super) fn when(seconds: i64) -> String {
    let zone = rot_support::platform::time_zone::local_time_zone();
    let local = seconds.saturating_add(zone.offset_at(seconds).into());
    let mut text = Moment::from_seconds(local).map_or_else(String::new, |time| time.to_string());
    text.truncate("2026-12-30 15:05".len());
    text
}

fn ended<T>(result: Option<Result<T, Failure>>) -> Result<T, Failure> {
    result.unwrap_or_else(|| Err(Failure::Failed(Text::VersionControlEnded.plain().into())))
}

impl HistoryView {
    pub fn show_file(&mut self, file: Option<String>) {
        if self.file != file {
            let drawn = std::mem::take(self);
            self.file = file;
            #[cfg(test)]
            {
                self.drawn = drawn.drawn;
            }
            #[cfg(not(test))]
            drop(drawn);
        }
    }

    /// Asks again for what could not be read. A commit that was read stays
    /// as it is.
    pub fn read_again(&mut self) {
        if matches!(self.result, Some(Err(_))) {
            (self.asked, self.result) = (None, None);
        }
        if matches!(self.details, Some(Err(_))) {
            (self.details_of, self.details) = (None, None);
        }
        if matches!(self.shown.result, Some(Err(_))) {
            self.shown = Shown {
                lines: self.shown.lines,
                ..Shown::default()
            };
        }
    }

    /// As after reads that took too long.
    #[cfg(test)]
    pub fn time_out(&mut self) {
        let late = || Failure::TimedOut(std::time::Duration::from_secs(5));
        self.result = Some(Err(late()));
        self.details = Some(Err(late()));
        self.shown.result = Some(Err(late()));
    }

    fn poll(&mut self, ctx: &egui::Context, git: Option<&Git>, project: &Path, head: Option<&str>) {
        let asked = Asked {
            file: self.file.clone(),
            most: PAGE * self.pages.max(1),
            head: head.map(str::to_owned),
        };
        if self.asked.as_ref() != Some(&asked) {
            self.asked = Some(asked.clone());
            self.task = git.cloned().map(|git| {
                let project = project.to_path_buf();
                Task::start("git-history", ctx, move |cancelled| {
                    git.history(&project, asked.file.as_deref(), asked.most, cancelled)
                })
            });
        }
        if let Some(result) = self.task.as_mut().and_then(Task::poll) {
            self.task = None;
            self.result = Some(ended(result));
        }
        // The chosen commit is found in the list, once that is here.
        if self.details_of != self.chosen && matches!(self.result, Some(Ok(_))) {
            self.details_of = self.chosen.clone();
            self.details = None;
            self.file_at = None;
            let commit = self.chosen.as_ref().and_then(|chosen| {
                let commits = &self.result.as_ref()?.as_ref().ok()?.commits;
                commits.iter().find(|commit| commit.id == *chosen).cloned()
            });
            self.details_task = git.cloned().zip(commit).map(|(git, commit)| {
                let project = project.to_path_buf();
                Task::start("git-commit-files", ctx, move |cancelled| {
                    git.details(&project, &commit, cancelled)
                })
            });
        }
        if let Some(result) = self.details_task.as_mut().and_then(Task::poll) {
            self.details_task = None;
            let details = ended(result);
            // The file whose history this is, or the only one.
            self.file_at = details.as_ref().ok().and_then(|details| {
                let of_file = |file: &CommitFile| Some(&file.path) == self.file.as_ref();
                details
                    .files
                    .iter()
                    .position(of_file)
                    .or((details.files.len() == 1).then_some(0))
            });
            self.details = Some(details);
        }
        let subject = match (&self.details, self.file_at) {
            (Some(Ok(details)), Some(at)) => details.files.get(at).map(|file| Subject {
                old: file.old.clone(),
                path: file.path.clone(),
                new: Now::Commit(file.new.clone()),
                staged: false,
            }),
            _ => None,
        };
        self.shown.want(ctx, git, project, subject, 0);
        self.shown.poll(ctx);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, git: Option<&Git>, project: &Path, head: Option<&str>) {
        self.poll(ui.ctx(), git, project, head);
        if let Some(file) = self.file.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    Text::VersionControlHistoryOf
                        .plain()
                        .replace("{file}", &file),
                );
                let all = ui
                    .small_button(Text::VersionControlWholeProject.plain())
                    .on_hover_text(Text::VersionControlWholeProjectTip.plain());
                #[cfg(test)]
                self.drawn.insert("whole".into(), all.id);
                if all.clicked() {
                    self.show_file(None);
                }
            });
        }
        let history = match &self.result {
            None => {
                ui_kit::empty_state(ui, Text::VersionControlReading.plain(), None);
                return;
            }
            Some(Err(failure)) => {
                ui_kit::empty_state(ui, &failure.text(), None);
                return;
            }
            Some(Ok(history)) if history.commits.is_empty() => {
                ui_kit::empty_state(ui, Text::VersionControlNoCommits.plain(), None);
                return;
            }
            Some(Ok(history)) => history,
        };
        if history.more {
            ui.horizontal_wrapped(|ui| {
                let count = history.commits.len().to_string();
                ui.weak(
                    Text::VersionControlNewest
                        .plain()
                        .replace("{count}", &count),
                );
                if ui
                    .add_enabled(
                        self.task.is_none(),
                        egui::Button::new(Text::VersionControlOlder.plain()).small(),
                    )
                    .on_hover_text(Text::VersionControlOlderTip.plain())
                    .clicked()
                {
                    self.pages = self.pages.max(1) + 1;
                }
            });
        }
        let chosen = self
            .chosen
            .as_ref()
            .and_then(|chosen| history.commits.iter().position(|c| c.id == *chosen));
        #[cfg(test)]
        let drawn = &mut self.drawn;
        let mut now = chosen;
        side_panel("version_control_history", ui.available_size()).show(ui, |ui| {
            now = list(
                ui,
                "version_control_commits",
                history.commits.len(),
                chosen,
                |ui, index, selected| {
                    let commit = &history.commits[index];
                    let size = [ui.available_width(), ui.spacing().interact_size.y];
                    let when = when(commit.time);
                    let response = ui.add_sized(
                        size,
                        egui::Button::selectable(selected, &commit.subject)
                            .shortcut_text(&when)
                            .truncate()
                            .sense(egui::Sense::CLICK),
                    );
                    #[cfg(test)]
                    drawn.insert(commit.subject.clone(), response.id);
                    response.on_hover_ui(|ui| {
                        ui.label(&commit.subject);
                        ui.weak(format!("{}, {when}", commit.author));
                    })
                },
            );
        });
        let commit = chosen.map(|at| history.commits[at].clone());
        if now != chosen {
            self.chosen = now.map(|now| history.commits[now].id.clone());
            ui.ctx().request_repaint();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)))
            .show(ui, |ui| {
                let Some(commit) = commit else {
                    ui.weak(Text::VersionControlPickCommit.plain());
                    return;
                };
                let id = commit.id.get(..10).unwrap_or(&commit.id);
                wrapped(
                    ui,
                    &format!("{}, {}, {id}", commit.author, when(commit.time)),
                );
                match &self.details {
                    None => {
                        ui.weak(Text::VersionControlReading.plain());
                    }
                    Some(Err(failure)) => {
                        ui_kit::status_warning(ui, &failure.text());
                    }
                    Some(Ok(details)) => {
                        egui::ScrollArea::vertical()
                            .id_salt("version_control_message")
                            .max_height((ui.available_height() * 0.25).max(40.0))
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(&details.message).wrap());
                            });
                        ui.separator();
                        self.file_at = files_ui(
                            ui,
                            details,
                            self.file_at,
                            #[cfg(test)]
                            &mut self.drawn,
                        );
                        self.shown.ui(ui);
                    }
                }
            });
    }
}

/// The files of a commit, few at a time above the difference.
fn files_ui(
    ui: &mut egui::Ui,
    details: &Details,
    chosen: Option<usize>,
    #[cfg(test)] drawn: &mut std::collections::HashMap<String, egui::Id>,
) -> Option<usize> {
    if details.files.is_empty() {
        wrapped(ui, Text::VersionControlNoFiles.plain());
        return None;
    }
    if details.more {
        let text = Text::VersionControlMoreFiles
            .plain()
            .replace("{count}", &details.files.len().to_string());
        ui_kit::status_warning(ui, &text);
    }
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let height = (details.files.len() as f32 * row).min((ui.available_height() * 0.4).max(row));
    let mut now = chosen;
    ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
        ui.set_min_height(height);
        now = list(
            ui,
            "version_control_commit_files",
            details.files.len(),
            chosen,
            |ui, index, selected| {
                let file = &details.files[index];
                let label = file_label(ui, file.kind, &file.path);
                let size = [ui.available_width(), ui.spacing().interact_size.y];
                let response = ui.add_sized(
                    size,
                    egui::Button::selectable(selected, label)
                        .truncate()
                        .sense(egui::Sense::CLICK),
                );
                let name = format!("{}, {}", file.path, file.kind.label());
                ui_kit::name_control(&response, egui::Role::Button, &name, None);
                #[cfg(test)]
                drawn.insert(format!("commit {}", file.path), response.id);
                response.on_hover_ui(|ui| {
                    ui.label(format!("{}: {}", file.kind.label(), file.path));
                    if let Some(from) = &file.from {
                        ui.label(
                            Text::VersionControlMovedFrom
                                .plain()
                                .replace("{path}", from),
                        );
                    }
                })
            },
        );
    });
    let line = ui.min_rect().bottom();
    ui.painter().hline(
        ui.max_rect().x_range(),
        line + 1.0,
        egui::Stroke::new(1.0, editor_theme::colors(ui).divider),
    );
    ui.add_space(4.0);
    now
}
