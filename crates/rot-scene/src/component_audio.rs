//! Authored audio settings, committed commands, and render-frame emitter poses.
use crate::audio_beat::BeatUnit;
use crate::audio_mixer::SFX_BUS;
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy, TransformCameraPose};
use crate::{validate_id, SceneError};
use glam::{DMat4, DQuat, Vec3};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rolloff {
    #[default]
    Logarithmic,
    Linear,
}

fn default_bus() -> String {
    SFX_BUS.into()
}

fn is_default_bus(bus: &str) -> bool {
    bus == SFX_BUS
}

fn one() -> f32 {
    1.0
}
fn fifty() -> f32 {
    50.0
}
fn yes() -> bool {
    true
}
fn is_one(value: &f32) -> bool {
    *value == 1.0
}
fn is_fifty(value: &f32) -> bool {
    *value == 50.0
}
fn all_layers() -> u32 {
    u32::MAX
}

fn is_all_layers(layers: &u32) -> bool {
    *layers == u32::MAX
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn is_logarithmic(value: &Rolloff) -> bool {
    *value == Rolloff::Logarithmic
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default = "default_bus", skip_serializing_if = "is_default_bus")]
    pub bus: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volume: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub pitch: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub looping: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub play_on_start: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub spatial_blend: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub min_distance: f32,
    #[serde(default = "fifty", skip_serializing_if = "is_fifty")]
    pub max_distance: f32,
    #[serde(default, skip_serializing_if = "is_logarithmic")]
    pub rolloff: Rolloff,
    /// More clips to pick from, with the Audio Clip, on each play.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<String>,
    /// Each play changes the pitch by up to this share, up or down: 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pitch_variation: f32,
    /// Each play lowers the volume by up to this share: 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub volume_variation: f32,
    /// How much moving toward or away from the listener raises or lowers
    /// the pitch: 0 is off, 1 is true to life, up to [`MAX_DOPPLER`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub doppler: f32,
    /// How much a collider between it and the listener lowers and muffles
    /// it: 0 is off, 1 is the most.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub occlusion: f32,
    /// The collision layers whose colliders block it, a bit per layer.
    #[serde(default = "all_layers", skip_serializing_if = "is_all_layers")]
    pub occlusion_layers: u32,
    /// The scene's beat clock starts with this source and stops with it,
    /// at the Tempo of the Sound it plays.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sets_beat: bool,
}

impl Default for AudioSource {
    fn default() -> Self {
        Self {
            clip: None,
            bus: default_bus(),
            volume: 1.0,
            pitch: 1.0,
            looping: false,
            play_on_start: true,
            spatial_blend: 0.0,
            min_distance: 1.0,
            max_distance: 50.0,
            rolloff: Rolloff::Logarithmic,
            clips: Vec::new(),
            pitch_variation: 0.0,
            volume_variation: 0.0,
            doppler: 0.0,
            occlusion: 0.0,
            occlusion_layers: all_layers(),
            sets_beat: false,
        }
    }
}

impl AudioSource {
    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        if let Some(clip) = &self.clip {
            validate_id(clip)?;
        }
        validate_id(&self.bus)?;
        for (label, value, min, max) in [
            ("Volume", self.volume, 0.0, 1.0),
            ("Pitch", self.pitch, 0.1, 3.0),
            ("Spatial Blend", self.spatial_blend, 0.0, 1.0),
            ("Min Distance", self.min_distance, 0.001, 1e6),
            ("Max Distance", self.max_distance, 0.001, 1e6),
            ("Doppler", self.doppler, 0.0, MAX_DOPPLER),
            ("Occlusion", self.occlusion, 0.0, 1.0),
        ] {
            if !(min..=max).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "Audio Source {id} {label} must be between {min} and {max}."
                )));
            }
        }
        if self.min_distance > self.max_distance {
            return Err(SceneError::Invalid(format!(
                "Audio Source {id} Max Distance must be at least Min Distance."
            )));
        }
        self.validate_variations(id)
    }

    pub fn spatial_mix(&self, position: [f32; 3], listener: Option<AudioPose>) -> SpatialMix {
        let Some(listener) = listener else {
            return SpatialMix {
                gain: 1.0,
                pan: 0.0,
            };
        };
        let delta = Vec3::from_array(position) - Vec3::from_array(listener.position);
        let distance = delta.length();
        let right = Vec3::from_array(listener.forward)
            .cross(Vec3::from_array(listener.up))
            .normalize_or_zero();
        let pan = delta.normalize_or_zero().dot(right).clamp(-1.0, 1.0);
        let attenuation = if distance <= self.min_distance {
            1.0
        } else if distance >= self.max_distance {
            0.0
        } else {
            let fraction = (distance - self.min_distance) / (self.max_distance - self.min_distance);
            match self.rolloff {
                Rolloff::Linear => 1.0 - fraction,
                Rolloff::Logarithmic => (1.0 - fraction) * self.min_distance / distance,
            }
        };
        SpatialMix {
            gain: 1.0 - self.spatial_blend * (1.0 - attenuation),
            pan: pan * self.spatial_blend,
        }
    }
}

/// The most extra clips one Audio Source can pick from.
pub const MAX_AUDIO_CLIPS: usize = 256;

/// What one play of a source with variations uses: the clip, as an index
/// where 0 is the Audio Clip and `n` is `clips[n - 1]`, and factors for its
/// pitch and volume.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Variation {
    pub clip: u16,
    pub pitch: f32,
    pub volume: f32,
}

impl Variation {
    /// The Audio Clip as it is.
    pub const NONE: Self = Self {
        clip: 0,
        pitch: 1.0,
        volume: 1.0,
    };
}

impl AudioSource {
    fn validate_variations(&self, id: &str) -> Result<(), SceneError> {
        for (label, value) in [
            ("Pitch Variation", self.pitch_variation),
            ("Volume Variation", self.volume_variation),
        ] {
            if !(0.0..=1.0).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "Audio Source {id} {label} must be between 0 and 1."
                )));
            }
        }
        if self.clips.is_empty() {
            return Ok(());
        }
        if self.clip.is_none() {
            return Err(SceneError::Invalid(format!(
                "Audio Source {id} needs an Audio Clip before it can have Clips."
            )));
        }
        if self.clips.len() > MAX_AUDIO_CLIPS {
            return Err(SceneError::Invalid(format!(
                "Audio Source {id} can have at most {MAX_AUDIO_CLIPS} Clips."
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for clip in self.clip_ids() {
            validate_id(clip)?;
            if !seen.insert(clip) {
                return Err(SceneError::Invalid(format!(
                    "Audio Source {id} lists the clip {clip} twice."
                )));
            }
        }
        Ok(())
    }

    /// Whether each play picks a clip, pitch or volume.
    pub fn has_variations(&self) -> bool {
        !self.clips.is_empty() || self.pitch_variation > 0.0 || self.volume_variation > 0.0
    }

    /// The Audio Clip, then the extra Clips.
    pub fn clip_ids(&self) -> impl Iterator<Item = &str> {
        self.clip.iter().chain(&self.clips).map(String::as_str)
    }

    /// The clip a variation plays: 0 is the Audio Clip.
    pub fn clip_at(&self, index: u16) -> Option<&str> {
        match index {
            0 => self.clip.as_deref(),
            n => self.clips.get(usize::from(n) - 1).map(String::as_str),
        }
    }

    /// Pick one play's clip, pitch and volume. `random` returns numbers in
    /// `[0, 1)`. With two or more clips the clip after `last` is never
    /// `last` again. Draws one number for the clip when there are two or
    /// more, then one for pitch and one for volume when each varies.
    pub fn pick(&self, last: Option<u16>, mut random: impl FnMut() -> f32) -> Variation {
        let count = (self.clip.is_some() as usize + self.clips.len()).min(usize::from(u16::MAX));
        let clip = if count < 2 {
            0
        } else {
            let draw =
                |choices: usize, random: f32| ((random * choices as f32) as usize).min(choices - 1);
            match last.map(usize::from).filter(|last| *last < count) {
                Some(last) => {
                    let index = draw(count - 1, random());
                    if index >= last {
                        index + 1
                    } else {
                        index
                    }
                }
                None => draw(count, random()),
            }
        } as u16;
        let pitch = if self.pitch_variation > 0.0 {
            1.0 + self.pitch_variation * (2.0 * random() - 1.0)
        } else {
            1.0
        };
        let volume = if self.volume_variation > 0.0 {
            1.0 - self.volume_variation * random()
        } else {
            1.0
        };
        Variation {
            clip,
            pitch,
            volume,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialMix {
    pub gain: f32,
    pub pan: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioPose {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

impl From<TransformCameraPose> for AudioPose {
    fn from(pose: TransformCameraPose) -> Self {
        Self {
            position: pose.eye,
            forward: pose.forward,
            up: pose.up,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub source: Arc<AudioSource>,
    pub position: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioFrame {
    pub listener: Option<AudioPose>,
    pub emitters: BTreeMap<String, Emitter>,
    /// Enabled Audio Reverb Zones where they are this frame.
    pub zones: Vec<crate::audio_zone::ZoneFrame>,
}

/// The largest Doppler a source can have.
pub const MAX_DOPPLER: f32 = 5.0;

/// The speed of sound in metres a second, which Doppler 1 uses.
pub const SPEED_OF_SOUND: f32 = 343.0;

/// The most and least a Doppler shift can scale a source's rate.
pub const DOPPLER_SHIFT_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;

/// What a tick worked out for one Audio Source from how it and the listener
/// moved, as plain numbers the output plays by. Nothing in the game reads
/// them back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceMotion {
    /// The factor on the playback rate from Doppler, already weighted by
    /// Spatial Blend: 1 when the two are not closing or parting.
    pub doppler: f32,
    /// How muffled the source is meant to be, 0 to 1: its Occlusion while
    /// a wall stands between it and the listener, 0 when clear. The
    /// output eases toward it.
    pub occlusion: f32,
    /// Whether the source has an Occlusion, so its voices get a filter.
    pub occludable: bool,
}

impl Default for SourceMotion {
    fn default() -> Self {
        Self {
            doppler: 1.0,
            occlusion: 0.0,
            occludable: false,
        }
    }
}

/// The longest a wall takes to muffle a source fully, or to clear it.
pub const OCCLUSION_EASE_SECONDS: f32 = 0.15;

/// How far a fully muffled source is lowered, in decibels.
pub const OCCLUSION_DECIBELS: f32 = -12.0;

/// The low-pass cutoff of a source with no muffling and of one fully
/// muffled, in hertz; between, it moves evenly in octaves.
pub const OCCLUSION_CUTOFF: (f32, f32) = (20_000.0, 500.0);

/// The low-pass cutoff in hertz for `occlusion`, 0 to 1.
pub fn occlusion_cutoff(occlusion: f32) -> f32 {
    let (open, closed) = OCCLUSION_CUTOFF;
    open * (closed / open).powf(occlusion.clamp(0.0, 1.0))
}

/// Each Audio Source with a Doppler or an Occlusion, by component ID. A
/// draw frame carries it beside its [`AudioFrame`] only while some source
/// has one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioMotion {
    pub sources: BTreeMap<String, SourceMotion>,
}

/// The factor on a source's playback rate for how fast it and the listener
/// close (raise) or part (lower) along the line between them, in metres a
/// second. `amount` scales both speeds, so 1 is true to life and 2 doubles
/// the shift. Held to [`DOPPLER_SHIFT_RANGE`]; 1 when the two are in the
/// same place or a value is not finite.
pub fn doppler_shift(
    source: [f32; 3],
    source_velocity: [f32; 3],
    listener: [f32; 3],
    listener_velocity: [f32; 3],
    amount: f32,
) -> f32 {
    let toward = Vec3::from_array(listener) - Vec3::from_array(source);
    let distance = toward.length();
    if amount <= 0.0 || !distance.is_finite() || distance < 1e-4 {
        return 1.0;
    }
    let toward = toward / distance;
    let half = SPEED_OF_SOUND * 0.5;
    // Each speed along the line, held under half the speed of sound so the
    // ratio stays positive; the range below clamps the rest.
    let source_closing = (Vec3::from_array(source_velocity).dot(toward) * amount).min(half);
    let listener_closing = (-Vec3::from_array(listener_velocity).dot(toward) * amount).max(-half);
    let shift = (SPEED_OF_SOUND + listener_closing) / (SPEED_OF_SOUND - source_closing);
    if shift.is_finite() {
        shift.clamp(*DOPPLER_SHIFT_RANGE.start(), *DOPPLER_SHIFT_RANGE.end())
    } else {
        1.0
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AudioPlan {
    listeners: Vec<usize>,
    emitters: BTreeMap<String, (usize, Arc<AudioSource>)>,
    zones: Vec<(usize, crate::audio_zone::AudioReverbZone)>,
}

impl AudioPlan {
    pub(crate) fn new(scene: &ComponentScene, hierarchy: &ObjectHierarchy) -> Option<Self> {
        let mut listeners = Vec::new();
        let mut emitters = BTreeMap::new();
        let mut zones = Vec::new();
        for &index in &hierarchy.order {
            if !hierarchy.effectively_enabled[index] {
                continue;
            }
            for component in scene.objects[index].components.iter().filter(|c| c.enabled) {
                match &component.kind {
                    Component::AudioSource(source) => {
                        emitters.insert(component.id.clone(), (index, Arc::new(source.clone())));
                    }
                    Component::AudioListener => {
                        listeners.push(index);
                    }
                    Component::AudioReverbZone(zone) => {
                        zones.push((index, zone.clone()));
                    }
                    _ => {}
                }
            }
        }
        (!listeners.is_empty() || !emitters.is_empty() || !zones.is_empty()).then_some(Self {
            listeners,
            emitters,
            zones,
        })
    }

    /// The object index of an Audio Source by its component ID.
    pub(crate) fn source_owner(&self, id: &str) -> Option<usize> {
        self.emitters.get(id).map(|(index, _)| *index)
    }

    /// The object index of each Audio Listener, in Hierarchy order.
    pub(crate) fn listener_owners(&self) -> &[usize] {
        &self.listeners
    }

    pub(crate) fn frame(
        &self,
        world: &[DMat4],
        rotations: &[DQuat],
        effective: Option<&[bool]>,
    ) -> Arc<AudioFrame> {
        let enabled = |index: usize| effective.is_none_or(|mask| mask[index]);
        let position = |index: usize| {
            let point = world[index].w_axis.truncate().as_vec3();
            point.is_finite().then(|| point.to_array())
        };
        Arc::new(AudioFrame {
            listener: self
                .listeners
                .iter()
                .copied()
                .filter(|&index| enabled(index))
                .find_map(|index| {
                    let position = position(index)?;
                    let rotation = rotations[index];
                    Some(AudioPose {
                        position,
                        forward: (rotation * -glam::DVec3::Z).as_vec3().to_array(),
                        up: (rotation * glam::DVec3::Y).as_vec3().to_array(),
                    })
                }),
            emitters: self
                .emitters
                .iter()
                .filter(|(_, (index, _))| enabled(*index))
                .filter_map(|(id, (index, source))| {
                    Some((
                        id.clone(),
                        Emitter {
                            source: Arc::clone(source),
                            position: position(*index)?,
                        },
                    ))
                })
                .collect(),
            zones: self
                .zones
                .iter()
                .filter(|(index, _)| enabled(*index) && world[*index].is_finite())
                .map(|(index, zone)| crate::audio_zone::ZoneFrame {
                    zone: zone.clone(),
                    world: world[*index],
                })
                .collect(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioCommand {
    pub source_id: String,
    #[serde(flatten)]
    pub action: SourceAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum SourceAction {
    Play,
    Stop,
    Pause,
    SetVolume(f32),
    SetPitch(f32),
    SetLooping(bool),
    /// A script's Doppler for the source, 0 to [`MAX_DOPPLER`]. The runtime
    /// keeps it and carries the shift it makes in [`AudioMotion`].
    SetDoppler(f32),
    /// Sets how much a wall muffles the source, 0 to 1.
    SetOcclusion(f32),
    OneShot(f32),
    /// Play a clip and offsets picked from the source's variations.
    PlayVariation(Variation),
    /// A one shot with its volume multiplier and a picked variation.
    OneShotVariation(f32, Variation),
    /// Move the source's level in the mixer over time.
    Fade(SourceFade),
    /// A script's `fade_in`: start the source if it is stopped and move its
    /// level to its Volume. Lowered to `Fade` when the tick commits.
    FadeIn {
        seconds: f32,
        equal_power: bool,
    },
    /// A script's `fade_out`: move the level to 0, then stop and rewind.
    /// Lowered to `Fade` and, at the end, `Stop` when the tick commits.
    FadeOut {
        seconds: f32,
        equal_power: bool,
    },
    /// A script's `fade_to`: a new Volume reached over time. Lowered to
    /// `Fade` when the tick commits.
    FadeTo {
        volume: f32,
        seconds: f32,
    },
    /// A Timeline sound clip starting or restarting: play the source `at`
    /// seconds into its clip, rising from silence to `gain` times its
    /// Volume over `fade_in` seconds. Lowered to `Stop` and a starting
    /// `Fade` when the tick commits.
    PlayAt {
        at: f32,
        fade_in: f32,
        gain: f32,
    },
    /// A script's request for the next beat or bar. Lowered to `AtBeat`
    /// when the tick commits, or done at once without a clock.
    OnBeat(BeatUnit, BeatRequest),
    /// Start, stop or change the scene's beat clock. It names no source and
    /// the mixer is not sent it; the clock itself goes with each tick.
    Clock(ClockRequest),
    /// Do something on a beat of the clock, in the mixer.
    AtBeat(AtBeat),
    /// Drop the start still waiting for a beat. What sounds goes on.
    CancelBeat,
}

/// What a script asks for on a beat or bar.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BeatRequest {
    Play,
    OneShot(f32),
    Stop,
    /// The two halves of a crossfade.
    FadeIn(f32),
    FadeOut(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockRequest {
    Start { tempo: f64, beats_in_bar: u32 },
    Stop,
    Tempo(f64),
}

/// Something for the mixer to do on a beat, numbered from 0. A beat its own
/// count has passed becomes the next beat, or the next bar.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct AtBeat {
    /// The run of the clock the beat is counted in.
    pub run: u64,
    pub beat: i64,
    pub on: BeatUnit,
    #[serde(rename = "do")]
    pub what: BeatOrder,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BeatOrder {
    /// Start the source, ending what it plays then. `seconds` is its fade
    /// in, 0 for none, and `position` where in the clip it starts.
    Start {
        pick: Variation,
        position: f32,
        fade: f32,
    },
    OneShot {
        gain: f32,
        pick: Variation,
        position: f32,
    },
    Stop,
    /// Start a fade to silence, on an equal power curve.
    FadeOut(f32),
}

/// A change of level the mixer makes sample by sample, from the level the
/// source has reached.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SourceFade {
    /// The level at the end, 0 to 1.
    pub level: f32,
    /// 0 changes at once, with the same short ramp as a volume change.
    pub seconds: f32,
    /// Sine and cosine curves, so two sources crossing keep their power.
    pub equal_power: bool,
    /// The source was stopped: start it at level 0 with this pick.
    pub start: Option<Variation>,
    /// For a start, the seconds into the clip it plays from. Not written
    /// when 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub position: f32,
}

/// The longest fade a script can ask for, in seconds.
pub const MAX_FADE_SECONDS: f32 = 600.0;

/// The level of a fade from `from` to `to` at `t` from 0 to 1. Linear, or
/// a quarter sine up and a quarter cosine down, whose squares sum to 1 when
/// two sources cross.
pub fn fade_level(from: f32, to: f32, t: f32, equal_power: bool) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if !equal_power {
        from + (to - from) * t
    } else if to >= from {
        from + (to - from) * (t * std::f32::consts::FRAC_PI_2).sin()
    } else {
        to + (from - to) * (t * std::f32::consts::FRAC_PI_2).cos()
    }
}

#[cfg(test)]
mod mixer_tests {
    use super::*;

    #[test]
    fn variations_are_optional_ranged_and_never_repeat_a_clip() {
        // A source without variations writes exactly what it wrote before.
        let plain: AudioSource = serde_json::from_str(r#"{"clip":"bell","volume":0.5}"#).unwrap();
        assert!(!plain.has_variations());
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"clip":"bell","volume":0.5}"#
        );
        let varied: AudioSource = serde_json::from_str(
            r#"{"clip":"a","clips":["b","c"],"pitch_variation":0.1,"volume_variation":0.25}"#,
        )
        .unwrap();
        varied.validate("steps").unwrap();
        assert_eq!(
            serde_json::from_value::<AudioSource>(serde_json::to_value(&varied).unwrap()).unwrap(),
            varied
        );
        assert_eq!(varied.clip_ids().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(
            (varied.clip_at(0), varied.clip_at(2), varied.clip_at(3)),
            (Some("a"), Some("c"), None)
        );
        let refused = |change: fn(&mut AudioSource)| {
            let mut source = varied.clone();
            change(&mut source);
            source.validate("steps").unwrap_err().to_string()
        };
        assert!(refused(|s| s.clip = None).contains("needs an Audio Clip"));
        assert!(refused(|s| s.clips.push("a".into())).contains("twice"));
        assert!(refused(|s| s.pitch_variation = 1.5).contains("Pitch Variation"));
        assert!(refused(|s| s.volume_variation = -0.1).contains("Volume Variation"));
        assert!(refused(|s| s.clips = vec!["x".into(); MAX_AUDIO_CLIPS + 1]).contains("at most"));
        assert!(!refused(|s| s.clips.push("not an id".into())).is_empty());

        // Picks over many plays: no clip twice in a row, every clip, ranges.
        let mut state = 7_u32;
        let mut random = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 16_777_216.0
        };
        let mut last = None;
        let mut seen = [0; 3];
        for _ in 0..3_000 {
            let pick = varied.pick(last, &mut random);
            assert_ne!(Some(pick.clip), last);
            seen[usize::from(pick.clip)] += 1;
            assert!((0.9..=1.1).contains(&pick.pitch) && (0.75..=1.0).contains(&pick.volume));
            last = Some(pick.clip);
        }
        assert!(seen.iter().all(|count| *count > 800), "{seen:?}");
        // One clip and no ranges: the Audio Clip as it is, drawing nothing.
        let mut draws = 0;
        assert_eq!(
            plain.pick(Some(0), || {
                draws += 1;
                0.5
            }),
            Variation::NONE
        );
        assert_eq!(draws, 0);
    }

    #[test]
    fn older_sources_default_to_sfx_and_custom_ids_round_trip() {
        let source: AudioSource = serde_json::from_str(r#"{"clip":"bell"}"#).unwrap();
        assert_eq!(source.bus, SFX_BUS);
        assert!(serde_json::to_value(&source).unwrap().get("bus").is_none());

        let source = AudioSource {
            bus: "deleted-custom-bus".into(),
            ..source
        };
        source.validate("source").unwrap();
        let reopened: AudioSource =
            serde_json::from_value(serde_json::to_value(&source).unwrap()).unwrap();
        assert_eq!(reopened, source);
        assert!(AudioSource {
            bus: "invalid bus ID".into(),
            ..source
        }
        .validate("source")
        .is_err());
    }
}
