//! The Build notice: a card in the bottom-right corner that shows a running
//! build's stage and time, then how long it took and where it went, with a
//! button to open it. Unreal's packaging notification and Unity's build
//! progress are the reference.
use super::{BuildOutcome, BuildUi};
use crate::build_size::size;
use crate::{
    editor_theme,
    strings::Text,
    ui_kit::{
        self,
        tokens::{ICON, SPACE_S, TEXT_SMALL},
    },
};
use eframe::egui;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// A cancelled build's line stays this long (UX-STANDARDS §5, Toast).
const CANCELLED_FOR: Duration = Duration::from_secs(4);
const CARD_WIDTH: f32 = 360.0;
/// Characters of the destination path shown before it is shortened.
const PATH_CHARS: usize = 52;
/// Characters of a largest file's path shown before it is shortened.
const LARGEST_PATH_CHARS: usize = 40;

/// The step a running build is on, shared with the worker as a `u8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum BuildStage {
    Preparing,
    CookingScenes,
    CopyingPlayer,
    CompressingArchive,
    Finishing,
}

impl BuildStage {
    pub(super) const ALL: [Self; 5] = [
        Self::Preparing,
        Self::CookingScenes,
        Self::CopyingPlayer,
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
            Self::CompressingArchive => Text::BuildCompressingArchive,
            Self::Finishing => Text::BuildFinishing,
        }
    }
}

/// What the card shows this frame.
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
}

/// The card's layer. Viewport captures do not count it as covering.
pub(in crate::scene_editor) fn notice_id() -> egui::Id {
    egui::Id::unique("rot_build_notice")
}

pub(in crate::scene_editor) fn notice_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|data| data.get_temp::<(u64, egui::Rect)>(notice_id()))
        .filter(|(pass, _)| *pass == ctx.cumulative_pass_nr())
        .map(|(_, rect)| rect)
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
        if self.notice_closed {
            return None;
        }
        let ended = self.ended.as_ref()?;
        match self.outcome.as_ref()? {
            BuildOutcome::Built | BuildOutcome::Launched => Some(Notice::Finished {
                seconds: Self::finished_seconds(ended.elapsed),
                destination: self.destination()?,
                archive: self.folder.is_none(),
            }),
            BuildOutcome::Cancelled => CANCELLED_FOR
                .checked_sub(ended.at.elapsed())
                .filter(|remaining| !remaining.is_zero())
                .map(|remaining| Notice::Cancelled { remaining }),
            BuildOutcome::Failed(_) | BuildOutcome::LaunchFailed(_) => None,
        }
    }

    /// Draws the card. Returns an error line when the build couldn't be
    /// opened in the file manager.
    pub(in crate::scene_editor) fn show_notice(&mut self, ctx: &egui::Context) -> Option<String> {
        let notice = self.notice()?;
        let mut cancel = false;
        let mut close = false;
        let mut open = false;
        let card = egui::Area::new(notice_id())
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(CARD_WIDTH);
                    match &notice {
                        Notice::Running {
                            stage,
                            seconds,
                            can_cancel,
                        } => {
                            ui.horizontal(|ui| {
                                ui_kit::motif::spinner(ui, ICON);
                                ui.label(stage.plain());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        cancel = ui
                                            .add_enabled(*can_cancel, |ui: &mut egui::Ui| {
                                                ui_kit::button(ui, Text::BuildCancel.plain())
                                            })
                                            .on_hover_text(Text::BuildCancel.plain())
                                            .clicked();
                                        ui.label(
                                            egui::RichText::new(seconds_text(
                                                Text::BuildElapsed.plain(),
                                                *seconds,
                                            ))
                                            .color(editor_theme::colors(ui).secondary),
                                        );
                                    },
                                );
                            });
                            // The elapsed seconds tick even if nothing else repaints.
                            ctx.request_repaint_after(Duration::from_secs(1));
                        }
                        Notice::Finished {
                            seconds,
                            destination,
                            archive,
                        } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(seconds_text(
                                        Text::BuildFinished.plain(),
                                        *seconds,
                                    ))
                                    .font(ui_kit::semibold(ui_kit::tokens::TEXT_BODY)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        close = ui_kit::icon_button(
                                            ui,
                                            "×",
                                            Text::BuildStatusClose.plain(),
                                            None,
                                            false,
                                        )
                                        .clicked();
                                    },
                                );
                            });
                            let full = destination.display().to_string();
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(middle_truncate(&full, PATH_CHARS))
                                        .size(TEXT_SMALL)
                                        .color(editor_theme::colors(ui).secondary),
                                )
                                .selectable(false),
                            )
                            .on_hover_text(&full);
                            self.show_size_report(ui);
                            self.show_log_path(ui);
                            for warning in &self.warnings {
                                ui.label(
                                    egui::RichText::new(warning)
                                        .size(TEXT_SMALL)
                                        .color(editor_theme::colors(ui).warning),
                                );
                            }
                            ui.add_space(SPACE_S);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                let label = if *archive {
                                    Text::BuildShowArchive
                                } else {
                                    Text::BuildOpenFolder
                                };
                                open = editor_theme::primary_button(ui, label.plain())
                                    .on_hover_text(&full)
                                    .clicked();
                            });
                        }
                        Notice::Cancelled { remaining } => {
                            ui.label(Text::BuildCancelled.plain());
                            ctx.request_repaint_after(*remaining);
                        }
                    }
                });
            });
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|data| data.insert_temp(notice_id(), (pass, card.response.rect)));
        if cancel {
            self.cancel_progress();
        }
        if close {
            self.notice_closed = true;
        }
        open.then(|| self.open_destination().err())
            .flatten()
            .map(|error| error.plain().to_owned())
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
        egui::Grid::new("build_largest_files")
            .num_columns(2)
            .spacing([SPACE_S, 0.0])
            .show(ui, |ui| {
                for (path, bytes) in &report.largest {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(size(*bytes))
                                .size(TEXT_SMALL)
                                .color(secondary),
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(middle_truncate(path, LARGEST_PATH_CHARS))
                                .size(TEXT_SMALL)
                                .color(secondary),
                        )
                        .selectable(false),
                    )
                    .on_hover_text(path);
                    ui.end_row();
                }
            });
    }
}

impl BuildUi {
    /// Where the built game writes its log on this computer.
    fn show_log_path(&self, ui: &mut egui::Ui) {
        let Some(path) = &self.log_path else {
            return;
        };
        let full = path.display().to_string();
        ui.add(
            egui::Label::new(
                egui::RichText::new(
                    Text::BuildLogFile
                        .plain()
                        .replace("{path}", &middle_truncate(&full, PATH_CHARS)),
                )
                .size(TEXT_SMALL)
                .color(editor_theme::colors(ui).secondary),
            )
            .selectable(false),
        )
        .on_hover_text(&full);
    }
}

fn seconds_text(template: &str, seconds: u64) -> String {
    template.replace("{seconds}", &seconds.to_string())
}

/// Keeps the start and the end of a long path, which hold the drive and the
/// build's own name, and drops the middle.
fn middle_truncate(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let tail = (max_chars - 1) * 3 / 5;
    let head = max_chars - 1 - tail;
    let mut shortened: String = text.chars().take(head).collect();
    shortened.push('…');
    shortened.extend(text.chars().skip(count - tail));
    shortened
}

#[cfg(test)]
mod tests {
    use super::super::{BuildArtifact, BuildEnd, BuildWorker, FolderArtifact, PublishError};
    use super::*;
    use std::sync::{atomic::AtomicBool, mpsc, Arc};
    use std::time::Instant;

    fn running(ui: &mut BuildUi) -> mpsc::SyncSender<Result<BuildArtifact, PublishError>> {
        let (sender, result) = mpsc::sync_channel(1);
        ui.worker = Some(BuildWorker {
            result,
            cancel: Arc::new(AtomicBool::new(false)),
            stage: Arc::new(AtomicU8::new(BuildStage::CookingScenes as u8)),
            started: Instant::now() - Duration::from_millis(2_300),
            run: false,
            #[cfg(target_os = "linux")]
            request_id: None,
            warnings: Vec::new(),
            log_path: None,
        });
        sender
    }

    fn labels(ctx: &egui::Context, build: &mut BuildUi) -> Vec<String> {
        // An area sizes itself on its first frame; read the second.
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(build.show_notice(ui.ctx()).is_none());
        });
        for _ in 0..2 {
            output.textures_delta.clear();
            output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(build.show_notice(ui.ctx()).is_none());
            });
        }
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .into_iter()
                    .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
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
                directory: super::super::host_build::open_directory(&output).unwrap(),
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
        build.notice_closed = true;
        assert_eq!(build.notice(), None, "closed until the next build");
    }

    /// Each warning the build carries reaches the card and Build inspect
    /// (P5B-125).
    #[test]
    fn the_finished_card_lists_each_build_warning() {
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
                directory: super::super::host_build::open_directory(&output).unwrap(),
            })))
            .unwrap();
        build.poll();
        let shown = labels(&ctx, &mut build);
        for warning in &warnings {
            assert!(shown.contains(warning), "{warning} in {shown:?}");
        }
        assert_eq!(build.inspect()["warnings"], serde_json::json!(warnings));
    }

    /// The card and Build inspect say where the built game writes its log.
    #[test]
    fn the_finished_card_shows_where_the_game_logs() {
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
                directory: super::super::host_build::open_directory(&output).unwrap(),
            })))
            .unwrap();
        build.poll();
        let shown = labels(&ctx, &mut build);
        let line = format!(
            "Log file: {}",
            middle_truncate(&log.display().to_string(), PATH_CHARS)
        );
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
    fn the_card_offers_cancel_then_the_folder_and_its_path() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut build = BuildUi::default();
        let sender = running(&mut build);
        let shown = labels(&ctx, &mut build);
        assert!(
            shown.iter().any(|label| label == Text::BuildCancel.plain()),
            "{shown:?}"
        );
        assert!(
            shown.iter().any(|label| label == "Cooking Scenes…"),
            "{shown:?}"
        );

        let root = tempfile::tempdir().unwrap();
        let output = root.path().canonicalize().unwrap().join("Game Build");
        std::fs::create_dir(&output).unwrap();
        sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: super::super::host_build::open_directory(&output).unwrap(),
            })))
            .unwrap();
        build.poll();
        let shown = labels(&ctx, &mut build);
        assert!(
            shown
                .iter()
                .any(|label| label == Text::BuildOpenFolder.plain()),
            "{shown:?}"
        );
        let path = middle_truncate(&output.display().to_string(), PATH_CHARS);
        assert!(shown.contains(&path), "{shown:?}");
        assert!(shown.iter().any(|label| label == "Build finished in 3 s"));
        assert!(!shown.iter().any(|label| label == Text::BuildCancel.plain()));
    }

    #[test]
    fn ai_toast_stays_above_the_visible_build_card() {
        let ctx = egui::Context::default();
        let mut build = BuildUi::default();
        let _worker = running(&mut build);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 720.0),
            )),
            ..Default::default()
        };
        for _ in 0..3 {
            ctx.run_ui(input.clone(), |ui| {
                assert!(build.show_notice(ui.ctx()).is_none());
                crate::scene_editor::ai_indicator::paint_toast(ui.ctx(), "Codex connected");
            })
            .textures_delta
            .clear();
        }
        let mut stacked_bottom = None;
        ctx.run_ui(input.clone(), |ui| {
            assert!(build.show_notice(ui.ctx()).is_none());
            let card = notice_rect(ui.ctx()).unwrap();
            let toast = crate::scene_editor::ai_indicator::paint_toast(ui.ctx(), "Codex connected");
            assert!(toast.bottom() + SPACE_S <= card.top() + 0.5);
            stacked_bottom = Some(toast.bottom());
        })
        .textures_delta
        .clear();
        ctx.run_ui(input, |ui| {
            assert!(notice_rect(ui.ctx()).is_none());
            let toast = crate::scene_editor::ai_indicator::paint_toast(ui.ctx(), "Codex connected");
            assert!(toast.bottom() > stacked_bottom.unwrap());
        })
        .textures_delta
        .clear();
    }

    #[test]
    fn the_card_and_inspect_report_a_development_build_and_its_size() {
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
                directory: super::super::host_build::open_directory(&output).unwrap(),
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
        let shown = labels(&ctx, &mut build);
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
                directory: super::super::host_build::open_directory(&output).unwrap(),
            })))
            .unwrap();
        normal.poll();
        assert_eq!(normal.inspect()["development"], false);
        let shown = labels(&ctx, &mut normal);
        assert!(
            shown.iter().any(|label| label == "2 files · 1.2 KB"),
            "{shown:?}"
        );
    }

    #[test]
    fn long_paths_keep_their_start_and_end() {
        let path = "/home/creator/Projects/A Very Long Project Name/builds/My Game-build";
        let short = middle_truncate(path, 32);
        assert_eq!(short.chars().count(), 32);
        assert!(short.starts_with("/home/cre"));
        assert!(short.ends_with("My Game-build"));
        assert_eq!(middle_truncate("/short", 32), "/short");
    }
}
