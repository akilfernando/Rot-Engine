//! The docked agent proposes choices. Only the editor submits the creator's answers.
use serde::Deserialize;

pub const PROGRESS: &str = "agent_goal_progress";
pub const REQUEST: &str = "agent_brief_request";
pub const MAX_CHOICES: usize = 4;
pub const MAX_CHARS: usize = 320;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub expected_session_token: String,
    pub expected_revision: String,
    pub mechanics: Vec<String>,
    pub presentation: Vec<String>,
    pub milestones: Vec<String>,
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub creator_review: bool,
}

impl Proposal {
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let card = Self::deserialize(value).ok()?;
        if !(1..=256).contains(&card.expected_session_token.len())
            || card.expected_revision.parse::<u64>().ok()?.to_string() != card.expected_revision
        {
            return None;
        }
        for choices in [&card.mechanics, &card.presentation, &card.milestones] {
            if !(2..=MAX_CHOICES).contains(&choices.len()) {
                return None;
            }
            for (i, text) in choices.iter().enumerate() {
                if text.trim().is_empty()
                    || text.chars().count() > MAX_CHARS
                    || text.chars().any(char::is_control)
                    || choices[..i].iter().any(|other| other.trim() == text.trim())
                {
                    return None;
                }
            }
        }
        if card.checks.len() > 16
            || card
                .checks
                .iter()
                .enumerate()
                .any(|(i, c)| !c.valid(card.milestones.len()) || card.checks[..i].contains(c))
        {
            return None;
        }
        Some(card)
    }
}

/// A creator-visible assertion about one committed Button step.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub milestone: usize,
    pub variable: String,
    pub button: String,
    pub before: serde_json::Value,
    pub after: serde_json::Value,
}

impl Check {
    pub fn valid(&self, count: usize) -> bool {
        let short =
            |s: &str| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        (1..=count).contains(&self.milestone)
            && short(&self.variable)
            && short(&self.button)
            && self.before != self.after
            && match (&self.before, &self.after) {
                (serde_json::Value::String(a), serde_json::Value::String(b)) => {
                    a.len() <= 128
                        && b.len() <= 128
                        && !a.chars().chain(b.chars()).any(char::is_control)
                }
                (a, b) if a.is_boolean() && b.is_boolean() => true,
                (a, b) if a.is_number() && b.is_number() => a.as_f64() != b.as_f64(),
                _ => false,
            }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Update,
    Blocked,
    Decision,
    Review,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub expected_session_token: String,
    pub expected_revision: String,
    pub action: Action,
    pub step: String,
    pub next: String,
}

impl Progress {
    pub fn parse(value: &serde_json::Value) -> Option<Self> {
        let p = Self::deserialize(value).ok()?;
        ((1..=256).contains(&p.expected_session_token.len())
            && p.expected_revision.parse::<u64>().ok()?.to_string() == p.expected_revision
            && [&p.step, &p.next].iter().all(|s| {
                !s.trim().is_empty()
                    && s.chars().count() <= MAX_CHARS
                    && !s.chars().any(char::is_control)
            }))
        .then_some(p)
    }
}
