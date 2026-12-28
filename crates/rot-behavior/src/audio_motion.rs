//! Doppler shifts worked out each tick from how far Audio Sources and the
//! listener moved. The result travels one way, to the sound output in the
//! draw frame's [`AudioMotion`]: no game state, save, Play Check or network
//! value reads it, and the positions kept here are never saved.
use crate::source_audio::SourceStates;
use rot_scene::component_audio::{doppler_shift, AudioMotion, SourceMotion};
use rot_scene::SceneDrawFrame;
use std::{collections::BTreeMap, sync::Arc};

/// A speed, in metres a second, past which a move between two ticks is a
/// jump (a teleport, a respawn, a camera cut) and has no velocity. About
/// 540 km/h; at the default 60 Hz tick, 2.5 m in one tick.
pub(crate) const MAX_SOUND_SPEED: f32 = 150.0;

/// A tick shorter than this, in seconds, measures no velocity: a pass that
/// does not advance time, or Time Scale 0.
const MIN_DT: f64 = 1e-5;

/// What the runtime remembers between ticks to tell how things moved. It is
/// rebuilt empty at every Reset and scene load and is never saved.
#[derive(Clone, Debug, Default)]
pub(crate) struct MotionState {
    /// Where each source with a Doppler was at the last measured tick.
    sources: BTreeMap<String, [f32; 3]>,
    /// Where the listener was, and which listener it was: a camera
    /// switch is a new listener, not a fast one.
    listener: Option<(ListenerKey, [f32; 3])>,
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

impl MotionState {
    /// Measure this tick's motion and put it in `frame`. `dt` is the scaled
    /// seconds the tick advanced; a pass that does not advance holds the
    /// last shifts. `states` are the sources' committed states, for a
    /// script's Doppler.
    pub(crate) fn publish(&mut self, frame: &mut SceneDrawFrame, states: &SourceStates, dt: f64) {
        let Some(audio) = frame.audio().cloned() else {
            return self.clear(frame);
        };
        let doppler = |id: &str, authored: f32| states.get(id).map_or(authored, |s| s.doppler);
        // Each source with a Doppler: where it is, its Doppler and its
        // Spatial Blend, which weights the shift.
        let moving: Vec<(&String, [f32; 3], f32, f32)> = audio
            .emitters
            .iter()
            .map(|(id, emitter)| {
                let source = &emitter.source;
                let amount = doppler(id, source.doppler);
                (id, emitter.position, amount, source.spatial_blend)
            })
            .filter(|(_, _, amount, weight)| *amount > 0.0 && *weight > 0.0)
            .collect();
        if moving.is_empty() {
            return self.clear(frame);
        }
        let listener = match audio.listener {
            Some(pose) => Some((ListenerKey::Listener, pose.position)),
            None => frame.camera_pose().map(|pose| {
                let camera = frame.active_camera().map(|c| c.component_id.clone());
                (ListenerKey::Camera(camera), pose.eye)
            }),
        };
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
        for (id, position, amount, weight) in moving {
            let last = self.sources.get(id).copied();
            let held = self
                .published
                .as_ref()
                .and_then(|table| table.sources.get(id))
                .copied();
            let (kept, motion) = if !measure {
                (last.unwrap_or(position), held.unwrap_or_default())
            } else {
                let shift = listener.as_ref().map(|(_, at)| {
                    let source = Moved::measure(last, position, dt).velocity()?;
                    let ears = listener_moved.velocity()?;
                    Some(doppler_shift(position, source, *at, ears, amount))
                });
                let motion = match shift {
                    // A jump of either holds the shift it had.
                    Some(None) => held.unwrap_or_default(),
                    Some(Some(shift)) => SourceMotion {
                        doppler: 1.0 + weight * (shift - 1.0),
                    },
                    None => SourceMotion::default(),
                };
                (position, motion)
            };
            self.sources.insert(id.clone(), kept);
            sources.insert(id.clone(), motion);
        }
        self.sources.retain(|id, _| sources.contains_key(id));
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

    fn clear(&mut self, frame: &mut SceneDrawFrame) {
        *self = Self::default();
        frame.set_audio_motion(None);
    }
}
