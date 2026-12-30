//! Which way the shown language reads, and a Canvas turned round for one
//! that reads from right to left.
//!
//! A Canvas with Mirror for Right-to-Left on is laid out as authored first,
//! Layout Groups included, and each rectangle is then reflected inside its
//! parent. So a row runs from the right, a column's left-aligned items are
//! at its right, and a panel at the left edge is at the right edge, with no
//! rule for any of them. Nothing here is saved, and scripts keep reading and
//! writing the authored places.
use super::{UiAlignX, UiDrawPlan, UiElement, UiFillDirection, UiFrame, UiRect};
use crate::localization::direction::TextDirection;
use std::sync::Arc;

/// How the shown language reads, and the plan it is drawn with.
#[derive(Clone, Debug, Default)]
pub struct UiDirection {
    /// The language shown reads from right to left.
    pub right_to_left: bool,
    /// Present when a Canvas asks to be mirrored.
    pub(crate) mirror: Option<Arc<UiMirror>>,
}

/// A plan with a Canvas that is mirrored for a right-to-left language, both
/// ways. Each is made once, so what is kept for a plan stays kept.
#[derive(Debug)]
pub struct UiMirror {
    pub(crate) authored: Arc<UiDrawPlan>,
    pub(crate) mirrored: Arc<UiDrawPlan>,
}

impl UiMirror {
    /// None when `plan` has no Canvas to mirror.
    pub(crate) fn new(plan: &Arc<UiDrawPlan>) -> Option<Arc<Self>> {
        if !plan.layers.iter().any(|layer| layer.mirror) {
            return None;
        }
        let mut mirrored = UiDrawPlan::clone(plan);
        for layer in mirrored.layers.iter_mut().filter(|layer| layer.mirror) {
            for row in &mut layer.rows {
                row.mirrored = true;
                if let Some(rect) = &mut row.rect {
                    *rect = rect.mirrored();
                }
                if let Some(scroll) = &mut row.scroll {
                    scroll.mirrored = true;
                    scroll.padding.swap(0, 2);
                }
                for element in &mut row.elements {
                    match element {
                        UiElement::Text { value, .. } => value.align_x = value.align_x.mirrored(),
                        // How much of it shows, from which side: the picture
                        // itself is never turned round.
                        UiElement::Image { value, .. } => {
                            value.fill_direction = value.fill_direction.mirrored();
                        }
                        UiElement::OnScreen { .. } => {}
                    }
                }
                if let Some(slider) = row
                    .button
                    .as_mut()
                    .and_then(|button| button.slider.as_mut())
                {
                    slider.direction = slider.direction.mirrored();
                }
            }
        }
        Some(Arc::new(Self {
            authored: Arc::clone(plan),
            mirrored: Arc::new(mirrored),
        }))
    }

    /// The plan for a language that reads this way.
    pub(crate) fn plan(&self, right_to_left: bool) -> &Arc<UiDrawPlan> {
        if right_to_left {
            &self.mirrored
        } else {
            &self.authored
        }
    }
}

impl UiAlignX {
    fn mirrored(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            same => same,
        }
    }
}

impl UiFillDirection {
    fn mirrored(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            same => same,
        }
    }
}

impl UiRect {
    /// This rectangle reflected left to right inside its parent.
    pub fn mirrored(&self) -> Self {
        let mut out = self.clone();
        out.anchor_min[0] = 1.0 - self.anchor_max[0];
        out.anchor_max[0] = 1.0 - self.anchor_min[0];
        out.offset_min[0] = -self.offset_max[0];
        out.offset_max[0] = -self.offset_min[0];
        out
    }
}

impl UiFrame {
    /// Show a language: its strings, its name and which way it reads. A
    /// Canvas with Mirror for Right-to-Left on is turned round for one that
    /// reads from right to left.
    pub fn show_language(
        &mut self,
        strings: &Arc<std::collections::BTreeMap<String, String>>,
        language: &Arc<str>,
        right_to_left: bool,
    ) {
        if !Arc::ptr_eq(&self.strings, strings) {
            self.strings = Arc::clone(strings);
        }
        if !Arc::ptr_eq(&self.language, language) {
            self.language = Arc::clone(language);
        }
        self.direction.right_to_left = right_to_left;
        if let Some(mirror) = &self.direction.mirror {
            self.plan = Arc::clone(mirror.plan(right_to_left));
        }
    }

    /// Lay the Canvases out as authored, whichever way the language reads:
    /// for editing them.
    pub fn show_authored_layout(&mut self) {
        if let Some(mirror) = &self.direction.mirror {
            self.plan = Arc::clone(&mirror.authored);
        }
    }

    /// Which way a Text's lines start: the shown language's, or while no
    /// language is shown, each paragraph's first letter's.
    pub fn text_direction(&self) -> TextDirection {
        if self.direction.right_to_left {
            TextDirection::RightToLeft
        } else if self.language.is_empty() {
            TextDirection::Automatic
        } else {
            TextDirection::LeftToRight
        }
    }
}

#[cfg(test)]
#[path = "game_ui_mirror_tests.rs"]
mod tests;
