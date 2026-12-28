//! A change made to the Timeline a file resolves to, written back to the
//! file: each object becomes its slot again and each component its kind.
//! Entries the scene did not play, such as those of an unbound slot, stay
//! in the file exactly as they were.
use std::collections::HashMap;

use super::{kind_name, new_slot_name, TimelineSequence};
use crate::animation_clip::first_of_kind;
use crate::component_scene::{ComponentInstance, ObjectNode};
use crate::timeline::{
    Timeline, TimelineActivation, TimelineAnimation, TimelineAudio, TimelineCameraCut,
    TimelineClip, TimelineTrack,
};
use crate::timeline_property::{component_type, TimelinePropertyTrack};

/// For each list of a resolved Timeline, the index of the file entry each
/// of its entries came from, in order.
#[derive(Clone, Debug, Default)]
pub(super) struct Trace {
    pub tracks: Vec<usize>,
    pub activations: Vec<usize>,
    pub audio: Vec<usize>,
    pub camera_cuts: Vec<usize>,
    pub animations: Vec<usize>,
    pub clips: Vec<usize>,
    pub property_tracks: Vec<usize>,
    pub effects: Vec<usize>,
    pub timelines: Vec<usize>,
}

/// Why an edit cannot be written to a Timeline file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileEditError {
    /// The edit names `object`, called `name`, which no slot is bound to.
    /// `slot` is a free slot name a new binding could use.
    NoSlot {
        object: String,
        name: String,
        slot: String,
    },
    /// Anything else, with the reason.
    Refused(String),
}

impl std::fmt::Display for FileEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSlot { name, .. } => {
                write!(f, "{name} has no slot in this Timeline file.")
            }
            Self::Refused(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for FileEditError {}

/// The new list: entries the scene did not play stay where they were; the
/// played ones are replaced in order by `after`, each mapped back by `map`
/// unless it equals the entry it was, and any extra are appended.
fn merge<T: Clone + PartialEq>(
    file: &[T],
    origin: &[usize],
    before: &[T],
    after: &[T],
    mut map: impl FnMut(&T, Option<&T>) -> Result<T, FileEditError>,
) -> Result<Vec<T>, FileEditError> {
    let mapped = after
        .iter()
        .enumerate()
        .map(|(at, entry)| {
            let was = origin.get(at).map(|&index| &file[index]);
            match was {
                Some(was) if before.get(at) == Some(entry) => Ok(was.clone()),
                _ => map(entry, was),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut list = Vec::with_capacity(file.len() + mapped.len());
    let mut played = 0;
    for (index, entry) in file.iter().enumerate() {
        if origin.binary_search(&index).is_ok() {
            if let Some(entry) = mapped.get(played) {
                list.push(entry.clone());
            }
            played += 1;
        } else {
            list.push(entry.clone());
        }
    }
    list.extend(mapped.into_iter().skip(origin.len()));
    Ok(list)
}

impl TimelineSequence {
    /// The file once `edited`, a change of the Timeline [`Self::resolve`]
    /// gives `component` on `owner` among `objects`, is written back. An
    /// untouched Timeline gives the file unchanged. Refused when the edit
    /// names an object no slot is bound to, a sound, camera or Animator
    /// that is not the first of its kind on its object, or makes the file
    /// invalid. Only the lists and the duration are read from `edited`.
    pub fn apply_edit(
        &self,
        id: &str,
        component: &Timeline,
        objects: &[ObjectNode],
        owner: &str,
        edited: &Timeline,
    ) -> Result<Self, FileEditError> {
        let (resolved, trace) = self.resolve_traced(id, component, objects, owner);
        let before = resolved.timeline;
        let by_id: HashMap<&str, &ObjectNode> = objects
            .iter()
            .map(|object| (object.id.as_str(), object))
            .collect();
        let carrier: HashMap<&str, (&ObjectNode, &ComponentInstance)> = objects
            .iter()
            .flat_map(|object| {
                object
                    .components
                    .iter()
                    .map(move |part| (part.id.as_str(), (object, part)))
            })
            .collect();
        let slots = self.slots();
        let slot_of = |object: &str, hint: Option<&str>| -> Result<String, FileEditError> {
            let bound: Vec<&String> = component
                .bindings
                .iter()
                .filter(|(_, bound)| bound.as_str() == object)
                .map(|(slot, _)| slot)
                .collect();
            if let Some(hint) = hint.filter(|hint| bound.iter().any(|slot| slot == hint)) {
                return Ok(hint.to_owned());
            }
            if let Some(slot) = bound.first() {
                return Ok((*slot).clone());
            }
            let node = by_id.get(object).ok_or_else(|| {
                FileEditError::Refused(format!("Object {object} is not in this scene."))
            })?;
            Err(FileEditError::NoSlot {
                object: object.to_owned(),
                name: node.name.clone(),
                slot: new_slot_name(&node.name, |name| {
                    slots.contains(name) || component.bindings.contains_key(name)
                }),
            })
        };
        let component_slot =
            |part: &str, kind: &'static str, hint: Option<&str>| -> Result<String, FileEditError> {
                let (object, _) = carrier.get(part).ok_or_else(|| {
                    FileEditError::Refused(format!("Component {part} is not in this scene."))
                })?;
                if first_of_kind(&object.components, kind).map(|first| first.id.as_str())
                    != Some(part)
                {
                    return Err(FileEditError::Refused(format!(
                        "Only the first {} on {} can play in a Timeline file.",
                        kind_name(kind),
                        object.name
                    )));
                }
                slot_of(&object.id, hint)
            };
        let tracks = merge(
            &self.tracks,
            &trace.tracks,
            &before.tracks,
            &edited.tracks,
            |track, was| {
                Ok(TimelineTrack {
                    target: slot_of(&track.target, was.map(|was| was.target.as_str()))?,
                    keys: track.keys.clone(),
                })
            },
        )?;
        let activations = merge(
            &self.activations,
            &trace.activations,
            &before.activations,
            &edited.activations,
            |range, was| {
                Ok(TimelineActivation {
                    target: slot_of(&range.target, was.map(|was| was.target.as_str()))?,
                    ..range.clone()
                })
            },
        )?;
        let audio = merge(
            &self.audio,
            &trace.audio,
            &before.audio,
            &edited.audio,
            |cue, was| {
                Ok(TimelineAudio {
                    source: component_slot(
                        &cue.source,
                        "audio_source",
                        was.map(|was| was.source.as_str()),
                    )?,
                    ..cue.clone()
                })
            },
        )?;
        let camera_cuts = merge(
            &self.camera_cuts,
            &trace.camera_cuts,
            &before.camera_cuts,
            &edited.camera_cuts,
            |cut, was| {
                Ok(TimelineCameraCut {
                    camera: component_slot(
                        &cut.camera,
                        "camera",
                        was.map(|was| was.camera.as_str()),
                    )?,
                    ..cut.clone()
                })
            },
        )?;
        let animations = merge(
            &self.animations,
            &trace.animations,
            &before.animations,
            &edited.animations,
            |entry, was| {
                Ok(TimelineAnimation {
                    animator: component_slot(
                        &entry.animator,
                        "animator",
                        was.map(|was| was.animator.as_str()),
                    )?,
                    ..entry.clone()
                })
            },
        )?;
        let clips = merge(
            &self.clips,
            &trace.clips,
            &before.clips,
            &edited.clips,
            |clip, was| {
                Ok(TimelineClip {
                    animator: component_slot(
                        &clip.animator,
                        "animator",
                        was.map(|was| was.animator.as_str()),
                    )?,
                    ..clip.clone()
                })
            },
        )?;
        let property_tracks = merge(
            &self.property_tracks,
            &trace.property_tracks,
            &before.property_tracks,
            &edited.property_tracks,
            |track, was| {
                let (object, part) = carrier.get(track.component.as_str()).ok_or_else(|| {
                    FileEditError::Refused(format!(
                        "Component {} is not in this scene.",
                        track.component
                    ))
                })?;
                if object.id != track.target {
                    return Err(FileEditError::Refused(format!(
                        "A property track keys a component of its own object, not {}.",
                        object.name
                    )));
                }
                let kind = component_type(&part.kind);
                Ok(TimelinePropertyTrack {
                    target: component_slot(
                        &track.component,
                        kind,
                        was.map(|was| was.target.as_str()),
                    )?,
                    component: kind.to_owned(),
                    field: track.field.clone(),
                    keys: track.keys.clone(),
                })
            },
        )?;
        let effects = merge(
            &self.effects,
            &trace.effects,
            &before.effects,
            &edited.effects,
            |effect, was| {
                Ok(crate::timeline_cues::TimelineEffect {
                    system: component_slot(
                        &effect.system,
                        "particle_system",
                        was.map(|was| was.system.as_str()),
                    )?,
                    ..effect.clone()
                })
            },
        )?;
        let timelines = merge(
            &self.timelines,
            &trace.timelines,
            &before.timelines,
            &edited.timelines,
            |entry, was| {
                Ok(crate::timeline_cues::TimelineNested {
                    timeline: component_slot(
                        &entry.timeline,
                        "timeline",
                        was.map(|was| was.timeline.as_str()),
                    )?,
                    ..entry.clone()
                })
            },
        )?;
        let sequence = Self {
            duration: edited.duration,
            tracks,
            events: edited.events.clone(),
            activations,
            audio,
            camera_cuts,
            animations,
            clips,
            property_tracks,
            fades: edited.fades.clone(),
            effects,
            timelines,
        };
        sequence.validate().map_err(|error| {
            FileEditError::Refused(match error {
                crate::SceneError::Invalid(reason) => format!("{reason}."),
                other => other.to_string(),
            })
        })?;
        Ok(sequence)
    }
}

#[cfg(test)]
#[path = "timeline_sequence_edit_tests.rs"]
mod tests;
