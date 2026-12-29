//! The open scene's timeline. Browsing only changes keyboard focus.
use super::{ComponentWorkspace, HistoryStepError};
use crate::{editor_theme, strings::Text};
use eframe::egui;
use rot_scene::component_scene::{ComponentSession, HistoryOrigin};
use std::ops::Range;

#[derive(Default)]
pub(super) struct UndoHistory {
    focused: usize,
    revision: Option<u64>,
    visible: Range<usize>,
}

impl UndoHistory {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, session: &ComponentSession) -> Option<usize> {
        let (cursor, total) = session.history_position();
        if total == 0 {
            ui.weak(Text::HistoryEmpty.plain());
            return None;
        }

        let id = ui.make_persistent_id("history_focus");
        let anchor = ui.interact(
            egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO),
            id,
            egui::Sense::FOCUSABLE,
        );
        let has_focus = anchor.has_focus() && ui.is_enabled();
        let changed = self.revision.replace(session.revision()) != Some(session.revision());
        if changed {
            self.focused = cursor;
        }
        let before = self.focused;
        let mut activate = None;
        if has_focus {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
            ui.input_mut(|input| {
                let up = input.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                let down = input.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                self.focused = self
                    .focused
                    .saturating_sub(up)
                    .saturating_add(down)
                    .min(total);
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                    activate = Some(self.focused);
                }
            });
        }
        let reveal = changed || before != self.focused;
        let row_height = ui.spacing().interact_size.y;
        let mut scroll = egui::ScrollArea::vertical().id_salt("history_scroll");
        if reveal && !self.visible.contains(&self.focused) {
            let stride = row_height + ui.spacing().item_spacing.y;
            scroll = scroll.vertical_scroll_offset(self.focused.saturating_sub(1) as f32 * stride);
        }
        let stripe = crate::ui_kit::list_stripe(ui);
        scroll.show_rows(ui, row_height, total + 1, |ui, rows| {
            self.visible = rows.clone();
            for position in rows {
                let action = position
                    .checked_sub(1)
                    .and_then(|index| session.history_action(index));
                let label = action.map_or(Text::HistoryInitial.plain(), |action| {
                    action.label.unwrap_or(Text::HistoryEdit.plain())
                });
                let origin = action.map(|action| match action.origin {
                    HistoryOrigin::Editor => Text::HistoryEditor.plain(),
                    HistoryOrigin::Ai => Text::HistoryAi.plain(),
                    HistoryOrigin::Script => Text::HistoryScript.plain(),
                });
                let state = if position == cursor {
                    Some(Text::HistoryCurrent.plain())
                } else if position > cursor {
                    Some(Text::HistoryRedo.plain())
                } else {
                    None
                };
                let status = match (origin, state) {
                    (Some(origin), Some(state)) => format!("{origin} · {state}"),
                    (Some(status), None) | (None, Some(status)) => status.to_owned(),
                    (None, None) => String::new(),
                };
                ui.push_id(action.map_or(0, |action| action.creation_revision), |ui| {
                    let width = ui.available_width();
                    let title = if status.is_empty() {
                        label.to_owned()
                    } else {
                        format!("{label} · {status}")
                    };
                    let selected = position == cursor;
                    let response = crate::ui_kit::striped_row(
                        ui,
                        (!selected && position % 2 == 1).then_some(stripe),
                        |ui| {
                            ui.add_sized(
                                [width, row_height],
                                egui::Button::selectable(selected, label)
                                    .shortcut_text(status)
                                    .truncate()
                                    .sense(egui::Sense::CLICK),
                            )
                        },
                    );
                    if response.clicked() {
                        self.focused = position;
                        anchor.request_focus();
                        activate = Some(position);
                    }
                    if self.focused == position {
                        if reveal {
                            response.scroll_to_me(None);
                        }
                        if has_focus {
                            ui.painter().rect_stroke(
                                response.rect,
                                crate::ui_kit::tokens::RADIUS_CONTROL,
                                egui::Stroke::new(1.0, editor_theme::colors(ui).accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                    }
                    response
                        .on_hover_text(format!("{title}\n{}", Text::HistoryNavigateTip.plain()));
                });
            }
        });
        activate
    }
}

impl ComponentWorkspace {
    pub(super) fn navigate_history(&mut self, target: usize) {
        #[cfg(any(target_os = "linux", windows))]
        if self.asset_publish_pending() || self.asset_batch.is_some() {
            return;
        }
        if self.authored_edit_pending() {
            return;
        }
        let (cursor, total) = self.session.history_position();
        if cursor == target || target > total {
            return;
        }
        let undo = target < cursor;
        self.error = None;
        let revision = self.session.revision();
        for _ in 0..cursor.abs_diff(target) {
            #[cfg(any(target_os = "linux", windows))]
            if self.start_import_history(undo, target) {
                break;
            }
            if let Some(id) = self.session.pending_move(undo) {
                if let Err(error) = self.step_scene_move(id, undo) {
                    self.error = Some(super::open_scenes_move::plain(error));
                    break;
                }
                continue;
            }
            if let Err(error) = self.history_step(self.session.revision(), undo) {
                self.error = Some(match error {
                    HistoryStepError::PlayActive => Text::InputActionsStopPlay.plain().into(),
                    error if error.is_player_profile_conflict() => {
                        super::super::project_startup::PLAYER_HISTORY_CHANGED.into()
                    }
                    HistoryStepError::Scene(error) => error.to_string(),
                });
                break;
            }
        }
        if self.session.revision() != revision {
            self.refresh();
        }
    }
}
