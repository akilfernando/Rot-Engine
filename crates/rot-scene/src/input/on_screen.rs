//! On-screen controls: sticks and buttons on the Canvas that feed Input
//! Actions, beside the keyboard, the mouse and the first gamepad.
use std::collections::BTreeMap;

use super::{ActionKind, InputSettings};

/// What an on-screen control feeds its action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnScreenValue {
    /// A held button.
    Button,
    /// How far the knob is from the middle, from -1 to 1, y up.
    Stick([f32; 2]),
}

/// Something an on-screen control did, from the window. A control says
/// nothing until it is pressed again after the host took its input away.
#[derive(Clone, Debug, PartialEq)]
pub enum OnScreenEvent {
    /// A finger or the mouse took hold of `control`, a component's ID.
    Down {
        control: String,
        action: String,
        value: OnScreenValue,
    },
    /// The knob moved.
    Move {
        control: String,
        value: [f32; 2],
    },
    Up {
        control: String,
    },
}

/// What one action gets from every control that feeds it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct OnScreenReading {
    pub(crate) held: bool,
    /// The sticks that feed it, added, each past its dead zone.
    pub(crate) stick: Option<[f32; 2]>,
}

/// The on-screen controls that are held now, by component ID.
#[derive(Clone, Debug, Default)]
pub(super) struct OnScreenControls {
    held: BTreeMap<String, (String, OnScreenValue)>,
}

impl OnScreenControls {
    /// Follow one event. Returns the action of a button that went down or
    /// up while no other on-screen button held it, and which it was.
    pub(super) fn event(&mut self, event: &OnScreenEvent) -> Option<(String, bool)> {
        match event {
            OnScreenEvent::Down {
                control,
                action,
                value,
            } => {
                let first = !self.holds(action);
                let value = finite(*value);
                self.held.insert(control.clone(), (action.clone(), value));
                (value == OnScreenValue::Button && first).then(|| (action.clone(), true))
            }
            OnScreenEvent::Move { control, value } => {
                if let Some((_, shown @ OnScreenValue::Stick(_))) = self.held.get_mut(control) {
                    *shown = finite(OnScreenValue::Stick(*value));
                }
                None
            }
            OnScreenEvent::Up { control } => {
                let (action, value) = self.held.remove(control)?;
                (value == OnScreenValue::Button && !self.holds(&action)).then_some((action, false))
            }
        }
    }

    /// Whether a button holds this action.
    pub(super) fn holds(&self, action: &str) -> bool {
        self.held
            .values()
            .any(|(id, value)| id == action && *value == OnScreenValue::Button)
    }

    pub(super) fn cancel(&mut self) {
        self.held.clear();
    }

    pub(super) fn reading(&self, action: &str, settings: InputSettings) -> OnScreenReading {
        let mut reading = OnScreenReading::default();
        for (_, value) in self.held.values().filter(|(id, _)| id == action) {
            match *value {
                OnScreenValue::Button => reading.held = true,
                OnScreenValue::Stick([x, y]) => {
                    let [x, y] = settings.normalize_stick(x, y);
                    let [before_x, before_y] = reading.stick.unwrap_or_default();
                    reading.stick = Some([before_x + x, before_y + y]);
                }
            }
        }
        reading
    }
}

fn finite(value: OnScreenValue) -> OnScreenValue {
    match value {
        OnScreenValue::Stick(place) if !place.iter().all(|v| v.is_finite()) => {
            OnScreenValue::Stick([0.0; 2])
        }
        value => value,
    }
}

/// Whether an action can be fed by a stick (true) or a button (false).
pub fn accepts(kind: &ActionKind, stick: bool) -> bool {
    matches!(kind, ActionKind::Button { .. }) != stick
}
