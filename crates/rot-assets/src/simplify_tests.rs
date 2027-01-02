use crate::simplify::{simplify, triangle_count};
use crate::{encode_packaged_mesh, validate_mesh, Mesh, Vertex};
use std::collections::BTreeSet;

/// A UV sphere. With `seam`, each ring repeats its first vertex at U = 1,
/// so the meridian is a UV seam; without it, the sphere has no UVs and
/// every position is one vertex.
fn sphere(rings: usize, segments: usize, seam: bool) -> Mesh {
    let mut vertices = Vec::new();
    let mut texcoords = Vec::new();
    let columns = if seam { segments + 1 } else { segments };
    let mut push = |position: [f32; 3], uv: [f32; 2]| {
        let length = position.iter().map(|c| c * c).sum::<f32>().sqrt();
        vertices.push(Vertex {
            position,
            normal: position.map(|c| c / length),
        });
        texcoords.push(uv);
        vertices.len() as u32 - 1
    };
    let top = push([0.0, 1.0, 0.0], [0.5, 0.0]);
    let mut ring_start = Vec::new();
    for ring in 1..rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        ring_start.push((1 + (ring - 1) * columns) as u32);
        for column in 0..columns {
            let phi = std::f32::consts::TAU * (column % segments) as f32 / segments as f32;
            push(
                [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ],
                [column as f32 / segments as f32, ring as f32 / rings as f32],
            );
        }
    }
    let bottom = push([0.0, -1.0, 0.0], [0.5, 1.0]);
    let at = |ring: usize, column: usize| {
        ring_start[ring] + if seam { column } else { column % segments } as u32
    };
    let mut indices = Vec::new();
    for column in 0..segments {
        indices.extend([top, at(0, column + 1), at(0, column)]);
        for ring in 0..rings - 2 {
            let (a, b) = (at(ring, column), at(ring, column + 1));
            let (c, d) = (at(ring + 1, column), at(ring + 1, column + 1));
            indices.extend([a, b, d, a, d, c]);
        }
        indices.extend([bottom, at(rings - 2, column), at(rings - 2, column + 1)]);
    }
    Mesh {
        vertices,
        indices,
        texcoords: seam.then_some(texcoords),
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    }
}

/// A gently curved, open grid with UVs and vertex colours.
fn sheet(size: usize) -> Mesh {
    let mut vertices = Vec::new();
    let mut texcoords = Vec::new();
    let mut colors = Vec::new();
    for z in 0..=size {
        for x in 0..=size {
            let (u, v) = (x as f32 / size as f32, z as f32 / size as f32);
            let height = 0.2 * (u * 3.0).sin() * (v * 2.0).cos();
            vertices.push(Vertex {
                position: [u * 4.0 - 2.0, height, v * 4.0 - 2.0],
                normal: [0.0, 1.0, 0.0],
            });
            texcoords.push([u, v]);
            colors.push([(u * 65535.0) as u16, (v * 65535.0) as u16, 0, 65535]);
        }
    }
    let row = size as u32 + 1;
    let mut indices = Vec::new();
    for z in 0..size as u32 {
        for x in 0..size as u32 {
            let a = z * row + x;
            indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    Mesh {
        vertices,
        indices,
        texcoords: Some(texcoords),
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: Some(colors),
        shapes: Vec::new(),
        terrain: false,
    }
}

fn bounds(mesh: &Mesh) -> [[f32; 3]; 2] {
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            low[axis] = low[axis].min(vertex.position[axis]);
            high[axis] = high[axis].max(vertex.position[axis]);
        }
    }
    [low, high]
}

/// Every output corner must be a source vertex: the same position with the
/// same UV, normal and colour.
fn assert_source_corners(source: &Mesh, output: &Mesh) {
    let key = |mesh: &Mesh, i: usize| {
        let v = &mesh.vertices[i];
        let mut key: Vec<u32> = v
            .position
            .iter()
            .chain(&v.normal)
            .map(|c| c.to_bits())
            .collect();
        if let Some(uv) = &mesh.texcoords {
            key.extend(uv[i].map(f32::to_bits));
        }
        if let Some(colors) = &mesh.colors {
            key.extend(colors[i].map(u32::from));
        }
        key
    };
    let known: BTreeSet<_> = (0..source.vertices.len()).map(|i| key(source, i)).collect();
    for &corner in &output.indices {
        assert!(
            known.contains(&key(output, corner as usize)),
            "corner {corner} has attributes that are not in the source at its position"
        );
    }
}

#[test]
fn smooth_closed_mesh_reaches_each_ratio_and_keeps_its_bounds() {
    let source = sphere(32, 48, false);
    let before = triangle_count(&source);
    assert_eq!(before, 48 * 2 * 31);
    for ratio in [0.5, 0.25, 0.125] {
        let target = (before as f32 * ratio) as usize;
        let level = simplify(&source, target);
        let got = triangle_count(&level);
        assert!(
            got.abs_diff(target) * 10 <= target,
            "ratio {ratio}: {got} triangles for a target of {target}"
        );
        validate_mesh(&level).unwrap();
        assert_eq!(bounds(&level), bounds(&source), "ratio {ratio}");
        assert!(level.vertices.len() < source.vertices.len());
    }
}

#[test]
fn seams_borders_and_attributes_survive_and_runs_repeat_byte_for_byte() {
    let open = sheet(24);
    let level = simplify(&open, triangle_count(&open) / 4);
    assert!(triangle_count(&level) < triangle_count(&open) / 2);
    validate_mesh(&level).unwrap();
    assert_eq!(bounds(&level), bounds(&open));
    assert_source_corners(&open, &level);
    let border: BTreeSet<_> = open
        .vertices
        .iter()
        .filter(|v| v.position[0].abs() == 2.0 || v.position[2].abs() == 2.0)
        .map(|v| v.position.map(f32::to_bits))
        .collect();
    let kept: BTreeSet<_> = level
        .vertices
        .iter()
        .map(|v| v.position.map(f32::to_bits))
        .collect();
    assert_eq!(border.len(), 24 * 4);
    assert!(border.is_subset(&kept), "an open-border vertex moved");

    let seamed = sphere(24, 32, true);
    let level = simplify(&seamed, triangle_count(&seamed) / 4);
    validate_mesh(&level).unwrap();
    assert_source_corners(&seamed, &level);
    assert!(triangle_count(&level) * 2 < triangle_count(&seamed));
    // The seam keeps both of its UV columns.
    let uvs = level.texcoords.as_ref().unwrap();
    assert!(uvs.iter().any(|uv| uv[0] == 0.0) && uvs.iter().any(|uv| uv[0] == 1.0));

    for mesh in [&open, &seamed] {
        let first = encode_packaged_mesh(&simplify(mesh, triangle_count(mesh) / 3)).unwrap();
        let second = encode_packaged_mesh(&simplify(mesh, triangle_count(mesh) / 3)).unwrap();
        assert_eq!(first, second);
    }
}

#[test]
fn a_hard_edged_box_cannot_collapse_and_stops() {
    // 24 vertices, one normal per face: every corner is a three-way seam.
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (normal, s, t) in faces {
        let base = vertices.len() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            vertices.push(Vertex {
                position: std::array::from_fn(|i| normal[i] + a * s[i] + b * t[i]),
                normal,
            });
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let cube = Mesh {
        vertices,
        indices,
        texcoords: None,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    };
    let level = simplify(&cube, 2);
    assert_eq!(triangle_count(&level), 12);
    validate_mesh(&level).unwrap();
}
