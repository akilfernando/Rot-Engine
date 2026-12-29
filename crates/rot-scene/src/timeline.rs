//! Authored timelines: keyed transforms for objects in the scene. The runtime
//! that plays them lives in `rot-behavior`.
use crate::{SceneError, Transform};
use serde::{Deserialize, Serialize};

pub const MAX_TIMELINE_DURATION: f32 = 3600.0;
pub const MAX_TIMELINE_SPEED: f32 = 100.0;
pub const MAX_TIMELINE_TRACKS: usize = 64;
pub const MAX_TIMELINE_KEYS: usize = 256;
pub const MAX_TIMELINE_EVENTS: usize = 64;
pub const MAX_TIMELINE_EVENT_NAME: usize = 128;
pub const MAX_TIMELINE_EVENT_TEXT: usize = 128;
/// Most entries in each list other than tracks and events: activations,
/// audio entries, camera cuts, animations, clips, fades, effects and
/// Timelines.
pub const MAX_TIMELINE_ENTRIES: usize = 64;

/// How a key's value turns into the next key's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineEase {
    /// A steady change.
    #[default]
    Linear,
    /// Starts and ends gently (3t² − 2t³).
    Smooth,
    /// Starts slowly and speeds up (t²), as a script curve's.
    EaseIn,
    /// Starts fast and slows down (t(2 − t)), as a script curve's.
    EaseOut,
    /// Follows the key's `curve` handles.
    Curve,
    /// Holds, then jumps at the next key.
    Step,
}

/// The two handles of a cubic Bézier from (0, 0) to (1, 1), as in CSS:
/// `[x1, y1, x2, y2]`. Each `x` is time and stays in 0..=1; each `y` is
/// value and may run from -1 to 2 to overshoot or anticipate.
pub type CurveHandles = [f32; 4];

/// The value range a curve handle may reach.
pub const CURVE_HANDLE_Y: std::ops::RangeInclusive<f32> = -1.0..=2.0;

/// Bisection steps when solving a curve's time; enough for f32.
const CURVE_STEPS: usize = 32;

impl TimelineEase {
    pub const ALL: [Self; 6] = [
        Self::Linear,
        Self::Smooth,
        Self::EaseIn,
        Self::EaseOut,
        Self::Curve,
        Self::Step,
    ];

    /// Where a fraction of the way through the stretch lands. A curve
    /// without handles runs steadily; keys use [`Self::shape_with`].
    pub fn shape(self, fraction: f32) -> f32 {
        self.shape_with(None, fraction)
    }

    /// Where a fraction of the way through the stretch lands, given the
    /// key's curve handles. Every sampler of keys goes through this.
    pub fn shape_with(self, handles: Option<CurveHandles>, fraction: f32) -> f32 {
        match self {
            Self::Linear => fraction,
            Self::Smooth => fraction * fraction * (3.0 - 2.0 * fraction),
            Self::EaseIn => fraction * fraction,
            Self::EaseOut => fraction * (2.0 - fraction),
            Self::Curve => handles.map_or(fraction, |handles| curve_shape(handles, fraction)),
            Self::Step => 0.0,
        }
    }

    /// Handles that draw this ease, so switching a key to `Curve` keeps its
    /// motion. Step has no such curve and starts as Ease In Out.
    pub fn as_curve(self) -> CurveHandles {
        match self {
            Self::Linear => [THIRD, THIRD, TWO_THIRDS, TWO_THIRDS],
            Self::EaseIn => CurvePreset::EaseIn.handles(),
            Self::EaseOut => CurvePreset::EaseOut.handles(),
            Self::Smooth | Self::Curve | Self::Step => CurvePreset::EaseInOut.handles(),
        }
    }
}

const THIRD: f32 = 1.0 / 3.0;
const TWO_THIRDS: f32 = 2.0 / 3.0;

/// One Bézier coordinate at parameter `s` for handle coordinates `a` and
/// `b`, using only adds and multiplies so every platform gives the same bits.
pub fn bezier(a: f32, b: f32, s: f32) -> f32 {
    let r = 1.0 - s;
    3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
}

/// The curve's value at a fraction of its time. A fixed number of bisection
/// steps finds the parameter whose time is `fraction`, then reads the value
/// there. Time rises with the parameter because both `x` handles are in 0..=1.
pub fn curve_shape(handles: CurveHandles, fraction: f32) -> f32 {
    let [x1, y1, x2, y2] = handles;
    if fraction <= 0.0 {
        return 0.0;
    }
    if fraction >= 1.0 {
        return 1.0;
    }
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..CURVE_STEPS {
        let middle = (low + high) * 0.5;
        if bezier(x1, x2, middle) < fraction {
            low = middle;
        } else {
            high = middle;
        }
    }
    bezier(y1, y2, (low + high) * 0.5)
}

/// Why a key's ease and handles are refused, or `None` when they are fine.
pub fn curve_problem(ease: TimelineEase, handles: Option<&CurveHandles>) -> Option<&'static str> {
    match (ease, handles) {
        (TimelineEase::Curve, None) => Some("has ease curve without curve [x1, y1, x2, y2]"),
        (TimelineEase::Curve, Some([x1, y1, x2, y2])) => {
            let x_ok = [x1, x2].into_iter().all(|x| (0.0..=1.0).contains(x));
            let y_ok = [y1, y2].into_iter().all(|y| CURVE_HANDLE_Y.contains(y));
            (!x_ok || !y_ok).then_some("curve handles need x in 0..=1 and y in -1..=2")
        }
        (_, Some(_)) => Some("has curve handles but its ease is not curve"),
        (_, None) => None,
    }
}

/// A starting shape for a curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurvePreset {
    EaseIn,
    EaseOut,
    EaseInOut,
    /// Passes the next key's value and settles back.
    Overshoot,
    /// Pulls back first, then moves.
    Anticipate,
}

impl CurvePreset {
    pub const ALL: [Self; 5] = [
        Self::EaseIn,
        Self::EaseOut,
        Self::EaseInOut,
        Self::Overshoot,
        Self::Anticipate,
    ];

    /// The handles. Ease In, Ease Out and Ease In Out draw exactly the
    /// script curves' t², t(2 − t) and 3t² − 2t³.
    pub fn handles(self) -> CurveHandles {
        match self {
            Self::EaseIn => [THIRD, 0.0, TWO_THIRDS, THIRD],
            Self::EaseOut => [THIRD, TWO_THIRDS, TWO_THIRDS, 1.0],
            Self::EaseInOut => [THIRD, 0.0, TWO_THIRDS, 1.0],
            Self::Overshoot => [0.34, 1.56, 0.64, 1.0],
            Self::Anticipate => [0.36, 0.0, 0.66, -0.56],
        }
    }
}

/// A pose at a moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineKey {
    pub time: f32,
    #[serde(default)]
    pub translation: [f32; 3],
    /// Euler angles in radians, as in a transform.
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "one")]
    pub scale: [f32; 3],
    /// Shapes the stretch from this key to the next.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: TimelineEase,
    /// The handles when the ease is `curve`; written only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<CurveHandles>,
}

fn one() -> [f32; 3] {
    [1.0; 3]
}

fn is_linear(ease: &TimelineEase) -> bool {
    *ease == TimelineEase::Linear
}

impl TimelineKey {
    /// A key holding a transform.
    pub fn at(time: f32, pose: &Transform) -> Self {
        Self {
            time,
            translation: pose.translation,
            rotation: pose.rotation,
            scale: pose.scale,
            ease: TimelineEase::Linear,
            curve: None,
        }
    }

    /// Where a fraction of the way to the next key lands.
    pub fn shape(&self, fraction: f32) -> f32 {
        self.ease.shape_with(self.curve, fraction)
    }

    fn pose(&self) -> Transform {
        Transform {
            translation: self.translation,
            rotation: self.rotation,
            scale: self.scale,
        }
    }
}

/// The keys for one object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineTrack {
    /// ID of the object this track moves.
    pub target: String,
    pub keys: Vec<TimelineKey>,
}

impl TimelineTrack {
    /// The pose at a time: the first key before it, the last key after it,
    /// and between two keys each component on its way from one to the other.
    pub fn sample(&self, time: f32) -> Option<Transform> {
        let next = self.keys.partition_point(|key| key.time <= time);
        let Some(from) = next.checked_sub(1).map(|index| &self.keys[index]) else {
            return self.keys.first().map(TimelineKey::pose);
        };
        let Some(to) = self.keys.get(next) else {
            return Some(from.pose());
        };
        let amount = from.shape((time - from.time) / (to.time - from.time));
        let mix = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount);
        Some(Transform {
            translation: mix(from.translation, to.translation),
            rotation: mix(from.rotation, to.rotation),
            scale: mix(from.scale, to.scale),
        })
    }
}

/// A named moment: scripts on the Timeline's object hear it when playback
/// reaches its time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineEvent {
    pub time: f32,
    pub name: String,
    /// Passed to `on_animation_event` as its fifth argument. Not written when
    /// there is none, so older scenes save as they did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<TimelineEventValue>,
}

/// A value an event carries: a number or a text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TimelineEventValue {
    Number(f64),
    Text(String),
}

/// A stretch of time an object is switched on: from `start`, up to but not
/// including `end`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineActivation {
    /// ID of the object switched on.
    pub target: String,
    pub start: f32,
    pub end: f32,
}

/// An Audio Source played at a moment: once in full, or, with a `length`,
/// as a sound clip that follows the Timeline. The clip fields are not
/// written when unset, so a one-shot saves as it did before they existed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineAudio {
    pub time: f32,
    /// ID of an Audio Source component.
    pub source: String,
    /// Volume of the one-shot or clip, 0..1, times the source's Volume.
    #[serde(default = "full_volume")]
    pub volume: f32,
    /// Seconds the clip plays for. None plays the sound once in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    /// Seconds into the sound the clip starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f32>,
    /// Seconds the clip takes to rise from silence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f32>,
    /// Seconds before its end the clip starts falling to silence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f32>,
}

fn full_volume() -> f32 {
    1.0
}

/// A sound clip's place on the Timeline and in its sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundClip {
    /// Timeline seconds the clip starts and ends at; it sounds in
    /// `start..end`.
    pub start: f32,
    pub end: f32,
    /// Seconds into the sound at `start`.
    pub offset: f32,
    pub fade_in: f32,
    pub fade_out: f32,
}

impl SoundClip {
    /// Whether the clip sounds at a Timeline time.
    pub fn sounds_at(&self, time: f64) -> bool {
        f64::from(self.start) <= time && time < f64::from(self.end)
    }

    /// Seconds into the sound at a Timeline time inside the clip.
    pub fn position(&self, time: f64) -> f64 {
        f64::from(self.offset) + (time - f64::from(self.start)).max(0.0)
    }

    /// The Timeline time its fade out starts.
    pub fn fade_out_start(&self) -> f64 {
        f64::from(self.end) - f64::from(self.fade_out)
    }
}

impl TimelineAudio {
    /// A sound played once in full at `time`.
    pub fn one_shot(time: f32, source: impl Into<String>, volume: f32) -> Self {
        Self {
            time,
            source: source.into(),
            volume,
            length: None,
            offset: None,
            fade_in: None,
            fade_out: None,
        }
    }

    /// The entry as a sound clip, when it has a length.
    pub fn clip(&self) -> Option<SoundClip> {
        let length = self.length?;
        Some(SoundClip {
            start: self.time,
            end: self.time + length,
            offset: self.offset.unwrap_or(0.0),
            fade_in: self.fade_in.unwrap_or(0.0),
            fade_out: self.fade_out.unwrap_or(0.0),
        })
    }
}

/// A moment the view cuts or blends to a camera.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineCameraCut {
    pub time: f32,
    /// ID of a Camera component.
    pub camera: String,
    /// Seconds to blend from the previous camera; 0 cuts.
    #[serde(default)]
    pub blend: f32,
}

/// An Animator state started at a moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineAnimation {
    pub time: f32,
    /// ID of an Animator component with a state machine.
    pub animator: String,
    /// Name of one of its states. A name it no longer has is skipped.
    pub state: String,
    /// Seconds to cross-fade from the current state; 0 switches at once.
    #[serde(default)]
    pub crossfade: f32,
}

/// One of a model's animation clips played on an Animator for a stretch of
/// time, in place of what the Animator shows. It needs no state machine,
/// and the Animator carries on after it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineClip {
    pub time: f32,
    /// Seconds it plays for; it shows in `time..time + length`.
    pub length: f32,
    /// ID of an Animator component.
    pub animator: String,
    /// Asset ID of one of the clips of the Animator's model.
    pub clip: String,
    /// Seconds into the clip at `time`. Not written when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f32,
    /// Clip seconds per Timeline second. Not written when 1.
    #[serde(default = "full_volume", skip_serializing_if = "is_one")]
    pub speed: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

/// The fastest a Timeline clip plays, in clip seconds per Timeline second.
pub const MAX_TIMELINE_CLIP_SPEED: f32 = 10.0;

impl TimelineClip {
    /// Whether the clip shows at a Timeline time.
    pub fn plays_at(&self, time: f64) -> bool {
        let start = f64::from(self.time);
        start <= time && time < start + f64::from(self.length)
    }

    /// Clip seconds at a Timeline time; the clip repeats past its end.
    pub fn clip_time(&self, time: f64) -> f64 {
        f64::from(self.offset) + (time - f64::from(self.time)).max(0.0) * f64::from(self.speed)
    }
}

/// The clip that shows on `animator` at a Timeline time: among those
/// playing then, the one that started last, or the later in the list.
pub fn clip_at<'a>(
    clips: &'a [TimelineClip],
    animator: &str,
    time: f64,
) -> Option<&'a TimelineClip> {
    clips
        .iter()
        .filter(|clip| clip.animator == animator && clip.plays_at(time))
        .max_by(|a, b| a.time.total_cmp(&b.time))
}

/// What validation needs to know about the scene around a Timeline.
pub trait TimelineScene {
    /// The object exists.
    fn object_exists(&self, id: &str) -> bool;
    /// The object holds the Timeline, itself or through a child.
    fn holds_timeline(&self, id: &str) -> bool;
    /// The component exists and is an Audio Source.
    fn is_audio_source(&self, id: &str) -> bool;
    /// The component exists and is a Camera.
    fn is_camera(&self, id: &str) -> bool;
    /// For an Animator, whether it has a state machine; `None` when the
    /// component is missing or not an Animator.
    fn animator_has_states(&self, id: &str) -> Option<bool>;
    /// The component exists and is a Particle System.
    fn is_particle_system(&self, _id: &str) -> bool {
        false
    }
    /// The component exists and is a Timeline.
    fn is_timeline(&self, _id: &str) -> bool {
        false
    }
    /// The Timeline `from` plays the Timeline `to`, itself or through
    /// others.
    fn timeline_plays(&self, _from: &str, _to: &str) -> bool {
        false
    }
}

/// A closure answers only for objects: no object holds the Timeline and no
/// component exists.
impl<F: Fn(&str) -> bool> TimelineScene for F {
    fn object_exists(&self, id: &str) -> bool {
        self(id)
    }
    fn holds_timeline(&self, _: &str) -> bool {
        false
    }
    fn is_audio_source(&self, _: &str) -> bool {
        false
    }
    fn is_camera(&self, _: &str) -> bool {
        false
    }
    fn animator_has_states(&self, _: &str) -> Option<bool> {
        None
    }
}

/// A Timeline's place in a scene being validated.
pub(crate) struct SceneLookup<'a> {
    pub(crate) scene: &'a crate::component_scene::ComponentScene,
    pub(crate) indices: &'a std::collections::HashMap<&'a str, usize>,
    pub(crate) parents: &'a [Option<usize>],
    /// Index of the object holding the Timeline.
    pub(crate) owner: usize,
}

impl SceneLookup<'_> {
    fn component(&self, id: &str) -> Option<&crate::component_scene::Component> {
        self.scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find(|component| component.id == id)
            .map(|component| &component.kind)
    }
}

impl TimelineScene for SceneLookup<'_> {
    fn object_exists(&self, id: &str) -> bool {
        self.indices.contains_key(id)
    }
    fn holds_timeline(&self, id: &str) -> bool {
        let Some(&target) = self.indices.get(id) else {
            return false;
        };
        let mut at = Some(self.owner);
        while let Some(index) = at {
            if index == target {
                return true;
            }
            at = self.parents[index];
        }
        false
    }
    fn is_audio_source(&self, id: &str) -> bool {
        matches!(
            self.component(id),
            Some(crate::component_scene::Component::AudioSource(_))
        )
    }
    fn is_camera(&self, id: &str) -> bool {
        matches!(
            self.component(id),
            Some(crate::component_scene::Component::Camera { .. })
        )
    }
    fn is_particle_system(&self, id: &str) -> bool {
        matches!(
            self.component(id),
            Some(crate::component_scene::Component::ParticleSystem(_))
        )
    }
    fn is_timeline(&self, id: &str) -> bool {
        matches!(
            self.component(id),
            Some(crate::component_scene::Component::Timeline(_))
        )
    }
    fn timeline_plays(&self, from: &str, to: &str) -> bool {
        crate::timeline_cues::plays(self.scene, from, to)
    }
    fn animator_has_states(&self, id: &str) -> Option<bool> {
        match self.component(id) {
            Some(crate::component_scene::Component::Animator { state_machine, .. }) => {
                Some(state_machine.is_some())
            }
            _ => None,
        }
    }
}

/// Keyed motion for objects in the scene, played in Play and in builds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timeline {
    /// Length in seconds.
    pub duration: f32,
    pub play_on_start: bool,
    pub looping: bool,
    /// Seconds of timeline per second of game time.
    pub speed: f32,
    pub tracks: Vec<TimelineTrack>,
    /// Moments that call scripts, in any order.
    pub events: Vec<TimelineEvent>,
    /// Objects switched on for stretches of time, in any order.
    pub activations: Vec<TimelineActivation>,
    /// Sounds played at moments, in any order.
    pub audio: Vec<TimelineAudio>,
    /// Camera changes at moments, in any order.
    pub camera_cuts: Vec<TimelineCameraCut>,
    /// Animator states started at moments, in any order.
    pub animations: Vec<TimelineAnimation>,
    /// Model clips played on Animators, in any order. Not written when
    /// empty, so a Timeline without them saves as it did before.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<TimelineClip>,
    /// Keyed fields of components. Not written when empty, so a Timeline
    /// without them saves as it did before they existed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub property_tracks: Vec<crate::timeline_property::TimelinePropertyTrack>,
    /// Fades of the game picture, in any order. Not written when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fades: Vec<crate::timeline_cues::TimelineFade>,
    /// Particle Systems started and stopped, in any order. Not written
    /// when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<crate::timeline_cues::TimelineEffect>,
    /// Other Timelines played inside this one, in any order. Not written
    /// when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub timelines: Vec<crate::timeline_cues::TimelineNested>,
    /// The asset ID of a Timeline file this plays in place of its own
    /// lists; empty for none. Not written when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sequence: String,
    /// For a Timeline file: the object ID each named slot drives. Not
    /// written when empty.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bindings: std::collections::BTreeMap<String, String>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            duration: 5.0,
            play_on_start: true,
            looping: false,
            speed: 1.0,
            tracks: Vec::new(),
            events: Vec::new(),
            activations: Vec::new(),
            audio: Vec::new(),
            camera_cuts: Vec::new(),
            animations: Vec::new(),
            clips: Vec::new(),
            property_tracks: Vec::new(),
            fades: Vec::new(),
            effects: Vec::new(),
            timelines: Vec::new(),
            sequence: String::new(),
            bindings: std::collections::BTreeMap::new(),
        }
    }
}

impl Timeline {
    /// Whether the object is on at `time` by this Timeline's ranges for it,
    /// or `None` when no range names it.
    pub fn activation_at(&self, target: &str, time: f32) -> Option<bool> {
        let mut named = false;
        for range in self
            .activations
            .iter()
            .filter(|range| range.target == target)
        {
            if range.start <= time && time < range.end {
                return Some(true);
            }
            named = true;
        }
        named.then_some(false)
    }

    /// Every object ID the Timeline names: its tracks', activations' and
    /// property tracks' targets, and the objects its slots are bound to.
    pub fn object_ids(&self) -> impl Iterator<Item = &String> {
        self.tracks
            .iter()
            .map(|track| &track.target)
            .chain(self.activations.iter().map(|range| &range.target))
            .chain(self.property_tracks.iter().map(|track| &track.target))
            .chain(self.bindings.values())
    }

    /// Every component ID the Timeline names: its audio sources, cameras,
    /// animators, clips' animators and property tracks' components.
    pub fn component_ids(&self) -> impl Iterator<Item = &String> {
        self.audio
            .iter()
            .map(|cue| &cue.source)
            .chain(self.camera_cuts.iter().map(|cut| &cut.camera))
            .chain(self.animations.iter().map(|entry| &entry.animator))
            .chain(self.clips.iter().map(|clip| &clip.animator))
            .chain(self.property_tracks.iter().map(|track| &track.component))
            .chain(self.effects.iter().map(|effect| &effect.system))
            .chain(self.timelines.iter().map(|entry| &entry.timeline))
    }

    /// The object IDs of [`Self::object_ids`], to rewrite.
    pub fn object_ids_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.tracks
            .iter_mut()
            .map(|track| &mut track.target)
            .chain(self.activations.iter_mut().map(|range| &mut range.target))
            .chain(
                self.property_tracks
                    .iter_mut()
                    .map(|track| &mut track.target),
            )
            .chain(self.bindings.values_mut())
    }

    /// The component IDs of [`Self::component_ids`], to rewrite.
    pub fn component_ids_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.audio
            .iter_mut()
            .map(|cue| &mut cue.source)
            .chain(self.camera_cuts.iter_mut().map(|cut| &mut cut.camera))
            .chain(self.animations.iter_mut().map(|entry| &mut entry.animator))
            .chain(self.clips.iter_mut().map(|clip| &mut clip.animator))
            .chain(
                self.property_tracks
                    .iter_mut()
                    .map(|track| &mut track.component),
            )
            .chain(self.effects.iter_mut().map(|effect| &mut effect.system))
            .chain(self.timelines.iter_mut().map(|entry| &mut entry.timeline))
    }

    /// Drop the tracks and entries that name a removed object or component.
    /// Returns whether anything was dropped.
    pub fn drop_references(
        &mut self,
        object_gone: impl Fn(&str) -> bool,
        component_gone: impl Fn(&str) -> bool,
    ) -> bool {
        let before = (
            self.tracks.len(),
            self.activations.len(),
            self.audio.len(),
            self.camera_cuts.len(),
            self.animations.len(),
            self.clips.len(),
            self.property_tracks.len(),
            self.bindings.len(),
            self.effects.len(),
            self.timelines.len(),
        );
        self.tracks.retain(|track| !object_gone(&track.target));
        self.bindings.retain(|_, object| !object_gone(object));
        self.property_tracks
            .retain(|track| !object_gone(&track.target) && !component_gone(&track.component));
        self.activations.retain(|range| !object_gone(&range.target));
        self.audio.retain(|cue| !component_gone(&cue.source));
        self.camera_cuts.retain(|cut| !component_gone(&cut.camera));
        self.animations
            .retain(|entry| !component_gone(&entry.animator));
        self.clips.retain(|clip| !component_gone(&clip.animator));
        self.effects
            .retain(|effect| !component_gone(&effect.system));
        self.timelines
            .retain(|entry| !component_gone(&entry.timeline));
        before
            != (
                self.tracks.len(),
                self.activations.len(),
                self.audio.len(),
                self.camera_cuts.len(),
                self.animations.len(),
                self.clips.len(),
                self.property_tracks.len(),
                self.bindings.len(),
                self.effects.len(),
                self.timelines.len(),
            )
    }

    /// Whether the Timeline names an object or component that is going.
    pub fn names_any(
        &self,
        object_gone: impl Fn(&str) -> bool,
        component_gone: impl Fn(&str) -> bool,
    ) -> bool {
        self.tracks.iter().any(|track| object_gone(&track.target))
            || self
                .activations
                .iter()
                .any(|range| object_gone(&range.target))
            || self.audio.iter().any(|cue| component_gone(&cue.source))
            || self
                .camera_cuts
                .iter()
                .any(|cut| component_gone(&cut.camera))
            || self
                .animations
                .iter()
                .any(|entry| component_gone(&entry.animator))
            || self.clips.iter().any(|clip| component_gone(&clip.animator))
            || self
                .property_tracks
                .iter()
                .any(|track| object_gone(&track.target) || component_gone(&track.component))
            || self.bindings.values().any(|object| object_gone(object))
            || self
                .effects
                .iter()
                .any(|effect| component_gone(&effect.system))
            || self
                .timelines
                .iter()
                .any(|entry| component_gone(&entry.timeline))
    }

    /// Check every field against the scene around the Timeline.
    pub fn validate(
        &self,
        component_id: &str,
        scene: &impl TimelineScene,
    ) -> Result<(), SceneError> {
        let object_exists = |id: &str| scene.object_exists(id);
        let invalid =
            |message: String| SceneError::Invalid(format!("Timeline {component_id} {message}"));
        if !(0.01..=MAX_TIMELINE_DURATION).contains(&self.duration) {
            return Err(invalid(format!(
                "duration must be finite in 0.01..={MAX_TIMELINE_DURATION}"
            )));
        }
        if !(0.0..=MAX_TIMELINE_SPEED).contains(&self.speed) {
            return Err(invalid(format!(
                "speed must be finite in 0..={MAX_TIMELINE_SPEED}"
            )));
        }
        if self.tracks.len() > MAX_TIMELINE_TRACKS {
            return Err(invalid(format!(
                "has more than {MAX_TIMELINE_TRACKS} tracks"
            )));
        }
        for (number, track) in self.tracks.iter().enumerate() {
            let number = number + 1;
            if !object_exists(&track.target) {
                return Err(invalid(format!(
                    "track {number} targets missing object {:?}",
                    track.target
                )));
            }
            if self.tracks[..number - 1]
                .iter()
                .any(|earlier| earlier.target == track.target)
            {
                return Err(invalid(format!(
                    "has two tracks for object {:?}",
                    track.target
                )));
            }
            if track.keys.is_empty() || track.keys.len() > MAX_TIMELINE_KEYS {
                return Err(invalid(format!(
                    "track {number} needs 1..={MAX_TIMELINE_KEYS} keys"
                )));
            }
            let mut previous = None;
            for key in &track.keys {
                if !(0.0..=self.duration).contains(&key.time)
                    || previous.is_some_and(|earlier| key.time <= earlier)
                {
                    return Err(invalid(format!(
                        "track {number} key times must rise within 0..=duration"
                    )));
                }
                previous = Some(key.time);
                key.pose().validate().map_err(|error| {
                    invalid(format!("track {number} key at {}: {error}", key.time))
                })?;
                if let Some(problem) = curve_problem(key.ease, key.curve.as_ref()) {
                    return Err(invalid(format!(
                        "track {number} key at {} {problem}",
                        key.time
                    )));
                }
            }
        }
        if self.events.len() > MAX_TIMELINE_EVENTS {
            return Err(invalid(format!(
                "has more than {MAX_TIMELINE_EVENTS} events"
            )));
        }
        for (number, event) in self.events.iter().enumerate() {
            let number = number + 1;
            if !(0.0..=self.duration).contains(&event.time) {
                return Err(invalid(format!(
                    "event {number} time must be within 0..=duration"
                )));
            }
            if event.name.is_empty()
                || event.name.len() > MAX_TIMELINE_EVENT_NAME
                || event.name.chars().any(char::is_control)
            {
                return Err(invalid(format!(
                    "event {number} name must be 1..={MAX_TIMELINE_EVENT_NAME} bytes without control characters"
                )));
            }
            match &event.value {
                Some(TimelineEventValue::Number(value)) if !value.is_finite() => {
                    return Err(invalid(format!("event {number} value must be finite")));
                }
                Some(TimelineEventValue::Text(text))
                    if text.len() > MAX_TIMELINE_EVENT_TEXT
                        || text.chars().any(char::is_control) =>
                {
                    return Err(invalid(format!(
                        "event {number} value text must be at most {MAX_TIMELINE_EVENT_TEXT} bytes without control characters"
                    )));
                }
                _ => {}
            }
        }
        let within = |time: f32| (0.0..=self.duration).contains(&time);
        for (list, length) in [
            ("activations", self.activations.len()),
            ("audio entries", self.audio.len()),
            ("camera cuts", self.camera_cuts.len()),
            ("animations", self.animations.len()),
            ("clips", self.clips.len()),
            ("fades", self.fades.len()),
            ("effects", self.effects.len()),
            ("Timelines", self.timelines.len()),
        ] {
            if length > MAX_TIMELINE_ENTRIES {
                return Err(invalid(format!(
                    "has more than {MAX_TIMELINE_ENTRIES} {list}"
                )));
            }
        }
        for (number, range) in self.activations.iter().enumerate() {
            let number = number + 1;
            if !object_exists(&range.target) {
                return Err(invalid(format!(
                    "activation {number} targets missing object {:?}",
                    range.target
                )));
            }
            if scene.holds_timeline(&range.target) {
                return Err(invalid(format!(
                    "activation {number} cannot switch the Timeline's own object or a parent of it"
                )));
            }
            if !(within(range.start) && within(range.end) && range.start < range.end) {
                return Err(invalid(format!(
                    "activation {number} needs 0 <= start < end <= duration"
                )));
            }
        }
        for (number, cue) in self.audio.iter().enumerate() {
            let number = number + 1;
            if !scene.is_audio_source(&cue.source) {
                return Err(invalid(format!(
                    "audio {number} names missing Audio Source {:?}",
                    cue.source
                )));
            }
            if !within(cue.time) {
                return Err(invalid(format!(
                    "audio {number} time must be within 0..=duration"
                )));
            }
            if !(0.0..=1.0).contains(&cue.volume) {
                return Err(invalid(format!("audio {number} volume must be in 0..=1")));
            }
            let Some(length) = cue.length else {
                if cue.offset.is_some() || cue.fade_in.is_some() || cue.fade_out.is_some() {
                    return Err(invalid(format!(
                        "audio {number} needs a length for its clip in and fades"
                    )));
                }
                continue;
            };
            if !(length >= 0.01 && within(cue.time + length)) {
                return Err(invalid(format!(
                    "audio {number} length must be at least 0.01 and end within duration"
                )));
            }
            for (name, value) in [
                ("clip in", cue.offset),
                ("fade in", cue.fade_in),
                ("fade out", cue.fade_out),
            ] {
                if !value.is_none_or(|value| (0.0..=MAX_TIMELINE_DURATION).contains(&value)) {
                    return Err(invalid(format!(
                        "audio {number} {name} must be finite in 0..={MAX_TIMELINE_DURATION} seconds"
                    )));
                }
            }
            if cue.fade_in.unwrap_or(0.0) + cue.fade_out.unwrap_or(0.0) > length {
                return Err(invalid(format!(
                    "audio {number} fades must fit within its length"
                )));
            }
        }
        for (number, cut) in self.camera_cuts.iter().enumerate() {
            let number = number + 1;
            if !scene.is_camera(&cut.camera) {
                return Err(invalid(format!(
                    "camera cut {number} names missing Camera {:?}",
                    cut.camera
                )));
            }
            if !within(cut.time) {
                return Err(invalid(format!(
                    "camera cut {number} time must be within 0..=duration"
                )));
            }
            if !(0.0..=MAX_TIMELINE_DURATION).contains(&cut.blend) {
                return Err(invalid(format!(
                    "camera cut {number} blend must be finite in 0..={MAX_TIMELINE_DURATION} seconds"
                )));
            }
        }
        for (number, entry) in self.animations.iter().enumerate() {
            let number = number + 1;
            match scene.animator_has_states(&entry.animator) {
                None => {
                    return Err(invalid(format!(
                        "animation {number} names missing Animator {:?}",
                        entry.animator
                    )))
                }
                Some(false) => {
                    return Err(invalid(format!(
                        "animation {number} names Animator {:?}, which has no states",
                        entry.animator
                    )))
                }
                Some(true) => {}
            }
            if !within(entry.time) {
                return Err(invalid(format!(
                    "animation {number} time must be within 0..=duration"
                )));
            }
            if entry.state.is_empty()
                || entry.state.len() > crate::MAX_ANIMATOR_NAME_LEN
                || entry.state.chars().any(char::is_control)
            {
                return Err(invalid(format!(
                    "animation {number} state must be 1..={} bytes without control characters",
                    crate::MAX_ANIMATOR_NAME_LEN
                )));
            }
            if !(0.0..=crate::MAX_TRANSITION_DURATION_SECS).contains(&entry.crossfade) {
                return Err(invalid(format!(
                    "animation {number} cross-fade must be finite in 0..={} seconds",
                    crate::MAX_TRANSITION_DURATION_SECS
                )));
            }
        }
        for (number, clip) in self.clips.iter().enumerate() {
            let number = number + 1;
            if scene.animator_has_states(&clip.animator).is_none() {
                return Err(invalid(format!(
                    "clip {number} names missing Animator {:?}",
                    clip.animator
                )));
            }
            if crate::validate_id(&clip.clip).is_err() {
                return Err(invalid(format!(
                    "clip {number} must name an animation clip's asset ID"
                )));
            }
            if !within(clip.time) {
                return Err(invalid(format!(
                    "clip {number} time must be within 0..=duration"
                )));
            }
            if !(clip.length >= 0.01 && within(clip.time + clip.length)) {
                return Err(invalid(format!(
                    "clip {number} length must be at least 0.01 and end within duration"
                )));
            }
            if !(0.0..=MAX_TIMELINE_DURATION).contains(&clip.offset) {
                return Err(invalid(format!(
                    "clip {number} clip in must be finite in 0..={MAX_TIMELINE_DURATION} seconds"
                )));
            }
            if !(0.01..=MAX_TIMELINE_CLIP_SPEED).contains(&clip.speed) {
                return Err(invalid(format!(
                    "clip {number} speed must be in 0.01..={MAX_TIMELINE_CLIP_SPEED}"
                )));
            }
        }
        for (number, fade) in self.fades.iter().enumerate() {
            if let Some(problem) = crate::timeline_cues::fade_problem(fade, self.duration) {
                return Err(invalid(format!("fade {} {problem}", number + 1)));
            }
        }
        for (number, effect) in self.effects.iter().enumerate() {
            let number = number + 1;
            if !scene.is_particle_system(&effect.system) {
                return Err(invalid(format!(
                    "effect {number} names missing Particle System {:?}",
                    effect.system
                )));
            }
            if let Some(problem) =
                crate::timeline_cues::span_problem(effect.start, effect.end, self.duration)
            {
                return Err(invalid(format!("effect {number} {problem}")));
            }
        }
        for (number, entry) in self.timelines.iter().enumerate() {
            let number = number + 1;
            if entry.timeline == component_id {
                return Err(invalid(format!(
                    "Timeline {number} cannot play the Timeline itself"
                )));
            }
            if !scene.is_timeline(&entry.timeline) {
                return Err(invalid(format!(
                    "Timeline {number} names missing Timeline {:?}",
                    entry.timeline
                )));
            }
            if scene.timeline_plays(&entry.timeline, component_id) {
                return Err(invalid(format!(
                    "Timeline {number} plays Timeline {:?}, which plays this one back",
                    entry.timeline
                )));
            }
            if let Some(problem) =
                crate::timeline_cues::span_problem(entry.start, entry.end, self.duration)
            {
                return Err(invalid(format!("Timeline {number} {problem}")));
            }
        }
        crate::timeline_property::validate_tracks(&self.property_tracks, self.duration)
            .map_err(invalid)?;
        self.validate_file_fields(scene).map_err(invalid)
    }

    /// Whether the Timeline holds tracks or entries of its own.
    pub fn has_own_lists(&self) -> bool {
        !(self.tracks.is_empty()
            && self.events.is_empty()
            && self.activations.is_empty()
            && self.audio.is_empty()
            && self.camera_cuts.is_empty()
            && self.animations.is_empty()
            && self.clips.is_empty()
            && self.property_tracks.is_empty()
            && self.fades.is_empty()
            && self.effects.is_empty()
            && self.timelines.is_empty())
    }

    fn validate_file_fields(&self, scene: &impl TimelineScene) -> Result<(), String> {
        if !self.sequence.is_empty() {
            crate::validate_id(&self.sequence)
                .map_err(|_| "sequence must be a Timeline file's asset ID".to_owned())?;
            if self.has_own_lists() {
                return Err(
                    "plays a Timeline file, so it holds no tracks or entries of its own".into(),
                );
            }
        }
        if self.bindings.len() > crate::timeline_sequence::MAX_TIMELINE_SLOTS {
            return Err(format!(
                "has more than {} bindings",
                crate::timeline_sequence::MAX_TIMELINE_SLOTS
            ));
        }
        for (slot, object) in &self.bindings {
            crate::timeline_sequence::validate_slot(slot)?;
            if !scene.object_exists(object) {
                return Err(format!("binds slot {slot:?} to missing object {object:?}"));
            }
        }
        Ok(())
    }
}

use crate::component_scene::{Component, ComponentScene, ObjectNode};

fn drop_in(
    object: &mut ObjectNode,
    object_gone: &dyn Fn(&str) -> bool,
    component_gone: &dyn Fn(&str) -> bool,
) {
    for component in &mut object.components {
        if let Component::Timeline(timeline) = &mut component.kind {
            timeline.drop_references(object_gone, component_gone);
        }
    }
}

fn names_any(
    object: &ObjectNode,
    object_gone: &dyn Fn(&str) -> bool,
    component_gone: &dyn Fn(&str) -> bool,
) -> bool {
    object.components.iter().any(|component| {
        matches!(&component.kind, Component::Timeline(timeline)
            if timeline.names_any(object_gone, component_gone))
    })
}

/// The objects that stay, by index, whose Timelines name an object marked in
/// `remove` or a component on one, with those tracks and entries dropped.
pub(crate) fn without_removed_objects(
    scene: &ComponentScene,
    remove: &[bool],
) -> Vec<(usize, ObjectNode)> {
    let gone: std::collections::HashSet<&str> = scene
        .objects
        .iter()
        .zip(remove)
        .filter(|(_, &remove)| remove)
        .map(|(object, _)| object.id.as_str())
        .collect();
    if gone.is_empty() {
        return Vec::new();
    }
    let parts: std::collections::HashSet<&str> = scene
        .objects
        .iter()
        .zip(remove)
        .filter(|(_, &remove)| remove)
        .flat_map(|(object, _)| {
            object
                .components
                .iter()
                .map(|component| component.id.as_str())
        })
        .collect();
    let object_gone = |id: &str| gone.contains(id);
    let component_gone = |id: &str| parts.contains(id);
    scene
        .objects
        .iter()
        .enumerate()
        .filter(|&(index, object)| {
            !remove[index] && names_any(object, &object_gone, &component_gone)
        })
        .map(|(index, object)| {
            let mut object = object.clone();
            drop_in(&mut object, &object_gone, &component_gone);
            (index, object)
        })
        .collect()
}

/// For objects being replaced by `edited` (index, new object): the entries
/// naming a component the edit removes are dropped from the edited objects'
/// Timelines, and the other objects whose Timelines name one are returned
/// with those entries dropped.
pub(crate) fn without_removed_components(
    scene: &ComponentScene,
    edited: &mut [(usize, &mut ObjectNode)],
) -> Vec<(usize, ObjectNode)> {
    let mut removed = Vec::new();
    for (index, object) in edited.iter() {
        let Some(previous) = scene.objects.get(*index) else {
            continue;
        };
        removed.extend(
            previous
                .components
                .iter()
                .filter(|old| !object.components.iter().any(|new| new.id == old.id))
                .map(|old| old.id.clone()),
        );
    }
    if removed.is_empty() {
        return Vec::new();
    }
    let object_gone = |_: &str| false;
    let component_gone = |id: &str| removed.iter().any(|gone| gone == id);
    for (_, object) in edited.iter_mut() {
        drop_in(object, &object_gone, &component_gone);
    }
    scene
        .objects
        .iter()
        .enumerate()
        .filter(|(index, object)| {
            !edited.iter().any(|(edited, _)| edited == index)
                && names_any(object, &object_gone, &component_gone)
        })
        .map(|(index, object)| {
            let mut object = object.clone();
            drop_in(&mut object, &object_gone, &component_gone);
            (index, object)
        })
        .collect()
}

#[cfg(test)]
#[path = "timeline_curve_tests.rs"]
mod curve_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn key(time: f32, x: f32, ease: TimelineEase) -> TimelineKey {
        TimelineKey {
            time,
            translation: [x, 0.0, 0.0],
            rotation: [0.0, x, 0.0],
            scale: [1.0 + x; 3],
            ease,
            curve: None,
        }
    }

    #[test]
    fn a_track_samples_between_holds_outside_and_eases_as_asked() {
        let track = TimelineTrack {
            target: "door".into(),
            keys: vec![
                key(1.0, 0.0, TimelineEase::Linear),
                key(3.0, 4.0, TimelineEase::Smooth),
                key(5.0, 8.0, TimelineEase::Step),
                key(6.0, 0.0, TimelineEase::Linear),
            ],
        };
        let x = |time| track.sample(time).unwrap().translation[0];
        assert_eq!((x(0.0), x(1.0)), (0.0, 0.0), "before the first key");
        assert_eq!((x(1.5), x(2.0), x(3.0)), (1.0, 2.0, 4.0), "linear");
        // Smooth: a quarter of the way in time is 5/32 of the way in value.
        assert_eq!((x(3.5), x(4.0)), (4.0 + 4.0 * 5.0 / 32.0, 6.0));
        assert_eq!((x(5.0), x(5.99), x(6.0)), (8.0, 8.0, 0.0), "step holds");
        assert_eq!(x(99.0), 0.0, "after the last key");
        let pose = track.sample(2.0).unwrap();
        assert_eq!((pose.rotation, pose.scale), ([0.0, 2.0, 0.0], [3.0; 3]));
        assert_eq!(
            TimelineTrack {
                target: "door".into(),
                keys: Vec::new()
            }
            .sample(1.0),
            None
        );
    }

    #[test]
    fn validation_names_each_rule() {
        let good = Timeline {
            tracks: vec![TimelineTrack {
                target: "door".into(),
                keys: vec![
                    key(0.0, 0.0, TimelineEase::Linear),
                    key(5.0, 1.0, TimelineEase::Linear),
                ],
            }],
            ..Timeline::default()
        };
        let exists = |id: &str| id == "door";
        good.validate("t", &exists).unwrap();
        Timeline::default().validate("t", &exists).unwrap();
        let broken = |edit: &dyn Fn(&mut Timeline)| {
            let mut timeline = good.clone();
            edit(&mut timeline);
            timeline.validate("t", &exists).unwrap_err().to_string()
        };
        assert!(broken(&|t| t.duration = 0.0).contains("duration"));
        assert!(broken(&|t| t.duration = f32::NAN).contains("duration"));
        assert!(broken(&|t| t.duration = 4.0).contains("key times"));
        assert!(broken(&|t| t.speed = -1.0).contains("speed"));
        assert!(broken(&|t| t.speed = 101.0).contains("speed"));
        assert!(broken(&|t| t.tracks[0].target = "gate".into()).contains("missing object"));
        assert!(broken(&|t| t.tracks.push(t.tracks[0].clone())).contains("two tracks"));
        assert!(broken(&|t| t.tracks[0].keys.clear()).contains("keys"));
        assert!(broken(&|t| t.tracks[0].keys[1].time = 0.0).contains("key times"));
        assert!(broken(&|t| t.tracks[0].keys[0].time = -1.0).contains("key times"));
        assert!(broken(&|t| t.tracks[0].keys[0].translation[0] = f32::INFINITY).contains("key at"));
        assert!(broken(&|t| {
            t.tracks = vec![t.tracks[0].clone(); MAX_TIMELINE_TRACKS + 1];
        })
        .contains("tracks"));
    }

    #[test]
    fn events_round_trip_default_to_none_and_are_validated() {
        let event = |time: f32, name: &str| TimelineEvent {
            time,
            name: name.into(),
            value: None,
        };
        let old: Timeline = serde_json::from_str(r#"{"duration":2.0}"#).unwrap();
        assert!(old.events.is_empty(), "an old file has no events");
        let timeline = Timeline {
            events: vec![event(5.0, "end"), event(0.0, "start")],
            ..Timeline::default()
        };
        let text = serde_json::to_string(&timeline).unwrap();
        assert_eq!(serde_json::from_str::<Timeline>(&text).unwrap(), timeline);
        timeline.validate("t", &|_: &str| true).unwrap();
        let broken = |events: Vec<TimelineEvent>| {
            Timeline {
                events,
                ..Timeline::default()
            }
            .validate("t", &|_: &str| true)
            .unwrap_err()
            .to_string()
        };
        assert!(broken(vec![event(5.5, "late")]).contains("event 1 time"));
        assert!(broken(vec![event(0.0, "ok"), event(-0.1, "early")]).contains("event 2 time"));
        assert!(broken(vec![event(f32::NAN, "nan")]).contains("event 1 time"));
        assert!(broken(vec![event(1.0, "")]).contains("event 1 name"));
        assert!(broken(vec![event(1.0, "a\nb")]).contains("event 1 name"));
        assert!(broken(vec![event(1.0, &"x".repeat(129))]).contains("event 1 name"));
        assert!(broken(vec![event(1.0, "x"); MAX_TIMELINE_EVENTS + 1]).contains("events"));
        assert!(
            serde_json::from_str::<Timeline>(r#"{"events":[{"time":1,"name":"a","x":1}]}"#)
                .is_err()
        );
    }

    #[test]
    fn event_values_round_trip_validate_and_old_files_resave_byte_for_byte() {
        let event = |value: Option<TimelineEventValue>| TimelineEvent {
            time: 1.0,
            name: "open".into(),
            value,
        };
        let timeline = Timeline {
            events: vec![
                event(None),
                event(Some(TimelineEventValue::Number(2.5))),
                event(Some(TimelineEventValue::Number(-3.0))),
                event(Some(TimelineEventValue::Text("gate a".into()))),
                event(Some(TimelineEventValue::Text(String::new()))),
            ],
            ..Timeline::default()
        };
        let text = serde_json::to_string(&timeline).unwrap();
        assert!(text.contains(r#""value":2.5"#) && text.contains(r#""value":"gate a""#));
        assert_eq!(text.matches(r#""value""#).count(), 4, "none is not written");
        assert_eq!(serde_json::from_str::<Timeline>(&text).unwrap(), timeline);
        timeline.validate("t", &|_: &str| true).unwrap();
        let broken = |value| {
            Timeline {
                events: vec![event(Some(value))],
                ..Timeline::default()
            }
            .validate("t", &|_: &str| true)
            .unwrap_err()
            .to_string()
        };
        assert!(broken(TimelineEventValue::Number(f64::NAN)).contains("event 1 value"));
        assert!(broken(TimelineEventValue::Number(f64::INFINITY)).contains("event 1 value"));
        assert!(broken(TimelineEventValue::Text("a\tb".into())).contains("event 1 value"));
        assert!(broken(TimelineEventValue::Text("x".repeat(129))).contains("event 1 value"));
        Timeline {
            events: vec![event(Some(TimelineEventValue::Text("x".repeat(128))))],
            ..Timeline::default()
        }
        .validate("t", &|_: &str| true)
        .unwrap();
        assert!(serde_json::from_str::<Timeline>(
            r#"{"events":[{"time":1,"name":"a","value":[1]}]}"#
        )
        .is_err());

        // The sample with its event values removed stands for a file from
        // before values existed: it loads and saves byte for byte.
        let mut scene = ComponentScene::read_json(
            include_bytes!("../../../examples/content/timeline/lift-and-door.scene.json")
                .as_slice(),
        )
        .unwrap();
        for part in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
            if let Component::Timeline(timeline) = &mut part.kind {
                for event in &mut timeline.events {
                    event.value = None;
                }
                let events = serde_json::to_string(&timeline.events).unwrap();
                assert!(!events.contains("value"), "{events}");
            }
        }
        let mut old = Vec::new();
        scene.write_json(&mut old).unwrap();
        let mut saved = Vec::new();
        ComponentScene::read_json(old.as_slice())
            .unwrap()
            .write_json(&mut saved)
            .unwrap();
        assert_eq!(saved, old);
    }

    /// A scene with a stage holding a director (with the Timeline), a lamp,
    /// a bell with an Audio Source, a camera, a dancer with a state-machine
    /// Animator and a statue with a plain Animator.
    pub(crate) fn stage(timeline: Timeline) -> ComponentScene {
        let session = crate::Session::new(crate::Scene::empty("timeline")).unwrap();
        let mut scene = ComponentScene::from_legacy(&session).unwrap();
        let object = |id: &str, parent: Option<&str>, components: serde_json::Value| {
            serde_json::from_value::<ObjectNode>(serde_json::json!({
                "id": id, "name": id, "enabled": true, "parent": parent,
                "transform": {"translation":[0,0,0], "rotation":[0,0,0], "scale":[1,1,1]},
                "components": components,
            }))
            .unwrap()
        };
        scene.objects.extend([
            object("stage", None, serde_json::json!([])),
            object(
                "director",
                Some("stage"),
                serde_json::json!([{"id":"director-timeline", "enabled":true,
                    "type":"timeline", "duration": timeline.duration}]),
            ),
            object("lamp", Some("stage"), serde_json::json!([])),
            object(
                "bell",
                None,
                serde_json::json!([{"id":"bell-audio", "enabled":true, "type":"audio_source",
                    "clip":"chime"}]),
            ),
            object(
                "shot",
                None,
                serde_json::json!([{"id":"shot-camera", "enabled":true, "type":"camera",
                    "view":{"type":"transform_perspective", "vertical_fov_degrees":40.0}}]),
            ),
            object(
                "dancer",
                None,
                serde_json::json!([{"id":"dancer-animator", "enabled":true, "type":"animator",
                    "binding":{"clip":"idle", "looping":true, "targets":{"Arm":"dancer-arm"}},
                    "state_machine":{"entry_state":"Idle", "states":[
                        {"name":"Idle", "clip":"idle"}, {"name":"Wave", "clip":"wave"}]}}]),
            ),
            object(
                "statue",
                None,
                serde_json::json!([{"id":"statue-animator", "enabled":true, "type":"animator",
                    "binding":{"clip":"idle", "looping":true, "targets":{"Arm":"statue-arm"}}}]),
            ),
            object("dancer-arm", Some("dancer"), serde_json::json!([])),
            object("statue-arm", Some("statue"), serde_json::json!([])),
        ]);
        let director = scene
            .objects
            .iter_mut()
            .find(|o| o.id == "director")
            .unwrap();
        director.components[0].kind = Component::Timeline(timeline);
        scene
    }

    pub(crate) fn cues() -> Timeline {
        Timeline {
            duration: 4.0,
            activations: vec![TimelineActivation {
                target: "lamp".into(),
                start: 1.0,
                end: 3.0,
            }],
            audio: vec![TimelineAudio::one_shot(2.0, "bell-audio", 0.5)],
            camera_cuts: vec![TimelineCameraCut {
                time: 4.0,
                camera: "shot-camera".into(),
                blend: 1.5,
            }],
            animations: vec![TimelineAnimation {
                time: 1.5,
                animator: "dancer-animator".into(),
                state: "Wave".into(),
                crossfade: 0.25,
            }],
            ..Timeline::default()
        }
    }

    #[test]
    fn activation_audio_and_camera_lists_round_trip_and_default_to_empty() {
        let old: Timeline = serde_json::from_str(r#"{"duration":2.0,"events":[]}"#).unwrap();
        assert!(old.activations.is_empty() && old.audio.is_empty() && old.camera_cuts.is_empty());
        let empty = serde_json::to_value(Timeline::default()).unwrap();
        for list in ["activations", "audio", "camera_cuts", "animations"] {
            assert_eq!(
                empty[list],
                serde_json::json!([]),
                "{list} is always written"
            );
        }
        let timeline = cues();
        let text = serde_json::to_string(&timeline).unwrap();
        assert_eq!(serde_json::from_str::<Timeline>(&text).unwrap(), timeline);
        let cue: TimelineAudio = serde_json::from_str(r#"{"time":1,"source":"a"}"#).unwrap();
        assert_eq!(cue.volume, 1.0, "a one-shot at full volume by default");
        let cut: TimelineCameraCut = serde_json::from_str(r#"{"time":1,"camera":"c"}"#).unwrap();
        assert_eq!(cut.blend, 0.0, "a cut by default");
        let entry: TimelineAnimation =
            serde_json::from_str(r#"{"time":1,"animator":"a","state":"Wave"}"#).unwrap();
        assert_eq!(entry.crossfade, 0.0, "a switch by default");
        assert!(serde_json::from_str::<TimelineAnimation>(
            r#"{"time":1,"animator":"a","state":"Wave","x":1}"#
        )
        .is_err());
        assert!(serde_json::from_str::<TimelineActivation>(
            r#"{"target":"a","start":0,"end":1,"x":1}"#
        )
        .is_err());
        assert_eq!(timeline.activation_at("lamp", 0.99), Some(false));
        assert_eq!(timeline.activation_at("lamp", 1.0), Some(true));
        assert_eq!(
            timeline.activation_at("lamp", 3.0),
            Some(false),
            "the end is excluded"
        );
        assert_eq!(timeline.activation_at("bell", 2.0), None);
    }

    #[test]
    fn the_lists_validate_against_the_scene() {
        stage(cues()).validate().unwrap();
        let broken = |edit: &dyn Fn(&mut Timeline)| {
            let mut timeline = cues();
            edit(&mut timeline);
            stage(timeline).validate().unwrap_err().to_string()
        };
        let own = broken(&|t| t.activations[0].target = "director".into());
        assert!(own.contains("own object"), "{own}");
        let parent = broken(&|t| t.activations[0].target = "stage".into());
        assert!(parent.contains("own object"), "{parent}");
        assert!(broken(&|t| t.activations[0].target = "ghost".into()).contains("missing object"));
        assert!(broken(&|t| t.activations[0].end = 1.0).contains("start < end"));
        assert!(broken(&|t| t.activations[0].end = 4.5).contains("start < end"));
        assert!(broken(&|t| t.activations[0].start = -0.5).contains("start < end"));
        assert!(broken(&|t| t.activations[0].start = f32::NAN).contains("start < end"));
        assert!(broken(&|t| t.audio[0].source = "ghost".into()).contains("Audio Source"));
        assert!(
            broken(&|t| t.audio[0].source = "shot-camera".into()).contains("Audio Source"),
            "a Camera is not an Audio Source"
        );
        assert!(broken(&|t| t.audio[0].time = 4.5).contains("audio 1 time"));
        assert!(broken(&|t| t.audio[0].volume = 1.5).contains("volume"));
        assert!(broken(&|t| t.camera_cuts[0].camera = "bell-audio".into()).contains("Camera"));
        assert!(broken(&|t| t.camera_cuts[0].time = -1.0).contains("camera cut 1 time"));
        assert!(broken(&|t| t.camera_cuts[0].blend = -1.0).contains("blend"));
        assert!(broken(&|t| t.camera_cuts[0].blend = f32::INFINITY).contains("blend"));
        assert!(
            broken(&|t| t.audio = vec![t.audio[0].clone(); MAX_TIMELINE_ENTRIES + 1])
                .contains("audio entries")
        );
        assert!(broken(&|t| t.animations[0].animator = "ghost".into()).contains("missing Animator"));
        assert!(
            broken(&|t| t.animations[0].animator = "shot-camera".into())
                .contains("missing Animator"),
            "a Camera is not an Animator"
        );
        let plain = broken(&|t| t.animations[0].animator = "statue-animator".into());
        assert!(plain.contains("no states"), "{plain}");
        assert!(broken(&|t| t.animations[0].time = 4.5).contains("animation 1 time"));
        assert!(broken(&|t| t.animations[0].state = String::new()).contains("animation 1 state"));
        assert!(broken(&|t| t.animations[0].state = "a\nb".into()).contains("animation 1 state"));
        assert!(broken(&|t| t.animations[0].crossfade = -0.1).contains("cross-fade"));
        assert!(broken(&|t| t.animations[0].crossfade = 10.5).contains("cross-fade"));
        assert!(broken(&|t| t.animations[0].crossfade = f32::NAN).contains("cross-fade"));
        assert!(broken(&|t| {
            t.animations = vec![t.animations[0].clone(); MAX_TIMELINE_ENTRIES + 1];
        })
        .contains("animations"));
        // A state the Animator does not have is allowed: states get renamed.
        let mut renamed = cues();
        renamed.animations[0].state = "Bow".into();
        stage(renamed).validate().unwrap();
        // Two ranges for one object are allowed.
        let mut twice = cues();
        twice.activations.push(TimelineActivation {
            target: "lamp".into(),
            start: 3.5,
            end: 4.0,
        });
        stage(twice).validate().unwrap();
    }

    fn walk() -> TimelineClip {
        TimelineClip {
            time: 0.5,
            length: 2.0,
            animator: "statue-animator".into(),
            clip: "walk".into(),
            offset: 0.0,
            speed: 1.0,
        }
    }

    #[test]
    fn a_clip_needs_an_animator_but_no_states_and_writes_only_what_it_changes() {
        let entry = walk();
        assert_eq!(
            serde_json::to_string(&entry).unwrap(),
            r#"{"time":0.5,"length":2.0,"animator":"statue-animator","clip":"walk"}"#,
            "clip in 0 and speed 1 are not written"
        );
        let trimmed = TimelineClip {
            offset: 0.25,
            speed: 1.5,
            ..walk()
        };
        let text = serde_json::to_string(&trimmed).unwrap();
        assert!(text.ends_with(r#""offset":0.25,"speed":1.5}"#), "{text}");
        assert_eq!(
            serde_json::from_str::<TimelineClip>(&text).unwrap(),
            trimmed
        );
        assert!(!serde_json::to_string(&cues()).unwrap().contains("clips"));
        assert!(trimmed.plays_at(0.5) && trimmed.plays_at(2.49) && !trimmed.plays_at(2.5));
        assert_eq!(trimmed.clip_time(1.5), 1.75);

        let with = |edit: &dyn Fn(&mut TimelineClip)| {
            let mut timeline = cues();
            let mut clip = walk();
            edit(&mut clip);
            timeline.clips = vec![clip];
            stage(timeline)
                .validate()
                .map_err(|error| error.to_string())
        };
        with(&|_| {}).unwrap();
        with(&|clip| clip.animator = "dancer-animator".into()).unwrap();
        let error = |edit: &dyn Fn(&mut TimelineClip)| with(edit).unwrap_err();
        assert!(error(&|clip| clip.animator = "ghost".into()).contains("missing Animator"));
        assert!(error(&|clip| clip.animator = "shot-camera".into()).contains("missing Animator"));
        assert!(error(&|clip| clip.clip = String::new()).contains("asset ID"));
        assert!(error(&|clip| clip.time = -0.5).contains("clip 1 time"));
        assert!(error(&|clip| clip.length = 3.6).contains("end within duration"));
        assert!(error(&|clip| clip.length = f32::NAN).contains("length"));
        assert!(error(&|clip| clip.offset = -1.0).contains("clip in"));
        assert!(error(&|clip| clip.speed = 0.0).contains("speed"));
        assert!(error(&|clip| clip.speed = 11.0).contains("speed"));

        // Two clips on one Animator: the one that started last shows.
        let later = TimelineClip {
            time: 1.0,
            length: 0.5,
            ..walk()
        };
        let clips = [walk(), later.clone()];
        assert_eq!(clip_at(&clips, "statue-animator", 0.75), Some(&clips[0]));
        assert_eq!(clip_at(&clips, "statue-animator", 1.25), Some(&clips[1]));
        assert_eq!(clip_at(&clips, "statue-animator", 1.75), Some(&clips[0]));
        assert_eq!(clip_at(&clips, "dancer-animator", 1.25), None);
    }

    #[test]
    fn clips_are_walked_dropped_with_their_animator_and_loaded_for_play() {
        let mut timeline = cues();
        timeline.clips = vec![walk()];
        assert!(timeline.component_ids().any(|id| id == "statue-animator"));
        assert!(timeline.has_own_lists());
        assert!(timeline.names_any(|_| false, |id| id == "statue-animator"));
        let mut renamed = timeline.clone();
        for id in renamed.component_ids_mut() {
            if id == "statue-animator" {
                *id = "copy-animator".into();
            }
        }
        assert_eq!(renamed.clips[0].animator, "copy-animator");
        let mut dropped = timeline.clone();
        assert!(dropped.drop_references(|_| false, |id| id == "statue-animator"));
        assert!(dropped.clips.is_empty());

        // Play and builds load a clip that only a Timeline plays.
        let scene = stage(timeline);
        let hierarchy = scene.validate().unwrap();
        assert!(scene.active_animation_clip_ids(&hierarchy).contains("walk"));
        assert!(scene.all_animation_clip_ids().contains("walk"));
        // So does a clip of a Timeline file the scene embeds for Play.
        let mut scene = stage(Timeline::default());
        let file = crate::timeline_sequence::TimelineSequence {
            clips: vec![TimelineClip {
                animator: "Walker".into(),
                clip: "file-walk".into(),
                ..walk()
            }],
            ..Default::default()
        };
        scene
            .timeline_sequences
            .insert("timeline-walk".into(), file);
        for component in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
            if let crate::component_scene::Component::Timeline(timeline) = &mut component.kind {
                timeline.sequence = "timeline-walk".into();
                timeline.bindings = [("Walker".to_owned(), "statue".to_owned())].into();
            }
        }
        let hierarchy = scene.validate().unwrap();
        assert!(scene
            .active_animation_clip_ids(&hierarchy)
            .contains("file-walk"));
        assert_eq!(
            crate::timeline_sequence::clips_by_animator(&scene.objects, &scene.timeline_sequences),
            std::collections::BTreeMap::from([(
                "statue-animator".to_owned(),
                std::collections::BTreeSet::from(["file-walk".to_owned()])
            )])
        );
    }

    #[test]
    fn a_sound_clip_writes_only_the_fields_it_sets_and_validates_its_trim() {
        // A one-shot writes exactly what it wrote before clips existed.
        let one_shot = TimelineAudio::one_shot(2.0, "bell-audio", 0.5);
        assert_eq!(
            serde_json::to_string(&one_shot).unwrap(),
            r#"{"time":2.0,"source":"bell-audio","volume":0.5}"#
        );
        assert_eq!(one_shot.clip(), None);
        let clip = TimelineAudio {
            length: Some(1.5),
            offset: Some(0.25),
            fade_in: Some(0.5),
            ..one_shot.clone()
        };
        let text = serde_json::to_string(&clip).unwrap();
        assert_eq!(
            text,
            r#"{"time":2.0,"source":"bell-audio","volume":0.5,"length":1.5,"offset":0.25,"fade_in":0.5}"#
        );
        assert_eq!(serde_json::from_str::<TimelineAudio>(&text).unwrap(), clip);
        let sound = clip.clip().unwrap();
        assert_eq!((sound.start, sound.end, sound.fade_out), (2.0, 3.5, 0.0));
        assert!(!sound.sounds_at(1.99) && sound.sounds_at(2.0) && !sound.sounds_at(3.5));
        assert_eq!(sound.position(2.5), 0.75);

        let with = |edit: &dyn Fn(&mut TimelineAudio)| {
            let mut timeline = cues();
            timeline.audio[0] = clip.clone();
            edit(&mut timeline.audio[0]);
            stage(timeline)
                .validate()
                .map_err(|error| error.to_string())
        };
        with(&|_| {}).unwrap();
        with(&|cue| cue.length = Some(2.0)).unwrap();
        let error = |edit: &dyn Fn(&mut TimelineAudio)| with(edit).unwrap_err();
        assert!(error(&|cue| cue.length = Some(2.5)).contains("end within duration"));
        assert!(error(&|cue| cue.length = Some(0.0)).contains("length"));
        assert!(error(&|cue| cue.length = Some(f32::NAN)).contains("length"));
        assert!(error(&|cue| cue.offset = Some(-1.0)).contains("clip in"));
        assert!(error(&|cue| cue.fade_out = Some(f32::INFINITY)).contains("fade out"));
        assert!(error(&|cue| cue.fade_out = Some(1.1)).contains("fit within its length"));
        assert!(error(&|cue| cue.length = None).contains("needs a length"));
        assert!(serde_json::from_str::<TimelineAudio>(
            r#"{"time":1,"source":"a","length":1,"trim":1}"#
        )
        .is_err());
    }

    #[test]
    fn deleting_an_object_or_a_component_drops_the_entries_naming_it_in_one_step() {
        use crate::component_scene::ComponentSession;
        let timeline_of = |session: &ComponentSession| {
            session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::Timeline(timeline) => Some(timeline.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let mut session = ComponentSession::new(stage(cues())).unwrap();
        let whole = session.scene().clone();
        // The lamp goes: its activation goes with it.
        let revision = session.remove_subtree(session.revision(), "lamp").unwrap();
        let left = timeline_of(&session);
        assert!(left.activations.is_empty());
        assert_eq!((left.audio.len(), left.camera_cuts.len()), (1, 1));
        session.undo(revision).unwrap();
        assert_eq!(session.scene(), &whole, "one Undo step");
        // The bell's object goes: the audio entry naming its source goes.
        let revision = session.remove_subtree(session.revision(), "bell").unwrap();
        assert!(timeline_of(&session).audio.is_empty());
        session.undo(revision).unwrap();
        // The camera component is removed from its object: the cut goes.
        let mut shot = session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "shot")
            .unwrap()
            .clone();
        shot.components.clear();
        let revision = session.put_object(session.revision(), shot).unwrap();
        let left = timeline_of(&session);
        assert!(left.camera_cuts.is_empty());
        assert_eq!((left.activations.len(), left.audio.len()), (1, 1));
        session.undo(revision).unwrap();
        assert_eq!(session.scene(), &whole, "one Undo step");
        // The dancer goes: the animation naming its Animator goes.
        let revision = session
            .remove_subtree(session.revision(), "dancer")
            .unwrap();
        let left = timeline_of(&session);
        assert!(left.animations.is_empty());
        assert_eq!((left.audio.len(), left.camera_cuts.len()), (1, 1));
        session.undo(revision).unwrap();
        assert_eq!(session.scene(), &whole, "one Undo step");
        // The Animator component is removed from its object: the entry goes.
        let mut dancer = whole
            .objects
            .iter()
            .find(|object| object.id == "dancer")
            .unwrap()
            .clone();
        dancer.components.clear();
        let revision = session.put_object(session.revision(), dancer).unwrap();
        assert!(timeline_of(&session).animations.is_empty());
        session.undo(revision).unwrap();
        assert_eq!(session.scene(), &whole, "one Undo step");
        // An edit that removes no component leaves the Timeline alone.
        let mut lamp = whole
            .objects
            .iter()
            .find(|o| o.id == "lamp")
            .unwrap()
            .clone();
        lamp.name = "Lamp".into();
        session.put_object(session.revision(), lamp).unwrap();
        assert_eq!(timeline_of(&session), cues());
    }
}
