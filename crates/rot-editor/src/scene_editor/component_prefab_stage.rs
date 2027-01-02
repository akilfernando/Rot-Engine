//! The prefab draft borrows the normal editing surfaces while its host scene is parked.
use super::parked_document::ParkedDocument;
use super::*;
use rot_assets::PrefabFile;
use rot_scene::component_scene::PrefabSource;

pub(super) struct PrefabStage {
    pub(super) file: PrefabFile,
    host: ParkedDocument,
    /// Each open Scene view's options, by its number.
    navigation: Vec<(usize, rot_render::NavigationOptions)>,
    exit: Option<StageExit>,
}

#[derive(Clone, Copy)]
struct StageExit {
    window: Option<bool>, // None returns to the scene, Some also exits the editor.
    focus_save: bool,
}

impl PrefabStage {
    /// A Scene view's camera on the parked scene, which comes back on exit.
    pub(super) fn host_camera(&self, slot: usize) -> Option<rot_render::CameraState> {
        let (_, navigation) = self.navigation.iter().find(|(view, _)| *view == slot)?;
        navigation.camera
    }

    pub(super) fn name(&self) -> &str {
        std::path::Path::new(&self.file.source)
            .file_stem()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or(&self.file.source)
    }
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

impl ComponentWorkspace {
    pub(super) fn asset_browser_actions(
        &self,
        blocked: bool,
    ) -> asset_panel::BrowserActions<'static> {
        let place = !blocked && !self.runtime.in_play_mode();
        asset_panel::BrowserActions {
            script_project: Default::default(),
            place,
            prefabs: !blocked && self.can_open_prefab_stage(),
            #[cfg(any(target_os = "linux", windows))]
            find_uses: !blocked,
            // In Prefab Mode a prefab goes inside the open one.
            place_prefabs: place
                && if self.prefab_stage.is_some() {
                    !self.authored_edit_pending() && !self.ai_transition_pending()
                } else {
                    self.can_open_prefab_stage()
                },
            #[cfg(any(target_os = "linux", windows))]
            attach_agent_shortcut: (!blocked
                && self.assets.is_some()
                && self.can_attach_asset_to_agent())
            .then(|| self.workspace.shortcut_hint(Action::AttachAssetToAgent)),
        }
    }

    pub(super) fn open_requested_prefab_stage(&mut self, ctx: &egui::Context) {
        if let Some(asset) = self.asset_browser.open_prefab.take() {
            let result = self.open_prefab_stage(&asset);
            self.report_prefab_result(Text::PrefabOpenError, result);
            ctx.request_repaint();
        }
    }

    pub(super) fn host_session(&self) -> &ComponentSession {
        self.prefab_stage
            .as_ref()
            .map_or(&self.session, |stage| &stage.host.session)
    }

    pub(super) fn note_host_prefab_save_ai(&mut self, previous: u64, app: Option<String>) {
        if let Some(stage) = &mut self.prefab_stage {
            let host = &mut stage.host;
            host.ai_activity
                .note(&mut host.session, previous, Text::SavePrefabStage, app);
        } else {
            self.note_ai_edit(previous, Text::SavePrefabStage, app);
        }
    }

    pub(super) fn active_document(&self) -> serde_json::Value {
        use serde_json::json;
        if let Some(stage) = &self.prefab_stage {
            json!({
                "kind":"prefab", "asset_id":stage.file.id, "source":stage.file.source,
                "source_hash":stage.file.hash, "root_id":self.session.prefab_root(),
                "host_scene_id":stage.host.session.scene().id,
            })
        } else {
            json!({"kind":"scene", "scene_id":self.session.scene().id})
        }
    }

    pub(super) fn prefab_stage_exit_pending(&self) -> bool {
        self.prefab_stage
            .as_ref()
            .is_some_and(|stage| stage.exit.is_some())
    }

    pub(super) fn prefab_stage_allows(&self, action: Action) -> bool {
        self.prefab_stage.is_none()
            || !matches!(
                action,
                Action::New
                    | Action::Open
                    | Action::OpenBeside
                    | Action::SaveAllScenes
                    | Action::SaveAs
                    | Action::OpenProject
                    | Action::Play
                    | Action::Simulate
                    | Action::Pause
                    | Action::Step
                    | Action::PlayFromSceneView
                    | Action::FocusRuntime
                    | Action::Export
                    | Action::BuildAndRun
                    | Action::PlayChecks
                    | Action::RunAllPlayChecks
                    | Action::BakeLightProbes
                    | Action::BakeLighting
                    | Action::MusicComposer
                    | Action::RenderSequence
                    | Action::ProjectSettings
                    | Action::InputActions
                    | Action::ClearPlaySaveData
                    | Action::RecoveryCheckpoints
                    | Action::GameUi
                    | Action::SetGameCameraFromView
                    | Action::SculptTerrain
                    | Action::ShapeTerrain
                    | Action::TerrainSettings
                    | Action::CreateTerrain
                    | Action::FlattenAlongPath
                    | Action::NewFolder
                    | Action::FolderFromSelection
            )
    }

    pub(super) fn can_open_prefab_stage(&self) -> bool {
        #[cfg(unix)]
        if self.pending_save.is_some() {
            return false;
        }
        #[cfg(any(target_os = "linux", windows))]
        if self.ai_asset_write.is_some() {
            return false;
        }
        #[cfg(any(target_os = "linux", windows))]
        if self.terrain_reply.is_some()
            || self.terrain_shape.applying()
            || self.terrain_settings.busy()
        {
            return false;
        }
        self.prefab_stage.is_none()
            && self.runtime.play_save_data_idle()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && self.hierarchy_rename.is_none()
            && self.visual_script.is_none()
            && self.asset_uses_dialog.is_none()
            && !self.play_checks.open
            && self.project_settings.is_none()
    }

    pub(super) fn open_prefab_stage(&mut self, asset: &str) -> Result<(), SceneError> {
        if !self.can_open_prefab_stage() || !self.apply() {
            return Err(invalid(Text::PrefabOpenBlocked.plain()));
        }
        let file = self
            .prefab_files
            .get(asset)
            .cloned()
            .ok_or_else(|| invalid(Text::PrefabUnavailable.plain()))?;
        let project = self
            .startup_project
            .as_ref()
            .map_err(|error| invalid(error.clone()))?;
        project.verify().map_err(invalid)?;
        rot_assets::verify_project_prefab(
            project_directory(&self.path),
            &file.source,
            &file.id,
            &file.bytes,
        )
        .map_err(|error| invalid(error.to_string()))?;
        // Inner prefabs open as they are now, not as this file last saw them.
        let (source, warnings) = self
            .prefab_library()
            .refresh_links(&file.id, PrefabSource::read_json(&file.bytes)?)?;
        self.warn_prefabs(&warnings);
        let root = source.root().to_owned();
        let mut draft = ComponentSession::prefab_draft(source);
        // A variant's refusals name its base.
        if let Some(base) = draft.scene().prefabs.get(&root).map(|link| &link.asset) {
            let name = self
                .prefab_files
                .get(base)
                .map_or(base.as_str(), |file| {
                    prefab_marks::display_name(&file.source)
                })
                .to_owned();
            draft.set_variant_base_name(name);
        }
        let navigation = self
            .open_navigations()
            .map(|(slot, navigation)| (slot, navigation.clone()))
            .collect();
        self.prefab_stage = Some(PrefabStage {
            file,
            host: self.park_document(draft),
            navigation,
            exit: None,
        });
        for (slot, navigation) in self.open_navigations() {
            navigation.camera = None;
            navigation.reset = true;
            navigation.frame_selected = false;
            navigation.view_preset = super::scene_views::START[slot];
        }
        self.select(Some(root));
        self.reset_document_views();
        Ok(())
    }

    /// Save keeps the stage open. Its working history and the host transaction have
    /// separate cursors so Undo can keep editing the draft or reverse the publication.
    pub(super) fn save_prefab_stage(&mut self) -> Result<(), SceneError> {
        if self.authored_edit_pending() || !self.apply() {
            return Err(invalid(Text::PrefabOpenBlocked.plain()));
        }
        let library = self.prefab_library();
        let stage = self
            .prefab_stage
            .as_mut()
            .ok_or_else(|| invalid(Text::PrefabStageRequired.plain()))?;
        let project = self
            .startup_project
            .as_ref()
            .map_err(|error| invalid(error.clone()))?;
        let root = project_directory(&self.path);
        let revision = stage.host.session.revision();
        let mut published = None;
        stage.host.session.publish_prefab_draft_with(
            &mut self.session,
            stage.file.id.clone(),
            stage.file.source.clone(),
            stage.file.bytes.clone(),
            &library,
            |edit| {
                project.verify().map_err(invalid)?;
                if edit.before == edit.after {
                    return rot_assets::verify_project_prefab(
                        root,
                        &edit.path_hint,
                        &edit.asset,
                        edit.before.as_deref().expect("observed prefab bytes"),
                    )
                    .map_err(|error| invalid(error.to_string()));
                }
                rot_assets::publish_project_prefab(
                    root,
                    &edit.path_hint,
                    &edit.asset,
                    edit.before.as_deref(),
                    edit.after.as_deref(),
                )
                .map_err(|error| invalid(error.to_string()))?;
                published = Some(PrefabFile::from_bytes(
                    edit.asset.clone(),
                    edit.path_hint.clone(),
                    edit.after.clone().expect("saved prefab bytes"),
                ));
                Ok(())
            },
        )?;
        let drops = stage.host.session.take_prefab_drops();
        if let Some(file) = published {
            stage
                .host
                .session
                .label_edit(revision, Text::SavePrefabStage.plain());
            stage.file = file.clone();
            self.prefab_generation = self.prefab_generation.wrapping_add(1);
            self.open_scenes.linked_files_changed = true;
            self.prefab_files.insert(file.id.clone(), file);
        }
        self.warn_prefabs(&drops);
        Ok(())
    }

    pub(super) fn leave_prefab_stage(&mut self) -> Result<(), SceneError> {
        let stage = self
            .prefab_stage
            .take()
            .ok_or_else(|| invalid(Text::PrefabStageRequired.plain()))?;
        self.restore_document(stage.host);
        self.restore_navigations(stage.navigation);
        self.prefab_feedback = None;
        self.prefab_details_open = false;
        self.reset_document_views();
        Ok(())
    }

    pub(super) fn request_prefab_stage_exit(&mut self, window: Option<bool>) {
        if self.authored_edit_pending() || self.hierarchy_rename.is_some() || !self.apply() {
            return;
        }
        if let Some(stage) = &mut self.prefab_stage {
            if self.session.is_dirty() {
                stage.exit.get_or_insert(StageExit {
                    window,
                    focus_save: true,
                });
            } else {
                self.finish_prefab_stage_exit(window);
            }
        }
    }

    fn finish_prefab_stage_exit(&mut self, window: Option<bool>) {
        if self.leave_prefab_stage().is_ok() {
            if let Some(to_hub) = window {
                self.request_exit(to_hub);
            }
        }
    }

    pub(super) fn show_prefab_stage_exit(&mut self, ctx: &egui::Context) {
        let Some(mut exit) = self
            .prefab_stage
            .as_mut()
            .and_then(|stage| stage.exit.take())
        else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("leave_prefab"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.heading(Text::PrefabUnsaved.plain());
                if let Some(error) = &self.prefab_feedback {
                    ui.colored_label(editor_theme::colors(ui).error, error.detail());
                }
                ui.horizontal(|ui| {
                    let cancel = ui.button(Text::ComponentCancel.plain()).clicked();
                    let discard = ui.button(Text::PrefabDiscard.plain()).clicked();
                    let save = editor_theme::primary_button(ui, Text::SavePrefabStage.plain());
                    if std::mem::take(&mut exit.focus_save) {
                        save.request_focus();
                    }
                    (cancel, discard, save.clicked())
                })
                .inner
            });
        let (cancel, discard, save) = modal.inner;
        if cancel || modal.should_close() {
            return;
        }
        if discard || save && self.save() {
            self.finish_prefab_stage_exit(exit.window);
        } else if let Some(stage) = &mut self.prefab_stage {
            stage.exit = Some(exit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    const PREFAB: &str = "prefab-18ea72b6abf728b3";
    const SOURCE: &str = "Assets/Riverside.prefab";
    const BYTES: &[u8] = include_bytes!("../../../../examples/rot-yard/Assets/Riverside.prefab");

    fn write_prefab(root: &Path) -> PrefabFile {
        rot_assets::publish_project_prefab(root, SOURCE, PREFAB, None, Some(BYTES)).unwrap();
        PrefabFile::from_bytes(PREFAB.into(), SOURCE.into(), BYTES.into())
    }

    fn project() -> (tempfile::TempDir, ComponentWorkspace) {
        let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&temporary_root).unwrap();
        let temporary_root = temporary_root.canonicalize().unwrap();
        let folder = tempfile::Builder::new()
            .prefix("prefab-stage-")
            .tempdir_in(temporary_root)
            .unwrap();
        let root = folder.path().join("Project");
        fs::create_dir(&root).unwrap();
        let prefab = write_prefab(&root);
        let scene = rot_scene::component_scene::ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        let path = root.join("Scene.scene.json");
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        editor.prefab_files.insert(PREFAB.into(), prefab);
        (folder, editor)
    }

    #[test]
    fn paste_preserves_sibling_placement_and_uses_the_prefab_root_as_fallback() {
        fn pasted_parent(editor: &ComponentWorkspace) -> Option<&str> {
            let selected = editor.selection_anchor.as_ref().unwrap();
            editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| &object.id == selected)
                .unwrap()
                .parent
                .as_deref()
        }

        let (_folder, mut editor) = project();
        let scene_parent = editor.session.scene().objects[0].id.clone();
        editor.create(Action::CreateCube, Some(scene_parent.clone()));
        let original = editor.selection_anchor.clone().unwrap();
        editor.command(Action::Copy);
        editor.command(Action::Paste);
        assert_eq!(editor.error, None);
        assert_eq!(pasted_parent(&editor), Some(scene_parent.as_str()));
        let objects = &editor.session.scene().objects;
        let original = objects
            .iter()
            .position(|object| object.id == original)
            .unwrap();
        assert_eq!(
            editor.selection_anchor.as_ref(),
            Some(&objects[original + 1].id)
        );
        let host = editor.session.scene().clone();

        editor.open_prefab_stage(PREFAB).unwrap();
        editor.create(Action::CreateCube, Some("roof".into()));
        let nested = editor.selection_anchor.clone().unwrap();
        editor.command(Action::Copy);
        editor.command(Action::Paste);
        assert_eq!(editor.error, None);
        assert_eq!(pasted_parent(&editor), Some("roof"));
        let objects = &editor.session.scene().objects;
        let nested = objects
            .iter()
            .position(|object| object.id == nested)
            .unwrap();
        assert_eq!(
            editor.selection_anchor.as_ref(),
            Some(&objects[nested + 1].id)
        );

        for target in [Some("cottage".to_owned()), None] {
            editor.select(target);
            let before = editor.session.scene().clone();
            editor.command(Action::Paste);
            assert_eq!(editor.error, None);
            assert_eq!(pasted_parent(&editor), Some("cottage"));
            editor.command(Action::Undo);
            assert_eq!(editor.session.scene(), &before);
        }
        editor.leave_prefab_stage().unwrap();
        assert_eq!(editor.session.scene(), &host);
    }

    // Unique risk: Prefab Mode parks the active scene of several. Leaving
    // must bring back that scene, and saving the prefab must reach the
    // other scenes' instances without touching their Undo or their files.
    #[test]
    fn prefab_mode_opens_on_top_of_the_active_scene_of_several() {
        let (_folder, mut editor) = project();
        let place = |editor: &mut ComponentWorkspace| {
            editor
                .place_prefab(PREFAB, Some("cottage-1"), Transform::default(), None)
                .unwrap();
        };
        place(&mut editor);
        assert!(editor.save());
        let first = editor.path.clone();
        let second = first.with_file_name("Second.scene.json");
        fs::copy(&first, &second).unwrap();
        editor
            .open_beside(second.clone(), ComponentSession::open(&second).unwrap())
            .unwrap();
        let bytes = fs::read(&second).unwrap();
        let number = editor.open_scenes.number_of(&second).unwrap();

        editor.open_prefab_stage(PREFAB).unwrap();
        assert!(editor.activate_scene(number, None).is_err());
        editor.command(Action::OpenBeside);
        assert!(editor.scene_picker.is_none());
        assert!(editor
            .open_beside(second.clone(), ComponentSession::open(&second).unwrap())
            .is_err());
        let mut roof = editor.session.scene().objects[1].clone();
        roof.name = "New roof".into();
        editor
            .session
            .put_object(editor.session.revision(), roof)
            .unwrap();
        editor.save_prefab_stage().unwrap();
        editor.leave_prefab_stage().unwrap();
        assert_eq!(editor.path, first);
        assert_eq!(editor.open_scenes.others.len(), 1);
        let holds_roof = |session: &ComponentSession| {
            let objects = &session.scene().objects;
            objects.iter().any(|object| object.name == "New roof")
        };
        assert!(holds_roof(&editor.session));
        editor.look_at_open_scenes(&egui::Context::default());
        let other = &editor.open_scenes.others[0];
        assert!(holds_roof(&other.document.session));
        // Its file has the old roof until Save.
        assert!(other.document.session.only_refreshed());
        assert_eq!(fs::read(&second).unwrap(), bytes);

        // From the other scene the same prefab opens and comes back there.
        let number = editor.open_scenes.number_of(&second).unwrap();
        editor.activate_scene(number, None).unwrap();
        editor.open_prefab_stage(PREFAB).unwrap();
        editor.leave_prefab_stage().unwrap();
        assert_eq!(editor.path, second);
    }

    #[test]
    fn stage_publication_updates_two_instances_with_one_host_history_step() {
        let (_folder, mut editor) = project();
        let first = editor
            .place_prefab(PREFAB, Some("first"), Transform::default(), None)
            .unwrap();
        let second = editor
            .place_prefab(PREFAB, Some("second"), Transform::default(), None)
            .unwrap();
        let roof = editor.session.scene().prefabs[&first].parts["roof"]
            .object
            .clone();
        let mut edited = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == roof)
            .unwrap()
            .clone();
        edited.transform.translation[0] = 0.5;
        let override_pose = edited.transform.clone();
        editor
            .session
            .put_object(editor.session.revision(), edited)
            .unwrap();
        let unrelated = editor.session.scene().objects[0].id.clone();
        editor
            .rename_object(
                editor.session.revision(),
                &unrelated,
                "Unsaved scene edit".into(),
            )
            .unwrap();
        editor.select(Some(unrelated.clone()));
        editor.collapsed_objects.insert(second.clone());
        editor.scene_view.hidden.insert(first.clone());
        editor.view.navigation.movement_speed = 2.0;
        let host = editor.session.scene().clone();
        let host_history = editor.session.history_position();
        let ctx = egui::Context::default();
        let host_recovery = editor.recovery_status(&ctx);
        let host_file = fs::read(&editor.path).unwrap();
        let source_path = project_directory(&editor.path).join(SOURCE);
        editor.open_prefab_stage(PREFAB).unwrap();
        assert!(!editor.session.is_dirty());
        assert_eq!(editor.recovery_status(&ctx), host_recovery);
        assert!(editor.recovery_capture(&ctx).is_some());
        assert!(!editor.can_recover_scene());

        let mut root = editor.session.scene().objects[0].clone();
        root.transform.translation[0] = 3.0;
        assert!(editor.session.put_object(0, root).is_err());
        assert_eq!(editor.session.history_position(), (0, 0));
        editor.delete_subtrees(0, &["roof"]).unwrap();
        assert!(!editor.save());
        assert_eq!(fs::read(&source_path).unwrap(), BYTES);
        editor.command(Action::Undo);
        assert!(!editor.session.is_dirty());
        editor.command(Action::CreateCube);
        let child = editor.selection_anchor.clone().unwrap();
        assert_eq!(
            editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == child)
                .unwrap()
                .parent
                .as_deref(),
            Some("cottage")
        );
        editor.command(Action::Undo);
        assert!(!editor.session.is_dirty());
        editor.command(Action::Redo);
        assert!(editor.session.is_dirty());
        editor.request_prefab_stage_exit(None);
        assert!(editor.prefab_stage_exit_pending());
        assert_eq!(fs::read(&source_path).unwrap(), BYTES);
        let ctx = egui::Context::default();
        for events in [
            vec![],
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |_| editor.show_prefab_stage_exit(&ctx),
            )
            .textures_delta
            .clear();
        }
        assert!(!editor.prefab_stage_exit_pending());
        assert!(editor.session.is_dirty());

        assert!(editor.save());
        assert!(!editor.session.is_dirty());
        let after = fs::read(&source_path).unwrap();
        assert_ne!(after, BYTES);
        editor.view.navigation.movement_speed = 3.0;
        editor.request_prefab_stage_exit(None);
        assert!(editor.prefab_stage.is_none());
        assert_eq!(editor.selection, HashSet::from([unrelated]));
        assert!(editor.collapsed_objects.contains(&second));
        assert!(editor.scene_view.hidden.contains(&first));
        assert!((editor.view.navigation.movement_speed - 2.0).abs() < f32::EPSILON);
        assert_eq!(
            editor.session.history_position(),
            (host_history.0 + 1, host_history.1 + 1)
        );
        for root in [&first, &second] {
            assert!(editor.session.scene().prefabs[root]
                .parts
                .contains_key(&child));
        }
        assert_eq!(
            editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == roof)
                .unwrap()
                .transform,
            override_pose
        );
        assert_eq!(editor.session.scene().objects[0].name, "Unsaved scene edit");
        assert_eq!(fs::read(&editor.path).unwrap(), host_file);
        let materialized = editor.session.scene().clone();
        #[cfg(any(target_os = "linux", windows))]
        {
            editor.prefab_files.insert(
                PREFAB.into(),
                PrefabFile::from_bytes(PREFAB.into(), SOURCE.into(), BYTES.into()),
            );
            editor.prefab_refresh_pending = true;
            editor.reconcile_prefabs();
            assert_eq!(editor.session.scene(), &materialized);
            assert_eq!(
                editor.session.history_position(),
                (host_history.0 + 1, host_history.1 + 1)
            );
        }
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &host);
        assert_eq!(fs::read(&source_path).unwrap(), BYTES);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &materialized);
        assert_eq!(fs::read(&source_path).unwrap(), after);
    }

    /// A lamp prefab (a post with a light child) next to Riverside.
    fn write_lamp(editor: &mut ComponentWorkspace) {
        let mut demo = rot_scene::component_scene::ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        demo.objects[1].parent = Some("left".into());
        let bytes = PrefabSource::from_selection(&demo, "left")
            .unwrap()
            .bytes()
            .unwrap();
        let root = project_directory(&editor.path).to_path_buf();
        rot_assets::publish_project_prefab(&root, LAMP_SOURCE, LAMP, None, Some(&bytes)).unwrap();
        editor.prefab_files.insert(
            LAMP.into(),
            PrefabFile::from_bytes(LAMP.into(), LAMP_SOURCE.into(), bytes.into()),
        );
    }

    const LAMP: &str = "prefab-lamp";
    const LAMP_SOURCE: &str = "Assets/Lamp.prefab";

    fn object<'a>(editor: &'a ComponentWorkspace, id: &str) -> &'a ObjectNode {
        editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == id)
            .unwrap()
    }

    #[test]
    fn a_prefab_placed_in_prefab_mode_stays_linked_through_saves_and_undo() {
        let (_folder, mut editor) = project();
        write_lamp(&mut editor);
        let first = editor
            .place_prefab(PREFAB, Some("first"), Transform::default(), None)
            .unwrap();
        let host = editor.session.scene().clone();
        let host_history = editor.session.history_position();
        let source_path = project_directory(&editor.path).join(SOURCE);

        editor.open_prefab_stage(PREFAB).unwrap();
        // Placing goes inside the open prefab, linked to the lamp.
        let lamp = editor
            .place_prefab(LAMP, Some("porch-lamp"), Transform::default(), None)
            .unwrap();
        assert_eq!(object(&editor, &lamp).parent.as_deref(), Some("cottage"));
        let link = editor.session.scene().prefabs[&lamp].clone();
        assert_eq!(link.asset, LAMP);
        assert_eq!(link.parts.len(), 2);
        // An override on the lamp's light inside the house, then Revert.
        let light = link.parts["center"].object.clone();
        let mut moved = object(&editor, &light).clone();
        moved.transform.translation[1] = 4.0;
        editor
            .session
            .put_object(editor.session.revision(), moved.clone())
            .unwrap();
        use rot_scene::component_scene::{PrefabFields, PrefabProperty};
        let position = PrefabProperty::Transform(PrefabFields::Position);
        let refused = editor
            .change_prefab_override(&light, &position, true, None)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("Open Lamp.prefab"), "{refused}");
        editor
            .change_prefab_override(&light, &position, false, None)
            .unwrap();
        assert_ne!(object(&editor, &light).transform, moved.transform);
        editor
            .session
            .put_object(editor.session.revision(), moved)
            .unwrap();
        // A prefab cannot go inside itself.
        let cycle = editor
            .place_prefab(PREFAB, None, Transform::default(), None)
            .unwrap_err()
            .to_string();
        assert!(cycle.contains("cannot contain itself"), "{cycle}");

        assert!(editor.save());
        editor.leave_prefab_stage().unwrap();
        assert_eq!(
            editor.session.history_position(),
            (host_history.0 + 1, host_history.1 + 1),
            "one host Undo step"
        );
        let instance = &editor.session.scene().prefabs[&first];
        assert!(
            editor.session.scene().prefabs.len() == 1,
            "the lamp is not a scene link"
        );
        assert_eq!(instance.parts.len(), 7 + 2);
        let placed_light = instance.parts[&light].object.clone();
        assert_eq!(object(&editor, &placed_light).transform.translation[1], 4.0);
        let saved = fs::read(&source_path).unwrap();
        assert!(PrefabSource::read_json(&saved)
            .unwrap()
            .scene()
            .prefabs
            .contains_key(&lamp));

        // The lamp changes: the house in the scene follows in the same step.
        let lamp_history = editor.session.history_position();
        editor.open_prefab_stage(LAMP).unwrap();
        let mut grown = object(&editor, "center").clone();
        grown.transform.scale = [1., 3., 1.];
        editor
            .session
            .put_object(editor.session.revision(), grown)
            .unwrap();
        assert!(editor.save());
        editor.leave_prefab_stage().unwrap();
        assert_eq!(
            editor.session.history_position(),
            (lamp_history.0 + 1, lamp_history.1 + 1)
        );
        let light_now = object(&editor, &placed_light);
        assert_eq!(
            light_now.transform.scale,
            [1., 3., 1.],
            "the new lamp arrives"
        );
        assert_eq!(
            light_now.transform.translation[1], 4.0,
            "the house's override stays"
        );
        #[cfg(any(target_os = "linux", windows))]
        {
            let settled = editor.session.scene().clone();
            editor.prefab_refresh_pending = true;
            editor.reconcile_prefabs();
            assert_eq!(editor.session.scene(), &settled, "nothing is left stale");
        }

        editor.command(Action::Undo);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &host);
        assert_eq!(fs::read(&source_path).unwrap(), BYTES);
    }

    #[test]
    fn mcp_places_reverts_and_refuses_apply_for_an_inner_prefab() {
        use crate::scene_editor::SceneEditor;
        use serde_json::{json, Value};

        let (_folder, mut workspace) = project();
        write_lamp(&mut workspace);
        let mut host =
            SceneEditor::with_component_for_test(workspace.path.clone(), workspace.session.clone());
        host.component = Some(Box::new(workspace));
        let call = |host: &mut SceneEditor, args: Value| {
            let current = host.scene_guard_token("approved-app");
            let mut args = args;
            args["expected_session_token"] = json!(current);
            args["expected_revision"] = json!(host
                .component
                .as_ref()
                .unwrap()
                .session
                .revision()
                .to_string());
            host.component
                .as_mut()
                .unwrap()
                .ai_command(&current, "scene_prefab", &args)
        };
        let opened = call(&mut host, json!({"action":"open","asset_id":PREFAB}));
        assert_eq!(opened["ok"], true, "{opened}");
        let placed = call(
            &mut host,
            json!({"action":"place","asset_id":LAMP,"object_id":"porch-lamp"}),
        );
        assert_eq!(placed["ok"], true, "{placed}");
        let workspace = host.component.as_mut().unwrap();
        assert_eq!(
            object(workspace, "porch-lamp").parent.as_deref(),
            Some("cottage")
        );
        let light = workspace.session.scene().prefabs["porch-lamp"].parts["center"]
            .object
            .clone();
        let mut moved = object(workspace, &light).clone();
        moved.transform.translation[1] = 4.0;
        let revision = workspace.session.revision();
        workspace.session.put_object(revision, moved).unwrap();
        let apply = call(
            &mut host,
            json!({"action":"apply","object_id":light,"property":"position"}),
        );
        assert_eq!(apply["error"]["code"], "prefab_edit_failed", "{apply}");
        assert!(apply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Open Lamp.prefab"));
        let revert = call(
            &mut host,
            json!({"action":"revert","object_id":light,"property":"position"}),
        );
        assert_eq!(revert["ok"], true, "{revert}");
        let save = call(&mut host, json!({"action":"save","object_id":"cottage"}));
        assert_eq!(save["error"]["code"], "prefab_stage_active", "{save}");
        let saved = call(&mut host, json!({"action":"save_stage"}));
        assert_eq!(saved["result"]["changed"], true, "{saved}");
        let closed = call(&mut host, json!({"action":"close"}));
        assert_eq!(closed["result"]["document"]["kind"], "scene", "{closed}");
    }

    /// `examples/content/nested-prefabs`: two Market Stalls each hold a
    /// Lantern, one Lantern stands alone, and a Blue Stall, a Prefab Variant
    /// of Market Stall, keeps its blue awning and pale flame. The saved
    /// scene is current, and a Lantern edit reaches all four lanterns.
    #[test]
    fn nested_prefabs_sample_lantern_edit_reaches_both_stalls() {
        let sample =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/nested-prefabs");
        let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&temporary_root).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("nested-prefabs-sample-")
            .tempdir_in(temporary_root.canonicalize().unwrap())
            .unwrap();
        let root = folder.path();
        fs::create_dir(root.join("Assets")).unwrap();
        for entry in fs::read_dir(sample.join("Assets")).unwrap() {
            let path = entry.unwrap().path();
            fs::copy(&path, root.join("Assets").join(path.file_name().unwrap())).unwrap();
        }
        let path = root.join("market.scene.json");
        fs::copy(sample.join("market.scene.json"), &path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let (files, issues) = rot_assets::AssetStore::open(root)
            .unwrap()
            .read_project_prefabs();
        assert!(issues.is_empty(), "{issues:?}");
        for file in files {
            editor.prefab_files.insert(file.id.clone(), file);
        }
        const LANTERN: &str = "prefab-nested-lantern";
        let stall = editor
            .prefab_library()
            .resolve("prefab-nested-stall")
            .unwrap();
        assert!(stall.files.contains(LANTERN));
        let scene = editor.session.scene().clone();
        for root in ["east-stall", "west-stall"] {
            assert_eq!(
                scene.prefabs[root].source_hash, stall.hash,
                "{root} is current"
            );
            // Counter, Awning, two Posts holding the Awning, and the
            // Lantern with its Post and Flame.
            assert_eq!(scene.prefabs[root].parts.len(), 8);
        }
        let blue = editor
            .prefab_library()
            .resolve("prefab-nested-blue-stall")
            .unwrap();
        assert!(blue.warnings.is_empty(), "{:?}", blue.warnings);
        assert_eq!(blue.files.len(), 3, "Blue Stall, Market Stall, Lantern");
        assert_eq!(scene.prefabs["north-stall"].source_hash, blue.hash);
        assert_eq!(scene.prefabs["north-stall"].parts.len(), 8);
        let tint_in = |editor: &ComponentWorkspace, name: &str| {
            let scene = editor.session.scene();
            let parts = &scene.prefabs["north-stall"].parts;
            scene
                .objects
                .iter()
                .filter(|object| {
                    object.name == name && parts.values().any(|part| part.object == object.id)
                })
                .find_map(|object| {
                    object
                        .components
                        .iter()
                        .find_map(|component| match component.kind {
                            rot_scene::component_scene::Component::MeshRenderer {
                                tint, ..
                            } => Some(tint),
                            _ => None,
                        })
                })
                .unwrap()
        };
        assert_eq!(tint_in(&editor, "Awning"), [0.2, 0.42, 0.85, 1.0]);
        assert_eq!(tint_in(&editor, "Flame"), [0.6, 0.85, 1.0, 1.0]);
        #[cfg(any(target_os = "linux", windows))]
        {
            editor.prefab_refresh_pending = true;
            editor.reconcile_prefabs();
            assert_eq!(editor.session.scene(), &scene);
        }

        let flames = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .filter(|object| object.name == "Flame")
                .map(|object| object.transform.scale)
                .collect::<Vec<_>>()
        };
        assert_eq!(flames(&editor).len(), 4);
        editor.open_prefab_stage(LANTERN).unwrap();
        let mut flame = object(&editor, "flame").clone();
        flame.transform.scale = [3., 0.3, 3.];
        editor
            .session
            .put_object(editor.session.revision(), flame)
            .unwrap();
        assert!(editor.save());
        editor.leave_prefab_stage().unwrap();
        assert_eq!(flames(&editor), vec![[3., 0.3, 3.]; 4]);
        assert_eq!(
            tint_in(&editor, "Flame"),
            [0.6, 0.85, 1.0, 1.0],
            "the variant keeps its flame"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn unplaced_save_and_external_conflict_leave_the_host_scene_clean() {
        let (folder, mut editor) = project();
        let root = project_directory(&editor.path).to_path_buf();
        let source_path = root.join(SOURCE);
        let host_file = fs::read(&editor.path).unwrap();
        editor.open_prefab_stage(PREFAB).unwrap();
        editor.command(Action::CreateCube);
        assert!(editor
            .session
            .clone()
            .save(root.join("Draft.scene.json"))
            .is_err());
        assert!(editor.save());
        editor.leave_prefab_stage().unwrap();
        assert!(!editor.session.is_dirty());
        assert_eq!(editor.session.history_position(), (1, 1));
        assert_eq!(fs::read(&editor.path).unwrap(), host_file);
        editor.command(Action::Undo);
        assert!(!editor.session.is_dirty());
        assert_eq!(fs::read(&source_path).unwrap(), BYTES);

        editor.open_prefab_stage(PREFAB).unwrap();
        editor.command(Action::CreateCube);
        let draft = editor.session.scene().clone();
        let mut changed = BYTES.to_vec();
        changed.push(b'\n');
        fs::write(&source_path, &changed).unwrap();
        assert!(!editor.save());
        assert_eq!(editor.session.scene(), &draft);
        assert!(editor.session.is_dirty());
        assert_eq!(fs::read(&source_path).unwrap(), changed);
        fs::write(&source_path, BYTES).unwrap();

        // A replacement project with identical prefab bytes and asset ID is a different owner.
        let original_root = folder.path().join("Original Project");
        fs::rename(&root, &original_root).unwrap();
        fs::create_dir(&root).unwrap();
        write_prefab(&root);
        assert!(!editor.save());
        assert_eq!(editor.session.scene(), &draft);
        assert_eq!(fs::read(&source_path).unwrap(), BYTES);
        assert_eq!(fs::read(original_root.join(SOURCE)).unwrap(), BYTES);
        editor.leave_prefab_stage().unwrap();
        assert!(!editor.session.is_dirty());
        assert_eq!(editor.session.history_position(), (0, 1));
    }

    // Unique risk: an open prefab's unsaved draft must be recoverable apart
    // from its host scene and come back as a separate prefab, leaving the
    // original prefab, the host scene file and the recovery slot intact.
    #[test]
    fn prefab_draft_recovers_as_a_separate_prefab_and_keeps_the_slot() {
        use crate::scene_editor::{Recovered, SceneEditor};
        let (folder, mut editor) = project();
        let root = project_directory(&editor.path).to_path_buf();
        let host_file = fs::read(&editor.path).unwrap();
        let ctx = egui::Context::default();
        editor.open_prefab_stage(PREFAB).unwrap();
        assert_eq!(
            editor.recovery_status(&ctx).3,
            0,
            "an unchanged prefab has no draft"
        );
        editor.command(Action::CreateCube);
        let draft = editor.session.scene().clone();
        let (_, _, host_dirty, drafts) = editor.recovery_status(&ctx);
        assert!(!host_dirty);
        assert_ne!(drafts, 0);
        let snapshot = editor.recovery_capture(&ctx).unwrap()().unwrap();
        let recorded = snapshot.prefab_draft().unwrap();
        assert_eq!(
            (recorded.asset_id.as_str(), recorded.source.as_str()),
            (PREFAB, SOURCE)
        );

        let store = crate::recovery::Store::open(folder.path().join("recovery")).unwrap();
        let mut journal = store.allocate().unwrap();
        journal.checkpoint(snapshot).unwrap();
        drop(journal); // Crash.
        let id = store.scan().unwrap()[0].id.clone();
        for (attempt, expected) in [
            "Assets/Riverside Recovered.prefab",
            "Assets/Riverside Recovered 2.prefab",
        ]
        .into_iter()
        .enumerate()
        {
            let Ok(Recovered::Prefab(path)) = SceneEditor::prepare_recovered_prefab(&store, &id)
            else {
                panic!("prefab recovery {attempt} failed");
            };
            assert_eq!(path, expected);
            let recovered = PrefabSource::read_json(&fs::read(root.join(&path)).unwrap()).unwrap();
            assert_eq!(recovered.scene(), &draft);
        }
        assert_eq!(fs::read(root.join(SOURCE)).unwrap(), BYTES);
        assert_eq!(fs::read(&editor.path).unwrap(), host_file);
        let candidates = store.scan().unwrap();
        assert_eq!(candidates.len(), 1, "the slot stays until accepted");
        assert_eq!(
            candidates[0].published.as_ref().unwrap().prefab.as_deref(),
            Some("Assets/Riverside Recovered 2.prefab")
        );
        let (prefabs, issues) = rot_assets::AssetStore::open(&root)
            .unwrap()
            .read_project_prefabs();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(prefabs.len(), 3, "each recovered prefab has its own ID");
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn swapping_prefab_documents_retires_only_the_departing_panel_peer() {
        use crate::bridge::Bridge;
        use crate::connection::{unpredictable, Client};
        use crate::scene_editor::{AgentPanelTurn, Host, SceneEditor};
        use serde_json::json;
        use std::time::{Duration, Instant};

        fn reserve_turn(host: &mut Host, app: &str) -> Client {
            let token = unpredictable().unwrap();
            let bridge = host.bridge.as_ref().unwrap();
            bridge.begin_panel_turn(app.into(), token.clone()).unwrap();
            host.editor.agent_panel_document = Some(AgentPanelTurn {
                app: app.into(),
                generation: host.editor.generation,
                document_epoch: host.editor.component.as_ref().unwrap().document_epoch,
            });
            let mut client = Client::open(bridge.locator_path()).unwrap();
            client.identify(json!({"name":app,"token":token}));
            assert!(!client.poll_approval().unwrap());
            client
        }

        let ctx = egui::Context::default();
        let (_folder, mut workspace) = project();
        workspace.ai_workspace().prefs.allow_ai_connections = true;
        workspace.command(Action::ToggleAgent);
        assert!(workspace.agent_panel_visible());
        let mut editor =
            SceneEditor::with_component_for_test(workspace.path.clone(), workspace.session.clone());
        editor.component = Some(Box::new(workspace));
        let mut host = Host {
            editor,
            input: Default::default(),
            bridge: Some(
                Bridge::start_for(
                    ctx.clone(),
                    unpredictable().unwrap(),
                    unpredictable().unwrap(),
                )
                .unwrap(),
            ),
        };
        let bridge = host.bridge.as_ref().unwrap();
        let mut external = Client::open(bridge.locator_path()).unwrap();
        external.identify(json!({"name":"External test app","token":unpredictable().unwrap()}));
        assert!(!external.poll_approval().unwrap());
        let (owner, _) = bridge.pending_peer(true).unwrap();
        bridge.approve_named(&owner.key, false).unwrap().unwrap();
        assert!(external.poll_approval().unwrap());

        let mut scene = reserve_turn(&mut host, "rot-panel-codex-000000000000000000000001");
        let bridge = host.bridge.as_ref().unwrap();
        let (scene_owner, _) = bridge.pending_peer(true).unwrap();
        host.editor
            .component
            .as_mut()
            .unwrap()
            .open_prefab_stage(PREFAB)
            .unwrap();
        host.tick_agent_panel(&ctx);
        assert!(host
            .editor
            .component
            .as_ref()
            .unwrap()
            .agent_panel_visible());
        let bridge = host.bridge.as_ref().unwrap();
        assert!(bridge.approve_named(&scene_owner.key, false).is_none());
        assert!(scene.poll_approval().is_err());

        let mut draft = reserve_turn(&mut host, "rot-panel-codex-000000000000000000000002");
        let bridge = host.bridge.as_ref().unwrap();
        let (draft_owner, _) = bridge.pending_peer(true).unwrap();
        bridge
            .approve_named(&draft_owner.key, false)
            .unwrap()
            .unwrap();
        assert!(draft.poll_approval().unwrap());
        host.editor
            .component
            .as_mut()
            .unwrap()
            .save_prefab_stage()
            .unwrap();
        host.tick_agent_panel(&ctx);
        assert!(host.editor.agent_panel_document.is_some());

        let queued = std::thread::spawn(move || draft.call("scene_inspect", &json!({})));
        let bridge = host.bridge.as_mut().unwrap();
        assert_eq!(
            bridge
                .wait_for_request(Instant::now() + Duration::from_secs(3))
                .as_deref(),
            Some("scene_inspect")
        );
        host.editor
            .component
            .as_mut()
            .unwrap()
            .leave_prefab_stage()
            .unwrap();
        host.tick_agent_panel(&ctx);
        assert!(host.editor.agent_panel_document.is_none());
        let bridge = host.bridge.as_mut().unwrap();
        bridge.dispatch_request(|_, _, _, lease| {
            lease.run_immediate(|| panic!("departed prefab turn read the scene"));
        });
        assert_eq!(queued.join().unwrap()["ok"], false);
        assert_eq!(bridge.approved_peers().len(), 1, "external app stays live");
        assert!(external.poll_approval().unwrap());
    }

    #[test]
    fn prefab_stage_mcp_edits_follow_the_active_document_guard() {
        use crate::scene_editor::SceneEditor;
        use serde_json::{json, Value};

        let (_folder, workspace) = project();
        let mut host =
            SceneEditor::with_component_for_test(workspace.path.clone(), workspace.session.clone());
        host.component = Some(Box::new(workspace));
        let call = |host: &mut SceneEditor, op: &str, args: Value| {
            let current = host.scene_guard_token("approved-app");
            host.component
                .as_mut()
                .unwrap()
                .ai_command(&current, op, &args)
        };
        let scene_id = host.component.as_ref().unwrap().session.scene().id.clone();
        let host_token = host.scene_guard_token("approved-app");
        let opened = call(
            &mut host,
            "scene_prefab",
            json!({"action":"open", "asset_id":PREFAB,
            "expected_session_token":host_token,"expected_revision":"0"}),
        );
        assert_eq!(opened["ok"], true, "{opened}");
        let stage_token = host.scene_guard_token("approved-app");
        assert_ne!(stage_token, host_token);
        let observed = call(&mut host, "scene_inspect", json!({}));
        assert_eq!(observed["result"]["document"]["kind"], "prefab");
        assert_eq!(observed["result"]["document"]["asset_id"], PREFAB);
        assert_eq!(observed["result"]["document"]["host_scene_id"], scene_id);
        assert_eq!(observed["result"]["document"]["root_id"], "cottage");
        assert_eq!(observed["result"]["revision"], "0");
        let mut edit = json!({"expected_session_token":host_token,"expected_revision":"0",
            "object_id":"marker","name":"New Marker","parent_id":"cottage"});
        assert_eq!(
            call(&mut host, "scene_create", edit.clone())["error"]["code"],
            "stale_session"
        );
        edit["expected_session_token"] = json!(stage_token);
        assert_eq!(call(&mut host, "scene_create", edit)["ok"], true);
        let close =
            json!({"action":"close","expected_session_token":stage_token,"expected_revision":"1"});
        let unsaved = call(&mut host, "scene_prefab", close.clone());
        assert_eq!(unsaved["error"]["code"], "prefab_unsaved");
        assert_eq!(
            unsaved["error"]["message"],
            "The open prefab has changes. Pass disposition save or discard."
        );
        let saved = call(
            &mut host,
            "scene_prefab",
            json!({"action":"save_stage","expected_session_token":stage_token,"expected_revision":"1"}),
        );
        assert_eq!(saved["result"]["changed"], true, "{saved}");
        let closed = call(&mut host, "scene_prefab", close);
        assert_eq!(closed["result"]["document"]["kind"], "scene");
        assert_eq!(closed["result"]["revision"], "1");
        let new_token = host.scene_guard_token("approved-app");
        assert_ne!(new_token, host_token);
        assert_ne!(new_token, stage_token);
        let stale = call(
            &mut host,
            "scene_create",
            json!({"expected_session_token":stage_token,
            "expected_revision":"1","object_id":"marker","name":"Should Never Exist"}),
        );
        assert_eq!(stale["error"]["code"], "stale_session");
        let workspace = host.component.as_ref().unwrap();
        assert!(!workspace.session.is_dirty());
        assert!(!workspace
            .session
            .scene()
            .objects
            .iter()
            .any(|object| object.id == "marker"));
        assert_eq!(
            workspace.session.history_label(true),
            Some(Text::SavePrefabStage.plain())
        );
        assert_eq!(
            workspace.session.history_action(0).unwrap().origin,
            rot_scene::component_scene::HistoryOrigin::Ai
        );
    }
}
