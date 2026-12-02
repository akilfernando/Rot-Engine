//! One drag of the terrain brush: the stamps it has made so far. A stroke
//! starts with a stamp where the button went down, adds one whenever the
//! pointer has moved a quarter of the radius from the last, and, for Raise,
//! Lower and Smooth, every tenth of a second while the pointer is held still.
use rot_assets::{TerrainBrush, TerrainBrushMode, MAX_TERRAIN_STROKE};

/// Seconds between stamps while the pointer is held still.
const HOLD_INTERVAL: f64 = 0.1;

pub(super) struct Stroke {
    brushes: Vec<TerrainBrush>,
    /// When the newest stamp was made, in egui seconds.
    stamped_at: f64,
}

impl Stroke {
    /// Start a stroke with its first stamp.
    pub(super) fn begin(brush: TerrainBrush, now: f64) -> Self {
        Self {
            brushes: vec![brush],
            stamped_at: now,
        }
    }

    /// Offer the brush under the pointer. Returns it when it becomes the
    /// stroke's next stamp.
    pub(super) fn follow(&mut self, brush: TerrainBrush, now: f64) -> Option<TerrainBrush> {
        let last = self.brushes.last()?;
        if self.full() {
            return None;
        }
        let moved = (brush.center[0] - last.center[0]).hypot(brush.center[1] - last.center[1]);
        let holds = matches!(
            brush.mode,
            TerrainBrushMode::Raise | TerrainBrushMode::Lower | TerrainBrushMode::Smooth
        );
        if moved >= brush.radius / 4.0 || (holds && now - self.stamped_at >= HOLD_INTERVAL) {
            self.brushes.push(brush);
            self.stamped_at = now;
            return Some(brush);
        }
        None
    }

    /// Whether the stroke holds as many stamps as one write takes.
    pub(super) fn full(&self) -> bool {
        self.brushes.len() >= MAX_TERRAIN_STROKE
    }

    /// The stamps, in the order they were made.
    pub(super) fn finish(self) -> Vec<TerrainBrush> {
        self.brushes
    }
}
