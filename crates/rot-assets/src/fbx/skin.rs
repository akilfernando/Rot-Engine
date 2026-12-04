//! FBX skins: a `Skin` deformer on a geometry owns `Cluster` sub-deformers,
//! one per bone, each with control-point indices, weights and two matrices.
//!
//! What the matrices mean was worked out from Blender's files and checked
//! against its GLB twins: `TransformLink` is the bone's file-space world
//! matrix at bind time and `Transform` takes the mesh's own space into the
//! bone's (bone-bind inverse times mesh world). Files that store the mesh's
//! world matrix in `Transform` instead are told apart by which reading puts
//! the bind pose back onto the mesh's placement; a file that fits neither
//! fails by name.
use super::super::{error, AssetError, MAX_SKIN_JOINTS};
use super::container::{Node, Property};
use super::scene::quoted;
use glam::DMat4;

/// Influences kept per vertex, as glTF's `JOINTS_0` and `WEIGHTS_0` hold.
pub(super) const MAX_INFLUENCES: usize = 4;

/// Per-control-point joints and weights, renormalised. A control point
/// with no influence has all-zero weights.
pub(super) struct Influences {
    pub joints: Vec<[u16; MAX_INFLUENCES]>,
    pub weights: Vec<[f32; MAX_INFLUENCES]>,
    /// Some control point had more influences than were kept.
    pub dropped: bool,
}

/// One bone of a skin.
pub(super) struct Cluster {
    pub bone: i64,
    /// File space: the mesh's own space to the bone's at bind time.
    pub geometry_to_bone: DMat4,
}

pub(super) struct Skin {
    pub name: String,
    pub clusters: Vec<Cluster>,
    pub influences: Influences,
    /// The deformer asks for a method other than linear blending.
    pub non_linear: Option<String>,
}

/// A cluster as written in the file, before its matrices are interpreted.
pub(super) struct RawCluster<'a> {
    pub node: &'a Node,
    pub name: String,
    /// The bone model this cluster links, if any.
    pub bone: Option<i64>,
}

fn matrix(cluster: &Node, field: &str, mesh: &str, name: &str) -> Result<DMat4, AssetError> {
    let named = |what: &str| {
        error(format!(
            "FBX skin on {}: cluster {} {what}",
            quoted(mesh),
            quoted(name)
        ))
    };
    let values: Vec<f64> = match cluster.child(field).and_then(|c| c.property(0)) {
        Some(Property::F64s(v)) => v.clone(),
        Some(Property::F32s(v)) => v.iter().map(|&x| f64::from(x)).collect(),
        _ => return Err(named(&format!("has no {field} matrix"))),
    };
    let array: [f64; 16] = values
        .try_into()
        .map_err(|_| named(&format!("{field} is not a 4x4 matrix")))?;
    if !array.iter().all(|v| v.is_finite()) {
        return Err(named(&format!("{field} matrix is not finite")));
    }
    let matrix = DMat4::from_cols_array(&array);
    if matrix.row(3) != glam::DVec4::W {
        return Err(named(&format!("{field} matrix is projective")));
    }
    Ok(matrix)
}

/// Whether two affine matrices agree within a tolerance scaled to their size.
fn agree(a: &DMat4, b: &DMat4) -> bool {
    let size = a
        .to_cols_array()
        .iter()
        .chain(b.to_cols_array().iter())
        .fold(1.0_f64, |m, v| m.max(v.abs()));
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .all(|(x, y)| (x - y).abs() <= 1e-4 * size)
}

/// Read one skin deformer. `mesh_world` is the mesh model's file-space
/// world matrix, which the bind pose must reproduce.
pub(super) fn read(
    deformer: &Node,
    clusters: &[RawCluster<'_>],
    vertex_count: usize,
    mesh: &str,
    mesh_world: &DMat4,
) -> Result<Skin, AssetError> {
    let named = |what: String| error(format!("FBX skin on {}: {what}", quoted(mesh)));
    if clusters.len() > MAX_SKIN_JOINTS {
        return Err(named(format!(
            "it has {} bones; the limit is {MAX_SKIN_JOINTS}",
            clusters.len()
        )));
    }
    let non_linear = deformer
        .child("SkinningType")
        .and_then(|c| c.property(0))
        .and_then(Property::as_bytes)
        .map(|kind| String::from_utf8_lossy(kind).into_owned())
        .filter(|kind| !matches!(kind.as_str(), "Linear" | "Rigid"));
    let mut entries: Vec<(u32, u16, f64)> = Vec::new();
    let mut read_clusters = Vec::with_capacity(clusters.len());
    for (joint, raw) in clusters.iter().enumerate() {
        let cluster_named = |what: &str| named(format!("cluster {} {what}", quoted(&raw.name)));
        let bone = raw.bone.ok_or_else(|| cluster_named("links no bone"))?;
        if read_clusters.iter().any(|c: &Cluster| c.bone == bone) {
            return Err(cluster_named("links a bone another cluster links"));
        }
        let mode = raw
            .node
            .child("Mode")
            .and_then(|c| c.property(0))
            .and_then(Property::as_bytes);
        if !matches!(mode, None | Some(b"Normalize" | b"TotalOne")) {
            return Err(cluster_named(&format!(
                "uses link mode {}, which Rot cannot hold",
                quoted(&String::from_utf8_lossy(mode.unwrap_or_default()))
            )));
        }
        let indexes: &[i32] = match raw.node.child("Indexes").and_then(|c| c.property(0)) {
            Some(Property::I32s(v)) => v,
            None => &[],
            Some(_) => return Err(cluster_named("has an Indexes record of the wrong type")),
        };
        let weights: Vec<f64> = match raw.node.child("Weights").and_then(|c| c.property(0)) {
            Some(Property::F64s(v)) => v.clone(),
            Some(Property::F32s(v)) => v.iter().map(|&x| f64::from(x)).collect(),
            None => Vec::new(),
            Some(_) => return Err(cluster_named("has a Weights record of the wrong type")),
        };
        if indexes.len() != weights.len() {
            return Err(cluster_named(
                "has different numbers of indexes and weights",
            ));
        }
        let joint = u16::try_from(joint).map_err(|_| cluster_named("is past the joint limit"))?;
        for (&index, &weight) in indexes.iter().zip(&weights) {
            let vertex = u32::try_from(index)
                .ok()
                .filter(|&v| (v as usize) < vertex_count)
                .ok_or_else(|| {
                    cluster_named(&format!("refers to vertex {index}, outside the mesh"))
                })?;
            if !weight.is_finite() {
                return Err(cluster_named("has a non-finite weight"));
            }
            if weight < 0. {
                return Err(cluster_named("has a negative weight"));
            }
            if weight > 0. {
                entries.push((vertex, joint, weight));
            }
        }
        let transform = matrix(raw.node, "Transform", mesh, &raw.name)?;
        let link = matrix(raw.node, "TransformLink", mesh, &raw.name)?;
        if link.determinant().abs() < 1e-12 {
            return Err(cluster_named("has a singular TransformLink matrix"));
        }
        let geometry_to_bone = if agree(&(link * transform), mesh_world) {
            transform
        } else if agree(&transform, mesh_world) {
            link.inverse() * transform
        } else {
            return Err(cluster_named(
                "bind matrices do not fit the mesh's placement; re-export in the bind pose",
            ));
        };
        if !geometry_to_bone.is_finite() {
            return Err(cluster_named("has a non-finite bind matrix"));
        }
        read_clusters.push(Cluster {
            bone,
            geometry_to_bone,
        });
    }
    Ok(Skin {
        name: super::scene::object_name(deformer),
        clusters: read_clusters,
        influences: influences(entries, vertex_count),
        non_linear,
    })
}

/// Keep the largest four influences per control point and renormalise.
fn influences(mut entries: Vec<(u32, u16, f64)>, vertex_count: usize) -> Influences {
    // By vertex, then joint, so repeats of one joint sit together.
    entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = Influences {
        joints: vec![[0; MAX_INFLUENCES]; vertex_count],
        weights: vec![[0.; MAX_INFLUENCES]; vertex_count],
        dropped: false,
    };
    let mut list: Vec<(u16, f64)> = Vec::new();
    let mut start = 0;
    while start < entries.len() {
        let vertex = entries[start].0;
        let end = entries[start..]
            .iter()
            .position(|e| e.0 != vertex)
            .map_or(entries.len(), |n| start + n);
        list.clear();
        for &(_, joint, weight) in &entries[start..end] {
            match list.last_mut() {
                Some(last) if last.0 == joint => last.1 += weight,
                _ => list.push((joint, weight)),
            }
        }
        // Largest first; equal weights keep the lower joint first.
        list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        if list.len() > MAX_INFLUENCES {
            out.dropped = true;
            list.truncate(MAX_INFLUENCES);
        }
        let total: f64 = list.iter().map(|e| e.1).sum();
        if total.is_finite() && total > 0. {
            let v = vertex as usize;
            for (slot, &(joint, weight)) in list.iter().enumerate() {
                out.joints[v][slot] = joint;
                out.weights[v][slot] = (weight / total) as f32;
            }
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifth_influence_drops_the_smallest_and_renormalises() {
        let entries = vec![
            (0, 0, 0.1),
            (0, 1, 0.4),
            (0, 2, 0.2),
            (0, 3, 0.05),
            (0, 4, 0.25),
            (1, 2, 0.5),
            (1, 2, 0.5),
        ];
        let out = influences(entries, 3);
        assert!(out.dropped);
        assert_eq!(out.joints[0], [1, 4, 2, 0]);
        let total = 0.4 + 0.25 + 0.2 + 0.1;
        for (got, want) in out.weights[0].iter().zip([0.4, 0.25, 0.2, 0.1]) {
            assert!((f64::from(*got) - want / total).abs() < 1e-6);
        }
        // Repeats of one joint add up.
        assert_eq!(out.joints[1], [2, 0, 0, 0]);
        assert_eq!(out.weights[1], [1., 0., 0., 0.]);
        assert_eq!(out.weights[2], [0.; 4]);
    }
}
