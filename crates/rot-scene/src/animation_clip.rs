//! Animation Clips: a project file of keyed motion for one object, and the
//! Animation Player component that plays one on the object that carries it.
//!
//! A clip is relative. The object's pose is its saved pose plus the clip's
//! change since its first key: position and rotation added, scale
//! multiplied. A number every key holds at the first key's value is never
//! written, so a script may move it while the clip plays. The runtime plays
//! a clip through the Timeline runtime as a resolved [`Timeline`].
use serde::{Deserialize, Serialize};

use crate::component_scene::{ComponentInstance, ObjectNode};
use crate::timeline::{
    Timeline, TimelineEvent, TimelineKey, TimelineTrack, MAX_TIMELINE_DURATION, MAX_TIMELINE_SPEED,
    MAX_TIMELINE_TRACKS,
};
use crate::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack};
use crate::{SceneError, Transform};

/// The file name ending of an Animation Clip in `Assets/`.
pub const CLIP_EXTENSION: &str = rot_assets::ANIMATION_CLIP_EXTENSION;
/// The largest clip file read, in bytes.
pub const MAX_CLIP_BYTES: usize = rot_assets::MAX_ANIMATION_CLIP_BYTES;

/// One keyed field of the first component of a kind on the clip's object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipPropertyTrack {
    /// The component kind as the catalog writes it, such as `light`.
    pub component: String,
    /// The field's catalog name; a nested field is written with a dot.
    pub field: String,
    pub keys: Vec<TimelinePropertyKey>,
}

/// Keyed motion saved as a project file, `Assets/<name>.anim.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationClip {
    /// Length in seconds.
    pub duration: f32,
    /// Poses of the object, in rising time.
    pub keys: Vec<TimelineKey>,
    /// Keyed fields of components on the object.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub property_tracks: Vec<ClipPropertyTrack>,
    /// Moments that call `on_animation_event` on the object's scripts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<TimelineEvent>,
}

impl Default for AnimationClip {
    fn default() -> Self {
        Self {
            duration: 1.0,
            keys: Vec::new(),
            property_tracks: Vec::new(),
            events: Vec::new(),
        }
    }
}

/// Plays an Animation Clip on its own object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationPlayer {
    /// The clip file's asset ID; empty for none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub clip: String,
    pub play_on_start: bool,
    pub looping: bool,
    /// Seconds of clip per second of game time.
    pub speed: f32,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        Self {
            clip: String::new(),
            play_on_start: true,
            looping: true,
            speed: 1.0,
        }
    }
}

impl AnimationPlayer {
    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        if !self.clip.is_empty() {
            crate::validate_id(&self.clip).map_err(|_| {
                SceneError::Invalid(format!(
                    "Animation Player {component_id} clip must be an asset ID of 1..128 ASCII letters, digits, '-', '_' or '.'"
                ))
            })?;
        }
        if !(0.0..=MAX_TIMELINE_SPEED).contains(&self.speed) {
            return Err(SceneError::Invalid(format!(
                "Animation Player {component_id} speed must be finite in 0..={MAX_TIMELINE_SPEED}"
            )));
        }
        Ok(())
    }
}

/// Which of the nine numbers (position, rotation, scale) a clip changes.
pub type ChannelMask = [bool; 9];

/// A clip resolved for one object: the Timeline the runtime plays, which
/// numbers it writes, and what was skipped.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedClip {
    pub timeline: Timeline,
    pub mask: ChannelMask,
    /// One line per property track whose component the object lacks.
    pub warnings: Vec<String>,
}

fn channels(key: &TimelineKey) -> [f32; 9] {
    let [a, b, c] = key.translation;
    let [d, e, f] = key.rotation;
    let [g, h, i] = key.scale;
    [a, b, c, d, e, f, g, h, i]
}

/// Write the numbers the mask names from `pose` over `current`.
pub fn apply_mask(current: &Transform, pose: &Transform, mask: &ChannelMask) -> Transform {
    let mut out = current.clone();
    for axis in 0..3 {
        if mask[axis] {
            out.translation[axis] = pose.translation[axis];
        }
        if mask[3 + axis] {
            out.rotation[axis] = pose.rotation[axis];
        }
        if mask[6 + axis] {
            out.scale[axis] = pose.scale[axis];
        }
    }
    out
}

impl AnimationClip {
    /// Read and check a clip file.
    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        if bytes.len() > MAX_CLIP_BYTES {
            return Err(SceneError::Invalid(format!(
                "Animation Clip is larger than {MAX_CLIP_BYTES} bytes"
            )));
        }
        let clip: Self = serde_json::from_slice(bytes).map_err(SceneError::Format)?;
        clip.validate()?;
        Ok(clip)
    }

    /// The file text: pretty JSON ending in a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("clip serializes");
        text.push('\n');
        text
    }

    /// Which numbers change: a number changes when any key holds a value
    /// other than the first key's.
    pub fn mask(&self) -> ChannelMask {
        let Some(first) = self.keys.first().map(channels) else {
            return [false; 9];
        };
        let mut mask = [false; 9];
        for key in &self.keys[1..] {
            for (index, value) in channels(key).into_iter().enumerate() {
                mask[index] |= value != first[index];
            }
        }
        mask
    }

    /// Check each field, naming the one that is wrong.
    pub fn validate(&self) -> Result<(), SceneError> {
        let invalid = |message: String| SceneError::Invalid(format!("Animation Clip {message}"));
        if !(0.01..=MAX_TIMELINE_DURATION).contains(&self.duration) {
            return Err(invalid(format!(
                "duration must be finite in 0.01..={MAX_TIMELINE_DURATION}"
            )));
        }
        // Keys and events are checked as a Timeline's are.
        let mut timeline = self.as_timeline("clip");
        timeline.property_tracks.clear();
        timeline
            .validate("", &|_: &str| true)
            .map_err(|error| match error {
                SceneError::Invalid(text) => invalid(
                    text.trim_start_matches("Timeline  ")
                        .replace("track 1 needs", "keys needs")
                        .replace("track 1 key", "keys: key"),
                ),
                other => other,
            })?;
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
            if self.property_tracks[..index]
                .iter()
                .any(|earlier| earlier.component == track.component && earlier.field == track.field)
            {
                return Err(invalid(format!(
                    "has two property tracks for {} {}",
                    track.component, track.field
                )));
            }
            let as_track = TimelinePropertyTrack {
                target: String::new(),
                component: track.component.clone(),
                field: track.field.clone(),
                keys: track.keys.clone(),
            };
            crate::timeline_property::validate_tracks(
                std::slice::from_ref(&as_track),
                self.duration,
            )
            .map_err(|message| {
                invalid(message.replace("property track 1", &format!("property track {number}")))
            })?;
        }
        Ok(())
    }

    /// The clip as a Timeline keyed on `owner` in the clip's own values,
    /// with property tracks naming their component kind in place of an ID.
    /// The dope sheet edits this form.
    pub fn as_timeline(&self, owner: &str) -> Timeline {
        Timeline {
            duration: self.duration,
            play_on_start: true,
            looping: true,
            speed: 1.0,
            tracks: if self.keys.is_empty() {
                Vec::new()
            } else {
                vec![TimelineTrack {
                    target: owner.to_owned(),
                    keys: self.keys.clone(),
                }]
            },
            events: self.events.clone(),
            property_tracks: self
                .property_tracks
                .iter()
                .map(|track| TimelinePropertyTrack {
                    target: owner.to_owned(),
                    component: track.component.clone(),
                    field: track.field.clone(),
                    keys: track.keys.clone(),
                })
                .collect(),
            ..Timeline::default()
        }
    }

    /// The clip as a Timeline on `object`, with each property track bound
    /// to the first component of its kind there; a track whose component
    /// the object lacks is left out.
    pub fn bound_timeline(&self, object: &ObjectNode) -> Timeline {
        let mut timeline = self.as_timeline(&object.id);
        timeline.property_tracks.retain_mut(|track| {
            match first_of_kind(&object.components, &track.component) {
                Some(component) => {
                    track.component = component.id.clone();
                    true
                }
                None => false,
            }
        });
        timeline
    }

    /// Take the keys, events, duration and property tracks from a Timeline
    /// shown by [`Self::bound_timeline`] on `object`. Property tracks name
    /// a component ID there and are written back by its kind; this clip's
    /// tracks the object could not show are kept.
    pub fn take_from(&mut self, timeline: &Timeline, object: &ObjectNode) {
        self.duration = timeline.duration;
        self.keys = timeline
            .tracks
            .iter()
            .find(|track| track.target == object.id)
            .map(|track| track.keys.clone())
            .unwrap_or_default();
        self.events = timeline.events.clone();
        let mut tracks: Vec<ClipPropertyTrack> = self
            .property_tracks
            .iter()
            .filter(|track| first_of_kind(&object.components, &track.component).is_none())
            .cloned()
            .collect();
        for track in &timeline.property_tracks {
            let Some(component) = object
                .components
                .iter()
                .find(|component| component.id == track.component)
            else {
                continue;
            };
            tracks.push(ClipPropertyTrack {
                component: crate::timeline_property::component_type(&component.kind).to_owned(),
                field: track.field.clone(),
                keys: track.keys.clone(),
            });
        }
        self.property_tracks = tracks;
    }

    /// A clip from one track of a Timeline: the track's keys, the property
    /// tracks on the same object, and the Timeline's events and length.
    pub fn from_timeline_track(timeline: &Timeline, track: usize, object: &ObjectNode) -> Self {
        let mut clip = Self {
            duration: timeline.duration,
            keys: Vec::new(),
            property_tracks: Vec::new(),
            events: Vec::new(),
        };
        if let Some(track) = timeline.tracks.get(track) {
            clip.keys = track.keys.clone();
        }
        clip.events = timeline.events.clone();
        for track in timeline
            .property_tracks
            .iter()
            .filter(|track| track.target == object.id)
        {
            let Some(component) = object
                .components
                .iter()
                .find(|component| component.id == track.component)
            else {
                continue;
            };
            let kind = crate::timeline_property::component_type(&component.kind);
            // The clip binds the first component of a kind.
            if first_of_kind(&object.components, kind).map(|first| &first.id) != Some(&component.id)
            {
                continue;
            }
            clip.property_tracks.push(ClipPropertyTrack {
                component: kind.to_owned(),
                field: track.field.clone(),
                keys: track.keys.clone(),
            });
        }
        clip
    }

    /// The Timeline that plays this clip on `object` from its saved pose,
    /// as `player` sets it up. Keys become the saved pose plus each key's
    /// change since the first key, scale multiplied.
    pub fn resolve(&self, player: &AnimationPlayer, object: &ObjectNode) -> ResolvedClip {
        let mut warnings = Vec::new();
        for track in &self.property_tracks {
            if first_of_kind(&object.components, &track.component).is_none() {
                warnings.push(format!(
                    "Animation clip {} keys {} {}, which {} does not have; that track is skipped.",
                    player.clip, track.component, track.field, object.name
                ));
            }
        }
        let mut timeline = self.bound_timeline(object);
        timeline.play_on_start = player.play_on_start;
        timeline.looping = player.looping;
        timeline.speed = player.speed;
        let mask = self.mask();
        if let (Some(first), Some(track)) = (self.keys.first(), timeline.tracks.first_mut()) {
            let base = &object.transform;
            if mask.iter().any(|changed| *changed) {
                for key in &mut track.keys {
                    for axis in 0..3 {
                        key.translation[axis] = (base.translation[axis]
                            + (key.translation[axis] - first.translation[axis]))
                            .clamp(-10_000.0, 10_000.0);
                        key.rotation[axis] = (base.rotation[axis]
                            + (key.rotation[axis] - first.rotation[axis]))
                            .clamp(-10_000.0, 10_000.0);
                        key.scale[axis] = (base.scale[axis] * key.scale[axis] / first.scale[axis])
                            .clamp(0.001, 1_000.0);
                    }
                }
            } else {
                timeline.tracks.clear();
            }
        }
        ResolvedClip {
            timeline,
            mask,
            warnings,
        }
    }
}

/// The first component of a catalog kind among `components`.
pub fn first_of_kind<'a>(
    components: &'a [ComponentInstance],
    kind: &str,
) -> Option<&'a ComponentInstance> {
    components
        .iter()
        .find(|component| crate::timeline_property::component_type(&component.kind) == kind)
}

/// The clip IDs Animation Players in `objects` name.
pub fn clip_ids(objects: &[ObjectNode]) -> std::collections::BTreeSet<&str> {
    objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            crate::component_scene::Component::AnimationPlayer(player)
                if !player.clip.is_empty() =>
            {
                Some(player.clip.as_str())
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "animation_clip_tests.rs"]
mod tests;
