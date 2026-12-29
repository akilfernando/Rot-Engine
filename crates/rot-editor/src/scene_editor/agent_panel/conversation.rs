use std::collections::VecDeque;
use std::ffi::OsString;
use std::mem;

#[cfg(any(target_os = "linux", windows))]
use crate::scene_editor::project_startup::ProjectDirectory;
#[cfg(any(target_os = "linux", windows))]
use crate::strings::Text;
#[cfg(any(target_os = "linux", windows))]
use serde::{Deserialize, Serialize};

use super::DraftAssetAttachment;
use super::{Active, AgentPanel, FormattedReply, GameCapture, Outcome, Provider, Turn, TURN_LIMIT};

#[cfg(any(target_os = "linux", windows))]
mod persistence;

const SCENE_LIMIT: usize = 16;

#[derive(PartialEq, Eq)]
pub(in crate::scene_editor) struct SavedSceneKey {
    pub file: OsString,
    pub scene_id: String,
    pub saved_digest: [u8; 32],
}

impl SavedSceneKey {
    pub(in crate::scene_editor) fn from_pin(
        saved: &rot_scene::component_scene::SavedComponentPin,
    ) -> Option<Self> {
        let path = saved.path();
        #[cfg(windows)]
        let path = {
            // A launch alias may differ from the picker spelling. Pin the direct
            // entry while resolving that name so a reparse point cannot change it.
            let _entry = crate::platform::file_identity::pin_regular(path).ok()?;
            let canonical = path.canonicalize().ok()?;
            // A DOS short name can be reassigned to a different entry after open.
            // Accept only an exact name or a difference in ASCII case.
            if !path
                .file_name()?
                .eq_ignore_ascii_case(canonical.file_name()?)
            {
                return None;
            }
            canonical
        };
        Some(Self {
            file: path.file_name()?.to_owned(),
            scene_id: saved.scene().id.clone(),
            saved_digest: saved.digest(),
        })
    }
}

#[cfg_attr(
    any(target_os = "linux", windows),
    derive(Serialize, Deserialize),
    serde(deny_unknown_fields)
)]
pub(super) struct SavedConversation {
    provider: Option<Provider>,
    draft: String,
    #[cfg_attr(any(target_os = "linux", windows), serde(skip))]
    asset_attachment: Option<DraftAssetAttachment>,
    #[cfg_attr(any(target_os = "linux", windows), serde(skip))]
    model_overrides: [Option<String>; super::PROVIDERS.len()],
    recent: VecDeque<SavedTurn>,
}

#[cfg_attr(
    any(target_os = "linux", windows),
    derive(Serialize, Deserialize),
    serde(deny_unknown_fields)
)]
struct SavedTurn {
    provider: Provider,
    prompt: String,
    // A stopped turn has only the creator's request. A completed reply can be empty.
    reply: Option<String>,
    #[cfg_attr(any(target_os = "linux", windows), serde(skip))]
    game_capture: Option<GameCapture>,
}

#[cfg(any(target_os = "linux", windows))]
#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum ConversationAction {
    Save,
    Forget,
}

#[derive(Default)]
pub(super) struct ConversationState {
    #[cfg(any(target_os = "linux", windows))]
    inspected: bool,
    keep_in_memory: bool,
    #[cfg(any(target_os = "linux", windows))]
    stamp: Option<[u8; 32]>,
    #[cfg(any(target_os = "linux", windows))]
    pub(super) feedback: Option<Result<String, String>>,
}

pub(super) struct ParkedConversation {
    conversation: SavedConversation,
    state: ConversationState,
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
        !self.scene_conversations.is_empty()
            || self.has_current_conversation()
            || self.has_live_choices()
    }

    fn has_live_choices(&self) -> bool {
        if self.asset_attachment.is_some() {
            return true;
        }
        self.model_overrides.iter().any(Option::is_some)
    }

    fn has_current_conversation(&self) -> bool {
        self.conversation_state.keep_in_memory
            || self.selected_provider.is_some()
            || self.active.is_some()
            || self.has_conversation_text()
    }

    pub(super) fn has_conversation_text(&self) -> bool {
        !self.draft.is_empty() || self.recent.iter().any(|turn| settled_reply(turn).is_some())
    }

    fn restore_conversation(&mut self, saved: SavedConversation) {
        self.selected_provider = saved.provider;
        self.asset_attachment = saved.asset_attachment;
        self.model_overrides = saved.model_overrides;
        self.draft = saved.draft;
        self.recent = saved.recent.into_iter().map(SavedTurn::restore).collect();
        self.conversation_state.keep_in_memory = true;
    }

    pub(in crate::scene_editor) fn for_sibling_scene(
        &mut self,
        leaving: Option<SavedSceneKey>,
        arriving: SavedSceneKey,
    ) -> Self {
        let leaving =
            leaving.filter(|_| self.has_current_conversation() || self.has_live_choices());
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
                    let complete = settled_reply(&turn)?.is_some();
                    Some(SavedTurn {
                        provider: turn.provider,
                        prompt: turn.prompt,
                        reply: complete.then_some(turn.reply),
                        game_capture: turn.game_capture.filter(|_| complete),
                    })
                }))
                .take(TURN_LIMIT)
                .collect();
            let saved = SavedConversation {
                provider: self.selected_provider,
                draft: mem::take(&mut self.draft),
                asset_attachment: self.asset_attachment.take(),
                model_overrides: mem::take(&mut self.model_overrides),
                recent,
            };
            scene_conversations.retain(|(key, _)| key.file != leaving.file);
            scene_conversations.push_front((
                leaving,
                ParkedConversation {
                    conversation: saved,
                    state: mem::take(&mut self.conversation_state),
                },
            ));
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
        if let Some((_, parked)) = restored {
            // Keep the publication this text was based on across scene switches.
            panel.conversation_state = parked.state;
            panel.restore_conversation(parked.conversation);
        }
        panel
    }
}

#[cfg(any(target_os = "linux", windows))]
impl AgentPanel {
    pub(in crate::scene_editor) fn needs_conversation_observation(&self) -> bool {
        !self.conversation_state.inspected
    }

    pub(in crate::scene_editor) fn observe_saved_conversation(
        &mut self,
        project: Option<&ProjectDirectory>,
        key: Option<SavedSceneKey>,
    ) {
        let Some((project, key)) = project.zip(key) else {
            return;
        };
        if std::mem::replace(&mut self.conversation_state.inspected, true) {
            return;
        }
        let observed = conversation_store(project, &key).and_then(|store| store.load(&key));
        let conversation = observed.and_then(|observed| {
            self.conversation_state.stamp = observed.stamp;
            observed.conversation
        });
        match conversation {
            Ok(Some(saved)) => self.restore_observed_conversation(saved),
            Ok(None) => {}
            Err(error) => self.conversation_state.feedback = Some(Err(error)),
        }
    }

    fn restore_observed_conversation(&mut self, mut saved: SavedConversation) {
        if !self.has_current_conversation() {
            // A creator can attach an asset before first opening this saved chat.
            saved.asset_attachment = self.asset_attachment.take();
            saved.model_overrides = mem::take(&mut self.model_overrides);
            self.restore_conversation(saved);
        }
    }

    pub(in crate::scene_editor) fn save_or_forget_conversation(
        &mut self,
        action: ConversationAction,
        project: Option<&ProjectDirectory>,
        key: Result<SavedSceneKey, String>,
    ) {
        let result = key.and_then(|key| {
            let project = project.ok_or(Text::AgentConversationSaveScene.plain())?;
            self.change_saved_conversation(action, project, &key)
        });
        self.conversation_state.feedback = Some(result.map(|message| message.plain().into()));
    }

    fn change_saved_conversation(
        &mut self,
        action: ConversationAction,
        project: &ProjectDirectory,
        key: &SavedSceneKey,
    ) -> Result<Text, String> {
        let store = conversation_store(project, key)?;
        match action {
            ConversationAction::Save => {
                if self.active.is_some() {
                    return Err(Text::AgentConversationFinishTurn.plain().into());
                }
                if !self.has_conversation_text() {
                    return Err(Text::AgentConversationEmpty.plain().into());
                }
                let saved = SavedConversation {
                    provider: self.selected_provider,
                    draft: self.draft.clone(),
                    asset_attachment: None,
                    model_overrides: Default::default(),
                    recent: self
                        .recent
                        .iter()
                        .filter_map(|turn| {
                            Some(SavedTurn {
                                provider: turn.provider,
                                prompt: turn.prompt.clone(),
                                reply: settled_reply(turn)?.map(str::to_owned),
                                game_capture: None,
                            })
                        })
                        .take(TURN_LIMIT)
                        .collect(),
                };
                self.conversation_state.stamp =
                    Some(store.save(key, &saved, self.conversation_state.stamp)?);
                self.conversation_state.keep_in_memory = true;
                Ok(Text::AgentConversationSaved)
            }
            ConversationAction::Forget => {
                let removed = store.forget(self.conversation_state.stamp)?;
                self.conversation_state.stamp = None;
                Ok(if removed {
                    Text::AgentConversationForgotten
                } else {
                    Text::AgentConversationNoneSaved
                })
            }
        }
    }
}

fn settled_reply(turn: &Turn) -> Option<Option<&str>> {
    match turn.outcome {
        Some(Outcome::Complete(_)) => Some(Some(&turn.reply)),
        Some(Outcome::Stopped) => Some(None),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", windows))]
fn conversation_store(
    project: &ProjectDirectory,
    key: &SavedSceneKey,
) -> Result<persistence::Store, String> {
    persistence::Store::for_scene(project.root(), project.conversation_identity()?, &key.file)
}

impl super::goal::Tracker {
    pub(in crate::scene_editor) fn sync_record(
        &mut self,
        project: &ProjectDirectory,
        key: &SavedSceneKey,
    ) -> Result<(), String> {
        let store = conversation_store(project, key)?.goal_slot();
        if !self.observed {
            let read = store.read_payload(key, |goal: &super::goal::Goal| {
                goal.valid()
                    .then_some(())
                    .ok_or_else(|| Text::GoalPrivate.plain().to_owned())
            })?;
            let record = read.conversation?;
            self.stamp = read.stamp;
            if self.record.is_none() {
                if let Some(goal) = record {
                    self.restore(goal);
                }
            }
            self.observed = true;
        }
        if self.dirty {
            if let Some(goal) = &self.record {
                self.stamp = Some(store.publish_payload(key, goal, self.stamp)?);
            }
            self.dirty = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::agent_panel::{game_capture::test_receipt, Document, Request};
    #[cfg(target_os = "linux")]
    use crate::scene_editor::agent_panel::{SendAvailability, TurnConfig};
    #[cfg(target_os = "linux")]
    use eframe::egui;

    fn key(file: &str, id: &str, revision: u8) -> SavedSceneKey {
        SavedSceneKey {
            file: file.into(),
            scene_id: id.into(),
            saved_digest: [revision; 32],
        }
    }

    #[cfg(target_os = "linux")]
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
            |ui| {
                panel.show(
                    ui,
                    Document::Scene("Room"),
                    None,
                    None,
                    SendAvailability::Ready,
                    true,
                );
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn asset_attachment_follows_its_in_memory_scene_conversation() {
        let lift = || key("lift.scene.json", "lift", 1);
        let river = || key("river.scene.json", "river", 1);
        let mut panel = AgentPanel::default();
        let prefab = super::super::AssetAttachmentKey::asset(
            "fixture-prefab".into(),
            super::super::AssetAttachmentCategory::Prefab,
        );
        assert!(panel.attach_asset(prefab.clone()));
        assert!(panel.has_scene_conversations());
        let mut sibling = panel.for_sibling_scene(Some(lift()), river());
        assert!(sibling.attached_asset_id().is_none());
        let restored = sibling.for_sibling_scene(Some(river()), lift());
        assert_eq!(restored.attached_asset_key(), Some(&prefab));

        let saved = SavedConversation {
            provider: None,
            draft: "Review the scene".into(),
            asset_attachment: restored.asset_attachment,
            model_overrides: Default::default(),
            recent: VecDeque::new(),
        };
        let disk = serde_json::to_value(&saved).unwrap();
        assert!(disk.get("asset_attachment").is_none());
        let restored: SavedConversation = serde_json::from_value(disk).unwrap();
        assert!(restored.asset_attachment.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn model_choice_lives_with_the_in_memory_scene_chat() {
        let lift = || key("lift.scene.json", "lift", 1);
        let river = || key("river.scene.json", "river", 1);
        let mut panel = AgentPanel::default();
        panel.model_overrides[super::super::provider_index(Provider::ClaudeCode)] =
            Some("sonnet".into());
        assert!(panel.has_scene_conversations());
        let mut sibling = panel.for_sibling_scene(Some(lift()), river());
        assert_eq!(sibling.model_override(Provider::ClaudeCode), None);
        let restored = sibling.for_sibling_scene(Some(river()), lift());
        assert_eq!(
            restored.model_override(Provider::ClaudeCode),
            Some("sonnet")
        );
        assert_eq!(restored.model_override(Provider::Codex), None);

        let saved = SavedConversation {
            provider: None,
            draft: "Find the lift".into(),
            asset_attachment: None,
            model_overrides: restored.model_overrides,
            recent: VecDeque::new(),
        };
        let disk = serde_json::to_value(&saved).unwrap();
        assert!(disk.get("model_overrides").is_none());
        let restored: SavedConversation = serde_json::from_value(disk).unwrap();
        assert!(restored.model_overrides.iter().all(Option::is_none));
    }

    #[test]
    fn clearing_a_restored_draft_keeps_the_empty_conversation_in_memory() {
        let lift = || key("lift.scene.json", "lift", 1);
        let river = || key("river.scene.json", "river", 1);
        let mut panel = AgentPanel::default();
        panel.restore_conversation(SavedConversation {
            provider: None,
            draft: "Draft checkpoint".into(),
            asset_attachment: None,
            model_overrides: Default::default(),
            recent: VecDeque::new(),
        });
        panel.draft.clear();

        let mut panel = panel.for_sibling_scene(Some(lift()), river());
        let panel = panel.for_sibling_scene(Some(river()), lift());
        assert!(panel.conversation_state.keep_in_memory);
        assert!(panel.draft.is_empty());
        assert!(panel.has_current_conversation());
        assert!(!panel.has_conversation_text());
        #[cfg(any(target_os = "linux", windows))]
        {
            let mut panel = panel;
            panel.observe_saved_conversation(None, None);
            assert!(panel.needs_conversation_observation());
        }
    }

    #[test]
    fn returning_restores_each_scenes_draft_provider_and_settled_text() {
        // Both files have the same scene ID and saved digest, as an untouched copy can.
        let lift = || key("Lift.rot", "lift", 1);
        let river = || key("River.rot", "lift", 1);
        let reply = "Set `dodge_distance` to **0.25**.\nKeep the `camera_angle` unchanged.";
        let providers = super::super::PROVIDERS;
        let first_provider = providers[providers.len() - 1];
        let mut panel = AgentPanel {
            executables: Some(providers.map(|_| Some("/test/agent".into()))),
            selected_provider: Some(first_provider),
            recent: VecDeque::from([
                Turn {
                    provider: first_provider,
                    prompt: "Check the soundtrack".into(),
                    reply: "Error output".into(),
                    outcome: Some(Outcome::Failed),
                    game_capture: None,
                },
                Turn {
                    provider: first_provider,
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
                provider: first_provider,
                prompt: "Queued send".into(),
                asset: None,
                fault: None,
                model: None,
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
        assert_eq!(panel.selected_provider, Some(first_provider));
        assert_eq!(panel.draft, "Replace the lift motor");
        assert_eq!(panel.recent.len(), 2);
        let stopped = &panel.recent[0];
        assert!(matches!(stopped.outcome, Some(Outcome::Stopped)));
        assert_eq!(stopped.provider, first_provider);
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

    #[cfg(windows)]
    #[test]
    fn scene_key_uses_the_windows_directory_entry_spelling() {
        use rot_scene::component_scene::ComponentSession;
        use std::path::Path;

        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("counter.scene.json");
        let alias = root.path().join("Counter.scene.json");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/button-counter/counter.scene.json");
        std::fs::copy(sample, &scene).unwrap();
        let scene_key = |path: &Path| {
            let session = ComponentSession::open(path).unwrap();
            SavedSceneKey::from_pin(&session.saved_pin().unwrap()).unwrap()
        };
        let listed = scene_key(&scene);
        assert_eq!(listed.file, "counter.scene.json");
        if alias.is_file() {
            assert!(scene_key(&alias) == listed);
        } else {
            std::fs::copy(&scene, &alias).unwrap();
            let distinct = scene_key(&alias);
            assert_eq!(distinct.saved_digest, listed.saved_digest);
            assert_eq!(distinct.file, "Counter.scene.json");
            assert!(distinct != listed);
        }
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
        assert!(!panel
            .context(Document::Scene("Lift.rot"), None, None)
            .contains("image_base64"));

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

    #[cfg(target_os = "linux")]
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

    #[cfg(target_os = "linux")]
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

    #[cfg(target_os = "linux")]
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
                    model: None,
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
            restored
                .context(Document::Scene("Lift.rot"), None, None)
                .contains(
                    r#""recent":[{"request":"Make room for the new lift","status":"stopped"}]"#,
                )
        );
    }
}
