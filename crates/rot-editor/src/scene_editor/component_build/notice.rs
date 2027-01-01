//! Build progress and the last result live in the workspace status bar.
//! Its details open in a modal only when the creator asks for them.
use super::{BuildOutcome, BuildUi};
use crate::build_size::size;
use crate::{
    editor_theme,
    strings::Text,
    ui_kit::{
        self,
        tokens::{CONTROL_HEIGHT, ICON, MIN_HIT, SPACE_L, SPACE_S, TEXT_SMALL},
    },
};
use eframe::egui;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// A cancelled build's line stays this long (UX-STANDARDS §5, Toast).
const CANCELLED_FOR: Duration = Duration::from_secs(4);
const STATUS_BUTTON_WIDTH: f32 = 106.0;
const REPORT_WIDTH: f32 = 520.0;

/// The step a running build is on, shared with the worker as a `u8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum BuildStage {
    Preparing,
    CookingScenes,
    CopyingPlayer,
    RunningScripts,
    CompressingArchive,
    Finishing,
}

impl BuildStage {
    pub(super) const ALL: [Self; 6] = [
        Self::Preparing,
        Self::CookingScenes,
        Self::CopyingPlayer,
        Self::RunningScripts,
        Self::CompressingArchive,
        Self::Finishing,
    ];

    pub(super) fn load(value: &AtomicU8) -> Self {
        Self::ALL
            .get(usize::from(value.load(Ordering::Relaxed)))
            .copied()
            .unwrap_or(Self::Preparing)
    }

    pub(super) fn text(self) -> Text {
        match self {
            Self::Preparing => Text::Building,
            Self::CookingScenes => Text::BuildCookingScenes,
            Self::CopyingPlayer => Text::BuildCopyingPlayer,
            Self::RunningScripts => Text::BuildRunningScripts,
            Self::CompressingArchive => Text::BuildCompressingArchive,
            Self::Finishing => Text::BuildFinishing,
        }
    }
}

/// What the build status shows this frame.
#[derive(Debug, PartialEq)]
pub(in crate::scene_editor) enum Notice<'a> {
    Running {
        stage: Text,
        seconds: u64,
        can_cancel: bool,
    },
    Finished {
        seconds: u64,
        destination: &'a Path,
        archive: bool,
    },
    Cancelled {
        remaining: Duration,
    },
    Failed(Text),
}

#[derive(Default, PartialEq)]
pub(super) enum ResultReport {
    #[default]
    Closed,
    Opening,
    Open,
    RestoreFocus,
}

fn report_id() -> egui::Id {
    egui::Id::unique("rot_build_report")
}

impl BuildUi {
    pub(in crate::scene_editor) fn notice(&self) -> Option<Notice<'_>> {
        if let (Some(worker), Some((stage, can_cancel))) = (&self.worker, self.progress()) {
            return Some(Notice::Running {
                stage,
                seconds: worker.started.elapsed().as_secs(),
                can_cancel,
            });
        }
        if self.result_dismissed {
            return None;
        }
        match self.outcome.as_ref()? {
            BuildOutcome::Built | BuildOutcome::Launched | BuildOutcome::LaunchFailed(_) => {
                self.finished_notice()
            }
            BuildOutcome::Cancelled => CANCELLED_FOR
                .checked_sub(self.ended.as_ref()?.at.elapsed())
                .filter(|remaining| !remaining.is_zero())
                .map(|remaining| Notice::Cancelled { remaining }),
            BuildOutcome::Failed(failure) => Some(Notice::Failed(failure.kind.feedback().1)),
        }
    }

    fn finished_notice(&self) -> Option<Notice<'_>> {
        Some(Notice::Finished {
            seconds: Self::finished_seconds(self.ended.as_ref()?.elapsed),
            destination: self.destination()?,
            archive: self.folder.is_none(),
        })
    }

    pub(in crate::scene_editor) fn report_open(&self) -> bool {
        matches!(
            self.result_report,
            ResultReport::Opening | ResultReport::Open
        )
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn finish_test_build(&mut self, destination: &Path) {
        std::fs::create_dir_all(destination).unwrap();
        let sender = tests::running(self);
        sender
            .send(Ok(super::BuildArtifact::Folder(super::FolderArtifact {
                path: destination.to_owned(),
                directory: super::host_build::PublishedFolder::fixture(destination).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        self.poll();
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn start_test_build(&mut self) -> impl FnOnce(&mut Self) {
        let sender = tests::running(self);
        move |build| {
            sender.send(Err(super::PublishError::Cancelled)).unwrap();
            build.poll();
        }
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn fail_test_build(
        &mut self,
        destination: &Path,
        request_id: Option<u64>,
    ) {
        self.path = Some(destination.display().to_string());
        self.startup = Some(super::StartupSelection::prepare(
            super::super::project_startup::Observation::read(destination.parent().unwrap()),
        ));
        let sender = tests::running(self);
        self.worker.as_mut().unwrap().request_id = request_id;
        sender
            .send(Err(super::BuildFailureKind::BuildFailed
                .detail("Private fixture build error")
                .into()))
            .unwrap();
        self.poll();
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn fail_test_launch(&mut self, destination: &Path) {
        self.finish_test_build(destination);
        self.outcome = Some(BuildOutcome::LaunchFailed(
            super::BuildFailureKind::LaunchFailed
                .detail("Private player launch diagnostic. ".repeat(30)),
        ));
        self.built_development = true;
        self.log_path = Some(destination.join("player.log"));
        self.warnings = (0..30).map(|i| format!("Private warning {i}")).collect();
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn expire_test_cancellation(&mut self) {
        self.ended.as_mut().unwrap().at -= CANCELLED_FOR;
    }

    pub(in crate::scene_editor) fn close_report_for_exit(&mut self) {
        self.result_report = ResultReport::Closed;
    }

    pub(in crate::scene_editor) fn show_result_status(&mut self, ui: &mut egui::Ui, compact: bool) {
        let Some(notice) = self.notice() else {
            return;
        };
        let gap = ui.spacing().item_spacing.x;
        let button_width = if compact {
            MIN_HIT
        } else {
            STATUS_BUTTON_WIDTH
        };
        match notice {
            Notice::Running {
                stage,
                seconds,
                can_cancel,
            } => {
                if ui.available_width() >= 200.0 {
                    ui.add(egui::Spinner::new().size(ICON));
                }
                let elapsed = seconds_text(Text::BuildElapsed.plain(), seconds);
                let elapsed_text = egui::RichText::new(&elapsed).size(TEXT_SMALL);
                let elapsed_width = egui::WidgetText::from(elapsed_text.clone())
                    .into_galley(ui, None, f32::INFINITY, egui::TextStyle::Small)
                    .size()
                    .x;
                status_label(ui, stage.plain(), button_width + elapsed_width + 2.0 * gap);
                ui.label(elapsed_text);
                let cancel = ui
                    .add_enabled_ui(can_cancel, |ui| {
                        status_button(ui, Text::BuildCancel, compact.then_some("×"))
                    })
                    .inner
                    .on_disabled_hover_text(stage.plain());
                if cancel.clicked() {
                    self.cancel_progress();
                }
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
            Notice::Finished { seconds, .. } => {
                let label = self.result_label(seconds);
                status_label(ui, &label, button_width + MIN_HIT + 2.0 * gap);
                let details = status_button(ui, self.report_title(), compact.then_some("⋯"));
                self.restore_status_focus(&details);
                if details.clicked() {
                    self.result_report = ResultReport::Opening;
                }
                self.show_dismiss(ui);
            }
            Notice::Cancelled { remaining } => {
                status_label(ui, Text::BuildCancelled.plain(), 0.0);
                ui.ctx().request_repaint_after(remaining);
            }
            Notice::Failed(label) => {
                let width = MIN_HIT + gap;
                let reserved = if self.failure_hidden && self.path.is_some() {
                    width + button_width + gap
                } else {
                    width
                };
                ui_kit::status_bar_label(
                    ui,
                    label.plain(),
                    editor_theme::colors(ui).error,
                    reserved,
                )
                .on_hover_text(label.plain());
                if self.failure_hidden && self.path.is_some() {
                    let details = status_button(ui, Text::ErrorDetails, compact.then_some("⋯"));
                    self.restore_status_focus(&details);
                    if details.clicked() {
                        self.failure_hidden = false;
                        self.focus = true;
                        self.details_open = true;
                    }
                }
                self.show_dismiss(ui);
            }
        }
    }

    fn report_title(&self) -> Text {
        if matches!(self.outcome, Some(BuildOutcome::LaunchFailed(_))) {
            Text::ErrorDetails
        } else {
            Text::BuildReport
        }
    }

    fn restore_status_focus(&mut self, button: &egui::Response) {
        if self.result_report != ResultReport::RestoreFocus {
            return;
        }
        match button.ctx.memory(egui::Memory::top_modal_layer) {
            None => {
                self.result_report = ResultReport::Closed;
                button.request_focus();
                button.ctx.request_repaint();
            }
            Some(layer) if layer.id == report_id() || layer.id == super::build_dialog_id() => {
                button.ctx.request_repaint()
            }
            Some(_) => {}
        }
    }

    fn result_label(&self, seconds: u64) -> String {
        match self.outcome {
            Some(BuildOutcome::Launched) => Text::BuildLaunched.plain().to_owned(),
            Some(BuildOutcome::LaunchFailed(_)) => Text::BuildLaunchFailedStatus.plain().to_owned(),
            _ => seconds_text(Text::BuildFinished.plain(), seconds),
        }
    }

    fn show_dismiss(&mut self, ui: &mut egui::Ui) {
        if ui_kit::status_bar_icon(ui, "×", Text::BuildStatusClose.plain()).clicked() {
            self.result_dismissed = true;
            self.retained_failure = None;
            if self.failure_hidden {
                self.close_card();
            }
        }
    }

    /// Draw the requested report. Its backdrop receives dismissal clicks.
    pub(in crate::scene_editor) fn show_report(&mut self, ctx: &egui::Context) -> Option<String> {
        if !self.report_open() {
            return None;
        }
        let Some(Notice::Finished {
            seconds,
            destination,
            archive,
        }) = self.notice()
        else {
            self.result_report = ResultReport::Closed;
            return None;
        };
        let action = if archive {
            Text::BuildShowArchive
        } else {
            Text::BuildOpenFolder
        };
        let modal = egui::Modal::new(report_id()).frame(editor_theme::dialog_frame(ctx));
        let layer = modal.area.layer();
        let top_modal = ctx.memory(egui::Memory::top_modal_layer);
        if top_modal.is_some_and(|top| top != layer) {
            self.result_report = ResultReport::Opening;
            return None;
        }
        let opening = self.result_report == ResultReport::Opening;
        let owns_keys = top_modal == Some(layer) && !opening;
        let report = modal.show(ctx, |ui| {
            let focus_close = opening && !ui.is_sizing_pass();
            let tab = owns_keys
                && ctx.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                        || input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)
                });
            let focused = ctx.memory(|memory| memory.focused());
            if tab {
                // egui recorded the focus direction before the dialog was drawn.
                ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            }
            let screen = ctx.content_rect();
            ui.set_width((screen.width().min(REPORT_WIDTH) - 3.0 * SPACE_L).max(1.0));
            ui_kit::dialog_heading(ui, self.report_title().plain());
            if let Some(error) = self.folder_open_error {
                ui.colored_label(editor_theme::colors(ui).error, error.plain());
            }
            let body_height =
                (screen.height().min(640.0) - 8.0 * CONTROL_HEIGHT).max(CONTROL_HEIGHT);
            ui_kit::dialog_body(ui, "build_report_body", body_height, |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                let title = if matches!(self.outcome, Some(BuildOutcome::Built)) {
                    self.result_label(seconds)
                } else {
                    format!(
                        "{} · {}",
                        self.result_label(seconds),
                        seconds_text(Text::BuildElapsed.plain(), seconds)
                    )
                };
                ui.strong(title);
                let path = destination.display().to_string();
                Self::report_line(ui, &path);
                ui.add_space(SPACE_S);
                self.show_size_report(ui);
                self.show_log_path(ui);
                if let Some(BuildOutcome::LaunchFailed(failure)) = &self.outcome {
                    let (_, _, recovery) = failure.kind.feedback();
                    ui.label(recovery.plain());
                    ui.add(
                        egui::Label::new(egui::RichText::new(&failure.diagnostic).monospace())
                            .wrap()
                            .selectable(true),
                    );
                }
                self.show_warnings(ui);
                let scroll_delta = if owns_keys {
                    ui.input_mut(|input| {
                        if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) {
                            -body_height
                        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) {
                            body_height
                        } else {
                            0.0
                        }
                    })
                } else {
                    0.0
                };
                if scroll_delta != 0.0 {
                    ui.scroll_with_delta_animation(
                        egui::vec2(0.0, scroll_delta),
                        egui::style::ScrollAnimation::none(),
                    );
                }
            });
            ui_kit::dialog_footer(
                ui,
                &[Text::BuildReportClose.plain(), action.plain()],
                |ui| {
                    let close = ui_kit::button(ui, Text::BuildReportClose.plain())
                        .on_hover_text(Text::BuildCloseShortcut.plain());
                    let open = editor_theme::primary_button(ui, action.plain());
                    if focus_close || tab && focused != Some(close.id) {
                        close.request_focus();
                        ctx.request_repaint();
                    } else if tab {
                        open.request_focus();
                        ctx.request_repaint();
                    }
                    editor_theme::paint_focus_ring(ui, &close);
                    (close.clicked(), open.clicked(), focus_close)
                },
            )
        });
        let (close, open, focused_close) = report.inner;
        if focused_close {
            self.result_report = ResultReport::Open;
        }
        if close || report.should_close() {
            self.result_report = ResultReport::RestoreFocus;
            ctx.request_repaint();
        }
        if open {
            self.folder_open_error = self.open_destination().err();
            return self.folder_open_error.map(|error| error.plain().to_owned());
        }
        None
    }
}

fn status_label(ui: &mut egui::Ui, text: &str, reserved: f32) {
    ui_kit::status_bar_label(ui, text, editor_theme::colors(ui).secondary, reserved)
        .on_hover_text(text);
}

fn status_button(ui: &mut egui::Ui, label: Text, compact_icon: Option<&str>) -> egui::Response {
    if let Some(icon) = compact_icon {
        ui_kit::status_bar_icon(ui, icon, label.plain())
    } else {
        let button = ui
            .add(
                egui::Button::new(label.plain())
                    .min_size(egui::vec2(STATUS_BUTTON_WIDTH, CONTROL_HEIGHT)),
            )
            .on_hover_text(label.plain());
        editor_theme::paint_focus_ring(ui, &button);
        button
    }
}

impl BuildUi {
    /// The finished build's size: a Development Build marker, the file count
    /// and total, then the largest files with their sizes.
    fn show_size_report(&self, ui: &mut egui::Ui) {
        let secondary = editor_theme::colors(ui).secondary;
        let mut summary = Vec::new();
        if self.built_development {
            summary.push(Text::BuildDevelopment.plain().to_owned());
        }
        if let Some(report) = &self.size_report {
            summary.push(
                Text::BuildSizeSummary
                    .plain()
                    .replace("{files}", &report.files.to_string())
                    .replace("{size}", &size(report.bytes)),
            );
        }
        if summary.is_empty() {
            return;
        }
        ui.label(egui::RichText::new(summary.join(" · ")).size(TEXT_SMALL));
        let Some(report) = &self.size_report else {
            return;
        };
        if let (files @ 1.., bytes) = report.languages {
            ui.label(
                egui::RichText::new(
                    Text::BuildSizeLanguages
                        .plain()
                        .replace("{files}", &files.to_string())
                        .replace("{size}", &size(bytes)),
                )
                .size(TEXT_SMALL),
            );
        }
        let line = |ui: &mut egui::Ui, name: &str, bytes: u64| {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(64.0, 0.0),
                    egui::Layout::right_to_left(egui::Align::Min),
                    |ui| {
                        ui.label(
                            egui::RichText::new(size(bytes))
                                .size(TEXT_SMALL)
                                .color(secondary),
                        );
                    },
                );
                Self::report_line(ui, name);
            });
        };
        if let Some(addressed) = &report.addressed {
            let text = Text::BuildSizeAddressed.plain();
            let text = text.replace("{files}", &addressed.files.to_string());
            let text = text.replace("{size}", &size(addressed.bytes));
            ui.label(egui::RichText::new(text).size(TEXT_SMALL));
            let (named, more) = addressed.named();
            for (address, bytes) in named {
                line(ui, address, *bytes);
            }
            if more > 0 {
                let text = Text::BuildScenesLeftOutMore.plain();
                Self::report_line(ui, text.replace("{count}", &more.to_string()).trim());
            }
        }
        for (path, bytes) in &report.largest {
            line(ui, path, *bytes);
        }
    }

    /// Where the built game writes its log on this computer.
    fn show_log_path(&self, ui: &mut egui::Ui) {
        if let Some(path) = &self.log_path {
            ui.add_space(SPACE_S);
            Self::report_line(
                ui,
                &Text::BuildLogFile
                    .plain()
                    .replace("{path}", &path.display().to_string()),
            );
        }
    }

    fn report_line(ui: &mut egui::Ui, line: &str) {
        ui.add(
            egui::Label::new(
                egui::RichText::new(line)
                    .size(TEXT_SMALL)
                    .color(editor_theme::colors(ui).secondary),
            )
            .wrap(),
        );
    }
}

fn seconds_text(template: &str, seconds: u64) -> String {
    template.replace("{seconds}", &seconds.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::{BuildArtifact, BuildEnd, BuildWorker, FolderArtifact, PublishError};
    use super::*;
    use std::sync::{atomic::AtomicBool, mpsc, Arc};
    use std::time::Instant;

    pub(super) fn running(
        ui: &mut BuildUi,
    ) -> mpsc::SyncSender<Result<BuildArtifact, PublishError>> {
        let (sender, result) = mpsc::sync_channel(1);
        ui.result_dismissed = false;
        ui.worker = Some(BuildWorker {
            result,
            cancel: Arc::new(AtomicBool::new(false)),
            stage: Arc::new(AtomicU8::new(BuildStage::CookingScenes as u8)),
            started: Instant::now() - Duration::from_millis(2_300),
            run: false,
            request_id: None,
            warnings: Vec::new(),
            log_path: None,
        });
        sender
    }

    fn frame(
        ctx: &egui::Context,
        build: &mut BuildUi,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(680.0, 360.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    ui.set_width(300.0);
                    build.show_result_status(ui, false);
                });
                assert!(build.show_report(ui.ctx()).is_none());
            },
        );
        output.textures_delta.clear();
        output
    }

    fn labels(ctx: &egui::Context, build: &mut BuildUi, open_report: bool) -> Vec<String> {
        if open_report {
            build.result_report = ResultReport::Open;
        }
        for _ in 0..2 {
            frame(ctx, build, vec![]);
        }
        frame(ctx, build, vec![])
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
            .collect()
    }

    #[test]
    fn each_stage_maps_to_its_own_text() {
        let texts: Vec<_> = BuildStage::ALL.iter().map(|stage| stage.text()).collect();
        assert_eq!(
            texts,
            [
                Text::Building,
                Text::BuildCookingScenes,
                Text::BuildCopyingPlayer,
                Text::BuildRunningScripts,
                Text::BuildCompressingArchive,
                Text::BuildFinishing,
            ]
        );
        for stage in BuildStage::ALL {
            assert_eq!(BuildStage::load(&AtomicU8::new(stage as u8)), stage);
        }
    }

    #[test]
    fn a_delivered_build_reports_its_destination_and_time() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        std::fs::create_dir(&output).unwrap();
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        assert_eq!(
            build.notice(),
            Some(Notice::Running {
                stage: Text::BuildCookingScenes,
                seconds: 2,
                can_cancel: true,
            })
        );
        assert_eq!(build.progress(), Some((Text::BuildCookingScenes, true)));
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        build.poll();
        assert_eq!(
            build.notice(),
            Some(Notice::Finished {
                seconds: 3,
                destination: &output,
                archive: false,
            })
        );
        let inspected = build.inspect();
        assert_eq!(inspected["state"], "built");
        assert_eq!(inspected["destination"], output.display().to_string());
        assert!(inspected["elapsed_ms"].as_u64().unwrap() >= 2_300);
        let (_, line) = build.status().unwrap();
        assert_eq!(
            line,
            format!("Build finished in 3 s: {}", output.display()),
            "the Console line carries the time and the path"
        );
        build.result_dismissed = true;
        assert_eq!(build.notice(), None, "closed until the next build");
    }

    /// Each warning the build carries reaches the report and Build inspect
    /// (P5B-125).
    #[test]
    fn the_build_report_lists_each_warning() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        std::fs::create_dir(&output).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        let warnings = vec![
            "Not in this build: attic.scene.json.".to_owned(),
            "scene.json: Assets/House.prefab contains the missing prefab door.".to_owned(),
        ];
        build.worker.as_mut().unwrap().warnings = warnings.clone();
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        build.poll();
        let shown = labels(&ctx, &mut build, true);
        for warning in &warnings {
            assert!(shown.contains(warning), "{warning} in {shown:?}");
        }
        assert_eq!(build.inspect()["warnings"], serde_json::json!(warnings));
    }

    /// The report and Build inspect say where the built game writes its log.
    #[test]
    fn the_build_report_shows_where_the_game_logs() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        std::fs::create_dir(&output).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        let log = super::super::game_log_path(root.path().join("data"), "Yard").unwrap();
        assert_eq!(log, root.path().join("data/Yard/logs/player.log"));
        assert_eq!(super::super::game_log_path(root.path().into(), "a/b"), None);
        build.worker.as_mut().unwrap().log_path = Some(log.clone());
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        build.poll();
        let shown = labels(&ctx, &mut build, true);
        let line = format!("Log file: {}", log.display());
        assert!(shown.contains(&line), "{line} in {shown:?}");
        assert_eq!(build.inspect()["log_file"], log.display().to_string());
    }

    #[test]
    fn a_cancelled_build_says_so_briefly() {
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        build.cancel_progress();
        assert!(matches!(
            build.notice(),
            Some(Notice::Running {
                stage: Text::BuildCancelling,
                can_cancel: false,
                ..
            })
        ));
        sender.send(Err(PublishError::Cancelled)).unwrap();
        build.poll();
        assert_eq!(build.inspect()["state"], "cancelled");
        assert!(build.inspect().get("destination").is_none());
        assert!(matches!(build.notice(), Some(Notice::Cancelled { .. })));
        build.ended = Some(BuildEnd {
            elapsed: Duration::from_secs(1),
            at: Instant::now() - CANCELLED_FOR,
        });
        assert_eq!(build.notice(), None, "the cancelled line closes itself");
    }

    #[test]
    fn build_status_offers_cancel_then_details_and_report_offers_folder() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        let shown = labels(&ctx, &mut build, false);
        assert!(
            shown.iter().any(|label| label == Text::BuildCancel.plain()),
            "{shown:?}"
        );
        assert!(
            shown.iter().any(|label| label == "Cooking Scenes…"),
            "{shown:?}"
        );

        assert!(shown.iter().any(|label| label == "2 s"), "{shown:?}");

        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        std::fs::create_dir(&output).unwrap();
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        build.poll();
        let shown = labels(&ctx, &mut build, false);
        assert!(shown.iter().any(|label| label == Text::BuildReport.plain()));
        assert!(shown.iter().any(|label| label == "Build finished in 3 s"));
        assert!(!shown.iter().any(|label| label == Text::BuildCancel.plain()));
        assert!(!shown
            .iter()
            .any(|label| label == Text::BuildOpenFolder.plain()));

        let shown = labels(&ctx, &mut build, true);
        assert!(shown
            .iter()
            .any(|label| label == Text::BuildOpenFolder.plain()));
        assert!(shown.contains(&output.display().to_string()), "{shown:?}");
    }

    #[test]
    fn the_report_and_inspect_show_a_development_build_and_its_size() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        std::fs::create_dir_all(output.join("assets")).unwrap();
        std::fs::write(output.join("application"), vec![0; 1_000]).unwrap();
        std::fs::write(output.join("assets/level.rotmesh"), vec![0; 200]).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut build = BuildUi {
            development: true,
            ..Default::default()
        };
        let sender = running(&mut build);
        build.built_development = build.development;
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        build.poll();
        let inspected = build.inspect();
        assert_eq!(inspected["development"], true);
        assert_eq!(inspected["files"], 2);
        assert_eq!(inspected["bytes"], "1200");
        assert_eq!(
            inspected["largest"],
            serde_json::json!([
                {"path": "application", "bytes": "1000"},
                {"path": "assets/level.rotmesh", "bytes": "200"},
            ])
        );
        let shown = labels(&ctx, &mut build, true);
        assert!(
            shown
                .iter()
                .any(|label| label == "Development Build · 2 files · 1.2 KB"),
            "{shown:?}"
        );
        for expected in ["1.0 KB", "application", "200 B", "assets/level.rotmesh"] {
            assert!(shown.iter().any(|label| label == expected), "{shown:?}");
        }

        // A normal build says nothing about development.
        let mut normal = BuildUi::default();
        let sender = running(&mut normal);
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: None,
            })))
            .unwrap();
        normal.poll();
        assert_eq!(normal.inspect()["development"], false);
        let shown = labels(&ctx, &mut normal, true);
        assert!(
            shown.iter().any(|label| label == "2 files · 1.2 KB"),
            "{shown:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn build_report_offers_the_archive_action_for_an_archive() {
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        let path = std::path::PathBuf::from("/private-test/Game.tar.gz");
        sender
            .send(Ok(BuildArtifact::Archive(super::super::ArchiveArtifact {
                path: path.clone(),
                bytes: 100,
                report: None,
                check_warning: None,
            })))
            .unwrap();
        build.poll();

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let shown = labels(&ctx, &mut build, true);
        assert!(shown
            .iter()
            .any(|label| label == Text::BuildShowArchive.plain()));
        assert!(shown.contains(&path.display().to_string()), "{shown:?}");
        assert!(!shown
            .iter()
            .any(|label| label == Text::BuildOpenFolder.plain()));
    }

    #[test]
    fn build_report_yields_navigation_keys_to_another_top_modal() {
        let ctx = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().canonicalize().unwrap().join("Game");
        let mut build = BuildUi::default();
        build.finish_test_build(&destination);
        build.result_report = ResultReport::Opening;
        for _ in 0..2 {
            frame(&ctx, &mut build, vec![]);
        }

        let competing = egui::Id::unique("competing_modal");
        let mut keys_preserved = false;
        let render = |build: &mut BuildUi, events, keys_preserved: &mut bool| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    build.show_report(ui.ctx());
                    egui::Modal::new(competing).show(ui.ctx(), |ui| {
                        *keys_preserved = ui.input(|input| {
                            input.key_pressed(egui::Key::Tab)
                                && input.key_pressed(egui::Key::PageDown)
                        });
                        ui.label("Other modal");
                    });
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..3 {
            render(&mut build, vec![], &mut keys_preserved);
        }
        assert_eq!(
            ctx.memory(egui::Memory::top_modal_layer).unwrap().id,
            competing
        );
        let events = [egui::Key::Tab, egui::Key::PageDown]
            .into_iter()
            .map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect();
        render(&mut build, events, &mut keys_preserved);
        assert!(keys_preserved && build.report_open());
        for _ in 0..3 {
            frame(&ctx, &mut build, vec![]);
        }
        assert_eq!(
            ctx.memory(egui::Memory::top_modal_layer).unwrap().id,
            report_id()
        );
    }

    #[test]
    fn build_report_keeps_long_content_below_the_heading_and_away_from_actions() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::editor_theme::configure(&ctx);
        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        let mut build = BuildUi::default();
        build.finish_test_build(&output);
        let log = Path::new("logs").join("long-log-path-".repeat(60));
        build.log_path = Some(log.clone());
        build.folder_open_error = Some(Text::BuildFolderUnavailable);
        build.warnings = (0..32)
            .map(|i| format!("Warning {i}: a source file needs attention"))
            .collect();
        build.result_report = ResultReport::Open;

        fn bounds(output: &egui::FullOutput, text: &str) -> egui::accesskit::Rect {
            output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label().or(node.value()) == Some(text))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("missing {text}"))
        }
        for _ in 0..2 {
            frame(&ctx, &mut build, vec![]);
        }
        let first = frame(&ctx, &mut build, vec![]);
        let footer = bounds(&first, Text::BuildOpenFolder.plain());
        let folder_error = bounds(&first, Text::BuildFolderUnavailable.plain());
        let log_line = format!("Log file: {}", log.display());
        let log_bounds = bounds(&first, &log_line);
        assert!(footer.y1 <= 360.0);
        assert!(log_bounds.width() < f64::from(REPORT_WIDTH));
        assert!(log_bounds.height() > f64::from(TEXT_SMALL), "path wraps");
        let last_warning = build.warnings.last().unwrap().clone();
        assert!(bounds(&first, &last_warning).y0 > footer.y0);

        let page_down = egui::Event::Key {
            key: egui::Key::PageDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..6 {
            frame(&ctx, &mut build, vec![page_down.clone()]);
        }
        let scrolled = frame(&ctx, &mut build, vec![]);
        assert_eq!(bounds(&scrolled, Text::BuildOpenFolder.plain()), footer);
        assert_eq!(
            bounds(&scrolled, Text::BuildFolderUnavailable.plain()),
            folder_error
        );
        assert!(
            bounds(&scrolled, &last_warning).y1 < footer.y0,
            "last warning is reachable"
        );
    }
}
