//! Crash recovery for the open scenes that are not being edited. The
//! window's own [`RecoveryUi`] keeps the active scene's record; each other
//! scene with unsaved changes has one of its own here.
use super::SceneEditor;
use crate::recovery_ui::RecoveryUi;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct OtherRecovery {
    /// The scene the window's own record is for.
    active: Option<PathBuf>,
    kept: Vec<Kept>,
}

struct Kept {
    /// `None` once the scene closed: its record is being removed.
    path: Option<PathBuf>,
    recovery: RecoveryUi,
    warned: String,
}

impl Kept {
    fn is_for(&self, path: &Path) -> bool {
        self.path.as_deref() == Some(path)
    }

    fn retire(&mut self) {
        if self.path.take().is_some() {
            self.recovery.retire();
        }
    }
}

impl OtherRecovery {
    /// Records go with the scenes to the workspace that replaces this one.
    pub(super) fn carry(&mut self) -> Self {
        Self {
            active: None,
            kept: std::mem::take(&mut self.kept),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    #[cfg(test)]
    pub(super) fn wait_idle_for_test(&mut self, ctx: &egui::Context) {
        for kept in &mut self.kept {
            kept.recovery.wait_idle();
        }
        self.poll(ctx);
    }

    /// Stop the workers as a crash does, leaving the records.
    #[cfg(test)]
    pub(super) fn disconnect_for_test(&mut self) {
        for kept in &mut self.kept {
            kept.recovery.disconnect_wait();
        }
    }

    pub(super) fn retire(&mut self) {
        self.kept.iter_mut().for_each(Kept::retire);
    }

    /// Take the workers' answers, and let go of the records that are gone.
    /// Dropping one before its answer would leave it to be offered again.
    fn poll(&mut self, ctx: &egui::Context) {
        for kept in &mut self.kept {
            kept.recovery.poll(ctx);
            let _ = kept.recovery.take_ack();
        }
        self.kept
            .retain(|kept| kept.path.is_some() || kept.recovery.boundary_pending());
    }
}

impl SceneEditor {
    pub(super) fn poll_other_recovery(&mut self, ctx: &egui::Context) {
        if self.other_recovery.is_empty() {
            return;
        }
        if self.component.is_none() {
            self.other_recovery.retire();
        }
        self.other_recovery.poll(ctx);
        if self
            .other_recovery
            .kept
            .iter()
            .any(|kept| kept.path.is_none())
        {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// Follow the workspace when another scene became the active one, and
    /// keep a record for each other scene with unsaved changes.
    pub(super) fn follow_open_scenes(&mut self, ctx: &egui::Context, now: Instant) {
        let Some(component) = &self.component else {
            return;
        };
        let records = &mut self.other_recovery;
        if records.active.as_deref() != Some(component.scene_file()) {
            let path = component.scene_file().to_owned();
            let previous = records.active.replace(path.clone());
            if let Some(previous) = previous
                .filter(|previous| component.other_scenes().any(|scene| scene.path == previous))
            {
                let mut next = match records.kept.iter().position(|kept| kept.is_for(&path)) {
                    Some(at) => records.kept.remove(at).recovery,
                    None => self.recovery.for_another_scene(),
                };
                self.recovery.hand_window_to(&mut next);
                std::mem::swap(&mut self.recovery, &mut next);
                records.kept.push(Kept {
                    path: Some(previous),
                    recovery: next,
                    warned: String::new(),
                });
            }
        }
        for scene in component.other_scenes() {
            let at = match records.kept.iter().position(|kept| kept.is_for(scene.path)) {
                Some(at) => at,
                None if scene.dirty => {
                    records.kept.push(Kept {
                        path: Some(scene.path.to_owned()),
                        recovery: self.recovery.for_another_scene(),
                        warned: String::new(),
                    });
                    records.kept.len() - 1
                }
                None => continue,
            };
            let kept = &mut records.kept[at];
            let recovery = &mut kept.recovery;
            recovery.observe_component(scene.revision, scene.saved, scene.dirty, 0, now);
            if scene.dirty && recovery.due(now) {
                match component.other_scene_capture(scene.path) {
                    Some(capture) => {
                        if let Err(error) = recovery.dispatch(capture) {
                            recovery.set_warning(error);
                        }
                    }
                    None => recovery.cancel_schedule(),
                }
            }
            recovery.schedule(ctx, now);
            if kept.warned != recovery.warning {
                kept.warned.clone_from(&recovery.warning);
                if !kept.warned.is_empty() {
                    let file = scene.path.file_name().unwrap_or_default();
                    self.recovery
                        .set_warning(format!("{}: {}", file.display(), kept.warned));
                }
            }
        }
        for kept in &mut records.kept {
            let open = kept
                .path
                .as_deref()
                .is_some_and(|path| component.other_scenes().any(|scene| scene.path == path));
            if !open {
                kept.retire();
            }
        }
    }
}
