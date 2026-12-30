//! Screen-Space Reflections: polished surfaces mirror what the picture
//! shows, over their baked reflection.
use crate::{ShaftLimit, ShaftQuality};
use serde::{Deserialize, Serialize};

/// How finely the mirrored picture is looked for: Light Shafts' choices.
pub type ReflectionQuality = ShaftQuality;
/// The most a quality level lets a scene's reflections take, or Off.
pub type ReflectionLimit = ShaftLimit;

/// Part of [`crate::PostProcess`], and left out of a file while it holds its
/// defaults. A Volume and a script reach the same values by name.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenReflectionSettings {
    pub enabled: bool,
    /// How much of the baked reflection the mirrored picture replaces.
    pub intensity: f32,
    /// How far from a surface, in metres, it still mirrors a thing.
    pub distance: f32,
    /// Surfaces this rough or rougher keep their baked reflection; near it
    /// the mirrored picture fades out.
    pub roughness_limit: f32,
    /// How deep, in metres, a thing is taken to be behind what shows of it.
    pub thickness: f32,
    pub quality: ReflectionQuality,
}

impl Default for ScreenReflectionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 1.0,
            distance: 20.0,
            roughness_limit: 0.5,
            thickness: 0.3,
            quality: ReflectionQuality::Medium,
        }
    }
}

impl ScreenReflectionSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The quality to draw at under a quality level's limit; none while
    /// nothing would be drawn.
    pub fn drawn(&self, limit: Option<ReflectionLimit>) -> Option<ReflectionQuality> {
        if !self.enabled || self.intensity <= 0.0 {
            return None;
        }
        match limit {
            Some(limit) => limit.apply(self.quality),
            None => Some(self.quality),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PostProcess;
    use serde_json::json;

    #[test]
    fn a_scene_without_the_setting_keeps_its_bytes_and_draws_none() {
        for post in [
            PostProcess::default(),
            PostProcess::cinematic(),
            PostProcess::performance(),
        ] {
            assert_eq!(post.screen_reflections.drawn(None), None);
            let text = serde_json::to_string(&post).unwrap();
            assert!(!text.contains("reflections"), "{text}");
        }
        let on: PostProcess =
            serde_json::from_value(json!({"screen_reflections": {"enabled": true}})).unwrap();
        on.validate().unwrap();
        assert_eq!(
            on.screen_reflections,
            ScreenReflectionSettings {
                enabled: true,
                ..Default::default()
            }
        );
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(
            serde_json::from_value::<PostProcess>(wire.clone()).unwrap(),
            on
        );
        assert_eq!(wire["screen_reflections"]["quality"], "medium");
    }

    #[test]
    fn values_out_of_range_and_unknown_names_are_refused() {
        for bad in [
            json!({"intensity": 1.5}),
            json!({"distance": 0.0}),
            json!({"distance": 501.0}),
            json!({"roughness_limit": 0.05}),
            json!({"thickness": 0.0}),
        ] {
            let post: PostProcess =
                serde_json::from_value(json!({"screen_reflections": bad})).unwrap();
            assert!(post.validate().is_err(), "{post:?}");
        }
        for unknown in [json!({"steps": 4}), json!({"quality": "off"})] {
            assert!(
                serde_json::from_value::<PostProcess>(json!({"screen_reflections": unknown}))
                    .is_err()
            );
        }
    }

    #[test]
    fn a_quality_level_lowers_or_stops_them() {
        use ReflectionQuality as Q;
        let on = ScreenReflectionSettings {
            enabled: true,
            quality: Q::High,
            ..Default::default()
        };
        assert_eq!(on.drawn(None), Some(Q::High));
        assert_eq!(on.drawn(Some(ReflectionLimit::Low)), Some(Q::Low));
        assert_eq!(on.drawn(Some(ReflectionLimit::Off)), None);
        let low = ScreenReflectionSettings {
            quality: Q::Low,
            ..on
        };
        assert_eq!(low.drawn(Some(ReflectionLimit::High)), Some(Q::Low));
        let none = ScreenReflectionSettings {
            intensity: 0.0,
            ..on
        };
        assert_eq!(none.drawn(None), None);
    }
}
