//! The part of a screen a phone's notch, corners and system bars leave
//! free. Nothing here is saved: whoever shows the game says what its screen
//! keeps clear, and a window on a desktop keeps nothing.
use super::{UiDrawPlan, UiFrame, UiRect};
use std::sync::Arc;

/// Pixels to keep clear along each edge of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SafeArea {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl SafeArea {
    /// The edges a screen of `size` has room for: none along an axis whose
    /// two edges meet.
    pub fn fitted(self, size: [u32; 2]) -> Self {
        let axis = |near: u32, far: u32, length: u32| {
            if u64::from(near) + u64::from(far) >= u64::from(length) {
                return (0, 0);
            }
            (near, far)
        };
        let (left, right) = axis(self.left, self.right, size[0]);
        let (top, bottom) = axis(self.top, self.bottom, size[1]);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The same as parts of a screen of `size`, from 0 to 1. Zero along
    /// an axis without room.
    pub fn parts(self, size: [u32; 2]) -> SafeParts {
        let fitted = self.fitted(size);
        let part = |edge: u32, length: u32| edge as f32 / length.max(1) as f32;
        SafeParts {
            left: part(fitted.left, size[0]),
            top: part(fitted.top, size[1]),
            right: part(fitted.right, size[0]),
            bottom: part(fitted.bottom, size[1]),
        }
    }
}

/// What to keep clear along each edge, as a part of the width or height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeParts {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SafeParts {
    pub fn is_whole(self) -> bool {
        self == Self::default()
    }

    /// An element's anchors on the whole screen that put it where its own
    /// put it inside the safe area.
    pub fn place(self, rect: &UiRect) -> UiRect {
        let mut placed = rect.clone();
        for anchor in [&mut placed.anchor_min, &mut placed.anchor_max] {
            anchor[0] = self.left + anchor[0] * (1.0 - self.left - self.right);
            // Anchors count up from the bottom.
            anchor[1] = self.bottom + anchor[1] * (1.0 - self.top - self.bottom);
        }
        placed
    }
}

impl UiFrame {
    /// Whether a Canvas on screen keeps its content inside the safe area.
    pub fn has_safe_area(&self) -> bool {
        self.plan.layers.iter().any(|layer| layer.safe_area)
    }

    /// Whether an object is placed inside the safe area: directly on a
    /// Canvas that asks for it.
    pub fn in_safe_area(&self, owner_index: usize) -> bool {
        self.plan.layers.iter().any(|layer| {
            layer.safe_area
                && layer
                    .rows
                    .iter()
                    .any(|row| row.parent.is_none() && row.owner_index == owner_index)
        })
    }
}

/// Places the elements of every Canvas with Safe Area on inside the area,
/// once for as long as neither the plan nor the area changes.
#[derive(Default)]
pub struct SafePlacer {
    last: Option<(Arc<UiDrawPlan>, SafeParts, Arc<UiDrawPlan>)>,
}

impl SafePlacer {
    /// Drawing, input, fitted Texts and Follow all read the anchors this
    /// moves, so none of them needs to know. `frame` is straight from its
    /// plan. Returns whether anything moved.
    pub fn place(&mut self, frame: &mut UiFrame, area: SafeParts) -> bool {
        if area.is_whole() || !frame.has_safe_area() {
            self.last = None;
            return false;
        }
        if let Some((from, seen, placed)) = &self.last {
            if Arc::ptr_eq(from, &frame.plan) && *seen == area {
                frame.plan = Arc::clone(placed);
                return true;
            }
        }
        let from = Arc::clone(&frame.plan);
        let plan = Arc::make_mut(&mut frame.plan);
        for layer in plan.layers.iter_mut().filter(|layer| layer.safe_area) {
            for row in layer.rows.iter_mut().filter(|row| row.parent.is_none()) {
                if let Some(rect) = &mut row.rect {
                    *rect = area.place(rect);
                }
            }
        }
        self.last = Some((from, area, Arc::clone(&frame.plan)));
        true
    }
}

#[cfg(test)]
#[path = "game_ui_safe_area_tests.rs"]
mod tests;
