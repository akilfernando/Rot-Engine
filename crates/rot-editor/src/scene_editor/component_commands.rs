//! Editor commands that need more than a line in `command()`: Copy, Cut,
//! Paste, Select All, Exit, return to the project hub and the viewport views.
use super::{component_field, ComponentWorkspace, NativeClose};
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_render::ViewPreset;
use rot_scene::component_scene::ObjectClip;

#[path = "component_clip_dependencies.rs"]
mod clip_dependencies;

pub(super) struct ObjectClipboard {
    clip: ObjectClip,
    inherited: bool,
}

impl ObjectClipboard {
    pub(super) fn inherit(mut self) -> Self {
        self.inherited = true;
        self
    }
}

/// What `ComponentWorkspace::command` did with a command. Every registered
/// command is `Done` or names the package that will build it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Handled {
    Done,
    /// Needs the egui context; `command_from_ui` runs it.
    NeedsContext,
    /// This platform does not provide the corresponding native service.
    #[cfg(not(target_os = "linux"))]
    Package(&'static str),
}

pub(super) fn view_preset(action: Action) -> Option<ViewPreset> {
    Some(match action {
        Action::Front => ViewPreset::Front,
        Action::Back => ViewPreset::Back,
        Action::Left => ViewPreset::Left,
        Action::Right => ViewPreset::Right,
        Action::Top => ViewPreset::Top,
        Action::Bottom => ViewPreset::Bottom,
        Action::Isometric => ViewPreset::Isometric,
        Action::FreeView => ViewPreset::Free,
        _ => return None,
    })
}

impl ComponentWorkspace {
    pub(super) fn can_clear_play_save_data(&self) -> bool {
        self.runtime.play_save_data_idle() && self.startup_project.is_ok()
    }

    pub(super) fn clear_play_save_data(&mut self) -> Result<(), String> {
        if !self.can_clear_play_save_data() {
            return Err(Text::ClearPlaySaveDataUnavailable.plain().into());
        }
        let project = self.startup_project.as_ref().map_err(Clone::clone)?;
        project
            .play_save_store()?
            .clear_editor()
            .map_err(|error| error.to_string())
    }

    pub(super) fn show_clear_play_save_data(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui;
        let mut clear = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("clear_play_save_data"))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.heading(Text::ClearPlaySaveDataTitle.plain());
                ui.label(Text::ClearPlaySaveDataPrompt.plain());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clear =
                        crate::ui_kit::button(ui, Text::ClearPlaySaveDataButton.plain()).clicked();
                    let cancel_button = crate::ui_kit::button(ui, Text::ComponentCancel.plain());
                    if ui.memory(|memory| memory.focused().is_none()) {
                        cancel_button.request_focus();
                    }
                    cancel = cancel_button.clicked();
                });
            });
        if clear || cancel || modal.should_close() {
            self.clear_play_save_data_pending = false;
        }
        if clear {
            match self.clear_play_save_data() {
                Ok(()) => {
                    self.error = None;
                    self.console.push(
                        crate::console::Level::Info,
                        "Save",
                        Text::PlaySaveDataCleared.plain(),
                    );
                }
                Err(error) => {
                    self.error = Some(format!("{} {error}", Text::ClearPlaySaveDataFailed.plain()))
                }
            }
        }
    }

    /// Copy the selected objects, with their children and components, into the
    /// editor's own buffer. The operating system clipboard is never touched.
    pub(super) fn copy_selection(&mut self) {
        let targets = self.target_ids(None);
        if targets.is_empty() {
            return;
        }
        let ids: Vec<_> = targets.iter().map(String::as_str).collect();
        match self.session.copy_objects(&ids) {
            Ok(clip) => {
                self.object_clip = Some(ObjectClipboard {
                    clip,
                    inherited: false,
                });
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// Copy, then delete the selection. One Undo step restores it.
    pub(super) fn cut_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        if self.runtime.in_play_mode() {
            self.error = Some(Text::ObjectsStopPlay.plain().into());
            return;
        }
        if !self.apply() {
            return;
        }
        let before = self.object_clip.take();
        self.copy_selection();
        if self.object_clip.is_some() {
            self.delete(None);
        }
        if self.object_clip.is_none() || self.error.is_some() {
            self.object_clip = before;
        }
    }

    /// Insert the buffer beside the selection with new ids, as one Undo step.
    pub(super) fn paste_clip(&mut self) {
        let Some(clipboard) = &self.object_clip else {
            return;
        };
        if self.runtime.in_play_mode() {
            self.error = Some(Text::ObjectsStopPlay.plain().into());
            return;
        }
        if clipboard.inherited {
            if let Err(error) = clip_dependencies::validate(&clipboard.clip) {
                self.error = Some(error);
                return;
            }
        }
        if !self.apply() {
            return;
        }
        let clip = &self
            .object_clip
            .as_ref()
            .expect("clipboard still present")
            .clip;
        let objects = &self.session.scene().objects;
        let anchor = self
            .target_ids(None)
            .iter()
            .filter_map(|id| objects.iter().position(|object| &object.id == id))
            .max();
        let after = anchor.map(|index| objects[index].id.clone());
        let parent = anchor.and_then(|index| objects[index].parent.clone());
        let (parent, after) = match (parent, self.session.prefab_root()) {
            (None, Some(root)) => (Some(root.to_owned()), None),
            (parent, _) => (parent, after),
        };
        let revision = self.session.revision();
        let after = after.as_deref();
        // Into the folder a click chose, whatever inner folder the last of
        // its objects is in.
        let pasted = match &self.current_folder {
            Some(folder) => self.session.paste_in_folder(revision, clip, after, folder),
            None => self
                .session
                .paste_objects(revision, clip, parent.as_deref(), after),
        };
        match pasted {
            Ok(pasted) => {
                self.asset_browser.selected = None;
                self.selection = pasted.root_ids.iter().cloned().collect();
                self.selection_anchor = pasted.root_ids.first().cloned();
                self.error = None;
                self.refresh();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// Select every object the Hierarchy lists. Children of a collapsed
    /// object are not listed and stay unselected.
    pub(super) fn select_all(&mut self) {
        if self.asset_browser.takes_select_all() {
            // The Inspector turns to the assets, as a click on one does.
            if self.apply() {
                self.asset_browser.select_all_shown();
            }
            return;
        }
        let objects = &self.session.scene().objects;
        let ids: Vec<String> = (0..self.visible_row_count())
            .map(|row| objects[self.row_at(row).0].id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.current_folder = None;
        self.asset_browser.selected = None;
        self.selection_anchor = ids.first().cloned();
        self.selection = ids.into_iter().collect();
        self.rebuild_draft();
    }

    pub(in crate::scene_editor) fn queue_native_close(&mut self) -> bool {
        if self.native_close.is_some()
            || self.close_pending
            || self.close_approved
            || self.hub_requested
            || self.prefab_stage_exit_pending()
            || self.build_dialog_refuses_native_close()
        {
            return false;
        }
        self.native_close = Some(NativeClose::Ready);
        true
    }

    pub(in crate::scene_editor) fn waiting_to_close(&self) -> bool {
        self.native_close.is_some() || self.close_pending || self.close_approved
    }

    pub(in crate::scene_editor) fn defer_native_close_for_input(&mut self) {
        if self.native_close.is_some() {
            self.native_close = Some(NativeClose::AfterInput);
        }
    }

    pub(in crate::scene_editor) fn advance_native_close_after_input(
        &mut self,
        ctx: &egui::Context,
    ) {
        if self.native_close == Some(NativeClose::AfterInput) {
            self.native_close = Some(NativeClose::Ready);
            ctx.request_repaint();
        }
    }

    fn build_dialog_refuses_native_close(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        return self.build.is_open() || self.build_after_save.is_some();
        #[cfg(not(any(target_os = "linux", windows)))]
        false
    }

    pub(super) fn native_close_can_resolve(&mut self) -> bool {
        if self.native_close != Some(NativeClose::Ready) || self.version_control_replaces_files() {
            return false;
        }
        if self.build_dialog_refuses_native_close() {
            self.native_close = None;
            return false;
        }
        #[cfg(windows)]
        if self.manual_material_create_publishing() {
            return true;
        }
        #[cfg(any(target_os = "linux", windows))]
        return !(self.asset_worker_busy() || self.asset_publish_pending())
            || self.manual_script_create_publishing();
        #[cfg(not(any(target_os = "linux", windows)))]
        true
    }

    pub(in crate::scene_editor) fn resolve_native_close_without_ui(&mut self, ctx: &egui::Context) {
        if self.native_close_can_resolve()
            && !component_field::needs_resolution_before_close(ctx)
            && !self.popped.input.field_pending
            && !self.authored_edit_pending()
            && self.hierarchy_rename.is_none()
            && !self.inspector_changed()
            && self.visual_script.is_none()
            && !self.music_composer.is_open()
            && self.prefab_stage.is_none()
            && self.new_scene.is_none()
        {
            self.request_exit(false);
        }
    }

    pub(super) fn resolve_native_close_in_ui(&mut self, ctx: &egui::Context) {
        self.native_close = None;
        if self.defer_music_composer_close(ctx)
            || self.defer_visual_script_close(ctx)
            || self.defer_material_close(ctx)
            || self.defer_display_close(ctx)
            || self.defer_game_hud_close(ctx)
            || self.defer_camera_close(ctx)
            || self.defer_script_property_close(ctx)
        {
            return;
        }
        if self.input_actions.pending() {
            self.error = Some(Text::InputActionsCloseDraft.plain().into());
        } else if self.hierarchy_rename.is_some() {
            self.error = Some(Text::SceneEditorApplyOrCancelThe.plain().into());
        } else if self.new_scene.is_some() {
            self.error = Some(Text::NewSceneFinishBeforeClose.plain().into());
        } else if self.surface_edit_pending()
            || self.inspector_changed()
            || component_field::needs_resolution_before_close(ctx)
            || self.popped.input.field_pending
        {
            self.error = Some(Text::FinishPendingEditBeforeClose.plain().into());
        } else {
            self.request_exit(false);
        }
    }

    /// Exit the editor, or return to the project hub, after asking about
    /// unsaved changes. The window's own close button takes the same path.
    pub(in crate::scene_editor) fn request_exit(&mut self, to_hub: bool) {
        self.native_close = None;
        if let Some(error) = self.commit_in_the_way() {
            self.error = Some(error);
            return;
        }
        self.asset_browser.cancel_file_operations();
        if self.prefab_stage.is_some() {
            self.request_prefab_stage_exit(Some(to_hub));
            return;
        }
        self.project_switch = None;
        self.open_path = None;
        self.scene_picker = None;
        self.close_to_hub = to_hub;
        if self.any_unsaved_scene() {
            self.close_pending = true;
        } else {
            self.approve_exit();
        }
    }

    pub(super) fn approve_exit(&mut self) {
        self.remember_view_cameras();
        if std::mem::take(&mut self.close_to_hub) {
            self.hub_requested = true;
        } else {
            self.end_version_control_work();
            self.close_approved = true;
        }
    }

    /// Give the running game the keyboard, as clicking Game does.
    pub(super) fn focus_game_controls(&mut self) {
        self.error = if self.runtime.input_owned() {
            Some(Text::GameControlsRelease.plain().into())
        } else if !self.runtime.in_play_mode() {
            Some(Text::GameControlsNoPlay.plain().into())
        } else if self.runtime.simulating() {
            Some(Text::SimulateNoInput.plain().into())
        } else {
            self.show_pane(super::Pane::Game, false);
            self.focus_game_requested = true;
            None
        };
    }

    /// Create a Camera object, as Unity's GameObject > Camera does.
    pub(super) fn create_camera_object(&mut self) {
        if !self.apply() {
            return;
        }
        let transform = self.at_view_focus(None, Default::default(), [0.0; 3]);
        let result = self
            .fresh_object_ids(None, "camera")
            .and_then(|(id, component_id)| {
                self.insert_object(rot_scene::component_scene::ObjectNode {
                    tags: Vec::new(),
                    layer: 0,
                    layer_generation: 0,
                    id,
                    name: Text::ComponentCamera.plain().into(),
                    enabled: true,
                    parent: None,
                    transform,
                    components: vec![
                        super::component_inspector::AddComponent::Camera.instance(component_id)
                    ],
                })
            });
        self.error = result.err().map(|error| error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::component_workspace::component_inspector::AddComponent;
    use crate::workspace::Workspace;
    use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use std::collections::HashSet;

    /// Three objects; the second is a child of the first.
    fn editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
        let path = folder.path().join("scene.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let root = scene.objects[0].id.clone();
        scene.objects[1].parent = Some(root);
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor
    }

    fn ids(editor: &ComponentWorkspace) -> Vec<String> {
        let objects = &editor.session.scene().objects;
        objects.iter().map(|object| object.id.clone()).collect()
    }

    #[test]
    fn copy_then_paste_adds_new_objects_with_children_as_one_undo_step() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        let original = editor.session.scene().clone();
        let before = ids(&editor);
        editor.select(Some(before[0].clone()));

        editor.command(Action::Copy);
        assert_eq!(editor.session.scene(), &original, "Copy changes nothing");
        assert!(!editor.session.is_dirty());
        let revision = editor.session.revision();

        editor.command(Action::Paste);
        assert_eq!(editor.session.revision(), revision + 1, "one history entry");
        let objects = &editor.session.scene().objects;
        assert_eq!(objects.len(), before.len() + 2, "the object and its child");
        let pasted_root = &objects[1];
        let pasted_child = objects
            .iter()
            .find(|object| object.parent.as_deref() == Some(pasted_root.id.as_str()))
            .expect("the pasted child belongs to the pasted object");
        assert!(!before.contains(&pasted_root.id) && !before.contains(&pasted_child.id));
        assert_eq!(
            pasted_root.parent, None,
            "beside the selection, not inside it"
        );
        assert_eq!(pasted_root.name, objects[0].name);
        assert_eq!(
            pasted_child.components.len(),
            original.objects[1].components.len()
        );
        let components: HashSet<_> = objects
            .iter()
            .flat_map(|object| object.components.iter().map(|c| c.id.clone()))
            .collect();
        assert_eq!(
            components.len(),
            objects.iter().map(|o| o.components.len()).sum::<usize>(),
            "component ids stay unique"
        );
        assert_eq!(editor.selection, HashSet::from([pasted_root.id.clone()]));

        editor.command(Action::Undo);
        assert_eq!(
            editor.session.scene(),
            &original,
            "one Undo removes the paste"
        );
    }

    fn attach_joint(scene: &mut ComponentScene, owner: usize, target: usize) {
        let mut joint = AddComponent::Joint.instance("clip-test-joint".into());
        let Component::Joint { connected_body, .. } = &mut joint.kind else {
            unreachable!()
        };
        *connected_body = Some(scene.objects[target].id.clone());
        scene.objects[owner].components.push(joint);
    }

    fn switch_to(
        path: std::path::PathBuf,
        scene: &ComponentScene,
        prior: &mut ComponentWorkspace,
    ) -> ComponentWorkspace {
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        ComponentWorkspace::open_in_project(path, session, Some(prior))
    }

    #[test]
    fn sibling_paste_keeps_hierarchy_remaps_joint_and_survives_undo_and_save() {
        let folder = tempfile::tempdir().unwrap();
        let mut source = editor(&folder);
        let original = source.session.scene().clone();
        let mut authored = original.clone();
        attach_joint(&mut authored, 1, 0);
        let child = &authored.objects[1];
        source.session.put_object(0, child.clone()).unwrap();
        source.select(Some(ids(&source)[0].clone()));
        source.command(Action::Copy);

        // The destination shares the scene ID and both original object IDs.
        let sibling = folder.path().join("sibling.scene.json");
        let mut destination = switch_to(sibling.clone(), &original, &mut source);
        let existing = ids(&destination);
        let mut roots = Vec::new();
        for pass in 1..=2 {
            destination.command(Action::Paste);
            assert_eq!(destination.error, None);
            assert_eq!(destination.session.history_position(), (pass, pass));
            let root = destination.selection_anchor.clone().unwrap();
            assert_eq!(destination.selection, HashSet::from([root.clone()]));
            assert!(!existing.contains(&root) && !roots.contains(&root));
            let objects = &destination.session.scene().objects;
            let pasted_child = objects
                .iter()
                .find(|object| object.parent.as_deref() == Some(root.as_str()))
                .unwrap();
            assert!(!existing.contains(&pasted_child.id));
            assert_eq!(pasted_child.transform, child.transform);
            assert!(pasted_child.components.iter().any(|component| {
                matches!(&component.kind, Component::Joint { connected_body: Some(id), .. } if id == &root)
            }));
            roots.push(root);
        }

        destination.command(Action::Undo);
        assert_eq!(
            destination.session.scene().objects.len(),
            existing.len() + 2
        );
        destination.command(Action::Undo);
        assert_eq!(destination.session.scene(), &original);
        destination.command(Action::Redo);
        let saved = destination.session.scene().clone();
        destination.session.save(&sibling).unwrap();
        assert_eq!(ComponentSession::open(&sibling).unwrap().scene(), &saved);
    }

    #[test]
    fn sibling_paste_refuses_entire_copy_before_applying_pending_edits() {
        let folder = tempfile::tempdir().unwrap();
        let mut source = editor(&folder);
        let original = source.session.scene().clone();
        let mut authored = original.clone();
        attach_joint(&mut authored, 1, 2);
        source
            .session
            .put_object(0, authored.objects[1].clone())
            .unwrap();
        source.select(Some(ids(&source)[0].clone()));
        source.command(Action::Copy);

        let sibling = folder.path().join("sibling.scene.json");
        // The referenced object exists here under the same ID.
        let mut destination = switch_to(sibling, &original, &mut source);
        destination.select(Some(original.objects[2].id.clone()));
        destination.draft.as_mut().unwrap().name = "Pending Inspector Edit".into();
        let selection = destination.selection.clone();
        let anchor = destination.selection_anchor.clone();
        for _ in 0..2 {
            destination.command(Action::Paste);
            let error = destination.error.as_ref().unwrap();
            assert!(error.contains(&original.objects[1].name), "{error}");
            assert!(error.contains("Joint Connected Body"), "{error}");
            assert!(error.contains(&original.objects[2].id), "{error}");
            assert_eq!(destination.session.scene(), &original);
            assert_eq!(destination.session.history_position(), (0, 0));
            assert_eq!(destination.selection, selection);
            assert_eq!(destination.selection_anchor, anchor);
            assert!(destination.inspector_changed());
        }
    }

    #[test]
    fn failed_cut_preserves_inherited_clip_and_fresh_copy_allows_live_references() {
        let folder = tempfile::tempdir().unwrap();
        let mut source = editor(&folder);
        let original = source.session.scene().clone();
        let mut authored = original.clone();
        attach_joint(&mut authored, 1, 2);
        source
            .session
            .put_object(0, authored.objects[1].clone())
            .unwrap();
        source.select(Some(ids(&source)[0].clone()));
        source.command(Action::Copy);

        let sibling = folder.path().join("sibling.scene.json");
        let mut destination = switch_to(sibling, &authored, &mut source);
        destination.select(Some(authored.objects[2].id.clone()));
        destination.command(Action::Cut);
        assert!(
            destination.error.is_some(),
            "the joint still needs its target"
        );
        assert_eq!(destination.session.scene(), &authored);
        destination.command(Action::Paste);
        assert!(destination
            .error
            .as_ref()
            .unwrap()
            .contains("Joint Connected Body"));
        assert_eq!(destination.session.scene(), &authored);

        destination.select(Some(authored.objects[0].id.clone()));
        destination.command(Action::Copy);
        destination.command(Action::Paste);
        assert_eq!(destination.error, None);
        let root = destination.selection_anchor.as_deref();
        let pasted_child = destination
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.parent.as_deref() == root)
            .unwrap();
        assert!(pasted_child.components.iter().any(|component| {
            matches!(&component.kind, Component::Joint { connected_body: Some(id), .. } if id == &authored.objects[2].id)
        }));
    }

    #[test]
    fn replacement_project_does_not_receive_a_clip() {
        let test_root = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir_in(test_root.path()).unwrap();
        let mut source = editor(&folder);
        let original = source.session.scene().clone();
        source.select(Some(ids(&source)[0].clone()));
        source.command(Action::Copy);

        // The replacement looks identical by name and path, but its project
        // directory is a different on-disk identity.
        std::fs::rename(folder.path(), test_root.path().join("retired")).unwrap();
        std::fs::create_dir(folder.path()).unwrap();
        let path = folder.path().join("scene.scene.json");
        let mut destination = switch_to(path, &original, &mut source);
        assert!(source.object_clip.is_some());
        assert!(destination.object_clip.is_none());
        destination.command(Action::Paste);
        assert_eq!(destination.session.scene(), &original);
        assert_eq!(destination.session.history_position(), (0, 0));
    }

    #[test]
    fn cut_removes_the_selection_and_paste_brings_it_back() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        let original = editor.session.scene().clone();
        let root = ids(&editor)[0].clone();
        editor.select(Some(root));

        editor.command(Action::Cut);
        assert_eq!(
            editor.session.scene().objects.len(),
            1,
            "object and child cut"
        );
        assert!(editor.object_clip.is_some());
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &original, "Cut is one Undo step");
        editor.command(Action::Redo);

        editor.select(None);
        editor.command(Action::Paste);
        let objects = &editor.session.scene().objects;
        assert_eq!(objects.len(), 3, "pasted at the end with no selection");
        assert_eq!(objects[2].parent.as_deref(), Some(objects[1].id.as_str()));
        assert_eq!(objects[1].parent, None);
    }

    #[test]
    fn select_all_selects_what_the_hierarchy_lists() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        let all = ids(&editor);
        editor.command(Action::SelectAll);
        assert_eq!(editor.selection, all.iter().cloned().collect());
        editor.select(None);
        editor.collapsed_objects.insert(all[0].clone());
        editor.refresh_disclosure();
        editor.command(Action::SelectAll);
        assert!(
            !editor.selection.contains(&all[1]),
            "a collapsed child is not listed"
        );
        assert_eq!(editor.selection.len(), 2);
    }

    #[test]
    fn exit_asks_about_unsaved_changes_first() {
        let folder = tempfile::tempdir().unwrap();
        let mut clean = editor(&folder);
        clean.command(Action::Quit);
        assert!(
            clean.close_approved && !clean.close_pending,
            "a clean scene exits"
        );

        let other = tempfile::tempdir().unwrap();
        let mut dirty = editor(&other);
        dirty.command(Action::CreateCube);
        assert!(dirty.session.is_dirty());
        dirty.command(Action::Quit);
        assert!(dirty.close_pending, "unsaved changes ask first");
        assert!(!dirty.close_approved);
        dirty.close_pending = false;
        dirty.approve_exit();
        assert!(dirty.close_approved && !dirty.take_hub_request());
    }

    #[test]
    fn new_project_returns_to_the_hub_after_the_close_prompt() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.command(Action::NewProject);
        assert!(
            editor.take_hub_request(),
            "a clean scene returns to the hub"
        );
        assert!(!editor.close_approved, "the window stays open");

        editor.command(Action::CreateCube);
        editor.command(Action::NewProject);
        assert!(editor.close_pending && editor.close_to_hub);
        assert!(!editor.take_hub_request());
        editor.close_pending = false;
        editor.approve_exit();
        assert!(editor.take_hub_request() && !editor.close_approved);
    }

    #[test]
    fn view_commands_ask_the_viewport_for_the_preset() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.command(Action::Top);
        assert_eq!(editor.view.navigation.view_preset, Some(ViewPreset::Top));
        editor.command(Action::Isometric);
        assert_eq!(
            editor.view.navigation.view_preset,
            Some(ViewPreset::Isometric)
        );
        editor.command(Action::Projection);
        assert!(editor.view.navigation.toggle_projection);
    }

    #[test]
    fn camera_command_creates_an_object_with_a_camera_component() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.command(Action::GameCamera);
        let created = editor.session.scene().objects.last().unwrap();
        assert!(created
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::Camera { .. })));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().objects.len(), 3);
    }

    /// Every registered command does something. A command that is registered
    /// and ignored shows in the Shortcuts editor and palette and does nothing.
    #[test]
    fn every_registered_command_has_a_handler() {
        for action in Action::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut editor = editor(&folder);
            match editor.command(action) {
                Handled::Done => {}
                #[cfg(any(target_os = "linux", windows))]
                Handled::NeedsContext if action == Action::FindUses => {}
                Handled::NeedsContext => assert!(
                    matches!(
                        action,
                        Action::NextPanel
                            | Action::PreviousPanel
                            | Action::ImportAsset
                            | Action::ExportPackage
                            | Action::ImportPackage
                            | Action::BakeLightProbes
                            | Action::BakeLighting
                    ),
                    "{action:?} is not routed through command_from_ui"
                ),
                #[cfg(not(target_os = "linux"))]
                Handled::Package(package) => assert!(
                    package == "not available on this platform",
                    "{action:?} has no handler (waiting for {package})"
                ),
            }
        }
    }

    /// Every registered command can be reached from a menu, which shows its
    /// shortcut. Reads the menu code, because the menus only exist while drawn.
    #[test]
    fn every_registered_command_has_a_menu_item() {
        let workspace = include_str!("component_workspace.rs");
        let dock = include_str!("component_dock.rs");
        let chrome = include_str!("component_chrome.rs");
        let component = include_str!("component_inspector/picker.rs");
        let slice = |text: &'static str, from: &str, to: &str| {
            let start = text.find(from).unwrap_or_else(|| panic!("missing {from}"));
            let end = start
                + text[start..]
                    .find(to)
                    .unwrap_or_else(|| panic!("missing {to}"));
            &text[start..end]
        };
        let menus = [
            slice(
                chrome,
                "Text::ComponentFileMenu.plain()",
                "let marker = if self.session.is_dirty()",
            ),
            slice(workspace, "fn create_menu(", "fn add_component("),
            slice(
                component,
                "if label == Text::ComponentMenu",
                "self.tool = Some(action)",
            ),
            slice(dock, "fn window_panel_items(", "fn assets_panel("),
            slice(
                include_str!("dock_views.rs"),
                "fn scene_view_items(",
                "let open: Vec<Pane>",
            ),
            slice(chrome, "const TOOL_ACTIONS:", "impl ComponentWorkspace"),
            slice(
                include_str!("component_hierarchy_folders.rs"),
                "fn folder_menu(",
                "fn new_folder_from_ui(",
            ),
            slice(
                chrome,
                "fn viewport_tool_menu(",
                "workspace.shortcut_hint(action)",
            ),
        ]
        .join("\n");
        for action in Action::ALL {
            assert!(
                menus.contains(&format!("Action::{action:?}")),
                "{action:?} has no menu item"
            );
        }
    }

    /// A 1,500-object subtree first in the file, its children interleaved
    /// with objects that stay. Delete and the guarded MCP delete agree, and
    /// Undo puts every object back in its exact place.
    #[test]
    fn deleting_a_large_leading_subtree_natively_and_through_mcp_restores_exact_order() {
        use rot_scene::component_scene::ObjectNode;
        use serde_json::json;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let template = scene.objects[0].clone();
        let object = |id: String, parent: Option<&str>| ObjectNode {
            name: id.clone(),
            id,
            parent: parent.map(str::to_owned),
            components: Vec::new(),
            ..template.clone()
        };
        scene.gameplay_camera = None;
        scene.objects = vec![object("crowd".into(), None)];
        for n in 0..1500 {
            scene
                .objects
                .push(object(format!("crowd-{n}"), Some("crowd")));
            scene.objects.push(object(format!("keep-{n}"), None));
        }
        scene.objects.push(object("leaf".into(), Some("crowd-7")));
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        let original = editor.session.scene().clone();
        let kept: Vec<_> = (0..1500).map(|n| format!("keep-{n}")).collect();

        editor.selection = ["crowd-7".into(), "crowd".into()].into();
        editor.command(Action::Delete);
        assert_eq!(editor.error, None);
        assert_eq!(
            ids(&editor),
            kept,
            "overlapping selection, survivors in order"
        );
        assert_eq!(editor.session.revision(), 1, "one history entry");
        let deleted = editor.session.scene().clone();
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &original, "exact order after Undo");
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &deleted);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &deleted);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &original);

        let revision = editor.session.revision();
        let delete = |editor: &mut ComponentWorkspace, revision: u64| {
            editor.ai_command(
                "session",
                "scene_delete_many",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":revision.to_string(),
                    "object_ids":["crowd-7", "crowd"],
                }),
            )
        };
        let stale = delete(&mut editor, revision - 1);
        assert_eq!(stale["error"]["code"], "stale_revision", "{stale}");
        assert_eq!(editor.session.scene(), &original);
        assert_eq!(editor.session.revision(), revision);
        let guarded = delete(&mut editor, revision);
        assert_eq!(guarded["ok"], true, "{guarded}");
        assert_eq!(editor.session.scene(), &deleted, "same result as Delete");
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &original);
    }
}
