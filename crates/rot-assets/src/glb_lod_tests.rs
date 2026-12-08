//! Generated model LODs: the sidecar setting, the catalog, the cook cache
//! on reopen and the build.
use super::*;
use crate::fixtures::sphere_glb;
use crate::simplify::{calls, triangle_count};

const SKINNED_GLB: &[u8] = include_bytes!("../tests/fixtures/fbx/skinned_arm.glb");
const SIDECAR: &[u8] = b"{\n  \"id\": \"ball\",\n  \"lods\": [0.5, 0.25]\n}\n";

fn project(sidecar: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    fs::write(dir.path().join("Assets/ball.glb"), sphere_glb(24, 32)).unwrap();
    fs::write(dir.path().join("Assets/ball.glb.rotmeta"), sidecar).unwrap();
    dir
}

fn node<'a>(model: &'a ModelInfo, name: &str) -> &'a ModelNode {
    model
        .nodes
        .values()
        .find(|node| node.name == name && node.mesh_id.is_some())
        .or_else(|| {
            let parent = model.nodes.iter().find(|(_, n)| n.name == name)?.0;
            model
                .nodes
                .values()
                .find(|n| n.parent.as_deref() == Some(parent) && n.mesh_id.is_some())
        })
        .unwrap()
}

#[test]
fn model_lods_import_reopen_from_the_cache_and_reach_the_build() {
    let dir = project(SIDECAR);
    let first = calls();
    let (mut store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    // Ball twice, Tag twice.
    assert_eq!(calls() - first, 4);
    let model = store.model("ball").unwrap().clone();
    assert_eq!(model.lods, [LodRatio(0.5), LodRatio(0.25)]);
    let ball = node(&model, "Ball");
    let source = triangle_count(store.mesh(ball.mesh_id.as_ref().unwrap()).unwrap());
    assert_eq!(ball.lod_mesh_ids.len(), 2);
    for (id, ratio) in ball.lod_mesh_ids.iter().zip([0.5, 0.25]) {
        let level = store.mesh(id).unwrap();
        validate_mesh(level).unwrap();
        let target = source as f32 * ratio;
        let got = triangle_count(level) as f32;
        assert!((got - target).abs() <= target * 0.1, "{got} for {target}");
        assert_eq!(store.model_mesh_owner(id).unwrap().id, "ball");
    }
    // One triangle cannot get below 90% of itself: no levels, one warning each.
    assert!(node(&model, "Tag").lod_mesh_ids.is_empty());
    for level in [1, 2] {
        assert!(
            model.warnings.contains(&format!(
                "LOD {level} left out of 1 mesh(es): it keeps 90% or more of the triangles of the level before."
            )),
            "{:?}",
            model.warnings
        );
    }

    // Reopening reads every level back from the cook cache.
    drop(store);
    let before = calls();
    let (reopened, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(calls(), before, "reopen simplified again");
    assert_eq!(reopened.model("ball").unwrap(), &model);
    for id in &ball.lod_mesh_ids {
        assert!(reopened.mesh(id).is_some());
    }

    // A build that uses the levels holds them.
    let ids: BTreeSet<String> = ball.lod_mesh_ids.iter().cloned().collect();
    let snapshot = reopened.export_snapshot(&ids).unwrap();
    let mut built = BTreeMap::new();
    snapshot
        .read_verified_build_payloads(&cook_cache::CookCache(dir.path()), |id, payload| {
            let ExportPayload::Bytes(bytes) = payload else {
                panic!("mesh payload")
            };
            built.insert(id.to_owned(), bytes);
            Ok(())
        })
        .unwrap();
    for id in &ball.lod_mesh_ids {
        let mesh =
            decode_packaged_mesh(&built[id], MeshNormalPolicy::AuthoredWhenComplete).unwrap();
        assert_eq!(&mesh, reopened.mesh(id).unwrap());
    }
    drop(snapshot);
    store = reopened;

    // Fewer levels drop the old ID; no levels restore the original files.
    let sidecar = dir.path().join("Assets/ball.glb.rotmeta");
    let changed = BTreeSet::from([sidecar.clone()]);
    store
        .edit_model_lods("ball", "Assets/ball.glb", &model.lods, &[LodRatio(0.4)])
        .unwrap();
    assert!(store.update_project_files(&changed, || true).is_empty());
    let one = node(store.model("ball").unwrap(), "Ball")
        .lod_mesh_ids
        .clone();
    assert_eq!(one, ball.lod_mesh_ids[..1]);
    assert!(store.mesh(&ball.lod_mesh_ids[1]).is_none());
    assert!(store.model_mesh_owner(&ball.lod_mesh_ids[1]).is_none());
    // The level keeps its ID and now holds 40% instead of 50%.
    let at_half =
        decode_packaged_mesh(&built[&one[0]], MeshNormalPolicy::AuthoredWhenComplete).unwrap();
    assert!(triangle_count(store.mesh(&one[0]).unwrap()) < triangle_count(&at_half));
    // A stale expectation is refused and writes nothing.
    assert!(store
        .edit_model_lods("ball", "Assets/ball.glb", &model.lods, &[])
        .is_err());
    // Invalid ratios are refused.
    for bad in [
        vec![LodRatio(1.0)],
        vec![LodRatio(0.0)],
        vec![LodRatio(0.25), LodRatio(0.5)],
        vec![LodRatio(0.5), LodRatio(0.4), LodRatio(0.3), LodRatio(0.2)],
        vec![LodRatio(f32::NAN)],
    ] {
        assert!(store
            .edit_model_lods("ball", "Assets/ball.glb", &[LodRatio(0.4)], &bad)
            .is_err());
    }
    store
        .edit_model_lods("ball", "Assets/ball.glb", &[LodRatio(0.4)], &[])
        .unwrap();
    assert!(store.update_project_files(&changed, || true).is_empty());
    let plain = store.model("ball").unwrap();
    assert!(plain.lods.is_empty());
    assert!(plain
        .nodes
        .values()
        .all(|node| node.lod_mesh_ids.is_empty()));
    assert!(!plain.warnings.iter().any(|w| w.starts_with("LOD ")));
    assert!(store.mesh(&one[0]).is_none());
    assert_eq!(
        fs::read_to_string(&sidecar).unwrap(),
        "{\n  \"id\": \"ball\"\n}\n"
    );
    let catalog = fs::read_to_string(dir.path().join(REGISTRY)).unwrap();
    assert!(!catalog.contains("lod"), "{catalog}");
}

#[test]
fn a_model_without_lods_keeps_its_files_and_skinned_meshes_get_none() {
    // Same bytes as a project that never had the setting.
    let plain = project(b"{\n  \"id\": \"ball\"\n}\n");
    let (store, issues) = AssetStore::open_project(plain.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let catalog = fs::read(plain.path().join(REGISTRY)).unwrap();
    let model = store.model("ball").unwrap().clone();
    assert!(model.lods.is_empty());
    assert!(model
        .nodes
        .values()
        .all(|node| node.lod_mesh_ids.is_empty()));
    drop(store);
    let (store, _) = AssetStore::open_project(plain.path()).unwrap();
    assert_eq!(fs::read(plain.path().join(REGISTRY)).unwrap(), catalog);
    assert_eq!(
        fs::read(plain.path().join("Assets/ball.glb.rotmeta")).unwrap(),
        b"{\n  \"id\": \"ball\"\n}\n"
    );
    assert_eq!(store.model("ball").unwrap(), &model);

    let mut skinned = glb::decode("skin", "Assets/skin.glb", SKINNED_GLB).unwrap();
    assert!(skinned.info.nodes.values().any(|node| node.skin.is_some()));
    glb_lod::apply_lods(&mut skinned, &[LodRatio(0.5)], None).unwrap();
    assert!(skinned
        .info
        .nodes
        .values()
        .filter(|node| node.skin.is_some())
        .all(|node| node.lod_mesh_ids.is_empty()));
    assert_eq!(skinned.info.lods, [LodRatio(0.5)]);
}

#[test]
#[ignore = "timing; run with --release --ignored --nocapture"]
fn simplify_speed() {
    for (rings, segments) in [(64, 96), (128, 192), (256, 384)] {
        let model = glb::decode("ball", "Assets/ball.glb", &sphere_glb(rings, segments)).unwrap();
        let mesh = model
            .resources
            .values()
            .filter_map(|r| match &r.payload {
                Payload::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .max_by_key(|mesh| mesh.indices.len())
            .unwrap();
        let start = std::time::Instant::now();
        for ratio in [0.5, 0.25, 0.125] {
            let target = (triangle_count(mesh) as f32 * ratio) as usize;
            crate::simplify::simplify(mesh, target);
        }
        println!(
            "{} triangles: three levels in {:?}",
            triangle_count(mesh),
            start.elapsed()
        );
    }
}

#[test]
fn the_auto_lod_sample_generates_the_levels_its_scene_uses() {
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/auto-lod");
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    for name in ["Rock.glb", "Rock.glb.rotmeta"] {
        fs::copy(
            sample.join("Assets").join(name),
            dir.path().join("Assets").join(name),
        )
        .unwrap();
    }
    let (store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let model = store.model("lod-rock").unwrap();
    assert_eq!(model.lods, [LodRatio(0.5), LodRatio(0.25)]);
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let rock = node(model, "Rock");
    let base = rock.mesh_id.as_ref().unwrap();
    assert_eq!(rock.lod_mesh_ids.len(), 2);
    let counts: Vec<usize> = std::iter::once(base)
        .chain(&rock.lod_mesh_ids)
        .map(|id| triangle_count(store.mesh(id).unwrap()))
        .collect();
    assert!(
        counts.windows(2).all(|pair| pair[1] < pair[0]),
        "{counts:?}"
    );
    let scene: serde_json::Value =
        serde_json::from_slice(&fs::read(sample.join("auto-lod.scene.json")).unwrap()).unwrap();
    let renderers: Vec<_> = scene["scene"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|object| object["components"].as_array().unwrap())
        .filter(|component| component["geometry"]["asset"].is_string())
        .collect();
    assert_eq!(renderers.len(), 2, "a near and a far rock");
    for renderer in renderers {
        assert_eq!(renderer["geometry"]["asset"], base.as_str());
        let levels: Vec<_> = renderer["lod_levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|level| level["geometry"]["asset"].as_str().unwrap())
            .collect();
        assert_eq!(levels, rock.lod_mesh_ids);
    }
}
