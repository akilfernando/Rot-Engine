//! Goal section of the shared AI Connection overview.
use super::*;

impl AgentPanel {
    pub(in crate::scene_editor) fn show_goal(&mut self, ui: &mut eframe::egui::Ui) {
        use eframe::egui;
        let Some(g) = &mut self.goal.record else {
            return;
        };
        let phase = g.phase;
        ui.horizontal_wrapped(|ui| {
            ui.strong(Text::GoalTitle.plain());
            ui.label(format!(
                "{} · {} · {}/{}",
                g.provider.label(),
                phase.label().plain(),
                g.milestone,
                g.brief["milestones"].as_array().unwrap().len()
            ));
        });
        ui.label(g.target());
        if g.step != g.target() {
            ui.small(&g.step);
        }
        if self.goal.storage_error {
            ui.colored_label(ui.visuals().error_fg_color, Text::GoalPrivate.plain());
        } else if self.goal.unsaved {
            ui.small(Text::GoalSession.plain());
        }
        ui.collapsing(Text::GoalBrief.plain(), |ui| {
            ui.label(&g.request);
            for key in ["scope_notes", "mechanics", "presentation"] {
                if let Some(s) = g.brief[key].as_str().filter(|s| !s.is_empty()) {
                    ui.label(s);
                }
            }
            for (i, m) in g.brief["milestones"].as_array().unwrap().iter().enumerate() {
                ui.label(format!("{}. {}", i + 1, m.as_str().unwrap()));
            }
            for d in &g.decisions {
                ui.label(d);
            }
        });
        ui.strong(Text::GoalDone.plain());
        for m in &g.brief["milestones"].as_array().unwrap()[..g.milestone - 1] {
            ui.label(m.as_str().unwrap());
        }
        let evidence = g.evidence();
        if g.phase == Phase::Done {
            ui.label(g.target());
        } else if evidence.is_empty() && g.milestone == 1 {
            ui.small(Text::GoalEmpty.plain());
        }
        for check in g.current() {
            if let Some((first, last)) = &check.evidence {
                let label = Text::GoalEvidence
                    .plain()
                    .replace("{check}", &check_label(&check.target))
                    .replace("{from}", &first.tick.to_string())
                    .replace("{to}", &last.tick.to_string());
                ui.small(label).on_hover_text(
                    Text::GoalReceipt
                        .plain()
                        .replace("{run}", &last.run)
                        .replace("{commit}", &last.commit.to_string()),
                );
            }
        }
        ui.strong(Text::GoalPending.plain());
        if !g.blocker.is_empty() {
            ui.label(&g.blocker);
        }
        if g.phase == Phase::Done {
            ui.small(Text::GoalClear.plain());
        } else {
            for check in g.current().filter(|c| c.evidence.is_none()) {
                ui.small(check_label(&check.target));
            }
            if g.manual() && g.phase != Phase::Review {
                ui.small(Text::GoalReviewRequired.plain());
            }
        }
        if !g.previous.is_empty() {
            ui.collapsing(Text::GoalPrevious.plain(), |ui| {
                for evidence in &g.previous {
                    ui.small(evidence);
                }
            });
        }
        ui.strong(Text::GoalNext.plain());
        ui.label(&g.next);
        let idle = self.active.is_none() && self.brief.is_none() && self.request.is_none();
        let resume = matches!(
            phase,
            Phase::Paused | Phase::Stopped | Phase::Blocked | Phase::Review
        );
        let mut enter = false;
        if resume && idle {
            let answer = ui.add(
                egui::TextEdit::singleline(&mut self.goal.answer)
                    .char_limit(320)
                    .hint_text(Text::GoalAnswer.plain())
                    .desired_width(f32::INFINITY),
            );
            enter = answer.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        }
        ui.horizontal_wrapped(|ui| {
            if phase == Phase::Working {
                for (text, paused) in [
                    (Text::GoalPause, Phase::Paused),
                    (Text::GoalStop, Phase::Stopped),
                ] {
                    if ui.button(text.plain()).clicked() {
                        g.halt(paused, text.plain());
                        self.goal.queued = false;
                        self.goal.dirty = true;
                        self.request = Some(Request::Stop);
                    }
                }
            }
            if resume {
                let accept = phase == Phase::Review
                    && ui
                        .add_enabled(idle, egui::Button::new(Text::GoalAccept.plain()))
                        .clicked();
                if accept
                    || ui
                        .add_enabled(idle, egui::Button::new(Text::GoalResume.plain()))
                        .clicked()
                    || enter
                {
                    let answer = std::mem::take(&mut self.goal.answer);
                    if !answer.trim().is_empty() {
                        if g.decisions.len() == 16 {
                            g.decisions.remove(0);
                        }
                        g.decisions.push(answer);
                    }
                    if accept {
                        g.advance();
                    } else {
                        g.phase = Phase::Working;
                        g.blocker.clear();
                        g.recovering = false;
                        g.disposition = None;
                    }
                    self.goal.queued = g.phase == Phase::Working;
                    self.goal.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.separator();
    }
}
