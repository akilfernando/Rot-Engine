use super::{
    project_startup::{ProjectDirectory, ScenePin, SceneRow},
    version_control::{FileStatus, Status as VersionControl},
    OpenedScene,
};
use crate::{
    editor_theme,
    strings::Text,
    ui_kit::{self as kit, tokens::SPACE_XL},
};
use eframe::egui;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Open,
    Destination,
}

pub(super) enum Outcome {
    Browse,
    Cancel,
    Open(ScenePin, Box<OpenedScene>, bool),
    Choose(ScenePin, String),
}

pub(super) struct Job<T> {
    result: Receiver<Result<T, String>>,
    cancelled: Arc<AtomicBool>,
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Relaxed);
    }
}
impl<T: Send + 'static> Job<T> {
    pub(super) fn start(
        ctx: &egui::Context,
        work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let (sender, result) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("rot-project-scenes".into())
            .spawn(move || {
                let output = work(&cancel);
                if !cancel.load(Relaxed) {
                    let _ = sender.send(output);
                    ctx.request_repaint();
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { result, cancelled })
    }

    pub(super) fn poll(&self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("Couldn't read Project Scenes.".into())),
        }
    }
}

pub(super) struct Picker {
    pub purpose: Purpose,
    project: Result<ProjectDirectory, String>,
    active: String,
    search: String,
    rows: Vec<SceneRow>,
    matches: Vec<usize>,
    selected: usize,
    scroll_to_selection: bool,
    search_focus: bool,
    initial_scan: bool,
    scan: Option<Job<Vec<SceneRow>>>,
    loading: Option<Job<(ScenePin, Box<OpenedScene>)>>,
    chosen: Option<(ScenePin, Box<OpenedScene>)>,
    error: Option<String>,
    /// Git status for the rows, refreshed by the workspace each frame.
    pub version_control: Option<Arc<VersionControl>>,
}

/// A Project Scenes row: the file name, its markers and any Git letter.
fn row_text(row: &SceneRow, vcs: Option<FileStatus>) -> String {
    let mut text = row.filename.clone();
    for part in [row.markers(), vcs.map_or("", FileStatus::letter)] {
        if !part.is_empty() {
            text.push_str("  ·  ");
            text.push_str(part);
        }
    }
    text
}

fn row_tooltip(row: &SceneRow, vcs: Option<FileStatus>) -> String {
    match vcs {
        Some(vcs) => format!("{}\n{}", row.filename, vcs.tooltip()),
        None => row.filename.clone(),
    }
}

impl Picker {
    pub fn new(
        purpose: Purpose,
        project: Result<ProjectDirectory, String>,
        active: &std::path::Path,
    ) -> Self {
        Self {
            purpose,
            project,
            active: active
                .file_name()
                .and_then(|file| file.to_str())
                .unwrap_or_default()
                .into(),
            search: String::new(),
            rows: Vec::new(),
            matches: Vec::new(),
            selected: 0,
            scroll_to_selection: false,
            search_focus: true,
            initial_scan: true,
            scan: None,
            loading: None,
            chosen: None,
            error: None,
            version_control: None,
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.rows.clear();
        self.matches.clear();
        self.selected = 0;
        self.search_focus = true;
        self.error = None;
        let active = self.active.clone();
        match self.project.clone().and_then(|project| {
            Job::start(ctx, move |cancelled| project.scene_rows(&active, cancelled))
        }) {
            Ok(job) => self.scan = Some(job),
            Err(error) => self.error = Some(error),
        }
    }

    fn search(&mut self) {
        let query = self.search.to_lowercase();
        self.matches = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                query
                    .split_whitespace()
                    .all(|part| row.filename.to_lowercase().contains(part))
            })
            .map(|(index, _)| index)
            .collect();
        self.selected = 0;
        self.scroll_to_selection = true;
    }

    fn load(&mut self, ctx: &egui::Context) {
        let Some(row) = self
            .matches
            .get(self.selected)
            .map(|index| &self.rows[*index])
        else {
            return;
        };
        let Ok(project) = &self.project else { return };
        let mut pin = project.pin_scene(row);
        let destination = self.purpose == Purpose::Destination;
        self.error = None;
        match Job::start(ctx, move |_| {
            let document = pin.load(destination)?;
            Ok((pin, Box::new(document)))
        }) {
            Ok(job) => self.loading = Some(job),
            Err(error) => self.error = Some(error),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, dirty: bool) -> Option<Outcome> {
        let search_id = egui::Id::unique("project-scenes-search");
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            let search_owns_escape = self.loading.is_none()
                && self.chosen.is_none()
                && !self.search.is_empty()
                && ctx.memory(|memory| match memory.focused() {
                    Some(id) => id == search_id,
                    // egui can release text focus while processing this Escape.
                    None => memory.had_focus_last_frame(search_id),
                });
            if !search_owns_escape {
                return Some(Outcome::Cancel);
            }
            self.search.clear();
            self.search();
            self.search_focus = true;
        }
        if std::mem::take(&mut self.initial_scan) {
            self.refresh(ctx);
        }
        if let Some(result) = self.scan.as_ref().and_then(Job::poll) {
            self.scan = None;
            match result {
                Ok(rows) => {
                    self.rows = rows;
                    self.search();
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(Job::poll) {
            self.loading = None;
            match result {
                Ok((pin, document)) => match (&*document, self.purpose) {
                    (OpenedScene::Components(_, session), Purpose::Destination) => {
                        return Some(Outcome::Choose(pin, session.scene().id.clone()))
                    }
                    (_, Purpose::Open) if !dirty => {
                        return Some(Outcome::Open(pin, document, false))
                    }
                    (_, Purpose::Open) => {
                        self.chosen = Some((pin, document));
                        self.search_focus = true;
                    }
                    _ => {
                        self.error = Some(
                            "Choose a current-format saved scene for the Start Transition.".into(),
                        )
                    }
                },
                Err(error) => {
                    self.error = Some(error);
                    self.search_focus = true;
                }
            }
        }
        let mut outcome = None;
        let mut activate = false;
        egui::Modal::new(egui::Id::unique("project-scenes"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 2.0 * SPACE_XL).clamp(260.0, 480.0));
                kit::dialog_heading(ui, Text::ProjectScenesTitle.plain());
                if let Some((pin, _)) = &self.chosen {
                    ui.input_mut(|input| {
                        input.events.retain(|event| {
                            !matches!(
                                event,
                                egui::Event::Key {
                                    key: egui::Key::Enter,
                                    pressed: true,
                                    repeat: true,
                                    ..
                                }
                            )
                        });
                    });
                    ui.label(pin.filename());
                    ui.label(Text::ComponentUnsaved.plain());
                } else {
                    let (up, down) = if self.loading.is_none()
                        && ui.memory(|memory| memory.has_focus(search_id))
                    {
                        ui.input_mut(|input| {
                            (
                                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                            )
                        })
                    } else {
                        (false, false)
                    };
                    let search_label = ui.label(Text::ProjectScenesSearch.plain());
                    let edit = ui
                        .add_enabled(
                            self.loading.is_none(),
                            egui::TextEdit::singleline(&mut self.search)
                                .id(search_id)
                                .char_limit(255)
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(search_label.id);
                    if self.search_focus && self.loading.is_none() {
                        edit.request_focus();
                        self.search_focus = false;
                    }
                    if edit.changed() {
                        self.search();
                    }
                    if (edit.has_focus() || edit.lost_focus()) && self.loading.is_none() {
                        let enter = ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        });
                        if up || down {
                            self.selected = if up {
                                self.selected.saturating_sub(1)
                            } else {
                                (self.selected + 1).min(self.matches.len().saturating_sub(1))
                            };
                            self.scroll_to_selection = true;
                        }
                        activate |= enter;
                    }
                    if self.scan.is_some() {
                        ui.label(Text::ProjectScenesLooking.plain());
                    } else if self.loading.is_some() {
                        ui.label(Text::ProjectScenesOpening.plain());
                    } else if self.matches.is_empty() && self.error.is_none() {
                        ui.label(Text::ProjectScenesEmpty.plain());
                    }
                    let max_height = (ctx.content_rect().height() * 0.42).clamp(96.0, 310.0);
                    let row_height = 28.0;
                    let mut list = egui::ScrollArea::vertical().max_height(max_height);
                    if std::mem::take(&mut self.scroll_to_selection) {
                        let step = row_height + ui.spacing().item_spacing.y;
                        let offset = self.selected as f32 * step - max_height * 0.5;
                        list = list.vertical_scroll_offset(offset.max(0.0));
                    }
                    list.show_rows(ui, row_height, self.matches.len(), |ui, visible| {
                        for index in visible {
                            let row = &self.rows[self.matches[index]];
                            let vcs = self
                                .version_control
                                .as_ref()
                                .and_then(|status| status.file(&row.filename));
                            let text = row_text(row, vcs);
                            let response = ui
                                .add_enabled(
                                    self.loading.is_none(),
                                    egui::Button::selectable(self.selected == index, text)
                                        .min_size(egui::vec2(ui.available_width(), row_height))
                                        .truncate(),
                                )
                                .on_hover_text(row_tooltip(row, vcs));
                            if response.clicked() {
                                self.selected = index;
                                activate |= response.double_clicked()
                                    || !ui.input(|input| input.pointer.any_click());
                            }
                        }
                    });
                }
                if let Some(error) = &self.error {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                let cancel = Text::ComponentCancel.plain();
                if self.chosen.is_some() {
                    let discard = Text::ComponentDiscardOpen.plain();
                    let save = Text::ComponentSaveOpen.plain();
                    kit::dialog_footer(ui, &[discard, cancel, save], |ui| {
                        let discard = kit::button(ui, discard).clicked();
                        let cancel = kit::button(ui, cancel).clicked();
                        let save = kit::primary_button(ui, save);
                        if std::mem::take(&mut self.search_focus) {
                            save.request_focus();
                        }
                        if cancel {
                            outcome = Some(Outcome::Cancel);
                        } else if save.clicked() || discard {
                            let (pin, scene) = self.chosen.take().expect("confirmed scene");
                            outcome = Some(Outcome::Open(pin, scene, save.clicked()));
                        }
                    });
                } else {
                    let opening = self.purpose == Purpose::Open;
                    let primary = if opening {
                        Text::ComponentOpen
                    } else {
                        Text::ProjectScenesChoose
                    }
                    .plain();
                    let browse = Text::Browse.plain();
                    let refresh = Text::ProjectScenesRefresh.plain();
                    let actions: &[&str] = if opening {
                        &[refresh, browse, cancel, primary]
                    } else {
                        &[refresh, cancel, primary]
                    };
                    kit::dialog_footer(ui, actions, |ui| {
                        let ready = self.loading.is_none() && self.scan.is_none();
                        if ui
                            .add_enabled_ui(ready, |ui| kit::button(ui, refresh))
                            .inner
                            .clicked()
                        {
                            self.refresh(ctx);
                        }
                        if opening && kit::button(ui, browse).clicked() {
                            outcome = Some(Outcome::Browse);
                        }
                        if kit::button(ui, cancel).clicked() {
                            outcome = Some(Outcome::Cancel);
                        }
                        activate |= ui
                            .add_enabled_ui(ready && !self.matches.is_empty(), |ui| {
                                kit::primary_button(ui, primary)
                            })
                            .inner
                            .clicked();
                    });
                }
            });
        if activate && outcome.is_none() && self.scan.is_none() && self.loading.is_none() {
            self.load(ctx);
            self.search_focus = true;
        }
        outcome
    }

    pub fn problem(&mut self, error: String) {
        self.error = Some(error);
        self.search_focus = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_scenes_rows_show_the_git_letter_and_tooltip() {
        let project = tempfile::tempdir().unwrap();
        for file in ["Harbor.scene.json", "Rail.scene.json", "Yard.scene.json"] {
            std::fs::write(project.path().join(file), "{}").unwrap();
        }
        let directory = ProjectDirectory::capture(project.path()).unwrap();
        let rows = directory
            .scene_rows("Yard.scene.json", &AtomicBool::new(false))
            .unwrap();
        let id = "0".repeat(40);
        let output = format!(
            "# branch.head main\0\
             1 .M N... 100644 100644 100644 {id} {id} Harbor.scene.json\0\
             u UU N... 100644 100644 100644 100644 {id} {id} {id} Yard.scene.json\0"
        );
        let status = super::super::version_control::parse(output.as_bytes(), "");
        let texts: Vec<_> = rows
            .iter()
            .map(|row| {
                let vcs = status.file(&row.filename);
                (row_text(row, vcs), row_tooltip(row, vcs))
            })
            .collect();
        let find = |name: &str| {
            texts
                .iter()
                .find(|(text, _)| text.starts_with(name))
                .unwrap()
        };
        assert_eq!(find("Harbor").0, "Harbor.scene.json  ·  M");
        assert_eq!(
            find("Harbor").1,
            "Harbor.scene.json\nVersion control: Modified"
        );
        assert_eq!(find("Rail").0, "Rail.scene.json");
        assert_eq!(find("Rail").1, "Rail.scene.json");
        assert_eq!(find("Yard").0, "Yard.scene.json  ·  Open  ·  C");
    }

    #[test]
    fn project_scenes_escape_restores_cached_rows_and_search_focus_before_cancelling() {
        let project = tempfile::tempdir().unwrap();
        let active = project.path().join("current.scene.json");
        for file in [
            "Harbor.scene.json",
            "Harbor Night.scene.json",
            "Rail.scene.json",
        ] {
            std::fs::write(project.path().join(file), "{}").unwrap();
        }
        let directory = ProjectDirectory::capture(project.path()).unwrap();
        // Load the listing once. Subsequent events cannot scan this fixture.
        let rows = directory
            .scene_rows("current.scene.json", &AtomicBool::new(false))
            .unwrap();
        let mut picker = Picker::new(Purpose::Open, Err("Cached listing only".into()), &active);
        picker.rows = rows;
        picker.initial_scan = false;
        picker.search();
        assert_eq!(picker.matches.len(), 3);

        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let frame = |picker: &mut Picker, events| {
            let mut outcome = None;
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    outcome = picker.show(ui.ctx(), false);
                },
            )
            .textures_delta
            .clear();
            outcome
        };
        let key = |key| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect()
        };

        assert!(frame(&mut picker, vec![]).is_none());
        let search_focus = ctx.memory(|memory| memory.focused()).unwrap();
        assert!(frame(&mut picker, vec![egui::Event::Text("Harbor".into())]).is_none());
        assert_eq!(picker.matches.len(), 2);
        assert!(frame(&mut picker, key(egui::Key::ArrowDown)).is_none());
        assert_eq!(picker.selected, 1);
        assert!(frame(&mut picker, key(egui::Key::ArrowUp)).is_none());
        assert_eq!(picker.selected, 0);
        assert!(frame(&mut picker, key(egui::Key::Enter)).is_none());
        assert!(picker.loading.is_none());
        assert!(frame(&mut picker, vec![]).is_none());
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(search_focus));

        assert!(frame(&mut picker, key(egui::Key::Escape)).is_none());
        assert!(picker.search.is_empty());
        assert_eq!(picker.matches.len(), 3);
        assert!(picker.scan.is_none());
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(search_focus));
        assert!(matches!(
            frame(&mut picker, key(egui::Key::Escape)),
            Some(Outcome::Cancel)
        ));
    }
}
