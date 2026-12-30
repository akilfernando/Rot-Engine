//! Shared material wire parsing and validation helpers.
use rot_scene::OpaqueMaterial;
use serde_json::{Map, Value};

type CommandError = (String, String);

fn error(code: &str, message: impl Into<String>) -> CommandError {
    (code.into(), message.into())
}

pub(super) fn exact_keys(map: &Map<String, Value>, required: &[&str], optional: &[&str]) -> bool {
    required.iter().all(|field| map.contains_key(*field))
        && map
            .keys()
            .all(|field| required.contains(&field.as_str()) || optional.contains(&field.as_str()))
}

pub(super) fn number(value: &Value) -> Result<u64, CommandError> {
    let text = value
        .as_str()
        .filter(|text| {
            !text.is_empty()
                && (*text == "0" || !text.starts_with('0'))
                && text.bytes().all(|byte| byte.is_ascii_digit())
        })
        .ok_or_else(|| {
            error(
                "invalid_arguments",
                "Expected a canonical decimal u64 string",
            )
        })?;
    text.parse()
        .map_err(|_| error("invalid_arguments", "Decimal value exceeds u64"))
}

pub(super) fn id(value: &Value) -> Result<&str, CommandError> {
    let id = value
        .as_str()
        .ok_or_else(|| error("invalid_arguments", "Expected a stable ID string"))?;
    rot_scene::validate_id(id)
        .map_err(|failure| error("invalid_arguments", failure.to_string()))?;
    Ok(id)
}

pub(super) fn optional_name(value: Option<&Value>) -> Result<Option<String>, CommandError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => {
            let candidate = OpaqueMaterial {
                name: Some(name.clone()),
                ..OpaqueMaterial::default()
            };
            candidate
                .validate()
                .map_err(|failure| error("invalid_arguments", failure.to_string()))?;
            Ok(candidate.name)
        }
        _ => Err(error(
            "invalid_arguments",
            "Display name must be string or null",
        )),
    }
}

fn rgb(value: &Value, label: &str) -> Result<[f32; 3], CommandError> {
    let tint = value
        .as_array()
        .filter(|tint| tint.len() == 3)
        .ok_or_else(|| {
            error(
                "invalid_arguments",
                format!("{label} requires three numeric channels"),
            )
        })?;
    let mut channels = [0.0; 3];
    for (channel, value) in channels.iter_mut().zip(tint) {
        // Validate the wire number before f32 narrowing can round into range.
        *channel = value
            .as_f64()
            .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
            .ok_or_else(|| {
                error(
                    "invalid_arguments",
                    format!("{label} must be finite in 0..=1"),
                )
            })? as f32;
    }
    Ok(channels)
}

/// Named shader parameter values: each a number or one to four numbers,
/// padded with zeros. Null or an empty object clears them.
fn shader_parameters(
    value: &Value,
) -> Result<std::collections::BTreeMap<String, [f32; 4]>, CommandError> {
    let invalid = || {
        error(
            "invalid_arguments",
            "shader_parameters must map names to a number or one to four finite numbers, or be null",
        )
    };
    let entries = match value {
        Value::Null => return Ok(Default::default()),
        Value::Object(entries) => entries,
        _ => return Err(invalid()),
    };
    entries
        .iter()
        .map(|(name, value)| {
            let numbers = match value {
                Value::Array(numbers) if (1..=4).contains(&numbers.len()) => numbers.as_slice(),
                Value::Number(_) => std::slice::from_ref(value),
                _ => return Err(invalid()),
            };
            let mut lanes = [0.0; 4];
            for (lane, number) in lanes.iter_mut().zip(numbers) {
                *lane = number
                    .as_f64()
                    .map(|number| number as f32)
                    .filter(|number| number.is_finite())
                    .ok_or_else(invalid)?;
            }
            Ok((name.clone(), lanes))
        })
        .collect()
}

/// A material from its wire form. Each `function` node of a graph takes
/// its digest and stored copy from `functions`, the project's readable
/// Material Function files; its shader may read the `shared` values.
pub(super) fn material(
    value: &Value,
    prior: Option<&OpaqueMaterial>,
    functions: &rot_scene::MaterialFunctionLibrary,
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) -> Result<OpaqueMaterial, CommandError> {
    let map = value
        .as_object()
        .filter(|map| {
            exact_keys(
                map,
                &["tint", "base_color_texture", "filter", "address"],
                &[
                    "name",
                    "response",
                    "base_color_render_texture",
                    "roughness_texture",
                    "metallic_texture",
                    "normal_texture",
                    "emissive_texture",
                    "occlusion_texture",
                    "terrain_layers",
                    "terrain_layer_tiling",
                    "terrain_layer_normals",
                    "terrain_layer_normal_strength",
                    "shader_textures",
                    "shader_switches",
                    "emission_color",
                    "emission_intensity",
                    "metallic",
                    "normal_scale",
                    "occlusion_strength",
                    "double_sided",
                    "opacity",
                    "alpha_mode",
                    "alpha_cutoff",
                    "uv_tiling",
                    "uv_offset",
                    "surface_shader",
                    "material_graph",
                    "shader_parameters",
                    "height_texture",
                    "height",
                    "coat",
                    "coat_roughness",
                    "coat_texture",
                    "coat_roughness_texture",
                ],
            )
        })
        .ok_or_else(|| {
            error(
                "invalid_arguments",
                "Expected the complete opaque material shape",
            )
        })?;
    let scalar = |key: &str, min: f64, max: f64, fallback: f32, label: &str| match map.get(key) {
        None => Ok(fallback),
        Some(value) => value
            .as_f64()
            .filter(|v| v.is_finite() && (min..=max).contains(v))
            .map(|v| v as f32)
            .ok_or_else(|| {
                error(
                    "invalid_arguments",
                    format!("{label} must be finite in {min}..={max}"),
                )
            }),
    };
    let optional_slot = |key: &str| -> Result<Option<String>, CommandError> {
        match map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => Ok(Some(id(value)?.into())),
        }
    };
    let uv_pair = |key: &str, fallback: [f32; 2]| {
        map.get(key)
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map(|value| value.unwrap_or(fallback))
            .map_err(|_| {
                error(
                    "invalid_arguments",
                    format!("{key} must be two finite numbers"),
                )
            })
    };
    // Omitted keeps each of these, and null clears a map.
    let kept_slot = |key: &str, kept: fn(&OpaqueMaterial) -> &Option<String>| match map.get(key) {
        None => Ok(prior.and_then(|prior| kept(prior).clone())),
        Some(_) => optional_slot(key),
    };
    let shader_parameters = match map.get("shader_parameters") {
        None => prior.map_or_else(Default::default, |prior| prior.shader_parameters.clone()),
        Some(value) => shader_parameters(value)?,
    };
    let mut candidate = OpaqueMaterial {
        surface_shader: prior.and_then(|prior| prior.surface_shader.clone()),
        material_graph: prior.and_then(|prior| prior.material_graph.clone()),
        shader_parameters,
        uv_tiling: uv_pair("uv_tiling", prior.map_or([1.0; 2], |value| value.uv_tiling))?,
        uv_offset: uv_pair("uv_offset", prior.map_or([0.0; 2], |value| value.uv_offset))?,
        name: optional_name(map.get("name"))?,
        response: map
            .get("response")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| {
                error(
                    "invalid_arguments",
                    format!("Invalid material response: {e}"),
                )
            })?
            .unwrap_or_default(),
        tint: rgb(&map["tint"], "Tint")?,
        emission_color: match map.get("emission_color") {
            Some(value) => rgb(value, "Emission Color")?,
            None => prior.map_or([0.0; 3], |prior| prior.emission_color),
        },
        emission_intensity: scalar(
            "emission_intensity",
            0.0,
            f64::from(rot_scene::MAX_EMISSION_INTENSITY),
            prior.map_or(1.0, |prior| prior.emission_intensity),
            "Emission Intensity",
        )?,
        metallic: scalar(
            "metallic",
            0.0,
            1.0,
            prior.map_or(0.0, |prior| prior.metallic),
            "Metallic",
        )?,
        normal_scale: scalar(
            "normal_scale",
            0.0,
            2.0,
            prior.map_or(1.0, |prior| prior.normal_scale),
            "Normal Scale",
        )?,
        occlusion_strength: scalar(
            "occlusion_strength",
            0.0,
            1.0,
            prior.map_or(1.0, |prior| prior.occlusion_strength),
            "Occlusion Strength",
        )?,
        double_sided: match map.get("double_sided") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| error("invalid_arguments", "Double Sided must be true or false"))?,
            None => prior.is_some_and(|material| material.double_sided),
        },
        opacity: scalar(
            "opacity",
            0.0,
            1.0,
            prior.map_or(1.0, |prior| prior.opacity),
            "Opacity",
        )?,
        alpha_mode: match map.get("alpha_mode") {
            Some(value) => serde_json::from_value(value.clone()).map_err(|_| {
                error(
                    "invalid_arguments",
                    "Alpha Mode must be opaque, mask, or blend",
                )
            })?,
            None => prior.map_or(rot_scene::AlphaMode::Opaque, |material| material.alpha_mode),
        },
        alpha_cutoff: scalar(
            "alpha_cutoff",
            0.0,
            1.0,
            prior.map_or(0.5, |prior| prior.alpha_cutoff),
            "Alpha Cutoff",
        )?,
        base_color_texture: if map["base_color_texture"].is_null() {
            None
        } else {
            Some(id(&map["base_color_texture"])?.into())
        },
        base_color_render_texture: optional_slot("base_color_render_texture")?
            .map(rot_scene::camera_output::RenderTextureName),
        roughness_texture: optional_slot("roughness_texture")?,
        metallic_texture: optional_slot("metallic_texture")?,
        normal_texture: optional_slot("normal_texture")?,
        emissive_texture: optional_slot("emissive_texture")?,
        occlusion_texture: optional_slot("occlusion_texture")?,
        height_texture: kept_slot("height_texture", |prior| &prior.height_texture)?,
        height: scalar(
            "height",
            0.0,
            f64::from(rot_scene::MAX_HEIGHT),
            prior.map_or(rot_scene::DEFAULT_HEIGHT, |prior| prior.height),
            "Height",
        )?,
        coat: scalar(
            "coat",
            0.0,
            1.0,
            prior.map_or(0.0, |prior| prior.coat),
            "Coat",
        )?,
        coat_roughness: scalar(
            "coat_roughness",
            0.0,
            1.0,
            prior.map_or(rot_scene::DEFAULT_COAT_ROUGHNESS, |prior| {
                prior.coat_roughness
            }),
            "Coat Roughness",
        )?,
        coat_texture: kept_slot("coat_texture", |prior| &prior.coat_texture)?,
        coat_roughness_texture: kept_slot("coat_roughness_texture", |prior| {
            &prior.coat_roughness_texture
        })?,
        // Omitted keeps the present layers; null or [] clears them.
        terrain_layers: match map.get("terrain_layers") {
            None => prior.map_or_else(Vec::new, |prior| prior.terrain_layers.clone()),
            Some(Value::Null) => Vec::new(),
            Some(Value::Array(layers)) if layers.len() <= rot_scene::MAX_TERRAIN_LAYERS => layers
                .iter()
                .map(|layer| id(layer).map(str::to_owned))
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(error(
                    "invalid_arguments",
                    "terrain_layers must be up to three texture IDs or null",
                ))
            }
        },
        // Omitted keeps them, null or [] resets every layer to 1; validation
        // below refuses more values than layers by name.
        terrain_layer_tiling: match map.get("terrain_layer_tiling") {
            None => prior.map_or_else(Vec::new, |prior| prior.terrain_layer_tiling.clone()),
            Some(Value::Null) => Vec::new(),
            Some(Value::Array(scales)) if scales.len() <= rot_scene::MAX_TERRAIN_LAYERS => scales
                .iter()
                .map(|scale| {
                    scale.as_f64().map(|scale| scale as f32).ok_or_else(|| {
                        error(
                            "invalid_arguments",
                            "terrain_layer_tiling must be up to three numbers or null",
                        )
                    })
                })
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(error(
                    "invalid_arguments",
                    "terrain_layer_tiling must be up to three numbers or null",
                ))
            }
        },
        // Omitted keeps them, null or [] clears them; null in the list is a
        // layer without one.
        terrain_layer_normals: match map.get("terrain_layer_normals") {
            None => prior.map_or_else(Vec::new, |prior| prior.terrain_layer_normals.clone()),
            Some(Value::Null) => Vec::new(),
            Some(Value::Array(maps)) if maps.len() <= rot_scene::MAX_TERRAIN_LAYERS => maps
                .iter()
                .map(|map| match map {
                    Value::Null => Ok(None),
                    map => id(map).map(|id| Some(id.to_owned())),
                })
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(error(
                    "invalid_arguments",
                    "terrain_layer_normals must be up to three texture IDs or nulls",
                ))
            }
        },
        // Omitted keeps them, null or [] resets every layer to 1.
        terrain_layer_normal_strength: match map.get("terrain_layer_normal_strength") {
            None => prior.map_or_else(Vec::new, |prior| {
                prior.terrain_layer_normal_strength.clone()
            }),
            Some(Value::Null) => Vec::new(),
            Some(Value::Array(values)) if values.len() <= rot_scene::MAX_TERRAIN_LAYERS => values
                .iter()
                .map(|value| {
                    value.as_f64().map(|value| value as f32).ok_or_else(|| {
                        error(
                            "invalid_arguments",
                            "terrain_layer_normal_strength must be up to three numbers or null",
                        )
                    })
                })
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(error(
                    "invalid_arguments",
                    "terrain_layer_normal_strength must be up to three numbers or null",
                ))
            }
        },
        // The same for its switches.
        shader_switches: match map.get("shader_switches") {
            None => prior.map_or_else(Default::default, |prior| prior.shader_switches.clone()),
            Some(Value::Null) => Default::default(),
            Some(wire) => serde_json::from_value(wire.clone()).map_err(|_| {
                error(
                    "invalid_arguments",
                    "shader_switches must map names to true or false, or be null",
                )
            })?,
        },
        // The same: omitted keeps them, null or [] clears them.
        shader_textures: match map.get("shader_textures") {
            None => prior.map_or_else(Vec::new, |prior| prior.shader_textures.clone()),
            Some(Value::Null) => Vec::new(),
            Some(Value::Array(slots)) if slots.len() <= rot_scene::MAX_SHADER_TEXTURES => {
                slots.iter().map(shader_texture).collect::<Result<_, _>>()?
            }
            Some(_) => {
                return Err(error(
                    "invalid_arguments",
                    "shader_textures must be up to two {texture, linear} entries or null",
                ))
            }
        },
        filter: serde_json::from_value(map["filter"].clone())
            .map_err(|_| error("invalid_arguments", "Filter must be nearest or linear"))?,
        address: serde_json::from_value(map["address"].clone())
            .map_err(|_| error("invalid_arguments", "Address must be repeat or clamp"))?,
    };
    // Kept values follow the layers that remain.
    let layers = candidate.terrain_layers.len();
    if !map.contains_key("terrain_layer_tiling") {
        candidate.terrain_layer_tiling.truncate(layers);
    }
    if !map.contains_key("terrain_layer_normals") {
        candidate.terrain_layer_normals.truncate(layers);
    }
    if !map.contains_key("terrain_layer_normal_strength") {
        candidate.terrain_layer_normal_strength.truncate(layers);
    }
    apply_shader_fields(&mut candidate, map, functions, shared)?;
    candidate
        .restore_graph_parameter_defaults()
        .map_err(|failure| error("invalid_arguments", failure.to_string()))?;
    candidate
        .validate()
        .map_err(|failure| error("invalid_arguments", failure.to_string()))?;
    Ok(candidate)
}

/// One `shader_textures` entry: a texture ID or null, and `linear`.
fn shader_texture(value: &Value) -> Result<rot_scene::ShaderTexture, CommandError> {
    let invalid = || {
        error(
            "invalid_arguments",
            "Each shader_textures entry is {texture: ID or null, linear: true or false}",
        )
    };
    let entry = value.as_object().ok_or_else(invalid)?;
    if entry.keys().any(|key| key != "texture" && key != "linear") {
        return Err(invalid());
    }
    Ok(rot_scene::ShaderTexture {
        texture: match entry.get("texture") {
            None | Some(Value::Null) => None,
            Some(value) => Some(id(value)?.to_owned()),
        },
        linear: match entry.get("linear") {
            None => false,
            Some(value) => value.as_bool().ok_or_else(invalid)?,
        },
    })
}

fn apply_shader_fields(
    material: &mut OpaqueMaterial,
    map: &Map<String, Value>,
    functions: &rot_scene::MaterialFunctionLibrary,
    shared: Option<&rot_scene::shader_values::ShaderValues>,
) -> Result<(), CommandError> {
    let shader = map.get("surface_shader");
    let graph = map.get("material_graph");
    if let Some(graph) = graph.filter(|graph| !graph.is_null()) {
        if shader.is_some_and(|shader| !shader.is_null()) {
            return Err(error(
                "shader_mode_conflict",
                "Choose a material graph or WGSL.",
            ));
        }
        let mut graph: rot_scene::MaterialGraph = serde_json::from_value(graph.clone())
            .map_err(|failure| error("invalid_graph", failure.to_string()))?;
        graph
            .fill_functions(functions)
            .map_err(|failure| error("invalid_graph", failure.to_string()))?;
        if material
            .material_graph
            .as_deref()
            .map(|graph| graph.authored())
            != Some(&graph)
        {
            material
                .set_material_graph(graph)
                .map_err(|failure| error("invalid_graph", failure.to_string()))?;
            super::component_material_graph::check_shared(material, shared)
                .map_err(|failure| error("invalid_graph", failure.to_string()))?;
        }
        return Ok(());
    }
    if graph.is_some_and(Value::is_null) && material.material_graph.is_some() {
        set_raw_shader(material, None)?;
    }
    match shader {
        None => {}
        Some(Value::Null) => {
            if material.material_graph.is_none() {
                set_raw_shader(material, None)?;
            }
        }
        Some(Value::String(source)) => {
            if material.material_graph.is_some() {
                return Err(error(
                    "shader_mode_conflict",
                    "Pass material_graph:null to replace the graph with WGSL.",
                ));
            }
            let resolved = rot_render::resolve_surface_shader(
                &source.as_str().into(),
                &material.shader_switches,
                shared,
            );
            rot_render::validate_surface_shader(&resolved)
                .map_err(|message| error("invalid_shader", message))?;
            set_raw_shader(material, Some(source))?;
        }
        Some(_) => {
            return Err(error(
                "invalid_arguments",
                "surface_shader must be WGSL source text or null",
            ));
        }
    }
    Ok(())
}

fn set_raw_shader(material: &mut OpaqueMaterial, source: Option<&str>) -> Result<(), CommandError> {
    material
        .set_surface_shader(source.map(std::sync::Arc::from))
        .map_err(|failure| error("invalid_shader", failure.to_string()))
}
