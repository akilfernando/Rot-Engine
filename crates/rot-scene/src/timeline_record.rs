//! Recording a key from a moved object: the Timeline pane's Record.
use crate::component_scene::ObjectNode;
use crate::timeline::{
    Timeline, TimelineEase, TimelineKey, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS,
};
use crate::timeline_property::{
    self as property, TimelinePropertyKey, TimelinePropertyTrack, TimelineValue,
};
use crate::Transform;

/// Keys closer than this to the recorded time are the same key.
pub const RECORD_KEY_TOLERANCE: f32 = 0.001;

/// What recording a pose did to a Timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordedKey {
    /// No track moves the object.
    NoTrack,
    /// Nothing changed: the move left every channel as it was, or the key
    /// already held the pose.
    Unchanged,
    /// A key at the time took the changed channels.
    Updated,
    /// A new key was inserted in time order.
    Added,
    /// The track already has the most keys; nothing was written.
    Full,
}

/// Whether a channel moved, ignoring the last bits of rounding that a
/// gizmo's matrix decomposition can leave on channels it did not touch.
fn moved(before: f32, after: f32) -> bool {
    (before - after).abs() > 1e-6 * before.abs().max(after.abs()).max(1.0)
}

impl Timeline {
    /// Record a move of `target` from `before` to `after` at `time`: start
    /// from the track's pose at that time, take each of the nine numbers that
    /// changed from `after`, then update a key within
    /// [`RECORD_KEY_TOLERANCE`] (keeping its ease) or insert one in order
    /// (with the previous key's ease).
    pub fn record_pose(
        &mut self,
        target: &str,
        time: f32,
        before: &Transform,
        after: &Transform,
    ) -> RecordedKey {
        let time = time.clamp(0.0, self.duration);
        let Some(track) = self.tracks.iter_mut().find(|track| track.target == target) else {
            return RecordedKey::NoTrack;
        };
        let at = track
            .keys
            .partition_point(|key| key.time < time - RECORD_KEY_TOLERANCE);
        let existing = track
            .keys
            .get(at)
            .filter(|key| (key.time - time).abs() <= RECORD_KEY_TOLERANCE)
            .is_some();
        // A key being updated starts from its own pose.
        let time = if existing { track.keys[at].time } else { time };
        let Some(mut pose) = track.sample(time) else {
            return RecordedKey::NoTrack;
        };
        let mut changed = false;
        for (into, (from, to)) in [
            (
                &mut pose.translation,
                (&before.translation, &after.translation),
            ),
            (&mut pose.rotation, (&before.rotation, &after.rotation)),
            (&mut pose.scale, (&before.scale, &after.scale)),
        ] {
            for axis in 0..3 {
                if moved(from[axis], to[axis]) {
                    into[axis] = to[axis];
                    changed = true;
                }
            }
        }
        if !changed {
            return RecordedKey::Unchanged;
        }
        if existing {
            let key = &mut track.keys[at];
            let next = TimelineKey {
                ease: key.ease,
                curve: key.curve,
                ..TimelineKey::at(time, &pose)
            };
            if *key == next {
                return RecordedKey::Unchanged;
            }
            *key = next;
            return RecordedKey::Updated;
        }
        if track.keys.len() >= MAX_TIMELINE_KEYS {
            return RecordedKey::Full;
        }
        let (ease, curve) = at
            .checked_sub(1)
            .map_or((TimelineEase::Linear, None), |previous| {
                (track.keys[previous].ease, track.keys[previous].curve)
            });
        track.keys.insert(
            at,
            TimelineKey {
                ease,
                curve,
                ..TimelineKey::at(time, &pose)
            },
        );
        RecordedKey::Added
    }

    /// Whether the object is in this Timeline: a track moves it, a Property
    /// Track keys one of its components, an Activation switches it, or an
    /// Audio, Camera Cut or Animation entry names one of its components.
    pub fn mentions(&self, object: &ObjectNode) -> bool {
        let id = object.id.as_str();
        let part = |name: &str| object.components.iter().any(|c| c.id == name);
        self.tracks.iter().any(|track| track.target == id)
            || self.property_tracks.iter().any(|track| track.target == id)
            || self.activations.iter().any(|entry| entry.target == id)
            || self.audio.iter().any(|entry| part(&entry.source))
            || self.camera_cuts.iter().any(|entry| part(&entry.camera))
            || self.animations.iter().any(|entry| part(&entry.animator))
    }

    /// Record the keyable fields that changed between `before` and `after`,
    /// the same object, at `time`: each takes a key on its Property Track,
    /// which is added at the end of the list when the object has none for
    /// the field yet. An object not in the Timeline records nothing. A key
    /// within [`RECORD_KEY_TOLERANCE`] is updated, keeping its ease;
    /// otherwise one is inserted in order with the previous key's ease. A
    /// Timeline that plays a shared Sequence keeps its tracks there and
    /// records nothing here.
    pub fn record_fields(
        &mut self,
        time: f32,
        before: &ObjectNode,
        after: &ObjectNode,
    ) -> Vec<RecordedKey> {
        let mut recorded = Vec::new();
        if !self.sequence.is_empty() || !self.mentions(after) {
            return recorded;
        }
        let time = time.clamp(0.0, self.duration);
        for part in &after.components {
            let Some(old) = before.components.iter().find(|c| c.id == part.id) else {
                continue;
            };
            let kind = property::component_type(&part.kind);
            for entry in property::keyable_fields().filter(|entry| entry.component == kind) {
                let (Some(was), Some(now)) = (
                    property::read_field(old, entry.field),
                    property::read_field(part, entry.field),
                ) else {
                    continue;
                };
                if was == now {
                    continue;
                }
                recorded.push(self.record_field(&after.id, &part.id, entry.field, time, now));
            }
        }
        recorded
    }

    fn record_field(
        &mut self,
        target: &str,
        component: &str,
        field: &str,
        time: f32,
        value: TimelineValue,
    ) -> RecordedKey {
        let at = self
            .property_tracks
            .iter()
            .position(|track| track.component == component && track.field == field);
        let track = match at {
            Some(at) => &mut self.property_tracks[at],
            None if self.property_tracks.len() >= MAX_TIMELINE_TRACKS => {
                return RecordedKey::Full;
            }
            None => {
                self.property_tracks.push(TimelinePropertyTrack {
                    target: target.into(),
                    component: component.into(),
                    field: field.into(),
                    keys: Vec::new(),
                });
                self.property_tracks.last_mut().unwrap()
            }
        };
        let at = track
            .keys
            .partition_point(|key| key.time < time - RECORD_KEY_TOLERANCE);
        if let Some(key) = track
            .keys
            .get_mut(at)
            .filter(|key| (key.time - time).abs() <= RECORD_KEY_TOLERANCE)
        {
            if key.value == value {
                return RecordedKey::Unchanged;
            }
            key.value = value;
            return RecordedKey::Updated;
        }
        if track.keys.len() >= MAX_TIMELINE_KEYS {
            return RecordedKey::Full;
        }
        let (ease, curve) = at
            .checked_sub(1)
            .map_or((TimelineEase::Linear, None), |previous| {
                (track.keys[previous].ease, track.keys[previous].curve)
            });
        track.keys.insert(
            at,
            TimelinePropertyKey {
                time,
                value,
                ease,
                curve,
            },
        );
        RecordedKey::Added
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::TimelineTrack;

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

    fn door() -> Timeline {
        Timeline {
            duration: 10.0,
            tracks: vec![TimelineTrack {
                target: "door".into(),
                keys: vec![
                    key(0.0, 0.0, TimelineEase::Linear),
                    key(4.0, 4.0, TimelineEase::Smooth),
                    key(8.0, 0.0, TimelineEase::Linear),
                ],
            }],
            ..Timeline::default()
        }
    }

    /// The authored pose a creator sees in the Scene view, unrelated to any key.
    fn authored() -> Transform {
        Transform {
            translation: [10.0, 20.0, 30.0],
            rotation: [0.5, 0.5, 0.5],
            scale: [3.0; 3],
        }
    }

    #[test]
    fn recording_keys_only_the_changed_channels_and_updates_or_inserts_in_order() {
        let mut timeline = door();
        let before = authored();
        let mut after = before.clone();
        after.translation[1] = 25.0;

        // Between keys: a new key at 2 s with the sampled pose, Y moved, and
        // the previous key's ease.
        assert_eq!(
            timeline.record_pose("door", 2.0, &before, &after),
            RecordedKey::Added
        );
        let keys = &timeline.tracks[0].keys;
        assert_eq!(
            keys.iter().map(|k| k.time).collect::<Vec<_>>(),
            [0.0, 2.0, 4.0, 8.0]
        );
        assert_eq!(keys[1].translation, [2.0, 25.0, 0.0]);
        assert_eq!(keys[1].rotation, [0.0, 2.0, 0.0], "rotation is the sample");
        assert_eq!(keys[1].scale, [3.0; 3], "scale is the sample");
        assert_eq!(keys[1].ease, TimelineEase::Linear);

        // Within 0.001 s of a key: that key takes the channel and keeps its
        // time and ease; nothing else changes.
        let mut after = before.clone();
        after.rotation[2] = 1.25;
        assert_eq!(
            timeline.record_pose("door", 4.0005, &before, &after),
            RecordedKey::Updated
        );
        let keys = &timeline.tracks[0].keys;
        assert_eq!(keys.len(), 4);
        assert_eq!(keys[2].time, 4.0);
        assert_eq!(keys[2].ease, TimelineEase::Smooth);
        assert_eq!(keys[2].translation, [4.0, 0.0, 0.0]);
        assert_eq!(keys[2].rotation, [0.0, 4.0, 1.25]);
        assert_eq!(keys[2].scale, [5.0; 3]);
        assert_eq!(
            timeline.record_pose("door", 4.0, &before, &after),
            RecordedKey::Unchanged,
            "the key already holds it"
        );

        // After a Smooth key, a new key takes Smooth; past the end it holds
        // the last key's pose.
        let mut after = before.clone();
        after.scale[0] = 2.0;
        assert_eq!(
            timeline.record_pose("door", 6.0, &before, &after),
            RecordedKey::Added
        );
        assert_eq!(timeline.tracks[0].keys[3].ease, TimelineEase::Smooth);
        assert_eq!(
            timeline.record_pose("door", 9.0, &before, &after),
            RecordedKey::Added
        );
        let last = timeline.tracks[0].keys.last().unwrap();
        assert_eq!(
            (last.time, last.translation, last.scale),
            (9.0, [0.0; 3], [2.0, 1.0, 1.0])
        );
        timeline.validate("t", &|_: &str| true).unwrap();

        // Nothing moved, or a rounding change only: no key.
        let mut nudged = before.clone();
        nudged.rotation[0] += 1e-8;
        let snapshot = timeline.clone();
        assert_eq!(
            timeline.record_pose("door", 1.0, &before, &nudged),
            RecordedKey::Unchanged
        );
        assert_eq!(
            timeline.record_pose("lamp", 1.0, &before, &after),
            RecordedKey::NoTrack
        );
        assert_eq!(timeline, snapshot);
    }

    #[test]
    fn a_full_track_is_reported_and_left_alone_but_its_keys_still_update() {
        let mut timeline = door();
        timeline.duration = 1000.0;
        timeline.tracks[0].keys = (0..MAX_TIMELINE_KEYS)
            .map(|i| key(i as f32, 0.0, TimelineEase::Linear))
            .collect();
        let before = authored();
        let mut after = before.clone();
        after.translation[0] = 1.0;
        let snapshot = timeline.clone();
        assert_eq!(
            timeline.record_pose("door", 0.5, &before, &after),
            RecordedKey::Full
        );
        assert_eq!(timeline, snapshot);
        assert_eq!(
            timeline.record_pose("door", 3.0, &before, &after),
            RecordedKey::Updated
        );
        assert_eq!(timeline.tracks[0].keys[3].translation, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_recorded_key_copies_the_previous_keys_curve_handles() {
        let mut timeline = door();
        let handles = crate::timeline::CurvePreset::Overshoot.handles();
        timeline.tracks[0].keys[1].ease = TimelineEase::Curve;
        timeline.tracks[0].keys[1].curve = Some(handles);
        let before = authored();
        let mut after = before.clone();
        after.translation[2] = 7.0;
        assert_eq!(
            timeline.record_pose("door", 6.0, &before, &after),
            RecordedKey::Added
        );
        let added = &timeline.tracks[0].keys[2];
        assert_eq!(
            (added.ease, added.curve),
            (TimelineEase::Curve, Some(handles))
        );
        assert_eq!(
            timeline.record_pose("door", 4.0, &before, &after),
            RecordedKey::Updated
        );
        let kept = &timeline.tracks[0].keys[1];
        assert_eq!(
            (kept.ease, kept.curve),
            (TimelineEase::Curve, Some(handles))
        );
        timeline.validate("t", &|_: &str| true).unwrap();
    }
}
