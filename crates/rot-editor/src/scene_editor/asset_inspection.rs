//! Bounded borrowed catalog observations for the native bridge.
use crate::strings::Text;
use rot_assets::{AssetInfo, AssetStatus, AssetStore, MaterialFile};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const PAGE_SIZE: usize = 16;
const DIAGNOSTIC_CHARS: usize = 256;
const ISSUE_PAGE_SIZE: usize = 4;
const ISSUE_TEXT_BYTES: usize = 256;
/// Skins listed per model, joint names per model and bytes per name: a
/// page of 16 large rigs stays within one bridge reply.
const MODEL_SKINS: usize = 4;
const SKIN_JOINT_NAMES: usize = 64;
const JOINT_NAME_BYTES: usize = 40;

pub(super) struct ImportIssue {
    pub reserved_sound_settings: Vec<rot_assets::SoundImportSettings>,
    pub status: AssetStatus,
    pub asset_id: Option<String>,
    pub last_good_available: bool,
    pub diagnostic: Option<Arc<str>>,
}

pub(super) fn import_issue_text(status: &AssetStatus) -> (Text, Text) {
    if *status == AssetStatus::Missing {
        (Text::AssetSourceMissing, Text::AssetRestoreSource)
    } else {
        (Text::AssetImportFailed, Text::AssetReplaceSource)
    }
}

pub(super) fn append_import_issues(
    page: &mut Value,
    issues: &BTreeMap<String, ImportIssue>,
    offset: usize,
) -> Result<(), &'static str> {
    let count = issues.len();
    if offset > count {
        return Err("issue_offset exceeds count");
    }
    let records: Vec<_> = issues
        .iter()
        .skip(offset)
        .take(ISSUE_PAGE_SIZE)
        .map(|(source, issue)| {
            let (message, recovery) = import_issue_text(&issue.status);
            let (source, source_truncated) = bounded_issue_text(source);
            let (diagnostic, diagnostic_truncated) = issue
                .diagnostic
                .as_deref()
                .map(bounded_issue_text)
                .map_or((None, false), |(text, truncated)| (Some(text), truncated));
            json!({
                "source": source, "source_truncated": source_truncated, "status": issue.status,
                "asset_id": issue.asset_id, "last_good_available": issue.last_good_available,
                "message": message.plain(), "recovery": recovery.plain(),
                "diagnostic": diagnostic, "diagnostic_truncated": diagnostic_truncated,
            })
        })
        .collect();
    page["issues"] = json!(records);
    page["issue_count"] = json!(count);
    page["issue_next_offset"] =
        json!((count - offset > ISSUE_PAGE_SIZE).then(|| (offset + ISSUE_PAGE_SIZE).to_string()));
    Ok(())
}

fn bounded_issue_text(text: &str) -> (&str, bool) {
    let end = text.floor_char_boundary(ISSUE_TEXT_BYTES);
    (&text[..end], end != text.len())
}

/// The `build_format` an AI client reads: a block format or `uncompressed`.
pub(super) fn build_format_name(cost: &rot_assets::TextureBuildCost) -> &'static str {
    use rot_assets::TextureFormat;
    match cost.format {
        Ok(TextureFormat::Bc1Srgb) => "bc1",
        Ok(TextureFormat::Bc3Srgb) => "bc3",
        Ok(TextureFormat::Bc4Unorm) => "bc4",
        Ok(TextureFormat::Bc5Unorm) => "bc5",
        Ok(_) | Err(_) => "uncompressed",
    }
}

pub(super) fn material_row(
    file: &MaterialFile,
    resolved: Option<&rot_scene::ResolvedMaterial>,
) -> Value {
    let name = resolved.and_then(|entry| entry.material.name.as_ref());
    // A material instance's effective hash includes its parent's hash.
    let hash = resolved.map_or(&file.hash, |entry| &entry.hash);
    let mut row = json!({"id":file.id,"source":file.source,"hash":hash,"name":name});
    if let Some(origin) = resolved.and_then(|entry| entry.instance.as_ref()) {
        row["parent"] = json!(origin.parent);
        row["overridden"] = json!(origin.overrides.keys());
    }
    row
}

pub(super) fn asset_row(store: &AssetStore, info: &AssetInfo) -> Value {
    // Inspect only the bounded prefix: legacy OBJ errors can contain an
    // entire source directive. Keep the full diagnostic in the store.
    let (diagnostic, truncated) = match info.diagnostic.as_deref() {
        Some(text) => {
            let end = text
                .char_indices()
                .nth(DIAGNOSTIC_CHARS)
                .map(|(index, _)| index);
            (Some(&text[..end.unwrap_or(text.len())]), end.is_some())
        }
        None => (None, false),
    };
    let mut asset = json!({
        "id": info.id, "kind": info.kind, "source": info.source,
        "hash": info.hash, "status": info.status,
        "mesh_normal_policy": info.mesh_normal_policy,
        "texture_role": info.texture_role,
        "diagnostic": diagnostic, "diagnostic_truncated": truncated,
    });
    // Written only when set, so a default asset's row is unchanged.
    if !info.texture_settings.is_default() {
        asset["texture_settings"] = json!(info.texture_settings);
    }
    // What a build gives a ready texture: its block format and GPU bytes
    // when the device takes the blocks directly.
    if let Some(texture) = store
        .texture(&info.id)
        .filter(|_| info.kind == rot_assets::AssetKind::Texture)
    {
        let cost = rot_assets::texture_build_cost(texture, &info.texture_settings);
        asset["build_format"] = json!(build_format_name(&cost));
        asset["build_gpu_bytes"] = json!(cost.gpu_bytes);
    }
    if let Some(scale) = info.import_scale {
        asset["import_scale"] = json!(scale.0);
    }
    if info.kind == rot_assets::AssetKind::Sound {
        asset["sound_load_type"] = json!(info.sound_load_type);
        use rot_assets::SoundEncoding;
        let quality = match info.sound_encoding {
            SoundEncoding::PreserveSource => None,
            SoundEncoding::FlacEconomy => Some("economy"),
            SoundEncoding::FlacBalanced => Some("balanced"),
            SoundEncoding::FlacHigh => Some("high"),
        };
        asset["sound_compression"] = json!(if quality.is_some() {
            "flac"
        } else {
            "preserve_source"
        });
        asset["sound_quality"] = json!(quality);
        if let Some(beat) = info.sound_beat {
            asset["sound_tempo"] = json!(beat.tempo);
            asset["sound_beats_in_bar"] = json!(beat.beats_in_bar);
            asset["sound_first_beat"] = json!(beat.first_beat);
        }
        if let Some(clip) = store.sound(&info.id) {
            asset["load_type"] = json!(clip.load_type());
            asset["duration_seconds"] = json!(clip.duration_seconds());
            asset["sample_rate_hz"] = json!(clip.metadata().sample_rate);
            asset["channels"] = json!(clip.metadata().channels);
        }
    }
    asset
}

pub(super) fn page(store: &AssetStore, offset: usize) -> Result<Value, &'static str> {
    let count = store.infos().len();
    if offset > count {
        return Err("offset exceeds count");
    }
    let assets: Vec<_> = store
        .infos()
        .skip(offset)
        .take(PAGE_SIZE)
        .map(|info| asset_row(store, info))
        .collect();
    Ok(json!({
        "assets": assets, "asset_count": count,
        "asset_revision": store.revision().to_string(),
        "next_offset": if count - offset > PAGE_SIZE {
            Some((offset + PAGE_SIZE).to_string())
        } else { None },
    }))
}

/// One accepted model's import settings and counts, independent of its graph size.
pub(super) fn model_entry(model: &rot_assets::ModelInfo) -> Value {
    json!({
        "id":model.id, "kind":"model", "source":model.source,
        "hash":model.hash, "status":"accepted",
        "node_count":model.nodes.len(), "material_count":model.materials.len(),
        "skin_count":model.skins.len(), "clip_count":model.clips.len(),
        "import_scale":rot_assets::ImportScale::factor(model.import_scale),
        "lods":model.lods.iter().map(|ratio| ratio.0).collect::<Vec<_>>(),
    })
}

/// Compact readback of an accepted clip and its owning Model.
pub(super) fn model_clip_entry(model: &rot_assets::ModelInfo, name: &str) -> Value {
    let clip = &model.clips[name];
    json!({
        "id":clip.id, "kind":"model_clip", "model_id":model.id,
        "source":model.source, "name":name, "duration":clip.duration,
        "target_count":clip.targets.len(), "status":"accepted",
    })
}

/// Model source metadata only: never serialize node/material graphs into a page.
/// Clip summaries are catalog-bounded structure, never key times or values.
pub(super) fn model_summary(model: &rot_assets::ModelInfo) -> Value {
    let source: String = model.source.chars().take(DIAGNOSTIC_CHARS).collect();
    let clips: Vec<_> = model
        .clips
        .iter()
        .map(|(name, clip)| {
            // Tracks are bounded per clip, but a full page of models must stay small.
            let targets: Vec<_> = clip.targets.iter().take(PAGE_SIZE).collect();
            let mut summary = json!({"name":name,"id":clip.id,"duration":clip.duration,"targets":targets,
                "target_count":clip.targets.len(),"targets_truncated":clip.targets.len()>PAGE_SIZE});
            // A retargeted copy names the model it was baked from.
            if let Some(from) = &clip.from {
                summary["from"] = json!(from);
            }
            summary
        })
        .collect();
    let mut result = json!({"id":model.id,"source":source,"source_truncated":source.len()!=model.source.len(),
        "hash":model.hash,"status":"accepted","node_count":model.nodes.len(),"material_count":model.materials.len(),
        "clips":clips});
    if let Some(scale) = model.import_scale {
        result["import_scale"] = json!(scale.0);
    }
    if !model.retarget_from.is_empty() {
        result["retarget_from"] = json!(model.retarget_from);
    }
    if !model.retarget_problems.is_empty() {
        let problems: Vec<String> = model
            .retarget_problems
            .iter()
            .map(|message| message.chars().take(DIAGNOSTIC_CHARS).collect())
            .collect();
        result["retarget_problems"] = json!(problems);
    }
    // A skeleton lists the required humanoid bones nothing maps to, so an
    // agent can tell whether it can give or take clips.
    let humanoid = rot_scene::humanoid::Humanoid::of(model);
    if !humanoid.bones.is_empty() {
        result["humanoid_bone_count"] = json!(humanoid.bones.len());
        result["humanoid_missing"] = json!(humanoid
            .missing
            .iter()
            .map(|bone| bone.label())
            .collect::<Vec<_>>());
    }
    if !model.lods.is_empty() {
        result["lods"] = json!(model.lods.iter().map(|ratio| ratio.0).collect::<Vec<_>>());
        let meshes: Vec<_> = model
            .nodes
            .values()
            .filter(|node| !node.lod_mesh_ids.is_empty())
            .map(|node| json!({"mesh_id": node.mesh_id, "lod_mesh_ids": node.lod_mesh_ids}))
            .collect();
        result["mesh_lod_count"] = json!(meshes.len());
        result["mesh_lods_truncated"] = json!(meshes.len() > PAGE_SIZE);
        result["mesh_lods"] = json!(meshes.into_iter().take(PAGE_SIZE).collect::<Vec<_>>());
    }
    let roughness_map_count = model
        .materials
        .values()
        .filter(|material| material.roughness_texture.is_some())
        .count();
    if roughness_map_count != 0 {
        result["roughness_map_count"] = json!(roughness_map_count);
    }
    let transformed_material_count = model
        .materials
        .values()
        .filter(|material| material.uv_tiling != [1.0; 2] || material.uv_offset != [0.0; 2])
        .count();
    if transformed_material_count != 0 {
        result["transformed_material_count"] = json!(transformed_material_count);
    }
    let camera_count = model
        .nodes
        .values()
        .filter(|node| node.camera.is_some())
        .count();
    if camera_count != 0 {
        result["camera_count"] = json!(camera_count);
    }
    let orthographic_camera_count = model
        .nodes
        .values()
        .filter(|node| matches!(node.camera, Some(rot_assets::ModelCamera::Orthographic(_))))
        .count();
    if orthographic_camera_count != 0 {
        result["orthographic_camera_count"] = json!(orthographic_camera_count);
    }
    let light_count = model
        .nodes
        .values()
        .filter(|node| node.light.is_some())
        .count();
    if light_count != 0 {
        result["light_count"] = json!(light_count);
    }
    if !model.skins.is_empty() {
        result["skin_count"] = json!(model.skins.len());
        result["skins"] = json!(skin_summaries(&model.skins));
    }
    if !model.warnings.is_empty() {
        const PREVIEW_WARNINGS: usize = 4;
        let priority = |message: &str| {
            message.contains("roughness map")
                || message.contains("Base Color UV transform")
                || message.contains("Base Color map omitted")
        };
        let camera_warning = |message: &str| message.starts_with("GLB camera ");
        let warnings: Vec<String> = model
            .warnings
            .iter()
            .filter(|message| camera_warning(message))
            .chain(
                model
                    .warnings
                    .iter()
                    .filter(|message| !camera_warning(message) && priority(message)),
            )
            .chain(
                model
                    .warnings
                    .iter()
                    .filter(|message| !camera_warning(message) && !priority(message)),
            )
            .take(PREVIEW_WARNINGS)
            .map(|message| message.chars().take(DIAGNOSTIC_CHARS).collect())
            .collect();
        result["warning_count"] = json!(model.warnings.len());
        result["warnings_truncated"] = json!(
            warnings.len() < model.warnings.len()
                || warnings
                    .iter()
                    .zip(&model.warnings)
                    .any(|(shown, full)| shown.len() < full.len())
        );
        result["warnings"] = json!(warnings);
    }
    result
}

/// Each listed skin's joint count and, while the model's budget of names
/// lasts, its joint node paths in skin order.
fn skin_summaries(skins: &[rot_assets::ModelSkin]) -> Vec<Value> {
    let bounded =
        |text: &str| -> String { text[..text.floor_char_boundary(JOINT_NAME_BYTES)].to_owned() };
    let mut budget = SKIN_JOINT_NAMES;
    skins
        .iter()
        .take(MODEL_SKINS)
        .map(|skin| {
            let names: Vec<_> = skin
                .joints
                .iter()
                .take(budget)
                .map(|j| bounded(j))
                .collect();
            budget -= names.len();
            let truncated = names.len() < skin.joints.len()
                || names
                    .iter()
                    .zip(&skin.joints)
                    .any(|(shown, full)| shown.len() < full.len());
            json!({"name":bounded(&skin.name),"joint_count":skin.joints.len(),
                "joint_names":names,"joint_names_truncated":truncated})
        })
        .collect()
}

pub(super) fn page_with_models(
    store: &AssetStore,
    offset: usize,
    model_offset: usize,
) -> Result<Value, &'static str> {
    let mut page = page(store, offset)?;
    let count = store.models().len();
    if model_offset > count {
        return Err("model_offset exceeds count");
    }
    let models: Vec<_> = store
        .models()
        .skip(model_offset)
        .take(PAGE_SIZE)
        .map(model_summary)
        .collect();
    let map = page.as_object_mut().expect("page object");
    map.insert("models".into(), json!(models));
    map.insert("model_count".into(), json!(count));
    map.insert(
        "model_next_offset".into(),
        json!(if count - model_offset > PAGE_SIZE {
            Some((model_offset + PAGE_SIZE).to_string())
        } else {
            None
        }),
    );
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_entry_reply_does_not_grow_with_clip_details() {
        let clip = rot_assets::ModelClip {
            id: "walk".into(),
            duration: 1.0,
            targets: (0..16)
                .map(|index| rot_assets::ClipTarget {
                    node: format!("{}-{index}", "long-node-path/".repeat(10)),
                    property: rot_assets::ClipProperty::Translation,
                })
                .collect(),
            shapes: Vec::new(),
            from: None,
        };
        let model = rot_assets::ModelInfo {
            id: "rig".into(),
            source: "Assets/Rig.glb".into(),
            hash: "a".repeat(64),
            nodes: BTreeMap::new(),
            materials: BTreeMap::new(),
            warnings: Vec::new(),
            clips: (0..rot_assets::MAX_MODEL_CLIPS)
                .map(|index| (format!("clip-{index}"), clip.clone()))
                .collect(),
            skins: Vec::new(),
            import_scale: None,
            lods: Vec::new(),
            retarget_from: Vec::new(),
            humanoid: Default::default(),
            retarget_problems: Vec::new(),
        };
        let result = model_entry(&model);
        assert_eq!(result["clip_count"], rot_assets::MAX_MODEL_CLIPS);
        assert_eq!(result["lods"], json!([]));
        assert_eq!(result["import_scale"], json!(1.0));
        assert!(serde_json::to_vec(&result).unwrap().len() < 512);
    }

    #[test]
    fn import_issue_pages_are_ordered_and_bound_text_independently() {
        let root = tempfile::tempdir().unwrap();
        let store = AssetStore::open(root.path()).unwrap();
        let mut page = page_with_models(&store, 0, 0).unwrap();
        let issues = (0..9)
            .rev()
            .map(|index| {
                (
                    format!("Assets/{index}{}.obj", "é".repeat(200)),
                    ImportIssue {
                        reserved_sound_settings: Vec::new(),
                        status: AssetStatus::Invalid,
                        asset_id: None,
                        last_good_available: false,
                        diagnostic: Some("\0".repeat(100_000).into()),
                    },
                )
            })
            .collect();
        append_import_issues(&mut page, &issues, 0).unwrap();
        assert_eq!(page["issue_count"], 9);
        assert_eq!(page["issue_next_offset"], "4");
        assert_eq!(page["issues"].as_array().unwrap().len(), ISSUE_PAGE_SIZE);
        assert_eq!(page["issues"][0]["source_truncated"], true);
        assert_eq!(page["issues"][0]["diagnostic_truncated"], true);
        assert!(page["issues"][0]["source"]
            .as_str()
            .unwrap()
            .starts_with("Assets/0"));
        assert!(serde_json::to_vec(&page).unwrap().len() < 15_000);
        append_import_issues(&mut page, &issues, 4).unwrap();
        assert_eq!(page["issue_next_offset"], "8");
        assert!(page["issues"][0]["source"]
            .as_str()
            .unwrap()
            .starts_with("Assets/4"));
        append_import_issues(&mut page, &issues, 8).unwrap();
        assert_eq!(page["issue_next_offset"], Value::Null);
        assert_eq!(page["issues"].as_array().unwrap().len(), 1);
        assert!(page["issues"][0]["source"]
            .as_str()
            .unwrap()
            .starts_with("Assets/8"));
        append_import_issues(&mut page, &issues, 9).unwrap();
        assert_eq!(page["issues"], json!([]));
        assert!(append_import_issues(&mut page, &issues, 10).is_err());
        for field in ["assets", "models", "next_offset", "model_next_offset"] {
            assert_eq!(page[field], page_with_models(&store, 0, 0).unwrap()[field]);
        }
    }

    #[test]
    fn large_source_diagnostic_is_bounded_without_changing_accepted_assets() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("panel.obj");
        std::fs::write(&source, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        store.import("panel", "panel.obj").unwrap();
        let revision = store.revision();
        let accepted = store.mesh_snapshots()["panel"].clone();
        let invalid_source = "é".repeat(100_000);
        std::fs::write(&source, &invalid_source).unwrap();
        assert!(store.refresh("panel").is_err());
        let observation = page(&store, 0).unwrap();
        let record = &observation["assets"][0];
        assert_eq!(record["mesh_normal_policy"], "flat");
        assert_eq!(record["status"], "invalid");
        assert_eq!(record["diagnostic_truncated"], true);
        assert_eq!(
            record["diagnostic"].as_str().unwrap().chars().count(),
            DIAGNOSTIC_CHARS
        );
        assert!(serde_json::to_vec(&observation).unwrap().len() < 2048);
        assert!(
            store
                .infos()
                .next()
                .unwrap()
                .diagnostic
                .as_ref()
                .unwrap()
                .len()
                > 100_000
        );
        assert_eq!(store.revision(), revision);
        assert!(std::sync::Arc::ptr_eq(
            &accepted,
            &store.mesh_snapshots()["panel"]
        ));
        assert_eq!(std::fs::read_to_string(source).unwrap(), invalid_source);
        assert_eq!(page(&store, 1).unwrap()["assets"], json!([]));
        assert!(page(&store, 2).is_err());
    }

    #[test]
    fn a_skinned_model_lists_its_skins_and_bounded_joint_names() {
        let root = tempfile::tempdir().unwrap();
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../rot-assets/tests/fixtures/fbx/skinned_arm.fbx"
            ),
            root.path().join("arm.fbx"),
        )
        .unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let model = store
            .import_glb_at(store.revision(), "arm", "arm.fbx")
            .unwrap();
        let listed = page_with_models(&store, 0, 0).unwrap();
        let summary = &listed["models"][0];
        assert_eq!(summary["skin_count"], 1, "{summary}");
        let skin = &summary["skins"][0];
        assert_eq!(skin["joint_count"], 3, "{skin}");
        assert_eq!(skin["joint_names_truncated"], false);
        let names: Vec<_> = skin["joint_names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap().rsplit('/').next().unwrap())
            .collect();
        assert_eq!(names, ["Upper", "Fore", "Hand"]);

        // A static model says nothing about skins.
        let mut plain = model.clone();
        plain.skins.clear();
        assert!(model_summary(&plain).get("skins").is_none());

        // A large rig: 64 names, then only the count; long names are cut.
        let mut large = model.clone();
        large.skins = vec![
            rot_assets::ModelSkin {
                name: "Body".into(),
                skeleton: None,
                joints: (0..300)
                    .map(|i| format!("{}{i}", "é".repeat(200)))
                    .collect(),
                inverse_bind_matrices: Vec::new(),
            };
            40
        ];
        let summary = model_summary(&large);
        assert_eq!(summary["skin_count"], 40);
        assert_eq!(summary["skins"].as_array().unwrap().len(), 4);
        let skin = &summary["skins"][0];
        assert_eq!(skin["joint_count"], 300);
        assert_eq!(skin["joint_names_truncated"], true);
        assert_eq!(skin["joint_names"].as_array().unwrap().len(), 64);
        assert_eq!(summary["skins"][1]["joint_names"], json!([]));
        // A full page of such models still fits one bridge reply.
        let bytes = serde_json::to_vec(&summary).unwrap().len();
        assert!(bytes * PAGE_SIZE < 60_000, "{bytes} bytes per model");
    }
}
