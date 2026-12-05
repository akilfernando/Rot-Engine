//! Isolate Selection: while editing, the Scene view draws only the isolated
//! objects and their children. Nothing here reaches the scene file, the
//! editor's saved per-scene view state, the Game view, Play or a build.
//! Lights, Reflection Probes and Light Probes on the objects left out keep
//! lighting the view; their geometry, icons and outlines are not drawn and
//! cannot be picked or box-selected.

use super::ComponentWorkspace;
use crate::{strings::Text, workspace::Action};
use eframe::egui;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Isolation {
    /// The objects chosen, and objects created or pasted while isolating.
    roots: BTreeSet<String>,
    /// Every object present at some point while isolating. An object not in
    /// it is new and joins `roots`.
    known: BTreeSet<String>,
}

impl ComponentWorkspace {
    pub(super) fn isolating(&self) -> bool {
        self.isolation.is_some()
    }

    /// Why Isolate Selection cannot run now, if it cannot.
    pub(super) fn isolate_refusal(&self) -> Option<Text> {
        if self.selection.is_empty() {
            Some(Text::IsolateSelectNothing)
        } else {
            None
        }
    }

    /// Isolate Selection and Exit Isolation as View Presets and the
    /// Hierarchy show them: enabled, or disabled with an optional reason.
    pub(super) fn view_preset_commands(&self) -> Vec<(Action, Option<Option<Text>>)> {
        vec![
            (Action::IsolateSelection, self.isolate_refusal().map(Some)),
            (Action::ExitIsolation, (!self.isolating()).then_some(None)),
        ]
    }

    pub(super) fn isolate_selection(&mut self) {
        if let Some(reason) = self.isolate_refusal() {
            self.error = Some(reason.plain().into());
            return;
        }
        self.isolation = Some(Isolation {
            roots: self.selection.iter().cloned().collect(),
            known: self
                .session
                .scene()
                .objects
                .iter()
                .map(|object| object.id.clone())
                .collect(),
        });
        self.refresh_view();
    }

    /// The Hierarchy's context menu: isolate the selection, or the row
    /// clicked when it is not selected; `None` exits.
    pub(super) fn isolate_from_hierarchy(&mut self, target: Option<String>) {
        match target {
            Some(id) => {
                if !self.selection.contains(&id) {
                    self.select(Some(id));
                }
                self.isolate_selection();
            }
            None => self.exit_isolation(),
        }
    }

    pub(super) fn exit_isolation(&mut self) {
        if self.isolation.take().is_some() {
            self.refresh_view();
        }
    }

    /// Objects the isolation leaves out of the Scene view, after new objects
    /// have joined it. Ends the isolation when none of its objects is left.
    pub(super) fn isolated_out(&mut self) -> BTreeSet<String> {
        let Some(isolation) = self.isolation.as_mut() else {
            return BTreeSet::new();
        };
        let objects = &self.session.scene().objects;
        for object in objects {
            if isolation.known.insert(object.id.clone()) {
                isolation.roots.insert(object.id.clone());
            }
        }
        let mut shown = vec![false; objects.len()];
        for &(index, _) in &self.rows {
            shown[index] = isolation.roots.contains(&objects[index].id)
                || self.parents[index].is_some_and(|parent| shown[parent]);
        }
        if !shown.iter().any(|shown| *shown) {
            self.isolation = None;
            return BTreeSet::new();
        }
        objects
            .iter()
            .zip(shown)
            .filter(|(_, shown)| !shown)
            .map(|(object, _)| object.id.clone())
            .collect()
    }

    /// The notice in the Scene view's bottom-left corner while editing,
    /// with its way out.
    pub(super) fn draw_isolation_notice(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        if self.isolation.is_none() || self.runtime.in_play_mode() {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect);
        let badge = painter.layout_no_wrap(
            Text::IsolationNotice.plain().into(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        );
        let padding = egui::vec2(8.0, 4.0);
        let size = badge.size() + padding * 2.0;
        let notice = egui::Rect::from_min_size(
            rect.left_bottom() + egui::vec2(8.0, -8.0 - size.y),
            size,
        );
        painter.rect_filled(notice, 4, ui.visuals().extreme_bg_color);
        painter.galley(notice.min + padding, badge, ui.visuals().text_color());
        let exit = egui::Rect::from_min_size(
            notice.right_top() + egui::vec2(4.0, 0.0),
            egui::vec2(
                painter
                    .layout_no_wrap(
                        Text::ExitIsolation.plain().into(),
                        egui::TextStyle::Button.resolve(ui.style()),
                        ui.visuals().text_color(),
                    )
                    .size()
                    .x
                    + 2.0 * padding.x,
                size.y,
            ),
        );
        if exit.max.x <= rect.max.x
            && ui
                .put(exit, egui::Button::new(Text::ExitIsolation.plain()))
                .clicked()
        {
            self.exit_isolation();
        }
    }
}

#[cfg(test)]
#[path = "scene_isolation_tests.rs"]
mod tests;
