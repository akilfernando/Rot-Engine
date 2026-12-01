//! Plays Timeline components: each tick, before animators and scripts, every
//! playing timeline advances and poses the objects its tracks key.
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::timeline::Timeline;
use rot_scene::Transform;

use super::same_transform;

/// What a script asked of a timeline during a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TimelineCommand {
    Play,
    Pause,
    /// Back to the start, paused.
    Stop,
    Time(f32),
    Speed(f32),
}

/// One timeline's progress during Play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TimelineState {
    pub(crate) time: f64,
    pub(crate) playing: bool,
    /// Speed set from a script, replacing the authored one for this Play.
    pub(crate) speed: Option<f32>,
    /// The pose must be applied once although the timeline is not playing.
    dirty: bool,
    /// The time last shown while playing; events up to it have fired. `None`
    /// at the start and after a jump.
    shown: Option<f64>,
    /// A loop passed its end since `shown`.
    wrapped: bool,
}

/// An event reached this tick: object index, component index, event index.
pub(crate) type FiredEvent = (usize, usize, usize);

/// A Timeline component as the runtime addresses it.
#[derive(Clone, Debug)]
struct Slot {
    id: String,
    owner: usize,
    component: usize,
}

pub(crate) type TimelineStates = HashMap<String, TimelineState>;

/// Timeline state of one Play session.
#[derive(Clone, Debug, Default)]
pub(crate) struct TimelineRuntime {
    /// The scene the slots were read from.
    scene: Weak<ComponentScene>,
    slots: Arc<Vec<Slot>>,
    /// Per Timeline component ID.
    pub(crate) states: Arc<TimelineStates>,
    /// Requests from scripts, applied at the start of the next tick.
    pub(crate) pending: Vec<(String, TimelineCommand)>,
    active: usize,
}

fn timeline_of<'a>(scene: &'a ComponentScene, slot: &Slot) -> Option<&'a Timeline> {
    match &scene
        .objects
        .get(slot.owner)?
        .components
        .get(slot.component)?
        .kind
    {
        Component::Timeline(timeline) => Some(timeline),
        _ => None,
    }
}

impl TimelineRuntime {
    pub(crate) fn new(scene: &Arc<ComponentScene>) -> Self {
        let mut runtime = Self::default();
        runtime.sync(scene);
        runtime
    }

    /// Whether the scene has no timelines, so a tick has nothing to play.
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Read the timelines of a scene that replaced the last one. A timeline
    /// that was there before keeps its progress; a new one starts as authored.
    pub(crate) fn sync(&mut self, scene: &Arc<ComponentScene>) -> bool {
        if std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene)) {
            return false;
        }
        self.scene = Arc::downgrade(scene);
        let mut slots = Vec::new();
        let mut states = TimelineStates::new();
        for (owner, object) in scene.objects.iter().enumerate() {
            for (component, instance) in object.components.iter().enumerate() {
                let Component::Timeline(timeline) = &instance.kind else {
                    continue;
                };
                let state = self
                    .states
                    .get(&instance.id)
                    .copied()
                    .unwrap_or(TimelineState {
                        time: 0.0,
                        playing: timeline.play_on_start,
                        speed: None,
                        dirty: false,
                        shown: None,
                        wrapped: false,
                    });
                states.insert(instance.id.clone(), state);
                slots.push(Slot {
                    id: instance.id.clone(),
                    owner,
                    component,
                });
            }
        }
        self.slots = Arc::new(slots);
        self.states = Arc::new(states);
        self.count_active();
        true
    }

    fn count_active(&mut self) {
        self.active = self
            .states
            .values()
            .filter(|state| state.playing || state.dirty)
            .count();
    }

    /// Apply the requests waiting from the last tick, advance every playing
    /// timeline by `dt`, and write its poses into `staged`. Returns the state
    /// to install when the tick commits, or `None` when nothing changed. With
    /// `fire`, the events playback reached are added to `fired` in time order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &self,
        scene: &Arc<ComponentScene>,
        indices: &HashMap<String, usize>,
        committed: &[Transform],
        dt: f64,
        enabled: impl Fn(usize) -> bool,
        staged: &mut Option<Vec<Transform>>,
        fire: bool,
        fired: &mut Vec<FiredEvent>,
    ) -> Option<Self> {
        let synced = std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene));
        if synced && (self.slots.is_empty() || (self.active == 0 && self.pending.is_empty())) {
            return None;
        }
        let mut next = self.clone();
        next.sync(scene);
        let pending = std::mem::take(&mut next.pending);
        let mut states = (*next.states).clone();
        for (id, command) in &pending {
            let Some(state) = states.get_mut(id) else {
                continue;
            };
            match *command {
                TimelineCommand::Play => state.playing = true,
                TimelineCommand::Pause => state.playing = false,
                TimelineCommand::Stop => {
                    state.playing = false;
                    state.time = 0.0;
                    state.dirty = true;
                    (state.shown, state.wrapped) = (None, false);
                }
                TimelineCommand::Time(time) => {
                    state.time = f64::from(time);
                    state.dirty = true;
                    (state.shown, state.wrapped) = (None, false);
                }
                TimelineCommand::Speed(speed) => state.speed = Some(speed),
            }
        }
        for slot in next.slots.iter() {
            let (Some(timeline), Some(state)) =
                (timeline_of(scene, slot), states.get_mut(&slot.id))
            else {
                continue;
            };
            let instance = &scene.objects[slot.owner].components[slot.component];
            if !(state.playing || state.dirty) || !instance.enabled || !enabled(slot.owner) {
                continue;
            }
            let duration = f64::from(timeline.duration);
            state.time = state.time.clamp(0.0, duration);
            // The pose for this tick is the one at the current time; time then
            // moves on, so a timeline starts on its first key.
            for track in &timeline.tracks {
                let Some(&target) = indices.get(&track.target) else {
                    continue;
                };
                if !enabled(target) {
                    continue;
                }
                let Some(pose) = track.sample(state.time as f32) else {
                    continue;
                };
                let current = &staged.as_deref().unwrap_or(committed)[target];
                if !same_transform(current, &pose) {
                    staged.get_or_insert_with(|| committed.to_vec())[target] = pose;
                }
            }
            state.dirty = false;
            if !state.playing {
                continue;
            }
            if fire {
                // Events between the time last shown and this one. After a
                // wrap: those up to the end, then those from the start.
                let now = state.time;
                let mut reached: Vec<(u8, f64, usize)> = timeline
                    .events
                    .iter()
                    .enumerate()
                    .filter_map(|(index, event)| {
                        let at = f64::from(event.time);
                        let rank = match state.shown {
                            None => (at == now).then_some(0),
                            Some(shown) if state.wrapped => {
                                if at > shown {
                                    Some(0)
                                } else {
                                    (at <= now).then_some(1)
                                }
                            }
                            Some(shown) => (at > shown && at <= now).then_some(0),
                        };
                        rank.map(|rank| (rank, at, index))
                    })
                    .collect();
                reached.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
                fired.extend(
                    reached
                        .into_iter()
                        .map(|(_, _, index)| (slot.owner, slot.component, index)),
                );
                (state.shown, state.wrapped) = (Some(now), false);
            }
            if state.time >= duration && !timeline.looping {
                // The last pose has now been shown.
                state.playing = false;
                continue;
            }
            let speed = f64::from(state.speed.unwrap_or(timeline.speed));
            state.time += dt * speed;
            if state.time >= duration {
                // A loop carries the remainder over, so its period is exactly
                // its duration. A one-shot stops on its last key.
                state.time = if timeline.looping {
                    state.wrapped = true;
                    state.time % duration
                } else {
                    duration
                };
            }
        }
        next.states = Arc::new(states);
        next.count_active();
        Some(next)
    }
}
