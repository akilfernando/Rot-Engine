//! Authored states for a scriptless controller on a Nav Agent.

use crate::{
    component_scene::{Component, ComponentInstance},
    validate_id, validate_name, SceneError,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_STATES: usize = 256;
pub const MAX_TRANSITIONS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AiController {
    #[serde(skip_serializing_if = "entry_is_default")]
    pub entry: String,
    #[serde(skip_serializing_if = "states_are_default")]
    pub states: Vec<AiState>,
}

impl Default for AiController {
    fn default() -> Self {
        Self {
            entry: "idle".into(),
            states: vec![AiState {
                id: "idle".into(),
                name: "Idle".into(),
                action: AiAction::Wait,
                transitions: Vec::new(),
            }],
        }
    }
}

fn entry_is_default(id: &str) -> bool {
    id == "idle"
}

fn states_are_default(states: &[AiState]) -> bool {
    matches!(states, [AiState { id, name, action: AiAction::Wait, transitions }]
        if id == "idle" && name == "Idle" && transitions.is_empty())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiState {
    pub id: String,
    pub name: String,
    pub action: AiAction,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<AiTransition>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AiAction {
    #[default]
    Wait,
    MoveTo {
        tag: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiTransition {
    pub target: String,
    pub condition: AiCondition,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AiCondition {
    Arrived,
    Unreachable,
    After { seconds: f64 },
    TargetWithin { tag: String, distance: f64 },
    TargetOutside { tag: String, distance: f64 },
}

impl AiController {
    pub fn validate(&self) -> Result<(), SceneError> {
        let invalid =
            |reason: &str| SceneError::Invalid(format!("Invalid AI Controller. {reason}"));
        if !(1..=MAX_STATES).contains(&self.states.len()) {
            return Err(invalid(&format!("Use 1 to {MAX_STATES} states.")));
        }
        let mut ids = HashSet::with_capacity(self.states.len());
        let mut transitions = 0;
        for state in &self.states {
            validate_id(&state.id)?;
            validate_name(Some(&state.name))?;
            if !ids.insert(state.id.as_str()) {
                return Err(invalid(&format!("State ID {} is repeated.", state.id)));
            }
            transitions += state.transitions.len();
            if transitions > MAX_TRANSITIONS {
                return Err(invalid(&format!(
                    "Use at most {MAX_TRANSITIONS} transitions."
                )));
            }
        }
        if !ids.contains(self.entry.as_str()) {
            return Err(invalid("Choose an existing entry state."));
        }
        for state in &self.states {
            if let AiAction::MoveTo { tag } = &state.action {
                validate_name(Some(tag))?;
            }
            for transition in &state.transitions {
                if !ids.contains(transition.target.as_str()) {
                    return Err(invalid(&format!(
                        "Transition target {} is missing.",
                        transition.target
                    )));
                }
                let threshold = match &transition.condition {
                    AiCondition::Arrived | AiCondition::Unreachable => continue,
                    AiCondition::After { seconds } => *seconds,
                    AiCondition::TargetWithin { tag, distance }
                    | AiCondition::TargetOutside { tag, distance } => {
                        validate_name(Some(tag))?;
                        *distance
                    }
                };
                if !threshold.is_finite() || threshold < 0.0 {
                    return Err(invalid(
                        "Distances and times must be finite and nonnegative.",
                    ));
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn validate_owner(
    object: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut controllers = components.iter().filter_map(|part| match &part.kind {
        Component::AiController(controller) => Some(controller),
        _ => None,
    });
    let Some(controller) = controllers.next() else {
        return Ok(());
    };
    if controllers.next().is_some()
        || !components
            .iter()
            .any(|part| matches!(part.kind, Component::NavAgent(_)))
    {
        return Err(SceneError::Invalid(format!(
            "Object {object} needs one Nav Agent and a single AI Controller."
        )));
    }
    controller.validate()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_graph_and_companion() {
        let mut controller = AiController::default();
        assert_eq!(
            serde_json::to_value(&controller).unwrap(),
            serde_json::json!({})
        );
        assert_eq!(
            serde_json::from_str::<AiController>("{}").unwrap(),
            controller
        );

        let component = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let ai = component("controller", Component::AiController(controller.clone()));
        assert!(validate_owner("guard", std::slice::from_ref(&ai)).is_err());
        let nav = component("agent", Component::NavAgent(Default::default()));
        assert!(validate_owner("guard", &[ai.clone(), nav.clone()]).is_ok());
        assert!(validate_owner("guard", &[ai.clone(), nav, ai]).is_err());

        controller.states[0].transitions.push(AiTransition {
            condition: AiCondition::After { seconds: 0.0 },
            target: "missing".into(),
        });
        assert!(controller.validate().is_err());
        controller.states[0].transitions[0].target = "idle".into();
        assert!(controller.validate().is_ok());
        for seconds in [-1.0, f64::NAN, f64::INFINITY] {
            controller.states[0].transitions[0].condition = AiCondition::After { seconds };
            assert!(controller.validate().is_err());
        }
        controller.states[0].transitions.clear();
        controller.states.push(controller.states[0].clone());
        assert!(controller.validate().is_err());
    }
}
