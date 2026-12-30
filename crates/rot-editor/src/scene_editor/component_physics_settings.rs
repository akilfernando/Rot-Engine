//! Shared history and native controls for project collision layers.
use super::super::project_startup::{Observation, ProjectDirectory};
use super::{ComponentWorkspace, RUNTIME_GENERATION};
use crate::{editor_theme, scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::{ProjectFileEdit, ProjectPlayerEdit},
    physics_settings::{LayerAssignment, PhysicsSettings, DEFAULT_LAYER, LAYER_COUNT},
    SceneError,
};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PhysicsProfile {
    pub physics: PhysicsSettings,
}

pub(super) struct LayerRemoval {
    layer: u8,
    before: PhysicsSettings,
    revision: u64,
    count: Option<usize>,
    scan: Option<LayerScan>,
    focus_cancel: bool,
}

struct LayerScan {
    cancelled: Arc<AtomicBool>,
    result: Receiver<Result<(usize, Observation), String>>,
}

impl Drop for LayerScan {
    fn drop(&mut self) {
        self.cancelled.store(true, Relaxed);
    }
}

impl ComponentWorkspace {
    pub(super) fn observed_physics(&self) -> Result<Observation, SceneError> {
        self.startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
            .map_err(SceneError::Invalid)
    }

    pub(super) fn refresh_physics_settings(&mut self) -> Result<(), SceneError> {
        let observed = self.observed_physics()?;
        let physics = observed.physics_settings().map_err(SceneError::Invalid)?;
        let relayer = self.view_reads_layer_change(&physics);
        self.physics_settings = physics;
        if relayer {
            self.refresh_view();
        }
        Ok(())
    }

    /// Whether the Scene view draws otherwise with these settings: 2D
    /// layers in a new order, or lights and camera feeds that leave a
    /// collision layer out while an object's layer may have gone.
    fn view_reads_layer_change(&self, physics: &PhysicsSettings) -> bool {
        physics.sorting_layers() != self.physics_settings.sorting_layers()
            || (*physics != self.physics_settings
                && rot_scene::camera_culling::needs_layers(self.session.scene()))
    }

    pub(super) fn accept_physics_settings(&mut self, physics: PhysicsSettings) {
        self.runtime.observe_physics_settings(
            RUNTIME_GENERATION,
            self.session.revision(),
            self.runtime_asset_revision
                .or_else(|| self.assets.as_ref().map(rot_assets::AssetStore::revision)),
            physics.clone(),
        );
        let relayer = self.view_reads_layer_change(&physics);
        self.physics_settings = physics;
        if relayer {
            self.refresh_view();
        }
    }

    pub(super) fn physics_settings_editable(&self) -> bool {
        !self.runtime.command_draft_pending()
            && !self.ai_transition_pending()
            && !self.authored_edit_pending()
            && !self.play_check_blocked()
    }

    pub(super) fn publish_physics_edit(
        &mut self,
        observed: &Observation,
        before: &PhysicsSettings,
        after: PhysicsSettings,
        label: Text,
    ) -> Result<(), SceneError> {
        if &after == before {
            return Ok(());
        }
        self.record_physics_edit(before, &after, label, None, || {
            observed
                .replace_physics_settings(before, after.clone())
                .map_err(SceneError::Invalid)
        })?;
        self.accept_physics_settings(after);
        Ok(())
    }

    fn record_physics_edit(
        &mut self,
        before: &PhysicsSettings,
        after: &PhysicsSettings,
        label: Text,
        removed: Option<u8>,
        publish: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        let encode = |physics: &PhysicsSettings| {
            serde_json::to_vec(&PhysicsProfile {
                physics: physics.clone(),
            })
            .map(Into::into)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        let history = ProjectPlayerEdit {
            before: encode(before)?,
            after: encode(after)?,
        };
        match removed {
            // Cameras in this scene stop hiding the deleted layer in the
            // same step, so a layer made in its slot later shows.
            Some(layer) => self.session.remove_layer_with_project_file(
                self.session.revision(),
                layer,
                label.plain(),
                ProjectFileEdit::Player(history),
                publish,
            )?,
            None => self.session.edit_project_player(
                self.session.revision(),
                label.plain(),
                history,
                publish,
            )?,
        };
        Ok(())
    }

    fn scan_layer(
        &self,
        ctx: &egui::Context,
        assignment: LayerAssignment,
    ) -> Result<LayerScan, SceneError> {
        let project = self
            .startup_project
            .as_ref()
            .map_err(|error| SceneError::Invalid(error.clone()))?
            .clone();
        let active = self
            .path
            .file_name()
            .and_then(|file| file.to_str())
            .unwrap_or_default()
            .to_owned();
        let count = self
            .session
            .scene()
            .objects
            .iter()
            .filter(|object| object.layer_assignment() == assignment)
            .count();
        let (sender, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let token = cancelled.clone();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("collision-layer-uses".into())
            .spawn(move || {
                let result = project.observe().and_then(|observed| {
                    let count =
                        count + observed.count_layer_uses(&project, &active, assignment, &token)?;
                    Ok((count, observed))
                });
                let _ = sender.send(result);
                ctx.request_repaint();
            })
            .map_err(|failure| SceneError::Invalid(failure.to_string()))?;
        Ok(LayerScan { cancelled, result })
    }

    fn edit_layer_name(
        &mut self,
        ctx: &egui::Context,
        layer: u8,
        name: &str,
    ) -> Result<(), SceneError> {
        let before = self.physics_settings.clone();
        let name = name.trim();
        if name.is_empty() {
            if let Some(assignment) = before.assignment(layer) {
                self.physics_removal = Some(LayerRemoval {
                    layer,
                    before,
                    revision: self.session.revision(),
                    count: None,
                    scan: Some(self.scan_layer(ctx, assignment)?),
                    focus_cancel: true,
                });
            }
            return Ok(());
        }
        let mut after = before.clone();
        after
            .set_layer_name(layer, Some(name.into()))
            .map_err(SceneError::Invalid)?;
        self.publish_physics_edit(
            &self.observed_physics()?,
            &before,
            after,
            Text::PhysicsLayers,
        )
    }

    fn remove_layer(
        &mut self,
        observed: &Observation,
        removal: &LayerRemoval,
    ) -> Result<(), SceneError> {
        let after = observed
            .remove_physics_layer(&removal.before, removal.layer, |after, publish| {
                self.record_physics_edit(
                    &removal.before,
                    after,
                    Text::PhysicsRemoveLayer,
                    Some(removal.layer),
                    || publish().map_err(SceneError::Invalid),
                )
                .map_err(|error| error.to_string())
            })
            .map_err(SceneError::Invalid)?;
        self.accept_physics_settings(after);
        Ok(())
    }

    pub(super) fn show_layer_removal(&mut self, ctx: &egui::Context) {
        let Some(mut removal) = self.physics_removal.take() else {
            return;
        };
        if removal.revision != self.session.revision() || !self.physics_settings_editable() {
            self.physics_error = Some(Text::PhysicsScanChanged.plain().into());
            return;
        }
        if let Some(scan) = &removal.scan {
            match scan.result.try_recv() {
                Ok(Ok((count, observed))) => {
                    removal.scan = None;
                    if count == 0 || removal.count == Some(count) {
                        self.physics_error = self
                            .remove_layer(&observed, &removal)
                            .err()
                            .map(|failure| failure.to_string());
                        return;
                    }
                    removal.count = Some(count);
                    removal.focus_cancel = true;
                }
                Ok(Err(failure)) => {
                    self.physics_error = Some(failure);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    self.physics_error = Some(Text::PhysicsScanFailed.plain().into());
                    return;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        let modal = egui::Modal::new(egui::Id::unique("remove-collision-layer"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.heading(Text::PhysicsRemoveLayer.plain());
                let pending = removal.scan.is_some();
                if pending {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(Text::PhysicsCountingLayers.plain());
                    });
                } else if let Some(count) = removal.count {
                    let name = removal.before.name(removal.layer).unwrap_or_default();
                    let summary = if count == 1 {
                        Text::PhysicsRemoveLayerOne
                    } else {
                        Text::PhysicsRemoveLayerMany
                    };
                    ui.label(
                        summary
                            .plain()
                            .replace("{count}", &count.to_string())
                            .replace("{layer}", name),
                    );
                }
                let mut cancel = false;
                let mut confirm = false;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ok = ui.add_enabled(
                        !pending,
                        egui::Button::new(Text::PhysicsRemoveLayer.plain()),
                    );
                    let button = ui.button(Text::ComponentCancel.plain());
                    if removal.focus_cancel {
                        button.request_focus();
                        removal.focus_cancel = false;
                    }
                    confirm = ok.clicked();
                    cancel = button.clicked();
                });
                (cancel, confirm)
            });
        let (cancel, confirm) = modal.inner;
        if cancel || modal.should_close() {
            return;
        }
        if confirm {
            let assignment = removal
                .before
                .assignment(removal.layer)
                .expect("named layer");
            match self.scan_layer(ctx, assignment) {
                Ok(scan) => removal.scan = Some(scan),
                Err(error) => {
                    self.physics_error = Some(error.to_string());
                    return;
                }
            }
        }
        self.physics_removal = Some(removal);
    }

    pub(super) fn show_multi_object_layer(&mut self, ui: &mut egui::Ui, blocked: bool) -> bool {
        let Some(draft) = self.multi_draft.as_mut() else {
            return false;
        };
        let mut layers = self
            .session
            .scene()
            .objects
            .iter()
            .filter(|object| {
                self.inspector_lock
                    .as_ref()
                    .unwrap_or(&self.selection)
                    .contains(&object.id)
            })
            .map(|object| {
                self.physics_settings
                    .effective_layer(object.layer_assignment())
            });
        let current = layers
            .next()
            .filter(|first| layers.all(|layer| layer == *first));
        let Some(assignment) = ui
            .add_enabled_ui(!blocked, |ui| {
                object_layer(ui, &self.physics_settings, current)
            })
            .inner
        else {
            return false;
        };
        draft.set_layer(assignment);
        component_field::note(ui, Text::PhysicsLayer);
        true
    }

    pub(super) fn show_physics_settings(&mut self, ui: &mut egui::Ui, editable: bool) {
        if let Some(error) = &self.physics_error {
            ui_kit::status_warning(ui, error);
        }
        let (name, pair) = ui
            .add_enabled_ui(editable && self.physics_removal.is_none(), |ui| {
                let mut rename = None;
                ui.heading(Text::PhysicsLayers.plain());
                for layer in 0..LAYER_COUNT as u8 {
                    let label = format!("{} {layer}", Text::PhysicsLayer.plain());
                    ui.push_id(layer, |ui| {
                        ui_kit::property_row_with_label(ui, &label, |ui, label_id| {
                            let current = self.physics_settings.name(layer).unwrap_or_default();
                            if layer == DEFAULT_LAYER {
                                ui.label(current);
                                return;
                            }
                            if let Some(name) = layer_name(ui, current, &label, label_id) {
                                rename = Some((layer, name));
                            }
                        });
                    });
                }
                ui.add_space(ui_kit::tokens::SPACE_S);
                ui.heading(Text::PhysicsCollisionMatrix.plain());
                (rename, collision_matrix(ui, &self.physics_settings))
            })
            .inner;

        if let Some((layer, name)) = name {
            self.physics_error = self
                .edit_layer_name(ui.ctx(), layer, &name)
                .err()
                .map(|failure| failure.to_string());
        } else if let Some((first, second, collides)) = pair {
            let result = (|| {
                let before = self.physics_settings.clone();
                let mut after = before.clone();
                after
                    .set_collision(first, second, collides)
                    .map_err(SceneError::Invalid)?;
                self.publish_physics_edit(
                    &self.observed_physics()?,
                    &before,
                    after,
                    Text::PhysicsCollisionMatrix,
                )
            })();
            self.physics_error = result.err().map(|failure| failure.to_string());
        }
    }
}

fn layer_name(ui: &mut egui::Ui, current: &str, label: &str, label_id: egui::Id) -> Option<String> {
    let mut name = current.to_owned();
    let mut width = ui.available_width();
    if !current.is_empty() {
        width = (width - ui_kit::tokens::MIN_HIT - ui.spacing().item_spacing.x).max(0.0);
    }
    let id = ui.make_persistent_id("layer-name");
    component_field::text_with_id(ui, id, &mut name, |edit| edit.desired_width(width))
        .labelled_by(label_id)
        .on_hover_text(label);
    if !current.is_empty() {
        let remove = Text::PhysicsRemoveNamedLayer
            .plain()
            .replace("{layer}", current);
        if ui_kit::icon_button(ui, "×", &remove, None, false).clicked() {
            name.clear();
        }
    }
    (name != current).then_some(name)
}

fn collision_matrix(ui: &mut egui::Ui, settings: &PhysicsSettings) -> Option<(u8, u8, bool)> {
    use ui_kit::tokens::{CONTROL_HEIGHT, SPACE_L, SPACE_S, SPACE_XL};
    let named: Vec<_> = (0..LAYER_COUNT as u8)
        .filter_map(|layer| settings.name(layer).map(|name| (layer, name)))
        .collect();
    let mut change = None;
    let column_width = 4.0 * SPACE_L;
    let label_width = 4.0 * SPACE_XL;
    egui::ScrollArea::horizontal()
        .id_salt("collision-matrix")
        .show(ui, |ui| {
            egui::Grid::new("layer-pairs")
                .spacing(egui::vec2(SPACE_S, 0.0))
                .show(ui, |ui| {
                    ui.allocate_space(egui::vec2(label_width, CONTROL_HEIGHT));
                    for (_, name) in &named {
                        ui.add_sized(
                            [column_width, CONTROL_HEIGHT],
                            egui::Label::new(*name).truncate(),
                        )
                        .on_hover_text(*name);
                    }
                    ui.end_row();
                    for (row, &(first, first_name)) in named.iter().enumerate() {
                        ui.add_sized(
                            [label_width, CONTROL_HEIGHT],
                            egui::Label::new(first_name).truncate(),
                        )
                        .on_hover_text(first_name);
                        for &(second, second_name) in &named[..=row] {
                            let label = Text::PhysicsCollisionPair
                                .plain()
                                .replace("{first}", first_name)
                                .replace("{second}", second_name);
                            let mut checked = settings.collides(first, second);
                            ui.push_id((first, second), |ui| {
                                let response = ui.add_sized(
                                    [column_width, CONTROL_HEIGHT],
                                    egui::Checkbox::without_text(&mut checked),
                                );
                                response.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::CheckBox,
                                        response.enabled(),
                                        checked,
                                        &label,
                                    )
                                });
                                if response.gained_focus() {
                                    response.scroll_to_me(None);
                                }
                                if response.changed() {
                                    change = Some((first, second, checked));
                                }
                                response.on_hover_text(&label);
                            });
                        }
                        ui.end_row();
                    }
                });
        });
    change
}

pub(super) fn object_layer(
    ui: &mut egui::Ui,
    settings: &PhysicsSettings,
    current: Option<u8>,
) -> Option<LayerAssignment> {
    let mut layer = current;
    ui_kit::property_row_with_label(ui, Text::PhysicsLayer.plain(), |ui, label_id| {
        egui::ComboBox::from_id_salt("object-layer")
            .width(ui.available_width())
            .selected_text(
                current
                    .and_then(|layer| settings.name(layer))
                    .unwrap_or(Text::ComponentMixed.plain()),
            )
            .show_ui(ui, |ui| {
                for slot in 0..LAYER_COUNT as u8 {
                    if let Some(name) = settings.name(slot) {
                        ui.selectable_value(&mut layer, Some(slot), name);
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(Text::PhysicsLayerTip.plain());
    });
    if layer == current {
        return None;
    }
    settings.assignment(layer?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession, PrefabSource};
    use std::{fs, io::Write, time::Duration};

    fn scene() -> ComponentScene {
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap()
    }

    #[test]
    fn deleting_a_layer_clears_it_from_cameras_and_lights_in_the_same_undo_step() {
        use rot_scene::component_scene::{CameraView, Component, ComponentInstance};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut authored = scene();
        authored.objects[0].components.push(ComponentInstance {
            id: "minimap-camera".into(),
            enabled: true,
            kind: Component::Camera {
                view: CameraView::transform_perspective(60.0),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 1 << 31 | 1,
            },
        });
        let light = rot_scene::Light::point(None);
        authored.objects[1].components.push(ComponentInstance {
            id: "rim".into(),
            enabled: true,
            kind: Component::Light {
                color: light.color,
                intensity: light.intensity,
                kind: light.kind,
                affects_layers: !(1 << 31 | 1),
                cookie: None,
                light_shafts: false,
            },
        });
        authored.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let hidden = |editor: &ComponentWorkspace| {
            editor.session.scene().objects[0]
                .components
                .iter()
                .find_map(|component| match component.kind {
                    Component::Camera { hidden_layers, .. } => Some(hidden_layers),
                    _ => None,
                })
                .unwrap()
        };
        let affected = |editor: &ComponentWorkspace| {
            editor.session.scene().objects[1]
                .components
                .iter()
                .find_map(|component| match component.kind {
                    Component::Light { affects_layers, .. } if component.id == "rim" => {
                        Some(affects_layers)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let ctx = egui::Context::default();
        editor.edit_layer_name(&ctx, 31, "Weapon").unwrap();
        assert!(editor.save());
        let observed = editor.observed_physics().unwrap();
        let removal = LayerRemoval {
            layer: 31,
            before: editor.physics_settings.clone(),
            revision: editor.session.revision(),
            count: Some(0),
            scan: None,
            focus_cancel: false,
        };
        editor.remove_layer(&observed, &removal).unwrap();
        assert_eq!(editor.physics_settings.name(31), None);
        assert_eq!(hidden(&editor), 1, "the deleted layer's bit is cleared");
        assert_eq!(affected(&editor), !1, "the light reaches that slot again");
        assert!(editor.session.is_dirty(), "the scene changed with it");
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::PhysicsRemoveLayer.plain())
        );
        // One step brings back the layer and the camera's bit together.
        assert!(editor.history_step(editor.session.revision(), true).is_ok());
        assert_eq!(editor.physics_settings.name(31), Some("Weapon"));
        assert_eq!(hidden(&editor), 1 << 31 | 1);
        assert_eq!(affected(&editor), !(1 << 31 | 1));
        assert!(!editor.session.is_dirty());
    }

    #[test]
    fn deleting_a_layer_a_light_still_reaches_redraws_its_objects_as_default() {
        use rot_scene::component_scene::{Component, ComponentInstance};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut authored = scene();
        let light = rot_scene::Light::point(None);
        authored.objects[1].components.push(ComponentInstance {
            id: "rim".into(),
            enabled: true,
            kind: Component::Light {
                color: light.color,
                intensity: light.intensity,
                kind: light.kind,
                // Every layer but Default.
                affects_layers: !1,
                cookie: None,
                light_shafts: false,
            },
        });
        authored.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        editor.edit_layer_name(&ctx, 31, "Hero").unwrap();
        let mut hero = editor.session.scene().objects[0].clone();
        hero.set_layer_assignment(editor.physics_settings.assignment(31).unwrap());
        let id = hero.id.clone();
        editor
            .session
            .put_object(editor.session.revision(), hero)
            .unwrap();
        editor.refresh_view();
        let layer = |editor: &ComponentWorkspace| {
            let preview = editor.preview.as_ref().unwrap();
            preview
                .object_layers()
                .expect("a light leaves Default out")
                .layer_of(&id)
        };
        assert_eq!(layer(&editor), 31);

        // The light reaches layer 31 already, so only the project changes.
        let observed = editor.observed_physics().unwrap();
        let removal = LayerRemoval {
            layer: 31,
            before: editor.physics_settings.clone(),
            revision: editor.session.revision(),
            count: Some(1),
            scan: None,
            focus_cancel: false,
        };
        let before = editor.session.scene().clone();
        editor.remove_layer(&observed, &removal).unwrap();
        assert_eq!(editor.session.scene(), &before);
        assert_eq!(layer(&editor), 0, "the light stops reaching it at once");
        assert!(editor.history_step(editor.session.revision(), true).is_ok());
        assert_eq!(layer(&editor), 31, "and Undo lights it again");
    }

    #[test]
    fn undo_history_stops_at_a_project_conflict_after_accepting_a_scene_step() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let initial = scene();
        initial.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let project = editor.startup_project.as_ref().unwrap().clone();
        let settings_path = folder.path().join(".rot-project.json");

        let edit_object = |editor: &mut ComponentWorkspace, name: &str| {
            let mut object = editor.session.scene().objects[0].clone();
            object.name = name.into();
            editor
                .session
                .put_object(editor.session.revision(), object)
                .unwrap();
        };
        edit_object(&mut editor, "Earlier");
        editor
            .edit_layer_name(&egui::Context::default(), 31, "Ground")
            .unwrap();
        edit_object(&mut editor, "Later");

        let before = project.observe().unwrap().physics_settings().unwrap();
        let mut external = before.clone();
        external
            .set_layer_name(31, Some("External".into()))
            .unwrap();
        project
            .observe()
            .unwrap()
            .replace_physics_settings(&before, external)
            .unwrap();
        let external_bytes = fs::read(&settings_path).unwrap();

        editor.navigate_history(0);
        assert_eq!(editor.session.history_position(), (2, 3));
        assert_eq!(editor.session.revision(), 4);
        assert_eq!(editor.session.scene().objects[0].name, "Earlier");
        assert_eq!(editor.physics_settings, before);
        assert_eq!(fs::read(settings_path).unwrap(), external_bytes);
        let Err(super::super::HistoryStepError::Scene(blocked)) = editor.history_step(4, true)
        else {
            panic!("the project file still conflicts at the same cursor");
        };
        assert_eq!(editor.error.as_deref(), Some(blocked.to_string().as_str()));
        assert_eq!(editor.session.history_position(), (2, 3));
        assert_eq!(
            editor.session.history_action(2).unwrap().creation_revision,
            3
        );
    }

    #[test]
    fn physics_authoring_undo_redo_keeps_scene_clean_and_rejects_external_profile_changes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        scene().save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let project = editor.startup_project.as_ref().unwrap().clone();
        let saved = || project.observe().unwrap().physics_settings().unwrap();

        editor
            .edit_layer_name(&egui::Context::default(), 31, "Ground")
            .unwrap();
        assert_eq!(editor.session.revision(), 1);
        assert!(!editor.session.is_dirty());
        let named = saved();
        assert_eq!(named.name(31), Some("Ground"));
        assert_eq!(editor.physics_settings, named);

        let mut after = named.clone();
        after.set_collision(0, 31, false).unwrap();
        editor
            .publish_physics_edit(
                &editor.observed_physics().unwrap(),
                &named,
                after.clone(),
                Text::PhysicsCollisionMatrix,
            )
            .unwrap();
        assert_eq!(saved(), after);
        assert!(!editor.session.is_dirty());
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::PhysicsCollisionMatrix.plain())
        );

        assert!(editor.history_step(2, true).is_ok());
        assert_eq!(saved(), named);
        assert_eq!(editor.physics_settings, named);
        assert!(editor.history_step(3, false).is_ok());
        assert_eq!(saved(), after);

        let mut external = after.clone();
        external
            .set_layer_name(31, Some("External".into()))
            .unwrap();
        project
            .observe()
            .unwrap()
            .replace_physics_settings(&after, external.clone())
            .unwrap();
        assert!(editor.history_step(4, true).is_err());
        assert_eq!(editor.session.revision(), 4);
        assert_eq!(saved(), external);
        assert_eq!(editor.physics_settings, after);
        assert!(!editor.session.is_dirty());
    }

    #[test]
    fn collision_layer_undo_branch_preserves_saved_scene_and_prefab_fallback() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        scene().save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let remove = |editor: &mut ComponentWorkspace| {
            let observed = editor.observed_physics().unwrap();
            let removal = LayerRemoval {
                layer: 31,
                before: editor.physics_settings.clone(),
                revision: editor.session.revision(),
                count: Some(0),
                scan: None,
                focus_cancel: false,
            };
            editor.remove_layer(&observed, &removal).unwrap();
        };

        editor.edit_layer_name(&ctx, 31, "A").unwrap();
        let a = editor.physics_settings.assignment(31).unwrap();
        remove(&mut editor);
        editor.edit_layer_name(&ctx, 31, "B").unwrap();
        let b = editor.physics_settings.assignment(31).unwrap();
        assert_ne!(a, b);

        let mut saved = scene();
        saved.objects[0].set_layer_assignment(b);
        let saved_path = folder.path().join("future.scene.json");
        saved.save_new(&saved_path).unwrap();
        let prefab_path = folder.path().join("future.prefab.json");
        PrefabSource::from_selection(&saved, &saved.objects[0].id)
            .unwrap()
            .save_new(&prefab_path)
            .unwrap();

        // A descriptor from before the high-water field can still reserve B
        // from its visible profile when history rolls back.
        let settings_path = folder.path().join(".rot-project.json");
        let mut descriptor: serde_json::Value =
            serde_json::from_slice(&fs::read(&settings_path).unwrap()).unwrap();
        descriptor
            .as_object_mut()
            .unwrap()
            .remove("physics_generation_high_water");
        fs::write(&settings_path, serde_json::to_vec(&descriptor).unwrap()).unwrap();

        assert!(editor.history_step(editor.session.revision(), true).is_ok());
        assert!(editor.history_step(editor.session.revision(), true).is_ok());
        assert_eq!(editor.physics_settings.assignment(31), Some(a));
        // Unrelated startup settings reset and reopening must keep B's reservation.
        editor.observed_physics().unwrap().reset().unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        remove(&mut editor);
        editor.edit_layer_name(&ctx, 31, "C").unwrap();
        let reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let c = reopened.physics_settings.assignment(31).unwrap();
        assert!(c.layer_generation > b.layer_generation);
        assert_eq!(reopened.physics_settings.effective_layer(c), 31);

        let saved = ComponentSession::open(&saved_path).unwrap();
        let prefab = PrefabSource::open(&prefab_path).unwrap();
        for object in [&saved.scene().objects[0], &prefab.scene().objects[0]] {
            assert_eq!(object.layer_assignment(), b);
            assert_eq!(
                reopened
                    .physics_settings
                    .effective_layer(object.layer_assignment()),
                0
            );
        }
    }

    #[test]
    fn removal_counts_unsaved_scene_extra_build_scene_and_prefab_without_writing_sources() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut authored = scene();
        let mut settings = PhysicsSettings::default();
        settings.set_layer_name(31, Some("Former".into())).unwrap();
        let outdated = settings.assignment(31).unwrap();
        settings.set_layer_name(31, None).unwrap();
        settings.set_layer_name(31, Some("Ground".into())).unwrap();
        let assignment = settings.assignment(31).unwrap();

        authored.objects[0].set_layer_assignment(assignment);
        authored.objects[1].set_layer_assignment(assignment);
        authored.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        // Saved uses two, current unsaved scene only one.
        let mut object = authored.objects[1].clone();
        object.set_layer_assignment(outdated);
        editor.session.put_object(0, object).unwrap();

        let mut other = authored.clone();
        other.id = "other-scene".into();
        other.objects[1].set_layer_assignment(outdated);
        other.save_new(folder.path().join("extra.json")).unwrap();
        let project = editor.startup_project.as_ref().unwrap();
        project
            .edit_build_scenes(vec![("extra.json".into(), other.id.clone())])
            .unwrap();
        // Also include a conventional scene name and an old version without layer fields.
        other
            .save_new(folder.path().join("conventional.scene.json"))
            .unwrap();
        let legacy_path = folder.path().join("legacy.scene.json");
        let mut legacy = fs::File::create(&legacy_path).unwrap();
        legacy
            .write_all(br#"{"format":"rot-scene","format_version":1}"#)
            .unwrap();
        drop(legacy);

        let assets = folder.path().join("Assets");
        fs::create_dir_all(&assets).unwrap();
        let prefab = PrefabSource::from_selection(&other, &other.objects[0].id).unwrap();
        let prefab_path = assets.join("Floor.prefab");
        fs::write(&prefab_path, prefab.bytes().unwrap()).unwrap();

        let ctx = egui::Context::default();
        let scan = editor.scan_layer(&ctx, assignment).unwrap();
        let (count, _) = scan
            .result
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        assert_eq!(count, 4);
        assert_eq!(fs::read_dir(assets).unwrap().count(), 1);
        assert_eq!(
            fs::read(legacy_path).unwrap(),
            br#"{"format":"rot-scene","format_version":1}"#
        );
        assert_eq!(
            ComponentSession::open(path).unwrap().scene().objects[1].layer_assignment(),
            assignment
        );
    }

    #[test]
    fn clearing_a_layer_name_commits_when_tab_leaves_the_field() {
        let ctx = egui::Context::default();
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |focus, events| {
            let mut edit = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui_kit::property_row_with_label(ui, "Layer 4", |ui, label_id| {
                        if focus {
                            let id = ui.make_persistent_id("layer-name");
                            ui.memory_mut(|memory| memory.request_focus(id));
                        }
                        edit = layer_name(ui, "Pickup", "Layer 4", label_id);
                    });
                    ui.button("Next").on_hover_text("Next");
                },
            );
            output.textures_delta.clear();
            edit
        };
        assert_eq!(frame(true, vec![]), None);
        assert_eq!(frame(false, vec![key(egui::Key::End)]), None);
        for _ in "Pickup".chars() {
            assert_eq!(frame(false, vec![key(egui::Key::Backspace)]), None);
        }
        assert_eq!(frame(false, vec![key(egui::Key::Tab)]), Some(String::new()));
    }

    #[test]
    fn collision_matrix_tab_and_space_select_the_next_pair() {
        let ctx = egui::Context::default();
        let mut settings = PhysicsSettings::default();
        settings.set_layer_name(3, Some("Ground".into())).unwrap();
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |events| {
            let mut changed = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    changed = collision_matrix(ui, &settings);
                },
            );
            output.textures_delta.clear();
            changed
        };
        assert_eq!(frame(vec![]), None);
        assert_eq!(frame(vec![key(egui::Key::Tab)]), None);
        assert_eq!(frame(vec![key(egui::Key::Space)]), Some((0, 0, false)));
        assert_eq!(frame(vec![key(egui::Key::Tab)]), None);
        assert_eq!(frame(vec![key(egui::Key::Space)]), Some((3, 0, false)));
    }
}
