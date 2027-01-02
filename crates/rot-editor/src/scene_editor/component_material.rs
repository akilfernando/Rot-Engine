//! Scene-owned material drafts and the shared native/AI commit path.

use super::{project_directory, ComponentWorkspace};
use crate::scene_editor::component_field;
use crate::scene_editor::component_material_graph as graph_editor;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{AssetKind, AssetStatus, AssetStore, MaterialFile, ProjectFileIssue, TextureRole};
use rot_scene::camera_output::{CameraOutput, RenderTextureName};
use rot_scene::component_scene::{Component, ComponentScene, Geometry, ObjectNode};
use rot_scene::{MaterialResponse, MaterialSource, OpaqueMaterial, SceneError, TextureAddress};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "material_function_files.rs"]
pub(super) mod material_function_files;
#[cfg(all(unix, test))]
#[path = "material_graph_texture_tests.rs"]
mod material_graph_texture_tests;
#[path = "material_instances.rs"]
mod material_instances;
#[path = "material_parameters.rs"]
mod material_parameters;
#[path = "material_preview.rs"]
mod material_preview;
pub(super) use material_preview::Preview;
#[path = "material_shader_textures.rs"]
mod material_shader_textures;
#[path = "material_surface_layers.rs"]
mod material_surface_layers;
#[path = "material_switches.rs"]
mod material_switches;
#[path = "material_terrain_layers.rs"]
mod material_terrain_layers;

#[derive(Default)]
pub(super) struct Usage {
    revision: Option<u64>,
    objects: HashMap<String, Vec<usize>>,
    prefab_revision: Option<u64>,
    prefab_objects: HashSet<String>,
    prefab_materials: HashSet<String>,
}

impl Usage {
    fn update(&mut self, revision: u64, scene: &ComponentScene) {
        if self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        self.objects.clear();
        for (index, object) in scene.objects.iter().enumerate() {
            for component in &object.components {
                if let Some((_, Some(id), _)) = component.kind.render_geometry() {
                    let users = match self.objects.get_mut(id) {
                        Some(users) => users,
                        None => self.objects.entry(id.clone()).or_default(),
                    };
                    if users.last() != Some(&index) {
                        users.push(index);
                    }
                }
            }
        }
    }

    fn update_prefabs(&mut self, revision: u64, scene: &ComponentScene) {
        if self.prefab_revision == Some(revision) {
            return;
        }
        self.prefab_revision = Some(revision);
        self.prefab_objects.clear();
        self.prefab_materials.clear();
        for instance in scene.prefabs.values() {
            self.prefab_objects
                .extend(instance.parts.values().map(|part| part.object.clone()));
            self.prefab_materials
                .extend(instance.materials.values().cloned());
        }
    }

    fn users(&self, id: &str) -> &[usize] {
        self.objects.get(id).map_or(&[], Vec::as_slice)
    }
}

pub(in crate::scene_editor) enum Intent {
    Create,
    Edit(String),
    EditAsset { id: String, source: String },
    MakeUnique(String),
}

pub(in crate::scene_editor) struct Request {
    pub component: String,
    pub intent: Intent,
}

pub(super) struct Draft {
    revision: u64,
    asset_revision: u64,
    object: String,
    component: String,
    intent: Intent,
    value: OpaqueMaterial,
    affected: usize,
    copy_scope: Option<String>,
    base_colors: BTreeMap<String, String>,
    render_textures: BTreeSet<RenderTextureName>,
    roughness_maps: BTreeMap<String, String>,
    metallic_maps: BTreeMap<String, String>,
    normal_maps: BTreeMap<String, String>,
    emissive_maps: BTreeMap<String, String>,
    occlusion_maps: BTreeMap<String, String>,
    /// Linear data textures, for the shader's own texture slots.
    data_maps: BTreeMap<String, String>,
    /// The source file of each Base Color and Linear Data texture.
    texture_sources: BTreeMap<String, String>,
    opened_frame: Option<u64>,
    /// The project's Shader Values, which its shader may read.
    shared: Option<std::sync::Arc<rot_scene::shader_values::ShaderValues>>,
    error: Option<String>,
    graph: Option<graph_editor::Draft>,
    replace_graph_with_wgsl: bool,
    /// Set when the material is an instance file: its parent and overrides.
    instance: Option<material_instances::InstanceDraft>,
}

/// A material's texture slots: its maps, terrain layers, shader textures,
/// the terrain layers' normal maps, then the height and coat maps.
const TEXTURE_SLOTS: usize = 9 + 2 * rot_scene::MAX_TERRAIN_LAYERS + rot_scene::MAX_SHADER_TEXTURES;

fn textures(material: &OpaqueMaterial) -> [(Option<&str>, TextureRole); TEXTURE_SLOTS] {
    let layer = |index: usize| material.terrain_layers.get(index).map(String::as_str);
    let shader = |index: usize| {
        material
            .shader_textures
            .get(index)
            .map_or((None, TextureRole::BaseColor), |slot| {
                (
                    slot.texture.as_deref(),
                    rot_app::creation::shader_texture_role(slot),
                )
            })
    };
    [
        (
            material.base_color_texture.as_deref(),
            TextureRole::BaseColor,
        ),
        (
            material.roughness_texture.as_deref(),
            TextureRole::Roughness,
        ),
        (material.metallic_texture.as_deref(), TextureRole::Metallic),
        (material.normal_texture.as_deref(), TextureRole::Normal),
        (material.emissive_texture.as_deref(), TextureRole::Emissive),
        (
            material.occlusion_texture.as_deref(),
            TextureRole::Occlusion,
        ),
        (layer(0), TextureRole::BaseColor),
        (layer(1), TextureRole::BaseColor),
        (layer(2), TextureRole::BaseColor),
        shader(0),
        shader(1),
        (material.terrain_layer_normal(1), TextureRole::Normal),
        (material.terrain_layer_normal(2), TextureRole::Normal),
        (material.terrain_layer_normal(3), TextureRole::Normal),
        (material.height_texture.as_deref(), TextureRole::Data),
        (material.coat_texture.as_deref(), TextureRole::Data),
        (
            material.coat_roughness_texture.as_deref(),
            TextureRole::Data,
        ),
    ]
}

fn standalone_texture(info: &rot_assets::AssetInfo, role: TextureRole) -> bool {
    info.kind == AssetKind::Texture
        && info.texture_role == Some(role)
        && info.status == AssetStatus::Ready
}

fn good_texture(assets: Option<&AssetStore>, id: &str, role: TextureRole) -> bool {
    assets.is_some_and(|store| {
        store
            .texture(id)
            .is_some_and(|texture| texture.role == role)
            && store
                .asset_info(id)
                .is_none_or(|info| standalone_texture(info, role))
    })
}

fn ready_texture_choices(
    assets: Option<&AssetStore>,
    role: TextureRole,
) -> BTreeMap<String, String> {
    let Some(assets) = assets else {
        return BTreeMap::new();
    };
    let mut textures = assets
        .infos()
        .filter(|info| standalone_texture(info, role) && assets.texture(&info.id).is_some())
        .map(|info| (info.id.clone(), file_name(&info.source).to_owned()))
        .collect::<BTreeMap<_, _>>();
    let embedded = match role {
        TextureRole::BaseColor => Text::ComponentEmbeddedBaseColor,
        TextureRole::Roughness => Text::ComponentEmbeddedRoughness,
        TextureRole::Metallic => Text::ComponentEmbeddedMetallic,
        TextureRole::Normal => Text::ComponentEmbeddedNormal,
        TextureRole::Emissive => Text::ComponentEmbeddedEmissive,
        TextureRole::Occlusion => Text::ComponentEmbeddedOcclusion,
        TextureRole::Data => Text::ComponentEmbeddedCoat,
    };
    for model in assets.models() {
        for id in model
            .materials
            .values()
            .flat_map(|material| material.textures())
            .filter_map(|(held, id)| (held == role).then_some(id))
        {
            if assets.texture(id).is_some() {
                textures.entry(id.to_owned()).or_insert_with(|| {
                    format!("{} · {}", file_name(&model.source), embedded.plain())
                });
            }
        }
    }
    textures
}

fn validate_texture(
    assets: Option<&AssetStore>,
    id: &str,
    role: TextureRole,
) -> Result<(), SceneError> {
    if good_texture(assets, id, role) {
        Ok(())
    } else {
        Err(SceneError::Invalid(format!(
            "Texture {id} is unavailable for this material slot."
        )))
    }
}

fn changed_bindings<'a>(
    previous: &'a ObjectNode,
    next: &'a ObjectNode,
) -> impl Iterator<Item = (&'a str, &'a Geometry, bool)> {
    next.components.iter().filter_map(|component| {
        let Some((geometry, Some(id), _)) = component.kind.render_geometry() else {
            return None;
        };
        let existing_geometry = previous.components.iter().find_map(|old| {
            let (geometry, material, _) = old.kind.render_geometry()?;
            (old.id == component.id && material.as_ref() == Some(id)).then_some(geometry)
        });
        (existing_geometry != Some(geometry)).then_some((
            id.as_str(),
            geometry,
            existing_geometry.is_none(),
        ))
    })
}

impl ComponentWorkspace {
    fn ensure_material_usage(&mut self) {
        self.material_usage
            .update(self.session.revision(), self.session.scene());
    }

    pub(super) fn material_asset_revision(&self) -> u64 {
        self.assets.as_ref().map_or(0, AssetStore::revision)
    }

    fn ensure_material_prefabs(&mut self) {
        self.material_usage
            .update_prefabs(self.session.revision(), self.session.scene());
    }

    pub(super) fn material_controls(&mut self) -> bool {
        self.ensure_material_prefabs();
        self.inspected_index.is_some_and(|index| {
            !self
                .material_usage
                .prefab_objects
                .contains(&self.session.scene().objects[index].id)
        })
    }

    fn has_uvs(&self, geometry: &Geometry) -> bool {
        match geometry {
            Geometry::Cube | Geometry::Primitive { .. } => true,
            Geometry::Imported { asset } => self
                .meshes
                .get(asset)
                .is_some_and(|mesh| mesh.has_complete_uvs()),
        }
    }

    fn validate_user(&self, object: &ObjectNode, geometry: &Geometry) -> Result<(), SceneError> {
        if self.has_uvs(geometry) {
            Ok(())
        } else {
            Err(SceneError::Invalid(format!(
                "Choose a mesh with UVs for {} before applying a textured material.",
                object.name
            )))
        }
    }

    #[cfg(any(unix, windows))]
    pub(super) fn changes_textured_binding(
        &self,
        previous: &ObjectNode,
        next: &ObjectNode,
    ) -> bool {
        changed_bindings(previous, next).any(|(id, _, _)| {
            self.session
                .scene()
                .materials
                .get(id)
                .is_some_and(|material| {
                    textures(material)
                        .into_iter()
                        .any(|(texture, _)| texture.is_some())
                })
        })
    }

    pub(super) fn adopt_material_files(
        &mut self,
        files: &mut Vec<MaterialFile>,
        issues: &mut Vec<ProjectFileIssue>,
    ) {
        files.retain(|file| {
            if let Err(error) = rot_scene::MaterialDocument::read_json(&file.bytes) {
                issues.push(ProjectFileIssue {
                    asset_id: None,
                    texture_role: None,
                    sound_settings: None,
                    path: file.source.clone(),
                    status: AssetStatus::Invalid,
                    message: error.to_string(),
                });
                return false;
            }
            true
        });
        self.material_files = files
            .iter()
            .cloned()
            .map(|file| (file.id.clone(), file))
            .collect();
        // An instance that does not resolve (its parent is missing or
        // broken, or a cycle) stays listed, marked broken with the reason,
        // and opens to choose another parent; scenes keep their copy.
        self.broken_material_files.clear();
        self.settle_broken_materials();
        issues.extend(self.broken_material_issues());
        self.material_refresh_pending = true;
    }

    pub(super) fn reconcile_materials(&mut self) {
        if !self.material_refresh_pending
            || self.prefab_stage.is_some()
            || self.authored_edit_pending()
        {
            return;
        }
        self.material_refresh_pending = false;
        // After a prefab's change these join what Save writes anew. Alone
        // they are an Undo step.
        let pin = self
            .session
            .only_refreshed()
            .then(|| self.session.pin_opened())
            .flatten();
        let pending: Vec<_> = self
            .material_resolved
            .iter()
            .filter(|(id, resolved)| {
                self.session.scene().materials.contains_key(*id)
                    && self.applied_material_hashes.get(*id).map(String::as_str)
                        != Some(resolved.hash.as_str())
            })
            .map(|(id, resolved)| (id.clone(), resolved.hash.clone(), resolved.material.clone()))
            .collect();
        let revision = self.session.revision();
        for (id, hash, value) in pending {
            if self
                .session
                .refresh_material(self.session.revision(), &id, value)
                .is_ok()
            {
                self.applied_material_hashes.insert(id, hash);
            }
        }
        if self.session.revision() != revision {
            self.refresh();
        }
        self.reconcile_material_functions();
        if let Some(pin) = pin {
            self.session.keep_opened(pin);
        }
    }

    fn resolve_material(&self, id: &str) -> Result<OpaqueMaterial, SceneError> {
        if let Some(material) = self.session.scene().materials.get(id) {
            return Ok(material.clone());
        }
        if let Some(resolved) = self.material_resolved.get(id) {
            return Ok(resolved.material.clone());
        }
        Err(SceneError::Invalid(format!(
            "Material {id} does not exist."
        )))
    }

    pub(super) fn imported_material_assets_for(
        &self,
        objects: &[ObjectNode],
    ) -> Result<BTreeMap<String, OpaqueMaterial>, SceneError> {
        let mut imported = BTreeMap::new();
        for object in objects {
            // A material a script property names is kept like a drawn one,
            // so a script can swap to it in Play and in a built game.
            let drawn = object.components.iter().filter_map(|component| {
                component
                    .kind
                    .render_geometry()
                    .and_then(|(_, id, _)| id.as_ref())
            });
            let scripted = rot_scene::material_script::object_script_asset_references(object);
            for id in drawn.chain(scripted) {
                if !self.session.scene().materials.contains_key(id) && !imported.contains_key(id) {
                    if let Some(resolved) = self.material_resolved.get(id) {
                        imported.insert(id.clone(), resolved.material.clone());
                    }
                }
            }
        }
        Ok(imported)
    }

    /// Validate only bindings that change, so existing broken assets don't
    /// prevent unrelated edits or removal of the bad assignment.
    pub(super) fn validate_material_bindings(
        &self,
        previous: &ObjectNode,
        next: &ObjectNode,
    ) -> Result<(), SceneError> {
        for (id, geometry, new_assignment) in changed_bindings(previous, next) {
            let material = self.resolve_material(id)?;
            if new_assignment {
                for (texture, role) in textures(&material) {
                    if let Some(texture) = texture {
                        validate_texture(self.assets.as_ref(), texture, role)?;
                    }
                }
            }
            if material.has_any_texture() {
                self.validate_user(next, geometry)?;
            }
        }
        Ok(())
    }

    fn commit_material(
        &mut self,
        revision: u64,
        id: &str,
        value: OpaqueMaterial,
        assign: Option<(&str, &str)>,
        inherited_from: Option<&str>,
    ) -> Result<u64, SceneError> {
        self.ensure_material_prefabs();
        if self.material_usage.prefab_materials.contains(id) {
            return Err(SceneError::Invalid(
                Text::ComponentPrefabMaterialSource.plain().into(),
            ));
        }
        value.validate()?;
        if assign.is_none() {
            self.ensure_material_usage();
        }
        let scene = self.session.scene();
        let previous = if let Some(source) = inherited_from {
            let (owner, component) = assign.expect("copy has an exact destination");
            if scene.materials.contains_key(id) {
                return Err(SceneError::Invalid(
                    "Choose a new material ID to create and assign.".into(),
                ));
            }
            Some(bound_copy_source(scene, owner, component, source)?.clone())
        } else if let Some(existing) = scene.materials.get(id) {
            Some(existing.clone())
        } else {
            self.material_resolved
                .get(id)
                .map(|resolved| resolved.material.clone())
        };
        let mut introduced = value
            .base_color_render_texture
            .as_ref()
            .is_some_and(|name| {
                previous
                    .as_ref()
                    .and_then(|old| old.base_color_render_texture.as_ref())
                    != Some(name)
            });
        for ((texture, role), old) in textures(&value).into_iter().zip(
            previous
                .as_ref()
                .map_or([None; TEXTURE_SLOTS], |m| textures(m).map(Some)),
        ) {
            if let Some(texture) = texture.filter(|_| Some((texture, role)) != old) {
                validate_texture(self.assets.as_ref(), texture, role)?;
                introduced = true;
            }
        }
        if introduced {
            if let Some((owner, component)) = assign {
                let (object, mesh) = material_target(scene, owner, Some(component))?;
                if let Component::MeshRenderer { geometry, .. } = &mesh.kind {
                    self.validate_user(object, geometry)?;
                }
            } else {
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
            }
        }
        let backing_file = inherited_from
            .is_none()
            .then(|| self.material_files.get(id).cloned())
            .flatten();
        let scene_commit = if let Some(file) = backing_file {
            if let Some(origin) = self
                .material_resolved
                .get(id)
                .and_then(|resolved| resolved.instance.as_ref())
            {
                return Err(SceneError::Invalid(format!(
                    "Material {id} is an instance of {}. Set its overrides instead.",
                    origin.parent
                )));
            }
            let after: std::sync::Arc<[u8]> =
                MaterialSource::new(value.clone())?.write_json()?.into();
            if file.bytes != after {
                self.publish_material_file(revision, &file, after, value)?
            } else if self.session.scene().materials.contains_key(id) {
                self.session.set_material(revision, id, value, assign)?
            } else {
                revision
            }
        } else if let (Some((owner, component)), Some(_)) = (assign, inherited_from) {
            self.session
                .set_unique_material(revision, id, value, owner, component)?
        } else {
            self.session.set_material(revision, id, value, assign)?
        };
        if scene_commit != revision {
            self.refresh();
        }
        Ok(scene_commit)
    }

    pub(super) fn accept_material_history(
        &mut self,
        edit: rot_scene::component_scene::ProjectMaterialEdit,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        self.own_files.wrote(&edit.asset);
        let updated = MaterialFile::from_bytes(edit.asset.clone(), edit.path, edit.after);
        self.material_files.insert(edit.asset.clone(), updated);
        self.broken_material_files.remove(&edit.asset);
        self.settle_broken_materials();
        // The same step changed the scene copies of the file and of the
        // instances that inherit from it.
        let changed = rot_scene::material_dependents(&self.material_resolved, &edit.asset)
            .into_iter()
            .chain([edit.asset])
            .collect::<Vec<_>>();
        self.mark_materials_applied(changed.iter());
    }

    pub(super) fn begin_material_asset(&mut self, id: &str) {
        if self.material_draft.is_some()
            || self.viewport_edit_active()
            || self.authored_edit_pending()
            || self.assets_loading()
        {
            return;
        }
        let instance = self.instance_draft(id);
        let (file_id, file_source, value) = {
            if let Some((file, _)) = self.broken_material_files.get(id) {
                let Some(instance) = &instance else {
                    self.error = Some(Text::MaterialInvalid.plain().into());
                    return;
                };
                (
                    file.id.clone(),
                    file.source.clone(),
                    instance.parent_value.clone(),
                )
            } else {
                let Some(file) = self.material_files.get(id) else {
                    return;
                };
                let Some(resolved) = self.material_resolved.get(id) else {
                    self.error = Some(Text::MaterialInvalid.plain().into());
                    return;
                };
                (
                    file.id.clone(),
                    file.source.clone(),
                    resolved.material.clone(),
                )
            }
        };
        self.ensure_material_usage();
        self.material_draft = Some(Draft {
            revision: self.session.revision(),
            asset_revision: self.material_asset_revision(),
            object: String::new(),
            component: String::new(),
            intent: Intent::EditAsset {
                id: file_id,
                source: file_source,
            },
            value,
            affected: self.material_usage.users(id).len(),
            copy_scope: None,
            base_colors: ready_texture_choices(self.assets.as_ref(), TextureRole::BaseColor),
            render_textures: render_texture_names(self.session.scene()),
            roughness_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Roughness),
            metallic_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Metallic),
            normal_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Normal),
            emissive_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Emissive),
            occlusion_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Occlusion),
            data_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Data),
            texture_sources: material_shader_textures::sources(self.assets.as_ref()),
            shared: self.shader_values.shown(),
            opened_frame: None,
            error: None,
            graph: None,
            replace_graph_with_wgsl: false,
            instance,
        });
    }

    pub(super) fn validate_material_promotion(
        &mut self,
        revision: u64,
        old_id: &str,
        value: &OpaqueMaterial,
    ) -> Result<(), SceneError> {
        if self.session.revision() != revision || self.assets.is_none() || self.assets_loading() {
            return Err(SceneError::Invalid(
                Text::MaterialTargetChanged.plain().into(),
            ));
        }
        self.ensure_material_prefabs();
        self.ensure_material_usage();
        if self.material_usage.prefab_materials.contains(old_id) {
            return Err(SceneError::Invalid(
                Text::ComponentPrefabMaterialSource.plain().into(),
            ));
        }
        value.validate()?;
        let scene = self.session.scene();
        let previous = scene.materials.get(old_id);
        for ((texture, role), old) in textures(value)
            .into_iter()
            .zip(previous.map_or([None; TEXTURE_SLOTS], |m| textures(m).map(Some)))
        {
            if let Some(texture) = texture.filter(|_| Some((texture, role)) != old) {
                validate_texture(self.assets.as_ref(), texture, role)?;
            }
        }
        for &index in self.material_usage.users(old_id) {
            let object = &scene.objects[index];
            for mesh in &object.components {
                if let Some((geometry, Some(bound), _)) = mesh.kind.render_geometry() {
                    if bound == old_id && value.has_any_texture() {
                        self.validate_user(object, geometry)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn new_material_asset_id(&self, source: &str) -> String {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        (0..)
            .map(|nonce| {
                let digest = Sha256::digest(format!("{stamp}/{nonce}/{source}").as_bytes());
                format!("material-{digest:x}")
            })
            .find(|candidate| {
                !self.material_files.contains_key(candidate)
                    && !self.broken_material_files.contains_key(candidate)
                    && !self.session.scene().materials.contains_key(candidate)
                    && self
                        .assets
                        .as_ref()
                        .is_none_or(|store| store.asset_info(candidate).is_none())
            })
            .expect("finite material ids")
    }

    pub(super) fn promote_material_to_asset(
        &mut self,
        revision: u64,
        old_id: &str,
        value: OpaqueMaterial,
    ) -> Result<(), SceneError> {
        self.validate_material_promotion(revision, old_id, &value)?;
        let raw_name = value.name.as_deref().unwrap_or(old_id).trim();
        let sanitized: String = raw_name
            .chars()
            .map(|ch| {
                if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let base_stem = sanitized.trim_matches('.').trim();
        let base_stem = if base_stem.is_empty() {
            "Material"
        } else {
            base_stem
        };
        let asset_id = self.new_material_asset_id(base_stem);
        let bytes = MaterialSource::new(value.clone())?.write_json()?;
        #[cfg(windows)]
        {
            self.queue_material_promotion(revision, old_id, asset_id, base_stem, bytes)
        }
        #[cfg(not(windows))]
        {
            let root = project_directory(&self.path).to_path_buf();
            let source = (1..)
                .map(|attempt| {
                    let name = if attempt == 1 {
                        format!("{base_stem}{}", rot_assets::MATERIAL_EXTENSION)
                    } else {
                        format!("{base_stem} {attempt}{}", rot_assets::MATERIAL_EXTENSION)
                    };
                    format!("Assets/{name}")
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
            std::fs::create_dir_all(root.join("Assets"))
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
            rot_assets::publish_project_material(&root, &source, &asset_id, None, Some(&bytes))
                .map_err(|error| SceneError::Invalid(error.to_string()))?;

            if let Err(error) =
                self.bind_promoted_material(revision, old_id, asset_id.clone(), value)
            {
                let _ = rot_assets::publish_project_material(
                    &root,
                    &source,
                    &asset_id,
                    Some(&bytes),
                    None,
                );
                return Err(error);
            }
            let file = MaterialFile::from_bytes(asset_id.clone(), source, bytes.into());
            self.material_files.insert(asset_id.clone(), file);
            self.rebuild_material_resolved();
            self.mark_materials_applied([&asset_id]);
            self.refresh();
            Ok(())
        }
    }

    pub(super) fn bind_promoted_material(
        &mut self,
        revision: u64,
        old_id: &str,
        asset_id: String,
        value: OpaqueMaterial,
    ) -> Result<(), SceneError> {
        let scene = self.session.scene();
        let mut edited_objects = Vec::new();
        for &index in self.material_usage.users(old_id) {
            let mut object = scene.objects[index].clone();
            if self.material_usage.prefab_objects.contains(&object.id) {
                continue;
            }
            let mut touched = false;
            for component in &mut object.components {
                if let Some(material) = component.kind.render_material_mut() {
                    if material.as_deref() == Some(old_id) {
                        *material = Some(asset_id.clone());
                        touched = true;
                    }
                }
            }
            if touched {
                edited_objects.push(object);
            }
        }
        self.session.put_objects_with_materials(
            revision,
            edited_objects,
            BTreeMap::from([(asset_id.clone(), value)]),
        )?;
        Ok(())
    }

    pub(super) fn begin_material(&mut self, request: Request) {
        if self.material_draft.is_some() || self.viewport_edit_active() {
            return;
        }
        let Some(index) = self.inspected_index else {
            return;
        };
        self.ensure_material_prefabs();
        if matches!(request.intent, Intent::Edit(_)) {
            self.ensure_material_usage();
        }
        let scene = self.session.scene();
        let selected = &scene.objects[index];
        let object = &selected.id;
        let Ok((_, renderer)) = material_target(scene, object, Some(&request.component)) else {
            return;
        };
        let (affected, value) = match &request.intent {
            Intent::Create => {
                if self.material_usage.prefab_objects.contains(object) {
                    self.error = Some(Text::ComponentPrefabMaterialSource.plain().into());
                    return;
                }
                (
                    1,
                    OpaqueMaterial {
                        name: Some(Text::MaterialNew.plain().into()),
                        response: MaterialResponse::dielectric(),
                        ..Default::default()
                    },
                )
            }
            Intent::MakeUnique(source) => {
                let Ok(value) = bound_copy_source(scene, object, &request.component, source) else {
                    self.error = Some(Text::MaterialTargetChanged.plain().into());
                    return;
                };
                let mut value = value.clone();
                value.name = Some(copy_display_name(scene, source, value.name.as_deref()));
                (1, value)
            }
            Intent::EditAsset { id, .. } => {
                let Some(value) = self
                    .material_resolved
                    .get(id)
                    .map(|resolved| resolved.material.clone())
                else {
                    return;
                };
                (self.material_usage.users(id).len(), value)
            }
            Intent::Edit(id) => {
                if !matches!(&renderer.kind, Component::MeshRenderer { material: Some(bound), .. } if bound == id)
                {
                    return;
                }
                if self.material_usage.prefab_materials.contains(id) {
                    self.error = Some(Text::ComponentPrefabMaterialSource.plain().into());
                    return;
                }
                let Some(value) = scene.materials.get(id) else {
                    return;
                };
                (self.material_usage.users(id).len(), value.clone())
            }
        };
        let instance = match &request.intent {
            Intent::Edit(id) | Intent::EditAsset { id, .. } => self.instance_draft(id),
            Intent::Create | Intent::MakeUnique(_) => None,
        };
        let copy_scope = matches!(request.intent, Intent::MakeUnique(_)).then(|| {
            let mut renderers = selected
                .components
                .iter()
                .filter(|component| matches!(component.kind, Component::MeshRenderer { .. }));
            let ordinal = (renderers.clone().take(2).count() == 2).then(|| {
                renderers
                    .position(|component| component.id == request.component)
                    .expect("selected renderer")
                    + 1
            });
            let heading = crate::scene_editor::component_inspector::mesh_renderer_heading(ordinal);
            format!("{heading} · {}", selected.name)
        });
        self.material_draft = Some(Draft {
            revision: self.session.revision(),
            asset_revision: self.material_asset_revision(),
            object: object.clone(),
            component: request.component,
            intent: request.intent,
            value,
            affected,
            copy_scope,
            base_colors: ready_texture_choices(self.assets.as_ref(), TextureRole::BaseColor),
            render_textures: render_texture_names(self.session.scene()),
            roughness_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Roughness),
            metallic_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Metallic),
            normal_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Normal),
            emissive_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Emissive),
            occlusion_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Occlusion),
            data_maps: ready_texture_choices(self.assets.as_ref(), TextureRole::Data),
            texture_sources: material_shader_textures::sources(self.assets.as_ref()),
            opened_frame: None,
            shared: self.shader_values.shown(),
            error: None,
            graph: None,
            replace_graph_with_wgsl: false,
            instance,
        });
    }

    fn apply_material(&mut self, draft: &Draft) -> Result<(), SceneError> {
        if self.session.revision() != draft.revision
            || self.material_asset_revision() != draft.asset_revision
            || self.assets_loading()
        {
            return Err(SceneError::Invalid(
                Text::MaterialTargetChanged.plain().into(),
            ));
        }
        let scene = self.session.scene();
        let (id, assign) = match &draft.intent {
            Intent::Create | Intent::MakeUnique(_) => {
                let id = (1..)
                    .map(|i| format!("material-{i}"))
                    .find(|id| !scene.materials.contains_key(id))
                    .expect("bounded material count");
                (id, Some((draft.object.as_str(), draft.component.as_str())))
            }
            Intent::Edit(id) | Intent::EditAsset { id, .. } => (id.clone(), None),
        };
        if let Some(instance) = &draft.instance {
            if instance.broken.is_some() {
                return Err(SceneError::Invalid(
                    Text::MaterialChooseParent.plain().into(),
                ));
            }
            self.commit_material_instance(
                draft.revision,
                &id,
                &instance.parent,
                draft.value.name.clone(),
                instance.overrides.clone(),
            )?;
            return Ok(());
        }
        let inherited_from = match &draft.intent {
            Intent::MakeUnique(source) => Some(source.as_str()),
            _ => None,
        };
        self.commit_material(
            draft.revision,
            &id,
            draft.value.clone(),
            assign,
            inherited_from,
        )?;
        Ok(())
    }

    pub(super) fn defer_material_close(&mut self, ctx: &egui::Context) -> bool {
        let Some(draft) = &mut self.material_draft else {
            return false;
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        draft.error = Some(Text::ComponentMaterialClosePending.plain().into());
        if let Some(graph) = &mut draft.graph {
            graph.error.clone_from(&draft.error);
        }
        true
    }

    pub(super) fn show_material_draft(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.material_draft.take() else {
            return;
        };
        if let Some(graph) = draft.graph.take() {
            self.show_material_graph(ctx, draft, graph);
            return;
        }
        let popup_open = egui::Popup::is_any_open(ctx);
        let frame = ctx.cumulative_frame_nr();
        let enter = draft.opened_frame.is_some_and(|opened| opened != frame)
            && ctx.input(|input| input.modifiers.is_none() && input.key_pressed(egui::Key::Enter));
        let mut name_submitted = false;
        let mut instance_action = material_instances::RowsAction::default();
        let prior = draft.value.clone();
        let prior_overrides = draft
            .instance
            .as_ref()
            .map(|instance| instance.overrides.clone());
        let creating = matches!(draft.intent, Intent::Create | Intent::MakeUnique(_));
        let response = egui::Modal::new(egui::Id::unique("component_material"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(460.0));
                let available = ctx.content_rect().height() - 110.0;
                egui::ScrollArea::vertical()
                    .max_height(available.max(80.0))
                    .show(ui, |ui| {
                        ui.heading(match &draft.intent {
                            _ if draft.instance.is_some() => Text::MaterialInstanceEdit.plain(),
                            Intent::Create => Text::MaterialNew.plain(),
                            Intent::Edit(_) => Text::MaterialEdit.plain(),
                            Intent::EditAsset { .. } => Text::MaterialEditAsset.plain(),
                            Intent::MakeUnique(_) => Text::MaterialMakeUnique.plain(),
                        });
                        let asset_source = match &draft.intent {
                            Intent::Edit(id) => self.material_files.get(id).map(|file| file.source.as_str()),
                            Intent::EditAsset { source, .. } => Some(source.as_str()),
                            Intent::Create | Intent::MakeUnique(_) => None,
                        };
                        if let Some(source) = asset_source {
                            ui.weak(Text::MaterialAssetBacked.plain().replace("{path}", source));
                        }
                        if let Some(scope) = &draft.copy_scope {
                            ui.add(egui::Label::new(scope).truncate())
                                .on_hover_text(scope);
                        } else {
                            ui.label(if draft.affected == 1 {
                                Text::MaterialAffectsOne.plain().to_owned()
                            } else {
                                Text::MaterialAffectsMany
                                    .plain()
                                    .replace("{count}", &draft.affected.to_string())
                            });
                        }
                        let mut name = draft.value.name.clone().unwrap_or_default();
                        ui_kit::property_row_with_label(ui, Text::ComponentName.plain(), |ui, label| {
                            let width = ui.available_width();
                            let original = name.clone();
                            let edit = component_field::text(ui, &mut name, |field| field.desired_width(width))
                                .labelled_by(label);
                            name_submitted = edit.lost_focus();
                            if original != name {
                                component_field::note(ui, Text::ComponentName);
                            }
                            if draft.opened_frame.is_none() {
                                edit.request_focus();
                                draft.opened_frame = Some(frame);
                            }
                        });
                        draft.value.name = (!name.is_empty()).then_some(name);
                        self.material_preview(ui, &draft.value);
                        if draft.instance.is_some() {
                            instance_action = material_instances::rows(ui, &mut draft);
                        } else {
                        ui_kit::property_row_with_label(ui, Text::ComponentTint.plain(), |ui, label| {
                            let mut color = draft.value.tint;
                            if ui
                                .color_edit_button_rgb(&mut color)
                                .labelled_by(label)
                                .changed()
                            {
                                draft.value.tint = color;
                                component_field::note(ui, Text::ComponentTint);
                            }
                        });
                        ui_kit::property_row_with_label(ui, Text::DoubleSided.plain(), |ui, label| {
                            ui.checkbox(&mut draft.value.double_sided, "")
                                .labelled_by(label)
                                .on_hover_text(Text::DoubleSidedDetail.plain());
                        });
                        ui_kit::property_row_with_label(ui, Text::AlphaMode.plain(), |ui, label| {
                            egui::ComboBox::from_id_salt("alpha_mode")
                                .selected_text(match draft.value.alpha_mode {
                                    rot_scene::AlphaMode::Opaque => Text::AlphaOpaque.plain(),
                                    rot_scene::AlphaMode::Mask => Text::AlphaMask.plain(),
                                    rot_scene::AlphaMode::Blend => Text::AlphaBlend.plain(),
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.value.alpha_mode,
                                        rot_scene::AlphaMode::Opaque,
                                        Text::AlphaOpaque.plain(),
                                    );
                                    ui.selectable_value(
                                        &mut draft.value.alpha_mode,
                                        rot_scene::AlphaMode::Mask,
                                        Text::AlphaMask.plain(),
                                    );
                                    ui.selectable_value(
                                        &mut draft.value.alpha_mode,
                                        rot_scene::AlphaMode::Blend,
                                        Text::AlphaBlend.plain(),
                                    );
                                })
                                .response
                                .labelled_by(label);
                        });
                        if draft.value.alpha_mode != rot_scene::AlphaMode::Opaque {
                            ui_kit::property_row_with_label(ui, Text::Opacity.plain(), |ui, label| {
                                component_field::number(ui, &mut draft.value.opacity, Text::Opacity, 0.01, 0.0..=1.0).labelled_by(label);
                            });
                        }
                        if draft.value.alpha_mode == rot_scene::AlphaMode::Mask {
                            ui_kit::property_row_with_label(ui, Text::AlphaCutoff.plain(), |ui, label| {
                                component_field::number(ui, &mut draft.value.alpha_cutoff, Text::AlphaCutoff, 0.01, 0.0..=1.0).labelled_by(label);
                            });
                        }
                        material_uv_row(ui, Text::TextureTiling, &mut draft.value.uv_tiling);
                        material_uv_row(ui, Text::TextureOffset, &mut draft.value.uv_offset);
                        ui_kit::property_row_with_label(ui, Text::Wrap.plain(), |ui, label| {
                            egui::ComboBox::from_id_salt("texture_wrap")
                                .selected_text(match draft.value.address {
                                    TextureAddress::Repeat => Text::Repeat.plain(),
                                    TextureAddress::Clamp => Text::Clamp.plain(),
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.value.address,
                                        TextureAddress::Repeat,
                                        Text::Repeat.plain(),
                                    );
                                    ui.selectable_value(
                                        &mut draft.value.address,
                                        TextureAddress::Clamp,
                                        Text::Clamp.plain(),
                                    );
                                })
                                .response
                                .labelled_by(label)
                                .on_hover_text(Text::MaterialUiFilterAndWrapAffect.plain());
                        });
                        base_color_choice(
                            ui,
                            &mut draft.value,
                            &draft.base_colors,
                            &draft.render_textures,
                        );
                        material_terrain_layers::show(
                            ui,
                            &mut draft.value,
                            &material_terrain_layers::Choices {
                                colour: &draft.base_colors,
                                normal: &draft.normal_maps,
                            },
                        );
                        material_surface_layers::height_rows(
                            ui,
                            &mut draft.value,
                            &draft.data_maps,
                            &mut material_surface_layers::plain_row,
                        );
                        ui_kit::property_row_with_label(
                            ui,
                            Text::ComponentMaterialResponse.plain(),
                            |ui, label| {
                                let dielectric = match draft.value.response {
                                    response @ MaterialResponse::Dielectric { .. } => response,
                                    _ => MaterialResponse::dielectric(),
                                };
                                let choices = [
                                    (MaterialResponse::LegacyDiffuse, Text::Diffuse),
                                    (dielectric, Text::Nonmetallic),
                                    (MaterialResponse::Unlit, Text::ViewportShadingUnlit),
                                ];
                                let selected = match draft.value.response {
                                    MaterialResponse::LegacyDiffuse => Text::Diffuse,
                                    MaterialResponse::Dielectric { .. } => Text::Nonmetallic,
                                    MaterialResponse::Unlit | MaterialResponse::Lit2d => {
                                        Text::ViewportShadingUnlit
                                    }
                                };
                                egui::ComboBox::from_id_salt("surface_response")
                                    .selected_text(selected.plain())
                                    .show_ui(ui, |ui| {
                                        for (response, text) in choices {
                                            ui.selectable_value(&mut draft.value.response, response, text.plain());
                                        }
                                    })
                                    .response
                                    .labelled_by(label);
                            },
                        );
                        if draft.value.response != MaterialResponse::Unlit {
                            ui_kit::property_row_with_label(ui, Text::EmissionColor.plain(), |ui, label| {
                                let mut color = draft.value.emission_color;
                                if ui
                                    .color_edit_button_rgb(&mut color)
                                    .labelled_by(label)
                                    .changed()
                                {
                                    draft.value.emission_color = color;
                                    component_field::note(ui, Text::EmissionColor);
                                }
                            });
                            ui_kit::property_row_with_label(ui, Text::EmissionIntensity.plain(), |ui, label| {
                                component_field::number(
                                    ui,
                                    &mut draft.value.emission_intensity,
                                    Text::EmissionIntensity,
                                    0.05,
                                    0.0..=rot_scene::MAX_EMISSION_INTENSITY,
                                )
                                .labelled_by(label);
                            });
                            texture_choice(
                                ui,
                                Text::MaterialEmissiveMap,
                                &mut draft.value.emissive_texture,
                                &draft.emissive_maps,
                            );
                            texture_choice(
                                ui,
                                Text::RoughnessMapLinear,
                                &mut draft.value.roughness_texture,
                                &draft.roughness_maps,
                            );
                        }
                        let mapped = draft.value.roughness_texture.is_some();
                        if let MaterialResponse::Dielectric { roughness } = &mut draft.value.response {
                            let field_text = if mapped {
                                Text::RoughnessMultiplier
                            } else {
                                Text::Roughness
                            };
                            ui_kit::property_row_with_label(ui, field_text.plain(), |ui, label| {
                                component_field::number(ui, roughness, field_text, 0.01, 0.08..=1.0).labelled_by(label);
                            });
                            ui_kit::property_row_with_label(ui, Text::Metallic.plain(), |ui, label| {
                                component_field::number(ui, &mut draft.value.metallic, Text::Metallic, 0.01, 0.0..=1.0).labelled_by(label);
                            });
                            texture_choice(
                                ui,
                                Text::MetallicMapLinear,
                                &mut draft.value.metallic_texture,
                                &draft.metallic_maps,
                            );
                            texture_choice(
                                ui,
                                Text::NormalMapLinear,
                                &mut draft.value.normal_texture,
                                &draft.normal_maps,
                            );
                            ui_kit::property_row_with_label(ui, Text::NormalScale.plain(), |ui, label| {
                                component_field::number(ui, &mut draft.value.normal_scale, Text::NormalScale, 0.01, 0.0..=2.0).labelled_by(label);
                            });
                            texture_choice(
                                ui,
                                Text::OcclusionMapLinear,
                                &mut draft.value.occlusion_texture,
                                &draft.occlusion_maps,
                            );
                            ui_kit::property_row_with_label(
                                ui,
                                Text::OcclusionStrength.plain(),
                                |ui, label| {
                                    component_field::number(ui, &mut draft.value.occlusion_strength, Text::OcclusionStrength, 0.01, 0.0..=1.0).labelled_by(label);
                                },
                            );
                            material_surface_layers::coat_rows(
                                ui,
                                &mut draft.value,
                                &draft.data_maps,
                                &mut material_surface_layers::plain_row,
                            );
                        }
                        if surface_shader_editor(ui, &mut draft) {
                            component_field::note(ui, Text::MaterialSurfaceShader);
                        }
                        }
                        if let Some(error) = &draft.error {
                            ui.colored_label(editor_theme::colors(ui).error, error);
                        }
                    });
                let can_save_as_asset = matches!(&draft.intent, Intent::Edit(id) if !self.material_files.contains_key(id))
                    && self.assets.is_some()
                    && !self.assets_loading();
                let show_save_as_asset =
                    matches!(&draft.intent, Intent::Edit(id) if !self.material_files.contains_key(id));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let create = creating && editor_theme::primary_button(ui, match draft.intent {
                        Intent::MakeUnique(_) => Text::MaterialMakeUnique,
                        _ => Text::MaterialNew,
                    }.plain()).clicked();
                    let done = ui.button(if creating { Text::ComponentCancel } else { Text::ComponentCloseEditor }.plain()).clicked();
                    let save_asset = show_save_as_asset
                        && ui
                            .add_enabled(
                                can_save_as_asset,
                                egui::Button::new(Text::MaterialSaveAsAsset.plain()),
                            )
                            .clicked();
                    (create, done, save_asset, component_field::take_label(ui))
                })
                .inner
            });
        let (create, done, save_asset, label) = response.inner;
        // Choosing a parent saves at once, like any other edit here.
        let mut prior_instance = None;
        if let Some(parent) = instance_action.parent.take() {
            prior_instance.clone_from(&draft.instance);
            self.choose_instance_parent(&mut draft, &parent);
        }
        let parent_changed = prior_instance.as_ref().map(|instance| &instance.parent)
            != draft.instance.as_ref().map(|instance| &instance.parent)
            && prior_instance.is_some();
        let escape = response.is_top_modal
            && !response.any_popup_open
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape || (creating && done) {
            return;
        }
        if save_asset {
            if let Intent::Edit(old_id) = &draft.intent {
                match self.promote_material_to_asset(draft.revision, old_id, draft.value.clone()) {
                    Ok(()) => {
                        self.error = None;
                        return;
                    }
                    Err(error) => draft.error = Some(error.to_string()),
                }
            }
        }
        let submit_create = creating
            && (create
                || enter
                    && !popup_open
                    && !egui::Popup::is_any_open(ctx)
                    && (name_submitted || !ctx.egui_wants_keyboard_input()));
        let overrides_changed =
            draft.instance.as_ref().map(|instance| &instance.overrides) != prior_overrides.as_ref();
        if submit_create
            || (!creating && (draft.value != prior || overrides_changed || parent_changed))
        {
            match self.apply_material(&draft) {
                Ok(()) => {
                    self.error = None;
                    self.session.label_edit(
                        draft.revision,
                        label
                            .unwrap_or_else(|| surface_property(&prior, &draft.value))
                            .plain(),
                    );
                    if creating {
                        return;
                    }
                    draft.revision = self.session.revision();
                    draft.asset_revision = self.material_asset_revision();
                    draft.error = None;
                }
                Err(error) => {
                    if !creating
                        && (draft.value.base_color_render_texture.is_none()
                            || draft.value.base_color_render_texture
                                == prior.base_color_render_texture)
                    {
                        draft.value = prior;
                        if let (Some(instance), Some(overrides)) =
                            (&mut draft.instance, prior_overrides)
                        {
                            instance.overrides = overrides;
                        }
                        if prior_instance.is_some() {
                            draft.instance = prior_instance;
                        }
                    }
                    draft.error = Some(error.to_string());
                }
            }
            ctx.request_repaint();
        }
        if instance_action.open_parent {
            if let Some(instance) = draft.instance.as_ref().filter(|i| i.broken.is_none()) {
                self.begin_material_asset(&instance.parent.clone());
                ctx.request_repaint();
                return;
            }
        }
        if !done {
            self.material_draft = Some(draft);
        }
    }

    fn show_material_graph(
        &mut self,
        ctx: &egui::Context,
        mut draft: Draft,
        mut graph: graph_editor::Draft,
    ) {
        let functions = self.material_function_choices();
        let modal = egui::Modal::new(egui::Id::unique("component_material_graph"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                // The preview shows the graph as it stands, with an open
                // function as edited; one that does not compile yet keeps
                // the last image.
                let mut previewed = draft.value.clone();
                let preview = previewed.set_material_graph(graph.material_graph()).is_ok();
                // The node preview's clock runs only with Animate Materials.
                let time = self
                    .view
                    .animate_materials
                    .map(|since| since.elapsed().as_secs_f32());
                let inputs = graph_editor::PreviewInputs::new(
                    &draft.value,
                    &self.textures,
                    time,
                    draft.shared.clone(),
                );
                graph.show(
                    ui,
                    draft.value.alpha_mode != rot_scene::AlphaMode::Opaque,
                    &inputs,
                    &functions,
                    &mut |ui| {
                        self.material_preview(ui, if preview { &previewed } else { &draft.value })
                    },
                )
            });
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let action = if escape {
            Some(graph_editor::Action::Cancel)
        } else {
            modal.inner
        };
        match action {
            // Cancel or Escape in a function returns to the material.
            Some(graph_editor::Action::Cancel) if graph.function_mode().is_some() => {
                draft.graph = Some(graph.close_function());
                ctx.request_repaint();
            }
            Some(graph_editor::Action::Cancel) => {
                draft.error = None;
                ctx.request_repaint();
            }
            Some(graph_editor::Action::EditFunction(index)) => {
                draft.graph = Some(self.open_material_function(graph, index));
                ctx.request_repaint();
            }
            Some(graph_editor::Action::Apply) if graph.function_mode().is_some() => {
                let editing = draft
                    .value
                    .name
                    .clone()
                    .unwrap_or_else(|| match &draft.intent {
                        Intent::Edit(id) | Intent::EditAsset { id, .. } => id.clone(),
                        _ => Text::MaterialGraphTitle.plain().to_owned(),
                    });
                match self.apply_material_function(&graph, &editing) {
                    Ok(loaded) => {
                        let asset = graph.function_mode().map(|mode| mode.asset.clone());
                        let mut material = graph.close_function();
                        if let Some(asset) = asset {
                            material.refresh_function(&asset, &loaded);
                            self.follow_material_function(&mut draft, &asset, &loaded);
                        }
                        material.error = None;
                        draft.graph = Some(material);
                        self.error = None;
                    }
                    Err(error) => {
                        graph.error = Some(error);
                        draft.graph = Some(graph);
                    }
                }
                ctx.request_repaint();
            }
            Some(graph_editor::Action::Apply) => {
                let mut candidate = draft.value.clone();
                let applied = candidate
                    .set_material_graph(graph.graph.clone())
                    .and_then(|()| graph_editor::check_shared(&candidate, draft.shared.as_deref()));
                match applied {
                    Ok(()) => {
                        let prior = std::mem::replace(&mut draft.value, candidate);
                        let creating =
                            matches!(draft.intent, Intent::Create | Intent::MakeUnique(_));
                        if !creating && draft.value != prior {
                            if let Err(error) = self.apply_material(&draft) {
                                draft.value = prior;
                                graph.error = Some(error.to_string());
                                draft.graph = Some(graph);
                                self.material_draft = Some(draft);
                                return;
                            }
                            self.session
                                .label_edit(draft.revision, Text::MaterialGraphTitle.plain());
                            draft.revision = self.session.revision();
                            draft.asset_revision = self.material_asset_revision();
                        }
                        draft.error = None;
                        draft.replace_graph_with_wgsl = false;
                        self.error = None;
                        ctx.request_repaint();
                    }
                    Err(error) => {
                        graph.report(error);
                        draft.graph = Some(graph);
                        ctx.request_repaint();
                    }
                }
            }
            None => draft.graph = Some(graph),
        }
        self.material_draft = Some(draft);
    }
}

/// What a new surface function starts as: the contract, changing nothing.
const SURFACE_IDENTITY: &str =
    "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base;
}";

/// The draft text of a material's surface function between applies.
#[derive(Clone, Default)]
struct SurfaceDraft {
    /// The stored function the text was loaded from.
    origin: Option<std::sync::Arc<str>>,
    text: String,
    error: Option<String>,
    loaded: bool,
    /// The parameters the stored function declares.
    declared: Vec<rot_render::ShaderParameter>,
    switches: Vec<rot_render::ShaderSwitch>,
    /// Which of its own textures it reads.
    textures: [bool; rot_scene::MAX_SHADER_TEXTURES],
}

fn surface_shader_editor(ui: &mut egui::Ui, draft: &mut Draft) -> bool {
    ui.collapsing(Text::MaterialSurfaceShader.plain(), |ui| {
        let effective = &mut draft.value;
        let graph = effective.material_graph.as_deref();
        let edit_graph = ui_kit::button(ui, Text::MaterialEditGraph.plain());
        if graph.is_none() && effective.surface_shader.is_some() {
            edit_graph
                .clone()
                .on_hover_text(Text::MaterialGraphReplaceHint.plain());
        }
        if edit_graph.clicked() {
            draft.graph = Some(graph_editor::Draft::new(
                graph
                    .map(|graph| graph.authored().clone())
                    .unwrap_or_default(),
            ));
            ui.ctx().request_repaint();
        }
        if graph.is_some() {
            let clear = ui
                .horizontal_wrapped(|ui| {
                    ui.toggle_value(
                        &mut draft.replace_graph_with_wgsl,
                        Text::MaterialGraphReplaceWgsl.plain(),
                    );
                    ui_kit::button(ui, Text::MaterialGraphClear.plain()).clicked()
                })
                .inner;
            if clear {
                effective
                    .set_surface_shader(None)
                    .expect("clearing a shader is always valid");
                draft.replace_graph_with_wgsl = false;
                return true;
            }
            if !draft.replace_graph_with_wgsl {
                let (id, state) =
                    surface_draft(ui, &effective.surface_shader, draft.shared.as_deref());
                material_parameters::rows(ui, &state.declared, &mut effective.shader_parameters);
                material_switches::rows(ui, &state.switches, &mut effective.shader_switches);
                // The slots the graph samples; each row labels its own Undo step.
                let choices = material_shader_textures::Choices {
                    colour: &draft.base_colors,
                    data: &draft.data_maps,
                    sources: &draft.texture_sources,
                };
                material_shader_textures::show(
                    ui,
                    state.textures,
                    &mut effective.shader_textures,
                    &choices,
                );
                ui.data_mut(|data| data.insert_temp(id.with("draft"), state));
                ui.weak(Text::MaterialSurfaceHdrOnly.plain());
                return false;
            }
        }

        let mut raw_source = effective.surface_shader.clone().filter(|_| graph.is_none());
        let textures = material_shader_textures::Choices {
            colour: &draft.base_colors,
            data: &draft.data_maps,
            sources: &draft.texture_sources,
        };
        let changed = surface_wgsl_fields(
            ui,
            &mut raw_source,
            &mut effective.shader_parameters,
            &mut effective.shader_switches,
            (&mut effective.shader_textures, &textures),
            draft.shared.as_deref(),
        );
        if changed && (graph.is_none() || raw_source.is_some()) {
            if let Err(error) = effective.set_surface_shader(raw_source) {
                draft.error = Some(error.to_string());
                return false;
            }
            draft.replace_graph_with_wgsl = false;
        }
        changed
    })
    .body_returned
    .unwrap_or(false)
}

fn surface_draft(
    ui: &egui::Ui,
    source: &Option<std::sync::Arc<str>>,
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) -> (egui::Id, SurfaceDraft) {
    let id = ui.make_persistent_id("material_surface_shader_source");
    let mut state = ui
        .data(|data| data.get_temp::<SurfaceDraft>(id.with("draft")))
        .unwrap_or_default();
    if !state.loaded || state.origin != *source {
        let resolved = source
            .as_ref()
            .map(|source| rot_render::resolve_surface_shader(source, &BTreeMap::new(), shared));
        state = SurfaceDraft {
            origin: source.clone(),
            text: source.as_deref().unwrap_or(SURFACE_IDENTITY).to_owned(),
            error: None,
            loaded: true,
            declared: resolved
                .as_deref()
                .and_then(|source| rot_render::surface_shader_parameters(source).ok())
                .unwrap_or_default(),
            switches: resolved
                .as_deref()
                .and_then(|source| rot_render::surface_shader_switches(source).ok())
                .unwrap_or_default(),
            textures: rot_render::surface_shader_texture_uses(resolved.as_deref()),
        };
    }
    (id, state)
}

/// The WGSL box only changes the draft after the surface contract accepts a function.
fn surface_wgsl_fields(
    ui: &mut egui::Ui,
    value: &mut Option<std::sync::Arc<str>>,
    parameters: &mut BTreeMap<String, [f32; 4]>,
    switches: &mut BTreeMap<String, bool>,
    (textures, choices): (
        &mut Vec<rot_scene::ShaderTexture>,
        &material_shader_textures::Choices,
    ),
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) -> bool {
    let mut changed = false;
    {
        let (id, mut state) = surface_draft(ui, value, shared);
        let state_id = id.with("draft");
        ui.label(Text::MaterialSurfaceHelp.plain())
            .on_hover_text(Text::MaterialSurfaceViewHelp.plain());
        ui.label(Text::MaterialSurfaceTextureHelp.plain())
            .on_hover_text(Text::MaterialSurfaceParameterHelp.plain());
        let enter = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        let label = ui.label(Text::MaterialSurfaceSource.plain()).id;
        let field = ui
            .add(
                egui::TextEdit::multiline(&mut state.text)
                    .align(egui::Align2::LEFT_TOP)
                    .id(id)
                    .font(egui::TextStyle::Monospace)
                    .char_limit(rot_scene::MAX_SURFACE_SHADER_BYTES)
                    .desired_width(f32::INFINITY)
                    .desired_rows(5),
            )
            .labelled_by(label);
        component_field::remember_input(&field);
        if field.changed() {
            state.error = None;
        }
        ui.horizontal(|ui| {
            let apply = ui_kit::button(ui, Text::ScreenColorApply.plain())
                .on_hover_text(Text::ScreenColorApplyShortcut.plain())
                .clicked();
            if apply || enter {
                let source = rot_render::resolve_surface_shader(
                    &state.text.as_str().into(),
                    switches,
                    shared,
                );
                match rot_render::surface_shader_parameters(&source) {
                    Ok(declared) => {
                        state.declared = declared;
                        state.switches =
                            rot_render::surface_shader_switches(&source).unwrap_or_default();
                        state.textures = rot_render::surface_shader_texture_uses(Some(&source));
                        if value.as_deref() != Some(state.text.as_str()) {
                            *value = Some(state.text.as_str().into());
                            changed = true;
                        }
                        state.origin = value.clone();
                        state.error = None;
                    }
                    Err(error) => state.error = Some(error),
                }
            }
            if ui
                .add_enabled_ui(value.is_some(), |ui| {
                    ui_kit::button(ui, Text::ScreenColorClear.plain()).clicked()
                })
                .inner
            {
                *value = None;
                changed = true;
                state = SurfaceDraft::default();
            }
        });
        if let Some(error) = &state.error {
            let first_line = error.lines().next().unwrap_or(error);
            ui_kit::status_warning(ui, first_line).on_hover_text(error);
        }
        if value.is_some() {
            // Rows label their own Undo step.
            material_parameters::rows(ui, &state.declared, parameters);
            material_switches::rows(ui, &state.switches, switches);
            material_shader_textures::show(ui, state.textures, textures, choices);
        }
        ui.weak(Text::MaterialSurfaceHdrOnly.plain());
        ui.data_mut(|data| data.insert_temp(state_id, state));
    }
    changed
}

pub(super) fn publish_material_history(
    root: &std::path::Path,
    edit: &rot_scene::component_scene::ProjectMaterialEdit,
) -> Result<(), SceneError> {
    rot_assets::publish_project_material(
        root,
        &edit.path,
        &edit.asset,
        Some(&edit.before),
        Some(&edit.after),
    )
    .map_err(|error| SceneError::Invalid(error.to_string()))
}

fn surface_property(before: &OpaqueMaterial, after: &OpaqueMaterial) -> Text {
    if before.double_sided != after.double_sided {
        Text::DoubleSided
    } else if before.alpha_mode != after.alpha_mode {
        Text::AlphaMode
    } else if before.address != after.address {
        Text::Wrap
    } else if before.response != after.response {
        Text::ComponentMaterialResponse
    } else {
        Text::ComponentMaterial
    }
}

fn material_uv_row(ui: &mut egui::Ui, text: Text, values: &mut [f32; 2]) {
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        ui.horizontal(|ui| {
            for (axis, value) in ["X", "Y"].into_iter().zip(values) {
                ui.label(axis);
                let name = format!("{} {axis}", text.plain());
                let response = component_field::number(ui, value, text, 0.01, f32::MIN..=f32::MAX)
                    .labelled_by(label);
                response.widget_info(|| {
                    let mut info = egui::WidgetInfo::drag_value(ui.is_enabled(), f64::from(*value));
                    info.label = Some(name.clone());
                    info
                });
                response.on_hover_text(name);
            }
        });
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BaseColorSource {
    None,
    Imported(String),
    RenderTexture(RenderTextureName),
}

impl BaseColorSource {
    fn from_material(material: &OpaqueMaterial) -> Self {
        if let Some(name) = &material.base_color_render_texture {
            Self::RenderTexture(name.clone())
        } else if let Some(id) = &material.base_color_texture {
            Self::Imported(id.clone())
        } else {
            Self::None
        }
    }

    fn assign(self, material: &mut OpaqueMaterial) {
        (
            material.base_color_texture,
            material.base_color_render_texture,
        ) = match self {
            Self::None => (None, None),
            Self::Imported(id) => (Some(id), None),
            Self::RenderTexture(name) => (None, Some(name)),
        };
    }
}

fn render_texture_names(scene: &ComponentScene) -> BTreeSet<RenderTextureName> {
    scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Camera {
                output: Some(CameraOutput::Texture { name, .. }),
                ..
            } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn base_color_choice(
    ui: &mut egui::Ui,
    material: &mut OpaqueMaterial,
    imported: &BTreeMap<String, String>,
    render_textures: &BTreeSet<RenderTextureName>,
) {
    let text = Text::MaterialBaseColorMap;
    let current = BaseColorSource::from_material(material);
    let mut chosen = current.clone();
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        let selected = match &current {
            BaseColorSource::None => Text::ComponentNoTexture.plain().into(),
            BaseColorSource::Imported(id) => imported.get(id).unwrap_or(id).clone(),
            BaseColorSource::RenderTexture(name) => {
                format!("{} · {}", Text::CameraOutputTexture.plain(), name.0)
            }
        };
        egui::ComboBox::from_id_salt(text.plain())
            .width(ui.available_width())
            .truncate()
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut chosen,
                    BaseColorSource::None,
                    Text::ComponentNoTexture.plain(),
                );
                if !imported.is_empty() {
                    ui.separator();
                    ui.weak(Text::MaterialImportedTexture.plain());
                    for (id, name) in imported {
                        ui.selectable_value(
                            &mut chosen,
                            BaseColorSource::Imported(id.clone()),
                            name,
                        )
                        .on_hover_text(id);
                    }
                }
                if !render_textures.is_empty() {
                    ui.separator();
                    ui.weak(Text::CameraOutputTexture.plain());
                    for name in render_textures {
                        ui.selectable_value(
                            &mut chosen,
                            BaseColorSource::RenderTexture(name.clone()),
                            &name.0,
                        );
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    if chosen != current {
        chosen.assign(material);
        component_field::note(ui, text);
    }
}

fn texture_choice(
    ui: &mut egui::Ui,
    text: Text,
    slot: &mut Option<String>,
    choices: &BTreeMap<String, String>,
) {
    ui_kit::property_row_with_label(ui, text.plain(), texture_choice_field(text, slot, choices));
}

/// The texture picker of one map row, without its label.
fn texture_choice_field<'a>(
    text: Text,
    slot: &'a mut Option<String>,
    choices: &'a BTreeMap<String, String>,
) -> impl FnMut(&mut egui::Ui, egui::Id) + 'a {
    move |ui, label| {
        let current = slot.clone();
        let selected = current
            .as_deref()
            .map_or(Text::ComponentNoTexture.plain(), |id| {
                choices.get(id).map_or(id, String::as_str)
            });
        let field = egui::ComboBox::from_id_salt(text.plain())
            .width(ui.available_width())
            .truncate()
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut *slot, None, Text::ComponentNoTexture.plain());
                for (id, name) in choices {
                    ui.selectable_value(&mut *slot, Some(id.clone()), name)
                        .on_hover_text(id);
                }
            })
            .response
            .labelled_by(label);
        if let Some(id) = &current {
            field.on_hover_text(id);
        }
        if *slot != current {
            component_field::note(ui, text);
        }
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn material_target<'a>(
    scene: &'a ComponentScene,
    object_id: &str,
    component_id: Option<&str>,
) -> Result<
    (
        &'a ObjectNode,
        &'a rot_scene::component_scene::ComponentInstance,
    ),
    SceneError,
> {
    let object = scene
        .objects
        .iter()
        .find(|object| object.id == object_id)
        .ok_or_else(|| SceneError::ObjectNotFound(object_id.to_owned()))?;
    let mut renderers = object.components.iter().filter(|component| {
        matches!(component.kind, Component::MeshRenderer { .. })
            && component_id.is_none_or(|id| id == component.id)
    });
    let mesh = renderers
        .next()
        .ok_or_else(|| SceneError::Invalid("Choose a Mesh Renderer.".into()))?;
    if renderers.next().is_some() {
        return Err(SceneError::Invalid(
            "Specify component_id for an object with several Mesh Renderers.".into(),
        ));
    }
    Ok((object, mesh))
}

fn bound_copy_source<'a>(
    scene: &'a ComponentScene,
    owner: &str,
    component: &str,
    source: &str,
) -> Result<&'a OpaqueMaterial, SceneError> {
    let (_, renderer) = material_target(scene, owner, Some(component))?;
    if !matches!(&renderer.kind, Component::MeshRenderer { material: Some(id), .. } if id == source)
    {
        return Err(SceneError::Invalid(
            "The Mesh Renderer uses a different material. Inspect its current assignment and try again.".into(),
        ));
    }
    scene
        .materials
        .get(source)
        .ok_or_else(|| SceneError::Invalid(format!("Material {source} does not exist.")))
}

fn copy_display_name(scene: &ComponentScene, source: &str, name: Option<&str>) -> String {
    let base = name.unwrap_or(source);
    (1..)
        .map(|index| {
            let suffix = if index == 1 {
                " Copy".into()
            } else {
                format!(" Copy {index}")
            };
            let end = base.floor_char_boundary(128 - suffix.len());
            format!("{}{suffix}", base[..end].trim_end())
        })
        .find(|candidate| {
            !scene
                .materials
                .values()
                .any(|material| material.name.as_ref() == Some(candidate))
        })
        .expect("bounded scene material names")
}

#[cfg(any(unix, windows))]
impl ComponentWorkspace {
    pub(super) fn guard_material_write(
        &self,
        token: &str,
        args: &serde_json::Value,
    ) -> Result<(u64, u64), (String, String)> {
        use crate::scene_editor::material_commands::number;
        let fail = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open scene again."));
        }
        let revision = number(&args["expected_revision"])?;
        if revision != self.session.revision() {
            return Err(fail("stale_revision", "Inspect the current state again."));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(fail(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        if self.assets_loading() {
            return Err(fail(
                "assets_loading",
                "Wait for the project assets to load.",
            ));
        }
        let asset_revision = self.material_asset_revision();
        if number(&args["expected_asset_revision"])? != asset_revision {
            return Err(fail(
                "stale_asset_revision",
                "Inspect the project assets again.",
            ));
        }
        Ok((revision, asset_revision))
    }

    pub(super) fn material_command(
        &mut self,
        token: &str,
        op: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, (String, String)> {
        use crate::scene_editor::material_commands::{
            exact_keys, id, material, number, optional_name,
        };
        use serde_json::json;

        let fail = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        let invalid = || fail("invalid_arguments", "Check the material fields.");
        let map = args.as_object().ok_or_else(invalid)?;
        if op == "material_inspect" {
            if !exact_keys(
                map,
                &[],
                &["offset", "limit", "graph_material_id", "graph_node_id"],
            ) || (map.contains_key("graph_node_id") && !map.contains_key("graph_material_id"))
            {
                return Err(invalid());
            }
            let offset = args.get("offset").map(number).transpose()?.unwrap_or(0);
            let limit = args.get("limit").map(number).transpose()?.unwrap_or(16);
            if !(1..=16).contains(&limit) {
                return Err(invalid());
            }
            if let Some(id_wire) = args.get("graph_material_id") {
                let id = id(id_wire)?;
                let material = self
                    .resolve_material(id)
                    .map_err(|_| fail("material_unavailable", "Choose an existing material."))?;
                let graph = material
                    .material_graph
                    .clone()
                    .ok_or_else(|| fail("graph_unavailable", "Choose a graph-backed material."))?;
                let count = graph.nodes.len() as u64;
                if offset > count {
                    return Err(invalid());
                }
                let end = (offset + limit).min(count);
                // One node's value range over the Node Preview square.
                let node_range = args
                    .get("graph_node_id")
                    .map(|wire| {
                        let node = crate::scene_editor::material_commands::id(wire)?;
                        let index = graph
                            .nodes
                            .iter()
                            .position(|candidate| candidate.id == node)
                            .ok_or_else(|| {
                                fail("node_unavailable", "Choose a node of this graph.")
                            })?;
                        Ok::<_, (String, String)>(graph_editor::node_preview::node_range_json(
                            graph.authored(),
                            index,
                            &material,
                            &self.textures,
                            self.shader_values.shown(),
                        ))
                    })
                    .transpose()?;
                let mut page = json!({
                    "material_id":id,
                    "asset_revision":self.material_asset_revision().to_string(),
                    "nodes":&graph.nodes[offset as usize..end as usize],
                    "node_count":count,
                    "next_offset":(end < count).then(||end.to_string()),
                });
                if let Some(range) = node_range {
                    page["node_range"] = range;
                }
                return Ok(page);
            }
            if offset > self.session.scene().materials.len() as u64 {
                return Err(invalid());
            }
            self.ensure_material_usage();
            return Ok(self.inspect_materials(offset as usize, limit as usize));
        }

        let mut required = vec![
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
        ];
        let optional = match op {
            "scene_material_set" => {
                required.push("material_id");
                &[
                    "material",
                    "overrides",
                    "parent",
                    "assign_object_id",
                    "component_id",
                ][..]
            }
            "scene_material_copy" => {
                required.extend([
                    "source_id",
                    "new_material_id",
                    "assign_object_id",
                    "component_id",
                ]);
                &["name"][..]
            }
            _ => {
                required.extend(["object_id", "material_id"]);
                &["component_id"][..]
            }
        };
        if !exact_keys(map, &required, optional) {
            return Err(invalid());
        }
        let (revision, asset_revision) = self.guard_material_write(token, args)?;
        let component_id = args.get("component_id").map(id).transpose()?;
        let assignment = args
            .get(
                if matches!(op, "scene_material_set" | "scene_material_copy") {
                    "assign_object_id"
                } else {
                    "object_id"
                },
            )
            .map(id)
            .transpose()?;
        if component_id.is_some() && assignment.is_none() {
            return Err(invalid());
        }
        let domain_error = |error: SceneError| {
            let code = match error {
                SceneError::ObjectNotFound(_) => "object_not_found",
                SceneError::RevisionOverflow => "revision_exhausted",
                SceneError::StaleRevision { .. } => "stale_revision",
                _ => "material_unavailable",
            };
            (code.to_owned(), error.to_string())
        };
        if op == "scene_material_set" {
            // A whole material, or an instance's overrides; parent creates
            // an instance. Assign an instance with scene_material_assign.
            let overrides = map.get("overrides");
            if overrides.is_some() == map.contains_key("material")
                || (map.contains_key("parent") && overrides.is_none())
                || (overrides.is_some() && assignment.is_some())
            {
                return Err(fail(
                    "invalid_arguments",
                    "Pass material, or overrides with an optional parent. Assign an instance with scene_material_assign.",
                ));
            }
            if let Some(overrides) = overrides {
                let target = id(&args["material_id"])?;
                let parent = args.get("parent").map(id).transpose()?;
                return self.set_material_overrides(revision, target, parent, overrides);
            }
        }
        let scene = self.session.scene();
        if op == "scene_material_copy" {
            let owner = assignment.ok_or_else(invalid)?;
            let component = component_id.ok_or_else(invalid)?;
            let source = id(&args["source_id"])?;
            let destination = id(&args["new_material_id"])?;
            let mut unique = bound_copy_source(scene, owner, component, source)
                .map_err(domain_error)?
                .clone();
            unique.name = Some(
                optional_name(args.get("name"))?
                    .unwrap_or_else(|| copy_display_name(scene, source, unique.name.as_deref())),
            );
            let next = self
                .commit_material(
                    revision,
                    destination,
                    unique,
                    Some((owner, component)),
                    Some(source),
                )
                .map_err(domain_error)?;
            return Ok(json!({
                "source_id":source, "material_id":destination, "object_id":owner, "component_id":component,
                "asset_revision":asset_revision.to_string(), "changed":next != revision, "dirty":self.session.is_dirty(),
            }));
        }
        let target = assignment
            .map(|object| material_target(scene, object, component_id))
            .transpose()
            .map_err(domain_error)?;
        let exact = target.map(|(_, component)| component.id.clone());
        let material_id = (!args["material_id"].is_null())
            .then(|| id(&args["material_id"]))
            .transpose()?;
        let next = if op == "scene_material_set" {
            let id = material_id.ok_or_else(invalid)?;
            let prior = self.resolve_material(id).ok();
            self.commit_material(
                revision,
                id,
                material(
                    &args["material"],
                    prior.as_ref(),
                    &self.material_functions,
                    self.shader_values.shown().as_deref(),
                )?,
                assignment.zip(exact.as_deref()),
                None,
            )
            .map_err(domain_error)?
        } else {
            let (object, component) = target.expect("assignment requires an object");
            let mut edited = object.clone();
            let edited_mesh = edited
                .components
                .iter_mut()
                .find(|item| item.id == component.id)
                .expect("target exists");
            if let Component::MeshRenderer { material, .. } = &mut edited_mesh.kind {
                *material = material_id.map(str::to_owned);
            }
            self.validate_material_bindings(object, &edited)
                .map_err(domain_error)?;
            let imported = self
                .imported_material_assets_for(std::slice::from_ref(&edited))
                .map_err(domain_error)?;
            let next = if imported.is_empty() {
                self.session
                    .put_object(revision, edited)
                    .map_err(domain_error)?
            } else {
                let next = self
                    .session
                    .put_objects_with_materials(revision, vec![edited], imported.clone())
                    .map_err(domain_error)?;
                self.mark_materials_applied(imported.keys());
                next
            };
            if next != revision {
                self.refresh();
            }
            next
        };
        Ok(json!({
            "material_id":material_id, "object_id":assignment, "component_id":exact,
            "asset_revision":asset_revision.to_string(), "changed":next != revision, "dirty":self.session.is_dirty(),
        }))
    }

    fn inspect_materials(&self, offset: usize, limit: usize) -> serde_json::Value {
        use serde_json::json;
        let scene = self.session.scene();
        let inspect_texture = |id: &str, role| {
            let info = self.assets.as_ref().and_then(|store| store.asset_info(id));
            let model = info
                .is_none()
                .then(|| {
                    self.assets
                        .as_ref()
                        .and_then(|store| store.model_texture(id))
                })
                .flatten();
            let accepted = self
                .assets
                .as_ref()
                .is_some_and(|store| store.texture(id).is_some());
            let actual_role = info
                .and_then(|info| info.texture_role)
                .or_else(|| model.map(|(_, role)| role));
            let status = match info {
                Some(info) if info.kind != AssetKind::Texture => "wrong_kind",
                _ if (info.is_some() || model.is_some()) && actual_role != Some(role) => {
                    "wrong_role"
                }
                Some(info) => match info.status {
                    AssetStatus::Ready if accepted => "ready",
                    AssetStatus::Ready => "unavailable",
                    AssetStatus::Missing => "missing",
                    AssetStatus::Invalid => "invalid",
                },
                None if model.is_some() && accepted => "ready",
                None if model.is_some() => "unavailable",
                None if self.assets.is_none() => "catalog_unavailable",
                None => "unregistered",
            };
            json!({
                "asset_id":id, "status":status, "expected_role":role, "accepted":accepted,
                "texture_role":actual_role,
                "hash":info.and_then(|info|info.hash.as_ref()).or_else(|| model.map(|(model, _)| &model.hash)),
                "diagnostic":info.and_then(|info| info.diagnostic.as_deref()).map(|text| text.chars().take(256).collect::<String>()),
            })
        };
        let materials: Vec<_> = scene.materials.iter().skip(offset).take(limit).map(|(id, value)| {
            let users = self.material_usage.users(id);
            let mut invalid = 0;
            let mut invalid_ids = Vec::new();
            if value.has_any_texture() {
                for &index in users {
                    let node = &scene.objects[index];
                    if node.components.iter().any(|component| matches!(&component.kind,
                        Component::MeshRenderer { material: Some(bound), geometry, .. }
                            if bound == id && !self.has_uvs(geometry)
                    )) {
                        invalid += 1;
                        if invalid_ids.len() < 4 { invalid_ids.push(&node.id); }
                    }
                }
            }
            let mut row = json!({
                "material_id":id, "assigned_count":users.len(), "users_truncated":users.len()>4,
                "user_ids":users.iter().take(4).map(|&index| &scene.objects[index].id).collect::<Vec<_>>(),
                "material":{
                    "name":value.name,"tint":value.tint,"emission_color":value.emission_color,"emission_intensity":value.emission_intensity,
                    "metallic":value.metallic,"normal_scale":value.normal_scale,"occlusion_strength":value.occlusion_strength,
                    "double_sided":value.double_sided,"opacity":value.opacity,"alpha_mode":value.alpha_mode,"alpha_cutoff":value.alpha_cutoff,"uv_tiling":value.uv_tiling,"uv_offset":value.uv_offset,"base_color_texture":value.base_color_texture,
                    "base_color_render_texture":value.base_color_render_texture, "roughness_texture":value.roughness_texture,"metallic_texture":value.metallic_texture,"normal_texture":value.normal_texture,
                    "emissive_texture":value.emissive_texture,"occlusion_texture":value.occlusion_texture,"filter":value.filter,"address":value.address,
                    "response":value.response,
                    "surface_shader":value.surface_shader.as_ref().filter(|_| value.material_graph.is_none()),
                },
                "texture":value.base_color_texture.as_deref().map(|id|inspect_texture(id, TextureRole::BaseColor)),
                "roughness_texture":value.roughness_texture.as_deref().map(|id|inspect_texture(id, TextureRole::Roughness)),
                "metallic_texture":value.metallic_texture.as_deref().map(|id|inspect_texture(id, TextureRole::Metallic)),
                "normal_texture":value.normal_texture.as_deref().map(|id|inspect_texture(id, TextureRole::Normal)),
                "emissive_texture":value.emissive_texture.as_deref().map(|id|inspect_texture(id, TextureRole::Emissive)),
                "occlusion_texture":value.occlusion_texture.as_deref().map(|id|inspect_texture(id, TextureRole::Occlusion)),
                "uv":{"invalid_user_count":invalid,"object_ids":invalid_ids,"truncated":invalid>4},
            });
            if let Some(file) = self.material_files.get(id) {
                row["asset_source"] = json!(file.source);
            }
            if let Some(origin) = self
                .material_resolved
                .get(id)
                .and_then(|resolved| resolved.instance.as_ref())
            {
                row["instance"] = json!({
                    "parent": origin.parent,
                    "overridden": origin.overrides.keys(),
                });
            }
            material_surface_layers::inspect(value, &mut row, inspect_texture);
            if !value.terrain_layers.is_empty() {
                row["material"]["terrain_layers"] = json!(value.terrain_layers);
                row["material"]["terrain_layer_tiling"] = json!((1..=value.terrain_layers.len())
                    .map(|layer| value.terrain_layer_scale(layer))
                    .collect::<Vec<_>>());
                // One entry per layer once any layer has a normal map.
                if value.terrain_layer_normals.iter().any(Option::is_some) {
                    let layers = 1..=value.terrain_layers.len();
                    row["material"]["terrain_layer_normals"] = json!(layers
                        .clone()
                        .map(|layer| value.terrain_layer_normal(layer))
                        .collect::<Vec<_>>());
                    row["material"]["terrain_layer_normal_strength"] = json!(layers
                        .map(|layer| value.terrain_layer_normal_strength(layer))
                        .collect::<Vec<_>>());
                }
            }
            if let Some(graph) = &value.material_graph {
                let authored = json!(graph.authored());
                row["graph_node_count"] = json!(graph.nodes.len());
                if authored.to_string().len() <= 12 * 1024 {
                    row["material"]["material_graph"] = authored;
                } else {
                    row["graph_paged"] = json!(true);
                }
            }
            let shared = self.shader_values.shown();
            let source = rot_render::resolve_material_shader(value, shared.as_deref());
            material_parameters::inspect(value, source.as_deref(), &mut row);
            material_switches::inspect(value, source.as_deref(), &mut row);
            material_shader_textures::inspect(value, source.as_deref(), &mut row);
            row
        }).scan(0, |bytes, row| {
            // Keep the complete response within one native transport frame.
            *bytes += row.to_string().len() + 1;
            (*bytes <= 44 * 1024).then_some(row)
        }).collect();
        let count = scene.materials.len();
        let next = offset + materials.len();
        let mut result = json!({
            "scene_id":scene.id, "display":scene.display, "background":scene.background, "sky":scene.sky, "sky_image":scene.sky_image, "fog":scene.fog, "shadow_distance":scene.shadow_distance, "wind":scene.wind, "post_process":scene.post_process, "catalog_available":self.assets.is_some(),
            "asset_revision":(!self.assets_loading()).then(||self.material_asset_revision().to_string()),
            "materials":materials, "material_count":count, "next_offset":(next<count).then(||next.to_string()),
            "dirty":self.session.is_dirty(), "drafts_pending":self.authored_edit_pending(),
        });
        if self.display_draft.is_some() {
            result["pending_display"] = json!(true);
        }
        if let Some(draft) = &self.material_draft {
            let intent = match &draft.intent {
                Intent::Create => "create",
                Intent::Edit(_) => "edit_shared",
                Intent::EditAsset { .. } => "edit_asset",
                Intent::MakeUnique(_) => "make_unique",
            };
            let mut pending = json!({
                "intent":intent, "object_id":draft.object, "component_id":draft.component,
                "affected_object_count":draft.affected,
            });
            match &draft.intent {
                Intent::Edit(id) | Intent::EditAsset { id, .. } => {
                    pending["material_id"] = json!(id)
                }
                Intent::MakeUnique(id) => pending["source_material_id"] = json!(id),
                Intent::Create => {}
            }
            result["pending_material"] = pending;
        }
        result
    }
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::component_scene::{ComponentInstance, ComponentSession};
    use serde_json::json;

    fn write_base_color(path: &std::path::Path) {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255, 128, 0])
            .unwrap();
        std::fs::write(path, png).unwrap();
    }

    #[test]
    fn base_color_render_texture_choice_is_atomic_and_shares_undo() {
        use rot_scene::camera_output::RenderTextureFormat;
        use rot_scene::component_scene::CameraView;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("studio.scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        let owner = scene.objects[0].id.clone();
        let component = scene.objects[0].components[0].id.clone();
        let Component::MeshRenderer { material, .. } = &mut scene.objects[0].components[0].kind
        else {
            unreachable!()
        };
        *material = Some("monitor".into());
        scene.materials.insert(
            "monitor".into(),
            OpaqueMaterial {
                base_color_texture: Some("imported-color".into()),
                ..Default::default()
            },
        );
        for (name, excluded_objects) in [("feed", vec![owner.clone()]), ("feedback", Vec::new())] {
            let mut object = scene.objects[0].clone();
            object.id = name.into();
            object.components = vec![ComponentInstance {
                id: format!("{name}-camera"),
                enabled: false,
                kind: Component::Camera {
                    view: CameraView::transform_perspective(45.0),
                    priority: 0,
                    output: Some(CameraOutput::Texture {
                        name: RenderTextureName(name.into()),
                        size: [512, 512],
                        format: RenderTextureFormat::Rgba8Srgb,
                        excluded_objects,
                    }),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }];
            scene.objects.push(object);
        }
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.assets = Some(AssetStore::open(directory.path()).unwrap());
        editor.select(Some(owner));
        editor.begin_material(Request {
            component,
            intent: Intent::Edit("monitor".into()),
        });
        let mut draft = editor.material_draft.take().unwrap();
        let names = render_texture_names(editor.session.scene());
        assert_eq!(
            names.iter().map(|name| name.0.as_str()).collect::<Vec<_>>(),
            ["feed", "feedback"]
        );

        BaseColorSource::RenderTexture(RenderTextureName("feedback".into()))
            .assign(&mut draft.value);
        assert!(draft.value.base_color_texture.is_none());
        let rejected = editor.apply_material(&draft).unwrap_err().to_string();
        assert!(rejected.contains("samples itself"), "{rejected}");
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);

        BaseColorSource::RenderTexture(RenderTextureName("feed".into())).assign(&mut draft.value);
        editor.apply_material(&draft).unwrap();
        assert_eq!(editor.session.revision(), 1);
        let material = &editor.session.scene().materials["monitor"];
        assert!(material.base_color_texture.is_none());
        assert_eq!(
            material.base_color_render_texture,
            Some(RenderTextureName("feed".into()))
        );
        assert_eq!(
            editor.inspect_materials(0, 5)["materials"][0]["material"]["base_color_render_texture"],
            "feed"
        );
        editor.session.undo(1).unwrap();
        assert_eq!(editor.session.scene(), &scene);
        assert!(matches!(editor.session.undo(2), Err(SceneError::NoUndo)));
    }

    #[test]
    fn a_layer_normal_map_and_its_strength_are_one_undo_step_each() {
        let directory = tempfile::tempdir().unwrap();
        let mut scene = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        scene.materials.get_mut("lit").unwrap().terrain_layers = vec!["grass".into()];
        let mut assets = AssetStore::open(directory.path()).unwrap();
        for (id, role) in [
            ("grass", TextureRole::BaseColor),
            ("ridge", TextureRole::Normal),
        ] {
            let source = format!("{id}.png");
            let file = std::fs::File::create(directory.path().join(&source)).unwrap();
            let mut encoder = png::Encoder::new(file, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[128; 16])
                .unwrap();
            assets.import_texture(id, &source, role).unwrap();
        }
        let path = directory.path().join("compare.scene.json");
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.assets = Some(assets);
        editor.select(Some("lit".into()));
        // Open the material editor, change the draft as its rows do, Apply.
        let edit = |editor: &mut ComponentWorkspace, change: &dyn Fn(&mut OpaqueMaterial)| {
            editor.begin_material(Request {
                component: "lit-mesh_renderer".into(),
                intent: Intent::Edit("lit".into()),
            });
            let mut draft = editor.material_draft.take().unwrap();
            assert!(draft.normal_maps.contains_key("ridge"));
            assert!(!draft.normal_maps.contains_key("grass"));
            change(&mut draft.value);
            editor.apply_material(&draft).unwrap();
        };
        edit(&mut editor, &|material| {
            material_terrain_layers::set_normal(material, 0, Some("ridge".into()))
        });
        assert_eq!(editor.session.revision(), 1);
        edit(&mut editor, &|material| {
            material_terrain_layers::set_scale(&mut material.terrain_layer_normal_strength, 0, 0.4)
        });
        assert_eq!(editor.session.revision(), 2);
        let lit = |editor: &ComponentWorkspace| editor.session.scene().materials["lit"].clone();
        assert_eq!(lit(&editor).terrain_layer_normal(1), Some("ridge"));
        assert_eq!(lit(&editor).terrain_layer_normal_strength(1), 0.4);

        editor.session.undo(2).unwrap();
        assert_eq!(lit(&editor).terrain_layer_normal(1), Some("ridge"));
        assert_eq!(lit(&editor).terrain_layer_normal_strength(1), 1.0);
        // Undo is itself a revision; each undo names the one it follows.
        editor.session.undo(editor.session.revision()).unwrap();
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn material_graph_mcp_guards_draft_history_and_explicit_modes() {
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let directory = tempfile::Builder::new()
            .prefix("material-graph-mcp-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let path = directory.path().join("graph.scene.json");
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::new(initial).unwrap());
        editor.assets = Some(AssetStore::open(directory.path()).unwrap());
        let base =
            json!({"tint":[1,1,1],"base_color_texture":null,"filter":"linear","address":"repeat"});
        let request = |editor: &ComponentWorkspace, material: serde_json::Value| {
            json!({
                "material_id":"lit","material":material,"expected_session_token":"scene",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.material_asset_revision().to_string()
            })
        };
        let set = |editor: &mut ComponentWorkspace, value: serde_json::Value| {
            let args = request(editor, value);
            editor.ai_command("scene", "scene_material_set", &args)
        };
        let inspect = |editor: &mut ComponentWorkspace| {
            let reply = editor.ai_command("scene", "material_inspect", &json!({}));
            reply["result"]["materials"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["material_id"] == "lit")
                .unwrap()
                .clone()
        };
        let graph = json!({"nodes":[
            {"id":"base","position":[20.0,10.0],"kind":{"type":"base_color"}},
            {"id":"t","position":[0.0,100.0],"kind":{"type":"float","value":0.5,"parameter":"speed"}},
            {"id":"mix","position":[180.0,10.0],"kind":{"type":"mix","a":"base","b":"base","weight":"t"}},
            {"id":"output","position":[440.0,0.0],"kind":{"type":"output","color":"mix"}}
        ]});
        let mut edited = base.clone();
        edited["material_graph"] = graph.clone();
        let stale = request(&editor, edited.clone());
        let reply = set(&mut editor, edited.clone());
        assert_eq!(reply["ok"], true, "{reply}");
        let applied = editor.session.scene().materials["lit"].clone();
        assert_eq!(applied.shader_parameters["speed"], [0.5, 0.0, 0.0, 0.0]);
        let shown = inspect(&mut editor);
        assert_eq!(shown["material"]["material_graph"], graph);
        assert!(shown["material"]["surface_shader"].is_null());
        let page = editor.ai_command(
            "scene",
            "material_inspect",
            &json!({
                "graph_material_id":"lit","offset":"1","limit":"2"
            }),
        );
        assert_eq!(
            page["result"]["nodes"],
            json!([graph["nodes"][1], graph["nodes"][2]])
        );
        assert_eq!(page["result"]["next_offset"], "3");
        assert_eq!(
            editor.ai_command("scene", "scene_material_set", &stale)["error"]["code"],
            "stale_revision"
        );
        let (owner, mesh) = editor
            .session
            .scene()
            .objects
            .iter()
            .find_map(|object| {
                object
                    .components
                    .iter()
                    .find(|component| {
                        matches!(&component.kind,
                Component::MeshRenderer { material: Some(id), .. } if id == "lit")
                    })
                    .map(|component| (object.id.clone(), component.id.clone()))
            })
            .unwrap();
        editor.select(Some(owner));
        editor.begin_material(Request {
            component: mesh,
            intent: Intent::Edit("lit".into()),
        });
        editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(
            applied
                .material_graph
                .as_deref()
                .unwrap()
                .authored()
                .clone(),
        ));
        assert_eq!(
            set(&mut editor, edited.clone())["error"]["code"],
            "drafts_pending"
        );
        assert!(editor.material_draft.take().is_some());
        edited["material_graph"]["nodes"][2]["kind"]["a"] = json!("mix");
        let invalid = set(&mut editor, edited);
        assert_eq!(invalid["error"]["code"], "invalid_graph", "{invalid}");
        assert_eq!(&editor.session.scene().materials["lit"], &applied);

        let mut uniform = base.clone();
        uniform["shader_parameters"] = json!({"speed":-1.0});
        let reply = set(&mut editor, uniform);
        assert_eq!(reply["ok"], true, "{reply}");
        let changed = &editor.session.scene().materials["lit"];
        assert!(std::sync::Arc::ptr_eq(
            changed.material_graph.as_ref().unwrap(),
            applied.material_graph.as_ref().unwrap()
        ));
        assert!(std::sync::Arc::ptr_eq(
            changed.surface_shader.as_ref().unwrap(),
            applied.surface_shader.as_ref().unwrap()
        ));
        assert_eq!(changed.shader_parameters["speed"], [-1.0, 0.0, 0.0, 0.0]);

        let mut wgsl = base.clone();
        wgsl["surface_shader"] = json!(SURFACE_IDENTITY);
        let refused = set(&mut editor, wgsl.clone());
        assert_eq!(
            refused["error"]["code"], "shader_mode_conflict",
            "{refused}"
        );
        wgsl["material_graph"] = serde_json::Value::Null;
        let reply = set(&mut editor, wgsl);
        assert_eq!(reply["ok"], true, "{reply}");
        let raw = &editor.session.scene().materials["lit"];
        assert!(raw.material_graph.is_none());
        assert_eq!(raw.surface_shader.as_deref(), Some(SURFACE_IDENTITY));
        editor.command(Action::Undo);
        assert_eq!(inspect(&mut editor)["material"]["material_graph"], graph);

        let mut clear = base;
        clear["material_graph"] = serde_json::Value::Null;
        let reply = set(&mut editor, clear);
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(editor.session.scene().materials["lit"]
            .surface_shader
            .is_none());
        editor.command(Action::Undo);
        assert!(editor.save());
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(
            reopened.scene().materials["lit"],
            editor.session.scene().materials["lit"]
        );
    }

    #[test]
    fn surface_shader_mcp_edit_roundtrips_clears_and_refuses_invalid_source() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        assert!(
            initial.materials["lit"].surface_shader.is_none(),
            "an old file has no function"
        );
        let path = directory.path().join("compare.scene.json");
        let mut editor = ComponentWorkspace::new(
            path.clone(),
            ComponentSession::new(initial.clone()).unwrap(),
        );
        editor.assets = Some(AssetStore::open(directory.path()).unwrap());
        let request = |editor: &ComponentWorkspace, material: serde_json::Value| {
            json!({
                "expected_session_token": "scene",
                "expected_revision": editor.session.revision().to_string(),
                "expected_asset_revision": editor.material_asset_revision().to_string(),
                "material_id": "lit",
                "material": material,
            })
        };
        let base = json!({
            "name": "Lit", "tint": initial.materials["lit"].tint, "base_color_texture": null,
            "filter": "linear", "address": "repeat", "response": initial.materials["lit"].response,
        });
        let stripes = include_str!("../../../../examples/content/material-shader/stripes.wgsl");
        // The sample declares both functions; the source is stored as written.
        assert!(stripes.contains("fn surface(") && stripes.contains("fn emission("));
        let read = |editor: &mut ComponentWorkspace| {
            let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
            inspect["result"]["materials"][0]["material"]["surface_shader"].clone()
        };
        assert_eq!(read(&mut editor), serde_json::Value::Null);

        let mut shaded = base.clone();
        shaded["surface_shader"] = json!(stripes);
        let args = request(&editor, shaded);
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            read(&mut editor),
            json!(stripes),
            "the exact source is stored"
        );

        // Omitted keeps the function.
        let mut renamed = base.clone();
        renamed["name"] = json!("Striped");
        let args = request(&editor, renamed);
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(read(&mut editor), json!(stripes));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene().materials["lit"]
                .surface_shader
                .as_deref(),
            Some(stripes)
        );

        // Out-of-contract source is refused with the compiler's message.
        let revision = editor.session.revision();
        for (invalid, code, text) in [
            (
                json!("fn surface(base: vec3<f32>) -> vec3<f32> { return base; }"),
                "invalid_shader",
                "expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32])",
            ),
            (json!("fn surface("), "invalid_shader", "error"),
            // The structured rules' refusals carry their place.
            (
                json!("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {\n    var c = base;\n    while c.x < 1.0 { c.x += 0.1; }\n    return c;\n}"),
                "invalid_shader",
                "surface shader at 3:5: while is not allowed: use a for loop",
            ),
            (
                json!("fn grow(x: f32) -> f32 { return grow(x); }\nfn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * grow(uv.x); }"),
                "invalid_shader",
                "surface shader at 1:4: recursion is not allowed: grow calls itself",
            ),
            (json!(7), "invalid_arguments", "WGSL source text or null"),
        ] {
            let mut bad = base.clone();
            bad["surface_shader"] = invalid;
            let args = request(&editor, bad);
            let reply = editor.ai_command("scene", "scene_material_set", &args);
            assert_eq!(reply["error"]["code"], code, "{reply}");
            assert!(
                reply["error"]["message"].as_str().unwrap().contains(text),
                "{reply}"
            );
        }
        assert_eq!(editor.session.revision(), revision);

        // Null clears it; each step is one Undo.
        let mut cleared = base.clone();
        cleared["name"] = json!("Striped");
        cleared["surface_shader"] = serde_json::Value::Null;
        let args = request(&editor, cleared);
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(read(&mut editor), serde_json::Value::Null);
        for expected in [json!(stripes), json!(stripes), serde_json::Value::Null] {
            let revision = editor.session.revision();
            editor.session.undo(revision).unwrap();
            assert_eq!(read(&mut editor), expected);
        }
        assert_eq!(editor.session.scene(), &initial);

        // A source with a helper, a loop and a branch is accepted as written.
        let worn = include_str!("../../../../examples/content/material-shader/worn-paint.wgsl");
        let mut shaded = base.clone();
        shaded["surface_shader"] = json!(worn);
        let args = request(&editor, shaded);
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(read(&mut editor), json!(worn));
    }

    #[test]
    fn emission_intensity_mcp_edit_roundtrips_and_an_omitted_value_keeps_it() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let path = directory.path().join("compare.scene.json");
        let mut editor = ComponentWorkspace::new(
            path.clone(),
            ComponentSession::new(initial.clone()).unwrap(),
        );
        editor.assets = Some(AssetStore::open(directory.path()).unwrap());
        let request = |editor: &ComponentWorkspace, material: serde_json::Value| {
            json!({
                "expected_session_token": "scene",
                "expected_revision": editor.session.revision().to_string(),
                "expected_asset_revision": editor.material_asset_revision().to_string(),
                "material_id": "lit",
                "material": material,
            })
        };
        let base = json!({
            "name": "Lit", "tint": initial.materials["lit"].tint, "base_color_texture": null,
            "filter": "linear", "address": "repeat", "response": initial.materials["lit"].response,
        });
        let mut glowing = base.clone();
        glowing["emission_color"] = json!([1.0, 0.5, 0.0]);
        glowing["emission_intensity"] = json!(4.0);
        let args = request(&editor, glowing);
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        let read = |editor: &mut ComponentWorkspace| {
            let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
            assert_eq!(inspect["result"]["materials"][0]["material_id"], "lit");
            inspect["result"]["materials"][0]["material"]["emission_intensity"].clone()
        };
        assert_eq!(read(&mut editor), json!(4.0));

        let mut renamed = base.clone();
        renamed["name"] = json!("Lamp");
        let args = request(&editor, renamed);
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(read(&mut editor), json!(4.0));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene().materials["lit"].emission_intensity,
            4.0
        );

        for invalid in [json!(-1.0), json!(1000.5), json!("4")] {
            let mut bad = base.clone();
            bad["emission_intensity"] = invalid;
            let args = request(&editor, bad);
            let reply = editor.ai_command("scene", "scene_material_set", &args);
            assert_eq!(reply["error"]["code"], "invalid_arguments", "{reply}");
        }
        let revision = editor.session.revision();
        editor.session.undo(revision).unwrap();
        assert_eq!(read(&mut editor), json!(4.0));
        let revision = editor.session.revision();
        editor.session.undo(revision).unwrap();
        assert_eq!(editor.session.scene(), &initial);
        assert_eq!(read(&mut editor), json!(1.0));
    }

    #[test]
    fn unlit_material_mcp_edit_roundtrips_in_inspect_and_shares_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let mut editor = ComponentWorkspace::new(
            directory.path().join("compare.scene.json"),
            ComponentSession::new(initial.clone()).unwrap(),
        );
        editor.assets = Some(AssetStore::open(directory.path()).unwrap());
        let mut args = json!({
            "expected_session_token": "scene",
            "expected_revision": "0",
            "expected_asset_revision": editor.material_asset_revision().to_string(),
            "material_id": "lit",
            "material": {
                "name": "Lit",
                "tint": initial.materials["lit"].tint,
                "base_color_texture": null,
                "filter": "linear",
                "address": "repeat",
                "response": {"type": "unlit", "roughness": 0.5}
            }
        });
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["error"]["code"], "invalid_arguments", "{reply}");
        assert_eq!(editor.session.revision(), 0);

        args["material"]["response"] = json!({"type": "unlit"});
        args["expected_revision"] = json!("1");
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["error"]["code"], "stale_revision", "{reply}");
        assert_eq!(editor.session.scene(), &initial);

        args["expected_revision"] = json!("0");
        let reply = editor.ai_command("scene", "scene_material_set", &args);
        assert_eq!(reply["ok"], true, "{reply}");
        let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(inspect["result"]["materials"][0]["material_id"], "lit");
        assert_eq!(
            inspect["result"]["materials"][0]["material"]["response"],
            args["material"]["response"]
        );
        editor.session.undo(1).unwrap();
        assert_eq!(editor.session.scene(), &initial);
        assert!(matches!(editor.session.undo(2), Err(SceneError::NoUndo)));
    }

    #[test]
    fn make_unique_binds_only_the_exact_renderer_and_inherits_its_slots() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(
            root.join("bare.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        write_base_color(&root.join("color.png"));
        let mut assets = AssetStore::open(root).unwrap();
        assets.import("bare", "bare.obj").unwrap();
        assets.import("ready-color", "color.png").unwrap();
        let assets_revision = assets.revision().to_string();

        let base = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&base).unwrap();
        let owner = scene.objects[0].id.clone();
        let source = OpaqueMaterial {
            name: Some("Varnish".into()),
            tint: [0.21, 0.37, 0.59],
            emission_color: [0.11, 0.0, 0.35],
            opacity: 0.72,
            alpha_mode: rot_scene::AlphaMode::Mask,
            alpha_cutoff: 0.35,
            double_sided: true,
            uv_tiling: [2.0, -3.0],
            uv_offset: [0.2, -0.1],
            base_color_texture: Some("missing-color".into()),
            roughness_texture: Some("ready-color".into()),
            filter: rot_scene::TextureFilter::Nearest,
            address: rot_scene::TextureAddress::Clamp,
            response: MaterialResponse::Dielectric { roughness: 0.73 },
            ..Default::default()
        };
        scene.materials.insert("varnish".into(), source.clone());
        let Component::MeshRenderer { material, .. } = &mut scene.objects[0].components[0].kind
        else {
            unreachable!()
        };
        *material = Some("varnish".into());
        scene.objects[0].components.push(ComponentInstance {
            id: "target-renderer".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Imported {
                    asset: "bare".into(),
                },
                tint: [0.2, 0.4, 0.6, 1.],
                material: Some("varnish".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        let path = root.join("studio.scene.json");
        let initial = scene.clone();
        let mut editor = ComponentWorkspace::new(path, ComponentSession::new(scene).unwrap());
        editor.meshes = assets.mesh_snapshots();
        editor.textures = assets.texture_snapshots();
        editor.assets = Some(assets);
        editor.select(Some(owner.clone()));
        let mut args = json!({
            "expected_session_token":"scene","expected_revision":"0","expected_asset_revision":assets_revision,
            "source_id":"varnish","new_material_id":"copy","assign_object_id":owner,
            "component_id":"target-renderer",
        });
        for (field, value, error) in [
            ("source_id", "unbound", "material_unavailable"),
            ("new_material_id", "varnish", "material_unavailable"),
            ("expected_asset_revision", "0", "stale_asset_revision"),
        ] {
            let mut refused = args.clone();
            refused[field] = json!(value);
            let reply = editor.ai_command("scene", "scene_material_copy", &refused);
            assert_eq!(reply["error"]["code"], error, "{reply}");
            assert_eq!(editor.session.scene(), &initial);
        }
        editor.begin_material(Request {
            component: "target-renderer".into(),
            intent: Intent::MakeUnique("varnish".into()),
        });
        let inspected = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(
            inspected["result"]["pending_material"],
            json!({
                "intent":"make_unique","source_material_id":"varnish","object_id":owner,
                "component_id":"target-renderer","affected_object_count":1
            })
        );
        assert_eq!(inspected["result"]["material_count"], 1);
        assert_eq!(
            editor.ai_command("scene", "scene_material_copy", &args)["error"]["code"],
            "drafts_pending"
        );
        let mut draft = editor.material_draft.take().unwrap();
        assert_eq!(
            draft.copy_scope.as_deref(),
            Some(format!("Mesh Renderer 2 · {}", initial.objects[0].name).as_str())
        );
        let original = draft.value.clone();
        draft.value.base_color_texture = Some("ready-color".into());
        assert!(
            editor.apply_material(&draft).is_err(),
            "new ready map still needs UVs"
        );
        draft.value.base_color_texture = Some("different-missing-color".into());
        assert!(
            editor.apply_material(&draft).is_err(),
            "a new missing map cannot inherit the exception"
        );
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &initial);
        draft.value = original;
        editor.apply_material(&draft).unwrap();
        let copied = editor.session.scene();
        let mut renamed = source.clone();
        renamed.name = Some("Varnish Copy".into());
        assert_eq!(copied.materials["material-1"], renamed);
        assert_eq!(copied.materials["varnish"], source);
        assert_eq!(
            copied.objects[0].components[0],
            initial.objects[0].components[0]
        );
        let mut expected_target = initial.objects[0].components[1].clone();
        let Component::MeshRenderer { material, .. } = &mut expected_target.kind else {
            unreachable!()
        };
        *material = Some("material-1".into());
        assert_eq!(copied.objects[0].components[1], expected_target);
        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({
                "expected_session_token":"scene","expected_revision":"1",
            }),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene(), &initial);

        args["expected_revision"] = json!("2");
        let reply = editor.ai_command("scene", "scene_material_copy", &args);
        assert_eq!(reply["result"]["material_id"], "copy", "{reply}");
        assert_eq!(editor.session.scene().materials["copy"], renamed);
        editor.session.undo(3).unwrap();
        assert_eq!(editor.session.scene(), &initial);
    }

    #[test]
    fn material_modal_enter_creates_one_exact_assignment_and_shares_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("studio.scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        let owner = scene.objects[0].id.clone();
        scene.objects[0].components.push(ComponentInstance {
            id: "second-renderer".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [0.1, 0.2, 0.3, 1.0],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        write_base_color(&directory.path().join("color.png"));
        let mut assets = AssetStore::open(directory.path()).unwrap();
        assets.import("color", "color.png").unwrap();
        assets
            .import_texture("roughness", "color.png", TextureRole::Roughness)
            .unwrap();
        editor.textures = assets.texture_snapshots();
        editor.assets = Some(assets);
        editor.select(Some(owner.clone()));
        let request = || Request {
            component: "second-renderer".into(),
            intent: Intent::Create,
        };
        editor.begin_material(request());
        let tint = [0.24, 0.59, 0.85];
        let draft = editor.material_draft.as_mut().unwrap();
        assert_eq!(draft.base_colors.keys().collect::<Vec<_>>(), &["color"]);
        assert_eq!(
            draft.roughness_maps.keys().collect::<Vec<_>>(),
            &["roughness"]
        );
        let value = &mut draft.value;
        value.tint = tint;
        value.base_color_texture = Some("color".into());
        value.roughness_texture = Some("roughness".into());
        value.response = MaterialResponse::Dielectric { roughness: 0.63 };
        value.address = rot_scene::TextureAddress::Clamp;
        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.show_material_draft(ui.ctx()),
            )
            .textures_delta
            .clear();
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        // Opening by Enter must leave the drafting modal open.
        frame(
            &mut editor,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!(editor.material_draft.is_some());
        frame(
            &mut editor,
            vec![
                key(
                    egui::Key::A,
                    egui::Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                ),
                egui::Event::Text("Test Finish".to_owned()),
            ],
        );
        let pending = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(pending["result"]["material_count"], 0);
        assert_eq!(pending["result"]["pending_material"]["intent"], "create");
        assert_eq!(
            pending["result"]["pending_material"]["component_id"],
            "second-renderer"
        );
        assert_eq!(
            pending["result"]["pending_material"]["affected_object_count"],
            1
        );
        assert!(!pending.to_string().contains("Test Finish"));
        let backdrop = egui::pos2(5.0, 5.0);
        frame(&mut editor, vec![egui::Event::PointerMoved(backdrop)]);
        for pressed in [true, false] {
            frame(
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: backdrop,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(editor.material_draft.is_some());
        assert!(!editor.save());
        let refusal = editor.ai_command(
            "scene",
            "scene_rename",
            &json!({
                "expected_session_token":"scene","expected_revision":"0",
                "object_id":owner,"name":"Ignored",
            }),
        );
        assert_eq!(refusal["error"]["code"], "drafts_pending");
        let mut close = egui::RawInput::default();
        close
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let mut output = ctx.run_ui(close, |ui| {
            assert!(editor.defer_material_close(ui.ctx()));
            editor.show_material_draft(ui.ctx());
        });
        assert!(output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::CancelClose)));
        output.textures_delta.clear();
        assert!(!editor.session.is_dirty());
        assert_eq!(
            editor
                .material_draft
                .as_ref()
                .unwrap()
                .value
                .name
                .as_deref(),
            Some("Test Finish")
        );
        frame(
            &mut editor,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        let committed = editor.session.scene();
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(committed.materials["material-1"].tint, tint);
        assert_eq!(
            committed.materials["material-1"]
                .base_color_texture
                .as_deref(),
            Some("color")
        );
        assert_eq!(
            committed.materials["material-1"].name.as_deref(),
            Some("Test Finish")
        );
        assert_eq!(
            committed.objects[0].components[0],
            scene.objects[0].components[0]
        );
        assert!(matches!(
            &committed.objects[0].components[1].kind,
            Component::MeshRenderer { material: Some(id), tint, .. }
                if id == "material-1" && *tint == [0.1, 0.2, 0.3, 1.0]
        ));

        let mut changed = committed.materials["material-1"].clone();
        assert_eq!(changed.roughness_texture.as_deref(), Some("roughness"));
        changed.response = MaterialResponse::Dielectric { roughness: 0.35 };
        editor.begin_material(Request {
            component: "second-renderer".into(),
            intent: Intent::Edit("material-1".into()),
        });
        frame(&mut editor, vec![]);
        let roughness = component_field::test_field(&ctx, Text::RoughnessMultiplier).unwrap();
        ctx.memory_mut(|memory| memory.request_focus(roughness));
        frame(&mut editor, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(roughness)));
        frame(
            &mut editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("0.35".into()),
            ],
        );
        assert_eq!(editor.session.revision(), 1);
        frame(
            &mut editor,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert_eq!(editor.session.scene().materials["material-1"], changed);
        assert_eq!(editor.session.revision(), 2);
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::RoughnessMultiplier.plain())
        );
        frame(
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(editor.material_draft.is_none());
        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({
                "expected_session_token":"scene","expected_revision":"2",
            }),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(
            editor.session.scene().materials["material-1"]
                .roughness_texture
                .as_deref(),
            Some("roughness")
        );

        editor.begin_material(Request {
            component: "second-renderer".into(),
            intent: Intent::Edit("material-1".into()),
        });
        frame(&mut editor, vec![]);
        frame(
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(
            editor.material_draft.is_some(),
            "Escape cancels the focused field first"
        );
        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(editor.material_draft.is_none());
        assert_eq!(editor.session.revision(), 3);
        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({
                "expected_session_token":"scene","expected_revision":"3",
            }),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn shared_material_rejects_new_bad_slots_and_keeps_old_broken_refs_repairable() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(
            root.join("bare.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        write_base_color(&root.join("color.png"));
        let mut store = AssetStore::open(root).unwrap();
        store.import("bare", "bare.obj").unwrap();
        store.import("color", "color.png").unwrap();
        let asset_rev = store.revision().to_string();

        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        let id = "shared";
        let previous = OpaqueMaterial {
            name: Some("Studio Finish".into()),
            roughness_texture: Some("missing-roughness".into()),
            response: MaterialResponse::Dielectric { roughness: 0.3 },
            address: rot_scene::TextureAddress::Clamp,
            filter: rot_scene::TextureFilter::Nearest,
            ..Default::default()
        };
        scene.materials.insert(id.into(), previous.clone());
        let second_id = scene.objects[1].id.clone();
        let second_component = scene.objects[1].components[0].id.clone();
        for object in &mut scene.objects[..2] {
            let Component::MeshRenderer { material, .. } = &mut object.components[0].kind else {
                panic!()
            };
            *material = Some(id.into());
        }
        let Component::MeshRenderer { geometry, .. } = &mut scene.objects[1].components[0].kind
        else {
            panic!()
        };
        *geometry = Geometry::Imported {
            asset: "bare".into(),
        };
        let Component::MeshRenderer { geometry, .. } = &mut scene.objects[0].components[0].kind
        else {
            panic!()
        };
        *geometry = Geometry::Primitive {
            shape: rot_scene::Primitive::Sphere,
        };
        let duplicate = ComponentInstance {
            id: "additional-renderer".into(),
            ..scene.objects[0].components[0].clone()
        };
        scene.objects[0].components.push(duplicate);
        scene.objects[1].enabled = false;
        let mut editor = ComponentWorkspace::new(
            root.join("studio.scene.json"),
            ComponentSession::new(scene.clone()).unwrap(),
        );
        editor.meshes = store.mesh_snapshots();
        editor.textures = store.texture_snapshots();
        editor.assets = Some(store);
        let replace = |editor: &mut ComponentWorkspace, value: &OpaqueMaterial| {
            editor.ai_command("scene", "scene_material_set", &json!({
                "expected_session_token":"scene","expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":asset_rev,"material_id":id,
                "material":{
                    "name":value.name,"tint":value.tint,"base_color_texture":value.base_color_texture,
                    "roughness_texture":value.roughness_texture,"filter":value.filter,"address":value.address,"response":value.response,
                },
            }))
        };
        let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(inspect["result"]["materials"][0]["assigned_count"], 2);
        assert_eq!(
            inspect["result"]["materials"][0]["uv"]["invalid_user_count"],
            1
        );
        let mut edited = previous.clone();
        edited.base_color_texture = Some("color".into());
        let refusal = replace(&mut editor, &edited);
        assert_eq!(refusal["error"]["code"], "material_unavailable");
        assert_eq!(editor.session.scene(), &scene);
        edited.base_color_texture = None;
        edited.roughness_texture = Some("color".into());
        assert_eq!(
            replace(&mut editor, &edited)["error"]["code"],
            "material_unavailable"
        );

        edited
            .roughness_texture
            .clone_from(&previous.roughness_texture);
        edited.tint = [0.3, 0.4, 0.5];
        assert_eq!(replace(&mut editor, &edited)["ok"], true);
        assert_eq!(editor.session.scene().materials[id], edited);
        assert_eq!(editor.session.scene().objects, scene.objects);

        let ready_material = OpaqueMaterial {
            base_color_texture: Some("color".into()),
            ..Default::default()
        };
        assert_eq!(
            editor
                .commit_material(1, "ready", ready_material, None, None)
                .unwrap(),
            2
        );
        editor.select(Some(second_id.clone()));
        let Component::MeshRenderer { material, .. } =
            &mut editor.draft.as_mut().unwrap().components[0].kind
        else {
            panic!()
        };
        *material = Some("ready".into());
        assert!(!editor.apply());
        assert_eq!(editor.session.revision(), 2);
        assert_eq!(editor.session.scene().objects[1], scene.objects[1]);
        editor.rebuild_draft();
        let refused = editor.ai_command("scene", "scene_material_assign", &json!({
            "expected_session_token":"scene","expected_revision":"2","expected_asset_revision":asset_rev,
            "object_id":second_id,"component_id":second_component,"material_id":"ready",
        }));
        assert_eq!(refused["error"]["code"], "material_unavailable");
        let cleared = editor.ai_command("scene", "scene_material_assign", &json!({
            "expected_session_token":"scene","expected_revision":"2","expected_asset_revision":asset_rev,
            "object_id":second_id,"component_id":second_component,"material_id":null,
        }));
        assert_eq!(cleared["ok"], true, "{cleared}");

        let mut generic = json!({
            "expected_session_token":"scene","expected_revision":"3",
            "edits":[{
                "operation":"add","object_id":scene.objects[0].id,
                "component":{"id":"new-slot","type":"mesh_renderer","enabled":true,"geometry":{"type":"cube"},
                    "tint":[1.0,1.0,1.0,1.0],"material":"ready"},
            }],
        });
        let assign = |editor: &mut ComponentWorkspace, args: &serde_json::Value| {
            editor.ai_command("scene", "scene_components_edit", args)
        };
        assert_eq!(
            assign(&mut editor, &generic)["error"]["code"],
            "asset_revision_required"
        );
        generic["expected_asset_revision"] = json!("0");
        assert_eq!(
            assign(&mut editor, &generic)["error"]["code"],
            "stale_asset_revision"
        );
        generic["expected_asset_revision"] = json!(asset_rev);
        let created = assign(&mut editor, &generic);
        assert_eq!(created["ok"], true, "{created}");
        assert_eq!(editor.session.revision(), 4);
    }

    #[test]
    fn material_asset_assigns_writes_back_reloads_and_retains_last_good() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Assets/Materials")).unwrap();
        let source_rel = "Assets/Materials/Copper.material.json";
        let initial_mat = OpaqueMaterial {
            name: Some("Copper".into()),
            tint: [0.85, 0.45, 0.25],
            response: MaterialResponse::Dielectric { roughness: 0.3 },
            ..OpaqueMaterial::default()
        };
        let bytes = MaterialSource::new(initial_mat.clone())
            .unwrap()
            .write_json()
            .unwrap();
        std::fs::write(root.join(source_rel), &bytes).unwrap();

        let store = AssetStore::open(root).unwrap();
        let (mut mat_files, mut issues) = store.read_project_materials();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(mat_files.len(), 1);
        let asset_id = mat_files[0].id.clone();

        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        let target_id = scene.objects[0].id.clone();
        let Component::MeshRenderer { .. } = &scene.objects[0].components[0].kind else {
            unreachable!()
        };
        let component_id = scene.objects[0].components[0].id.clone();
        scene.materials.clear();
        let scene_path = root.join("studio.scene.json");
        let mut editor =
            ComponentWorkspace::new(scene_path.clone(), ComponentSession::new(scene).unwrap());
        let asset_rev = store.revision().to_string();
        editor.assets = Some(store);
        editor.adopt_material_files(&mut mat_files, &mut issues);
        assert!(issues.is_empty(), "{issues:?}");

        // MCP asset_inspect exposes material assets page.
        let inspected_assets = editor.ai_command("session", "asset_inspect", &json!({}));
        assert_eq!(inspected_assets["ok"], true, "{inspected_assets}");
        assert_eq!(inspected_assets["result"]["material_count"], 1);
        assert_eq!(inspected_assets["result"]["materials"][0]["id"], asset_id);
        assert_eq!(
            inspected_assets["result"]["materials"][0]["source"],
            source_rel
        );
        assert_eq!(inspected_assets["result"]["materials"][0]["name"], "Copper");

        // Assigning an unimported .material.json registers + assigns in one Undo step.
        let assigned = editor.ai_command(
            "scene",
            "scene_material_assign",
            &json!({
                "expected_session_token": "scene",
                "expected_revision": "0",
                "expected_asset_revision": asset_rev,
                "object_id": target_id,
                "component_id": component_id,
                "material_id": asset_id,
            }),
        );
        assert_eq!(assigned["ok"], true, "{assigned}");
        assert_eq!(editor.session.scene().materials[&asset_id], initial_mat);
        assert_eq!(editor.session.revision(), 1);

        // Editing via commit_material / modal writes changes back to Assets/...material.json.
        editor.begin_material_asset(&asset_id);
        let mut draft = editor.material_draft.take().unwrap();
        draft.value.tint = [0.6, 0.3, 0.2];
        editor.apply_material(&draft).unwrap();
        assert_eq!(
            editor.session.scene().materials[&asset_id].tint,
            [0.6, 0.3, 0.2]
        );
        let disk_source =
            MaterialSource::read_json(&std::fs::read(root.join(source_rel)).unwrap()).unwrap();
        assert_eq!(disk_source.material().tint, [0.6, 0.3, 0.2]);
        assert_eq!(editor.session.revision(), 2);
        assert!(editor.history_step(2, true).is_ok());
        assert_eq!(editor.session.scene().materials[&asset_id], initial_mat);
        assert_eq!(std::fs::read(root.join(source_rel)).unwrap(), bytes);
        assert!(editor.history_step(3, false).is_ok());
        assert_eq!(
            editor.session.scene().materials[&asset_id].tint,
            [0.6, 0.3, 0.2]
        );

        // External edit on disk triggers live reload via reconcile_materials().
        let external_mat = OpaqueMaterial {
            name: Some("Oxidized Copper".into()),
            tint: [0.3, 0.65, 0.55],
            response: MaterialResponse::Dielectric { roughness: 0.7 },
            ..OpaqueMaterial::default()
        };
        let ext_bytes = MaterialSource::new(external_mat.clone())
            .unwrap()
            .write_json()
            .unwrap();
        std::fs::write(root.join(source_rel), &ext_bytes).unwrap();
        assert!(editor.history_step(4, true).is_err());
        assert_eq!(editor.session.revision(), 4);
        assert_eq!(
            editor.session.scene().materials[&asset_id].tint,
            [0.6, 0.3, 0.2]
        );
        assert_eq!(std::fs::read(root.join(source_rel)).unwrap(), ext_bytes);
        let (mut refreshed_files, mut refreshed_issues) =
            editor.assets.as_ref().unwrap().read_project_materials();
        assert!(refreshed_issues.is_empty(), "{refreshed_issues:?}");
        editor.adopt_material_files(&mut refreshed_files, &mut refreshed_issues);
        assert!(refreshed_issues.is_empty(), "{refreshed_issues:?}");
        editor.reconcile_materials();
        assert_eq!(editor.session.scene().materials[&asset_id], external_mat);

        // Invalid disk edit reports a ProjectFileIssue while retaining the last-good scene material.
        std::fs::write(
            root.join(source_rel),
            br#"{"format":"rot-material","format_version":99,"material":{}}"#,
        )
        .unwrap();
        let (mut bad_files, mut bad_issues) =
            editor.assets.as_ref().unwrap().read_project_materials();
        editor.adopt_material_files(&mut bad_files, &mut bad_issues);
        assert_eq!(bad_issues.len(), 1);
        assert_eq!(bad_issues[0].path, source_rel);
        editor.reconcile_materials();
        assert_eq!(editor.session.scene().materials[&asset_id], external_mat);

        // material_inspect reports asset_source when backed by a .material.json file.
        editor.material_files.insert(
            asset_id.clone(),
            MaterialFile::from_bytes(asset_id.clone(), source_rel.into(), ext_bytes.into()),
        );
        let inspected_mat = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(inspected_mat["ok"], true, "{inspected_mat}");
        assert_eq!(
            inspected_mat["result"]["materials"][0]["asset_source"],
            source_rel
        );
    }

    #[test]
    fn a_script_property_naming_a_material_keeps_its_copy_in_the_scene() {
        use rot_scene::component_scene::{ScriptFile, ScriptMovement};
        use rot_scene::PropertyValue;
        use rot_scene::{BehaviorBinding, BindingTarget};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Assets/Materials")).unwrap();
        let source_rel = "Assets/Materials/Rust.material.json";
        let rust = OpaqueMaterial {
            name: Some("Rust".into()),
            tint: [0.5, 0.2, 0.1],
            response: MaterialResponse::Dielectric { roughness: 0.9 },
            ..OpaqueMaterial::default()
        };
        let bytes = MaterialSource::new(rust.clone())
            .unwrap()
            .write_json()
            .unwrap();
        std::fs::write(root.join(source_rel), &bytes).unwrap();
        let store = AssetStore::open(root).unwrap();
        let (mut files, mut issues) = store.read_project_materials();
        let asset_id = files[0].id.clone();

        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        scene.materials.clear();
        let owner = scene.objects[0].id.clone();
        scene.script_files.insert(
            "swap-src".into(),
            ScriptFile {
                asset_id: "asset-swap".into(),
                path: "Assets/swap.lua".into(),
                text: r#"return { properties = { damaged = "asset" } }"#.into(),
            },
        );
        let script = |value: Option<String>| ComponentInstance {
            id: "swap".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object(owner.clone()),
                    source_id: "swap-src".into(),
                    enabled: true,
                    properties: [("damaged".to_owned(), PropertyValue::AssetRef(value))].into(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        };
        scene.objects[0].components.push(script(None));
        let mut editor = ComponentWorkspace::new(
            root.join("studio.scene.json"),
            ComponentSession::new(scene).unwrap(),
        );
        editor.assets = Some(store);
        editor.adopt_material_files(&mut files, &mut issues);
        assert!(issues.is_empty(), "{issues:?}");

        // Choosing the material for the property keeps a copy, in one step.
        let mut object = editor.session.scene().objects[0].clone();
        *object.components.last_mut().unwrap() = script(Some(asset_id.clone()));
        editor.commit_inspector_objects(vec![object]).unwrap();
        assert_eq!(editor.session.scene().materials[&asset_id], rust);
        assert!(
            rot_scene::material_script::script_materials(editor.session.scene()).contains(&&rust)
        );
        let revision = editor.session.revision();
        editor.session.undo(revision).unwrap();
        assert!(editor.session.scene().materials.is_empty());
        assert!(matches!(
            &editor.session.scene().objects[0].components.last().unwrap().kind,
            Component::Script { binding, .. }
                if binding.properties["damaged"] == PropertyValue::AssetRef(None)
        ));
    }
}
