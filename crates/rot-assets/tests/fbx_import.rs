//! Blender exports each fixture scene as FBX and as GLB. Imported through
//! the project's automatic import, both must give the same model.
use glam::{DQuat, DVec3, EulerRot};
use rot_assets::{AssetStore, ModelInfo};
use std::{fs, path::PathBuf};

const TOLERANCE: f64 = 1e-4;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fbx")
        .join(name)
}

fn world(info: &ModelInfo, path: &str) -> (DVec3, DQuat, DVec3) {
    let node = &info.nodes[path];
    let [x, y, z] = node.rotation.map(f64::from);
    let local = (
        DVec3::from_array(node.translation.map(f64::from)),
        DQuat::from_euler(EulerRot::ZYX, z, y, x),
        DVec3::from_array(node.scale.map(f64::from)),
    );
    match &node.parent {
        None => local,
        Some(parent) => {
            let (t, r, s) = world(info, parent);
            (t + r * (s * local.0), r * local.1, s * local.2)
        }
    }
}

fn bounds(store: &AssetStore, info: &ModelInfo, path: &str) -> Option<(DVec3, DVec3, usize)> {
    let mesh = store
        .mesh_snapshots()
        .get(info.nodes[path].mesh_id.as_ref()?)?
        .clone();
    let (t, r, s) = world(info, path);
    let mut min = DVec3::INFINITY;
    let mut max = DVec3::NEG_INFINITY;
    for vertex in &mesh.vertices {
        let p = t + r * (s * DVec3::from_array(vertex.position.map(f64::from)));
        min = min.min(p);
        max = max.max(p);
    }
    Some((min, max, mesh.indices.len() / 3))
}

fn model<'a>(store: &'a AssetStore, source: &str) -> &'a ModelInfo {
    store
        .models()
        .find(|model| model.source == source)
        .unwrap_or_else(|| panic!("{source} was not imported"))
}

/// Largest position and bounds differences, for the report.
fn compare(store: &AssetStore, fbx: &ModelInfo, glb: &ModelInfo) -> (f64, f64) {
    let paths: Vec<_> = fbx.nodes.keys().collect();
    assert_eq!(
        paths,
        glb.nodes.keys().collect::<Vec<_>>(),
        "{}",
        fbx.source
    );
    let mut position = 0.0_f64;
    let mut extent = 0.0_f64;
    for (path, node) in &fbx.nodes {
        let twin = &glb.nodes[path];
        assert_eq!(node.parent, twin.parent, "{path}");
        assert_eq!(node.name, twin.name, "{path}");
        let difference = (world(fbx, path).0 - world(glb, path).0)
            .abs()
            .max_element();
        assert!(
            difference < TOLERANCE,
            "{path} world position off by {difference}"
        );
        position = position.max(difference);
        let (a, b) = (bounds(store, fbx, path), bounds(store, glb, path));
        assert_eq!(a.is_some(), b.is_some(), "{path} mesh presence");
        if let (Some((a_min, a_max, a_triangles)), Some((b_min, b_max, b_triangles))) = (a, b) {
            assert_eq!(a_triangles, b_triangles, "{path} triangles");
            let difference = (a_min - b_min)
                .abs()
                .max_element()
                .max((a_max - b_max).abs().max_element());
            assert!(difference < TOLERANCE, "{path} bounds off by {difference}");
            extent = extent.max(difference);
            let (ma, mb) = (node.material.as_ref(), twin.material.as_ref());
            assert_eq!(ma, mb, "{path} material");
        }
    }
    assert_eq!(
        fbx.materials.keys().collect::<Vec<_>>(),
        glb.materials.keys().collect::<Vec<_>>()
    );
    for (name, material) in &fbx.materials {
        let twin = &glb.materials[name];
        for (a, b) in material
            .base_color_factor
            .iter()
            .zip(twin.base_color_factor)
        {
            assert!((a - b).abs() < 1e-6, "{name} base colour {a} vs {b}");
        }
        assert!(
            (material.roughness - twin.roughness).abs() < 1e-4,
            "{name} roughness {} vs {}",
            material.roughness,
            twin.roughness
        );
        assert_eq!(material.metallic, twin.metallic, "{name}");
        assert_eq!(
            material.base_color_texture.is_some(),
            twin.base_color_texture.is_some(),
            "{name} base colour texture"
        );
        assert_eq!(
            material.normal_texture.is_some(),
            twin.normal_texture.is_some(),
            "{name} normal map"
        );
    }
    (position, extent)
}

#[test]
fn blender_fbx_fixtures_match_their_glb_twins_and_reopen() {
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("Assets");
    fs::create_dir(&assets).unwrap();
    let pairs = [
        ("textured_cube.fbx", "textured_cube.glb"),
        ("hierarchy.fbx", "hierarchy.glb"),
        ("hierarchy_z_up_cm.fbx", "hierarchy.glb"),
        ("quads_concave.fbx", "quads_concave.glb"),
    ];
    for (fbx, glb) in pairs {
        for name in [fbx, glb] {
            fs::copy(fixture(name), assets.join(name)).unwrap();
        }
    }
    let (store, diagnostics) = AssetStore::open_project(root.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for (fbx, glb) in pairs {
        let (a, b) = (
            model(&store, &format!("Assets/{fbx}")),
            model(&store, &format!("Assets/{glb}")),
        );
        let (position, extent) = compare(&store, a, b);
        println!("{fbx}: largest world position difference {position:e}, bounds {extent:e}");
        // Blender exports no skins, lights or animation here: no warnings.
        assert!(a.warnings.is_empty(), "{fbx}: {:?}", a.warnings);
    }
    let before: Vec<ModelInfo> = store.models().cloned().collect();
    drop(store);
    let (reopened, diagnostics) = AssetStore::open_project(root.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(reopened.models().cloned().collect::<Vec<_>>(), before);
}
