//! Feeds read-only Git status to the Assets pane, Project Scenes and the
//! title (P5B-112). The reading itself is in `version_control.rs`.
use super::{project_directory, ComponentWorkspace};
use crate::scene_editor::version_control::Update;
use crate::strings::Text;
use eframe::egui;

impl ComponentWorkspace {
    /// Requests a read when the project opens, after saves, when Project
    /// Settings close and when the window regains focus; adopts results.
    pub(super) fn poll_version_control(&mut self, ctx: &egui::Context) {
        self.open_version_control_pane();
        if !self.workspace.prefs.show_version_control {
            if self.version_control.clear() {
                self.asset_browser.set_version_control(None);
            }
            return;
        }
        if ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(true)))
        }) {
            self.version_control.request();
        }
        if self.version_control.observe(
            project_directory(&self.path),
            self.session.is_dirty(),
            self.project_settings.is_some(),
        ) {
            self.asset_browser.set_version_control(None);
        }
        let Some(update) = self.version_control.poll(ctx) else {
            return;
        };
        self.listed_changes_changed();
        self.asset_browser
            .set_version_control(self.version_control.status().cloned());
        if let Update::Note(note) = update {
            self.console.push(
                crate::console::Level::Info,
                Text::VersionControl.plain(),
                note,
            );
        }
    }
}
