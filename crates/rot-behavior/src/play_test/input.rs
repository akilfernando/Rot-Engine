//! The input a play test holds: which actions are pressed now, and the edges
//! the next tick tells the game.
use std::collections::BTreeMap;

use rot_scene::input::{ActionFrame, ActionKind, ActionMap, ActionValue, ButtonState};

/// What a test gave as an action's value.
pub(super) enum Given {
    Nothing,
    Number(f64),
    Pair(f64, f64),
}

#[derive(Default)]
struct Button {
    held: bool,
    pressed: bool,
    released: bool,
    /// Released again after one tick.
    tap: bool,
}

#[derive(Default)]
pub(super) struct Input {
    buttons: BTreeMap<String, Button>,
    /// Axes off their rest, and whether only for one tick.
    axes: BTreeMap<String, (ActionValue, bool)>,
}

fn kind<'a>(actions: &'a ActionMap, action: &str) -> Result<&'a ActionKind, String> {
    if let Some(definition) = actions.get(action) {
        return Ok(&definition.kind);
    }
    let names: Vec<_> = actions.keys().map(String::as_str).collect();
    Err(if names.is_empty() {
        format!("no action {action:?}: this scene has no Input Actions")
    } else {
        format!("no action {action:?}: this scene has {}", names.join(", "))
    })
}

impl Input {
    /// Hold `action` from the next tick on, or for that tick only.
    pub(super) fn press(
        &mut self,
        actions: &ActionMap,
        action: &str,
        given: Given,
        tap: bool,
    ) -> Result<(), String> {
        let value = match (kind(actions, action)?, given) {
            (ActionKind::Button { .. }, Given::Nothing) => {
                let button = self.buttons.entry(action.to_owned()).or_default();
                if tap && button.held {
                    return Err(format!(
                        "action {action:?} is already pressed; release it before a tap"
                    ));
                }
                button.pressed |= !button.held;
                button.held = true;
                button.tap = tap;
                return Ok(());
            }
            (ActionKind::Button { .. }, _) => {
                return Err(format!("action {action:?} is a button and takes no value"))
            }
            (ActionKind::Axis1d { .. }, Given::Nothing) => ActionValue::Axis1d { value: 1.0 },
            (ActionKind::Axis1d { .. }, Given::Number(value)) => ActionValue::Axis1d { value },
            (ActionKind::Axis1d { .. }, Given::Pair(..)) => {
                return Err(format!("action {action:?} takes one number"))
            }
            (ActionKind::Axis2d { .. }, Given::Pair(x, y)) => ActionValue::Axis2d { x, y },
            (ActionKind::Axis2d { .. }, _) => {
                return Err(format!("action {action:?} takes a value such as {{1, 0}}"))
            }
        };
        ActionFrame(BTreeMap::from([(action.to_owned(), value.clone())]))
            .validate_only_against(actions)
            .map_err(|error| error.to_string())?;
        self.axes.insert(action.to_owned(), (value, tap));
        Ok(())
    }

    /// Let go of `action`; nothing happens when it is not pressed.
    pub(super) fn release(&mut self, actions: &ActionMap, action: &str) -> Result<(), String> {
        kind(actions, action)?;
        self.axes.remove(action);
        if let Some(button) = self.buttons.get_mut(action) {
            button.released |= button.held;
            button.held = false;
            button.tap = false;
        }
        Ok(())
    }

    /// The input of the next tick.
    pub(super) fn next_frame(&mut self) -> ActionFrame {
        let mut frame = BTreeMap::new();
        for (action, button) in &mut self.buttons {
            let state = ButtonState {
                held: button.held,
                pressed: button.pressed,
                released: button.released,
            };
            frame.insert(action.clone(), ActionValue::Button(state));
            let ends = std::mem::take(&mut button.tap);
            button.held &= !ends;
            button.pressed = false;
            button.released = ends;
        }
        self.buttons
            .retain(|_, button| button.held || button.released);
        for (action, (value, _)) in &self.axes {
            frame.insert(action.clone(), value.clone());
        }
        self.axes.retain(|_, (_, tap)| !*tap);
        ActionFrame(frame)
    }
}
