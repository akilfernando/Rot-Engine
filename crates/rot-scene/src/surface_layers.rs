//! A material's Height Map and Coat: their limits, and which other texture
//! slots they share. The renderer reads at most sixteen textures for one
//! surface, so the height map uses a terrain layer's binding and the coat
//! maps use the shader textures' two.
use crate::{OpaqueMaterial, SceneError, MAX_HEIGHT, SHADER_TEXTURE_NAMES};

/// Shown where terrain layers meet a height map or a coat.
pub const LAYERS_SHARED_WITH_TERRAIN: &str =
    "Height Map and Coat share Terrain Layers' slots; use one or the other.";
/// The function a surface shader declares to work out its own coat.
pub const COAT_FUNCTION: &str = "clear_coat";
/// Shown where a coat map meets the shader's own textures.
pub const COAT_MAPS_SHARED_WITH_SHADER: &str =
    "Coat maps share the shader textures' slots; use one or the other.";

impl OpaqueMaterial {
    /// Whether the surface shifts by its height map.
    pub fn has_height(&self) -> bool {
        self.height_texture.is_some() && self.height > 0.0 && self.terrain_layers.is_empty()
    }

    /// Whether the material has a coat of its own; a shader's `coat`
    /// function may still add one.
    pub fn has_coat(&self) -> bool {
        self.coat > 0.0 && self.terrain_layers.is_empty()
    }

    /// Whether a coat map uses a slot the shader's own textures share.
    pub fn has_coat_map(&self) -> bool {
        self.coat_texture.is_some() || self.coat_roughness_texture.is_some()
    }

    /// Whether the surface shader reads `texture_a` or `texture_b`, or the
    /// material fills one of their slots.
    pub fn uses_shader_textures(&self) -> bool {
        !self.shader_textures.is_empty()
            || self.surface_shader.as_deref().is_some_and(|source| {
                SHADER_TEXTURE_NAMES
                    .iter()
                    .any(|name| source.contains(name))
            })
    }

    /// Whether the material's height map or coat, or its shader's coat, uses
    /// what terrain layers share.
    pub fn uses_layer_slots(&self) -> bool {
        self.height_texture.is_some()
            || self.coat > 0.0
            || self.has_coat_map()
            || self
                .surface_shader
                .as_deref()
                .is_some_and(|source| source.contains(COAT_FUNCTION))
    }

    pub(crate) fn validate_surface_layers(&self) -> Result<(), SceneError> {
        for (name, value, limit) in [
            ("height", self.height, MAX_HEIGHT),
            ("coat", self.coat, 1.0),
            ("coat_roughness", self.coat_roughness, 1.0),
        ] {
            // A NaN is in no range.
            if !(0.0..=limit).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "material {name} must be finite in 0..={limit}"
                )));
            }
        }
        if self.uses_layer_slots() && !self.terrain_layers.is_empty() {
            return Err(SceneError::Invalid(LAYERS_SHARED_WITH_TERRAIN.into()));
        }
        if self.has_coat_map() && self.uses_shader_textures() {
            return Err(SceneError::Invalid(COAT_MAPS_SHARED_WITH_SHADER.into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MaterialGraph, MaterialOverrides, MaterialSource, ShaderTexture};
    use serde_json::json;

    fn message(material: &OpaqueMaterial) -> String {
        material.validate().unwrap_err().to_string()
    }

    #[test]
    fn height_and_coat_save_only_when_set_and_read_back() {
        let plain = OpaqueMaterial::default();
        let text = serde_json::to_string(&plain).unwrap();
        assert!(!text.contains("height") && !text.contains("coat"), "{text}");
        let full = OpaqueMaterial {
            height_texture: Some("bricks".into()),
            height: 0.03,
            coat: 0.8,
            coat_roughness: 0.25,
            coat_texture: Some("mask".into()),
            coat_roughness_texture: Some("mask".into()),
            ..Default::default()
        };
        full.validate().unwrap();
        assert!(full.has_height() && full.has_coat() && full.has_any_texture());
        let saved = MaterialSource::new(full.clone())
            .unwrap()
            .write_json()
            .unwrap();
        assert_eq!(MaterialSource::read_json(&saved).unwrap().material(), &full);
        // A height map keeps its default depth out of the file.
        let value = serde_json::to_value(OpaqueMaterial {
            height_texture: Some("bricks".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(value["height_texture"], "bricks");
        assert!(value.get("height").is_none());
    }

    #[test]
    fn height_and_coat_values_have_ranges() {
        for (height, coat, coat_roughness, name) in [
            (1.01, 0.0, 0.1, "height"),
            (f32::NAN, 0.0, 0.1, "height"),
            (0.05, -0.1, 0.1, "coat"),
            (0.05, 1.1, 0.1, "coat"),
            (0.05, 1.0, f32::INFINITY, "coat_roughness"),
        ] {
            let error = message(&OpaqueMaterial {
                height,
                coat,
                coat_roughness,
                ..Default::default()
            });
            assert!(error.contains(&format!("material {name} must")), "{error}");
        }
    }

    #[test]
    fn slots_shared_with_terrain_layers_and_shader_textures_are_refused() {
        for text in [LAYERS_SHARED_WITH_TERRAIN, COAT_MAPS_SHARED_WITH_SHADER] {
            assert!(text.len() <= 80, "{text}");
        }
        let terrain = OpaqueMaterial {
            terrain_layers: vec!["grass".into()],
            ..Default::default()
        };
        for layered in [
            OpaqueMaterial {
                height_texture: Some("h".into()),
                ..terrain.clone()
            },
            OpaqueMaterial {
                coat: 0.5,
                ..terrain.clone()
            },
            OpaqueMaterial {
                coat_texture: Some("c".into()),
                ..terrain.clone()
            },
        ] {
            assert!(message(&layered).contains(LAYERS_SHARED_WITH_TERRAIN));
            assert!(!layered.has_height() && !layered.has_coat());
        }
        let coated = OpaqueMaterial {
            surface_shader: Some(
                "fn clear_coat(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return 1.0; }"
                    .into(),
            ),
            ..terrain.clone()
        };
        assert!(message(&coated).contains(LAYERS_SHARED_WITH_TERRAIN));
        let slots = vec![ShaderTexture {
            texture: Some("noise".into()),
            linear: true,
        }];
        let shader = OpaqueMaterial {
            shader_textures: slots,
            coat: 1.0,
            height_texture: Some("h".into()),
            ..Default::default()
        };
        // The height map and the coat's two values do not meet them.
        shader.validate().unwrap();
        for id in ["coat_texture", "coat_roughness_texture"] {
            let mut mapped = shader.clone();
            match id {
                "coat_texture" => mapped.coat_texture = Some("c".into()),
                _ => mapped.coat_roughness_texture = Some("c".into()),
            }
            assert!(message(&mapped).contains(COAT_MAPS_SHARED_WITH_SHADER));
        }
        // A shader that reads a texture whose slot is still empty meets them.
        let reads = OpaqueMaterial {
            surface_shader: Some(
                "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * texture_a(uv).rgb; }"
                    .into(),
            ),
            coat_texture: Some("c".into()),
            ..Default::default()
        };
        assert!(message(&reads).contains(COAT_MAPS_SHARED_WITH_SHADER));
    }

    #[test]
    fn a_graph_that_reads_shader_textures_is_refused_beside_a_coat_map() {
        let graph: MaterialGraph = serde_json::from_value(json!({
            "nodes": [
                {"id":"picture","position":[1,0],"kind":{"type":"sample_texture","slot":"a","channel":"color"}},
                {"id":"out","position":[2,0],"kind":{"type":"output","color":"picture"}}
            ]
        }))
        .unwrap();
        let mut material = OpaqueMaterial {
            coat_texture: Some("c".into()),
            ..Default::default()
        };
        let before = material.clone();
        let error = material.set_material_graph(graph).unwrap_err().to_string();
        assert!(error.contains(COAT_MAPS_SHARED_WITH_SHADER), "{error}");
        assert_eq!(material, before, "a refusal changes nothing");
    }

    #[test]
    fn a_graphs_coat_input_emits_the_clear_coat_function() {
        let graph = |output: serde_json::Value| -> MaterialGraph {
            serde_json::from_value(json!({
                "nodes": [
                    {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
                    {"id":"half","position":[1,0],"kind":{"type":"float","value":0.5}},
                    {"id":"out","position":[2,0],"kind":output}
                ]
            }))
            .unwrap()
        };
        let plain = graph(json!({"type":"output","color":"base"}));
        assert!(!plain.emit_wgsl().unwrap().contains(COAT_FUNCTION));
        assert!(!serde_json::to_string(&plain).unwrap().contains("coat"));
        let coated = graph(json!({"type":"output","color":"base","coat":"half"}));
        let source = coated.emit_wgsl().unwrap();
        assert!(source.contains("fn clear_coat(base: f32, "), "{source}");
        let mut material = OpaqueMaterial::default();
        material.set_material_graph(coated.clone()).unwrap();
        assert!(material.material_graph.is_some());
        material.terrain_layers = vec!["rock".into()];
        assert!(message(&material).ends_with(LAYERS_SHARED_WITH_TERRAIN));
    }

    #[test]
    fn overrides_change_height_and_coat_and_revert() {
        let overrides: MaterialOverrides = serde_json::from_value(json!({
            "height": 0.1, "coat": 0.5, "coat_roughness": 0.3,
            "height_texture": "h", "coat_texture": "c", "coat_roughness_texture": null
        }))
        .unwrap();
        overrides.validate().unwrap();
        let mut material = OpaqueMaterial {
            coat_roughness_texture: Some("old".into()),
            ..Default::default()
        };
        overrides.apply(&mut material);
        assert!(material.has_height() && material.has_coat());
        assert_eq!(material.coat_roughness_texture, None);
        assert_eq!(overrides.keys().len(), 6);
        let mut captured = MaterialOverrides::default();
        captured.capture_changes(&OpaqueMaterial::default(), &material);
        assert_eq!(captured.keys().len(), 5);
        for key in captured.keys() {
            captured.clear(crate::OverrideField::from_key(&key).unwrap());
        }
        assert!(captured.is_empty());
    }
}
