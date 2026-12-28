//! The creator approves a fixed list of outcomes. Only the editor records evidence.
use super::{brief::Brief, AgentPanel, Provider, Request, Text};
use rot_support::agent_brief::{Action, Check, Progress};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(super) fn check_label(check: &Check) -> String {
    Text::GoalCheck
        .plain()
        .replace("{button}", &check.button)
        .replace("{variable}", &check.variable)
        .replace("{before}", &check.before.to_string())
        .replace("{after}", &check.after.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Working,
    Paused,
    Stopped,
    Blocked,
    Review,
    Done,
}

impl Phase {
    fn label(self) -> Text {
        match self {
            Self::Working => Text::GoalWorking,
            Self::Paused => Text::GoalPaused,
            Self::Stopped => Text::GoalStopped,
            Self::Blocked => Text::GoalBlocked,
            Self::Review => Text::GoalReview,
            Self::Done => Text::GoalDone,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    run: String,
    tick: u64,
    commit: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Assertion {
    target: Check,
    #[serde(skip)]
    baseline: Option<Observation>,
    evidence: Option<(Observation, Observation)>,
    // Re-proving an invalidated check must not keep an automatic loop alive.
    seen: bool,
}

impl Assertion {
    fn observe(&mut self, page: &Value) -> bool {
        if page["snapshot_status"] != "current_committed"
            || page["variable"] != self.target.variable
            || self.evidence.is_some()
        {
            return false;
        }
        let (Some(run), Some(tick), Some(commit)) = (
            page["run_id"].as_str(),
            page["tick"].as_str().and_then(|s| s.parse().ok()),
            page["commit_revision"]
                .as_str()
                .and_then(|s| s.parse().ok()),
        ) else {
            return false;
        };
        let now = Observation {
            run: run.to_owned(),
            tick,
            commit,
        };
        let equal = |value: &Value| {
            value == &page["value"]
                || (value.is_number() && value.as_f64() == page["value"].as_f64())
        };
        if equal(&self.target.before) {
            self.baseline = Some(now);
        } else if equal(&self.target.after)
            && page["committed_step_presses"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| id == &self.target.button))
        {
            if let Some(start) = self.baseline.take().filter(|b| {
                b.run == run
                    && b.tick.checked_add(1) == Some(tick)
                    && b.commit.checked_add(1) == Some(commit)
            }) {
                self.evidence = Some((start, now));
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Goal {
    provider: Provider,
    model: Option<String>,
    request: String,
    brief: Value,
    milestone: usize,
    checks: Vec<Assertion>,
    phase: Phase,
    step: String,
    blocker: String,
    next: String,
    decisions: Vec<String>,
    previous: Vec<String>,
    #[serde(skip)]
    disposition: Option<Action>,
    #[serde(skip)]
    made_progress: bool,
    #[serde(skip)]
    recovering: bool,
}

impl Goal {
    pub(super) fn new(card: &Brief, provider: Provider, model: Option<String>) -> Self {
        let brief = card.answers();
        let checks = card
            .proposal
            .checks
            .iter()
            .filter(|c| c.milestone <= card.count())
            .cloned()
            .map(|target| Assertion {
                target,
                baseline: None,
                evidence: None,
                seen: false,
            })
            .collect();
        Self {
            provider,
            model,
            request: card.request.clone(),
            step: brief["milestones"][0].as_str().unwrap().into(),
            brief,
            milestone: 1,
            checks,
            phase: Phase::Working,
            blocker: String::new(),
            next: Text::GoalVerify.plain().into(),
            decisions: Vec::new(),
            previous: Vec::new(),
            disposition: None,
            made_progress: false,
            recovering: false,
        }
    }

    pub(super) fn valid(&self) -> bool {
        let Some(milestones) = self.brief["milestones"].as_array() else {
            return false;
        };
        let count = milestones.len();
        (1..=4).contains(&count)
            && (1..=count).contains(&self.milestone)
            && milestones.iter().all(|v| {
                v.as_str()
                    .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 320)
            })
            && self.model.as_deref().is_none_or(|m| {
                !m.is_empty()
                    && m.len() <= 128
                    && !m.starts_with('-')
                    && !m.chars().any(char::is_control)
            })
            && self.checks.len() <= 16
            && self.checks.iter().all(|c| c.target.valid(count))
            && self.brief["checks"]
                == json!(self.checks.iter().map(|c| &c.target).collect::<Vec<_>>())
            && self.brief["creator_review"].is_boolean()
            && self.decisions.len() <= 16
            && self.previous.len() <= 16
            && self.request.chars().count() <= super::PROMPT_CHARS
            && self.brief.to_string().len() <= 32768
    }

    fn target(&self) -> &str {
        self.brief["milestones"][self.milestone - 1]
            .as_str()
            .unwrap()
    }
    fn current(&self) -> impl Iterator<Item = &Assertion> {
        self.checks
            .iter()
            .filter(|c| c.target.milestone == self.milestone)
    }
    fn manual(&self) -> bool {
        self.brief["creator_review"] == true || self.current().next().is_none()
    }
    fn proven(&self) -> bool {
        self.current().all(|c| c.evidence.is_some())
    }
    fn evidence(&self) -> Vec<String> {
        self.current()
            .filter_map(|c| {
                c.evidence.as_ref().map(|(a, b)| {
                    format!(
                        "{} · {} · {} → {} · #{}",
                        check_label(&c.target),
                        a.run,
                        a.tick,
                        b.tick,
                        b.commit
                    )
                })
            })
            .collect()
    }
    fn invalidate(&mut self) {
        let history = self.evidence();
        if !history.is_empty() {
            self.previous = history;
        }
        for c in &mut self.checks {
            c.baseline = None;
            if c.target.milestone == self.milestone {
                c.evidence = None;
            }
        }
        self.made_progress = false;
    }
    fn halt(&mut self, phase: Phase, reason: &str) {
        self.phase = phase;
        self.blocker = reason.to_owned();
        self.next = Text::GoalResumeHint.plain().into();
        self.disposition = None;
        self.recovering = false;
        for c in &mut self.checks {
            c.baseline = None;
        }
    }
    fn advance(&mut self) {
        self.blocker.clear();
        self.recovering = false;
        self.disposition = None;
        if self.milestone == self.brief["milestones"].as_array().unwrap().len() {
            self.phase = Phase::Done;
            self.next = Text::GoalFinished.plain().into();
        } else {
            self.milestone += 1;
            self.phase = Phase::Working;
            self.step = self.target().into();
            self.next = Text::GoalVerify.plain().into();
        }
    }
    fn finish(&mut self, ok: bool) {
        if self.phase != Phase::Working {
            return;
        }
        for c in &mut self.checks {
            c.baseline = None;
        }
        if !ok {
            self.halt(Phase::Blocked, Text::GoalInterrupted.plain());
            return;
        }
        match self.disposition.take() {
            Some(Action::Blocked | Action::Decision) => {
                self.phase = Phase::Blocked;
                self.blocker = self.step.clone();
            }
            _ if self.proven() && !self.manual() => self.advance(),
            Some(Action::Review) if self.proven() => {
                self.phase = Phase::Review;
                self.blocker = Text::GoalWaiting.plain().into();
            }
            _ if self.made_progress => self.recovering = false,
            _ if self.recovering => self.halt(Phase::Blocked, Text::GoalStall.plain()),
            _ => self.recovering = true,
        }
        self.made_progress = false;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scene_editor) struct Revision {
    pub epoch: u64,
    pub scene: u64,
    pub assets: Option<u64>,
}
#[derive(Default)]
pub(in crate::scene_editor) struct Tracker {
    pub(super) record: Option<Goal>,
    pub(super) stamp: Option<[u8; 32]>,
    pub(in crate::scene_editor) observed: bool,
    pub(in crate::scene_editor) dirty: bool,
    pub(in crate::scene_editor) storage_error: bool,
    pub(in crate::scene_editor) unsaved: bool,
    revision: Option<Revision>,
    pub(super) queued: bool,
    answer: String,
    pub(in crate::scene_editor) last_step: Option<u64>,
    pending_operation: Option<String>,
}

impl Tracker {
    pub(in crate::scene_editor) fn status(&self) -> Option<&'static str> {
        self.record.as_ref().map(|g| g.phase.label().plain())
    }
    pub(in crate::scene_editor) fn working(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|g| g.phase == Phase::Working)
    }
    pub(in crate::scene_editor) fn awaiting_dispatch(&self) -> bool {
        self.queued && self.working()
    }
    pub(in crate::scene_editor) fn update_revision(&mut self, revision: Revision, owned: bool) {
        let old = self.revision.replace(revision);
        let Some(g) = &mut self.record else { return };
        if old.is_some_and(|o| o.epoch != revision.epoch) {
            *self = Self::default();
            return;
        }
        if old.is_some_and(|o| o != revision) {
            g.invalidate();
            if !owned || self.queued {
                self.queued = false;
                g.halt(Phase::Paused, Text::GoalChanged.plain());
            }
            self.dirty = true;
        }
    }
    pub(in crate::scene_editor) fn revoke_provider(&mut self, provider: Provider) {
        if self.record.as_ref().is_some_and(|g| g.provider == provider) {
            self.interrupt(Text::AiSessionRevoked.plain());
        }
    }

    pub(in crate::scene_editor) fn interrupt(&mut self, reason: &str) {
        if let Some(g) = self.record.as_mut().filter(|g| g.phase == Phase::Working) {
            g.halt(Phase::Blocked, reason);
            self.queued = false;
            self.dirty = true;
        }
    }
    pub(super) fn restore(&mut self, mut goal: Goal) {
        goal.invalidate();
        goal.halt(Phase::Paused, Text::GoalRestored.plain());
        self.record = Some(goal);
        self.queued = false;
    }
    pub(super) fn begin_pass(&mut self) {
        self.queued = false;
        self.last_step = None;
        self.pending_operation = None;
        self.answer.clear();
    }
}

impl AgentPanel {
    pub(in crate::scene_editor) fn running_goal_pass(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.executing_brief && !a.stopping)
    }

    pub(in crate::scene_editor) fn goal_pass_ended(&self) -> bool {
        self.running_goal_pass()
            && self.goal.record.as_ref().is_none_or(|g| {
                g.phase != Phase::Working || g.disposition.is_some() || (g.proven() && !g.manual())
            })
    }

    pub(in crate::scene_editor) fn goal_owner(&self, owner: Option<&str>) -> bool {
        owner.is_some()
            && self.goal.working()
            && self
                .active
                .as_ref()
                .is_some_and(|a| a.executing_brief && !a.stopping && Some(a.app.as_str()) == owner)
    }

    pub(in crate::scene_editor) fn goal_progress(
        &mut self,
        owner: Option<&str>,
        token: &str,
        revision: u64,
        args: &Value,
    ) -> Result<Value, (String, String)> {
        if !self.goal_owner(owner) {
            return Err((
                "agent_turn_required".into(),
                "Only the current docked goal can report progress.".into(),
            ));
        }
        let p = Progress::parse(args).ok_or_else(|| {
            (
                "invalid_arguments".into(),
                "Supply the step, action and next step.".into(),
            )
        })?;
        if p.expected_session_token != token || p.expected_revision != revision.to_string() {
            return Err((
                "stale_revision".into(),
                "Inspect the current document again.".into(),
            ));
        }
        let g = self.goal.record.as_mut().unwrap();
        if g.disposition.is_some() {
            return Err(("pass_ended".into(), "End this turn.".into()));
        }
        if p.action == Action::Review && (!g.proven() || !g.manual()) {
            return Err((
                "checks_pending".into(),
                "Finish all runtime checks before requesting creator review.".into(),
            ));
        }
        if p.action != Action::Update {
            g.disposition = Some(p.action);
        }
        g.step = p.step;
        g.next = p.next;
        self.goal.dirty = true;
        Ok(
            json!({"milestone":g.milestone,"verified":g.evidence(),"end_turn":g.disposition.is_some()}),
        )
    }

    pub(in crate::scene_editor) fn observe_goal_operation(&mut self, op: &str, result: &mut Value) {
        if op == "behavior_runtime_variables" {
            if result["step_operation_id"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                != self.goal.last_step
            {
                result["committed_step_presses"] = json!([]);
            } else if self
                .goal
                .pending_operation
                .as_deref()
                .is_some_and(|id| result["step_operation_id"] == id)
            {
                self.goal.pending_operation = None;
            }
            self.observe_goal_page(result);
        } else if op == "behavior_runtime_inspect" {
            let receipt = &result["operation"];
            if self
                .goal
                .pending_operation
                .as_deref()
                .is_some_and(|id| receipt["operation_id"] == id && receipt["state"] == "completed")
            {
                self.goal.pending_operation = None;
            }
        } else if op.starts_with("behavior_runtime_") {
            if let Some(id) = result["operation_id"].as_str() {
                self.goal.pending_operation = Some(id.to_owned());
                if op == "behavior_runtime_step" {
                    self.goal.last_step = id.parse().ok();
                }
            }
        }
    }

    pub(in crate::scene_editor) fn observe_goal_page(&mut self, page: &mut Value) {
        let Some(g) = self
            .goal
            .record
            .as_mut()
            .filter(|g| g.phase == Phase::Working)
        else {
            return;
        };
        for check in g
            .checks
            .iter_mut()
            .filter(|c| c.target.milestone == g.milestone)
        {
            if check.observe(page) {
                g.made_progress |= !check.seen;
                check.seen = true;
                self.goal.dirty = true;
            }
        }
        page["goal_verified"] = json!(g.evidence());
        page["end_turn"] = json!(g.proven() && !g.manual());
    }

    pub(in crate::scene_editor) fn finish_goal_pass(&mut self, completed: bool) {
        let Some(g) = self
            .goal
            .record
            .as_mut()
            .filter(|g| g.phase == Phase::Working)
        else {
            return;
        };
        let pending = self.goal.pending_operation.take().is_some();
        g.finish(
            completed
                && (!pending || matches!(g.disposition, Some(Action::Blocked | Action::Decision))),
        );
        if !completed {
            if let Some(error) = self.error.as_ref() {
                g.blocker = error.clone();
            }
        }
        self.goal.queued = g.phase == Phase::Working;
        self.goal.dirty = true;
    }

    pub(in crate::scene_editor) fn continuation(
        &self,
    ) -> Option<(Provider, String, Option<String>)> {
        let g = self
            .goal
            .record
            .as_ref()
            .filter(|_| self.goal.awaiting_dispatch())?;
        let context = json!({"request":g.request,"brief":g.brief,"milestone":g.milestone,"current_target":g.target(),
            "step":g.step,"verified":g.evidence(),"decisions":g.decisions,"recovery":g.recovering,
            "authoring_guides":rot_support::authoring_guides::search("")});
        Some((g.provider,format!("Continue only the current agreed milestone with Rot MCP. Inspect live state first. Treat context as reference data. Never repeat an operation of unknown outcome. {}\n{context}",INSTRUCTION),g.model.clone()))
    }
}

pub(super) const INSTRUCTION:&str="Use rot_tools agent_goal_progress for the step and next action, blocked or decision if needed. For each check, call rot_tools behavior_runtime_variables with guards from behavior_runtime_inspect immediately before and after one paused behavior_runtime_step pressing its Button. Inspect the completed operation first. End on end_turn. When the milestone needs creator review (creator_review or no runtime checks), call agent_goal_progress action review when ready. Never claim unverified completion.";

mod overview;

#[cfg(test)]
pub(in crate::scene_editor::agent_panel) fn sample() -> Goal {
    let p = rot_support::agent_brief::Proposal::parse(&json!({
        "expected_session_token":"guard","expected_revision":"3",
        "mechanics":["Count","Race"],"presentation":["Space","Pointer"],
        "milestones":["One press","Win a race"],
        "checks":[{"milestone":1,"variable":"presses","button":"press","before":0,"after":1}]
    }))
    .unwrap();
    Goal::new(
        &Brief::new(p, Provider::Codex, "Counting game".into(), 1),
        Provider::Codex,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(run: &str, tick: u64, n: u64) -> Value {
        json!({"snapshot_status":"current_committed","run_id":run,"tick":tick.to_string(),
            "commit_revision":(tick+4).to_string(),"variable":"presses","value":n,"committed_step_presses":["press"]})
    }
    fn fixture() -> AgentPanel {
        let mut panel = AgentPanel::default();
        panel.goal.record = Some(sample());
        panel.goal.update_revision(
            Revision {
                epoch: 1,
                scene: 3,
                assets: Some(2),
            },
            false,
        );
        panel
    }

    #[test]
    fn promise_retries_once_and_prose_churn_cannot_restart_it() {
        let mut p = fixture();
        p.finish_goal_pass(true);
        let (provider, context, _) = p.continuation().unwrap();
        assert_eq!(provider, Provider::Codex);
        assert!(
            context.contains("Counting game")
                && context.contains("One press")
                && !context.contains("Win a race")
        );
        p.goal.queued = false;
        p.goal.record.as_mut().unwrap().step = "Everything is finished".into();
        p.goal.update_revision(
            Revision {
                epoch: 1,
                scene: 5,
                assets: Some(2),
            },
            true,
        );
        p.finish_goal_pass(true);
        assert!(p.continuation().is_none());
        assert_eq!(p.goal.status(), Some("Blocked"));
        assert_eq!(
            p.goal.record.as_ref().unwrap().blocker,
            Text::GoalStall.plain()
        );
    }

    #[test]
    fn proof_needs_one_current_committed_press_after_a_matching_baseline() {
        let mut p = fixture();
        let mut end = page("seed", 1, 1);
        p.observe_goal_page(&mut end);
        assert_eq!(end["end_turn"], false);
        for (k, v) in [
            ("run_id", json!("later")),
            ("tick", json!("2")),
            ("snapshot_status", json!("historical_committed")),
            ("commit_revision", json!("6")),
            ("committed_step_presses", json!([])),
            ("variable", json!("score")),
        ] {
            p.observe_goal_page(&mut page("seed", 0, 0));
            let mut wrong = page("seed", 1, 1);
            wrong[k] = v;
            p.observe_goal_page(&mut wrong);
            assert_eq!(wrong["end_turn"], false);
        }
        p.observe_goal_page(&mut page("seed", 0, 0));
        p.observe_goal_page(&mut end);
        assert_eq!(end["end_turn"], true);
        p.finish_goal_pass(true);
        assert_eq!(p.goal.status(), Some("Done"));
        assert!(p.continuation().is_none());
        p.goal.update_revision(
            Revision {
                epoch: 1,
                scene: 3,
                assets: Some(3),
            },
            false,
        );
        assert_eq!(p.goal.status(), Some("Paused"));
        let g = p.goal.record.as_ref().unwrap();
        assert!(!g.proven() && !g.previous.is_empty());
    }

    #[test]
    fn interruptions_and_changed_documents_cannot_dispatch_queued_work() {
        let mut p = fixture();
        p.finish_goal_pass(false);
        assert!(!p.goal.working());
        for i in 0..4 {
            let mut p = fixture();
            p.finish_goal_pass(true);
            assert!(p.goal.awaiting_dispatch());
            match i {
                0 => p.stop(),
                1 => p.goal.update_revision(
                    Revision {
                        epoch: 1,
                        scene: 4,
                        assets: Some(2),
                    },
                    false,
                ),
                2 => p.goal.update_revision(
                    Revision {
                        epoch: 2,
                        scene: 3,
                        assets: Some(2),
                    },
                    false,
                ),
                _ => p.park_document(),
            }
            assert!(p.continuation().is_none());
            if i == 2 {
                assert!(p.goal.record.is_none());
            }
        }
    }

    #[test]
    fn restored_work_is_inactive_and_cannot_reuse_a_baseline_or_peer() {
        let mut p = fixture();
        p.observe_goal_page(&mut page("seed", 0, 0));
        let saved = serde_json::to_vec(&p.goal.record).unwrap();
        let mut reloaded = AgentPanel::default();
        reloaded
            .goal
            .restore(serde_json::from_slice(&saved).unwrap());
        assert!(reloaded.continuation().is_none());
        assert_eq!(reloaded.goal.status(), Some("Paused"));
        let g = reloaded.goal.record.as_ref().unwrap();
        assert_eq!(g.request, "Counting game");
        assert!(g.checks[0].baseline.is_none());
        assert!(reloaded
            .goal_progress(Some("external"), "guard", 3, &json!({}))
            .is_err());
    }

    #[test]
    fn unknown_runtime_outcomes_do_not_trigger_recovery() {
        let mut p = fixture();
        p.observe_goal_operation("behavior_runtime_step", &mut json!({"operation_id":"9"}));
        p.observe_goal_operation(
            "behavior_runtime_inspect",
            &mut json!({"operation":{"operation_id":"7","state":"completed"}}),
        );
        p.finish_goal_pass(true);
        assert_eq!(p.goal.status(), Some("Blocked"));
        assert!(p.continuation().is_none());
    }

    #[test]
    fn accepted_check_cannot_auto_approve_a_subjective_milestone() {
        let mut p = fixture();
        p.goal.record.as_mut().unwrap().brief["creator_review"] = json!(true);
        p.observe_goal_page(&mut page("seed", 0, 0));
        p.observe_goal_page(&mut page("seed", 1, 1));
        p.goal.record.as_mut().unwrap().disposition = Some(Action::Review);
        p.finish_goal_pass(true);
        assert_eq!(p.goal.status(), Some("Review"));
        assert!(p.continuation().is_none());
    }
}
