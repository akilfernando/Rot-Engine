//! Skinned meshes written by the in-test writer: a strip of two quads
//! (six control points at x = 0, 1, 2) bound to bones placed along X.
use super::*;
use crate::MAX_SKIN_JOINTS;
use glam::DMat4;

const STRIP: [f64; 18] = [
    0., 0., 0., 1., 0., 0., 2., 0., 0., 0., 1., 0., 1., 1., 0., 2., 1., 0.,
];
const STRIP_POLYGONS: [i32; 8] = [0, 1, 4, !3, 1, 2, 5, !4];

/// One cluster: the bone it links (by bone number), indexes and weights.
struct Bind {
    bone: Option<usize>,
    indexes: Vec<i32>,
    weights: Vec<f64>,
    /// Replaces the cluster's records after the defaults.
    records: Vec<Node>,
}

fn bind(bone: usize, indexes: &[i32], weights: &[f64]) -> Bind {
    Bind {
        bone: Some(bone),
        indexes: indexes.to_vec(),
        weights: weights.to_vec(),
        records: Vec::new(),
    }
}

/// Every control point fully on one bone.
fn all_on(bone: usize) -> Bind {
    bind(bone, &[0, 1, 2, 3, 4, 5], &[1.; 6])
}

fn bone_id(bone: usize) -> i64 {
    100 + bone as i64
}

fn bone_world(bone: usize) -> DMat4 {
    DMat4::from_translation(DVec3::new(0.5 * bone as f64, 0., 0.))
}

fn deformer(id: i64, name: &str, class: &str, kind: &str, children: Vec<Node>) -> Node {
    n(
        "Deformer",
        vec![Property::I64(id), class_name(name, class), s(kind)],
        children,
    )
}

fn matrix_record(name: &str, matrix: DMat4) -> Node {
    array_f64(name, &matrix.to_cols_array())
}

/// Bones are siblings at the scene root, bone `i` at x = 0.5 i. The mesh
/// "Body" sits at the origin, so its world matrix is the identity.
fn rig_file(bones: usize, skins: Vec<Vec<Bind>>) -> Vec<u8> {
    let mut objects = vec![
        geometry(10, "Body", &STRIP, &STRIP_POLYGONS, vec![]),
        model(1, "Body", "Mesh", vec![]),
    ];
    let mut connections = vec![connect(1, 0), connect(10, 1)];
    for bone in 0..bones {
        objects.push(model(
            bone_id(bone),
            &format!("Bone{bone}"),
            "LimbNode",
            vec![p3("Lcl Translation", [0.5 * bone as f64, 0., 0.])],
        ));
        connections.push(connect(bone_id(bone), 0));
    }
    let mut next = 1000;
    for (number, clusters) in skins.into_iter().enumerate() {
        let skin = 50 + number as i64;
        objects.push(deformer(skin, "Rig", "Deformer", "Skin", vec![]));
        connections.push(connect(skin, 10));
        for cluster in clusters {
            next += 1;
            let link = bone_world(cluster.bone.unwrap_or(0));
            let mut records = vec![
                array_i32("Indexes", &cluster.indexes),
                array_f64("Weights", &cluster.weights),
                // Blender's reading: mesh space to bone space.
                matrix_record("Transform", link.inverse()),
                matrix_record("TransformLink", link),
            ];
            for record in cluster.records {
                records.retain(|r| r.name != record.name);
                records.push(record);
            }
            objects.push(deformer(next, "Cluster", "SubDeformer", "Cluster", records));
            connections.push(connect(next, skin));
            if let Some(bone) = cluster.bone {
                connections.push(connect(bone_id(bone), next));
            }
        }
    }
    file(y_up_metres(), objects, connections)
}

/// The strip's skin and mesh.
fn skin_of(decoded: &glb::DecodedModel) -> (&glb::ModelSkin, &Mesh) {
    let node = &decoded.info.nodes["Body"];
    (
        &decoded.info.skins[node.skin.unwrap()],
        mesh(decoded, "Body"),
    )
}

fn weight_of(mesh: &Mesh, position: [f32; 3], joint: u16) -> f32 {
    let index = mesh
        .vertices
        .iter()
        .position(|v| v.position == position)
        .unwrap();
    let (joints, weights) = (
        &mesh.skin_joints.as_ref().unwrap()[index],
        &mesh.skin_weights.as_ref().unwrap()[index],
    );
    joints
        .iter()
        .zip(weights)
        .filter(|(&j, _)| j == joint)
        .map(|(_, &w)| w)
        .sum()
}

#[test]
fn skinned_strip_imports_joints_weights_and_inverse_bind_matrices() {
    let bytes = rig_file(
        3,
        vec![vec![
            bind(0, &[0, 3, 1, 4], &[1., 1., 0.5, 0.5]),
            bind(1, &[1, 4, 2, 5], &[0.5, 0.5, 0.25, 0.25]),
            bind(2, &[2, 5], &[0.75, 0.75]),
        ]],
    );
    let decoded = decode(&bytes);
    assert!(
        decoded.info.warnings.is_empty(),
        "{:?}",
        decoded.info.warnings
    );
    let (skin, strip) = skin_of(&decoded);
    assert_eq!(skin.name, "Rig");
    assert_eq!(skin.joints, ["Bone0", "Bone1", "Bone2"]);
    for (bone, matrix) in skin.inverse_bind_matrices.iter().enumerate() {
        let expected = bone_world(bone).inverse().as_mat4().to_cols_array();
        assert_eq!(*matrix, expected, "bone {bone}");
    }
    // Welding keeps one vertex per control point here; weights follow.
    assert_eq!(strip.vertices.len(), 6);
    assert_eq!(weight_of(strip, [0., 0., 0.], 0), 1.0);
    assert_eq!(weight_of(strip, [1., 1., 0.], 0), 0.5);
    assert_eq!(weight_of(strip, [1., 1., 0.], 1), 0.5);
    assert_eq!(weight_of(strip, [2., 0., 0.], 1), 0.25);
    assert_eq!(weight_of(strip, [2., 0., 0.], 2), 0.75);
}

#[test]
fn bind_matrices_stored_as_mesh_world_read_the_same() {
    // Some writers store the mesh's world matrix in Transform; the bind
    // pose must then come out the same as with Blender's reading.
    let mut binds = vec![all_on(1)];
    binds[0].records = vec![matrix_record("Transform", DMat4::IDENTITY)];
    let decoded = decode(&rig_file(2, vec![binds]));
    let (skin, _) = skin_of(&decoded);
    assert_eq!(
        skin.inverse_bind_matrices[0],
        bone_world(1).inverse().as_mat4().to_cols_array()
    );
}

#[test]
fn fifth_influence_keeps_the_four_largest_with_one_warning() {
    // Control point 2 takes five bones; the smallest (bone 4) is dropped.
    let shares = [0.3, 0.25, 0.2, 0.15, 0.1];
    let mut binds: Vec<Bind> = shares
        .iter()
        .enumerate()
        .map(|(bone, &share)| bind(bone, &[2, 5], &[share, share]))
        .collect();
    binds[0].indexes.extend([0, 1, 3, 4]);
    binds[0].weights.extend([1.; 4]);
    let decoded = decode(&rig_file(5, vec![binds]));
    let warnings: Vec<_> = decoded
        .info
        .warnings
        .iter()
        .filter(|w| w.contains("four largest"))
        .collect();
    assert_eq!(
        warnings,
        ["Mesh \"Body\": vertices kept their four largest bone influences."]
    );
    let (_, strip) = skin_of(&decoded);
    let kept = 0.3 + 0.25 + 0.2 + 0.15;
    for (bone, share) in shares.iter().enumerate().take(4) {
        let weight = weight_of(strip, [2., 0., 0.], bone as u16);
        assert!(
            (f64::from(weight) - share / kept).abs() < 1e-6,
            "bone {bone}: {weight}"
        );
    }
    assert_eq!(weight_of(strip, [2., 0., 0.], 4), 0.0);
}

fn refusal(bones: usize, skins: Vec<Vec<Bind>>) -> String {
    convert(&rig_file(bones, skins)).unwrap_err().to_string()
}

#[test]
fn every_skin_refusal_names_its_cause() {
    let with = |records: Vec<Node>| {
        let mut b = all_on(0);
        b.records = records;
        vec![vec![b]]
    };
    let cases: Vec<(&str, Vec<Vec<Bind>>, usize)> = vec![
        (
            "cluster \"Cluster\" links no bone",
            vec![vec![Bind {
                bone: None,
                ..all_on(0)
            }]],
            1,
        ),
        (
            "refers to vertex 9, outside the mesh",
            vec![vec![bind(0, &[0, 1, 2, 3, 4, 5, 9], &[1.; 7])]],
            1,
        ),
        (
            "refers to vertex -1, outside the mesh",
            vec![vec![bind(0, &[0, 1, 2, 3, 4, -1], &[1.; 6])]],
            1,
        ),
        (
            "has a non-finite weight",
            vec![vec![bind(
                0,
                &[0, 1, 2, 3, 4, 5],
                &[1., 1., f64::NAN, 1., 1., 1.],
            )]],
            1,
        ),
        (
            "has a negative weight",
            vec![vec![bind(
                0,
                &[0, 1, 2, 3, 4, 5],
                &[1., 1., -1., 1., 1., 1.],
            )]],
            1,
        ),
        (
            "Transform matrix is not finite",
            with(vec![array_f64("Transform", &[f64::INFINITY; 16])]),
            1,
        ),
        (
            "TransformLink matrix is not finite",
            with(vec![array_f64("TransformLink", &[f64::NAN; 16])]),
            1,
        ),
        (
            "TransformLink is not a 4x4 matrix",
            with(vec![array_f64("TransformLink", &[1.; 12])]),
            1,
        ),
        (
            "has a singular TransformLink matrix",
            with(vec![matrix_record(
                "TransformLink",
                DMat4::from_scale(DVec3::new(0., 1., 1.)),
            )]),
            1,
        ),
        (
            "bind matrices do not fit the mesh's placement",
            with(vec![matrix_record(
                "Transform",
                DMat4::from_translation(DVec3::new(0., 3., 0.)),
            )]),
            1,
        ),
        (
            "uses link mode \"Additive\"",
            with(vec![text_child("Mode", "Additive")]),
            1,
        ),
        (
            "has different numbers of indexes and weights",
            vec![vec![bind(0, &[0, 1, 2, 3, 4, 5], &[1.; 5])]],
            1,
        ),
        (
            "links a bone another cluster links",
            vec![vec![all_on(0), all_on(0)]],
            1,
        ),
        (
            "FBX mesh \"Body\" has 2 skins; Rot holds one per mesh",
            vec![vec![all_on(0)], vec![all_on(1)]],
            2,
        ),
        (
            "FBX mesh \"Body\": vertex 5 has no skin weights",
            vec![vec![bind(0, &[0, 1, 2, 3, 4], &[1.; 5])]],
            1,
        ),
        (
            "FBX mesh \"Body\": vertex 4 has no skin weights",
            vec![vec![bind(
                0,
                &[0, 1, 2, 3, 4, 5],
                &[1., 1., 1., 1., 0., 1.],
            )]],
            1,
        ),
    ];
    for (expected, skins, bones) in cases {
        let failure = refusal(bones, skins);
        assert!(failure.contains(expected), "{expected}: {failure}");
    }
    // More joints than a skin holds.
    let bones = MAX_SKIN_JOINTS + 1;
    let failure = refusal(bones, vec![(0..bones).map(all_on).collect()]);
    assert!(
        failure.contains(&format!(
            "FBX skin on \"Body\": it has {bones} bones; the limit is {MAX_SKIN_JOINTS}"
        )),
        "{failure}"
    );
    // At the limit it imports.
    let bones = MAX_SKIN_JOINTS;
    let decoded = decode(&rig_file(bones, vec![(0..bones).map(all_on).collect()]));
    assert_eq!(skin_of(&decoded).0.joints.len(), MAX_SKIN_JOINTS);
}

#[test]
fn skins_that_cannot_bind_import_unskinned_with_a_warning() {
    // A geometric transform on a skinned mesh: the skin is skipped.
    let mut bytes = container::parse(&rig_file(1, vec![vec![all_on(0)]]))
        .unwrap()
        .nodes;
    let objects = bytes.iter_mut().find(|n| n.name == "Objects").unwrap();
    let body = objects
        .children
        .iter_mut()
        .find(|n| n.name == "Model" && n.property(0) == Some(&Property::I64(1)))
        .unwrap();
    body.children[1]
        .children
        .push(p3("GeometricTranslation", [0., 0., 1.]));
    let decoded = decode(&write_fbx(&bytes, 7400, true));
    assert!(decoded.info.skins.is_empty());
    assert!(decoded.info.warnings.iter().any(|w| w
        == "Skin on \"Body\" not imported: the mesh has a geometric transform; \
            the mesh imports in its bind pose."));
    // Dual-quaternion skinning imports as linear, with a warning.
    let mut nodes = container::parse(&rig_file(1, vec![vec![all_on(0)]]))
        .unwrap()
        .nodes;
    let objects = nodes.iter_mut().find(|n| n.name == "Objects").unwrap();
    let skin = objects
        .children
        .iter_mut()
        .find(|n| n.name == "Deformer" && n.property(2) == Some(&s("Skin")))
        .unwrap();
    skin.children
        .push(text_child("SkinningType", "DualQuaternion"));
    let decoded = decode(&write_fbx(&nodes, 7400, true));
    assert_eq!(decoded.info.skins.len(), 1);
    assert!(decoded
        .info
        .warnings
        .iter()
        .any(|w| w == "Skin on \"Body\" uses \"DualQuaternion\" skinning; imported as linear."));
}

#[test]
fn truncated_and_byte_flipped_skinned_files_never_panic() {
    let bytes = rig_file(
        2,
        vec![vec![
            bind(0, &[0, 1, 3, 4], &[1., 0.5, 1., 0.5]),
            bind(1, &[1, 2, 4, 5], &[0.5, 1., 0.5, 1.]),
        ]],
    );
    assert_eq!(decode(&bytes).info.skins.len(), 1);
    damaged_inputs_never_panic(&bytes, 1, &[0xff, 0x01, 0x80]);
    let uncompressed = write_fbx(&container::parse(&bytes).unwrap().nodes, 7500, false);
    damaged_inputs_never_panic(&uncompressed, 1, &[0xff, 0x01, 0x80]);
}

#[test]
fn truncated_and_byte_flipped_blender_skinned_file_never_panics() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/fbx/skinned_arm.fbx"
    );
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(decode(&bytes).info.skins.len(), 1);
    // Every sixteenth byte keeps the debug run near ten seconds. Blender
    // compresses the arrays, so the same records are flipped again
    // uncompressed, where flips land in indexes, weights and matrices.
    damaged_inputs_never_panic(&bytes, 16, &[0xff]);
    let mut uncompressed = write_fbx(&container::parse(&bytes).unwrap().nodes, 7400, false);
    assert_eq!(decode(&uncompressed).info.skins.len(), 1);
    // The skin and cluster records sit between the first Deformer and the
    // material that follows them.
    let find = |what: &[u8]| {
        uncompressed
            .windows(what.len())
            .position(|w| w == what)
            .unwrap()
    };
    let (start, end) = (find(b"\0\x01Deformer"), find(b"Skin Paint\0"));
    assert!(start < end);
    for index in (start..end).step_by(5) {
        uncompressed[index] ^= 0xff;
        decode_any(&uncompressed);
        uncompressed[index] ^= 0xff;
    }
}
