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

/// The settings an `asset_import` call names, by their names in a sidecar.
/// Import scripts choose the others.
pub(super) fn named_settings(map: &serde_json::Map<String, Value>) -> Vec<&'static str> {
    let names = [
        ("normal_policy", "mesh_normal_policy"),
        ("texture_role", "texture_role"),
        ("sound_load_type", "sound_load_type"),
        ("sound_compression", "sound_encoding"),
        ("sound_quality", "sound_encoding"),
    ];
    let named = names.into_iter().filter(|(key, _)| map.contains_key(*key));
    named.map(|(_, name)| name).collect()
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

const TEXTURE_KEYS: [&str; 4] = ["max_size", "compression", "filter", "edges"];
const SOUND_KEYS: [&str; 6] = [
    "sound_load_type",
    "sound_compression",
    "sound_quality",
    "sound_tempo",
    "sound_beats_in_bar",
    "sound_first_beat",
];
const LABEL_KEYS: [&str; 3] = ["labels", "add_labels", "remove_labels"];
const ADDRESS_KEY: &str = "address";
/// Assets one `asset_texture_settings` call can change.
const MAX_ASSET_IDS: usize = 200;

/// Whether an `asset_texture_settings` call names several assets, or
/// something other than one texture's settings.
pub(super) fn changes_several(args: &Value) -> bool {
    args.as_object().is_some_and(|map| {
        map.contains_key("asset_ids")
            || SOUND_KEYS
                .iter()
                .chain(&LABEL_KEYS)
                .chain(&[ADDRESS_KEY])
                .any(|key| map.contains_key(*key))
    })
}

/// An asset's file, and the names its sidecar gives it.
pub(super) struct Named {
    pub(super) source: String,
    pub(super) labels: Vec<String>,
    pub(super) address: String,
}

/// The edits an `asset_texture_settings` call makes to its assets.
pub(super) fn import_edits(
    store: &AssetStore,
    args: &Value,
    asset: impl Fn(&str) -> Option<Named>,
) -> Result<Vec<rot_assets::ImportEdit>, Error> {
    use rot_assets::{label_key, normalize_labels, ImportEdit, ImportValue};
    let invalid = |text: &str| error("invalid_arguments", text);
    let map = args
        .as_object()
        .ok_or_else(|| invalid("Expected object arguments"))?;
    let known = |key: &str| {
        [
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "asset_id",
            "asset_ids",
        ]
        .contains(&key)
            || TEXTURE_KEYS.contains(&key)
            || SOUND_KEYS.contains(&key)
            || LABEL_KEYS.contains(&key)
            || key == ADDRESS_KEY
    };
    if map.keys().any(|key| !known(key)) {
        return Err(invalid("Unknown or missing argument"));
    }
    let ids: Vec<&str> = match (map.get("asset_id"), map.get("asset_ids")) {
        (Some(id), None) => id.as_str().into_iter().collect(),
        (None, Some(ids)) => ids
            .as_array()
            .and_then(|ids| ids.iter().map(Value::as_str).collect())
            .unwrap_or_default(),
        _ => return Err(invalid("Give either asset_id or asset_ids")),
    };
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    if ids.is_empty() || ids.len() > MAX_ASSET_IDS || unique.len() != ids.len() {
        return Err(invalid("asset_ids must list 1 to 200 different asset IDs"));
    }
    let list = |key: &str| -> Result<Option<Vec<&str>>, Error> {
        map.get(key)
            .map(|value| {
                value
                    .as_array()
                    .and_then(|labels| labels.iter().map(Value::as_str).collect())
                    .ok_or_else(|| invalid("Labels must be a list of strings"))
            })
            .transpose()
    };
    let (labels, add, remove) = (
        list("labels")?,
        list("add_labels")?.unwrap_or_default(),
        list("remove_labels")?.unwrap_or_default(),
    );
    if labels.is_some() && (map.contains_key("add_labels") || map.contains_key("remove_labels")) {
        return Err(invalid(
            "labels replaces the list; leave out add_labels and remove_labels",
        ));
    }
    let has = |keys: &[&str]| keys.iter().any(|key| map.contains_key(*key));
    let (textures, sounds, label) = (has(&TEXTURE_KEYS), has(&SOUND_KEYS), has(&LABEL_KEYS));
    let address = map
        .get(ADDRESS_KEY)
        .map(|address| match address.as_str() {
            Some(address) if ids.len() == 1 => Ok(address.trim()),
            _ => Err(invalid("address is text, for one asset")),
        })
        .transpose()?;
    if !textures && !sounds && !label && address.is_none() {
        return Err(invalid("Give at least one setting or label change"));
    }
    let mut edits = Vec::new();
    for id in ids {
        let Named {
            source,
            labels: before,
            address: old_address,
        } = asset(id).ok_or_else(|| {
            error(
                "asset_not_found",
                format!("{id} is not an imported file in the Assets folder"),
            )
        })?;
        let mut edit = |before, after| {
            edits.push(ImportEdit {
                id: id.to_owned(),
                source: source.clone(),
                before,
                after,
            });
        };
        if label {
            let kept = |label: &&str| {
                !remove
                    .iter()
                    .any(|removed| label_key(removed) == label_key(label))
            };
            let after = match &labels {
                Some(labels) => normalize_labels(labels.iter().copied()),
                None => normalize_labels(
                    before
                        .iter()
                        .map(String::as_str)
                        .filter(kept)
                        .chain(add.iter().copied()),
                ),
            }
            .map_err(|failure| error("invalid_arguments", format!("{source}: {failure}")))?;
            edit(ImportValue::Labels(before), ImportValue::Labels(after));
        }
        if let Some(address) = address {
            if !address.is_empty() {
                rot_assets::checked_address(address)
                    .map_err(|failure| error("invalid_arguments", failure.to_string()))?;
            }
            edit(
                ImportValue::Address(old_address),
                ImportValue::Address(address.to_owned()),
            );
        }
        let info = |kind, message: &str| {
            store
                .asset_info(id)
                .filter(|info| info.kind == kind)
                .ok_or_else(|| error("invalid_arguments", format!("{source}: {message}")))
        };
        if textures {
            let before = info(
                rot_assets::AssetKind::Texture,
                "Texture import settings require a texture asset",
            )?
            .texture_settings;
            edit(
                ImportValue::Texture(before),
                ImportValue::Texture(texture_settings(map, before)?),
            );
        }
        if sounds {
            let before = info(
                rot_assets::AssetKind::Sound,
                "Audio import settings require a sound asset",
            )?
            .sound_settings();
            edit(
                ImportValue::Sound(before),
                ImportValue::Sound(sound_settings(map, before)?),
            );
        }
    }
    Ok(edits)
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
    settings.beat = sound_beat(map, settings.beat)?;
    Ok(settings)
}

fn sound_beat(
    map: &serde_json::Map<String, Value>,
    before: Option<rot_assets::SoundBeat>,
) -> Result<Option<rot_assets::SoundBeat>, Error> {
    let invalid = |text: &str| error("invalid_arguments", text);
    let mut beat = before;
    if let Some(tempo) = map.get("sound_tempo") {
        beat = if tempo.is_null() {
            None
        } else {
            let tempo = tempo
                .as_f64()
                .ok_or_else(|| invalid("sound_tempo must be a number or null"))?;
            Some(rot_assets::SoundBeat {
                tempo,
                ..beat.unwrap_or(rot_assets::SoundBeat::new(tempo))
            })
        };
    }
    let (bar, first) = (map.get("sound_beats_in_bar"), map.get("sound_first_beat"));
    if bar.is_some() || first.is_some() {
        let beat = beat
            .as_mut()
            .ok_or_else(|| invalid("The sound has no beat: give sound_tempo too"))?;
        if let Some(bar) = bar {
            beat.beats_in_bar = bar
                .as_u64()
                .and_then(|bar| u32::try_from(bar).ok())
                .ok_or_else(|| invalid("Invalid sound_beats_in_bar"))?;
        }
        if let Some(first) = first {
            beat.first_beat = first
                .as_f64()
                .ok_or_else(|| invalid("Invalid sound_first_beat"))?;
        }
    }
    if let Some(beat) = &beat {
        beat.validate()
            .map_err(|failure| invalid(&failure.to_string()))?;
    }
    Ok(beat)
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

#[cfg(test)]
#[test]
fn beat_settings_change_only_what_is_sent_and_null_takes_the_beat_away() {
    use serde_json::json;
    let settings = |before: SoundImportSettings, map: Value| {
        sound_settings(map.as_object().unwrap(), before)
            .map(|after| after.beat.map(|b| (b.tempo, b.beats_in_bar, b.first_beat)))
            .map_err(|error| error.0)
    };
    let plain = SoundImportSettings::default();
    let with = SoundImportSettings {
        beat: Some(rot_assets::SoundBeat {
            tempo: 96.0,
            beats_in_bar: 3,
            first_beat: 0.25,
        }),
        ..plain
    };
    for (before, sent, after) in [
        (plain, json!({"sound_load_type":"streaming"}), None),
        (plain, json!({"sound_tempo":120}), Some((120.0, 4, 0.0))),
        (with, json!({"sound_tempo":97.5}), Some((97.5, 3, 0.25))),
        (with, json!({"sound_beats_in_bar":7}), Some((96.0, 7, 0.25))),
        (with, json!({"sound_first_beat":1.5}), Some((96.0, 3, 1.5))),
        (with, json!({"sound_tempo":null}), None),
    ] {
        assert_eq!(settings(before, sent.clone()).ok(), Some(after), "{sent}");
    }
    for (before, bad) in [
        (plain, json!({"sound_beats_in_bar":3})),
        (with, json!({"sound_tempo":null, "sound_first_beat":1})),
        (with, json!({"sound_tempo":19})),
        (with, json!({"sound_beats_in_bar":17})),
        (with, json!({"sound_first_beat":-1})),
        (with, json!({"sound_tempo":"fast"})),
    ] {
        assert!(settings(before, bad.clone()).is_err(), "{bad}");
    }
}
