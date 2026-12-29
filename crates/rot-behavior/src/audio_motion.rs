//! What the sound output plays by besides the audio frame: Doppler shifts
//! worked out each tick from how far Audio Sources and the listener moved,
//! and how muffled each source is by a wall between it and the listener.
//! The result travels one way, to the output in the draw frame's
//! [`AudioMotion`]: no game state, save, Play Check or network value reads
//! it, and what is kept here between ticks is never saved.
use crate::physics::PhysicsState;
use crate::source_audio::SourceStates;
use glam::DMat4;
use rot_scene::component_audio::{doppler_shift, AudioMotion, SourceMotion};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A speed, in metres a second, past which a move between two ticks is a
/// jump (a teleport, a respawn, a camera cut) and has no velocity. About
/// 540 km/h; at the default 60 Hz tick, 2.5 m in one tick.
pub(crate) const MAX_SOUND_SPEED: f32 = 150.0;

/// The most rays toward the listener one tick casts. Sources not tested
/// this tick keep the result they had; ones never tested go first, then
/// the rest in turn.
pub(crate) const MAX_OCCLUSION_RAYS: usize = 32;

/// A tick shorter than this, in seconds, measures no velocity: a pass that
/// does not advance time, or Time Scale 0.
const MIN_DT: f64 = 1e-5;

/// What the rays read: the physics world as the tick left it, and where
/// objects are, to tell which object is the listener.
pub(crate) struct Walls<'a> {
    pub(crate) physics: Option<&'a PhysicsState>,
    pub(crate) parents: &'a [Option<usize>],
    pub(crate) world: &'a [DMat4],
    pub(crate) object_indices: &'a HashMap<String, usize>,
    /// Which object each Audio Source and Listener is on.
    pub(crate) plan: &'a ComponentDrawPlan,
}

/// What the runtime remembers between ticks. It is rebuilt empty at every
/// Reset and scene load and is never saved.
#[derive(Clone, Debug, Default)]
pub(crate) struct MotionState {
    /// Where each source with a Doppler was at the last measured tick.
    sources: BTreeMap<String, [f32; 3]>,
    /// Where the listener was, and which listener it was: a camera
    /// switch is a new listener, not a fast one.
    listener: Option<(ListenerKey, [f32; 3])>,
    /// Whether a wall stood in front of each source tested, at its last
    /// ray. A source that stops sounding, leaves range or loses its
    /// Occlusion is dropped, and goes first when it is back.
    blocked: BTreeMap<String, bool>,
    /// The last source tested in turn, after which the next tick goes on.
    cursor: Option<String>,
    /// Rays cast in the last pass, for tests.
    rays: usize,
    /// The table last published, reused while nothing changes.
    published: Option<Arc<AudioMotion>>,
}

#[derive(Clone, Debug, PartialEq)]
enum ListenerKey {
    /// The first enabled Audio Listener.
    Listener,
    /// No Audio Listener: the active camera, by component ID.
    Camera(Option<String>),
}

/// How a point moved since the last measured tick.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Moved {
    /// Not seen before: a first tick, a source just enabled or a new
    /// listener. It counts as still.
    First,
    /// At this velocity, in metres a second.
    At([f32; 3]),
    /// Faster than [`MAX_SOUND_SPEED`]: a jump. The shift holds.
    Jumped,
}

impl Moved {
    fn measure(from: Option<[f32; 3]>, to: [f32; 3], dt: f64) -> Self {
        let Some(from) = from else {
            return Self::First;
        };
        let moved = glam::Vec3::from_array(to) - glam::Vec3::from_array(from);
        let speed = moved / dt as f32;
        if speed.is_finite() && speed.length() <= MAX_SOUND_SPEED {
            Self::At(speed.to_array())
        } else {
            Self::Jumped
        }
    }

    fn velocity(self) -> Option<[f32; 3]> {
        match self {
            Self::First => Some([0.0; 3]),
            Self::At(velocity) => Some(velocity),
            Self::Jumped => None,
        }
    }
}

/// One source this pass works on.
struct Entry<'a> {
    id: &'a String,
    position: [f32; 3],
    doppler: f32,
    occlusion: f32,
    weight: f32,
    /// Sounding and within Max Distance of the listener: a ray may test it.
    audible: bool,
    layers: u32,
}

impl MotionState {
    /// Measure this tick's motion and put it in `frame`. `dt` is the scaled
    /// seconds the tick advanced; a pass that does not advance holds the
    /// last shifts. `states` are the sources' committed states, for a
    /// script's Doppler and Occlusion. `walls` is given on ticks whose
    /// rays run; without it every source keeps its last result.
    pub(crate) fn publish(
        &mut self,
        frame: &mut SceneDrawFrame,
        states: &SourceStates,
        dt: f64,
        walls: Option<Walls<'_>>,
    ) {
        self.rays = 0;
        let Some(audio) = frame.audio().cloned() else {
            return self.clear(frame);
        };
        let listener = match audio.listener {
            Some(pose) => Some((ListenerKey::Listener, pose.position)),
            None => frame.camera_pose().map(|pose| {
                let camera = frame.active_camera().map(|c| c.component_id.clone());
                (ListenerKey::Camera(camera), pose.eye)
            }),
        };
        let ears = listener.as_ref().map(|(_, at)| glam::Vec3::from_array(*at));
        // Each spatial source with a Doppler or an Occlusion.
        let entries: Vec<Entry> = audio
            .emitters
            .iter()
            .filter_map(|(id, emitter)| {
                let source = &emitter.source;
                let state = states.get(id);
                let doppler = state.map_or(source.doppler, |s| s.doppler);
                let occlusion = state.map_or(source.occlusion, |s| s.occlusion);
                let weight = source.spatial_blend;
                let audible = state.is_some_and(|s| s.is_playing())
                    && ears.is_some_and(|ears| {
                        ears.distance(glam::Vec3::from_array(emitter.position))
                            <= source.max_distance
                    });
                (weight > 0.0 && (doppler > 0.0 || occlusion > 0.0)).then_some(Entry {
                    id,
                    position: emitter.position,
                    doppler,
                    occlusion,
                    weight,
                    audible,
                    layers: source.occlusion_layers,
                })
            })
            .collect();
        if entries.is_empty() {
            return self.clear(frame);
        }
        if let (Some(walls), Some((key, at))) = (walls, listener.as_ref()) {
            self.cast(&walls, frame, key, *at, &entries);
        }
        // A source no ray may test is not muffled.
        self.blocked.retain(|id, _| {
            entries
                .iter()
                .any(|entry| entry.id == id && entry.audible && entry.occlusion > 0.0)
        });
        let measure = dt >= MIN_DT;
        let listener_moved = listener.as_ref().map_or(Moved::First, |(key, at)| {
            let previous = self
                .listener
                .as_ref()
                .filter(|(last_key, _)| last_key == key)
                .map(|(_, position)| *position);
            Moved::measure(previous, *at, dt)
        });
        let mut sources = BTreeMap::new();
        let mut positions = BTreeMap::new();
        for entry in &entries {
            let held = self
                .published
                .as_ref()
                .and_then(|table| table.sources.get(entry.id))
                .map_or(1.0, |motion| motion.doppler);
            let mut doppler = 1.0;
            if entry.doppler > 0.0 {
                let last = self.sources.get(entry.id).copied();
                let kept = if measure {
                    entry.position
                } else {
                    last.unwrap_or(entry.position)
                };
                positions.insert(entry.id.clone(), kept);
                doppler = if !measure {
                    held
                } else {
                    let shift = listener.as_ref().map(|(_, at)| {
                        let source = Moved::measure(last, entry.position, dt).velocity()?;
                        let ears = listener_moved.velocity()?;
                        Some(doppler_shift(
                            entry.position,
                            source,
                            *at,
                            ears,
                            entry.doppler,
                        ))
                    });
                    match shift {
                        // A jump of either holds the shift it had.
                        Some(None) => held,
                        Some(Some(shift)) => 1.0 + entry.weight * (shift - 1.0),
                        None => 1.0,
                    }
                };
            }
            let blocked = self.blocked.get(entry.id).copied().unwrap_or(false);
            sources.insert(
                entry.id.clone(),
                SourceMotion {
                    doppler,
                    occlusion: if blocked { entry.occlusion } else { 0.0 },
                    occludable: entry.occlusion > 0.0,
                },
            );
        }
        self.sources = positions;
        if measure || self.listener.is_none() {
            self.listener = listener;
        }
        let table = AudioMotion { sources };
        let reuse = self
            .published
            .as_ref()
            .filter(|published| published.as_ref() == &table)
            .cloned();
        let table = reuse.unwrap_or_else(|| Arc::new(table));
        self.published = Some(Arc::clone(&table));
        frame.set_audio_motion(Some(table));
    }

    /// Cast up to [`MAX_OCCLUSION_RAYS`] rays from the listener at `ears`
    /// to the audible sources with an Occlusion: ones never tested first,
    /// then the rest in turn after the last one tested.
    fn cast(
        &mut self,
        walls: &Walls,
        frame: &SceneDrawFrame,
        key: &ListenerKey,
        ears: [f32; 3],
        entries: &[Entry],
    ) {
        let candidates = || entries.iter().filter(|e| e.audible && e.occlusion > 0.0);
        let fresh = candidates().filter(|e| !self.blocked.contains_key(e.id));
        let after = |e: &&Entry| self.cursor.as_ref().is_none_or(|cursor| e.id > cursor);
        let tested = || candidates().filter(|e| self.blocked.contains_key(e.id));
        let turn = tested().filter(after).chain(tested().filter(|e| !after(e)));
        let chosen: Vec<(&Entry, bool)> = fresh
            .map(|e| (e, false))
            .chain(turn.map(|e| (e, true)))
            .take(MAX_OCCLUSION_RAYS)
            .collect();
        let listener_owner = match key {
            ListenerKey::Listener => {
                walls
                    .plan
                    .audio_listener_owners()
                    .iter()
                    .copied()
                    .find(|&index| {
                        walls.world.get(index).is_some_and(|matrix| {
                            matrix.w_axis.truncate().as_vec3().to_array() == ears
                        })
                    })
            }
            ListenerKey::Camera(_) => frame
                .active_camera()
                .and_then(|camera| walls.object_indices.get(&camera.object_id).copied()),
        };
        for (entry, in_turn) in chosen {
            let blocked = walls.physics.is_some_and(|physics| {
                let skip = [walls.plan.audio_source_owner(entry.id), listener_owner];
                physics.sound_blocked(ears, entry.position, entry.layers, skip, walls.parents)
            });
            self.rays += 1;
            self.blocked.insert(entry.id.clone(), blocked);
            if in_turn {
                self.cursor = Some(entry.id.clone());
            }
        }
    }

    /// Rays cast in the last pass.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rays(&self) -> usize {
        self.rays
    }

    fn clear(&mut self, frame: &mut SceneDrawFrame) {
        *self = Self::default();
        frame.set_audio_motion(None);
    }
}
