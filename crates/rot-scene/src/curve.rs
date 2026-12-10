//! A float curve: a script property a creator shapes in the Inspector and a
//! script reads with `evaluate(t)`, like Unity's `AnimationCurve`.

use serde::{Deserialize, Serialize};

use crate::SceneError;

/// Most keys one curve may hold.
pub const MAX_CURVE_KEYS: usize = 64;

/// How a key's value turns into the next key's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveEase {
    /// A steady change.
    #[default]
    Linear,
    /// Starts slowly and speeds up (t²).
    EaseIn,
    /// Starts fast and slows down.
    EaseOut,
    /// Starts and ends gently (3t² − 2t³).
    Smooth,
    /// Holds, then jumps at the next key.
    Step,
}

impl CurveEase {
    pub const ALL: [Self; 5] = [
        Self::Linear,
        Self::EaseIn,
        Self::EaseOut,
        Self::Smooth,
        Self::Step,
    ];

    /// The saved word, which scripts and MCP use too.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::EaseIn => "ease_in",
            Self::EaseOut => "ease_out",
            Self::Smooth => "smooth",
            Self::Step => "step",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ease| ease.name() == name)
    }

    /// Where a fraction of the way through the stretch lands.
    pub fn shape(self, fraction: f64) -> f64 {
        let t = fraction.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => t * (2.0 - t),
            Self::Smooth => t * t * (3.0 - 2.0 * t),
            Self::Step => 0.0,
        }
    }

    fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// A value at a time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveKey {
    pub time: f64,
    pub value: f64,
    /// Shapes the stretch from this key to the next.
    #[serde(default, skip_serializing_if = "CurveEase::is_linear")]
    pub ease: CurveEase,
}

impl CurveKey {
    pub fn new(time: f64, value: f64, ease: CurveEase) -> Self {
        Self { time, value, ease }
    }
}

/// One to [`MAX_CURVE_KEYS`] keys with strictly rising times. Before the
/// first key the curve holds its value, and after the last key the last's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub keys: Vec<CurveKey>,
}

/// A starting shape: from 0,0 to 1,1, or 1 throughout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurvePreset {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Constant,
}

impl CurvePreset {
    pub const ALL: [Self; 5] = [
        Self::Linear,
        Self::EaseIn,
        Self::EaseOut,
        Self::EaseInOut,
        Self::Constant,
    ];

    /// The word a script declares it with.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::EaseIn => "ease_in",
            Self::EaseOut => "ease_out",
            Self::EaseInOut => "ease_in_out",
            Self::Constant => "constant",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    pub fn curve(self) -> Curve {
        let rise = |ease| Curve {
            keys: vec![
                CurveKey::new(0.0, 0.0, ease),
                CurveKey::new(1.0, 1.0, CurveEase::Linear),
            ],
        };
        match self {
            Self::Linear => rise(CurveEase::Linear),
            Self::EaseIn => rise(CurveEase::EaseIn),
            Self::EaseOut => rise(CurveEase::EaseOut),
            Self::EaseInOut => rise(CurveEase::Smooth),
            Self::Constant => Curve {
                keys: vec![
                    CurveKey::new(0.0, 1.0, CurveEase::Linear),
                    CurveKey::new(1.0, 1.0, CurveEase::Linear),
                ],
            },
        }
    }
}

impl Curve {
    /// The value at a time: the first key's before it, the last key's after
    /// it, and between two keys on its way by the first key's ease.
    pub fn evaluate(&self, time: f64) -> f64 {
        let next = self.keys.partition_point(|key| key.time <= time);
        let Some(from) = next.checked_sub(1).and_then(|index| self.keys.get(index)) else {
            return self.keys.first().map_or(0.0, |key| key.value);
        };
        let Some(to) = self.keys.get(next) else {
            return from.value;
        };
        let amount = from.ease.shape((time - from.time) / (to.time - from.time));
        from.value + (to.value - from.value) * amount
    }

    /// The last key's time.
    pub fn duration(&self) -> f64 {
        self.keys.last().map_or(0.0, |key| key.time)
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        if !(1..=MAX_CURVE_KEYS).contains(&self.keys.len()) {
            return Err(SceneError::Invalid(format!(
                "property curve needs 1 to {MAX_CURVE_KEYS} keys"
            )));
        }
        if !self
            .keys
            .iter()
            .all(|key| key.time.is_finite() && key.value.is_finite())
        {
            return Err(SceneError::Invalid(
                "property curve keys must be finite".into(),
            ));
        }
        if !self.keys.windows(2).all(|pair| pair[0].time < pair[1].time) {
            return Err(SceneError::Invalid(
                "property curve key times must rise from key to key".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PropertyValue;
    use serde_json::json;

    fn two(ease: CurveEase) -> Curve {
        Curve {
            keys: vec![
                CurveKey::new(1.0, 2.0, ease),
                CurveKey::new(3.0, 6.0, CurveEase::Linear),
            ],
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn a_curve_evaluates_at_between_and_outside_its_keys_for_each_ease() {
        // Halfway between keys at times 1 and 3, values 2 and 6.
        let halfway = [
            (CurveEase::Linear, 4.0),
            (CurveEase::EaseIn, 2.0 + 4.0 * 0.25),
            (CurveEase::EaseOut, 2.0 + 4.0 * 0.75),
            (CurveEase::Smooth, 4.0),
            (CurveEase::Step, 2.0),
        ];
        for (ease, expected) in halfway {
            let curve = two(ease);
            assert!(near(curve.evaluate(2.0), expected), "{ease:?} halfway");
            // At the keys.
            assert!(near(curve.evaluate(1.0), 2.0), "{ease:?} first key");
            assert!(near(curve.evaluate(3.0), 6.0), "{ease:?} last key");
            // Outside: the end values hold.
            assert!(near(curve.evaluate(-10.0), 2.0), "{ease:?} before");
            assert!(near(curve.evaluate(99.0), 6.0), "{ease:?} after");
            assert!(near(curve.duration(), 3.0));
        }
        // A quarter of the way tells ease in, ease out and smooth apart.
        let quarter = |ease| two(ease).evaluate(1.5);
        assert!(near(quarter(CurveEase::Linear), 3.0));
        assert!(near(quarter(CurveEase::EaseIn), 2.0 + 4.0 * 0.0625));
        assert!(near(quarter(CurveEase::EaseOut), 2.0 + 4.0 * 0.4375));
        assert!(near(quarter(CurveEase::Smooth), 2.0 + 4.0 * 0.15625));
        assert!(near(quarter(CurveEase::Step), 2.0));
        // Just before the next key a step still holds.
        assert!(near(two(CurveEase::Step).evaluate(2.999), 2.0));
        // Three keys: each stretch uses its own first key's ease.
        let three = Curve {
            keys: vec![
                CurveKey::new(0.0, 0.0, CurveEase::Step),
                CurveKey::new(1.0, 1.0, CurveEase::Linear),
                CurveKey::new(2.0, 3.0, CurveEase::Linear),
            ],
        };
        assert!(near(three.evaluate(0.5), 0.0));
        assert!(near(three.evaluate(1.5), 2.0));
        // One key is a constant.
        let one = Curve {
            keys: vec![CurveKey::new(0.5, 7.0, CurveEase::EaseIn)],
        };
        for t in [-1.0, 0.5, 2.0] {
            assert!(near(one.evaluate(t), 7.0));
        }
        assert!(near(one.duration(), 0.5));
        // Presets: rising from 0,0 to 1,1, or 1 throughout.
        for preset in CurvePreset::ALL {
            let curve = preset.curve();
            curve.validate().unwrap();
            assert_eq!(CurvePreset::from_name(preset.name()), Some(preset));
            let end = if preset == CurvePreset::Constant {
                1.0
            } else {
                0.0
            };
            assert!(near(curve.evaluate(0.0), end), "{preset:?}");
            assert!(near(curve.evaluate(1.0), 1.0), "{preset:?}");
            assert!(near(curve.duration(), 1.0));
        }
        assert!(near(CurvePreset::EaseOut.curve().evaluate(0.5), 0.75));
    }

    #[test]
    fn a_curve_refuses_no_keys_too_many_unsorted_equal_and_non_finite() {
        let keys = |count: usize| Curve {
            keys: (0..count)
                .map(|i| CurveKey::new(i as f64, 0.0, CurveEase::Linear))
                .collect(),
        };
        keys(1).validate().unwrap();
        keys(MAX_CURVE_KEYS).validate().unwrap();
        for count in [0, MAX_CURVE_KEYS + 1] {
            let error = keys(count).validate().unwrap_err().to_string();
            assert!(error.contains("1 to 64 keys"), "{error}");
        }
        let unsorted = Curve {
            keys: vec![
                CurveKey::new(1.0, 0.0, CurveEase::Linear),
                CurveKey::new(0.0, 0.0, CurveEase::Linear),
            ],
        };
        let equal = Curve {
            keys: vec![
                CurveKey::new(1.0, 0.0, CurveEase::Linear),
                CurveKey::new(1.0, 2.0, CurveEase::Linear),
            ],
        };
        for curve in [unsorted, equal] {
            let error = curve.validate().unwrap_err().to_string();
            assert!(error.contains("must rise"), "{error}");
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for key in [
                CurveKey::new(bad, 0.0, CurveEase::Linear),
                CurveKey::new(0.0, bad, CurveEase::Linear),
            ] {
                let error = Curve { keys: vec![key] }
                    .validate()
                    .unwrap_err()
                    .to_string();
                assert!(error.contains("finite"), "{error}");
            }
        }
        // The property value checks its curve.
        assert!(PropertyValue::Curve(keys(0)).validate().is_err());
        PropertyValue::Curve(keys(2)).validate().unwrap();
    }

    #[test]
    fn a_saved_curve_round_trips_to_the_same_bytes() {
        let value = PropertyValue::Curve(Curve {
            keys: vec![
                CurveKey::new(0.0, 0.0, CurveEase::EaseIn),
                CurveKey::new(0.5, 1.25, CurveEase::Step),
                CurveKey::new(1.0, -1.0, CurveEase::Linear),
            ],
        });
        let bytes = serde_json::to_string(&value).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&bytes).unwrap(),
            json!({"type": "curve", "value": {"keys": [
                {"time": 0.0, "value": 0.0, "ease": "ease_in"},
                {"time": 0.5, "value": 1.25, "ease": "step"},
                {"time": 1.0, "value": -1.0}
            ]}})
        );
        let read: PropertyValue = serde_json::from_str(&bytes).unwrap();
        assert_eq!(read, value);
        assert_eq!(serde_json::to_string(&read).unwrap(), bytes);
        // Its own kind.
        assert!(value.same_kind(&PropertyValue::Curve(CurvePreset::Linear.curve())));
        assert!(!value.same_kind(&PropertyValue::NumberList(Vec::new())));
        // An unknown ease or field is refused.
        for bad in [
            json!({"type": "curve", "value": {"keys": [{"time": 0, "value": 0, "ease": "bounce"}]}}),
            json!({"type": "curve", "value": {"keys": [{"time": 0, "value": 0, "tangent": 1}]}}),
            json!({"type": "curve", "value": [[0, 0]]}),
        ] {
            assert!(serde_json::from_value::<PropertyValue>(bad).is_err());
        }
    }
}
