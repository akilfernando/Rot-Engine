//! Sub emitters: where a particle dies or hits, another system emits.
//! Events are recorded while each system steps and applied once every
//! system has stepped, in system order and then particle order, so a run
//! repeats exactly and a burst does not step in the tick it starts.
use super::Emitter;
use glam::{Mat4, Vec3};
use rot_scene::{
    component_scene::{Component, ComponentScene},
    particles::SubEmitterTrigger,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// Deaths and hits that can fire sub emitters in one tick, across a scene.
/// Later ones that tick fire nothing, and the Console says so once.
pub(super) const MAX_SUB_EMITTER_EVENTS: usize = 4_096;

/// One system's sub emitters whose target resolved to a system.
#[derive(Clone, Debug, Default)]
pub(super) struct SubEmitters {
    targets: Vec<(SubEmitterTrigger, Arc<str>, u32)>,
    /// Some target fires when a particle dies.
    pub(super) on_death: bool,
    /// Some target fires when a particle hits a collider.
    pub(super) on_hit: bool,
}

impl SubEmitters {
    fn set(&mut self, targets: Vec<(SubEmitterTrigger, Arc<str>, u32)>) {
        self.on_death = targets
            .iter()
            .any(|(trigger, ..)| *trigger == SubEmitterTrigger::Death);
        self.on_hit = targets
            .iter()
            .any(|(trigger, ..)| *trigger == SubEmitterTrigger::Collision);
        self.targets = targets;
    }
}

/// Resolves every system's sub emitter targets: an object ID names that
/// object's first enabled Particle System, while the object is active.
/// `active` says whether the object at an index is simulated.
pub(super) fn resolve(
    emitters: &mut BTreeMap<String, Emitter>,
    scene: &ComponentScene,
    active: impl Fn(usize) -> bool,
) {
    if emitters
        .values()
        .all(|emitter| emitter.authored.sub_emitters.is_empty())
    {
        for emitter in emitters.values_mut() {
            if !emitter.subs.targets.is_empty() {
                emitter.subs = SubEmitters::default();
            }
        }
        return;
    }
    let systems = first_systems(scene, active);
    for emitter in emitters.values_mut() {
        let targets = emitter
            .authored
            .sub_emitters
            .iter()
            .filter_map(|sub| {
                let target = systems.get(sub.target.as_str())?;
                Some((sub.trigger, Arc::from(*target), sub.count))
            })
            .collect();
        emitter.subs.set(targets);
    }
}

/// Each active object's first enabled Particle System, by object ID.
pub(super) fn first_systems(
    scene: &ComponentScene,
    active: impl Fn(usize) -> bool,
) -> HashMap<&str, &str> {
    scene
        .objects
        .iter()
        .enumerate()
        .filter(|(index, _)| active(*index))
        .filter_map(|(_, object)| {
            let system = object.components.iter().find(|component| {
                component.enabled && matches!(component.kind, Component::ParticleSystem(_))
            })?;
            Some((object.id.as_str(), system.id.as_str()))
        })
        .collect()
}

/// An emission a sub emitter owes, at a world position.
#[derive(Clone, Debug)]
pub(super) struct Pending {
    pub(super) target: Arc<str>,
    pub(super) count: u32,
    pub(super) at: Vec3,
}

/// Collects one tick's deaths and hits and the emissions they fire.
#[derive(Clone, Debug, Default)]
pub(super) struct Recorder {
    /// The system being stepped: what fired and where, in its space.
    events: Vec<(SubEmitterTrigger, Vec3)>,
    room: usize,
    dropped: bool,
    warned: bool,
    pub(super) pending: Vec<Pending>,
}

impl Recorder {
    pub(super) fn begin_tick(&mut self) {
        self.room = MAX_SUB_EMITTER_EVENTS;
        self.events.clear();
        self.pending.clear();
    }

    /// Forgets everything, as at the start of a run.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    #[inline]
    pub(super) fn record(&mut self, trigger: SubEmitterTrigger, position: Vec3) {
        if self.room == 0 {
            self.dropped = true;
            return;
        }
        self.room -= 1;
        self.events.push((trigger, position));
    }

    /// Turns the stepped system's events into emissions for its targets.
    /// `to_world` is its pose for a local-space system.
    pub(super) fn finish_system(&mut self, subs: &SubEmitters, to_world: Option<Mat4>) {
        for (trigger, position) in self.events.drain(..) {
            let at = to_world.map_or(position, |pose| pose.transform_point3(position));
            if !at.is_finite() {
                continue;
            }
            for (fires, target, count) in &subs.targets {
                if *fires == trigger {
                    self.pending.push(Pending {
                        target: Arc::clone(target),
                        count: *count,
                        at,
                    });
                }
            }
        }
    }

    /// The Console warning, the first time events were dropped.
    pub(super) fn take_warning(&mut self) -> Option<String> {
        (self.dropped && !self.warned).then(|| {
            self.warned = true;
            format!(
                "Sub emitters fired more than {MAX_SUB_EMITTER_EVENTS} times in one tick; \
                 the rest emitted nothing."
            )
        })
    }
}
