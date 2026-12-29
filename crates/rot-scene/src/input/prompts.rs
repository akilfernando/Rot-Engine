//! What a game calls a control when it asks the player to use it, such as
//! "Space" or "South", and the project's choice of names for pad buttons.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BindingSource, GamepadAxis, GamepadButton, InputDevice, SessionBindings};

/// Looks up a project string by Localization Key.
pub type Strings<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The names prompts use for a gamepad's buttons, triggers and stick clicks.
/// They go by position, so South is the lowest face button in every set.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadLabels {
    #[default]
    Neutral,
    Xbox,
    #[serde(rename = "playstation")]
    PlayStation,
    Nintendo,
}

impl GamepadLabels {
    pub const ALL: [Self; 4] = [Self::Neutral, Self::Xbox, Self::PlayStation, Self::Nintendo];

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The Xbox, PlayStation and Nintendo names, in that order.
    fn pick(self, neutral: &'static str, names: [&'static str; 3]) -> &'static str {
        match self {
            Self::Neutral => neutral,
            Self::Xbox => names[0],
            Self::PlayStation => names[1],
            Self::Nintendo => names[2],
        }
    }

    pub fn button(self, button: GamepadButton) -> &'static str {
        use GamepadButton::*;
        let neutral = button.label();
        self.pick(
            neutral,
            match button {
                South => ["A", "Cross", "B"],
                East => ["B", "Circle", "A"],
                West => ["X", "Square", "Y"],
                North => ["Y", "Triangle", "X"],
                LeftShoulder => ["LB", "L1", "L"],
                RightShoulder => ["RB", "R1", "R"],
                LeftStick => ["LS", "L3", neutral],
                RightStick => ["RS", "R3", neutral],
                Start => ["Menu", "Options", "Plus"],
                Select => ["View", "Create", "Minus"],
                DpadUp | DpadDown | DpadLeft | DpadRight => [neutral; 3],
            },
        )
    }

    pub fn axis(self, axis: GamepadAxis) -> &'static str {
        let neutral = axis.label();
        self.pick(
            neutral,
            match axis {
                GamepadAxis::LeftTrigger => ["LT", "L2", "ZL"],
                GamepadAxis::RightTrigger => ["RT", "R2", "ZR"],
                _ => [neutral; 3],
            },
        )
    }
}

impl BindingSource {
    /// The device this source is on.
    pub fn device(self) -> InputDevice {
        match self {
            Self::GamepadButton(_) | Self::GamepadAxis(_) | Self::GamepadStick(_) => {
                InputDevice::Gamepad
            }
            _ => InputDevice::Keyboard,
        }
    }

    /// The Localization Key a project's string table can give this
    /// source's prompt name under, such as `input.key.space`.
    pub fn prompt_key(self) -> String {
        match self {
            Self::NegativeKey(key)
            | Self::PositiveKey(key)
            | Self::UpKey(key)
            | Self::DownKey(key)
            | Self::LeftKey(key)
            | Self::RightKey(key) => Self::Key(key).prompt_key(),
            _ => format!("input.{}", self.id().replace(':', ".")),
        }
    }

    /// What a prompt calls this source: the project's own string for
    /// [`Self::prompt_key`], else its English name. Pad buttons go without
    /// the "Gamepad" that [`Self::name`] puts in front of them.
    pub fn prompt(self, labels: GamepadLabels, strings: Strings<'_>) -> String {
        if let Some(text) = strings(&self.prompt_key()).filter(|text| !text.is_empty()) {
            return text;
        }
        match self {
            Self::GamepadButton(button) => labels.button(button).into(),
            Self::GamepadAxis(axis) => labels.axis(axis).into(),
            _ => self.name(),
        }
    }
}

/// The sources that make one prompt, from an action's sources on one device:
/// the first one, or the first key of each direction when that is a key.
fn parts(sources: &[BindingSource]) -> Vec<BindingSource> {
    use BindingSource::*;
    // W/A/S/D order, as players read the keys.
    let place = |source: &BindingSource| match source {
        UpKey(_) | NegativeKey(_) => Some(0),
        LeftKey(_) | PositiveKey(_) => Some(1),
        DownKey(_) => Some(2),
        RightKey(_) => Some(3),
        _ => None,
    };
    match sources.first() {
        None => Vec::new(),
        Some(first) if place(first).is_none() => vec![*first],
        Some(_) => (0..4)
            .filter_map(|wanted| {
                sources
                    .iter()
                    .find(|source| place(source) == Some(wanted))
                    .copied()
            })
            .collect(),
    }
}

impl SessionBindings {
    /// What to call an action's control on `device`, after rebinding: its
    /// first source there, such as "Space", or for an axis on keys the first
    /// key of each direction, such as "W/A/S/D". With no source on that
    /// device it is the other device's, and `None` when it has none at all
    /// or there is no such action.
    pub fn prompt(
        &self,
        action: &str,
        device: InputDevice,
        labels: GamepadLabels,
        strings: Strings<'_>,
    ) -> Option<String> {
        // A finger has no controls of its own to name: the keyboard's stand in.
        let device = match device {
            InputDevice::Gamepad => InputDevice::Gamepad,
            InputDevice::Keyboard | InputDevice::Touch => InputDevice::Keyboard,
        };
        let (mut on, other): (Vec<_>, Vec<_>) = self
            .sources(action)?
            .into_iter()
            .partition(|source| source.device() == device);
        if on.is_empty() {
            on = other;
        }
        let names: Vec<String> = parts(&on)
            .into_iter()
            .map(|source| source.prompt(labels, strings))
            .collect();
        (!names.is_empty()).then(|| names.join("/"))
    }
}

/// Every action's prompt for one player, which a Text's `{action:jump}`
/// reads. An action with no source is not in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionPrompts {
    names: BTreeMap<String, String>,
    device: Option<InputDevice>,
}

impl ActionPrompts {
    pub fn new(
        bindings: &SessionBindings,
        device: InputDevice,
        labels: GamepadLabels,
        strings: Strings<'_>,
    ) -> Self {
        Self {
            names: bindings
                .actions()
                .keys()
                .filter_map(|id| Some((id.clone(), bindings.prompt(id, device, labels, strings)?)))
                .collect(),
            device: Some(device),
        }
    }

    /// These prompts for a Canvas no player uses, as in a stopped view.
    pub fn without_player(self) -> Self {
        Self {
            device: None,
            ..self
        }
    }

    /// The device the player uses; `None` for a Canvas no game runs.
    pub fn device(&self) -> Option<InputDevice> {
        self.device
    }

    pub fn get(&self, action: &str) -> Option<&str> {
        self.names.get(action).map(String::as_str)
    }
}

#[cfg(test)]
#[path = "prompts_tests.rs"]
mod tests;
