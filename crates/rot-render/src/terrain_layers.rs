//! Painted terrain layers: a material's `terrain_layers` are Base Color
//! textures at material bindings 7 to 9, blended by the mesh's vertex colour
//! (RGB are the shares of layers 1 to 3; the base layer gets the rest).
//! A material without layers puts its `shader_textures` at 7 and 8, which
//! its surface shader reads as `texture_a` and `texture_b`.
use super::material_gpu::{BindingKey, LAYER_TILING_WORD, PARAMETER_WORDS};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The per-draw flag in `Instance::normal[2][3]`: 1 when the material has
/// terrain layers. Draws without it keep multiplying by vertex colour.
pub(super) fn flag(material: Option<&rot_scene::OpaqueMaterial>) -> f32 {
    f32::from(u8::from(
        material.is_some_and(|material| !material.terrain_layers.is_empty()),
    ))
}

/// Binding 10's words for a draw: the surface shader's parameters, then
/// layers 1 to 3's tiling multipliers, zero for 1.
pub(super) fn parameters(material: &rot_scene::OpaqueMaterial) -> [u32; PARAMETER_WORDS] {
    let mut words = [0; PARAMETER_WORDS];
    words[..LAYER_TILING_WORD].copy_from_slice(&super::material_shader::parameter_bits(material));
    if !material.terrain_layers.is_empty() {
        for (layer, word) in words[LAYER_TILING_WORD..].iter_mut().take(3).enumerate() {
            let scale = material.terrain_layer_scale(layer + 1);
            if scale != 1.0 {
                *word = scale.to_bits();
            }
        }
    }
    words
}

/// The layer texture IDs of a draw's binding, or its shader textures';
/// none without complete UVs.
pub(super) fn ids(material: &rot_scene::OpaqueMaterial, has_uvs: bool) -> [Option<&str>; 3] {
    std::array::from_fn(|index| {
        let id = if material.terrain_layers.is_empty() {
            material
                .shader_textures
                .get(index)
                .and_then(|slot| slot.texture.as_ref())
        } else {
            material.terrain_layers.get(index)
        };
        id.filter(|_| has_uvs).map(String::as_str)
    })
}

/// The role a texture at a layer binding is drawn with: Linear data for a
/// shader's data texture, otherwise Base Color.
pub(super) fn role(source: Option<&Arc<rot_assets::Texture>>) -> rot_assets::TextureRole {
    match source.map(|source| source.role) {
        Some(rot_assets::TextureRole::Data) => rot_assets::TextureRole::Data,
        _ => rot_assets::TextureRole::BaseColor,
    }
}

/// The accepted textures behind a binding's layer IDs.
pub(super) fn sources(
    binding: &BindingKey<&str>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
) -> [Option<Arc<rot_assets::Texture>>; 3] {
    binding
        .layers
        .map(|id| id.and_then(|id| textures.get(id)).cloned())
}

#[cfg(test)]
#[path = "terrain_layers_probe.rs"]
mod probe;

#[cfg(test)]
#[path = "terrain_layers_bench.rs"]
mod bench;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shader that declares material binding 10 reads the block the
    /// renderer writes, so a lane added on one side cannot read past the
    /// other's end.
    #[test]
    fn every_shader_declaring_binding_10_agrees_on_its_size() {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut declared = Vec::new();
        for entry in std::fs::read_dir(&source).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|extension| extension != "wgsl") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text
                .lines()
                .filter(|line| line.contains("@group(1) @binding(10)"))
            {
                let vectors: usize = line
                    .split("array<vec4<f32>,")
                    .nth(1)
                    .and_then(|rest| rest.split('>').next())
                    .and_then(|count| count.trim().parse().ok())
                    .unwrap_or_else(|| panic!("{}: {line}", path.display()));
                declared.push((path.clone(), vectors * 4));
            }
        }
        assert!(!declared.is_empty(), "surface.wgsl declares binding 10");
        for (path, words) in declared {
            assert_eq!(words, PARAMETER_WORDS, "{}", path.display());
        }
        assert_eq!(LAYER_TILING_WORD + 4, PARAMETER_WORDS);
    }

    #[test]
    fn layer_tiling_words_are_zero_for_one_and_follow_the_layers() {
        let mut material = rot_scene::OpaqueMaterial {
            terrain_layers: vec!["rock".into(), "sand".into()],
            ..Default::default()
        };
        assert_eq!(parameters(&material), [0; PARAMETER_WORDS]);
        material.terrain_layer_tiling = vec![1.0, 0.25];
        let words = parameters(&material);
        assert_eq!(words[LAYER_TILING_WORD..], [0, 0.25_f32.to_bits(), 0, 0]);
        assert_eq!(words[..LAYER_TILING_WORD], [0; LAYER_TILING_WORD]);
    }
}
