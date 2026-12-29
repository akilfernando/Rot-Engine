//! What a Canvas in the world asks of the navigation it shares with the
//! Canvas on screen. Only the pointer reaches one: nothing on it takes focus
//! by itself, shows a focus ring or is typed into.
use super::*;
use std::hash::{Hash, Hasher};

impl GameUiNavigation {
    pub(crate) fn in_the_world() -> Self {
        Self {
            world: true,
            ..Self::default()
        }
    }

    /// Place a canvas's controls without giving it any input.
    pub(crate) fn lay_out(&mut self, frame: &UiFrame, screen: Rect, session: &UiSession) {
        self.layout(Some(frame), screen, screen, session, 1.0);
    }

    /// Whether a press or the wheel at `pos` would be taken here: a control,
    /// disabled or not, a scrolling group or its bar, or an open list, which
    /// takes a press anywhere.
    pub(crate) fn covers(&self, pos: Pos2) -> bool {
        self.list_open()
            || self.pointer_owned
            || self.hit(pos).is_some()
            || self.bar_at(pos).is_some()
            || self.control_covers(pos)
            || self
                .views
                .iter()
                .any(|view| view.limit > 0.0 && view.viewport.contains(pos))
    }

    /// Whether the canvas draws something at `pos`, by its rectangles.
    pub(crate) fn draws_at(&self, pos: Pos2) -> bool {
        self.drawn.iter().any(|rect| rect.contains(pos))
    }

    /// Whether nothing here would be lost without the pointer: no press is
    /// held, no list is open and the game has shown every position sent.
    pub(crate) fn settled(&self) -> bool {
        !self.pointer_owned
            && !self.list_open()
            && self.scroll_sync.values().all(|sync| sync.sent.is_empty())
    }

    /// Changes whenever the pointer changed how the canvas is drawn.
    pub(crate) fn look(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.pointer_mode, &self.hover, &self.pressed).hash(&mut hasher);
        let held = match &self.drag {
            Some(Drag::Thumb { id, .. }) => Some(id),
            _ => None,
        };
        (&self.thumb_hover, held).hash(&mut hasher);
        for view in &self.views {
            let position = self.scroll_position(&view.id);
            (&view.id, position.to_bits()).hash(&mut hasher);
        }
        if let Some(list) = &self.list {
            (&list.owner, list.highlight, list.first).hash(&mut hasher);
        }
        hasher.finish()
    }
}
