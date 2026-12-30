//! Window > Render Sequence: save a Timeline of the open scene as numbered
//! pictures and one sound file. The window asks and shows; the work is
//! [`render_sequence`](super::super::render_sequence)'s.
use super::ComponentWorkspace;
use crate::console::{Console, Level};
use crate::scene_editor::component_build::play_players::{self, PlayCook};
use crate::scene_editor::project_picker::{BrowseKind, FileBrowser};
use crate::scene_editor::render_sequence::{self, Finished, Job, Request};
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_app::sequence::{PictureRate, MAX_PICTURES, RATES, SAMPLE_COUNTS};
use rot_assets::picture_sequence::{inspect_folder, FolderContents};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::timeline::MAX_TIMELINE_DURATION;
use std::path::{Path, PathBuf};

const SIZES: [[u32; 2]; 4] = [[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160]];

/// A Timeline of the open scene.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    component: String,
    name: String,
    /// None when a Timeline file holds its length.
    duration: Option<f32>,
}

fn timelines(scene: &ComponentScene) -> Vec<Choice> {
    let mut found = Vec::new();
    for object in &scene.objects {
        for component in &object.components {
            if let Component::Timeline(timeline) = &component.kind {
                found.push(Choice {
                    component: component.id.clone(),
                    name: object.name.clone(),
                    duration: timeline.sequence.is_empty().then_some(timeline.duration),
                });
            }
        }
    }
    found
}

/// The run that ended last, for its own part of the window.
struct Ended {
    result: Finished,
    folder: PathBuf,
    rate: String,
}

pub(in crate::scene_editor) struct RenderWindow {
    open: bool,
    timeline: Option<String>,
    whole: bool,
    range: [f32; 2],
    size: [u32; 2],
    rate: &'static str,
    samples: u32,
    show_ui: bool,
    folder: String,
    /// The folder was typed or picked, so a new Timeline does not change it.
    folder_chosen: bool,
    browser: FileBrowser,
    /// What the folder held when Render was pressed and the user must agree.
    asking: Option<FolderContents>,
    error: String,
    job: Option<(Job, PathBuf, String)>,
    ended: Option<Ended>,
    picture: Option<(u64, egui::TextureHandle)>,
    has_ffmpeg: Option<bool>,
}

impl Default for RenderWindow {
    fn default() -> Self {
        Self {
            open: false,
            timeline: None,
            whole: true,
            range: [0.0, 1.0],
            size: [1920, 1080],
            rate: "30",
            samples: 1,
            show_ui: true,
            folder: String::new(),
            folder_chosen: false,
            browser: FileBrowser::default(),
            asking: None,
            error: String::new(),
            job: None,
            ended: None,
            picture: None,
            has_ffmpeg: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Press {
    Render,
    Replace,
    Back,
    Cancel,
    OpenFolder,
}

impl RenderWindow {
    fn pick(&mut self, choice: &Choice, project: &Path) {
        self.timeline = Some(choice.component.clone());
        self.range = [0.0, choice.duration.unwrap_or(self.range[1]).max(0.01)];
        self.asking = None;
        if !self.folder_chosen {
            self.folder = default_folder(project, &choice.name).display().to_string();
        }
    }

    /// Why Render cannot start with these settings.
    fn refusal(&self, choice: Option<&Choice>, project: &Path) -> Option<Text> {
        let choice = match choice {
            Some(choice) => choice,
            None => return Some(Text::RenderSequenceNoTimeline),
        };
        let folder = Path::new(self.folder.trim());
        if !folder.is_absolute() {
            return Some(Text::RenderSequenceFolderNeeded);
        }
        // The editor imports what is there: thousands of new textures.
        if folder.starts_with(project.join("Assets")) {
            return Some(Text::RenderSequenceFolderAssets);
        }
        let [from, to] = if self.whole {
            [0.0, choice.duration.unwrap_or(0.01)]
        } else {
            self.range
        };
        if from >= to {
            return Some(Text::RenderSequenceRangeEmpty);
        }
        let rate: PictureRate = self.rate.parse().unwrap_or_default();
        (rate.pictures_in(f64::from(to - from)) > MAX_PICTURES)
            .then_some(Text::RenderSequenceTooLong)
    }

    fn request(&self, component: &str, replace: bool) -> Request {
        Request {
            timeline: component.to_owned(),
            folder: PathBuf::from(self.folder.trim()),
            size: self.size,
            rate: self.rate.to_owned(),
            samples: self.samples,
            range: (!self.whole).then_some(self.range),
            show_ui: self.show_ui,
            replace,
        }
    }

    /// Take in what the run said, and its end.
    fn poll(&mut self, ctx: &egui::Context, console: &mut Console) {
        let Some((job, _, _)) = &mut self.job else {
            return;
        };
        let over = job.poll();
        if let Some((index, image)) = job.picture.take() {
            let texture = ctx.load_texture(
                "render-sequence-picture",
                image,
                egui::TextureOptions::LINEAR,
            );
            self.picture = Some((index, texture));
        }
        let Some(result) = over else {
            return;
        };
        let Some((_, folder, rate)) = self.job.take() else {
            return;
        };
        let (level, line) = match &result.error {
            Some(error) => (Level::Error, error.clone()),
            None => (Level::Info, saved_line(&result, &folder)),
        };
        console.push(level, Text::LabelRenderSequence.plain(), line);
        self.has_ffmpeg = Some(render_sequence::has_ffmpeg());
        self.ended = Some(Ended {
            result,
            folder,
            rate,
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui, choices: &[Choice], project: &Path) {
        let chosen = self.chosen(choices).cloned();
        let row = |ui: &mut egui::Ui, name: Text, tip: Text, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
                ui_kit::property_row(ui, name.plain(), |ui| add(ui));
            });
        };
        row(
            ui,
            Text::RenderSequenceTimeline,
            Text::RenderSequenceTimelineTip,
            &mut |ui| {
                let shown = chosen.as_ref().map_or("", |choice| choice.name.as_str());
                let response = egui::ComboBox::from_id_salt("render_sequence_timeline")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for choice in choices {
                            let on = chosen.as_ref() == Some(choice);
                            if ui.selectable_label(on, &choice.name).clicked() {
                                self.pick(choice, project);
                            }
                        }
                    })
                    .response;
                name(
                    &response,
                    egui::Role::ComboBox,
                    Text::RenderSequenceTimeline,
                );
            },
        );
        ui_kit::checkbox_row(ui, &mut self.whole, Text::RenderSequenceWhole.plain())
            .on_hover_text(Text::RenderSequenceWholeTip.plain());
        if !self.whole {
            let most = chosen
                .as_ref()
                .and_then(|choice| choice.duration)
                .unwrap_or(MAX_TIMELINE_DURATION);
            for (label, tip, value) in [
                (Text::RenderSequenceFrom, Text::RenderSequenceFromTip, 0),
                (Text::RenderSequenceTo, Text::RenderSequenceToTip, 1),
            ] {
                row(ui, label, tip, &mut |ui| {
                    let response = ui.add(
                        egui::DragValue::new(&mut self.range[value])
                            .speed(0.02)
                            .range(0.0..=most)
                            .max_decimals(3)
                            .suffix(" s"),
                    );
                    name(&response, egui::Role::SpinButton, label);
                });
            }
        }
        row(
            ui,
            Text::RenderSequenceSize,
            Text::RenderSequenceSizeTip,
            &mut |ui| {
                let [width, height] = self.size;
                let response = egui::ComboBox::from_id_salt("render_sequence_size")
                    .width(110.0)
                    .selected_text(format!("{width} × {height}"))
                    .show_ui(ui, |ui| {
                        for size in SIZES {
                            let label = format!("{} × {}", size[0], size[1]);
                            ui.selectable_value(&mut self.size, size, label);
                        }
                    })
                    .response;
                name(&response, egui::Role::ComboBox, Text::RenderSequenceSize);
                for (side, label) in [
                    (0, Text::RenderSequenceWidth),
                    (1, Text::RenderSequenceHeight),
                ] {
                    let response = ui
                        .add(
                            egui::DragValue::new(&mut self.size[side])
                                .range(16..=rot_app::MAX_PICTURE_SIDE),
                        )
                        .on_hover_text(label.plain());
                    name(&response, egui::Role::SpinButton, label);
                }
            },
        );
        row(
            ui,
            Text::RenderSequenceRate,
            Text::RenderSequenceRateTip,
            &mut |ui| {
                let response = egui::ComboBox::from_id_salt("render_sequence_rate")
                    .width(110.0)
                    .selected_text(self.rate)
                    .show_ui(ui, |ui| {
                        for rate in RATES {
                            ui.selectable_value(&mut self.rate, rate, rate);
                        }
                    })
                    .response;
                name(&response, egui::Role::ComboBox, Text::RenderSequenceRate);
            },
        );
        row(
            ui,
            Text::RenderSequenceSamples,
            Text::RenderSequenceSamplesTip,
            &mut |ui| {
                let response = egui::ComboBox::from_id_salt("render_sequence_samples")
                    .width(110.0)
                    .selected_text(self.samples.to_string())
                    .show_ui(ui, |ui| {
                        for samples in SAMPLE_COUNTS {
                            ui.selectable_value(&mut self.samples, samples, samples.to_string());
                        }
                    })
                    .response;
                name(&response, egui::Role::ComboBox, Text::RenderSequenceSamples);
            },
        );
        ui_kit::checkbox_row(ui, &mut self.show_ui, Text::RenderSequenceUi.plain())
            .on_hover_text(Text::RenderSequenceUiTip.plain());
        row(
            ui,
            Text::RenderSequenceFolder,
            Text::RenderSequenceFolderTip,
            &mut |ui| {
                let before = self.folder.clone();
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.folder)
                        .desired_width((ui.available_width() - 80.0).max(80.0)),
                );
                name(&response, egui::Role::TextInput, Text::RenderSequenceFolder);
                // A long path does not fit its field.
                response.on_hover_text(&self.folder);
                self.browser.show(
                    ui,
                    &mut self.folder,
                    &mut self.error,
                    BrowseKind::RenderFolder {
                        directory: existing(Path::new(before.trim()), project),
                    },
                );
                if self.folder != before {
                    self.folder_chosen = true;
                    self.asking = None;
                }
            },
        );
    }

    fn chosen<'a>(&self, choices: &'a [Choice]) -> Option<&'a Choice> {
        choices
            .iter()
            .find(|choice| Some(&choice.component) == self.timeline.as_ref())
    }

    /// Progress, the time left, and the newest picture shown so far.
    fn progress(&self, ui: &mut egui::Ui, job: &Job) {
        let line = match job.total {
            Some(total) => Text::RenderSequenceProgress
                .plain()
                .replace("{done}", &job.done.to_string())
                .replace("{total}", &total.to_string()),
            None => Text::RenderSequencePreparing.plain().to_owned(),
        };
        ui.add(egui::ProgressBar::new(job.fraction()).text(line));
        let left = if job.stopping() {
            Text::RenderSequenceStopping.plain().to_owned()
        } else {
            job.seconds_left().map_or_else(String::new, |seconds| {
                Text::RenderSequenceLeft
                    .plain()
                    .replace("{time}", &duration(seconds))
            })
        };
        ui.label(left);
    }

    fn picture(&self, ui: &mut egui::Ui) {
        if let Some((index, texture)) = &self.picture {
            let line = Text::RenderSequencePicture
                .plain()
                .replace("{index}", &index.to_string());
            ui.add(egui::Image::new(texture).max_size(egui::vec2(ui.available_width(), 220.0)))
                .on_hover_text(line);
        }
    }

    /// What the last run left, and how to join it into a video.
    fn result(&self, ui: &mut egui::Ui, ended: &Ended) -> Option<Press> {
        let mut press = None;
        if let Some(error) = &ended.result.error {
            ui_kit::status_error(ui, error);
        }
        if ended.result.pictures == 0 {
            return press;
        }
        ui.label(saved_line(&ended.result, &ended.folder));
        if ui_kit::button(ui, Text::RenderSequenceOpen.plain())
            .on_hover_text(Text::RenderSequenceOpenTip.plain())
            .clicked()
        {
            press = Some(Press::OpenFolder);
        }
        if self.has_ffmpeg == Some(true) {
            ui.add_space(ui_kit::tokens::SPACE_XS);
            ui.label(Text::RenderSequenceJoin.plain());
            let command = render_sequence::join_command(&ended.folder, &ended.rate);
            let mut shown = command.as_str();
            let field = ui.add(
                egui::TextEdit::multiline(&mut shown)
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            name(
                &field,
                egui::Role::MultilineTextInput,
                Text::RenderSequenceJoin,
            );
            if ui_kit::button(ui, Text::RenderSequenceCopy.plain())
                .on_hover_text(Text::RenderSequenceCopyTip.plain())
                .clicked()
            {
                ui.ctx().copy_text(command);
            }
        }
        press
    }
}

/// Give a control its row's name for screen readers.
fn name(response: &egui::Response, role: egui::Role, text: Text) {
    ui_kit::name_control(response, role, text.plain(), None);
}

/// The nearest folder that exists, for the system's dialog to open in.
fn existing(folder: &Path, project: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|folder| folder.is_absolute() && folder.is_dir())
        .unwrap_or(project)
        .to_owned()
}

/// Beside the project, as a build goes: pictures are no part of it.
fn default_folder(project: &Path, timeline: &str) -> PathBuf {
    let safe = |name: &str| {
        let kept: String = name
            .chars()
            .map(|letter| match letter {
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '.' => '-',
                letter if letter.is_control() => '-',
                letter => letter,
            })
            .collect();
        let kept = kept.trim().to_owned();
        if kept.is_empty() {
            "timeline".to_owned()
        } else {
            kept
        }
    };
    let name = project
        .file_name()
        .map_or("project".into(), |name| name.to_string_lossy());
    project
        .parent()
        .unwrap_or(project)
        .join(format!("{name}-renders"))
        .join(safe(timeline))
}

/// `1:05:09`, `5:09` or `9 s`.
fn duration(seconds: f64) -> String {
    let seconds = seconds.round().max(0.0) as u64;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds} s"),
        (0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (hours, minutes, seconds) => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

fn saved_line(result: &Finished, folder: &Path) -> String {
    let saved = Text::RenderSequenceSaved
        .plain()
        .replace("{count}", &result.pictures.to_string())
        .replace("{folder}", &folder.display().to_string());
    match &result.note {
        Some(note) => format!("{note} {saved}"),
        None => saved,
    }
}

impl ComponentWorkspace {
    /// Take the window over from the scene that was open before, with a run
    /// that is still going.
    pub(in crate::scene_editor) fn adopt_render_sequence(&mut self, previous: &mut Self) {
        self.render_sequence = std::mem::take(&mut previous.render_sequence);
    }

    pub(super) fn open_render_sequence(&mut self) {
        self.render_sequence.open = true;
        self.render_sequence.error.clear();
    }

    pub(super) fn poll_render_sequence(&mut self, ctx: &egui::Context) {
        self.render_sequence.poll(ctx, &mut self.console);
    }

    pub(super) fn show_render_sequence(&mut self, ctx: &egui::Context) {
        if !self.render_sequence.open {
            return;
        }
        let project = self.startup_project.as_ref().map_or_else(
            |_| super::project_directory(&self.path).to_owned(),
            |project| project.root().to_owned(),
        );
        let choices = timelines(self.session.scene());
        if self.render_sequence.chosen(&choices).is_none() {
            self.render_sequence.timeline = None;
            if let Some(first) = choices.first() {
                self.render_sequence.pick(first, &project);
            }
        }
        let unsaved = self.session.is_dirty();
        let staged = self.prefab_stage.is_some();
        let window = &mut self.render_sequence;
        let mut stay = true;
        let mut press = None;
        let screen = ctx.content_rect();
        egui::Window::new(Text::LabelRenderSequence.plain())
            .id(egui::Id::unique("render_sequence"))
            .open(&mut stay)
            .collapsible(true)
            .resizable(false)
            .default_pos(screen.center_top() + egui::vec2(-210.0, 96.0))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                let height = (screen.height() - 260.0).max(160.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    // The window grows with what a run adds to it.
                    .min_scrolled_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        press = window.contents(ui, &choices, &project);
                    });
                let notice = Notice { unsaved, staged };
                press = press.or(window.footer(ui, &choices, &project, notice));
            });
        if !stay {
            window.open = false;
            window.asking = None;
        }
        match press {
            Some(Press::Cancel) => {
                if let Some((job, _, _)) = &mut window.job {
                    job.stop();
                }
            }
            Some(Press::Back) => window.asking = None,
            Some(Press::Replace) => self.start_render_sequence(ctx, true),
            Some(Press::Render) => {
                match inspect_folder(Path::new(window.folder.trim())) {
                    Ok(contents) if contents.is_empty() => self.start_render_sequence(ctx, false),
                    Ok(contents) => window.asking = Some(contents),
                    Err(error) => window.error = error.to_string(),
                };
            }
            Some(Press::OpenFolder) => {
                if let Some(ended) = &window.ended {
                    if crate::platform::build::open_folder(&ended.folder).is_err() {
                        window.error = Text::AssetOpenFileManagerError.plain().into();
                    }
                }
            }
            None => {}
        }
    }

    /// Cook the saved project and start the run. Capturing reads the saved
    /// files on this thread, as Build does; the rest is on another.
    fn start_render_sequence(&mut self, ctx: &egui::Context, replace: bool) {
        let file = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let started = self
            .startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|project| {
                let component = self.render_sequence.timeline.clone().unwrap_or_default();
                let request = self.render_sequence.request(&component, replace);
                let cook = PlayCook::capture(project, &self.session, file, self.assets.as_ref())?
                    .into_folder(render_sequence::FOLDER);
                let folder = request.folder.clone();
                let rate = request.rate.clone();
                let ctx = ctx.clone();
                let job = Job::start(cook, play_players::player()?, request, move || {
                    ctx.request_repaint()
                })?;
                Ok((job, folder, rate))
            });
        let window = &mut self.render_sequence;
        window.asking = None;
        window.error.clear();
        match started {
            Ok(job) => {
                window.ended = None;
                window.picture = None;
                window.job = Some(job);
            }
            Err(error) => window.error = error,
        }
    }
}

/// What stands in the way of the open scene being what a run shows.
#[derive(Clone, Copy)]
struct Notice {
    unsaved: bool,
    staged: bool,
}

impl RenderWindow {
    /// The settings, then the run or what the last one left.
    fn contents(&mut self, ui: &mut egui::Ui, choices: &[Choice], project: &Path) -> Option<Press> {
        ui.add_enabled_ui(self.job.is_none() && self.asking.is_none(), |ui| {
            self.settings(ui, choices, project);
        });
        ui.separator();
        let mut press = None;
        if let Some((job, _, _)) = &self.job {
            self.progress(ui, job);
            // The time left goes on between two pictures.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        } else if let Some(ended) = &self.ended {
            press = self.result(ui, ended);
        }
        self.picture(ui);
        press
    }

    /// What the user must know or answer, and the buttons. Always in view.
    fn footer(
        &self,
        ui: &mut egui::Ui,
        choices: &[Choice],
        project: &Path,
        notice: Notice,
    ) -> Option<Press> {
        let mut press = None;
        let cancel = Text::ComponentCancel.plain();
        if let Some((job, _, _)) = &self.job {
            ui_kit::dialog_footer(ui, &[cancel], |ui| {
                ui.add_enabled_ui(!job.stopping(), |ui| {
                    if ui_kit::button(ui, cancel)
                        .on_hover_text(Text::RenderSequenceCancelTip.plain())
                        .clicked()
                    {
                        press = Some(Press::Cancel);
                    }
                });
            });
            return press;
        }
        if !self.error.is_empty() {
            ui_kit::status_error(ui, &self.error);
        }
        if let Some(contents) = self.asking {
            let (line, count, go) = if contents.earlier > 0 {
                (
                    Text::RenderSequenceReplaceAsk,
                    contents.earlier,
                    Text::RenderSequenceReplace,
                )
            } else {
                (
                    Text::RenderSequenceMixAsk,
                    contents.other,
                    Text::RenderSequenceMix,
                )
            };
            ui_kit::status_warning(ui, &line.plain().replace("{count}", &count.to_string()));
            ui_kit::dialog_footer(ui, &[cancel, go.plain()], |ui| {
                if ui_kit::button(ui, cancel)
                    .on_hover_text(Text::RenderSequenceBackTip.plain())
                    .clicked()
                {
                    press = Some(Press::Back);
                }
                if editor_theme::primary_button(ui, go.plain())
                    .on_hover_text(Text::RenderSequenceReplaceTip.plain())
                    .clicked()
                {
                    press = Some(Press::Replace);
                }
            });
            return press;
        }
        if notice.unsaved {
            ui_kit::status_warning(ui, Text::RenderSequenceUnsaved.plain());
        }
        let refusal = if notice.staged {
            Some(Text::RenderSequenceStaged)
        } else {
            self.refusal(self.chosen(choices), project)
        };
        if let Some(refusal) = refusal {
            ui.label(refusal.plain());
        }
        ui_kit::dialog_footer(ui, &[Text::RenderSequenceStart.plain()], |ui| {
            ui.add_enabled_ui(refusal.is_none(), |ui| {
                if editor_theme::primary_button(ui, Text::RenderSequenceStart.plain())
                    .on_hover_text(Text::RenderSequenceStartTip.plain())
                    .clicked()
                {
                    press = Some(Press::Render);
                }
            });
        });
        press
    }
}

#[cfg(test)]
#[path = "component_render_sequence_tests.rs"]
mod tests;
