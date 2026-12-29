//! Several gamepads. A pad takes the lowest free of four slots when it
//! connects and keeps it until it disconnects. Each slot resolves every
//! Input Action from that pad's buttons, axes and sticks alone; the
//! existing reads keep the keyboard, the mouse and the first pad.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::de::{Error, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{
    gamepad::AXES, ActionKind, ActionMap, ActionValue, ButtonEdges, GamepadButton, GamepadEvent,
    GamepadFrame, KeyEventAccumulator, PhysicalInput, Sources,
};
use crate::SceneError;

pub const MAX_GAMEPADS: usize = 4;

/// The frame entry that carries each gamepad slot. `$` cannot start an
/// action ID, so frames without it are unchanged.
pub const PADS_ID: &str = "$pads";

/// Which pad holds which slot.
#[derive(Clone, Debug)]
pub struct PadSlots<Id> {
    slots: [Option<Id>; MAX_GAMEPADS],
}

impl<Id> Default for PadSlots<Id> {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
        }
    }
}

impl<Id: Copy + PartialEq> PadSlots<Id> {
    /// Give a newly connected pad the lowest free slot. Returns the slot it
    /// took, or `None` when it already has one or all four are taken.
    pub fn connect(&mut self, id: Id) -> Option<usize> {
        if self.slot(id).is_some() {
            return None;
        }
        let slot = self.slots.iter().position(Option::is_none)?;
        self.slots[slot] = Some(id);
        Some(slot)
    }

    /// Free the slot of a pad that left. Returns the slot it held.
    pub fn disconnect(&mut self, id: Id) -> Option<usize> {
        let slot = self.slot(id)?;
        self.slots[slot] = None;
        Some(slot)
    }

    pub fn slot(&self, id: Id) -> Option<usize> {
        self.slots.iter().position(|held| *held == Some(id))
    }

    pub fn occupied(&self) -> [bool; MAX_GAMEPADS] {
        std::array::from_fn(|slot| self.slots[slot].is_some())
    }
}

/// What a gamepad backend reported for one pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadInput {
    Connected,
    Disconnected,
    Event(GamepadEvent),
}

/// Routes a backend's events into a [`GamepadFrame`]: the first pad in
/// connection order feeds `events`, as one pad always has, and every pad
/// with a slot feeds that slot.
#[derive(Clone, Debug)]
pub struct PadRouter<Id> {
    queue: VecDeque<Id>,
    slots: PadSlots<Id>,
}

impl<Id> Default for PadRouter<Id> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            slots: PadSlots::default(),
        }
    }
}

impl<Id: Copy + PartialEq> PadRouter<Id> {
    /// The pad the existing reads, Canvas navigation and rumble use.
    pub fn first(&self) -> Option<Id> {
        self.queue.front().copied()
    }

    pub fn slots(&self) -> &PadSlots<Id> {
        &self.slots
    }

    /// Route one backend event. Returns whether the first pad changed.
    pub fn route(&mut self, frame: &mut GamepadFrame, id: Id, input: PadInput) -> bool {
        let first = self.first();
        match input {
            PadInput::Disconnected => {
                self.queue.retain(|&queued| queued != id);
                if let Some(slot) = self.slots.disconnect(id) {
                    frame.slots[slot].changed = true;
                    frame.slots[slot].events.clear();
                }
            }
            PadInput::Connected => {
                if !self.queue.contains(&id) {
                    self.queue.push_back(id);
                }
                if let Some(slot) = self.slots.connect(id) {
                    frame.slots[slot].changed = true;
                    frame.slots[slot].events.clear();
                }
            }
            PadInput::Event(event) if first == Some(id) => frame.events.push(event),
            PadInput::Event(event) => {
                if let Some(slot) = self.slots.slot(id) {
                    frame.slots[slot].events.push(event);
                }
            }
        }
        let changed = self.first() != first;
        if changed {
            frame.device_changed = true;
            let events = std::mem::take(&mut frame.events);
            // The old first pad's events still belong to its slot.
            if let Some(slot) = first.and_then(|id| self.slots.slot(id)) {
                frame.slots[slot].events.extend(events);
            }
        }
        self.finish(frame);
        changed
    }

    /// Write the current connections into a frame.
    pub fn finish(&self, frame: &mut GamepadFrame) {
        frame.connected = !self.queue.is_empty();
        frame.first_slot = self.first().and_then(|id| self.slots.slot(id));
        for (slot, taken) in frame.slots.iter_mut().zip(self.slots.occupied()) {
            slot.connected = taken;
        }
    }
}

/// One slot in a frame: whether a pad holds it and its action values that
/// are not neutral. A slot without a pad reads every action as neutral.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PadState {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub connected: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: BTreeMap<String, ActionValue>,
}

impl PadState {
    pub fn is_empty(&self) -> bool {
        !self.connected && self.actions.is_empty()
    }
}

/// Every slot, written as an object keyed by slot number from `"1"` to
/// `"4"` holding only the slots that are not empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadStates(pub [PadState; MAX_GAMEPADS]);

impl PadStates {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(PadState::is_empty)
    }

    pub fn connected(&self, slot: usize) -> bool {
        self.0.get(slot).is_some_and(|state| state.connected)
    }

    pub fn count(&self) -> usize {
        self.0.iter().filter(|state| state.connected).count()
    }

    /// Plain text for a debug view, such as "Pad 1: jump, move · Pad 2".
    pub fn describe(&self) -> String {
        self.0
            .iter()
            .enumerate()
            .filter(|(_, state)| state.connected)
            .map(|(index, state)| {
                let actions: Vec<&str> = state.actions.keys().map(String::as_str).collect();
                if actions.is_empty() {
                    format!("Pad {}", index + 1)
                } else {
                    format!("Pad {}: {}", index + 1, actions.join(", "))
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Drop neutral values, so equal input always writes the same bytes.
    pub(super) fn compact(&mut self) {
        for state in &mut self.0 {
            state.actions.retain(|_, value| !value.is_neutral());
        }
    }

    pub(super) fn validate(&self, actions: &ActionMap) -> Result<(), SceneError> {
        for (index, state) in self.0.iter().enumerate() {
            let slot = index + 1;
            let invalid = |text: String| {
                Err(SceneError::Invalid(format!(
                    "input frame entry '{PADS_ID}' slot {slot}{text}"
                )))
            };
            if !state.connected && !state.actions.is_empty() {
                return invalid(" has action values but is not connected".into());
            }
            for (id, value) in &state.actions {
                let Some(definition) = actions.get(id) else {
                    return invalid(format!(" contains unknown action '{id}'"));
                };
                match (&definition.kind, value) {
                    (ActionKind::Button { .. }, ActionValue::Button(_)) => {}
                    (ActionKind::Axis1d { .. }, ActionValue::Axis1d { value }) => {
                        if !value.is_finite() || !(-1.0..=1.0).contains(value) {
                            return invalid(format!(
                                " action '{id}' axis value must be between -1 and 1"
                            ));
                        }
                    }
                    (ActionKind::Axis2d { .. }, ActionValue::Axis2d { x, y }) => {
                        // A stick is never longer than 1; allow rounding.
                        if !x.is_finite() || !y.is_finite() || x.hypot(*y) > 1.0 + 1e-9 {
                            return invalid(format!(
                                " action '{id}' 2D value must be no longer than 1"
                            ));
                        }
                    }
                    _ => return invalid(format!(" action '{id}' has the wrong value kind")),
                }
            }
        }
        Ok(())
    }
}

impl Serialize for PadStates {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let used = self.0.iter().filter(|state| !state.is_empty()).count();
        let mut map = serializer.serialize_map(Some(used))?;
        for (index, state) in self.0.iter().enumerate() {
            if !state.is_empty() {
                map.serialize_entry(&(index + 1).to_string(), state)?;
            }
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for PadStates {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SlotsVisitor;
        impl<'de> Visitor<'de> for SlotsVisitor {
            type Value = PadStates;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(formatter, "gamepad slots keyed \"1\" to \"{MAX_GAMEPADS}\"")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut slots = PadStates::default();
                let mut seen = [false; MAX_GAMEPADS];
                while let Some(key) = map.next_key::<String>()? {
                    let index = key
                        .parse::<usize>()
                        .ok()
                        .filter(|slot| (1..=MAX_GAMEPADS).contains(slot) && key.len() == 1)
                        .ok_or_else(|| {
                            let shown: String = key.chars().take(16).collect();
                            A::Error::custom(format!(
                                "gamepad slot '{shown}' must be 1 to {MAX_GAMEPADS}"
                            ))
                        })?
                        - 1;
                    if std::mem::replace(&mut seen[index], true) {
                        return Err(A::Error::custom(format!("duplicate gamepad slot '{key}'")));
                    }
                    slots.0[index] = map.next_value()?;
                }
                Ok(slots)
            }
        }
        deserializer.deserialize_map(SlotsVisitor)
    }
}

/// Writes slots as the `$pads` entry, `{"type": "pads", "1": …}`, without
/// copying them into an [`ActionValue`].
pub(super) struct PadsEntry<'a>(pub(super) &'a PadStates);

impl Serialize for PadsEntry<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let used = self.0 .0.iter().filter(|state| !state.is_empty()).count();
        let mut map = serializer.serialize_map(Some(used + 1))?;
        map.serialize_entry("type", "pads")?;
        for (index, state) in self.0 .0.iter().enumerate() {
            if !state.is_empty() {
                map.serialize_entry(&(index + 1).to_string(), state)?;
            }
        }
        map.end()
    }
}

/// What the runtime derives for one slot each tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadReadings {
    /// A pad connected to or disconnected from the slot this tick.
    pub changed: bool,
    /// What each action with an interaction reports for this slot.
    pub interactions: BTreeMap<String, super::InteractionReading>,
}

/// One slot's controls in the accumulator.
#[derive(Clone, Debug, Default)]
pub(super) struct PadLatch {
    pub(super) connected: bool,
    held: BTreeSet<GamepadButton>,
    suppressed: BTreeSet<GamepadButton>,
    /// One entry per Button action, in map order.
    edges: Vec<ButtonEdges>,
    axes: [f32; AXES],
    axes_suppressed: [bool; AXES],
}

impl PadLatch {
    pub(super) fn new(buttons: usize) -> Self {
        Self {
            edges: vec![ButtonEdges::default(); buttons],
            ..Self::default()
        }
    }

    /// Drop held controls, axes and pending edges; keep the connection.
    pub(super) fn cancel(&mut self) {
        self.held.clear();
        self.suppressed.clear();
        self.axes.fill(0.0);
        self.axes_suppressed.fill(false);
        self.edges.fill(ButtonEdges::default());
    }

    /// Controls held now are ignored until they are released.
    pub(super) fn suppress_held(&mut self) {
        self.suppressed.append(&mut self.held);
        self.edges.fill(ButtonEdges::default());
    }

    pub(super) fn reset_edges(&mut self, button_index: usize) {
        if let Some(edges) = self.edges.get_mut(button_index) {
            *edges = ButtonEdges::default();
        }
    }

    /// Carry a slot across a scene change: held controls count only after
    /// a release, and axes only after they come back inside the dead zone.
    pub(super) fn carry_into(&mut self, next: &mut Self, dead_zone: f32) {
        next.connected = self.connected;
        next.suppressed = std::mem::take(&mut self.suppressed);
        next.suppressed.append(&mut self.held);
        next.axes = self.axes;
        next.axes_suppressed = std::array::from_fn(|index| {
            self.axes_suppressed[index] || self.axes[index].abs() > dead_zone
        });
    }

    fn button(&mut self, actions: &ActionMap, button: GamepadButton, pressed: bool) {
        if self.suppressed.contains(&button) {
            if !pressed {
                self.suppressed.remove(&button);
            }
            return;
        }
        if self.held.contains(&button) == pressed {
            return;
        }
        for (action, edges) in actions
            .values()
            .filter_map(|action| match &action.kind {
                ActionKind::Button {
                    gamepad_buttons, ..
                } => Some(gamepad_buttons),
                _ => None,
            })
            .zip(self.edges.iter_mut())
        {
            if action.contains(&button)
                && !action
                    .iter()
                    .any(|other| *other != button && self.held.contains(other))
            {
                edges.pressed |= pressed;
                edges.released |= !pressed;
            }
        }
        if pressed {
            self.held.insert(button);
        } else {
            self.held.remove(&button);
        }
    }

    fn event(&mut self, actions: &ActionMap, event: GamepadEvent, dead_zone: f32) {
        match event {
            GamepadEvent::Button(button, pressed) => self.button(actions, button, pressed),
            GamepadEvent::Axis(axis, value) if value.is_finite() => {
                let index = axis as usize;
                self.axes[index] = value;
                if self.axes_suppressed[index] {
                    self.axes_suppressed[index] = value.abs() > dead_zone;
                }
            }
            GamepadEvent::Axis(..) => {}
        }
    }

    fn release_all(&mut self, actions: &ActionMap) {
        for &button in GamepadButton::ALL {
            self.button(actions, button, false);
        }
        self.suppressed.clear();
        self.axes.fill(0.0);
        self.axes_suppressed.fill(false);
    }
}

impl KeyEventAccumulator {
    /// Take each slot's part of a polled frame.
    pub(super) fn pad_frames(&mut self, frame: &GamepadFrame) {
        let dead_zone = self.settings.gamepad_dead_zone;
        let actions = self.bindings.actions();
        for (index, (latch, slot)) in self.pads.iter_mut().zip(&frame.slots).enumerate() {
            if slot.changed || slot.connected != latch.connected {
                // Only this slot's controls; a new pad starts at rest.
                latch.release_all(actions);
                latch.edges.fill(ButtonEdges::default());
                latch.connected = slot.connected;
            }
            if !slot.connected {
                continue;
            }
            let first = (frame.first_slot == Some(index)).then_some(&frame.events);
            for &event in slot.events.iter().chain(first.into_iter().flatten()) {
                latch.event(actions, event, dead_zone);
            }
        }
    }

    /// Record which slots hold a pad, for an accumulator made after the
    /// pads connected, such as after Reset.
    pub fn set_pad_connections(&mut self, connected: [bool; MAX_GAMEPADS]) {
        let actions = self.bindings.actions();
        for (latch, connected) in self.pads.iter_mut().zip(connected) {
            if latch.connected != connected {
                latch.release_all(actions);
                latch.connected = connected;
            }
        }
    }

    pub fn pad_connections(&self) -> [bool; MAX_GAMEPADS] {
        std::array::from_fn(|slot| self.pads[slot].connected)
    }

    /// Each connected slot's action values that are not neutral, with this
    /// tick's button edges delivered once.
    pub(super) fn pad_snapshot(&mut self) -> PadStates {
        let mut states = PadStates::default();
        let actions = self.bindings.actions();
        for (latch, state) in self.pads.iter_mut().zip(&mut states.0) {
            if !latch.connected {
                continue;
            }
            state.connected = true;
            let held = &latch.held;
            let only_pad = |source: PhysicalInput| match source {
                PhysicalInput::Gamepad(button) => held.contains(&button),
                PhysicalInput::Key(_) | PhysicalInput::Mouse(_) => false,
            };
            let sources = Sources {
                held: &only_pad,
                axes: &latch.axes,
                axes_suppressed: &latch.axes_suppressed,
                mouse: None,
            };
            let mut edges = latch.edges.iter_mut();
            for (id, action) in actions {
                let edges = match action.kind {
                    ActionKind::Button { .. } => std::mem::take(
                        edges
                            .next()
                            .expect("every Button has an edge entry in each slot"),
                    ),
                    _ => ButtonEdges::default(),
                };
                let value = super::resolve(
                    action,
                    self.settings,
                    edges,
                    &sources,
                    super::OnScreenReading::default(),
                );
                if !value.is_neutral() {
                    state.actions.insert(id.clone(), value);
                }
            }
        }
        states
    }
}

/// The value an action reads as at rest, in the kind of `value`.
pub(super) fn at_rest(value: &ActionValue) -> ActionValue {
    match value {
        ActionValue::Button(_) => ActionValue::Button(Default::default()),
        ActionValue::Axis1d { .. } => ActionValue::Axis1d { value: 0.0 },
        ActionValue::Axis2d { .. } => ActionValue::Axis2d { x: 0.0, y: 0.0 },
        ActionValue::Keys(_) => ActionValue::Keys(Default::default()),
        ActionValue::Pads(_) => ActionValue::Pads(Default::default()),
        ActionValue::Commands { .. } => ActionValue::Commands { lines: Vec::new() },
        ActionValue::Device { .. } => ActionValue::Device {
            device: Default::default(),
        },
        ActionValue::Touches { .. } => ActionValue::Touches {
            touches: Vec::new(),
        },
    }
}
