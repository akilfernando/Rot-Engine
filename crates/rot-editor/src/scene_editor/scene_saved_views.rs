//! The Scene view's remembered camera and saved views (P5B-259). Both are
//! editor data in the scene's `scene-views` file, beside the hidden and
//! locked objects: they never mark the scene changed, add an Undo step or
//! touch the scene file. Each Scene view has its own remembered camera; the
//! saved views save and move the camera of the view in use.
//!
//! The camera is written when the scene closes (another scene opens, the
//! Project Hub opens, the editor exits) and once the view has stayed still
//! for [`SETTLE_SECONDS`] with no pointer button held, so an orbit is
//! written once, after it ends.

use super::ComponentWorkspace;
use crate::{
    editor_theme,
    strings::Text,
    ui_kit as kit,
    workspace::{
        same_view_name, view_name, SavedView, SceneViewState, MAX_SAVED_VIEWS, MAX_VIEW_NAME_CHARS,
    },
};
use eframe::egui;
use rot_render::CameraState;

/// How long the Scene view camera stays still before it is written.
const SETTLE_SECONDS: f64 = 1.0;

#[derive(Default)]
pub(super) struct SavedViews {
    dialog: Option<ViewDialog>,
}

/// A choice in View Presets → Saved Views, applied after the Scene view
/// has drawn its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewRequest {
    Save,
    GoTo(usize),
    Rename(usize),
    Remove(usize),
}

/// Save View… or Rename View: a name, Cancel and Save.
struct ViewDialog {
    /// The view being renamed; None saves `camera` as a new view.
    rename: Option<usize>,
    camera: CameraState,
    name: String,
    focused: bool,
    error: Option<String>,
}

impl ComponentWorkspace {
    /// Open the scene where it was left: a stored camera replaces the
    /// first frame's fit. A scene without one keeps today's start.
    pub(super) fn restore_view_camera(&mut self, state: &SceneViewState) {
        if self.prefab_stage.is_some() {
            return;
        }
        if let Some(camera) = state.camera.filter(|camera| camera.is_valid()) {
            self.view.navigation.camera = Some(camera);
            self.view.navigation.view_preset = None;
        }
    }

    /// The scene's own camera in one Scene view; in Prefab Mode, the one
    /// parked with the scene.
    fn scene_camera(&self, slot: usize) -> Option<CameraState> {
        match &self.prefab_stage {
            Some(stage) => stage.host_camera(slot),
            None => self.slot_camera(slot),
        }
        .filter(|camera| camera.is_valid())
    }

    /// The camera this scene remembers for a Scene view.
    pub(super) fn remembered_camera(&self, slot: usize) -> Option<CameraState> {
        self.scene_view.camera_of(slot)
    }

    /// Write the scene's Scene view cameras to its `scene-views` file when
    /// one changed. A failed write is not reported: this runs as the scene
    /// closes, and the next close or pause tries again.
    pub(super) fn remember_view_cameras(&mut self) {
        self.view.settle = None;
        let cameras: Vec<(usize, CameraState)> = (0..super::scene_views::COUNT)
            .filter_map(|slot| Some((slot, self.scene_camera(slot)?)))
            .filter(|(slot, camera)| {
                self.prefab_stage.is_some() || self.remembered_camera(*slot) != Some(*camera)
            })
            .collect();
        if cameras.is_empty() {
            return;
        }
        // In Prefab Mode the scene's own state is parked with the stage;
        // the file is merged and written all the same.
        let mut parked = SceneViewState::default();
        let state = if self.prefab_stage.is_some() {
            &mut parked
        } else {
            &mut self.scene_view
        };
        let _ = self
            .workspace
            .change_scene_view(&self.path, state, |state| {
                for (slot, camera) in &cameras {
                    state.set_camera(*slot, *camera);
                }
            });
    }

    /// After each Scene view frame: write the camera once it has stayed
    /// still for a second with no button held.
    pub(super) fn settle_view_camera(&mut self, ctx: &egui::Context) {
        if self.prefab_stage.is_some() {
            return;
        }
        let Some(camera) = self
            .view
            .navigation
            .camera
            .filter(|camera| camera.is_valid())
        else {
            return;
        };
        if self.remembered_camera(self.views.current()) == Some(camera) {
            self.view.settle = None;
            return;
        }
        let (now, held) = ctx.input(|input| (input.time, input.pointer.any_down()));
        // No frame is asked for: a settled editor stays idle, and the next
        // frame after the wait, or closing the scene, writes the camera.
        match self.view.settle {
            Some((waiting, since)) if waiting == camera && !held => {
                if now - since >= SETTLE_SECONDS {
                    self.remember_view_cameras();
                }
            }
            _ => self.view.settle = Some((camera, now)),
        }
    }
}

impl ComponentWorkspace {
    /// Why the saved views cannot be used now, if they cannot.
    pub(super) fn views_refusal(&self) -> Option<Text> {
        self.prefab_stage
            .is_some()
            .then_some(Text::ViewInPrefabMode)
    }

    /// Why Save View… cannot run now, if it cannot.
    pub(super) fn save_view_refusal(&self) -> Option<Text> {
        self.views_refusal()
            .or(if self.view.navigation.camera.is_none() {
                Some(Text::ViewMoveOpenScene)
            } else if self.scene_view.views.len() >= MAX_SAVED_VIEWS {
                Some(Text::ViewLimit)
            } else {
                None
            })
    }

    pub(super) fn saved_view_names(&self) -> Vec<String> {
        self.scene_view
            .views
            .iter()
            .map(|view| view.name.clone())
            .collect()
    }

    /// The saved view an agent names, matched as names are kept unique.
    pub(super) fn saved_view_index(&self, name: &str) -> Result<usize, String> {
        if let Some(reason) = self.views_refusal() {
            return Err(reason.plain().into());
        }
        let wanted = name.trim();
        let lower = wanted.to_lowercase();
        self.scene_view
            .views
            .iter()
            .position(|view| view.name.to_lowercase() == lower)
            .ok_or_else(|| Text::ViewMissing.plain().replace("{n}", wanted))
    }

    pub(super) fn view_dialog_open(&self) -> bool {
        self.saved_views.dialog.is_some()
    }

    /// Save View…: ask for a name for the current view.
    pub(super) fn begin_save_view(&mut self) {
        if let Some(reason) = self.save_view_refusal() {
            self.error = Some(reason.plain().into());
            return;
        }
        let Some(camera) = self.view.navigation.camera else {
            return;
        };
        let views = &self.scene_view.views;
        let name = (views.len() + 1..)
            .map(|n| Text::ViewNameDefault.plain().replace("{n}", &n.to_string()))
            .find(|name| !same_view_name(views, name, None))
            .unwrap_or_default();
        self.saved_views.dialog = Some(ViewDialog {
            rename: None,
            camera,
            name,
            focused: false,
            error: None,
        });
    }

    pub(super) fn begin_rename_view(&mut self, index: usize) {
        if self.views_refusal().is_some() {
            return;
        }
        let Some(view) = self.scene_view.views.get(index) else {
            return;
        };
        self.saved_views.dialog = Some(ViewDialog {
            rename: Some(index),
            camera: view.camera,
            name: view.name.clone(),
            focused: false,
            error: None,
        });
    }

    /// Check a name for a new view, or for the view at `except`.
    fn checked_view_name<'a>(
        &self,
        name: &'a str,
        except: Option<usize>,
    ) -> Result<&'a str, String> {
        let Some(name) = view_name(name) else {
            return Err(if name.trim().is_empty() {
                Text::ViewNameEmpty
            } else {
                Text::ViewNameTooLong
            }
            .plain()
            .into());
        };
        if same_view_name(&self.scene_view.views, name, except) {
            return Err(Text::ViewNameTaken.plain().into());
        }
        Ok(name)
    }

    /// Change the saved views in the scene's `scene-views` file, merged
    /// with what is there now.
    fn change_views(&mut self, change: impl FnOnce(&mut Vec<SavedView>)) -> Result<(), String> {
        self.workspace
            .change_scene_view(&self.path, &mut self.scene_view, |state| {
                change(&mut state.views)
            })
            .map_err(|error| Text::ViewSaveFailed.plain().replace("{error}", &error))
    }

    /// Add a view with this name and camera at the end of the list.
    pub(super) fn save_view(&mut self, name: &str, camera: CameraState) -> Result<(), String> {
        if let Some(reason) = self.views_refusal() {
            return Err(reason.plain().into());
        }
        if self.scene_view.views.len() >= MAX_SAVED_VIEWS {
            return Err(Text::ViewLimit.plain().into());
        }
        let name = self.checked_view_name(name, None)?.to_owned();
        self.change_views(|views| {
            if views.len() < MAX_SAVED_VIEWS && !same_view_name(views, &name, None) {
                views.push(SavedView { name, camera });
            }
        })
    }

    pub(super) fn rename_view(&mut self, index: usize, name: &str) -> Result<(), String> {
        if let Some(reason) = self.views_refusal() {
            return Err(reason.plain().into());
        }
        let old = self
            .scene_view
            .views
            .get(index)
            .map(|view| view.name.clone())
            .ok_or_else(|| {
                Text::ViewMissing
                    .plain()
                    .replace("{n}", &(index + 1).to_string())
            })?;
        let name = self.checked_view_name(name, Some(index))?.to_owned();
        self.change_views(|views| {
            let at = views.iter().position(|view| view.name == old);
            if let Some(at) = at.filter(|&at| !same_view_name(views, &name, Some(at))) {
                views[at].name = name;
            }
        })
    }

    pub(super) fn remove_view(&mut self, index: usize) -> Result<(), String> {
        if let Some(reason) = self.views_refusal() {
            return Err(reason.plain().into());
        }
        let Some(old) = self
            .scene_view
            .views
            .get(index)
            .map(|view| view.name.clone())
        else {
            return Ok(());
        };
        self.change_views(|views| views.retain(|view| view.name != old))
    }

    /// Move the Scene view to a saved view at once. Only the editor camera
    /// changes: the scene, its changed mark and Undo do not.
    pub(super) fn go_to_view(&mut self, index: usize) -> Result<CameraState, String> {
        if let Some(reason) = self.views_refusal() {
            return Err(reason.plain().into());
        }
        let camera = self
            .scene_view
            .views
            .get(index)
            .map(|view| view.camera)
            .filter(|camera| camera.is_valid())
            .ok_or_else(|| {
                Text::ViewMissing
                    .plain()
                    .replace("{n}", &(index + 1).to_string())
            })?;
        self.view.navigation.camera = Some(camera);
        self.view.navigation.view_preset = None;
        self.view.navigation.frame_selected = false;
        self.view.navigation.reset = false;
        Ok(camera)
    }

    pub(super) fn apply_view_request(&mut self, request: ViewRequest) {
        let result = match request {
            ViewRequest::Save => {
                self.begin_save_view();
                Ok(())
            }
            ViewRequest::GoTo(index) => self.go_to_view(index).map(|_| ()),
            ViewRequest::Rename(index) => {
                self.begin_rename_view(index);
                Ok(())
            }
            ViewRequest::Remove(index) => self.remove_view(index),
        };
        if let Err(error) = result {
            self.error = Some(error);
        }
    }

    /// The Save View and Rename View dialog. Enter saves and Escape
    /// cancels; `escape` is this frame's Escape press.
    pub(super) fn show_view_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let Some(mut dialog) = self.saved_views.dialog.take() else {
            return;
        };
        let title = if dialog.rename.is_some() {
            Text::RenameView
        } else {
            Text::SaveViewTitle
        };
        let response = egui::Modal::new(egui::Id::unique("rot_save_view"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(360.0));
                kit::dialog_heading(ui, title.plain());
                let label = ui.label(Text::ViewName.plain());
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut dialog.name)
                            .desired_width(f32::INFINITY)
                            .char_limit(MAX_VIEW_NAME_CHARS * 2),
                    )
                    .labelled_by(label.id);
                if !dialog.focused {
                    edit.request_focus();
                    dialog.focused = true;
                }
                if edit.changed() {
                    dialog.error = None;
                }
                if let Some(error) = &dialog.error {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                let enter = (edit.has_focus() || edit.lost_focus())
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                let cancel = Text::ComponentCancel.plain();
                let save = Text::LabelSave.plain();
                kit::dialog_footer(ui, &[cancel, save], |ui| {
                    let cancel = kit::button(ui, cancel).clicked();
                    let save = kit::primary_button(ui, save).clicked();
                    (cancel, save || enter)
                })
            });
        let (cancel, save) = response.inner;
        if cancel
            || response.is_top_modal
                && (escape
                    || ctx.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    }))
        {
            return;
        }
        if save {
            let result = match dialog.rename {
                Some(index) => self.rename_view(index, &dialog.name),
                None => self.save_view(&dialog.name, dialog.camera),
            };
            match result {
                Ok(()) => return,
                Err(error) => {
                    dialog.error = Some(error);
                    dialog.focused = false;
                }
            }
        }
        self.saved_views.dialog = Some(dialog);
    }
}

#[cfg(test)]
#[path = "scene_saved_views_tests.rs"]
mod tests;
