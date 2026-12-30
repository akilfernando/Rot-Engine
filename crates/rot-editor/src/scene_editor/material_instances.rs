//! Material instances in the editor: resolving the project's material files,
//! refreshing the instances an edit reaches, and the material editor rows
//! of an instance, each inherited from its parent or overridden.
use super::{
    material_parameters, material_surface_layers, material_switches, project_directory,
    publish_material_history, texture_choice_field, textures, validate_texture, ComponentWorkspace,
    Draft, TEXTURE_SLOTS,
};
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{AssetStatus, MaterialFile, ProjectFileIssue};
use rot_scene::component_scene::ProjectMaterialEdit;
use rot_scene::{
    MaterialInstance, MaterialLibrary, MaterialOverrides, MaterialResponse, OpaqueMaterial,
    OverrideField, SceneError,
};
use std::collections::BTreeMap;
use std::sync::Arc;

#[cfg(all(unix, test))]
#[path = "material_instances_tests.rs"]
mod tests;

/// The material editor's state for an instance file.
#[derive(Clone)]
pub(in crate::scene_editor) struct InstanceDraft {
    pub(super) parent: String,
    pub(super) parent_name: String,
    /// The parent, resolved: what an inherited row shows.
    pub(super) parent_value: OpaqueMaterial,
    pub(super) overrides: MaterialOverrides,
    /// The parameters the parent's shader declares.
    pub(super) declared: Vec<rot_render::ShaderParameter>,
    pub(super) switches: Vec<rot_render::ShaderSwitch>,
    /// Why the instance does not resolve: its parent is missing or broken.
    pub(super) broken: Option<String>,
    /// Material files it may take as its parent: ID and name.
    pub(super) parent_choices: Vec<(String, String)>,
}

/// What the instance rows asked for besides edits.
#[derive(Default)]
pub(super) struct RowsAction {
    pub(super) open_parent: bool,
    pub(super) parent: Option<String>,
}

impl InstanceDraft {
    /// The instance's values: the parent with the overrides written over it.
    pub(super) fn resolve(&self, name: Option<String>) -> OpaqueMaterial {
        let mut value = self.parent_value.clone();
        value.name = name;
        self.overrides.apply(&mut value);
        value
    }
}

fn declared_parameters(
    parent: &OpaqueMaterial,
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) -> Vec<rot_render::ShaderParameter> {
    rot_render::resolve_material_shader(parent, shared)
        .and_then(|source| rot_render::surface_shader_parameters(&source).ok())
        .unwrap_or_default()
}

fn declared_switches(
    parent: &OpaqueMaterial,
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) -> Vec<rot_render::ShaderSwitch> {
    rot_render::resolve_material_shader(parent, shared)
        .and_then(|source| rot_render::surface_shader_switches(&source).ok())
        .unwrap_or_default()
}

fn material_library(files: &BTreeMap<String, MaterialFile>) -> MaterialLibrary {
    let mut library = MaterialLibrary::default();
    for (id, file) in files {
        library.insert(id, &file.source, &file.bytes, Some(&file.hash));
    }
    library
}

impl ComponentWorkspace {
    /// Resolve every accepted material file. Returns the files that do not
    /// resolve, with the reason; they have no resolved entry.
    pub(in crate::scene_editor) fn rebuild_material_resolved(&mut self) -> Vec<(String, String)> {
        let mut failures = Vec::new();
        self.open_scenes.linked_files_changed = true;
        self.material_resolved = material_library(&self.material_files)
            .resolve_all()
            .into_iter()
            .filter_map(|(id, result)| match result {
                Ok(resolved) => Some((id, resolved)),
                Err(error) => {
                    let reason = match error {
                        SceneError::Invalid(reason) => reason,
                        other => other.to_string(),
                    };
                    failures.push((id, reason));
                    None
                }
            })
            .collect();
        failures
    }

    /// Resolve the accepted files again and move each instance that no
    /// longer resolves to the broken files, with the reason.
    pub(in crate::scene_editor) fn settle_broken_materials(&mut self) {
        for (id, reason) in self.rebuild_material_resolved() {
            if let Some(file) = self.material_files.remove(&id) {
                self.broken_material_files.insert(id, (file, reason));
            }
        }
    }

    /// The issues that mark broken instances in Assets.
    pub(in crate::scene_editor) fn broken_material_issues(&self) -> Vec<ProjectFileIssue> {
        self.broken_material_files
            .iter()
            .map(|(id, (file, reason))| ProjectFileIssue {
                asset_id: Some(id.clone()),
                texture_role: None,
                sound_settings: None,
                path: file.source.clone(),
                status: AssetStatus::Invalid,
                message: reason.clone(),
            })
            .collect()
    }

    /// Record that the scene's copies of these materials match their files.
    pub(in crate::scene_editor) fn mark_materials_applied<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a String>,
    ) {
        for id in ids {
            if let Some(resolved) = self.material_resolved.get(id) {
                if self.session.scene().materials.contains_key(id) {
                    self.applied_material_hashes
                        .insert(id.clone(), resolved.hash.clone());
                }
            }
        }
    }

    /// The display name of a material file: its own name, else its file name.
    pub(in crate::scene_editor) fn material_file_name(&self, id: &str) -> Option<String> {
        let file = self.material_files.get(id)?;
        Some(
            self.material_resolved
                .get(id)
                .and_then(|resolved| resolved.material.name.clone())
                .unwrap_or_else(|| {
                    crate::scene_editor::component_inspector::material_asset_display_name(file)
                }),
        )
    }

    /// The material file selected in Assets: its ID, source and name.
    pub(in crate::scene_editor) fn selected_material_file(
        &self,
    ) -> Option<(String, String, String)> {
        let id = self.asset_browser.single()?;
        let file = self.material_files.get(id)?;
        Some((
            id.to_owned(),
            file.source.clone(),
            self.material_file_name(id)?,
        ))
    }

    pub(super) fn instance_draft(&self, id: &str) -> Option<InstanceDraft> {
        if let Some((file, reason)) = self.broken_material_files.get(id) {
            let document = rot_scene::MaterialDocument::read_json(&file.bytes).ok()?;
            let instance = document.instance()?;
            return Some(InstanceDraft {
                parent: instance.parent.clone(),
                parent_name: instance.parent.clone(),
                parent_value: self.broken_instance_value(id),
                overrides: instance.overrides.clone(),
                declared: Vec::new(),
                switches: Vec::new(),
                broken: Some(reason.clone()),
                parent_choices: self.instance_parent_choices(id),
            });
        }
        let origin = self.material_resolved.get(id)?.instance.as_ref()?;
        Some(InstanceDraft {
            parent: origin.parent.clone(),
            parent_name: self
                .material_file_name(&origin.parent)
                .unwrap_or_else(|| origin.parent.clone()),
            parent_value: origin.parent_material.clone(),
            overrides: origin.overrides.clone(),
            declared: declared_parameters(
                &origin.parent_material,
                self.shader_values.shown().as_deref(),
            ),
            switches: declared_switches(
                &origin.parent_material,
                self.shader_values.shown().as_deref(),
            ),
            broken: None,
            parent_choices: self.instance_parent_choices(id),
        })
    }

    /// What a broken instance shows until it has a parent again: the open
    /// scene's last copy of it, else a plain material.
    fn broken_instance_value(&self, id: &str) -> OpaqueMaterial {
        self.session
            .scene()
            .materials
            .get(id)
            .cloned()
            .unwrap_or_else(|| OpaqueMaterial {
                response: MaterialResponse::dielectric(),
                ..Default::default()
            })
    }

    /// Files an instance may inherit from: every material that resolves,
    /// except itself and the instances that inherit from it.
    fn instance_parent_choices(&self, id: &str) -> Vec<(String, String)> {
        let dependents = rot_scene::material_dependents(&self.material_resolved, id);
        let mut choices: Vec<(String, String)> = self
            .material_resolved
            .keys()
            .filter(|candidate| *candidate != id && !dependents.contains(*candidate))
            .map(|candidate| {
                let name = self
                    .material_file_name(candidate)
                    .unwrap_or_else(|| candidate.clone());
                (candidate.clone(), name)
            })
            .collect();
        choices.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        choices
    }

    /// Point an open instance draft at another parent: its inherited rows
    /// show that parent's values from now on.
    pub(super) fn choose_instance_parent(&self, draft: &mut Draft, parent: &str) {
        let Some(resolved) = self.material_resolved.get(parent) else {
            return;
        };
        let Some(instance) = draft.instance.as_mut() else {
            return;
        };
        instance.parent = parent.to_owned();
        instance.parent_name = self
            .material_file_name(parent)
            .unwrap_or_else(|| parent.to_owned());
        instance.parent_value = resolved.material.clone();
        instance.declared =
            declared_parameters(&resolved.material, self.shader_values.shown().as_deref());
        instance.switches =
            declared_switches(&resolved.material, self.shader_values.shown().as_deref());
        instance.broken = None;
        draft.value = instance.resolve(draft.value.name.clone());
    }

    /// The instances in the open scene that read `asset`, resolved as they
    /// will be once `asset` holds `bytes`.
    fn refreshed_dependents(
        &self,
        asset: &str,
        bytes: &Arc<[u8]>,
    ) -> BTreeMap<String, OpaqueMaterial> {
        let mut library = material_library(&self.material_files);
        let source = self
            .material_files
            .get(asset)
            .map_or(asset, |file| file.source.as_str());
        library.insert(asset, source, bytes, None);
        let scene = self.session.scene();
        library
            .resolve_all()
            .into_iter()
            .filter(|(id, _)| id != asset && scene.materials.contains_key(id))
            .filter_map(|(id, result)| {
                let resolved = result.ok()?;
                resolved
                    .inherits_from(asset)
                    .then_some((id, resolved.material))
            })
            .collect()
    }

    /// Write a material file, its scene copy and the scene copies of the
    /// instances that inherit from it as one Undo step.
    pub(super) fn publish_material_file(
        &mut self,
        revision: u64,
        file: &MaterialFile,
        after: Arc<[u8]>,
        value: OpaqueMaterial,
    ) -> Result<u64, SceneError> {
        let edit = ProjectMaterialEdit {
            asset: file.id.clone(),
            path: file.source.clone(),
            before: file.bytes.clone(),
            after,
        };
        let dependents = self.refreshed_dependents(&edit.asset, &edit.after);
        let root = project_directory(&self.path);
        let written =
            self.session
                .set_project_material(revision, value, dependents, edit.clone(), || {
                    publish_material_history(root, &edit)
                })?;
        self.accept_material_history(edit);
        Ok(written)
    }

    /// Save an instance's name and overrides to its file.
    pub(in crate::scene_editor) fn commit_material_instance(
        &mut self,
        revision: u64,
        id: &str,
        parent: &str,
        name: Option<String>,
        overrides: MaterialOverrides,
    ) -> Result<u64, SceneError> {
        self.ensure_material_prefabs();
        if self.material_usage.prefab_materials.contains(id) {
            return Err(SceneError::Invalid(
                Text::ComponentPrefabMaterialSource.plain().into(),
            ));
        }
        // A broken instance is saved the same way once it has a parent.
        let (file, previous) = match self.material_resolved.get(id) {
            Some(resolved) => {
                if resolved.instance.is_none() {
                    return Err(SceneError::Invalid(format!(
                        "Material {id} is not a material instance."
                    )));
                }
                let file =
                    self.material_files.get(id).cloned().ok_or_else(|| {
                        SceneError::Invalid(format!("Material {id} does not exist."))
                    })?;
                (file, resolved.material.clone())
            }
            None => {
                let file = self
                    .broken_material_files
                    .get(id)
                    .map(|(file, _)| file.clone())
                    .ok_or_else(|| SceneError::Invalid(Text::MaterialInvalid.plain().into()))?;
                (file, self.broken_instance_value(id))
            }
        };
        let instance = MaterialInstance::new(name, parent, overrides)?;
        let after: Arc<[u8]> = instance.write_json()?.into();
        if file.bytes == after {
            return Ok(revision);
        }
        // Resolving it as written refuses a missing parent, a cycle and a
        // chain past the depth limit, naming the chain.
        let mut library = material_library(&self.material_files);
        library.insert(id, &file.source, &after, None);
        let value = library.resolve(id)?.material;
        self.validate_new_textures(id, &previous, &value)?;
        let next = self.publish_material_file(revision, &file, after, value)?;
        if next != revision {
            self.refresh();
        }
        Ok(next)
    }

    /// A texture an edit introduces must be ready, and the meshes that use
    /// the material need UVs.
    fn validate_new_textures(
        &mut self,
        id: &str,
        previous: &OpaqueMaterial,
        value: &OpaqueMaterial,
    ) -> Result<(), SceneError> {
        let mut introduced = false;
        for ((texture, role), old) in textures(value)
            .into_iter()
            .zip(textures(previous).map(Some))
            .take(TEXTURE_SLOTS)
        {
            if let Some(texture) = texture.filter(|_| Some((texture, role)) != old) {
                validate_texture(self.assets.as_ref(), texture, role)?;
                introduced = true;
            }
        }
        if !introduced {
            return Ok(());
        }
        self.ensure_material_usage();
        let scene = self.session.scene();
        for &index in self.material_usage.users(id) {
            let object = &scene.objects[index];
            for mesh in &object.components {
                if let Some((geometry, Some(bound), _)) = mesh.kind.render_geometry() {
                    if bound == id {
                        self.validate_user(object, geometry)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// One instance row: its control, dimmed with the parent's value while
/// inherited, and Override or Revert beside it. Returns a toggle.
fn row(
    ui: &mut egui::Ui,
    label: &str,
    overridden: bool,
    parent_name: &str,
    control: &mut dyn FnMut(&mut egui::Ui, egui::Id),
) -> Option<bool> {
    let mut toggled = None;
    ui_kit::property_row_with_label(ui, label, |ui, label| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if overridden {
                if ui_kit::button(ui, Text::MaterialRevertOverride.plain())
                    .on_hover_text(Text::MaterialOverriddenHint.plain())
                    .clicked()
                {
                    toggled = Some(false);
                }
            } else if ui_kit::button(ui, Text::MaterialOverride.plain()).clicked() {
                toggled = Some(true);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let inherited = Text::MaterialInherited
                    .plain()
                    .replace("{parent}", parent_name);
                ui.add_enabled_ui(overridden, |ui| control(ui, label))
                    .response
                    .on_disabled_hover_text(inherited);
            });
        });
    });
    toggled
}

fn number_control(
    text: Text,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    value: &mut f32,
) -> impl FnMut(&mut egui::Ui, egui::Id) + '_ {
    move |ui, label| {
        component_field::number(ui, value, text, speed, range.clone()).labelled_by(label);
    }
}

fn color_control(text: Text, value: &mut [f32; 3]) -> impl FnMut(&mut egui::Ui, egui::Id) + '_ {
    move |ui, label| {
        // The picker's colour conversion can move a value it only draws, so
        // keep the stored value unless the person changed it.
        let mut shown = *value;
        if ui
            .color_edit_button_rgb(&mut shown)
            .labelled_by(label)
            .changed()
        {
            *value = shown;
            component_field::note(ui, text);
        }
    }
}

fn pair_control(text: Text, values: &mut [f32; 2]) -> impl FnMut(&mut egui::Ui, egui::Id) + '_ {
    move |ui, label| {
        for (axis, value) in ["X", "Y"].into_iter().zip(values.iter_mut()) {
            ui.label(axis);
            let name = format!("{} {axis}", text.plain());
            component_field::number(ui, value, text, 0.01, f32::MIN..=f32::MAX)
                .labelled_by(label)
                .on_hover_text(name);
        }
    }
}

/// The rows of an instance in the material editor. Edits change the draft's
/// value and overrides; returns whether Open Parent was chosen.
pub(super) fn rows(ui: &mut egui::Ui, draft: &mut Draft) -> RowsAction {
    let mut action = RowsAction::default();
    let Some(instance) = draft.instance.as_mut() else {
        return action;
    };
    let mut open_parent = false;
    ui_kit::property_row_with_label(ui, Text::MaterialParent.plain(), |ui, label| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            open_parent |= ui
                .add_enabled(
                    instance.broken.is_none(),
                    egui::Button::new(Text::MaterialOpenParent.plain()),
                )
                .clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let shown = if instance.broken.is_some() {
                    Text::MaterialParentMissing
                        .plain()
                        .replace("{parent}", &instance.parent)
                } else {
                    instance.parent_name.clone()
                };
                egui::ComboBox::from_id_salt("material_instance_parent")
                    // The width leaves room for the arrow beside the text.
                    .width(
                        (ui.available_width()
                            - ui.spacing().icon_width
                            - 2.0 * ui.spacing().item_spacing.x)
                            .max(ui.spacing().interact_size.x),
                    )
                    .selected_text(shown)
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .show_ui(ui, |ui| {
                        for (id, name) in &instance.parent_choices {
                            if ui.selectable_label(*id == instance.parent, name).clicked()
                                && *id != instance.parent
                            {
                                action.parent = Some(id.clone());
                            }
                        }
                    })
                    .response
                    .labelled_by(label)
                    .on_hover_text(&instance.parent);
            });
        });
    });
    action.open_parent = open_parent;
    if let Some(reason) = &instance.broken {
        // Nothing to inherit until it has a parent again.
        ui.colored_label(crate::editor_theme::colors(ui).error, reason);
        ui.label(Text::MaterialChooseParent.plain());
        return action;
    }
    let before = draft.value.clone();
    let mut value = draft.value.clone();
    let set = instance.overrides.clone();
    let parent = instance.parent_name.clone();
    let mut toggles: Vec<(OverrideField, bool)> = Vec::new();
    let mut field = |ui: &mut egui::Ui,
                     text: Text,
                     field: OverrideField,
                     control: &mut dyn FnMut(&mut egui::Ui, egui::Id)| {
        if let Some(on) = row(ui, text.plain(), set.is_set(field), &parent, control) {
            toggles.push((field, on));
        }
    };
    field(
        ui,
        Text::ComponentTint,
        OverrideField::Tint,
        &mut color_control(Text::ComponentTint, &mut value.tint),
    );
    if value.alpha_mode != rot_scene::AlphaMode::Opaque {
        field(
            ui,
            Text::Opacity,
            OverrideField::Opacity,
            &mut number_control(Text::Opacity, 0.01, 0.0..=1.0, &mut value.opacity),
        );
    }
    field(
        ui,
        Text::TextureTiling,
        OverrideField::UvTiling,
        &mut pair_control(Text::TextureTiling, &mut value.uv_tiling),
    );
    field(
        ui,
        Text::TextureOffset,
        OverrideField::UvOffset,
        &mut pair_control(Text::TextureOffset, &mut value.uv_offset),
    );
    field(
        ui,
        Text::MaterialBaseColorMap,
        OverrideField::BaseColorTexture,
        &mut texture_choice_field(
            Text::MaterialBaseColorMap,
            &mut value.base_color_texture,
            &draft.base_colors,
        ),
    );
    material_surface_layers::height_rows(ui, &mut value, &draft.data_maps, &mut field);
    if value.response != MaterialResponse::Unlit {
        field(
            ui,
            Text::EmissionColor,
            OverrideField::EmissionColor,
            &mut color_control(Text::EmissionColor, &mut value.emission_color),
        );
        field(
            ui,
            Text::EmissionIntensity,
            OverrideField::EmissionIntensity,
            &mut number_control(
                Text::EmissionIntensity,
                0.05,
                0.0..=rot_scene::MAX_EMISSION_INTENSITY,
                &mut value.emission_intensity,
            ),
        );
        field(
            ui,
            Text::MaterialEmissiveMap,
            OverrideField::EmissiveTexture,
            &mut texture_choice_field(
                Text::MaterialEmissiveMap,
                &mut value.emissive_texture,
                &draft.emissive_maps,
            ),
        );
        field(
            ui,
            Text::RoughnessMapLinear,
            OverrideField::RoughnessTexture,
            &mut texture_choice_field(
                Text::RoughnessMapLinear,
                &mut value.roughness_texture,
                &draft.roughness_maps,
            ),
        );
    }
    let mapped = value.roughness_texture.is_some();
    if let MaterialResponse::Dielectric { roughness } = &mut value.response {
        let text = if mapped {
            Text::RoughnessMultiplier
        } else {
            Text::Roughness
        };
        field(
            ui,
            text,
            OverrideField::Roughness,
            &mut number_control(text, 0.01, 0.08..=1.0, roughness),
        );
        field(
            ui,
            Text::Metallic,
            OverrideField::Metallic,
            &mut number_control(Text::Metallic, 0.01, 0.0..=1.0, &mut value.metallic),
        );
        field(
            ui,
            Text::MetallicMapLinear,
            OverrideField::MetallicTexture,
            &mut texture_choice_field(
                Text::MetallicMapLinear,
                &mut value.metallic_texture,
                &draft.metallic_maps,
            ),
        );
        field(
            ui,
            Text::NormalMapLinear,
            OverrideField::NormalTexture,
            &mut texture_choice_field(
                Text::NormalMapLinear,
                &mut value.normal_texture,
                &draft.normal_maps,
            ),
        );
        field(
            ui,
            Text::NormalScale,
            OverrideField::NormalScale,
            &mut number_control(Text::NormalScale, 0.01, 0.0..=2.0, &mut value.normal_scale),
        );
        field(
            ui,
            Text::OcclusionMapLinear,
            OverrideField::OcclusionTexture,
            &mut texture_choice_field(
                Text::OcclusionMapLinear,
                &mut value.occlusion_texture,
                &draft.occlusion_maps,
            ),
        );
        field(
            ui,
            Text::OcclusionStrength,
            OverrideField::OcclusionStrength,
            &mut number_control(
                Text::OcclusionStrength,
                0.01,
                0.0..=1.0,
                &mut value.occlusion_strength,
            ),
        );
        material_surface_layers::coat_rows(ui, &mut value, &draft.data_maps, &mut field);
    }
    // The shader comes from the parent; its parameters are rows.
    ui_kit::property_row(ui, Text::MaterialSurfaceShader.plain(), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            open_parent |= ui_kit::button(ui, Text::MaterialOpenParent.plain()).clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let source = if value.material_graph.is_some() {
                    Text::MaterialFromParentGraph
                } else if value.surface_shader.is_some() {
                    Text::MaterialFromParentShader
                } else {
                    Text::MaterialFromParentNone
                };
                ui.add_enabled(false, egui::Label::new(source.plain()));
            });
        });
    });
    let mut parameter_toggles = Vec::new();
    if !instance.declared.is_empty() {
        ui_kit::section_title(ui, Text::MaterialShaderParameters.plain());
    }
    for parameter in &instance.declared {
        let overridden = set.shader_parameters.contains_key(&parameter.name);
        let stored = value
            .shader_parameters
            .get(&parameter.name)
            .copied()
            .unwrap_or_default();
        let mut lanes = stored;
        let toggled = row(
            ui,
            &parameter.name,
            overridden,
            &parent,
            &mut |ui, label| material_parameters::value_field(ui, parameter, &mut lanes, label),
        );
        if lanes != stored {
            value
                .shader_parameters
                .insert(parameter.name.clone(), lanes);
            component_field::note(ui, Text::MaterialShaderParameters);
        }
        if let Some(on) = toggled {
            parameter_toggles.push((parameter.name.clone(), on, stored));
        }
    }
    let mut switch_toggles = Vec::new();
    if !instance.switches.is_empty() {
        ui_kit::section_title(ui, Text::MaterialShaderSwitches.plain());
    }
    for switch in &instance.switches {
        let overridden = set.shader_switches.contains_key(&switch.name);
        let stored = material_switches::held(switch, &value.shader_switches);
        let mut on = stored;
        let toggled = row(ui, &switch.name, overridden, &parent, &mut |ui, label| {
            material_switches::checkbox(ui, &switch.name, &mut on, label);
        });
        if on != stored {
            value.shader_switches.insert(switch.name.clone(), on);
            component_field::note(ui, Text::MaterialShaderSwitches);
        }
        if let Some(set) = toggled {
            switch_toggles.push((switch.name.clone(), set, stored));
        }
    }
    // Edited values become overrides; Override keeps the inherited value
    // until it is edited, and Revert takes the parent's again.
    instance.overrides.capture_changes(&before, &value);
    for (field, on) in toggles {
        if on {
            instance.overrides.capture(field, &value);
        } else {
            instance.overrides.clear(field);
        }
    }
    for (name, on, stored) in parameter_toggles {
        if on {
            instance.overrides.shader_parameters.insert(name, stored);
        } else {
            instance.overrides.shader_parameters.remove(&name);
        }
    }
    for (name, set, stored) in switch_toggles {
        if set {
            instance.overrides.shader_switches.insert(name, stored);
        } else {
            instance.overrides.shader_switches.remove(&name);
        }
    }
    draft.value = instance.resolve(value.name.clone());
    action.open_parent |= open_parent;
    action
}

type CommandError = (String, String);

fn command_error(code: &str, message: impl Into<String>) -> CommandError {
    (code.to_owned(), message.into())
}

/// Read `scene_material_set`'s `overrides`: each key sets that field, and
/// `null` reverts it. `name` is the instance's own name.
fn wire_overrides(
    wire: &serde_json::Value,
    mut overrides: MaterialOverrides,
    mut name: Option<String>,
) -> Result<(MaterialOverrides, Option<String>), CommandError> {
    use serde_json::Value;
    let invalid = |message: String| command_error("invalid_arguments", message);
    let map = wire
        .as_object()
        .ok_or_else(|| invalid("overrides must be an object".into()))?;
    let mut set = serde_json::Map::new();
    for (key, value) in map {
        match key.as_str() {
            "name" => {
                name = crate::scene_editor::material_commands::optional_name(Some(value))?;
            }
            "shader_parameters" => {
                let entries = value.as_object().ok_or_else(|| {
                    invalid("shader_parameters must map names to values or null".into())
                })?;
                for (parameter, lanes) in entries {
                    if lanes.is_null() {
                        overrides.shader_parameters.remove(parameter);
                        continue;
                    }
                    let numbers = match lanes {
                        Value::Number(_) => std::slice::from_ref(lanes),
                        Value::Array(numbers) if (1..=4).contains(&numbers.len()) => {
                            numbers.as_slice()
                        }
                        _ => {
                            return Err(invalid(format!(
                                "shader parameter {parameter} must be one to four numbers or null"
                            )))
                        }
                    };
                    let mut value = [0.0; 4];
                    for (lane, number) in value.iter_mut().zip(numbers) {
                        *lane = number
                            .as_f64()
                            .map(|number| number as f32)
                            .filter(|number| number.is_finite())
                            .ok_or_else(|| {
                                invalid(format!("shader parameter {parameter} must be finite"))
                            })?;
                    }
                    overrides.shader_parameters.insert(parameter.clone(), value);
                }
            }
            "shader_switches" => {
                let entries = value.as_object().ok_or_else(|| {
                    invalid("shader_switches must map names to true, false or null".into())
                })?;
                for (switch, on) in entries {
                    match on {
                        Value::Null => {
                            overrides.shader_switches.remove(switch);
                        }
                        Value::Bool(on) => {
                            overrides.shader_switches.insert(switch.clone(), *on);
                        }
                        _ => {
                            return Err(invalid(format!(
                                "shader switch {switch} must be true, false or null"
                            )))
                        }
                    }
                }
            }
            field => {
                let field = OverrideField::from_key(field).ok_or_else(|| {
                    invalid(format!(
                        "{field} is not a field a material instance overrides"
                    ))
                })?;
                if value.is_null() {
                    overrides.clear(field);
                } else {
                    set.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let given: MaterialOverrides = serde_json::from_value(Value::Object(set))
        .map_err(|error| invalid(format!("Invalid override: {error}")))?;
    overrides.merge(&given);
    overrides
        .validate()
        .map_err(|error| invalid(error.to_string()))?;
    Ok((overrides, name))
}

#[cfg(any(unix, windows))]
pub(in crate::scene_editor) struct InstanceSource {
    pub(in crate::scene_editor) folder: std::path::PathBuf,
    pub(in crate::scene_editor) stem: String,
    pub(in crate::scene_editor) bytes: Vec<u8>,
}

#[cfg(any(unix, windows))]
impl ComponentWorkspace {
    /// `scene_material_set` with `overrides`: edit an instance file, or with
    /// `parent` create one beside its parent.
    pub(super) fn set_material_overrides(
        &mut self,
        revision: u64,
        id: &str,
        parent: Option<&str>,
        wire: &serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        let unavailable =
            |error: SceneError| command_error("material_unavailable", error.to_string());
        let Some(parent) = parent else {
            let origin = self
                .material_resolved
                .get(id)
                .and_then(|resolved| resolved.instance.as_ref())
                .ok_or_else(|| {
                    command_error(
                        "material_unavailable",
                        format!(
                            "{id} is not a material instance file. Pass material instead, or parent to create one."
                        ),
                    )
                })?;
            let parent = origin.parent.clone();
            let name = self.material_resolved[id].material.name.clone();
            let (overrides, name) = wire_overrides(wire, origin.overrides.clone(), name)?;
            let next = self
                .commit_material_instance(revision, id, &parent, name, overrides)
                .map_err(unavailable)?;
            return Ok(self.instance_report(id, revision, next));
        };
        #[cfg(windows)]
        {
            // The editor bridge commits its request lease before queuing file writes.
            let _ = parent;
            Err(command_error(
                "material_unavailable",
                "Create the instance through the open project request.".to_owned(),
            ))
        }
        #[cfg(not(windows))]
        {
            let InstanceSource {
                folder,
                stem,
                bytes,
            } = self.new_instance_source(id, parent, wire)?;
            let root = project_directory(&self.path).to_path_buf();
            let source = (1..)
                .map(|attempt| {
                    let leaf = if attempt == 1 {
                        format!("{stem}{}", rot_assets::MATERIAL_EXTENSION)
                    } else {
                        format!("{stem} {attempt}{}", rot_assets::MATERIAL_EXTENSION)
                    };
                    format!("{}/{}", folder.to_string_lossy(), leaf)
                })
                .find(|candidate| {
                    !root.join(candidate).exists()
                        && !root.join(format!("{candidate}.rotmeta")).exists()
                        && !self
                            .material_files
                            .values()
                            .any(|file| &file.source == candidate)
                })
                .expect("finite project filenames");
            rot_assets::publish_project_material(&root, &source, id, None, Some(&bytes))
                .map_err(|error| command_error("material_unavailable", error.to_string()))?;
            self.material_files.insert(
                id.to_owned(),
                MaterialFile::from_bytes(id.to_owned(), source, bytes.into()),
            );
            self.rebuild_material_resolved();
            Ok(self.instance_report(id, revision, revision))
        }
    }

    pub(in crate::scene_editor) fn new_instance_source(
        &self,
        id: &str,
        parent: &str,
        wire: &serde_json::Value,
    ) -> Result<InstanceSource, CommandError> {
        let unavailable =
            |error: SceneError| command_error("material_unavailable", error.to_string());
        if self.material_files.contains_key(id)
            || self.session.scene().materials.contains_key(id)
            || self
                .assets
                .as_ref()
                .is_some_and(|store| store.asset_info(id).is_some())
        {
            return Err(command_error(
                "material_exists",
                format!("Choose a new material_id; {id} is in use."),
            ));
        }
        let parent_file = self
            .material_files
            .get(parent)
            .filter(|_| self.material_resolved.contains_key(parent))
            .cloned()
            .ok_or_else(|| {
                command_error(
                    "material_unavailable",
                    format!("Parent {parent} is not a material file in Assets."),
                )
            })?;
        let (overrides, name) = wire_overrides(wire, MaterialOverrides::default(), None)?;
        let instance =
            MaterialInstance::new(name.clone(), parent, overrides).map_err(unavailable)?;
        let bytes = instance.write_json().map_err(unavailable)?;
        // The Windows asset worker resolves the held ancestry before publication.
        #[cfg(not(windows))]
        {
            let mut library = material_library(&self.material_files);
            library.insert(id, id, &bytes, None);
            library.resolve(id).map_err(unavailable)?;
        }
        let folder = std::path::Path::new(&parent_file.source)
            .parent()
            .map_or_else(|| "Assets".into(), std::path::Path::to_path_buf);
        let stem: String = name
            .as_deref()
            .unwrap_or(id)
            .chars()
            .map(|ch| {
                if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let stem = stem.trim_matches('.').trim();
        let stem = if stem.is_empty() { "Material" } else { stem };
        Ok(InstanceSource {
            folder,
            stem: stem.to_owned(),
            bytes,
        })
    }

    pub(in crate::scene_editor) fn instance_report(
        &self,
        id: &str,
        revision: u64,
        next: u64,
    ) -> serde_json::Value {
        let resolved = self.material_resolved.get(id);
        let origin = resolved.and_then(|resolved| resolved.instance.as_ref());
        serde_json::json!({
            "material_id": id,
            "parent": origin.map(|origin| &origin.parent),
            "overridden": origin.map(|origin| origin.overrides.keys()),
            "asset_source": self.material_files.get(id).map(|file| &file.source),
            "asset_revision": self.material_asset_revision().to_string(),
            "changed": next != revision,
            "dirty": self.session.is_dirty(),
        })
    }
}
