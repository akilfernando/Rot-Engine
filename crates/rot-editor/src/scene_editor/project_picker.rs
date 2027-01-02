//! The project hub. Open a configured startup, a recent scene, or a chosen file.
use super::*;
use crate::strings::Text;
use std::{fs, path::Path};

#[cfg(target_os = "linux")]
mod hub_endpoint;
mod request;
pub(super) use request::refuse_new_project_startup;
#[cfg(target_os = "linux")]
mod request_lock;
#[cfg(windows)]
#[path = "project_picker/request_lock_windows.rs"]
mod request_lock;
pub(super) mod templates;
use templates::Template;
pub(super) use templates::{add_game_camera, enable_sun_shadow};

/// The project hub, shown at launch and by File → Open Project….
#[derive(Default)]
pub(super) struct ProjectPicker {
    pub(super) switching: bool,
    form: Option<ProjectForm>,
    request: Option<request::NewProjectRequest>,
    #[cfg(target_os = "linux")]
    hub_endpoint: Option<hub_endpoint::HubEndpoint>,
    #[cfg(target_os = "linux")]
    hub_endpoint_attempted: bool,
    error: String,
    search: String,
    /// The first-launch AI step was answered (Connect or Not Now).
    ai_step_done: bool,
    /// Set when the creator chose Connect an AI App…; the host opens the dialog.
    pub(super) connect_ai: bool,
    /// Set when the creator chose Remove from List on a project.
    pub(super) remove: Option<PathBuf>,
    /// The scene of a project just created with Start the Tutorial.
    tutorial: Option<PathBuf>,
}

const HUB_WIDTH: f32 = 880.0;
const PROJECT_ROW: f32 = 44.0;
const MODIFIED_COLUMN: f32 = 140.0;

impl ProjectPicker {
    pub(super) fn report_error(&mut self, error: String) {
        self.error = error;
    }

    pub(super) fn switching() -> Self {
        Self {
            switching: true,
            ..Self::default()
        }
    }

    /// New Project, set up for the tutorial. Cancel leads back to the hub.
    pub(super) fn switching_to_tutorial() -> Self {
        Self {
            form: Some(ProjectForm {
                tutorial: true,
                ..ProjectForm::new_project()
            }),
            ..Self::switching()
        }
    }

    /// The scene to start the tutorial in, for who decides whether it opens.
    pub(super) fn take_tutorial(&mut self) -> Option<PathBuf> {
        self.tutorial.take()
    }

    /// Keep what the creator chose here in `workspace`, which goes on to the
    /// opened project.
    pub(super) fn apply_choices(&mut self, workspace: &mut Workspace) {
        if let Some(scene) = self.tutorial.take() {
            workspace.tutorial_scene = Some(scene);
        }
        if let Some(path) = self.remove.take() {
            workspace.prefs.projects.retain(|p| p != &path);
            workspace.prefs.recent.retain(|p| p != &path);
            workspace.changed();
            workspace.flush();
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        workspace: &Workspace,
    ) -> (Option<OpenedScene>, bool) {
        use crate::ui_kit::{self as kit, tokens::*};
        let mut chosen = None;
        let mut back = self.switching
            && self.form.is_none()
            && ui.memory(|memory| memory.focused().is_none())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let palette = kit::colors(ui);
        let ai_step = !self.switching
            && workspace.first_launch
            && workspace.prefs.style.is_some()
            && !self.ai_step_done;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.background)
                    .inner_margin(SPACE_XL),
            )
            .show(ui, |ui| {
                let width = ui.available_width().clamp(1.0, HUB_WIDTH);
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, ui.available_height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            back |= self.header(ui);
                            ui.add_space(SPACE_XL);
                            if ai_step {
                                self.ai_step_ui(ui);
                                ui.add_space(SPACE_L);
                            }
                            ui.horizontal(|ui| {
                                ui.set_min_height(CONTROL_HEIGHT);
                                ui.label(
                                    egui::RichText::new(Text::Projects.plain())
                                        .font(kit::semibold(TEXT_DIALOG_TITLE)),
                                );
                                kit::align_actions_right(
                                    ui,
                                    &[
                                        Text::LabelOpenProject.plain(),
                                        Text::LabelNewProject.plain(),
                                    ],
                                );
                                if kit::button(ui, Text::LabelOpenProject.plain())
                                    .on_hover_text(Text::OpenProject.plain())
                                    .clicked()
                                {
                                    self.form = Some(ProjectForm::open_project());
                                }
                                if kit::primary_button(ui, Text::LabelNewProject.plain())
                                    .on_hover_text(Text::NewProject.plain())
                                    .clicked()
                                {
                                    self.form = Some(ProjectForm::new_project());
                                }
                            });
                            ui.add_space(SPACE_M);
                            let projects = &workspace.prefs.projects;
                            if !projects.is_empty() {
                                let search =
                                    kit::search_field(ui, &mut self.search, Text::Search.plain());
                                if ui.input_mut(|i| {
                                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
                                }) {
                                    search.request_focus();
                                }
                                ui.add_space(SPACE_S);
                            }
                            for (message, color) in [
                                (&workspace.error, palette.warning),
                                (&self.error, palette.error),
                            ] {
                                if !message.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!("⚠ {message}"))
                                                .color(color),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                            if projects.is_empty() {
                                empty_projects(ui, Text::NoRecentProjects);
                                return;
                            }
                            let needle = self.search.trim().to_lowercase();
                            let visible: Vec<&PathBuf> = projects
                                .iter()
                                .filter(|path| {
                                    needle.is_empty()
                                        || path.to_string_lossy().to_lowercase().contains(&needle)
                                })
                                .collect();
                            if visible.is_empty() {
                                empty_projects(ui, Text::NoResults);
                                return;
                            }
                            column_header(ui);
                            let now = std::time::SystemTime::now();
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show_rows(ui, PROJECT_ROW, visible.len(), |ui, range| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    for path in &visible[range] {
                                        let response = project_row(ui, path, now);
                                        response.context_menu(|ui| {
                                            if ui
                                                .button(Text::AssetShowInFileManager.plain())
                                                .clicked()
                                            {
                                                let folder = path.parent().unwrap_or(path);
                                                if let Err(error) =
                                                    crate::platform::shell::open_in_file_manager(
                                                        folder,
                                                    )
                                                {
                                                    self.error = format!(
                                                        "Couldn't open the file manager. {error}."
                                                    );
                                                }
                                                ui.close();
                                            }
                                            if ui.button(Text::RemoveFromList.plain()).clicked() {
                                                self.remove = Some((*path).clone());
                                                ui.close();
                                            }
                                        });
                                        if response.clicked() {
                                            match open_from_folder(
                                                path.parent().unwrap_or(path),
                                                path,
                                            ) {
                                                Ok(session) => chosen = Some(session),
                                                Err(error) => {
                                                    self.error = format!(
                                                        "Couldn't open {}. {error}",
                                                        path.display()
                                                    )
                                                }
                                            }
                                        }
                                    }
                                });
                        },
                    );
                });
            });
        if let Some(form) = &mut self.form {
            let (session, close) = form.show(ui.ctx());
            self.tutorial = form.tutorial_scene(session.as_ref());
            if close {
                self.form = None;
            }
            chosen = session.or(chosen);
        }
        if back {
            (None, true)
        } else {
            (chosen, false)
        }
    }

    fn header(&self, ui: &mut egui::Ui) -> bool {
        use crate::ui_kit::{self as kit, tokens::*};
        let palette = kit::colors(ui);
        egui::Frame::new()
            .fill(palette.chrome)
            .stroke(egui::Stroke::new(1.0, palette.divider))
            .corner_radius(RADIUS_WINDOW)
            .inner_margin(SPACE_L)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), SPACE_XL * 3.0),
                    egui::Sense::hover(),
                );
                let art_end = if self.switching {
                    rect.right() - 144.0
                } else {
                    rect.right()
                };
                // Keep the illustration clear of the title and Back to Editor.
                let art = egui::Rect::from_min_max(
                    egui::pos2(
                        rect.left().max(art_end - 320.0).max(rect.left() + 290.0),
                        rect.top(),
                    ),
                    egui::pos2(art_end, rect.bottom()),
                );
                if art.width() >= 80.0 {
                    kit::motif::hub_threads(ui, art);
                }
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        if crate::editor_theme::style(ui.ctx()) == crate::editor_theme::Style::Rot {
                            crate::branding::mark(ui, 56.0);
                        }
                        ui.label(
                            egui::RichText::new(Text::RotEngine.plain()).font(kit::semibold(32.0)),
                        );
                        self.switching
                            && ui
                                .with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        kit::button(ui, Text::BackToEditor.plain())
                                            .on_hover_text(Text::BackToEditorEscape.plain())
                                            .clicked()
                                    },
                                )
                                .inner
                    },
                )
                .inner
            })
            .inner
    }

    /// The optional first-launch step after the style chooser.
    fn ai_step_ui(&mut self, ui: &mut egui::Ui) {
        use crate::ui_kit::{self as kit, tokens::*};
        let palette = kit::colors(ui);
        egui::Frame::new()
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0, palette.divider))
            .corner_radius(RADIUS_MENU)
            .inner_margin(SPACE_M)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(CONTROL_HEIGHT);
                    ui.label(
                        egui::RichText::new(Text::AiConnection.plain())
                            .font(kit::semibold(TEXT_TITLE)),
                    );
                    kit::align_actions_right(
                        ui,
                        &[Text::NotNow.plain(), Text::ConnectAnAiApp.plain()],
                    );
                    if kit::button(ui, Text::NotNow.plain())
                        .on_hover_text(Text::ProjectPickerConnectLaterFromThe.plain())
                        .clicked()
                    {
                        self.ai_step_done = true;
                    }
                    if kit::button(ui, Text::ConnectAnAiApp.plain())
                        .on_hover_text(Text::ProjectPickerLetAnAiApp.plain())
                        .clicked()
                    {
                        self.connect_ai = true;
                        self.ai_step_done = true;
                    }
                });
            });
    }
}

impl SceneEditor {
    /// Act on what the hub asked for this frame: the Connect an AI App dialog
    /// and Remove from List.
    pub(super) fn hub_requests(&mut self, picker: &mut ProjectPicker, ctx: &egui::Context) {
        #[cfg(unix)]
        {
            if std::mem::take(&mut picker.connect_ai) {
                self.ai_apps.show();
            }
            self.ai_apps_ui(ctx);
        }
        #[cfg(not(unix))]
        let _ = ctx;
        picker.apply_choices(&mut self.workspace);
    }
}

fn empty_projects(ui: &mut egui::Ui, message: Text) {
    use crate::ui_kit::{self as kit, tokens::*};
    let palette = kit::colors(ui);
    egui::Frame::new()
        .fill(palette.surface)
        .stroke(egui::Stroke::new(1.0, palette.divider))
        .corner_radius(RADIUS_MENU)
        .inner_margin(SPACE_M)
        .show(ui, |ui| {
            ui.set_min_size(egui::vec2(ui.available_width(), SPACE_XL * 5.0));
            kit::empty_state(ui, message.plain(), None);
        });
}

fn column_header(ui: &mut egui::Ui) {
    use crate::ui_kit::{self as kit, tokens::*};
    let palette = kit::colors(ui);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ROW_HEIGHT),
        egui::Sense::hover(),
    );
    let font = egui::FontId::proportional(TEXT_SMALL);
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS_CONTROL, palette.chrome);
    painter.text(
        egui::pos2(rect.left() + SPACE_M, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "Name",
        font.clone(),
        palette.secondary,
    );
    painter.text(
        egui::pos2(rect.right() - MODIFIED_COLUMN, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "Modified",
        font,
        palette.secondary,
    );
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, palette.divider),
    );
}

/// One project: its folder name over its path, and when its scene last
/// changed. The whole row opens the project; Enter does too when focused.
fn project_row(ui: &mut egui::Ui, scene: &Path, now: std::time::SystemTime) -> egui::Response {
    use crate::ui_kit::{self as kit, tokens::*};
    let palette = kit::colors(ui);
    let folder = scene.parent().unwrap_or(scene);
    let name = folder
        .file_name()
        .unwrap_or(folder.as_os_str())
        .to_string_lossy()
        .into_owned();
    let modified = fs::metadata(scene).and_then(|meta| meta.modified()).ok();
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), PROJECT_ROW),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(
            rect.shrink2(egui::vec2(0.0, 1.0)),
            RADIUS_CONTROL,
            if response.hovered() || response.has_focus() {
                palette.hover
            } else {
                palette.surface
            },
        );
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                RADIUS_CONTROL,
                egui::Stroke::new(FOCUS_RING, palette.accent),
                egui::StrokeKind::Inside,
            );
        }
        let text_width = (rect.width() - MODIFIED_COLUMN - 2.0 * SPACE_M).max(1.0);
        let line = |text: String, size: f32| {
            egui::WidgetText::from(egui::RichText::new(text).size(size)).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                text_width,
                egui::TextStyle::Body,
            )
        };
        let left = rect.left() + SPACE_M;
        painter.galley(
            egui::pos2(left, rect.top() + SPACE_XS + 2.0),
            line(name, TEXT_BODY),
            palette.text,
        );
        painter.galley(
            egui::pos2(
                left,
                rect.top() + SPACE_XS + 2.0 + TEXT_BODY + SPACE_XS + 2.0,
            ),
            line(folder.display().to_string(), TEXT_SMALL),
            palette.secondary,
        );
        let (when, color) = match modified {
            Some(time) => (time_ago(now, time), palette.secondary),
            None => ("⚠ Missing".to_owned(), palette.warning),
        };
        painter.text(
            egui::pos2(rect.right() - MODIFIED_COLUMN, rect.center().y),
            egui::Align2::LEFT_CENTER,
            when,
            egui::FontId::proportional(TEXT_SMALL),
            color,
        );
    }
    response.on_hover_text(scene.display().to_string())
}

/// "Just now", "5 minutes ago", "Yesterday", "3 months ago": Unity Hub's style.
pub(super) fn time_ago(now: std::time::SystemTime, then: std::time::SystemTime) -> String {
    let seconds = now.duration_since(then).map_or(0, |age| age.as_secs());
    let unit = |count: u64, name: &str| {
        if count == 1 {
            format!("1 {name} ago")
        } else {
            format!("{count} {name}s ago")
        }
    };
    match seconds {
        0..60 => "Just now".into(),
        60..3_600 => unit(seconds / 60, "minute"),
        3_600..86_400 => unit(seconds / 3_600, "hour"),
        86_400..172_800 => "Yesterday".into(),
        172_800..2_592_000 => unit(seconds / 86_400, "day"),
        2_592_000..31_536_000 => unit(seconds / 2_592_000, "month"),
        _ => unit(seconds / 31_536_000, "year"),
    }
}

pub(super) struct ProjectForm {
    /// Some for New Project, None for Open Project.
    name: Option<String>,
    template: Template,
    /// Start the Tutorial. Only Basic 3D has the objects it needs.
    tutorial: bool,
    path: String,
    error: String,
    focus: bool,
    browse: FileBrowser,
}

impl ProjectForm {
    pub(super) fn new_project() -> Self {
        let home = rot_support::platform::dirs::home_dir().unwrap_or_default();
        let projects = home.join("Projects");
        let location = if projects.is_dir() { projects } else { home };
        Self::new(Some(String::new()), location.display().to_string())
    }

    fn open_project() -> Self {
        Self::new(None, String::new())
    }

    fn new(name: Option<String>, path: String) -> Self {
        Self {
            name,
            template: Template::default(),
            tutorial: false,
            path,
            error: String::new(),
            focus: true,
            browse: FileBrowser::default(),
        }
    }

    /// The scene to start the tutorial in, once `opened` is created.
    fn tutorial_scene(&self, opened: Option<&OpenedScene>) -> Option<PathBuf> {
        match opened? {
            OpenedScene::Components(path, _) => {
                let start = self.tutorial && self.template == Template::Basic3d;
                (self.name.is_some() && start).then(|| path.clone())
            }
            OpenedScene::Published(_) | OpenedScene::Picked(..) => None,
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) -> (Option<OpenedScene>, bool) {
        self.show_with_commit_check(ctx, || true)
    }

    fn show_with_commit_check(
        &mut self,
        ctx: &egui::Context,
        can_commit: impl FnOnce() -> bool,
    ) -> (Option<OpenedScene>, bool) {
        use crate::ui_kit::{self as kit, tokens::*};
        let creating = self.name.is_some();
        let mut session = None;
        let mut close = false;
        egui::Modal::new(egui::Id::unique("project_form"))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                let screen = ctx.content_rect();
                let width = (screen.width() - 44.0).clamp(115.0, 480.0);
                ui.set_width(width);
                kit::dialog_heading(
                    ui,
                    if creating {
                        Text::NewProject.plain()
                    } else {
                        Text::OpenProject.plain()
                    },
                );
                let footer_height = CONTROL_HEIGHT + 2.0 * SPACE_M;
                let editing = kit::dialog_body(
                    ui,
                    "project_form_body",
                    (screen.height() - footer_height - 120.0).max(48.0),
                    |ui| {
                        let mut editing = false;
                        if creating {
                            self.templates_ui(ui);
                            ui.add_space(SPACE_M);
                        }
                        if let Some(name) = &mut self.name {
                            let field = kit::property_row(ui, Text::ProjectName.plain(), |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(name)
                                        .desired_width(ui.available_width())
                                        .char_limit(128),
                                )
                            });
                            editing = field.has_focus() || field.lost_focus();
                            if std::mem::take(&mut self.focus) {
                                field.request_focus();
                            }
                        }
                        let destination = self
                            .name
                            .as_deref()
                            .filter(|name| !name.trim().is_empty())
                            .map(|name| Path::new(self.path.trim()).join(name.trim()));
                        let field = kit::property_row(ui, Text::Location.plain(), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SPACE_XS;
                                let browse_width = 72.0;
                                let field = ui.add(
                                    egui::TextEdit::singleline(&mut self.path)
                                        .desired_width(
                                            (ui.available_width() - browse_width - SPACE_XS)
                                                .max(MIN_HIT),
                                        )
                                        .char_limit(4096),
                                );
                                self.browse.show(
                                    ui,
                                    &mut self.path,
                                    &mut self.error,
                                    BrowseKind::Directory,
                                );
                                field
                            })
                            .inner
                        });
                        let field = match &destination {
                            Some(folder) => {
                                field.on_hover_text(format!("Creates {}", folder.display()))
                            }
                            None if creating => {
                                field.on_hover_text(Text::ProjectPickerTheFolderTheProject.plain())
                            }
                            None => {
                                field.on_hover_text(Text::ProjectPickerAProjectFolderOr.plain())
                            }
                        };
                        editing |= field.has_focus() || field.lost_focus();
                        if std::mem::take(&mut self.focus) {
                            field.request_focus();
                        }
                        if creating {
                            let possible = self.template == Template::Basic3d;
                            let mut start = self.tutorial && possible;
                            ui.add_enabled_ui(possible, |ui| {
                                let tick = ui
                                    .checkbox(&mut start, Text::TutorialInNewProject.plain())
                                    .on_hover_text(Text::TutorialInNewProjectTip.plain())
                                    .on_disabled_hover_text(
                                        Text::TutorialInNewProjectTemplate.plain(),
                                    );
                                if tick.changed() {
                                    self.tutorial = start;
                                }
                            });
                        }
                        if !self.error.is_empty() {
                            ui.add_space(SPACE_XS);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("⚠ {}", self.error))
                                        .color(kit::colors(ui).error),
                                )
                                .wrap(),
                            );
                        }
                        editing
                    },
                );
                let primary = if creating { "Create Project" } else { "Open" };
                kit::dialog_footer(ui, &[Text::ComponentCancel.plain(), primary], |ui| {
                    let cancel = kit::button(ui, Text::ComponentCancel.plain()).clicked()
                        || ui
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                    let submit = kit::primary_button(ui, primary).clicked();
                    let enter = editing
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    if cancel {
                        close = true;
                    } else if submit || enter {
                        if !can_commit() {
                            close = true;
                            return;
                        }
                        let location = Path::new(self.path.trim());
                        let result = match &self.name {
                            Some(name) => create_project(location, name, self.template),
                            None => open_project(location),
                        };
                        match result {
                            Ok(opened) => {
                                session = Some(opened);
                                close = true;
                            }
                            Err(error) => self.error = error,
                        }
                    }
                });
            });
        (session, close)
    }

    /// Template tiles, like the template grid in Unity Hub and Unreal's
    /// Project Browser. Tab reaches each; Enter or Space selects.
    fn templates_ui(&mut self, ui: &mut egui::Ui) {
        use crate::ui_kit::{self as kit, tokens::*};
        kit::section_title(ui, Text::Template.plain());
        ui.add_space(SPACE_XS);
        let palette = kit::colors(ui);
        ui.columns(Template::ALL.len(), |columns| {
            for (ui, template) in columns.iter_mut().zip(Template::ALL) {
                let selected = self.template == template;
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 92.0),
                    egui::Sense::click(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::RadioButton,
                        true,
                        selected,
                        template.label(),
                    )
                });
                let painter = ui.painter();
                painter.rect_filled(
                    rect,
                    RADIUS_MENU,
                    if selected {
                        palette.selection
                    } else if response.hovered() {
                        palette.hover
                    } else {
                        palette.surface
                    },
                );
                let (width, color) = if response.has_focus() {
                    (FOCUS_RING, palette.accent)
                } else if selected {
                    (1.0, palette.accent)
                } else {
                    (1.0, palette.divider)
                };
                painter.rect_stroke(
                    rect,
                    RADIUS_MENU,
                    egui::Stroke::new(width, color),
                    egui::StrokeKind::Inside,
                );
                let art = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.top() + 34.0),
                    egui::vec2(72.0, 44.0),
                );
                template_art(painter, art, template, palette);
                painter.text(
                    egui::pos2(rect.center().x, rect.bottom() - SPACE_M),
                    egui::Align2::CENTER_BOTTOM,
                    template.label(),
                    kit::semibold(TEXT_BODY),
                    palette.text,
                );
                if response.on_hover_text(template.tooltip()).clicked() {
                    self.template = template;
                }
            }
        });
    }
}

/// A small line drawing of what the template contains.
fn template_art(
    painter: &egui::Painter,
    art: egui::Rect,
    template: Template,
    palette: &crate::ui_kit::palette::Palette,
) {
    let stroke = egui::Stroke::new(1.5, palette.secondary);
    // Horizon and sun, in both templates.
    let sun = art.right_top() + egui::vec2(-8.0, 8.0);
    painter.circle_stroke(sun, 5.0, stroke);
    if template == Template::Empty {
        painter.hline(art.x_range(), art.bottom() - 6.0, stroke);
        return;
    }
    // Ground plane in perspective, and a cube standing on it.
    let ground = [
        egui::pos2(art.left() + 14.0, art.bottom() - 16.0),
        egui::pos2(art.right() - 14.0, art.bottom() - 16.0),
        egui::pos2(art.right(), art.bottom()),
        egui::pos2(art.left(), art.bottom()),
    ];
    painter.add(egui::Shape::closed_line(ground.to_vec(), stroke));
    let c = egui::pos2(art.center().x - 4.0, art.bottom() - 8.0);
    let s = 9.0;
    let front =
        egui::Rect::from_min_max(egui::pos2(c.x - s, c.y - 2.0 * s), egui::pos2(c.x + s, c.y));
    painter.rect_stroke(
        front,
        0,
        egui::Stroke::new(1.5, palette.accent),
        egui::StrokeKind::Middle,
    );
    let depth = egui::vec2(6.0, -6.0);
    painter.add(egui::Shape::line(
        vec![
            front.left_top(),
            front.left_top() + depth,
            front.right_top() + depth,
            front.right_top(),
        ],
        egui::Stroke::new(1.5, palette.accent),
    ));
    painter.add(egui::Shape::line(
        vec![
            front.right_top() + depth,
            front.right_bottom() + depth,
            front.right_bottom(),
        ],
        egui::Stroke::new(1.5, palette.accent),
    ));
}

fn open_project(path: &Path) -> Result<OpenedScene, String> {
    if !path.is_absolute() {
        return Err("Enter an absolute path to a scene file or project folder.".into());
    }
    if path.is_dir() {
        return open_from_folder(path, &path.join("scene.json"));
    }
    OpenedScene::open(path).map_err(|error| format!("Couldn't open {}. {error}", path.display()))
}

fn open_from_folder(root: &Path, fallback: &Path) -> Result<OpenedScene, String> {
    let observation = super::project_startup::Observation::read(root)?;
    if observation.choice().map_err(str::to_owned)?.is_some() {
        return observation.with_source(|selected| {
            let (path, session) = selected.expect("observed configured startup");
            Ok(OpenedScene::Components(
                path.to_path_buf(),
                Box::new(session),
            ))
        });
    }
    OpenedScene::open(fallback)
        .map_err(|error| format!("Couldn't open {}. {error}", fallback.display()))
}

/// Keeps the editor's local files out of Git in a new project.
pub(super) const PROJECT_GITIGNORE: &str = "\
# Rot Engine files that stay on this computer.
.rot-cache/
.rot-assets.lock
.*.rot-lock
.rot-behaviors/
.rot-trash
.rot-editor-debugger.json
";

#[cfg(test)]
pub(super) fn create_basic_project(location: &Path, name: &str) {
    create_project(location, name, Template::Basic3d).unwrap();
}

fn create_project(location: &Path, name: &str, template: Template) -> Result<OpenedScene, String> {
    let name = name.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        || name.ends_with('.')
    {
        return Err("Enter a project name that can be used as a folder name.".into());
    }
    if !location.is_absolute() || !location.is_dir() {
        return Err("Choose an existing folder for the new project.".into());
    }
    let root = location.join(name);
    fs::create_dir(&root).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            format!(
                "{} already exists. Choose a different name or location.",
                root.display()
            )
        } else {
            format!("Couldn't create {}. {error}", root.display())
        }
    })?;
    let scene = root.join("scene.json");
    let settings = root.join(".rot-project.json");
    let assets = root.join("Assets");
    let gitignore = root.join(".gitignore");
    let mut created_assets = false;
    let mut created_gitignore = false;
    let mut created_settings = false;
    let result = (|| -> Result<(), rot_scene::SceneError> {
        fs::create_dir(&assets)?;
        created_assets = true;
        use std::io::Write as _;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&gitignore)?
            .write_all(PROJECT_GITIGNORE.as_bytes())?;
        created_gitignore = true;
        let bytes = super::project_startup::new_project_settings(name)
            .map_err(rot_scene::SceneError::Invalid)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&settings)?;
        created_settings = true;
        file.write_all(&bytes)?;
        drop(file);
        template.save_new(&scene)
    })();
    if let Err(error) = result {
        if created_settings {
            let _ = fs::remove_file(&settings);
        }
        if created_assets {
            let _ = fs::remove_dir(&assets);
        }
        if created_gitignore {
            let _ = fs::remove_file(&gitignore);
        }
        // An empty reservation can be discarded. Preserve any files in the new folder.
        let _ = fs::remove_dir(&root);
        return Err(format!(
            "Couldn't save the first scene in {}. {error}",
            root.display()
        ));
    }
    // Hand over the saved document, exactly as Open Project would.
    OpenedScene::open(&scene).map_err(|error| error.to_string())
}

pub(super) enum BrowseKind {
    Directory,
    OpenScene,
    #[cfg(any(target_os = "linux", windows))]
    BuildParent {
        directory: PathBuf,
    },
    /// Where Render Sequence saves, opened at `directory`.
    #[cfg(any(target_os = "linux", windows))]
    RenderFolder {
        directory: PathBuf,
    },
    #[cfg(target_os = "linux")]
    BuildArchive {
        directory: PathBuf,
        filename: String,
    },
}

pub(super) type BrowseResult = Result<Option<PathBuf>, String>;

#[cfg(test)]
type TestPicker = std::sync::Arc<dyn Fn(BrowseKind) -> BrowseResult + Send + Sync>;

#[derive(Default)]
pub(super) struct FileBrowser {
    pending: Option<std::sync::mpsc::Receiver<BrowseResult>>,
}

impl FileBrowser {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        path: &mut String,
        error: &mut String,
        kind: BrowseKind,
    ) -> bool {
        let mut selected = false;
        if let Some(result) = self
            .pending
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        {
            self.pending = None;
            match result {
                Ok(Some(picked)) => {
                    *path = picked.to_string_lossy().into_owned();
                    error.clear();
                    selected = true;
                }
                Ok(None) => {}
                Err(message) => *error = message,
            }
        }
        if ui
            .add_enabled(
                self.pending.is_none(),
                egui::Button::new(Text::Browse.plain()),
            )
            .clicked()
        {
            self.pending = Some(browse(ui.ctx().clone(), kind));
        }
        selected
    }
}

/// The system's file dialog (through the desktop portal on Linux), on a
/// worker thread so the editor keeps drawing while it is open.
pub(super) fn browse(
    ctx: egui::Context,
    kind: BrowseKind,
) -> std::sync::mpsc::Receiver<BrowseResult> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    #[cfg(test)]
    if let Some(pick) = ctx.data(|data| data.get_temp::<TestPicker>(egui::Id::NULL)) {
        tx.send(pick(kind)).unwrap();
        return rx;
    }
    std::thread::spawn(move || {
        let picked = match kind {
            BrowseKind::Directory => {
                crate::platform::dialogs::pick_folder(Text::ChooseAProjectLocation.plain(), None)
            }
            BrowseKind::OpenScene => crate::platform::dialogs::pick_file(
                Text::ComponentOpenScene.plain(),
                "Rot scene",
                &["json"],
            ),
            #[cfg(any(target_os = "linux", windows))]
            BrowseKind::BuildParent { directory } => crate::platform::dialogs::pick_folder(
                Text::BuildChooseParentFolder.plain(),
                Some(&directory),
            ),
            #[cfg(any(target_os = "linux", windows))]
            BrowseKind::RenderFolder { directory } => crate::platform::dialogs::pick_folder(
                Text::RenderSequenceChoose.plain(),
                Some(&directory),
            ),
            #[cfg(target_os = "linux")]
            BrowseKind::BuildArchive {
                directory,
                filename,
            } => crate::platform::dialogs::save_file(
                Text::BuildChooseArchiveFile.plain(),
                &directory,
                &filename,
            ),
        };
        let _ = tx.send(Ok(picked));
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_project_browse_opens_startup_and_cancel_preserves_a_typed_scene() {
        use egui::accesskit::{Action, ActionRequest, Role, TreeId, TreeUpdate};
        use rot_scene::{component_scene::ComponentScene, Scene, Session};

        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let typed = root.join("scene.json");
        let title = root.join("title.scene.json");
        for (path, id) in [(&typed, "main"), (&title, "title")] {
            ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                .unwrap()
                .save_new(path)
                .unwrap();
        }
        super::super::project_startup::Observation::read(&root)
            .unwrap()
            .use_saved(&title, &ComponentSession::open(&title).unwrap())
            .unwrap();

        let click = |tree: &TreeUpdate, label| {
            let target_node = tree
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::Button && node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing {label} button"))
                .0;
            egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            })
        };
        for (selected, expected) in [(Some(root.clone()), &title), (None, &typed)] {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            ctx.enable_accesskit();
            let pick: TestPicker = std::sync::Arc::new(move |kind| {
                assert!(
                    matches!(kind, BrowseKind::Directory),
                    "Browse in Open Project must request a folder"
                );
                Ok(selected.clone())
            });
            ctx.data_mut(|data| data.insert_temp(egui::Id::NULL, pick));
            let mut form = ProjectForm::open_project();
            form.path = typed.to_str().unwrap().into();
            let mut frame = |event: Option<egui::Event>| {
                let mut result = (None, false);
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events: event.into_iter().collect(),
                        ..Default::default()
                    },
                    |ui| result = form.show(ui.ctx()),
                );
                output.textures_delta.clear();
                (result, output.platform_output.accesskit_update.unwrap())
            };
            frame(None);
            let (_, tree) = frame(None);
            let ((session, close), tree) = frame(Some(click(&tree, Text::Browse.plain())));
            assert!(
                session.is_none() && !close,
                "Browse should leave the form open"
            );
            let ((session, close), _) = frame(Some(click(&tree, Text::ComponentOpen.plain())));
            let Some(OpenedScene::Components(path, _)) = session else {
                panic!("expected the project form to open a scene");
            };
            assert!(close);
            assert_eq!(&path, expected);
        }
    }

    #[test]
    fn unrelated_demo_projects_have_distinct_durable_game_ids() {
        let outer = tempfile::tempdir().unwrap();
        let create = |folder: &str, template| {
            let parent = outer.path().join(folder);
            fs::create_dir(&parent).unwrap();
            create_project(&parent, "Demo", template).unwrap();
            let project = parent.join("Demo");
            let config = project.join(".rot-project.json");
            let raw = fs::read(&config).expect("New Project needs a persistent Game ID");
            let settings: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(settings["player"]["title"], "Demo");
            let id = settings["game_identity"]["id"].as_str().unwrap().to_owned();
            assert_eq!(id.len(), 32);
            assert!(id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));
            let moved = parent.join("Moved game");
            fs::rename(project, &moved).unwrap();
            open_project(&moved).unwrap();
            assert_eq!(fs::read(moved.join(".rot-project.json")).unwrap(), raw);
            id
        };
        let a = create("A", Template::Basic3d);
        assert_ne!(a, create("B", Template::Basic3d));
        assert_ne!(a, create("C", Template::Empty));
    }

    #[test]
    fn new_projects_keep_editor_files_out_of_git() {
        let parent = tempfile::tempdir().unwrap();
        create_project(parent.path(), "Game", Template::Empty).unwrap();
        let root = parent.path().join("Game");
        assert_eq!(
            fs::read_to_string(root.join(".gitignore")).unwrap(),
            PROJECT_GITIGNORE
        );
        let Some(git) = super::super::version_control::tests::isolated_git(parent.path()) else {
            return;
        };
        assert!(super::super::version_control::tests::setup(
            &git,
            &root,
            &["init", "-q", "-b", "main"]
        ));
        for file in [
            ".rot-cache/meshes/a.bin",
            ".rot-assets.lock",
            ".scene.json.rot-lock",
            ".rot-behaviors/abc/main.lua",
            ".rot-trash/old.lua",
            ".rot-editor-debugger.json",
            "Assets/Gate.lua",
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        let status = git
            .status(&root, &std::sync::atomic::AtomicBool::new(false))
            .unwrap();
        let new = super::super::version_control::FileStatus::New;
        for file in [
            ".gitignore",
            ".rot-project.json",
            "scene.json",
            "Assets/Gate.lua",
        ] {
            assert_eq!(status.file(file), Some(new), "{file}");
        }
        assert_eq!(status.file(".rot-assets.lock"), None);
        assert_eq!(status.file(".rot-cache/meshes/a.bin"), None);
        assert_eq!(status.file(".rot-trash/old.lua"), None);
        assert_eq!(status.len(), 4, "{status:?}");
    }

    #[test]
    fn creates_reopenable_project_without_reusing_existing_folder() {
        let parent = tempfile::tempdir().unwrap();
        let OpenedScene::Components(path, created) =
            create_project(parent.path(), "My Project – 夜", Template::Empty).unwrap()
        else {
            panic!("component project")
        };
        let root = parent.path().join("My Project – 夜");
        assert_eq!(path, root.join("scene.json"));
        assert!(root.join("Assets").is_dir());
        assert!(!created.is_dirty());
        let bytes = fs::read(&path).unwrap();
        assert!(create_project(parent.path(), "My Project – 夜", Template::Empty).is_err());
        assert!(create_project(parent.path(), "../escape", Template::Empty).is_err());
        assert!(create_project(parent.path(), "   ", Template::Empty).is_err());
        let OpenedScene::Components(reopened_path, reopened) = open_project(&root).unwrap() else {
            panic!("component project")
        };
        assert_eq!(reopened.scene().id, "main");
        assert_eq!(reopened.scene(), created.scene());
        assert_eq!(reopened.scene().objects.len(), 1, "only the default sun");
        assert!(matches!(
            reopened.scene().objects[0].components[0].kind,
            rot_scene::component_scene::Component::Light {
                kind: rot_scene::LightKind::Directional {
                    shadow: rot_scene::SunShadow { enabled: true, .. }
                },
                ..
            }
        ));
        assert!(reopened.scene().gameplay_camera.is_none());
        assert_eq!(
            reopened.scene().display,
            rot_scene::DisplayProfile::SurfaceHdr {
                exposure_stops: 0.0
            }
        );
        assert_eq!(reopened.scene().sky, Some(rot_scene::Sky::daylight()));
        assert_eq!(
            reopened.scene().post_process,
            Some(rot_scene::PostProcess::default())
        );
        assert_eq!(fs::read(reopened_path).unwrap(), bytes);
    }

    #[test]
    fn hub_opens_v23_project_without_rewriting_scene() {
        use rot_scene::{component_scene::ComponentScene, Scene, Session};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let OpenedScene::Components(opened_path, session) = open_project(folder.path()).unwrap()
        else {
            panic!("component project");
        };
        assert_eq!(opened_path, path);
        assert_eq!(session.scene(), &scene);
        assert!(!session.is_dirty());
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn basic_3d_project_opens_with_ground_sun_cube_and_game_camera() {
        use rot_scene::component_scene::{CameraView, Component};

        let parent = tempfile::tempdir().unwrap();
        let OpenedScene::Components(created_path, created) =
            create_project(parent.path(), "Game", Template::Basic3d).unwrap()
        else {
            panic!("v23 basic 3d template")
        };
        assert_eq!(created_path, parent.path().join("Game").join("scene.json"));
        assert!(parent.path().join("Game/Assets").is_dir());
        assert_eq!(created.revision(), 0);
        assert!(!created.is_dirty());
        let OpenedScene::Components(_, reopened) =
            open_project(&parent.path().join("Game")).unwrap()
        else {
            panic!("v23 basic 3d template")
        };
        let scene = reopened.scene();
        let names: Vec<_> = scene
            .objects
            .iter()
            .map(|object| object.name.as_str())
            .collect();
        assert!(names.contains(&"Ground") && names.contains(&"Cube"));
        assert_eq!(
            scene.display,
            rot_scene::DisplayProfile::SurfaceHdr {
                exposure_stops: 0.0
            }
        );
        assert_eq!(scene.sky, Some(rot_scene::Sky::daylight()));
        assert_eq!(scene.post_process, Some(rot_scene::PostProcess::default()));
        let lights: Vec<_> = scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Light { kind, .. } => Some(kind),
                _ => None,
            })
            .collect();
        assert_eq!(lights.len(), 1);
        assert!(
            matches!(
                lights[0],
                rot_scene::LightKind::Directional {
                    shadow: rot_scene::SunShadow { enabled: true, .. }
                }
            ),
            "the template sun casts shadows: {:?}",
            lights[0]
        );
        let (_, _, camera) = scene.designated_camera().expect("game camera");
        match camera {
            CameraView::Orbit(view) => assert_eq!(
                view.anchor,
                rot_scene::PlayerAnchor::Fixed {
                    position: [0.0, 0.5, 0.0]
                }
            ),
            other => panic!("expected orbit camera, got {other:?}"),
        }
    }
}
