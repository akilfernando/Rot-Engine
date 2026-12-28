//! Timeline files: a sequence saved in the project, `Assets/<name>.timeline.json`,
//! that names slots in place of objects. A Timeline component plays one by
//! binding each slot to an object in its own scene, so one file serves several
//! scenes. [`resolve_timeline`] turns a component into the concrete
//! [`Timeline`] that Play, the stopped preview and shot inspection use.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::animation_clip::first_of_kind;
use crate::component_scene::ObjectNode;
use crate::timeline::{
    Timeline, TimelineActivation, TimelineAnimation, TimelineAudio, TimelineCameraCut,
    TimelineClip, TimelineEvent, TimelineScene, TimelineTrack, MAX_TIMELINE_DURATION,
    MAX_TIMELINE_TRACKS,
};
use crate::timeline_cues::{TimelineEffect, TimelineNested};
use crate::timeline_property::TimelinePropertyTrack;
use crate::SceneError;

#[path = "timeline_sequence_edit.rs"]
mod edit;
pub use edit::FileEditError;

/// The file name ending of a Timeline file in `Assets/`.
pub const TIMELINE_FILE_EXTENSION: &str = rot_assets::TIMELINE_FILE_EXTENSION;
/// The largest Timeline file read, in bytes.
pub const MAX_TIMELINE_FILE_BYTES: usize = rot_assets::MAX_TIMELINE_FILE_BYTES;
/// Most slots a Timeline file names, and most bindings a component holds.
pub const MAX_TIMELINE_SLOTS: usize = 64;
/// Longest slot name, in bytes.
pub const MAX_SLOT_NAME: usize = 64;

/// A Timeline's lists saved as a project file. Each object ID becomes a slot
/// name and each component ID the slot whose object carries it; property
/// tracks name their component's kind, such as `light`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TimelineSequence {
    /// Length in seconds.
    pub duration: f32,
    /// Keyed poses; `target` is a slot.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TimelineTrack>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<TimelineEvent>,
    /// `target` is a slot.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub activations: Vec<TimelineActivation>,
    /// `source` is a slot; its object's first Audio Source plays.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<TimelineAudio>,
    /// `camera` is a slot; its object's first Camera is cut to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub camera_cuts: Vec<TimelineCameraCut>,
    /// `animator` is a slot; its object's first Animator is started.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<TimelineAnimation>,
    /// `animator` is a slot; the clip plays on its object's first Animator.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<TimelineClip>,
    /// `target` is a slot and `component` a component kind.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub property_tracks: Vec<TimelinePropertyTrack>,
    /// Fades of the game picture; they name no slot.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fades: Vec<crate::timeline_cues::TimelineFade>,
    /// `system` is a slot; its object's first Particle System plays.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<crate::timeline_cues::TimelineEffect>,
    /// `timeline` is a slot; its object's first Timeline plays inside.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub timelines: Vec<crate::timeline_cues::TimelineNested>,
}

impl Default for TimelineSequence {
    fn default() -> Self {
        Self {
            duration: 5.0,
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
        }
    }
}

/// A Timeline ready to play, and one line for each thing it skipped.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTimeline {
    pub timeline: Timeline,
    pub warnings: Vec<String>,
}

/// Check a slot name: 1..=64 bytes without control characters.
pub fn validate_slot(slot: &str) -> Result<(), String> {
    if slot.trim().is_empty() || slot.len() > MAX_SLOT_NAME || slot.chars().any(char::is_control) {
        return Err(format!(
            "slot {slot:?} must be 1..={MAX_SLOT_NAME} bytes without control characters"
        ));
    }
    Ok(())
}

/// A slot name for an object called `object_name`: the name without control
/// characters, or "Object", numbered from 2 while `taken` holds it.
pub fn new_slot_name(object_name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base: String = object_name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned();
    if base.is_empty() {
        base = "Object".into();
    }
    while base.len() > MAX_SLOT_NAME - 4 {
        base.pop();
    }
    let mut name = base.clone();
    let mut number = 2;
    while taken(&name) {
        name = format!("{base} {number}");
        number += 1;
    }
    name
}

/// Validation of a file's lists: every slot exists, holds every kind and
/// never holds the Timeline; the slots themselves are checked apart.
struct AnySlot;

impl TimelineScene for AnySlot {
    fn object_exists(&self, _: &str) -> bool {
        true
    }
    fn holds_timeline(&self, _: &str) -> bool {
        false
    }
    fn is_audio_source(&self, _: &str) -> bool {
        true
    }
    fn is_camera(&self, _: &str) -> bool {
        true
    }
    fn animator_has_states(&self, _: &str) -> Option<bool> {
        Some(true)
    }
    fn is_particle_system(&self, _: &str) -> bool {
        true
    }
    fn is_timeline(&self, _: &str) -> bool {
        true
    }
}

fn kind_name(kind: &str) -> &str {
    match kind {
        "audio_source" => "Audio Source",
        "camera" => "Camera",
        "animator" => "Animator",
        "light" => "Light",
        "mesh_renderer" => "Mesh Renderer",
        "particle_system" => "Particle System",
        "timeline" => "Timeline",
        other => other,
    }
}

impl TimelineSequence {
    /// Read and check a Timeline file.
    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        if bytes.len() > MAX_TIMELINE_FILE_BYTES {
            return Err(SceneError::Invalid(format!(
                "Timeline file is larger than {MAX_TIMELINE_FILE_BYTES} bytes"
            )));
        }
        let sequence: Self = serde_json::from_slice(bytes).map_err(SceneError::Format)?;
        sequence.validate()?;
        Ok(sequence)
    }

    /// The file text: pretty JSON ending in a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("Timeline file serializes");
        text.push('\n');
        text
    }

    /// The lists as a Timeline whose object and component IDs are slots.
    fn as_slot_timeline(&self) -> Timeline {
        Timeline {
            duration: self.duration,
            tracks: self.tracks.clone(),
            events: self.events.clone(),
            activations: self.activations.clone(),
            audio: self.audio.clone(),
            camera_cuts: self.camera_cuts.clone(),
            animations: self.animations.clone(),
            clips: self.clips.clone(),
            property_tracks: self.property_tracks.clone(),
            fades: self.fades.clone(),
            effects: self.effects.clone(),
            timelines: self.timelines.clone(),
            ..Timeline::default()
        }
    }

    /// Check each field, naming the one that is wrong.
    pub fn validate(&self) -> Result<(), SceneError> {
        let invalid = |message: String| SceneError::Invalid(format!("Timeline file {message}"));
        if !(0.01..=MAX_TIMELINE_DURATION).contains(&self.duration) {
            return Err(invalid(format!(
                "duration must be finite in 0.01..={MAX_TIMELINE_DURATION}"
            )));
        }
        let mut lists = self.as_slot_timeline();
        lists.property_tracks.clear();
        lists.validate("file", &AnySlot)?;
        if self.property_tracks.len() > MAX_TIMELINE_TRACKS {
            return Err(invalid(format!(
                "has more than {MAX_TIMELINE_TRACKS} property tracks"
            )));
        }
        for (index, track) in self.property_tracks.iter().enumerate() {
            let number = index + 1;
            let field = crate::timeline_property::keyable(&track.component, &track.field).map_err(
                |reason| {
                    invalid(format!(
                        "property track {number} ({} {}) cannot be keyed: {reason}",
                        track.component, track.field
                    ))
                },
            )?;
            if !track.keys.iter().all(|key| key.value.fits(field.kind)) {
                return Err(invalid(format!(
                    "property track {number} keys must hold the kind of value {} {} stores",
                    track.component, track.field
                )));
            }
            if self.property_tracks[..index].iter().any(|earlier| {
                earlier.target == track.target
                    && earlier.component == track.component
                    && earlier.field == track.field
            }) {
                return Err(invalid(format!(
                    "has two property tracks for {} {} {}",
                    track.target, track.component, track.field
                )));
            }
            track.validate(self.duration, number).map_err(invalid)?;
        }
        let slots = self.slots();
        if slots.len() > MAX_TIMELINE_SLOTS {
            return Err(invalid(format!(
                "names more than {MAX_TIMELINE_SLOTS} slots"
            )));
        }
        for slot in slots {
            validate_slot(slot).map_err(invalid)?;
        }
        Ok(())
    }

    /// Every slot the file names, in name order.
    pub fn slots(&self) -> BTreeSet<&str> {
        self.tracks
            .iter()
            .map(|track| track.target.as_str())
            .chain(self.activations.iter().map(|range| range.target.as_str()))
            .chain(self.audio.iter().map(|cue| cue.source.as_str()))
            .chain(self.camera_cuts.iter().map(|cut| cut.camera.as_str()))
            .chain(self.animations.iter().map(|entry| entry.animator.as_str()))
            .chain(self.clips.iter().map(|clip| clip.animator.as_str()))
            .chain(self.effects.iter().map(|effect| effect.system.as_str()))
            .chain(self.timelines.iter().map(|entry| entry.timeline.as_str()))
            .chain(
                self.property_tracks
                    .iter()
                    .map(|track| track.target.as_str()),
            )
            .collect()
    }

    /// The slots whose object an activation switches.
    pub fn activation_slots(&self) -> BTreeSet<&str> {
        self.activations
            .iter()
            .map(|range| range.target.as_str())
            .collect()
    }

    /// A file holding a scene Timeline's lists, and the bindings that make
    /// it play the same there. Each object becomes a slot named after it;
    /// a component becomes the slot of the object that carries it, and a
    /// property track names its component's kind.
    pub fn from_timeline(
        timeline: &Timeline,
        objects: &[ObjectNode],
    ) -> (Self, BTreeMap<String, String>) {
        let by_id: HashMap<&str, &ObjectNode> = objects
            .iter()
            .map(|object| (object.id.as_str(), object))
            .collect();
        let carrier: HashMap<&str, &ObjectNode> = objects
            .iter()
            .flat_map(|object| {
                object
                    .components
                    .iter()
                    .map(move |component| (component.id.as_str(), object))
            })
            .collect();
        let mut bindings: BTreeMap<String, String> = BTreeMap::new();
        let mut slot_of: HashMap<String, String> = HashMap::new();
        let mut slot = |object: &ObjectNode| -> String {
            if let Some(slot) = slot_of.get(&object.id) {
                return slot.clone();
            }
            let name = new_slot_name(&object.name, |name| bindings.contains_key(name));
            bindings.insert(name.clone(), object.id.clone());
            slot_of.insert(object.id.clone(), name.clone());
            name
        };
        let mut sequence = Self {
            duration: timeline.duration,
            events: timeline.events.clone(),
            fades: timeline.fades.clone(),
            ..Self::default()
        };
        for track in &timeline.tracks {
            if let Some(object) = by_id.get(track.target.as_str()) {
                sequence.tracks.push(TimelineTrack {
                    target: slot(object),
                    keys: track.keys.clone(),
                });
            }
        }
        for range in &timeline.activations {
            if let Some(object) = by_id.get(range.target.as_str()) {
                sequence.activations.push(TimelineActivation {
                    target: slot(object),
                    ..range.clone()
                });
            }
        }
        for track in &timeline.property_tracks {
            let (Some(object), Some(component)) = (
                by_id.get(track.target.as_str()),
                carrier.get(track.component.as_str()).and_then(|object| {
                    object
                        .components
                        .iter()
                        .find(|component| component.id == track.component)
                }),
            ) else {
                continue;
            };
            sequence.property_tracks.push(TimelinePropertyTrack {
                target: slot(object),
                component: crate::timeline_property::component_type(&component.kind).to_owned(),
                field: track.field.clone(),
                keys: track.keys.clone(),
            });
        }
        for cue in &timeline.audio {
            if let Some(object) = carrier.get(cue.source.as_str()) {
                sequence.audio.push(TimelineAudio {
                    source: slot(object),
                    ..cue.clone()
                });
            }
        }
        for cut in &timeline.camera_cuts {
            if let Some(object) = carrier.get(cut.camera.as_str()) {
                sequence.camera_cuts.push(TimelineCameraCut {
                    camera: slot(object),
                    ..cut.clone()
                });
            }
        }
        for entry in &timeline.animations {
            if let Some(object) = carrier.get(entry.animator.as_str()) {
                sequence.animations.push(TimelineAnimation {
                    animator: slot(object),
                    ..entry.clone()
                });
            }
        }
        for clip in &timeline.clips {
            if let Some(object) = carrier.get(clip.animator.as_str()) {
                sequence.clips.push(TimelineClip {
                    animator: slot(object),
                    ..clip.clone()
                });
            }
        }
        for effect in &timeline.effects {
            if let Some(object) = carrier.get(effect.system.as_str()) {
                sequence.effects.push(TimelineEffect {
                    system: slot(object),
                    ..effect.clone()
                });
            }
        }
        for entry in &timeline.timelines {
            if let Some(object) = carrier.get(entry.timeline.as_str()) {
                sequence.timelines.push(TimelineNested {
                    timeline: slot(object),
                    ..entry.clone()
                });
            }
        }
        (sequence, bindings)
    }

    /// The Timeline that plays this file for `component`, a Timeline on
    /// the object `owner` among `objects`. Each slot becomes its bound
    /// object; a sound, camera or Animator entry the first such component
    /// there; a property track the first component of its kind. Entries of
    /// an unbound slot are dropped with one warning for the slot.
    pub fn resolve(
        &self,
        id: &str,
        component: &Timeline,
        objects: &[ObjectNode],
        owner: &str,
    ) -> ResolvedTimeline {
        self.resolve_traced(id, component, objects, owner).0
    }

    /// [`Self::resolve`], and for each entry it played, the index of the
    /// file entry it came from.
    fn resolve_traced(
        &self,
        id: &str,
        component: &Timeline,
        objects: &[ObjectNode],
        owner: &str,
    ) -> (ResolvedTimeline, edit::Trace) {
        let mut trace = edit::Trace::default();
        let by_id: HashMap<&str, &ObjectNode> = objects
            .iter()
            .map(|object| (object.id.as_str(), object))
            .collect();
        let slots = self.slots();
        let mut unbound: BTreeSet<&str> = BTreeSet::new();
        let mut lacking: BTreeSet<(&str, &str)> = BTreeSet::new();
        let mut warnings = Vec::new();
        let mut bound = |slot: &'_ str| -> Option<&ObjectNode> {
            let object = component
                .bindings
                .get(slot)
                .and_then(|object| by_id.get(object.as_str()).copied());
            if object.is_none() {
                if let Some(slot) = slots.get(slot) {
                    unbound.insert(slot);
                }
            }
            object
        };
        let holds_timeline = |target: &str| {
            let mut at = Some(owner);
            let mut steps = 0;
            while let Some(id) = at {
                if id == target {
                    return true;
                }
                steps += 1;
                if steps > objects.len() {
                    return false;
                }
                at = by_id.get(id).and_then(|object| object.parent.as_deref());
            }
            false
        };
        let mut timeline = Timeline {
            duration: self.duration,
            play_on_start: component.play_on_start,
            looping: component.looping,
            speed: component.speed,
            events: self.events.clone(),
            fades: self.fades.clone(),
            ..Timeline::default()
        };
        for (index, track) in self.tracks.iter().enumerate() {
            let Some(object) = bound(&track.target) else {
                continue;
            };
            if timeline.tracks.iter().any(|done| done.target == object.id) {
                warnings.push(format!(
                    "Timeline file {id}: slot {:?} moves {}, which another slot already moves; that track is skipped.",
                    track.target, object.name
                ));
                continue;
            }
            timeline.tracks.push(TimelineTrack {
                target: object.id.clone(),
                keys: track.keys.clone(),
            });
            trace.tracks.push(index);
        }
        let mut own_object: BTreeSet<&str> = BTreeSet::new();
        for (index, range) in self.activations.iter().enumerate() {
            let Some(object) = bound(&range.target) else {
                continue;
            };
            if holds_timeline(&object.id) {
                own_object.insert(range.target.as_str());
                continue;
            }
            timeline.activations.push(TimelineActivation {
                target: object.id.clone(),
                ..range.clone()
            });
            trace.activations.push(index);
        }
        for slot in own_object {
            warnings.push(format!(
                "Timeline file {id}: slot {slot:?} is bound to the Timeline's own object or a parent of it; its activations are skipped."
            ));
        }
        let mut first = |slot: &'_ str, kind: &'static str| {
            let object = bound(slot)?;
            match first_of_kind(&object.components, kind) {
                Some(found) => Some((object, found.id.clone())),
                None => {
                    lacking.insert((*slots.get(slot)?, kind));
                    None
                }
            }
        };
        for (index, cue) in self.audio.iter().enumerate() {
            if let Some((_, source)) = first(&cue.source, "audio_source") {
                timeline.audio.push(TimelineAudio {
                    source,
                    ..cue.clone()
                });
                trace.audio.push(index);
            }
        }
        for (index, cut) in self.camera_cuts.iter().enumerate() {
            if let Some((_, camera)) = first(&cut.camera, "camera") {
                timeline.camera_cuts.push(TimelineCameraCut {
                    camera,
                    ..cut.clone()
                });
                trace.camera_cuts.push(index);
            }
        }
        for (index, entry) in self.animations.iter().enumerate() {
            if let Some((_, animator)) = first(&entry.animator, "animator") {
                timeline.animations.push(TimelineAnimation {
                    animator,
                    ..entry.clone()
                });
                trace.animations.push(index);
            }
        }
        for (index, clip) in self.clips.iter().enumerate() {
            if let Some((_, animator)) = first(&clip.animator, "animator") {
                timeline.clips.push(TimelineClip {
                    animator,
                    ..clip.clone()
                });
                trace.clips.push(index);
            }
        }
        for (index, effect) in self.effects.iter().enumerate() {
            if let Some((_, system)) = first(&effect.system, "particle_system") {
                timeline.effects.push(TimelineEffect {
                    system,
                    ..effect.clone()
                });
                trace.effects.push(index);
            }
        }
        for (index, entry) in self.timelines.iter().enumerate() {
            if let Some((_, played)) = first(&entry.timeline, "timeline") {
                timeline.timelines.push(TimelineNested {
                    timeline: played,
                    ..entry.clone()
                });
                trace.timelines.push(index);
            }
        }
        for (index, track) in self.property_tracks.iter().enumerate() {
            let Some(object) = bound(&track.target) else {
                continue;
            };
            let Some(found) = first_of_kind(&object.components, &track.component) else {
                lacking.insert((track.target.as_str(), track.component.as_str()));
                continue;
            };
            if timeline
                .property_tracks
                .iter()
                .any(|done| done.component == found.id && done.field == track.field)
            {
                continue;
            }
            timeline.property_tracks.push(TimelinePropertyTrack {
                target: object.id.clone(),
                component: found.id.clone(),
                field: track.field.clone(),
                keys: track.keys.clone(),
            });
            trace.property_tracks.push(index);
        }
        for slot in &unbound {
            warnings.push(format!(
                "Timeline file {id}: slot {slot:?} is not bound to an object here; its entries are skipped."
            ));
        }
        for (slot, kind) in lacking {
            let object = component
                .bindings
                .get(slot)
                .and_then(|object| by_id.get(object.as_str()))
                .map_or(slot, |object| object.name.as_str());
            warnings.push(format!(
                "Timeline file {id}: slot {slot:?} is bound to {object}, which has no {}; those entries are skipped.",
                kind_name(kind)
            ));
        }
        (ResolvedTimeline { timeline, warnings }, trace)
    }
}

/// The Timeline a component plays: its own lists, or the Timeline file it
/// names bound to `objects`. `owner` is the ID of the object holding it. A
/// file missing from `sequences` plays nothing, with one warning.
pub fn resolve_timeline(
    component: &Timeline,
    sequences: &BTreeMap<String, TimelineSequence>,
    objects: &[ObjectNode],
    owner: &str,
) -> ResolvedTimeline {
    if component.sequence.is_empty() {
        return ResolvedTimeline {
            timeline: component.clone(),
            warnings: Vec::new(),
        };
    }
    match sequences.get(&component.sequence) {
        Some(sequence) => sequence.resolve(&component.sequence, component, objects, owner),
        None => {
            let name = objects
                .iter()
                .find(|object| object.id == owner)
                .map_or(owner, |object| object.name.as_str());
            ResolvedTimeline {
                timeline: Timeline {
                    sequence: String::new(),
                    bindings: BTreeMap::new(),
                    ..component.clone()
                },
                warnings: vec![format!(
                    "The Timeline on {name} plays Timeline file {}, which is missing; nothing plays.",
                    component.sequence
                )],
            }
        }
    }
}

/// The length [`resolve_timeline`] gives a component, without binding it.
pub fn played_duration(
    component: &Timeline,
    sequences: &BTreeMap<String, TimelineSequence>,
) -> f32 {
    if component.sequence.is_empty() {
        return component.duration;
    }
    sequences
        .get(&component.sequence)
        .map_or(component.duration, |sequence| sequence.duration)
}

/// The Timeline file IDs that Timelines in `objects` name.
pub fn sequence_ids(objects: &[ObjectNode]) -> BTreeSet<&str> {
    objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            crate::component_scene::Component::Timeline(timeline)
                if !timeline.sequence.is_empty() =>
            {
                Some(timeline.sequence.as_str())
            }
            _ => None,
        })
        .collect()
}

/// The animation clip IDs a Timeline plays: its own clips', or those of
/// the Timeline file it names when `sequences` holds it.
pub fn timeline_clip_ids<'a>(
    component: &'a Timeline,
    sequences: &'a BTreeMap<String, TimelineSequence>,
) -> impl Iterator<Item = &'a str> {
    let clips = if component.sequence.is_empty() {
        component.clips.as_slice()
    } else {
        sequences
            .get(&component.sequence)
            .map_or(&[][..], |sequence| sequence.clips.as_slice())
    };
    clips.iter().map(|clip| clip.clip.as_str())
}

/// For each Animator component ID, the clip IDs the Timelines in `objects`
/// play on it, with Timeline files bound to their objects.
pub fn clips_by_animator(
    objects: &[ObjectNode],
    sequences: &BTreeMap<String, TimelineSequence>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for object in objects {
        for component in &object.components {
            let crate::component_scene::Component::Timeline(timeline) = &component.kind else {
                continue;
            };
            if timeline.clips.is_empty()
                && sequences
                    .get(&timeline.sequence)
                    .is_none_or(|sequence| sequence.clips.is_empty())
            {
                continue;
            }
            let resolved = resolve_timeline(timeline, sequences, objects, &object.id).timeline;
            for clip in resolved.clips {
                found.entry(clip.animator).or_default().insert(clip.clip);
            }
        }
    }
    found
}

/// Whether binding `slot` to `object` is allowed for a Timeline on `owner`:
/// a slot an activation switches cannot hold the Timeline's own object or a
/// parent of it.
pub fn check_binding(
    sequence: &TimelineSequence,
    slot: &str,
    object: &str,
    objects: &[ObjectNode],
    owner: &str,
) -> Result<(), String> {
    validate_slot(slot)?;
    if !sequence.activation_slots().contains(slot) {
        return Ok(());
    }
    let mut at = Some(owner);
    let mut steps = 0;
    while let Some(id) = at {
        if id == object {
            return Err(format!(
                "Slot {slot:?} switches its object on and off, so it cannot be the Timeline's own object or a parent of it."
            ));
        }
        steps += 1;
        if steps > objects.len() {
            break;
        }
        at = objects
            .iter()
            .find(|node| node.id == id)
            .and_then(|node| node.parent.as_deref());
    }
    Ok(())
}

#[cfg(test)]
#[path = "timeline_sequence_tests.rs"]
mod tests;
