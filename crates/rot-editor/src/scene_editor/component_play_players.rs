//! The Players and Connection choices beside Play and the extra players
//! they start.
use super::*;
use crate::console::{Console, Level};
use crate::play_connection::{Connection, Numbers};
use crate::scene_editor::extra_players::{self, ExtraPlayers, Launch, Window};

impl ComponentWorkspace {
    /// Players beside Play for the open project; 1 without a project.
    pub(super) fn play_players_choice(&self) -> u8 {
        self.startup_project
            .as_ref()
            .map_or(1, |project| self.workspace.play_players(project.root()))
    }

    /// Connection beside Play for the open project; Good without a project.
    pub(super) fn play_connection_choice(&self) -> Connection {
        self.startup_project
            .as_ref()
            .map_or(Connection::Good, |project| {
                self.workspace.play_connection(project.root())
            })
    }

    /// The Players and Connection choices, side by side. Stopped only.
    pub(super) fn play_players_control(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.players_control(ui);
            self.connection_control(ui);
        });
    }

    /// The Connection choice: Good, the presets, or Custom with its three
    /// numbers, for the editor's game and every extra player.
    fn connection_control(&mut self, ui: &mut egui::Ui) {
        let current = self.play_connection_choice();
        let label = |connection: Connection| {
            match connection {
                Connection::Good => Text::PlayConnectionGood,
                Connection::Fair => Text::PlayConnectionFair,
                Connection::Slow => Text::PlayConnectionSlow,
                Connection::Poor => Text::PlayConnectionPoor,
                Connection::Custom(_) => Text::PlayConnectionCustom,
            }
            .plain()
        };
        let tip = |connection: Connection| {
            if connection == Connection::Good {
                return Text::PlayConnectionGoodTip.plain().to_owned();
            }
            let numbers = connection.numbers();
            Text::PlayConnectionNumbersTip
                .plain()
                .replace("{delay}", &numbers.delay_ms.to_string())
                .replace("{jitter}", &numbers.jitter_ms.to_string())
                .replace("{stall}", &numbers.stall_percent.to_string())
                .replace("{loss}", &numbers.loss_percent.to_string())
        };
        let enabled = self.startup_project.is_ok() && !self.runtime.in_play_mode();
        let mut chosen = current;
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                egui::ComboBox::from_id_salt("play_connection")
                    .selected_text(label(current))
                    .width(84.0)
                    // Tall enough for Custom's numbers without scrolling.
                    .height(400.0)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show_ui(ui, |ui| {
                        // A preset closes the menu; Custom keeps it open
                        // for its numbers.
                        for preset in Connection::PRESETS {
                            if ui
                                .selectable_value(&mut chosen, preset, label(preset))
                                .on_hover_text(tip(preset))
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                        let custom = Connection::Custom(current.numbers());
                        let picked = matches!(chosen, Connection::Custom(_));
                        if ui
                            .selectable_label(picked, label(custom))
                            .on_hover_text(Text::PlayConnectionCustomTip.plain())
                            .clicked()
                            && !picked
                        {
                            chosen = custom;
                        }
                        // The numbers are always shown, so the menu keeps
                        // its size; only Custom's can be changed.
                        ui.separator();
                        let mut numbers = chosen.numbers();
                        let editable = matches!(chosen, Connection::Custom(_));
                        ui.add_enabled_ui(editable, |ui| custom_numbers(ui, &mut numbers));
                        if editable {
                            chosen = Connection::Custom(numbers);
                        }
                    })
                    .response
            })
            .inner;
        crate::ui_kit::name_control(
            &response,
            egui::Role::ComboBox,
            Text::PlayConnection.plain(),
            Some(label(current)),
        );
        let hover = format!("{}. {}", Text::PlayConnectionTip.plain(), tip(current));
        response
            .on_hover_text(hover.clone())
            .on_disabled_hover_text(hover);
        if let Ok(project) = &self.startup_project {
            if chosen != current {
                self.workspace.set_play_connection(project.root(), chosen);
            }
        }
    }

    /// The Players choice: 1 to 4, and Mute Extra Players. Stopped only.
    fn players_control(&mut self, ui: &mut egui::Ui) {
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
    conditions: Option<rot_app::NetConditions>,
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
            conditions,
        };
        let ctx = ctx.clone();
        extra.start(cook, launch, move || ctx.request_repaint())
    });
    if let Err(error) = started {
        extra.fail(error);
    }
}

/// Custom's numbers, each kept within what the game's network takes.
fn custom_numbers(ui: &mut egui::Ui, numbers: &mut Numbers) {
    egui::Grid::new("play_connection_custom")
        .num_columns(2)
        .show(ui, |ui| {
            let rows = [
                (Text::PlayConnectionDelay, Text::PlayConnectionDelayTip),
                (Text::PlayConnectionJitter, Text::PlayConnectionJitterTip),
            ];
            for ((name, tip), (value, limit)) in rows.into_iter().zip([
                (&mut numbers.delay_ms, rot_app::MAX_DELAY_MS),
                (&mut numbers.jitter_ms, rot_app::MAX_JITTER_MS),
            ]) {
                ui.label(name.plain()).on_hover_text(tip.plain());
                let field = ui
                    .add(egui::DragValue::new(value).range(0..=limit).speed(1.0))
                    .on_hover_text(tip.plain());
                crate::ui_kit::name_control(&field, egui::Role::SpinButton, name.plain(), None);
                ui.end_row();
            }
            let rows = [
                (Text::PlayConnectionStall, Text::PlayConnectionStallTip),
                (Text::PlayConnectionLoss, Text::PlayConnectionLossTip),
                (Text::PlayConnectionReorder, Text::PlayConnectionReorderTip),
            ];
            for ((name, tip), (value, limit)) in rows.into_iter().zip([
                (&mut numbers.stall_percent, rot_app::MAX_STALL_PERCENT),
                (&mut numbers.loss_percent, rot_app::MAX_LOSS_PERCENT),
                (&mut numbers.reorder_percent, rot_app::MAX_LOSS_PERCENT),
            ]) {
                ui.label(name.plain()).on_hover_text(tip.plain());
                let field = ui
                    .add(
                        egui::DragValue::new(value)
                            .range(0.0..=limit)
                            .speed(0.1)
                            .max_decimals(1),
                    )
                    .on_hover_text(tip.plain());
                crate::ui_kit::name_control(&field, egui::Role::SpinButton, name.plain(), None);
                ui.end_row();
            }
        });
    *numbers = numbers.clamped();
}
