//! Bounded authored logical-key actions and pure, per-admission runtime input.
//!
//! This module has no UI, clock, thread or render-scene state. Hosts decide
//! whether an event belongs to gameplay and when a tick admits a snapshot.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{validate_id, validate_name, SceneError};

pub const MAX_ACTIONS: usize = 256;
pub const MAX_KEYS_PER_ACTION: usize = 16;

/// Authored definitions in stable ID order. Validate at every ingestion boundary.
pub type ActionMap = BTreeMap<String, ActionDefinition>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDefinition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub kind: ActionKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActionKind {
    Button {
        keys: Vec<InputKey>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        primary_mouse: bool,
    },
    Axis1d {
        negative: Vec<InputKey>,
        positive: Vec<InputKey>,
    },
}

impl Default for ActionKind {
    fn default() -> Self {
        Self::Button {
            keys: Vec::new(),
            primary_mouse: false,
        }
    }
}

impl ActionKind {
    pub fn uses_primary_mouse(&self) -> bool {
        matches!(
            self,
            Self::Button {
                primary_mouse: true,
                ..
            }
        )
    }

    fn keys(&self) -> impl Iterator<Item = InputKey> + '_ {
        let (first, second) = match self {
            Self::Button { keys, .. } => (keys.as_slice(), &[][..]),
            Self::Axis1d { negative, positive } => (negative.as_slice(), positive.as_slice()),
        };
        first.iter().chain(second).copied()
    }

    fn neutral(&self) -> ActionValue {
        match self {
            Self::Button { .. } => ActionValue::Button(ButtonState::default()),
            Self::Axis1d { .. } => ActionValue::Axis1d { value: 0 },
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
            pub fn logical_name(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }
            pub fn from_logical_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)* _ => None }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActionValue {
    Button(ButtonState),
    Axis1d { value: i8 },
}

/// Sparse supplied input. Object keys are action IDs, not additional fields;
/// only validation against a map can produce an executable frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ActionFrame(pub BTreeMap<String, ActionValue>);

impl<'de> Deserialize<'de> for ActionFrame {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FrameVisitor;
        impl<'de> Visitor<'de> for FrameVisitor {
            type Value = ActionFrame;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an input frame with at most32 unique stable action IDs")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                if map.size_hint().is_some_and(|count| count > MAX_ACTIONS) {
                    return Err(A::Error::custom("input frame exceeds32 actions"));
                }
                let mut values = BTreeMap::new();
                while let Some(id) = map.next_key::<String>()? {
                    validate_id(&id).map_err(A::Error::custom)?;
                    if values.contains_key(&id) {
                        return Err(A::Error::custom(format!(
                            "duplicate input frame action '{id}'"
                        )));
                    }
                    if values.len() == MAX_ACTIONS {
                        return Err(A::Error::custom("input frame exceeds32 actions"));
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
        if self.0.len() > MAX_ACTIONS {
            return Err(SceneError::Invalid(format!(
                "input frame permits at most {MAX_ACTIONS} actions (MAX_ACTIONS)"
            )));
        }
        for (id, value) in &self.0 {
            validate_id(id)?;
            let definition = actions.get(id).ok_or_else(|| {
                SceneError::Invalid(format!("input frame contains unknown action '{id}'"))
            })?;
            match (&definition.kind, value) {
                (ActionKind::Button { .. }, ActionValue::Button(_)) => {}
                (ActionKind::Axis1d { .. }, ActionValue::Axis1d { value }) => {
                    if !(-1..=1).contains(value) {
                        return Err(SceneError::Invalid(format!(
                            "action '{id}' axis value must be -1, 0 or 1"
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
            values: actions
                .iter()
                .map(|(id, definition)| {
                    (
                        id.clone(),
                        self.0
                            .get(id)
                            .copied()
                            .unwrap_or_else(|| definition.kind.neutral()),
                    )
                })
                .collect(),
        })
    }
}

/// Complete immutable input for one admitted tick. There is deliberately no
/// Deserialize or public unchecked constructor; runtime boundaries must validate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ValidatedActionFrame {
    values: BTreeMap<String, ActionValue>,
}

impl ValidatedActionFrame {
    pub fn neutral(actions: &ActionMap) -> Result<Self, SceneError> {
        ActionFrame::default().validate_against(actions)
    }

    /// Move values into a supplied frame for validation at a different runtime
    /// boundary, without cloning IDs. This does not carry map/run authority.
    pub fn into_frame(self) -> ActionFrame {
        ActionFrame(self.values)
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
struct ButtonEdges {
    pressed: bool,
    released: bool,
}

/// Pure bounded event accumulator. Hosts must cancel on ownership/focus loss,
/// pause/reset/stop or map invalidation, and admit fresh events after resuming.
/// Replacing a map requires a newly validated accumulator, not live remapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PhysicalInput {
    Key(InputKey),
    PrimaryMouse,
}

pub fn has_primary_mouse(actions: &ActionMap) -> bool {
    actions
        .values()
        .any(|action| action.kind.uses_primary_mouse())
}

#[derive(Debug)]
pub struct KeyEventAccumulator {
    actions: ActionMap,
    held: BTreeSet<InputKey>,
    primary_mouse: bool,
    suppress_primary_mouse: bool,
    suppress_until_release: BTreeSet<InputKey>,
    // Exactly the Button IDs from the immutable actions map, in the same
    // BTreeMap order. Both traversals below assert this private invariant.
    edges: BTreeMap<String, ButtonEdges>,
}

impl KeyEventAccumulator {
    pub fn new(actions: ActionMap) -> Result<Self, SceneError> {
        validate_action_map(&actions)?;
        let edges = actions
            .iter()
            .filter(|(_, action)| matches!(action.kind, ActionKind::Button { .. }))
            .map(|(id, _)| (id.clone(), ButtonEdges::default()))
            .collect();
        Ok(Self {
            actions,
            held: BTreeSet::new(),
            primary_mouse: false,
            suppress_primary_mouse: false,
            suppress_until_release: BTreeSet::new(),
            edges,
        })
    }

    pub fn map(&self) -> &ActionMap {
        &self.actions
    }

    /// Install a new scene's validated map and suppress edges from keys held
    /// across the boundary, until those keys are physically released.
    pub fn switch_scene(&mut self, mut next: Self) {
        next.suppress_until_release
            .append(&mut self.suppress_until_release);
        next.suppress_until_release.append(&mut self.held);
        next.suppress_primary_mouse |= self.primary_mouse || self.suppress_primary_mouse;
        *self = next;
    }

    /// Admit one logical key transition. Unbound keys and repeated press/release
    /// events are ignored; autorepeat cannot create another pressed edge while
    /// held. Hosts must discard backend repeat events, especially after cancel:
    /// a repeated down is not fresh physical admission to a new ownership epoch.
    pub fn key_event(&mut self, key: InputKey, pressed: bool) {
        self.physical_event(PhysicalInput::Key(key), pressed);
    }

    pub fn physical_event(&mut self, input: PhysicalInput, pressed: bool) {
        let key = match input {
            PhysicalInput::Key(key) => key,
            PhysicalInput::PrimaryMouse => {
                self.primary_event(pressed);
                return;
            }
        };
        if self.suppress_until_release.contains(&key) {
            if !pressed {
                self.suppress_until_release.remove(&key);
            }
            return;
        }
        if self.held.contains(&key) == pressed
            || !self
                .actions
                .values()
                .any(|action| action.kind.keys().any(|bound| bound == key))
        {
            return;
        }
        let mut edge_entries = self.edges.iter_mut();
        for (id, keys, primary_mouse) in
            self.actions
                .iter()
                .filter_map(|(id, action)| match &action.kind {
                    ActionKind::Button {
                        keys,
                        primary_mouse,
                    } => Some((id, keys, *primary_mouse)),
                    ActionKind::Axis1d { .. } => None,
                })
        {
            let (edge_id, edges) = edge_entries.next().expect("every Button has an edge entry");
            assert_eq!(id, edge_id, "Button/edge maps preserve identical ID order");
            if !keys.contains(&key) || primary_mouse && self.primary_mouse {
                continue;
            }
            let before = keys.iter().any(|bound| self.held.contains(bound));
            let after = keys.iter().any(|bound| {
                if *bound == key {
                    pressed
                } else {
                    self.held.contains(bound)
                }
            });
            edges.pressed |= !before && after;
            edges.released |= before && !after;
        }
        assert!(
            edge_entries.next().is_none(),
            "only Buttons have edge entries"
        );
        if pressed {
            self.held.insert(key);
        } else {
            self.held.remove(&key);
        }
    }

    fn primary_event(&mut self, pressed: bool) {
        if self.suppress_primary_mouse {
            if !pressed {
                self.suppress_primary_mouse = false;
            }
            return;
        }
        if self.primary_mouse == pressed {
            return;
        }
        let mut edge_entries = self.edges.values_mut();
        for action in self.actions.values() {
            if let ActionKind::Button {
                keys,
                primary_mouse,
            } = &action.kind
            {
                let edges = edge_entries.next().expect("every Button has an edge entry");
                if *primary_mouse && !keys.iter().any(|key| self.held.contains(key)) {
                    edges.pressed |= pressed;
                    edges.released |= !pressed;
                }
            }
        }
        self.primary_mouse = pressed;
    }

    /// Admit one immutable snapshot, clearing only pending edges. Held keys
    /// survive catch-up ticks; any later event belongs to the next snapshot.
    pub fn take_snapshot(&mut self) -> ValidatedActionFrame {
        let mut edge_entries = self.edges.iter_mut();
        let values = self
            .actions
            .iter()
            .map(|(id, action)| {
                let value = match &action.kind {
                    ActionKind::Button {
                        keys,
                        primary_mouse,
                    } => {
                        let (edge_id, edges) =
                            edge_entries.next().expect("every Button has an edge entry");
                        assert_eq!(id, edge_id, "Button/edge maps preserve identical ID order");
                        let edges = std::mem::take(edges);
                        ActionValue::Button(ButtonState {
                            held: *primary_mouse && self.primary_mouse
                                || keys.iter().any(|key| self.held.contains(key)),
                            pressed: edges.pressed,
                            released: edges.released,
                        })
                    }
                    ActionKind::Axis1d { negative, positive } => {
                        let negative = negative.iter().any(|key| self.held.contains(key));
                        let positive = positive.iter().any(|key| self.held.contains(key));
                        ActionValue::Axis1d {
                            value: i8::from(positive) - i8::from(negative),
                        }
                    }
                };
                (id.clone(), value)
            })
            .collect();
        assert!(
            edge_entries.next().is_none(),
            "only Buttons have edge entries"
        );
        ValidatedActionFrame { values }
    }

    /// Drop held state and pending edges without synthesizing release actions.
    pub fn cancel(&mut self) {
        self.held.clear();
        self.primary_mouse = false;
        self.suppress_primary_mouse = false;
        self.suppress_until_release.clear();
        for edges in self.edges.values_mut() {
            *edges = ButtonEdges::default();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn primary_mouse_and_keys_are_one_button_across_release_and_scene_switch() {
        let definition = ActionDefinition {
            kind: ActionKind::Button {
                keys: vec![InputKey::A],
                primary_mouse: true,
            },
            ..ActionDefinition::default()
        };
        let actions = ActionMap::from([("signal".into(), definition)]);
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
        input.physical_event(PhysicalInput::PrimaryMouse, true);
        input.key_event(InputKey::A, false);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                held: true,
                ..ButtonState::default()
            }
        );
        input.physical_event(PhysicalInput::PrimaryMouse, false);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                released: true,
                ..ButtonState::default()
            }
        );

        input.physical_event(PhysicalInput::PrimaryMouse, true);
        input.switch_scene(KeyEventAccumulator::new(actions).unwrap());
        input.physical_event(PhysicalInput::PrimaryMouse, false);
        assert_eq!(sample(&mut input), ButtonState::default());
        input.physical_event(PhysicalInput::PrimaryMouse, true);
        input.physical_event(PhysicalInput::PrimaryMouse, false);
        assert_eq!(
            sample(&mut input),
            ButtonState {
                pressed: true,
                released: true,
                held: false
            }
        );
        input.physical_event(PhysicalInput::PrimaryMouse, true);
        input.cancel();
        input.physical_event(PhysicalInput::PrimaryMouse, false);
        assert_eq!(sample(&mut input), ButtonState::default());
    }

    use super::*;
    use serde_json::json;

    fn button(keys: Vec<InputKey>) -> ActionDefinition {
        ActionDefinition {
            label: None,
            kind: ActionKind::Button {
                keys,
                primary_mouse: false,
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
                    label: Some("Traverse".into()),
                    kind: ActionKind::Axis1d {
                        negative: vec![InputKey::ArrowLeft],
                        positive: vec![InputKey::ArrowRight],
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
                label: None,
                kind: ActionKind::Axis1d {
                    negative: vec![InputKey::A],
                    positive: vec![InputKey::A],
                },
            },
            ActionDefinition {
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
            .map(|n| (format!("a{n}"), ActionValue::Axis1d { value: 0 }))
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
        assert_eq!(frame.get("move"), Some(&ActionValue::Axis1d { value: -1 }));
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
            json!({"move":{"type":"axis1d","value":0.5}}),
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
            Some(&ActionValue::Axis1d { value: 0 })
        );
    }

    #[test]
    fn event_admission_coalesces_or_edges_and_cancels_without_release() {
        let mut actions = map();
        actions.insert(
            "a-axis".into(),
            ActionDefinition {
                label: None,
                kind: ActionKind::Axis1d {
                    negative: vec![InputKey::Z],
                    positive: vec![InputKey::C],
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
        assert_eq!(tap.get("a-axis"), Some(&ActionValue::Axis1d { value: 0 }));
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
                Some(&ActionValue::Axis1d { value: expected })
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
