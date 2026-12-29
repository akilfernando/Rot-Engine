//! Bounded authored logical-key actions and pure, per-admission runtime input.
//!
//! This module has no UI, clock, thread or render-scene state. Hosts decide
//! whether an event belongs to gameplay and when a tick admits a snapshot.

mod action_options;
pub use action_options::*;
mod gamepad;
pub use gamepad::*;
mod pads;
pub use pads::*;
mod commands;
pub use commands::*;
mod device;
pub use device::*;
mod prompts;
pub use prompts::*;
mod rebinding;
pub use rebinding::*;
mod project_actions;
pub use project_actions::*;
mod touch;
pub use touch::*;
mod on_screen;
pub use on_screen::*;
#[cfg(test)]
mod action_options_tests;
#[cfg(test)]
mod axis2d_tests;
#[cfg(test)]
mod commands_tests;
#[cfg(test)]
mod control_set_tests;
#[cfg(test)]
mod device_tests;
#[cfg(test)]
mod on_screen_tests;
#[cfg(test)]
mod pads_tests;
#[cfg(test)]
mod raw_keys_tests;
#[cfg(test)]
mod touch_tests;

use std::collections::{BTreeMap, BTreeSet};

use serde::de::{Error, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{validate_id, validate_name, SceneError};

pub const MAX_ACTIONS: usize = 256;
pub const MAX_KEYS_PER_ACTION: usize = 16;

/// Authored definitions in stable ID order. Validate at every ingestion boundary.
pub type ActionMap = BTreeMap<String, ActionDefinition>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDefinition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The control set this action belongs to. A script can turn a set off
    /// and on; actions in no set are always on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    pub kind: ActionKind,
    /// Button only: Hold, Tap or Double Tap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction: Option<ActionInteraction>,
    /// Axis and 2D Axis only: invert, scale and a dead zone.
    #[serde(default, skip_serializing_if = "ActionProcessors::is_default")]
    pub processors: ActionProcessors,
}

/// Keep persisted identity hashes stable for a Left Mouse binding saved before
/// the button list was introduced. Normal serialization always writes the list.
pub fn action_identity_wire(definition: &ActionDefinition) -> impl Serialize + '_ {
    ActionIdentity(definition)
}

struct ActionIdentity<'a>(&'a ActionDefinition);

impl Serialize for ActionIdentity<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let ActionKind::Button {
            keys,
            mouse_buttons,
            gamepad_buttons,
        } = &self.0.kind
        else {
            return self.0.serialize(serializer);
        };
        if mouse_buttons.as_slice() != [MouseButton::Left]
            || !gamepad_buttons.is_empty()
            || self.0.interaction.is_some()
            || !self.0.processors.is_default()
        {
            return self.0.serialize(serializer);
        }
        #[derive(Serialize)]
        struct LegacyButton<'a> {
            #[serde(rename = "type")]
            kind: &'static str,
            keys: &'a [InputKey],
            primary_mouse: bool,
        }
        #[derive(Serialize)]
        struct LegacyDefinition<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            label: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            set: Option<&'a str>,
            kind: LegacyButton<'a>,
        }
        LegacyDefinition {
            label: self.0.label.as_deref(),
            set: self.0.set.as_deref(),
            kind: LegacyButton {
                kind: "button",
                keys,
                primary_mouse: true,
            },
        }
        .serialize(serializer)
    }
}

pub fn action_map_identity_wire(actions: &ActionMap) -> impl Serialize + '_ {
    struct Map<'a>(&'a ActionMap);
    impl Serialize for Map<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(self.0.len()))?;
            for (id, definition) in self.0 {
                map.serialize_entry(id, &action_identity_wire(definition))?;
            }
            map.end()
        }
    }
    Map(actions)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseAxis {
    X,
    Y,
    Scroll,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", from = "StoredActionKind")]
pub enum ActionKind {
    Button {
        keys: Vec<InputKey>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        mouse_buttons: Vec<MouseButton>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        gamepad_buttons: Vec<GamepadButton>,
    },
    Axis1d {
        negative: Vec<InputKey>,
        positive: Vec<InputKey>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mouse: Option<MouseAxis>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gamepad: Option<GamepadAxis>,
        #[serde(skip_serializing_if = "is_default_sensitivity")]
        sensitivity: f32,
    },
    /// A direction read as `x, y`, with x to the right and y up. Keys and a
    /// stick give a vector no longer than 1; mouse motion adds a distance.
    Axis2d {
        up: Vec<InputKey>,
        down: Vec<InputKey>,
        left: Vec<InputKey>,
        right: Vec<InputKey>,
        #[serde(skip_serializing_if = "Option::is_none")]
        stick: Option<GamepadStick>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        mouse: bool,
        #[serde(skip_serializing_if = "is_default_sensitivity")]
        sensitivity: f32,
    },
}

const fn default_sensitivity() -> f32 {
    1.0
}
fn is_default_sensitivity(value: &f32) -> bool {
    *value == default_sensitivity()
}

/// Combine one tick of 2D sources: the held direction keys (a diagonal is
/// as long as a straight push), a stick after its circular dead zone, and
/// mouse motion. Keys and the stick together never exceed length 1.
fn axis2d_value(
    keys: [f64; 2],
    stick: Option<[f32; 2]>,
    mouse: Option<[f64; 2]>,
    sensitivity: f32,
) -> [f64; 2] {
    let clamp = |v: [f64; 2]| {
        let length = v[0].hypot(v[1]);
        if length > 1.0 {
            [v[0] / length, v[1] / length]
        } else {
            v
        }
    };
    let mut value = clamp(keys);
    if let Some([x, y]) = stick {
        value = clamp([value[0] + f64::from(x), value[1] + f64::from(y)]);
    }
    if let Some([x, y]) = mouse {
        let scale = f64::from(sensitivity);
        value = [value[0] + x * scale, value[1] - y * scale];
    }
    value
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum StoredActionKind {
    Button {
        keys: Vec<InputKey>,
        #[serde(default)]
        mouse_buttons: Vec<MouseButton>,
        #[serde(default)]
        gamepad_buttons: Vec<GamepadButton>,
        #[serde(default)]
        primary_mouse: bool,
    },
    Axis1d {
        negative: Vec<InputKey>,
        positive: Vec<InputKey>,
        #[serde(default)]
        mouse: Option<MouseAxis>,
        #[serde(default)]
        gamepad: Option<GamepadAxis>,
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
    Axis2d {
        up: Vec<InputKey>,
        down: Vec<InputKey>,
        left: Vec<InputKey>,
        right: Vec<InputKey>,
        #[serde(default)]
        stick: Option<GamepadStick>,
        #[serde(default)]
        mouse: bool,
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
}

impl From<StoredActionKind> for ActionKind {
    fn from(kind: StoredActionKind) -> Self {
        match kind {
            StoredActionKind::Button {
                keys,
                mut mouse_buttons,
                gamepad_buttons,
                primary_mouse,
            } => {
                if primary_mouse && !mouse_buttons.contains(&MouseButton::Left) {
                    mouse_buttons.push(MouseButton::Left);
                }
                Self::Button {
                    keys,
                    mouse_buttons,
                    gamepad_buttons,
                }
            }
            StoredActionKind::Axis1d {
                negative,
                positive,
                mouse,
                gamepad,
                sensitivity,
            } => Self::Axis1d {
                negative,
                positive,
                mouse,
                gamepad,
                sensitivity,
            },
            StoredActionKind::Axis2d {
                up,
                down,
                left,
                right,
                stick,
                mouse,
                sensitivity,
            } => Self::Axis2d {
                up,
                down,
                left,
                right,
                stick,
                mouse,
                sensitivity,
            },
        }
    }
}

impl Default for ActionKind {
    fn default() -> Self {
        Self::Button {
            keys: Vec::new(),
            mouse_buttons: Vec::new(),
            gamepad_buttons: Vec::new(),
        }
    }
}

impl ActionKind {
    pub fn uses_mouse(&self) -> bool {
        match self {
            Self::Button { mouse_buttons, .. } => !mouse_buttons.is_empty(),
            Self::Axis1d { mouse, .. } => mouse.is_some(),
            Self::Axis2d { mouse, .. } => *mouse,
        }
    }

    pub fn uses_gamepad(&self) -> bool {
        match self {
            Self::Button {
                gamepad_buttons, ..
            } => !gamepad_buttons.is_empty(),
            Self::Axis1d { gamepad, .. } => gamepad.is_some(),
            Self::Axis2d { stick, .. } => stick.is_some(),
        }
    }

    /// Every key the action binds, in source order.
    pub fn keys(&self) -> impl Iterator<Item = InputKey> + '_ {
        let empty: &[InputKey] = &[];
        let lists = match self {
            Self::Button { keys, .. } => [keys.as_slice(), empty, empty, empty],
            Self::Axis1d {
                negative, positive, ..
            } => [negative.as_slice(), positive.as_slice(), empty, empty],
            Self::Axis2d {
                up,
                down,
                left,
                right,
                ..
            } => [
                up.as_slice(),
                down.as_slice(),
                left.as_slice(),
                right.as_slice(),
            ],
        };
        lists.into_iter().flatten().copied()
    }

    fn neutral(&self) -> ActionValue {
        match self {
            Self::Button { .. } => ActionValue::Button(ButtonState::default()),
            Self::Axis1d { .. } => ActionValue::Axis1d { value: 0.0 },
            Self::Axis2d { .. } => ActionValue::Axis2d { x: 0.0, y: 0.0 },
        }
    }
}

// Keep stable wire IDs and native-provider logical names in one finite table.
// Both application and editor adapters can convert without a GUI dependency or
// allocating/serializing a JSON string on each key event.
macro_rules! logical_keys {
    ($($variant:ident => ($wire:literal, $name:literal),)*) => {
        /// Logical keys only; keyboard-layout dependent, without physical fallback.
        /// Escape/Tab exist for diagnostics but are reserved during map validation.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum InputKey { $(#[serde(rename = $wire)] $variant,)* }
        impl InputKey {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            pub fn id(self) -> &'static str { match self { $(Self::$variant => $wire,)* } }
            pub fn logical_name(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }
            pub fn from_logical_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)* _ => None }
            }
            /// The key with this stable ID, such as `"w"` or `"left_shift"`.
            pub fn from_id(id: &str) -> Option<Self> {
                match id { $($wire => Some(Self::$variant),)* _ => None }
            }
        }
    };
}
logical_keys! {
    A => ("a", "A"),
    B => ("b", "B"),
    C => ("c", "C"),
    D => ("d", "D"),
    E => ("e", "E"),
    F => ("f", "F"),
    G => ("g", "G"),
    H => ("h", "H"),
    I => ("i", "I"),
    J => ("j", "J"),
    K => ("k", "K"),
    L => ("l", "L"),
    M => ("m", "M"),
    N => ("n", "N"),
    O => ("o", "O"),
    P => ("p", "P"),
    Q => ("q", "Q"),
    R => ("r", "R"),
    S => ("s", "S"),
    T => ("t", "T"),
    U => ("u", "U"),
    V => ("v", "V"),
    W => ("w", "W"),
    X => ("x", "X"),
    Y => ("y", "Y"),
    Z => ("z", "Z"),
    Digit0 => ("0", "0"),
    Digit1 => ("1", "1"),
    Digit2 => ("2", "2"),
    Digit3 => ("3", "3"),
    Digit4 => ("4", "4"),
    Digit5 => ("5", "5"),
    Digit6 => ("6", "6"),
    Digit7 => ("7", "7"),
    Digit8 => ("8", "8"),
    Digit9 => ("9", "9"),
    ArrowLeft => ("arrow_left", "Left"),
    ArrowRight => ("arrow_right", "Right"),
    ArrowUp => ("arrow_up", "Up"),
    ArrowDown => ("arrow_down", "Down"),
    Space => ("space", "Space"),
    Enter => ("enter", "Enter"),
    Backspace => ("backspace", "Backspace"),
    Delete => ("delete", "Delete"),
    Insert => ("insert", "Insert"),
    Home => ("home", "Home"),
    End => ("end", "End"),
    PageUp => ("page_up", "PageUp"),
    PageDown => ("page_down", "PageDown"),
    F1 => ("f1", "F1"),
    F2 => ("f2", "F2"),
    F3 => ("f3", "F3"),
    F4 => ("f4", "F4"),
    F5 => ("f5", "F5"),
    F6 => ("f6", "F6"),
    F7 => ("f7", "F7"),
    F8 => ("f8", "F8"),
    F9 => ("f9", "F9"),
    F10 => ("f10", "F10"),
    F11 => ("f11", "F11"),
    F12 => ("f12", "F12"),
    LeftShift => ("left_shift", "Left Shift"),
    RightShift => ("right_shift", "Right Shift"),
    LeftCtrl => ("left_ctrl", "Left Ctrl"),
    RightCtrl => ("right_ctrl", "Right Ctrl"),
    LeftAlt => ("left_alt", "Left Alt"),
    RightAlt => ("right_alt", "Right Alt"),
    Escape => ("escape", "Escape"),
    Tab => ("tab", "Tab"),
}

/// Validate authored bounds, including inactive/unbound definitions. Sharing a
/// key between different actions is valid; repeats within one action are not.
pub fn validate_action_map(actions: &ActionMap) -> Result<(), SceneError> {
    if actions.len() > MAX_ACTIONS {
        return Err(SceneError::Invalid(format!(
            "action map permits at most {MAX_ACTIONS} actions (MAX_ACTIONS)"
        )));
    }
    for (id, action) in actions {
        validate_id(id)?;
        validate_name(action.label.as_deref())?;
        validate_options(id, action)?;
        if let Some(set) = &action.set {
            validate_id(set).map_err(|_| {
                SceneError::Invalid(format!(
                    "action '{id}' control set must be 1 to 128 letters, digits, '-', '_' or '.'"
                ))
            })?;
        }
        match &action.kind {
            ActionKind::Button {
                mouse_buttons,
                gamepad_buttons,
                ..
            } => {
                let mut seen = BTreeSet::new();
                if mouse_buttons.iter().any(|button| !seen.insert(button)) {
                    return Err(SceneError::Invalid(format!(
                        "action '{id}' repeats a mouse button"
                    )));
                }
                let mut seen = BTreeSet::new();
                if gamepad_buttons.iter().any(|button| !seen.insert(button)) {
                    return Err(SceneError::Invalid(format!(
                        "action '{id}' repeats a gamepad button"
                    )));
                }
            }
            ActionKind::Axis1d { sensitivity, .. } | ActionKind::Axis2d { sensitivity, .. }
                if !sensitivity.is_finite() =>
            {
                return Err(SceneError::Invalid(format!(
                    "action '{id}' sensitivity must be finite"
                )));
            }
            ActionKind::Axis1d { .. } | ActionKind::Axis2d { .. } => {}
        }
        let mut keys = BTreeSet::new();
        for key in action.kind.keys() {
            if matches!(key, InputKey::Escape | InputKey::Tab) {
                return Err(SceneError::Invalid(format!(
                    "action '{id}': Escape and Tab are reserved for host UI"
                )));
            }
            if !keys.insert(key) {
                return Err(SceneError::Invalid(format!(
                    "action '{id}' repeats a key or overlaps its axis directions"
                )));
            }
            if keys.len() > MAX_KEYS_PER_ACTION {
                return Err(SceneError::Invalid(format!(
                    "action '{id}' permits at most {MAX_KEYS_PER_ACTION} total keys (MAX_KEYS_PER_ACTION)"
                )));
            }
        }
    }
    Ok(())
}

/// Edges are coalesced since the last admitted snapshot, not event counts.
/// A short tap legitimately has both edges true with held false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonState {
    pub held: bool,
    pub pressed: bool,
    pub released: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActionValue {
    Button(ButtonState),
    Axis1d {
        #[serde(serialize_with = "serialize_axis_value")]
        value: f64,
    },
    /// x to the right, y up.
    Axis2d {
        #[serde(serialize_with = "serialize_axis_value")]
        x: f64,
        #[serde(serialize_with = "serialize_axis_value")]
        y: f64,
    },
    /// Raw keyboard state, only under [`RAW_KEYS_ID`] in a frame.
    Keys(KeyStates),
    /// Each gamepad slot, only under [`PADS_ID`] in a frame.
    Pads(Box<PadStates>),
    /// Typed command lines, only under [`COMMANDS_ID`] in a frame.
    Commands {
        lines: Vec<String>,
    },
    /// The device in use, only under [`DEVICE_ID`] in a frame.
    Device {
        device: InputDevice,
    },
    /// The fingers on the screen, only under [`TOUCHES_ID`] in a frame.
    Touches {
        touches: Vec<Touch>,
    },
}

impl ActionValue {
    /// At rest: nothing held or pressed, axes at zero, no keys or pads.
    pub fn is_neutral(&self) -> bool {
        match self {
            Self::Button(button) => !(button.held || button.pressed || button.released),
            Self::Axis1d { value } => *value == 0.0,
            Self::Axis2d { x, y } => *x == 0.0 && *y == 0.0,
            Self::Keys(keys) => keys.is_empty(),
            Self::Pads(pads) => pads.is_empty(),
            Self::Commands { lines } => lines.is_empty(),
            // What a frame without the entry means.
            Self::Device { device } => *device == InputDevice::Keyboard,
            Self::Touches { touches } => touches.is_empty(),
        }
    }
}

/// Every frame entry that is not an action.
pub const SPECIAL_ENTRIES: [&str; 5] = [RAW_KEYS_ID, PADS_ID, COMMANDS_ID, DEVICE_ID, TOUCHES_ID];

/// Whether a frame entry ID is one of the special `$` entries.
fn is_special_entry(id: &str) -> bool {
    SPECIAL_ENTRIES.contains(&id)
}

/// The frame entry that carries raw key states. `$` cannot start an action
/// ID, so it never names an action and frames without it are unchanged.
pub const RAW_KEYS_ID: &str = "$keys";

const _: () = assert!(InputKey::ALL.len() <= 128);

/// A set of keys, written as a list of key IDs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeySet(u128);

impl KeySet {
    fn bit(key: InputKey) -> u128 {
        1 << key as u32
    }
    pub fn contains(self, key: InputKey) -> bool {
        self.0 & Self::bit(key) != 0
    }
    pub fn insert(&mut self, key: InputKey) {
        self.0 |= Self::bit(key);
    }
    pub fn remove(&mut self, key: InputKey) {
        self.0 &= !Self::bit(key);
    }
    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }
    pub fn iter(self) -> impl Iterator<Item = InputKey> {
        InputKey::ALL
            .iter()
            .copied()
            .filter(move |key| self.contains(*key))
    }
}

impl Serialize for KeySet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for KeySet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let keys = Vec::<InputKey>::deserialize(deserializer)?;
        if keys.len() > InputKey::ALL.len() {
            return Err(D::Error::custom("a key list repeats keys"));
        }
        let mut set = Self::default();
        for key in keys {
            set.insert(key);
        }
        Ok(set)
    }
}

/// Which keys are held this tick and which went down or up since the last
/// one. A short tap has both edges with the key not held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyStates {
    #[serde(skip_serializing_if = "KeySet::is_empty")]
    pub held: KeySet,
    #[serde(skip_serializing_if = "KeySet::is_empty")]
    pub pressed: KeySet,
    #[serde(skip_serializing_if = "KeySet::is_empty")]
    pub released: KeySet,
}

impl KeyStates {
    pub fn is_empty(&self) -> bool {
        self.held.is_empty() && self.pressed.is_empty() && self.released.is_empty()
    }

    /// Plain text for a debug view, such as "Held w, space · Pressed space".
    pub fn describe(&self) -> String {
        let list = |set: KeySet| set.iter().map(InputKey::id).collect::<Vec<_>>().join(", ");
        [
            ("Held", self.held),
            ("Pressed", self.pressed),
            ("Released", self.released),
        ]
        .into_iter()
        .filter(|(_, set)| !set.is_empty())
        .map(|(name, set)| format!("{name} {}", list(set)))
        .collect::<Vec<_>>()
        .join(" · ")
    }

    fn event(&mut self, key: InputKey, pressed: bool) {
        if self.held.contains(key) == pressed {
            return;
        }
        if pressed {
            self.held.insert(key);
            self.pressed.insert(key);
        } else {
            self.held.remove(key);
            self.released.insert(key);
        }
    }
}

fn serialize_axis_value<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if matches!(*value, -1.0 | 0.0 | 1.0) {
        serializer.serialize_i8(*value as i8)
    } else {
        serializer.serialize_f64(*value)
    }
}

/// Sparse supplied input. Object keys are action IDs, not additional fields;
/// only validation against a map can produce an executable frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ActionFrame(pub BTreeMap<String, ActionValue>);

impl<'de> Deserialize<'de> for ActionFrame {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FrameVisitor;
        impl<'de> Visitor<'de> for FrameVisitor {
            type Value = ActionFrame;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    formatter,
                    "an input frame with at most {MAX_ACTIONS} unique stable action IDs"
                )
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                if map
                    .size_hint()
                    .is_some_and(|count| count > MAX_ACTIONS + SPECIAL_ENTRIES.len())
                {
                    return Err(A::Error::custom(format_args!(
                        "input frame exceeds {MAX_ACTIONS} actions"
                    )));
                }
                let mut values = BTreeMap::<String, ActionValue>::new();
                while let Some(id) = map.next_key::<String>()? {
                    if !is_special_entry(&id) {
                        validate_id(&id).map_err(A::Error::custom)?;
                    }
                    if values.contains_key(&id) {
                        return Err(A::Error::custom(format!(
                            "duplicate input frame action '{id}'"
                        )));
                    }
                    let actions = values.keys().filter(|id| !is_special_entry(id)).count();
                    if !is_special_entry(&id) && actions == MAX_ACTIONS {
                        return Err(A::Error::custom(format_args!(
                            "input frame exceeds {MAX_ACTIONS} actions"
                        )));
                    }
                    values.insert(id, map.next_value()?);
                }
                Ok(ActionFrame(values))
            }
        }
        deserializer.deserialize_map(FrameVisitor)
    }
}

impl ActionFrame {
    /// Validate the complete map and supplied values without constructing a
    /// normalized frame. This carries no execution or ownership authority.
    pub fn validate_only_against(&self, actions: &ActionMap) -> Result<(), SceneError> {
        validate_action_map(actions)?;
        if self.0.keys().filter(|id| !is_special_entry(id)).count() > MAX_ACTIONS {
            return Err(SceneError::Invalid(format!(
                "input frame permits at most {MAX_ACTIONS} actions (MAX_ACTIONS)"
            )));
        }
        for (id, value) in &self.0 {
            if id == RAW_KEYS_ID {
                if !matches!(value, ActionValue::Keys(_)) {
                    return Err(SceneError::Invalid(format!(
                        "input frame entry '{RAW_KEYS_ID}' must hold key states"
                    )));
                }
                continue;
            }
            if id == COMMANDS_ID {
                let ActionValue::Commands { lines } = value else {
                    return Err(SceneError::Invalid(format!(
                        "input frame entry '{COMMANDS_ID}' must hold command lines"
                    )));
                };
                commands::validate(lines)?;
                continue;
            }
            if id == DEVICE_ID {
                if !matches!(value, ActionValue::Device { .. }) {
                    return Err(SceneError::Invalid(format!(
                        "input frame entry '{DEVICE_ID}' must hold the device in use"
                    )));
                }
                continue;
            }
            if id == TOUCHES_ID {
                let ActionValue::Touches { touches } = value else {
                    return Err(SceneError::Invalid(format!(
                        "input frame entry '{TOUCHES_ID}' must hold touches"
                    )));
                };
                touch::validate(touches)?;
                continue;
            }
            if id == PADS_ID {
                let ActionValue::Pads(pads) = value else {
                    return Err(SceneError::Invalid(format!(
                        "input frame entry '{PADS_ID}' must hold gamepad slots"
                    )));
                };
                pads.validate(actions)?;
                continue;
            }
            validate_id(id)?;
            let definition = actions.get(id).ok_or_else(|| {
                SceneError::Invalid(format!("input frame contains unknown action '{id}'"))
            })?;
            match (&definition.kind, value) {
                (ActionKind::Button { .. }, ActionValue::Button(_)) => {}
                (ActionKind::Axis1d { mouse, gamepad, .. }, ActionValue::Axis1d { value }) => {
                    if !value.is_finite() {
                        return Err(SceneError::Invalid(format!(
                            "action '{id}' axis value must be finite"
                        )));
                    }
                    if mouse.is_none() && gamepad.is_some() && !(-1.0..=1.0).contains(value) {
                        return Err(SceneError::Invalid(format!(
                            "action '{id}' gamepad axis value must be between -1 and 1"
                        )));
                    }
                    if mouse.is_none() && gamepad.is_none() && !matches!(*value, -1.0 | 0.0 | 1.0) {
                        return Err(SceneError::Invalid(format!(
                            "action '{id}' axis value must be -1, 0 or 1"
                        )));
                    }
                }
                (ActionKind::Axis2d { mouse, .. }, ActionValue::Axis2d { x, y }) => {
                    if !x.is_finite() || !y.is_finite() {
                        return Err(SceneError::Invalid(format!(
                            "action '{id}' 2D value must be finite"
                        )));
                    }
                    // Keys and a stick never exceed length 1; allow rounding.
                    if !mouse && x.hypot(*y) > 1.0 + 1e-9 {
                        return Err(SceneError::Invalid(format!(
                            "action '{id}' 2D value must be no longer than 1"
                        )));
                    }
                }
                _ => {
                    return Err(SceneError::Invalid(format!(
                        "input frame action '{id}' has the wrong value kind"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Validate the map and every supplied value before producing any frame.
    /// Omitted actions become neutral. Supplied values never update held keys.
    pub fn validate_against(
        &self,
        actions: &ActionMap,
    ) -> Result<ValidatedActionFrame, SceneError> {
        self.validate_only_against(actions)?;
        Ok(ValidatedActionFrame {
            raw_keys: match self.0.get(RAW_KEYS_ID) {
                Some(ActionValue::Keys(keys)) => *keys,
                _ => KeyStates::default(),
            },
            pads: match self.0.get(PADS_ID) {
                Some(ActionValue::Pads(pads)) => {
                    let mut pads = (**pads).clone();
                    pads.compact();
                    pads
                }
                _ => PadStates::default(),
            },
            commands: match self.0.get(COMMANDS_ID) {
                Some(ActionValue::Commands { lines }) => lines.clone(),
                _ => Vec::new(),
            },
            device: match self.0.get(DEVICE_ID) {
                Some(ActionValue::Device { device }) => *device,
                _ => InputDevice::default(),
            },
            touches: match self.0.get(TOUCHES_ID) {
                Some(ActionValue::Touches { touches }) => touches.clone(),
                _ => Vec::new(),
            },
            pad_readings: Default::default(),
            mouse_position: None,
            mouse_motion: [0.0; 3],
            binding_view: None,
            gamepad_connected: false,
            game_screen: None,
            safe_area: Default::default(),
            interactions: BTreeMap::new(),
            values: actions
                .iter()
                .map(|(id, definition)| {
                    (
                        id.clone(),
                        self.0
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| definition.kind.neutral()),
                    )
                })
                .collect(),
        })
    }
}

/// Complete immutable input for one admitted tick. There is deliberately no
/// Deserialize or public unchecked constructor; runtime boundaries must validate.
#[derive(Clone, Debug)]
pub struct ValidatedActionFrame {
    values: BTreeMap<String, ActionValue>,
    /// Raw keyboard state, recorded under [`RAW_KEYS_ID`] when not empty.
    raw_keys: KeyStates,
    /// Each gamepad slot's values that are not neutral, recorded under
    /// [`PADS_ID`] when any slot holds a pad.
    pads: PadStates,
    /// Typed command lines, recorded under [`COMMANDS_ID`] when any.
    commands: Vec<String>,
    /// The device in use, recorded under [`DEVICE_ID`] while a gamepad.
    device: InputDevice,
    /// The fingers on the screen, recorded under [`TOUCHES_ID`] when any.
    touches: Vec<Touch>,
    /// Derived by the runtime per slot, so never serialized.
    pad_readings: Box<[PadReadings; MAX_GAMEPADS]>,
    mouse_position: Option<MousePosition>,
    /// The raw mouse X, Y and wheel movement this tick, before Sensitivity,
    /// when a native snapshot supplied it. Supplied frames carry none.
    mouse_motion: [f64; 3],
    binding_view: Option<std::sync::Arc<SessionBindings>>,
    gamepad_connected: bool,
    /// The Game view's size in physical pixels, when a window shows it.
    game_screen: Option<[u32; 2]>,
    safe_area: crate::game_ui::safe_area::SafeArea,
    /// What each action with an interaction reports this tick. Derived by
    /// the runtime from the button states, so never serialized.
    interactions: BTreeMap<String, InteractionReading>,
}

impl Serialize for ValidatedActionFrame {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let raw = !self.raw_keys.is_empty();
        let pads = !self.pads.is_empty();
        let commands = !self.commands.is_empty();
        let device = self.device != InputDevice::default();
        let touches = !self.touches.is_empty();
        let entries = [raw, pads, commands, device, touches];
        let mut map = serializer.serialize_map(Some(
            self.values.len() + entries.iter().filter(|entry| **entry).count(),
        ))?;
        if commands {
            map.serialize_entry(
                COMMANDS_ID,
                &ActionValue::Commands {
                    lines: self.commands.clone(),
                },
            )?;
        }
        if device {
            let device = self.device;
            map.serialize_entry(DEVICE_ID, &ActionValue::Device { device })?;
        }
        if pads {
            map.serialize_entry(PADS_ID, &pads::PadsEntry(&self.pads))?;
        }
        if raw {
            map.serialize_entry(RAW_KEYS_ID, &ActionValue::Keys(self.raw_keys))?;
        }
        if touches {
            let touches = self.touches.clone();
            map.serialize_entry(TOUCHES_ID, &ActionValue::Touches { touches })?;
        }
        for (id, value) in &self.values {
            map.serialize_entry(id, value)?;
        }
        map.end()
    }
}

impl PartialEq for ValidatedActionFrame {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
            && self.pads == other.pads
            && self.commands == other.commands
            && self.device == other.device
            && self.touches == other.touches
            && self.mouse_position == other.mouse_position
            && self.gamepad_connected == other.gamepad_connected
            && self.game_screen == other.game_screen
            && self.safe_area == other.safe_area
    }
}

impl ValidatedActionFrame {
    pub fn neutral(actions: &ActionMap) -> Result<Self, SceneError> {
        ActionFrame::default().validate_against(actions)
    }

    /// Move values into a supplied frame for validation at a different runtime
    /// boundary, without cloning IDs. This does not carry map/run authority.
    pub fn into_frame(self) -> ActionFrame {
        let mut values = self.values;
        if !self.raw_keys.is_empty() {
            values.insert(RAW_KEYS_ID.into(), ActionValue::Keys(self.raw_keys));
        }
        if !self.pads.is_empty() {
            values.insert(PADS_ID.into(), ActionValue::Pads(Box::new(self.pads)));
        }
        if !self.commands.is_empty() {
            values.insert(
                COMMANDS_ID.into(),
                ActionValue::Commands {
                    lines: self.commands,
                },
            );
        }
        if self.device != InputDevice::default() {
            let device = self.device;
            values.insert(DEVICE_ID.into(), ActionValue::Device { device });
        }
        if !self.touches.is_empty() {
            let touches = self.touches;
            values.insert(TOUCHES_ID.into(), ActionValue::Touches { touches });
        }
        ActionFrame(values)
    }

    /// The device the player last used.
    pub fn input_device(&self) -> InputDevice {
        self.device
    }

    /// Read another device as in use: for a pass that takes no player input
    /// and must not change it.
    pub fn with_input_device(mut self, device: InputDevice) -> Self {
        self.device = device;
        self
    }

    /// The fingers on the screen this tick, by ID.
    pub fn touches(&self) -> &[Touch] {
        &self.touches
    }

    /// Give scripts the fingers the runtime admitted.
    pub fn with_touches(mut self, touches: Vec<Touch>) -> Self {
        self.touches = touches;
        self
    }

    /// The command lines typed for this tick, in the order they arrived.
    pub fn commands(&self) -> &[String] {
        &self.commands
    }

    /// Read one action as at rest this tick, as a control set that is off does.
    pub fn set_at_rest(&mut self, id: &str) {
        if let Some(value) = self.values.get_mut(id) {
            *value = pads::at_rest(value);
        }
        for state in &mut self.pads.0 {
            state.actions.remove(id);
        }
    }

    /// Invert and scale each axis action with processors. The runtime calls
    /// this once when a tick takes its frame, after validation, so recorded
    /// input keeps the values the devices gave.
    pub fn apply_processors(&mut self, actions: &ActionMap) {
        for (id, action) in actions {
            if action.processors.is_default() {
                continue;
            }
            let [fx, fy] = action.processors.factors();
            let pads = self.pads.0.iter_mut().map(|state| &mut state.actions);
            for values in std::iter::once(&mut self.values).chain(pads) {
                match values.get_mut(id) {
                    Some(ActionValue::Axis1d { value }) => *value *= fx,
                    Some(ActionValue::Axis2d { x, y }) => {
                        *x *= fx;
                        *y *= fy;
                    }
                    _ => {}
                }
            }
        }
    }

    /// Attach what each action's interaction reports this tick.
    pub fn with_interactions(mut self, readings: BTreeMap<String, InteractionReading>) -> Self {
        self.interactions = readings;
        self
    }

    /// The interaction reading of an action that has an interaction.
    pub fn interaction(&self, id: &str) -> Option<InteractionReading> {
        self.interactions.get(id).copied()
    }

    /// Raw keyboard state this tick; empty for frames that carry none.
    pub fn raw_keys(&self) -> KeyStates {
        self.raw_keys
    }

    pub fn with_mouse_position(mut self, position: Option<MousePosition>) -> Self {
        self.mouse_position = position;
        self
    }

    pub fn mouse_position(&self) -> Option<MousePosition> {
        self.mouse_position
    }

    /// Carry a native snapshot's raw mouse movement across a boundary that
    /// revalidates the values.
    pub fn with_mouse_motion(mut self, motion: [f64; 3]) -> Self {
        self.mouse_motion = motion;
        self
    }

    pub fn mouse_motion(&self) -> [f64; 3] {
        self.mouse_motion
    }

    /// Carry the size of the Game view the tick was admitted for.
    pub fn with_game_screen(mut self, size: Option<[u32; 2]>) -> Self {
        self.game_screen = size.filter(|size| size[0] > 0 && size[1] > 0);
        self
    }

    /// The Game view's size in physical pixels; `None` in headless runs,
    /// Play Checks and while no window shows the Game view.
    pub fn game_screen(&self) -> Option<[u32; 2]> {
        self.game_screen
    }

    /// Carry what that screen keeps clear along its edges.
    pub fn with_safe_area(mut self, area: crate::game_ui::safe_area::SafeArea) -> Self {
        self.safe_area = area;
        self
    }

    pub fn safe_area(&self) -> crate::game_ui::safe_area::SafeArea {
        self.safe_area
    }

    /// The part of an Axis action's value that came from moving the mouse:
    /// a distance this tick, where the rest is a rate. Zero when the action
    /// binds no mouse axis or the frame carries no movement.
    pub fn mouse_part(&self, id: &str) -> f64 {
        let Some((
            ActionKind::Axis1d {
                mouse: Some(axis),
                sensitivity,
                ..
            },
            processors,
        )) = self
            .binding_view
            .as_ref()
            .and_then(|bindings| bindings.actions().get(id))
            .map(|definition| (&definition.kind, &definition.processors))
        else {
            return 0.0;
        };
        let raw = match axis {
            MouseAxis::X => self.mouse_motion[0],
            MouseAxis::Y => self.mouse_motion[1],
            MouseAxis::Scroll => self.mouse_motion[2],
        };
        // The same factor as the whole value, so the rate and distance
        // parts still add up to it.
        raw * f64::from(*sensitivity) * processors.factors()[0]
    }

    pub fn with_devices(
        mut self,
        bindings: std::sync::Arc<SessionBindings>,
        connected: bool,
    ) -> Self {
        self.binding_view = Some(bindings);
        self.gamepad_connected = connected;
        self
    }

    pub fn binding_view(&self) -> Option<&SessionBindings> {
        self.binding_view.as_deref()
    }

    pub fn gamepad_connected(&self) -> bool {
        self.gamepad_connected
    }

    /// Every gamepad slot this tick.
    pub fn pads(&self) -> &PadStates {
        &self.pads
    }

    /// One slot's value of an action: what its pad gave, or at rest when
    /// the slot is empty. `None` for an unknown action.
    pub fn pad_value(&self, slot: usize, id: &str) -> Option<ActionValue> {
        let main = self.values.get(id)?;
        Some(
            self.pads
                .0
                .get(slot)
                .and_then(|state| state.actions.get(id))
                .cloned()
                .unwrap_or_else(|| pads::at_rest(main)),
        )
    }

    /// Attach what the runtime derived for each slot this tick.
    pub fn with_pad_readings(mut self, readings: [PadReadings; MAX_GAMEPADS]) -> Self {
        self.pad_readings = Box::new(readings);
        self
    }

    pub fn pad_readings(&self, slot: usize) -> Option<&PadReadings> {
        self.pad_readings.get(slot)
    }

    pub fn get(&self, id: &str) -> Option<&ActionValue> {
        self.values.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &ActionValue)> {
        self.values.iter().map(|(id, value)| (id.as_str(), value))
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ButtonEdges {
    pressed: bool,
    released: bool,
}

/// A position inside the focused Game content. Pixel coordinates are relative
/// to its top-left corner, as are the normalized coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MousePosition {
    pub pixels: [f32; 2],
    pub normalized: [f32; 2],
}

/// Cursor presentation requested by the simulation. The native host applies it
/// only while its Game content owns input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorSettings {
    pub locked: bool,
    pub visible: bool,
}

impl Default for CursorSettings {
    fn default() -> Self {
        Self {
            locked: false,
            visible: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PhysicalInput {
    Key(InputKey),
    Mouse(MouseButton),
    Gamepad(GamepadButton),
}

pub fn has_mouse_actions(actions: &ActionMap) -> bool {
    actions.values().any(|action| action.kind.uses_mouse())
}

fn any_button_source(
    keys: &[InputKey],
    mouse_buttons: &[MouseButton],
    gamepad_buttons: &[GamepadButton],
    test: impl Fn(PhysicalInput) -> bool,
) -> bool {
    keys.iter().any(|key| test(PhysicalInput::Key(*key)))
        || mouse_buttons
            .iter()
            .any(|button| test(PhysicalInput::Mouse(*button)))
        || gamepad_buttons
            .iter()
            .any(|button| test(PhysicalInput::Gamepad(*button)))
}

#[derive(Clone, Debug, Default)]
pub struct NativeInputFrame {
    pub transitions: Vec<(PhysicalInput, bool)>,
    pub motion: [f64; 2],
    pub scroll: f64,
    pub position: Option<MousePosition>,
    pub gamepad: Option<GamepadFrame>,
    /// What Canvas controls took this frame, for the device in use only.
    pub menu: MenuInput,
    /// What the fingers on the screen did, in order.
    pub touches: Vec<TouchEvent>,
    /// What the Canvas's On-Screen Controls did, in order.
    pub on_screen: Vec<OnScreenEvent>,
}

impl NativeInputFrame {
    pub fn has_transitions(&self) -> bool {
        !self.transitions.is_empty()
            || self
                .touches
                .iter()
                .any(|touch| touch.phase != TouchPhase::Moved)
            || self
                .on_screen
                .iter()
                .any(|event| !matches!(event, OnScreenEvent::Move { .. }))
            || self
                .gamepad
                .as_ref()
                .is_some_and(GamepadFrame::has_button_changes)
    }
}
/// Pure bounded event accumulator. Hosts must cancel on ownership/focus loss,
/// pause/reset/stop or map invalidation, and admit fresh events after resuming.
/// Replacing a map requires a newly validated accumulator.
#[derive(Debug)]
pub struct KeyEventAccumulator {
    bindings: std::sync::Arc<SessionBindings>,
    held: BTreeSet<PhysicalInput>,
    suppress_until_release: BTreeSet<PhysicalInput>,
    // Exactly the Button IDs from the immutable actions map, in the same
    // BTreeMap order.
    edges: BTreeMap<String, ButtonEdges>,
    mouse: [f64; 2],
    scroll: f64,
    position: Option<MousePosition>,
    settings: InputSettings,
    gamepad_connected: bool,
    gamepad_axes: [f32; gamepad::AXES],
    axes_suppressed: [bool; gamepad::AXES],
    capture: Option<CaptureTarget>,
    candidate: Option<BindingChange>,
    /// Every key, bound or not, for host.key_down and friends.
    raw: KeyStates,
    /// Each gamepad slot, read only through `host.gamepad(n)`.
    pads: [pads::PadLatch; MAX_GAMEPADS],
    /// Which device the player last used.
    device: DeviceTracker,
    /// The fingers on the screen, read only through `host.touches()`.
    touches: touch::TouchTracker,
    /// The Canvas's sticks and buttons that are held.
    on_screen: on_screen::OnScreenControls,
}

impl KeyEventAccumulator {
    pub fn new(actions: ActionMap) -> Result<Self, SceneError> {
        Self::with_bindings(std::sync::Arc::new(SessionBindings::new(actions)))
    }

    pub fn with_bindings(bindings: std::sync::Arc<SessionBindings>) -> Result<Self, SceneError> {
        validate_action_map(bindings.actions())?;
        let edges: BTreeMap<String, ButtonEdges> = bindings
            .actions()
            .iter()
            .filter(|(_, action)| matches!(action.kind, ActionKind::Button { .. }))
            .map(|(id, _)| (id.clone(), ButtonEdges::default()))
            .collect();
        let pads = std::array::from_fn(|_| pads::PadLatch::new(edges.len()));
        Ok(Self {
            bindings,
            held: BTreeSet::new(),
            suppress_until_release: BTreeSet::new(),
            edges,
            mouse: [0.0; 2],
            scroll: 0.0,
            position: None,
            settings: InputSettings::default(),
            gamepad_connected: false,
            gamepad_axes: [0.0; gamepad::AXES],
            axes_suppressed: [false; gamepad::AXES],
            capture: None,
            candidate: None,
            raw: KeyStates::default(),
            pads,
            device: DeviceTracker::default(),
            touches: touch::TouchTracker::default(),
            on_screen: Default::default(),
        })
    }

    pub fn map(&self) -> &ActionMap {
        self.bindings.actions()
    }

    /// Install a new scene's validated map and suppress controls held across
    /// the boundary until they are physically released.
    pub fn switch_scene(&mut self, mut next: Self) {
        next.suppress_until_release
            .append(&mut self.suppress_until_release);
        next.suppress_until_release.append(&mut self.held);
        next.settings = self.settings;
        next.gamepad_connected = self.gamepad_connected;
        next.gamepad_axes = self.gamepad_axes;
        next.axes_suppressed = std::array::from_fn(|index| {
            self.axes_suppressed[index]
                || self.gamepad_axes[index].abs() > self.settings.gamepad_dead_zone
        });
        for (pad, next) in self.pads.iter_mut().zip(&mut next.pads) {
            pad.carry_into(next, self.settings.gamepad_dead_zone);
        }
        next.device = std::mem::take(&mut self.device);
        // An object kept across the change sees its fingers cancelled.
        next.touches = std::mem::take(&mut self.touches);
        next.touches.cancel();
        *self = next;
    }

    pub fn switch_start_scene(&mut self, mut next: Self) {
        std::sync::Arc::make_mut(&mut next.bindings).inherit_compatible(&self.bindings);
        self.switch_scene(next);
    }

    pub fn key_event(&mut self, key: InputKey, pressed: bool) {
        self.physical_event(PhysicalInput::Key(key), pressed);
    }

    pub fn physical_event(&mut self, input: PhysicalInput, pressed: bool) {
        if self.suppress_until_release.contains(&input) {
            if !pressed {
                self.suppress_until_release.remove(&input);
                if let PhysicalInput::Key(key) = input {
                    self.raw.event(key, false);
                }
            }
            return;
        }
        let down = self.held.contains(&input)
            || matches!(input, PhysicalInput::Key(key) if self.raw.held.contains(key));
        if pressed && !down {
            self.device.press(input);
        }
        if self.held.contains(&input) == pressed {
            // Unbound keys are never in `held`; their releases land here.
            if let PhysicalInput::Key(key) = input {
                self.raw.event(key, pressed);
            }
            return;
        }
        if pressed && self.offer_capture(BindingSource::from(input)) {
            self.suppress_until_release.insert(input);
            return;
        }
        if let PhysicalInput::Key(key) = input {
            self.raw.event(key, pressed);
        }
        let bound = !matches!(input, PhysicalInput::Key(_))
            || self.bindings.actions().values().any(|action| {
                action
                    .kind
                    .keys()
                    .any(|key| input == PhysicalInput::Key(key))
            });
        if !bound {
            return;
        }
        for ((id, action), edges) in self
            .bindings
            .actions()
            .iter()
            .filter(|(_, action)| matches!(action.kind, ActionKind::Button { .. }))
            .zip(self.edges.values_mut())
        {
            if let ActionKind::Button {
                keys,
                mouse_buttons,
                gamepad_buttons,
            } = &action.kind
            {
                let bound = match input {
                    PhysicalInput::Key(key) => keys.contains(&key),
                    PhysicalInput::Mouse(button) => mouse_buttons.contains(&button),
                    PhysicalInput::Gamepad(button) => gamepad_buttons.contains(&button),
                };
                if bound
                    && !any_button_source(keys, mouse_buttons, gamepad_buttons, |source| {
                        source != input && self.held.contains(&source)
                    })
                    && !self.on_screen.holds(id)
                {
                    edges.pressed |= pressed;
                    edges.released |= !pressed;
                }
            }
        }
        if pressed {
            self.held.insert(input);
        } else {
            self.held.remove(&input);
        }
    }

    pub fn native_frame(&mut self, frame: &NativeInputFrame) {
        for &(input, pressed) in &frame.transitions {
            self.physical_event(input, pressed);
        }
        self.mouse_motion(frame.motion[0], frame.motion[1]);
        self.mouse_scroll(frame.scroll);
        self.position = frame.position;
        self.device
            .menu(frame.menu, self.settings.gamepad_dead_zone);
        if let Some(gamepad) = &frame.gamepad {
            self.gamepad_frame(gamepad);
        }
        for event in &frame.on_screen {
            self.on_screen_event(event);
        }
        for touch in &frame.touches {
            self.touches.event(touch);
        }
        if !frame.touches.is_empty() {
            // After the mouse and the menu: a finger drives both.
            self.device.touch();
        }
    }

    /// An On-Screen Control is one more source of its action, beside the
    /// keys, the mouse and the first gamepad.
    fn on_screen_event(&mut self, event: &OnScreenEvent) {
        let Some((id, pressed)) = self.on_screen.event(event) else {
            return;
        };
        let Some(ActionKind::Button {
            keys,
            mouse_buttons,
            gamepad_buttons,
        }) = self.bindings.actions().get(&id).map(|action| &action.kind)
        else {
            return;
        };
        if !any_button_source(keys, mouse_buttons, gamepad_buttons, |source| {
            self.held.contains(&source)
        }) {
            if let Some(edges) = self.edges.get_mut(&id) {
                edges.pressed |= pressed;
                edges.released |= !pressed;
            }
        }
    }

    pub fn set_settings(&mut self, settings: InputSettings) {
        debug_assert!(settings.validate().is_ok());
        self.settings = settings;
    }

    pub fn gamepad_frame(&mut self, frame: &GamepadFrame) {
        self.pad_frames(frame);
        if frame.device_changed || frame.connected != self.gamepad_connected {
            // Release only the old pad's controls. A disconnected device
            // cannot clear, re-press or synthesize keyboard input.
            for &button in GamepadButton::ALL {
                self.physical_event(PhysicalInput::Gamepad(button), false);
            }
            self.gamepad_axes.fill(0.0);
            self.axes_suppressed.fill(false);
            self.gamepad_connected = frame.connected;
        }
        if !frame.connected {
            return;
        }
        for &event in &frame.events {
            match event {
                GamepadEvent::Button(button, pressed) => {
                    self.physical_event(PhysicalInput::Gamepad(button), pressed)
                }
                GamepadEvent::Axis(axis, value) if value.is_finite() => {
                    let index = axis as usize;
                    let previous = std::mem::replace(&mut self.gamepad_axes[index], value);
                    let magnitude = value.abs();
                    let dead_zone = self.settings.gamepad_dead_zone;
                    self.device.axis(axis, &self.gamepad_axes, dead_zone);
                    if self.axes_suppressed[index] {
                        self.axes_suppressed[index] = magnitude > dead_zone;
                        continue;
                    }
                    let threshold = AXIS_CAPTURE_THRESHOLD.max(dead_zone);
                    if magnitude >= threshold
                        && previous.abs() < threshold
                        && self.offer_capture(BindingSource::GamepadAxis(axis))
                    {
                        self.axes_suppressed[index] = true;
                    }
                }
                GamepadEvent::Axis(..) => {}
            }
        }
    }

    pub fn cancel_capture(&mut self) {
        self.capture = None;
        self.candidate = None;
    }

    pub fn capture_active(&self) -> bool {
        self.capture.is_some()
    }

    pub fn effective_bindings(&self) -> std::sync::Arc<SessionBindings> {
        std::sync::Arc::clone(&self.bindings)
    }

    /// The device the player last used.
    pub fn input_device(&self) -> InputDevice {
        self.device.device()
    }

    pub fn take_devices(&mut self) -> InputDevices {
        InputDevices {
            gamepad_connected: self.gamepad_connected,
            binding_change: self.candidate.take(),
            mouse_motion: [0.0; 3],
            game_screen: None,
            safe_area: Default::default(),
            device: None,
        }
    }

    pub fn commit_binding_change(&mut self, change: BindingChange) {
        if let Some(edges) = self.edges.get_mut(&change.target.action) {
            *edges = ButtonEdges::default();
        }
        if let Some(index) = self.edges.keys().position(|id| *id == change.target.action) {
            for pad in &mut self.pads {
                pad.reset_edges(index);
            }
        }
        self.bindings = change.bindings;
    }

    pub fn binding_command(&mut self, command: BindingCommand) {
        self.candidate = None;
        match command {
            BindingCommand::Capture(target) => {
                self.capture = self
                    .bindings
                    .can_capture(&target.action, target.slot)
                    .then_some(target);
            }
            BindingCommand::Reset => {
                self.capture = None;
                self.bindings = std::sync::Arc::new(self.bindings.reset());
                self.clear_buttons();
            }
        }
    }

    fn offer_capture(&mut self, source: BindingSource) -> bool {
        let Some(target) = &self.capture else {
            return false;
        };
        let Some(change) = self.bindings.propose(target, source) else {
            return false;
        };
        self.capture = None;
        self.candidate = Some(change);
        true
    }

    fn clear_buttons(&mut self) {
        self.suppress_until_release.append(&mut self.held);
        for edges in self.edges.values_mut() {
            *edges = ButtonEdges::default();
        }
        for pad in &mut self.pads {
            pad.suppress_held();
        }
    }

    pub fn mouse_motion(&mut self, x: f64, y: f64) {
        self.device.mouse([x, y], 0.0);
        if x.abs().max(y.abs()) >= 8.0
            && self.offer_capture(BindingSource::MouseAxis(if x.abs() >= y.abs() {
                MouseAxis::X
            } else {
                MouseAxis::Y
            }))
        {
            return;
        }
        add_mouse_delta(&mut self.mouse[0], x);
        add_mouse_delta(&mut self.mouse[1], y);
    }

    pub fn mouse_scroll(&mut self, delta: f64) {
        self.device.mouse([0.0; 2], delta);
        if delta.abs() >= 0.5 && self.offer_capture(BindingSource::MouseAxis(MouseAxis::Scroll)) {
            return;
        }
        add_mouse_delta(&mut self.scroll, delta);
    }

    pub fn mouse_position(&self) -> Option<MousePosition> {
        self.position
    }

    /// Admit one immutable snapshot. Held controls survive catch-up ticks.
    /// Relative motion, wheel movement and button edges are delivered once.
    pub fn take_snapshot(&mut self) -> ValidatedActionFrame {
        let [x, y] = std::mem::take(&mut self.mouse);
        let scroll = std::mem::take(&mut self.scroll);
        let pads = self.pad_snapshot();
        let mut edge_entries = self.edges.values_mut();
        let held = &self.held;
        let sources = Sources {
            held: &|source| held.contains(&source),
            axes: &self.gamepad_axes,
            axes_suppressed: &self.axes_suppressed,
            mouse: Some([x, y, scroll]),
        };
        let values = self
            .bindings
            .actions()
            .iter()
            .map(|(id, action)| {
                let edges = match action.kind {
                    ActionKind::Button { .. } => {
                        std::mem::take(edge_entries.next().expect("every Button has an edge entry"))
                    }
                    _ => ButtonEdges::default(),
                };
                let on_screen = self.on_screen.reading(id, dead_zone(action, self.settings));
                (
                    id.clone(),
                    resolve(action, self.settings, edges, &sources, on_screen),
                )
            })
            .collect();
        debug_assert!(edge_entries.next().is_none());
        let raw_keys = self.raw;
        self.raw.pressed = KeySet::default();
        self.raw.released = KeySet::default();
        let device = self.device.device();
        self.device.tick();
        ValidatedActionFrame {
            values,
            raw_keys,
            pads,
            commands: Vec::new(),
            device,
            touches: self.touches.tick(),
            pad_readings: Default::default(),
            mouse_position: self.position,
            mouse_motion: [x, y, scroll],
            binding_view: None,
            gamepad_connected: self.gamepad_connected,
            game_screen: None,
            safe_area: Default::default(),
            interactions: BTreeMap::new(),
        }
    }

    /// Drop held state, position and pending edges without synthesizing releases.
    /// The device in use stays: losing the focus is not use of another one.
    pub fn cancel(&mut self) {
        self.held.clear();
        self.raw = KeyStates::default();
        self.touches.cancel();
        self.on_screen.cancel();
        self.capture = None;
        self.candidate = None;
        self.gamepad_axes.fill(0.0);
        self.axes_suppressed.fill(false);
        self.suppress_until_release.clear();
        self.mouse = [0.0; 2];
        self.scroll = 0.0;
        self.position = None;
        for edges in self.edges.values_mut() {
            *edges = ButtonEdges::default();
        }
        for pad in &mut self.pads {
            pad.cancel();
        }
    }
}

/// The controls one reading resolves actions from: the keyboard, the mouse
/// and the first pad for the existing reads, or one slot's pad alone.
pub(crate) struct Sources<'a> {
    pub(crate) held: &'a dyn Fn(PhysicalInput) -> bool,
    pub(crate) axes: &'a [f32; gamepad::AXES],
    pub(crate) axes_suppressed: &'a [bool; gamepad::AXES],
    /// Mouse X, Y and wheel movement this tick; `None` reads no mouse.
    pub(crate) mouse: Option<[f64; 3]>,
}

/// The project's settings with the action's own dead zone, when it has one.
fn dead_zone(action: &ActionDefinition, project: InputSettings) -> InputSettings {
    action
        .processors
        .dead_zone
        .map_or(project, |gamepad_dead_zone| InputSettings {
            gamepad_dead_zone,
            ..project
        })
}

/// One action's value from its sources, with its own dead zone when set.
pub(crate) fn resolve(
    action: &ActionDefinition,
    project: InputSettings,
    edges: ButtonEdges,
    sources: &Sources,
    on_screen: OnScreenReading,
) -> ActionValue {
    let settings = dead_zone(action, project);
    let held = sources.held;
    let pad_axis = |axis: GamepadAxis| {
        if sources.axes_suppressed[axis as usize] {
            None
        } else {
            Some(sources.axes[axis as usize])
        }
    };
    match &action.kind {
        ActionKind::Button {
            keys,
            mouse_buttons,
            gamepad_buttons,
        } => ActionValue::Button(ButtonState {
            held: any_button_source(keys, mouse_buttons, gamepad_buttons, held) || on_screen.held,
            pressed: edges.pressed,
            released: edges.released,
        }),
        ActionKind::Axis1d {
            negative,
            positive,
            mouse,
            gamepad,
            sensitivity,
        } => {
            let keys_held =
                |keys: &[InputKey]| keys.iter().any(|key| held(PhysicalInput::Key(*key)));
            let mut keyboard =
                f64::from(i8::from(keys_held(positive)) - i8::from(keys_held(negative)));
            if let Some(raw) = gamepad.and_then(pad_axis) {
                let pad = settings.normalize(raw);
                keyboard = (keyboard + f64::from(pad)).clamp(-1.0, 1.0);
            }
            if let Some([x, _]) = on_screen.stick {
                let mut x = f64::from(x);
                if gamepad.is_none() && mouse.is_none() {
                    // An axis on keys alone is -1, 0 or 1: past half counts.
                    x = if x.abs() > 0.5 { x.signum() } else { 0.0 };
                }
                keyboard = (keyboard + x).clamp(-1.0, 1.0);
            }
            let value = match (mouse, sources.mouse) {
                (Some(MouseAxis::X), Some([x, _, _])) => keyboard + x * f64::from(*sensitivity),
                (Some(MouseAxis::Y), Some([_, y, _])) => keyboard + y * f64::from(*sensitivity),
                (Some(MouseAxis::Scroll), Some([_, _, scroll])) => {
                    keyboard + scroll * f64::from(*sensitivity)
                }
                _ => keyboard,
            };
            ActionValue::Axis1d { value }
        }
        ActionKind::Axis2d {
            up,
            down,
            left,
            right,
            stick,
            mouse,
            sensitivity,
        } => {
            let keys_held = |keys: &[InputKey]| {
                f64::from(u8::from(
                    keys.iter().any(|key| held(PhysicalInput::Key(*key))),
                ))
            };
            let stick = stick.map(|stick| {
                let (horizontal, vertical) = stick.axes();
                let read = |axis| pad_axis(axis).unwrap_or(0.0);
                // A stick's Y reads positive downward; 2D y is up.
                settings.normalize_stick(read(horizontal), -read(vertical))
            });
            let stick = match (stick, on_screen.stick) {
                (Some([x, y]), Some([more_x, more_y])) => Some([x + more_x, y + more_y]),
                (stick, on_screen) => stick.or(on_screen),
            };
            let motion = sources.mouse.filter(|_| *mouse).map(|[x, y, _]| [x, y]);
            let [x, y] = axis2d_value(
                [
                    keys_held(right) - keys_held(left),
                    keys_held(up) - keys_held(down),
                ],
                stick,
                motion,
                *sensitivity,
            );
            ActionValue::Axis2d { x, y }
        }
    }
}

fn add_mouse_delta(total: &mut f64, delta: f64) {
    if delta.is_finite() {
        // Native deltas originate from f32 coordinates. Keep arbitrary
        // supplied events within the same finite range before scaling.
        let limit = f64::from(f32::MAX);
        *total = (*total + delta).clamp(-limit, limit);
    }
}

#[cfg(test)]
mod tests {
    fn gamepad_map() -> ActionMap {
        serde_json::from_value(json!({
            "move": {"kind":{"type":"axis1d","negative":["s"],"positive":["w"],"gamepad":"left_x"}},
            "look": {"kind":{"type":"axis1d","negative":[],"positive":[],"gamepad":"right_x"}},
            "jump": {"kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]}}
        }))
        .unwrap()
    }

    #[test]
    fn scene_switch_rearms_held_sticks_and_triggers_only_after_neutral() {
        let mut actions = gamepad_map();
        actions.insert(
            "zoom".into(),
            serde_json::from_value(json!({
                "kind":{"type":"axis1d","negative":[],"positive":[],"gamepad":"left_trigger"}
            }))
            .unwrap(),
        );
        let new_latch = || KeyEventAccumulator::new(actions.clone()).unwrap();
        let mut input = new_latch();
        input.set_settings(InputSettings {
            gamepad_dead_zone: 0.3,
            ..Default::default()
        });
        let push = |input: &mut KeyEventAccumulator, events| {
            input.gamepad_frame(&GamepadFrame {
                connected: true,
                events,
                ..Default::default()
            });
        };
        let read = |input: &mut KeyEventAccumulator, id| match input.take_snapshot().get(id) {
            Some(ActionValue::Axis1d { value }) => *value,
            _ => panic!("expected a gamepad axis"),
        };
        push(
            &mut input,
            vec![
                GamepadEvent::Axis(GamepadAxis::LeftX, 1.0),
                GamepadEvent::Axis(GamepadAxis::LeftTrigger, 1.0),
            ],
        );
        assert_eq!(read(&mut input, "move"), 1.0);
        assert_eq!(read(&mut input, "zoom"), 1.0);

        input.switch_scene(new_latch());
        assert!(input.take_devices().gamepad_connected);
        assert_eq!(read(&mut input, "move"), 0.0);
        assert_eq!(read(&mut input, "zoom"), 0.0);
        push(
            &mut input,
            vec![
                GamepadEvent::Axis(GamepadAxis::RightX, 1.0),
                GamepadEvent::Axis(GamepadAxis::LeftX, -1.0),
            ],
        );
        assert_eq!(read(&mut input, "look"), 1.0);
        assert_eq!(read(&mut input, "move"), 0.0);

        input.switch_scene(new_latch());
        push(
            &mut input,
            vec![
                GamepadEvent::Axis(GamepadAxis::LeftX, -0.25),
                GamepadEvent::Axis(GamepadAxis::LeftTrigger, 0.25),
            ],
        );
        assert_eq!(read(&mut input, "move"), 0.0);
        assert_eq!(read(&mut input, "zoom"), 0.0);
        push(
            &mut input,
            vec![
                GamepadEvent::Axis(GamepadAxis::LeftX, -1.0),
                GamepadEvent::Axis(GamepadAxis::LeftTrigger, 1.0),
            ],
        );
        assert_eq!(read(&mut input, "move"), -1.0);
        assert_eq!(read(&mut input, "zoom"), 1.0);
        assert_eq!(read(&mut input, "look"), 0.0);
    }

    #[test]
    fn gamepad_dead_zone_clamps_with_keys_and_reconnects_without_stale_input() {
        let mut input = KeyEventAccumulator::new(gamepad_map()).unwrap();
        let read = |input: &mut KeyEventAccumulator, id| match input.take_snapshot().get(id) {
            Some(ActionValue::Axis1d { value }) => *value,
            _ => panic!("expected an axis"),
        };
        let axes = |value| GamepadFrame {
            connected: true,
            events: vec![GamepadEvent::Axis(GamepadAxis::LeftX, value)],
            ..Default::default()
        };
        input.gamepad_frame(&axes(0.12));
        assert_eq!(read(&mut input, "move"), 0.0);
        input.gamepad_frame(&axes(0.575));
        assert!((read(&mut input, "move") - 0.5).abs() < 1e-6);
        input.key_event(InputKey::W, true);
        assert_eq!(read(&mut input, "move"), 1.0);
        input.gamepad_frame(&axes(-0.575));
        assert!((read(&mut input, "move") - 0.5).abs() < 1e-6);
        input.gamepad_frame(&GamepadFrame {
            connected: true,
            events: vec![GamepadEvent::Button(GamepadButton::South, true)],
            ..Default::default()
        });
        assert!(input.take_devices().gamepad_connected);
        input.gamepad_frame(&GamepadFrame::default());
        let detached = input.take_snapshot();
        assert_eq!(
            detached.get("move"),
            Some(&ActionValue::Axis1d { value: 1.0 })
        );
        assert_eq!(
            detached.get("jump"),
            Some(&ActionValue::Button(ButtonState {
                held: false,
                pressed: true,
                released: true,
            }))
        );
        assert!(!input.take_devices().gamepad_connected);
        input.key_event(InputKey::W, false);
        input.gamepad_frame(&axes(-1.0));
        assert_eq!(read(&mut input, "move"), -1.0);
        assert!(input.take_devices().gamepad_connected);
    }

    #[test]
    fn binding_capture_commit_cancel_reset_and_reconnect_preserve_independent_controls() {
        let map = gamepad_map();
        let mut input = KeyEventAccumulator::new(map.clone()).unwrap();
        let target = |action: &str| {
            BindingCommand::Capture(CaptureTarget {
                action: action.into(),
                slot: 1,
            })
        };
        let pad = |event| GamepadFrame {
            connected: true,
            events: vec![event],
            ..Default::default()
        };
        input.key_event(InputKey::W, true);
        input.binding_command(target("jump"));
        input.gamepad_frame(&pad(GamepadEvent::Button(GamepadButton::East, true)));
        let proposal = input.take_devices().binding_change.unwrap();
        assert_eq!(
            proposal.source,
            BindingSource::GamepadButton(GamepadButton::East)
        );
        assert_eq!(
            input.map(),
            &map,
            "the authored binding is active until commit"
        );
        assert_eq!(
            input.take_snapshot().get("jump"),
            Some(&ActionValue::Button(ButtonState::default()))
        );
        input.commit_binding_change(proposal);
        let current = input.effective_bindings();
        assert_eq!(
            current.sources("jump").unwrap(),
            [
                BindingSource::GamepadButton(GamepadButton::East),
                BindingSource::GamepadButton(GamepadButton::South)
            ]
        );
        assert_eq!(
            input.take_snapshot().get("move"),
            Some(&ActionValue::Axis1d { value: 1.0 })
        );
        input.gamepad_frame(&pad(GamepadEvent::Button(GamepadButton::East, false)));
        input.gamepad_frame(&pad(GamepadEvent::Button(GamepadButton::East, true)));
        assert!(
            matches!(input.take_snapshot().get("jump"), Some(ActionValue::Button(state)) if state.pressed)
        );

        input.binding_command(target("jump"));
        input.cancel();
        input.key_event(InputKey::F, true);
        assert!(input.take_devices().binding_change.is_none());
        assert_ne!(input.map(), &map);
        input.binding_command(BindingCommand::Reset);
        assert_eq!(input.map(), &map);

        input.set_settings(InputSettings {
            gamepad_dead_zone: 0.8,
            ..Default::default()
        });
        input.binding_command(target("look"));
        for value in [0.4, 0.6, 0.85] {
            input.gamepad_frame(&pad(GamepadEvent::Axis(GamepadAxis::LeftY, value)));
        }
        let high = input.take_devices().binding_change.unwrap();
        assert_eq!(high.source, BindingSource::GamepadAxis(GamepadAxis::LeftY));
        input.commit_binding_change(high);
        assert_eq!(
            input.take_snapshot().get("look"),
            Some(&ActionValue::Axis1d { value: 0.0 })
        );
        input.gamepad_frame(&GamepadFrame::default());
        input.gamepad_frame(&pad(GamepadEvent::Axis(GamepadAxis::LeftY, -1.0)));
        assert_eq!(
            input.take_snapshot().get("look"),
            Some(&ActionValue::Axis1d { value: -1.0 })
        );
    }

    #[test]
    fn mouse_motion_is_scaled_and_summed_for_exactly_one_tick() {
        let mut actions = ActionMap::new();
        for (id, source, sensitivity) in [
            ("x", MouseAxis::X, 0.5),
            ("y", MouseAxis::Y, -2.0),
            ("scroll", MouseAxis::Scroll, 1.0),
        ] {
            actions.insert(
                id.to_owned(),
                ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: None,
                    kind: ActionKind::Axis1d {
                        negative: vec![InputKey::A],
                        positive: vec![InputKey::D],
                        mouse: Some(source),
                        gamepad: None,
                        sensitivity,
                    },
                },
            );
        }
        let mut input = KeyEventAccumulator::new(actions.clone()).unwrap();
        input.mouse_motion(3.0, 1.5);
        input.mouse_motion(-0.5, -1.0);
        input.mouse_scroll(0.25);
        input.mouse_scroll(0.5);
        input.key_event(InputKey::D, true);
        let frame = input.take_snapshot().into_frame();
        assert_eq!(frame.0["x"], ActionValue::Axis1d { value: 2.25 });
        assert_eq!(frame.0["y"], ActionValue::Axis1d { value: 0.0 });
        assert_eq!(frame.0["scroll"], ActionValue::Axis1d { value: 1.75 });
        assert!(frame.validate_against(&actions).is_ok());
        assert!(input
            .take_snapshot()
            .iter()
            .all(|(_, value)| *value == ActionValue::Axis1d { value: 1.0 }));
        input.mouse_motion(2.5, 0.0);
        input.cancel();
        assert!(input
            .take_snapshot()
            .iter()
            .all(|(_, value)| *value == ActionValue::Axis1d { value: 0.0 }));
    }

    #[test]
    fn right_mouse_press_survives_one_tick_and_releases_in_order() {
        let actions = serde_json::from_value(json!({
            "aim": {"kind":{"type":"button","keys":[],"mouse_buttons":["right"]}}
        }))
        .unwrap();
        let mut input = KeyEventAccumulator::new(actions).unwrap();
        let sample = |input: &mut KeyEventAccumulator| input.take_snapshot().get("aim").cloned();
        input.physical_event(PhysicalInput::Mouse(MouseButton::Right), true);
        assert_eq!(
            sample(&mut input),
            Some(ActionValue::Button(ButtonState {
                held: true,
                pressed: true,
                released: false
            }))
        );
        assert_eq!(
            sample(&mut input),
            Some(ActionValue::Button(ButtonState {
                held: true,
                pressed: false,
                released: false
            }))
        );
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), false);
        assert_eq!(
            sample(&mut input),
            Some(ActionValue::Button(ButtonState {
                held: true,
                pressed: false,
                released: false
            }))
        );
        input.physical_event(PhysicalInput::Mouse(MouseButton::Right), false);
        assert_eq!(
            sample(&mut input),
            Some(ActionValue::Button(ButtonState {
                held: false,
                pressed: false,
                released: true
            }))
        );
    }

    #[test]
    fn legacy_primary_mouse_and_keys_are_one_button_across_release_and_scene_switch() {
        use crate::component_scene::ComponentScene;
        let empty = crate::Session::new(crate::Scene::empty("legacy-input")).unwrap();
        let scene = ComponentScene::from_legacy(&empty).unwrap();
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let mut document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        document["scene"]["actions"] = json!({
            "signal":{"kind":{"type":"button","keys":["a"],"primary_mouse":true}}
        });
        let bytes = serde_json::to_vec(&document).unwrap();
        let actions = ComponentScene::read_json(bytes.as_slice()).unwrap().actions;
        assert_eq!(
            serde_json::to_value(&actions["signal"]).unwrap(),
            json!({
                "kind":{"type":"button","keys":["a"],"mouse_buttons":["left"]}
            })
        );
        let mut input = KeyEventAccumulator::new(actions.clone()).unwrap();
        let sample = |input: &mut KeyEventAccumulator| match input.take_snapshot().get("signal") {
            Some(ActionValue::Button(state)) => *state,
            _ => panic!("expected signal Button"),
        };
        input.key_event(InputKey::A, true);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                held: true,
                pressed: true,
                released: false
            }
        );
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), true);
        input.key_event(InputKey::A, false);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                held: true,
                ..ButtonState::default()
            }
        );
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), false);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                released: true,
                ..ButtonState::default()
            }
        );

        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), true);
        input.switch_scene(KeyEventAccumulator::new(actions).unwrap());
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), false);
        assert_eq!(sample(&mut input), ButtonState::default());
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), true);
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), false);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                pressed: true,
                released: true,
                held: false
            }
        );
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), true);
        input.cancel();
        input.physical_event(PhysicalInput::Mouse(MouseButton::Left), false);
        assert_eq!(sample(&mut input), ButtonState::default());
    }

    use super::*;
    use serde_json::json;

    fn button(keys: Vec<InputKey>) -> ActionDefinition {
        ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: None,
            kind: ActionKind::Button {
                keys,
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
        }
    }

    fn map() -> ActionMap {
        BTreeMap::from([
            ("fire".into(), button(vec![InputKey::A, InputKey::B])),
            ("shared".into(), button(vec![InputKey::A])),
            (
                "move".into(),
                ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: Some("Traverse".into()),
                    kind: ActionKind::Axis1d {
                        negative: vec![InputKey::ArrowLeft],
                        positive: vec![InputKey::ArrowRight],
                        mouse: None,
                        gamepad: None,
                        sensitivity: 1.0,
                    },
                },
            ),
        ])
    }

    #[test]
    fn held_button_neither_presses_nor_releases_on_scene_switch() {
        let actions = BTreeMap::from([("start".into(), button(vec![InputKey::Enter]))]);
        let mut input = KeyEventAccumulator::new(actions.clone()).unwrap();
        input.key_event(InputKey::Enter, true);
        input.switch_scene(KeyEventAccumulator::new(actions.clone()).unwrap());
        input.key_event(InputKey::Enter, true);
        input.key_event(InputKey::Enter, false);
        let neutral = ValidatedActionFrame::neutral(&actions).unwrap();
        assert_eq!(input.take_snapshot(), neutral);
        input.key_event(InputKey::Enter, true);
        assert_ne!(input.take_snapshot(), neutral);
    }

    #[test]
    fn authored_actions_enforce_local_bounds_and_strict_logical_keys() {
        for key in InputKey::ALL {
            assert_eq!(InputKey::from_logical_name(key.logical_name()), Some(*key));
            assert_eq!(
                serde_json::from_str::<InputKey>(&serde_json::to_string(key).unwrap()).unwrap(),
                *key
            );
        }
        assert_eq!(InputKey::from_logical_name("PhysicalKeyA"), None);
        assert!(validate_action_map(&ActionMap::new()).is_ok());
        assert!(validate_action_map(&map()).is_ok()); // Cross-action sharing.
        assert!(validate_action_map(&BTreeMap::from([(
            "unbound".into(),
            ActionDefinition::default()
        )]))
        .is_ok());
        for definition in [
            button(vec![InputKey::A, InputKey::A]),
            button(vec![InputKey::Escape]),
            button(vec![InputKey::Tab]),
            button(
                InputKey::ALL
                    .iter()
                    .copied()
                    .filter(|key| !matches!(key, InputKey::Escape | InputKey::Tab))
                    .take(MAX_KEYS_PER_ACTION + 1)
                    .collect(),
            ),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Axis1d {
                    negative: vec![InputKey::A],
                    positive: vec![InputKey::A],
                    mouse: None,
                    gamepad: None,
                    sensitivity: 1.0,
                },
            },
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: Some(" invalid ".into()),
                ..ActionDefinition::default()
            },
        ] {
            let invalid = BTreeMap::from([("action".into(), definition)]);
            assert!(validate_action_map(&invalid).is_err());
            assert!(KeyEventAccumulator::new(invalid).is_err());
        }
        let at_limit = button(
            InputKey::ALL
                .iter()
                .copied()
                .filter(|key| !matches!(key, InputKey::Escape | InputKey::Tab))
                .take(MAX_KEYS_PER_ACTION)
                .collect(),
        );
        assert!(validate_action_map(&BTreeMap::from([("at-limit".into(), at_limit)])).is_ok());
        let mut capacity: ActionMap = (0..MAX_ACTIONS)
            .map(|index| (format!("a{index}"), ActionDefinition::default()))
            .collect();
        assert!(validate_action_map(&capacity).is_ok());
        capacity.insert("overflow".into(), ActionDefinition::default());
        let error = validate_action_map(&capacity).unwrap_err().to_string();
        assert!(error.contains("MAX_ACTIONS"), "{error}");
        let hundred: ActionMap = (0..100)
            .map(|index| (format!("action-{index}"), ActionDefinition::default()))
            .collect();
        assert!(validate_action_map(&hundred).is_ok());
        let keys = InputKey::ALL
            .iter()
            .copied()
            .filter(|key| !matches!(key, InputKey::Escape | InputKey::Tab))
            .take(MAX_KEYS_PER_ACTION + 1)
            .collect();
        let error = validate_action_map(&BTreeMap::from([("keys".into(), button(keys))]))
            .unwrap_err()
            .to_string();
        assert!(error.contains("MAX_KEYS_PER_ACTION"), "{error}");
        assert!(validate_action_map(&BTreeMap::from([(
            "bad id".into(),
            ActionDefinition::default()
        )]))
        .is_err());
        for invalid in [
            json!({"kind":{"type":"button","keys":[],"physical":true}}),
            json!({"kind":{"type":"button","keys":["unknown"]}}),
            json!({"kind":{"type":"button"}}),
            json!({"kind":{"type":"button","keys":[]},"extra":null}),
        ] {
            assert!(serde_json::from_value::<ActionDefinition>(invalid).is_err());
        }
        for (key, wire) in [
            (InputKey::A, "a"),
            (InputKey::Digit0, "0"),
            (InputKey::ArrowLeft, "arrow_left"),
            (InputKey::PageDown, "page_down"),
            (InputKey::F12, "f12"),
        ] {
            assert_eq!(serde_json::to_value(key).unwrap(), json!(wire));
            assert_eq!(
                serde_json::from_value::<InputKey>(json!(wire)).unwrap(),
                key
            );
        }
    }

    #[test]
    fn supplied_frames_validate_before_admission_and_fill_neutral() {
        let duplicate =
            r#"{"fire":{"type":"axis1d","value":0},"fire":{"type":"axis1d","value":1}}"#;
        assert!(
            serde_json::from_str::<ActionFrame>(duplicate).is_err(),
            "duplicate frame IDs must not overwrite"
        );
        let too_many: BTreeMap<_, _> = (0..=MAX_ACTIONS)
            .map(|n| (format!("a{n}"), ActionValue::Axis1d { value: 0.0 }))
            .collect();
        assert!(
            serde_json::from_value::<ActionFrame>(serde_json::to_value(&too_many).unwrap())
                .is_err(),
            "reject oversized frames during decode"
        );
        let actions = map();
        let raw: ActionFrame = serde_json::from_value(json!({
            "fire":{"type":"button","held":false,"pressed":true,"released":true},
            "move":{"type":"axis1d","value":-1}
        }))
        .unwrap();
        assert!(raw.validate_only_against(&actions).is_ok());
        let frame = raw.validate_against(&actions).unwrap();
        assert_eq!(frame.len(), 3);
        assert_eq!(
            frame.get("shared"),
            Some(&ActionValue::Button(ButtonState::default()))
        );
        assert_eq!(
            frame.get("move"),
            Some(&ActionValue::Axis1d { value: -1.0 })
        );
        assert_eq!(
            frame.get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: false,
                pressed: true,
                released: true
            }))
        );
        for invalid in [
            json!({"unknown":{"type":"axis1d","value":0}}),
            json!({"fire":{"type":"axis1d","value":0}}),
            json!({"move":{"type":"axis1d","value":-2}}),
            json!({"move":{"type":"axis1d","value":2}}),
            json!({"move":{"type":"axis1d","value":0.5}}),
        ] {
            let raw: ActionFrame = serde_json::from_value(invalid).unwrap();
            let error = raw.validate_only_against(&actions).unwrap_err();
            assert_eq!(
                error.to_string(),
                raw.validate_against(&actions).unwrap_err().to_string()
            );
        }
        // Public callers can construct values that the wire decoder rejects.
        for raw in [
            ActionFrame(too_many),
            ActionFrame(BTreeMap::from([(
                "bad id".into(),
                ActionValue::Button(ButtonState::default()),
            )])),
        ] {
            let error = raw.validate_only_against(&actions).unwrap_err();
            assert_eq!(
                error.to_string(),
                raw.validate_against(&actions).unwrap_err().to_string()
            );
        }
        for invalid in [
            json!({"move":{"type":"axis1d","value":0,"extra":null}}),
            json!({"fire":{"type":"button","held":false,"pressed":false,"released":false,"extra":true}}),
        ] {
            assert!(serde_json::from_value::<ActionFrame>(invalid).is_err());
        }
        let invalid_map = BTreeMap::from([("reserved".into(), button(vec![InputKey::Tab]))]);
        let raw = ActionFrame::default();
        let error = raw.validate_only_against(&invalid_map).unwrap_err();
        assert_eq!(
            error.to_string(),
            raw.validate_against(&invalid_map).unwrap_err().to_string()
        );
        assert_eq!(
            ValidatedActionFrame::neutral(&actions).unwrap().get("move"),
            Some(&ActionValue::Axis1d { value: 0.0 })
        );
    }

    #[test]
    fn event_admission_coalesces_or_edges_and_cancels_without_release() {
        let mut actions = map();
        actions.insert(
            "a-axis".into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Axis1d {
                    negative: vec![InputKey::Z],
                    positive: vec![InputKey::C],
                    mouse: None,
                    gamepad: None,
                    sensitivity: 1.0,
                },
            },
        );
        actions.insert("idle".into(), button(vec![InputKey::C]));
        actions.insert("z-button".into(), button(vec![InputKey::C]));
        // Axis IDs precede and interleave Buttons. The unaffected middle
        // Button must still advance the ordered edge traversal for shared A.
        let mut input = KeyEventAccumulator::new(actions).unwrap();
        input.key_event(InputKey::A, true);
        input.key_event(InputKey::A, true); // Autorepeat.
        let first = input.take_snapshot();
        assert_eq!(
            first.get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: true,
                pressed: true,
                released: false
            }))
        );
        assert_eq!(first.get("shared"), first.get("fire"));
        input.key_event(InputKey::B, true);
        input.key_event(InputKey::A, false);
        let held = input.take_snapshot();
        assert_eq!(
            held.get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: true,
                pressed: false,
                released: false
            }))
        );
        assert_eq!(
            held.get("shared"),
            Some(&ActionValue::Button(ButtonState {
                held: false,
                pressed: false,
                released: true
            }))
        );
        input.key_event(InputKey::B, false); // Event after take belongs to next tick.
        assert_eq!(
            input.take_snapshot().get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: false,
                pressed: false,
                released: true
            }))
        );
        for key in [InputKey::A, InputKey::A] {
            input.key_event(key, true);
            input.key_event(key, false);
        }
        let tap = input.take_snapshot();
        assert_eq!(
            tap.get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: false,
                pressed: true,
                released: true
            }))
        );
        assert_eq!(
            input.take_snapshot(),
            ValidatedActionFrame::neutral(input.map()).unwrap()
        );
        input.key_event(InputKey::C, true);
        input.key_event(InputKey::C, false);
        let tap = input.take_snapshot();
        for id in ["idle", "z-button"] {
            assert_eq!(
                tap.get(id),
                Some(&ActionValue::Button(ButtonState {
                    held: false,
                    pressed: true,
                    released: true,
                }))
            );
        }
        assert_eq!(tap.get("a-axis"), Some(&ActionValue::Axis1d { value: 0.0 }));
        assert_eq!(
            input.take_snapshot(),
            ValidatedActionFrame::neutral(input.map()).unwrap()
        );
        for (left, right, expected) in [
            (true, false, -1),
            (true, true, 0),
            (false, true, 1),
            (false, false, 0),
        ] {
            input.key_event(InputKey::ArrowLeft, left);
            input.key_event(InputKey::ArrowRight, right);
            assert_eq!(
                input.take_snapshot().get("move"),
                Some(&ActionValue::Axis1d {
                    value: f64::from(expected)
                })
            );
        }
        input.key_event(InputKey::A, true);
        input.cancel();
        assert_eq!(
            input.take_snapshot(),
            ValidatedActionFrame::neutral(input.map()).unwrap()
        );
        input.key_event(InputKey::A, false); // Late key-up after cancellation is neutral.
        input.key_event(InputKey::Escape, true); // Unbound/reserved never retained.
        assert_eq!(
            input.take_snapshot(),
            ValidatedActionFrame::neutral(input.map()).unwrap()
        );
        input.key_event(InputKey::A, true);
        assert_eq!(
            input.take_snapshot().get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: true,
                pressed: true,
                released: false
            }))
        );
        assert_eq!(
            input.take_snapshot().get("fire"),
            Some(&ActionValue::Button(ButtonState {
                held: true,
                pressed: false,
                released: false
            }))
        );
    }
}
