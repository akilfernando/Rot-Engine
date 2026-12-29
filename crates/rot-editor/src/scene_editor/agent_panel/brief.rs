//! A provider proposes a card. Only a creator action can turn it into a new Send.
use super::{AgentPanel, Provider, SendAvailability, Text, CONTROL_HEIGHT};
use eframe::egui::{self, Key, Modifiers};
use rot_support::agent_brief::{Proposal, MAX_CHARS};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    VerticalSlice,
    Prototype,
    FullGame,
}

pub(super) struct Brief {
    pub(super) proposal: Proposal,
    provider: Provider,
    pub(super) request: String,
    pub(super) epoch: u64,
    focused: Option<egui::Id>,
    scope: Scope,
    note: String,
    mechanics: String,
    presentation: String,
    milestones: Vec<String>,
}

impl Brief {
    pub(super) fn new(proposal: Proposal, provider: Provider, request: String, epoch: u64) -> Self {
        Self {
            provider,
            request,
            epoch,
            focused: None,
            scope: Scope::VerticalSlice,
            note: String::new(),
            mechanics: proposal.mechanics[0].clone(),
            presentation: proposal.presentation[0].clone(),
            milestones: proposal.milestones.clone(),
            proposal,
        }
    }

    pub(super) fn count(&self) -> usize {
        match self.scope {
            Scope::VerticalSlice => 1,
            Scope::Prototype => 2,
            Scope::FullGame => self.milestones.len(),
        }
    }

    fn complete(&self) -> bool {
        self.milestones[..self.count()]
            .iter()
            .chain([&self.mechanics, &self.presentation])
            .all(|value| !value.trim().is_empty())
    }

    pub(super) fn answers(&self) -> Value {
        json!({
            "scope": self.scope, "scope_notes": self.note.trim(),
            "mechanics": self.mechanics.trim(), "presentation": self.presentation.trim(),
            "milestones": &self.milestones[..self.count()],
            "checks": self.proposal.checks.iter().filter(|c|c.milestone<=self.count()).collect::<Vec<_>>(),
            "creator_review": self.proposal.creator_review,
        })
    }

    pub(super) fn summary(&self) -> String {
        let scope = match self.scope {
            Scope::VerticalSlice => Text::BriefSlice,
            Scope::Prototype => Text::BriefPrototype,
            Scope::FullGame => Text::BriefFull,
        };
        super::bounded(
            &format!(
                "{} {}\n{}\n{}\n{}",
                scope.plain(),
                self.note,
                self.mechanics,
                self.presentation,
                self.milestones[..self.count()].join("\n")
            ),
            super::PROMPT_CHARS,
        )
    }
}

impl AgentPanel {
    pub(in crate::scene_editor) fn brief_pending(&self) -> bool {
        self.brief.is_some()
    }

    pub(in crate::scene_editor) fn check_brief_document(
        &self,
        epoch: u64,
        revision: u64,
    ) -> Result<(), String> {
        if self.brief.as_ref().is_some_and(|card| {
            card.epoch != epoch || card.proposal.expected_revision != revision.to_string()
        }) {
            return Err(Text::BriefStale.plain().to_owned());
        }
        Ok(())
    }

    pub(in crate::scene_editor) fn propose_brief(
        &mut self,
        owner: Option<&str>,
        token: &str,
        epoch: u64,
        revision: u64,
        args: &Value,
    ) -> Result<Value, (String, String)> {
        let Some(active) = self
            .active
            .as_ref()
            .filter(|a| !a.stopping && Some(a.app.as_str()) == owner)
        else {
            return Err((
                "agent_turn_required".into(),
                "Only the active docked Agent can propose a brief.".into(),
            ));
        };
        if self.brief.is_some() || active.executing_brief {
            return Err((
                "brief_already_requested".into(),
                "Use the current brief.".into(),
            ));
        }
        let Some(proposal) = Proposal::parse(args) else {
            return Err((
                "invalid_arguments".into(),
                "Supply distinct choices, ordered milestones and scene guards.".into(),
            ));
        };
        if proposal.expected_session_token != token {
            return Err((
                "stale_session".into(),
                "Inspect the open scene again.".into(),
            ));
        }
        if proposal.expected_revision != revision.to_string() {
            return Err((
                "stale_revision".into(),
                "Inspect the current scene again.".into(),
            ));
        }
        self.brief = Some(Brief::new(
            proposal,
            active.turn.provider,
            active.turn.prompt.clone(),
            epoch,
        ));
        Ok(
            json!({"status":"awaiting_answers","next":"End this turn. Start sends the creator's answers in a new turn."}),
        )
    }

    pub(super) fn brief_request(&self) -> &str {
        self.brief
            .as_ref()
            .map_or(self.draft.trim(), |card| &card.request)
    }

    pub(super) fn show_brief(
        &mut self,
        ui: &mut egui::Ui,
        availability: SendAvailability,
        attachment_current: bool,
    ) -> Option<Provider> {
        let card = self.brief.as_mut()?;
        // egui clears the focused widget before drawing the Escape frame.
        let escape = card
            .focused
            .is_some_and(|id| ui.memory(|m| m.had_focus_last_frame(id)))
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let bounds = ui.max_rect();
        let mut enter = false;
        let height =
            (ui.available_height() - CONTROL_HEIGHT - ui.spacing().item_spacing.y).max(0.0);
        // Per-turn IDs isolate text undo, focus and scroll from the previous card.
        let id = egui::Id::unique(&card.proposal.expected_session_token);
        ui.push_id(id, |ui| {
            egui::ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(0.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if height < 150.0 {
                        ui.spacing_mut().item_spacing.y = crate::ui_kit::tokens::SPACE_XXS;
                    }
                    crate::focus::scroll_focus_into_view(ui);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(Text::BriefTitle.plain());
                        ui.label(&card.request);
                    });
                    if ui.available_width() >= 585.0 {
                        ui.horizontal(|ui| {
                            scope_choices(ui, &mut card.scope);
                            enter |= field(ui, &mut card.note, Text::BriefNotes.plain());
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| scope_choices(ui, &mut card.scope));
                        enter |= field(ui, &mut card.note, Text::BriefNotes.plain());
                    }
                    for (label, choices, answer) in [
                        (
                            Text::BriefMechanics,
                            &card.proposal.mechanics,
                            &mut card.mechanics,
                        ),
                        (
                            Text::BriefPresentation,
                            &card.proposal.presentation,
                            &mut card.presentation,
                        ),
                    ] {
                        enter |= row(ui, answer, label.plain(), choices);
                    }
                    let count = card.count();
                    for (index, milestone) in card.milestones[..count].iter_mut().enumerate() {
                        let label = if count == 1 {
                            Text::BriefFinish.plain().to_owned()
                        } else {
                            Text::BriefMilestone
                                .plain()
                                .replace("{number}", &(index + 1).to_string())
                        };
                        enter |= row(ui, milestone, &label, &[]);
                        let mut manual = true;
                        for check in card
                            .proposal
                            .checks
                            .iter()
                            .filter(|c| c.milestone == index + 1)
                        {
                            manual = false;
                            ui.small(super::goal::check_label(check));
                        }
                        if manual || card.proposal.creator_review {
                            ui.small(Text::GoalReviewRequired.plain());
                        }
                    }
                    let error = match availability {
                        SendAvailability::Setup(route) => Some(route.hint().plain()),
                        SendAvailability::StaleFault => Some(Text::AgentFaultChanged.plain()),
                        _ if !attachment_current => Some(Text::AgentAssetChanged.plain()),
                        _ => self.error.as_deref(),
                    };
                    if let Some(message) = error {
                        ui.colored_label(ui.visuals().error_fg_color, message);
                    }
                });
        });
        let enabled = matches!(availability, SendAvailability::Ready)
            && attachment_current
            && card.complete();
        let (start, cancel) = ui
            .horizontal(|ui| {
                let start = ui.add_enabled(
                    enabled,
                    egui::Button::new(Text::BriefStart.plain())
                        .min_size(egui::vec2(super::ACTION_WIDTH, CONTROL_HEIGHT)),
                );
                let cancel = ui.button(Text::ComponentCancel.plain());
                (start.clicked(), cancel.clicked())
            })
            .inner;
        card.focused = ui.memory(|m| m.focused()).filter(|&id| {
            ui.ctx()
                .read_response(id)
                .is_some_and(|r| r.layer_id == ui.layer_id() && bounds.contains(r.rect.center()))
        });
        if cancel || escape {
            self.draft = self.brief.take()?.request;
            self.reset_composer = true;
            self.error = None;
            return None;
        }
        (enabled && (start || enter)).then_some(card.provider)
    }
}

fn scope_choices(ui: &mut egui::Ui, scope: &mut Scope) {
    ui.strong(Text::BriefScope.plain());
    for (value, label) in [
        (Scope::VerticalSlice, Text::BriefSlice),
        (Scope::Prototype, Text::BriefPrototype),
        (Scope::FullGame, Text::BriefFull),
    ] {
        ui.radio_value(scope, value, label.plain());
    }
}

fn row(ui: &mut egui::Ui, answer: &mut String, label: &str, choices: &[String]) -> bool {
    let show = |ui: &mut egui::Ui| {
        if choices.is_empty() {
            ui.add_sized(
                [112.0, CONTROL_HEIGHT],
                egui::Label::new(egui::RichText::new(label).strong()).halign(egui::Align::Min),
            );
        } else {
            egui::ComboBox::from_id_salt(label)
                .width(112.0)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.set_max_width(320.0);
                    for choice in choices {
                        if ui.selectable_label(*answer == *choice, choice).clicked() {
                            answer.clone_from(choice);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(Text::BriefSuggestions.plain());
        }
        field(ui, answer, label)
    };
    if ui.available_width() >= 270.0 {
        ui.horizontal(show).inner
    } else {
        ui.vertical(show).inner
    }
}

fn field(ui: &mut egui::Ui, answer: &mut String, hint: &str) -> bool {
    let response = ui.add(
        egui::TextEdit::multiline(answer)
            .hint_text(hint)
            .desired_width((ui.available_width() - 10.0).max(40.0))
            .desired_rows(1)
            .char_limit(MAX_CHARS)
            .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
    );
    let id = response.on_hover_text(hint).id;
    ui.memory(|m| m.has_focus(id)) && super::submit_key(ui)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::agent_panel::{Document, Request};

    fn pending() -> AgentPanel {
        let proposal = Proposal::parse(&json!({
            "expected_session_token":"private-session", "expected_revision":"7",
            "mechanics":["Draw","Stud"], "presentation":["Ink","Neon"],
            "milestones":["Play one round","Play three opponents","Win a tournament"],
        }))
        .unwrap();
        AgentPanel {
            brief: Some(Brief::new(
                proposal,
                Provider::Codex,
                "Make a game".into(),
                3,
            )),
            ..Default::default()
        }
    }

    #[test]
    fn agreed_answers_preserve_the_request_and_send_only_selected_milestones() {
        let mut panel = pending();
        let card = panel.brief.as_mut().unwrap();
        assert_eq!(card.answers()["milestones"], json!(["Play one round"]));
        card.scope = Scope::Prototype;
        assert_eq!(card.answers()["milestones"].as_array().unwrap().len(), 2);
        card.scope = Scope::FullGame;
        card.mechanics = " ".into();
        assert!(!card.complete());
        card.mechanics = "Draw twice".into();
        card.milestones[0] = "Win or lose and restart".into();
        assert!(card.complete());
        panel.queue_send(Provider::Codex, Document::Scene("Counter"), None, None);
        let Some(Request::Send { prompt, .. }) = panel.take_request() else {
            panic!("missing send")
        };
        let (instructions, body) = prompt.split_once('\n').unwrap();
        assert!(instructions.contains("Implement the agreed brief"));
        let context: Value = serde_json::from_str(body).unwrap();
        assert_eq!(context["request"], "Make a game");
        assert_eq!(context["brief"]["mechanics"], "Draw twice");
        assert_eq!(context["brief"]["scope"], "full_game");
        assert_eq!(
            context["brief"]["milestones"],
            json!([
                "Win or lose and restart",
                "Play three opponents",
                "Win a tournament"
            ])
        );
        assert!(!prompt.contains("private-session"));
        assert!(panel.take_request().is_none());
        // A synchronous launch error leaves the answers available for retry.
        panel.fail("Missing adapter".into());
        assert!(panel.brief_pending());
    }

    #[test]
    fn a_parked_or_changed_document_cannot_start_its_previous_card() {
        let mut panel = pending();
        assert!(panel.check_brief_document(3, 7).is_ok());
        assert!(panel.check_brief_document(3, 8).is_err());
        assert!(panel.check_brief_document(4, 7).is_err());
        panel.queue_send(Provider::Codex, Document::Scene("Counter"), None, None);
        panel.park_document();
        assert!(!panel.brief_pending());
        assert!(panel.take_request().is_none());
        assert_eq!(
            panel
                .propose_brief(None, "key", 3, 7, &json!({}))
                .unwrap_err()
                .0,
            "agent_turn_required"
        );
        let prompt = panel.context(Document::Scene("Other"), None, None);
        let body: Value = serde_json::from_str(prompt.split_once('\n').unwrap().1).unwrap();
        assert!(body.get("brief").is_none());
        assert!(body["authoring_guides"]
            .as_array()
            .is_some_and(|guides| !guides.is_empty()));
    }
}
