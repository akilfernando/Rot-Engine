//! One accepted GLB source generation is authoritative for all of its subresources.
use super::{glb::DecodedModel, *};
use std::{borrow::Cow, cell::RefCell};

const ACCEPTED_DIRECTORY: &str = ".rot-models";

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
}

fn validate_glb_path(source: &str) -> Result<(), AssetError> {
    validate_project_relative(source)?;
    let ext = Path::new(source).extension().and_then(|ext| ext.to_str());
    if !matches!(ext, Some("glb" | "gltf" | "fbx")) {
        return Err(error(
            "static model import requires a project-relative .glb, .gltf or .fbx file",
        ));
    }
    Ok(())
}

fn accepted_directory(root: &Path) -> Result<PathBuf, AssetError> {
    let directory = root.join(ACCEPTED_DIRECTORY);
    reject_symlink(&directory)?;
    Ok(directory)
}

fn generation_path(directory: &Path, hash: &str) -> PathBuf {
    debug_assert!(valid_hash(hash));
    directory.join(format!("{hash}.glb"))
}

fn resource_path(source: &str, uri: &str, image: bool) -> Result<String, AssetError> {
    validate_project_relative(uri)?;
    if uri.contains([':', '%', '?', '#']) {
        return Err(error(
            "GLB external resources require a relative path without URI schemes or queries",
        ));
    }
    if image {
        let ext = Path::new(uri)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);
        if !matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg")) {
            return Err(error(
                "GLB external images require a relative PNG or JPEG path",
            ));
        }
    }
    let path = source
        .rsplit_once('/')
        .map_or_else(|| uri.to_owned(), |(folder, _)| format!("{folder}/{uri}"));
    validate_project_relative(&path)?;
    Ok(path)
}

fn model_source_limit(source: &str) -> usize {
    if source.ends_with(".gltf") {
        glb::MAX_JSON_BYTES
    } else {
        MAX_GLB_SOURCE_BYTES
    }
}

fn validate_model_source(source: &str, bytes: &[u8]) -> Result<(), AssetError> {
    validate_glb_path(source)?;
    if bytes.len() > model_source_limit(source) {
        return Err(error(format!(
            "{source:?} exceeds the model source size limit"
        )));
    }
    Ok(())
}

fn pack_candidate<'a>(
    source: &str,
    bytes: &'a [u8],
    read_resource: impl Fn(&str, bool) -> Result<Vec<u8>, AssetError>,
) -> Result<Cow<'a, [u8]>, AssetError> {
    if fbx::is_fbx(source) {
        fbx::convert(bytes, &|name| read_resource(name, true))
            .map(Cow::Owned)
            .map_err(|e| error(format!("{source}: {e}")))
    } else if source.ends_with(".gltf") {
        glb::pack_gltf(
            bytes,
            |uri| read_resource(uri, false),
            |uri| read_resource(uri, true),
        )
        .map(Cow::Owned)
    } else {
        let embedded = glb::embed_external_images(bytes, |uri| read_resource(uri, true))?;
        Ok(embedded.map_or(Cow::Borrowed(bytes), Cow::Owned))
    }
}

pub(super) fn read_candidate(root: &Path, source: &str) -> Result<Vec<u8>, AssetError> {
    validate_glb_path(source)?;
    let path = confined_path(root, source, false)?;
    let bytes = read_bounded(&path, model_source_limit(source))?;
    let candidate = pack_candidate(source, &bytes, |uri, image| {
        let path = resource_path(source, uri, image)?;
        let limit = if image {
            MAX_TEXTURE_SOURCE_BYTES
        } else {
            MAX_GLB_SOURCE_BYTES
        };
        read_bounded(&confined_path(root, &path, false)?, limit)
    })?;
    Ok(match candidate {
        Cow::Borrowed(_) => bytes,
        Cow::Owned(packed) => packed,
    })
}

/// Return the paths a model can load relative to its project-relative source.
/// The supplied bytes are the only input read. FBX returns every supported
/// fallback path, including ones that currently have no file.
pub fn model_resource_paths(source: &str, bytes: &[u8]) -> Result<Vec<String>, AssetError> {
    validate_model_source(source, bytes)?;
    let mut paths = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |path: String| {
        if seen.insert(path.clone()) {
            paths.push(path);
        }
    };
    if fbx::is_fbx(source) {
        fbx::visit_resource_names(bytes, |name| {
            if let Ok(path) = resource_path(source, name, true) {
                add(path);
            }
            Ok(())
        })?;
    } else {
        glb::visit_resource_uris(bytes, source.ends_with(".gltf"), |uri, image| {
            add(resource_path(source, uri, image)?);
            Ok(())
        })?;
    }
    Ok(paths)
}

fn external_model_resource(path: &str) -> AssetError {
    error(format!("model uses external resource {path:?}"))
}

/// Return the catalog digest of a self-contained model from supplied bytes.
/// The digest covers the packed generation for FBX, JSON glTF and GLB data URIs.
/// For comparison with a previously imported generation only. Import still
/// has to validate the model contents before they enter the catalog.
pub fn self_contained_model_hash(source: &str, bytes: &[u8]) -> Result<String, AssetError> {
    validate_model_source(source, bytes)?;
    let external = RefCell::new(None);
    let candidate = pack_candidate(source, bytes, |uri, image| {
        let path = resource_path(source, uri, image)?;
        // FBX reports a failed lookup as an omitted texture and continues.
        external.borrow_mut().get_or_insert_with(|| path.clone());
        Err(external_model_resource(&path))
    });
    if let Some(path) = external.into_inner() {
        return Err(external_model_resource(&path));
    }
    // Compare with the already validated catalog generation. Decoding the
    // same meshes and allocating their textures again would not change it.
    Ok(digest(&candidate?))
}

fn old_omitted_roughness(info: &ModelInfo, material: &str) -> bool {
    material_warning(info, material, "metallic-roughness map omitted")
}

fn material_warning(info: &ModelInfo, material: &str, expected: &str) -> bool {
    info.warnings.iter().any(|warning| {
        warning
            .strip_prefix(material)
            .and_then(|warning| warning.strip_prefix(": "))
            .is_some_and(|details| details.split(", ").any(|part| part == expected))
    })
}

pub(crate) fn same_material_structure(old: &ModelInfo, new: &ModelInfo) -> bool {
    old.materials.len() == new.materials.len()
        && old
            .materials
            .iter()
            .zip(&new.materials)
            .all(|((name, prior), (next_name, next))| {
                if name != next_name {
                    return false;
                }
                if prior == next {
                    return true;
                }
                let mut upgraded = prior.clone();
                // Material shading flags do not change resources or placed copies.
                upgraded.emission_color = next.emission_color;
                upgraded.opacity = next.opacity;
                upgraded.alpha_mode = next.alpha_mode;
                upgraded.alpha_cutoff = next.alpha_cutoff;
                upgraded.double_sided = next.double_sided;
                upgraded.unlit = next.unlit;
                upgraded.emission_strength = next.emission_strength;
                upgraded.uv_tiling = next.uv_tiling;
                upgraded.uv_offset = next.uv_offset;
                upgraded.coat = next.coat;
                upgraded.coat_roughness = next.coat_roughness;
                if old.ignored_clearcoat() {
                    upgraded.coat_texture.clone_from(&next.coat_texture);
                    upgraded
                        .coat_roughness_texture
                        .clone_from(&next.coat_roughness_texture);
                    if prior.textures().next().is_none() {
                        upgraded.linear = next.linear;
                        upgraded.repeat = next.repeat;
                    }
                }
                if prior.roughness_texture.is_none()
                    && next.roughness_texture.is_some()
                    && (old_omitted_roughness(old, name)
                        || material_warning(
                            old,
                            name,
                            "roughness map omitted because its UV transform is unsupported",
                        ))
                {
                    upgraded
                        .roughness_texture
                        .clone_from(&next.roughness_texture);
                    if prior.base_color_texture.is_none() {
                        upgraded.linear = next.linear;
                        upgraded.repeat = next.repeat;
                    }
                }
                &upgraded == next
            })
}

fn old_single_sided_warning(info: &ModelInfo, name: &str) -> bool {
    info.warnings.iter().any(|warning| {
        warning
            .strip_prefix(name)
            .and_then(|details| details.strip_prefix(": "))
            .is_some_and(|details| {
                details
                    .split(", ")
                    .any(|part| part == "double-sided surface rendered single-sided")
            })
    })
}

pub(super) fn read_accepted(root: &Path, info: &ModelInfo) -> Result<DecodedModel, AssetError> {
    let cache = crate::cook_cache::CookCache(root);
    decode_generation_cached(info, &verified_generation(root, info)?, Some(&cache))
}

pub(super) fn verified_generation(root: &Path, info: &ModelInfo) -> Result<Vec<u8>, AssetError> {
    let directory = accepted_directory(root)?;
    let bytes = read_bounded(
        &generation_path(&directory, &info.hash),
        MAX_GLB_SOURCE_BYTES,
    )
    .map_err(|e| {
        error(format!(
            "model {:?} accepted GLB generation is unreadable: {e}",
            info.id
        ))
    })?;
    if digest(&bytes) != info.hash {
        return Err(error(format!(
            "model {:?} accepted GLB generation hash mismatch",
            info.id
        )));
    }
    Ok(bytes)
}

/// Multiply a decoded model's vertex positions, node translations, inverse
/// bind matrix translations and animated translations by its Import Scale.
/// A uniform scale conjugates every node transform, so rotations, node
/// scales, normals and skin weights keep their values and a skinned clip
/// poses the same shape at the new size.
pub(super) fn apply_import_scale(
    decoded: &mut DecodedModel,
    scale: Option<ImportScale>,
) -> Result<(), AssetError> {
    let factor = ImportScale::factor(scale);
    decoded.info.import_scale = scale;
    if factor == 1.0 {
        return Ok(());
    }
    if let Some(scale) = scale {
        scale.validate()?;
    }
    for node in decoded.info.nodes.values_mut() {
        node.translation = node.translation.map(|value| value * factor);
        if !node.translation.iter().all(|value| value.abs() <= 10_000.0) {
            return Err(error(
                "Import Scale moves a node beyond 10000 units; choose a smaller scale.",
            ));
        }
    }
    for skin in &mut decoded.info.skins {
        for matrix in &mut skin.inverse_bind_matrices {
            for value in &mut matrix[12..15] {
                *value *= factor;
            }
        }
    }
    for resource in decoded.resources.values_mut() {
        if let Payload::Mesh(mesh) = &mut resource.payload {
            scale_mesh(mesh, scale);
        }
    }
    for payload in decoded.clips.values_mut() {
        let mut clip: serde_json::Value = serde_json::from_slice(payload)?;
        if let Some(tracks) = clip
            .get_mut("tracks")
            .and_then(|tracks| tracks.as_array_mut())
        {
            for track in tracks {
                if track.get("property").and_then(|value| value.as_str()) != Some("translation") {
                    continue;
                }
                let Some(values) = track
                    .get_mut("values")
                    .and_then(|values| values.as_array_mut())
                else {
                    continue;
                };
                for key in values.iter_mut().filter_map(|key| key.as_array_mut()) {
                    for component in key.iter_mut() {
                        let value = component
                            .as_f64()
                            .ok_or_else(|| error("clip translation is not a number"))?;
                        *component = serde_json::json!((value as f32) * factor);
                    }
                }
            }
        }
        *payload = serde_json::to_vec(&clip)?;
    }
    Ok(())
}

/// Accept `decoded` as an older importer would have.
#[cfg(test)]
pub(super) fn publish_for_test(store: &mut AssetStore, bytes: Vec<u8>, decoded: DecodedModel) {
    let mut registry = store.registry.clone();
    let info = decoded.info.clone();
    registry.models.insert(info.id.clone(), info);
    let registry = mutations::encode_registry(registry).unwrap();
    let candidate = PreparedModel {
        bytes,
        decoded,
        registry: Some(registry),
    };
    store
        .publish_model_if(candidate, &mut false, || true)
        .unwrap();
}

#[cfg(test)]
pub(super) fn decode_generation(
    info: &ModelInfo,
    bytes: &[u8],
) -> Result<DecodedModel, AssetError> {
    decode_generation_cached(info, bytes, None)
}

/// Decode an accepted generation, reading generated LODs from `cache` when
/// it holds them.
pub(super) fn decode_generation_cached(
    info: &ModelInfo,
    bytes: &[u8],
    cache: Option<&crate::cook_cache::CookCache<'_>>,
) -> Result<DecodedModel, AssetError> {
    // Old accepted catalogs recorded exact scalar-only warnings. Recreate
    // their original interpretation until a Refresh publishes the new one.
    let omitted = info
        .materials
        .keys()
        .any(|name| old_omitted_roughness(info, name));
    let packed_roughness = !omitted
        || info
            .materials
            .values()
            .any(|material| material.roughness_texture.is_some());
    let place_spots = !info.warnings.iter().any(|warning| {
        warning.starts_with("Light ")
            && warning.ends_with(": Skipped spot light. Its node is kept.")
    });
    let place_orthographic = !info.warnings.iter().any(|warning| {
        warning.starts_with("GLB camera ") && warning.ends_with(": skipped orthographic lens.")
    });
    let emission = !info.materials.keys().any(|name| {
        info.warnings.iter().any(|warning| {
            warning
                .strip_prefix(name)
                .and_then(|warning| warning.strip_prefix(": "))
                .is_some_and(|details| {
                    details.split(", ").any(|part| {
                        matches!(part, "emissive factor omitted" | "emissive map omitted")
                    })
                })
        })
    });
    let double_sided = info
        .materials
        .values()
        .any(|material| material.double_sided)
        || !info
            .materials
            .keys()
            .any(|name| old_single_sided_warning(info, name));
    let uv_transforms = !info.materials.keys().any(|name| {
        material_warning(info, name, "base color UV transform omitted")
            || material_warning(
                info,
                name,
                "roughness map omitted because its UV transform is unsupported",
            )
    });
    let pbr_maps = info.materials.values().any(|material| {
        material.metallic != 0.0
            || material.normal_scale != 1.0
            || material.occlusion_strength != 1.0
            || material.metallic_texture.is_some()
            || material.normal_texture.is_some()
            || material.emissive_texture.is_some()
            || material.occlusion_texture.is_some()
    }) || (packed_roughness
        && emission
        && double_sided
        && uv_transforms
        && !info.materials.keys().any(|name| {
            material_warning(info, name, "metallic factor rendered as dielectric")
                || material_warning(info, name, "metallic-roughness blue channel omitted")
                || material_warning(info, name, "metallic-roughness map omitted")
                || material_warning(info, name, "normal map omitted")
                || material_warning(info, name, "occlusion map omitted")
                || material_warning(info, name, "emissive map omitted")
                || material_warning(info, name, "emissive texture unsupported (black fallback)")
        }));
    let alpha_transparency = info.materials.values().any(|material| {
        material.opacity != 1.0
            || material.alpha_mode != glb::ModelAlphaMode::Opaque
            || material.alpha_cutoff != 0.5
    }) || (pbr_maps
        && !info
            .materials
            .keys()
            .any(|name| material_warning(info, name, "alpha rendered opaque")));
    let skeletal_skinning = !info
        .warnings
        .iter()
        .any(|warning| warning == "Skeletal skinning omitted; meshes imported in bind pose.");
    let decoded = glb::decode_accepted(
        &info.id,
        &info.source,
        bytes,
        glb::ImportFeatures {
            packed_roughness,
            pbr_maps,
            alpha_transparency,
            place_spots,
            place_orthographic,
            emission,
            double_sided,
            uv_transforms,
            skeletal_skinning,
            vertex_colors: !info.omitted_vertex_colors(),
            unlit_materials: !info.ignored_unlit_materials(),
            emissive_strength: !info.ignored_emissive_strength(),
            clearcoat: !info.ignored_clearcoat(),
            blend_shapes: !info.omitted_blend_shapes(),
        },
    )?;
    let mut decoded = decoded;
    apply_import_scale(&mut decoded, info.import_scale)?;
    crate::glb_lod::apply_lods(&mut decoded, &info.lods, cache)?;
    // Retargeted copies are baked from other models once every model is
    // restored; the generation holds only the model's own clips.
    decoded.info.retarget_from.clone_from(&info.retarget_from);
    decoded.info.humanoid.clone_from(&info.humanoid);
    if decoded.info != *info.without_copies() {
        return Err(error(format!(
            "model {:?} accepted GLB structure does not match its catalog",
            info.id
        )));
    }
    Ok(decoded)
}

impl Registry {
    pub(super) fn has_asset_id(&self, id: &str) -> bool {
        self.assets.contains_key(id)
            || self.models.contains_key(id)
            || self.model_resource(id).is_some()
            || self.model_clip(id).is_some()
    }

    pub(super) fn model_clip(&self, id: &str) -> Option<(&ModelInfo, &str)> {
        self.models.values().find_map(|model| {
            model
                .clips
                .iter()
                .find(|(_, clip)| clip.id == id)
                .map(|(name, _)| (model, name.as_str()))
        })
    }

    pub(super) fn model_resource(&self, id: &str) -> Option<(&ModelInfo, AssetKind)> {
        self.models.values().find_map(|model| {
            model
                .resources()
                .find(|(resource, _)| *resource == id)
                .map(|(_, kind)| (model, kind))
        })
    }

    pub(super) fn validate_models(&self) -> Result<(), AssetError> {
        let mut ids: BTreeSet<_> = self.assets.keys().map(String::as_str).collect();
        let mut sources = BTreeSet::new();
        for (id, model) in &self.models {
            validate_id(id)?;
            validate_glb_path(&model.source)?;
            let source_nodes = model
                .nodes
                .keys()
                .filter(|path| !ModelInfo::is_primitive_path(path))
                .count();
            if !valid_hash(&model.hash)
                || &model.id != id
                || !ids.insert(id)
                || !sources.insert(&model.source)
                || model.warnings.len() > MAX_MODEL_ITEMS * 3 + 3
                || model.warnings.iter().any(|message| {
                    message.is_empty()
                        || message.len() > 512
                        || message.chars().any(char::is_control)
                })
                || source_nodes == 0
                || source_nodes > MAX_MODEL_ITEMS
                || model.nodes.len() - source_nodes > MAX_MODEL_ITEMS
            {
                return Err(error("invalid or duplicate static model catalog identity"));
            }
            if model.nodes.iter().any(|(path, node)| {
                node.light
                    .is_some_and(|light| ModelInfo::is_primitive_path(path) || !light.is_valid())
            }) {
                return Err(error("invalid static model light catalog entry"));
            }
            if model.nodes.iter().any(|(path, node)| {
                node.camera
                    .is_some_and(|camera| ModelInfo::is_primitive_path(path) || !camera.is_valid())
            }) {
                return Err(error("invalid static model camera catalog entry"));
            }
            if model.materials.values().any(|material| {
                !material
                    .emission_color
                    .into_iter()
                    .all(|value| (0.0..=1.0).contains(&value))
            }) {
                return Err(error("invalid static model emission color"));
            }
            if model.materials.values().any(|material| {
                !(0.0..=glb::MAX_EMISSION_STRENGTH).contains(&material.emission_strength)
            }) {
                return Err(error("invalid static model emission strength"));
            }
            if model.materials.values().any(|material| {
                [material.coat, material.coat_roughness]
                    .into_iter()
                    .any(|value| !(0.0..=1.0).contains(&value))
            }) {
                return Err(error("invalid static model coat"));
            }
            if model.materials.values().any(|material| {
                !material
                    .uv_tiling
                    .iter()
                    .chain(&material.uv_offset)
                    .all(|value| value.is_finite())
            }) {
                return Err(error("invalid static model UV transform"));
            }
            if model.nodes.values().any(|node| {
                node.shape_weights.iter().any(|(name, weight)| {
                    !crate::valid_shape_name(name) || !(0.0..=1.0).contains(weight)
                })
            }) {
                return Err(error("invalid static model blend shape weights"));
            }
            crate::validate_lods(&model.lods)?;
            if model.nodes.values().any(|node| {
                node.lod_mesh_ids.len() > model.lods.len()
                    || !node.lod_mesh_ids.is_empty()
                        && (node.mesh_id.is_none() || node.skin.is_some())
            }) {
                return Err(error("invalid static model LOD catalog entry"));
            }
            for (resource, _) in model.resources() {
                validate_id(resource)?;
                if !ids.insert(resource) {
                    return Err(error("duplicate static model resource ID"));
                }
            }
            crate::glb_retarget::validate_retarget_from(id, &model.retarget_from)?;
            if model.clips.len() > glb::MAX_MODEL_CLIPS {
                return Err(error(format!(
                    "static model exceeds {} animation clips",
                    glb::MAX_MODEL_CLIPS
                )));
            }
            for (name, clip) in &model.clips {
                validate_id(&clip.id)?;
                if clip.id != glb::resource_id(id, "clip", name)
                    || !ids.insert(&clip.id)
                    || clip.targets.is_empty() && clip.shapes.is_empty()
                    || !(clip.duration > 0. && clip.duration.is_finite())
                    || clip.targets.windows(2).any(|pair| pair[0] >= pair[1])
                    || clip
                        .targets
                        .iter()
                        .any(|target| !model.nodes.contains_key(&target.node))
                    || clip.shapes.windows(2).any(|pair| pair[0] >= pair[1])
                    || clip
                        .shapes
                        .iter()
                        .any(|node| !model.nodes.contains_key(node))
                {
                    return Err(error("invalid static model animation clip catalog entry"));
                }
            }
            if model.skins.len() > MAX_MODEL_ITEMS
                || model.skins.iter().any(|skin| {
                    skin.joints.is_empty()
                        || skin.joints.len() > MAX_SKIN_JOINTS
                        || skin.inverse_bind_matrices.len() != skin.joints.len()
                        || skin.joints.iter().any(|j| !model.nodes.contains_key(j))
                        || skin
                            .skeleton
                            .as_deref()
                            .is_some_and(|s| !model.nodes.contains_key(s))
                        || skin
                            .inverse_bind_matrices
                            .iter()
                            .flatten()
                            .any(|v| !v.is_finite())
                })
                || model
                    .nodes
                    .values()
                    .any(|n| n.skin.is_some_and(|s| s >= model.skins.len()))
            {
                return Err(error("invalid static model skin catalog entry"));
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct PreparedModel {
    bytes: Vec<u8>,
    decoded: DecodedModel,
    registry: Option<mutations::PreparedRegistry>,
}

impl AssetStore {
    /// Last accepted definitions and stable resource IDs in named-path order.
    pub fn model(&self, id: &str) -> Option<&ModelInfo> {
        self.registry.models.get(id)
    }

    pub fn models(&self) -> impl ExactSizeIterator<Item = &ModelInfo> {
        self.registry.models.values()
    }

    /// Accepted `rot-clip` payload for one model clip resource ID.
    pub fn clip(&self, id: &str) -> Option<&Arc<Vec<u8>>> {
        self.clips.get(id)
    }

    /// Cheap shared snapshot of every accepted clip payload.
    pub fn clip_snapshots(&self) -> BTreeMap<String, Arc<Vec<u8>>> {
        self.clips.clone()
    }

    /// Model ID and clip name owning a clip resource ID.
    pub fn clip_owner(&self, id: &str) -> Option<(&ModelInfo, &str)> {
        self.registry.model_clip(id)
    }

    /// The accepted model that owns an exact generated mesh resource ID.
    pub fn model_mesh_owner(&self, id: &str) -> Option<&ModelInfo> {
        let (model, kind) = self.registry.model_resource(id)?;
        (kind == AssetKind::Mesh).then_some(model)
    }

    pub fn model_texture(&self, id: &str) -> Option<(&ModelInfo, TextureRole)> {
        let (model, kind) = self.registry.model_resource(id)?;
        if kind != AssetKind::Texture {
            return None;
        }
        model.materials.values().find_map(|material| {
            material
                .textures()
                .find(|&(_, texture)| texture == id)
                .map(|(role, _)| (model, role))
        })
    }

    pub fn import_glb_at(
        &mut self,
        expected: u64,
        id: &str,
        source: &str,
    ) -> Result<ModelInfo, AssetError> {
        self.apply_model_sync(
            expected,
            AssetMutation::ImportGlb {
                id: id.into(),
                source: source.into(),
            },
        )
    }

    pub fn refresh_glb_at(&mut self, expected: u64, id: &str) -> Result<ModelInfo, AssetError> {
        self.apply_model_sync(expected, AssetMutation::RefreshGlb { id: id.into() })
    }

    fn apply_model_sync(
        &mut self,
        expected: u64,
        mutation: AssetMutation,
    ) -> Result<ModelInfo, AssetError> {
        match self.apply_sync(expected, mutation)? {
            AssetOutcome::Model(info) => Ok(*info),
            AssetOutcome::Asset(_) => Err(error("expected a static GLB model outcome")),
        }
    }

    /// The accepted model imported from `source`, if any.
    pub fn imported_model(&self, source: &str) -> Option<&ModelInfo> {
        self.registry
            .models
            .values()
            .find(|model| model.source == source)
    }

    pub(super) fn validate_model_request(
        &self,
        id: &str,
        source: Option<&str>,
    ) -> Result<(), AssetError> {
        validate_id(id)?;
        if let Some(source) = source {
            validate_glb_path(source)?;
            if let Some(model) = self.imported_model(source) {
                return Err(error(format!(
                    "{source} is already imported as model {:?}; it is ready to place. Use Refresh to reimport it",
                    model.id
                )));
            }
            if self.registry.has_asset_id(id) {
                return Err(error(format!("asset ID {id:?} already exists")));
            }
        } else if !self.registry.models.contains_key(id) {
            return Err(error(format!("unknown GLB model ID {id:?}")));
        }
        Ok(())
    }

    pub(super) fn prepare_model(
        &self,
        id: &str,
        source: &str,
        chosen: Option<&crate::project_files::Metadata>,
    ) -> Result<PreparedModel, AssetError> {
        let prior = self.registry.models.get(id);
        let bytes = read_candidate(&self.root, source)?;
        let mut decoded = glb::decode(id, source, &bytes)?;
        // A new import may have settings its sidecar will only get with it.
        let (scale, lods, retarget_from, humanoid) = match chosen {
            Some(entry) => entry.clone().model_settings(),
            None => {
                let (retarget_from, humanoid) = self.sidecar_retarget(id, source)?;
                (
                    self.sidecar_import_scale(id, source)?,
                    self.sidecar_lods(id, source)?,
                    retarget_from,
                    humanoid,
                )
            }
        };
        apply_import_scale(&mut decoded, scale)?;
        crate::glb_lod::apply_lods(
            &mut decoded,
            &lods,
            Some(&crate::cook_cache::CookCache(&self.root)),
        )?;
        (decoded.info.retarget_from, decoded.info.humanoid) = (retarget_from, humanoid);
        let copies =
            crate::glb_retarget::bake_copies(&mut decoded.info, &self.registry.models, &self.clips);
        decoded.clips.extend(copies);
        if let Some(prior) = prior {
            // A new Import Scale moves every node by the same ratio.
            let ratio = ImportScale::factor(decoded.info.import_scale)
                / ImportScale::factor(prior.import_scale);
            let same_nodes = decoded.info.nodes.len() == prior.nodes.len()
                && decoded.info.nodes.iter().zip(&prior.nodes).all(
                    |((path, next), (old_path, old))| {
                        path == old_path
                            && if ratio == 1.0 {
                                next.same_placement_structure(old)
                            } else {
                                let mut moved = old.clone();
                                moved.translation = next.translation;
                                next.same_placement_structure(&moved)
                                    && next.translation.iter().zip(old.translation).all(
                                        |(new, old)| {
                                            (new - old * ratio).abs()
                                                <= 1e-4 * (1.0 + (old * ratio).abs())
                                        },
                                    )
                            }
                    },
                );
            if !same_nodes || !same_material_structure(prior, &decoded.info) {
                return Err(error("GLB structure changed (named paths, local transforms, material assignments or settings); import as a fresh model"));
            }
            if !decoded.info.same_clip_structure(prior) {
                return Err(error("GLB animation structure changed (clip names or animated node properties); import as a fresh model. Refresh accepts changed key times and values only"));
            }
        }
        let mut next = self.registry.clone();
        next.models.insert(id.into(), decoded.info.clone());
        next.validate_models()?;
        self.check_model_budget(&decoded)?;
        let changed = prior != Some(&decoded.info);
        let registry = changed
            .then(|| mutations::encode_registry(next))
            .transpose()?;
        Ok(PreparedModel {
            bytes,
            decoded,
            registry,
        })
    }

    /// Publication runs under the existing exact-catalog lock.
    pub(super) fn publish_model_if(
        &mut self,
        candidate: PreparedModel,
        catalog_published: &mut bool,
        active: impl Fn() -> bool,
    ) -> Result<ModelInfo, AssetError> {
        self.publish_model_with_registry(
            candidate,
            catalog_published,
            |root, destination, bytes| {
                if !active() {
                    return Err(error("Project closed during model preparation."));
                }
                atomic_write(root, destination, bytes)
            },
        )
    }

    fn publish_model_with_registry(
        &mut self,
        candidate: PreparedModel,
        catalog_published: &mut bool,
        publish_registry: impl FnOnce(&Path, &Path, &[u8]) -> Result<(), AssetError>,
    ) -> Result<ModelInfo, AssetError> {
        let PreparedModel {
            bytes,
            decoded,
            registry,
        } = candidate;
        let info = &decoded.info;
        // Generated LODs a new setting leaves out are dropped with the old catalog.
        let dropped: Vec<String> = self
            .registry
            .models
            .get(&info.id)
            .map(|old| {
                old.resources()
                    .filter(|(id, _)| !decoded.resources.contains_key(*id))
                    .map(|(id, _)| id.to_owned())
                    .collect()
            })
            .unwrap_or_default();
        // So are clip payloads, such as copies from a source no longer listed.
        let dropped_clips: Vec<String> = self
            .registry
            .models
            .get(&info.id)
            .map(|old| {
                old.clips
                    .values()
                    .filter(|clip| !decoded.clips.contains_key(&clip.id))
                    .map(|clip| clip.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        if digest(&read_candidate(&self.root, &info.source)?) != info.hash {
            return Err(error(
                "GLB source changed during preparation; inspect and retry explicitly",
            ));
        }
        let directory = accepted_directory(&self.root)?;
        if !directory.exists() {
            fs::create_dir(&directory)?;
        }
        let generation = generation_path(&directory, &info.hash);
        let retained = read_bounded(&generation, MAX_GLB_SOURCE_BYTES)
            .is_ok_and(|current| digest(&current) == info.hash);
        if !retained {
            atomic_write(&directory, &generation, &bytes)?;
            // The generation file was flushed before replacement. Windows
            // cannot fsync directory entries through std::fs::File.
            #[cfg(unix)]
            {
                File::open(&directory)?.sync_all()?;
                File::open(&self.root)?.sync_all()?;
            }
        }
        if let Some(registry) = registry {
            if let Err(failure) =
                publish_registry(&self.root, &self.root.join(REGISTRY), &registry.bytes)
            {
                if !retained
                    && !self
                        .registry
                        .models
                        .values()
                        .any(|model| model.hash == info.hash)
                {
                    let _ = fs::remove_file(generation);
                }
                return Err(failure);
            }
            #[cfg(unix)]
            let old_hash = self
                .registry
                .models
                .get(&info.id)
                .map(|model| model.hash.clone());
            self.install_registry(registry);
            *catalog_published = true;
            // Keep previous generations where the registry directory entry
            // cannot be flushed before discarding the old reference.
            #[cfg(unix)]
            if let Some(old_hash) = old_hash {
                let durable = File::open(&self.root)
                    .and_then(|dir| dir.sync_all())
                    .is_ok();
                if durable
                    && !self
                        .registry
                        .models
                        .values()
                        .any(|model| model.hash == old_hash)
                {
                    let _ = fs::remove_file(generation_path(&directory, &old_hash));
                }
            }
        }
        for id in dropped {
            self.meshes.remove(&id);
            self.textures.remove(&id);
        }
        for id in dropped_clips {
            self.clips.remove(&id);
        }
        let id = decoded.info.id.clone();
        let info = self.install_model(decoded);
        // Models that take this one's clips get fresh copies.
        self.rebake_copies(|model| model.retarget_from.contains(&id));
        Ok(info)
    }

    pub(super) fn restore_models(&mut self) -> Result<(), AssetError> {
        for info in self.registry.models.clone().values() {
            let decoded = read_accepted(&self.root, info)?;
            self.check_model_budget(&decoded)?;
            self.install_model(decoded);
        }
        // Copies read other models, so they follow once all are restored.
        self.rebake_copies(|_| true);
        Ok(())
    }

    /// Bake again, in memory, the retargeted copies of the models `which`
    /// picks. A source that is missing or does not map leaves its target
    /// without copies and says why in `retarget_problems`.
    fn rebake_copies(&mut self, which: impl Fn(&ModelInfo) -> bool) {
        let targets: Vec<String> = self
            .registry
            .models
            .values()
            .filter(|model| {
                (!model.retarget_from.is_empty() || !model.retarget_problems.is_empty())
                    && which(model)
            })
            .map(|model| model.id.clone())
            .collect();
        for id in targets {
            let mut info = self.registry.models[&id].clone();
            for clip in info.clips.values().filter(|clip| clip.from.is_some()) {
                self.clips.remove(&clip.id);
            }
            let baked =
                crate::glb_retarget::bake_copies(&mut info, &self.registry.models, &self.clips);
            for (clip, bytes) in baked {
                self.clips.insert(clip, Arc::new(bytes));
            }
            self.registry.models.insert(id, info);
        }
    }

    fn install_model(&mut self, model: DecodedModel) -> ModelInfo {
        for (id, resource) in model.resources {
            self.install_payload(&id, resource.payload);
        }
        for (id, bytes) in model.clips {
            self.clips.insert(id, Arc::new(bytes));
        }
        model.info
    }

    fn check_model_budget(&self, model: &DecodedModel) -> Result<(), AssetError> {
        let over_budget =
            || error("GLB resources exceed the project's aggregate mesh or texture payload limits");
        let mut mesh_bytes = self
            .meshes
            .iter()
            .filter(|(id, _)| !model.resources.contains_key(*id))
            .map(|(_, mesh)| mesh.payload_bytes())
            .try_fold(0, |total, bytes| {
                checked_payload_bytes(total, bytes, MAX_RESOLVED_BYTES)
            })
            .ok_or_else(over_budget)?;
        let mut texture_bytes = self
            .textures
            .iter()
            .filter(|(id, _)| !model.resources.contains_key(*id))
            .map(|(_, texture)| texture.payload_bytes())
            .try_fold(0, |total, bytes| {
                checked_payload_bytes(total, bytes, MAX_TEXTURE_RESOLVED_BYTES)
            })
            .ok_or_else(over_budget)?;
        for resource in model.resources.values() {
            let (total, bytes, limit) = match &resource.payload {
                Payload::Mesh(mesh) => (&mut mesh_bytes, mesh.payload_bytes(), MAX_RESOLVED_BYTES),
                Payload::Texture(texture) => (
                    &mut texture_bytes,
                    texture.payload_bytes(),
                    MAX_TEXTURE_RESOLVED_BYTES,
                ),
                Payload::Sound(_) | Payload::Script(_) => {
                    return Err(error("GLB cannot own external source assets"))
                }
            };
            *total = checked_payload_bytes(*total, bytes, limit).ok_or_else(over_budget)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emissive_strength_upgrades_on_same_byte_reimport_and_keeps_resources() {
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let fixture = include_bytes!("../../../examples/vertex-colors/EmissiveSign.gltf");
        fs::write(root.path().join("sign.gltf"), fixture).unwrap();
        let bytes = glb::pack_gltf(fixture, |_| unreachable!(), |_| unreachable!()).unwrap();
        let decoded = glb::decode_accepted(
            "sign",
            "sign.gltf",
            &bytes,
            glb::ImportFeatures {
                emissive_strength: false,
                ..glb::ImportFeatures::CURRENT
            },
        )
        .unwrap();
        let previous = decoded.info.clone();
        assert!(previous.ignored_emissive_strength());
        let mut registry = store.registry.clone();
        registry.models.insert("sign".into(), previous.clone());
        let registry = mutations::encode_registry(registry).unwrap();
        let mut published = false;
        store
            .publish_model_if(
                PreparedModel {
                    bytes,
                    decoded,
                    registry: Some(registry),
                },
                &mut published,
                || true,
            )
            .unwrap();
        drop(store);

        let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("sign"), Some(&previous));
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        let upgraded = reopened
            .refresh_glb_at(reopened.revision(), "sign")
            .unwrap();
        assert_eq!(upgraded.hash, previous.hash);
        assert_eq!(upgraded.nodes, previous.nodes);
        assert_eq!(upgraded.warnings, Vec::<String>::new());
        assert_eq!(upgraded.materials["Neon"].emission_strength, 4.0);
        assert_eq!(
            upgraded.resources().collect::<Vec<_>>(),
            previous.resources().collect::<Vec<_>>()
        );
        drop(reopened);

        // A stored strength outside the safety range is refused on open.
        let path = root.path().join(REGISTRY);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"emission_strength\": 4.0"));
        fs::write(
            &path,
            text.replace(
                "\"emission_strength\": 4.0",
                "\"emission_strength\": 4000.0",
            ),
        )
        .unwrap();
        assert!(AssetStore::open(root.path()).is_err());
    }

    #[test]
    fn unlit_marker_upgrades_on_same_byte_reimport_and_keeps_resources() {
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let fixture = include_bytes!("../../../examples/vertex-colors/UnlitPaint.gltf");
        let source = root.path().join("sign.gltf");
        fs::write(&source, fixture).unwrap();
        let bytes = glb::pack_gltf(fixture, |_| unreachable!(), |_| unreachable!()).unwrap();
        let decoded = glb::decode_accepted(
            "sign",
            "sign.gltf",
            &bytes,
            glb::ImportFeatures {
                unlit_materials: false,
                ..glb::ImportFeatures::CURRENT
            },
        )
        .unwrap();
        let previous = decoded.info.clone();
        assert!(previous.ignored_unlit_materials());
        let mut registry = store.registry.clone();
        registry.models.insert("sign".into(), previous.clone());
        let registry = mutations::encode_registry(registry).unwrap();
        let mut published = false;
        store
            .publish_model_if(
                PreparedModel {
                    bytes,
                    decoded,
                    registry: Some(registry),
                },
                &mut published,
                || true,
            )
            .unwrap();
        drop(store);

        // A normal open replays the old Lit reading and rewrites nothing.
        let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("sign"), Some(&previous));
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        let texture = previous.materials["Painted Sign"]
            .base_color_texture
            .clone()
            .unwrap();
        assert!(reopened.texture(&texture).is_some());

        let upgraded = reopened
            .refresh_glb_at(reopened.revision(), "sign")
            .unwrap();
        assert_eq!(upgraded.hash, previous.hash);
        assert_eq!(upgraded.nodes, previous.nodes);
        assert_eq!(upgraded.warnings, Vec::<String>::new());
        assert!(upgraded.materials["Painted Sign"].unlit);
        assert!(!upgraded.materials["Plaster"].unlit);
        assert_eq!(
            upgraded.materials["Painted Sign"].base_color_texture,
            Some(texture.clone())
        );
        assert_eq!(
            upgraded.resources().collect::<Vec<_>>(),
            previous.resources().collect::<Vec<_>>()
        );

        // A refresh that fails keeps the last accepted generation.
        let mut broken: serde_json::Value = serde_json::from_slice(fixture).unwrap();
        broken["materials"][0]["extensions"]["KHR_materials_unlit"] = serde_json::json!(null);
        fs::write(&source, serde_json::to_vec(&broken).unwrap()).unwrap();
        let failure = reopened
            .refresh_glb_at(reopened.revision(), "sign")
            .unwrap_err();
        assert!(failure.to_string().contains("marker must be an object"));
        assert_eq!(reopened.model("sign"), Some(&upgraded));
        drop(reopened);
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("sign"), Some(&upgraded));
        assert!(reopened.texture(&texture).is_some());
    }

    #[test]
    fn vertex_colors_upgrade_same_bytes_with_old_cooked_mesh_present() {
        use crate::cook_cache::CookCache;
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let fixture = include_bytes!("../../../examples/vertex-colors/VertexPaint.gltf");
        let source = root.path().join("paint.gltf");
        fs::write(&source, fixture).unwrap();
        let bytes = glb::pack_gltf(fixture, |_| unreachable!(), |_| unreachable!()).unwrap();
        let decoded = glb::decode_accepted(
            "paint",
            "paint.gltf",
            &bytes,
            glb::ImportFeatures {
                vertex_colors: false,
                ..glb::ImportFeatures::CURRENT
            },
        )
        .unwrap();
        let previous = decoded.info.clone();
        assert!(previous.omitted_vertex_colors());
        let mesh_id = previous.nodes["VertexPaint"].mesh_id.clone().unwrap();
        let mut registry = store.registry.clone();
        registry.models.insert("paint".into(), previous.clone());
        let registry = mutations::encode_registry(registry).unwrap();
        let mut published = false;
        store
            .publish_model_if(
                PreparedModel {
                    bytes,
                    decoded,
                    registry: Some(registry),
                },
                &mut published,
                || true,
            )
            .unwrap();
        assert!(published);
        drop(store);

        let cache = CookCache(root.path());
        let cook = |store: &AssetStore| {
            let snapshot = store
                .export_snapshot(&BTreeSet::from([mesh_id.clone()]))
                .unwrap();
            let mut package = None;
            snapshot
                .read_verified_build_payloads(&cache, |id, payload| {
                    assert_eq!(id, mesh_id);
                    let ExportPayload::Bytes(bytes) = payload else {
                        panic!("expected mesh bytes")
                    };
                    package = Some(bytes);
                    Ok(())
                })
                .unwrap();
            package.unwrap()
        };
        let unpack = |bytes: &[u8]| {
            decode_packaged_mesh(bytes, MeshNormalPolicy::AuthoredWhenComplete).unwrap()
        };
        let entry_count = || {
            fs::read_dir(root.path().join(".rot-cache/cook"))
                .unwrap()
                .count()
        };
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("paint"), Some(&previous));
        assert_eq!(reopened.mesh(&mesh_id).unwrap().colors, None);
        let white = cook(&reopened);
        assert_eq!(unpack(&white).colors, None);
        // Pin the pre-color package bytes, including the unchanged header and checksum.
        assert_eq!(
            digest(&white),
            "376524eb1350ead33af361e2379cd827df33c5ddca352c4271d0eaac26a7b129"
        );
        assert_eq!(entry_count(), 1);
        assert_eq!(cook(&reopened), white);
        assert_eq!(encode_packaged_mesh(&unpack(&white)).unwrap(), white);

        let upgraded = reopened
            .refresh_glb_at(reopened.revision(), "paint")
            .unwrap();
        assert_eq!(upgraded.hash, previous.hash);
        assert_eq!(upgraded.nodes, previous.nodes);
        assert!(!upgraded.omitted_vertex_colors());
        let colored = cook(&reopened);
        assert_eq!(entry_count(), 2);
        let colored_mesh = unpack(&colored);
        assert_eq!(
            u32::from_le_bytes(colored[12..16].try_into().unwrap()),
            (1 << 28) | 3
        );
        let expected = [[255, 24, 20, 255], [20, 255, 35, 255], [25, 40, 255, 255]]
            .map(|rgba| rgba.map(|value| value * 257));
        assert_eq!(colored_mesh.colors.as_deref(), Some(expected.as_slice()));
        assert_eq!(
            colored_mesh.payload_bytes(),
            unpack(&white).payload_bytes() + 24
        );
        assert!(decode_packaged_mesh(
            &colored[..colored.len() - 1],
            MeshNormalPolicy::AuthoredWhenComplete
        )
        .is_err());
        let mut tampered = colored.clone();
        tampered[CACHE_HEADER_BYTES + 24 * 3] ^= 1;
        assert!(decode_packaged_mesh(&tampered, MeshNormalPolicy::AuthoredWhenComplete).is_err());
        let mut incomplete = colored_mesh;
        incomplete.colors.as_mut().unwrap().pop();
        assert!(encode_packaged_mesh(&incomplete).is_err());

        drop(reopened);
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("paint"), Some(&upgraded));
        assert_eq!(cook(&reopened), colored);
        let malformed = serde_json::to_vec(&{
            let mut doc: serde_json::Value = serde_json::from_slice(fixture).unwrap();
            doc["accessors"][1]["count"] = serde_json::json!(2);
            doc
        })
        .unwrap();
        fs::write(&source, malformed).unwrap();
        assert!(reopened
            .refresh_glb_at(reopened.revision(), "paint")
            .is_err());
        assert_eq!(reopened.model("paint"), Some(&upgraded));
        assert_eq!(
            reopened.mesh(&mesh_id).unwrap().colors.as_deref(),
            Some(expected.as_slice())
        );
        assert_eq!(cook(&reopened), colored);
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("paint"), Some(&upgraded));
        assert_eq!(cook(&reopened), colored);
        assert_eq!(entry_count(), 2);
    }

    fn packed_fixture(
        pixels: &[u8; 12],
        edit: impl FnOnce(&mut serde_json::Value, &mut [u8]),
    ) -> Vec<u8> {
        use crate::fixtures::{animated_glb, pack_glb};
        use serde_json::json;
        let original = animated_glb(Default::default());
        let json_size = u32::from_le_bytes(original[12..16].try_into().unwrap()) as usize;
        let mut doc: serde_json::Value =
            serde_json::from_slice(&original[20..20 + json_size]).unwrap();
        let mut bin = original[28 + json_size..].to_vec();
        let uv_offset = bin.len();
        bin.extend(
            [0_f32, 0., 1., 0., 0., 1.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        let image_offset = bin.len();
        let mut encoded = Vec::new();
        {
            let mut png = png::Encoder::new(&mut encoded, 2, 2);
            png.set_color(png::ColorType::Rgb);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()
                .unwrap()
                .write_image_data(pixels)
                .unwrap();
        }
        doc["bufferViews"].as_array_mut().unwrap().extend([
            json!({"buffer":0,"byteOffset":uv_offset,"byteLength":24}),
            json!({"buffer":0,"byteOffset":image_offset,"byteLength":encoded.len()}),
        ]);
        doc["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":5,"componentType":5126,"count":3,"type":"VEC2"}));
        doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(5);
        doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":0});
        doc["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
            json!({"index":0});
        doc["textures"] = json!([{"source":0}]);
        doc["images"] = json!([{"bufferView":6,"mimeType":"image/png"}]);
        edit(&mut doc, &mut encoded);
        bin.extend(encoded);
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        bin.resize(bin.len().next_multiple_of(4), 0);
        pack_glb(&doc, &bin)
    }

    #[test]
    fn emissive_normal_metallic_and_occlusion_maps_import_without_fallbacks() {
        use serde_json::json;
        let bytes = packed_fixture(
            &[240, 180, 128, 240, 180, 128, 240, 180, 128, 240, 180, 128],
            |doc, _| {
                doc["materials"][0]["pbrMetallicRoughness"]["metallicFactor"] = json!(0.85);
                doc["materials"][0]["emissiveFactor"] = json!([0.25, 0.125, 0.5]);
                doc["materials"][0]["emissiveTexture"] = json!({"index":0});
                doc["materials"][0]["normalTexture"] = json!({"index":0, "scale": 1.5});
                doc["materials"][0]["occlusionTexture"] = json!({"index":0, "strength": 0.6});
            },
        );
        let decoded = glb::decode("paint", "paint.glb", &bytes).unwrap();
        let mat = &decoded.info.materials["Paint"];
        assert_eq!(mat.emission_color, [0.25, 0.125, 0.5]);
        assert!((mat.metallic - 0.85).abs() < 1e-6);
        assert!((mat.normal_scale - 1.5).abs() < 1e-6);
        assert!((mat.occlusion_strength - 0.6).abs() < 1e-6);
        assert!(mat.metallic_texture.is_some());
        assert!(mat.normal_texture.is_some());
        assert!(mat.emissive_texture.is_some());
        assert!(mat.occlusion_texture.is_some());
        assert!(
            decoded.info.warnings.is_empty(),
            "expected no PBR warnings, got: {:?}",
            decoded.info.warnings
        );
        let invalid = packed_fixture(&[240; 12], |doc, _| {
            doc["materials"][0]["emissiveFactor"] = json!([1.0000000001, 0.0, 0.0]);
        });
        assert!(glb::decode("paint", "paint.glb", &invalid).is_err());
    }

    #[test]
    fn glb_material_upgrades_preserve_old_catalog_and_exact_green_in_exports() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("paint.glb");
        let pixels = [1, 20, 122, 2, 40, 123, 3, 60, 124, 4, 80, 125];
        let bytes = packed_fixture(&pixels, |doc, _| {
            doc["materials"][0]["emissiveFactor"] = serde_json::json!([0.25, 0.125, 0.5]);
            doc["materials"][0]["doubleSided"] = serde_json::json!(true);
            doc["extensionsUsed"] = serde_json::json!(["KHR_texture_transform"]);
            let surface = &mut doc["materials"][0]["pbrMetallicRoughness"];
            for slot in ["baseColorTexture", "metallicRoughnessTexture"] {
                surface[slot]["extensions"] = serde_json::json!({
                    "KHR_texture_transform":{"scale":[2.0,-1.5],"offset":[0.25,0.125]}
                });
            }
        });
        fs::write(&source, &bytes).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let decoded = glb::decode_accepted(
            "paint",
            "paint.glb",
            &bytes,
            glb::ImportFeatures {
                packed_roughness: false,
                pbr_maps: false,
                alpha_transparency: false,
                place_spots: true,
                place_orthographic: true,
                emission: false,
                double_sided: false,
                uv_transforms: false,
                skeletal_skinning: false,
                vertex_colors: true,
                unlit_materials: true,
                emissive_strength: true,
                clearcoat: true,
                blend_shapes: true,
            },
        )
        .unwrap();
        let prior = decoded.info.clone();
        let mut registry = store.registry.clone();
        registry.models.insert("paint".into(), prior.clone());
        let registry = mutations::encode_registry(registry).unwrap();
        let mut published = false;
        store
            .publish_model_if(
                PreparedModel {
                    bytes,
                    decoded,
                    registry: Some(registry),
                },
                &mut published,
                || true,
            )
            .unwrap();
        assert!(published);
        let base_id = prior.materials["Paint"].base_color_texture.clone().unwrap();
        assert!(prior.materials["Paint"].roughness_texture.is_none());
        drop(store);

        let mut store = AssetStore::open(root.path()).unwrap();
        assert_eq!(store.model("paint"), Some(&prior));
        let accepted = store.refresh_glb_at(1, "paint").unwrap();
        assert_eq!(store.revision(), 2);
        assert_eq!(prior.materials["Paint"].emission_color, [0.0; 3]);
        assert!(!prior.materials["Paint"].double_sided);
        assert_eq!(prior.materials["Paint"].uv_tiling, [1.0; 2]);
        assert_eq!(prior.materials["Paint"].uv_offset, [0.0; 2]);
        assert_eq!(accepted.materials["Paint"].uv_tiling, [2.0, -1.5]);
        assert_eq!(accepted.materials["Paint"].uv_offset, [0.25, 0.125]);
        assert!(old_single_sided_warning(&prior, "Paint"));
        assert!(accepted.materials["Paint"].double_sided);
        assert!(!old_single_sided_warning(&accepted, "Paint"));
        assert_eq!(
            accepted.materials["Paint"].emission_color,
            [0.25, 0.125, 0.5]
        );
        assert_eq!(accepted.hash, prior.hash);
        assert_eq!(accepted.nodes, prior.nodes);
        assert_eq!(
            accepted.materials["Paint"].base_color_texture.as_ref(),
            Some(&base_id)
        );
        let roughness_id = accepted.materials["Paint"]
            .roughness_texture
            .clone()
            .unwrap();
        assert_ne!(roughness_id, base_id);
        let color = store.texture(&base_id).unwrap();
        assert_eq!(color.role, TextureRole::BaseColor);
        assert_eq!(&color.mips[0].bytes[..4], &[1, 20, 122, 255]);
        let roughness = store.texture(&roughness_id).unwrap().clone();
        assert_eq!(roughness.role, TextureRole::Roughness);
        assert_eq!(roughness.mips[0].bytes, [20, 40, 60, 80]);
        assert_eq!(roughness.mips[1].bytes, [50]);

        let export = store
            .export_snapshot(&BTreeSet::from([base_id.clone(), roughness_id.clone()]))
            .unwrap();
        assert_eq!(
            export.texture_role(&roughness_id),
            Some(TextureRole::Roughness)
        );
        assert_eq!(export.texture_role(&base_id), Some(TextureRole::BaseColor));
        let sources = export.read_sources().unwrap();
        assert_eq!(
            crate::decode_png_with_role(&sources[&roughness_id], TextureRole::Roughness).unwrap(),
            roughness
        );
        assert_eq!(export.read_sources().unwrap(), sources);
        let cache = crate::cook_cache::CookCache(root.path());
        let build = || {
            let mut built = BTreeMap::new();
            export
                .read_verified_build_payloads(&cache, |id, payload| {
                    let crate::ExportPayload::Bytes(bytes) = payload else {
                        unreachable!()
                    };
                    built.insert(id.to_owned(), bytes);
                    Ok(())
                })
                .unwrap();
            built
        };
        let built = build();
        for (id, role, format) in [
            (
                &base_id,
                TextureRole::BaseColor,
                crate::TextureFormat::Bc1Srgb,
            ),
            (
                &roughness_id,
                TextureRole::Roughness,
                crate::TextureFormat::Bc4Unorm,
            ),
        ] {
            let texture = crate::cooked_texture::decode(&built[id], role).unwrap();
            assert_eq!(texture.format, format);
            assert_eq!(
                crate::cooked_texture::pin(&built[id], role)
                    .unwrap()
                    .source_sha256(),
                crate::ResourcePin::texture(&sources[id], role).source_sha256()
            );
        }
        assert_eq!(build(), built);
        assert_eq!(
            AssetStore::open(root.path()).unwrap().model("paint"),
            Some(&accepted)
        );
        for (rotation, tex_coord, different_offset) in [
            (0.0, 0, false),
            (0.125, 0, false),
            (0.0, 1, false),
            (0.0, 0, true),
        ] {
            let required = packed_fixture(&pixels, |doc, _| {
                doc["extensionsUsed"] = serde_json::json!(["KHR_texture_transform"]);
                doc["extensionsRequired"] = doc["extensionsUsed"].clone();
                let surface = &mut doc["materials"][0]["pbrMetallicRoughness"];
                surface["baseColorTexture"]["extensions"] = serde_json::json!({
                    "KHR_texture_transform":{"offset":[0.25,0.125],"rotation":rotation,"texCoord":tex_coord}
                });
                surface["metallicRoughnessTexture"]["extensions"] = serde_json::json!({
                    "KHR_texture_transform":{"offset":[if different_offset { 0.5 } else { 0.25 },0.125]}
                });
            });
            let result = glb::decode("paint", "paint.glb", &required);
            if rotation == 0.0 && tex_coord == 0 && !different_offset {
                assert_eq!(
                    result.unwrap().info.materials["Paint"].uv_offset,
                    [0.25, 0.125]
                );
            } else {
                let Err(failure) = result else {
                    panic!("accepted unsupported required UV transform");
                };
                assert!(failure
                    .to_string()
                    .contains("required KHR_texture_transform"));
            }
        }
        let newer = [1, 80, 122, 2, 60, 123, 3, 40, 124, 4, 20, 125];
        fs::write(
            &source,
            packed_fixture(&newer, |doc, _| {
                doc["materials"][0]["emissiveFactor"] = serde_json::json!([0.25, 0.125, 0.5]);
            }),
        )
        .unwrap();
        let refreshed = store.refresh_glb_at(2, "paint").unwrap();
        let mut expected = accepted.materials;
        let paint = expected.get_mut("Paint").unwrap();
        paint.double_sided = false;
        paint.uv_tiling = [1.0; 2];
        paint.uv_offset = [0.0; 2];
        assert_eq!(refreshed.materials, expected);
        assert_eq!(
            store.texture(&roughness_id).unwrap().mips[0].bytes,
            [80, 60, 40, 20]
        );

        fs::write(&source, packed_fixture(&pixels, |_, png| png[20] ^= 1)).unwrap();
        assert!(store.refresh_glb_at(3, "paint").is_err());
        assert_eq!(store.revision(), 3);
        assert_eq!(
            AssetStore::open(root.path()).unwrap().model("paint"),
            Some(&refreshed)
        );
    }

    #[test]
    fn packed_glb_roughness_honors_its_sampler_and_skips_unrepresentable_bindings() {
        use serde_json::json;
        let pixels = [1, 20, 122, 2, 40, 123, 3, 60, 124, 4, 80, 125];
        for (mode, expected) in [
            ("roughness-only", None),
            ("incompatible", Some("different sampler from Base Color")),
            ("uv1", Some("requires TEXCOORD_0")),
            (
                "transform",
                Some("different tiling or offset from Base Color"),
            ),
        ] {
            let bytes = packed_fixture(&pixels, |doc, _| {
                doc["samplers"] =
                    json!([{"magFilter":9728,"minFilter":9984,"wrapS":33071,"wrapT":33071}]);
                doc["textures"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"source":0,"sampler":0}));
                let pbr = &mut doc["materials"][0]["pbrMetallicRoughness"];
                pbr["metallicRoughnessTexture"]["index"] = json!(1);
                match mode {
                    "roughness-only" => {
                        pbr.as_object_mut().unwrap().remove("baseColorTexture");
                    }
                    "uv1" => {
                        pbr["metallicRoughnessTexture"]["texCoord"] = json!(1);
                        doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(5);
                    }
                    "transform" => {
                        pbr["metallicRoughnessTexture"]["extensions"] =
                            json!({"KHR_texture_transform":{"offset":[0.2,0.0]}})
                    }
                    _ => {}
                }
            });
            let model = glb::decode("paint", "paint.glb", &bytes).unwrap().info;
            let material = &model.materials["Paint"];
            assert_eq!(
                material.roughness_texture.is_some(),
                expected.is_none(),
                "{mode}"
            );
            assert_eq!(
                (material.linear, material.repeat),
                (expected.is_some(), expected.is_some())
            );
            if let Some(expected) = expected {
                assert!(
                    model
                        .warnings
                        .iter()
                        .any(|warning| warning.contains(expected)),
                    "{mode} {:?}",
                    model.warnings
                );
            }
        }
    }

    fn json_only_glb(document: &serde_json::Value) -> Vec<u8> {
        let mut json = serde_json::to_vec(document).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bytes = Vec::new();
        bytes.extend(b"glTF");
        bytes.extend(2_u32.to_le_bytes());
        bytes.extend(((20 + json.len()) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes
    }

    #[test]
    fn glb_light_rig_has_no_mesh_resources_and_keeps_last_good() {
        use crate::ModelLight;
        use serde_json::json;

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("lighting.glb");
        let document = json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
            "extensionsUsed":["KHR_lights_punctual"],
            "extensions":{"KHR_lights_punctual":{"lights":[
                {"type":"point","color":[1,0.5,0.25],"intensity":100,"range":6},
                {"type":"spot","intensity":200,"range":10,
                    "spot":{"innerConeAngle":0.1,"outerConeAngle":0.5}},
                {"type":"directional","intensity":100}
            ]}},
            "nodes":[
                {"name":"Rig","children":[1,2,3],"translation":[4,2,-6]},
                {"name":"Fill","extensions":{"KHR_lights_punctual":{"light":0}}},
                {"name":"Key","translation":[1,2,3],"extensions":{"KHR_lights_punctual":{"light":1}}},
                {"name":"Sun","extensions":{"KHR_lights_punctual":{"light":2}}}
            ]
        });
        fs::write(&path, json_only_glb(&document)).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let accepted = store.import_glb_at(0, "rig", "lighting.glb").unwrap();
        assert_eq!(accepted.nodes["Rig"].translation, [4.0, 2.0, -6.0]);
        assert_eq!(accepted.nodes["Rig/Key"].parent.as_deref(), Some("Rig"));
        assert_eq!(accepted.nodes["Rig/Key"].translation, [1.0, 2.0, 3.0]);
        assert!(matches!(
            accepted.nodes["Rig/Fill"].light,
            Some(ModelLight::Point { range: 6.0, .. })
        ));
        assert!(matches!(
            accepted.nodes["Rig/Key"].light,
            Some(ModelLight::Spot { range: 10.0, .. })
        ));
        assert!(matches!(
            accepted.nodes["Rig/Sun"].light,
            Some(ModelLight::Directional { .. })
        ));
        assert!(accepted.nodes.values().all(|node| node.camera.is_none()));
        assert_eq!(accepted.resources().count(), 0);
        assert!(store.mesh_snapshots().is_empty());

        let mut embedded = document.clone();
        embedded["buffers"] = json!([{"byteLength":4}]);
        let bin = [1, 2, 3, 4];
        fs::write(&path, crate::fixtures::pack_glb(&embedded, &bin)).unwrap();
        let updated = store.refresh_glb_at(store.revision(), "rig").unwrap();
        assert_eq!(updated.nodes, accepted.nodes);
        assert_eq!(updated.resources().count(), 0);

        let mut unreachable = document.clone();
        unreachable["nodes"][0]["children"] = json!([]);
        let mut malformed = document;
        malformed["nodes"][2]["extensions"]["KHR_lights_punctual"]["light"] = json!(99);
        for invalid in [unreachable, malformed] {
            fs::write(&path, json_only_glb(&invalid)).unwrap();
            assert!(store.refresh_glb_at(store.revision(), "rig").is_err());
            assert_eq!(store.model("rig"), Some(&updated));
        }
        embedded["buffers"][0]["byteLength"] = json!(8);
        fs::write(&path, crate::fixtures::pack_glb(&embedded, &bin)).unwrap();
        assert!(store.refresh_glb_at(store.revision(), "rig").is_err());
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("rig"), Some(&updated));
        assert!(reopened.mesh_snapshots().is_empty());
    }

    #[test]
    fn glb_camera_rig_keeps_lenses_without_mesh_resources_after_bad_refresh() {
        use serde_json::{json, Value};

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("rig.glb");
        let document = json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
            "nodes":[
                {"name":"Rig","children":[1,2],"translation":[4,2,-6]},
                {"name":"Perspective","camera":0},
                {"name":"Orthographic","camera":1,"translation":[1,2,3]}
            ],
            "cameras":[
                {"type":"perspective","perspective":{"yfov":f64::from(45).to_radians(),"znear":0.25}},
                {"type":"orthographic","orthographic":{"xmag":6,"ymag":4,"znear":0.1,"zfar":40}}
            ]
        });
        let write = |document: &Value| {
            let bytes = json_only_glb(document);
            fs::write(&path, &bytes).unwrap();
            bytes
        };
        let valid = write(&document);
        let mut store = AssetStore::open(root.path()).unwrap();
        let accepted = store.import_glb_at(0, "rig", "rig.glb").unwrap();
        assert_eq!(accepted.nodes["Rig"].translation, [4.0, 2.0, -6.0]);
        let perspective = &accepted.nodes["Rig/Perspective"];
        assert_eq!(perspective.parent.as_deref(), Some("Rig"));
        assert_eq!(
            perspective.camera,
            Some(crate::ModelCamera::Perspective(
                crate::ModelPerspectiveCamera {
                    vertical_fov_degrees: 45.0,
                    aspect_ratio: None,
                    near: 0.25,
                    far: None,
                }
            ))
        );
        let orthographic = &accepted.nodes["Rig/Orthographic"];
        assert_eq!(orthographic.translation, [1.0, 2.0, 3.0]);
        assert_eq!(
            orthographic.camera,
            Some(crate::ModelCamera::Orthographic(
                crate::ModelOrthographicCamera {
                    vertical_size: 8.0,
                    aspect_ratio: 1.5,
                    near: 0.1,
                    far: 40.0,
                }
            ))
        );
        assert_eq!(accepted.resources().count(), 0);
        assert!(store.mesh_snapshots().is_empty());

        for (field, value) in [
            ("buffers", json!([{"byteLength":4}])),
            (
                "accessors",
                json!([{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}]),
            ),
            ("scenes", json!([{"nodes":[]}])),
            ("cameras", json!([])),
        ] {
            let mut invalid = document.clone();
            invalid[field] = value;
            write(&invalid);
            assert!(
                store.refresh_glb_at(store.revision(), "rig").is_err(),
                "{field}"
            );
            assert_eq!(store.model("rig"), Some(&accepted));
        }
        let mut wrong_length = valid;
        wrong_length.pop();
        fs::write(&path, wrong_length).unwrap();
        assert!(store.refresh_glb_at(store.revision(), "rig").is_err());
        assert_eq!(store.model("rig"), Some(&accepted));

        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("rig"), Some(&accepted));
        assert!(reopened.mesh_snapshots().is_empty());

        let mut embedded = document;
        embedded["buffers"] = json!([{"byteLength":4}]);
        let bin = [1, 2, 3, 4];
        fs::write(&path, crate::fixtures::pack_glb(&embedded, &bin)).unwrap();
        let updated = store.refresh_glb_at(store.revision(), "rig").unwrap();
        assert_eq!(updated.nodes, accepted.nodes);
        assert_eq!(updated.resources().count(), 0);

        embedded["bufferViews"] = json!([{"buffer":0,"byteOffset":4,"byteLength":4}]);
        fs::write(&path, crate::fixtures::pack_glb(&embedded, &bin)).unwrap();
        assert!(store.refresh_glb_at(store.revision(), "rig").is_err());
        assert_eq!(store.model("rig"), Some(&updated));
    }

    #[test]
    fn glb_cameras_keep_shared_lenses_and_last_accepted_catalog() {
        use crate::fixtures::punctual_glb;
        use serde_json::json;

        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("director.glb");
        let write = |edit: &dyn Fn(&mut serde_json::Value)| {
            fs::write(&source, punctual_glb(|doc| {
                doc["cameras"] = json!([
                    {"name":"Director","type":"perspective","perspective":{"yfov":f64::from(49).to_radians(),"aspectRatio":1.5,"znear":0.35}},
                    {"name":"Ortho","type":"orthographic","orthographic":{"xmag":1,"ymag":1,"znear":0,"zfar":5}},
                    {"name":"Wide","type":"perspective","perspective":{"yfov":2.25,"znear":2.0,"zfar":2.00000001}},
                ]);
                for (node, camera) in [(1,0),(2,0),(3,1),(4,2)] {
                    doc["nodes"][node]["camera"] = json!(camera);
                }
                edit(doc);
            })).unwrap();
        };
        write(&|_| {});
        let mut store = AssetStore::open(root.path()).unwrap();
        let first = store.import_glb_at(0, "director", "director.glb").unwrap();
        let lens = first.nodes["Rig/Arm"].camera.unwrap();
        assert_eq!(first.nodes["Rig/Base"].camera, Some(lens));
        assert_eq!(
            lens,
            crate::ModelCamera::Perspective(crate::ModelPerspectiveCamera {
                vertical_fov_degrees: 49.,
                aspect_ratio: Some(1.5),
                near: 0.35,
                far: None
            })
        );
        assert!(first.nodes["Rig/Sun"].camera.is_none());
        assert!(first.nodes["Rig/Spot"].camera.is_none());
        assert!(first.warnings[0].contains("skipped orthographic"));
        assert!(first.warnings[1].contains("skipped perspective"));
        for edit in [
            (|doc: &mut serde_json::Value| doc["nodes"][2]["camera"] = json!(3))
                as fn(&mut serde_json::Value),
            |doc| doc["nodes"][2]["camera"] = json!(-1),
            |doc| doc["cameras"][0]["perspective"]["zfar"] = json!(null),
            |doc| doc["cameras"][0]["perspective"]["zfar"] = json!(0.2),
        ] {
            write(&edit);
            assert!(store.refresh_glb_at(store.revision(), "director").is_err());
            assert_eq!(store.model("director"), Some(&first));
        }
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("director"), Some(&first));
    }

    #[test]
    fn accepted_orthographic_omission_reopens_until_an_explicit_same_byte_refresh() {
        use crate::fixtures::punctual_glb;
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("paired.glb");
        let fixture = |change: &dyn Fn(&mut serde_json::Value)| {
            punctual_glb(|doc| {
                doc["cameras"] = json!([
                    {"type":"orthographic","orthographic":{"xmag":6.0,"ymag":4.0,"znear":0.5,"zfar":25.0}},
                    {"type":"perspective","perspective":{"yfov":std::f64::consts::FRAC_PI_4,"znear":1.0}},
                ]);
                for (node, camera) in [(1, 0), (2, 0), (3, 1)] {
                    doc["nodes"][node]["camera"] = json!(camera);
                }
                change(doc);
            })
        };
        let bytes = fixture(&|_| {});
        fs::write(&path, &bytes).unwrap();
        let decoded = glb::decode_accepted(
            "paired",
            "paired.glb",
            &bytes,
            glb::ImportFeatures {
                packed_roughness: true,
                pbr_maps: false,
                alpha_transparency: false,
                place_spots: true,
                place_orthographic: false,
                emission: true,
                double_sided: true,
                uv_transforms: true,
                skeletal_skinning: false,
                vertex_colors: true,
                unlit_materials: true,
                emissive_strength: true,
                clearcoat: true,
                blend_shapes: true,
            },
        )
        .unwrap();
        let old = decoded.info.clone();
        assert!(old
            .warnings
            .iter()
            .any(|warning| warning.ends_with(": skipped orthographic lens.")));
        assert!(old.nodes["Rig/Arm"].camera.is_none());
        let perspective = old.nodes["Rig/Sun"].camera.unwrap();
        assert_eq!(
            serde_json::to_value(perspective).unwrap(),
            json!({"vertical_fov_degrees":45.0, "near":1.0})
        );
        let mut store = AssetStore::open(root.path()).unwrap();
        let mut registry = store.registry.clone();
        registry.models.insert("paired".into(), old.clone());
        let mut published = false;
        store
            .publish_model_if(
                PreparedModel {
                    bytes: bytes.clone(),
                    decoded,
                    registry: Some(mutations::encode_registry(registry).unwrap()),
                },
                &mut published,
                || true,
            )
            .unwrap();
        assert!(published);
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("paired"), Some(&old));
        let upgraded = reopened
            .refresh_glb_at(reopened.revision(), "paired")
            .unwrap();
        assert_eq!(upgraded.hash, old.hash);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let lens = Some(crate::ModelCamera::Orthographic(
            crate::ModelOrthographicCamera {
                vertical_size: 8.0,
                aspect_ratio: 1.5,
                near: 0.5,
                far: 25.0,
            },
        ));
        assert_eq!(upgraded.nodes["Rig/Arm"].camera, lens);
        assert_eq!(upgraded.nodes["Rig/Base"].camera, lens);
        assert_eq!(upgraded.nodes["Rig/Sun"].camera, Some(perspective));

        for (field, value, reason) in [
            ("xmag", -6., "positive X and Y"),
            ("ymag", 12000., "representable clip depths"),
            ("znear", 0., "positive near clip"),
        ] {
            let warning = glb::decode(
                "paired",
                "paired.glb",
                &fixture(&|doc| {
                    doc["cameras"][0]["orthographic"][field] = json!(value);
                }),
            )
            .unwrap()
            .info;
            assert!(
                warning
                    .warnings
                    .iter()
                    .any(|warning| warning.contains(reason)),
                "{reason}"
            );
            assert!(warning.nodes["Rig/Arm"].camera.is_none());
            assert_eq!(warning.nodes["Rig/Sun"].camera, Some(perspective));
        }

        fs::write(
            &path,
            fixture(&|doc| {
                doc["cameras"][0]["orthographic"]["zfar"] = json!(0.25);
            }),
        )
        .unwrap();
        assert!(reopened
            .refresh_glb_at(reopened.revision(), "paired")
            .is_err());
        assert_eq!(reopened.model("paired"), Some(&upgraded));
        assert_eq!(
            AssetStore::open(root.path()).unwrap().model("paired"),
            Some(&upgraded)
        );
    }

    #[test]
    fn accepted_spot_omission_reopens_and_same_byte_refresh_admits_spot() {
        let root = tempfile::tempdir().unwrap();
        let bytes = crate::fixtures::punctual_glb(|_| {});
        fs::write(root.path().join("light.glb"), &bytes).unwrap();
        let decoded = glb::decode_accepted(
            "light",
            "light.glb",
            &bytes,
            glb::ImportFeatures {
                packed_roughness: true,
                pbr_maps: false,
                alpha_transparency: false,
                place_spots: false,
                place_orthographic: true,
                emission: true,
                double_sided: false,
                uv_transforms: false,
                skeletal_skinning: false,
                vertex_colors: true,
                unlit_materials: true,
                emissive_strength: true,
                clearcoat: true,
                blend_shapes: true,
            },
        )
        .unwrap();
        let old = decoded.info.clone();
        let mut store = AssetStore::open(root.path()).unwrap();
        let mut registry = store.registry.clone();
        registry.models.insert("light".into(), old.clone());
        let mut published = false;
        store
            .publish_model_if(
                PreparedModel {
                    bytes,
                    decoded,
                    registry: Some(mutations::encode_registry(registry).unwrap()),
                },
                &mut published,
                || true,
            )
            .unwrap();
        assert!(published);
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("light"), Some(&old));
        assert!(old.nodes["Rig/Spot"].light.is_none());
        let upgraded = reopened
            .refresh_glb_at(reopened.revision(), "light")
            .unwrap();
        assert_eq!(upgraded.hash, old.hash);
        assert!(matches!(
            upgraded.nodes["Rig/Spot"].light,
            Some(crate::ModelLight::Spot { .. })
        ));
        assert_eq!(
            AssetStore::open(root.path()).unwrap().model("light"),
            Some(&upgraded)
        );
    }

    #[test]
    fn punctual_refresh_keeps_last_good_and_reuses_model_paths() {
        use crate::fixtures::punctual_glb;
        use crate::ModelLight;
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("lantern.glb");
        fs::write(
            &path,
            punctual_glb(|document| {
                document["extensionsUsed"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("EXT_unknown_optional"));
                document["extensions"]["EXT_unknown_optional"] = json!({"unused": true});
                document["nodes"][1]["extensions"]["EXT_unknown_optional"] =
                    json!({"note":"ignored"});
                let punctual = &mut document["extensions"]["KHR_lights_punctual"];
                punctual["extras"] = json!({"metadata": [1,2,3]});
                punctual["lights"][0]["extras"] = json!({"blender_name":"Paint Lamp"});
                punctual["lights"][2]["spot"]["extras"] = json!({"optional":"metadata"});
            }),
        )
        .unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let first = store.import_glb_at(0, "lantern", "lantern.glb").unwrap();
        assert_eq!(first.nodes["Rig/Arm"].light, first.nodes["Rig/Base"].light);
        assert_eq!(
            first.nodes["Rig/Arm"].light,
            Some(ModelLight::Point {
                color: [0.25, 0.5, 1.],
                intensity: 16.,
                range: 0.1
            })
        );
        assert_eq!(
            first.nodes["Rig/Sun"].light,
            Some(ModelLight::Directional {
                color: [1.; 3],
                intensity: 0.5
            })
        );
        assert_eq!(first.nodes["Rig/Spot"].translation, [1., 2., 3.]);
        assert_eq!(
            first.nodes["Rig/Spot"].light,
            Some(ModelLight::Spot {
                color: [1.; 3],
                intensity: 0.01,
                range: 5.,
                inner_degrees: 0.,
                outer_degrees: 45.,
            })
        );
        assert!(first
            .nodes
            .iter()
            .filter(|(path, _)| ModelInfo::is_primitive_path(path))
            .all(|(_, node)| node.light.is_none()));
        assert_eq!(
            first
                .warnings
                .iter()
                .filter(|warning| warning.contains("approximate"))
                .count(),
            1
        );
        assert!(first.warnings[1].contains("intensity clamped to 16, range clamped to 0.1"));
        assert!(first.warnings[2].contains("range omitted; using 5 units"));

        for (path_segments, invalid) in [
            (
                &["nodes", "1", "extensions", "KHR_lights_punctual", "light"][..],
                json!(0.5),
            ),
            (
                &["nodes", "1", "extensions", "KHR_lights_punctual", "light"],
                json!(4),
            ),
            (&["extensionsUsed"], json!([])),
            (
                &["extensionsUsed"],
                json!(["KHR_lights_punctual", "KHR_lights_punctual"]),
            ),
            (
                &["extensionsRequired"],
                json!(["KHR_lights_punctual", "KHR_lights_punctual"]),
            ),
            (&["extensionsRequired"], json!(["NOT_supported"])),
            (
                &[
                    "extensions",
                    "KHR_lights_punctual",
                    "lights",
                    "0",
                    "intensity",
                ],
                json!(-1),
            ),
            (
                &["extensions", "KHR_lights_punctual", "lights", "0", "range"],
                json!(0),
            ),
            (
                &["extensions", "KHR_lights_punctual", "lights", "0", "color"],
                json!([1, 1, 2]),
            ),
            (
                &[
                    "extensions",
                    "KHR_lights_punctual",
                    "lights",
                    "2",
                    "spot",
                    "outerConeAngle",
                ],
                json!(2),
            ),
        ] {
            fs::write(
                &path,
                punctual_glb(|value| {
                    let mut field = value;
                    for segment in path_segments {
                        field = if let Ok(index) = segment.parse::<usize>() {
                            &mut field[index]
                        } else {
                            &mut field[*segment]
                        };
                    }
                    *field = invalid;
                }),
            )
            .unwrap();
            let refusal = store.refresh_glb_at(store.revision(), "lantern");
            assert!(
                refusal.is_err(),
                "accepted invalid value at {path_segments:?}"
            );
            assert_eq!(store.model("lantern"), Some(&first));
        }
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("lantern"), Some(&first));
        fs::write(
            &path,
            punctual_glb(|value| {
                let point = &mut value["extensions"]["KHR_lights_punctual"]["lights"][0];
                point["intensity"] = json!(75);
                point.as_object_mut().unwrap().remove("range");
            }),
        )
        .unwrap();
        let refreshed = store.refresh_glb_at(store.revision(), "lantern").unwrap();
        assert_ne!(first.hash, refreshed.hash);
        assert!(first
            .nodes
            .iter()
            .zip(&refreshed.nodes)
            .all(|((path, old), (next_path, next))| path == next_path
                && old.same_placement_structure(next)));
        assert_eq!(
            refreshed.nodes["Rig/Arm"].light,
            Some(ModelLight::Point {
                color: [0.25, 0.5, 1.],
                intensity: 0.75,
                range: 5.
            })
        );
        assert!(refreshed.warnings[1].contains("range omitted"));
        assert_eq!(
            AssetStore::open(root.path()).unwrap().model("lantern"),
            Some(&refreshed)
        );
    }

    #[test]
    fn portable_canopy_model_import() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Canopy Étage");
        let assets = project.join("Assets").join("Kenney");
        let textures = assets.join("Textures");
        fs::create_dir_all(&textures).unwrap();
        fs::write(
            assets.join("cloud.glb"),
            include_bytes!("../../../examples/rot-platformer/Assets/Kenney/cloud.glb"),
        )
        .unwrap();
        fs::write(
            assets.join("cloud.glb.rotmeta"),
            include_bytes!("../../../examples/rot-platformer/Assets/Kenney/cloud.glb.rotmeta"),
        )
        .unwrap();
        fs::write(
            textures.join("colormap.png"),
            include_bytes!("../../../examples/rot-platformer/Assets/Kenney/Textures/colormap.png"),
        )
        .unwrap();

        let (imported, diagnostics) = AssetStore::open_project(&project).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let model = imported.model("kenney-cloud").unwrap().clone();
        assert!(!imported.mesh_snapshots().is_empty());
        drop(imported);

        let reopened = AssetStore::open(&project).unwrap();
        assert_eq!(reopened.model("kenney-cloud"), Some(&model));
        assert!(!reopened.mesh_snapshots().is_empty());
    }

    #[test]
    #[ignore = "requires pinned Blender GLB A/B fixtures; injects failure after real generation staging"]
    fn registry_replacement_failure_after_generation_staging_preserves_active_model() {
        let fixture = PathBuf::from(std::env::var_os("ROT_TEST_GLB_FIXTURES").unwrap());
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("beacon.glb");
        fs::copy(fixture.join("beacon-A.glb"), &source).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let first = store.import_glb_at(0, "beacon", "beacon.glb").unwrap();
        let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
        let old_meshes = store.mesh_snapshots();
        let old_textures = store.texture_snapshots();

        fs::copy(fixture.join("beacon-B-reordered.glb"), &source).unwrap();
        let candidate = store.prepare_model("beacon", "beacon.glb", None).unwrap();
        let candidate_hash = candidate.decoded.info.hash.clone();
        let generation =
            generation_path(&accepted_directory(root.path()).unwrap(), &candidate_hash);
        assert!(!generation.exists());
        let mut published = false;
        let lock = store.guard(1).unwrap();
        let failure = store
            .publish_model_with_registry(candidate, &mut published, |_, path, _| {
                assert_eq!(fs::read(&generation).unwrap(), fs::read(&source).unwrap());
                assert_eq!(fs::read(path).unwrap(), catalog);
                Err(error("injected registry replacement failure"))
            })
            .unwrap_err();
        drop(lock);
        assert_eq!(failure.to_string(), "injected registry replacement failure");
        assert!(!published);
        assert!(!generation.exists());
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        assert_eq!(store.revision(), 1);
        assert_eq!(store.model("beacon"), Some(&first));
        assert!(!root.path().join(".rot-cache").exists());
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.model("beacon"), Some(&first));
        assert_eq!(reopened.mesh_snapshots(), old_meshes);
        assert_eq!(reopened.texture_snapshots(), old_textures);

        let second = store.refresh_glb_at(1, "beacon").unwrap();
        assert_eq!(store.revision(), 2);
        assert_eq!(second.hash, candidate_hash);
        assert_eq!(second.nodes, first.nodes);
        assert_eq!(second.materials, first.materials);
        assert_eq!(
            AssetStore::open(root.path()).unwrap().model("beacon"),
            Some(&second)
        );
    }

    #[test]
    fn imports_gltf_mask_cutoff_and_blend_opacity_with_double_sided() {
        let mask_glb = crate::fixtures::punctual_glb(|doc| {
            doc["materials"][0] = serde_json::json!({
                "name": "Cutout",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.9, 0.8, 0.7, 0.95],
                    "roughnessFactor": 0.4,
                    "metallicFactor": 0.0
                },
                "alphaMode": "MASK",
                "alphaCutoff": 0.35,
                "doubleSided": true
            });
            doc["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
        });
        let mask_model = glb::decode("cutout", "cutout.glb", &mask_glb).unwrap();
        let cutout = &mask_model.info.materials["Cutout"];
        assert_eq!(cutout.alpha_mode, glb::ModelAlphaMode::Mask);
        assert!((cutout.alpha_cutoff - 0.35).abs() < 1e-6);
        assert!((cutout.opacity - 0.95).abs() < 1e-6);
        assert!(cutout.double_sided);
        assert!(
            !mask_model
                .info
                .warnings
                .iter()
                .any(|warning| warning.starts_with("Cutout:")),
            "unexpected Cutout warnings: {:?}",
            mask_model.info.warnings
        );

        let blend_glb = crate::fixtures::punctual_glb(|doc| {
            doc["materials"][0] = serde_json::json!({
                "name": "Glass",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.2, 0.5, 0.9, 0.4],
                    "roughnessFactor": 0.1,
                    "metallicFactor": 0.0
                },
                "alphaMode": "BLEND",
                "doubleSided": true
            });
            doc["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
        });
        let blend_model = glb::decode("glass", "glass.glb", &blend_glb).unwrap();
        let glass = &blend_model.info.materials["Glass"];
        assert_eq!(glass.alpha_mode, glb::ModelAlphaMode::Blend);
        assert!((glass.opacity - 0.4).abs() < 1e-6);
        assert!(glass.double_sided);
        assert!(
            !blend_model
                .info
                .warnings
                .iter()
                .any(|warning| warning.starts_with("Glass:")),
            "unexpected Glass warnings: {:?}",
            blend_model.info.warnings
        );
    }
}
