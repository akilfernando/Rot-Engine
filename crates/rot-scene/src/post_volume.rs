//! Post Process Volume: a box, or the whole scene, that overrides chosen
//! post-processing values while a camera is inside it and blends them in
//! as the camera approaches.
use crate::audio_zone::{blend_weight, box_distance};
use crate::post_effects::{
    check_value, choice_value, post_groups, PostField, PostKind, PostValue, POST_FIELDS,
};
use crate::{PostProcess, SceneError};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::sync::Arc;

/// The volume sits at its object's position and turns and scales with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PostProcessVolume {
    /// Applies everywhere, with no box.
    pub global: bool,
    /// Full width, height and depth of the box.
    pub size: [f32; 3],
    /// How far outside the box the values blend back to the scene's own.
    pub blend_distance: f32,
    /// How much of the change applies inside, 0 to 1.
    pub weight: f32,
    /// Where volumes overlap, the highest applies last.
    pub priority: i32,
    /// Only the overridden values, shaped like `post_process`.
    pub overrides: PostOverrides,
}

impl Default for PostProcessVolume {
    fn default() -> Self {
        Self {
            global: false,
            size: [10.0, 5.0, 10.0],
            blend_distance: 2.0,
            weight: 1.0,
            priority: 0,
            overrides: PostOverrides::default(),
        }
    }
}

/// Whether a volume may override this value. Anti-aliasing picks the view's
/// sample count and the lookup texture is one per scene.
pub fn overridable(field: &PostField) -> bool {
    !matches!(field.kind, PostKind::Texture)
        && !(field.group.is_empty() && field.name == "anti_aliasing")
}

/// Overridden values as `(index into POST_FIELDS, value)`, in table order,
/// and a Screen Color Shader of their own. Saved as
/// `{"grading": {"saturation": 0.2}, "screen_color": "fn screen_color..."}`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PostOverrides(Vec<(usize, PostValue)>, Vec<String>, Option<Arc<str>>);

/// The name a Screen Color Shader is saved under among the overrides.
pub const SCREEN_COLOR: &str = "screen_color";

impl PostOverrides {
    pub fn iter(&self) -> impl Iterator<Item = (&'static PostField, &PostValue)> {
        self.0
            .iter()
            .map(|(index, value)| (&POST_FIELDS[*index], value))
    }

    /// Whether no value is overridden. A Screen Color Shader is not a
    /// value: it replaces the scene's shader and does not blend.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The WGSL source that replaces the scene's Screen Color Shader.
    pub fn screen_color(&self) -> Option<&Arc<str>> {
        self.2.as_ref()
    }

    pub fn set_screen_color(&mut self, source: Option<Arc<str>>) {
        self.2 = source;
    }

    pub fn screen_color_mut(&mut self) -> &mut Option<Arc<str>> {
        &mut self.2
    }

    /// Why a name read from a file cannot be overridden, if one was refused.
    /// Kept so validation names it; such a scene does not load or save.
    pub fn refused(&self) -> Option<&str> {
        self.1.first().map(String::as_str)
    }

    /// The overridden value for the field at `index` in [`POST_FIELDS`].
    pub fn get(&self, index: usize) -> Option<&PostValue> {
        self.0
            .iter()
            .find(|(field, _)| *field == index)
            .map(|(_, value)| value)
    }

    /// Override the field at `index`, or stop overriding it with `None`.
    pub fn set(&mut self, index: usize, value: Option<PostValue>) {
        let at = self.0.partition_point(|(field, _)| *field < index);
        let present = self.0.get(at).is_some_and(|(field, _)| *field == index);
        match (value, present) {
            (Some(value), true) => self.0[at].1 = value,
            (Some(value), false) => self.0.insert(at, (index, value)),
            (None, true) => {
                self.0.remove(at);
            }
            (None, false) => {}
        }
    }

    /// Read a map shaped like `post_process`. An unknown name is kept as
    /// a refusal for validation to report by name.
    pub fn from_json(map: &Map<String, Value>) -> Self {
        let mut values = Vec::new();
        let mut refused = Vec::new();
        let mut screen_color = None;
        let mut read = |path: &str, value: &Value| match read_value(path, value) {
            Ok(value) => values.push(value),
            Err(error) => refused.push(error),
        };
        for (key, value) in map {
            if key == SCREEN_COLOR {
                match value {
                    Value::String(source) => screen_color = Some(Arc::from(source.as_str())),
                    Value::Null => {}
                    // Kept as a refusal, as an unknown name is.
                    _ => read(SCREEN_COLOR, value),
                }
            } else if post_groups().any(|group| group == key) {
                let Value::Object(group) = value else {
                    read(key, value);
                    continue;
                };
                for (name, value) in group {
                    read(&format!("{key}.{name}"), value);
                }
            } else {
                read(key, value);
            }
        }
        values.sort_by_key(|(index, _)| *index);
        Self(values, refused, screen_color)
    }

    pub fn to_json(&self) -> Map<String, Value> {
        let mut map = Map::new();
        for (field, value) in self.iter() {
            let value = match value {
                // The number as written, not its nearest `f64`: 0.2 saves as 0.2.
                PostValue::Number(number) => number
                    .to_string()
                    .parse::<f64>()
                    .ok()
                    .and_then(serde_json::Number::from_f64)
                    .map_or(Value::Null, Value::Number),
                PostValue::Toggle(on) => Value::Bool(*on),
                PostValue::Choice(name) => Value::String((*name).into()),
                PostValue::Texture(texture) => texture.clone().map_or(Value::Null, Value::String),
            };
            if field.group.is_empty() {
                map.insert(field.name.into(), value);
            } else if let Value::Object(group) = map
                .entry(field.group)
                .or_insert_with(|| Value::Object(Map::new()))
            {
                group.insert(field.name.into(), value);
            }
        }
        if let Some(source) = &self.2 {
            map.insert(SCREEN_COLOR.into(), Value::String(source.as_ref().into()));
        }
        map
    }
}

fn read_value(path: &str, value: &Value) -> Result<(usize, PostValue), String> {
    if path == SCREEN_COLOR {
        return Err(format!("{SCREEN_COLOR} must be WGSL source text or null"));
    }
    let Some(index) = POST_FIELDS.iter().position(|field| field.path() == path) else {
        return Err(format!("{path} is not a post-processing value"));
    };
    let field = &POST_FIELDS[index];
    // A value of the wrong kind is kept so validation names what it takes.
    let read = match (field.kind, value) {
        (PostKind::Texture, Value::String(id)) => PostValue::Texture(Some(id.clone())),
        (PostKind::Texture, Value::Null) => PostValue::Texture(None),
        (PostKind::Choice(_), Value::String(name)) => {
            choice_value(field, name).unwrap_or(PostValue::Choice(""))
        }
        (_, Value::Number(number)) => {
            PostValue::Number(number.as_f64().map_or(f32::NAN, |number| number as f32))
        }
        (_, Value::Bool(on)) => PostValue::Toggle(*on),
        _ => PostValue::Choice(""),
    };
    Ok((index, read))
}

impl Serialize for PostOverrides {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PostOverrides {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = Map::<String, Value>::deserialize(deserializer)?;
        Ok(Self::from_json(&map))
    }
}

impl PostProcessVolume {
    pub const MAX_SIZE: f32 = 10_000.0;
    pub const MAX_BLEND: f32 = 1_000.0;
    pub const PRIORITY: std::ops::RangeInclusive<i32> = -1000..=1000;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "Post Process Volume {component_id} {what}"
            )))
        };
        if self
            .size
            .iter()
            .any(|axis| !(*axis > 0.0 && *axis <= Self::MAX_SIZE))
        {
            return invalid("size must be above 0 and at most 10000 on each axis.");
        }
        if !(0.0..=Self::MAX_BLEND).contains(&self.blend_distance) {
            return invalid("blend distance must be between 0 and 1000.");
        }
        if !(0.0..=1.0).contains(&self.weight) {
            return invalid("weight must be between 0 and 1.");
        }
        if !Self::PRIORITY.contains(&self.priority) {
            return invalid("priority must be between -1000 and 1000.");
        }
        self.overrides.check().or_else(|error| invalid(&error))
    }
}

impl PostOverrides {
    /// Why these overrides are not allowed, as the end of a sentence that
    /// names their owner: a name that is not a value, one set for the whole
    /// scene, or a value out of its range.
    pub fn check(&self) -> Result<(), String> {
        if let Some(error) = self.refused() {
            return Err(format!("override {error}."));
        }
        if let Some(source) = &self.2 {
            crate::validate_screen_color_size(source)
                .map_err(|_| format!("override {SCREEN_COLOR} exceeds 8 KiB."))?;
        }
        for (field, value) in self.iter() {
            if !overridable(field) {
                return Err(format!(
                    "cannot override {}; it is set for the whole scene.",
                    field.path()
                ));
            }
            if let Err(error) = check_value(field, value) {
                return Err(format!("override {error}."));
            }
        }
        let stops = |name: &str| match self.get(index_of(name)) {
            Some(PostValue::Number(stops)) => Some(*stops),
            _ => None,
        };
        if let (Some(min), Some(max)) = (
            stops("auto_exposure.min_stops"),
            stops("auto_exposure.max_stops"),
        ) {
            if min > max {
                return Err("override auto_exposure.min_stops must not exceed max_stops.".into());
            }
        }
        Ok(())
    }
}

/// A volume as one frame places it.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeFrame {
    pub volume: PostProcessVolume,
    /// The object's world transform.
    pub world: DMat4,
}

impl VolumeFrame {
    /// How much of the volume's change applies with the eye at `eye`:
    /// Weight inside, falling to 0 at Blend Distance outside, and Weight
    /// everywhere for a Global volume.
    pub fn weight(&self, eye: DVec3) -> f64 {
        let weight = f64::from(self.volume.weight);
        if self.volume.global {
            weight
        } else {
            weight
                * blend_weight(
                    box_distance(self.world, self.volume.size, eye),
                    self.volume.blend_distance,
                )
        }
    }
}

/// The Screen Color Shader of the volume a camera at `eye` is inside with
/// the highest Priority, a local one before a Global one at equal Priority:
/// it replaces the scene's, with no blending. None outside every volume
/// that has one.
pub fn screen_color_at(volumes: &[VolumeFrame], eye: DVec3) -> Option<&Arc<str>> {
    volumes
        .iter()
        .enumerate()
        .filter(|(_, frame)| {
            let volume = &frame.volume;
            volume.overrides.screen_color().is_some()
                && volume.weight > 0.0
                && (volume.global || box_distance(frame.world, volume.size, eye) <= 0.0)
        })
        .max_by_key(|&(order, frame)| (frame.volume.priority, !frame.volume.global, order))
        .and_then(|(_, frame)| frame.volume.overrides.screen_color())
}

/// Effects that fade in from no strength when a volume turns them on, by
/// their switch and the value that sets their strength.
const FADES: [(&str, &str); 4] = [
    ("ssao.enabled", "ssao.intensity"),
    ("bloom.enabled", "bloom.intensity"),
    ("depth_of_field.enabled", "depth_of_field.blur"),
    ("screen_reflections.enabled", "screen_reflections.intensity"),
];

fn index_of(path: &str) -> usize {
    POST_FIELDS
        .iter()
        .position(|field| field.path() == path)
        .expect("a post-processing value")
}

/// The post-processing a camera at `eye` sees: `base` (the scene's own, or
/// what a script set) with every volume that reaches the eye applied, lowest
/// Priority first and Global before local at equal Priority. None when no
/// volume reaches the eye, so the scene's own settings pass through.
pub fn resolve(base: &PostProcess, volumes: &[VolumeFrame], eye: DVec3) -> Option<PostProcess> {
    let mut reaching: Vec<(i32, bool, usize, f64)> = volumes
        .iter()
        .enumerate()
        .filter_map(|(order, volume)| {
            let weight = volume.weight(eye);
            (weight > 0.0).then_some((volume.volume.priority, !volume.volume.global, order, weight))
        })
        .collect();
    if reaching.is_empty() {
        return None;
    }
    reaching.sort_by_key(|&(priority, local, order, _)| (priority, local, order));
    let mut post = base.clone();
    for (_, _, order, weight) in reaching {
        blend(&mut post, &volumes[order].volume.overrides, weight);
    }
    Some(post)
}

/// Move `post` toward its values with `overrides` applied by `weight`.
/// Numbers blend; the tonemapper and on/off values switch at half weight;
/// an effect turned on fades in from strength 0, one turned off fades out.
pub(crate) fn blend(post: &mut PostProcess, overrides: &PostOverrides, weight: f64) {
    if overrides.is_empty() {
        return;
    }
    let full = weight >= 1.0;
    let weight = weight.min(1.0) as f32;
    let mut target = post.clone();
    for (field, value) in overrides.iter().filter(|(field, _)| overridable(field)) {
        (field.set)(&mut target, value.clone());
    }
    let ae = &mut target.auto_exposure;
    if ae.min_stops > ae.max_stops {
        // The limit the volume sets holds; the other moves to meet it.
        if overrides.get(index_of("auto_exposure.min_stops")).is_some() {
            ae.max_stops = ae.min_stops;
        } else {
            ae.min_stops = ae.max_stops;
        }
    }
    let mut fading_out = Vec::new();
    for (switch, strength) in FADES {
        let (switch, strength) = (
            &POST_FIELDS[index_of(switch)],
            &POST_FIELDS[index_of(strength)],
        );
        match ((switch.get)(post), (switch.get)(&target)) {
            (PostValue::Toggle(false), PostValue::Toggle(true)) => {
                (switch.set)(post, PostValue::Toggle(true));
                (strength.set)(post, PostValue::Number(0.0));
            }
            (PostValue::Toggle(true), PostValue::Toggle(false)) => {
                (switch.set)(&mut target, PostValue::Toggle(true));
                (strength.set)(&mut target, PostValue::Number(0.0));
                fading_out.push(switch);
            }
            _ => {}
        }
    }
    for field in POST_FIELDS.iter().filter(|field| overridable(field)) {
        match ((field.get)(post), (field.get)(&target)) {
            (PostValue::Number(from), PostValue::Number(to)) if from != to => {
                let value = if full {
                    to
                } else if let PostKind::Number { min, max } = field.kind {
                    (from + (to - from) * weight).clamp(min, max)
                } else {
                    to
                };
                (field.set)(post, PostValue::Number(value));
            }
            (from, to) if from != to && weight >= 0.5 => (field.set)(post, to),
            _ => {}
        }
    }
    if full {
        for switch in fading_out {
            (switch.set)(post, PostValue::Toggle(false));
        }
    }
    let ae = &mut post.auto_exposure;
    if ae.min_stops > ae.max_stops {
        ae.min_stops = ae.max_stops;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;
    use serde_json::json;

    fn volume(overrides: Value) -> PostProcessVolume {
        PostProcessVolume {
            size: [4.0, 4.0, 4.0],
            blend_distance: 2.0,
            overrides: serde_json::from_value(overrides).unwrap(),
            ..Default::default()
        }
    }

    fn at(volume: PostProcessVolume, position: [f64; 3]) -> VolumeFrame {
        VolumeFrame {
            volume,
            world: DMat4::from_translation(DVec3::from_array(position)),
        }
    }

    fn grey() -> PostProcessVolume {
        volume(json!({"grading": {"saturation": 0.0}}))
    }

    #[test]
    fn outside_every_volume_the_scene_passes_through() {
        let base = PostProcess::default();
        let volumes = [at(grey(), [0.0; 3])];
        assert_eq!(resolve(&base, &volumes, DVec3::new(4.0, 0.0, 0.0)), None);
        assert_eq!(resolve(&base, &volumes, DVec3::new(50.0, 0.0, 0.0)), None);
        assert_eq!(resolve(&base, &[], DVec3::ZERO), None);
        let off = PostProcessVolume {
            weight: 0.0,
            global: true,
            ..grey()
        };
        assert_eq!(resolve(&base, &[at(off, [0.0; 3])], DVec3::ZERO), None);
        let inside = resolve(&base, &volumes, DVec3::ZERO).unwrap();
        assert_eq!(inside.grading.saturation, 0.0);
        assert_eq!(
            PostProcess {
                grading: base.grading,
                ..inside.clone()
            },
            base,
            "nothing else changes"
        );
    }

    #[test]
    fn halfway_through_the_blend_distance_is_halfway_for_a_turned_and_scaled_box() {
        let turned = VolumeFrame {
            volume: grey(),
            world: DMat4::from_scale_rotation_translation(
                DVec3::new(2.0, 1.0, 1.0),
                DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
                DVec3::new(10.0, 0.0, 0.0),
            ),
        };
        let base = PostProcess::default();
        let saturation = |point: DVec3| {
            resolve(&base, std::slice::from_ref(&turned), point)
                .map_or(base.grading.saturation, |post| post.grading.saturation)
        };
        // Local X (4 wide, scaled to 8) lies along world Z: the face is at z 4.
        assert_eq!(saturation(DVec3::new(10.0, 0.0, 3.9)), 0.0);
        assert!((saturation(DVec3::new(10.0, 0.0, 5.0)) - 0.5).abs() < 1e-6);
        // Local Z (4 deep, unscaled) lies along world X: the face is at x 12.
        assert!((saturation(DVec3::new(13.0, 0.0, 0.0)) - 0.5).abs() < 1e-6);
        assert_eq!(saturation(DVec3::new(10.0, 0.0, 6.0)), 1.0);
    }

    #[test]
    fn overlaps_follow_priority_and_weight_scales_the_change() {
        let base = PostProcess::default();
        let low = at(volume(json!({"grading": {"saturation": 0.2}})), [0.0; 3]);
        let high = at(
            PostProcessVolume {
                priority: 5,
                ..volume(json!({"grading": {"saturation": 1.8}}))
            },
            [1.0, 0.0, 0.0],
        );
        let point = DVec3::new(0.5, 0.0, 0.0);
        for order in [[low.clone(), high.clone()], [high.clone(), low.clone()]] {
            assert_eq!(
                resolve(&base, &order, point).unwrap().grading.saturation,
                1.8
            );
        }
        let half = at(
            PostProcessVolume {
                weight: 0.5,
                ..grey()
            },
            [0.0; 3],
        );
        assert_eq!(
            resolve(&base, &[half], DVec3::ZERO)
                .unwrap()
                .grading
                .saturation,
            0.5
        );
    }

    #[test]
    fn a_global_volume_applies_everywhere_under_local_ones() {
        let base = PostProcess::default();
        let global = at(
            PostProcessVolume {
                global: true,
                ..volume(json!({"grading": {"saturation": 0.4, "contrast": 1.5}}))
            },
            [0.0; 3],
        );
        let local = at(volume(json!({"grading": {"saturation": 1.6}})), [0.0; 3]);
        let far = resolve(&base, &[local.clone(), global.clone()], DVec3::splat(1e4)).unwrap();
        assert_eq!(far.grading.saturation, 0.4);
        assert_eq!(far.grading.contrast, 1.5);
        let inside = resolve(&base, &[local, global], DVec3::ZERO).unwrap();
        assert_eq!(inside.grading.saturation, 1.6, "local applies last");
        assert_eq!(inside.grading.contrast, 1.5);
    }

    #[test]
    fn effects_fade_choices_switch_halfway_and_exposure_limits_stay_ordered() {
        let base = PostProcess::default();
        let bloom = at(
            volume(json!({
                "bloom": {"enabled": true, "intensity": 1.0},
                "grading": {"tonemapper": "reinhard"},
                "auto_exposure": {"enabled": true, "min_stops": 4.0}
            })),
            [0.0; 3],
        );
        let at_x = |x: f64| resolve(&base, std::slice::from_ref(&bloom), DVec3::new(x, 0.0, 0.0));
        // Three quarters of the way out: weight 0.25.
        let edge = at_x(3.5).unwrap();
        assert!(edge.bloom.enabled);
        assert!(
            (edge.bloom.intensity - 0.25).abs() < 1e-6,
            "{}",
            edge.bloom.intensity
        );
        assert_eq!(edge.grading.tonemapper, crate::Tonemapper::PbrNeutral);
        assert!(!edge.auto_exposure.enabled);
        let middle = at_x(3.0).unwrap();
        assert!((middle.bloom.intensity - 0.5).abs() < 1e-6);
        assert_eq!(middle.grading.tonemapper, crate::Tonemapper::Reinhard);
        assert!(middle.auto_exposure.enabled);
        let inside = at_x(0.0).unwrap();
        assert_eq!(inside.bloom.intensity, 1.0);
        for post in [&edge, &middle, &inside] {
            assert!(
                post.auto_exposure.min_stops <= post.auto_exposure.max_stops,
                "{:?}",
                post.auto_exposure
            );
            assert_eq!(crate::post_effects::check(post), Ok(()));
        }
        assert_eq!(inside.auto_exposure.min_stops, 4.0);
        assert_eq!(inside.auto_exposure.max_stops, 4.0);

        // Turned off: fades out and is off only fully inside.
        let lit = PostProcess {
            bloom: crate::BloomSettings {
                enabled: true,
                intensity: 0.8,
                ..Default::default()
            },
            ..Default::default()
        };
        let dark = at(volume(json!({"bloom": {"enabled": false}})), [0.0; 3]);
        let fade = |x: f64| resolve(&lit, std::slice::from_ref(&dark), DVec3::new(x, 0.0, 0.0));
        let near = fade(3.0).unwrap();
        assert!(near.bloom.enabled);
        assert!((near.bloom.intensity - 0.4).abs() < 1e-6);
        assert!(!fade(0.0).unwrap().bloom.enabled);
    }

    #[test]
    fn screen_reflections_fade_in_with_their_strength() {
        let saved = json!({"screen_reflections": {"enabled": true, "distance": 30.0}});
        let wet = at(volume(saved.clone()), [0.0; 3]);
        assert_eq!(serde_json::to_value(&wet.volume.overrides).unwrap(), saved);
        let base = PostProcess::default();
        let at_x = |x: f64| {
            resolve(&base, std::slice::from_ref(&wet), DVec3::new(x, 0.0, 0.0))
                .map(|post| post.screen_reflections)
        };
        let edge = at_x(3.5).unwrap();
        assert!(edge.enabled, "on from the edge, at none of its strength");
        assert!((edge.intensity - 0.25).abs() < 1e-6, "{edge:?}");
        assert!((edge.distance - 22.5).abs() < 1e-4, "{edge:?}");
        assert_eq!(at_x(0.0).unwrap().intensity, 1.0);
        assert_eq!(at_x(9.0), None, "outside the scene's own settings stay");
    }

    #[test]
    fn motion_blur_blends_in_by_weight_and_its_quality_switches_halfway() {
        let base = PostProcess::default();
        let saved = json!({"motion_blur": {"strength": 0.8, "quality": "high"}});
        let blur = at(volume(saved.clone()), [0.0; 3]);
        assert_eq!(
            serde_json::to_value(&blur.volume.overrides).unwrap(),
            saved,
            "saved by name"
        );
        blur.volume.validate("v").unwrap();
        let at_x = |x: f64| resolve(&base, std::slice::from_ref(&blur), DVec3::new(x, 0.0, 0.0));
        // Weight 0.25 three quarters of the way out, 0.5 halfway.
        let edge = at_x(3.5).unwrap().motion_blur;
        assert!((edge.strength - 0.2).abs() < 1e-6, "{edge:?}");
        assert_eq!(edge.quality, crate::post_effects::MotionBlurQuality::Medium);
        let middle = at_x(3.0).unwrap().motion_blur;
        assert!((middle.strength - 0.4).abs() < 1e-6, "{middle:?}");
        assert_eq!(middle.quality, crate::post_effects::MotionBlurQuality::High);
        assert_eq!(at_x(0.0).unwrap().motion_blur.strength, 0.8);
        let error = volume(json!({"motion_blur": {"strength": 2.0}}))
            .validate("v")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("motion_blur.strength must be a number from 0 to 1"),
            "{error}"
        );
    }

    #[test]
    fn a_scene_without_volumes_saves_byte_for_byte_and_one_with_a_volume_round_trips() {
        use crate::component_scene::{Component, ComponentInstance, ComponentScene};
        // Example scenes the editor wrote save to the same bytes.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content");
        let mut identical = Vec::new();
        for dir in std::fs::read_dir(&root).unwrap() {
            let dir = dir.unwrap().path();
            for file in std::fs::read_dir(&dir).into_iter().flatten() {
                let path = file.unwrap().path();
                if !path.to_string_lossy().ends_with(".scene.json") {
                    continue;
                }
                let source = std::fs::read(&path).unwrap();
                if String::from_utf8_lossy(&source).contains("post_process_volume") {
                    continue;
                }
                let Ok(scene) = ComponentScene::read_json(source.as_slice()) else {
                    continue;
                };
                let mut saved = Vec::new();
                scene.write_json(&mut saved).unwrap();
                if saved.trim_ascii_end() == source.trim_ascii_end() {
                    identical.push(path);
                }
            }
        }
        assert!(identical.len() >= 7, "{identical:?}");
        let path = root.join("graded-look/graded.scene.json");
        let scene = ComponentScene::read_json(std::fs::read(path).unwrap().as_slice()).unwrap();
        let mut with_volume = scene.clone();
        with_volume.objects[0].components.push(ComponentInstance {
            id: "cellar-look".into(),
            enabled: true,
            kind: Component::PostProcessVolume(volume(
                json!({"grading": {"saturation": 0.2}, "bloom": {"enabled": true}}),
            )),
        });
        with_volume.validate().unwrap();
        let mut saved = Vec::new();
        with_volume.write_json(&mut saved).unwrap();
        let text = String::from_utf8(saved.clone()).unwrap();
        assert!(text.contains("\"saturation\": 0.2"), "{text}");
        assert_eq!(
            ComponentScene::read_json(saved.as_slice()).unwrap(),
            with_volume
        );

        // A frame carries enabled volumes where their objects are.
        let frame =
            crate::ComponentDrawPlan::build_initial_frame(&with_volume, 1, &Default::default())
                .unwrap();
        let volumes = frame.hierarchy().unwrap().post_volumes();
        assert_eq!(volumes.len(), 1);
        assert_eq!(volumes[0].world.w_axis.y, 1.5);
        with_volume.objects[0]
            .components
            .last_mut()
            .unwrap()
            .enabled = false;
        let frame =
            crate::ComponentDrawPlan::build_initial_frame(&with_volume, 1, &Default::default())
                .unwrap();
        assert!(frame.hierarchy().unwrap().post_volumes().is_empty());
    }

    #[test]
    fn overrides_read_and_save_by_name_and_refuse_bad_values() {
        let saved = json!({"grading": {"saturation": 0.2}, "bloom": {"enabled": true}});
        let overrides: PostOverrides = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(serde_json::to_value(&overrides).unwrap(), saved);
        assert!(PostProcessVolume::default().validate("v").is_ok());
        for (overrides, message) in [
            (
                json!({"grading": {"saturaton": 1}}),
                "grading.saturaton is not a post-processing value",
            ),
            (
                json!({"grading": 0.5}),
                "grading is not a post-processing value",
            ),
            (
                json!({"grading": {"saturation": 3.0}}),
                "grading.saturation must be a number from 0 to 2",
            ),
            (
                json!({"grading": {"tonemapper": "filmic"}}),
                "grading.tonemapper must be one of",
            ),
            (
                json!({"bloom": {"enabled": 1}}),
                "bloom.enabled must be true or false",
            ),
            (
                json!({"anti_aliasing": "fxaa"}),
                "cannot override anti_aliasing",
            ),
            (
                json!({"color_lookup": {"texture": "lut"}}),
                "cannot override color_lookup.texture",
            ),
            (
                json!({"auto_exposure": {"min_stops": 3.0, "max_stops": 1.0}}),
                "min_stops must not exceed max_stops",
            ),
        ] {
            let error = volume(overrides).validate("v").unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
            assert!(error.contains("Post Process Volume v"), "{error}");
        }
        for (bad, message) in [
            (
                PostProcessVolume {
                    weight: 1.5,
                    ..Default::default()
                },
                "weight must be",
            ),
            (
                PostProcessVolume {
                    size: [1.0, 0.0, 1.0],
                    ..Default::default()
                },
                "size must be",
            ),
            (
                PostProcessVolume {
                    blend_distance: f32::NAN,
                    ..Default::default()
                },
                "blend distance",
            ),
            (
                PostProcessVolume {
                    priority: 5000,
                    ..Default::default()
                },
                "priority must be",
            ),
        ] {
            let error = bad.validate("v").unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
        let mut overrides = PostOverrides::default();
        overrides.set(index_of("grading.saturation"), Some(PostValue::Number(0.5)));
        overrides.set(index_of("ssao.enabled"), Some(PostValue::Toggle(true)));
        assert_eq!(
            serde_json::to_value(&overrides).unwrap(),
            json!({"ssao": {"enabled": true}, "grading": {"saturation": 0.5}})
        );
        overrides.set(index_of("ssao.enabled"), None);
        assert_eq!(overrides.iter().count(), 1);
    }
}
