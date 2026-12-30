//! Post-processing after the tonemapper: the lookup table, and the one
//! table of post-processing value names, kinds and ranges that scene
//! validation, scripts and AI apps share.
use serde::{Deserialize, Serialize};

use crate::{PostProcess, SceneError};

/// The strip heights a lookup table may have; each is `height` squares of
/// `height` by `height` pixels side by side.
pub const LUT_SIZES: [u32; 3] = [16, 32, 64];

/// A colour lookup table: an imported strip image that maps each colour to
/// a graded one, blended in by `strength`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorLookupSettings {
    /// Texture asset ID, imported as Linear data. None leaves the image ungraded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    #[serde(default = "default_strength")]
    pub strength: f32,
}

fn default_strength() -> f32 {
    1.0
}

impl Default for ColorLookupSettings {
    fn default() -> Self {
        Self {
            texture: None,
            strength: 1.0,
        }
    }
}

impl ColorLookupSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The texture to grade with, while it would change the image.
    pub fn active_texture(&self) -> Option<&str> {
        self.texture.as_deref().filter(|_| self.strength > 0.0)
    }
}

/// Film grain: noise over the finished image. `size` 1 is one grain per
/// pixel of a 720-line view, the same share of the view at any size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilmGrainSettings {
    #[serde(default)]
    pub strength: f32,
    #[serde(default = "default_strength")]
    pub size: f32,
}

impl Default for FilmGrainSettings {
    fn default() -> Self {
        Self {
            strength: 0.0,
            size: 1.0,
        }
    }
}

impl FilmGrainSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Chromatic aberration: red and blue drawn apart towards the edges of the
/// view, none at its centre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChromaticAberrationSettings {
    #[serde(default)]
    pub strength: f32,
}

impl ChromaticAberrationSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Motion blur from the camera: each pixel is blurred along the line its
/// point moved on screen since the previous tick. `strength` 1 blurs over
/// the motion of one 1/60 s tick; 0 is off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionBlurSettings {
    #[serde(default)]
    pub strength: f32,
    #[serde(default)]
    pub quality: MotionBlurQuality,
}

impl MotionBlurSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// How many samples motion blur takes along each pixel's line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionBlurQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl MotionBlurQuality {
    /// 4, 8 or 16.
    pub fn samples(self) -> u32 {
        match self {
            Self::Low => 4,
            Self::Medium => 8,
            Self::High => 16,
        }
    }
}

/// The longest motion blur, as a share of the view's height.
pub const MOTION_BLUR_MAX_SHARE: f32 = 0.05;

/// The game time motion blur of strength 1 covers: one 60 Hz tick.
pub const MOTION_BLUR_TICK_SECONDS: f32 = 1.0 / 60.0;

/// How far red and blue are each moved at a corner of the view at
/// strength 1, as a share of the view's width and height.
pub const ABERRATION_CORNER_SHIFT: f32 = 0.01;

/// The view height in pixels at which a grain of size 1 is one pixel.
pub const GRAIN_REFERENCE_HEIGHT: f32 = 720.0;

/// The grain pattern's frame for a moment of Play: one step per 1/60 s of
/// game time, so the same moment always draws the same grain and a paused
/// game holds still.
pub fn grain_frame(seconds: f32) -> u32 {
    if seconds.is_finite() && seconds > 0.0 {
        (f64::from(seconds) * 60.0)
            .round()
            .min(f64::from(1u32 << 24)) as u32
    } else {
        0
    }
}

/// The number of squares in a lookup table strip of this size, or why it
/// cannot be used. The message names the sizes that work.
pub fn lut_layout(width: u32, height: u32) -> Result<u32, String> {
    if LUT_SIZES.contains(&height) && width == height * height {
        Ok(height)
    } else {
        Err(format!(
            "is {width}x{height}; use a strip of {}",
            lut_size_names()
        ))
    }
}

/// "256x16, 1024x32 or 4096x64".
pub fn lut_size_names() -> String {
    let names: Vec<String> = LUT_SIZES
        .iter()
        .map(|size| format!("{}x{size}", size * size))
        .collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// What a post-processing value holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PostKind {
    /// A number in an inclusive range.
    Number { min: f32, max: f32 },
    /// On or off.
    Toggle,
    /// One of these names.
    Choice(&'static [&'static str]),
    /// A texture asset ID, or none.
    Texture,
}

/// One value read from or written to a [`PostProcess`].
#[derive(Clone, Debug, PartialEq)]
pub enum PostValue {
    Number(f32),
    Toggle(bool),
    Choice(&'static str),
    Texture(Option<String>),
}

/// One named post-processing value: `group.name` as in the scene file.
pub struct PostField {
    /// The group's key in `post_process`, or empty for a top-level value.
    pub group: &'static str,
    pub name: &'static str,
    pub kind: PostKind,
    pub get: fn(&PostProcess) -> PostValue,
    /// Writes a value of this field's kind; other kinds are ignored.
    pub set: fn(&mut PostProcess, PostValue),
}

impl PostField {
    /// `grading.saturation`, or `anti_aliasing` for a top-level value.
    pub fn path(&self) -> String {
        if self.group.is_empty() {
            self.name.to_owned()
        } else {
            format!("{}.{}", self.group, self.name)
        }
    }
}

macro_rules! number {
    ($group:literal, $name:literal, $min:expr, $max:expr, $($path:ident).+) => {
        PostField {
            group: $group,
            name: $name,
            kind: PostKind::Number { min: $min, max: $max },
            get: |post| PostValue::Number(post.$($path).+),
            set: |post, value| {
                if let PostValue::Number(value) = value {
                    post.$($path).+ = value;
                }
            },
        }
    };
}

macro_rules! toggle {
    ($group:literal, $($path:ident).+) => {
        PostField {
            group: $group,
            name: "enabled",
            kind: PostKind::Toggle,
            get: |post| PostValue::Toggle(post.$($path).+),
            set: |post, value| {
                if let PostValue::Toggle(value) = value {
                    post.$($path).+ = value;
                }
            },
        }
    };
}

macro_rules! choice {
    ($group:literal, $name:literal, $names:expr, $ty:ty, $($path:ident).+) => {
        PostField {
            group: $group,
            name: $name,
            kind: PostKind::Choice($names),
            get: |post| PostValue::Choice(choice_name($names, &post.$($path).+)),
            set: |post, value| {
                if let PostValue::Choice(name) = value {
                    if let Ok(parsed) = serde_json::from_value::<$ty>(name.into()) {
                        post.$($path).+ = parsed;
                    }
                }
            },
        }
    };
}

fn choice_name<T: Serialize>(names: &'static [&'static str], value: &T) -> &'static str {
    let name = serde_json::to_value(value).ok();
    names
        .iter()
        .find(|candidate| name.as_ref().and_then(|name| name.as_str()) == Some(**candidate))
        .copied()
        .unwrap_or(names[0])
}

const ANTI_ALIASING: &[&str] = &["msaa4x", "msaa2x", "fxaa", "taa", "off"];
const TONEMAPPERS: &[&str] = &["pbr_neutral", "aces_fitted", "reinhard", "none"];
const EFFECT_QUALITIES: &[&str] = &["low", "medium", "high"];

/// Every post-processing value by its name in the scene file, with its
/// kind and range. Scene validation checks these ranges, `host.post` reads
/// and writes these names, and the MCP schema is built from them.
pub const POST_FIELDS: &[PostField] = &[
    toggle!("ssao", ssao.enabled),
    number!("ssao", "radius", 0.05, 5.0, ssao.radius),
    number!("ssao", "intensity", 0.0, 4.0, ssao.intensity),
    number!("ssao", "bias", 0.0, 0.5, ssao.bias),
    toggle!("bloom", bloom.enabled),
    number!("bloom", "threshold", 0.0, 16.0, bloom.threshold),
    number!("bloom", "soft_knee", 0.0, 1.0, bloom.soft_knee),
    number!("bloom", "intensity", 0.0, 2.0, bloom.intensity),
    choice!(
        "grading",
        "tonemapper",
        TONEMAPPERS,
        crate::Tonemapper,
        grading.tonemapper
    ),
    number!("grading", "saturation", 0.0, 2.0, grading.saturation),
    number!("grading", "contrast", 0.5, 2.0, grading.contrast),
    number!("grading", "temperature", -1.0, 1.0, grading.temperature),
    number!("grading", "tint", -1.0, 1.0, grading.tint),
    number!("grading", "vignette", 0.0, 1.0, grading.vignette),
    choice!(
        "",
        "anti_aliasing",
        ANTI_ALIASING,
        crate::AntiAliasing,
        anti_aliasing
    ),
    toggle!("depth_of_field", depth_of_field.enabled),
    number!(
        "depth_of_field",
        "focus_distance",
        0.1,
        1000.0,
        depth_of_field.focus_distance
    ),
    number!(
        "depth_of_field",
        "focus_range",
        0.0,
        1000.0,
        depth_of_field.focus_range
    ),
    number!("depth_of_field", "blur", 0.0, 1.0, depth_of_field.blur),
    toggle!("auto_exposure", auto_exposure.enabled),
    number!(
        "auto_exposure",
        "min_stops",
        -8.0,
        8.0,
        auto_exposure.min_stops
    ),
    number!(
        "auto_exposure",
        "max_stops",
        -8.0,
        8.0,
        auto_exposure.max_stops
    ),
    number!("auto_exposure", "speed", 0.1, 20.0, auto_exposure.speed),
    PostField {
        group: "color_lookup",
        name: "texture",
        kind: PostKind::Texture,
        get: |post| PostValue::Texture(post.color_lookup.texture.clone()),
        set: |post, value| {
            if let PostValue::Texture(texture) = value {
                post.color_lookup.texture = texture;
            }
        },
    },
    number!("color_lookup", "strength", 0.0, 1.0, color_lookup.strength),
    number!("film_grain", "strength", 0.0, 1.0, film_grain.strength),
    number!("film_grain", "size", 0.5, 4.0, film_grain.size),
    number!(
        "chromatic_aberration",
        "strength",
        0.0,
        1.0,
        chromatic_aberration.strength
    ),
    number!("motion_blur", "strength", 0.0, 1.0, motion_blur.strength),
    choice!(
        "motion_blur",
        "quality",
        EFFECT_QUALITIES,
        MotionBlurQuality,
        motion_blur.quality
    ),
    toggle!("screen_reflections", screen_reflections.enabled),
    number!(
        "screen_reflections",
        "intensity",
        0.0,
        1.0,
        screen_reflections.intensity
    ),
    number!(
        "screen_reflections",
        "distance",
        0.5,
        500.0,
        screen_reflections.distance
    ),
    number!(
        "screen_reflections",
        "roughness_limit",
        0.1,
        1.0,
        screen_reflections.roughness_limit
    ),
    number!(
        "screen_reflections",
        "thickness",
        0.01,
        10.0,
        screen_reflections.thickness
    ),
    choice!(
        "screen_reflections",
        "quality",
        EFFECT_QUALITIES,
        crate::ReflectionQuality,
        screen_reflections.quality
    ),
];

/// The field at `group.name`, or a top-level `name`.
pub fn post_field(path: &str) -> Option<&'static PostField> {
    POST_FIELDS.iter().find(|field| field.path() == path)
}

/// The groups of [`POST_FIELDS`] in order, without the top-level values.
pub fn post_groups() -> impl Iterator<Item = &'static str> {
    let mut seen: Vec<&'static str> = Vec::new();
    POST_FIELDS
        .iter()
        .map(|field| field.group)
        .filter(move |group| {
            let new = !group.is_empty() && !seen.contains(group);
            if new {
                seen.push(group);
            }
            new
        })
}

/// A value a running game set over the scene's own: numbers blend from
/// `from` to `to` over `seconds` of game time from `start`; on/off and
/// named values switch at once. Nothing here is saved with the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct PostOverride {
    /// Index into [`POST_FIELDS`].
    pub field: usize,
    pub from: PostValue,
    pub to: PostValue,
    pub start: f64,
    pub seconds: f64,
}

impl PostOverride {
    /// The value at `time` seconds of game time.
    pub fn value_at(&self, time: f64) -> PostValue {
        match (&self.from, &self.to) {
            (PostValue::Number(from), PostValue::Number(to)) if self.seconds > 0.0 => {
                let t = ((time - self.start) / self.seconds).clamp(0.0, 1.0);
                if t >= 1.0 {
                    PostValue::Number(*to)
                } else {
                    PostValue::Number(from + (to - from) * t as f32)
                }
            }
            _ => self.to.clone(),
        }
    }

    /// Whether the value has stopped changing by `time`.
    pub fn settled(&self, time: f64) -> bool {
        self.seconds <= 0.0 || time >= self.start + self.seconds
    }
}

/// `base` with every override applied at `time`.
pub fn apply_overrides(base: &PostProcess, overrides: &[PostOverride], time: f64) -> PostProcess {
    let mut post = base.clone();
    for value in overrides {
        if let Some(field) = POST_FIELDS.get(value.field) {
            (field.set)(&mut post, value.value_at(time));
        }
    }
    post
}

/// Check a value for a field: a number in its range, one of its names, or
/// on/off. The message names the field and what it takes.
pub fn check_value(field: &PostField, value: &PostValue) -> Result<(), String> {
    let path = field.path();
    match (field.kind, value) {
        (PostKind::Number { min, max }, PostValue::Number(number))
            if number.is_finite() && (min..=max).contains(number) =>
        {
            Ok(())
        }
        (PostKind::Number { min, max }, _) => {
            Err(format!("{path} must be a number from {min} to {max}"))
        }
        (PostKind::Toggle, PostValue::Toggle(_)) => Ok(()),
        (PostKind::Toggle, _) => Err(format!("{path} must be true or false")),
        (PostKind::Choice(names), PostValue::Choice(name)) if names.contains(name) => Ok(()),
        (PostKind::Choice(names), _) => Err(format!("{path} must be one of {}", names.join(", "))),
        (PostKind::Texture, PostValue::Texture(None)) => Ok(()),
        (PostKind::Texture, PostValue::Texture(Some(id))) => {
            crate::validate_id(id).map_err(|error| format!("{path}: {error}"))
        }
        (PostKind::Texture, _) => Err(format!("{path} must be a texture ID")),
    }
}

/// The named value for a choice field, by its name in the scene file.
pub fn choice_value(field: &PostField, name: &str) -> Option<PostValue> {
    match field.kind {
        PostKind::Choice(names) => names
            .iter()
            .find(|candidate| **candidate == name)
            .map(|name| PostValue::Choice(name)),
        _ => None,
    }
}

/// Whether `post` passes scene validation, as a message without the
/// `post_process` prefix.
pub fn check(post: &PostProcess) -> Result<(), String> {
    validate(post).map_err(|error| {
        let text = error.to_string();
        match text.split_once("post_process ") {
            Some((_, rest)) => rest.to_owned(),
            None => text,
        }
    })
}

pub(crate) fn validate(post: &PostProcess) -> Result<(), SceneError> {
    for field in POST_FIELDS {
        match (field.kind, (field.get)(post)) {
            (PostKind::Number { min, max }, PostValue::Number(value)) => {
                if !(value.is_finite() && (min..=max).contains(&value)) {
                    return Err(SceneError::Invalid(format!(
                        "post_process {} must be finite in {min}..={max}",
                        field.path()
                    )));
                }
            }
            (PostKind::Texture, PostValue::Texture(Some(id))) => crate::validate_id(&id)?,
            _ => {}
        }
    }
    if post.auto_exposure.min_stops > post.auto_exposure.max_stops {
        return Err(SceneError::Invalid(
            "post_process auto_exposure.min_stops must not exceed max_stops".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Each anti-aliasing choice has its file name in the table that
    /// validation, `host.post` and the MCP schema read, TAA included.
    #[test]
    fn every_anti_aliasing_choice_is_named() {
        use crate::AntiAliasing;
        let field = post_field("anti_aliasing").unwrap();
        let PostKind::Choice(names) = field.kind else {
            panic!("anti_aliasing is a choice");
        };
        let choices = [
            (AntiAliasing::Msaa4x, "msaa4x"),
            (AntiAliasing::Msaa2x, "msaa2x"),
            (AntiAliasing::Fxaa, "fxaa"),
            (AntiAliasing::Taa, "taa"),
            (AntiAliasing::Off, "off"),
        ];
        assert_eq!(names, choices.map(|(_, name)| name));
        for (choice, name) in choices {
            assert_eq!(serde_json::to_value(choice).unwrap(), json!(name));
            let value = choice_value(field, name).unwrap();
            check_value(field, &value).unwrap();
            let mut post = PostProcess::default();
            (field.set)(&mut post, value.clone());
            assert_eq!(post.anti_aliasing, choice);
            assert_eq!((field.get)(&post), value);
        }
        let taa: PostProcess = serde_json::from_value(json!({"anti_aliasing": "taa"})).unwrap();
        assert_eq!(taa.anti_aliasing, AntiAliasing::Taa);
        assert!(check_value(field, &PostValue::Choice("tsr")).is_err());
    }

    #[test]
    fn lut_layout_accepts_strips_and_names_the_sizes_that_work() {
        assert_eq!(lut_layout(256, 16), Ok(16));
        assert_eq!(lut_layout(1024, 32), Ok(32));
        assert_eq!(lut_layout(4096, 64), Ok(64));
        for (width, height) in [
            (512, 512),
            (256, 256),
            (16, 256),
            (255, 16),
            (64, 8),
            (2048, 32),
            (1, 1),
            (0, 0),
            (16384, 128),
        ] {
            let error = lut_layout(width, height).unwrap_err();
            assert_eq!(
                error,
                format!("is {width}x{height}; use a strip of 256x16, 1024x32 or 4096x64")
            );
        }
    }

    #[test]
    fn color_lookup_is_optional_and_left_out_at_its_default() {
        let post = PostProcess::default();
        let text = serde_json::to_string(&post).unwrap();
        assert!(!text.contains("color_lookup"), "{text}");
        let graded: PostProcess = serde_json::from_value(json!({
            "color_lookup": {"texture": "grade-lut"}
        }))
        .unwrap();
        assert_eq!(graded.color_lookup.texture.as_deref(), Some("grade-lut"));
        assert_eq!(graded.color_lookup.strength, 1.0);
        assert_eq!(graded.color_lookup.active_texture(), Some("grade-lut"));
        assert_eq!(
            serde_json::to_value(&graded).unwrap()["color_lookup"],
            json!({"texture": "grade-lut", "strength": 1.0})
        );
        let off = ColorLookupSettings {
            strength: 0.0,
            ..graded.color_lookup.clone()
        };
        assert_eq!(off.active_texture(), None);
        for bad in [
            json!({"color_lookup": {"texture": "grade-lut", "strength": 1.5}}),
            json!({"color_lookup": {"texture": "bad id"}}),
            json!({"color_lookup": {"texture": ""}}),
            json!({"color_lookup": {"strength": -0.1}}),
        ] {
            let post: PostProcess = serde_json::from_value(bad.clone()).unwrap();
            assert!(post.validate().is_err(), "{bad}");
        }
        assert!(serde_json::from_value::<PostProcess>(json!({
            "color_lookup": {"texture": "grade-lut", "mix": 1.0}
        }))
        .is_err());
    }

    #[test]
    fn every_field_round_trips_through_its_accessors() {
        let mut seen = std::collections::BTreeSet::new();
        for field in POST_FIELDS {
            assert!(seen.insert(field.path()), "{} twice", field.path());
            assert_eq!(post_field(&field.path()).unwrap().path(), field.path());
            let mut post = PostProcess::default();
            let value = match field.kind {
                PostKind::Number { min, max } => PostValue::Number(min + (max - min) * 0.3),
                PostKind::Toggle => {
                    PostValue::Toggle(!matches!((field.get)(&post), PostValue::Toggle(true)))
                }
                PostKind::Choice(names) => PostValue::Choice(names[names.len() - 1]),
                PostKind::Texture => PostValue::Texture(Some("grade-lut".into())),
            };
            (field.set)(&mut post, value.clone());
            assert_eq!((field.get)(&post), value, "{}", field.path());
            assert_ne!(
                post,
                PostProcess::default(),
                "{} changed nothing",
                field.path()
            );
            // The file uses the same names.
            let wire = serde_json::to_value(&post).unwrap();
            let stored = if field.group.is_empty() {
                &wire[field.name]
            } else {
                &wire[field.group][field.name]
            };
            assert!(!stored.is_null(), "{} is not in the file", field.path());
        }
        assert_eq!(post_field("grading.saturaton").map(PostField::path), None);
        assert!(post_groups().any(|group| group == "color_lookup"));
    }

    #[test]
    fn a_blend_reaches_its_target_and_switches_do_not_blend() {
        let saturation = POST_FIELDS
            .iter()
            .position(|field| field.path() == "grading.saturation")
            .unwrap();
        let blend = PostOverride {
            field: saturation,
            from: PostValue::Number(1.0),
            to: PostValue::Number(0.0),
            start: 2.0,
            seconds: 4.0,
        };
        assert_eq!(blend.value_at(1.0), PostValue::Number(1.0));
        assert_eq!(blend.value_at(2.0), PostValue::Number(1.0));
        assert_eq!(blend.value_at(3.0), PostValue::Number(0.75));
        assert_eq!(blend.value_at(4.0), PostValue::Number(0.5));
        assert_eq!(blend.value_at(6.0), PostValue::Number(0.0));
        assert_eq!(blend.value_at(60.0), PostValue::Number(0.0));
        assert!(!blend.settled(5.9) && blend.settled(6.0));
        let base = PostProcess::default();
        let at = |time| apply_overrides(&base, std::slice::from_ref(&blend), time);
        assert_eq!(at(6.0).grading.saturation, 0.0);
        assert_eq!(at(4.0).grading.saturation, 0.5);
        assert_eq!(base.grading.saturation, 1.0, "the base is not changed");
        let bloom = POST_FIELDS
            .iter()
            .position(|field| field.path() == "bloom.enabled")
            .unwrap();
        let switch = PostOverride {
            field: bloom,
            from: PostValue::Toggle(false),
            to: PostValue::Toggle(true),
            start: 0.0,
            seconds: 10.0,
        };
        assert_eq!(switch.value_at(0.0), PostValue::Toggle(true));
    }

    #[test]
    fn values_are_checked_with_named_messages() {
        let field = post_field("grading.saturation").unwrap();
        assert_eq!(check_value(field, &PostValue::Number(1.5)), Ok(()));
        assert_eq!(
            check_value(field, &PostValue::Number(3.0)),
            Err("grading.saturation must be a number from 0 to 2".into())
        );
        assert!(check_value(field, &PostValue::Number(f32::NAN)).is_err());
        assert!(check_value(field, &PostValue::Toggle(true)).is_err());
        let tonemapper = post_field("grading.tonemapper").unwrap();
        assert_eq!(
            check_value(tonemapper, &PostValue::Choice("filmic")),
            Err(
                "grading.tonemapper must be one of pbr_neutral, aces_fitted, reinhard, none".into()
            )
        );
        assert_eq!(
            choice_value(tonemapper, "reinhard"),
            Some(PostValue::Choice("reinhard"))
        );
        assert_eq!(choice_value(tonemapper, "filmic"), None);
        let mut post = PostProcess::default();
        post.auto_exposure.min_stops = 3.0;
        post.auto_exposure.max_stops = 1.0;
        assert_eq!(
            check(&post),
            Err("auto_exposure.min_stops must not exceed max_stops".into())
        );
    }

    #[test]
    fn chromatic_aberration_is_optional_and_checked() {
        let post = PostProcess::default();
        assert!(!serde_json::to_string(&post)
            .unwrap()
            .contains("chromatic_aberration"));
        let fringe: PostProcess =
            serde_json::from_value(json!({"chromatic_aberration": {"strength": 0.5}})).unwrap();
        fringe.validate().unwrap();
        assert_eq!(fringe.chromatic_aberration.strength, 0.5);
        let bad: PostProcess =
            serde_json::from_value(json!({"chromatic_aberration": {"strength": 2.0}})).unwrap();
        assert!(bad
            .validate()
            .unwrap_err()
            .to_string()
            .contains("chromatic_aberration.strength"));
    }

    #[test]
    fn motion_blur_is_optional_and_checked() {
        let post = PostProcess::default();
        assert!(!serde_json::to_string(&post)
            .unwrap()
            .contains("motion_blur"));
        let blur: PostProcess =
            serde_json::from_value(json!({"motion_blur": {"strength": 0.5}})).unwrap();
        blur.validate().unwrap();
        assert_eq!(
            blur.motion_blur,
            MotionBlurSettings {
                strength: 0.5,
                quality: MotionBlurQuality::Medium
            }
        );
        assert_eq!(
            serde_json::to_value(&blur).unwrap()["motion_blur"],
            json!({"strength": 0.5, "quality": "medium"})
        );
        // Strength 0 with the default quality is left out of the file.
        let off = PostProcess {
            motion_blur: MotionBlurSettings {
                strength: 0.0,
                ..blur.motion_blur
            },
            ..blur.clone()
        };
        assert!(!serde_json::to_string(&off).unwrap().contains("motion_blur"));
        let high: PostProcess =
            serde_json::from_value(json!({"motion_blur": {"strength": 1, "quality": "high"}}))
                .unwrap();
        assert_eq!(high.motion_blur.quality.samples(), 16);
        assert_eq!(MotionBlurQuality::Low.samples(), 4);
        assert_eq!(blur.motion_blur.quality.samples(), 8);
        for bad in [
            json!({"motion_blur": {"strength": 1.5}}),
            json!({"motion_blur": {"strength": -0.1}}),
        ] {
            let post: PostProcess = serde_json::from_value(bad.clone()).unwrap();
            assert!(
                post.validate()
                    .unwrap_err()
                    .to_string()
                    .contains("motion_blur.strength"),
                "{bad}"
            );
        }
        for bad in [
            json!({"motion_blur": {"quality": "ultra"}}),
            json!({"motion_blur": {"samples": 8}}),
        ] {
            assert!(
                serde_json::from_value::<PostProcess>(bad.clone()).is_err(),
                "{bad}"
            );
        }
        let quality = post_field("motion_blur.quality").unwrap();
        assert_eq!(
            check_value(quality, &PostValue::Choice("ultra")),
            Err("motion_blur.quality must be one of low, medium, high".into())
        );
        assert_eq!(choice_value(quality, "low"), Some(PostValue::Choice("low")));
    }

    #[test]
    fn the_motion_blur_sample_loads_and_saves_to_the_same_bytes() {
        use crate::component_scene::ComponentScene;
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/graded-look")
            .canonicalize()
            .unwrap();
        // The turning camera, and the block sliding past a still one.
        for file in ["turn.scene.json", "moving.scene.json"] {
            let source = std::fs::read(folder.join(file)).unwrap();
            let scene = ComponentScene::read_json(source.as_slice()).unwrap();
            scene.validate().unwrap();
            let post = scene.post_process.as_ref().unwrap();
            assert_eq!(post.motion_blur.strength, 1.0);
            assert_eq!(post.motion_blur.quality, MotionBlurQuality::Medium);
            let mut saved = Vec::new();
            scene.write_json(&mut saved).unwrap();
            assert_eq!(
                String::from_utf8_lossy(saved.trim_ascii_end()),
                String::from_utf8_lossy(source.trim_ascii_end()),
                "{file}"
            );
        }
    }

    #[test]
    fn film_grain_is_optional_and_its_frame_follows_game_time() {
        let post = PostProcess::default();
        assert!(!serde_json::to_string(&post).unwrap().contains("film_grain"));
        let grain: PostProcess =
            serde_json::from_value(json!({"film_grain": {"strength": 0.4}})).unwrap();
        assert_eq!(
            grain.film_grain,
            FilmGrainSettings {
                strength: 0.4,
                size: 1.0
            }
        );
        grain.validate().unwrap();
        for bad in [
            json!({"film_grain": {"strength": 1.5}}),
            json!({"film_grain": {"size": 0.25}}),
            json!({"film_grain": {"size": 5.0}}),
        ] {
            let post: PostProcess = serde_json::from_value(bad.clone()).unwrap();
            assert!(post.validate().is_err(), "{bad}");
        }
        // One step per tick of a 60 Hz game, the same for the same moment.
        assert_eq!(grain_frame(0.0), 0);
        assert_eq!(grain_frame(-1.0), 0);
        assert_eq!(grain_frame(f32::NAN), 0);
        assert_eq!(grain_frame(1.0 / 60.0), 1);
        assert_eq!(grain_frame(2.0 / 60.0), 2);
        assert_eq!(grain_frame(10.0), 600);
        assert_eq!(grain_frame(10.0), grain_frame(10.0));
        // Accumulated ticks land on their own step.
        let mut time = 0.0_f64;
        for tick in 1..=36_000_u32 {
            time += 1.0 / 60.0;
            assert_eq!(grain_frame(time as f32), tick);
        }
    }
}
