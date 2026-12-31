//! Light Shafts: the sun and chosen lights shining through a scene's fog.
//!
//! [`LightShafts`] is part of [`crate::Fog`] and is left out of a file while
//! it holds its defaults. A Point or Spot Light joins in with its own Light
//! Shafts switch.
use crate::SceneError;
use serde::{Deserialize, Serialize};

/// Multiplies the light the fog scatters towards the camera.
pub const SHAFT_STRENGTH: (f32, f32) = (0.0, 16.0);
/// How far the glow leans towards the light: 0 glows the same from every
/// side.
pub const SHAFT_SCATTERING: (f32, f32) = (0.0, 0.9);

/// How finely the shafts, or a scene's reflections, are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaftQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl ShaftQuality {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];
}

/// The most a quality level lets a scene's shafts or reflections take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaftLimit {
    Off,
    Low,
    Medium,
    High,
}

impl ShaftLimit {
    pub const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    /// The name scripts and Project Settings show.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    /// The scene's quality, or this one where that is lower; none when off.
    pub fn apply(self, quality: ShaftQuality) -> Option<ShaftQuality> {
        let most = match self {
            Self::Off => return None,
            Self::Low => ShaftQuality::Low,
            Self::Medium => ShaftQuality::Medium,
            Self::High => ShaftQuality::High,
        };
        Some(quality.min(most))
    }
}

fn default_strength() -> f32 {
    LightShafts::default().strength
}
fn default_scattering() -> f32 {
    LightShafts::default().scattering
}
fn is_default_strength(value: &f32) -> bool {
    *value == default_strength()
}
fn is_default_scattering(value: &f32) -> bool {
    *value == default_scattering()
}
fn is_default_quality(value: &ShaftQuality) -> bool {
    *value == ShaftQuality::default()
}

/// The light a scene's fog scatters towards the camera, on top of its colour.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightShafts {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    #[serde(
        default = "default_strength",
        skip_serializing_if = "is_default_strength"
    )]
    pub strength: f32,
    #[serde(
        default = "default_scattering",
        skip_serializing_if = "is_default_scattering"
    )]
    pub scattering: f32,
    #[serde(default, skip_serializing_if = "is_default_quality")]
    pub quality: ShaftQuality,
}

impl Default for LightShafts {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 1.0,
            scattering: 0.3,
            quality: ShaftQuality::default(),
        }
    }
}

impl LightShafts {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        for (value, (low, high), label) in [
            (self.strength, SHAFT_STRENGTH, "strength"),
            (self.scattering, SHAFT_SCATTERING, "scattering"),
        ] {
            if !value.is_finite() || !(low..=high).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "light shafts {label} must be finite in {low}..={high}"
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fog, Light};
    use serde_json::json;

    #[test]
    fn a_file_holds_only_what_was_changed() {
        let plain = serde_json::to_value(Fog::mist()).unwrap();
        assert!(plain.get("light_shafts").is_none());
        let mut fog = Fog::mist();
        fog.light_shafts.enabled = true;
        let stored = serde_json::to_value(fog).unwrap();
        assert_eq!(stored["light_shafts"], json!({"enabled": true}));
        assert_eq!(serde_json::from_value::<Fog>(stored).unwrap(), fog);
        // Settings made before the switch is turned off again are kept.
        fog.light_shafts = LightShafts {
            enabled: false,
            strength: 2.5,
            scattering: 0.0,
            quality: ShaftQuality::High,
        };
        let stored = serde_json::to_value(fog).unwrap();
        assert_eq!(
            stored["light_shafts"],
            json!({"strength": 2.5, "scattering": 0.0, "quality": "high"})
        );
        assert_eq!(serde_json::from_value::<Fog>(stored).unwrap(), fog);
        let mut light = Light::point(None);
        let stored = serde_json::to_value(&light).unwrap();
        assert!(stored.get("light_shafts").is_none());
        light.light_shafts = true;
        let stored = serde_json::to_value(&light).unwrap();
        assert_eq!(stored["light_shafts"], json!(true));
        assert_eq!(serde_json::from_value::<Light>(stored).unwrap(), light);
    }

    #[test]
    fn values_out_of_range_are_refused() {
        Fog::mist().validate().unwrap();
        for (strength, scattering) in [
            (-0.1, 0.5),
            (16.1, 0.5),
            (f32::NAN, 0.5),
            (1.0, -0.1),
            (1.0, 0.95),
            (1.0, f32::INFINITY),
        ] {
            let mut fog = Fog::mist();
            fog.light_shafts = LightShafts {
                strength,
                scattering,
                ..Default::default()
            };
            assert!(fog.validate().is_err(), "{strength} {scattering}");
        }
        for wire in [
            json!({"quality": "ultra"}),
            json!({"enabled": 1}),
            json!({"colour": 1}),
        ] {
            assert!(
                serde_json::from_value::<LightShafts>(wire.clone()).is_err(),
                "{wire}"
            );
        }
    }

    #[test]
    fn a_limit_lowers_a_quality_and_never_raises_it() {
        use ShaftQuality::{High, Low, Medium};
        for quality in ShaftQuality::ALL {
            assert_eq!(ShaftLimit::Off.apply(quality), None);
            assert_eq!(ShaftLimit::Low.apply(quality), Some(Low));
            assert_eq!(ShaftLimit::Medium.apply(quality), Some(quality.min(Medium)));
            assert_eq!(ShaftLimit::High.apply(quality), Some(quality.min(High)));
        }
    }
}
