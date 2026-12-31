//! A colour gradient: colour stops and opacity stops, each on its own times,
//! like Unity's `Gradient`.

use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

use crate::SceneError;

/// Stops a gradient holds of each kind.
pub const GRADIENT_STOPS: RangeInclusive<usize> = 2..=8;

/// A colour at a time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorStop {
    pub time: f32,
    pub color: [f32; 3],
}

/// An opacity at a time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlphaStop {
    pub time: f32,
    pub alpha: f32,
}

/// Colour and opacity from time 0 to 1. Each kind has [`GRADIENT_STOPS`]
/// stops with strictly rising times, mixed evenly between two stops and held
/// before the first and after the last. White and opaque unless given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gradient {
    #[serde(skip_serializing_if = "is_white")]
    pub colors: Vec<ColorStop>,
    #[serde(skip_serializing_if = "is_opaque")]
    pub alphas: Vec<AlphaStop>,
}

impl Default for Gradient {
    fn default() -> Self {
        Self::between([1.0; 4], [1.0; 4])
    }
}

fn is_white(stops: &[ColorStop]) -> bool {
    stops == Gradient::default().colors
}

fn is_opaque(stops: &[AlphaStop]) -> bool {
    stops == Gradient::default().alphas
}

/// The value at `time` of stops that `time_of` and `value_of` read.
fn mix<Stop, const N: usize>(
    stops: &[Stop],
    time: f32,
    time_of: impl Fn(&Stop) -> f32,
    value_of: impl Fn(&Stop) -> [f32; N],
) -> [f32; N] {
    let next = stops.partition_point(|stop| time_of(stop) <= time);
    let Some(from) = next.checked_sub(1).map(|index| &stops[index]) else {
        return stops.first().map_or([1.0; N], value_of);
    };
    let Some(to) = stops.get(next) else {
        return value_of(from);
    };
    let share = (time - time_of(from)) / (time_of(to) - time_of(from));
    let (from, to) = (value_of(from), value_of(to));
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * share)
}

impl Gradient {
    /// An even change from one colour to another.
    pub fn between(start: [f32; 4], end: [f32; 4]) -> Self {
        let ends = [(0.0, start), (1.0, end)];
        Self {
            colors: ends
                .map(|(time, [r, g, b, _])| ColorStop {
                    time,
                    color: [r, g, b],
                })
                .to_vec(),
            alphas: ends
                .map(|(time, [_, _, _, alpha])| AlphaStop { time, alpha })
                .to_vec(),
        }
    }

    /// The colour and opacity at `time`.
    pub fn evaluate(&self, time: f32) -> [f32; 4] {
        let [r, g, b] = mix(&self.colors, time, |stop| stop.time, |stop| stop.color);
        let [alpha] = mix(&self.alphas, time, |stop| stop.time, |stop| [stop.alpha]);
        [r, g, b, alpha]
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        let invalid = |problem: &str| Err(SceneError::Invalid(format!("gradient {problem}")));
        if !GRADIENT_STOPS.contains(&self.colors.len())
            || !GRADIENT_STOPS.contains(&self.alphas.len())
        {
            return invalid("needs 2 to 8 color stops and 2 to 8 alpha stops");
        }
        let unit = |value: f32| (0.0..=1.0).contains(&value);
        if !self.colors.iter().all(|stop| unit(stop.time))
            || !self.alphas.iter().all(|stop| unit(stop.time))
        {
            return invalid("stop times must be from 0 to 1");
        }
        if !self
            .colors
            .windows(2)
            .all(|pair| pair[0].time < pair[1].time)
            || !self
                .alphas
                .windows(2)
                .all(|pair| pair[0].time < pair[1].time)
        {
            return invalid("stop times must rise from stop to stop");
        }
        if !self
            .colors
            .iter()
            .all(|stop| stop.color.into_iter().all(unit))
            || !self.alphas.iter().all(|stop| unit(stop.alpha))
        {
            return invalid("colors and alphas must be from 0 to 1");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn color(time: f32, color: [f32; 3]) -> ColorStop {
        ColorStop { time, color }
    }

    fn alpha(time: f32, alpha: f32) -> AlphaStop {
        AlphaStop { time, alpha }
    }

    fn sample() -> Gradient {
        Gradient {
            colors: vec![
                color(0.25, [1.0, 0.0, 0.0]),
                color(0.5, [0.0, 1.0, 0.0]),
                color(1.0, [0.0, 0.0, 1.0]),
            ],
            alphas: vec![alpha(0.0, 0.0), alpha(0.5, 1.0)],
        }
    }

    #[test]
    fn colours_and_alphas_mix_on_their_own_times_and_hold_outside() {
        let gradient = sample();
        gradient.validate().unwrap();
        for (time, expected) in [
            (-1.0, [1.0, 0.0, 0.0, 0.0]),
            (0.0, [1.0, 0.0, 0.0, 0.0]),
            (0.25, [1.0, 0.0, 0.0, 0.5]),
            (0.375, [0.5, 0.5, 0.0, 0.75]),
            (0.5, [0.0, 1.0, 0.0, 1.0]),
            (0.75, [0.0, 0.5, 0.5, 1.0]),
            (1.0, [0.0, 0.0, 1.0, 1.0]),
            (2.0, [0.0, 0.0, 1.0, 1.0]),
        ] {
            assert_eq!(gradient.evaluate(time), expected, "at {time}");
        }
        let even = Gradient::between([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(even.evaluate(0.25), [0.75, 0.0, 0.25, 0.75]);
        assert_eq!(Gradient::default().evaluate(0.3), [1.0; 4]);
    }

    #[test]
    fn a_gradient_refuses_wrong_counts_times_and_values() {
        let refused = |edit: &dyn Fn(&mut Gradient), problem: &str| {
            let mut gradient = sample();
            edit(&mut gradient);
            let error = gradient.validate().unwrap_err().to_string();
            assert!(error.contains(problem), "{error}");
        };
        let nine = |index: usize| index as f32 / 8.0;
        refused(&|g| g.colors.truncate(1), "2 to 8 color stops");
        refused(&|g| g.alphas.truncate(1), "2 to 8 alpha stops");
        refused(
            &|g| g.colors = (0..9).map(|i| color(nine(i), [1.0; 3])).collect(),
            "2 to 8 color stops",
        );
        refused(
            &|g| g.alphas = (0..9).map(|i| alpha(nine(i), 1.0)).collect(),
            "2 to 8 alpha stops",
        );
        refused(&|g| g.colors[2].time = 1.5, "from 0 to 1");
        refused(&|g| g.alphas[0].time = f32::NAN, "from 0 to 1");
        refused(&|g| g.colors[1].time = 0.25, "must rise");
        refused(&|g| g.alphas[1].time = 0.0, "must rise");
        refused(&|g| g.colors[0].color[1] = 1.5, "colors and alphas");
        refused(&|g| g.alphas[0].alpha = f32::NAN, "colors and alphas");
        let mut full = sample();
        full.colors = (0..8).map(|i| color(nine(i), [1.0; 3])).collect();
        full.alphas = (0..8).map(|i| alpha(nine(i), 1.0)).collect();
        full.validate().unwrap();
    }

    #[test]
    fn a_saved_gradient_reads_back_and_leaves_out_white_and_opaque() {
        for gradient in [sample(), Gradient::default()] {
            let saved = serde_json::to_string(&gradient).unwrap();
            let read: Gradient = serde_json::from_str(&saved).unwrap();
            assert_eq!(read, gradient);
            assert_eq!(serde_json::to_string(&read).unwrap(), saved);
        }
        assert_eq!(
            serde_json::to_value(Gradient::default()).unwrap(),
            json!({})
        );
        assert_eq!(
            serde_json::to_value(Gradient {
                colors: Gradient::default().colors,
                ..sample()
            })
            .unwrap(),
            json!({"alphas": [{"time": 0.0, "alpha": 0.0}, {"time": 0.5, "alpha": 1.0}]})
        );
        assert!(serde_json::from_value::<Gradient>(json!({"keys": []})).is_err());
    }
}
