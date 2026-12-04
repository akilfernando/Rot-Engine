//! Player graphics quality: the render scale and what a view draws with.
use serde::{Deserialize, Deserializer, Serialize};

/// The smallest fraction of the output size the 3D scene may render at.
pub const MIN_RENDER_SCALE: f32 = 0.5;
/// The largest; the scene renders at the output size.
pub const MAX_RENDER_SCALE: f32 = 1.0;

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

/// What one game view draws with. The default draws exactly as a view
/// without quality settings does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResolvedQuality {
    /// The fraction of the output size the 3D scene and its
    /// post-processing render at before they are scaled up.
    pub render_scale: RenderScale,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_scale_accepts_its_range_and_names_the_refusal() {
        assert_eq!(RenderScale::new(0.5).unwrap().get(), 0.5);
        assert!(RenderScale::new(1.0).unwrap().is_full());
        assert!(!RenderScale::new(0.75).unwrap().is_full());
        for refused in [0.49, 1.01, f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert_eq!(
                RenderScale::new(refused).unwrap_err(),
                "Render scale must be a number from 0.5 to 1"
            );
        }
        assert_eq!(
            serde_json::from_str::<RenderScale>("0.75").unwrap(),
            RenderScale::new(0.75).unwrap()
        );
        assert!(serde_json::from_str::<RenderScale>("2").is_err());
        assert_eq!(serde_json::to_string(&RenderScale::FULL).unwrap(), "1.0");
        assert_eq!(ResolvedQuality::default().render_scale, RenderScale::FULL);
    }
}
