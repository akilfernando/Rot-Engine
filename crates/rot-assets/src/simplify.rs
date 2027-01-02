//! Quadric edge collapse for generated levels of detail.
//!
//! Every collapse moves one corner onto a vertex that already exists, so the
//! output holds only source vertices with their source attributes. Topology
//! is welded by position bits; vertices with identical attributes are one
//! vertex. Open-border vertices, the vertices on the bounding box and
//! vertices on non-manifold edges never move. A UV, normal or colour seam
//! collapses only along itself. A collapse that turns a face over is
//! refused. Costs are ordered with index tie-breaks, so a mesh simplifies to
//! the same bytes on every run.

use crate::Mesh;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

/// How many times this thread ran the simplifier. Tests use it to prove a
/// reopened project read its levels from the cook cache.
#[cfg(test)]
pub(crate) fn calls() -> usize {
    CALLS.with(Cell::get)
}

type Quadric = [f64; 10];
/// Cost bits, moved group, target group and both groups' stamps at push.
type Entry = Reverse<(u64, u32, u32, u32, u32)>;

fn plane_quadric(n: [f64; 3], d: f64, weight: f64) -> Quadric {
    let [a, b, c] = n;
    [
        a * a * weight,
        a * b * weight,
        a * c * weight,
        a * d * weight,
        b * b * weight,
        b * c * weight,
        b * d * weight,
        c * c * weight,
        c * d * weight,
        d * d * weight,
    ]
}

fn quadric_error(q: &Quadric, [x, y, z]: [f64; 3]) -> f64 {
    q[0] * x * x
        + 2.0 * q[1] * x * y
        + 2.0 * q[2] * x * z
        + 2.0 * q[3] * x
        + q[4] * y * y
        + 2.0 * q[5] * y * z
        + 2.0 * q[6] * y
        + q[7] * z * z
        + 2.0 * q[8] * z
        + q[9]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn face_normal(p: [[f64; 3]; 3]) -> [f64; 3] {
    cross(sub(p[1], p[0]), sub(p[2], p[0]))
}

fn bits(value: f32) -> u32 {
    // +0 and -0 are the same place.
    if value == 0.0 {
        0
    } else {
        value.to_bits()
    }
}

fn attribute_key(mesh: &Mesh, moves: &[Vec<u32>], index: usize) -> Vec<u32> {
    let vertex = &mesh.vertices[index];
    let mut key: Vec<u32> = vertex
        .position
        .iter()
        .chain(&vertex.normal)
        .map(|&value| bits(value))
        .collect();
    if let Some(uvs) = &mesh.texcoords {
        key.extend(uvs[index].iter().map(|value| value.to_bits()));
    }
    if let Some(tangents) = &mesh.tangents {
        key.extend(tangents[index].iter().map(|value| value.to_bits()));
    }
    if let Some(colors) = &mesh.colors {
        key.extend(colors[index].iter().map(|&value| u32::from(value)));
    }
    if let Some(joints) = &mesh.skin_joints {
        key.extend(joints[index].iter().map(|&value| u32::from(value)));
    }
    if let Some(weights) = &mesh.skin_weights {
        key.extend(weights[index].iter().map(|value| value.to_bits()));
    }
    // Last, so its varying length cannot pass for another attribute.
    if let Some(moves) = moves.get(index) {
        key.extend(moves);
    }
    key
}

/// Remove triangles until at most `target_triangles` remain or no allowed
/// collapse is left. Returns a mesh made only of source vertices.
pub fn simplify(mesh: &Mesh, target_triangles: usize) -> Mesh {
    CALLS.with(|calls| calls.set(calls.get() + 1));
    let vertex_count = mesh.vertices.len();

    // One index per distinct attribute set, the lowest source index.
    let mut canonical = vec![0u32; vertex_count];
    let mut by_attributes = HashMap::with_capacity(vertex_count);
    let moves = crate::shapes::move_keys(mesh);
    for (index, slot) in canonical.iter_mut().enumerate() {
        *slot = *by_attributes
            .entry(attribute_key(mesh, &moves, index))
            .or_insert(index as u32);
    }
    drop(by_attributes);

    // Position groups in first-use order.
    let mut group_of = vec![u32::MAX; vertex_count];
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut by_position = HashMap::new();
    for index in 0..vertex_count {
        if canonical[index] as usize != index {
            continue;
        }
        let p = mesh.vertices[index].position;
        let group = *by_position
            .entry([bits(p[0]), bits(p[1]), bits(p[2])])
            .or_insert_with(|| {
                positions.push(p.map(f64::from));
                (positions.len() - 1) as u32
            });
        group_of[index] = group;
    }
    drop(by_position);
    let groups = positions.len();

    let mut triangles: Vec<[u32; 3]> = Vec::with_capacity(mesh.indices.len() / 3);
    for corners in mesh.indices.as_chunks::<3>().0 {
        let tri = [0, 1, 2].map(|i| canonical[corners[i] as usize]);
        let g = tri.map(|v| group_of[v as usize]);
        if g[0] != g[1] && g[1] != g[2] && g[0] != g[2] {
            triangles.push(tri);
        }
    }
    let group = |vertex: u32| group_of[vertex as usize];

    let mut incident: Vec<Vec<u32>> = vec![Vec::new(); groups];
    let mut quadrics: Vec<Quadric> = vec![[0.0; 10]; groups];
    let mut edges: Vec<(u32, u32)> = Vec::with_capacity(triangles.len() * 3);
    for (t, tri) in triangles.iter().enumerate() {
        let g = tri.map(group);
        for i in 0..3 {
            incident[g[i] as usize].push(t as u32);
            let (a, b) = (g[i], g[(i + 1) % 3]);
            edges.push((a.min(b), a.max(b)));
        }
        let p = g.map(|g| positions[g as usize]);
        let n = face_normal(p);
        let length = dot(n, n).sqrt();
        if length > 0.0 {
            let unit = n.map(|c| c / length);
            let q = plane_quadric(unit, -dot(unit, p[0]), length * 0.5);
            for &g in &g {
                for (total, add) in quadrics[g as usize].iter_mut().zip(q) {
                    *total += add;
                }
            }
        }
    }
    edges.sort_unstable();

    // Lock open borders, non-manifold edges and the bounding box.
    let mut locked = vec![false; groups];
    let mut run = 0;
    while run < edges.len() {
        let mut end = run + 1;
        while end < edges.len() && edges[end] == edges[run] {
            end += 1;
        }
        if end - run != 2 {
            locked[edges[run].0 as usize] = true;
            locked[edges[run].1 as usize] = true;
        }
        run = end;
    }
    edges.dedup();
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for p in &positions {
        for axis in 0..3 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    for (p, lock) in positions.iter().zip(&mut locked) {
        if (0..3).any(|axis| p[axis] == low[axis] || p[axis] == high[axis]) {
            *lock = true;
        }
    }

    let mut alive = vec![true; triangles.len()];
    let mut live = triangles.len();
    let mut stamps = vec![0u32; groups];
    let mut heap = BinaryHeap::new();
    let cost = |quadrics: &[Quadric], u: u32, v: u32| -> u64 {
        let q: Quadric = std::array::from_fn(|i| quadrics[u as usize][i] + quadrics[v as usize][i]);
        let error = quadric_error(&q, positions[v as usize]);
        if error.is_finite() {
            error.max(0.0).to_bits()
        } else {
            u64::MAX
        }
    };
    let push =
        |heap: &mut BinaryHeap<Entry>, quadrics: &[Quadric], stamps: &[u32], u: u32, v: u32| {
            if !locked[u as usize] {
                let key = cost(quadrics, u, v);
                heap.push(Reverse((key, u, v, stamps[u as usize], stamps[v as usize])));
            }
        };
    for &(a, b) in &edges {
        push(&mut heap, &quadrics, &stamps, a, b);
        push(&mut heap, &quadrics, &stamps, b, a);
    }

    let mut shared = Vec::new();
    let mut others = Vec::new();
    let mut mapping: Vec<(u32, u32)> = Vec::new();
    let mut around_u = Vec::new();
    let mut around_v = Vec::new();
    while live > target_triangles {
        let Some(Reverse((_, u, v, stamp_u, stamp_v))) = heap.pop() else {
            break;
        };
        if stamps[u as usize] != stamp_u || stamps[v as usize] != stamp_v {
            continue;
        }
        shared.clear();
        others.clear();
        for &t in &incident[u as usize] {
            if !alive[t as usize] {
                continue;
            }
            if triangles[t as usize].iter().any(|&c| group(c) == v) {
                shared.push(t);
            } else {
                others.push(t);
            }
        }
        if shared.is_empty() {
            continue;
        }

        // Link condition: the only common neighbours are the shared faces' tips.
        around_u.clear();
        around_v.clear();
        for (list, centre) in [(&mut around_u, u), (&mut around_v, v)] {
            for &t in &incident[centre as usize] {
                if alive[t as usize] {
                    list.extend(
                        triangles[t as usize]
                            .iter()
                            .map(|&c| group(c))
                            .filter(|&g| g != u && g != v),
                    );
                }
            }
            list.sort_unstable();
            list.dedup();
        }
        let common = around_u
            .iter()
            .filter(|g| around_v.binary_search(g).is_ok())
            .count();
        if common != shared.len() {
            continue;
        }

        // Each attribute variant of u must land on one variant of v.
        mapping.clear();
        let mut allowed = true;
        for &t in &shared {
            let tri = triangles[t as usize];
            let from = *tri.iter().find(|&&c| group(c) == u).expect("corner u");
            let to = *tri.iter().find(|&&c| group(c) == v).expect("corner v");
            match mapping.iter().find(|(a, _)| *a == from) {
                Some(&(_, existing)) if existing != to => allowed = false,
                Some(_) => {}
                None => mapping.push((from, to)),
            }
        }
        let target = positions[v as usize];
        for &t in &others {
            if !allowed {
                break;
            }
            let tri = triangles[t as usize];
            for &corner in &tri {
                if group(corner) == u && !mapping.iter().any(|(a, _)| *a == corner) {
                    allowed = false;
                }
            }
            let before = tri.map(|c| positions[group(c) as usize]);
            let after = tri.map(|c| {
                if group(c) == u {
                    target
                } else {
                    positions[group(c) as usize]
                }
            });
            let (old, new) = (face_normal(before), face_normal(after));
            if dot(old, new) <= 0.2 * dot(old, old).sqrt() * dot(new, new).sqrt() {
                allowed = false;
            }
        }
        if !allowed {
            continue;
        }

        for &t in &shared {
            alive[t as usize] = false;
            live -= 1;
        }
        for &t in &others {
            for corner in &mut triangles[t as usize] {
                if group(*corner) == u {
                    *corner = mapping
                        .iter()
                        .find(|(a, _)| a == corner)
                        .expect("mapped corner")
                        .1;
                }
            }
            incident[v as usize].push(t);
        }
        incident[u as usize].clear();
        let merged = quadrics[u as usize];
        for (total, add) in quadrics[v as usize].iter_mut().zip(merged) {
            *total += add;
        }
        stamps[u as usize] += 1;
        stamps[v as usize] += 1;
        let mut list = std::mem::take(&mut incident[v as usize]);
        list.retain(|&t| alive[t as usize]);
        around_v.clear();
        for &t in &list {
            around_v.extend(
                triangles[t as usize]
                    .iter()
                    .map(|&c| group(c))
                    .filter(|&g| g != v),
            );
        }
        incident[v as usize] = list;
        around_v.sort_unstable();
        around_v.dedup();
        for &w in &around_v {
            push(&mut heap, &quadrics, &stamps, w, v);
            push(&mut heap, &quadrics, &stamps, v, w);
        }
    }

    // Keep the source order of the remaining triangles and vertices.
    let mut used = vec![false; vertex_count];
    for (tri, _) in triangles.iter().zip(&alive).filter(|(_, alive)| **alive) {
        for &corner in tri {
            used[corner as usize] = true;
        }
    }
    let mut remap = vec![u32::MAX; vertex_count];
    let mut kept = Vec::new();
    for (index, _) in used.iter().enumerate().filter(|(_, used)| **used) {
        remap[index] = kept.len() as u32;
        kept.push(index);
    }
    Mesh {
        vertices: kept.iter().map(|&i| mesh.vertices[i].clone()).collect(),
        indices: triangles
            .iter()
            .zip(&alive)
            .filter(|(_, alive)| **alive)
            .flat_map(|(tri, _)| tri.map(|c| remap[c as usize]))
            .collect(),
        texcoords: pick(&mesh.texcoords, &kept),
        tangents: pick(&mesh.tangents, &kept),
        skin_joints: pick(&mesh.skin_joints, &kept),
        skin_weights: pick(&mesh.skin_weights, &kept),
        colors: pick(&mesh.colors, &kept),
        shapes: crate::shapes::pick(&mesh.shapes, &kept),
        terrain: false,
    }
}

fn pick<T: Copy>(values: &Option<Vec<T>>, kept: &[usize]) -> Option<Vec<T>> {
    values
        .as_ref()
        .map(|values| kept.iter().map(|&i| values[i]).collect())
}

/// The number of triangles in a mesh.
pub fn triangle_count(mesh: &Mesh) -> usize {
    mesh.indices.len() / 3
}
