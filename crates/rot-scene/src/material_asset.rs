//! Versioned JSON authoring format for project-local `.material.json` assets.
use crate::{
    identity_uv_tiling, strict_json, AlphaMode, MaterialGraph, MaterialResponse, OpaqueMaterial,
    SceneError, TextureAddress, TextureFilter,
};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

pub const MATERIAL_FORMAT: &str = "rot-material";
pub const MATERIAL_FORMAT_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialEnvelope {
    format: String,
    format_version: u32,
    material: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialFields {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    tint: Option<[f32; 3]>,
    #[serde(default = "default_one")]
    opacity: f32,
    #[serde(default)]
    alpha_mode: AlphaMode,
    #[serde(default = "default_half")]
    alpha_cutoff: f32,
    #[serde(default)]
    emission_color: [f32; 3],
    #[serde(default = "default_one")]
    emission_intensity: f32,
    #[serde(default)]
    metallic: f32,
    #[serde(default = "default_one")]
    normal_scale: f32,
    #[serde(default = "default_one")]
    occlusion_strength: f32,
    #[serde(default)]
    double_sided: bool,
    #[serde(default)]
    base_color_texture: Option<String>,
    #[serde(default)]
    base_color_render_texture: Option<crate::camera_output::RenderTextureName>,
    #[serde(default)]
    roughness_texture: Option<String>,
    #[serde(default)]
    metallic_texture: Option<String>,
    #[serde(default)]
    normal_texture: Option<String>,
    #[serde(default)]
    emissive_texture: Option<String>,
    #[serde(default)]
    occlusion_texture: Option<String>,
    #[serde(default)]
    height_texture: Option<String>,
    #[serde(default = "default_height")]
    height: f32,
    #[serde(default)]
    coat: f32,
    #[serde(default = "default_coat_roughness")]
    coat_roughness: f32,
    #[serde(default)]
    coat_texture: Option<String>,
    #[serde(default)]
    coat_roughness_texture: Option<String>,
    #[serde(default)]
    terrain_layers: Vec<String>,
    #[serde(default)]
    terrain_layer_tiling: Vec<f32>,
    #[serde(default)]
    terrain_layer_normals: Vec<Option<String>>,
    #[serde(default)]
    terrain_layer_normal_strength: Vec<f32>,
    #[serde(default)]
    shader_textures: Vec<crate::ShaderTexture>,
    #[serde(default = "identity_uv_tiling")]
    uv_tiling: [f32; 2],
    #[serde(default)]
    uv_offset: [f32; 2],
    #[serde(default, deserialize_with = "present")]
    filter: Option<TextureFilter>,
    #[serde(default, deserialize_with = "present")]
    address: Option<TextureAddress>,
    #[serde(default)]
    response: MaterialResponse,
    #[serde(default)]
    surface_shader: Option<std::sync::Arc<str>>,
    #[serde(default)]
    material_graph: Option<MaterialGraph>,
    #[serde(default)]
    shader_parameters: std::collections::BTreeMap<String, [f32; 4]>,
    #[serde(default)]
    shader_switches: std::collections::BTreeMap<String, bool>,
}

// The scene format requires these fields. A project asset may omit
// them to take the material defaults; explicit null is invalid in both.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

fn default_one() -> f32 {
    1.0
}

fn default_half() -> f32 {
    0.5
}

fn default_height() -> f32 {
    crate::DEFAULT_HEIGHT
}

fn default_coat_roughness() -> f32 {
    crate::DEFAULT_COAT_ROUGHNESS
}

impl MaterialFields {
    fn into_material(self) -> Result<OpaqueMaterial, SceneError> {
        let fields = self;
        let mut material = OpaqueMaterial {
            name: fields.name,
            tint: fields.tint.unwrap_or([1.0; 3]),
            opacity: fields.opacity,
            alpha_mode: fields.alpha_mode,
            alpha_cutoff: fields.alpha_cutoff,
            emission_color: fields.emission_color,
            emission_intensity: fields.emission_intensity,
            metallic: fields.metallic,
            normal_scale: fields.normal_scale,
            occlusion_strength: fields.occlusion_strength,
            double_sided: fields.double_sided,
            base_color_texture: fields.base_color_texture,
            base_color_render_texture: fields.base_color_render_texture,
            roughness_texture: fields.roughness_texture,
            metallic_texture: fields.metallic_texture,
            normal_texture: fields.normal_texture,
            emissive_texture: fields.emissive_texture,
            occlusion_texture: fields.occlusion_texture,
            height_texture: fields.height_texture,
            height: fields.height,
            coat: fields.coat,
            coat_roughness: fields.coat_roughness,
            coat_texture: fields.coat_texture,
            coat_roughness_texture: fields.coat_roughness_texture,
            terrain_layers: fields.terrain_layers,
            terrain_layer_tiling: fields.terrain_layer_tiling,
            terrain_layer_normals: fields.terrain_layer_normals,
            terrain_layer_normal_strength: fields.terrain_layer_normal_strength,
            shader_textures: fields.shader_textures,
            uv_tiling: fields.uv_tiling,
            uv_offset: fields.uv_offset,
            filter: fields.filter.unwrap_or_default(),
            address: fields.address.unwrap_or_default(),
            response: fields.response,
            surface_shader: fields.surface_shader,
            material_graph: None,
            shader_parameters: fields.shader_parameters,
            shader_switches: fields.shader_switches,
        };
        if let Some(graph) = fields.material_graph {
            material.set_material_graph(graph)?;
        }
        Ok(material)
    }
}

impl Serialize for OpaqueMaterial {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.material_graph.is_some() {
            let mut authored = self.clone();
            authored.surface_shader = None;
            OpaqueMaterial::serialize(&authored, serializer)
        } else {
            OpaqueMaterial::serialize(self, serializer)
        }
    }
}

impl<'de> Deserialize<'de> for OpaqueMaterial {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = MaterialFields::deserialize(deserializer)?;
        if fields.tint.is_none() {
            return Err(de::Error::missing_field("tint"));
        }
        if fields.filter.is_none() {
            return Err(de::Error::missing_field("filter"));
        }
        if fields.address.is_none() {
            return Err(de::Error::missing_field("address"));
        }
        fields.into_material().map_err(de::Error::custom)
    }
}

/// Safety limits on stored shader parameter values.
pub const MAX_SHADER_PARAMETER_VALUES: usize = 64;
pub const MAX_SHADER_PARAMETER_NAME_BYTES: usize = 64;

/// Names are identifiers of bounded length; values are finite.
pub(crate) fn validate_shader_parameters(
    values: &std::collections::BTreeMap<String, [f32; 4]>,
) -> Result<(), SceneError> {
    if values.len() > MAX_SHADER_PARAMETER_VALUES {
        return Err(SceneError::Invalid(format!(
            "a material has at most {MAX_SHADER_PARAMETER_VALUES} shader parameter values"
        )));
    }
    for (name, value) in values {
        let identifier = !name.is_empty()
            && name.len() <= MAX_SHADER_PARAMETER_NAME_BYTES
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c == '_' || c.is_alphanumeric());
        if !identifier {
            return Err(SceneError::Invalid(format!(
                "shader parameter name {name:?} must be a WGSL identifier of at most {MAX_SHADER_PARAMETER_NAME_BYTES} bytes"
            )));
        }
        if !value.iter().all(|lane| lane.is_finite()) {
            return Err(SceneError::Invalid(format!(
                "shader parameter {name} must be finite"
            )));
        }
    }
    Ok(())
}

/// Safety limit on stored switches: well past the four a shader declares,
/// so those of an edited shader are kept.
pub const MAX_SHADER_SWITCH_VALUES: usize = 64;

/// Names a shader's switch may have.
pub(crate) fn validate_shader_switches(
    switches: &std::collections::BTreeMap<String, bool>,
) -> Result<(), SceneError> {
    if switches.len() > MAX_SHADER_SWITCH_VALUES {
        return Err(SceneError::Invalid(format!(
            "a material stores at most {MAX_SHADER_SWITCH_VALUES} shader switches"
        )));
    }
    match switches
        .keys()
        .find(|name| !crate::shader_values::is_shader_name(name))
    {
        Some(name) => Err(SceneError::Invalid(format!(
            "shader switch name {name:?} is not valid; use up to 64 letters, digits and _, not starting with a digit, and no shader word"
        ))),
        None => Ok(()),
    }
}

/// Read a material file of either kind: a key `parent` makes an instance.
pub(crate) fn read_document(bytes: &[u8]) -> Result<crate::MaterialDocument, SceneError> {
    let value = strict_json::parse_deserializer(serde_json::Deserializer::from_slice(bytes))?;
    let envelope: MaterialEnvelope = serde_json::from_value(value)?;
    if envelope.format != MATERIAL_FORMAT {
        return Err(SceneError::Invalid(format!(
            "expected a {MATERIAL_FORMAT} document"
        )));
    }
    if envelope.format_version != MATERIAL_FORMAT_VERSION {
        return Err(SceneError::UnsupportedVersion(u64::from(
            envelope.format_version,
        )));
    }
    if envelope.material.get("parent").is_some() {
        return crate::MaterialInstance::from_value(envelope.material)
            .map(crate::MaterialDocument::Instance);
    }
    let fields: MaterialFields = serde_json::from_value(envelope.material)?;
    MaterialSource::new(fields.into_material()?).map(crate::MaterialDocument::Material)
}

#[derive(Serialize)]
struct MaterialWriteEnvelope<'a> {
    format: &'static str,
    format_version: u32,
    material: &'a OpaqueMaterial,
}

/// Validated authoring source for one `.material.json` asset.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSource {
    material: OpaqueMaterial,
}

impl MaterialSource {
    pub fn new(material: OpaqueMaterial) -> Result<Self, SceneError> {
        material.validate()?;
        Ok(Self { material })
    }

    /// Read a plain material file. An instance file is refused: read it
    /// with [`crate::MaterialDocument`] and resolve it with its parent.
    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        match read_document(bytes)? {
            crate::MaterialDocument::Material(source) => Ok(source),
            crate::MaterialDocument::Instance(instance) => Err(SceneError::Invalid(format!(
                "this material is an instance of {}; resolve it with its parent",
                instance.parent
            ))),
        }
    }

    pub fn write_json(&self) -> Result<Vec<u8>, SceneError> {
        self.material.validate()?;
        let mut bytes = serde_json::to_vec_pretty(&MaterialWriteEnvelope {
            format: MATERIAL_FORMAT,
            format_version: MATERIAL_FORMAT_VERSION,
            material: &self.material,
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn material(&self) -> &OpaqueMaterial {
        &self.material
    }

    pub fn into_material(self) -> OpaqueMaterial {
        self.material
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_material_without_switches_writes_none_and_bad_names_are_refused() {
        let write = |switches: &[(&str, bool)]| {
            MaterialSource::new(OpaqueMaterial {
                shader_switches: switches
                    .iter()
                    .map(|(name, on)| ((*name).to_owned(), *on))
                    .collect(),
                ..Default::default()
            })
            .and_then(|source| source.write_json())
            .map(|bytes| String::from_utf8(bytes).unwrap())
        };
        assert!(!write(&[]).unwrap().contains("switches"));
        let stored = write(&[("moss", false)]).unwrap();
        assert!(stored.contains("\"shader_switches\""), "{stored}");
        for name in ["", "2nd", "a b", "var", "surface"] {
            let error = write(&[(name, true)]).unwrap_err().to_string();
            assert!(error.contains(&format!("switch name {name:?}")), "{error}");
        }
    }

    #[test]
    fn material_source_roundtrips_all_opaque_material_fields() {
        let material = OpaqueMaterial {
            name: Some("Brushed Bronze".into()),
            tint: [0.72, 0.45, 0.21],
            opacity: 0.75,
            alpha_mode: AlphaMode::Mask,
            alpha_cutoff: 0.42,
            emission_color: [0.05, 0.02, 0.0],
            emission_intensity: 3.5,
            metallic: 0.85,
            normal_scale: 1.4,
            occlusion_strength: 0.75,
            double_sided: true,
            base_color_render_texture: None,
            base_color_texture: Some("bronze-albedo".into()),
            roughness_texture: Some("bronze-rough".into()),
            metallic_texture: Some("bronze-metal".into()),
            normal_texture: Some("bronze-normal".into()),
            emissive_texture: Some("bronze-emissive".into()),
            occlusion_texture: Some("bronze-ao".into()),
            // Terrain layers take their slots; surface_layers tests set them.
            height_texture: None,
            height: 0.02,
            coat: 0.0,
            coat_roughness: 0.4,
            coat_texture: None,
            coat_roughness_texture: None,
            terrain_layers: vec!["grass".into(), "rock".into()],
            terrain_layer_tiling: vec![1.0, 4.0],
            terrain_layer_normals: vec![None, Some("rock-normal".into())],
            terrain_layer_normal_strength: vec![1.0, 0.5],
            shader_textures: Vec::new(),
            uv_tiling: [2.0, 3.0],
            uv_offset: [0.25, -0.5],
            filter: TextureFilter::Nearest,
            address: TextureAddress::Clamp,
            response: MaterialResponse::Dielectric { roughness: 0.35 },
            surface_shader: Some(
                "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }"
                    .into(),
            ),
            material_graph: None,
            shader_parameters: std::collections::BTreeMap::from([
                ("stripe".into(), [1.0, 0.5, 0.0, 0.0]),
                ("speed".into(), [2.5, 0.0, 0.0, 0.0]),
            ]),
            shader_switches: std::collections::BTreeMap::from([("moss".into(), false)]),
        };
        let source = MaterialSource::new(material.clone()).unwrap();
        let bytes = source.write_json().unwrap();
        assert!(bytes.ends_with(b"\n"));
        let decoded = MaterialSource::read_json(&bytes).unwrap();
        assert_eq!(decoded.material(), &material);
    }

    #[test]
    fn emission_intensity_defaults_to_one_and_stays_in_range() {
        let plain = MaterialSource::new(OpaqueMaterial::default()).unwrap();
        let bytes = plain.write_json().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(value["material"].get("emission_intensity").is_none());
        assert_eq!(
            MaterialSource::read_json(&bytes)
                .unwrap()
                .material()
                .emission_intensity,
            1.0
        );
        let scene_json = serde_json::to_value(OpaqueMaterial::default()).unwrap();
        assert!(scene_json.get("emission_intensity").is_none());
        let bright = OpaqueMaterial {
            emission_intensity: 1000.0,
            ..Default::default()
        };
        assert!(bright.validate().is_ok());
        assert_eq!(
            serde_json::to_value(&bright).unwrap()["emission_intensity"],
            serde_json::json!(1000.0)
        );
        for invalid in [-0.1, 1000.5, f32::NAN, f32::INFINITY] {
            let material = OpaqueMaterial {
                emission_intensity: invalid,
                ..Default::default()
            };
            assert!(material.validate().is_err(), "{invalid}");
            assert!(MaterialSource::new(material).is_err(), "{invalid}");
        }
    }

    #[test]
    fn terrain_layers_are_optional_and_at_most_three() {
        // A material without layers writes no key, so its file is unchanged.
        let plain = MaterialSource::new(OpaqueMaterial::default()).unwrap();
        let bytes = plain.write_json().unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("terrain_layers"));
        let scene_json = serde_json::to_value(OpaqueMaterial::default()).unwrap();
        assert!(scene_json.get("terrain_layers").is_none());
        let raw = br#"{"format":"rot-material","format_version":1,"material":{"tint":[1,1,1],"terrain_layers":["grass","rock","sand"]}}"#;
        let layered = MaterialSource::read_json(raw).unwrap();
        assert_eq!(layered.material().terrain_layers, ["grass", "rock", "sand"]);
        assert!(layered.material().has_any_texture());
        let four = br#"{"format":"rot-material","format_version":1,"material":{"tint":[1,1,1],"terrain_layers":["a","b","c","d"]}}"#;
        assert!(MaterialSource::read_json(four).is_err());
        let bad_id = br#"{"format":"rot-material","format_version":1,"material":{"tint":[1,1,1],"terrain_layers":[""]}}"#;
        assert!(MaterialSource::read_json(bad_id).is_err());
    }

    #[test]
    fn terrain_layer_tiling_round_trips_and_an_old_file_resaves_unchanged() {
        // A layered file written before per-layer tiling existed.
        let old = r#"{
  "format": "rot-material",
  "format_version": 1,
  "material": {
    "name": "Ground",
    "tint": [
      1.0,
      1.0,
      1.0
    ],
    "base_color_texture": "grass",
    "terrain_layers": [
      "rock",
      "sand"
    ],
    "uv_tiling": [
      12.0,
      12.0
    ],
    "filter": "linear",
    "address": "repeat"
  }
}
"#;
        let read = MaterialSource::read_json(old.as_bytes()).unwrap();
        assert!(read.material().terrain_layer_tiling.is_empty());
        assert_eq!(
            String::from_utf8(read.write_json().unwrap()).unwrap(),
            old,
            "the same bytes"
        );
        assert_eq!(read.material().terrain_layer_scale(0), 1.0);
        assert_eq!(read.material().terrain_layer_scale(2), 1.0);
        // All ones are omitted; any other value round-trips in the file
        // and in a scene, and a shorter list means 1 for the rest.
        let ones = OpaqueMaterial {
            terrain_layer_tiling: vec![1.0, 1.0],
            ..read.material().clone()
        };
        let text =
            String::from_utf8(MaterialSource::new(ones).unwrap().write_json().unwrap()).unwrap();
        assert!(!text.contains("terrain_layer_tiling"), "{text}");
        let coarse = OpaqueMaterial {
            terrain_layer_tiling: vec![0.25],
            ..read.material().clone()
        };
        assert_eq!(coarse.terrain_layer_scale(0), 1.0);
        assert_eq!(coarse.terrain_layer_scale(1), 0.25);
        assert_eq!(coarse.terrain_layer_scale(2), 1.0);
        let bytes = MaterialSource::new(coarse.clone())
            .unwrap()
            .write_json()
            .unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"terrain_layer_tiling\""));
        assert_eq!(
            MaterialSource::read_json(&bytes).unwrap().material(),
            &coarse
        );
        let scene_json = serde_json::to_vec(&coarse).unwrap();
        assert_eq!(
            serde_json::from_slice::<OpaqueMaterial>(&scene_json).unwrap(),
            coarse
        );
        // Out of range, non-finite, or more values than layers is refused by name.
        for (tiling, expected) in [
            (vec![0.01], "terrain_layer_tiling value"),
            (vec![65.0], "terrain_layer_tiling value"),
            (vec![f32::NAN], "terrain_layer_tiling value"),
            (vec![1.0, 2.0, 3.0], "terrain_layer_tiling has 3 values"),
        ] {
            let material = OpaqueMaterial {
                terrain_layer_tiling: tiling.clone(),
                ..read.material().clone()
            };
            let error = material.validate().unwrap_err().to_string();
            assert!(error.contains(expected), "{tiling:?}: {error}");
        }
        for edge in [0.05, 64.0] {
            let material = OpaqueMaterial {
                terrain_layer_tiling: vec![edge, edge],
                ..read.material().clone()
            };
            assert!(material.validate().is_ok(), "{edge}");
        }
    }

    #[test]
    fn terrain_layer_normals_round_trip_leave_defaults_out_and_refuse_extras() {
        let layered = br#"{"format":"rot-material","format_version":1,"material":{"tint":[1,1,1],"terrain_layers":["dirt","rock"]}}"#;
        let read = MaterialSource::read_json(layered).unwrap();
        assert!(read.material().terrain_layer_normals.is_empty());
        assert_eq!(read.material().terrain_layer_normal(1), None);
        assert_eq!(read.material().terrain_layer_normal_strength(2), 1.0);
        // No maps and strengths of 1 are left out of the file and the scene.
        let defaults = OpaqueMaterial {
            terrain_layer_normals: vec![None, None],
            terrain_layer_normal_strength: vec![1.0],
            ..read.material().clone()
        };
        let bytes = MaterialSource::new(defaults.clone())
            .unwrap()
            .write_json()
            .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains("terrain_layer_normal"), "{text}");
        let scene_json = serde_json::to_value(&defaults).unwrap();
        assert!(scene_json.get("terrain_layer_normals").is_none());
        assert!(scene_json.get("terrain_layer_normal_strength").is_none());
        // A map on the second layer only, at half strength, round-trips.
        let mapped = OpaqueMaterial {
            terrain_layer_normals: vec![None, Some("rock-normal".into())],
            terrain_layer_normal_strength: vec![1.0, 0.5],
            ..read.material().clone()
        };
        assert_eq!(mapped.terrain_layer_normal(2), Some("rock-normal"));
        assert_eq!(mapped.terrain_layer_normal_strength(2), 0.5);
        assert!(mapped.has_any_texture());
        let bytes = MaterialSource::new(mapped.clone())
            .unwrap()
            .write_json()
            .unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("\"terrain_layer_normals\""), "{text}");
        assert!(text.contains("\"terrain_layer_normal_strength\""), "{text}");
        assert_eq!(
            MaterialSource::read_json(&bytes).unwrap().material(),
            &mapped
        );
        let scene_json = serde_json::to_vec(&mapped).unwrap();
        assert_eq!(
            serde_json::from_slice::<OpaqueMaterial>(&scene_json).unwrap(),
            mapped
        );
        // A fourth normal map, more entries than layers, a strength out of
        // range or a bad ID is refused by name.
        let material = |fields: &str| {
            format!(
                r#"{{"format":"rot-material","format_version":1,"material":{{"tint":[1,1,1],{fields}}}}}"#
            )
        };
        for (refused, expected) in [
            (
                r#""terrain_layers":["a","b","c"],"terrain_layer_normals":[null,null,null,"d"]"#,
                "terrain_layer_normals has 4 values but the material has 3 terrain layers",
            ),
            (
                r#""terrain_layers":["a"],"terrain_layer_normals":[null,"b"]"#,
                "terrain_layer_normals has 2 values",
            ),
            (
                r#""terrain_layers":["a"],"terrain_layer_normal_strength":[2.5]"#,
                "terrain_layer_normal_strength value 2.5 must be in 0..=2",
            ),
            (
                r#""terrain_layers":["a"],"terrain_layer_normal_strength":[-0.5]"#,
                "terrain_layer_normal_strength value",
            ),
            (
                r#""terrain_layers":["a"],"terrain_layer_normal_strength":[1,1]"#,
                "terrain_layer_normal_strength has 2 values",
            ),
            (
                r#""terrain_layers":["a"],"terrain_layer_normals":[""]"#,
                "id requires",
            ),
        ] {
            let error = MaterialSource::read_json(material(refused).as_bytes())
                .err()
                .unwrap_or_else(|| panic!("{refused} was accepted"))
                .to_string();
            assert!(error.contains(expected), "{refused}: {error}");
        }
        for edge in [0.0, 2.0] {
            let material = OpaqueMaterial {
                terrain_layer_normal_strength: vec![edge, edge],
                ..read.material().clone()
            };
            assert!(material.validate().is_ok(), "{edge}");
        }
        let nan = OpaqueMaterial {
            terrain_layer_normal_strength: vec![f32::NAN],
            ..read.material().clone()
        };
        assert!(nan.validate().is_err());
    }

    #[test]
    fn shader_textures_round_trip_and_never_sit_beside_terrain_layers() {
        // A file written before shader textures existed re-saves unchanged.
        let old = r#"{
  "format": "rot-material",
  "format_version": 1,
  "material": {
    "name": "Crate",
    "tint": [
      0.8,
      0.5,
      0.2
    ],
    "base_color_texture": "crate",
    "filter": "linear",
    "address": "repeat",
    "surface_shader": "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }"
  }
}
"#;
        let read = MaterialSource::read_json(old.as_bytes()).unwrap();
        assert!(read.material().shader_textures.is_empty());
        assert_eq!(
            String::from_utf8(read.write_json().unwrap()).unwrap(),
            old,
            "the same bytes"
        );
        assert!(serde_json::to_value(read.material())
            .unwrap()
            .get("shader_textures")
            .is_none());
        // Both slots round-trip in the file and in a scene; `linear` is
        // written only when set, and an empty slot reads back empty.
        let shaded = OpaqueMaterial {
            shader_textures: vec![
                crate::ShaderTexture::default(),
                crate::ShaderTexture {
                    texture: Some("noise".into()),
                    linear: true,
                },
            ],
            ..read.material().clone()
        };
        let bytes = MaterialSource::new(shaded.clone())
            .unwrap()
            .write_json()
            .unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("\"shader_textures\""), "{text}");
        assert_eq!(text.matches("\"linear\": ").count(), 1, "{text}");
        assert_eq!(
            MaterialSource::read_json(&bytes).unwrap().material(),
            &shaded
        );
        let scene_json = serde_json::to_vec(&shaded).unwrap();
        assert_eq!(
            serde_json::from_slice::<OpaqueMaterial>(&scene_json).unwrap(),
            shaded
        );
        assert!(shaded.has_any_texture());
        assert_eq!(shaded.shader_texture_ids().collect::<Vec<_>>(), ["noise"]);
        // At most two, valid IDs, known keys, and never with terrain layers.
        let material = |slots: &str| {
            format!(
                r#"{{"format":"rot-material","format_version":1,"material":{{"tint":[1,1,1],{slots}}}}}"#
            )
        };
        for (refused, expected) in [
            (
                r#""shader_textures":[{},{},{}]"#,
                "at most 2 shader textures",
            ),
            (r#""shader_textures":[{"texture":""}]"#, "id requires"),
            (
                r#""shader_textures":[{"texture":"a","srgb":true}]"#,
                "unknown field",
            ),
            (
                r#""terrain_layers":["grass"],"shader_textures":[{"texture":"noise"}]"#,
                "terrain_layers and shader_textures",
            ),
        ] {
            let error = MaterialSource::read_json(material(refused).as_bytes())
                .err()
                .unwrap_or_else(|| panic!("{refused} was accepted"))
                .to_string();
            assert!(error.contains(expected), "{refused}: {error}");
        }
        let mut both = shaded.clone();
        both.terrain_layers = vec!["grass".into()];
        assert!(both.validate().is_err());
    }

    #[test]
    fn shader_parameters_are_optional_and_an_old_file_resaves_unchanged() {
        // A file written before shader parameters existed: a shader, no values.
        let old = r#"{
  "format": "rot-material",
  "format_version": 1,
  "material": {
    "name": "Crate",
    "tint": [
      0.8,
      0.5,
      0.2
    ],
    "filter": "linear",
    "address": "repeat",
    "response": {
      "type": "dielectric",
      "roughness": 0.5
    },
    "surface_shader": "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }"
  }
}
"#;
        let read = MaterialSource::read_json(old.as_bytes()).unwrap();
        assert!(read.material().shader_parameters.is_empty());
        assert_eq!(
            String::from_utf8(read.write_json().unwrap()).unwrap(),
            old,
            "the same bytes"
        );
        let scene_json = serde_json::to_value(read.material()).unwrap();
        assert!(scene_json.get("shader_parameters").is_none());
        // Values round-trip in the file and in a scene, kept whether or not
        // the shader declares them.
        let with_values = OpaqueMaterial {
            shader_parameters: std::collections::BTreeMap::from([
                ("stripe".into(), [0.9, 0.1, 0.1, 0.0]),
                ("not_declared".into(), [3.0, 0.0, 0.0, 0.0]),
            ]),
            ..read.material().clone()
        };
        let bytes = MaterialSource::new(with_values.clone())
            .unwrap()
            .write_json()
            .unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"shader_parameters\""));
        assert_eq!(
            MaterialSource::read_json(&bytes).unwrap().material(),
            &with_values
        );
        let scene_json = serde_json::to_vec(&with_values).unwrap();
        assert_eq!(
            serde_json::from_slice::<OpaqueMaterial>(&scene_json).unwrap(),
            with_values
        );
        // Names are identifiers and values are finite.
        for (name, value) in [
            ("", [0.0; 4]),
            ("2fast", [0.0; 4]),
            ("has space", [0.0; 4]),
            ("speed", [f32::NAN, 0.0, 0.0, 0.0]),
            ("speed", [0.0, 0.0, 0.0, f32::INFINITY]),
        ] {
            let material = OpaqueMaterial {
                shader_parameters: std::collections::BTreeMap::from([(name.into(), value)]),
                ..Default::default()
            };
            assert!(material.validate().is_err(), "{name:?} {value:?}");
        }
        let many = OpaqueMaterial {
            shader_parameters: (0..=crate::MAX_SHADER_PARAMETER_VALUES)
                .map(|index| (format!("p{index}"), [0.0; 4]))
                .collect(),
            ..Default::default()
        };
        assert!(many.validate().is_err());
    }

    #[test]
    fn unlit_material_source_roundtrips_and_denies_roughness() {
        let source = MaterialSource::new(OpaqueMaterial {
            response: MaterialResponse::Unlit,
            ..Default::default()
        })
        .unwrap();
        let bytes = source.write_json().unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value["material"]["response"],
            serde_json::json!({"type":"unlit"})
        );
        assert_eq!(MaterialSource::read_json(&bytes).unwrap(), source);

        value["material"]["response"]["roughness"] = serde_json::json!(0.5);
        assert!(MaterialSource::read_json(&serde_json::to_vec(&value).unwrap()).is_err());
    }

    #[test]
    fn minimal_hand_written_material_uses_expected_defaults() {
        let raw = br#"{
  "format": "rot-material",
  "format_version": 1,
  "material": {
    "name": "Red",
    "tint": [0.8, 0.1, 0.1]
  }
}
"#;
        let decoded = MaterialSource::read_json(raw).unwrap();
        assert_eq!(
            decoded.material(),
            &OpaqueMaterial {
                name: Some("Red".into()),
                tint: [0.8, 0.1, 0.1],
                ..OpaqueMaterial::default()
            }
        );
    }

    #[test]
    fn material_source_rejects_bad_format_version_unknown_fields_and_invalid_values() {
        let wrong_format = br#"{"format":"other","format_version":1,"material":{"tint":[1,1,1]}}"#;
        assert!(MaterialSource::read_json(wrong_format).is_err());

        let wrong_version =
            br#"{"format":"rot-material","format_version":2,"material":{"tint":[1,1,1]}}"#;
        assert!(matches!(
            MaterialSource::read_json(wrong_version),
            Err(SceneError::UnsupportedVersion(2))
        ));

        let unknown_field = br#"{"format":"rot-material","format_version":1,"extra":true,"material":{"tint":[1,1,1]}}"#;
        assert!(MaterialSource::read_json(unknown_field).is_err());

        let unknown_mat_field = br#"{"format":"rot-material","format_version":1,"material":{"tint":[1,1,1],"unknown_future_field":1.0}}"#;
        assert!(MaterialSource::read_json(unknown_mat_field).is_err());

        let bad_tint =
            br#"{"format":"rot-material","format_version":1,"material":{"tint":[2.0,0.0,0.0]}}"#;
        assert!(MaterialSource::read_json(bad_tint).is_err());

        let bad_roughness = br#"{"format":"rot-material","format_version":1,"material":{"tint":[1,1,1],"response":{"type":"dielectric","roughness":2.5}}}"#;
        assert!(MaterialSource::read_json(bad_roughness).is_err());
    }
}
