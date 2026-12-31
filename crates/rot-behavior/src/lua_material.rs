//! `MeshRenderer.material`, `MeshRenderer:set_material(material [, slot])`
//! and the per-object values `set_material_value`, `material_value` and
//! `reset_material_values`.
//!
//! A script names a material by its asset ID, the string an `"asset"`
//! script property gives. The scene keeps a copy of each material a script
//! property names, so the ID resolves in Play and in a built game.
//!
//! Per-object values are drawn from a copy of the renderer's material made
//! for that renderer alone (see `MeshRuntimeOverride::material_values`).
use super::*;
use rot_scene::{
    AlphaMode, MaterialOverrides, MaterialResponse, OpaqueMaterial, MAX_SCRIPT_MATERIAL_COPIES,
};

/// The value names besides the shader's own parameters, in the order an
/// error lists them.
const VALUE_NAMES: [&str; 13] = [
    "tint",
    "opacity",
    "emission_color",
    "emission_intensity",
    "metallic",
    "roughness",
    "normal_scale",
    "occlusion_strength",
    "height",
    "coat",
    "coat_roughness",
    "uv_tiling",
    "uv_offset",
];

/// Of those, the names that came after shaders had parameters: a shader's
/// own parameter of the name keeps it.
const PARAMETERS_KEEP: [&str; 3] = ["height", "coat", "coat_roughness"];

/// The material a renderer draws after this session's committed writes.
pub(super) fn committed_material<'a>(
    snapshot: &'a CallbackSnapshot,
    mesh: &'a MeshSlot,
) -> Option<&'a str> {
    snapshot
        .visual_overrides
        .meshes
        .get(&mesh.id)
        .and_then(|ov| ov.material.as_deref())
        .or(mesh.authored_material.as_deref())
}

fn committed_values(snapshot: &CallbackSnapshot, id: &str) -> Option<Arc<MaterialOverrides>> {
    snapshot
        .visual_overrides
        .meshes
        .get(id)
        .and_then(|ov| ov.material_values.clone())
}

fn handle_index(
    snapshot: &CallbackSnapshot,
    handle: &MeshRendererHandle,
    method: &str,
) -> mlua::Result<usize> {
    handle.index_in(snapshot)?.ok_or_else(|| {
        mlua::Error::runtime(format!(
            "{method} requires a MeshRenderer from the current Play session"
        ))
    })
}

/// The material a renderer will draw once this tick commits: a swap staged
/// this tick wins over the committed one.
fn staged_material(snapshot: &CallbackSnapshot, index: usize) -> Option<String> {
    let mesh = &snapshot.lookup.meshes[index];
    snapshot
        .writes
        .borrow()
        .meshes
        .get(&mesh.id)
        .and_then(|ov| ov.material.clone())
        .or_else(|| committed_material(snapshot, mesh).map(str::to_owned))
}

fn material_for<'a>(
    snapshot: &'a CallbackSnapshot,
    id: Option<&str>,
    method: &str,
) -> mlua::Result<&'a OpaqueMaterial> {
    let id = id.ok_or_else(|| {
        mlua::Error::runtime(format!(
            "{method}: this Mesh Renderer has no material; assign one in the Inspector or with set_material"
        ))
    })?;
    snapshot.lookup.scene.materials.get(id).ok_or_else(|| {
        mlua::Error::runtime(format!("{method}: material \"{id}\" is not in this game"))
    })
}

/// What one value name refers to in a material.
#[derive(Clone, Copy)]
enum ValueKind {
    Field(rot_scene::OverrideField),
    /// A shader or graph parameter with this many numbers.
    Parameter(usize),
}

fn value_kind(material: &OpaqueMaterial, name: &str, method: &str) -> mlua::Result<ValueKind> {
    let kept = PARAMETERS_KEEP.contains(&name) && parameter_lanes(material, name).is_some();
    if VALUE_NAMES.contains(&name) && !kept {
        let field = rot_scene::OverrideField::from_key(name).expect("value names are field keys");
        return Ok(ValueKind::Field(field));
    }
    if let Some(lanes) = parameter_lanes(material, name) {
        return Ok(ValueKind::Parameter(lanes));
    }
    if material.shader_switches.contains_key(name)
        || material
            .surface_shader
            .as_deref()
            .is_some_and(|source| declares_switch(source, name))
    {
        return Err(mlua::Error::runtime(format!(
            "{method}: \"{name}\" is a shader switch, which a script cannot change; use set_material with a material that has it set"
        )));
    }
    let parameters: Vec<&str> = parameter_names(material).collect();
    let mut accepted = VALUE_NAMES.join(", ");
    if !parameters.is_empty() {
        accepted.push_str(", or this material's shader parameters ");
        accepted.push_str(&parameters.join(", "));
    }
    Err(mlua::Error::runtime(format!(
        "{method}: \"{name}\" is not a value of this material; use {accepted}"
    )))
}

/// Whether the shader has `override name`.
fn declares_switch(source: &str, name: &str) -> bool {
    source.split(';').any(|declaration| {
        let mut words = declaration
            .split(|c: char| c.is_whitespace() || c == ':')
            .filter(|word| !word.is_empty());
        words.any(|word| word == "override") && words.next() == Some(name)
    })
}

fn parameter_names(material: &OpaqueMaterial) -> impl Iterator<Item = &str> {
    material.shader_parameters.keys().map(String::as_str)
}

/// How many numbers a shader parameter holds: 1 for a graph's Float
/// parameters, 3 for its Color parameters, and for a surface shader the size its `surface` function
/// declares (`f32` or `vecN<f32>`). None when the material has no such
/// parameter.
fn parameter_lanes(material: &OpaqueMaterial, name: &str) -> Option<usize> {
    if let Some(graph) = &material.material_graph {
        if let Some((_, parameter)) = graph.parameters().find(|(parameter, _)| *parameter == name) {
            return Some(parameter.lanes());
        }
    }
    if !material.shader_parameters.contains_key(name) {
        return None;
    }
    Some(
        material
            .surface_shader
            .as_deref()
            .and_then(|source| declared_lanes(source, name))
            .unwrap_or(4),
    )
}

/// The size of `name` in the shader's `fn surface(...)` parameter list.
fn declared_lanes(source: &str, name: &str) -> Option<usize> {
    let start = source.find("fn surface")?;
    let open = start + source[start..].find('(')?;
    let close = open + source[open..].find(')')?;
    source[open + 1..close].split(',').find_map(|parameter| {
        let (declared, kind) = parameter.split_once(':')?;
        if declared.trim() != name {
            return None;
        }
        let kind: String = kind.chars().filter(|c| !c.is_whitespace()).collect();
        match kind.as_str() {
            "f32" => Some(1),
            "vec2<f32>" | "vec2f" => Some(2),
            "vec3<f32>" | "vec3f" => Some(3),
            "vec4<f32>" | "vec4f" => Some(4),
            _ => None,
        }
    })
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => Some(*n),
        Value::Integer(n) => Some(*n as f64),
        _ => None,
    }
}

/// A table of exactly `count` finite numbers.
fn numbers(value: &Value, count: usize) -> Option<Vec<f32>> {
    let Value::Table(table) = value else {
        return None;
    };
    if table.raw_len() != count {
        return None;
    }
    (1..=count)
        .map(|i| {
            let n = number(&table.raw_get::<Value>(i as i64).ok()?)?;
            n.is_finite().then_some(n as f32)
        })
        .collect()
}

fn ranged(
    method: &str,
    name: &str,
    value: &Value,
    range: std::ops::RangeInclusive<f32>,
) -> mlua::Result<f32> {
    let n = number(value).ok_or_else(|| {
        mlua::Error::runtime(format!(
            "{method}: {name} takes a number from {} to {}",
            range.start(),
            range.end()
        ))
    })? as f32;
    if !n.is_finite() || !range.contains(&n) {
        return Err(mlua::Error::runtime(format!(
            "{method}: {name} must be from {} to {}, got {n}",
            range.start(),
            range.end()
        )));
    }
    Ok(n)
}

fn color(method: &str, name: &str, value: &Value) -> mlua::Result<[f32; 3]> {
    numbers(value, 3)
        .filter(|rgb| rgb.iter().all(|c| (0.0..=1.0).contains(c)))
        .map(|rgb| [rgb[0], rgb[1], rgb[2]])
        .ok_or_else(|| {
            mlua::Error::runtime(format!(
                "{method}: {name} takes a colour {{r, g, b}} with each number from 0 to 1"
            ))
        })
}

fn pair(method: &str, name: &str, value: &Value) -> mlua::Result<[f32; 2]> {
    numbers(value, 2)
        .map(|xy| [xy[0], xy[1]])
        .ok_or_else(|| mlua::Error::runtime(format!("{method}: {name} takes two numbers {{x, y}}")))
}

/// Check one value against `material` and write it into `values`.
fn set_value(
    values: &mut MaterialOverrides,
    material: &OpaqueMaterial,
    name: &str,
    value: &Value,
) -> mlua::Result<()> {
    use rot_scene::OverrideField as F;
    const METHOD: &str = "set_material_value";
    match value_kind(material, name, METHOD)? {
        ValueKind::Field(F::Tint) => values.tint = Some(color(METHOD, name, value)?),
        ValueKind::Field(F::EmissionColor) => {
            values.emission_color = Some(color(METHOD, name, value)?);
        }
        ValueKind::Field(F::Opacity) => {
            if material.alpha_mode == AlphaMode::Opaque {
                return Err(mlua::Error::runtime(
                    "set_material_value: opacity needs a material whose Alpha Mode is Blend or Mask; this one is Opaque",
                ));
            }
            values.opacity = Some(ranged(METHOD, name, value, 0.0..=1.0)?);
        }
        ValueKind::Field(F::EmissionIntensity) => {
            values.emission_intensity = Some(ranged(
                METHOD,
                name,
                value,
                0.0..=rot_scene::MAX_EMISSION_INTENSITY,
            )?);
        }
        ValueKind::Field(F::Metallic) => {
            values.metallic = Some(ranged(METHOD, name, value, 0.0..=1.0)?);
        }
        ValueKind::Field(F::Roughness) => {
            if !matches!(material.response, MaterialResponse::Dielectric { .. }) {
                return Err(mlua::Error::runtime(
                    "set_material_value: roughness needs a material whose Surface is Nonmetallic",
                ));
            }
            values.roughness = Some(ranged(METHOD, name, value, 0.0..=1.0)?);
        }
        ValueKind::Field(F::NormalScale) => {
            values.normal_scale = Some(ranged(METHOD, name, value, 0.0..=2.0)?);
        }
        ValueKind::Field(F::OcclusionStrength) => {
            values.occlusion_strength = Some(ranged(METHOD, name, value, 0.0..=1.0)?);
        }
        ValueKind::Field(F::Height) => {
            if material.height_texture.is_none() {
                return Err(mlua::Error::runtime(
                    "set_material_value: height needs a material with a Height Map",
                ));
            }
            values.height = Some(ranged(METHOD, name, value, 0.0..=rot_scene::MAX_HEIGHT)?);
        }
        ValueKind::Field(field @ (F::Coat | F::CoatRoughness)) => {
            if !matches!(material.response, MaterialResponse::Dielectric { .. }) {
                return Err(mlua::Error::runtime(format!(
                    "set_material_value: {name} needs a material whose Surface is Nonmetallic"
                )));
            }
            if !material.terrain_layers.is_empty() {
                return Err(mlua::Error::runtime(format!(
                    "set_material_value: {name} needs a material without Terrain Layers"
                )));
            }
            let value = Some(ranged(METHOD, name, value, 0.0..=1.0)?);
            if field == F::Coat {
                values.coat = value;
            } else {
                values.coat_roughness = value;
            }
        }
        ValueKind::Field(F::UvTiling) => values.uv_tiling = Some(pair(METHOD, name, value)?),
        ValueKind::Field(F::UvOffset) => values.uv_offset = Some(pair(METHOD, name, value)?),
        ValueKind::Field(_) => unreachable!("maps are not in VALUE_NAMES"),
        ValueKind::Parameter(lanes) => {
            let mut lane_values = [0.0; 4];
            if lanes == 1 {
                let n = number(value).filter(|n| n.is_finite()).ok_or_else(|| {
                    mlua::Error::runtime(format!("{METHOD}: {name} takes a number"))
                })?;
                lane_values[0] = n as f32;
            } else {
                let given = numbers(value, lanes).ok_or_else(|| {
                    mlua::Error::runtime(format!("{METHOD}: {name} takes {lanes} numbers"))
                })?;
                lane_values[..lanes].copy_from_slice(&given);
            }
            values
                .shader_parameters
                .insert(name.to_owned(), lane_values);
        }
    }
    Ok(())
}

/// One value as a script reads it: per-object when set, else the material's.
fn read_value(lua: &Lua, material: &OpaqueMaterial, name: &str) -> mlua::Result<Value> {
    use rot_scene::OverrideField as F;
    let table = |values: &[f32]| -> mlua::Result<Value> {
        lua.create_sequence_from(values.iter().map(|v| f64::from(*v)))
            .map(Value::Table)
    };
    let scalar = |value: f32| Ok(Value::Number(f64::from(value)));
    match value_kind(material, name, "material_value")? {
        ValueKind::Field(F::Tint) => table(&material.tint),
        ValueKind::Field(F::EmissionColor) => table(&material.emission_color),
        ValueKind::Field(F::Opacity) => scalar(material.opacity),
        ValueKind::Field(F::EmissionIntensity) => scalar(material.emission_intensity),
        ValueKind::Field(F::Metallic) => scalar(material.metallic),
        ValueKind::Field(F::Roughness) => match material.response {
            MaterialResponse::Dielectric { roughness } => scalar(roughness),
            _ => Ok(Value::Nil),
        },
        ValueKind::Field(F::NormalScale) => scalar(material.normal_scale),
        ValueKind::Field(F::OcclusionStrength) => scalar(material.occlusion_strength),
        ValueKind::Field(F::Height) => scalar(material.height),
        ValueKind::Field(F::Coat) => scalar(material.coat),
        ValueKind::Field(F::CoatRoughness) => scalar(material.coat_roughness),
        ValueKind::Field(F::UvTiling) => table(&material.uv_tiling),
        ValueKind::Field(F::UvOffset) => table(&material.uv_offset),
        ValueKind::Field(_) => unreachable!("maps are not in VALUE_NAMES"),
        ValueKind::Parameter(lanes) => {
            let stored = material
                .shader_parameters
                .get(name)
                .copied()
                .or_else(|| {
                    material.material_graph.as_ref().and_then(|graph| {
                        graph
                            .parameters()
                            .find(|(parameter, _)| *parameter == name)
                            .map(|(_, parameter)| parameter.default)
                    })
                })
                .unwrap_or_default();
            if lanes == 1 {
                scalar(stored[0])
            } else {
                table(&stored[..lanes])
            }
        }
    }
}

pub(super) fn add_fields<F: UserDataFields<MeshRendererHandle>>(fields: &mut F) {
    fields.add_field_method_get("material", |lua, handle| {
        let snapshot = current_callback(lua)?;
        Ok(handle.index_in(&snapshot)?.and_then(|index| {
            committed_material(&snapshot, &snapshot.lookup.meshes[index]).map(str::to_owned)
        }))
    });
}

/// Whether a material comes with an address, is not loaded, and no object
/// has it.
pub(super) fn waits_for(snapshot: &CallbackSnapshot, material: &str) -> bool {
    let given = snapshot.visual_overrides.meshes.values();
    let given = given.filter_map(|mesh| mesh.material.as_ref());
    let assets = &snapshot.lookup.session.assets;
    assets.waits_for(material, &snapshot.lookup.scene, given)
}

pub(super) fn add_methods<M: UserDataMethods<MeshRendererHandle>>(methods: &mut M) {
    methods.add_method(
        "set_material",
        |lua, handle, (material, slot): (Value, Option<Value>)| {
            let snapshot = current_callback(lua)?;
            handle_index(&snapshot, handle, "set_material")?;
            check_slot(slot.as_ref())?;
            let id = match &material {
                Value::String(text) => text.to_string_lossy(),
                _ => {
                    return Err(mlua::Error::runtime(
                        "set_material(material) expects a material asset ID, such as an \"asset\" script property",
                    ))
                }
            };
            if !snapshot.lookup.scene.materials.contains_key(&id) {
                return Err(mlua::Error::runtime(format!(
                    "set_material(material): \"{id}\" is not a material in this game; assign it to an \"asset\" script property so Play and the build include it"
                )));
            }
            if waits_for(&snapshot, &id) {
                return Err(mlua::Error::runtime(format!(
                    "set_material(material): \"{id}\" is not loaded; load it with host.assets.load first"
                )));
            }
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .meshes
                .entry(handle.id.clone())
                .or_default()
                .material = Some(id);
            Ok(())
        },
    );
    methods.add_method(
        "set_material_value",
        |lua, handle, (name, value): (String, Value)| {
            let snapshot = current_callback(lua)?;
            let index = handle_index(&snapshot, handle, "set_material_value")?;
            let material_id = staged_material(&snapshot, index);
            let material = material_for(&snapshot, material_id.as_deref(), "set_material_value")?;
            let staged = snapshot
                .writes
                .borrow()
                .meshes
                .get(&handle.id)
                .and_then(|ov| ov.material_values.clone());
            let committed = committed_values(&snapshot, &handle.id);
            let had_values = committed.as_ref().is_some_and(|values| !values.is_empty());
            let mut values = staged.or(committed).unwrap_or_default();
            if !had_values {
                let copies = snapshot
                    .visual_overrides
                    .meshes
                    .values()
                    .filter(|ov| ov.material_values.is_some())
                    .count();
                if copies >= MAX_SCRIPT_MATERIAL_COPIES {
                    return Err(mlua::Error::runtime(format!(
                        "set_material_value: at most {MAX_SCRIPT_MATERIAL_COPIES} Mesh Renderers may hold their own material values at once; call reset_material_values on ones that no longer need them"
                    )));
                }
            }
            set_value(Arc::make_mut(&mut values), material, &name, &value)?;
            snapshot.writes_dirty.set(true);
            snapshot
                .writes
                .borrow_mut()
                .meshes
                .entry(handle.id.clone())
                .or_default()
                .material_values = Some(values);
            Ok(())
        },
    );
    methods.add_method("material_value", |lua, handle, name: String| {
        let snapshot = current_callback(lua)?;
        let index = handle_index(&snapshot, handle, "material_value")?;
        let mesh = &snapshot.lookup.meshes[index];
        let shared = material_for(
            &snapshot,
            committed_material(&snapshot, mesh),
            "material_value",
        )?;
        let mut material = shared.clone();
        if let Some(values) = committed_values(&snapshot, &handle.id) {
            values.apply(&mut material);
        }
        read_value(lua, &material, &name)
    });
    methods.add_method("reset_material_values", |lua, handle, ()| {
        let snapshot = current_callback(lua)?;
        handle_index(&snapshot, handle, "reset_material_values")?;
        snapshot.writes_dirty.set(true);
        snapshot
            .writes
            .borrow_mut()
            .meshes
            .entry(handle.id.clone())
            .or_default()
            .material_values = Some(Arc::default());
        Ok(())
    });
}

/// A Mesh Renderer draws one material; a model with several is placed as
/// one child object per material, each with its own Mesh Renderer.
fn check_slot(slot: Option<&Value>) -> mlua::Result<()> {
    match slot {
        None | Some(Value::Nil) => Ok(()),
        Some(Value::Integer(1)) => Ok(()),
        Some(Value::Number(number)) if *number == 1.0 => Ok(()),
        Some(_) => Err(mlua::Error::runtime(
            "set_material(material, slot): slot must be 1; a Mesh Renderer has one material, and a model's other materials are on its child objects",
        )),
    }
}
