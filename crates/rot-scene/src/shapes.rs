//! Blend shape weights: the ones a Mesh Renderer sets, by shape name, and
//! the tracks of a clip that move them.
use crate::{animation::ClipInterpolation, SceneError};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, sync::Arc};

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

/// The shape weights beside projected renderer rows. No vector is allocated
/// while every shape rests, so scenes without them carry nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeRows(Option<Arc<Vec<Option<Arc<ShapeWeights>>>>>);

impl ShapeRows {
    /// Record a row that plays a shape; rows in between rest.
    pub fn set_row(
        rows: &mut Vec<Option<Arc<ShapeWeights>>>,
        index: usize,
        weights: &ShapeWeights,
    ) {
        if !weights.is_empty() {
            Self::share_row(rows, index, &Arc::new(weights.clone()));
        }
    }

    fn share_row(
        rows: &mut Vec<Option<Arc<ShapeWeights>>>,
        index: usize,
        weights: &Arc<ShapeWeights>,
    ) {
        if rows.len() <= index {
            rows.resize(index + 1, None);
        }
        rows[index] = Some(Arc::clone(weights));
    }

    pub fn new(rows: Vec<Option<Arc<ShapeWeights>>>) -> Self {
        Self(rows.iter().any(Option::is_some).then(|| Arc::new(rows)))
    }

    /// The weights a row plays; none while its shapes rest.
    pub fn row(&self, index: usize) -> Option<&ShapeWeights> {
        self.0.as_deref()?.get(index)?.as_deref()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// These rows with one weight of one row changed, such as the one a
    /// slider holds.
    pub fn with_weight(&self, index: usize, name: &str, weight: f32) -> Self {
        let mut rows = self.0.as_deref().cloned().unwrap_or_default();
        if rows.len() <= index {
            rows.resize(index + 1, None);
        }
        let mut weights = rows[index].as_deref().cloned().unwrap_or_default();
        weights.set(name, weight);
        rows[index] = (!weights.is_empty()).then(|| Arc::new(weights));
        Self::new(rows)
    }

    /// These rows with the weights a running game set over them, by the
    /// component of each row, in the order of `kept` when rows were left out.
    pub fn played(
        &self,
        components: &[String],
        played: &BTreeMap<String, Arc<ShapeWeights>>,
        kept: Option<&[usize]>,
    ) -> Self {
        if self.is_empty() && played.is_empty() {
            return Self::default();
        }
        if played.is_empty() && kept.is_none() {
            return self.clone();
        }
        let mut rows = Vec::new();
        let count = kept.map_or(components.len(), <[usize]>::len);
        for index in 0..count {
            let slot = kept.map_or(index, |kept| kept[index]);
            let authored = self.0.as_deref().and_then(|rows| rows.get(slot)?.as_ref());
            let weights = played.get(&components[slot]).or(authored);
            if let Some(weights) = weights.filter(|weights| !weights.is_empty()) {
                Self::share_row(&mut rows, index, weights);
            }
        }
        Self::new(rows)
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

    use crate::component_scene::{Component, ComponentScene};
    use crate::draw_frame::{ComponentDrawPlan, RuntimeVisualOverrides};

    /// Two cubes, `first` playing a smile.
    fn faces() -> ComponentScene {
        let mut legacy = crate::Scene::empty("faces");
        for id in ["first", "second"] {
            legacy.objects.push(crate::Object::cube(id, None));
        }
        let mut scene = ComponentScene::from_legacy(&crate::Session::new(legacy).unwrap()).unwrap();
        *shapes_of(&mut scene, 0) = [("Smile", 0.5)].into_iter().collect();
        scene
    }

    fn shapes_of(scene: &mut ComponentScene, object: usize) -> &mut ShapeWeights {
        match &mut scene.objects[object].components[0].kind {
            Component::MeshRenderer { shapes, .. } => shapes,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_renderer_saves_its_weights_and_nothing_while_they_rest() {
        let mut scene = faces();
        let json = |scene: &ComponentScene, object: usize| {
            serde_json::to_value(&scene.objects[object].components[0]).unwrap()
        };
        assert_eq!(json(&scene, 0)["shapes"], json!({"Smile": 0.5}));
        assert!(json(&scene, 1).get("shapes").is_none());
        for object in 0..2 {
            assert_eq!(
                serde_json::from_value::<crate::component_scene::ComponentInstance>(json(
                    &scene, object
                ))
                .unwrap(),
                scene.objects[object].components[0]
            );
        }
        scene.validate().unwrap();
        shapes_of(&mut scene, 1).set("Smile", 1.5);
        assert!(scene.validate().is_err(), "a weight above 1 is refused");
    }

    #[test]
    fn draw_rows_follow_the_scene_then_the_running_game() {
        let scene = faces();
        let hierarchy = scene.validate().unwrap();
        let plan = ComponentDrawPlan::new(
            &scene,
            &hierarchy,
            &[("first".to_owned(), 0), ("second".to_owned(), 1)].into(),
            0,
            &Default::default(),
        )
        .unwrap();
        let ids = [0, 1].map(|object| scene.objects[object].components[0].id.clone());
        let rows = |overrides: &RuntimeVisualOverrides| {
            let frame = plan
                .build_frame_with_overrides(
                    &scene,
                    &hierarchy,
                    &[glam::DMat4::IDENTITY; 2],
                    &[glam::DQuat::IDENTITY; 2],
                    overrides,
                )
                .unwrap();
            let rows = frame.hierarchy().unwrap().shape_rows();
            [0, 1].map(|row| rows.row(row).map(|weights| weights.get("Smile")))
        };
        let mut overrides = RuntimeVisualOverrides::default();
        assert_eq!(rows(&overrides), [Some(0.5), None]);
        let set = |weight| Arc::new(ShapeWeights::from_iter([("Smile", weight)]));
        overrides.shapes.insert(ids[1].clone(), set(0.25));
        assert_eq!(rows(&overrides), [Some(0.5), Some(0.25)]);
        overrides.shapes.insert(ids[0].clone(), set(0.0));
        assert_eq!(rows(&overrides), [None, Some(0.25)]);
        // With the first object hidden its row goes and the other moves up.
        overrides.meshes.insert(
            ids[0].clone(),
            crate::draw_frame::MeshRuntimeOverride {
                enabled: Some(false),
                ..Default::default()
            },
        );
        assert_eq!(rows(&overrides), [Some(0.25), None]);
    }

    #[test]
    fn a_held_weight_shows_beside_the_kept_ones() {
        let mut rows = Vec::new();
        ShapeRows::set_row(&mut rows, 1, &[("Smile", 0.5)].into_iter().collect());
        let rows = ShapeRows::new(rows);
        let held = rows.with_weight(1, "Blink", 1.0);
        let row = held.row(1).unwrap();
        assert_eq!((row.get("Smile"), row.get("Blink")), (0.5, 1.0));
        assert!(rows.with_weight(1, "Smile", 0.0).is_empty());
        assert_eq!(
            ShapeRows::default()
                .with_weight(2, "Blink", 1.0)
                .row(2)
                .unwrap()
                .len(),
            1
        );
    }
}
