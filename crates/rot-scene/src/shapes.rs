//! Blend shape weights: the ones a Mesh Renderer sets, by shape name, and
//! the tracks of a clip that move them.
use crate::{animation::ClipInterpolation, SceneError};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// The most shapes one mesh has, and so the most weights one renderer sets.
pub const MAX_SHAPES: usize = 64;
/// The longest shape name, in bytes.
pub const MAX_SHAPE_NAME_BYTES: usize = 64;
/// How many shapes of one object are drawn at once: those with the largest
/// weights. The rest wait until one of them falls.
pub const MAX_ACTIVE_SHAPES: usize = 8;

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_SHAPE_NAME_BYTES && !name.chars().any(char::is_control)
}

/// A weight from 0 to 1 for each named blend shape of a mesh. One at 0 is
/// not kept, so a renderer whose shapes rest saves as it did without them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeWeights(BTreeMap<String, f32>);

impl ShapeWeights {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The weight of a shape; 0 for one not set.
    pub fn get(&self, name: &str) -> f32 {
        self.0.get(name).copied().unwrap_or(0.0)
    }

    /// Set a weight. 0 removes it.
    pub fn set(&mut self, name: &str, weight: f32) {
        if weight == 0.0 {
            self.0.remove(name);
        } else if let Some(kept) = self.0.get_mut(name) {
            *kept = weight;
        } else {
            self.0.insert(name.to_owned(), weight);
        }
    }

    /// The weights that are not 0, by name.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, f32)> {
        self.0.iter().map(|(name, weight)| (name.as_str(), *weight))
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        if self.0.len() > MAX_SHAPES {
            return Err(invalid(format!(
                "a Mesh Renderer sets at most {MAX_SHAPES} shape weights"
            )));
        }
        for (name, weight) in &self.0 {
            if !valid_name(name) {
                return Err(invalid(format!(
                    "shape name {name:?} needs 1 to {MAX_SHAPE_NAME_BYTES} bytes"
                )));
            }
            if !(0.0..=1.0).contains(weight) {
                return Err(invalid(format!(
                    "shape weight {name:?} must be from 0 to 1"
                )));
            }
        }
        Ok(())
    }
}

impl<S: Into<String>> FromIterator<(S, f32)> for ShapeWeights {
    fn from_iter<I: IntoIterator<Item = (S, f32)>>(weights: I) -> Self {
        Self(
            weights
                .into_iter()
                .filter(|(_, weight)| *weight != 0.0)
                .map(|(name, weight)| (name.into(), weight))
                .collect(),
        )
    }
}

impl Serialize for ShapeWeights {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ShapeWeights {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::<String, f32>::deserialize(deserializer).map(Self::from_iter)
    }
}

/// One node's shape weights in a clip: a track for each name, all with the
/// same keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipShapes {
    pub node: String,
    pub names: Vec<String>,
    pub interpolation: ClipInterpolation,
    pub times: Vec<f32>,
    /// For each key, one weight per name.
    pub values: Vec<Vec<f32>>,
}

impl ClipShapes {
    pub(crate) fn validate(&self, duration: f32) -> Result<(), SceneError> {
        let names = &self.names;
        if self.node.is_empty()
            || self.node.chars().any(char::is_control)
            || names.is_empty()
            || names.len() > MAX_SHAPES
            || !names.iter().all(|name| valid_name(name))
            || (1..names.len()).any(|at| names[..at].contains(&names[at]))
            || self.times.is_empty()
            || self.times.len() != self.values.len()
            || !self
                .times
                .iter()
                .all(|time| time.is_finite() && (0.0..=duration).contains(time))
            || self.times.windows(2).any(|pair| pair[0] >= pair[1])
            || !self.values.iter().all(|key| {
                key.len() == names.len() && key.iter().all(|weight| (0.0..=1.0).contains(weight))
            })
        {
            return Err(invalid("animation clip shape weights are malformed"));
        }
        Ok(())
    }

    /// The weight of the shape at `index` of the names, at a clip time.
    pub fn sample(&self, index: usize, time: f32) -> f32 {
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            return self.values[0][index];
        }
        if time >= self.times[last] {
            return self.values[last][index];
        }
        let next = self.times.partition_point(|key| *key <= time);
        let (a, b) = (self.values[next - 1][index], self.values[next][index]);
        if self.interpolation == ClipInterpolation::Step {
            return a;
        }
        let (t0, t1) = (self.times[next - 1], self.times[next]);
        a + (b - a) * ((time - t0) / (t1 - t0))
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        self.node.capacity()
            + self.names.iter().map(String::capacity).sum::<usize>()
            + self.names.capacity() * size_of::<String>()
            + self.times.capacity() * size_of::<f32>()
            + self.values.capacity() * size_of::<Vec<f32>>()
            + self
                .values
                .iter()
                .map(|key| key.capacity() * size_of::<f32>())
                .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Clip;
    use serde_json::json;

    fn clip(shapes: serde_json::Value) -> Result<Clip, SceneError> {
        Clip::decode(
            &serde_json::to_vec(&json!({
                "format":"rot-clip","version":1,"duration":2.0,"tracks":[],"shapes":shapes
            }))
            .unwrap(),
        )
    }

    fn track(mode: &str) -> serde_json::Value {
        json!({
            "node":"Face","names":["Smile","Blink"],"interpolation":mode,
            "times":[0.5,1.5],"values":[[0.0,1.0],[1.0,0.5]]
        })
    }

    #[test]
    fn a_weight_of_zero_is_not_kept_or_written() {
        let read: ShapeWeights = serde_json::from_str(r#"{"Smile":0.5,"Blink":0.0}"#).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), r#"{"Smile":0.5}"#);
        let mut weights = read.clone();
        weights.set("Blink", 0.0);
        assert_eq!(weights, read);
        weights.set("Smile", 0.0);
        assert!(weights.is_empty());
        assert_eq!(weights.get("Smile"), 0.0);
    }

    #[test]
    fn weights_outside_0_to_1_and_bad_names_are_refused() {
        let check = |name: &str, weight: f32| ShapeWeights::from_iter([(name, weight)]).validate();
        check("Smile", 1.0).unwrap();
        for weight in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            assert!(check("Smile", weight).is_err(), "{weight}");
        }
        for name in ["", "a\nb", &"x".repeat(MAX_SHAPE_NAME_BYTES + 1)] {
            assert!(check(name, 0.5).is_err(), "{name:?}");
        }
        let many = (0..=MAX_SHAPES).map(|at| (at.to_string(), 0.5));
        assert!(ShapeWeights::from_iter(many).validate().is_err());
    }

    #[test]
    fn a_clip_of_weights_alone_decodes_and_samples_by_name() {
        let linear = clip(json!([track("linear")])).unwrap();
        assert!(linear.tracks().is_empty());
        let shapes = &linear.shapes()[0];
        assert_eq!(shapes.sample(0, 0.0), 0.0);
        assert_eq!(shapes.sample(0, 1.0), 0.5);
        assert_eq!(shapes.sample(1, 1.0), 0.75);
        assert_eq!(shapes.sample(1, 2.0), 0.5);
        let step = clip(json!([track("step")])).unwrap();
        assert_eq!(step.shapes()[0].sample(0, 1.4), 0.0);
        assert_eq!(step.shapes()[0].sample(0, 1.5), 1.0);
    }

    #[test]
    fn a_clip_with_bad_weights_or_nothing_at_all_is_refused() {
        assert!(clip(json!([])).is_err());
        assert!(clip(json!([track("linear"), track("linear")])).is_err());
        for (key, bad) in [
            ("node", json!("")),
            ("names", json!(["Smile"])),
            ("names", json!(["Smile", "Smile"])),
            ("times", json!([0.5, 0.5])),
            ("times", json!([0.5, 2.5])),
            ("values", json!([[0.0, 1.0]])),
            ("values", json!([[0.0, 1.0], [1.5, 0.0]])),
            ("more", json!(1)),
        ] {
            let mut track = track("linear");
            track[key] = bad;
            assert!(clip(json!([track])).is_err(), "{key}");
        }
    }
}
