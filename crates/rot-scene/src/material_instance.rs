//! Material instances. A project material file may name a `parent` material
//! file and hold sparse `overrides`; everything else comes from the parent.
//! Scenes keep flat copies, so only the editor resolves instances: the
//! resolve step here turns one into a flat material and an effective hash.
use crate::{MaterialResponse, MaterialSource, OpaqueMaterial, SceneError};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
#[path = "material_instance_tests.rs"]
mod tests;

/// Parent links an instance may follow to its plain material.
pub const MAX_MATERIAL_INSTANCE_DEPTH: usize = 4;

// A present key holds a value; `null` for a map means "no texture".
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// The fields an instance changes. An absent field is inherited.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_intensity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f32>,
    /// Applies when the parent's response is Nonmetallic (dielectric).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uv_tiling: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uv_offset: Option<[f32; 2]>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub base_color_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub roughness_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub metallic_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub normal_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub emissive_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub occlusion_texture: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat_roughness: Option<f32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub height_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub coat_texture: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub coat_roughness_texture: Option<Option<String>>,
    /// Entries replace the parent's value of that parameter.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shader_parameters: BTreeMap<String, [f32; 4]>,
    /// Entries replace the parent's setting of that switch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shader_switches: BTreeMap<String, bool>,
}

/// One overridable field other than a shader parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OverrideField {
    Tint,
    Opacity,
    EmissionColor,
    EmissionIntensity,
    Metallic,
    Roughness,
    NormalScale,
    OcclusionStrength,
    UvTiling,
    UvOffset,
    BaseColorTexture,
    RoughnessTexture,
    MetallicTexture,
    NormalTexture,
    EmissiveTexture,
    OcclusionTexture,
    Height,
    Coat,
    CoatRoughness,
    HeightTexture,
    CoatTexture,
    CoatRoughnessTexture,
}

impl OverrideField {
    pub const ALL: [Self; 22] = [
        Self::Tint,
        Self::Opacity,
        Self::EmissionColor,
        Self::EmissionIntensity,
        Self::Metallic,
        Self::Roughness,
        Self::NormalScale,
        Self::OcclusionStrength,
        Self::UvTiling,
        Self::UvOffset,
        Self::BaseColorTexture,
        Self::RoughnessTexture,
        Self::MetallicTexture,
        Self::NormalTexture,
        Self::EmissiveTexture,
        Self::OcclusionTexture,
        Self::Height,
        Self::Coat,
        Self::CoatRoughness,
        Self::HeightTexture,
        Self::CoatTexture,
        Self::CoatRoughnessTexture,
    ];

    /// The field's key in the file and on the MCP wire.
    pub fn key(self) -> &'static str {
        match self {
            Self::Tint => "tint",
            Self::Opacity => "opacity",
            Self::EmissionColor => "emission_color",
            Self::EmissionIntensity => "emission_intensity",
            Self::Metallic => "metallic",
            Self::Roughness => "roughness",
            Self::NormalScale => "normal_scale",
            Self::OcclusionStrength => "occlusion_strength",
            Self::UvTiling => "uv_tiling",
            Self::UvOffset => "uv_offset",
            Self::BaseColorTexture => "base_color_texture",
            Self::RoughnessTexture => "roughness_texture",
            Self::MetallicTexture => "metallic_texture",
            Self::NormalTexture => "normal_texture",
            Self::EmissiveTexture => "emissive_texture",
            Self::OcclusionTexture => "occlusion_texture",
            Self::Height => "height",
            Self::Coat => "coat",
            Self::CoatRoughness => "coat_roughness",
            Self::HeightTexture => "height_texture",
            Self::CoatTexture => "coat_texture",
            Self::CoatRoughnessTexture => "coat_roughness_texture",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.key() == key)
    }
}

fn roughness(material: &OpaqueMaterial) -> Option<f32> {
    match material.response {
        MaterialResponse::Dielectric { roughness } => Some(roughness),
        _ => None,
    }
}

macro_rules! for_each_field {
    ($mac:ident) => {
        $mac!(
            Tint tint,
            Opacity opacity,
            EmissionColor emission_color,
            EmissionIntensity emission_intensity,
            Metallic metallic,
            NormalScale normal_scale,
            OcclusionStrength occlusion_strength,
            UvTiling uv_tiling,
            UvOffset uv_offset,
            BaseColorTexture base_color_texture,
            RoughnessTexture roughness_texture,
            MetallicTexture metallic_texture,
            NormalTexture normal_texture,
            EmissiveTexture emissive_texture,
            OcclusionTexture occlusion_texture,
            Height height,
            Coat coat,
            CoatRoughness coat_roughness,
            HeightTexture height_texture,
            CoatTexture coat_texture,
            CoatRoughnessTexture coat_roughness_texture
        )
    };
}

impl MaterialOverrides {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Take every field and shader parameter `other` overrides.
    pub fn merge(&mut self, other: &Self) {
        macro_rules! merge {
            ($($variant:ident $name:ident),*) => {
                $(if other.$name.is_some() {
                    self.$name.clone_from(&other.$name);
                })*
            };
        }
        for_each_field!(merge);
        if other.roughness.is_some() {
            self.roughness = other.roughness;
        }
        for (name, value) in &other.shader_parameters {
            self.shader_parameters.insert(name.clone(), *value);
        }
        for (name, on) in &other.shader_switches {
            self.shader_switches.insert(name.clone(), *on);
        }
    }

    pub fn is_set(&self, field: OverrideField) -> bool {
        macro_rules! check {
            ($($variant:ident $name:ident),*) => {
                match field {
                    $(OverrideField::$variant => self.$name.is_some(),)*
                    OverrideField::Roughness => self.roughness.is_some(),
                }
            };
        }
        for_each_field!(check)
    }

    /// Revert one field to the parent's value.
    pub fn clear(&mut self, field: OverrideField) {
        macro_rules! clear {
            ($($variant:ident $name:ident),*) => {
                match field {
                    $(OverrideField::$variant => self.$name = None,)*
                    OverrideField::Roughness => self.roughness = None,
                }
            };
        }
        for_each_field!(clear)
    }

    /// Override one field with its value in `material`.
    pub fn capture(&mut self, field: OverrideField, material: &OpaqueMaterial) {
        macro_rules! capture {
            ($($variant:ident $name:ident),*) => {
                match field {
                    $(OverrideField::$variant => self.$name = Some(material.$name.clone()),)*
                    OverrideField::Roughness => self.roughness = roughness(material),
                }
            };
        }
        for_each_field!(capture)
    }

    /// Override every field and shader parameter that differs between
    /// `before` and `after`, with its value in `after`.
    pub fn capture_changes(&mut self, before: &OpaqueMaterial, after: &OpaqueMaterial) {
        macro_rules! changes {
            ($($variant:ident $name:ident),*) => {
                $(if before.$name != after.$name {
                    self.capture(OverrideField::$variant, after);
                })*
            };
        }
        for_each_field!(changes);
        if roughness(before) != roughness(after) {
            self.capture(OverrideField::Roughness, after);
        }
        for (name, value) in &after.shader_parameters {
            if before.shader_parameters.get(name) != Some(value) {
                self.shader_parameters.insert(name.clone(), *value);
            }
        }
        for (name, on) in &after.shader_switches {
            if before.shader_switches.get(name) != Some(on) {
                self.shader_switches.insert(name.clone(), *on);
            }
        }
    }

    /// The overridden keys; a shader parameter is `shader_parameters.<name>`
    /// and a switch `shader_switches.<name>`.
    pub fn keys(&self) -> Vec<String> {
        OverrideField::ALL
            .into_iter()
            .filter(|field| self.is_set(*field))
            .map(|field| field.key().to_owned())
            .chain(
                self.shader_parameters
                    .keys()
                    .map(|name| format!("shader_parameters.{name}")),
            )
            .chain(
                self.shader_switches
                    .keys()
                    .map(|name| format!("shader_switches.{name}")),
            )
            .collect()
    }

    /// Write these values over a copy of the parent.
    pub fn apply(&self, material: &mut OpaqueMaterial) {
        macro_rules! apply {
            ($($variant:ident $name:ident),*) => {
                $(if let Some(value) = &self.$name {
                    material.$name = value.clone();
                })*
            };
        }
        for_each_field!(apply);
        if let (Some(value), MaterialResponse::Dielectric { roughness }) =
            (self.roughness, &mut material.response)
        {
            *roughness = value;
        }
        for (name, value) in &self.shader_parameters {
            material.shader_parameters.insert(name.clone(), *value);
        }
        for (name, on) in &self.shader_switches {
            material.shader_switches.insert(name.clone(), *on);
        }
    }

    /// Check the values on their own, before any parent is known.
    pub fn validate(&self) -> Result<(), SceneError> {
        let mut probe = OpaqueMaterial {
            response: MaterialResponse::dielectric(),
            ..Default::default()
        };
        self.apply(&mut probe);
        probe.validate()
    }
}

/// One material instance file: a parent and the fields it changes.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialInstance {
    pub name: Option<String>,
    pub parent: String,
    pub overrides: MaterialOverrides,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceFields {
    #[serde(default)]
    name: Option<String>,
    parent: String,
    #[serde(default)]
    overrides: MaterialOverrides,
}

#[derive(Serialize)]
struct InstanceWrite<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: &'a Option<String>,
    parent: &'a str,
    overrides: &'a MaterialOverrides,
}

#[derive(Serialize)]
struct InstanceEnvelope<'a> {
    format: &'static str,
    format_version: u32,
    material: InstanceWrite<'a>,
}

impl MaterialInstance {
    pub fn new(
        name: Option<String>,
        parent: impl Into<String>,
        overrides: MaterialOverrides,
    ) -> Result<Self, SceneError> {
        let instance = Self {
            name,
            parent: parent.into(),
            overrides,
        };
        instance.validate()?;
        Ok(instance)
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        crate::validate_id(&self.parent)
            .map_err(|error| SceneError::Invalid(format!("parent: {error}")))?;
        OpaqueMaterial {
            name: self.name.clone(),
            ..Default::default()
        }
        .validate()?;
        self.overrides.validate()
    }

    pub(crate) fn from_value(value: serde_json::Value) -> Result<Self, SceneError> {
        let fields: InstanceFields = serde_json::from_value(value)?;
        Self::new(fields.name, fields.parent, fields.overrides)
    }

    pub fn write_json(&self) -> Result<Vec<u8>, SceneError> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(&InstanceEnvelope {
            format: crate::material_asset::MATERIAL_FORMAT,
            format_version: crate::material_asset::MATERIAL_FORMAT_VERSION,
            material: InstanceWrite {
                name: &self.name,
                parent: &self.parent,
                overrides: &self.overrides,
            },
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// What one `.material.json` file holds.
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialDocument {
    Material(MaterialSource),
    Instance(MaterialInstance),
}

impl MaterialDocument {
    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        crate::material_asset::read_document(bytes)
    }

    pub fn write_json(&self) -> Result<Vec<u8>, SceneError> {
        match self {
            Self::Material(source) => source.write_json(),
            Self::Instance(instance) => instance.write_json(),
        }
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Material(source) => source.material().name.as_deref(),
            Self::Instance(instance) => instance.name.as_deref(),
        }
    }

    pub fn instance(&self) -> Option<&MaterialInstance> {
        match self {
            Self::Instance(instance) => Some(instance),
            Self::Material(_) => None,
        }
    }
}

/// Where a resolved instance's values came from.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceOrigin {
    pub parent: String,
    pub overrides: MaterialOverrides,
    /// The parent, resolved: the values an inherited field shows.
    pub parent_material: OpaqueMaterial,
}

/// A project material ready to copy into a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMaterial {
    pub material: OpaqueMaterial,
    /// The file's hash for a plain material. For an instance, its file's
    /// hash combined with its parent's effective hash.
    pub hash: String,
    pub instance: Option<InstanceOrigin>,
    /// Asset IDs of the parents, nearest first.
    pub ancestors: Vec<String>,
}

impl ResolvedMaterial {
    pub fn inherits_from(&self, asset: &str) -> bool {
        self.ancestors.iter().any(|ancestor| ancestor == asset)
    }
}

struct LibraryFile {
    name: String,
    hash: String,
    document: Result<MaterialDocument, String>,
}

/// Project material files by asset ID, for resolving instances.
#[derive(Default)]
pub struct MaterialLibrary {
    files: BTreeMap<String, LibraryFile>,
}

fn file_hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl MaterialLibrary {
    /// Add or replace one file. `name` is how messages name it; `hash` is
    /// the SHA-256 of `bytes`, computed when absent.
    pub fn insert(&mut self, asset: &str, name: &str, bytes: &[u8], hash: Option<&str>) {
        self.files.insert(
            asset.to_owned(),
            LibraryFile {
                name: name.to_owned(),
                hash: hash.map_or_else(|| file_hash(bytes), str::to_owned),
                document: MaterialDocument::read_json(bytes).map_err(|error| error.to_string()),
            },
        );
    }

    pub fn contains(&self, asset: &str) -> bool {
        self.files.contains_key(asset)
    }

    pub fn document(&self, asset: &str) -> Option<&MaterialDocument> {
        self.files.get(asset)?.document.as_ref().ok()
    }

    pub fn resolve(&self, asset: &str) -> Result<ResolvedMaterial, SceneError> {
        Resolver::new(self).file(asset, &mut Vec::new())
    }

    /// Resolve every file, reading each shared parent once.
    pub fn resolve_all(&self) -> BTreeMap<String, Result<ResolvedMaterial, SceneError>> {
        let resolver = Resolver::new(self);
        self.files
            .keys()
            .map(|asset| (asset.clone(), resolver.file(asset, &mut Vec::new())))
            .collect()
    }

    fn name<'a>(&'a self, asset: &'a str) -> &'a str {
        self.files
            .get(asset)
            .map_or(asset, |file| file.name.as_str())
    }
}

struct Resolver<'a> {
    library: &'a MaterialLibrary,
    done: RefCell<BTreeMap<String, Result<ResolvedMaterial, String>>>,
}

impl<'a> Resolver<'a> {
    fn new(library: &'a MaterialLibrary) -> Self {
        Self {
            library,
            done: RefCell::default(),
        }
    }

    fn chain(&self, stack: &[String], last: &str) -> String {
        stack
            .iter()
            .map(String::as_str)
            .chain([last])
            .map(|asset| self.library.name(asset))
            .collect::<Vec<_>>()
            .join(" → ")
    }

    fn file(&self, asset: &str, stack: &mut Vec<String>) -> Result<ResolvedMaterial, SceneError> {
        if let Some(start) = stack.iter().position(|child| child == asset) {
            return Err(SceneError::Invalid(format!(
                "A material instance cannot inherit from itself: {}.",
                self.chain(&stack[start..], asset)
            )));
        }
        if stack.len() > MAX_MATERIAL_INSTANCE_DEPTH {
            return Err(SceneError::Invalid(format!(
                "Material instances chain at most {MAX_MATERIAL_INSTANCE_DEPTH} parents deep: {}.",
                self.chain(stack, asset)
            )));
        }
        if let Some(done) = self.done.borrow().get(asset) {
            let resolved = done.clone().map_err(SceneError::Invalid)?;
            if stack.len() + resolved.ancestors.len() > MAX_MATERIAL_INSTANCE_DEPTH {
                return Err(SceneError::Invalid(format!(
                    "Material instances chain at most {MAX_MATERIAL_INSTANCE_DEPTH} parents deep: {}.",
                    self.chain(stack, asset)
                )));
            }
            return Ok(resolved);
        }
        let Some(file) = self.library.files.get(asset) else {
            let child = stack.last().map_or(asset, |child| self.library.name(child));
            return Err(SceneError::Invalid(format!(
                "Material {child}: its parent material {asset} is missing."
            )));
        };
        let document = file
            .document
            .as_ref()
            .map_err(|error| SceneError::Invalid(format!("Material {}: {error}", file.name)))?;
        let result = match document {
            MaterialDocument::Material(source) => Ok(ResolvedMaterial {
                material: source.material().clone(),
                hash: file.hash.clone(),
                instance: None,
                ancestors: Vec::new(),
            }),
            MaterialDocument::Instance(instance) => {
                stack.push(asset.to_owned());
                let parent = self.file(&instance.parent, stack);
                stack.pop();
                let parent = parent?;
                let mut material = parent.material.clone();
                material.name = instance.name.clone();
                instance.overrides.apply(&mut material);
                material.validate().map_err(|error| {
                    SceneError::Invalid(format!("Material {}: {error}", file.name))
                })?;
                let mut digest = Sha256::new();
                digest.update(b"rot-material-instance\n");
                digest.update(file.hash.as_bytes());
                digest.update(b"\n");
                digest.update(parent.hash.as_bytes());
                let mut ancestors = vec![instance.parent.clone()];
                ancestors.extend(parent.ancestors.iter().cloned());
                Ok(ResolvedMaterial {
                    material,
                    hash: format!("{:x}", digest.finalize()),
                    instance: Some(InstanceOrigin {
                        parent: instance.parent.clone(),
                        overrides: instance.overrides.clone(),
                        parent_material: parent.material,
                    }),
                    ancestors,
                })
            }
        };
        // A depth or cycle failure depends on the path in; only cache
        // results that stand on their own.
        if stack.is_empty() || result.is_ok() {
            self.done.borrow_mut().insert(
                asset.to_owned(),
                result
                    .as_ref()
                    .map(Clone::clone)
                    .map_err(ToString::to_string),
            );
        }
        result
    }
}

/// Asset IDs whose resolved material reads `asset`, for refreshing them.
pub fn material_dependents<'a>(
    resolved: impl IntoIterator<Item = (&'a String, &'a ResolvedMaterial)>,
    asset: &str,
) -> BTreeSet<String> {
    resolved
        .into_iter()
        .filter(|(_, material)| material.inherits_from(asset))
        .map(|(id, _)| id.clone())
        .collect()
}
