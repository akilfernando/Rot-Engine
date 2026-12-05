//! Per-object shadow casting carried beside projected renderer rows.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Whether a renderer casts a shadow and whether it is drawn.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CastShadows {
    /// Drawn and casts a shadow.
    #[default]
    On,
    /// Drawn without casting a shadow.
    Off,
    /// Casts a shadow without being drawn.
    ShadowsOnly,
}

impl CastShadows {
    pub const ALL: [Self; 3] = [Self::On, Self::Off, Self::ShadowsOnly];

    pub fn is_on(&self) -> bool {
        *self == Self::On
    }

    /// The name scenes, MCP and Lua use.
    pub fn name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::ShadowsOnly => "shadows_only",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    pub fn casts(self) -> bool {
        self != Self::Off
    }

    pub fn drawn(self) -> bool {
        self != Self::ShadowsOnly
    }
}

/// Cast modes aligned with projected renderer rows. No vector is allocated
/// while every row casts and is drawn, so scenes at defaults carry nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShadowCastRows(Option<Arc<Vec<CastShadows>>>);

impl ShadowCastRows {
    /// Record a row that is not On; rows in between stay On.
    pub fn set_row(rows: &mut Vec<CastShadows>, index: usize, mode: CastShadows) {
        if mode.is_on() {
            return;
        }
        if rows.len() <= index {
            rows.resize(index + 1, CastShadows::On);
        }
        rows[index] = mode;
    }

    pub fn new(rows: Vec<CastShadows>) -> Self {
        Self(
            rows.iter()
                .any(|mode| !mode.is_on())
                .then(|| Arc::new(rows)),
        )
    }

    pub fn row(&self, index: usize) -> CastShadows {
        self.0
            .as_deref()
            .and_then(|rows| rows.get(index))
            .copied()
            .unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_at_defaults_allocate_nothing_and_read_on() {
        let mut rows = Vec::new();
        ShadowCastRows::set_row(&mut rows, 3, CastShadows::On);
        assert!(rows.is_empty());
        let rows = ShadowCastRows::new(rows);
        assert!(rows.is_empty());
        assert_eq!(rows.row(7), CastShadows::On);

        let mut rows = Vec::new();
        ShadowCastRows::set_row(&mut rows, 2, CastShadows::ShadowsOnly);
        ShadowCastRows::set_row(&mut rows, 0, CastShadows::Off);
        let rows = ShadowCastRows::new(rows);
        assert_eq!(rows.row(0), CastShadows::Off);
        assert_eq!(rows.row(1), CastShadows::On);
        assert_eq!(rows.row(2), CastShadows::ShadowsOnly);
        assert_eq!(rows.row(3), CastShadows::On);
    }

    #[test]
    fn names_round_trip_through_serde() {
        for mode in CastShadows::ALL {
            let text = serde_json::to_string(&mode).unwrap();
            assert_eq!(text, format!("\"{}\"", mode.name()));
            assert_eq!(serde_json::from_str::<CastShadows>(&text).unwrap(), mode);
            assert_eq!(CastShadows::from_name(mode.name()), Some(mode));
        }
        assert_eq!(CastShadows::from_name("two_sided"), None);
    }
}

#[cfg(test)]
#[path = "shadows_save_tests.rs"]
mod save_tests;
