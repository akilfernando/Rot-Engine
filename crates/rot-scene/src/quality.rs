//! Player graphics quality: the render scale, the quality levels and what a
//! game view draws with.
use crate::{ReflectionLimit, ShaftLimit};
use serde::{Deserialize, Deserializer, Serialize};

/// The smallest fraction of the output size the 3D scene may render at.
pub const MIN_RENDER_SCALE: f32 = 0.5;
/// The largest; the scene renders at the output size.
pub const MAX_RENDER_SCALE: f32 = 1.0;
/// Anti-aliasing samples a level may ask for.
pub const ANTI_ALIASING_SAMPLES: [u32; 3] = [1, 2, 4];
/// Sun shadow map sizes a level may cap at, in pixels.
pub const SHADOW_RESOLUTIONS: [u32; 4] = [256, 512, 1024, 2048];
/// The level-of-detail bias range. Below 1 a mesh changes to a simpler
/// level sooner; above 1 it keeps detail further away.
pub const MIN_LOD_BIAS: f32 = 0.25;
pub const MAX_LOD_BIAS: f32 = 4.0;

/// A validated render scale in `MIN_RENDER_SCALE..=MAX_RENDER_SCALE`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct RenderScale(f32);

// Construction rejects NaN, so equality is total.
impl Eq for RenderScale {}

impl Default for RenderScale {
    fn default() -> Self {
        Self(MAX_RENDER_SCALE)
    }
}

impl RenderScale {
    pub const FULL: Self = Self(MAX_RENDER_SCALE);

    pub fn new(value: f64) -> Result<Self, String> {
        if value.is_finite()
            && (f64::from(MIN_RENDER_SCALE)..=f64::from(MAX_RENDER_SCALE)).contains(&value)
        {
            Ok(Self(value as f32))
        } else {
            Err(format!(
                "Render scale must be a number from {MIN_RENDER_SCALE} to {MAX_RENDER_SCALE}"
            ))
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }

    pub fn is_full(self) -> bool {
        self.0 >= MAX_RENDER_SCALE
    }
}

impl<'de> Deserialize<'de> for RenderScale {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(f64::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// A validated level-of-detail bias in `MIN_LOD_BIAS..=MAX_LOD_BIAS`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct LodBias(f32);

impl Eq for LodBias {}

impl Default for LodBias {
    fn default() -> Self {
        Self(1.0)
    }
}

impl LodBias {
    pub fn new(value: f64) -> Result<Self, String> {
        if value.is_finite() && (f64::from(MIN_LOD_BIAS)..=f64::from(MAX_LOD_BIAS)).contains(&value)
        {
            Ok(Self(value as f32))
        } else {
            Err(format!(
                "LOD bias must be a number from {MIN_LOD_BIAS} to {MAX_LOD_BIAS}"
            ))
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

impl<'de> Deserialize<'de> for LodBias {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(f64::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

fn deserialize_samples<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    let value = u32::deserialize(deserializer)?;
    if ANTI_ALIASING_SAMPLES.contains(&value) {
        Ok(Some(value))
    } else {
        Err(serde::de::Error::custom(
            "Anti-aliasing must be 1, 2 or 4 samples",
        ))
    }
}

fn deserialize_shadow<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    let value = u32::deserialize(deserializer)?;
    if SHADOW_RESOLUTIONS.contains(&value) {
        Ok(Some(value))
    } else {
        Err(serde::de::Error::custom(
            "Shadow resolution must be 256, 512, 1024 or 2048",
        ))
    }
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// The quality a game starts at. Default keeps the project's own settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerQuality {
    #[default]
    Default,
    Low,
    Medium,
    High,
}

impl PlayerQuality {
    pub const ALL: [Self; 4] = [Self::Default, Self::Low, Self::Medium, Self::High];
    pub const LEVELS: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    /// The anti-aliasing samples of the built-in level, as before levels
    /// could be edited.
    pub fn samples(self) -> Option<u32> {
        self.defaults().anti_aliasing
    }

    /// The name scripts and Project Settings show.
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    /// A level by name, ignoring case.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(name))
    }

    /// The level's values before a creator edits them. High draws as the
    /// game did before levels had more than anti-aliasing.
    pub fn defaults(self) -> QualityLevel {
        let level = |samples, scale: f32, shadow, bias: f32, effects| QualityLevel {
            anti_aliasing: Some(samples),
            render_scale: Some(RenderScale(scale)),
            shadow_resolution: Some(shadow),
            lod_bias: Some(LodBias(bias)),
            light_shafts: Some(effects),
            screen_reflections: Some(effects),
        };
        match self {
            Self::Default => QualityLevel::default(),
            Self::Low => level(1, 0.7, 512, 0.5, ShaftLimit::Low),
            Self::Medium => level(2, 0.85, 1024, 0.75, ShaftLimit::Medium),
            Self::High => level(4, 1.0, 2048, 1.0, ShaftLimit::High),
        }
    }
}

/// The values one level sets. An absent value uses the level's default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityLevel {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_samples"
    )]
    pub anti_aliasing: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub render_scale: Option<RenderScale>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_shadow"
    )]
    pub shadow_resolution: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub lod_bias: Option<LodBias>,
    /// The most a scene's Light Shafts take.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub light_shafts: Option<ShaftLimit>,
    /// The most a scene's Screen-Space Reflections take.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub screen_reflections: Option<ReflectionLimit>,
}

impl QualityLevel {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Each value, or `under`'s where this level leaves it out.
    fn over(self, under: Self) -> Self {
        Self {
            anti_aliasing: self.anti_aliasing.or(under.anti_aliasing),
            render_scale: self.render_scale.or(under.render_scale),
            shadow_resolution: self.shadow_resolution.or(under.shadow_resolution),
            lod_bias: self.lod_bias.or(under.lod_bias),
            light_shafts: self.light_shafts.or(under.light_shafts),
            screen_reflections: self.screen_reflections.or(under.screen_reflections),
        }
    }

    /// Only the values that differ from `defaults`, so files keep only edits.
    pub fn without(self, defaults: Self) -> Self {
        fn keep<T: PartialEq>(value: Option<T>, default: Option<T>) -> Option<T> {
            if value == default {
                None
            } else {
                value
            }
        }
        Self {
            anti_aliasing: keep(self.anti_aliasing, defaults.anti_aliasing),
            render_scale: keep(self.render_scale, defaults.render_scale),
            shadow_resolution: keep(self.shadow_resolution, defaults.shadow_resolution),
            lod_bias: keep(self.lod_bias, defaults.lod_bias),
            light_shafts: keep(self.light_shafts, defaults.light_shafts),
            screen_reflections: keep(self.screen_reflections, defaults.screen_reflections),
        }
    }
}

/// The project's edits to the Low, Medium and High levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityLevels {
    #[serde(default, skip_serializing_if = "QualityLevel::is_default")]
    pub low: QualityLevel,
    #[serde(default, skip_serializing_if = "QualityLevel::is_default")]
    pub medium: QualityLevel,
    #[serde(default, skip_serializing_if = "QualityLevel::is_default")]
    pub high: QualityLevel,
}

impl QualityLevels {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The edits to one level; Default has none.
    pub fn edits(&self, level: PlayerQuality) -> QualityLevel {
        match level {
            PlayerQuality::Default => QualityLevel::default(),
            PlayerQuality::Low => self.low,
            PlayerQuality::Medium => self.medium,
            PlayerQuality::High => self.high,
        }
    }

    pub fn set_edits(&mut self, level: PlayerQuality, edits: QualityLevel) {
        let edits = edits.without(level.defaults());
        match level {
            PlayerQuality::Default => {}
            PlayerQuality::Low => self.low = edits,
            PlayerQuality::Medium => self.medium = edits,
            PlayerQuality::High => self.high = edits,
        }
    }

    /// A level's values with its defaults filled in.
    pub fn level(&self, level: PlayerQuality) -> QualityLevel {
        self.edits(level).over(level.defaults())
    }
}

/// The quality a project starts a game at: its level, its Render Scale for
/// the Default level, and its edits to the levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QualitySettings {
    pub start: PlayerQuality,
    pub render_scale: RenderScale,
    pub levels: QualityLevels,
}

/// A player's choice: a level, and a render scale chosen after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QualityChoice {
    pub level: PlayerQuality,
    pub render_scale: Option<RenderScale>,
}

impl QualitySettings {
    /// What a view draws with for a player's choice.
    pub fn resolve(&self, choice: QualityChoice) -> ResolvedQuality {
        let level = self.levels.level(choice.level);
        let render_scale = choice
            .render_scale
            .or(level.render_scale)
            .unwrap_or(self.render_scale);
        ResolvedQuality {
            render_scale,
            anti_aliasing: level.anti_aliasing,
            shadow_resolution: level.shadow_resolution,
            lod_bias: level.lod_bias.unwrap_or_default(),
            light_shafts: level.light_shafts,
            screen_reflections: level.screen_reflections,
        }
    }

    pub fn start(&self) -> QualityChoice {
        QualityChoice {
            level: self.start,
            render_scale: None,
        }
    }
}

/// What one game view draws with. The default draws exactly as a view
/// without quality settings does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResolvedQuality {
    /// The fraction of the output size the 3D scene and its
    /// post-processing render at before they are scaled up.
    pub render_scale: RenderScale,
    /// The most anti-aliasing samples; `None` keeps the renderer's own.
    pub anti_aliasing: Option<u32>,
    /// The largest Sun shadow map, in pixels; `None` keeps each light's.
    pub shadow_resolution: Option<u32>,
    /// Multiplies a mesh's height on screen before its LOD level is chosen.
    pub lod_bias: LodBias,
    /// The most a scene's Light Shafts take; `None` keeps the scene's own.
    pub light_shafts: Option<ShaftLimit>,
    /// The same for Screen-Space Reflections.
    pub screen_reflections: Option<ReflectionLimit>,
}

#[cfg(test)]
#[path = "quality_tests.rs"]
mod tests;
