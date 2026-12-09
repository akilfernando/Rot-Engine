//! Asset argument parsing and mutation builders shared with v23 component asset writes.
use rot_assets::{
    AssetMutation, AssetStore, MeshNormalPolicy, SoundEncoding, SoundImportSettings, SoundLoadType,
    TextureRole,
};
use serde_json::Value;

type Error = (String, String);

fn error(code: &str, text: impl Into<String>) -> Error {
    (code.into(), text.into())
}

pub(super) fn asset_arguments<'a>(
    op: &str,
    args: &'a Value,
) -> Result<&'a serde_json::Map<String, Value>, Error> {
    let fields: &[&str] = if matches!(op, "asset_refresh" | "asset_texture_settings") {
        &[
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "asset_id",
        ]
    } else {
        &[
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "asset_id",
            "source",
        ]
    };
    let map = args
        .as_object()
        .ok_or_else(|| error("invalid_arguments", "Expected object arguments"))?;
    if op == "asset_texture_settings" {
        if fields.iter().any(|key| !map.contains_key(*key))
            || map.keys().any(|key| {
                !fields.contains(&key.as_str())
                    && !matches!(
                        key.as_str(),
                        "max_size" | "compression" | "filter" | "edges"
                    )
            })
        {
            return Err(error("invalid_arguments", "Unknown or missing argument"));
        }
        return Ok(map);
    }
    if !matches!(op, "asset_import" | "asset_refresh")
        || fields.iter().any(|key| !map.contains_key(*key))
        || map.keys().any(|key| {
            !fields.contains(&key.as_str())
                && !matches!(
                    key.as_str(),
                    "sound_load_type" | "sound_compression" | "sound_quality"
                )
                && !(op == "asset_import"
                    && matches!(key.as_str(), "normal_policy" | "texture_role"))
        })
    {
        return Err(error("invalid_arguments", "Unknown or missing argument"));
    }
    Ok(map)
}

pub(super) fn asset_mutation(
    store: &AssetStore,
    op: &str,
    args: &Value,
    map: &serde_json::Map<String, Value>,
) -> Result<AssetMutation, Error> {
    let id = args["asset_id"]
        .as_str()
        .ok_or_else(|| error("invalid_arguments", "asset_id required"))?
        .to_owned();
    if op == "asset_texture_settings" {
        let info = store
            .asset_info(&id)
            .filter(|info| info.kind == rot_assets::AssetKind::Texture)
            .ok_or_else(|| {
                error(
                    "invalid_arguments",
                    "Texture import settings require a texture asset",
                )
            })?;
        let settings = texture_settings(map, info.texture_settings)?;
        return Ok(AssetMutation::SetTextureSettings { id, settings });
    }
    let setting_keys = ["sound_load_type", "sound_compression", "sound_quality"];
    let settings = if setting_keys.iter().any(|key| map.contains_key(*key)) {
        let before = if op == "asset_refresh" {
            let info = store
                .asset_info(&id)
                .filter(|info| info.kind == rot_assets::AssetKind::Sound)
                .ok_or_else(|| {
                    error(
                        "invalid_arguments",
                        "Audio import settings require a sound asset",
                    )
                })?;
            info.sound_settings()
        } else {
            SoundImportSettings::default()
        };
        Some(sound_settings(map, before)?)
    } else {
        None
    };
    Ok(match op {
        "asset_refresh" => {
            if let Some(settings) = settings {
                AssetMutation::SetSoundSettings { id, settings }
            } else if store.model(&id).is_some() {
                AssetMutation::RefreshGlb { id }
            } else {
                AssetMutation::Refresh { id }
            }
        }
        "asset_import" => {
            let source = args["source"]
                .as_str()
                .ok_or_else(|| error("invalid_arguments", "source required"))?;
            if map.contains_key("normal_policy") && map.contains_key("texture_role") {
                return Err(error(
                    "invalid_arguments",
                    "normal_policy and texture_role cannot be combined",
                ));
            }
            if let Some(settings) = settings {
                if rot_assets::sound_extension(source).is_none()
                    || map.contains_key("normal_policy")
                    || map.contains_key("texture_role")
                {
                    return Err(error(
                        "invalid_arguments",
                        "Audio import settings apply only to sound imports",
                    ));
                }
                AssetMutation::ImportSound {
                    id,
                    source: source.into(),
                    settings,
                }
            } else if let Some(role) = map.get("texture_role") {
                if rot_assets::TextureSourceFormat::from_path(std::path::Path::new(&source))
                    .is_none()
                {
                    return Err(error(
                        "invalid_arguments",
                        "texture_role is available only for PNG, JPEG, TGA or HDR texture imports",
                    ));
                }
                let role = match role.as_str() {
                    Some("base_color_srgb") => TextureRole::BaseColor,
                    Some("roughness_linear") => TextureRole::Roughness,
                    Some("metallic_linear") => TextureRole::Metallic,
                    Some("normal_linear") => TextureRole::Normal,
                    Some("emissive_srgb") => TextureRole::Emissive,
                    Some("occlusion_linear") => TextureRole::Occlusion,
                    Some("data_linear") => TextureRole::Data,
                    _ => {
                        return Err(error(
                            "invalid_arguments",
                            "texture_role must be base_color_srgb, roughness_linear, metallic_linear, normal_linear, emissive_srgb, occlusion_linear, or data_linear",
                        ));
                    }
                };
                AssetMutation::ImportTexture {
                    id,
                    source: source.into(),
                    role,
                    settings: Default::default(),
                }
            } else if let Some(policy) = map.get("normal_policy") {
                if !source.ends_with(".obj") {
                    return Err(error(
                        "invalid_arguments",
                        "normal_policy is available only for .obj mesh imports",
                    ));
                }
                let normal_policy = match policy.as_str() {
                    Some("flat") => MeshNormalPolicy::Flat,
                    Some("authored_when_complete") => MeshNormalPolicy::AuthoredWhenComplete,
                    _ => {
                        return Err(error(
                            "invalid_arguments",
                            "normal_policy must be flat or authored_when_complete",
                        ));
                    }
                };
                AssetMutation::ImportMesh {
                    id,
                    source: source.into(),
                    normal_policy,
                    import_scale: None,
                }
            } else if source.ends_with(".glb")
                || source.ends_with(".gltf")
                || source.ends_with(".fbx")
            {
                AssetMutation::ImportGlb {
                    id,
                    source: source.into(),
                }
            } else {
                AssetMutation::Import {
                    id,
                    source: source.into(),
                }
            }
        }
        _ => {
            return Err(error(
                "unsupported_operation",
                format!("Unsupported asset operation: {op}"),
            ))
        }
    })
}

/// Merge `max_size`, `compression`, `filter` and `edges` into the texture's current
/// settings; an omitted key keeps its value.
pub(super) fn texture_settings(
    map: &serde_json::Map<String, Value>,
    mut settings: rot_assets::TextureImportSettings,
) -> Result<rot_assets::TextureImportSettings, Error> {
    if let Some(value) = map.get("max_size") {
        let size = value
            .as_u64()
            .and_then(|size| u32::try_from(size).ok())
            .filter(|size| rot_assets::TEXTURE_MAX_SIZES.contains(size))
            .ok_or_else(|| {
                error(
                    "invalid_arguments",
                    "max_size must be 32, 64, 128, 256, 512, 1024, 2048, 4096 or 8192",
                )
            })?;
        settings.max_size = Some(size);
    }
    if let Some(value) = map.get("compression") {
        settings.compression = match value.as_str() {
            Some("automatic") => rot_assets::TextureCompression::Automatic,
            Some("none") => rot_assets::TextureCompression::None,
            _ => {
                return Err(error(
                    "invalid_arguments",
                    "compression must be automatic or none",
                ))
            }
        };
    }
    if let Some(value) = map.get("filter") {
        settings.filter = match value.as_str() {
            Some("smooth") => rot_assets::TextureFilterMode::Smooth,
            Some("pixel") => rot_assets::TextureFilterMode::Pixel,
            _ => return Err(error("invalid_arguments", "filter must be smooth or pixel")),
        };
    }
    if let Some(value) = map.get("edges") {
        settings.edges = match value.as_str() {
            Some("repeat") => rot_assets::TextureEdgeMode::Repeat,
            Some("clamp") => rot_assets::TextureEdgeMode::Clamp,
            _ => return Err(error("invalid_arguments", "edges must be repeat or clamp")),
        };
    }
    Ok(settings.normalized())
}

fn sound_settings(
    map: &serde_json::Map<String, Value>,
    mut settings: SoundImportSettings,
) -> Result<SoundImportSettings, Error> {
    if let Some(value) = map.get("sound_load_type") {
        settings.load_type = match value.as_str() {
            Some("automatic") => None,
            Some("decompress_on_load") => Some(SoundLoadType::DecompressOnLoad),
            Some("streaming") => Some(SoundLoadType::Streaming),
            _ => return Err(error("invalid_arguments", "Invalid sound_load_type")),
        };
    }
    if let Some(value) = map.get("sound_compression") {
        settings.encoding = match value.as_str() {
            Some("preserve_source") => SoundEncoding::PreserveSource,
            Some("flac") if settings.encoding.is_preserve() => SoundEncoding::FlacHigh,
            Some("flac") => settings.encoding,
            _ => return Err(error("invalid_arguments", "Invalid sound_compression")),
        };
    }
    if let Some(value) = map.get("sound_quality") {
        if settings.encoding.is_preserve() {
            return Err(error(
                "invalid_arguments",
                "sound_quality requires FLAC compression",
            ));
        }
        settings.encoding = match value.as_str() {
            Some("economy") => SoundEncoding::FlacEconomy,
            Some("balanced") => SoundEncoding::FlacBalanced,
            Some("high") => SoundEncoding::FlacHigh,
            _ => return Err(error("invalid_arguments", "Invalid sound_quality")),
        };
    }
    Ok(settings)
}

pub(super) fn decimal(value: &Value, key: &str) -> Result<u64, Error> {
    let text = value
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && (*s == "0" || !s.starts_with('0'))
                && s.bytes().all(|b| b.is_ascii_digit())
        })
        .ok_or_else(|| {
            error(
                "invalid_arguments",
                format!("{key} must be canonical decimal string"),
            )
        })?;
    text.parse()
        .map_err(|_| error("invalid_arguments", format!("Invalid {key}")))
}
