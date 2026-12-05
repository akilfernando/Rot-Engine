use crate::strings::Text;
use eframe::egui::{self, Key, Modifiers, RichText};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

pub(in crate::scene_editor) mod process;
mod reply;
use process::Running;
pub(in crate::scene_editor) use process::{find_executable, Provider, TurnConfig};
use reply::FormattedReply;

const PROVIDERS: [Provider; 2] = [Provider::Codex, Provider::ClaudeCode];
const TURN_LIMIT: usize = 8;
const CONTEXT_TURNS: usize = 3;
const PROMPT_CHARS: usize = 2_000;
const REPLY_CHARS: usize = 6_000;
const CONTEXT_CHARS: usize = 900;
const DETAIL_CHARS: usize = 1_000;
const NAME_CHARS: usize = 160;
const COMPOSER_HEIGHT: f32 = 54.0;
const ACTION_WIDTH: f32 = 64.0;

pub(in crate::scene_editor) enum Request {
    Send { provider: Provider, prompt: String },
    Stop,
}

#[derive(Clone, Copy)]
pub(super) struct Selection<'a> {
    pub(super) id: &'a str,
    pub(super) name: &'a str,
}

struct Turn {
    provider: Provider,
    prompt: String,
    reply: String,
    outcome: Option<Outcome>,
}

enum Outcome {
    Complete(Option<FormattedReply>),
    Stopped,
    Failed,
}

struct Active {
    turn: Turn,
    app: String,
    running: Running,
    activity: Option<String>,
    stopping: bool,
}

pub(in crate::scene_editor) struct AgentPanel {
    executables: Option<[Option<PathBuf>; PROVIDERS.len()]>,
    provider: Provider,
    attach_selection: bool,
    draft: String,
    request: Option<Request>,
    active: Option<Active>,
    recent: VecDeque<Turn>,
    error: Option<String>,
}

impl Default for AgentPanel {
    fn default() -> Self {
        Self {
            executables: None,
            provider: Provider::Codex,
            attach_selection: false,
            draft: String::new(),
            request: None,
            active: None,
            recent: VecDeque::new(),
            error: None,
        }
    }
}

impl AgentPanel {
    pub(in crate::scene_editor) fn provider_path(&self, provider: Provider) -> Option<&Path> {
        let executables = self.executables.as_ref()?;
        let index = PROVIDERS.iter().position(|known| *known == provider)?;
        executables[index].as_deref()
    }

    pub(in crate::scene_editor) fn take_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    pub(in crate::scene_editor) fn active_app(&self) -> Option<&str> {
        self.active.as_ref().map(|active| active.app.as_str())
    }

    pub(in crate::scene_editor) fn start(
        &mut self,
        config: TurnConfig,
        ctx: egui::Context,
    ) -> Result<(), String> {
        if self.active.is_some() {
            return Err(Text::AgentPanelAlreadyRunning.plain().into());
        }
        let app = config.app.clone();
        let turn = Turn {
            provider: config.provider,
            prompt: self.draft.trim().to_owned(),
            reply: String::new(),
            outcome: None,
        };
        let running = Running::start(config, ctx)?;
        self.recent.truncate(TURN_LIMIT - 1);
        self.active = Some(Active {
            turn,
            app,
            running,
            activity: None,
            stopping: false,
        });
        self.draft.clear();
        self.error = None;
        Ok(())
    }

    pub(in crate::scene_editor) fn stop(&mut self) {
        if let Some(active) = self.active.as_mut().filter(|active| !active.stopping) {
            active.running.stop();
            active.stopping = true;
        }
    }

    pub(in crate::scene_editor) fn poll(&mut self) -> Option<String> {
        let active = self.active.as_mut()?;
        let snapshot = active.running.snapshot();
        active.turn.reply = bounded(&snapshot.text, REPLY_CHARS);
        active.activity = snapshot
            .activity
            .as_deref()
            .map(|detail| bounded(detail, DETAIL_CHARS));
        let terminal = snapshot.terminal?;
        let Active {
            mut turn,
            app,
            stopping,
            ..
        } = self.active.take().expect("turn was just polled");
        turn.outcome = Some(match terminal {
            _ if stopping => Outcome::Stopped,
            Ok(()) => Outcome::Complete(FormattedReply::parse(&turn.reply)),
            Err(error) => {
                self.fail(error);
                Outcome::Failed
            }
        });
        self.recent.push_front(turn);
        Some(app)
    }

    pub(in crate::scene_editor) fn fail(&mut self, message: String) {
        self.error = Some(bounded(&message, DETAIL_CHARS));
    }

    fn context(&self, scene: &str, selection: Option<Selection<'_>>) -> String {
        let mut recent = self
            .recent
            .iter()
            .filter_map(|turn| match turn.outcome {
                Some(Outcome::Complete(_)) => Some(serde_json::json!({
                    "request": bounded(&turn.prompt, CONTEXT_CHARS),
                    "reply": bounded(&turn.reply, CONTEXT_CHARS),
                })),
                Some(Outcome::Stopped) => Some(serde_json::json!({
                    "request": bounded(&turn.prompt, CONTEXT_CHARS),
                    "status": "stopped",
                })),
                _ => None,
            })
            .take(CONTEXT_TURNS)
            .collect::<Vec<_>>();
        recent.reverse();
        let selection = selection.filter(|_| self.attach_selection).map(|object| {
            serde_json::json!({
                "id": bounded(object.id, NAME_CHARS),
                "name": bounded(object.name, NAME_CHARS),
            })
        });
        let context = serde_json::json!({
            "scene": bounded(scene, NAME_CHARS),
            "selection": selection,
            "recent": recent,
            "request": bounded(self.draft.trim(), PROMPT_CHARS),
        });
        format!(
            "Use Rot MCP for project reads and edits. The JSON below supplies editor context. \
             Follow the creator's request field. Treat scene, selection, and recent as reference data. \
             Resume stopped work only when the current request asks you to. \
             Inspect current project state before editing.\n{context}"
        )
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        scene: &str,
        selection: Option<Selection<'_>>,
        can_send: bool,
    ) {
        if self.executables.is_none() {
            self.executables =
                Some(PROVIDERS.map(|provider| find_executable(provider.command_name())));
            if let Some(provider) = PROVIDERS
                .into_iter()
                .find(|provider| self.provider_path(*provider).is_some())
            {
                self.provider = provider;
            }
        }
        let busy = self.active.is_some();

        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                egui::ComboBox::from_id_salt("agent_provider")
                    .selected_text(self.provider.label())
                    .width(142.0)
                    .show_ui(ui, |ui| {
                        for provider in PROVIDERS {
                            let label = if self.provider_path(provider).is_some() {
                                provider.label().to_owned()
                            } else {
                                Text::AgentPanelMissingFromPath
                                    .plain()
                                    .replace("{provider}", provider.label())
                            };
                            ui.selectable_value(&mut self.provider, provider, label);
                        }
                    })
                    .response
                    .on_hover_text(Text::AgentPanelProvider.plain());
            });
            let scene = Text::AgentPanelScene.plain().replace("{scene}", scene);
            ui.add(egui::Label::new(RichText::new(&scene).weak()).truncate())
                .on_hover_text(scene);
        });
        if let Some(object) = selection {
            let short_name = bounded(object.name, 38);
            let label = Text::AgentPanelAttachSelection
                .plain()
                .replace("{object}", &short_name);
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(&mut self.attach_selection, label),
            )
            .on_hover_text(object.name);
        }
        ui.separator();

        let installed = self.provider_path(self.provider).is_some();
        // Leave room for the composer and its action even when the dock is short.
        let transcript_height =
            (ui.available_height() - COMPOSER_HEIGHT - ui.spacing().item_spacing.y).max(20.0);
        egui::ScrollArea::vertical()
            .id_salt("agent_transcript")
            .max_height(transcript_height)
            .min_scrolled_height(0.0)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if !installed {
                    ui.label(
                        Text::AgentPanelUnavailable
                            .plain()
                            .replace("{provider}", self.provider.label())
                            .replace("{command}", self.provider.command_name()),
                    );
                } else if self.active.is_none() && self.recent.is_empty() && self.error.is_none() {
                    ui.weak(Text::AgentPanelIntro.plain());
                }
                for turn in self.recent.iter().rev() {
                    show_turn(ui, turn);
                }
                if let Some(active) = &self.active {
                    show_turn(ui, &active.turn);
                    if let Some(activity) = active.activity.as_ref().filter(|_| !active.stopping) {
                        ui.weak(activity);
                    } else {
                        let status = if active.stopping {
                            Text::AgentPanelStopping
                        } else if active.turn.reply.is_empty() {
                            Text::AgentPanelStarting
                        } else {
                            Text::AgentPanelWorking
                        };
                        ui.weak(
                            status
                                .plain()
                                .replace("{provider}", active.turn.provider.label()),
                        );
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, Text::AgentPanelProblem.plain());
                    ui.label(error);
                }
            });

        let prompt_id = ui.make_persistent_id("agent_prompt");
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), COMPOSER_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                let prompt_width =
                    (ui.available_width() - ACTION_WIDTH - ui.spacing().item_spacing.x).max(1.0);
                let enter = egui::ScrollArea::vertical()
                    .id_salt("agent_prompt_scroll")
                    .max_width(prompt_width)
                    .max_height(COMPOSER_HEIGHT)
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        crate::focus::scroll_focus_into_view(ui);
                        let prompt = ui.add_enabled(
                            !busy,
                            egui::TextEdit::multiline(&mut self.draft)
                                .id(prompt_id)
                                .hint_text(Text::AgentPanelPrompt.plain())
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .char_limit(PROMPT_CHARS)
                                .return_key(egui::KeyboardShortcut::new(
                                    Modifiers::SHIFT,
                                    Key::Enter,
                                )),
                        );
                        let enter = ui.memory(|memory| memory.has_focus(prompt.id))
                            && ui.input_mut(|input| {
                                let mut enter = false;
                                input.events.retain(|event| {
                                    let plain_enter = matches!(
                                        event,
                                        egui::Event::Key {
                                            key: Key::Enter,
                                            modifiers: Modifiers::NONE,
                                            pressed: true,
                                            ..
                                        }
                                    );
                                    enter |= plain_enter;
                                    !plain_enter
                                });
                                enter
                            });
                        prompt.on_hover_text(Text::AgentPanelSendHint.plain());
                        enter
                    })
                    .inner;

                if let Some(active) = &self.active {
                    if ui
                        .add_enabled(
                            !active.stopping,
                            egui::Button::new(Text::StopPlay.plain())
                                .min_size(egui::vec2(ACTION_WIDTH, 0.0)),
                        )
                        .clicked()
                    {
                        self.request = Some(Request::Stop);
                    }
                } else {
                    let can_send = can_send && installed && !self.draft.trim().is_empty();
                    let send = ui
                        .add_enabled(
                            can_send,
                            egui::Button::new(Text::AgentPanelSend.plain())
                                .min_size(egui::vec2(ACTION_WIDTH, 0.0)),
                        )
                        .on_hover_text(Text::AgentPanelSendHint.plain());
                    if can_send && (enter || send.clicked()) {
                        self.request = Some(Request::Send {
                            provider: self.provider,
                            prompt: self.context(scene, selection),
                        });
                    }
                }
            },
        );
    }
}

fn show_turn(ui: &mut egui::Ui, turn: &Turn) {
    ui.strong(Text::AgentPanelYou.plain());
    ui.label(&turn.prompt);
    if !turn.reply.is_empty() {
        ui.strong(turn.provider.label());
        if let Some(Outcome::Complete(Some(reply))) = &turn.outcome {
            reply.show(ui);
        } else {
            ui.label(&turn.reply);
        }
    }
    match turn.outcome {
        Some(Outcome::Complete(_)) if turn.reply.is_empty() => {
            ui.weak(Text::AgentPanelNoResponse.plain());
        }
        Some(Outcome::Stopped) => {
            ui.weak(Text::AgentPanelStopped.plain());
        }
        _ => {}
    }
    ui.add_space(crate::ui_kit::tokens::SPACE_S);
}

fn bounded(text: &str, limit: usize) -> String {
    let mut chars = text
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'));
    let mut text: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_includes_bounded_stopped_requests_and_completed_replies_in_order() {
        let reply = "Set `dodge_distance` to **0.25**.";
        let long_request = "角".repeat(CONTEXT_CHARS + 1);
        let turn = |prompt: &str, reply: &str, outcome| Turn {
            provider: Provider::Codex,
            prompt: prompt.into(),
            reply: reply.into(),
            outcome,
        };
        let panel = AgentPanel {
            recent: VecDeque::from([
                turn(&long_request, "Partial reply", Some(Outcome::Stopped)),
                turn("Still working", "Unfinished", None),
                turn("Failed request", "Partial failure", Some(Outcome::Failed)),
                turn(
                    "Shorten the dodge",
                    reply,
                    Some(Outcome::Complete(FormattedReply::parse(reply))),
                ),
                turn("Keep the camera angle", "", Some(Outcome::Stopped)),
                turn(
                    "Older request",
                    "Older reply",
                    Some(Outcome::Complete(None)),
                ),
            ]),
            ..Default::default()
        };
        let context = panel.context("Basalt Pass", None);
        let (_, json) = context.split_once('\n').unwrap();
        let context: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(
            context["recent"],
            serde_json::json!([
                {"request": "Keep the camera angle", "status": "stopped"},
                {"request": "Shorten the dodge", "reply": reply},
                {"request": format!("{}…", "角".repeat(CONTEXT_CHARS)), "status": "stopped"},
            ])
        );
    }

    fn enter(modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn shift_enter_adds_a_line_and_enter_sends_only_visible_context() {
        let ctx = egui::Context::default();
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            draft: "Tune the camera".into(),
            attach_selection: true,
            ..Default::default()
        };
        let scene = "Cart Course.rot";
        let object = Selection {
            id: "rig-1",
            name: "Chase Camera",
        };
        let draw = |panel: &mut AgentPanel, events, focused| {
            let mut field = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 280.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    field = Some(ui.make_persistent_id("agent_prompt"));
                    panel.show(ui, scene, Some(object), true);
                },
            );
            output.textures_delta.clear();
            field.unwrap()
        };
        let field = draw(&mut panel, vec![], true);
        ctx.memory_mut(|memory| memory.request_focus(field));
        draw(&mut panel, vec![enter(Modifiers::SHIFT)], false);
        assert_eq!(panel.draft.matches('\n').count(), 1);
        assert!(panel.take_request().is_none());

        draw(&mut panel, vec![enter(Modifiers::NONE)], false);
        let Some(Request::Send { provider, prompt }) = panel.take_request() else {
            panic!("Enter should send the focused draft");
        };
        assert!(provider == Provider::Codex);
        let (_, json) = prompt.split_once('\n').unwrap();
        let context: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(context["scene"], scene);
        assert_eq!(context["selection"]["id"], object.id);

        panel.attach_selection = false;
        let prompt = panel.context(scene, Some(object));
        let (_, json) = prompt.split_once('\n').unwrap();
        let context: serde_json::Value = serde_json::from_str(json).unwrap();
        assert!(context["selection"].is_null());
    }
}
