//! Bounded, scene-owned diffuse lighting. No renderer or editor-marker resources.

use std::collections::BTreeMap;

use glam::{DMat3, DMat4, DQuat, DVec3, EulerRot};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{validate_id, validate_name, SceneError, Transform};

pub const MAX_DIRECTIONAL_LIGHTS: usize = 1;
pub const MAX_POINT_LIGHTS: usize = 4;
pub const MAX_LIGHTS: usize = MAX_DIRECTIONAL_LIGHTS + MAX_POINT_LIGHTS;
pub const MAX_CLUSTERED_LOCAL_LIGHTS: usize = 1024;

/// A light's Affects Layers when none is left out: every layer, and every
/// layer named later.
pub const AFFECTS_ALL_LAYERS: u32 = u32::MAX;

pub(crate) fn affects_all_layers() -> u32 {
    AFFECTS_ALL_LAYERS
}

pub(crate) fn is_affects_all_layers(layers: &u32) -> bool {
    *layers == AFFECTS_ALL_LAYERS
}

/// Missing lighting in older scenes preserves the fixed legacy illumination.
/// Authored zero ambient and zero lights deliberately produces no illumination.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lighting {
    #[default]
    #[serde(deserialize_with = "deserialize_empty_variant")]
    Legacy,
    Authored {
        ambient: Ambient,
        lights: BTreeMap<String, Light>,
    },
}

impl Lighting {
    pub fn is_legacy(&self) -> bool {
        matches!(self, Self::Legacy)
    }

    /// Seed editable lighting matching the legacy white ambient and sun.
    /// Like other code-first constructors, validate the supplied ID at ingestion.
    pub fn authored_default(sun_id: impl Into<String>) -> Self {
        Self::Authored {
            ambient: Ambient::default(),
            lights: BTreeMap::from([(sun_id.into(), Light::directional(Some("Sun".into())))]),
        }
    }

    pub fn light_count(&self) -> usize {
        match self {
            Self::Legacy => 0,
            Self::Authored { lights, .. } => lights.len(),
        }
    }

    /// Borrow lights in stable ID order, without synthesizing a legacy light.
    pub fn lights(&self) -> impl Iterator<Item = (&str, &Light)> {
        let lights = match self {
            Self::Legacy => None,
            Self::Authored { lights, .. } => Some(lights),
        };
        lights
            .into_iter()
            .flat_map(|lights| lights.iter().map(|(id, light)| (id.as_str(), light)))
    }

    pub fn light(&self, id: &str) -> Option<&Light> {
        match self {
            Self::Legacy => None,
            Self::Authored { lights, .. } => lights.get(id),
        }
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        self.validate_with_local_limit(MAX_POINT_LIGHTS)
    }

    pub fn validate_clustered(&self) -> Result<(), SceneError> {
        self.validate_with_local_limit(MAX_CLUSTERED_LOCAL_LIGHTS)
    }

    pub fn validate_with_local_limit(&self, max_local: usize) -> Result<(), SceneError> {
        let Self::Authored { ambient, lights } = self else {
            return Ok(());
        };
        ambient.validate()?;
        let max_total = MAX_DIRECTIONAL_LIGHTS + max_local;
        if lights.len() > max_total {
            return Err(SceneError::Invalid(format!(
                "lighting exceeds {max_total} lights (including disabled lights)"
            )));
        }
        let mut directional_count = 0;
        let mut point_count = 0;
        for (id, light) in lights {
            validate_id(id)?;
            light.validate()?;
            match light.kind {
                LightKind::Directional { .. } => directional_count += 1,
                LightKind::Point { .. } | LightKind::Spot { .. } | LightKind::Area { .. } => {
                    point_count += 1
                }
            }
        }
        if directional_count > MAX_DIRECTIONAL_LIGHTS || point_count > max_local {
            return Err(SceneError::Invalid(format!(
                "lighting permits at most {MAX_DIRECTIONAL_LIGHTS} directional and {max_local} local lights (Point, Spot or Area, including disabled lights)"
            )));
        }
        Ok(())
    }
}

/// Artistic linear RGB ambient fill; intensity is relative, not photometric.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ambient {
    pub color: [f32; 3],
    pub intensity: f32,
}

impl Default for Ambient {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            intensity: 0.28,
        }
    }
}

impl Ambient {
    pub fn validate(&self) -> Result<(), SceneError> {
        validate_rgb(&self.color)?;
        if !self.intensity.is_finite() || !(0.0..=1.0).contains(&self.intensity) {
            return Err(SceneError::Invalid(
                "ambient intensity must be finite in 0..=1".into(),
            ));
        }
        Ok(())
    }
}

/// Identity belongs to the scene lighting map key, separate from display name.
/// Translation anchors editor markers and point sources; directional emission
/// follows rotated local -Z using Transform's fixed-axis X, Y, Z convention.
/// Light scale must be exactly one; intensity is relative, not lux or lumens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub transform: Transform,
    pub enabled: bool,
    pub color: [f32; 3],
    pub intensity: f32,
    pub kind: LightKind,
    /// Bit `n` lights objects on collision layer `n`. An object on a layer
    /// left out gets no light and casts no shadow from this light.
    #[serde(
        default = "affects_all_layers",
        skip_serializing_if = "is_affects_all_layers"
    )]
    pub affects_layers: u32,
    /// The picture a Spot or Directional light shines through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<LightCookie>,
    /// Whether a Point or Spot light shows in fog with Light Shafts on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub light_shafts: bool,
}

impl Light {
    /// Match legacy incoming normalize(0.4, 0.8, 0.6) by emitting its opposite.
    pub fn directional(name: Option<String>) -> Self {
        let length = (0.4_f32 * 0.4 + 0.8 * 0.8 + 0.6 * 0.6).sqrt();
        Self {
            name,
            transform: Transform {
                translation: [0.0, 2.0, 0.0],
                rotation: [-(0.8 / length).asin(), 0.4_f32.atan2(0.6), 0.0],
                ..Transform::default()
            },
            enabled: true,
            color: [1.0; 3],
            intensity: 0.72,
            kind: LightKind::Directional {
                shadow: SunShadow::default(),
            },
            affects_layers: AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        }
    }

    /// A bounded technical starting point for relative diffuse illumination.
    pub fn point(name: Option<String>) -> Self {
        Self {
            name,
            transform: Transform {
                translation: [0.0, 2.0, 0.0],
                ..Transform::default()
            },
            enabled: true,
            color: [1.0; 3],
            intensity: 1.0,
            kind: LightKind::Point {
                range: 5.0,
                shadow: LocalShadow::default(),
            },
            affects_layers: AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        }
    }

    pub fn spot(name: Option<String>) -> Self {
        Self {
            kind: LightKind::Spot {
                range: 5.0,
                inner_degrees: 0.0,
                outer_degrees: 45.0,
                shadow: LocalShadow::default(),
            },
            ..Self::point(name)
        }
    }

    pub fn area(name: Option<String>) -> Self {
        Self {
            kind: LightKind::Area {
                shape: AreaShape::default(),
                range: 10.0,
                two_sided: false,
                shadow: LocalShadow::default(),
            },
            ..Self::point(name)
        }
    }

    pub fn display_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.name.as_deref().unwrap_or(id)
    }

    pub fn validate_intensity(intensity: f64) -> Result<(), SceneError> {
        if !(0.0..=16.0).contains(&intensity) {
            return Err(SceneError::Invalid(
                "light intensity must be finite in 0..=16".into(),
            ));
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        validate_name(self.name.as_deref())?;
        self.transform.validate()?;
        if self.transform.scale != [1.0; 3] {
            return Err(SceneError::Invalid("light scale must be exactly 1".into()));
        }
        validate_rgb(&self.color)?;
        Self::validate_intensity(f64::from(self.intensity))?;
        match self.kind {
            LightKind::Directional { shadow } => shadow.validate()?,
            LightKind::Point { range, shadow } => {
                validate_range(range, "point")?;
                shadow.validate()?;
            }
            LightKind::Spot {
                range,
                inner_degrees,
                outer_degrees,
                shadow,
            } => {
                validate_range(range, "spot")?;
                if !(0.0 <= inner_degrees && inner_degrees < outer_degrees && outer_degrees <= 90.0)
                {
                    return Err(SceneError::Invalid(
                        "spot light half-angles require 0 <= inner < outer <= 90 degrees".into(),
                    ));
                }
                shadow.validate()?;
            }
            LightKind::Area {
                shape,
                range,
                two_sided: _,
                shadow,
            } => {
                shape.validate()?;
                validate_range(range, "area")?;
                shadow.validate()?;
            }
        }
        if let Some(cookie) = &self.cookie {
            if !self.kind.takes_cookie() {
                return Err(SceneError::Invalid(
                    "only a spot or directional light takes a cookie".into(),
                ));
            }
            cookie.validate()?;
        }
        Ok(())
    }
}

fn validate_range(range: f32, kind: &str) -> Result<(), SceneError> {
    if !(0.1..=10_000.0).contains(&range) {
        return Err(SceneError::Invalid(format!(
            "{kind} light range must be finite in 0.1..=10000"
        )));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum LightKind {
    Directional {
        #[serde(default, skip_serializing_if = "SunShadow::is_default")]
        shadow: SunShadow,
    },
    Point {
        range: f32,
        #[serde(default, skip_serializing_if = "LocalShadow::is_default")]
        shadow: LocalShadow,
    },
    Spot {
        range: f32,
        inner_degrees: f32,
        outer_degrees: f32,
        #[serde(default, skip_serializing_if = "LocalShadow::is_default")]
        shadow: LocalShadow,
    },
    /// A flat shape that lights from its whole face, along local -Z.
    Area {
        shape: AreaShape,
        /// Metres from the nearest point of the shape.
        range: f32,
        /// Also lights along local +Z.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        two_sided: bool,
        #[serde(default, skip_serializing_if = "LocalShadow::is_default")]
        shadow: LocalShadow,
    },
}

impl LightKind {
    pub fn is_directional(&self) -> bool {
        matches!(self, Self::Directional { .. })
    }

    /// Whether the whole of its object's rotation shows, not only the way
    /// it faces or nothing at all.
    pub fn is_turned(&self) -> bool {
        match self {
            Self::Spot { .. } | Self::Area { .. } => true,
            Self::Directional { .. } | Self::Point { .. } => false,
        }
    }

    pub fn takes_light_shafts(&self) -> bool {
        matches!(self, Self::Point { .. } | Self::Spot { .. })
    }

    pub fn takes_cookie(&self) -> bool {
        match self {
            Self::Spot { .. } | Self::Directional { .. } => true,
            Self::Point { .. } | Self::Area { .. } => false,
        }
    }
}

/// The sizes an area light's Width and Height take, in metres.
pub const AREA_SIZE: (f32, f32) = (0.01, 1000.0);
/// The sizes a disc light's Radius takes, in metres.
pub const AREA_RADIUS: (f32, f32) = (0.01, 500.0);

/// The lit shape of an area light, in its object's local XY plane. The
/// object's scale does not change it, as it does not change a Range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AreaShape {
    Rectangle {
        /// Along local X.
        width: f32,
        /// Along local Y.
        height: f32,
    },
    Disc {
        radius: f32,
    },
}

impl Default for AreaShape {
    fn default() -> Self {
        Self::Rectangle {
            width: 1.0,
            height: 1.0,
        }
    }
}

impl AreaShape {
    /// Square metres of one face.
    pub fn area(&self) -> f32 {
        match *self {
            Self::Rectangle { width, height } => width * height,
            Self::Disc { radius } => std::f32::consts::PI * radius * radius,
        }
    }

    /// Half its size along local X and Y.
    pub fn half_size(&self) -> [f32; 2] {
        match *self {
            Self::Rectangle { width, height } => [width * 0.5, height * 0.5],
            Self::Disc { radius } => [radius; 2],
        }
    }

    /// From the middle to the farthest point.
    pub fn reach(&self) -> f32 {
        match *self {
            Self::Rectangle { width, height } => 0.5 * width.hypot(height),
            Self::Disc { radius } => radius,
        }
    }

    /// The other shape at about the same size.
    pub fn as_disc(&self) -> Self {
        match *self {
            Self::Rectangle { width, height } => Self::Disc {
                radius: (width.min(height) * 0.5).clamp(AREA_RADIUS.0, AREA_RADIUS.1),
            },
            Self::Disc { .. } => *self,
        }
    }

    pub fn as_rectangle(&self) -> Self {
        match *self {
            Self::Rectangle { .. } => *self,
            Self::Disc { radius } => Self::Rectangle {
                width: radius * 2.0,
                height: radius * 2.0,
            },
        }
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        let within = |value: f32, (low, high): (f32, f32)| (low..=high).contains(&value);
        let valid = match *self {
            Self::Rectangle { width, height } => {
                within(width, AREA_SIZE) && within(height, AREA_SIZE)
            }
            Self::Disc { radius } => within(radius, AREA_RADIUS),
        };
        if valid {
            Ok(())
        } else {
            Err(SceneError::Invalid(
                "area light width and height must be in 0.01..=1000 and radius in 0.01..=500"
                    .into(),
            ))
        }
    }
}

/// Where a Directional light with a cookie faces in the world, with the turn
/// about that direction that a sun without one leaves out: the picture's top
/// follows the object's local +Y. `None` when the object has no direction.
pub fn turned_sun_rotation(world: DMat4) -> Option<[f32; 3]> {
    let unit = |axis: DVec3| {
        let magnitude = axis.abs().max_element();
        (magnitude.is_finite() && magnitude > 0.0).then(|| (axis / magnitude).normalize())
    };
    let z = unit(world.z_axis.truncate())?;
    let up = unit(world.y_axis.truncate()).unwrap_or(DVec3::Y);
    let flat = up - z * up.dot(z);
    let y = if flat.length_squared() > 1e-12 {
        flat.normalize()
    } else {
        z.any_orthonormal_vector()
    };
    let turn = DQuat::from_mat3(&DMat3::from_cols(y.cross(z), y, z));
    let (z, y, x) = turn.to_euler(EulerRot::ZYX);
    Some([x as f32, y as f32, z as f32])
}

/// The different cookie pictures one view draws at once.
pub const MAX_COOKIES: usize = 16;
/// The metres a sun's Cookie Size takes.
pub const COOKIE_SIZE: (f32, f32) = (0.01, 10_000.0);
const DEFAULT_COOKIE_SIZE: f32 = 10.0;

fn default_cookie_size() -> f32 {
    DEFAULT_COOKIE_SIZE
}

fn is_default_cookie_size(size: &f32) -> bool {
    *size == DEFAULT_COOKIE_SIZE
}

/// A picture that colours and masks a light. The top of the picture is the
/// light's local +Y and its right side the light's local +X.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightCookie {
    /// A Base Color texture asset ID.
    pub texture: String,
    /// Metres one repeat covers under a Directional light. A Spot light
    /// fits the picture to its outer angle instead.
    #[serde(
        default = "default_cookie_size",
        skip_serializing_if = "is_default_cookie_size"
    )]
    pub size: f32,
}

impl LightCookie {
    pub fn new(texture: impl Into<String>) -> Self {
        Self {
            texture: texture.into(),
            size: DEFAULT_COOKIE_SIZE,
        }
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        validate_id(&self.texture)?;
        if (COOKIE_SIZE.0..=COOKIE_SIZE.1).contains(&self.size) {
            Ok(())
        } else {
            Err(SceneError::Invalid(
                "cookie size must be finite in 0.01..=10000".into(),
            ))
        }
    }
}

fn default_local_depth_bias() -> f32 {
    0.15
}

/// Authored Spot, Point or Area shadow settings, retained when disabled.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalShadow {
    pub enabled: bool,
    #[serde(
        default = "default_local_depth_bias",
        deserialize_with = "deserialize_shadow_bias"
    )]
    pub depth_bias_texels: f32,
    #[serde(default, deserialize_with = "deserialize_shadow_bias")]
    pub normal_bias_texels: f32,
    /// Widens the shadow edge filter: 0 is the sharp 3x3 filter, 1 spreads
    /// it over [`MAX_SOFTNESS_TEXELS`] shadow texels.
    #[serde(
        default,
        skip_serializing_if = "is_sharp",
        deserialize_with = "deserialize_softness"
    )]
    pub softness: f32,
}

impl Default for LocalShadow {
    fn default() -> Self {
        Self {
            enabled: false,
            depth_bias_texels: default_local_depth_bias(),
            normal_bias_texels: 0.0,
            softness: 0.0,
        }
    }
}

impl LocalShadow {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        (if [self.depth_bias_texels, self.normal_bias_texels]
            .into_iter()
            .all(|bias| bias.is_finite() && (0.0..=4.0).contains(&bias))
        {
            Ok(())
        } else {
            Err(SceneError::Invalid(
                "Local shadow depth/normal bias must be finite in 0..=4 shadow texels".into(),
            ))
        })?;
        validate_softness(self.softness)
    }
}

/// Bounded single-map Sun quality. These feasibility defaults remain subject to
/// actual Daylight Study visual/cost evaluation; they are not native acceptance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowQuality {
    #[default]
    Standard,
    High,
}

impl ShadowQuality {
    pub fn map_size(self) -> u32 {
        match self {
            Self::Standard => 1024,
            Self::High => 2048,
        }
    }
}

/// Authored Sun settings, retained even when disabled. Biases are in world
/// shadow-texel units, not normalized depth or screen pixels. Only omission of
/// the entire directional `shadow` field defaults; a present object is complete.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SunShadow {
    pub enabled: bool,
    pub quality: ShadowQuality,
    #[serde(deserialize_with = "deserialize_shadow_bias")]
    pub depth_bias_texels: f32,
    #[serde(deserialize_with = "deserialize_shadow_bias")]
    pub normal_bias_texels: f32,
    /// Widens the shadow edge filter: 0 is the sharp 3x3 filter, 1 spreads
    /// it over [`MAX_SOFTNESS_TEXELS`] shadow texels.
    #[serde(
        default,
        skip_serializing_if = "is_sharp",
        deserialize_with = "deserialize_softness"
    )]
    pub softness: f32,
}

/// The filter radius, in shadow texels, at Softness 1.
pub const MAX_SOFTNESS_TEXELS: f32 = 4.0;

fn is_sharp(softness: &f32) -> bool {
    *softness == 0.0
}

fn deserialize_softness<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let value = f64::deserialize(deserializer)?;
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(serde::de::Error::custom(
            "shadow softness must be finite in 0..=1",
        ));
    }
    Ok(value as f32)
}

fn validate_softness(softness: f32) -> Result<(), SceneError> {
    if (0.0..=1.0).contains(&softness) {
        Ok(())
    } else {
        Err(SceneError::Invalid(
            "shadow softness must be finite in 0..=1".into(),
        ))
    }
}

fn deserialize_shadow_bias<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let value = f64::deserialize(deserializer)?;
    if !value.is_finite() || !(0.0..=4.0).contains(&value) {
        return Err(serde::de::Error::custom(
            "Sun shadow bias must be finite in 0..=4 texels",
        ));
    }
    Ok(value as f32)
}

impl Default for SunShadow {
    fn default() -> Self {
        Self {
            enabled: false,
            quality: ShadowQuality::Standard,
            // The smallest pair that leaves flat ground clean under the
            // default sun; see `sun_shadow_default_bias_gpu_probe`.
            depth_bias_texels: 0.5,
            normal_bias_texels: 1.0,
            softness: 0.0,
        }
    }
}

impl SunShadow {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        (if [self.depth_bias_texels, self.normal_bias_texels]
            .into_iter()
            .all(|bias| bias.is_finite() && (0.0..=4.0).contains(&bias))
        {
            Ok(())
        } else {
            Err(SceneError::Invalid(
                "Sun shadow depth/normal bias must be finite in 0..=4 shadow texels".into(),
            ))
        })?;
        validate_softness(self.softness)
    }
}

fn validate_rgb(color: &[f32; 3]) -> Result<(), SceneError> {
    if color
        .iter()
        .all(|channel| channel.is_finite() && (0.0..=1.0).contains(channel))
    {
        Ok(())
    } else {
        Err(SceneError::Invalid(
            "lighting color channels must be finite in 0..=1".into(),
        ))
    }
}

// Serde's internally tagged unit-variant visitor ignores map payload fields even
// with deny_unknown_fields. Deserialize its empty payload as a strict struct.
fn deserialize_empty_variant<'de, D>(deserializer: D) -> Result<(), D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(deserializer).map(|_| ())
}

#[cfg(test)]
#[path = "lighting_area_tests.rs"]
mod area_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sun_shadow_stored_before_the_default_changed_keeps_its_values() {
        // Scenes saved with shadows on wrote the whole object, old biases included.
        let stored = json!({"type":"directional","shadow":{
            "enabled":true,"quality":"standard","depth_bias_texels":0.15,"normal_bias_texels":0.0}});
        let kind: LightKind = serde_json::from_value(stored).unwrap();
        assert_eq!(
            kind,
            LightKind::Directional {
                shadow: SunShadow {
                    enabled: true,
                    quality: ShadowQuality::Standard,
                    depth_bias_texels: 0.15,
                    normal_bias_texels: 0.0,
                    softness: 0.0,
                }
            }
        );
        let written = serde_json::to_value(&kind).unwrap();
        assert!(written.get("shadow").is_some());
        assert_eq!(serde_json::from_value::<LightKind>(written).unwrap(), kind);
        // A sun without shadows stores nothing and picks up the current default.
        let plain: LightKind = serde_json::from_value(json!({"type":"directional"})).unwrap();
        assert_eq!(
            plain,
            LightKind::Directional {
                shadow: SunShadow::default()
            }
        );
        let stock = SunShadow::default();
        assert!(!stock.enabled);
        assert_eq!(
            (stock.depth_bias_texels, stock.normal_bias_texels),
            (0.5, 1.0)
        );
        assert_eq!(
            serde_json::to_value(plain).unwrap(),
            json!({"type":"directional"})
        );
    }

    #[test]
    fn wire_roundtrip_keeps_modes_and_rejects_unknown_variant_payloads() {
        for lighting in [
            Lighting::Legacy,
            Lighting::authored_default("sun"),
            Lighting::Authored {
                ambient: Ambient {
                    color: [1.0; 3],
                    intensity: 0.0,
                },
                lights: BTreeMap::new(),
            },
        ] {
            lighting.validate().unwrap();
            let value = serde_json::to_value(&lighting).unwrap();
            assert_eq!(serde_json::from_value::<Lighting>(value).unwrap(), lighting);
        }
        assert_eq!(
            serde_json::to_value(Lighting::Legacy).unwrap(),
            json!({"mode": "legacy"})
        );
        for value in [
            json!({"mode": "legacy", "ambient": {"color": [1, 1, 1], "intensity": 0.28}}),
            json!({"mode": "legacy", "shadow": null}),
            json!({"mode": "authored", "ambient": {"color": [1, 1, 1], "intensity": 0.28}, "lights": {}, "extra": true}),
            json!({"mode": "authored", "ambient": {"color": [1, 1, 1], "intensity": 0.28, "extra": true}, "lights": {}}),
        ] {
            assert!(serde_json::from_value::<Lighting>(value).is_err());
        }
        for value in [
            json!({"type": "directional", "range": 5}),
            json!({"type": "point", "range": 5, "extra": true}),
            json!({"type": "point", "range": 5, "shadow": null}),
        ] {
            assert!(serde_json::from_value::<LightKind>(value).is_err());
        }
        let mut value = serde_json::to_value(Light::point(None)).unwrap();
        assert!(value.get("name").is_none());
        assert_eq!(
            serde_json::from_value::<Light>(value.clone()).unwrap(),
            Light::point(None)
        );
        value["id"] = json!("misplaced-id");
        assert!(serde_json::from_value::<Light>(value).is_err());
    }

    // Unique risk: disabled nondefault settings must persist, while omission is
    // the only defaulting path and a present shadow object must be complete.
    #[test]
    fn sun_shadow_schema_defaults_and_bias_limits_preserve_disabled_settings() {
        let default = SunShadow::default();
        let directional = LightKind::Directional { shadow: default };
        assert_eq!(
            serde_json::to_value(&directional).unwrap(),
            json!({"type": "directional"})
        );
        assert_eq!(
            serde_json::from_value::<LightKind>(json!({"type": "directional"})).unwrap(),
            directional
        );
        assert_eq!(ShadowQuality::Standard.map_size(), 1024);
        assert_eq!(ShadowQuality::High.map_size(), 2048);
        let disabled = SunShadow {
            enabled: false,
            quality: ShadowQuality::High,
            depth_bias_texels: 1.25,
            normal_bias_texels: 0.5,
            softness: 0.0,
        };
        let value = serde_json::to_value(LightKind::Directional { shadow: disabled }).unwrap();
        assert_eq!(value["shadow"]["quality"], "high");
        assert_eq!(
            serde_json::from_value::<LightKind>(value.clone()).unwrap(),
            LightKind::Directional { shadow: disabled }
        );
        for field in [
            "enabled",
            "quality",
            "depth_bias_texels",
            "normal_bias_texels",
        ] {
            let mut incomplete = value.clone();
            incomplete["shadow"].as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<LightKind>(incomplete).is_err(),
                "{field}"
            );
        }
        for shadow in [
            serde_json::Value::Null,
            json!({}),
            json!({"enabled": false, "quality": "ultra", "depth_bias_texels": 0.15, "normal_bias_texels": 0}),
            json!({"enabled": false, "quality": "standard", "depth_bias_texels": 0.15, "normal_bias_texels": 0, "extra": true}),
        ] {
            assert!(serde_json::from_value::<LightKind>(
                json!({"type": "directional", "shadow": shadow})
            )
            .is_err());
        }
        // Scene/history/recovery ingestion must agree with MCP and packaging:
        // f32 narrowing cannot turn an out-of-range original into valid data.
        for field in ["depth_bias_texels", "normal_bias_texels"] {
            for bias in [-1e-50_f64, 4.0000000001] {
                let mut invalid = value.clone();
                invalid["shadow"][field] = json!(bias);
                assert!(
                    serde_json::from_value::<LightKind>(invalid).is_err(),
                    "{field}: {bias}"
                );
            }
        }
        for bias in [0.0, 4.0, f32::NAN, f32::INFINITY, -0.1, 4.1] {
            let expected_valid = bias.is_finite() && (0.0..=4.0).contains(&bias);
            for shadow in [
                SunShadow {
                    depth_bias_texels: bias,
                    ..default
                },
                SunShadow {
                    normal_bias_texels: bias,
                    ..default
                },
            ] {
                assert_eq!(shadow.validate().is_ok(), expected_valid);
                let mut light = Light::directional(None);
                light.kind = LightKind::Directional { shadow };
                assert_eq!(light.validate().is_ok(), expected_valid);
            }
        }
    }

    #[test]
    fn finite_ranges_names_and_unit_scale_are_validated_at_ingestion() {
        let mut light = Light::point(None);
        for intensity in [0.0, 16.0] {
            light.intensity = intensity;
            light.validate().unwrap();
        }
        for intensity in [f32::NAN, f32::INFINITY, -0.1, 16.1] {
            light.intensity = intensity;
            assert!(light.validate().is_err());
        }
        light.intensity = 1.0;
        for range in [0.1, 10_000.0] {
            light.kind = LightKind::Point {
                range,
                shadow: LocalShadow::default(),
            };
            light.validate().unwrap();
        }
        for range in [f32::NAN, f32::INFINITY, 0.09, 10_001.0] {
            light.kind = LightKind::Point {
                range,
                shadow: LocalShadow::default(),
            };
            assert!(light.validate().is_err());
        }
        light.kind = LightKind::Point {
            range: 5.0,
            shadow: LocalShadow::default(),
        };
        for color in [[f32::NAN, 1.0, 1.0], [0.0, -0.1, 1.0], [0.0, 1.0, 1.1]] {
            light.color = color;
            assert!(light.validate().is_err());
            assert!(Ambient {
                color,
                intensity: 0.28
            }
            .validate()
            .is_err());
        }
        light.color = [1.0; 3];
        light.transform.scale[0] = 1.001;
        assert!(light.validate().is_err());
        light.transform.scale = [1.0; 3];
        light.transform.translation[0] = f32::INFINITY;
        assert!(light.validate().is_err());
        light.transform.translation = [0.0; 3];
        light.name = Some(" invalid ".into());
        assert!(light.validate().is_err());
        for intensity in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(Ambient {
                color: [1.0; 3],
                intensity
            }
            .validate()
            .is_err());
        }
        for intensity in [0.0, 1.0] {
            Ambient {
                color: [1.0; 3],
                intensity,
            }
            .validate()
            .unwrap();
        }
    }

    #[test]
    fn disabled_lights_still_occupy_capacity_and_ids_use_shared_grammar() {
        let mut lighting = Lighting::authored_default("sun");
        let Lighting::Authored { lights, .. } = &mut lighting else {
            unreachable!()
        };
        for index in 0..MAX_POINT_LIGHTS {
            let mut point = Light::point(None);
            point.enabled = false;
            lights.insert(format!("point-{index}"), point);
        }
        lighting.validate().unwrap();
        assert_eq!(lighting.light_count(), MAX_LIGHTS);
        assert_eq!(lighting.lights().count(), MAX_LIGHTS);
        assert!(lighting.light("sun").is_some());
        let Lighting::Authored { lights, .. } = &mut lighting else {
            unreachable!()
        };
        lights.insert("extra-point".into(), Light::point(None));
        assert!(lighting.validate().is_err());
        let Lighting::Authored { lights, .. } = &mut lighting else {
            unreachable!()
        };
        lights.remove("extra-point");
        lights.remove("point-0");
        let mut extra_sun = Light::directional(None);
        extra_sun.enabled = false;
        lights.insert("extra-sun".into(), extra_sun);
        assert!(lighting.validate().is_err());
        let mut too_many_points = Lighting::Authored {
            ambient: Ambient::default(),
            lights: (0..=MAX_POINT_LIGHTS)
                .map(|index| (format!("point-{index}"), Light::point(None)))
                .collect(),
        };
        assert!(too_many_points.validate().is_err());
        let Lighting::Authored { lights, .. } = &mut too_many_points else {
            unreachable!()
        };
        lights.clear();
        lights.insert("invalid id".into(), Light::point(None));
        assert!(too_many_points.validate().is_err());
        assert_eq!(Lighting::Legacy.light_count(), 0);
        assert_eq!(Lighting::Legacy.lights().count(), 0);
        assert!(Lighting::Legacy.light("sun").is_none());
    }

    #[test]
    fn default_sun_emits_opposite_legacy_incoming_direction() {
        let sun = Light::directional(Some("Sun".into()));
        sun.validate().unwrap();
        let [pitch, yaw, roll] = sun.transform.rotation;
        assert_eq!(roll, 0.0);
        // Apply Rx then Ry to local -Z; Rz is identity for this constructor.
        let emitted = [
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        ];
        let length = (0.4_f32 * 0.4 + 0.8 * 0.8 + 0.6 * 0.6).sqrt();
        for (actual, incoming) in emitted.into_iter().zip([0.4, 0.8, 0.6]) {
            assert!((actual + incoming / length).abs() < 1.0e-6);
        }
        assert_eq!(sun.intensity, 0.72);
        assert_eq!(Ambient::default().intensity, 0.28);
    }

    #[test]
    fn clustered_lighting_accepts_up_to_1024_local_lights_and_rejects_overflow() {
        for count in [64, MAX_CLUSTERED_LOCAL_LIGHTS] {
            let lights: BTreeMap<String, Light> = (0..count)
                .map(|index| (format!("local-{index:04}"), Light::point(None)))
                .collect();
            let clustered = Lighting::Authored {
                ambient: Ambient::default(),
                lights,
            };
            clustered.validate_clustered().unwrap();
            assert!(clustered.validate().is_err());
        }
        let mut overflow: BTreeMap<String, Light> = (0..=MAX_CLUSTERED_LOCAL_LIGHTS)
            .map(|index| (format!("local-{index:04}"), Light::point(None)))
            .collect();
        let too_many = Lighting::Authored {
            ambient: Ambient::default(),
            lights: overflow.clone(),
        };
        assert!(too_many.validate_clustered().is_err());
        // Total includes 1 directional + 1024 locals = 1025 total, still valid.
        overflow.remove("local-0000");
        overflow.insert("sun".into(), Light::directional(None));
        Lighting::Authored {
            ambient: Ambient::default(),
            lights: overflow,
        }
        .validate_clustered()
        .unwrap();
    }

    #[test]
    fn local_shadow_schema_defaults_and_rejects_invalid_payloads() {
        let point = Light::point(None).kind;
        assert_eq!(
            serde_json::to_value(&point).unwrap(),
            json!({"type":"point","range":5.0})
        );
        assert_eq!(
            serde_json::from_value::<LightKind>(json!({"type":"point","range":5.0})).unwrap(),
            point
        );
        let spot_enabled = serde_json::from_value::<LightKind>(json!({
            "type": "spot",
            "range": 8.0,
            "inner_degrees": 10.0,
            "outer_degrees": 35.0,
            "shadow": {"enabled": true}
        }))
        .unwrap();
        assert_eq!(
            spot_enabled,
            LightKind::Spot {
                range: 8.0,
                inner_degrees: 10.0,
                outer_degrees: 35.0,
                shadow: LocalShadow {
                    enabled: true,
                    depth_bias_texels: 0.15,
                    normal_bias_texels: 0.0,
                    softness: 0.0,
                },
            }
        );
        for bad in [
            json!({"type":"point","range":5,"shadow":null}),
            json!({"type":"point","range":5,"shadow":{}}),
            json!({"type":"point","range":5,"shadow":{"enabled":true,"extra":1}}),
            json!({"type":"point","range":5,"shadow":{"enabled":true,"depth_bias_texels":-0.1}}),
            json!({"type":"spot","range":5,"inner_degrees":0,"outer_degrees":45,"shadow":{"enabled":true,"normal_bias_texels":4.1}}),
        ] {
            assert!(
                serde_json::from_value::<LightKind>(bad.clone()).is_err(),
                "{bad}"
            );
        }
    }
}
