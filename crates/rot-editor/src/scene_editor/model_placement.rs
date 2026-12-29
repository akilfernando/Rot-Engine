use rot_scene::{AlphaMode, MaterialResponse, OpaqueMaterial, TextureAddress, TextureFilter};

pub(super) fn imported_material(name: &str, source: &rot_assets::ModelMaterial) -> OpaqueMaterial {
    let alpha_mode = match source.alpha_mode {
        rot_assets::ModelAlphaMode::Opaque => AlphaMode::Opaque,
        rot_assets::ModelAlphaMode::Mask => AlphaMode::Mask,
        rot_assets::ModelAlphaMode::Blend => AlphaMode::Blend,
    };
    let filter = if source.linear {
        TextureFilter::Linear
    } else {
        TextureFilter::Nearest
    };
    let address = if source.repeat {
        TextureAddress::Repeat
    } else {
        TextureAddress::Clamp
    };
    if source.unlit {
        // Unlit shades with Base Color alone. The lit fallback maps stay in
        // the model catalog and never become dependencies of this copy.
        let sampled = OpaqueMaterial {
            uv_tiling: source.uv_tiling,
            uv_offset: source.uv_offset,
            filter,
            address,
            ..Default::default()
        };
        return OpaqueMaterial {
            name: Some(name.to_owned()),
            tint: source.base_color_factor,
            opacity: source.opacity,
            alpha_mode,
            alpha_cutoff: source.alpha_cutoff,
            double_sided: source.double_sided,
            base_color_texture: source.base_color_texture.clone(),
            response: MaterialResponse::Unlit,
            ..if source.base_color_texture.is_some() {
                sampled
            } else {
                Default::default()
            }
        };
    }
    OpaqueMaterial {
        name: Some(name.to_owned()),
        tint: source.base_color_factor,
        emission_color: source.emission_color,
        emission_intensity: source.emission_strength,
        opacity: source.opacity,
        alpha_mode,
        alpha_cutoff: source.alpha_cutoff,
        metallic: source.metallic,
        normal_scale: source.normal_scale,
        occlusion_strength: source.occlusion_strength,
        double_sided: source.double_sided,
        uv_tiling: source.uv_tiling,
        uv_offset: source.uv_offset,
        base_color_render_texture: None,
        base_color_texture: source.base_color_texture.clone(),
        roughness_texture: source.roughness_texture.clone(),
        metallic_texture: source.metallic_texture.clone(),
        normal_texture: source.normal_texture.clone(),
        emissive_texture: source.emissive_texture.clone(),
        occlusion_texture: source.occlusion_texture.clone(),
        height_texture: None,
        height: rot_scene::DEFAULT_HEIGHT,
        coat: source.coat,
        // The default where there is no coat, so nothing is written for it.
        coat_roughness: if source.coat > 0.0 {
            source.coat_roughness
        } else {
            rot_scene::DEFAULT_COAT_ROUGHNESS
        },
        coat_texture: source.coat_texture.clone(),
        coat_roughness_texture: source.coat_roughness_texture.clone(),
        terrain_layers: Vec::new(),
        terrain_layer_tiling: Vec::new(),
        terrain_layer_normals: Vec::new(),
        terrain_layer_normal_strength: Vec::new(),
        shader_textures: Vec::new(),
        filter,
        address,
        response: MaterialResponse::Dielectric {
            roughness: source.roughness,
        },
        surface_shader: None,
        material_graph: None,
        shader_parameters: Default::default(),
        shader_switches: Default::default(),
    }
}
