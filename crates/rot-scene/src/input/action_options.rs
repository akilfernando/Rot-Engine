//! Per-action timing and shaping: a Button's interaction (Hold, Tap, Double
//! Tap) and an axis's processors (invert, scale, dead zone). Both are absent
//! at their defaults, so actions without them save and hash as before.
use serde::{Deserialize, Deserializer, Serialize};

use super::{ActionDefinition, ActionKind};
use crate::SceneError;

/// The shortest and longest interaction time, in seconds.
pub const INTERACTION_SECONDS: std::ops::RangeInclusive<f32> = 0.05..=10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionKind {
    /// Triggers once the button has been held for the time.
    Hold,
    /// Triggers at a release within the time of the press.
    Tap,
    /// Triggers at a second press within the time of the first.
    DoubleTap,
}

impl InteractionKind {
    pub const ALL: [Self; 3] = [Self::Hold, Self::Tap, Self::DoubleTap];

    pub fn id(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Tap => "tap",
            Self::DoubleTap => "double_tap",
        }
    }

    /// The starting time for a new interaction of this kind.
    pub fn default_seconds(self) -> f32 {
        match self {
            Self::Hold => 0.4,
            Self::Tap => 0.2,
            Self::DoubleTap => 0.3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ActionInteraction {
    #[serde(rename = "type")]
    pub kind: InteractionKind,
    pub seconds: f32,
}

impl ActionInteraction {
    pub fn new(kind: InteractionKind) -> Self {
        Self {
            kind,
            seconds: kind.default_seconds(),
        }
    }
}

impl<'de> Deserialize<'de> for ActionInteraction {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stored {
            #[serde(rename = "type")]
            kind: InteractionKind,
            #[serde(default)]
            seconds: Option<f32>,
        }
        let stored = Stored::deserialize(deserializer)?;
        Ok(Self {
            kind: stored.kind,
            seconds: stored
                .seconds
                .unwrap_or_else(|| stored.kind.default_seconds()),
        })
    }
}

/// Shaping applied to an axis action's whole value each tick.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActionProcessors {
    /// Flip the value; for a 2D action, flip x.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub invert: bool,
    /// Flip y of a 2D action.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub invert_y: bool,
    #[serde(skip_serializing_if = "is_one")]
    pub scale: f32,
    /// Replaces the project's gamepad dead zone for this action's sticks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dead_zone: Option<f32>,
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

impl Default for ActionProcessors {
    fn default() -> Self {
        Self {
            invert: false,
            invert_y: false,
            scale: 1.0,
            dead_zone: None,
        }
    }
}

impl ActionProcessors {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The factor applied to x (or a 1D value) and to y.
    pub fn factors(&self) -> [f64; 2] {
        let sign = |flip: bool| if flip { -1.0 } else { 1.0 };
        let scale = f64::from(self.scale);
        [sign(self.invert) * scale, sign(self.invert_y) * scale]
    }
}

/// What an action's interaction reports for one tick. Not part of recorded
/// input: the runtime derives it from the recorded button states.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InteractionReading {
    pub triggered: bool,
    /// 0 to 1 while a Hold is held; 0 otherwise.
    pub progress: f32,
}

pub(super) fn validate_options(id: &str, action: &ActionDefinition) -> Result<(), SceneError> {
    let invalid = |message: String| Err(SceneError::Invalid(message));
    let kind = match action.kind {
        ActionKind::Button { .. } => "a button",
        ActionKind::Axis1d { .. } => "an axis",
        ActionKind::Axis2d { .. } => "a 2D axis",
    };
    if let Some(interaction) = action.interaction {
        if kind != "a button" {
            return invalid(format!(
                "action '{id}' is {kind}; an interaction needs a button action"
            ));
        }
        if !INTERACTION_SECONDS.contains(&interaction.seconds) {
            return invalid(format!(
                "action '{id}' interaction seconds must be from {} to {}",
                INTERACTION_SECONDS.start(),
                INTERACTION_SECONDS.end()
            ));
        }
    }
    let processors = &action.processors;
    if processors.is_default() {
        return Ok(());
    }
    if kind == "a button" {
        return invalid(format!(
            "action '{id}' is a button; processors need an axis or 2D axis action"
        ));
    }
    if processors.invert_y && kind != "a 2D axis" {
        return invalid(format!(
            "action '{id}' is an axis; invert_y needs a 2D axis action"
        ));
    }
    if !processors.scale.is_finite() {
        return invalid(format!("action '{id}' scale must be finite"));
    }
    if processors
        .dead_zone
        .is_some_and(|dead_zone| !(0.0..=1.0).contains(&dead_zone))
    {
        return invalid(format!("action '{id}' dead zone must be between 0 and 1"));
    }
    Ok(())
}
