//! Ordered session-only source slots. Each proposal is independent of the
//! authored scene and can be applied after the simulation commits a tick.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

use super::{
    ActionKind, ActionMap, GamepadAxis, GamepadButton, GamepadStick, InputKey, MouseAxis,
    MouseButton, PhysicalInput,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingSource {
    Key(InputKey),
    NegativeKey(InputKey),
    PositiveKey(InputKey),
    MouseButton(MouseButton),
    MouseAxis(MouseAxis),
    GamepadButton(GamepadButton),
    GamepadAxis(GamepadAxis),
    UpKey(InputKey),
    DownKey(InputKey),
    LeftKey(InputKey),
    RightKey(InputKey),
    GamepadStick(GamepadStick),
    /// Mouse X and Y together, for a 2D action.
    MouseMotion,
}

impl From<PhysicalInput> for BindingSource {
    fn from(value: PhysicalInput) -> Self {
        match value {
            PhysicalInput::Key(key) => Self::Key(key),
            PhysicalInput::Mouse(button) => Self::MouseButton(button),
            PhysicalInput::Gamepad(button) => Self::GamepadButton(button),
        }
    }
}

impl BindingSource {
    pub fn id(self) -> String {
        match self {
            Self::Key(key) => format!("key:{}", key.id()),
            Self::NegativeKey(key) => format!("negative:{}", key.id()),
            Self::PositiveKey(key) => format!("positive:{}", key.id()),
            Self::MouseButton(button) => format!(
                "mouse:{}",
                match button {
                    MouseButton::Left => "left",
                    MouseButton::Right => "right",
                    MouseButton::Middle => "middle",
                }
            ),
            Self::MouseAxis(axis) => format!(
                "mouse:{}",
                match axis {
                    MouseAxis::X => "x",
                    MouseAxis::Y => "y",
                    MouseAxis::Scroll => "scroll",
                }
            ),
            Self::GamepadButton(button) => format!("gamepad:{}", button.id()),
            Self::GamepadAxis(axis) => format!("gamepad:{}", axis.id()),
            Self::UpKey(key) => format!("up:{}", key.id()),
            Self::DownKey(key) => format!("down:{}", key.id()),
            Self::LeftKey(key) => format!("left:{}", key.id()),
            Self::RightKey(key) => format!("right:{}", key.id()),
            Self::GamepadStick(stick) => format!("stick:{}", stick.id()),
            Self::MouseMotion => "mouse:motion".into(),
        }
    }

    /// The name a game shows for this source, such as "Space", "Left Mouse"
    /// or "Gamepad South". English only.
    pub fn name(self) -> String {
        match self {
            Self::Key(key)
            | Self::NegativeKey(key)
            | Self::PositiveKey(key)
            | Self::UpKey(key)
            | Self::DownKey(key)
            | Self::LeftKey(key)
            | Self::RightKey(key) => key.logical_name().into(),
            Self::MouseButton(button) => match button {
                MouseButton::Left => "Left Mouse",
                MouseButton::Right => "Right Mouse",
                MouseButton::Middle => "Middle Mouse",
            }
            .into(),
            Self::MouseAxis(axis) => match axis {
                MouseAxis::X => "Mouse X",
                MouseAxis::Y => "Mouse Y",
                MouseAxis::Scroll => "Scroll Wheel",
            }
            .into(),
            Self::GamepadButton(button) => format!("Gamepad {}", button.label()),
            Self::GamepadAxis(axis) => axis.label().into(),
            Self::GamepadStick(stick) => stick.label().into(),
            Self::MouseMotion => "Mouse".into(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureTarget {
    pub action: String,
    /// Public slot numbers are one-based.
    pub slot: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BindingCommand {
    Capture(CaptureTarget),
    Reset,
}

/// An authored definition and the exact ordered slots captured against it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindingOverride {
    authored: super::ActionDefinition,
    sources: Vec<BindingSource>,
}

#[derive(Clone, Debug)]
pub struct SessionBindings {
    authored: Arc<ActionMap>,
    effective: Option<ActionMap>,
    slots: BTreeMap<String, Vec<BindingSource>>,
}

impl SessionBindings {
    pub fn new(actions: ActionMap) -> Self {
        Self {
            authored: Arc::new(actions),
            effective: None,
            slots: BTreeMap::new(),
        }
    }

    pub fn actions(&self) -> &ActionMap {
        self.effective.as_ref().unwrap_or(&self.authored)
    }

    pub fn sources(&self, action: &str) -> Option<Vec<BindingSource>> {
        if let Some(sources) = self.slots.get(action) {
            return Some(sources.clone());
        }
        let kind = &self.actions().get(action)?.kind;
        Some(match kind {
            ActionKind::Button {
                keys,
                mouse_buttons,
                gamepad_buttons,
            } => keys
                .iter()
                .copied()
                .map(BindingSource::Key)
                .chain(
                    mouse_buttons
                        .iter()
                        .copied()
                        .map(BindingSource::MouseButton),
                )
                .chain(
                    gamepad_buttons
                        .iter()
                        .copied()
                        .map(BindingSource::GamepadButton),
                )
                .collect(),
            ActionKind::Axis1d {
                negative,
                positive,
                mouse,
                gamepad,
                ..
            } => negative
                .iter()
                .copied()
                .map(BindingSource::NegativeKey)
                .chain(positive.iter().copied().map(BindingSource::PositiveKey))
                .chain(mouse.iter().copied().map(BindingSource::MouseAxis))
                .chain(gamepad.iter().copied().map(BindingSource::GamepadAxis))
                .collect(),
            ActionKind::Axis2d {
                up,
                down,
                left,
                right,
                stick,
                mouse,
                ..
            } => up
                .iter()
                .copied()
                .map(BindingSource::UpKey)
                .chain(down.iter().copied().map(BindingSource::DownKey))
                .chain(left.iter().copied().map(BindingSource::LeftKey))
                .chain(right.iter().copied().map(BindingSource::RightKey))
                .chain(mouse.then_some(BindingSource::MouseMotion))
                .chain(stick.iter().copied().map(BindingSource::GamepadStick))
                .collect(),
        })
    }

    pub fn can_capture(&self, action: &str, slot: usize) -> bool {
        slot > 0
            && self
                .sources(action)
                .is_some_and(|sources| slot <= sources.len() + 1)
    }

    pub fn inherit_compatible(&mut self, previous: &Self) {
        for (id, sources) in &previous.slots {
            if self.authored.get(id) != previous.authored.get(id) {
                continue;
            }
            let Some(definition) = previous.actions().get(id) else {
                continue;
            };
            let mut actions = self.actions().clone();
            actions.insert(id.clone(), definition.clone());
            if super::validate_action_map(&actions).is_ok() {
                self.effective = Some(actions);
                self.slots.insert(id.clone(), sources.clone());
            }
        }
    }

    pub fn saved_override(&self, action: &str) -> Option<BindingOverride> {
        let sources = self.slots.get(action)?;
        if self.reset().sources(action).as_ref() == Some(sources) {
            return None;
        }
        Some(BindingOverride {
            authored: self.authored.get(action)?.clone(),
            sources: sources.clone(),
        })
    }

    /// Apply a saved override only to the exact authored action it replaced.
    pub fn restore_override(&mut self, action: &str, saved: BindingOverride) {
        if self.authored.get(action) != Some(&saved.authored) {
            return;
        }
        let Some(authored_sources) = self.reset().sources(action) else {
            return;
        };
        if saved.sources.len() < authored_sources.len()
            || saved
                .sources
                .iter()
                .enumerate()
                .any(|(index, source)| match *source {
                    BindingSource::Key(key)
                    | BindingSource::NegativeKey(key)
                    | BindingSource::PositiveKey(key)
                    | BindingSource::UpKey(key)
                    | BindingSource::DownKey(key)
                    | BindingSource::LeftKey(key)
                    | BindingSource::RightKey(key)
                        if reserved(key) =>
                    {
                        authored_sources.get(index) != Some(source)
                    }
                    _ => false,
                })
        {
            return;
        }
        let Some(kind) = rebuild(&saved.authored.kind, &saved.sources) else {
            return;
        };
        let mut actions = self.actions().clone();
        actions.insert(
            action.to_owned(),
            super::ActionDefinition {
                kind,
                ..saved.authored
            },
        );
        if super::validate_action_map(&actions).is_ok() {
            self.effective = Some(actions);
            self.slots.insert(action.to_owned(), saved.sources);
        }
    }

    pub fn reset(&self) -> Self {
        Self {
            authored: Arc::clone(&self.authored),
            effective: None,
            slots: BTreeMap::new(),
        }
    }

    pub(super) fn propose(
        &self,
        target: &CaptureTarget,
        source: BindingSource,
    ) -> Option<BindingChange> {
        use BindingSource::*;
        let mut sources = self.sources(&target.action)?;
        let index = target.slot.checked_sub(1)?;
        let previous = sources.get(index).copied();
        let definition = self.actions().get(&target.action)?;
        let kind = match &definition.kind {
            ActionKind::Button { .. } => match source {
                Key(key) if !reserved(key) => source,
                MouseButton(_) | GamepadButton(_) => source,
                _ => return None,
            },
            ActionKind::Axis1d { .. } => match source {
                Key(key) if !reserved(key) => {
                    if matches!(previous, Some(NegativeKey(_))) {
                        NegativeKey(key)
                    } else {
                        PositiveKey(key)
                    }
                }
                MouseAxis(_) | GamepadAxis(_) => source,
                _ => return None,
            },
            // A key keeps the direction of the key it replaces; a new slot
            // has no direction, so it takes only a stick or the mouse.
            ActionKind::Axis2d { .. } => match source {
                Key(key) if !reserved(key) => match previous {
                    Some(UpKey(_)) => UpKey(key),
                    Some(DownKey(_)) => DownKey(key),
                    Some(LeftKey(_)) => LeftKey(key),
                    Some(RightKey(_)) => RightKey(key),
                    _ => return None,
                },
                GamepadAxis(axis) => GamepadStick(super::GamepadStick::of(axis)?),
                MouseAxis(super::MouseAxis::X | super::MouseAxis::Y) => MouseMotion,
                _ => return None,
            },
        };
        if index < sources.len() {
            sources[index] = kind;
        } else if index == sources.len() {
            sources.push(kind);
        } else {
            return None;
        }
        let mut actions = self.actions().clone();
        actions.get_mut(&target.action)?.kind = rebuild(&definition.kind, &sources)?;
        super::validate_action_map(&actions).ok()?;
        let mut slots = self.slots.clone();
        slots.insert(target.action.clone(), sources);
        Some(BindingChange {
            target: target.clone(),
            source: kind,
            bindings: Arc::new(Self {
                authored: Arc::clone(&self.authored),
                effective: Some(actions),
                slots,
            }),
        })
    }
}

fn reserved(key: InputKey) -> bool {
    matches!(key, InputKey::Escape | InputKey::Tab | InputKey::F11)
}

fn rebuild(template: &ActionKind, sources: &[BindingSource]) -> Option<ActionKind> {
    use BindingSource::*;
    match template {
        ActionKind::Button { .. } => {
            let mut keys = Vec::new();
            let mut mouse_buttons = Vec::new();
            let mut gamepad_buttons = Vec::new();
            for source in sources {
                match *source {
                    Key(key) => keys.push(key),
                    MouseButton(button) => mouse_buttons.push(button),
                    GamepadButton(button) => gamepad_buttons.push(button),
                    _ => return None,
                }
            }
            Some(ActionKind::Button {
                keys,
                mouse_buttons,
                gamepad_buttons,
            })
        }
        ActionKind::Axis1d { sensitivity, .. } => {
            let mut negative = Vec::new();
            let mut positive = Vec::new();
            let mut mouse = None;
            let mut gamepad = None;
            for source in sources {
                match *source {
                    NegativeKey(key) => negative.push(key),
                    PositiveKey(key) => positive.push(key),
                    MouseAxis(axis) if mouse.is_none() => mouse = Some(axis),
                    GamepadAxis(axis) if gamepad.is_none() => gamepad = Some(axis),
                    _ => return None,
                }
            }
            Some(ActionKind::Axis1d {
                negative,
                positive,
                mouse,
                gamepad,
                sensitivity: *sensitivity,
            })
        }
        ActionKind::Axis2d { sensitivity, .. } => {
            let (mut up, mut down, mut left, mut right) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let mut stick = None;
            let mut mouse = false;
            for source in sources {
                match *source {
                    UpKey(key) => up.push(key),
                    DownKey(key) => down.push(key),
                    LeftKey(key) => left.push(key),
                    RightKey(key) => right.push(key),
                    MouseMotion if !mouse => mouse = true,
                    GamepadStick(value) if stick.is_none() => stick = Some(value),
                    _ => return None,
                }
            }
            Some(ActionKind::Axis2d {
                up,
                down,
                left,
                right,
                stick,
                mouse,
                sensitivity: *sensitivity,
            })
        }
    }
}

#[derive(Clone, Debug)]
pub struct BindingChange {
    pub target: CaptureTarget,
    pub source: BindingSource,
    pub bindings: Arc<SessionBindings>,
}

#[derive(Clone, Debug, Default)]
pub struct InputDevices {
    pub gamepad_connected: bool,
    pub binding_change: Option<BindingChange>,
    /// The admitted snapshot's raw mouse X, Y and wheel movement, so mouse
    /// look turns by distance at any tick rate. Zero for supplied frames.
    pub mouse_motion: [f64; 3],
    /// The Game view's size in physical pixels while a window shows it,
    /// for converting between the screen and the world.
    pub game_screen: Option<[u32; 2]>,
    /// What a phone preview keeps clear along that screen's edges.
    pub safe_area: crate::game_ui::safe_area::SafeArea,
    /// The device in use, for a Canvas event dispatched while the game does
    /// not tick. `None` keeps the runtime's; a tick reads its frame instead.
    pub device: Option<super::InputDevice>,
}
