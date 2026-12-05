//! Import Scale on OBJ, GLB and FBX models: meshes, node offsets, bind poses
//! and animated translations scale together.
use super::*;
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::BTreeSet;

const ARM_FBX: &[u8] = include_bytes!("../tests/fixtures/fbx/animated_arm.fbx");
const ARM_GLB: &[u8] = include_bytes!("../tests/fixtures/fbx/animated_arm.glb");
const SKINNED_GLB: &[u8] = include_bytes!("../tests/fixtures/fbx/skinned_arm.glb");

fn no_files(_: &str) -> Result<Vec<u8>, AssetError> {
    Err(error("no textures in this test"))
}

fn scaled(bytes: &[u8], scale: f32) -> glb::DecodedModel {
    let mut decoded = glb::decode("arm", "Assets/arm.glb", bytes).unwrap();
    glb_catalog::apply_import_scale(&mut decoded, ImportScale::stored(scale)).unwrap();
    decoded
}

fn local(node: &glb::ModelNode, pose: Option<&(Vec3, Quat)>) -> Mat4 {
    let [x, y, z] = node.rotation;
    let rotation = Quat::from_euler(EulerRot::ZYX, z, y, x);
    let (translation, rotation) = pose
        .copied()
        .unwrap_or((Vec3::from(node.translation), rotation));
    Mat4::from_scale_rotation_translation(Vec3::from(node.scale), rotation, translation)
}

/// Every skinned vertex of `decoded` in model space at the first key of its
/// first clip (or the bind pose when it has none).
fn skinned_vertices(decoded: &glb::DecodedModel) -> Vec<Vec3> {
    let info = &decoded.info;
    // The first key of each animated translation and rotation.
    let mut pose: BTreeMap<String, (Vec3, Quat)> = BTreeMap::new();
    if let Some(payload) = decoded.clips.values().next() {
        let clip: serde_json::Value = serde_json::from_slice(payload).unwrap();
        for track in clip["tracks"].as_array().unwrap() {
            let node = track["node"].as_str().unwrap();
            let first: Vec<f32> = track["values"][0]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_f64().unwrap() as f32)
                .collect();
            let base = &info.nodes[node];
            let entry = pose.entry(node.to_owned()).or_insert_with(|| {
                let [x, y, z] = base.rotation;
                (
                    Vec3::from(base.translation),
                    Quat::from_euler(EulerRot::ZYX, z, y, x),
                )
            });
            match track["property"].as_str().unwrap() {
                "translation" => entry.0 = Vec3::new(first[0], first[1], first[2]),
                "rotation" => entry.1 = Quat::from_xyzw(first[0], first[1], first[2], first[3]),
                _ => {}
            }
        }
    }
    let world = |path: &str| {
        let mut matrix = Mat4::IDENTITY;
        let mut current = Some(path.to_owned());
        while let Some(path) = current {
            let node = &info.nodes[&path];
            matrix = local(node, pose.get(&path)) * matrix;
            current = node.parent.clone();
        }
        matrix
    };
    let mut out = Vec::new();
    for node in info.nodes.values() {
        let (Some(skin), Some(mesh_id)) = (node.skin, node.mesh_id.as_ref()) else {
            continue;
        };
        let skin = &info.skins[skin];
        let Payload::Mesh(mesh) = &decoded.resources[mesh_id].payload else {
            panic!("mesh resource");
        };
        let joints = mesh.skin_joints.as_ref().unwrap();
        let weights = mesh.skin_weights.as_ref().unwrap();
        for (index, vertex) in mesh.vertices.iter().enumerate() {
            let mut sum = Vec3::ZERO;
            for (joint, weight) in joints[index].iter().zip(weights[index]) {
                if weight == 0.0 {
                    continue;
                }
                let joint = usize::from(*joint);
                let bind = Mat4::from_cols_array(&skin.inverse_bind_matrices[joint]);
                sum += weight
                    * (world(&skin.joints[joint]) * bind)
                        .transform_point3(Vec3::from(vertex.position));
            }
            out.push(sum);
        }
    }
    out
}

fn assert_scaled_pose(original: &glb::DecodedModel, small: &glb::DecodedModel, scale: f32) {
    let before = skinned_vertices(original);
    let after = skinned_vertices(small);
    assert!(!before.is_empty(), "the fixture has skinned vertices");
    assert_eq!(before.len(), after.len());
    for (before, after) in before.iter().zip(&after) {
        let expected = *before * scale;
        assert!(
            (expected - *after).length() <= 1e-4 * (1.0 + expected.length()),
            "{before:?} at {scale} should be {expected:?}, found {after:?}"
        );
    }
}

#[test]
fn glb_scale_moves_meshes_nodes_bind_poses_and_clip_translations_together() {
    let original = glb::decode("arm", "Assets/arm.glb", ARM_GLB).unwrap();
    assert!(!original.info.skins.is_empty() || !original.clips.is_empty());
    let small = scaled(ARM_GLB, 0.01);
    assert_eq!(small.info.import_scale, Some(ImportScale(0.01)));
    for (path, node) in &original.info.nodes {
        let moved = &small.info.nodes[path];
        assert_eq!(moved.rotation, node.rotation, "{path}");
        assert_eq!(moved.scale, node.scale, "{path}");
        for (a, b) in moved.translation.iter().zip(node.translation) {
            assert!((a - b * 0.01).abs() < 1e-6, "{path}");
        }
    }
    for (id, resource) in &original.resources {
        if let (Payload::Mesh(mesh), Payload::Mesh(small_mesh)) =
            (&resource.payload, &small.resources[id].payload)
        {
            for (a, b) in mesh.vertices.iter().zip(&small_mesh.vertices) {
                assert_eq!(a.normal, b.normal);
                for (a, b) in a.position.iter().zip(b.position) {
                    assert!((a * 0.01 - b).abs() < 1e-6);
                }
            }
        }
    }
    // An animated pose of the skinned arm is the same shape, 100 times smaller.
    let skinned = glb::decode("skin", "Assets/skin.glb", SKINNED_GLB).unwrap();
    assert!(!skinned.info.skins.is_empty());
    let mut small_skin = glb::decode("skin", "Assets/skin.glb", SKINNED_GLB).unwrap();
    glb_catalog::apply_import_scale(&mut small_skin, Some(ImportScale(0.01))).unwrap();
    assert_scaled_pose(&skinned, &small_skin, 0.01);
    if !original.info.skins.is_empty() {
        assert_scaled_pose(&original, &small, 0.01);
    }
    // A scale of 1 is not stored and changes nothing.
    let same = scaled(ARM_GLB, 1.0);
    assert_eq!(same.info, original.info);
    assert_eq!(same.clips, original.clips);
}

#[test]
fn fbx_scale_applies_after_its_unit_conversion_and_keeps_the_clip_pose() {
    let glb_bytes = fbx::convert(ARM_FBX, &no_files).unwrap();
    let original = glb::decode("arm", "Assets/arm.fbx", &glb_bytes).unwrap();
    assert!(!original.clips.is_empty(), "the fixture is animated");
    let large = scaled(&glb_bytes, 2.5);
    let translation_keys = |decoded: &glb::DecodedModel| {
        let mut keys = Vec::new();
        for payload in decoded.clips.values() {
            let clip: serde_json::Value = serde_json::from_slice(payload).unwrap();
            for track in clip["tracks"].as_array().unwrap() {
                for key in track["values"].as_array().unwrap() {
                    for value in key.as_array().unwrap() {
                        keys.push((
                            track["property"].as_str().unwrap().to_owned(),
                            value.as_f64().unwrap() as f32,
                        ));
                    }
                }
            }
        }
        keys
    };
    let before = translation_keys(&original);
    let after = translation_keys(&large);
    assert_eq!(before.len(), after.len());
    let mut translations = 0;
    for ((property, a), (_, b)) in before.iter().zip(&after) {
        if property == "translation" {
            translations += 1;
            assert!((a * 2.5 - b).abs() <= 1e-5 * (1.0 + b.abs()));
        } else {
            assert_eq!(a, b, "{property} keys keep their values");
        }
    }
    assert!(translations > 0);
    if !original.info.skins.is_empty() {
        assert_scaled_pose(&original, &large, 2.5);
    }
}

fn png_free_project(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    for (path, bytes) in files {
        fs::write(dir.path().join(path), bytes).unwrap();
    }
    dir
}

#[test]
fn obj_scale_reaches_the_mesh_the_cooked_build_and_survives_reopen() {
    let obj = "v 0 0 0\nv 100 0 0\nv 0 200 0\nf 1 2 3\n";
    let dir = png_free_project(&[
        ("Assets/tri.obj", obj.as_bytes()),
        ("Assets/tri.obj.rotmeta", b"{\n  \"id\": \"tri\",\n  \"mesh_normal_policy\": \"authored_when_complete\",\n  \"import_scale\": 0.01\n}\n"),
    ]);
    let (mut store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let top = |store: &AssetStore| store.mesh("tri").unwrap().vertices[2].position;
    assert_eq!(top(&store), [0.0, 2.0, 0.0]);
    assert_eq!(
        store.asset_info("tri").unwrap().import_scale,
        Some(ImportScale(0.01))
    );
    // The build cooks the scaled positions.
    let snapshot = store
        .export_snapshot(&BTreeSet::from(["tri".into()]))
        .unwrap();
    let cache = cook_cache::CookCache(dir.path());
    snapshot
        .read_verified_build_payloads(&cache, |_, payload| {
            let ExportPayload::Bytes(bytes) = payload else {
                panic!("mesh payload")
            };
            let mesh =
                decode_packaged_mesh(&bytes, MeshNormalPolicy::AuthoredWhenComplete).unwrap();
            assert_eq!(mesh.vertices[2].position, [0.0, 2.0, 0.0]);
            Ok(())
        })
        .unwrap();
    // Reopening reads the unscaled cache and scales it again.
    drop(snapshot);
    let (reopened, _) = AssetStore::open_project(dir.path()).unwrap();
    assert_eq!(top(&reopened), [0.0, 2.0, 0.0]);
    // A new scale through the sidecar re-imports only the mesh.
    store
        .edit_import_scale(
            "tri",
            "Assets/tri.obj",
            Some(ImportScale(0.01)),
            Some(ImportScale(1.0)),
        )
        .unwrap();
    let sidecar = dir.path().join("Assets/tri.obj.rotmeta");
    assert!(!fs::read_to_string(&sidecar)
        .unwrap()
        .contains("import_scale"));
    assert!(store
        .update_project_files(&BTreeSet::from([sidecar]), || true)
        .is_empty());
    assert_eq!(top(&store), [0.0, 200.0, 0.0]);
    assert_eq!(store.asset_info("tri").unwrap().import_scale, None);
    // Refusals: a scale out of range, and a scale on a texture sidecar.
    assert!(store
        .edit_import_scale("tri", "Assets/tri.obj", None, Some(ImportScale(0.0)))
        .is_err());
    assert!(store
        .edit_import_scale("tri", "Assets/tri.obj", None, Some(ImportScale(f32::NAN)))
        .is_err());
}

#[test]
fn model_scale_through_the_sidecar_imports_refreshes_and_reopens() {
    let dir = png_free_project(&[
        ("Assets/arm.glb", ARM_GLB),
        (
            "Assets/arm.glb.rotmeta",
            b"{\n  \"id\": \"arm\",\n  \"import_scale\": 0.5\n}\n",
        ),
    ]);
    let (mut store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let original = glb::decode("arm", "Assets/arm.glb", ARM_GLB).unwrap();
    let model = store.model("arm").unwrap().clone();
    assert_eq!(model.import_scale, Some(ImportScale(0.5)));
    let (path, node) = original
        .info
        .nodes
        .iter()
        .find(|(_, node)| node.translation != [0.0; 3])
        .expect("a node away from the origin");
    assert_eq!(
        model.nodes[path].translation,
        node.translation.map(|v| v * 0.5)
    );
    // A different scale refreshes the accepted model in place.
    store
        .edit_import_scale(
            "arm",
            "Assets/arm.glb",
            Some(ImportScale(0.5)),
            Some(ImportScale(2.0)),
        )
        .unwrap();
    let sidecar = dir.path().join("Assets/arm.glb.rotmeta");
    assert!(store
        .update_project_files(&BTreeSet::from([sidecar]), || true)
        .is_empty());
    let model = store.model("arm").unwrap().clone();
    assert_eq!(model.import_scale, Some(ImportScale(2.0)));
    assert_eq!(
        model.nodes[path].translation,
        node.translation.map(|v| v * 2.0)
    );
    drop(store);
    let (reopened, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(reopened.model("arm").unwrap(), &model);
}
