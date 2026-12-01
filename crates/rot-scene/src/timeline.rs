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

/// How a key's value turns into the next key's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineEase {
    /// A steady change.
    #[default]
    Linear,
    /// Starts and ends gently.
    Smooth,
    /// Holds, then jumps at the next key.
    Step,
}

impl TimelineEase {
    pub const ALL: [Self; 3] = [Self::Linear, Self::Smooth, Self::Step];

    /// Where a fraction of the way through the stretch lands.
    pub fn shape(self, fraction: f32) -> f32 {
        match self {
            Self::Linear => fraction,
            Self::Smooth => fraction * fraction * (3.0 - 2.0 * fraction),
            Self::Step => 0.0,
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
        }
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
        let amount = from.ease.shape((time - from.time) / (to.time - from.time));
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<TimelineEvent>,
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
        }
    }
}

impl Timeline {
    /// Check every field. `object_exists` answers for an object ID in the scene.
    pub fn validate(
        &self,
        component_id: &str,
        object_exists: impl Fn(&str) -> bool,
    ) -> Result<(), SceneError> {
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
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(time: f32, x: f32, ease: TimelineEase) -> TimelineKey {
        TimelineKey {
            time,
            translation: [x, 0.0, 0.0],
            rotation: [0.0, x, 0.0],
            scale: [1.0 + x; 3],
            ease,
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
        good.validate("t", exists).unwrap();
        Timeline::default().validate("t", exists).unwrap();
        let broken = |edit: &dyn Fn(&mut Timeline)| {
            let mut timeline = good.clone();
            edit(&mut timeline);
            timeline.validate("t", exists).unwrap_err().to_string()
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
        };
        let old: Timeline = serde_json::from_str(r#"{"duration":2.0}"#).unwrap();
        assert!(old.events.is_empty(), "an old file has no events");
        assert!(!serde_json::to_string(&old).unwrap().contains("events"));
        let timeline = Timeline {
            events: vec![event(5.0, "end"), event(0.0, "start")],
            ..Timeline::default()
        };
        let text = serde_json::to_string(&timeline).unwrap();
        assert_eq!(serde_json::from_str::<Timeline>(&text).unwrap(), timeline);
        timeline.validate("t", |_| true).unwrap();
        let broken = |events: Vec<TimelineEvent>| {
            Timeline {
                events,
                ..Timeline::default()
            }
            .validate("t", |_| true)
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
}
