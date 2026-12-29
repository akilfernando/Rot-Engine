//! Project Settings → Build: the project's build configurations and the
//! chosen one's options. Each change is one step of the shared undo history.
use super::super::project_startup::{
    configurations::{Configurations, DEFAULT_CONFIGURATION, MAX_CONFIGURATIONS},
    BuildFormat, BuildPreferences, Observation, CHANGED,
};
use super::component_build_scenes::BuildScenesSettings;
use super::{component_field, ComponentWorkspace};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::{ComponentSession, ProjectPlayerEdit},
    SceneError,
};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfigurationsHistory {
    pub(super) build_configurations: Configurations,
}

/// Default's format and Development Build. The Build dialog also writes them
/// without a step, so Undo puts the old values back whatever they are now.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BuildPreferencesHistory {
    pub(super) default_build: BuildPreferences,
}

fn encode(value: &impl serde::Serialize) -> Result<std::sync::Arc<[u8]>, SceneError> {
    serde_json::to_vec(value)
        .map(Into::into)
        .map_err(|error| SceneError::Invalid(error.to_string()))
}

pub(super) fn publish(
    session: &mut ComponentSession,
    observed: &Observation,
    after: Configurations,
    label: Text,
) -> Result<(), SceneError> {
    let before = observed.configurations().map_err(SceneError::Invalid)?;
    if before == after {
        return Ok(());
    }
    let edit = ProjectPlayerEdit {
        before: encode(&ConfigurationsHistory {
            build_configurations: before.clone(),
        })?,
        after: encode(&ConfigurationsHistory {
            build_configurations: after.clone(),
        })?,
    };
    session.edit_project_player(session.revision(), label.plain(), edit, || {
        observed
            .replace_configurations(&before, &after)
            .map_err(SceneError::Invalid)
    })?;
    Ok(())
}

fn publish_default(
    session: &mut ComponentSession,
    observed: &Observation,
    before: BuildPreferences,
    after: BuildPreferences,
) -> Result<(), SceneError> {
    let edit = ProjectPlayerEdit {
        before: encode(&BuildPreferencesHistory {
            default_build: before,
        })?,
        after: encode(&BuildPreferencesHistory {
            default_build: after,
        })?,
    };
    session.edit_project_player(
        session.revision(),
        Text::BuildConfigurationOptions.plain(),
        edit,
        || {
            observed
                .set_build_preferences(after)
                .map_err(SceneError::Invalid)
        },
    )?;
    Ok(())
}

/// What a project edit failure says on the page.
pub(super) fn failure(error: SceneError) -> String {
    match error {
        SceneError::Invalid(message) if message == CHANGED => {
            Text::BuildScenesReopen.plain().into()
        }
        other => other.to_string(),
    }
}

/// The inline name field of the configuration being renamed.
pub(super) struct Rename {
    name: String,
    focus: bool,
}

enum Edit {
    Choose(Option<String>),
    Add,
    Duplicate,
    Rename(String),
    Delete,
    Options(BuildPreferences),
    Output(String),
}

impl Edit {
    fn label(&self) -> Text {
        match self {
            Self::Choose(_) => Text::BuildConfigurationChooseEdit,
            Self::Add => Text::BuildConfigurationAddEdit,
            Self::Duplicate => Text::BuildConfigurationDuplicateEdit,
            Self::Rename(_) => Text::BuildConfigurationRenameEdit,
            Self::Delete => Text::BuildConfigurationDeleteEdit,
            Self::Options(_) | Self::Output(_) => Text::BuildConfigurationOptions,
        }
    }
}

fn apply(
    session: &mut ComponentSession,
    state: &BuildScenesSettings,
    edit: Edit,
) -> Result<(), String> {
    let observed = &state.observed;
    let all = observed.configurations()?;
    let chosen = state.configuration.as_deref();
    let named = || chosen.ok_or("Choose a configuration other than Default.");
    let label = edit.label();
    let after = match edit {
        Edit::Choose(name) => all.choose(name.as_deref())?,
        Edit::Add => all.add(observed.default_scenes()?)?,
        Edit::Duplicate => {
            all.duplicate(chosen, state.scenes.clone(), observed.build_preferences()?)?
        }
        Edit::Rename(to) => all.rename(named()?, &to)?,
        Edit::Delete => all.delete(named()?)?,
        Edit::Output(typed) => all.with_output(chosen, observed.stored_output(&typed)?)?,
        Edit::Options(after) => match chosen {
            Some(name) => all.with_options(name, after)?,
            None => {
                let before = observed.build_preferences()?;
                return publish_default(session, observed, before, after).map_err(failure);
            }
        },
    };
    publish(session, observed, after, label).map_err(failure)
}

fn format_label(format: BuildFormat) -> Text {
    match format {
        BuildFormat::Folder => Text::BuildFolderFormat,
        BuildFormat::LinuxArchive => Text::BuildArchiveFormat,
    }
}

const FORMATS: &[BuildFormat] = &[
    BuildFormat::Folder,
    #[cfg(target_os = "linux")]
    BuildFormat::LinuxArchive,
];

impl ComponentWorkspace {
    pub(super) fn show_build_configurations(&mut self, ui: &mut egui::Ui, editable: bool) {
        // The scene list draws the error of a project it cannot read.
        let Some(Ok(state)) = &mut self.build_scenes_settings else {
            return;
        };
        let rename = &mut self.build_configuration_rename;
        let mut edit = None;
        ui.heading(Text::BuildConfigurations.plain());
        ui.add_enabled_ui(editable, |ui| {
            edit = list(ui, state, rename);
            ui.add_space(ui_kit::tokens::SPACE_S);
            edit = edit.take().or(options(ui, state));
        });
        if let Some(name) = state.all.missing_choice() {
            let text = Text::BuildConfigurationGone.plain();
            ui_kit::status_warning(ui, &text.replace("{name}", name));
        }
        if let Some(other) = state.all.shares_output(state.configuration.as_deref()) {
            let text = Text::BuildConfigurationSameFolder.plain();
            ui_kit::status_warning(ui, &text.replace("{name}", other));
        }
        if let Err(reason) = &state.output {
            ui_kit::status_warning(ui, reason);
        }
        if let Some(reason) = &state.error {
            ui_kit::status_error(ui, reason);
        }
        if let Some(edit) = edit {
            match apply(&mut self.session, state, edit) {
                Ok(()) => self.build_page_changed(),
                Err(reason) => state.error = Some(reason),
            }
        }
    }

    /// Read the page's settings again after one of its edits.
    pub(super) fn build_page_changed(&mut self) {
        self.build_scenes_settings = None;
        self.player_settings = None;
        self.startup_settings = None;
        self.error = None;
        self.observe_runtime();
    }
}

fn list(
    ui: &mut egui::Ui,
    state: &BuildScenesSettings,
    rename: &mut Option<Rename>,
) -> Option<Edit> {
    let mut edit = None;
    let chosen = state.configuration.as_deref();
    for (index, name) in state.all.names().into_iter().enumerate() {
        let named = (index > 0).then_some(name);
        let selected = named == chosen;
        ui.push_id(("build-configuration", index), |ui| {
            if let Some(draft) = rename
                .as_mut()
                .filter(|draft| selected && draft.name == name)
            {
                #[cfg(test)]
                {
                    let id = ui.next_auto_id();
                    component_field::remember_test_field(ui, Text::BuildConfigurationName, id);
                }
                let mut text = name.to_owned();
                let field = component_field::text(ui, &mut text, |field| {
                    field.desired_width(ui_kit::tokens::CONTROL_HEIGHT * 12.0)
                });
                ui_kit::name_control(
                    &field,
                    egui::Role::TextInput,
                    Text::BuildConfigurationName.plain(),
                    Some(&text),
                );
                let field = field.on_hover_text(Text::BuildConfigurationNameTip.plain());
                if std::mem::take(&mut draft.focus) {
                    field.request_focus();
                } else if !field.has_focus() {
                    *rename = None;
                    if text != name {
                        edit = Some(Edit::Rename(text));
                    }
                }
                return;
            }
            let row = ui.add_sized(
                [ui.available_width(), ui_kit::tokens::CONTROL_HEIGHT],
                egui::Button::selectable(selected, name).truncate(),
            );
            let tip = Text::BuildConfigurationUse.plain().replace("{name}", name);
            if row.on_hover_text(tip).clicked() && !selected {
                edit = Some(Edit::Choose(named.map(str::to_owned)));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        let room = state.all.names().len() < MAX_CONFIGURATIONS;
        let button = |ui: &mut egui::Ui, label: Text, enabled: bool, tip: Text, not: Text| {
            ui.add_enabled_ui(enabled, |ui| ui_kit::button(ui, label.plain()))
                .inner
                .on_hover_text(tip.plain())
                .on_disabled_hover_text(not.plain())
                .clicked()
        };
        if button(
            ui,
            Text::BuildConfigurationAdd,
            room,
            Text::BuildConfigurationAddTip,
            Text::BuildConfigurationFull,
        ) {
            edit = Some(Edit::Add);
        }
        if button(
            ui,
            Text::BuildConfigurationDuplicate,
            room,
            Text::BuildConfigurationDuplicateTip,
            Text::BuildConfigurationFull,
        ) {
            edit = Some(Edit::Duplicate);
        }
        if button(
            ui,
            Text::BuildConfigurationRename,
            chosen.is_some(),
            Text::BuildConfigurationRenameTip,
            Text::BuildConfigurationDefaultStays,
        ) {
            *rename = chosen.map(|name| Rename {
                name: name.to_owned(),
                focus: true,
            });
        }
        if button(
            ui,
            Text::BuildConfigurationDelete,
            chosen.is_some(),
            Text::BuildConfigurationDeleteTip,
            Text::BuildConfigurationDefaultStays,
        ) {
            edit = Some(Edit::Delete);
        }
    });
    edit
}

fn options(ui: &mut egui::Ui, state: &mut BuildScenesSettings) -> Option<Edit> {
    let mut edit = None;
    let before = state.preferences;
    let mut after = before;
    ui_kit::property_row_with_label(ui, Text::BuildOutputFormat.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("build-configuration-format")
            .selected_text(format_label(after.format).plain())
            .show_ui(ui, |ui| {
                for &format in FORMATS {
                    ui.selectable_value(&mut after.format, format, format_label(format).plain());
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::BuildConfigurationFormatTip.plain());
    });
    ui_kit::checkbox_row(ui, &mut after.development, Text::BuildDevelopment.plain())
        .on_hover_text(Text::BuildDevelopmentHint.plain());
    if after != before {
        edit = Some(Edit::Options(after));
    }
    let saved = state
        .all
        .output(state.configuration.as_deref())
        .unwrap_or_default()
        .to_owned();
    ui_kit::property_row_with_label(ui, Text::BuildConfigurationOutput.plain(), |ui, label| {
        let browse = Text::Browse.plain();
        let font = egui::TextStyle::Button.resolve(ui.style());
        let color = egui::Color32::PLACEHOLDER;
        let text = ui.painter().layout_no_wrap(browse.into(), font, color);
        let button = text.size().x + 2.0 * ui.spacing().button_padding.x;
        let width = ui.available_width() - button - ui.spacing().item_spacing.x;
        #[cfg(test)]
        {
            let id = ui.next_auto_id();
            component_field::remember_test_field(ui, Text::BuildConfigurationOutput, id);
        }
        let mut typed = saved.clone();
        component_field::text(ui, &mut typed, |field| {
            field
                .desired_width(width.max(40.0))
                .hint_text(Text::BuildConfigurationOutputEmpty.plain())
        })
        .labelled_by(label)
        .on_hover_text(Text::BuildConfigurationOutputTip.plain());
        if typed.trim() != saved {
            edit = Some(Edit::Output(typed));
        }
        #[cfg(any(target_os = "linux", windows))]
        if let Some(picked) = browse_button(ui, state, browse) {
            edit = Some(Edit::Output(picked));
        }
    });
    edit
}

/// Choose the folder the build goes into. It keeps its own name.
#[cfg(any(target_os = "linux", windows))]
fn browse_button(
    ui: &mut egui::Ui,
    state: &mut BuildScenesSettings,
    label: &str,
) -> Option<String> {
    use super::super::project_picker::{browse, BrowseKind};
    let suggested = suggested_folder(state);
    let choosing = state.browse.is_some();
    if ui
        .add_enabled(!choosing, egui::Button::new(label))
        .on_hover_text(Text::BuildBrowseParentHint.plain())
        .clicked()
    {
        let directory = suggested
            .ancestors()
            .skip(1)
            .find(|folder| folder.is_dir())
            .unwrap_or(state.observed.project_root())
            .to_owned();
        state.browse = Some(browse(
            ui.ctx().clone(),
            BrowseKind::BuildParent { directory },
        ));
    }
    use std::sync::mpsc::TryRecvError;
    let picked = match state.browse.as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => return None,
        Ok(picked) => picked,
        Err(TryRecvError::Disconnected) => Err(String::new()),
    };
    state.browse = None;
    match picked {
        Ok(folder) => {
            let path = folder?.join(suggested.file_name()?);
            let text = path.to_str().map(str::to_owned);
            if text.is_none() {
                state.error = Some(Text::BuildBrowseUnavailable.plain().into());
            }
            text
        }
        Err(_) => {
            state.error = Some(Text::BuildBrowseUnavailable.plain().into());
            None
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
fn suggested_folder(state: &BuildScenesSettings) -> std::path::PathBuf {
    if let Ok(Some(folder)) = &state.output {
        return folder.clone();
    }
    super::super::component_build::default_destination(
        Some(state.observed.project_root()),
        std::path::Path::new(DEFAULT_CONFIGURATION),
        "game",
        state.configuration.as_deref(),
    )
}
