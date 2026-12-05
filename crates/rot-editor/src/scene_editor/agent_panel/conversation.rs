use std::collections::VecDeque;
use std::ffi::OsString;
use std::mem;

use super::{Active, AgentPanel, FormattedReply, GameCapture, Outcome, Provider, Turn, TURN_LIMIT};

const SCENE_LIMIT: usize = 16;

#[derive(PartialEq, Eq)]
pub(in crate::scene_editor) struct SavedSceneKey {
    pub file: OsString,
    pub scene_id: String,
    pub saved_digest: [u8; 32],
}

pub(super) struct SavedConversation {
    provider: Option<Provider>,
    draft: String,
    recent: VecDeque<SavedTurn>,
}

struct SavedTurn {
    provider: Provider,
    prompt: String,
    // A stopped turn has only the creator's request. A completed reply can be empty.
    reply: Option<String>,
    game_capture: Option<GameCapture>,
}

impl SavedTurn {
    fn restore(self) -> Turn {
        let outcome = match &self.reply {
            Some(reply) => Outcome::Complete(FormattedReply::parse(reply)),
            None => Outcome::Stopped,
        };
        Turn {
            provider: self.provider,
            prompt: self.prompt,
            reply: self.reply.unwrap_or_default(),
            outcome: Some(outcome),
            game_capture: self.game_capture,
        }
    }
}

impl AgentPanel {
    pub(in crate::scene_editor) fn has_scene_conversations(&self) -> bool {
        !self.scene_conversations.is_empty() || self.has_current_conversation()
    }

    fn has_current_conversation(&self) -> bool {
        self.selected_provider.is_some()
            || !self.draft.is_empty()
            || self.active.is_some()
            || self
                .recent
                .iter()
                .any(|turn| matches!(turn.outcome, Some(Outcome::Complete(_) | Outcome::Stopped)))
    }

    pub(in crate::scene_editor) fn for_sibling_scene(
        &mut self,
        leaving: Option<SavedSceneKey>,
        arriving: SavedSceneKey,
    ) -> Self {
        let leaving = leaving.filter(|_| self.has_current_conversation());
        // Dropping Running cancels supervision of the old document's provider.
        let interrupted = self.active.take().map(|Active { turn, .. }| SavedTurn {
            provider: turn.provider,
            prompt: turn.prompt,
            reply: None,
            game_capture: None,
        });
        let mut scene_conversations = mem::take(&mut self.scene_conversations);
        if let Some(leaving) = leaving {
            let recent = interrupted
                .into_iter()
                .chain(mem::take(&mut self.recent).into_iter().filter_map(|turn| {
                    let (reply, game_capture) = match turn.outcome {
                        Some(Outcome::Complete(_)) => (Some(turn.reply), turn.game_capture),
                        Some(Outcome::Stopped) => (None, None),
                        _ => return None,
                    };
                    Some(SavedTurn {
                        provider: turn.provider,
                        prompt: turn.prompt,
                        reply,
                        game_capture,
                    })
                }))
                .take(TURN_LIMIT)
                .collect();
            let saved = SavedConversation {
                provider: self.selected_provider,
                draft: mem::take(&mut self.draft),
                recent,
            };
            scene_conversations.retain(|(key, _)| key.file != leaving.file);
            scene_conversations.push_front((leaving, saved));
        }

        let restored = scene_conversations
            .iter()
            .position(|(key, _)| *key == arriving)
            .and_then(|index| scene_conversations.remove(index));
        scene_conversations.retain(|(key, _)| key.file != arriving.file);
        scene_conversations.truncate(SCENE_LIMIT);

        let mut panel = Self {
            scene_conversations,
            ..Self::default()
        };
        if let Some((_, saved)) = restored {
            panel.selected_provider = saved.provider;
            panel.draft = saved.draft;
            panel.recent = saved.recent.into_iter().map(SavedTurn::restore).collect();
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::agent_panel::{game_capture::test_receipt, Request, TurnConfig};
    use eframe::egui;

    fn key(file: &str, id: &str, revision: u8) -> SavedSceneKey {
        SavedSceneKey {
            file: file.into(),
            scene_id: id.into(),
            saved_digest: [revision; 32],
        }
    }

    fn draw(
        ctx: &egui::Context,
        panel: &mut AgentPanel,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 280.0),
                )),
                events,
                ..Default::default()
            },
            |ui| panel.show(ui, "Room", None, true),
        );
        output.textures_delta.clear();
        output.shapes
    }

    #[test]
    fn returning_restores_each_scenes_draft_provider_and_settled_text() {
        // Both files have the same scene ID and saved digest, as an untouched copy can.
        let lift = || key("Lift.rot", "lift", 1);
        let river = || key("River.rot", "lift", 1);
        let reply = "Set `dodge_distance` to **0.25**.\nKeep the `camera_angle` unchanged.";
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), Some("/test/claude".into())]),
            selected_provider: Some(Provider::ClaudeCode),
            recent: VecDeque::from([
                Turn {
                    provider: Provider::ClaudeCode,
                    prompt: "Check the soundtrack".into(),
                    reply: "Error output".into(),
                    outcome: Some(Outcome::Failed),
                    game_capture: None,
                },
                Turn {
                    provider: Provider::ClaudeCode,
                    prompt: "Adjust the camera".into(),
                    reply: "Stopped partial reply".into(),
                    outcome: Some(Outcome::Stopped),
                    game_capture: None,
                },
                Turn {
                    provider: Provider::Codex,
                    prompt: "Shorten the dodge".into(),
                    reply: reply.into(),
                    outcome: Some(Outcome::Complete(FormattedReply::parse(reply))),
                    game_capture: None,
                },
            ]),
            draft: "Replace the lift motor".into(),
            attach_selection: true,
            error: Some("Provider error".into()),
            request: Some(Request::Send {
                provider: Provider::ClaudeCode,
                prompt: "Queued send".into(),
            }),
            ..Default::default()
        };
        let mut panel = panel.for_sibling_scene(Some(lift()), river());
        assert!(panel.selected_provider.is_none());
        assert!(panel.executables.is_none());
        assert!(panel.draft.is_empty());
        assert!(panel.recent.is_empty());
        assert!(panel.take_request().is_none());
        panel.selected_provider = Some(Provider::Codex);
        panel.draft = "Raise the water level".into();

        let mut panel = panel.for_sibling_scene(Some(river()), lift());
        assert_eq!(panel.selected_provider, Some(Provider::ClaudeCode));
        assert_eq!(panel.draft, "Replace the lift motor");
        assert_eq!(panel.recent.len(), 2);
        let stopped = &panel.recent[0];
        assert!(matches!(stopped.outcome, Some(Outcome::Stopped)));
        assert_eq!(stopped.provider, Provider::ClaudeCode);
        assert_eq!(stopped.prompt, "Adjust the camera");
        assert!(stopped.reply.is_empty());
        let complete = &panel.recent[1];
        assert!(matches!(complete.outcome, Some(Outcome::Complete(Some(_)))));
        assert_eq!(complete.provider, Provider::Codex);
        assert_eq!(complete.prompt, "Shorten the dodge");
        assert_eq!(complete.reply, reply);
        assert!(panel.error.is_none());
        assert!(!panel.attach_selection);
        assert!(panel.take_request().is_none());

        let panel = panel.for_sibling_scene(Some(lift()), river());
        assert_eq!(panel.selected_provider, Some(Provider::Codex));
        assert_eq!(panel.draft, "Raise the water level");
        assert!(panel.recent.is_empty());
    }

    #[test]
    fn visiting_a_replaced_file_retires_its_prior_scene_snapshot() {
        let lift = || key("Lift.rot", "lift", 1);
        let river = || key("River.rot", "river", 1);
        for (id, revision) in [("lift", 2), ("new-scene", 1)] {
            let replacement = || key("Lift.rot", id, revision);
            let mut panel = AgentPanel {
                draft: "Prior revision only".into(),
                ..Default::default()
            };
            let mut panel = panel.for_sibling_scene(Some(lift()), river());
            panel.draft = "River revision still current".into();
            let mut panel = panel.for_sibling_scene(Some(river()), replacement());
            assert!(panel.draft.is_empty());
            // Skip saving the replacement on departure to model a discarded draft.
            let mut panel = panel.for_sibling_scene(None, lift());
            assert!(panel.draft.is_empty());
            let panel = panel.for_sibling_scene(Some(lift()), river());
            assert_eq!(panel.draft, "River revision still current");
        }
    }

    #[test]
    fn only_the_latest_completed_capture_returns_with_its_scene_revision() {
        let lift = || key("Lift.rot", "lift", 1);
        let river = || key("River.rot", "lift", 1);
        let turn = |prompt: &str, id| {
            let mut game_capture = None;
            GameCapture::record(&mut game_capture, &test_receipt(id));
            Turn {
                provider: Provider::Codex,
                prompt: prompt.into(),
                reply: String::new(),
                outcome: None,
                game_capture,
            }
        };
        let mut panel = AgentPanel::default();
        panel.settle(turn("Capture the opening", 1), Outcome::Complete(None));
        panel.settle(turn("Capture the fade", 2), Outcome::Complete(None));
        panel.settle(turn("Stop before the close", 3), Outcome::Stopped);
        panel.settle(turn("Try a different camera", 4), Outcome::Failed);
        let mut read_only = turn("Read the playhead", 5);
        read_only.game_capture = None;
        panel.settle(read_only, Outcome::Complete(None));
        let captures = |panel: &AgentPanel| {
            panel
                .recent
                .iter()
                .filter(|turn| turn.game_capture.is_some())
                .map(|turn| turn.prompt.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(captures(&panel), ["Capture the fade"]);
        assert!(!panel.context("Lift.rot", None).contains("image_base64"));

        let mut panel = panel.for_sibling_scene(Some(lift()), river());
        assert!(captures(&panel).is_empty());
        let mut panel = panel.for_sibling_scene(Some(river()), lift());
        assert_eq!(captures(&panel), ["Capture the fade"]);
        let mut panel = panel.for_sibling_scene(Some(lift()), river());
        let panel = panel.for_sibling_scene(Some(river()), key("Lift.rot", "lift", 2));
        assert!(captures(&panel).is_empty());
    }

    #[test]
    fn the_least_recent_scene_is_evicted_and_revisiting_a_scene_refreshes_it() {
        let scene = |index: usize| key(&format!("Room {index}.rot"), "room", 1);
        let mut panel = AgentPanel::default();
        for index in 0..SCENE_LIMIT {
            panel.draft = format!("Draft {index}");
            panel = panel.for_sibling_scene(Some(scene(index)), scene(index + 1));
            assert!(panel.draft.is_empty());
        }
        panel.draft = format!("Draft {SCENE_LIMIT}");
        let mut panel = panel.for_sibling_scene(Some(scene(SCENE_LIMIT)), scene(0));
        assert_eq!(panel.draft, "Draft 0");
        let mut panel = panel.for_sibling_scene(Some(scene(0)), scene(SCENE_LIMIT + 1));
        assert_eq!(panel.scene_conversations.len(), SCENE_LIMIT);
        let mut panel = panel.for_sibling_scene(None, scene(1));
        assert!(panel.draft.is_empty());
        let panel = panel.for_sibling_scene(None, scene(0));
        assert_eq!(panel.draft, "Draft 0");
    }

    #[test]
    fn visiting_untouched_scenes_keeps_the_earlier_draft() {
        let scene = |index: usize| key(&format!("Room {index}.rot"), "room", 1);
        let ctx = egui::Context::default();
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            ..Default::default()
        };
        draw(&ctx, &mut panel, vec![]);
        assert!(!panel.has_scene_conversations());
        panel.draft = "Keep the first room's draft".into();
        assert!(panel.has_scene_conversations());

        for index in 1..=SCENE_LIMIT + 1 {
            panel = panel.for_sibling_scene(Some(scene(index - 1)), scene(index));
            if index % 2 == 0 {
                panel.executables = Some([Some("/test/codex".into()), None]);
                draw(&ctx, &mut panel, vec![]);
            }
            assert!(panel.has_scene_conversations());
            assert!(!panel.has_current_conversation());
            assert_eq!(panel.scene_conversations.len(), 1);
        }

        let panel = panel.for_sibling_scene(Some(scene(SCENE_LIMIT + 1)), scene(0));
        assert_eq!(panel.draft, "Keep the first room's draft");
    }

    #[test]
    fn clicking_the_displayed_default_remembers_the_provider_choice() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            ..Default::default()
        };
        let codex_position = |shapes: Vec<egui::epaint::ClippedShape>| {
            shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == Provider::Codex.label() => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .max_by(|left, right| left.y.total_cmp(&right.y))
                .expect("Codex is the displayed provider")
        };
        let click = |panel: &mut AgentPanel, pos| {
            draw(&ctx, panel, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(
                    &ctx,
                    panel,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let combo = codex_position(draw(&ctx, &mut panel, vec![]));
        click(&mut panel, combo);
        let row = codex_position(draw(&ctx, &mut panel, vec![]));
        assert!(row.y > combo.y);
        assert!(!panel.has_scene_conversations());

        click(&mut panel, row);
        assert_eq!(panel.selected_provider, Some(Provider::Codex));
        assert!(panel.has_scene_conversations());
        let lift = || key("Lift.rot", "lift", 1);
        let river = || key("River.rot", "river", 1);
        let mut panel = panel.for_sibling_scene(Some(lift()), river());
        assert!(panel.selected_provider.is_none());
        let panel = panel.for_sibling_scene(Some(river()), lift());
        assert_eq!(panel.selected_provider, Some(Provider::Codex));
    }

    #[test]
    fn an_interrupted_turn_returns_only_as_a_stopped_request() {
        let lift = || key("Lift.rot", "lift", 1);
        let river = || key("River.rot", "river", 1);
        let mut panel = AgentPanel {
            draft: "Make room for the new lift".into(),
            ..Default::default()
        };
        panel
            .start(
                TurnConfig {
                    provider: Provider::Codex,
                    executable: "/bin/true".into(),
                    mcp: "/test/mcp".into(),
                    cwd: "/".into(),
                    locator: "/test/locator".into(),
                    binding: serde_json::Value::Null,
                    app: "Test Agent".into(),
                    token: "test-token".into(),
                    prompt: String::new(),
                },
                egui::Context::default(),
            )
            .unwrap();
        panel.active.as_mut().unwrap().turn.reply = "Unsettled output".into();
        panel.record_game_capture("External Agent", &test_receipt(1));
        assert!(panel.active.as_ref().unwrap().turn.game_capture.is_none());
        panel.record_game_capture("Test Agent", &test_receipt(2));
        assert!(panel.active.as_ref().unwrap().turn.game_capture.is_some());

        let mut other = panel.for_sibling_scene(Some(lift()), river());
        assert!(panel.active_app().is_none());
        assert!(other.active_app().is_none());
        assert!(other.recent.is_empty());
        let restored = other.for_sibling_scene(Some(river()), lift());
        assert!(restored.active_app().is_none());
        assert_eq!(restored.recent.len(), 1);
        assert!(matches!(restored.recent[0].outcome, Some(Outcome::Stopped)));
        assert!(restored.recent[0].reply.is_empty());
        assert!(restored.recent[0].game_capture.is_none());
        assert!(
            restored.context("Lift.rot", None).contains(
                r#""recent":[{"request":"Make room for the new lift","status":"stopped"}]"#,
            )
        );
    }
}
