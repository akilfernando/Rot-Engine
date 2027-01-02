//! The Inspector lock: the Inspector stays on the objects it shows while the
//! selection changes, as Unity's Inspector lock and Unreal's Details lock do.
//! The selection keeps meaning the selection; only the Inspector's drafts
//! follow the lock. Not saved.

use super::ComponentWorkspace;
use crate::strings::Text;
use crate::ui_kit::tokens::MIN_HIT;
use eframe::egui;
use std::collections::HashSet;

impl ComponentWorkspace {
    /// What the Inspector shows: the locked objects, or the selection.
    pub(super) fn inspected(&self) -> &HashSet<String> {
        self.inspector_lock.as_ref().unwrap_or(&self.selection)
    }

    pub(super) fn inspector_locked(&self) -> bool {
        self.inspector_lock.is_some()
    }

    /// The lock shows something other than the selection, so tools that act
    /// on the selection cannot start from the Inspector.
    pub(super) fn inspector_detached(&self) -> bool {
        self.inspector_lock
            .as_ref()
            .is_some_and(|lock| *lock != self.selection)
    }

    /// Lock the Inspector to what it shows now, or unlock it. A pending
    /// Inspector edit is applied first; nothing changes if it cannot be.
    pub(super) fn set_inspector_lock(&mut self, locked: bool) -> bool {
        if locked == self.inspector_locked() {
            return true;
        }
        if locked && self.selection.is_empty() {
            return false;
        }
        if !self.apply() {
            return false;
        }
        self.inspector_lock = locked.then(|| self.selection.clone());
        self.rebuild_draft();
        true
    }

    /// Apply a click on the padlock once the pane has drawn, so an edit
    /// its fields finished this frame lands on the objects it was made on.
    pub(super) fn finish_inspector_lock_click(&mut self) -> bool {
        if !std::mem::take(&mut self.inspector_lock_clicked) {
            return false;
        }
        self.set_inspector_lock(!self.inspector_locked())
    }
}

/// The padlock at the start of the Inspector's first row, before the
/// object's name or the selection count. Returns whether it was clicked.
pub(super) fn lock_button(ui: &mut egui::Ui, locked: bool, enabled: bool) -> bool {
    let (name, hint) = if locked {
        (Text::InspectorUnlock, Text::InspectorUnlockHint)
    } else {
        (Text::InspectorLock, Text::InspectorLockHint)
    };
    let icon = egui::Atom::paint(egui::vec2(14.0, 14.0), move |ui, inner| {
        let stroke = egui::Stroke::new(1.2, ui.visuals().text_color());
        super::super::component_view::paint_padlock(
            ui.painter(),
            inner.rect.center(),
            stroke,
            locked,
        );
    });
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding.x = 3.0;
            ui.add_enabled(
                enabled,
                egui::Button::selectable(locked, icon).min_size(egui::vec2(MIN_HIT, MIN_HIT)),
            )
        })
        .inner;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), locked, name.plain())
    });
    crate::editor_theme::paint_focus_ring(ui, &response);
    super::tutorial::mark_lock(&response);
    #[cfg(test)]
    ui.data_mut(|data| data.insert_temp(egui::Id::unique(LOCK_BUTTON), response.rect));
    response
        .on_hover_text(format!("{}\n{}", name.plain(), hint.plain()))
        .clicked()
}

/// Where tests find the lock toggle's rectangle.
#[cfg(test)]
pub(super) const LOCK_BUTTON: &str = "inspector-lock-button";
