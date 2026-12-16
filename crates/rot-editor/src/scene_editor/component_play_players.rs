//! The Players choice beside Play and the extra players it starts.
use super::*;
use crate::console::{Console, Level};
use crate::scene_editor::extra_players::{self, ExtraPlayers, Launch, Window};

impl ComponentWorkspace {
    /// Players beside Play for the open project; 1 without a project.
    pub(super) fn play_players_choice(&self) -> u8 {
        self.startup_project
            .as_ref()
            .map_or(1, |project| self.workspace.play_players(project.root()))
    }

    /// The Players choice: 1 to 4, and Mute Extra Players. Stopped only.
    pub(super) fn play_players_control(&mut self, ui: &mut egui::Ui) {
        let current = self.play_players_choice();
        let label = |players: u8| {
            if players == 1 {
                Text::PlayOnePlayer.plain().to_owned()
            } else {
                Text::PlayPlayerCount
                    .plain()
                    .replace("{count}", &players.to_string())
            }
        };
        let enabled = self.startup_project.is_ok() && !self.runtime.in_play_mode();
        let mut chosen = current;
        let mut mute = self.workspace.prefs.mute_extra_players;
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                egui::ComboBox::from_id_salt("play_players")
                    .selected_text(label(current))
                    .width(84.0)
                    .show_ui(ui, |ui| {
                        for players in 1..=extra_players::MAX_PLAYERS {
                            ui.selectable_value(&mut chosen, players, label(players));
                        }
                        ui.separator();
                        ui.checkbox(&mut mute, Text::PlayMuteExtraPlayers.plain())
                            .on_hover_text(Text::PlayMuteExtraPlayersTip.plain());
                    })
                    .response
            })
            .inner;
        crate::ui_kit::name_control(
            &response,
            egui::Role::ComboBox,
            Text::PlayPlayers.plain(),
            Some(&current.to_string()),
        );
        response
            .on_hover_text(Text::PlayPlayersTip.plain())
            .on_disabled_hover_text(Text::PlayPlayersTip.plain());
        if let Ok(project) = &self.startup_project {
            if chosen != current {
                self.workspace.set_play_players(project.root(), chosen);
            }
        }
        if mute != self.workspace.prefs.mute_extra_players {
            self.workspace.prefs.mute_extra_players = mute;
            self.workspace.changed();
            self.workspace.flush();
        }
    }

    /// Each frame after the Play controls: start the cooked players, forget
    /// closed ones, and end them all once Play is over. A cook or start
    /// failure stops Play with its reason.
    pub(super) fn update_extra_players(&mut self) {
        // Play may still be on its way in; a Stop on its way ends them a
        // frame later.
        let playing = self.runtime.play_view_continues() || self.runtime.play_transition_pending();
        if let Some(error) = self.extra_players.update(playing) {
            self.console
                .push(Level::Error, Text::PlayPlayers.plain(), error.clone());
            self.runtime
                .stop(RUNTIME_GENERATION, self.session.revision());
            self.runtime.status = error;
        }
    }

    /// End every extra player now: the editor or its project is closing.
    pub(in crate::scene_editor) fn end_extra_players(&mut self) {
        self.extra_players.end();
    }
}

/// Play starts: cook the open project and start `players - 1` more games.
/// Capturing reads the saved files on this thread, as Build does; the cook
/// runs on another.
#[allow(clippy::too_many_arguments)]
pub(super) fn start(
    extra: &mut ExtraPlayers,
    console: &mut Console,
    players: u8,
    mute: bool,
    session: &ComponentSession,
    project: Option<&crate::scene_editor::project_startup::ProjectDirectory>,
    path: &std::path::Path,
    assets: Option<&rot_assets::AssetStore>,
    ctx: &egui::Context,
) {
    #[cfg(test)]
    {
        extra.start_attempts += 1;
    }
    let Some(project) = project else {
        return;
    };
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if session.is_dirty() {
        console.push(
            Level::Warning,
            Text::PlayPlayers.plain(),
            Text::PlayExtraPlayersUnsaved.plain(),
        );
    }
    let started = crate::scene_editor::component_build::play_players::PlayCook::capture(
        project, session, file, assets,
    )
    .and_then(|cook| {
        let player = crate::scene_editor::component_build::play_players::player()?;
        let launch = Launch {
            player,
            players,
            mute,
            window: Window::for_desktop(),
        };
        let ctx = ctx.clone();
        extra.start(cook, launch, move || ctx.request_repaint())
    });
    if let Err(error) = started {
        extra.fail(error);
    }
}
