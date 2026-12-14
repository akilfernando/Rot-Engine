//! The docked agent proposes choices. Only the editor submits the creator's answers.
use serde::Deserialize;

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
        Some(card)
    }
}
