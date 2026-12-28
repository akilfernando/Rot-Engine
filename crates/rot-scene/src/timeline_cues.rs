//! A Timeline's screen fades, stretches of time the game picture fades to a
//! colour or back, which are picture only, and its effects, Particle
//! Systems it starts and stops.
use serde::{Deserialize, Serialize};

use crate::timeline::TimelineEase;

/// Which way a fade goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeDirection {
    /// From the clear picture to the colour, which then holds.
    #[default]
    Out,
    /// From the colour to the clear picture.
    In,
}

/// A fade of the whole game picture, Game UI included, over `start..end`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineFade {
    pub start: f32,
    pub end: f32,
    pub direction: FadeDirection,
    /// Red, green and blue, 0..1, as Game UI colours. Not written when black.
    #[serde(default, skip_serializing_if = "is_black")]
    pub color: [f32; 3],
    /// Shapes the change; not written when linear. Curve is not allowed.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: TimelineEase,
}

fn is_black(color: &[f32; 3]) -> bool {
    *color == [0.0; 3]
}

fn is_linear(ease: &TimelineEase) -> bool {
    *ease == TimelineEase::Linear
}

impl TimelineFade {
    /// A fade to black or from black.
    pub fn black(start: f32, end: f32, direction: FadeDirection) -> Self {
        Self {
            start,
            end,
            direction,
            color: [0.0; 3],
            ease: TimelineEase::Linear,
        }
    }

    /// How much of the colour shows at a time at or after `start`.
    fn alpha_at(&self, time: f64) -> f32 {
        let length = f64::from(self.end - self.start);
        let fraction = if length > 0.0 {
            ((time - f64::from(self.start)) / length).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        let shaped = if fraction >= 1.0 {
            1.0
        } else {
            self.ease.shape(fraction)
        };
        match self.direction {
            FadeDirection::Out => shaped,
            FadeDirection::In => 1.0 - shaped,
        }
    }
}

/// The colour over the picture at a Timeline time, with its alpha, or
/// `None` when the picture is clear. The fade that started last (the later
/// in the list on a tie) decides: inside it the colour moves, after an Out
/// it holds and after an In it is gone. Before the first fade starts the
/// picture is clear.
pub fn fade_at(fades: &[TimelineFade], time: f64) -> Option<[f32; 4]> {
    let fade = fades
        .iter()
        .filter(|fade| f64::from(fade.start) <= time)
        .reduce(|shown, fade| {
            if fade.start >= shown.start {
                fade
            } else {
                shown
            }
        })?;
    let alpha = fade.alpha_at(time);
    (alpha > 0.0).then(|| {
        let [r, g, b] = fade.color;
        [r, g, b, alpha]
    })
}

/// Of several fades, the strongest: the one with the most alpha.
pub fn strongest(fades: impl IntoIterator<Item = Option<[f32; 4]>>) -> Option<[f32; 4]> {
    fades.into_iter().flatten().reduce(|strongest, fade| {
        if fade[3] > strongest[3] {
            fade
        } else {
            strongest
        }
    })
}

/// Why a fade is refused, or `None`.
pub(crate) fn fade_problem(fade: &TimelineFade, duration: f32) -> Option<&'static str> {
    let within = |time: f32| (0.0..=duration).contains(&time);
    if !(within(fade.start) && within(fade.end) && fade.start < fade.end) {
        return Some("needs 0 <= start < end <= duration");
    }
    if !fade
        .color
        .iter()
        .all(|channel| (0.0..=1.0).contains(channel))
    {
        return Some("colour channels must be in 0..=1");
    }
    if fade.ease == TimelineEase::Curve {
        return Some("ease cannot be curve");
    }
    None
}

/// Where a Timeline time falls against an entry's stretch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    Before,
    During,
    After,
}

/// Where `time` falls against `start..end`; without an end the stretch
/// runs to `duration`, the Timeline's end, which is after it.
fn stretch(start: f32, end: Option<f32>, duration: f32, time: f64) -> Stretch {
    if time < f64::from(start) {
        Stretch::Before
    } else if time >= f64::from(end.unwrap_or(duration)) {
        Stretch::After
    } else {
        Stretch::During
    }
}

/// A Particle System started at `start`: it plays from empty, and at `end`
/// stops emitting while its particles live out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineEffect {
    /// ID of a Particle System component.
    pub system: String,
    pub start: f32,
    /// When it stops emitting; none runs it to the Timeline's end. Not
    /// written when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f32>,
}

impl TimelineEffect {
    /// Where a time falls against the effect, on a Timeline `duration` long.
    pub fn stretch(&self, time: f64, duration: f32) -> Stretch {
        stretch(self.start, self.end, duration, time)
    }
}

/// Why an entry with a start and an optional end is refused, or `None`.
pub(crate) fn span_problem(start: f32, end: Option<f32>, duration: f32) -> Option<&'static str> {
    let end = end.unwrap_or(duration);
    let within = |time: f32| (0.0..=duration).contains(&time);
    (!(within(start) && within(end) && start < end)).then_some("needs 0 <= start < end <= duration")
}

/// Another Timeline in the scene played inside this one: while this one's
/// playhead is in `start..=end`, the other's time is
/// `(time - start) × its speed`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineNested {
    /// ID of the Timeline component played.
    pub timeline: String,
    pub start: f32,
    /// When it stops driving the other Timeline; none drives it until the
    /// other reaches its own end, or this one does. Not written when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f32>,
}

/// What driving needs to know about the Timeline played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub duration: f64,
    /// Its seconds per second of this Timeline's.
    pub speed: f64,
    pub looping: bool,
}

/// The most Timelines one Timeline plays through others, itself counted.
pub const MAX_NESTED_DEPTH: usize = 8;

impl TimelineNested {
    /// The parent time at which driving ends, on a parent `duration` long.
    pub fn until(&self, duration: f32, played: Played) -> f64 {
        let duration = f64::from(duration);
        match self.end {
            Some(end) => f64::from(end),
            None if played.looping || played.speed <= 0.0 => duration,
            None => (f64::from(self.start) + played.duration / played.speed).min(duration),
        }
    }

    /// Whether the parent's `time` is in the entry, ends included.
    pub fn holds(&self, time: f64, duration: f32, played: Played) -> bool {
        f64::from(self.start) <= time && time <= self.until(duration, played)
    }

    /// The played Timeline's time at the parent's `time`: from 0 at the
    /// start, at its speed, wrapping when it loops and held at its end
    /// otherwise.
    pub fn child_time(&self, time: f64, played: Played) -> f64 {
        let elapsed = (time - f64::from(self.start)).max(0.0) * played.speed;
        if played.looping && played.duration > 0.0 {
            elapsed % played.duration
        } else {
            elapsed.min(played.duration)
        }
    }

    /// The played Timeline's time at the parent's `time` outside every
    /// entry for it, in `entries`: the end of the last one passed, or 0
    /// before all of them.
    pub fn edge(entries: &[&Self], time: f64, duration: f32, played: Played) -> f64 {
        entries
            .iter()
            .filter(|entry| f64::from(entry.start) <= time)
            .max_by(|a, b| a.start.total_cmp(&b.start))
            .map_or(0.0, |entry| {
                entry.child_time(entry.until(duration, played), played)
            })
    }
}

/// The Timeline component IDs the Timeline `id` in `scene` plays: its own
/// Timelines list's, or for one playing a Timeline file that `scene`
/// holds, the first Timeline on each bound slot's object.
pub fn played_ids(scene: &crate::component_scene::ComponentScene, id: &str) -> Vec<String> {
    use crate::component_scene::Component;
    let Some(timeline) = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find(|part| part.id == id)
        .and_then(|part| match &part.kind {
            Component::Timeline(timeline) => Some(timeline),
            _ => None,
        })
    else {
        return Vec::new();
    };
    if timeline.sequence.is_empty() {
        return timeline
            .timelines
            .iter()
            .map(|entry| entry.timeline.clone())
            .collect();
    }
    let Some(file) = scene.timeline_sequences.get(&timeline.sequence) else {
        return Vec::new();
    };
    file.timelines
        .iter()
        .filter_map(|entry| {
            let bound = timeline.bindings.get(&entry.timeline)?;
            let object = scene.objects.iter().find(|object| &object.id == bound)?;
            crate::animation_clip::first_of_kind(&object.components, "timeline")
                .map(|part| part.id.clone())
        })
        .collect()
}

/// Whether the Timeline `from` plays `to`, itself or through others.
pub fn plays(scene: &crate::component_scene::ComponentScene, from: &str, to: &str) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    let mut next = vec![from.to_owned()];
    while let Some(id) = next.pop() {
        if id == to {
            return true;
        }
        if seen.insert(id.clone()) {
            next.extend(played_ids(scene, &id));
        }
    }
    false
}

#[cfg(test)]
#[path = "timeline_cues_tests.rs"]
mod tests;
