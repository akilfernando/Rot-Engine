//! Reload on save: the project's Assets watcher also counts changes to the
//! `.lua` files in `Editor/` and repaints the editor. When the count moves,
//! the scripts reload once the folder has been quiet for `SETTLE`, which
//! covers editors that write in place, write a temporary file and rename it,
//! or save in a burst. A reload waits while Play runs, while a chosen run
//! has not started and while an arguments dialog is open.
//!
//! A reload is the scan Tools → Reload Editor Scripts uses without forcing
//! every file: unchanged files keep their state, a file that no longer loads
//! keeps its last version that did, and panels, remembered field values and
//! shortcuts carry over for every script that still exists.
use super::ComponentWorkspace;
use eframe::egui;
use std::time::{Duration, Instant};

/// How long `Editor/` must be quiet after a change before scripts reload.
pub(super) const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct SaveReload {
    /// The watcher's count when last compared. None before the first look,
    /// so opening a scene in a project already watched does not reload.
    seen: Option<u64>,
    /// When the scripts reload, once nothing makes them wait.
    due: Option<Instant>,
    /// Reloads done, for tests.
    #[cfg(test)]
    pub(super) reloads: usize,
}

impl ComponentWorkspace {
    /// At each frame's start: notice saves in `Editor/`, and reload the
    /// scripts when the saves have settled.
    pub(in crate::scene_editor) fn reload_saved_editor_scripts(&mut self, ctx: &egui::Context) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(count) = self
            .asset_watcher
            .as_ref()
            .map(crate::scene_editor::project_assets::ProjectAssets::editor_script_changes)
        {
            self.editor_scripts_changed(count, Instant::now());
        }
        if let Some(wait) = self.reload_settled_editor_scripts(Instant::now()) {
            ctx.request_repaint_after(wait);
        }
    }

    /// The watcher has seen `count` changes in `Editor/` in all.
    pub(super) fn editor_scripts_changed(&mut self, count: u64, now: Instant) {
        let reload = &mut self.editor_scripts.save_reload;
        let changed = reload.seen.is_some_and(|seen| seen != count);
        reload.seen = Some(count);
        if changed && self.workspace.prefs.reload_editor_scripts_on_save {
            reload.due = Some(now + SETTLE);
        }
    }

    /// Reload if a save has settled and nothing makes it wait. Returns how
    /// long until it should be asked again, while a reload is pending.
    pub(super) fn reload_settled_editor_scripts(&mut self, now: Instant) -> Option<Duration> {
        let due = self.editor_scripts.save_reload.due?;
        if now < due {
            return Some(due - now);
        }
        if self.editor_script_reload_waits() {
            return Some(SETTLE);
        }
        self.editor_scripts.save_reload.due = None;
        #[cfg(test)]
        {
            self.editor_scripts.save_reload.reloads += 1;
        }
        self.load_editor_scripts();
        None
    }

    /// Scripts do not change under a run, Play or an open arguments dialog.
    fn editor_script_reload_waits(&self) -> bool {
        self.runtime.in_play_mode()
            || self.editor_scripts.queued.is_some()
            || self.editor_scripts.dialog.is_some()
    }
}

#[cfg(test)]
#[path = "editor_script_reload_tests.rs"]
mod tests;
