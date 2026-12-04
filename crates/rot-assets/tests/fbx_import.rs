//! Blender exports each fixture scene as FBX and as GLB. Imported through
//! the project's automatic import, both must give the same model.
use glam::{DMat3, DMat4, DQuat, DVec3, EulerRot};
use rot_assets::{AssetStore, ModelInfo};
use std::{collections::BTreeMap, fs, path::PathBuf};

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

// ------------------------------------------------------------- skinning

/// Local matrix of a node, with an optional extra rotation after its own.
fn local_matrix(info: &ModelInfo, path: &str, turn: Option<(&str, DQuat)>) -> DMat4 {
    let node = &info.nodes[path];
    let [x, y, z] = node.rotation.map(f64::from);
    let mut rotation = DQuat::from_euler(EulerRot::ZYX, z, y, x);
    if let Some((name, extra)) = turn {
        if node.name == name {
            rotation *= extra;
        }
    }
    DMat4::from_scale_rotation_translation(
        DVec3::from_array(node.scale.map(f64::from)),
        rotation,
        DVec3::from_array(node.translation.map(f64::from)),
    )
}

fn world_matrix(info: &ModelInfo, path: &str, turn: Option<(&str, DQuat)>) -> DMat4 {
    let local = local_matrix(info, path, turn);
    match &info.nodes[path].parent {
        None => local,
        Some(parent) => world_matrix(info, parent, turn) * local,
    }
}

struct SkinnedVertex {
    position: DVec3,
    normal: DVec3,
    /// Weight by joint name.
    weights: BTreeMap<String, f64>,
}

/// The skin's joints by name: path, parent name, inverse bind matrix.
fn joints(info: &ModelInfo) -> BTreeMap<String, (String, Option<String>, DMat4)> {
    assert_eq!(info.skins.len(), 1, "{}", info.source);
    let skin = &info.skins[0];
    skin.joints
        .iter()
        .zip(&skin.inverse_bind_matrices)
        .map(|(path, matrix)| {
            let node = &info.nodes[path];
            let parent = node.parent.as_ref().map(|p| info.nodes[p].name.clone());
            let matrix = DMat4::from_cols_array(&matrix.map(f64::from));
            (node.name.clone(), (path.clone(), parent, matrix))
        })
        .collect()
}

fn largest(matrix: DMat4) -> f64 {
    matrix
        .to_cols_array()
        .iter()
        .fold(0.0_f64, |m, d| m.max(d.abs()))
}

/// The path of the one skinned mesh node.
fn skinned_path(info: &ModelInfo) -> String {
    let paths: Vec<_> = info
        .nodes
        .iter()
        .filter(|(_, n)| n.skin.is_some())
        .map(|(p, _)| p.clone())
        .collect();
    assert_eq!(paths.len(), 1, "{}", info.source);
    paths[0].clone()
}

/// The space a skin's vertices are in at bind time: each joint's world
/// matrix times its inverse bind matrix, which must agree across joints.
fn vertex_space(info: &ModelInfo) -> DMat4 {
    let skin = &info.skins[0];
    let spaces: Vec<DMat4> = skin
        .joints
        .iter()
        .zip(&skin.inverse_bind_matrices)
        .map(|(path, ibm)| {
            world_matrix(info, path, None) * DMat4::from_cols_array(&ibm.map(f64::from))
        })
        .collect();
    for space in &spaces {
        assert!(
            largest(*space - spaces[0]) < TOLERANCE,
            "{}: joints disagree",
            info.source
        );
    }
    spaces[0]
}

/// CPU-skinned vertices of the one skinned mesh, in model space.
fn skinned(
    store: &AssetStore,
    info: &ModelInfo,
    turn: Option<(&str, DQuat)>,
) -> Vec<SkinnedVertex> {
    let skin = &info.skins[0];
    let palette: Vec<DMat4> = skin
        .joints
        .iter()
        .zip(&skin.inverse_bind_matrices)
        .map(|(path, ibm)| {
            world_matrix(info, path, turn) * DMat4::from_cols_array(&ibm.map(f64::from))
        })
        .collect();
    let names: Vec<&str> = skin
        .joints
        .iter()
        .map(|p| info.nodes[p].name.as_str())
        .collect();
    let node = &info.nodes[&skinned_path(info)];
    let mesh = store.mesh_snapshots()[node.mesh_id.as_ref().unwrap()].clone();
    let (joints, weights) = (
        mesh.skin_joints.as_ref().unwrap(),
        mesh.skin_weights.as_ref().unwrap(),
    );
    mesh.vertices
        .iter()
        .zip(joints.iter().zip(weights))
        .map(|(vertex, (j, w))| {
            let mut matrix = DMat4::ZERO;
            let mut by_name = BTreeMap::new();
            for (&joint, &weight) in j.iter().zip(w) {
                if weight > 0.0 {
                    matrix += palette[usize::from(joint)] * f64::from(weight);
                    *by_name
                        .entry(names[usize::from(joint)].to_owned())
                        .or_insert(0.0) += f64::from(weight);
                }
            }
            let normal = DMat3::from_mat4(matrix).inverse().transpose()
                * DVec3::from_array(vertex.normal.map(f64::from));
            SkinnedVertex {
                position: matrix
                    .transform_point3(DVec3::from_array(vertex.position.map(f64::from))),
                normal: normal.normalize(),
                weights: by_name,
            }
        })
        .collect()
}

/// For each vertex of `a`, the vertex of `b` at the same position with the
/// same normal. Returns the largest position and weight differences.
fn match_vertices(a: &[SkinnedVertex], b: &[SkinnedVertex]) -> (Vec<usize>, f64) {
    let mut largest = 0.0_f64;
    let pairs = a
        .iter()
        .map(|vertex| {
            let (index, distance) = b
                .iter()
                .enumerate()
                .filter(|(_, other)| other.normal.dot(vertex.normal) > 0.999)
                .map(|(i, other)| (i, (other.position - vertex.position).abs().max_element()))
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .expect("no vertex with the same normal");
            largest = largest.max(distance);
            index
        })
        .collect();
    (pairs, largest)
}

#[test]
fn blender_skinned_fbx_fixtures_match_their_glb_twin() {
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("Assets");
    fs::create_dir(&assets).unwrap();
    let names = [
        "skinned_arm.fbx",
        "skinned_arm_z_up_cm.fbx",
        "skinned_arm.glb",
    ];
    for name in names {
        fs::copy(fixture(name), assets.join(name)).unwrap();
    }
    let (store, diagnostics) = AssetStore::open_project(root.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let twin = model(&store, "Assets/skinned_arm.glb");
    let twin_joints = joints(twin);
    assert_eq!(
        twin_joints.keys().collect::<Vec<_>>(),
        ["Fore", "Hand", "Upper"]
    );
    let turn = Some(("Fore", DQuat::from_rotation_z(std::f64::consts::FRAC_PI_4)));
    let twin_rest = skinned(&store, twin, None);
    let twin_bent = skinned(&store, twin, turn);
    for fbx in ["skinned_arm.fbx", "skinned_arm_z_up_cm.fbx"] {
        let info = model(&store, &format!("Assets/{fbx}"));
        assert!(info.warnings.is_empty(), "{fbx}: {:?}", info.warnings);
        let own = joints(info);
        assert_eq!(own.len(), twin_joints.len(), "{fbx}");
        // Inverse bind matrices take the mesh's vertex space into each
        // joint's. Rot keeps an FBX skin's vertices in its mesh node's
        // space, as Unity's bind poses do; Blender's glTF writes them in
        // model space. So the FBX matrices are moved into the twin's
        // vertex space before they are compared.
        let into_twin_space =
            world_matrix(info, &skinned_path(info), None).inverse() * vertex_space(twin);
        let (mut joint_world, mut bind) = (0.0_f64, 0.0_f64);
        for (name, (path, parent, matrix)) in &own {
            let (twin_path, twin_parent, twin_matrix) = &twin_joints[name];
            assert_eq!(parent, twin_parent, "{fbx} {name} parent");
            joint_world = joint_world.max(largest(
                world_matrix(info, path, None) - world_matrix(twin, twin_path, None),
            ));
            bind = bind.max(largest(*matrix * into_twin_space - *twin_matrix));
        }
        assert!(
            joint_world < TOLERANCE,
            "{fbx}: joint world matrices off by {joint_world}"
        );
        assert!(
            bind < TOLERANCE,
            "{fbx}: inverse bind matrices off by {bind}"
        );

        let rest = skinned(&store, info, None);
        // Blender's two exporters split normals differently, so vertex
        // counts differ; every vertex of each must have a match in the other.
        let (pairs, rest_position) = match_vertices(&rest, &twin_rest);
        let (_, coverage) = match_vertices(&twin_rest, &rest);
        let rest_position = rest_position.max(coverage);
        assert!(
            rest_position < TOLERANCE,
            "{fbx}: bind pose off by {rest_position}"
        );
        let mut weight = 0.0_f64;
        for (vertex, &other) in rest.iter().zip(&pairs) {
            let other = &twin_rest[other].weights;
            let keys: std::collections::BTreeSet<_> =
                vertex.weights.keys().chain(other.keys()).collect();
            for key in keys {
                let a = vertex.weights.get(key).copied().unwrap_or(0.0);
                let b = other.get(key).copied().unwrap_or(0.0);
                weight = weight.max((a - b).abs());
            }
        }
        assert!(weight < TOLERANCE, "{fbx}: weights off by {weight}");
        // Some vertices blend two or three bones.
        assert!(
            rest.iter().any(|v| v.weights.len() >= 2),
            "{fbx}: no blending"
        );

        let bent = skinned(&store, info, turn);
        let mut bent_position = 0.0_f64;
        let mut moved = 0.0_f64;
        for ((vertex, &other), before) in bent.iter().zip(&pairs).zip(&rest) {
            bent_position = bent_position.max(
                (vertex.position - twin_bent[other].position)
                    .abs()
                    .max_element(),
            );
            moved = moved.max((vertex.position - before.position).length());
        }
        assert!(
            bent_position < TOLERANCE,
            "{fbx}: bent pose off by {bent_position}"
        );
        assert!(moved > 0.3, "{fbx}: turning Fore moved nothing ({moved})");
        println!(
            "{fbx}: joints {joint_world:e}, inverse bind {bind:e}, bind pose {rest_position:e}, \
             weights {weight:e}, bent {bent_position:e}"
        );
    }
}

// ------------------------------------------------------------ animation

/// A delivered `rot-clip` payload, sampled the way the GLB importer and the
/// Animator sample it: linear keys (slerp for rotations) or steps, holding
/// the first and last keys outside them.
#[derive(serde::Deserialize)]
struct ClipPayload {
    duration: f32,
    tracks: Vec<ClipTrack>,
}

#[derive(serde::Deserialize)]
struct ClipTrack {
    node: String,
    property: String,
    interpolation: String,
    times: Vec<f32>,
    values: Vec<Vec<f32>>,
}

impl ClipTrack {
    fn sample(&self, time: f32) -> Vec<f64> {
        let value = |i: usize| self.values[i].iter().map(|n| f64::from(*n)).collect();
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            return value(0);
        }
        if time >= self.times[last] {
            return value(last);
        }
        let next = self.times.partition_point(|key| *key <= time);
        let (a, b): (Vec<f64>, Vec<f64>) = (value(next - 1), value(next));
        if self.interpolation == "step" {
            return a;
        }
        let f = f64::from(time - self.times[next - 1])
            / f64::from(self.times[next] - self.times[next - 1]);
        if self.property == "rotation" {
            let (a, b) = (DQuat::from_slice(&a), DQuat::from_slice(&b));
            a.slerp(b, f).normalize().to_array().to_vec()
        } else {
            a.iter().zip(&b).map(|(a, b)| a + (b - a) * f).collect()
        }
    }
}

fn clip_payload(store: &AssetStore, info: &ModelInfo, name: &str) -> ClipPayload {
    let id = &info.clips[name].id;
    serde_json::from_slice(store.clip(id).unwrap()).unwrap()
}

type Pose = BTreeMap<String, (DVec3, DQuat, DVec3)>;

/// Every node's local translation, rotation and scale at a clip time.
fn pose_at(info: &ModelInfo, clip: &ClipPayload, time: f32) -> Pose {
    let mut pose: Pose = info
        .nodes
        .iter()
        .map(|(path, node)| {
            let [x, y, z] = node.rotation.map(f64::from);
            let local = (
                DVec3::from_array(node.translation.map(f64::from)),
                DQuat::from_euler(EulerRot::ZYX, z, y, x),
                DVec3::from_array(node.scale.map(f64::from)),
            );
            (path.clone(), local)
        })
        .collect();
    for track in &clip.tracks {
        let value = track.sample(time);
        let local = pose.get_mut(&track.node).unwrap();
        match track.property.as_str() {
            "translation" => local.0 = DVec3::from_slice(&value),
            "rotation" => local.1 = DQuat::from_slice(&value),
            "scale" => local.2 = DVec3::from_slice(&value),
            other => panic!("{other}"),
        }
    }
    pose
}

fn posed_world(info: &ModelInfo, pose: &Pose, path: &str) -> DMat4 {
    let (t, r, s) = pose[path];
    let local = DMat4::from_scale_rotation_translation(s, r, t);
    match &info.nodes[path].parent {
        None => local,
        Some(parent) => posed_world(info, pose, parent) * local,
    }
}

/// CPU-skinned positions of the one skinned mesh, in model space.
fn skinned_posed(store: &AssetStore, info: &ModelInfo, pose: &Pose) -> Vec<DVec3> {
    let skin = &info.skins[0];
    let palette: Vec<DMat4> = skin
        .joints
        .iter()
        .zip(&skin.inverse_bind_matrices)
        .map(|(path, ibm)| {
            posed_world(info, pose, path) * DMat4::from_cols_array(&ibm.map(f64::from))
        })
        .collect();
    let node = &info.nodes[&skinned_path(info)];
    let mesh = store.mesh_snapshots()[node.mesh_id.as_ref().unwrap()].clone();
    let (joints, weights) = (
        mesh.skin_joints.as_ref().unwrap(),
        mesh.skin_weights.as_ref().unwrap(),
    );
    mesh.vertices
        .iter()
        .zip(joints.iter().zip(weights))
        .map(|(vertex, (j, w))| {
            let mut matrix = DMat4::ZERO;
            for (&joint, &weight) in j.iter().zip(w) {
                matrix += palette[usize::from(joint)] * f64::from(weight);
            }
            matrix.transform_point3(DVec3::from_array(vertex.position.map(f64::from)))
        })
        .collect()
}

/// Angle between two rotations, whatever the quaternions' signs.
fn turn_between(a: DQuat, b: DQuat) -> f64 {
    // atan2 keeps small angles exact where acos of a dot product does not.
    let q = a.normalize().conjugate() * b.normalize();
    2. * q.xyz().length().atan2(q.w.abs())
}

#[test]
fn blender_animated_fbx_fixtures_match_their_glb_twin() {
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("Assets");
    fs::create_dir(&assets).unwrap();
    let names = [
        "animated_arm.fbx",
        "animated_arm_z_up_cm.fbx",
        "animated_arm.glb",
    ];
    for name in names {
        fs::copy(fixture(name), assets.join(name)).unwrap();
    }
    let (store, diagnostics) = AssetStore::open_project(root.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let twin = model(&store, "Assets/animated_arm.glb");
    assert!(twin.warnings.is_empty(), "{:?}", twin.warnings);
    assert_eq!(twin.clips.keys().collect::<Vec<_>>(), ["Bend", "Wave"]);
    let rest_twin = skinned(&store, twin, None);
    for fbx in ["animated_arm.fbx", "animated_arm_z_up_cm.fbx"] {
        let info = model(&store, &format!("Assets/{fbx}"));
        assert!(info.warnings.is_empty(), "{fbx}: {:?}", info.warnings);
        assert_eq!(
            info.clips.keys().collect::<Vec<_>>(),
            twin.clips.keys().collect::<Vec<_>>(),
            "{fbx}"
        );
        // Blender's FBX export keeps the skinned mesh at the root and its
        // glTF export puts it under the rig, so nodes pair up by name.
        let by_name = |info: &ModelInfo| -> BTreeMap<String, String> {
            info.nodes
                .iter()
                .map(|(path, node)| (node.name.clone(), path.clone()))
                .collect()
        };
        let (own_paths, twin_paths) = (by_name(info), by_name(twin));
        assert_eq!(
            own_paths.keys().collect::<Vec<_>>(),
            twin_paths.keys().collect::<Vec<_>>()
        );
        // Vertices of the two exports pair up by bind-pose position.
        let (pairs, _) = match_vertices(&skinned(&store, info, None), &rest_twin);
        let (mut duration, mut translation, mut rotation, mut scale, mut vertex) =
            (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        let mut local_joints = std::collections::BTreeSet::new();
        for (name, twin_clip) in &twin.clips {
            let own = &info.clips[name];
            duration = duration.max(f64::from((own.duration - twin_clip.duration).abs()));
            let (a, b) = (
                clip_payload(&store, info, name),
                clip_payload(&store, twin, name),
            );
            assert_eq!(a.duration, own.duration);
            let mut moved = 0.0_f64;
            let first = skinned_posed(&store, info, &pose_at(info, &a, 0.));
            for step in 0..20 {
                let time = b.duration * step as f32 / 19.;
                let (pose_a, pose_b) = (pose_at(info, &a, time), pose_at(twin, &b, time));
                for (name, path) in &own_paths {
                    let twin_path = &twin_paths[name];
                    if info.nodes[path].mesh_id.is_some() {
                        // The skinned mesh's own node: not a joint, and
                        // placed differently by the two exporters.
                        continue;
                    }
                    // Blender's FBX exporter turns the armature object 90
                    // degrees about X and turns its root bone back; its
                    // glTF exporter does not. So the rig and its root bone
                    // compare in model space, and the other joints also
                    // compare locally.
                    let parent_is_joint = info.nodes[path]
                        .parent
                        .as_ref()
                        .is_some_and(|parent| info.skins[0].joints.contains(parent));
                    let mut pairs = vec![(
                        posed_world(info, &pose_a, path).to_scale_rotation_translation(),
                        posed_world(twin, &pose_b, twin_path).to_scale_rotation_translation(),
                    )];
                    if parent_is_joint {
                        local_joints.insert(name.clone());
                        let ((t, r, s), (tb, rb, sb)) = (pose_a[path], pose_b[twin_path]);
                        pairs.push(((s, r, t), (sb, rb, tb)));
                    }
                    let is_joint = info.skins[0].joints.contains(path);
                    for ((s, r, t), (s2, r2, t2)) in pairs {
                        translation = translation.max((t - t2).abs().max_element());
                        scale = scale.max((s - s2).abs().max_element());
                        // The rig object carries that 90 degree turn.
                        if is_joint {
                            rotation = rotation.max(turn_between(r, r2));
                        }
                    }
                }
                let (va, vb) = (
                    skinned_posed(&store, info, &pose_a),
                    skinned_posed(&store, twin, &pose_b),
                );
                for ((p, &other), start) in va.iter().zip(&pairs).zip(&first) {
                    vertex = vertex.max((*p - vb[other]).abs().max_element());
                    moved = moved.max((*p - *start).length());
                }
            }
            assert!(
                moved > 0.2,
                "{fbx} {name}: the clip moved nothing ({moved})"
            );
        }
        assert_eq!(
            local_joints.into_iter().collect::<Vec<_>>(),
            ["Fore", "Hand"]
        );
        println!(
            "{fbx}: durations {duration:e} s, translation {translation:e}, \
             rotation {rotation:e} rad, scale {scale:e}, skinned vertices {vertex:e}"
        );
        assert!(duration < TOLERANCE, "{fbx}: durations off by {duration}");
        assert!(
            translation < TOLERANCE,
            "{fbx}: translations off by {translation}"
        );
        assert!(rotation < TOLERANCE, "{fbx}: rotations off by {rotation}");
        assert!(scale < TOLERANCE, "{fbx}: scales off by {scale}");
        assert!(
            vertex < TOLERANCE,
            "{fbx}: skinned vertices off by {vertex}"
        );
    }
}
