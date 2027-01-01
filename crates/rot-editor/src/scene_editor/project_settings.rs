//! Edit → Project Settings…: settings that belong to the project rather than
//! to this computer (Project, Input Actions, Player, Build), in the same page
//! layout as Preferences.
use crate::{
    strings::Text,
    ui_kit::tokens::{CONTROL_HEIGHT, SPACE_S},
};
use eframe::egui;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ProjectPage {
    #[default]
    Project,
    InputActions,
    GameVariables,
    ShaderValues,
    Audio,
    Physics,
    Localization,
    Player,
    Build,
}
impl ProjectPage {
    const ALL: [Self; 9] = [
        Self::Project,
        Self::InputActions,
        Self::GameVariables,
        Self::ShaderValues,
        Self::Audio,
        Self::Physics,
        Self::Localization,
        Self::Player,
        Self::Build,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::InputActions => "Input Actions",
            Self::GameVariables => Text::GameVariablesPage.plain(),
            Self::ShaderValues => Text::ShaderValuesPage.plain(),
            Self::Audio => Text::AudioPage.plain(),
            Self::Physics => Text::PhysicsPage.plain(),
            Self::Localization => Text::LocalizationPage.plain(),
            Self::Player => Text::PlayerPage.plain(),
            Self::Build => "Build",
        }
    }
}

pub(super) fn project_identity(ui: &mut egui::Ui, path: Option<&Path>) {
    let folder = path.and_then(Path::parent);
    let name = folder.and_then(Path::file_name).map_or_else(
        || "Untitled".into(),
        |name| name.to_string_lossy().into_owned(),
    );
    let location = folder.map_or_else(
        || "Not saved yet".into(),
        |folder| folder.display().to_string(),
    );
    crate::ui_kit::property_row(ui, Text::ComponentName.plain(), |ui| {
        ui.label(name)
            .on_hover_text(Text::TheProjectFoldersName.plain());
    });
    crate::ui_kit::property_row(ui, Text::Location.plain(), |ui| {
        ui.add(egui::Label::new(&location).truncate())
            .on_hover_text(&location);
    });
}

pub(super) fn settings_window(
    ctx: &egui::Context,
    page: &mut ProjectPage,
    open: &mut bool,
    locked: bool,
    player_available: bool,
    show_me: Option<&mut bool>,
    mut body_ui: impl FnMut(&mut egui::Ui, ProjectPage),
) {
    let screen = ctx.content_rect();
    let mut close = false;
    egui::Window::new(Text::ProjectSettings.plain())
        .open(open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .fixed_size(egui::vec2(
            (screen.width() - 64.0).clamp(220.0, 680.0),
            (screen.height() - 120.0).clamp(160.0, 560.0),
        ))
        .show(ctx, |ui| {
            let footer = CONTROL_HEIGHT + SPACE_S;
            let body = (ui.available_height() - 8.0 - footer).max(48.0);
            let previous = *page;
            ui.horizontal_top(|ui| {
                ui.set_min_height(body);
                ui.vertical(|ui| {
                    ui.set_width(120.0);
                    for candidate in ProjectPage::ALL
                        .into_iter()
                        .filter(|page| *page != ProjectPage::Player || player_available)
                    {
                        ui.add_enabled_ui(!locked, |ui| {
                            let item = ui.selectable_value(page, candidate, candidate.label());
                            crate::scene_editor::mark_for_tutorial(ui, candidate.label(), &item);
                        });
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    // A page click should blur the active translation before
                    // the old page and its draft are discarded.
                    if previous == ProjectPage::Localization || *page == ProjectPage::Localization {
                        ui.set_height(body);
                        body_ui(ui, ProjectPage::Localization);
                        return;
                    }
                    if matches!(
                        *page,
                        ProjectPage::InputActions
                            | ProjectPage::GameVariables
                            | ProjectPage::ShaderValues
                            | ProjectPage::Audio
                            | ProjectPage::Physics
                            | ProjectPage::Build
                    ) {
                        ui.spacing_mut().scroll = egui::style::ScrollStyle {
                            foreground_color: true,
                            ..egui::style::ScrollStyle::solid()
                        };
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(if *page == ProjectPage::Physics {
                            "physics-settings-page"
                        } else {
                            "project-settings-page"
                        })
                        .max_height(body)
                        // Key capture ends if its button is not in view at once.
                        .animated(false)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            body_ui(ui, *page);
                            crate::focus::scroll_focus_into_view(ui);
                        });
                });
            });
            let row = egui::vec2(ui.available_width(), CONTROL_HEIGHT);
            let left = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(row, left, |ui| {
                if let Some(show_me) = show_me {
                    *show_me = ui
                        .button(Text::TutorialShowMe.plain())
                        .on_hover_text(Text::TutorialShowMeSettingsTip.plain())
                        .clicked();
                }
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(right, |ui| {
                    let label = Text::ProjectSettingsClose.plain();
                    let button = ui
                        .button(label)
                        .on_hover_text(Text::ProjectSettingsCloseTip.plain());
                    crate::scene_editor::mark_for_tutorial(ui, label, &button);
                    close = button.clicked();
                });
            });
        });
    *open &= !close;
}
