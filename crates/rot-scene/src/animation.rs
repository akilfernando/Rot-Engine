//! Authored binding of one imported transform clip to a placed hierarchy, and
//! deterministic sampling of the delivered `rot-clip` payload.
use crate::animator_groups::AnimatorGroup;
use crate::blend_space::{BlendSpace, BlendSpaceError};
use crate::shapes::ClipShapes;
use crate::{validate_id, Scene, SceneDelta, SceneError, Session};
use glam::{DQuat, EulerRot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const MAX_ANIMATIONS: usize = 16_384;
pub const MAX_ANIMATION_TARGETS: usize = 1_024;
pub const MAX_CLIP_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ANIMATOR_STATES: usize = 256;
pub const MAX_ANIMATOR_LAYERS: usize = 32;
pub const MAX_ANIMATOR_PARAMS: usize = 256;
pub const MAX_ANIMATOR_TRANSITIONS: usize = 2_048;
pub const MAX_TRANSITION_CONDITIONS: usize = 8;
pub const MAX_TRANSITION_DURATION_SECS: f32 = 10.0;
pub const MAX_ANIMATOR_NAME_LEN: usize = 64;
const MAX_CLIP_TRACKS: usize = 768;
const MAX_CLIP_KEYS: usize = 65_536;
const MAX_CLIP_SECONDS: f32 = 600.0;
const MAX_NODE_PATH_BYTES: usize = 8 * 129;

/// Scene-owned link from one clip resource to the scene targets it drives.
/// The key in `Scene::animations` is the creator-owned placement root Group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationBinding {
    /// Stable clip resource ID from the asset catalog.
    pub clip: String,
    pub looping: bool,
    /// Source node path to the placed Object or Group ID beneath the owner.
    pub targets: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipProperty {
    Translation,
    Rotation,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipInterpolation {
    Linear,
    Step,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipTrack {
    pub node: String,
    pub property: ClipProperty,
    pub interpolation: ClipInterpolation,
    pub times: Vec<f32>,
    /// Three components for translation and scale; a unit XYZW quaternion for rotation.
    pub values: Vec<Vec<f32>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipFile {
    format: String,
    version: u32,
    duration: f32,
    tracks: Vec<ClipTrack>,
    /// Blend shape weights by node. A clip without any does not write them.
    #[serde(default)]
    shapes: Vec<ClipShapes>,
}

/// A validated, immutable clip payload.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    duration: f32,
    tracks: Vec<ClipTrack>,
    shapes: Vec<ClipShapes>,
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

impl AnimationBinding {
    pub(crate) fn validate_settings(&self) -> Result<(), SceneError> {
        validate_id(&self.clip)?;
        if self.targets.is_empty() || self.targets.len() > MAX_ANIMATION_TARGETS {
            return Err(invalid(format!(
                "animation binding requires 1..={MAX_ANIMATION_TARGETS} targets (MAX_ANIMATION_TARGETS)"
            )));
        }
        for (path, id) in &self.targets {
            validate_id(id)?;
            if path.is_empty()
                || path.len() > MAX_NODE_PATH_BYTES
                || path.chars().any(char::is_control)
            {
                return Err(invalid("animation target node path is malformed"));
            }
        }
        Ok(())
    }
}

impl ClipTrack {
    fn validate(&self) -> Result<(), SceneError> {
        let width = if self.property == ClipProperty::Rotation {
            4
        } else {
            3
        };
        if self.node.is_empty()
            || self.node.len() > MAX_NODE_PATH_BYTES
            || self.times.is_empty()
            || self.times.len() != self.values.len()
            || !self
                .times
                .iter()
                .all(|time| time.is_finite() && (0.0..=MAX_CLIP_SECONDS).contains(time))
            || self.times.windows(2).any(|pair| pair[0] >= pair[1])
            || !self
                .values
                .iter()
                .all(|value| value.len() == width && value.iter().all(|n| n.is_finite()))
        {
            return Err(invalid("animation clip track is malformed"));
        }
        let bounded = self.values.iter().all(|value| match self.property {
            ClipProperty::Translation => value.iter().all(|n| n.abs() <= 10_000.),
            ClipProperty::Scale => value.iter().all(|n| (0.001..=1000.).contains(n)),
            ClipProperty::Rotation => {
                (value.iter().map(|n| f64::from(*n).powi(2)).sum::<f64>() - 1.).abs() <= 1e-3
            }
        });
        if !bounded {
            return Err(invalid(
                "animation clip keys exceed translation, scale or unit rotation bounds",
            ));
        }
        Ok(())
    }

    pub(crate) fn sample(&self, time: f32) -> [f64; 4] {
        let value = |index: usize| {
            let mut out = [0.0; 4];
            for (out, value) in out.iter_mut().zip(&self.values[index]) {
                *out = f64::from(*value);
            }
            out
        };
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            return value(0);
        }
        if time >= self.times[last] {
            return value(last);
        }
        let next = self.times.partition_point(|key| *key <= time);
        let (a, b) = (value(next - 1), value(next));
        if self.interpolation == ClipInterpolation::Step {
            return a;
        }
        let (t0, t1) = (self.times[next - 1], self.times[next]);
        let f = f64::from(time - t0) / f64::from(t1 - t0);
        if self.property == ClipProperty::Rotation {
            DQuat::from_array(a)
                .slerp(DQuat::from_array(b), f)
                .normalize()
                .to_array()
        } else {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)
        }
    }
    fn apply(&self, time: f32, transform: &mut crate::Transform) {
        let value = self.sample(time);
        match self.property {
            ClipProperty::Translation => {
                transform.translation = [value[0] as f32, value[1] as f32, value[2] as f32];
            }
            ClipProperty::Scale => {
                transform.scale = [value[0] as f32, value[1] as f32, value[2] as f32];
            }
            ClipProperty::Rotation => {
                let (z, y, x) = DQuat::from_array(value).normalize().to_euler(EulerRot::ZYX);
                transform.rotation = [x as f32, y as f32, z as f32];
            }
        }
    }
}

thread_local! {
    static DECODES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl Clip {
    /// How many times [`Clip::decode`] has run on the calling thread. Tests use
    /// it to assert exact decode counts without timing; it is per thread so
    /// parallel tests do not see each other.
    pub fn decodes_on_this_thread() -> u64 {
        DECODES.with(std::cell::Cell::get)
    }

    /// Strictly decode one bounded `rot-clip` version 1 payload.
    pub fn decode(bytes: &[u8]) -> Result<Self, SceneError> {
        DECODES.with(|count| count.set(count.get().saturating_add(1)));
        if bytes.len() > MAX_CLIP_BYTES {
            return Err(invalid("animation clip exceeds 4 MiB (MAX_CLIP_BYTES)"));
        }
        let file: ClipFile = serde_json::from_slice(bytes)?;
        if file.format != "rot-clip" || file.version != 1 {
            return Err(invalid("expected rot-clip version 1"));
        }
        let keys = file.tracks.iter().map(|track| track.times.len());
        let keys = keys.chain(file.shapes.iter().map(|shapes| shapes.times.len()));
        if file.tracks.is_empty() && file.shapes.is_empty()
            || file.tracks.len() + file.shapes.len() > MAX_CLIP_TRACKS
            || keys.sum::<usize>() > MAX_CLIP_KEYS
            || !(file.duration > 0. && file.duration <= MAX_CLIP_SECONDS)
        {
            return Err(invalid(format!(
                "animation clip requires 1..{MAX_CLIP_TRACKS} tracks, at most {MAX_CLIP_KEYS} keys \
                 and a duration within 0..{MAX_CLIP_SECONDS} s"
            )));
        }
        let mut seen = BTreeSet::new();
        for track in &file.tracks {
            track.validate()?;
            if !seen.insert((track.node.as_str(), track.property))
                || *track.times.last().expect("validated keys") > file.duration
            {
                return Err(invalid(
                    "animation clip tracks must be unique and end within the clip duration",
                ));
            }
        }
        let mut nodes = BTreeSet::new();
        for shapes in &file.shapes {
            shapes.validate(file.duration)?;
            if !nodes.insert(shapes.node.as_str()) {
                return Err(invalid("animation clip shape weights repeat a node"));
            }
        }
        Ok(Self {
            duration: file.duration,
            tracks: file.tracks,
            shapes: file.shapes,
        })
    }

    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// Heap bytes this decoded clip owns, from capacities. Allocator overhead
    /// is not counted, so the process cost is somewhat higher.
    pub fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        self.tracks.capacity() * size_of::<ClipTrack>()
            + self
                .tracks
                .iter()
                .map(|track| {
                    track.node.capacity()
                        + track.times.capacity() * size_of::<f32>()
                        + track.values.capacity() * size_of::<Vec<f32>>()
                        + track
                            .values
                            .iter()
                            .map(|value| value.capacity() * size_of::<f32>())
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self.shapes.capacity() * size_of::<ClipShapes>()
            + self
                .shapes
                .iter()
                .map(ClipShapes::heap_bytes)
                .sum::<usize>()
    }

    /// The blend shape weights it moves, by node.
    pub fn shapes(&self) -> &[ClipShapes] {
        &self.shapes
    }

    pub fn tracks(&self) -> &[ClipTrack] {
        &self.tracks
    }

    /// Clip-local time for an elapsed run time. Looping wraps; otherwise the
    /// final pose is held.
    pub fn local_time(&self, seconds: f64, looping: bool) -> f32 {
        let duration = f64::from(self.duration);
        let seconds = seconds.max(0.);
        (if looping {
            seconds % duration
        } else {
            seconds.min(duration)
        }) as f32
    }

    /// Sample validated clip-local time, including the final endpoint.
    pub fn sample_channel(
        &self,
        channel: usize,
        time: f32,
        transform: &mut crate::Transform,
    ) -> Result<(), SceneError> {
        let track = self
            .tracks
            .get(channel)
            .ok_or_else(|| invalid("unknown animation channel"))?;
        if !(0.0..=self.duration).contains(&time) {
            return Err(invalid("animation time is outside the clip"));
        }
        track.apply(time, transform);
        Ok(())
    }

    /// Replace only the animated channels of the bound targets. Authored values
    /// of unanimated channels and targets are untouched. Callers validate the
    /// resulting scene before committing it.
    pub fn apply(
        &self,
        binding: &AnimationBinding,
        seconds: f64,
        scene: &mut Scene,
    ) -> Result<(), SceneError> {
        let time = self.local_time(seconds, binding.looping);
        for track in &self.tracks {
            let id = binding.targets.get(&track.node).ok_or_else(|| {
                invalid(format!(
                    "animation clip animates node {:?}, which this placement does not map; Place the model again",
                    track.node
                ))
            })?;
            let transform = if let Some(group) = scene.hierarchy.groups.get_mut(id) {
                &mut group.transform
            } else if let Some(object) = scene.objects.iter_mut().find(|object| object.id == *id) {
                &mut object.transform
            } else {
                return Err(invalid(format!("animation target {id} is missing")));
            };
            track.apply(time, transform);
        }
        Ok(())
    }

    /// Pre-resolve each track in this clip to an object index in the component slice.
    pub fn resolve_indexed_tracks(
        &self,
        binding: &AnimationBinding,
        indices: &HashMap<String, usize>,
    ) -> Result<Vec<(usize, usize)>, SceneError> {
        self.tracks
            .iter()
            .enumerate()
            .map(|(track_index, track)| {
                let id = binding.targets.get(&track.node).ok_or_else(|| {
                    invalid(format!(
                        "animation clip animates node {:?}, which this placement does not map; Place the model again",
                        track.node
                    ))
                })?;
                let &object_index = indices
                    .get(id.as_str())
                    .ok_or_else(|| invalid(format!("animation target {id} is missing")))?;
                Ok((track_index, object_index))
            })
            .collect()
    }

    /// Sample pre-resolved tracks directly into flat local transforms and validate each touched transform.
    pub fn apply_indexed(
        &self,
        resolved: &[(usize, usize)],
        looping: bool,
        seconds: f64,
        transforms: &mut [crate::Transform],
    ) -> Result<(), SceneError> {
        let time = self.local_time(seconds, looping);
        for &(track_index, object_index) in resolved {
            self.tracks[track_index].apply(time, &mut transforms[object_index]);
            transforms[object_index].validate()?;
        }
        Ok(())
    }

    fn sample_into_poses(
        &self,
        resolved: &[(usize, usize)],
        object_to_local: &HashMap<usize, usize>,
        looping: bool,
        seconds: f64,
        poses: &mut [PoseTrs],
    ) {
        let time = self.local_time(seconds, looping);
        for &(track_index, object_index) in resolved {
            let Some(&local_index) = object_to_local.get(&object_index) else {
                continue;
            };
            let track = &self.tracks[track_index];
            let value = track.sample(time);
            let pose = &mut poses[local_index];
            match track.property {
                ClipProperty::Translation => {
                    pose.translation = [value[0], value[1], value[2]];
                }
                ClipProperty::Scale => {
                    pose.scale = [value[0], value[1], value[2]];
                }
                ClipProperty::Rotation => {
                    pose.rotation = DQuat::from_array(value).normalize();
                }
            }
        }
    }
}

/// Reusable scratch buffers for animation pose blending.
#[derive(Clone, Debug, Default)]
pub struct BlendedPoseScratch {
    from: Vec<PoseTrs>,
    to: Vec<PoseTrs>,
    child: Vec<PoseTrs>,
}

#[derive(Clone, Copy, Debug)]
struct PoseTrs {
    translation: [f64; 3],
    rotation: DQuat,
    scale: [f64; 3],
}

impl PoseTrs {
    fn from_transform(transform: &crate::Transform) -> Self {
        Self {
            translation: transform.translation.map(f64::from),
            rotation: DQuat::from_euler(
                EulerRot::ZYX,
                f64::from(transform.rotation[2]),
                f64::from(transform.rotation[1]),
                f64::from(transform.rotation[0]),
            )
            .normalize(),
            scale: transform.scale.map(f64::from),
        }
    }

    fn blend(self, other: Self, alpha: f64) -> Self {
        let qa = self.rotation.normalize();
        let mut qb = other.rotation.normalize();
        if qa.dot(qb) < 0.0 {
            qb = -qb;
        }
        let lerp = |a: [f64; 3], b: [f64; 3]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * alpha);
        Self {
            translation: lerp(self.translation, other.translation),
            rotation: qa.slerp(qb, alpha).normalize(),
            scale: lerp(self.scale, other.scale),
        }
    }

    fn override_track(&mut self, track: &ClipTrack, time: f32, weight: f64) {
        let value = track.sample(time);
        let blend = |current: &mut [f64; 3]| {
            let target = [value[0], value[1], value[2]];
            *current = if weight == 1.0 {
                target
            } else {
                std::array::from_fn(|i| current[i] + (target[i] - current[i]) * weight)
            };
        };
        match track.property {
            ClipProperty::Translation => blend(&mut self.translation),
            ClipProperty::Scale => blend(&mut self.scale),
            ClipProperty::Rotation => {
                let target = DQuat::from_array(value).normalize();
                if weight == 1.0 {
                    self.rotation = target;
                } else {
                    let origin = self.rotation.normalize();
                    let target = if origin.dot(target) < 0.0 {
                        -target
                    } else {
                        target
                    };
                    self.rotation = origin.slerp(target, weight).normalize();
                }
            }
        }
    }

    /// Add a track's change from its reference pose, scaled by weight:
    /// rotation by `current * slerp(identity, reference^-1 * pose, weight)`
    /// (shortest arc, both normalised), translation by
    /// `weight * (pose - reference)`, and scale by `(pose / reference)^weight`
    /// per axis. A reference scale smaller than 0.001 counts as no change on
    /// that axis, and a ratio of zero or less is reached linearly from one.
    fn add_track(&mut self, track: &ClipTrack, time: f32, reference: f32, weight: f64) {
        let value = track.sample(time);
        let base = track.sample(reference);
        match track.property {
            ClipProperty::Translation => {
                for axis in 0..3 {
                    self.translation[axis] += (value[axis] - base[axis]) * weight;
                }
            }
            ClipProperty::Scale => {
                for axis in 0..3 {
                    if base[axis].abs() < 0.001 {
                        continue;
                    }
                    let ratio = value[axis] / base[axis];
                    self.scale[axis] *= if ratio > 0.0 {
                        ratio.powf(weight)
                    } else {
                        1.0 + (ratio - 1.0) * weight
                    };
                }
            }
            ClipProperty::Rotation => {
                let pose = DQuat::from_array(value).normalize();
                let base = DQuat::from_array(base).normalize();
                let mut delta = (base.inverse() * pose).normalize();
                if delta.w < 0.0 {
                    delta = -delta;
                }
                let delta = DQuat::IDENTITY.slerp(delta, weight);
                self.rotation = (self.rotation.normalize() * delta).normalize();
            }
        }
    }

    fn write_to_transform(self, out: &mut crate::Transform) -> Result<(), SceneError> {
        let (z, y, x) = self.rotation.normalize().to_euler(EulerRot::ZYX);
        out.translation = [
            self.translation[0] as f32,
            self.translation[1] as f32,
            self.translation[2] as f32,
        ];
        out.rotation = [x as f32, y as f32, z as f32];
        out.scale = [
            self.scale[0] as f32,
            self.scale[1] as f32,
            self.scale[2] as f32,
        ];
        out.validate()
    }
}

/// Clip sample inputs for cross-fade pose blending.
#[derive(Clone, Copy, Debug)]
pub struct PoseSample<'a> {
    pub clip: &'a Clip,
    pub tracks: &'a [(usize, usize)],
    pub seconds: f64,
    pub looping: bool,
}

/// One motion pose, sampled from a clip, blended between two neighboring
/// clips, or blended over the clips of a two-parameter tree.
#[derive(Clone, Debug)]
pub struct MotionPoseSample<'a> {
    pub first: PoseSample<'a>,
    pub second: Option<(PoseSample<'a>, f64)>,
    /// Further clips, each blended over the pose so far by its factor: its
    /// weight over the sum of the weights up to and including it. Blending
    /// `first` then each clip in turn this way gives every clip its weight.
    /// Empty except in a two-parameter tree.
    pub more: Vec<(PoseSample<'a>, f64)>,
}

impl<'a> From<PoseSample<'a>> for MotionPoseSample<'a> {
    fn from(first: PoseSample<'a>) -> Self {
        Self {
            first,
            second: None,
            more: Vec::new(),
        }
    }
}

impl<'a> MotionPoseSample<'a> {
    /// The pose of clips with weights that sum to one, in the order given.
    /// Clips with no weight are left out. `None` when no clip has weight.
    pub fn weighted(clips: impl IntoIterator<Item = (PoseSample<'a>, f64)>) -> Option<Self> {
        let mut clips = clips.into_iter().filter(|(_, weight)| *weight > 0.0);
        let (first, mut total) = clips.next()?;
        let more = clips
            .map(|(sample, weight)| {
                total += weight;
                (sample, weight / total)
            })
            .collect();
        Some(Self {
            first,
            second: None,
            more,
        })
    }
}

/// Blend two animation clip poses for a set of touched objects, starting from
/// authored rest poses so unanimated channels blend cleanly without drift.
#[allow(clippy::too_many_arguments)]
pub fn apply_blended_poses(
    authored: &[crate::Transform],
    touched_objects: &[usize],
    object_to_local: &HashMap<usize, usize>,
    from: Option<PoseSample<'_>>,
    to: PoseSample<'_>,
    alpha: f64,
    scratch: &mut BlendedPoseScratch,
    out: &mut [crate::Transform],
) -> Result<(), SceneError> {
    apply_blended_motion_poses(
        authored,
        touched_objects,
        object_to_local,
        from.map(Into::into),
        to.into(),
        alpha,
        scratch,
        out,
    )
}

/// Sample state motions against authored rest poses and write each final pose once.
#[allow(clippy::too_many_arguments)]
pub fn apply_blended_motion_poses(
    authored: &[crate::Transform],
    touched_objects: &[usize],
    object_to_local: &HashMap<usize, usize>,
    from: Option<MotionPoseSample<'_>>,
    to: MotionPoseSample<'_>,
    alpha: f64,
    scratch: &mut BlendedPoseScratch,
    out: &mut [crate::Transform],
) -> Result<(), SceneError> {
    apply_layered_motion_poses(
        authored,
        touched_objects,
        object_to_local,
        from,
        to,
        alpha,
        std::iter::empty(),
        scratch,
        out,
    )
}

/// Sample the base motions and then override individual keyed channels in layer order.
#[allow(clippy::too_many_arguments)]
pub fn apply_layered_motion_poses<'a>(
    authored: &[crate::Transform],
    touched_objects: &[usize],
    object_to_local: &HashMap<usize, usize>,
    from: Option<MotionPoseSample<'_>>,
    to: MotionPoseSample<'_>,
    alpha: f64,
    layers: impl IntoIterator<Item = (PoseSample<'a>, f64)>,
    scratch: &mut BlendedPoseScratch,
    out: &mut [crate::Transform],
) -> Result<(), SceneError> {
    apply_layered_motion_poses_with(
        authored,
        touched_objects,
        object_to_local,
        from,
        to,
        alpha,
        layers.into_iter().map(|(sample, weight)| LayerPoseSample {
            sample,
            weight,
            additive_reference: None,
        }),
        scratch,
        out,
    )
}

/// Sample the base motions, then apply each layer in order: an override
/// layer moves its keyed channels toward the clip's pose by its weight; an
/// additive layer adds the clip's change from its reference pose, scaled by
/// its weight (see `PoseTrs::add_track`).
#[allow(clippy::too_many_arguments)]
pub fn apply_layered_motion_poses_with<'a>(
    authored: &[crate::Transform],
    touched_objects: &[usize],
    object_to_local: &HashMap<usize, usize>,
    from: Option<MotionPoseSample<'_>>,
    to: MotionPoseSample<'_>,
    alpha: f64,
    layers: impl IntoIterator<Item = LayerPoseSample<'a>>,
    scratch: &mut BlendedPoseScratch,
    out: &mut [crate::Transform],
) -> Result<(), SceneError> {
    let sample_clip = |sample: PoseSample<'_>, poses: &mut Vec<PoseTrs>| {
        poses.clear();
        poses.extend(
            touched_objects
                .iter()
                .map(|&index| PoseTrs::from_transform(&authored[index])),
        );
        sample.clip.sample_into_poses(
            sample.tracks,
            object_to_local,
            sample.looping,
            sample.seconds,
            poses,
        );
    };
    let sample_motion =
        |motion: &MotionPoseSample<'_>, poses: &mut Vec<PoseTrs>, child: &mut Vec<PoseTrs>| {
            sample_clip(motion.first, poses);
            for &(next, alpha) in motion.second.iter().chain(&motion.more) {
                sample_clip(next, child);
                for (first, &second) in poses.iter_mut().zip(child.iter()) {
                    *first = first.blend(second, alpha);
                }
            }
        };
    let alpha = alpha.clamp(0.0, 1.0);
    if let Some(from) = from.as_ref().filter(|_| alpha <= 0.0) {
        sample_motion(from, &mut scratch.to, &mut scratch.child);
    } else {
        sample_motion(&to, &mut scratch.to, &mut scratch.child);
        if let Some(from) = from.as_ref().filter(|_| alpha < 1.0) {
            sample_motion(from, &mut scratch.from, &mut scratch.child);
            for (to, &from) in scratch.to.iter_mut().zip(&scratch.from) {
                *to = from.blend(*to, alpha);
            }
        }
    }
    for layer in layers {
        let LayerPoseSample {
            sample,
            weight,
            additive_reference,
        } = layer;
        let time = sample.clip.local_time(sample.seconds, sample.looping);
        let reference = additive_reference.map(|seconds| sample.clip.local_time(seconds, false));
        for &(track_index, object_index) in sample.tracks {
            if let Some(&local_index) = object_to_local.get(&object_index) {
                let track = &sample.clip.tracks[track_index];
                let pose = &mut scratch.to[local_index];
                match reference {
                    None => pose.override_track(track, time, weight),
                    Some(reference) => pose.add_track(track, time, reference, weight),
                }
            }
        }
    }
    for (&obj_idx, pose) in touched_objects.iter().zip(&scratch.to) {
        pose.write_to_transform(&mut out[obj_idx])?;
    }
    Ok(())
}

fn default_true() -> bool {
    true
}

fn default_state_speed() -> f32 {
    1.0
}

fn is_default_state_speed(speed: &f32) -> bool {
    *speed == default_state_speed()
}

fn default_exit_time() -> f32 {
    1.0
}

/// Typed parameter declared on an [`AnimatorStateMachine`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnimatorParam {
    Bool {
        #[serde(default)]
        default: bool,
    },
    Float {
        #[serde(default)]
        default: f32,
    },
    Int {
        #[serde(default)]
        default: i32,
    },
    Trigger {},
}

/// Condition predicate gating an [`AnimatorTransition`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnimatorCondition {
    IsTrue { parameter: String },
    IsFalse { parameter: String },
    Triggered { parameter: String },
    FloatGreater { parameter: String, value: f32 },
    FloatLess { parameter: String, value: f32 },
    IntEquals { parameter: String, value: i32 },
    IntNotEquals { parameter: String, value: i32 },
    IntGreater { parameter: String, value: i32 },
    IntLess { parameter: String, value: i32 },
}

impl AnimatorCondition {
    pub fn parameter(&self) -> &str {
        match self {
            Self::IsTrue { parameter }
            | Self::IsFalse { parameter }
            | Self::Triggered { parameter }
            | Self::FloatGreater { parameter, .. }
            | Self::FloatLess { parameter, .. }
            | Self::IntEquals { parameter, .. }
            | Self::IntNotEquals { parameter, .. }
            | Self::IntGreater { parameter, .. }
            | Self::IntLess { parameter, .. } => parameter,
        }
    }
}

/// One named motion state in an [`AnimatorStateMachine`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorState {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clip: String,
    /// When present, this tree supplies the motion for the state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<AnimatorBlendTree>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<AnimatorEvent>,
    #[serde(default = "default_true")]
    pub looping: bool,
    #[serde(
        default = "default_state_speed",
        skip_serializing_if = "is_default_state_speed"
    )]
    pub speed: f32,
    /// Where the editor's graph draws the state's box, in graph units. Left
    /// out until the box is moved; the editor lays such states out in a grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 2]>,
}

impl AnimatorState {
    /// Clip IDs used by the selected motion, in threshold order for a blend tree.
    pub fn motion_clip_ids(&self) -> impl Iterator<Item = &str> {
        self.blend
            .is_none()
            .then_some(self.clip.as_str())
            .into_iter()
            .chain(
                self.blend
                    .iter()
                    .flat_map(|blend| blend.children.iter().map(|child| child.clip.as_str())),
            )
    }
}

/// A blend tree driven by one Float parameter, or by two when `parameter_y`
/// is set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorBlendTree {
    pub parameter: String,
    /// A second Float parameter. With it each child has a position
    /// (`threshold`, `threshold_y`) and the weights come from gradient band
    /// interpolation; see [`crate::blend_space`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter_y: Option<String>,
    pub children: Vec<AnimatorBlendChild>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorBlendChild {
    pub clip: String,
    /// The child's threshold, or its X position in a two-parameter tree.
    pub threshold: f32,
    /// The child's Y position in a two-parameter tree.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub threshold_y: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

impl AnimatorBlendTree {
    /// The clip positions of a two-parameter tree, checked; `None` for a
    /// one-parameter tree.
    pub fn space(&self) -> Option<Result<BlendSpace, BlendSpaceError>> {
        self.parameter_y.as_ref().map(|_| {
            BlendSpace::new(
                self.children
                    .iter()
                    .map(|child| [child.threshold, child.threshold_y]),
            )
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorEvent {
    pub name: String,
    /// Normalized time in the state, including both endpoints.
    pub time: f32,
    /// Restrict the event to this clip when it supplies the motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
}

/// Conditional / exit-time transition between states in an [`AnimatorStateMachine`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorTransition {
    /// Source state or group name, or `None` for Any State. A group stands
    /// for any state inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Destination state, or a group to enter at its entry.
    pub to: String,
    /// Cross-fade duration in seconds (`0.0` for immediate switch).
    #[serde(default)]
    pub duration: f32,
    #[serde(default)]
    pub has_exit_time: bool,
    #[serde(default = "default_exit_time")]
    pub exit_time: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<AnimatorCondition>,
}

/// An independently timed clip that overrides keyed channels in one branch,
/// or with `blending: additive` adds its movement on top of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorLayer {
    pub name: String,
    pub clip: String,
    /// Exact source node key in the Animator's placement binding.
    pub mask_root: String,
    pub weight: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_parameter: Option<String>,
    #[serde(default, skip_serializing_if = "AnimatorLayerBlending::is_override")]
    pub blending: AnimatorLayerBlending,
    /// Additive only: the clip time, in seconds, whose pose counts as no
    /// change. Absent means the first frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_time: Option<f32>,
}

/// How an [`AnimatorLayer`] combines with the layers below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimatorLayerBlending {
    /// Keyed channels move toward the clip's pose by the layer weight.
    #[default]
    Override,
    /// The clip's change from its reference pose is added, scaled by weight.
    Additive,
}

impl AnimatorLayerBlending {
    fn is_override(&self) -> bool {
        *self == Self::Override
    }
}

/// A layer's sample for [`apply_layered_motion_poses_with`].
#[derive(Clone, Copy, Debug)]
pub struct LayerPoseSample<'a> {
    pub sample: PoseSample<'a>,
    pub weight: f64,
    /// Additive layers: the reference time in clip seconds. `None` overrides.
    pub additive_reference: Option<f64>,
}

/// Authored animation state machine attached to a `Component::Animator`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorStateMachine {
    pub entry_state: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, AnimatorParam>,
    pub states: Vec<AnimatorState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<AnimatorTransition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<AnimatorLayer>,
    /// Named groups over `states`; see [`crate::animator_groups`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<AnimatorGroup>,
}

fn validate_blend_space(
    machine: &AnimatorStateMachine,
    owner: &str,
    state: &str,
    blend: &AnimatorBlendTree,
    space: Result<BlendSpace, BlendSpaceError>,
) -> Result<(), SceneError> {
    let parameter_y = blend.parameter_y.as_deref().unwrap_or_default();
    if !matches!(
        machine.parameters.get(parameter_y),
        Some(AnimatorParam::Float { .. })
    ) {
        return Err(invalid(format!(
            "Animator blend tree in state {state:?} on {owner} requires Float parameter_y {parameter_y:?}"
        )));
    }
    let clip = |index: usize| blend.children[index].clip.as_str();
    space.map(|_| ()).map_err(|error| {
        invalid(match error {
            BlendSpaceError::TooFewClips => format!(
                "Animator blend tree in state {state:?} on {owner} requires at least two clips"
            ),
            BlendSpaceError::SamePosition(a, b) => format!(
                "Animator blend tree in state {state:?} on {owner} has two clips at the same \
                 position, #{a} {:?} and #{b} {:?}; move one of them",
                clip(a),
                clip(b)
            ),
            BlendSpaceError::NotFinite(index) => format!(
                "Animator blend tree in state {state:?} on {owner} requires a finite position \
                 for clip #{index} {:?}",
                clip(index)
            ),
        })
    })
}

pub(crate) fn validate_animator_name(
    name: &str,
    kind: &str,
    owner: &str,
) -> Result<(), SceneError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed != name
        || name.len() > MAX_ANIMATOR_NAME_LEN
        || name.chars().any(char::is_control)
    {
        return Err(invalid(format!(
            "Animator on {owner} has malformed {kind} name {name:?}"
        )));
    }
    Ok(())
}

impl AnimatorStateMachine {
    /// Every clip used by a base motion or layer, including zero-weight layers.
    pub fn clip_ids(&self) -> impl Iterator<Item = &str> {
        self.states
            .iter()
            .flat_map(AnimatorState::motion_clip_ids)
            .chain(self.layers.iter().map(|layer| layer.clip.as_str()))
    }

    pub(crate) fn validate_mask_roots(
        &self,
        owner: &str,
        binding: &AnimationBinding,
    ) -> Result<(), SceneError> {
        for layer in &self.layers {
            if !binding.targets.contains_key(&layer.mask_root) {
                return Err(invalid(format!(
                    "Animator layer {:?} on {owner} names mask root {:?}, which this placement does not map",
                    layer.name, layer.mask_root
                )));
            }
        }
        Ok(())
    }

    pub fn validate(&self, owner: &str) -> Result<(), SceneError> {
        if self.states.is_empty() || self.states.len() > MAX_ANIMATOR_STATES {
            return Err(invalid(format!(
                "Animator state machine on {owner} requires 1..={MAX_ANIMATOR_STATES} states (MAX_ANIMATOR_STATES)"
            )));
        }
        let mut state_names = BTreeSet::new();
        for state in &self.states {
            validate_animator_name(&state.name, "state", owner)?;
            if !state_names.insert(state.name.as_str()) {
                return Err(invalid(format!(
                    "Animator state machine on {owner} has duplicate state {:?}",
                    state.name
                )));
            }
            if let Some(blend) = &state.blend {
                if !matches!(
                    self.parameters.get(&blend.parameter),
                    Some(AnimatorParam::Float { .. })
                ) {
                    return Err(invalid(format!(
                        "Animator blend tree in state {:?} on {owner} requires Float parameter {:?}",
                        state.name, blend.parameter
                    )));
                }
                if let Some(space) = blend.space() {
                    validate_blend_space(self, owner, &state.name, blend, space)?;
                } else if blend.children.iter().any(|child| child.threshold_y != 0.0) {
                    return Err(invalid(format!(
                        "Animator blend tree in state {:?} on {owner} has threshold_y positions; set parameter_y or remove them",
                        state.name
                    )));
                } else if blend.children.len() < 2
                    || blend
                        .children
                        .iter()
                        .any(|child| !child.threshold.is_finite())
                    || blend
                        .children
                        .windows(2)
                        .any(|pair| pair[0].threshold >= pair[1].threshold)
                {
                    return Err(invalid(format!(
                        "Animator blend tree in state {:?} on {owner} requires at least two finite, strictly rising thresholds",
                        state.name
                    )));
                }
            }
            let mut motion_clips = None;
            for event in &state.events {
                validate_animator_name(&event.name, "animation event", owner)?;
                if let Some(clip) = event.clip.as_deref() {
                    let clips = motion_clips
                        .get_or_insert_with(|| state.motion_clip_ids().collect::<BTreeSet<_>>());
                    if !clips.contains(clip) {
                        return Err(invalid(format!(
                            "Animator event {:?} in state {:?} on {owner} names clip {clip:?} outside its motion",
                            event.name, state.name
                        )));
                    }
                }
                if !(0.0..=1.0).contains(&event.time) {
                    return Err(invalid(format!(
                        "Animator event {:?} in state {:?} on {owner} requires normalized time in [0, 1]",
                        event.name, state.name
                    )));
                }
            }
            if !(state.speed.is_finite() && state.speed > 0.0 && state.speed <= 100.0) {
                return Err(invalid(format!(
                    "Animator state {:?} on {owner} requires finite speed in (0, 100]",
                    state.name
                )));
            }
            if state
                .position
                .is_some_and(|[x, y]| !(x.is_finite() && y.is_finite()))
            {
                return Err(invalid(format!(
                    "Animator state {:?} on {owner} requires a finite position",
                    state.name
                )));
            }
        }
        if self.layers.len() > MAX_ANIMATOR_LAYERS {
            return Err(invalid(format!(
                "Animator state machine on {owner} exceeds {MAX_ANIMATOR_LAYERS} layers (MAX_ANIMATOR_LAYERS)"
            )));
        }
        for layer in &self.layers {
            validate_animator_name(&layer.name, "layer", owner)?;
            if !(0.0..=1.0).contains(&layer.weight) {
                return Err(invalid(format!(
                    "Animator layer {:?} on {owner} requires weight in [0, 1]",
                    layer.name
                )));
            }
            if let Some(parameter) = &layer.weight_parameter {
                if !matches!(
                    self.parameters.get(parameter),
                    Some(AnimatorParam::Float { .. })
                ) {
                    return Err(invalid(format!(
                        "Animator layer {:?} on {owner} requires Float parameter {parameter:?}",
                        layer.name
                    )));
                }
            }
            if let Some(time) = layer.reference_time {
                if layer.blending != AnimatorLayerBlending::Additive {
                    return Err(invalid(format!(
                        "Animator layer {:?} on {owner} has reference_time; set blending to additive or remove it",
                        layer.name
                    )));
                }
                if !(time.is_finite() && time >= 0.0) {
                    return Err(invalid(format!(
                        "Animator layer {:?} on {owner} requires reference_time of zero or more seconds",
                        layer.name
                    )));
                }
            }
        }
        for clip in self.clip_ids() {
            validate_id(clip)?;
        }
        if !state_names.contains(self.entry_state.as_str()) {
            return Err(invalid(format!(
                "Animator entry_state {:?} on {owner} does not name an existing state",
                self.entry_state
            )));
        }
        if self.parameters.len() > MAX_ANIMATOR_PARAMS {
            return Err(invalid(format!(
                "Animator state machine on {owner} exceeds {MAX_ANIMATOR_PARAMS} parameters (MAX_ANIMATOR_PARAMS)"
            )));
        }
        for (name, param) in &self.parameters {
            validate_animator_name(name, "parameter", owner)?;
            if let AnimatorParam::Float { default } = param {
                if !default.is_finite() {
                    return Err(invalid(format!(
                        "Animator float parameter {name:?} on {owner} must have a finite default"
                    )));
                }
            }
        }
        if self.transitions.len() > MAX_ANIMATOR_TRANSITIONS {
            return Err(invalid(format!(
                "Animator state machine on {owner} exceeds {MAX_ANIMATOR_TRANSITIONS} transitions (MAX_ANIMATOR_TRANSITIONS)"
            )));
        }
        let names = crate::animator_groups::validate(self, owner, &state_names)?;
        for (index, transition) in self.transitions.iter().enumerate() {
            if !names.contains(transition.to.as_str()) {
                return Err(invalid(format!(
                    "Animator transition #{index} destination {:?} on {owner} does not exist",
                    transition.to
                )));
            }
            if let Some(from) = &transition.from {
                if !names.contains(from.as_str()) {
                    return Err(invalid(format!(
                        "Animator transition #{index} source {from:?} on {owner} does not exist"
                    )));
                }
                if from == &transition.to {
                    return Err(invalid(format!(
                        "Animator transition #{index} on {owner} cannot transition from {from:?} to itself"
                    )));
                }
            }
            if !(transition.duration.is_finite()
                && (0.0..=MAX_TRANSITION_DURATION_SECS).contains(&transition.duration))
            {
                return Err(invalid(format!(
                    "Animator transition #{index} on {owner} requires duration in 0..={MAX_TRANSITION_DURATION_SECS} seconds"
                )));
            }
            if !(transition.exit_time.is_finite() && (0.0..=1.0).contains(&transition.exit_time)) {
                return Err(invalid(format!(
                    "Animator transition #{index} on {owner} requires exit_time in 0..=1"
                )));
            }
            if !transition.has_exit_time && transition.conditions.is_empty() {
                return Err(invalid(format!(
                    "Animator transition #{index} on {owner} must have Exit Time enabled or at least one condition"
                )));
            }
            if transition.conditions.len() > MAX_TRANSITION_CONDITIONS {
                return Err(invalid(format!(
                    "Animator transition #{index} on {owner} exceeds {MAX_TRANSITION_CONDITIONS} conditions"
                )));
            }
            for cond in &transition.conditions {
                let param_name = cond.parameter();
                let Some(param) = self.parameters.get(param_name) else {
                    return Err(invalid(format!(
                        "Animator transition #{index} condition on {owner} references unknown parameter {param_name:?}"
                    )));
                };
                match (cond, param) {
                    (
                        AnimatorCondition::IsTrue { .. } | AnimatorCondition::IsFalse { .. },
                        AnimatorParam::Bool { .. },
                    )
                    | (AnimatorCondition::Triggered { .. }, AnimatorParam::Trigger {}) => {}
                    (
                        AnimatorCondition::FloatGreater { value, .. }
                        | AnimatorCondition::FloatLess { value, .. },
                        AnimatorParam::Float { .. },
                    ) => {
                        if !value.is_finite() {
                            return Err(invalid(format!(
                                "Animator condition on {param_name:?} requires a finite threshold"
                            )));
                        }
                    }
                    (
                        AnimatorCondition::IntEquals { .. }
                        | AnimatorCondition::IntNotEquals { .. }
                        | AnimatorCondition::IntGreater { .. }
                        | AnimatorCondition::IntLess { .. },
                        AnimatorParam::Int { .. },
                    ) => {}
                    _ => {
                        return Err(invalid(format!(
                            "Animator transition #{index} condition operator does not match parameter {param_name:?} type"
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

impl Scene {
    /// Scene IDs whose transform a clip writes during a run.
    pub fn animated_targets(&self) -> impl Iterator<Item = &str> {
        self.animations
            .values()
            .flat_map(|binding| binding.targets.values().map(String::as_str))
    }

    pub(crate) fn validate_animations(&self) -> Result<(), SceneError> {
        if self.animations.len() > MAX_ANIMATIONS {
            return Err(invalid(format!(
                "scene exceeds {MAX_ANIMATIONS} animation bindings (MAX_ANIMATIONS)"
            )));
        }
        let mut driven = BTreeSet::new();
        for (owner, binding) in &self.animations {
            validate_id(owner)?;
            if !self.hierarchy.groups.contains_key(owner) {
                return Err(invalid(format!(
                    "animation owner {owner} must be an existing Group; remove the animation first"
                )));
            }
            binding.validate_settings()?;
            for id in binding.targets.values() {
                let exists = self.hierarchy.groups.contains_key(id)
                    || self.objects.iter().any(|object| object.id == *id);
                let mut cursor = Some(id);
                let mut beneath = false;
                while let Some(current) = cursor {
                    if current == owner {
                        beneath = true;
                        break;
                    }
                    cursor = self.hierarchy.parents.get(current);
                }
                if !exists || !beneath || id == owner {
                    return Err(invalid(format!(
                        "animation target {id} must be an existing Object or Group beneath {owner}; remove the animation from {owner} first"
                    )));
                }
                if !driven.insert(id.as_str()) {
                    return Err(invalid(format!(
                        "scene target {id} is driven by more than one animation"
                    )));
                }
            }
        }
        Ok(())
    }
}

impl Session {
    /// Set or remove the animation bound to one placement root Group, as one
    /// guarded revision and Undo step.
    pub fn set_animation(
        &mut self,
        expected_revision: u64,
        owner: &str,
        binding: Option<AnimationBinding>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected_revision)?;
        let before = self.scene().animations.clone();
        let mut after = before.clone();
        match binding {
            Some(binding) => {
                after.insert(owner.to_owned(), binding);
            }
            None => {
                after.remove(owner);
            }
        }
        if before == after {
            return Ok(self.scene().revision);
        }
        self.commit_change(SceneDelta::Animations { before, after })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Group, Object, Transform, ANIMATION_FORMAT_VERSION};

    fn clip() -> Clip {
        Clip::decode(
            br#"{"format":"rot-clip","version":1,"duration":2.0,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,2.0],"values":[[0.0,0.0,0.0],[2.0,0.0,0.0]]},
            {"node":"Rig/Arm","property":"rotation","interpolation":"step","times":[0.0,1.0],"values":[[0.0,0.0,0.0,1.0],[0.0,0.0,0.70710677,0.70710677]]}]}"#,
        )
        .unwrap()
    }

    fn placed() -> (Session, AnimationBinding) {
        let mut scene = Scene::empty("animated");
        let mut arm = Object::cube("arm", None);
        arm.transform.scale = [2.; 3];
        scene.objects.push(arm);
        scene.objects.push(Object::cube("loose", None));
        for id in ["root", "rig"] {
            scene.hierarchy.groups.insert(
                id.into(),
                Group {
                    name: None,
                    transform: Transform::default(),
                },
            );
        }
        scene.hierarchy.parents.insert("rig".into(), "root".into());
        scene.hierarchy.parents.insert("arm".into(), "rig".into());
        let binding = AnimationBinding {
            clip: "glb-clip-test".into(),
            looping: true,
            targets: BTreeMap::from([("Rig/Arm".to_owned(), "arm".to_owned())]),
        };
        (Session::new(scene).unwrap(), binding)
    }

    // Unique boundary: the binding is versioned, undoable authored data that
    // protects its targets, while sampling touches only animated channels.
    #[test]
    fn binding_history_version_target_protection_and_channel_ownership() {
        let (mut session, binding) = placed();
        let mut outside = binding.clone();
        outside.targets.insert("Loose".into(), "loose".into());
        assert!(session.set_animation(0, "root", Some(outside)).is_err());
        assert!(session
            .set_animation(0, "arm", Some(binding.clone()))
            .is_err());
        session
            .set_animation(0, "root", Some(binding.clone()))
            .unwrap();
        let blocked = session.delete(1, "arm").unwrap_err().to_string();
        assert!(blocked.contains("remove the animation"), "{blocked}");

        let mut runtime = session.scene().clone();
        let clip = clip();
        clip.apply(&binding, 1.0, &mut runtime).unwrap();
        let arm = &runtime.objects[0].transform;
        assert_eq!(arm.translation, [1., 0., 0.]);
        assert!((arm.rotation[2] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(
            arm.scale, [2.; 3],
            "unanimated channel keeps authored value"
        );
        // Looping wraps to the start; a held clip stays on its final pose.
        clip.apply(&binding, 2.5, &mut runtime).unwrap();
        assert_eq!(runtime.objects[0].transform.translation, [0.5, 0., 0.]);
        let mut held = binding.clone();
        held.looping = false;
        clip.apply(&held, 9.0, &mut runtime).unwrap();
        assert_eq!(runtime.objects[0].transform.translation, [2., 0., 0.]);
        assert_eq!(session.scene().objects[0].transform.translation, [0.; 3]);

        session.undo(1).unwrap();
        let retained = session.snapshot_bytes().unwrap();
        let mut restored = Session::from_snapshot_bytes(&retained).unwrap();
        assert_eq!(restored.loaded_format_version(), ANIMATION_FORMAT_VERSION);
        assert!(restored.scene().animations.is_empty());
        let mut wrong: serde_json::Value = serde_json::from_slice(&retained).unwrap();
        wrong["format_version"] = 21.into();
        assert!(Session::from_snapshot_bytes(&serde_json::to_vec(&wrong).unwrap()).is_err());
        restored.redo(2).unwrap();
        assert_eq!(restored.scene().animations["root"], binding);
        restored.set_animation(3, "root", None).unwrap();
        assert!(restored.scene().animations.is_empty());
    }

    fn group() -> Group {
        Group {
            name: None,
            transform: Transform::default(),
        }
    }

    #[test]
    fn a_scene_with_100_animators_and_a_200_target_binding_validates() {
        let mut scene = Scene::empty("many");
        for index in 0..100 {
            let owner = format!("rig-{index}");
            let target = format!("arm-{index}");
            scene.objects.push(Object::cube(target.clone(), None));
            scene.hierarchy.groups.insert(owner.clone(), group());
            scene
                .hierarchy
                .parents
                .insert(target.clone(), owner.clone());
            scene.animations.insert(
                owner,
                AnimationBinding {
                    clip: "walk".into(),
                    looping: true,
                    targets: BTreeMap::from([(format!("Rig/{index}"), target)]),
                },
            );
        }
        Session::new(scene).unwrap();

        let mut scene = Scene::empty("wide");
        scene.hierarchy.groups.insert("rig".into(), group());
        let mut targets = BTreeMap::new();
        for index in 0..200 {
            let target = format!("bone-{index}");
            scene.objects.push(Object::cube(target.clone(), None));
            scene.hierarchy.parents.insert(target.clone(), "rig".into());
            targets.insert(format!("Rig/Bone{index}"), target);
        }
        scene.animations.insert(
            "rig".into(),
            AnimationBinding {
                clip: "walk".into(),
                looping: true,
                targets,
            },
        );
        Session::new(scene).unwrap();
    }

    #[test]
    fn animation_limits_refuse_input_above_them_and_name_the_limit() {
        let wide = AnimationBinding {
            clip: "walk".into(),
            looping: true,
            targets: (0..=MAX_ANIMATION_TARGETS)
                .map(|index| (format!("Rig/{index}"), format!("t-{index}")))
                .collect(),
        };
        let error = wide.validate_settings().unwrap_err().to_string();
        assert!(error.contains("MAX_ANIMATION_TARGETS"), "{error}");

        let mut scene = Scene::empty("too-many");
        for index in 0..=MAX_ANIMATIONS {
            scene.animations.insert(
                format!("rig-{index}"),
                AnimationBinding {
                    clip: "walk".into(),
                    looping: true,
                    targets: BTreeMap::from([("Rig".into(), "arm".into())]),
                },
            );
        }
        let error = scene.validate_animations().unwrap_err().to_string();
        assert!(error.contains("MAX_ANIMATIONS"), "{error}");
    }

    #[test]
    fn animator_motion_validation_requires_a_float_parameter_and_ordered_children() {
        let mut machine: AnimatorStateMachine = serde_json::from_value(serde_json::json!({
            "entry_state": "Locomotion",
            "parameters": { "speed": { "type": "float", "default": 0.0 } },
            "states": [{
                "name": "Locomotion",
                "blend": { "parameter": "speed", "children": [
                    { "clip": "idle", "threshold": 0.0 },
                    { "clip": "walk", "threshold": 1.0 }
                ] },
                "events": [{ "name": "Footstep", "time": 0.5, "clip": "walk" }]
            }]
        }))
        .unwrap();
        machine.validate("rig").unwrap();

        let mut wrong_param = machine.clone();
        wrong_param
            .parameters
            .insert("speed".into(), AnimatorParam::Int { default: 0 });
        let error = wrong_param.validate("rig").unwrap_err().to_string();
        assert!(error.contains("requires Float parameter"), "{error}");

        let mut wrong_threshold = machine.clone();
        let blend = wrong_threshold.states[0].blend.as_mut().unwrap();
        blend.children[1].threshold = 0.0;
        let error = wrong_threshold.validate("rig").unwrap_err().to_string();
        assert!(error.contains("strictly rising thresholds"), "{error}");

        machine.states[0].events[0].clip = Some("run".into());
        assert!(machine
            .validate("rig")
            .unwrap_err()
            .to_string()
            .contains("outside its motion"));
        machine.states[0].events[0].clip = None;
        machine.states[0].events[0].time = f32::NAN;
        assert!(machine.validate("rig").is_err());
        machine.states[0].events[0].time = 1.0;
        machine.states[0].events[0].name.clear();
        assert!(machine.validate("rig").is_err());
        machine.states[0].events.clear();
        machine.states[0].blend = None;
        assert!(
            machine.validate("rig").is_err(),
            "clip motion requires a clip"
        );
    }

    #[test]
    fn legacy_animator_state_round_trips_without_optional_fields() {
        let legacy = serde_json::json!({"name": "Idle", "clip": "idle", "looping": true});
        let state: AnimatorState = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(state.motion_clip_ids().collect::<Vec<_>>(), ["idle"]);
        assert_eq!(serde_json::to_value(state).unwrap(), legacy);
    }

    /// P5B-147: every checked-in scene with an Animator saves back byte for
    /// byte, so the optional two-parameter and additive fields are not written
    /// at their defaults.
    #[test]
    fn example_animators_save_back_unchanged_without_the_new_fields() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut pending = vec![root];
        let mut checked = Vec::new();
        while let Some(folder) = pending.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !path.to_string_lossy().ends_with(".scene.json") {
                    continue;
                }
                let bytes = std::fs::read(&path).unwrap();
                if !String::from_utf8_lossy(&bytes).contains("\"type\": \"animator\"") {
                    continue;
                }
                let scene =
                    crate::component_scene::ComponentScene::read_json(bytes.as_slice()).unwrap();
                let mut saved = Vec::new();
                scene.write_json(&mut saved).unwrap();
                // None of the new fields is written at its default, so a
                // sample that does not author one does not gain it, and a
                // second save is identical to the first.
                let text = String::from_utf8_lossy(&saved);
                let source = String::from_utf8_lossy(&bytes);
                for key in [
                    "parameter_y",
                    "threshold_y",
                    "blending",
                    "reference_time",
                    "\"groups\"",
                ] {
                    assert_eq!(
                        text.contains(key),
                        source.contains(key),
                        "{} {key}",
                        path.display()
                    );
                }
                let again =
                    crate::component_scene::ComponentScene::read_json(saved.as_slice()).unwrap();
                let mut resaved = Vec::new();
                again.write_json(&mut resaved).unwrap();
                assert!(resaved == saved, "{}", path.display());
                // Each Animator holds the same values as the file. The samples
                // were written by other tools, with key orders and empty lists
                // the scene writer does not keep, so whole files are not
                // compared with the checked-in text.
                fn trimmed(value: &serde_json::Value) -> serde_json::Value {
                    match value {
                        serde_json::Value::Object(map) => map
                            .iter()
                            .filter(|(_, v)| {
                                !(v.as_array().is_some_and(Vec::is_empty)
                                    || v.as_object().is_some_and(serde_json::Map::is_empty))
                            })
                            .map(|(k, v)| (k.clone(), trimmed(v)))
                            .collect(),
                        serde_json::Value::Array(items) => items.iter().map(trimmed).collect(),
                        // A hand-written 0 reads back as 0.0.
                        serde_json::Value::Number(number) => number.as_f64().into(),
                        other => other.clone(),
                    }
                }
                let animators = |bytes: &[u8]| {
                    let file: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                    file["scene"]["objects"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .flat_map(|object| object["components"].as_array().unwrap().clone())
                        .filter(|component| component["type"] == "animator")
                        .map(|component| trimmed(&component))
                        .collect::<Vec<_>>()
                };
                assert_eq!(animators(&bytes), animators(&saved), "{}", path.display());
                checked.push(path);
            }
        }
        assert!(checked.len() >= 4, "{checked:?}");
    }

    #[test]
    fn two_parameter_tree_round_trips_and_names_what_it_refuses() {
        let json = serde_json::json!({
            "entry_state": "Move",
            "parameters": {
                "x": { "type": "float", "default": 0.0 },
                "y": { "type": "float", "default": 0.0 }
            },
            "states": [{
                "name": "Move",
                "blend": { "parameter": "x", "parameter_y": "y", "children": [
                    { "clip": "idle", "threshold": 0.0 },
                    { "clip": "walk", "threshold": 0.0, "threshold_y": 1.0 },
                    { "clip": "strafe", "threshold": 1.0 }
                ] },
                "looping": true
            }]
        });
        let machine: AnimatorStateMachine = serde_json::from_value(json.clone()).unwrap();
        machine.validate("rig").unwrap();
        // Zero Y positions are left out, as one-parameter trees always were.
        assert_eq!(serde_json::to_value(&machine).unwrap(), json);
        let blend = machine.states[0].blend.as_ref().unwrap();
        assert_eq!(blend.children[1].threshold_y, 1.0);
        assert!(blend.space().unwrap().is_ok());

        let refuse = |edit: &dyn Fn(&mut AnimatorStateMachine), wanted: &str| {
            let mut bad = machine.clone();
            edit(&mut bad);
            let error = bad.validate("rig").unwrap_err().to_string();
            assert!(error.contains(wanted), "{error}");
        };
        refuse(
            &|m| {
                let blend = m.states[0].blend.as_mut().unwrap();
                blend.children[2].threshold = 0.0;
                blend.children[2].threshold_y = 1.0;
            },
            "two clips at the same position, #1 \"walk\" and #2 \"strafe\"",
        );
        refuse(
            &|m| m.states[0].blend.as_mut().unwrap().children.truncate(1),
            "requires at least two clips",
        );
        refuse(
            &|m| {
                m.parameters
                    .insert("y".into(), AnimatorParam::Int { default: 0 });
            },
            "requires Float parameter_y \"y\"",
        );
        refuse(
            &|m| m.states[0].blend.as_mut().unwrap().children[0].threshold = f32::NAN,
            "requires a finite position for clip #0 \"idle\"",
        );
        // A one-parameter tree may not carry Y positions it would ignore.
        refuse(
            &|m| {
                let blend = m.states[0].blend.as_mut().unwrap();
                blend.parameter_y = None;
                blend.children[1].threshold = 0.5;
            },
            "has threshold_y positions; set parameter_y or remove them",
        );
        // In a two-parameter tree X positions need not rise.
        let mut unordered = machine.clone();
        unordered.states[0]
            .blend
            .as_mut()
            .unwrap()
            .children
            .reverse();
        unordered.validate("rig").unwrap();
    }

    #[test]
    fn additive_layers_round_trip_and_an_override_layer_writes_nothing_new() {
        let layer = |extra: serde_json::Value| {
            let mut layer = serde_json::json!({
                "name": "Breathe", "clip": "breathe", "mask_root": "Rig/Torso", "weight": 1.0
            });
            layer
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::json!({
                "entry_state": "Idle",
                "states": [{ "name": "Idle", "clip": "idle", "looping": true }],
                "layers": [layer]
            })
        };
        for json in [
            layer(serde_json::json!({})),
            layer(serde_json::json!({ "blending": "additive" })),
            layer(serde_json::json!({ "blending": "additive", "reference_time": 0.5 })),
        ] {
            let machine: AnimatorStateMachine = serde_json::from_value(json.clone()).unwrap();
            machine.validate("rig").unwrap();
            assert_eq!(serde_json::to_value(&machine).unwrap(), json);
        }
        let plain: AnimatorStateMachine =
            serde_json::from_value(layer(serde_json::json!({}))).unwrap();
        assert_eq!(plain.layers[0].blending, AnimatorLayerBlending::Override);
        for (extra, wanted) in [
            (
                serde_json::json!({ "reference_time": 0.5 }),
                "has reference_time; set blending to additive or remove it",
            ),
            (
                serde_json::json!({ "blending": "additive", "reference_time": -1.0 }),
                "requires reference_time of zero or more seconds",
            ),
        ] {
            let machine: AnimatorStateMachine = serde_json::from_value(layer(extra)).unwrap();
            let error = machine.validate("rig").unwrap_err().to_string();
            assert!(error.contains(wanted), "{error}");
        }
        assert!(serde_json::from_value::<AnimatorStateMachine>(layer(
            serde_json::json!({ "blending": "multiply" })
        ))
        .is_err());
    }

    #[test]
    fn state_machine_limits_accept_the_new_maximum_and_refuse_above_it() {
        let machine = |states: usize, parameters: usize, transitions: usize| AnimatorStateMachine {
            groups: Vec::new(),
            layers: Vec::new(),
            entry_state: "s0".into(),
            parameters: (0..parameters)
                .map(|index| (format!("p{index}"), AnimatorParam::Bool { default: false }))
                .collect(),
            states: (0..states)
                .map(|index| AnimatorState {
                    name: format!("s{index}"),
                    clip: "clip".into(),
                    blend: None,
                    events: Vec::new(),
                    looping: true,
                    speed: 1.0,
                    position: None,
                })
                .collect(),
            transitions: (0..transitions)
                .map(|_| AnimatorTransition {
                    from: Some("s0".into()),
                    to: "s1".into(),
                    duration: 0.0,
                    has_exit_time: true,
                    exit_time: 1.0,
                    conditions: Vec::new(),
                })
                .collect(),
        };
        machine(
            MAX_ANIMATOR_STATES,
            MAX_ANIMATOR_PARAMS,
            MAX_ANIMATOR_TRANSITIONS,
        )
        .validate("rig")
        .unwrap();
        for (over, name) in [
            (
                machine(MAX_ANIMATOR_STATES + 1, 0, 0),
                "MAX_ANIMATOR_STATES",
            ),
            (
                machine(2, MAX_ANIMATOR_PARAMS + 1, 0),
                "MAX_ANIMATOR_PARAMS",
            ),
            (
                machine(2, 0, MAX_ANIMATOR_TRANSITIONS + 1),
                "MAX_ANIMATOR_TRANSITIONS",
            ),
        ] {
            let error = over.validate("rig").unwrap_err().to_string();
            assert!(error.contains(name), "{error}");
        }
    }

    #[test]
    fn clip_decode_refuses_malformed_or_unbounded_payloads() {
        for bytes in [
            &br#"{"format":"rot-clip","version":2,"duration":1.0,"tracks":[]}"#[..],
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[{"node":"A","property":"scale","interpolation":"linear","times":[0.0],"values":[[0.0,1.0,1.0]]}]}"#,
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[{"node":"A","property":"rotation","interpolation":"linear","times":[0.0,0.0],"values":[[0.0,0.0,0.0,1.0],[0.0,0.0,0.0,1.0]]}]}"#,
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[{"node":"A","property":"translation","interpolation":"cubic","times":[0.0],"values":[[0.0,0.0,0.0]]}]}"#,
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[{"node":"A","property":"translation","interpolation":"linear","times":[2.0],"values":[[0.0,0.0,0.0]]}]}"#,
        ] {
            assert!(Clip::decode(bytes).is_err());
        }
    }

    #[test]
    fn clip_decode_refusal_states_the_current_limits() {
        // One track more than the limit, each with one key.
        let tracks: Vec<String> = (0..=MAX_CLIP_TRACKS)
            .map(|index| {
                format!(
                    r#"{{"node":"N{index}","property":"translation","interpolation":"linear","times":[0.0],"values":[[0.0,0.0,0.0]]}}"#
                )
            })
            .collect();
        let bytes = format!(
            r#"{{"format":"rot-clip","version":1,"duration":1.0,"tracks":[{}]}}"#,
            tracks.join(",")
        );
        let error = Clip::decode(bytes.as_bytes()).unwrap_err().to_string();
        for limit in [MAX_CLIP_TRACKS, MAX_CLIP_KEYS] {
            assert!(error.contains(&limit.to_string()), "{limit}: {error}");
        }
        assert!(error.contains(&format!("{MAX_CLIP_SECONDS}")), "{error}");
    }

    #[test]
    fn state_machine_validation_and_blended_pose_sampling() {
        let sm = AnimatorStateMachine {
            groups: Vec::new(),
            layers: Vec::new(),
            entry_state: "Idle".into(),
            parameters: BTreeMap::from([
                ("speed".into(), AnimatorParam::Float { default: 0.0 }),
                ("jump".into(), AnimatorParam::Trigger {}),
            ]),
            states: vec![
                AnimatorState {
                    name: "Idle".into(),
                    clip: "clip_idle".into(),
                    blend: None,
                    events: Vec::new(),
                    looping: true,
                    speed: 1.0,
                    position: None,
                },
                AnimatorState {
                    name: "Run".into(),
                    clip: "clip_run".into(),
                    blend: None,
                    events: Vec::new(),
                    looping: true,
                    speed: 1.5,
                    position: None,
                },
            ],
            transitions: vec![
                AnimatorTransition {
                    from: Some("Idle".into()),
                    to: "Run".into(),
                    duration: 0.2,
                    has_exit_time: false,
                    exit_time: 1.0,
                    conditions: vec![AnimatorCondition::FloatGreater {
                        parameter: "speed".into(),
                        value: 0.5,
                    }],
                },
                AnimatorTransition {
                    from: None,
                    to: "Run".into(),
                    duration: 0.1,
                    has_exit_time: false,
                    exit_time: 1.0,
                    conditions: vec![AnimatorCondition::Triggered {
                        parameter: "jump".into(),
                    }],
                },
            ],
        };
        sm.validate("hero").unwrap();

        // Missing entry_state
        let mut bad = sm.clone();
        bad.entry_state = "Missing".into();
        assert!(bad.validate("hero").is_err());

        // Duplicate state
        let mut bad = sm.clone();
        bad.states.push(bad.states[0].clone());
        assert!(bad.validate("hero").is_err());

        // Mismatched condition param type
        let mut bad = sm.clone();
        bad.transitions[0].conditions = vec![AnimatorCondition::IsTrue {
            parameter: "speed".into(),
        }];
        assert!(bad.validate("hero").is_err());

        // Unconditional transition without exit time
        let mut bad = sm.clone();
        bad.transitions[0].conditions.clear();
        assert!(bad.validate("hero").is_err());

        // Self transition
        let mut bad = sm.clone();
        bad.transitions[0].to = "Idle".into();
        assert!(bad.validate("hero").is_err());

        // Pose blending: translation lerp, shortest-path rotation slerp (including antipodal quat),
        // and unanimated channel falling back toward authored rest pose.
        let clip_a = Clip::decode(
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
                {"node":"Rig/Arm","property":"translation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,0.0]]},
                {"node":"Rig/Arm","property":"rotation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,0.0,1.0]]}
            ]}"#,
        )
        .unwrap();
        let clip_b = Clip::decode(
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
                {"node":"Rig/Arm","property":"translation","interpolation":"step","times":[0.0],"values":[[4.0,0.0,0.0]]},
                {"node":"Rig/Arm","property":"rotation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,-0.70710677,-0.70710677]]}
            ]}"#,
        )
        .unwrap();
        let authored = [crate::Transform {
            translation: [10.0, 10.0, 10.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [2.0, 2.0, 2.0],
        }];
        let binding = AnimationBinding {
            clip: "clip_idle".into(),
            looping: true,
            targets: BTreeMap::from([("Rig/Arm".into(), "arm".into())]),
        };
        let indices = HashMap::from([("arm".into(), 0usize)]);
        let tracks_a = clip_a.resolve_indexed_tracks(&binding, &indices).unwrap();
        let tracks_b = clip_b.resolve_indexed_tracks(&binding, &indices).unwrap();
        let touched = [0usize];
        let obj_to_local = HashMap::from([(0usize, 0usize)]);
        let mut scratch = BlendedPoseScratch::default();
        let mut out = authored.to_vec();

        apply_blended_poses(
            &authored,
            &touched,
            &obj_to_local,
            Some(PoseSample {
                clip: &clip_a,
                tracks: &tracks_a,
                seconds: 0.0,
                looping: true,
            }),
            PoseSample {
                clip: &clip_b,
                tracks: &tracks_b,
                seconds: 0.0,
                looping: true,
            },
            0.5,
            &mut scratch,
            &mut out,
        )
        .unwrap();

        assert!((out[0].translation[0] - 2.0).abs() < 1e-5);
        assert!(
            (out[0].rotation[2] - std::f32::consts::FRAC_PI_4).abs() < 1e-4,
            "shortest-path slerp midpoint should be +45 deg Z, got {:?}",
            out[0].rotation
        );
        assert_eq!(out[0].scale, [2.0, 2.0, 2.0]);
    }

    /// P5B-234: a state's graph position is left out until it is set, so
    /// samples save the same bytes, and clearing it gives them back.
    #[test]
    fn state_position_is_left_out_until_set_and_round_trips() {
        use crate::component_scene::{Component, ComponentScene};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for name in [
            "examples/content/runner-wave/run-and-wave.scene.json",
            "examples/content/root-motion/directions.scene.json",
            "examples/rot-platformer/level-1.scene.json",
        ] {
            let original = std::fs::read(root.join(name)).unwrap();
            let mut scene = ComponentScene::read_json(&original[..]).unwrap();
            let save = |scene: &ComponentScene| {
                let mut bytes = Vec::new();
                scene.write_json(&mut bytes).unwrap();
                bytes
            };
            let unmoved = save(&scene);
            assert!(!String::from_utf8_lossy(&unmoved).contains("\"position\""));
            let machine = scene
                .objects
                .iter_mut()
                .flat_map(|object| &mut object.components)
                .find_map(|component| match &mut component.kind {
                    Component::Animator {
                        state_machine: Some(machine),
                        ..
                    } => Some(machine),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{name} has a state machine"));
            machine.states[0].position = Some([12.0, -40.5]);
            let moved = save(&scene);
            assert_ne!(moved, unmoved);
            // Read back from the file's bytes.
            scene = ComponentScene::read_json(&moved[..]).unwrap();
            assert_eq!(save(&scene), moved, "{name}");
            let machine = scene
                .objects
                .iter_mut()
                .flat_map(|object| &mut object.components)
                .find_map(|component| match &mut component.kind {
                    Component::Animator {
                        state_machine: Some(machine),
                        ..
                    } => Some(machine),
                    _ => None,
                })
                .unwrap();
            assert_eq!(machine.states[0].position, Some([12.0, -40.5]));
            machine.states[0].position = Some([f32::NAN, 0.0]);
            assert!(machine.validate("test").is_err());
            machine.states[0].position = None;
            assert_eq!(save(&scene), unmoved, "{name}");
        }
    }
}
