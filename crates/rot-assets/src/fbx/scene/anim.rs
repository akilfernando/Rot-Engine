//! FBX animation stacks to clips of node tracks in Rot's axes.
//!
//! Each `AnimationStack` becomes one clip over the stack's time span. Its
//! layer's `AnimationCurveNode`s drive a model's `Lcl Translation`,
//! `Lcl Rotation` or `Lcl Scaling`, one `AnimationCurve` per axis. The
//! curves are sampled together at the union of their key times, and each
//! sample goes through the model's full local transform (pivots, offsets,
//! pre- and post-rotation, rotation order) and the same conversion into
//! Rot's axes as its node, so a key lands exactly where the static import
//! puts that pose.
use super::{decompose, object_id, object_name, quoted, Model, NodeFrame, Props, Reader};
use crate::fbx::container::{Document, Node, Property};
use crate::glb::{
    MAX_CLIP_KEYS, MAX_CLIP_SECONDS, MAX_CLIP_TRACKS, MAX_MODEL_CLIPS, MAX_TRACK_KEYS,
};
use crate::{error, AssetError};
use glam::{DQuat, DVec3};
use std::collections::BTreeMap;

/// FBX key times count 46,186,158,000 ticks per second.
const TICKS_PER_SECOND: f64 = 46_186_158_000.;
/// Sample times closer than this are one key (f32 seconds resolve about
/// 6e-5 s at the 600 s clip limit).
const MERGE_SECONDS: f64 = 1e-4;
/// A jump between constant keys becomes a ramp this long.
const HOLD_SECONDS: f64 = 1e-3;
/// How far, in radians, a turn between two keys more than a frame apart
/// may leave the Euler curves before keys are added at the frame rate.
const ROTATION_TOLERANCE: f64 = 1e-3;
/// Rot's limits on animated node values, as for GLB clips.
const MAX_TRANSLATION: f64 = 10_000.;
const SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.001..=1000.;

/// Interpolation bits of `KeyAttrFlags`.
const CONSTANT: i32 = 0x2;
const LINEAR: i32 = 0x4;
const CUBIC: i32 = 0x8;
/// With constant interpolation: hold the next key's value.
const CONSTANT_NEXT: i32 = 0x100;
/// Cubic settings this reader does not evaluate: TCB tangents, tangent
/// weights and velocities.
const UNREAD_TANGENTS: i32 = 0x200 | 0x0300_0000 | 0x3000_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::fbx) enum TrackProperty {
    Translation,
    Rotation,
    Scale,
}

/// Keys for one node property: XYZ for translation and scale, XYZW for
/// rotation.
pub(in crate::fbx) struct SceneTrack {
    pub node: usize,
    pub property: TrackProperty,
    pub step: bool,
    pub times: Vec<f32>,
    pub values: Vec<Vec<f32>>,
}

pub(in crate::fbx) struct SceneClip {
    pub name: String,
    pub tracks: Vec<SceneTrack>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Segment {
    Constant {
        next: bool,
    },
    Linear,
    /// Slopes in value per second leaving this key and arriving at the next.
    Cubic {
        right: f64,
        next_left: f64,
    },
}

/// One axis curve: key times in ticks as read and in seconds from the
/// clip's start.
struct Curve {
    ticks: Vec<i64>,
    times: Vec<f64>,
    values: Vec<f64>,
    /// The interpolation from each key to the next.
    segments: Vec<Segment>,
}

impl Curve {
    fn sample(&self, time: f64) -> f64 {
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            return self.values[0];
        }
        if time >= self.times[last] {
            return self.values[last];
        }
        let i = self.times.partition_point(|&key| key <= time) - 1;
        let (t0, t1) = (self.times[i], self.times[i + 1]);
        let (v0, v1) = (self.values[i], self.values[i + 1]);
        let span = t1 - t0;
        let s = (time - t0) / span;
        match self.segments[i] {
            Segment::Constant { next: false } => v0,
            Segment::Constant { next: true } => v1,
            Segment::Linear => v0 + (v1 - v0) * s,
            Segment::Cubic { right, next_left } => {
                // Cubic Hermite with the key slopes scaled to the segment.
                let (s2, s3) = (s * s, s * s * s);
                (2. * s3 - 3. * s2 + 1.) * v0
                    + (s3 - 2. * s2 + s) * right * span
                    + (-2. * s3 + 3. * s2) * v1
                    + (s3 - s2) * next_left * span
            }
        }
    }
}

/// Curves of one model: `[property][axis]`.
type ModelCurves = [[Option<Curve>; 3]; 3];

/// What a clip reports once, whatever the number of curves involved.
#[derive(Default)]
struct ClipNotes {
    warnings: Vec<String>,
    resampled: bool,
    tangents_ignored: bool,
    rotation_keys_added: bool,
    /// A jump between constant keys in a track that also interpolates
    /// became a short ramp.
    stepped_in_linear: bool,
}

fn int64s(node: &Node, name: &str) -> Option<Vec<i64>> {
    match node.child(name)?.property(0)? {
        Property::I64s(values) => Some(values.clone()),
        _ => None,
    }
}

fn floats(node: &Node, name: &str) -> Option<Vec<f64>> {
    match node.child(name)?.property(0)? {
        Property::F32s(values) => Some(values.iter().map(|&v| f64::from(v)).collect()),
        Property::F64s(values) => Some(values.clone()),
        _ => None,
    }
}

fn int32s<'a>(node: &'a Node, name: &str) -> Option<&'a [i32]> {
    match node.child(name)?.property(0)? {
        Property::I32s(values) => Some(values),
        _ => None,
    }
}

/// The file's frame rate: Blender writes `CustomFrameRate` for every
/// mode; other tools name a standard rate by `TimeMode`.
fn frame_rate(document: &Document) -> f64 {
    let props = Props {
        own: document
            .node("GlobalSettings")
            .and_then(|node| node.child("Properties70")),
        template: None,
    };
    let custom = props.number("CustomFrameRate", -1.);
    if custom.is_finite() && (1.0..=1000.).contains(&custom) {
        return custom;
    }
    match props.int("TimeMode", 0) {
        1 => 120.,
        2 => 100.,
        3 => 60.,
        4 => 50.,
        5 => 48.,
        6 | 7 => 30.,
        8 | 9 => 29.97,
        10 => 25.,
        11 => 24.,
        12 => 1000.,
        13 => 23.976,
        15 => 96.,
        16 => 72.,
        17 => 59.94,
        18 => 119.88,
        _ => 30.,
    }
}

fn ticks(props: &Props<'_>, name: &str) -> Option<i64> {
    let value = props.find(name)?.property(4)?;
    value.as_i64().or_else(|| value.as_f64().map(|v| v as i64))
}

fn seconds(ticks: i64, start: i64) -> f64 {
    (i128::from(ticks) - i128::from(start)) as f64 / TICKS_PER_SECOND
}

const PROPERTY_NAMES: [(&[u8], TrackProperty); 3] = [
    (b"Lcl Translation", TrackProperty::Translation),
    (b"Lcl Rotation", TrackProperty::Rotation),
    (b"Lcl Scaling", TrackProperty::Scale),
];

fn property_label(property: TrackProperty) -> &'static str {
    match property {
        TrackProperty::Translation => "translation",
        TrackProperty::Rotation => "rotation",
        TrackProperty::Scale => "scale",
    }
}

impl Reader<'_> {
    /// Every animation stack as a clip, in file order.
    pub(super) fn clips(
        &mut self,
        document: &Document,
        model: &Model,
    ) -> Result<Vec<SceneClip>, AssetError> {
        let stacks: Vec<&Node> = document
            .node("Objects")
            .into_iter()
            .flat_map(|objects| objects.children_named("AnimationStack"))
            .collect();
        if stacks.len() > MAX_MODEL_CLIPS {
            return Err(error(format!(
                "FBX file has {} animation stacks; Rot holds at most {MAX_MODEL_CLIPS} clips",
                stacks.len()
            )));
        }
        let rate = frame_rate(document);
        let mut clips = Vec::new();
        for stack in stacks {
            if let Some(clip) = self.clip(stack, rate, model)? {
                clips.push(clip);
            }
        }
        Ok(clips)
    }

    fn clip(
        &mut self,
        stack: &Node,
        rate: f64,
        model: &Model,
    ) -> Result<Option<SceneClip>, AssetError> {
        let name = object_name(stack);
        let clip = quoted(&name);
        let mut notes = ClipNotes::default();
        let result = self.clip_tracks(stack, rate, model, &clip, &mut notes);
        for warning in std::mem::take(&mut notes.warnings) {
            self.warnings.add(warning);
        }
        let Some(tracks) = result? else {
            return Ok(None);
        };
        let rate_label = format!("{rate:.3}");
        let rate_label = rate_label.trim_end_matches('0').trim_end_matches('.');
        if notes.resampled {
            self.warnings.add(format!(
                "Animation {clip}: curved keys resampled at {rate_label} fps. Check the motion: \
                 curve shapes are verified only for linear keys."
            ));
        }
        if notes.tangents_ignored {
            self.warnings.add(format!(
                "Animation {clip}: tangent weights and TCB settings ignored."
            ));
        }
        if notes.stepped_in_linear {
            self.warnings.add(format!(
                "Animation {clip}: stepped keys in a linear track become 1 ms ramps."
            ));
        }
        if notes.rotation_keys_added {
            self.warnings.add(format!(
                "Animation {clip}: rotation keys added at {rate_label} fps to follow its \
                 Euler curves."
            ));
        }
        Ok(Some(SceneClip { name, tracks }))
    }

    /// The first layer's curves on model transforms, by model.
    fn layer_curves(
        &self,
        stack: &Node,
        clip: &str,
        notes: &mut ClipNotes,
    ) -> Result<Option<BTreeMap<i64, ModelCurves>>, AssetError> {
        let Some(stack_id) = object_id(stack) else {
            return Ok(None);
        };
        let layers: Vec<&Node> = self
            .connected(stack_id, "AnimationLayer")
            .filter(|(_, property)| property.is_none())
            .map(|(node, _)| node)
            .collect();
        let Some(&layer) = layers.first() else {
            notes.warnings.push(format!(
                "Animation {clip} has no layers; the clip is skipped."
            ));
            return Ok(None);
        };
        if layers.len() > 1 {
            let skipped: Vec<String> = layers[1..]
                .iter()
                .take(3)
                .map(|node| quoted(&object_name(node)))
                .collect();
            notes.warnings.push(format!(
                "Animation {clip}: blended layers {} skipped; only the first layer imports.",
                skipped.join(", ")
            ));
        }
        let curve_nodes: Vec<&Node> = object_id(layer)
            .map(|id| {
                self.connected(id, "AnimationCurveNode")
                    .filter(|(_, property)| property.is_none())
                    .map(|(node, _)| node)
                    .collect()
            })
            .unwrap_or_default();
        let mut models: BTreeMap<i64, ModelCurves> = BTreeMap::new();
        for curve_node in curve_nodes {
            let Some(id) = object_id(curve_node) else {
                continue;
            };
            let links = self
                .parents
                .get(&id)
                .into_iter()
                .flatten()
                .filter_map(|&(parent, property)| Some((parent, property?)));
            for (owner, property) in links {
                let known = PROPERTY_NAMES
                    .iter()
                    .find(|(name, _)| *name == property)
                    .map(|&(_, kind)| kind);
                let (Some(kind), Some(frame)) = (known, self.frames.get(&owner)) else {
                    let owner_name = self
                        .objects
                        .get(&owner)
                        .map(|node| object_name(node))
                        .unwrap_or_default();
                    notes.warnings.push(format!(
                        "Animation {clip}: curves on {} of {} skipped; only model \
                         translation, rotation and scale import.",
                        quoted(&String::from_utf8_lossy(property)),
                        quoted(&owner_name)
                    ));
                    continue;
                };
                let slot = &mut models.entry(owner).or_default()[kind as usize];
                if slot.iter().any(Option::is_some) {
                    notes.warnings.push(format!(
                        "Animation {clip}: a second {} curve set on {} skipped.",
                        property_label(kind),
                        quoted(&frame.name)
                    ));
                    continue;
                }
                for (curve, axis) in self.connected(id, "AnimationCurve") {
                    let axis = match axis {
                        Some(b"d|X") => 0,
                        Some(b"d|Y") => 1,
                        Some(b"d|Z") => 2,
                        _ => continue,
                    };
                    if slot[axis].is_none() {
                        let what = format!(
                            "the {} curve on {}",
                            property_label(kind),
                            quoted(&frame.name)
                        );
                        slot[axis] = read_curve(curve, &what, notes)
                            .map_err(|reason| error(format!("FBX animation {clip}: {reason}")))?;
                    }
                }
            }
        }
        Ok(Some(models))
    }

    fn clip_tracks(
        &self,
        stack: &Node,
        rate: f64,
        model: &Model,
        clip: &str,
        notes: &mut ClipNotes,
    ) -> Result<Option<Vec<SceneTrack>>, AssetError> {
        let named = |what: String| error(format!("FBX animation {clip}: {what}"));
        let Some(mut models) = self.layer_curves(stack, clip, notes)? else {
            return Ok(None);
        };
        // The stack's span, or the keys' when the stack names none.
        let props = self.props(stack, b"AnimationStack");
        let span = [
            ("LocalStart", "LocalStop"),
            ("ReferenceStart", "ReferenceStop"),
        ]
        .iter()
        .find_map(|(start, stop)| {
            let (start, stop) = (ticks(&props, start)?, ticks(&props, stop)?);
            (stop > start).then_some((start, stop))
        });
        let keys = || {
            models
                .values()
                .flatten()
                .flatten()
                .flatten()
                .flat_map(|curve| [curve.ticks[0], curve.ticks[curve.ticks.len() - 1]])
        };
        let span = span.or_else(|| {
            let (start, stop) = (keys().min()?, keys().max()?);
            (stop > start).then_some((start, stop))
        });
        let span = span.filter(|&(start, stop)| seconds(stop, start) >= MERGE_SECONDS);
        let Some((start, stop)) = span else {
            notes.warnings.push(format!(
                "Animation {clip} has no length; the clip is skipped."
            ));
            return Ok(None);
        };
        let duration = seconds(stop, start);
        if duration > f64::from(MAX_CLIP_SECONDS) {
            return Err(named(format!(
                "lasts {duration:.1} s; Rot holds clips up to {MAX_CLIP_SECONDS} s"
            )));
        }
        for curve in models.values_mut().flatten().flatten().flatten() {
            curve.times = curve.ticks.iter().map(|&t| seconds(t, start)).collect();
        }
        // Limits are checked as tracks are made, so a clip beyond them stops
        // before it allocates more than one node's tracks past them.
        let mut tracks = Vec::new();
        let mut keys = 0_usize;
        for (owner, curves) in &models {
            if curves.iter().flatten().all(Option::is_none) {
                continue;
            }
            let frame = &self.frames[owner];
            for track in node_tracks(frame, curves, duration, rate, clip, notes)? {
                keys += track.times.len();
                tracks.push(track);
            }
            if tracks.len() > MAX_CLIP_TRACKS {
                return Err(named(format!(
                    "has more than {MAX_CLIP_TRACKS} tracks, the most Rot holds per clip"
                )));
            }
            if keys > MAX_CLIP_KEYS {
                return Err(named(format!(
                    "has more than {MAX_CLIP_KEYS} keys, the most Rot holds per clip"
                )));
            }
        }
        if tracks.is_empty() {
            notes.warnings.push(format!(
                "Animation {clip} has no transform curves; the clip is skipped."
            ));
            return Ok(None);
        }
        tracks.sort_by_key(|track| (track.node, track.property));
        check_inherited_scale(&tracks, model, &self.frames, clip)?;
        Ok(Some(tracks))
    }
}

/// One curve's keys and interpolation. A curve with no keys is no curve:
/// its axis keeps the model's rest value.
fn read_curve(node: &Node, what: &str, notes: &mut ClipNotes) -> Result<Option<Curve>, String> {
    let times = int64s(node, "KeyTime").unwrap_or_default();
    let values = floats(node, "KeyValueFloat").unwrap_or_default();
    if times.len() != values.len() {
        return Err(format!(
            "{what} has {} key times and {} values",
            times.len(),
            values.len()
        ));
    }
    if times.is_empty() {
        return Ok(None);
    }
    if times.len() > MAX_TRACK_KEYS {
        return Err(format!(
            "{what} has {} keys; Rot holds at most {MAX_TRACK_KEYS} per track",
            times.len()
        ));
    }
    if times.windows(2).any(|pair| pair[1] <= pair[0]) {
        return Err(format!("{what} has key times that do not increase"));
    }
    if !values.iter().all(|v| v.is_finite()) {
        return Err(format!("{what} has a non-finite key value"));
    }
    let flags = int32s(node, "KeyAttrFlags").unwrap_or_default();
    let counts = int32s(node, "KeyAttrRefCount").unwrap_or_default();
    let data = floats(node, "KeyAttrDataFloat").unwrap_or_default();
    if flags.is_empty() || flags.len() != counts.len() || data.len() < 4 * flags.len() {
        return Err(format!("{what} has malformed key attributes"));
    }
    let mut segments = Vec::with_capacity(times.len());
    for (index, (&flag, &count)) in flags.iter().zip(counts).enumerate() {
        let count = usize::try_from(count).unwrap_or(usize::MAX);
        if count > times.len() - segments.len() {
            return Err(format!(
                "{what} has key attributes for more keys than it has"
            ));
        }
        let segment = match flag & (CONSTANT | LINEAR | CUBIC) {
            CONSTANT => Segment::Constant {
                next: flag & CONSTANT_NEXT != 0,
            },
            LINEAR => Segment::Linear,
            CUBIC => {
                if flag & UNREAD_TANGENTS != 0 {
                    notes.tangents_ignored = true;
                }
                let (right, next_left) = (data[4 * index], data[4 * index + 1]);
                if !(right.is_finite() && next_left.is_finite()) {
                    return Err(format!("{what} has a non-finite tangent"));
                }
                Segment::Cubic { right, next_left }
            }
            _ => {
                return Err(format!(
                    "{what} uses key interpolation {flag:#x}, which Rot does not read"
                ))
            }
        };
        segments.extend(std::iter::repeat_n(segment, count));
    }
    if segments.len() != times.len() {
        return Err(format!(
            "{what} has key attributes for fewer keys than it has"
        ));
    }
    Ok(Some(Curve {
        ticks: times,
        times: Vec::new(),
        values,
        segments,
    }))
}

/// Sample times for one model in `0..=duration`: every key, the clip's
/// ends, frame-rate samples inside curved segments and, unless the track
/// steps, the edges of jumps between constant keys.
fn sample_times(
    curves: &ModelCurves,
    duration: f64,
    rate: f64,
    step: bool,
    notes: &mut ClipNotes,
    what: &dyn Fn(String) -> AssetError,
) -> Result<Vec<f64>, AssetError> {
    let mut times = vec![0., duration];
    let push = |times: &mut Vec<f64>, time: f64| -> Result<(), AssetError> {
        if time > 0. && time < duration {
            if times.len() >= 4 * MAX_TRACK_KEYS {
                return Err(what(format!(
                    "needs more than {MAX_TRACK_KEYS} keys on one track"
                )));
            }
            times.push(time);
        }
        Ok(())
    };
    for curve in curves.iter().flatten().flatten() {
        for (i, &time) in curve.times.iter().enumerate() {
            push(&mut times, time)?;
            let Some(&next) = curve.times.get(i + 1) else {
                continue;
            };
            if next <= 0. || time >= duration {
                continue;
            }
            match curve.segments[i] {
                Segment::Linear => {}
                Segment::Constant { next: to_next } => {
                    let jumps = !step && curve.values[i] != curve.values[i + 1];
                    notes.stepped_in_linear |= jumps;
                    if jumps && next - time > 2. * HOLD_SECONDS {
                        let edge = if to_next {
                            time + HOLD_SECONDS
                        } else {
                            next - HOLD_SECONDS
                        };
                        push(&mut times, edge)?;
                    }
                }
                Segment::Cubic { .. } => {
                    notes.resampled = true;
                    frames_between(&mut times, time, next.min(duration), rate, &push)?;
                }
            }
        }
    }
    Ok(merge(times, duration))
}

/// Adds one sample time, or fails when a track would need too many.
type PushTime<'a> = dyn Fn(&mut Vec<f64>, f64) -> Result<(), AssetError> + 'a;

/// Frame-rate samples strictly between two times.
fn frames_between(
    times: &mut Vec<f64>,
    from: f64,
    to: f64,
    rate: f64,
    push: &PushTime<'_>,
) -> Result<(), AssetError> {
    let first = (from.max(0.) * rate).floor() as i64 + 1;
    let mut frame = first;
    loop {
        let time = frame as f64 / rate;
        if time >= to {
            return Ok(());
        }
        push(times, time)?;
        frame += 1;
    }
}

/// Sorted times with near neighbours merged; the clip's end stays exact.
fn merge(mut times: Vec<f64>, duration: f64) -> Vec<f64> {
    times.sort_by(f64::total_cmp);
    let mut merged: Vec<f64> = Vec::with_capacity(times.len());
    for time in times {
        match merged.last_mut() {
            Some(last) if time - *last < MERGE_SECONDS => {
                if time == duration {
                    *last = duration;
                }
            }
            _ => merged.push(time),
        }
    }
    merged
}

/// The model's converted translation, rotation and scale at a time.
fn pose(
    frame: &NodeFrame,
    curves: &ModelCurves,
    time: f64,
    what: &dyn Fn(String) -> AssetError,
) -> Result<(DVec3, DQuat, DVec3), AssetError> {
    let mut lcl = frame.transform.lcl;
    for (property, axes) in curves.iter().enumerate() {
        for (axis, curve) in axes.iter().enumerate() {
            if let Some(curve) = curve {
                lcl[property][axis] = curve.sample(time);
            }
        }
    }
    let local = frame
        .transform
        .matrix(lcl, &frame.name)
        .map_err(|e| what(format!("at {time:.3} s: {e}")))?;
    decompose(frame.left * local * frame.right, &frame.name)
        .map_err(|e| what(format!("at {time:.3} s: {e}")))
}

fn node_tracks(
    frame: &NodeFrame,
    curves: &ModelCurves,
    duration: f64,
    rate: f64,
    clip: &str,
    notes: &mut ClipNotes,
) -> Result<Vec<SceneTrack>, AssetError> {
    let what = |reason: String| {
        error(format!(
            "FBX animation {clip} on {}: {reason}",
            quoted(&frame.name)
        ))
    };
    let animated = curves
        .each_ref()
        .map(|axes| axes.iter().any(Option::is_some));
    let step = curves.iter().flatten().flatten().all(|curve| {
        curve
            .segments
            .iter()
            .all(|s| *s == Segment::Constant { next: false })
    });
    let mut times = sample_times(curves, duration, rate, step, notes, &what)?;
    if animated[TrackProperty::Rotation as usize] && !step {
        times = follow_euler_turns(frame, curves, times, rate, notes, &what)?;
    }
    if times.len() > MAX_TRACK_KEYS {
        return Err(what(format!(
            "needs {} keys on one track; Rot holds at most {MAX_TRACK_KEYS}",
            times.len()
        )));
    }
    let mut poses = Vec::with_capacity(times.len());
    for &time in &times {
        let (t, mut r, s) = pose(frame, curves, time, &what)?;
        if let Some((_, previous, _)) = poses.last() {
            if r.dot(*previous) < 0. {
                r = -r;
            }
        }
        if t.abs().max_element() > MAX_TRANSLATION
            || !s.to_array().iter().all(|v| SCALE_RANGE.contains(v))
        {
            return Err(what(format!(
                "at {time:.3} s the pose needs translation within ±10000 m and scale \
                 within 0.001..1000"
            )));
        }
        poses.push((t, r, s));
    }
    let seconds: Vec<f32> = times.iter().map(|&t| t as f32).collect();
    if seconds.windows(2).any(|pair| pair[1] <= pair[0]) {
        return Err(what("has keys too close together to store".into()));
    }
    let mut tracks = Vec::new();
    for property in [
        TrackProperty::Translation,
        TrackProperty::Rotation,
        TrackProperty::Scale,
    ] {
        let values: Vec<Vec<f32>> = poses
            .iter()
            .map(|(t, r, s)| match property {
                TrackProperty::Translation => t.as_vec3().to_array().to_vec(),
                TrackProperty::Rotation => r.as_quat().to_array().to_vec(),
                TrackProperty::Scale => s.as_vec3().to_array().to_vec(),
            })
            .collect();
        // A property with no curves still moves when a pivot couples it to
        // one that has them.
        let varies = values.iter().any(|value| {
            value
                .iter()
                .zip(&values[0])
                .any(|(a, b)| (a - b).abs() > 1e-6)
        });
        if !animated[property as usize] && !varies {
            continue;
        }
        tracks.push(SceneTrack {
            node: frame.index,
            property,
            step,
            times: seconds.clone(),
            values,
        });
    }
    Ok(tracks)
}

/// Between two keys a turn is stored as a quaternion arc, while the FBX
/// curves interpolate each Euler angle. Where the two part by more than
/// the tolerance over a segment longer than a frame, add frame-rate keys,
/// as Unity's curve resampling does.
fn follow_euler_turns(
    frame: &NodeFrame,
    curves: &ModelCurves,
    times: Vec<f64>,
    rate: f64,
    notes: &mut ClipNotes,
    what: &dyn Fn(String) -> AssetError,
) -> Result<Vec<f64>, AssetError> {
    let push = |times: &mut Vec<f64>, time: f64| -> Result<(), AssetError> {
        if times.len() >= 4 * MAX_TRACK_KEYS {
            return Err(what(format!(
                "needs more than {MAX_TRACK_KEYS} keys on one track"
            )));
        }
        times.push(time);
        Ok(())
    };
    let mut added = Vec::new();
    let mut previous: Option<(f64, DQuat)> = None;
    for &time in &times {
        let (_, rotation, _) = pose(frame, curves, time, what)?;
        if let Some((before, from)) = previous {
            if time - before > 1. / rate + MERGE_SECONDS {
                let middle = 0.5 * (before + time);
                let (_, euler, _) = pose(frame, curves, middle, what)?;
                let to = if rotation.dot(from) < 0. {
                    -rotation
                } else {
                    rotation
                };
                let arc = from.slerp(to, 0.5);
                if arc.angle_between(euler) > ROTATION_TOLERANCE {
                    notes.rotation_keys_added = true;
                    frames_between(&mut added, before, time, rate, &push)?;
                }
            }
        }
        previous = Some((time, rotation));
    }
    let Some(&duration) = times.last().filter(|_| !added.is_empty()) else {
        return Ok(times);
    };
    let mut all = times;
    all.extend(added);
    Ok(merge(all, duration))
}

/// Rot composes scale as glTF does (inherit type RSrs). A child that
/// inherits scale differently matches only while the animated scale stays
/// as the static import checked it: uniform above RrSs children, one
/// above Rrs children.
fn check_inherited_scale(
    tracks: &[SceneTrack],
    model: &Model,
    frames: &BTreeMap<i64, NodeFrame>,
    clip: &str,
) -> Result<(), AssetError> {
    let inherit: BTreeMap<usize, (i64, &str)> = frames
        .values()
        .map(|frame| (frame.index, (frame.inherit, frame.name.as_str())))
        .collect();
    for track in tracks
        .iter()
        .filter(|track| track.property == TrackProperty::Scale)
    {
        let uniform = track.values.iter().all(|v| {
            let mean = (v[0] + v[1] + v[2]) / 3.;
            v.iter().all(|c| (c - mean).abs() <= 1e-5 * mean.abs())
        });
        let unit = track
            .values
            .iter()
            .all(|v| v.iter().all(|c| (c - 1.).abs() <= 1e-6));
        let mut stack: Vec<(usize, bool)> = model.nodes[track.node]
            .children
            .iter()
            .map(|&child| (child, true))
            .collect();
        while let Some((node, direct)) = stack.pop() {
            let (kind, name) = inherit.get(&node).copied().unwrap_or((1, ""));
            let breaks = match kind {
                0 => !uniform,
                2 => direct && !unit,
                _ => false,
            };
            if breaks {
                return Err(error(format!(
                    "FBX animation {clip}: {} inherits scale in a way Rot cannot hold \
                     while its parent's scale is animated",
                    quoted(name)
                )));
            }
            stack.extend(model.nodes[node].children.iter().map(|&c| (c, false)));
        }
    }
    Ok(())
}
