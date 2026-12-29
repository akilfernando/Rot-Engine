//! Native project Player settings, published one field at a time.
use super::super::project_startup::{Observation, ProjectDirectory};
use super::ComponentWorkspace;
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_app::creation::{
    PlayerQuality, PlayerWindow, PlayerWindowMode, PlayerWindowSize, DEFAULT_WINDOW_SIZE,
    MAX_PIXEL_SIZE, MAX_WINDOW_SIZE, MIN_PIXEL_SIZE, MIN_WINDOW_SIZE,
};
use rot_support::save_data::{
    SaveSettings, FIRST_SAVE_VERSION, MAX_SAVE_KEY_BYTES, MAX_SAVE_VERSION,
};
use sha2::{Digest, Sha256};
use std::ops::RangeInclusive;

use rot_scene::{
    component_scene::{ComponentSession, ProjectPlayerEdit},
    quality::{RenderScale, MAX_RENDER_SCALE, MIN_RENDER_SCALE},
    SceneError,
};

#[derive(Default)]
pub(super) enum HistoryChange {
    #[default]
    Other,
    Input,
    InputActions,
    Audio,
    GameVariables,
    ShaderValues,
    Physics(Box<rot_scene::physics_settings::PhysicsSettings>),
}

pub(super) fn publish_history(
    project: Result<&ProjectDirectory, &String>,
    edit: &ProjectPlayerEdit,
) -> Result<HistoryChange, SceneError> {
    let observe = project
        .map_err(Clone::clone)
        .and_then(ProjectDirectory::observe);
    let observed = observe.map_err(SceneError::Invalid)?;
    let decode = |bytes: &[u8]| {
        serde_json::from_slice(bytes).map_err(|error| SceneError::Invalid(error.to_string()))
    };
    if let Ok(before) =
        serde_json::from_slice::<super::component_build_scenes::BuildScenesHistory>(&edit.before)
    {
        let after: super::component_build_scenes::BuildScenesHistory =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_build_scenes_profile(&before.build_scenes, &after.build_scenes)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Other);
    }
    if let Ok(before) = serde_json::from_slice::<
        super::component_build_configurations::ConfigurationsHistory,
    >(&edit.before)
    {
        let after: super::component_build_configurations::ConfigurationsHistory =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_configurations(&before.build_configurations, &after.build_configurations)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Other);
    }
    if let Ok(after) = serde_json::from_slice::<
        super::component_build_configurations::BuildPreferencesHistory,
    >(&edit.after)
    {
        observed
            .set_build_preferences(after.default_build)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Other);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_input_actions::InputActionsProfile>(&edit.before)
    {
        let after: super::component_input_actions::InputActionsProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_input_actions(&before.actions, after.actions)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::InputActions);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_input_settings::InputProfile>(&edit.before)
    {
        let after: super::component_input_settings::InputProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_input_settings(before.input, after.input)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Input);
    }
    if let Ok(before) = serde_json::from_slice::<
        super::component_game_variables::GameVariablesProfile,
    >(&edit.before)
    {
        let after: super::component_game_variables::GameVariablesProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_game_variables(&before.variables, after.variables)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::GameVariables);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_shader_values::ShaderValuesProfile>(&edit.before)
    {
        let after: super::component_shader_values::ShaderValuesProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_shader_values(&before.shader_values, after.shader_values)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::ShaderValues);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_audio_settings::AudioProfile>(&edit.before)
    {
        let after: super::component_audio_settings::AudioProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_audio_settings(&before.audio, after.audio)
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Audio);
    }
    if let Ok(before) =
        serde_json::from_slice::<super::component_physics_settings::PhysicsProfile>(&edit.before)
    {
        let after: super::component_physics_settings::PhysicsProfile =
            serde_json::from_slice(&edit.after)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
        observed
            .replace_physics_settings(&before.physics, after.physics.clone())
            .map_err(SceneError::Invalid)?;
        return Ok(HistoryChange::Physics(Box::new(after.physics)));
    }
    let before = decode(&edit.before)?;
    let after = decode(&edit.after)?;
    observed
        .replace_player_window(&before, after)
        .map(|()| HistoryChange::Other)
        .map_err(SceneError::Invalid)
}

pub(super) struct PlayerSettings {
    observed: Observation,
    error: Option<String>,
}

pub(super) fn publish(
    session: &mut ComponentSession,
    observed: &Observation,
    player: PlayerWindow,
    label: Text,
) -> Result<bool, SceneError> {
    let before = observed.raw_player_window().map_err(SceneError::Invalid)?;
    if before == player {
        return Ok(false);
    }
    let encode = |profile: &PlayerWindow| {
        serde_json::to_vec(profile)
            .map(Into::into)
            .map_err(|error| SceneError::Invalid(error.to_string()))
    };
    let edit = ProjectPlayerEdit {
        before: encode(&before)?,
        after: encode(&player)?,
    };
    session.edit_project_player(session.revision(), label.plain(), edit, || {
        observed
            .set_player_window(player)
            .map_err(SceneError::Invalid)
    })?;
    Ok(true)
}

fn fingerprint(profile: &PlayerWindow) -> String {
    let bytes = serde_json::to_vec(profile).expect("player settings serialize");
    format!("{:x}", Sha256::digest(bytes))
}

fn profile_context(profile: &PlayerWindow) -> serde_json::Value {
    serde_json::json!({"profile": profile, "fingerprint": fingerprint(profile)})
}

fn quality_label(quality: PlayerQuality) -> Text {
    match quality {
        PlayerQuality::Default => Text::PlayerDefault,
        PlayerQuality::Low => Text::PlayerQualityLow,
        PlayerQuality::Medium => Text::PlayerQualityMedium,
        PlayerQuality::High => Text::PlayerQualityHigh,
    }
}

fn text_field(
    ui: &mut egui::Ui,
    value: &mut Option<String>,
    label: Text,
    hint: Text,
    max_chars: usize,
) {
    let mut text = value.clone().unwrap_or_default();
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let width = ui.available_width();
        #[cfg(test)]
        component_field::remember_test_field(ui, label, ui.next_auto_id());
        let response = component_field::text(ui, &mut text, |edit| {
            edit.hint_text(hint.plain())
                .char_limit(max_chars)
                .desired_width(width)
        })
        .labelled_by(label_id);
        match label {
            Text::PlayerIcon => {
                response.on_hover_text(Text::PlayerIconHint.plain());
            }
            Text::PlayerSaveKey => {
                response
                    .on_hover_text(Text::PlayerSaveKeyHint.plain())
                    .on_disabled_hover_text(Text::PlayerSaveKeyHint.plain());
            }
            _ => {}
        }
    });
    *value = (!text.is_empty()).then_some(text);
}

fn dimension(
    ui: &mut egui::Ui,
    value: &mut u32,
    label: Text,
    default: u32,
    range: RangeInclusive<u32>,
) -> egui::Response {
    let mut text = if *value == default {
        String::new()
    } else {
        value.to_string()
    };
    let before = text.clone();
    let response = ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let width = ui.available_width();
        #[cfg(test)]
        component_field::remember_test_field(ui, label, ui.next_auto_id());
        component_field::text(ui, &mut text, |edit| {
            edit.char_limit(8)
                .desired_width(width)
                .hint_text(default.to_string())
        })
        .labelled_by(label_id)
    });
    let mut invalid = None;
    if text != before {
        let number = if text.trim().is_empty() {
            Some(default)
        } else {
            text.trim()
                .parse::<u32>()
                .ok()
                .filter(|v| range.contains(v))
        };
        invalid = Some(number.is_none());
        if number.is_none() {
            let (low, high) = (f64::from(*range.start()), f64::from(*range.end()));
            component_field::remember_limits(ui, response.id, low, high, true);
        }
        if let Some(number) = number {
            *value = number;
        }
    }
    component_field::number_feedback(ui, &response, invalid);
    response
}

/// How the project's saves are written.
fn save_data(ui: &mut egui::Ui, saves: &mut SaveSettings) {
    ui_kit::section_title(ui, Text::PlayerSaveData.plain());
    dimension(
        ui,
        &mut saves.version,
        Text::PlayerSaveVersion,
        FIRST_SAVE_VERSION,
        FIRST_SAVE_VERSION..=MAX_SAVE_VERSION,
    )
    .on_hover_text(Text::PlayerSaveVersionHint.plain());
    let _notice =
        ui_kit::checkbox_row(ui, &mut saves.notice_edits, Text::PlayerNoticeEdits.plain())
            .on_hover_text(Text::PlayerNoticeEditsHint.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::PlayerNoticeEdits, _notice.id);
    ui.add_enabled_ui(saves.notice_edits, |ui| {
        let mut key = (!saves.key.is_empty()).then(|| std::mem::take(&mut saves.key));
        text_field(
            ui,
            &mut key,
            Text::PlayerSaveKey,
            Text::PlayerSaveKeyNone,
            MAX_SAVE_KEY_BYTES + 1,
        );
        saves.key = key.unwrap_or_default();
    });
}

/// The Pixel Size row: a width and a height, both empty when it is off.
/// Clearing either edge turns it off.
fn pixel_size(ui: &mut egui::Ui, value: &mut Option<PlayerWindowSize>) {
    let edges = value.map(|size| [size.width, size.height]);
    let mut texts = edges.map_or_else(
        || [String::new(), String::new()],
        |e| e.map(|e| e.to_string()),
    );
    let before = texts.clone();
    let ranges = [
        MIN_PIXEL_SIZE.width..=MAX_PIXEL_SIZE.width,
        MIN_PIXEL_SIZE.height..=MAX_PIXEL_SIZE.height,
    ];
    let responses =
        ui_kit::property_row_with_label(ui, Text::PlayerPixelSize.plain(), |ui, label| {
            let width = ((ui.available_width() - 24.0) * 0.5).max(32.0);
            let field = |ui: &mut egui::Ui, text: &mut String, test: Text| {
                #[cfg(test)]
                component_field::remember_test_field(ui, test, ui.next_auto_id());
                #[cfg(not(test))]
                let _ = test;
                component_field::text(ui, text, |edit| {
                    edit.char_limit(4)
                        .desired_width(width)
                        .hint_text(Text::PlayerPixelSizeOff.plain())
                })
                .labelled_by(label)
                .on_hover_text(Text::PlayerPixelSizeHint.plain())
            };
            let [width_text, height_text] = &mut texts;
            let first = field(ui, width_text, Text::PlayerPixelWidth);
            ui.label("×");
            let second = field(ui, height_text, Text::PlayerPixelHeight);
            [first, second]
        });
    let mut typed_invalid = [None; 2];
    for axis in 0..2 {
        if texts[axis] == before[axis] {
            continue;
        }
        let typed = texts[axis].trim();
        if typed.is_empty() {
            *value = None;
            typed_invalid[axis] = Some(false);
            continue;
        }
        let range = &ranges[axis];
        let Some(edge) = typed
            .parse::<u32>()
            .ok()
            .filter(|edge| range.contains(edge))
        else {
            component_field::remember_limits(
                ui,
                responses[axis].id,
                f64::from(*range.start()),
                f64::from(*range.end()),
                true,
            );
            typed_invalid[axis] = Some(true);
            continue;
        };
        typed_invalid[axis] = Some(false);
        // Typing one edge of an unset size gives the other at 16:9.
        let mut size = value.map_or_else(
            || {
                let other = &ranges[1 - axis];
                let paired = if axis == 0 {
                    f64::from(edge) * 9.0 / 16.0
                } else {
                    f64::from(edge) * 16.0 / 9.0
                };
                let paired = (paired.round() as u32).clamp(*other.start(), *other.end());
                if axis == 0 {
                    [edge, paired]
                } else {
                    [paired, edge]
                }
            },
            |size| [size.width, size.height],
        );
        size[axis] = edge;
        *value = Some(PlayerWindowSize {
            width: size[0],
            height: size[1],
        });
    }
    for (response, invalid) in responses.iter().zip(typed_invalid) {
        component_field::number_feedback(ui, response, invalid);
    }
}

/// A render scale field; full scale is stored as no value.
fn render_scale(ui: &mut egui::Ui, value: &mut Option<RenderScale>) {
    let mut scale = value.unwrap_or_default().get();
    ui_kit::property_row_with_label(ui, Text::PlayerRenderScale.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut scale,
            Text::PlayerRenderScale,
            0.01,
            MIN_RENDER_SCALE..=MAX_RENDER_SCALE,
        )
        .labelled_by(label)
        .on_hover_text(Text::PlayerRenderScaleHint.plain());
    });
    if scale != value.unwrap_or_default().get() {
        if let Ok(scale) = RenderScale::new(f64::from(scale)) {
            *value = (!scale.is_full()).then_some(scale);
        }
    }
}

/// Whether the level a game starts at draws the scene below full scale,
/// which a Pixel Size does not use.
fn scales_render(player: &PlayerWindow) -> bool {
    let settings = player.quality_settings();
    !settings.resolve(settings.start()).render_scale.is_full()
}

impl ComponentWorkspace {
    pub(super) fn observe_player_settings(&self) -> Result<Observation, String> {
        self.startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
    }

    pub(super) fn inspect_project_player(&self) -> serde_json::Value {
        match self
            .observe_player_settings()
            .and_then(|observation| observation.raw_player_window())
        {
            Ok(profile) => profile_context(&profile),
            Err(error) => serde_json::json!({"error": error}),
        }
    }

    pub(super) fn edit_project_player(
        &mut self,
        expected: &str,
        profile: PlayerWindow,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        if !self.input_action_editable() {
            return Err(("play_active", Text::InputActionsStopPlay.plain().into()));
        }
        let observed = self
            .observe_player_settings()
            .map_err(|error| ("player_settings_unavailable", error))?;
        let before = observed
            .raw_player_window()
            .map_err(|error| ("player_settings_unavailable", error))?;
        if fingerprint(&before) != expected {
            return Err((
                "stale_player_profile",
                "Inspect the current project Player settings again.".into(),
            ));
        }
        if publish(
            &mut self.session,
            &observed,
            profile.clone(),
            Text::PlayerPage,
        )
        .map_err(|error| ("player_edit_failed", error.to_string()))?
        {
            self.player_settings_changed();
        }
        Ok(profile_context(&profile))
    }

    pub(super) fn player_settings_changed(&mut self) {
        self.player_settings = None;
        self.build_scenes_settings = None;
        self.game_view.project_size = None;
        self.game_view.project_pixel_size = None;
        self.game_view.project_quality = None;
        self.game_view.clear_project_fonts();
        self.startup_settings = None;
        self.error = None;
        self.localization_player_changed();
        self.observe_runtime();
    }

    pub(super) fn show_player_settings(&mut self, ui: &mut egui::Ui) {
        if self.player_settings.is_none() {
            self.player_settings =
                Some(
                    self.observe_player_settings()
                        .map(|observed| PlayerSettings {
                            observed,
                            error: None,
                        }),
                );
        }
        let Some(Ok(settings)) = &mut self.player_settings else {
            if let Some(Err(error)) = &self.player_settings {
                ui_kit::status_warning(ui, error);
            }
            return;
        };
        if !settings.observed.player_settings_editable() {
            component_field::warn(ui, Text::PlayerRepairSettings);
            return;
        }
        let prior = settings.observed.player_window();
        let mut player = prior
            .as_ref()
            .map_or_else(|_| PlayerWindow::default(), |value| (*value).clone());
        let initial = player.clone();
        text_field(
            ui,
            &mut player.title,
            Text::PlayerWindowTitle,
            Text::PlayerDefault,
            129,
        );
        text_field(
            ui,
            &mut player.product_version,
            Text::PlayerProductVersion,
            Text::PlayerDefault,
            65,
        );
        text_field(
            ui,
            &mut player.icon,
            Text::PlayerIcon,
            Text::PlayerIconPath,
            257,
        );
        let mut size = player.effective_size();
        dimension(
            ui,
            &mut size.width,
            Text::PlayerInitialWidth,
            DEFAULT_WINDOW_SIZE.width,
            MIN_WINDOW_SIZE.width..=MAX_WINDOW_SIZE.width,
        );
        dimension(
            ui,
            &mut size.height,
            Text::PlayerInitialHeight,
            DEFAULT_WINDOW_SIZE.height,
            MIN_WINDOW_SIZE.height..=MAX_WINDOW_SIZE.height,
        );
        if size != initial.effective_size() {
            player.initial_size = (size != DEFAULT_WINDOW_SIZE).then_some(size);
        }
        pixel_size(ui, &mut player.pixel_size);
        ui_kit::property_row_with_label(ui, Text::PlayerWindowMode.plain(), |ui, label| {
            let id = "player-window-mode";
            let focus = ComboFocus::capture(ui, id);
            let mut selected = false;
            let combo = egui::ComboBox::from_id_salt(id)
                .selected_text(player.effective_mode().label())
                .show_ui(ui, |ui| {
                    for mode in [
                        PlayerWindowMode::Windowed,
                        PlayerWindowMode::BorderlessFullscreen,
                    ] {
                        if ui
                            .selectable_label(player.effective_mode() == mode, mode.label())
                            .clicked()
                        {
                            selected = true;
                            if player.effective_mode() != mode {
                                player.mode = (mode != PlayerWindowMode::default()).then_some(mode);
                            }
                            ui.close();
                        }
                    }
                });
            focus.restore(ui, &combo.response, selected);
            combo.response.labelled_by(label);
        });
        ui_kit::property_row_with_label(ui, Text::PlayerQuality.plain(), |ui, label| {
            let id = "player-quality";
            let focus = ComboFocus::capture(ui, id);
            let mut selected = false;
            let combo = egui::ComboBox::from_id_salt(id)
                .selected_text(quality_label(player.effective_quality()).plain())
                .show_ui(ui, |ui| {
                    for quality in [
                        PlayerQuality::Default,
                        PlayerQuality::Low,
                        PlayerQuality::Medium,
                        PlayerQuality::High,
                    ] {
                        if ui
                            .selectable_label(
                                player.effective_quality() == quality,
                                quality_label(quality).plain(),
                            )
                            .clicked()
                        {
                            selected = true;
                            if player.effective_quality() != quality {
                                player.quality =
                                    (quality != PlayerQuality::Default).then_some(quality);
                            }
                            ui.close();
                        }
                    }
                });
            focus.restore(ui, &combo.response, selected);
            combo
                .response
                .labelled_by(label)
                .on_hover_text(Text::PlayerQualityHint.plain());
        });
        // Each level has its own scale; this one is the Default level's.
        ui.add_enabled_ui(player.effective_quality() == PlayerQuality::Default, |ui| {
            render_scale(ui, &mut player.render_scale);
        });
        super::component_quality_levels::levels(ui, &mut player.quality_levels);
        if player.pixel_size.is_some() && scales_render(&player) {
            ui_kit::status_warning(ui, Text::PlayerPixelSizeRenderScale.plain());
        }
        save_data(ui, &mut player.saves);
        if let Some(error) = settings.error.as_ref().or_else(|| prior.as_ref().err()) {
            ui_kit::status_warning(ui, error);
        }
        if player == initial {
            return;
        }
        let label = if player.title != initial.title {
            Text::PlayerWindowTitle
        } else if player.product_version != initial.product_version {
            Text::PlayerProductVersion
        } else if player.icon != initial.icon {
            Text::PlayerIcon
        } else if player.quality != initial.quality {
            Text::PlayerQuality
        } else if player.render_scale != initial.render_scale {
            Text::PlayerRenderScale
        } else if player.quality_levels != initial.quality_levels {
            Text::PlayerQuality
        } else if player.effective_size().width != initial.effective_size().width {
            Text::PlayerInitialWidth
        } else if player.effective_size().height != initial.effective_size().height {
            Text::PlayerInitialHeight
        } else if player.pixel_size != initial.pixel_size {
            Text::PlayerPixelSize
        } else if player.saves.version != initial.saves.version {
            Text::PlayerSaveVersion
        } else if player.saves.notice_edits != initial.saves.notice_edits {
            Text::PlayerNoticeEdits
        } else if player.saves.key != initial.saves.key {
            Text::PlayerSaveKey
        } else {
            Text::PlayerWindowMode
        };
        match publish(&mut self.session, &settings.observed, player, label) {
            Ok(_) => self.player_settings_changed(),
            Err(error) => {
                settings.error = Some(match error {
                    SceneError::Invalid(message)
                        if message == super::super::project_startup::CHANGED =>
                    {
                        Text::PlayerReopen.plain().into()
                    }
                    error => error.to_string(),
                });
            }
        }
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{component_scene::ComponentScene, Scene, Session};
    use serde_json::{json, Value};

    #[test]
    fn the_render_scale_warning_follows_the_starting_level() {
        let player = |quality, render_scale| PlayerWindow {
            quality,
            render_scale,
            ..PlayerWindow::default()
        };
        let half = rot_scene::quality::RenderScale::new(0.5).ok();
        assert!(!scales_render(&player(None, None)));
        assert!(scales_render(&player(None, half)));
        assert!(scales_render(&player(Some(PlayerQuality::Low), None)));
        assert!(!scales_render(&player(Some(PlayerQuality::High), None)));
    }

    #[test]
    fn project_player_edit_is_guarded_and_shares_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("canopy")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let observe = |editor: &mut ComponentWorkspace| {
            editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone()
        };
        let request = |observation: &Value, profile: Value| {
            json!({
                "expected_session_token": "session",
                "expected_revision": observation["revision"],
                "expected_player_fingerprint": observation["project_player"]["fingerprint"],
                "profile": profile,
            })
        };
        let before = observe(&mut editor);
        let configured = json!({
            "title":"Canopy Shipping",
            "product_version":"1.3.0",
            "initial_size":{"width":800,"height":620},
            "quality":"medium",
        });
        let invalid = request(&before, json!({"icon":"Assets/Missing.png"}));
        assert_eq!(
            editor.ai_command("session", "project_player_edit", &invalid)["error"]["code"],
            "player_edit_failed"
        );
        assert_eq!(editor.session.revision(), 0);
        let edit = request(&before, configured.clone());
        assert_eq!(
            editor.ai_command("session", "project_player_edit", &edit)["result"]["profile"],
            configured
        );
        assert_eq!(editor.session.revision(), 1);
        assert!(!editor.session.is_dirty());
        let same = request(&observe(&mut editor), configured.clone());
        assert_eq!(
            editor.ai_command("session", "project_player_edit", &same)["ok"],
            true
        );
        assert_eq!(editor.session.revision(), 1);
        let undo = json!({"expected_session_token":"session","expected_revision":"1"});
        assert_eq!(
            editor.ai_command("session", "scene_undo", &undo)["ok"],
            true
        );
        assert_eq!(observe(&mut editor)["project_player"]["profile"], json!({}));
        let redo = json!({"expected_session_token":"session","expected_revision":"2"});
        assert_eq!(
            editor.ai_command("session", "scene_redo", &redo)["ok"],
            true
        );
        let current = observe(&mut editor);
        assert_eq!(current["project_player"]["profile"], configured);
        editor
            .startup_project
            .as_ref()
            .unwrap()
            .observe()
            .unwrap()
            .set_player_window(rot_app::creation::PlayerWindow {
                product_version: Some("external".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            editor.ai_command(
                "session",
                "project_player_edit",
                &request(&current, json!({}))
            )["error"]["code"],
            "stale_player_profile"
        );
        assert_eq!(editor.session.revision(), 3);
        let mut reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        assert_eq!(
            observe(&mut reopened)["project_player"]["profile"]["product_version"],
            "external"
        );
    }

    #[test]
    fn player_history_conflict_preserves_later_profile_and_pending_redo() {
        use super::super::super::project_startup::{BuildPreferences, PLAYER_HISTORY_CHANGED};
        use crate::workspace::Action;

        let project = tempfile::tempdir().unwrap();
        let scene_path = project.path().join("scene.json");
        let descriptor = project.path().join(".rot-project.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("settings")).unwrap())
            .unwrap()
            .save_new(&scene_path)
            .unwrap();
        let scene_bytes = std::fs::read(&scene_path).unwrap();
        let mut editor = ComponentWorkspace::new(
            scene_path.clone(),
            ComponentSession::open(&scene_path).unwrap(),
        );
        let before = editor.ai_command("session", "scene_inspect", &json!({}));
        let ai = PlayerWindow {
            title: Some("AI title".into()),
            ..PlayerWindow::default()
        };
        let authored = editor.ai_command("session", "project_player_edit", &json!({
            "expected_session_token":"session", "expected_revision":before["result"]["revision"],
            "expected_player_fingerprint":before["result"]["project_player"]["fingerprint"],
            "profile":ai,
        }));
        assert_eq!(authored["ok"], true, "{authored}");
        editor.command(Action::Undo);
        let revision = editor.session.revision();
        let history = editor.session.history_position();
        assert_eq!((revision, history), (2, (0, 1)));

        let manual = PlayerWindow {
            title: Some("Manual title".into()),
            product_version: Some("2.4.0".into()),
            ..PlayerWindow::default()
        };
        let startup = editor.startup_project.as_ref().unwrap();
        startup
            .observe()
            .unwrap()
            .set_player_window(manual.clone())
            .unwrap();
        let later = std::fs::read(&descriptor).unwrap();
        editor.command(Action::Redo);
        assert_eq!(editor.error.as_deref(), Some(PLAYER_HISTORY_CHANGED));
        assert_eq!(std::fs::read(&descriptor).unwrap(), later);
        assert_eq!(
            (editor.session.revision(), editor.session.history_position()),
            (revision, history)
        );

        let request =
            json!({"expected_session_token":"session","expected_revision":revision.to_string()});
        let refused = editor.ai_command("session", "scene_redo", &request);
        assert_eq!(refused["error"]["code"], "stale_player_profile");
        assert_eq!(refused["error"]["message"], PLAYER_HISTORY_CHANGED);
        assert_eq!(std::fs::read(&descriptor).unwrap(), later);
        assert_eq!(
            (editor.session.revision(), editor.session.history_position()),
            (revision, history)
        );
        let reopened = ComponentWorkspace::new(
            scene_path.clone(),
            ComponentSession::open(&scene_path).unwrap(),
        );
        assert_eq!(
            reopened
                .observe_player_settings()
                .unwrap()
                .raw_player_window()
                .unwrap(),
            manual
        );

        let startup = editor.startup_project.as_ref().unwrap();
        let build = BuildPreferences {
            development: true,
            ..BuildPreferences::default()
        };
        startup
            .observe()
            .unwrap()
            .set_build_preferences(build)
            .unwrap();
        startup
            .observe()
            .unwrap()
            .set_player_window(PlayerWindow::default())
            .unwrap();
        let redone = editor.ai_command("session", "scene_redo", &request);
        assert_eq!(redone["ok"], true, "{redone}");
        assert_eq!(
            (editor.session.revision(), editor.session.history_position()),
            (3, (1, 1))
        );
        let current = editor.observe_player_settings().unwrap();
        assert_eq!(current.raw_player_window().unwrap(), ai);
        assert_eq!(current.build_preferences().unwrap(), build);

        current.set_player_window(manual).unwrap();
        let later = std::fs::read(&descriptor).unwrap();
        let refused = editor.ai_command(
            "session",
            "scene_undo",
            &json!({"expected_session_token":"session","expected_revision":"3"}),
        );
        assert_eq!(refused["error"]["code"], "stale_player_profile");
        assert_eq!(refused["error"]["message"], PLAYER_HISTORY_CHANGED);
        assert_eq!(std::fs::read(&descriptor).unwrap(), later);
        assert_eq!(
            (editor.session.revision(), editor.session.history_position()),
            (3, (1, 1))
        );
        assert_eq!(std::fs::read(scene_path).unwrap(), scene_bytes);
    }
}
