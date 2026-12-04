//! Control sets: named groups of actions that a script turns off and on.
//!
//! An action in a set that is off reads as at rest. When a set comes back on,
//! a button already held stays at rest until it is released, so turning a set
//! on or off never makes a press or a release a script did not see happen.
//! A change made in a tick applies from the next tick, after the tick
//! commits. Actions in no set are never affected. Every scene starts, and
//! every Reset restarts, with all sets on.
use std::collections::BTreeSet;
use std::sync::Arc;

use rot_scene::input::{ActionMap, ActionValue, ValidatedActionFrame};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ControlSets {
    off: BTreeSet<String>,
    /// Buttons that were held when their set came back on.
    waiting: BTreeSet<String>,
    /// Buttons in a set that were held in this tick's input.
    held: BTreeSet<String>,
}

/// What scripts see and change during one tick.
#[derive(Clone, Debug)]
pub(crate) struct ControlSetStage {
    names: Arc<BTreeSet<String>>,
    off: BTreeSet<String>,
}

impl ControlSetStage {
    fn check(&self, name: &str) -> Result<(), String> {
        if self.names.contains(name) {
            return Ok(());
        }
        let shown: String = name.chars().take(32).collect();
        Err(if self.names.is_empty() {
            format!("unknown control set '{shown}'; no action in this scene has a control set")
        } else {
            let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
            format!(
                "unknown control set '{shown}'; this scene has {}",
                names.join(", ")
            )
        })
    }

    pub(crate) fn enable(&mut self, name: &str) -> Result<(), String> {
        self.check(name)?;
        self.off.remove(name);
        Ok(())
    }

    pub(crate) fn disable(&mut self, name: &str) -> Result<(), String> {
        self.check(name)?;
        self.off.insert(name.to_owned());
        Ok(())
    }

    pub(crate) fn only(&mut self, name: &str) -> Result<(), String> {
        self.check(name)?;
        self.off = self
            .names
            .iter()
            .filter(|set| *set != name)
            .cloned()
            .collect();
        Ok(())
    }

    pub(crate) fn enabled(&self, name: &str) -> Result<bool, String> {
        self.check(name)?;
        Ok(!self.off.contains(name))
    }
}

pub(crate) fn set_names(actions: &ActionMap) -> BTreeSet<String> {
    actions
        .values()
        .filter_map(|action| action.set.clone())
        .collect()
}

impl ControlSets {
    /// Read this tick's input through the sets. Returns the frame scripts see.
    pub(crate) fn filter(
        &mut self,
        mut frame: ValidatedActionFrame,
        actions: &ActionMap,
    ) -> ValidatedActionFrame {
        self.held.clear();
        for (id, action) in actions {
            let Some(set) = &action.set else {
                continue;
            };
            let held = matches!(frame.get(id), Some(ActionValue::Button(state)) if state.held);
            if held {
                self.held.insert(id.clone());
            }
            if self.off.contains(set) {
                frame.set_at_rest(id);
            } else if self.waiting.contains(id) {
                frame.set_at_rest(id);
                if !held {
                    self.waiting.remove(id);
                }
            }
        }
        frame
    }

    pub(crate) fn stage(&self, actions: &ActionMap) -> ControlSetStage {
        ControlSetStage {
            names: Arc::new(set_names(actions)),
            off: self.off.clone(),
        }
    }

    /// Apply what scripts left in the stage once the tick commits.
    pub(crate) fn commit(&mut self, stage: ControlSetStage, actions: &ActionMap) {
        for (id, action) in actions {
            let Some(set) = &action.set else {
                continue;
            };
            let turned_on = self.off.contains(set) && !stage.off.contains(set);
            if turned_on && self.held.contains(id) {
                self.waiting.insert(id.clone());
            }
        }
        self.off = stage.off;
    }

    #[cfg(test)]
    pub(crate) fn is_off(&self, set: &str) -> bool {
        self.off.contains(set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::input::{ActionFrame, ButtonState};
    use serde_json::json;

    fn actions() -> ActionMap {
        serde_json::from_value(json!({
            "jump": {"set":"walk","kind":{"type":"button","keys":["space"]}},
            "confirm": {"set":"menu","kind":{"type":"button","keys":["space"]}},
            "pause": {"kind":{"type":"button","keys":["p"]}}
        }))
        .unwrap()
    }

    fn frame(space: ButtonState) -> ValidatedActionFrame {
        let value = serde_json::to_value(rot_scene::input::ActionValue::Button(space)).unwrap();
        let frame: ActionFrame =
            serde_json::from_value(json!({"jump": value, "confirm": value, "pause": value}))
                .unwrap();
        frame.validate_against(&actions()).unwrap()
    }

    fn button(frame: &ValidatedActionFrame, id: &str) -> ButtonState {
        match frame.get(id) {
            Some(ActionValue::Button(state)) => *state,
            other => panic!("{other:?}"),
        }
    }

    const DOWN: ButtonState = ButtonState {
        held: true,
        pressed: true,
        released: false,
    };
    const HELD: ButtonState = ButtonState {
        held: true,
        pressed: false,
        released: false,
    };
    const UP: ButtonState = ButtonState {
        held: false,
        pressed: false,
        released: true,
    };
    const REST: ButtonState = ButtonState {
        held: false,
        pressed: false,
        released: false,
    };

    /// One tick: filter, let a script change the stage, commit.
    fn tick(
        sets: &mut ControlSets,
        input: ButtonState,
        change: impl FnOnce(&mut ControlSetStage),
    ) -> ValidatedActionFrame {
        let seen = sets.filter(frame(input), &actions());
        let mut stage = sets.stage(&actions());
        change(&mut stage);
        sets.commit(stage, &actions());
        seen
    }

    #[test]
    fn switching_sets_mid_hold_makes_no_false_press_or_release() {
        let mut sets = ControlSets::default();
        // Start in the menu: walk off. Space goes down and is held.
        tick(&mut sets, REST, |stage| stage.only("menu").unwrap());
        let seen = tick(&mut sets, DOWN, |_| {});
        assert_eq!(button(&seen, "confirm"), DOWN);
        assert_eq!(button(&seen, "jump"), REST, "walk is off");
        // The menu closes while Space is still held: switch to walk.
        let seen = tick(&mut sets, HELD, |stage| stage.only("walk").unwrap());
        assert_eq!(
            button(&seen, "confirm"),
            HELD,
            "the change applies next tick"
        );
        let seen = tick(&mut sets, HELD, |_| {});
        assert_eq!(
            button(&seen, "confirm"),
            REST,
            "no release from turning off"
        );
        assert_eq!(button(&seen, "jump"), REST, "no press from turning on");
        assert_eq!(
            button(&seen, "pause"),
            HELD,
            "actions in no set are untouched"
        );
        // Releasing Space shows nothing for jump either.
        let seen = tick(&mut sets, UP, |_| {});
        assert_eq!(button(&seen, "jump"), REST);
        // The next real press reads normally.
        let seen = tick(&mut sets, DOWN, |_| {});
        assert_eq!(button(&seen, "jump"), DOWN);
        assert!(!sets.is_off("walk") && sets.is_off("menu"));
    }

    #[test]
    fn unknown_set_names_are_named_errors() {
        let sets = ControlSets::default();
        let mut stage = sets.stage(&actions());
        let error = stage.disable("swim").unwrap_err();
        assert!(error.contains("unknown control set 'swim'"), "{error}");
        assert!(error.contains("menu, walk"), "{error}");
        assert!(stage.enabled("walk").unwrap());
        stage.disable("walk").unwrap();
        assert!(!stage.enabled("walk").unwrap(), "seen in the same tick");
        let empty = ControlSets::default().stage(&ActionMap::new());
        assert!(empty.enabled("walk").unwrap_err().contains("no action"));
    }
}
