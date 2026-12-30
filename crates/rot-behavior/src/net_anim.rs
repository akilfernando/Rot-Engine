//! Net Sync's **Sync Animator**: the game that owns an object sends its
//! state machine Animator; every other game follows it.
//!
//! After a tick commits, the owner sends, at the Net Sync send rate, the
//! current state, both clocks, any transition in progress, the speed, the
//! parameters that changed and the triggers set since the last update. A
//! peer joining, a first update and a change of owner send every
//! parameter. An Animator with nothing new sends only its clocks once a
//! second while they run, and nothing while they stand still.
//!
//! A follower merges each update into the owner's full state and, two send
//! intervals after one arrives, as Net Sync shows positions, takes it over
//! and lets its clocks run from there. It takes no transition of its own,
//! moves no Root Motion target and ignores script writes, with one
//! warning. A trigger that arrived is set for exactly the tick its update
//! is taken over. Memory is eight updates per object.
use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::animator::{
    ActiveBlend, ResolvedAnimatorMode, ResolvedComponentAnimation, RuntimeAnimatorState,
    RuntimeParamValue,
};
use crate::net::{
    AnimPose, AnimValue, NetCommand, NetEvent, NetState, MAX_ANIM_ITEMS, MAX_ANIM_TIME,
    MAX_SYNC_OBJECTS,
};

use super::relevance::{machine_states, shown_slots};
use super::{interval_ticks, net_sync_of, NetSyncRuntime, NetSyncTick, RING, SYNC_JSON_BUDGET};

/// JSON bytes of an `Anim` entry besides its ID, parameters and triggers,
/// generously: state, three clocks and a transition.
const ANIM_JSON_BYTES: usize = 192;
/// JSON bytes of one parameter, generously.
const PARAM_JSON_BYTES: usize = 32;
/// JSON bytes of one trigger index.
const TRIGGER_JSON_BYTES: usize = 6;

/// A clock or number as other games take it. They end the session over one
/// past the limit, and a clock another game set there runs on past it here.
fn sent(value: f64) -> f64 {
    value.clamp(-MAX_ANIM_TIME, MAX_ANIM_TIME)
}

/// The owner's Animator as a follower rebuilds it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AnimFull {
    state: u16,
    time: f64,
    layer_time: f64,
    speed: f64,
    blend: Option<(u16, f64, f64, f64)>,
    params: BTreeMap<u16, AnimValue>,
}

impl AnimFull {
    pub(super) fn of(state: &RuntimeAnimatorState) -> Self {
        let params = (0u16..)
            .zip(&state.params)
            .filter_map(|(index, value)| {
                let value = match *value {
                    RuntimeParamValue::Bool(value) => AnimValue::Bool(value),
                    RuntimeParamValue::Float(value) => AnimValue::Number(sent(f64::from(value))),
                    RuntimeParamValue::Int(value) => AnimValue::Number(f64::from(value)),
                    RuntimeParamValue::Trigger(_) => return None,
                };
                Some((index, value))
            })
            .collect();
        Self {
            state: state.current_state as u16,
            time: sent(state.state_time),
            layer_time: sent(state.layer_time),
            speed: sent(state.playback_speed),
            blend: state.blend.map(|blend| {
                (
                    blend.from_state as u16,
                    sent(blend.from_phase),
                    sent(blend.elapsed),
                    sent(blend.duration),
                )
            }),
            params,
        }
    }

    /// The whole state as one update for `object`.
    pub(super) fn pose(&self, object: &str) -> AnimPose {
        AnimPose {
            object: object.to_owned(),
            state: self.state,
            time: self.time,
            layer_time: self.layer_time,
            speed: self.speed,
            blend: self.blend,
            params: self
                .params
                .iter()
                .map(|(&index, &value)| (index, value))
                .collect(),
            triggers: Vec::new(),
            full: true,
        }
    }

    /// Whether anything but the running clocks differs.
    fn changed(&self, sent: &Self) -> bool {
        self.state != sent.state
            || self.speed.to_bits() != sent.speed.to_bits()
            || self
                .blend
                .map(|(from, _, _, length)| (from, length.to_bits()))
                != sent
                    .blend
                    .map(|(from, _, _, length)| (from, length.to_bits()))
            || self.params != sent.params
    }
}

#[derive(Clone, Debug)]
struct AnimSnapshot {
    /// This game's tick when the update arrived.
    at: u64,
    /// The owner's tick.
    sent: u64,
    full: AnimFull,
    triggers: Vec<u16>,
}

#[derive(Clone, Debug)]
struct AnimSent {
    tick: u64,
    full: AnimFull,
}

/// One synced Animator's updates received and sent.
#[derive(Clone, Debug, Default)]
pub(super) struct AnimSlot {
    from: u32,
    received: VecDeque<AnimSnapshot>,
    /// The owner's state after the newest update.
    merged: Option<AnimFull>,
    /// The owner's tick of the newest update taken over.
    adopted: u64,
    sent: Option<AnimSent>,
    /// Triggers set here since the last update this game sent.
    pending: Vec<u16>,
    /// The owner's tick each parameter in `merged` is from. An update sent
    /// by TCP can arrive after a later one that went by UDP.
    changed: BTreeMap<u16, u64>,
    /// Parameters and triggers of such an update, when the later one has
    /// been taken over already: the next tick takes them.
    late_params: BTreeMap<u16, AnimValue>,
    late_triggers: Vec<u16>,
}

/// What a tick's Animators read: received updates, and which Animators
/// follow another game. Installed when the tick commits.
#[derive(Debug, Default)]
pub(crate) struct AnimFollow {
    slots: Vec<(usize, AnimSlot)>,
    reset: bool,
    /// Per Animator in the population: it follows another game this tick.
    pub(crate) followers: Vec<bool>,
}

impl AnimFollow {
    pub(crate) fn renumber(&mut self, moves: &super::SlotMoves) {
        moves.follow(&mut self.slots);
    }
}

/// The first state machine Animator on each object.
pub(super) fn machines(animations: &[ResolvedComponentAnimation]) -> HashMap<&str, usize> {
    let mut found = HashMap::new();
    for (index, animation) in animations.iter().enumerate() {
        if matches!(animation.mode, ResolvedAnimatorMode::StateMachine(_)) {
            found.entry(animation.object_id.as_str()).or_insert(index);
        }
    }
    found
}

/// Takes the owner's state over, as far as this Animator has its states and
/// parameters.
fn adopt(state: &mut RuntimeAnimatorState, full: &AnimFull, machine_states: usize) {
    let current = usize::from(full.state);
    if current >= machine_states {
        return;
    }
    state.started = true;
    state.current_state = current;
    state.state_time = full.time;
    state.layer_time = full.layer_time;
    state.playback_speed = full.speed;
    state.lent = true;
    state.blend = full.blend.and_then(|(from, phase, elapsed, length)| {
        (usize::from(from) < machine_states).then_some(ActiveBlend {
            from_state: usize::from(from),
            from_phase: phase,
            elapsed,
            duration: length,
        })
    });
    for (&index, value) in &full.params {
        let Some(param) = state.params.get_mut(usize::from(index)) else {
            continue;
        };
        *param = parameter(*param, *value);
    }
}

/// `value` as this Animator's own kind of parameter, else what it has.
fn parameter(param: RuntimeParamValue, value: AnimValue) -> RuntimeParamValue {
    match (param, value) {
        (RuntimeParamValue::Bool(_), AnimValue::Bool(value)) => RuntimeParamValue::Bool(value),
        (RuntimeParamValue::Float(_), AnimValue::Number(value)) => {
            RuntimeParamValue::Float(value as f32)
        }
        (RuntimeParamValue::Int(_), AnimValue::Number(value)) => RuntimeParamValue::Int(
            value
                .round()
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
        ),
        (other, _) => other,
    }
}

fn pull(params: &mut [RuntimeParamValue], triggers: &[u16]) {
    for &trigger in triggers {
        if let Some(param @ RuntimeParamValue::Trigger(_)) = params.get_mut(usize::from(trigger)) {
            *param = RuntimeParamValue::Trigger(true);
        }
    }
}

impl NetSyncRuntime {
    /// Whether any Net Sync object in the population sends its Animator.
    pub(crate) fn syncs_animators(
        &self,
        tick_scene: &rot_scene::component_scene::ComponentScene,
        indices: &HashMap<String, usize>,
    ) -> bool {
        self.slots.iter().any(|slot| {
            indices
                .get(&slot.id)
                .and_then(|&index| net_sync_of(tick_scene, index))
                .is_some_and(|sync| sync.sync_animator)
        })
    }

    /// Before Animators step: merges received updates, and in `states`
    /// takes over each followed Animator's update that is due.
    pub(crate) fn follow_animators(
        &self,
        tick: &NetSyncTick<'_>,
        animations: &[ResolvedComponentAnimation],
        states: &mut [RuntimeAnimatorState],
        object_enabled: impl Fn(usize) -> bool,
    ) -> AnimFollow {
        let state = &tick.view.state;
        let mut follow = AnimFollow {
            followers: vec![false; animations.len()],
            ..AnimFollow::default()
        };
        let mut slots: HashMap<usize, AnimSlot> = HashMap::new();
        for event in tick.view.events.iter() {
            match event {
                NetEvent::Status { .. } => {
                    follow.reset = true;
                    slots.clear();
                }
                NetEvent::Anim {
                    from,
                    tick: sent,
                    objects,
                } if Some(*from) != state.id => {
                    for pose in objects {
                        let Some(&slot) = self.index.get(&pose.object) else {
                            continue;
                        };
                        if state.owner(&pose.object) != Some(*from) {
                            continue;
                        }
                        let anim = slots.entry(slot).or_insert_with(|| {
                            if follow.reset {
                                AnimSlot::default()
                            } else {
                                self.slots[slot].anim.clone()
                            }
                        });
                        anim.receive(*from, tick.now, *sent, pose);
                    }
                }
                NetEvent::Show(shown) => {
                    if let Some(&slot) = self.index.get(&shown.pose.object) {
                        let mut anim = AnimSlot::default();
                        if let Some((sent, pose)) = &shown.anim {
                            anim.receive(shown.from, tick.now, *sent, pose);
                        }
                        slots.insert(slot, anim);
                    }
                }
                NetEvent::Hide { object } => {
                    if let Some(&slot) = self.index.get(object) {
                        slots.insert(slot, AnimSlot::default());
                    }
                }
                _ => {}
            }
        }
        if !state.live() {
            follow.slots = slots.into_iter().collect();
            return follow;
        }
        let machines = machines(animations);
        // An object shown again takes over its controller's Animator at
        // once, also when it now belongs to this game.
        let shown = shown_slots(self, tick.view);
        for slot in &shown {
            let Some(anim) = slots.get_mut(slot) else {
                continue;
            };
            if let (Some(&animation), Some(full)) =
                (machines.get(self.slots[*slot].id.as_str()), &anim.merged)
            {
                let count = machine_states(&animations[animation]);
                adopt(&mut states[animation], full, count);
                anim.adopted = anim.received.back().map_or(0, |newest| newest.sent);
            }
        }
        for (slot_index, slot) in self.slots.iter().enumerate() {
            let Some(owner) = state.owner(&slot.id) else {
                continue;
            };
            if Some(owner) == state.id {
                continue;
            }
            let (Some(&index), Some(&animation)) =
                (tick.indices.get(&slot.id), machines.get(slot.id.as_str()))
            else {
                continue;
            };
            let Some(sync) = net_sync_of(tick.scene, index).filter(|sync| sync.sync_animator)
            else {
                continue;
            };
            if !object_enabled(index) && !shown.contains(&slot_index) {
                continue;
            }
            let ResolvedAnimatorMode::StateMachine(machine) = &animations[animation].mode else {
                continue;
            };
            follow.followers[animation] = true;
            let st = &mut states[animation];
            // A trigger lasts the one tick its update is taken over.
            for param in &mut st.params {
                if matches!(param, RuntimeParamValue::Trigger(true)) {
                    *param = RuntimeParamValue::Trigger(false);
                }
            }
            if follow.reset && !slots.contains_key(&slot_index) {
                continue;
            }
            let anim = slots.entry(slot_index).or_insert_with(|| slot.anim.clone());
            if anim.from != owner {
                continue;
            }
            for (index, value) in std::mem::take(&mut anim.late_params) {
                if let Some(param) = st.params.get_mut(usize::from(index)) {
                    *param = parameter(*param, value);
                }
            }
            pull(&mut st.params, &std::mem::take(&mut anim.late_triggers));
            let render = if sync.interpolate {
                tick.now
                    .saturating_sub(2 * interval_ticks(sync.send_rate, tick.fixed_dt))
            } else {
                tick.now
            };
            let due: Vec<&AnimSnapshot> = anim
                .received
                .iter()
                .filter(|snapshot| snapshot.sent > anim.adopted && snapshot.at <= render)
                .collect();
            let Some(newest) = due.last() else {
                continue;
            };
            adopt(st, &newest.full, machine.states.len());
            for snapshot in &due {
                pull(&mut st.params, &snapshot.triggers);
            }
            anim.adopted = newest.sent;
        }
        follow.slots = slots.into_iter().collect();
        follow
    }

    pub(crate) fn commit_animators(&mut self, follow: AnimFollow) {
        if follow.reset {
            for slot in &mut self.slots {
                slot.anim = AnimSlot::default();
            }
        }
        for (slot, anim) in follow.slots {
            self.slots[slot].anim = anim;
        }
    }

    /// After a tick commits: the `Anim` of this game's synced Animators
    /// that are due. `triggers` are (Animator, parameter) set this tick.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn animator_sends(
        &mut self,
        state: &NetState,
        now: u64,
        joined: bool,
        fixed_dt: f64,
        tick_scene: &rot_scene::component_scene::ComponentScene,
        indices: &HashMap<String, usize>,
        animations: &[ResolvedComponentAnimation],
        states: &[RuntimeAnimatorState],
        triggers: &[(usize, usize)],
        object_enabled: impl Fn(usize) -> bool,
    ) -> Vec<NetCommand> {
        if self.slots.is_empty() || !state.live() || state.peers.is_empty() {
            return Vec::new();
        }
        let machines = machines(animations);
        let refresh = ((1.0 / fixed_dt).round() as u64).max(1);
        let mut poses = Vec::new();
        for slot in &mut self.slots {
            let anim = &mut slot.anim;
            if state.owner(&slot.id) != state.id {
                anim.sent = None;
                anim.pending.clear();
                continue;
            }
            let (Some(&index), Some(&animation)) =
                (indices.get(&slot.id), machines.get(slot.id.as_str()))
            else {
                continue;
            };
            let Some(sync) = net_sync_of(tick_scene, index).filter(|sync| sync.sync_animator)
            else {
                continue;
            };
            for &(_, param) in triggers.iter().filter(|(owner, _)| *owner == animation) {
                if anim.pending.len() < MAX_ANIM_ITEMS {
                    anim.pending.push(param as u16);
                }
            }
            let st = &states[animation];
            if !object_enabled(index) || !st.started {
                continue;
            }
            let full = AnimFull::of(st);
            let send = match &anim.sent {
                None => true,
                Some(_) if joined => true,
                Some(sent) => {
                    let age = now.saturating_sub(sent.tick);
                    let running = full.time.to_bits() != sent.full.time.to_bits()
                        || full.layer_time.to_bits() != sent.full.layer_time.to_bits();
                    age >= interval_ticks(sync.send_rate, fixed_dt)
                        && (full.changed(&sent.full)
                            || !anim.pending.is_empty()
                            || (running && age >= refresh))
                }
            };
            if !send {
                continue;
            }
            let whole = joined || anim.sent.is_none();
            let params = match (&anim.sent, whole) {
                (Some(sent), false) => full
                    .params
                    .iter()
                    .filter(|(index, value)| sent.full.params.get(index) != Some(value))
                    .map(|(&index, &value)| (index, value))
                    .collect(),
                _ => full
                    .params
                    .iter()
                    .map(|(&index, &value)| (index, value))
                    .collect(),
            };
            poses.push(AnimPose {
                object: slot.id.clone(),
                state: full.state,
                time: full.time,
                layer_time: full.layer_time,
                speed: full.speed,
                blend: full.blend,
                params,
                triggers: std::mem::take(&mut anim.pending),
                full: whole,
            });
            anim.sent = Some(AnimSent { tick: now, full });
        }
        let mut commands = Vec::new();
        let mut chunk = Vec::new();
        let mut bytes = 0;
        for pose in poses {
            let size = pose.object.len()
                + ANIM_JSON_BYTES
                + pose.params.len() * PARAM_JSON_BYTES
                + pose.triggers.len() * TRIGGER_JSON_BYTES;
            if chunk.len() == MAX_SYNC_OBJECTS || bytes + size > SYNC_JSON_BUDGET {
                commands.push(NetCommand::Anim {
                    tick: now,
                    objects: std::mem::take(&mut chunk),
                });
                bytes = 0;
            }
            bytes += size;
            chunk.push(pose);
        }
        if !chunk.is_empty() {
            commands.push(NetCommand::Anim {
                tick: now,
                objects: chunk,
            });
        }
        commands
    }
}

impl AnimSlot {
    /// The newest whole state `from` sent, with its tick.
    pub(super) fn newest(&self, from: u32, object: &str) -> Option<(u64, AnimPose)> {
        if self.from != from {
            return None;
        }
        let sent = self
            .received
            .back()
            .map_or(self.adopted, |newest| newest.sent);
        Some((sent, self.merged.as_ref()?.pose(object)))
    }

    pub(super) fn receive(&mut self, from: u32, at: u64, sent: u64, pose: &AnimPose) {
        if from != self.from {
            *self = Self {
                from,
                ..Self::default()
            };
        }
        if self.received.back().is_some_and(|last| sent <= last.sent) || sent <= self.adopted {
            self.receive_late(sent, pose);
            return;
        }
        let mut full = if pose.full {
            AnimFull {
                state: pose.state,
                time: pose.time,
                layer_time: pose.layer_time,
                speed: pose.speed,
                blend: pose.blend,
                params: BTreeMap::new(),
            }
        } else {
            // A change before any full update has nothing to apply to.
            let Some(base) = self.merged.clone() else {
                return;
            };
            AnimFull {
                state: pose.state,
                time: pose.time,
                layer_time: pose.layer_time,
                speed: pose.speed,
                blend: pose.blend,
                params: base.params,
            }
        };
        full.params.extend(pose.params.iter().copied());
        self.changed
            .extend(pose.params.iter().map(|(index, _)| (*index, sent)));
        self.merged = Some(full.clone());
        let mut triggers = pose.triggers.clone();
        if let Some(last) = self.received.back_mut().filter(|last| last.at == at) {
            // Two updates in one tick: the later stands for both.
            let mut earlier = std::mem::take(&mut last.triggers);
            earlier.append(&mut triggers);
            triggers = earlier;
            self.received.pop_back();
        }
        self.received.push_back(AnimSnapshot {
            at,
            sent,
            full,
            triggers,
        });
        if self.received.len() > RING {
            // Its triggers, if not yet taken over, go with the next one.
            if let Some(mut oldest) = self.received.pop_front() {
                if oldest.sent > self.adopted {
                    if let Some(next) = self.received.front_mut() {
                        oldest.triggers.append(&mut next.triggers);
                        next.triggers = oldest.triggers;
                    }
                }
            }
        }
    }
    /// An update overtaken by a later one: its state and clocks are past,
    /// but parameters nothing newer changed, and its triggers, still count.
    fn receive_late(&mut self, sent: u64, pose: &AnimPose) {
        let Some(merged) = &mut self.merged else {
            return;
        };
        for &(index, value) in &pose.params {
            if self.changed.get(&index).is_some_and(|&tick| tick >= sent) {
                continue;
            }
            self.changed.insert(index, sent);
            merged.params.insert(index, value);
            for later in self.received.iter_mut().filter(|later| later.sent >= sent) {
                later.full.params.insert(index, value);
            }
            if sent <= self.adopted {
                self.late_params.insert(index, value);
            }
        }
        let adopted = self.adopted;
        let next = self
            .received
            .iter_mut()
            .find(|later| later.sent >= sent && later.sent > adopted);
        let triggers = match next {
            Some(next) if sent > adopted => &mut next.triggers,
            _ => &mut self.late_triggers,
        };
        if triggers.len() + pose.triggers.len() <= MAX_ANIM_ITEMS {
            triggers.extend(&pose.triggers);
        }
    }
}
