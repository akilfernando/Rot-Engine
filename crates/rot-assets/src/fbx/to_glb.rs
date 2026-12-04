//! The intermediate model as a self-contained GLB, the stored generation.
use super::super::{glb, AssetError};
use super::scene::{Model, TrackProperty};
use super::WARNINGS_KEY;
use serde_json::{json, Map, Value};

#[derive(Default)]
struct Buffer {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffer {
    fn view(&mut self, bytes: impl IntoIterator<Item = u8>, target: Option<u32>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let offset = self.bin.len();
        self.bin.extend(bytes);
        let mut view =
            json!({"buffer": 0, "byteOffset": offset, "byteLength": self.bin.len() - offset});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.views.push(view);
        self.views.len() - 1
    }

    fn floats<const N: usize>(&mut self, rows: &[[f32; N]], shape: &str, bounds: bool) -> usize {
        let view = self.view(
            rows.iter().flatten().flat_map(|value| value.to_le_bytes()),
            Some(34962),
        );
        let mut accessor = json!({
            "bufferView": view,
            "componentType": 5126,
            "count": rows.len(),
            "type": shape,
        });
        if bounds {
            let mut min = [f32::INFINITY; N];
            let mut max = [f32::NEG_INFINITY; N];
            for row in rows {
                for i in 0..N {
                    min[i] = min[i].min(row[i]);
                    max[i] = max[i].max(row[i]);
                }
            }
            accessor["min"] = json!(min.to_vec());
            accessor["max"] = json!(max.to_vec());
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn joints(&mut self, rows: &[[u16; 4]]) -> usize {
        let view = self.view(
            rows.iter().flatten().flat_map(|value| value.to_le_bytes()),
            Some(34962),
        );
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": 5123,
            "count": rows.len(),
            "type": "VEC4",
        }));
        self.accessors.len() - 1
    }

    /// Key times, with the bounds glTF requires on animation inputs.
    fn times(&mut self, times: &[f32]) -> usize {
        let view = self.view(times.iter().flat_map(|value| value.to_le_bytes()), None);
        let (min, max) = (
            times.first().copied().unwrap_or_default(),
            times.last().copied().unwrap_or_default(),
        );
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": 5126,
            "count": times.len(),
            "type": "SCALAR",
            "min": [min],
            "max": [max],
        }));
        self.accessors.len() - 1
    }

    /// Key values of one width (three or four floats per key).
    fn rows(&mut self, rows: &[Vec<f32>], shape: &str) -> usize {
        let view = self.view(
            rows.iter().flatten().flat_map(|value| value.to_le_bytes()),
            None,
        );
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": 5126,
            "count": rows.len(),
            "type": shape,
        }));
        self.accessors.len() - 1
    }

    fn indices(&mut self, indices: &[u32]) -> usize {
        let view = self.view(
            indices.iter().flat_map(|value| value.to_le_bytes()),
            Some(34963),
        );
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": 5125,
            "count": indices.len(),
            "type": "SCALAR",
        }));
        self.accessors.len() - 1
    }
}

pub(super) fn write(model: &Model) -> Result<Vec<u8>, AssetError> {
    let mut buffer = Buffer::default();
    let mut meshes = Vec::new();
    let mut nodes = Vec::with_capacity(model.nodes.len());
    for node in &model.nodes {
        let mut entry = json!({
            "name": node.name,
            "translation": node.translation.to_array(),
            "rotation": node.rotation.to_array(),
            "scale": node.scale.to_array(),
        });
        if !node.children.is_empty() {
            entry["children"] = json!(node.children);
        }
        if !node.primitives.is_empty() {
            let mut primitives = Vec::new();
            for primitive in &node.primitives {
                let mut attributes = Map::new();
                attributes.insert(
                    "POSITION".into(),
                    json!(buffer.floats(&primitive.positions, "VEC3", true)),
                );
                attributes.insert(
                    "NORMAL".into(),
                    json!(buffer.floats(&primitive.normals, "VEC3", false)),
                );
                if let Some(uvs) = &primitive.uvs {
                    attributes.insert(
                        "TEXCOORD_0".into(),
                        json!(buffer.floats(uvs, "VEC2", false)),
                    );
                }
                if let Some(colors) = &primitive.colors {
                    attributes.insert(
                        "COLOR_0".into(),
                        json!(buffer.floats(colors, "VEC4", false)),
                    );
                }
                if let (Some(joints), Some(weights)) = (&primitive.joints, &primitive.weights) {
                    attributes.insert("JOINTS_0".into(), json!(buffer.joints(joints)));
                    attributes.insert(
                        "WEIGHTS_0".into(),
                        json!(buffer.floats(weights, "VEC4", false)),
                    );
                }
                let mut entry = json!({
                    "attributes": attributes,
                    "indices": buffer.indices(&primitive.indices),
                });
                if let Some(material) = primitive.material {
                    entry["material"] = json!(material);
                }
                primitives.push(entry);
            }
            entry["mesh"] = json!(meshes.len());
            if let Some(skin) = node.skin {
                entry["skin"] = json!(skin);
            }
            meshes.push(json!({"name": node.name, "primitives": primitives}));
        }
        nodes.push(entry);
    }
    let mut extensions_used = Vec::new();
    let materials: Vec<Value> = model
        .materials
        .iter()
        .map(|material| {
            let [r, g, b] = material.base_color;
            let mut surface = json!({
                "baseColorFactor": [r, g, b, material.opacity],
                "metallicFactor": 0.0,
                "roughnessFactor": material.roughness,
            });
            if let Some(texture) = material.base_color_texture {
                surface["baseColorTexture"] = json!({"index": texture});
            }
            let mut entry = json!({"pbrMetallicRoughness": surface});
            if let Some(name) = &material.name {
                entry["name"] = json!(name);
            }
            if let Some(texture) = material.normal_texture {
                entry["normalTexture"] = json!({"index": texture});
            }
            if material.opacity < 1.0 {
                entry["alphaMode"] = json!("BLEND");
            }
            let strength = material.emissive.iter().copied().fold(0.0, f64::max);
            if strength > 0.0 {
                if strength > 1.0 {
                    let strength = strength.min(glb::MAX_EMISSION_STRENGTH.into());
                    entry["emissiveFactor"] =
                        json!(material.emissive.map(|c| (c / strength).min(1.0)));
                    entry["extensions"] =
                        json!({glb::EMISSIVE_STRENGTH_EXTENSION: {"emissiveStrength": strength}});
                    extensions_used = vec![glb::EMISSIVE_STRENGTH_EXTENSION];
                } else {
                    entry["emissiveFactor"] = json!(material.emissive);
                }
            }
            entry
        })
        .collect();
    let mut images = Vec::new();
    let mut textures = Vec::new();
    for texture in &model.textures {
        let view = buffer.view(texture.bytes.iter().copied(), None);
        images.push(json!({"bufferView": view, "mimeType": texture.mime}));
        let mut entry = json!({"source": images.len() - 1});
        if !texture.repeat {
            entry["sampler"] = json!(0);
        }
        textures.push(entry);
    }
    let skins: Vec<Value> = model
        .skins
        .iter()
        .map(|skin| {
            let matrices: Vec<u8> = skin
                .inverse_bind
                .iter()
                .flat_map(|matrix| matrix.as_mat4().to_cols_array())
                .flat_map(f32::to_le_bytes)
                .collect();
            let view = buffer.view(matrices, None);
            buffer.accessors.push(json!({
                "bufferView": view,
                "componentType": 5126,
                "count": skin.inverse_bind.len(),
                "type": "MAT4",
            }));
            let mut entry = json!({
                "joints": skin.joints,
                "inverseBindMatrices": buffer.accessors.len() - 1,
            });
            if !skin.name.is_empty() {
                entry["name"] = json!(skin.name);
            }
            entry
        })
        .collect();
    let animations: Vec<Value> = model
        .clips
        .iter()
        .map(|clip| {
            let mut samplers = Vec::with_capacity(clip.tracks.len());
            let mut channels = Vec::with_capacity(clip.tracks.len());
            for track in &clip.tracks {
                let input = buffer.times(&track.times);
                let (shape, path) = match track.property {
                    TrackProperty::Translation => ("VEC3", "translation"),
                    TrackProperty::Rotation => ("VEC4", "rotation"),
                    TrackProperty::Scale => ("VEC3", "scale"),
                };
                let output = buffer.rows(&track.values, shape);
                let interpolation = if track.step { "STEP" } else { "LINEAR" };
                channels.push(json!({
                    "sampler": samplers.len(),
                    "target": {"node": track.node, "path": path},
                }));
                samplers.push(json!({
                    "input": input,
                    "output": output,
                    "interpolation": interpolation,
                }));
            }
            json!({"name": clip.name, "channels": channels, "samplers": samplers})
        })
        .collect();
    let mut asset = json!({"version": "2.0", "generator": "Rot FBX reader"});
    if !model.warnings.is_empty() {
        asset["extras"] = json!({WARNINGS_KEY: model.warnings});
    }
    let mut document = json!({
        "asset": asset,
        "scene": 0,
        "scenes": [{"nodes": model.roots}],
        "nodes": nodes,
        "buffers": [{"byteLength": buffer.bin.len()}],
        "bufferViews": buffer.views,
        "accessors": buffer.accessors,
    });
    for (key, list) in [
        ("meshes", meshes),
        ("materials", materials),
        ("images", images),
        ("textures", textures),
        ("skins", skins),
        ("animations", animations),
    ] {
        if !list.is_empty() {
            document[key] = Value::Array(list);
        }
    }
    if model.textures.iter().any(|texture| !texture.repeat) {
        document["samplers"] = json!([{"wrapS": 33071, "wrapT": 33071}]);
    }
    if !extensions_used.is_empty() {
        document["extensionsUsed"] = json!(extensions_used);
    }
    glb::assemble_glb(&document, buffer.bin)
}
