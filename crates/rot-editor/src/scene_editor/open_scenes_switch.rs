//! Several open scenes edited in turn: which one is active, Save All,
//! closing one, and what crash recovery keeps for each.
use super::open_scenes::{file_name, OnDisk, OpenScene};
use super::*;
use rot_scene::component_scene::MoveStep;
use std::path::Path;

/// An unsaved scene about to be closed, by its number.
pub(super) struct Closing {
    pub(super) number: u64,
    focused: bool,
    error: Option<String>,
}

/// One open scene's unsaved state for crash recovery.
pub(in crate::scene_editor) struct Unsaved<'a> {
    pub(in crate::scene_editor) path: &'a Path,
    pub(in crate::scene_editor) revision: u64,
    pub(in crate::scene_editor) saved: u64,
    pub(in crate::scene_editor) dirty: bool,
}

impl ComponentWorkspace {
    /// Whether another scene can take this one's place now. Nothing may be
    /// held, half typed, asked or running: those belong to the active scene.
    pub(super) fn can_switch_scenes(&self) -> bool {
        self.can_open_prefab_stage()
            && !self.runtime.in_play_mode()
            && !self.close_pending
            && self.open_scenes.closing.is_none()
            && self.open_scenes.moving.is_none()
            && !self.asset_work_pending()
            && self.scene_picker.is_none()
            && self.open_path.is_none()
            && self.new_scene.is_none()
            && self.project_switch.is_none()
            && !self.save_layout_open()
            && !self.view_dialog_open()
            && !self.music_composer.is_open()
    }

    /// Whether the project has the scene `file`, open or on disk.
    pub(super) fn has_scene_file(&self, file: &str) -> bool {
        let path = self.path.with_file_name(file);
        self.open_scenes.number_of(&path).is_some() || path.is_file()
    }

    /// Edit the scene `file` of this project: turn to it if it is open beside
    /// this one, or open it as File → Open does, which asks about unsaved
    /// changes. `false` says that it is gone.
    pub(super) fn go_to_scene(&mut self, ctx: &egui::Context, file: &str) -> bool {
        if !self.has_scene_file(file) {
            return false;
        }
        let path = self.path.with_file_name(file);
        if let Some(number) = self.open_scenes.number_of(&path) {
            self.select_from_panel(ctx, DeferredSelection::OtherScene(number, None));
            return true;
        }
        self.command(Action::Open);
        if self.scene_picker.is_some() {
            let opening = self.startup_project.clone().and_then(|project| {
                super::super::project_scenes::Picker::open_named(ctx, project, &self.path, file)
            });
            match opening {
                Ok(picker) => self.scene_picker = Some(picker),
                Err(error) => {
                    self.scene_picker = None;
                    self.error = Some(error);
                }
            }
        }
        true
    }

    /// Whether a file is being written or read whose Undo step or object
    /// goes to the scene that is active when it is done.
    fn asset_work_pending(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        return self.asset_worker_busy() || self.terrain_placement.is_some();
        #[cfg(not(any(target_os = "linux", windows)))]
        false
    }

    /// Edit the other scene `number`, and select `object` of it or what was
    /// selected there before. The scene left behind keeps its Undo, its
    /// unsaved changes, its selection, its folds and its search; the Scene
    /// view's camera stays where it is. An agent's hold on the document
    /// ends, as when Prefab Mode opens.
    pub(super) fn activate_scene(
        &mut self,
        number: u64,
        object: Option<String>,
    ) -> Result<(), String> {
        let Some(index) = self.open_scenes.position(number) else {
            return Err(Text::OpenScenesGone.plain().into());
        };
        if !self.can_switch_scenes() || !self.apply() {
            return Err(Text::OpenScenesBusy.plain().into());
        }
        self.remember_view_cameras();
        self.leave_document();
        // The numbers of two scenes' revisions must never meet: what is
        // drawn and listed is kept by them.
        let past = self.session.revision();
        let on_disk = {
            let scene = &mut self.open_scenes.others[index];
            let on_disk = std::mem::replace(&mut scene.on_disk, OnDisk::Same);
            let visited = std::mem::replace(&mut scene.visited, true);
            #[cfg(any(target_os = "linux", windows))]
            if !visited {
                if let Some(key) = scene
                    .document
                    .session
                    .saved_pin()
                    .and_then(|pin| super::super::agent_panel::SavedSceneKey::from_pin(&pin))
                {
                    scene.document.agent = self.agent_panel.for_sibling_scene(None, key);
                }
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            let _ = visited;
            std::mem::swap(&mut self.path, &mut scene.path);
            on_disk
        };
        let mut others = std::mem::take(&mut self.open_scenes.others);
        self.swap_document(&mut others[index].document);
        self.session.continue_past(past);
        others[index].renumber();
        self.open_scenes.others = others;
        self.workspace.remember(&self.path);
        self.workspace.flush();
        self.remember_open_scenes();
        if let Some(object) = &object {
            self.selection = HashSet::from([object.clone()]);
            self.selection_anchor = Some(object.clone());
        }
        self.reset_document_views();
        #[cfg(any(target_os = "linux", windows))]
        self.settle_active_scene();
        self.hierarchy_search_reveal = object;
        self.error = match on_disk {
            OnDisk::Same => None,
            OnDisk::Changed(_) => Some(Text::OpenScenesChanged.plain().into()),
            OnDisk::Missing => Some(Text::OpenScenesMissing.plain().into()),
        };
        Ok(())
    }

    /// Bring the scene that became active up to date with the project's
    /// prefabs and materials, as when their files change while it is.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn settle_active_scene(&mut self) {
        self.reconcile_opened();
        if self.session.pin_opened().is_none() {
            self.prefab_refresh_pending = !self.prefab_files.is_empty();
            self.material_refresh_pending = !self.material_resolved.is_empty();
            self.reconcile_prefabs();
            self.reconcile_materials();
        }
    }

    /// The object of another open scene drawn as `shown`.
    pub(super) fn other_scene_object(&self, shown: &str) -> Option<(u64, String)> {
        self.open_scenes.object_shown(shown)
    }

    #[cfg(any(unix, windows))]
    pub(super) fn other_scene_file(&self, shown: &str) -> Option<&str> {
        let index = self
            .open_scenes
            .position(self.open_scenes.object_shown(shown)?.0)?;
        Some(self.open_scenes.others[index].file())
    }

    /// The files of the open scenes with unsaved changes, the active first.
    pub(super) fn unsaved_scenes(&self) -> Vec<String> {
        let active = self
            .host_session()
            .is_dirty()
            .then(|| self.active_file().to_owned());
        active
            .into_iter()
            .chain(
                self.open_scenes
                    .others
                    .iter()
                    .filter(|scene| scene.is_dirty())
                    .map(|scene| scene.file().to_owned()),
            )
            .collect()
    }

    /// The documents of the other open scenes with unsaved changes.
    pub(super) fn other_unsaved_scenes(
        &self,
    ) -> Vec<(
        String,
        std::sync::Arc<rot_scene::component_scene::ComponentScene>,
    )> {
        self.open_scenes
            .others
            .iter()
            .filter(|scene| scene.is_dirty())
            .map(|scene| {
                (
                    scene.file().to_owned(),
                    scene.document.session.shared_scene(),
                )
            })
            .collect()
    }

    pub(super) fn any_unsaved_scene(&self) -> bool {
        self.session.is_dirty() || self.open_scenes.others.iter().any(OpenScene::is_dirty)
    }

    /// Name the unsaved scenes in a dialog that asks about them. One open
    /// scene needs no name: the dialog is about it.
    pub(super) fn unsaved_scenes_ui(&self, ui: &mut egui::Ui) {
        if self.open_scenes.is_empty() {
            return;
        }
        for file in self.unsaved_scenes() {
            ui.label(file);
        }
        if let Some(error) = &self.error {
            ui.colored_label(editor_theme::colors(ui).error, error);
        }
    }

    /// Save All: write each unsaved scene to its own file. One that fails
    /// stays unsaved and is named; the others are written all the same.
    pub(super) fn save_open_scenes(&mut self) -> bool {
        if self.open_scenes.is_empty() {
            return self.save();
        }
        let mut failed = Vec::new();
        if self.session.is_dirty() && !self.save() {
            let reason = self
                .error
                .take()
                .unwrap_or_else(|| Text::OpenScenesBusy.plain().into());
            failed.push((self.active_file().to_owned(), reason));
        }
        for scene in &mut self.open_scenes.others {
            if scene.is_dirty() {
                if let Err(error) = scene.save() {
                    failed.push((scene.file().to_owned(), error));
                }
            }
        }
        if failed.is_empty() {
            self.error = None;
            return true;
        }
        let files: Vec<&str> = failed.iter().map(|(file, _)| file.as_str()).collect();
        self.error = Some(
            Text::OpenScenesSaveFailed
                .plain()
                .replace("{files}", &files.join(", ")),
        );
        for (file, reason) in failed {
            self.console.push(
                crate::console::Level::Error,
                Text::SaveAllScenes.plain(),
                format!("{file}: {reason}"),
            );
        }
        false
    }

    /// Close another scene, asking first when it has unsaved changes.
    pub(super) fn ask_to_close_beside(&mut self, index: usize) {
        let Some(scene) = self.open_scenes.others.get(index) else {
            return;
        };
        if scene.is_dirty() {
            self.open_scenes.closing = Some(Closing {
                number: scene.number(),
                focused: false,
                error: None,
            });
        } else {
            self.close_beside(index);
        }
    }

    /// What closing without saving means for objects moved in or out of the
    /// scene: the other scene's Undo has them, or nothing does.
    pub(super) fn discarded_moves(&self, index: usize) -> Option<Text> {
        let unsaved = self.open_scenes.others[index]
            .document
            .session
            .unsaved_moves();
        let others = self.open_scenes.others.iter().enumerate();
        let sessions: Vec<_> = others
            .filter(|(other, _)| *other != index)
            .map(|(_, scene)| &scene.document.session)
            .chain([&self.session])
            .collect();
        let held = |id: &u64| {
            let mut steps = sessions.iter().filter_map(|session| session.move_step(*id));
            steps.any(|step| step != MoveStep::Ended)
        };
        if unsaved.is_empty() {
            None
        } else if unsaved.iter().all(held) {
            Some(Text::MoveDiscarded)
        } else {
            Some(Text::MoveDiscardedLost)
        }
    }

    pub(super) fn close_beside_ui(&mut self, ctx: &egui::Context) {
        let Some(mut closing) = self.open_scenes.closing.take() else {
            return;
        };
        let Some(index) = self.open_scenes.position(closing.number) else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("close_open_scene"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 2.0 * SPACE_XL).clamp(260.0, 400.0));
                kit::dialog_heading(ui, Text::ComponentUnsaved.plain());
                ui.label(self.open_scenes.others[index].file());
                if let Some(text) = self.discarded_moves(index) {
                    ui.label(text.plain());
                }
                if let Some(error) = &closing.error {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                let discard = Text::ComponentDiscardClose.plain();
                let cancel = Text::ComponentCancel.plain();
                let save = Text::ComponentSaveClose.plain();
                kit::dialog_footer(ui, &[discard, cancel, save], |ui| {
                    let discard = kit::button(ui, discard).clicked();
                    let cancel = kit::button(ui, cancel).clicked();
                    let save = kit::primary_button(ui, save);
                    if !std::mem::replace(&mut closing.focused, true) {
                        save.request_focus();
                        ctx.request_repaint();
                    }
                    (discard, cancel, save.clicked())
                })
            });
        let (discard, cancel, save) = modal.inner;
        if discard {
            self.close_beside(index);
        } else if save {
            match self.open_scenes.others[index].save() {
                Ok(()) => self.close_beside(index),
                Err(error) => {
                    closing.error = Some(error);
                    self.open_scenes.closing = Some(closing);
                }
            }
        } else if !cancel && !modal.should_close() {
            self.open_scenes.closing = Some(closing);
        }
    }

    /// The file being edited, whose recovery record the window keeps.
    pub(in crate::scene_editor) fn scene_file(&self) -> &Path {
        &self.path
    }

    /// The other open scenes, for their recovery records.
    pub(in crate::scene_editor) fn other_scenes(&self) -> impl Iterator<Item = Unsaved<'_>> {
        self.open_scenes.others.iter().map(|scene| {
            let session = &scene.document.session;
            Unsaved {
                path: &scene.path,
                revision: session.revision(),
                saved: session.save_generation(),
                dirty: session.is_dirty(),
            }
        })
    }

    pub(in crate::scene_editor) fn other_scene_capture(
        &self,
        path: &Path,
    ) -> Option<crate::recovery_worker::Capture> {
        let scene = self
            .open_scenes
            .others
            .iter()
            .find(|scene| scene.path == path)?;
        let project = self.startup_project.as_ref().ok()?.clone();
        let session = &scene.document.session;
        let (path, digest, scene) = session.recovery_snapshot()?;
        let revision = session.revision();
        Some(Box::new(move || {
            if !project.direct_sibling(&path) {
                return Err(
                    "The scene must be in the original project folder for recovery.".into(),
                );
            }
            crate::recovery::Snapshot::capture_component(&scene, path, digest, revision)
        }))
    }

    /// Save Scene As opens the new file in place of the active scene; the
    /// others stay open with their unsaved changes.
    pub(super) fn keep_open_scenes_for(&mut self, path: &Path) {
        self.open_scenes.keep_for = Some(file_name(path).to_owned());
    }

    /// Take the scenes a previous workspace of the project kept for this one.
    pub(super) fn take_kept_scenes(&mut self, prior: &mut Self) {
        if prior.open_scenes.keep_for.as_deref() == Some(self.active_file()) {
            self.open_scenes.others = std::mem::take(&mut prior.open_scenes.others);
        }
    }
}

#[cfg(test)]
#[path = "open_scenes_switch_tests.rs"]
mod tests;
