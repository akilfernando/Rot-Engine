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

#[cfg(test)]
#[path = "timeline_cues_tests.rs"]
mod tests;
