//! Blend shapes without a GPU: which shapes play, how they are laid out for
//! the vertex stage, what the shaders share and the bounds of what they move.
use super::*;
use rot_assets::MeshShape;

const SHADERS: [(&str, &str); 7] = [
    ("scene", include_str!("scene.wgsl")),
    ("surface", include_str!("surface.wgsl")),
    ("selection_mask", include_str!("selection_mask.wgsl")),
    ("shadow_depth", include_str!("shadow_depth.wgsl")),
    ("shadow_depth_mask", include_str!("shadow_depth_mask.wgsl")),
    (
        "shadow_material_mask",
        include_str!("shadow_material_mask.wgsl"),
    ),
    ("post_velocity", include_str!("post_velocity.wgsl")),
];

/// 70 vertices, so the lists take three words, and twelve shapes that each
/// move every third vertex from their own number on.
fn mesh() -> Mesh {
    let mut mesh = rot_assets::parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    mesh.vertices = (0..70)
        .map(|at| rot_assets::Vertex {
            position: [at as f32, 0.5, -1.0],
            normal: [0.0, 0.0, 1.0],
        })
        .collect();
    mesh.shapes = (0..12u32)
        .map(|index| {
            let vertices: Vec<u32> = (index..70).step_by(3).collect();
            MeshShape {
                name: format!("shape {index}"),
                positions: vertices
                    .iter()
                    .map(|&vertex| [index as f32 + 1.0, vertex as f32 * 0.1, -0.5])
                    .collect(),
                normals: vertices.iter().map(|_| [0.5, 0.0, 0.25]).collect(),
                vertices,
            }
        })
        .collect();
    mesh
}

fn weights(weights: &[(usize, f32)]) -> ShapeWeights {
    weights
        .iter()
        .map(|(index, weight)| (format!("shape {index}"), *weight))
        .collect()
}

/// `shape_move` of the shaders, line for line.
fn shape_move(row: Mat4, words: &[u32], vertex: u32) -> [Vec3; 2] {
    let row = row.to_cols_array();
    let mut moved = [Vec3::ZERO; 2];
    let bit = 1u32 << (vertex % 32);
    for at in 0..8 {
        let weight = row[8 + at];
        if weight <= 0.0 {
            break;
        }
        let block = row[at] as usize * 4;
        let group = block + vertex as usize / 32 * 2;
        let bits = words[group];
        if bits & bit != 0 {
            let first =
                block + words[group + 1] as usize + (bits & (bit - 1)).count_ones() as usize * 6;
            let value = |at: usize| f32::from_bits(words[first + at]);
            moved[0] += weight * Vec3::new(value(0), value(1), value(2));
            moved[1] += weight * Vec3::new(value(3), value(4), value(5));
        }
    }
    moved
}

#[test]
fn the_eight_largest_weights_play_and_ties_keep_the_meshs_order() {
    let mesh = mesh();
    let all: Vec<_> = (0..12).map(|at| (at, 0.05 * (at + 1) as f32)).collect();
    let playing = active(&mesh, &weights(&all));
    assert_eq!(
        playing.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
        [11, 10, 9, 8, 7, 6, 5, 4]
    );
    let even: Vec<_> = (0..12).map(|at| (at, 0.5)).collect();
    let playing = active(&mesh, &weights(&even));
    assert_eq!(
        playing.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
        (0..8).collect::<Vec<_>>()
    );
    let unknown: ShapeWeights = [("Gone", 1.0), ("shape 2", 0.0)].into_iter().collect();
    assert!(active(&mesh, &unknown).is_empty());
    assert!(posed(&mesh, Some(&unknown)).is_none());
    assert!(posed(&mesh, None).is_none());
}

#[test]
fn the_laid_out_shapes_move_each_vertex_as_the_cpu_does() {
    let mesh = Arc::new(mesh());
    let words = encode(&mesh);
    assert_eq!(words.len(), block_start(&mesh, mesh.shapes.len()));
    let played = weights(&[(0, 0.25), (1, 1.0), (3, 0.5), (11, 0.75)]);
    let mut rows = Vec::new();
    let row = Active::new(Some(&mesh), Some(&played))
        .unwrap()
        .push(5, &mut rows);
    assert_eq!((row, rows.len()), (5, 2));
    let expected = posed(&mesh, Some(&played)).unwrap();
    for (index, vertex) in mesh.vertices.iter().enumerate() {
        let [position, normal] = shape_move(rows[0], &words, index as u32);
        let position = Vec3::from(vertex.position) + position;
        let normal = (Vec3::from(vertex.normal) + normal).normalize();
        assert!(position.distance(expected[index].position.into()) < 1e-4);
        assert!(normal.distance(expected[index].normal.into()) < 1e-5);
    }
}

#[test]
fn bounds_grow_by_what_the_active_shapes_reach_and_by_nothing_at_rest() {
    let mesh = Arc::new(mesh());
    assert_eq!(pad(&mesh, None), Vec3::ZERO);
    assert_eq!(pad(&mesh, Some(&weights(&[(3, 0.0)]))), Vec3::ZERO);
    let played = weights(&[(1, 0.5), (4, 1.0)]);
    let room = pad(&mesh, Some(&played));
    for (moved, rest) in posed(&mesh, Some(&played))
        .unwrap()
        .iter()
        .zip(&mesh.vertices)
    {
        let moved = (Vec3::from(moved.position) - Vec3::from(rest.position)).abs();
        assert!(moved.cmple(room + 1e-4).all(), "{moved} outside {room}");
    }
    assert!(room.x < 6.1, "only the active shapes count: {room}");
}

#[test]
fn an_instance_keeps_its_joints_beside_its_shapes() {
    let mut instance = Instance::zeroed();
    for joints in [0, 3, 256] {
        instance.normal[1][3] = f32::from_bits(joints);
        assert_eq!(
            (joint_count(&instance), row_of(&instance)),
            (joints as usize, None)
        );
        for row in [0, 7, 100_000] {
            set_row(&mut instance, row);
            assert_eq!(
                (joint_count(&instance), row_of(&instance)),
                (joints as usize, Some(row))
            );
        }
        assert_eq!(joint_count(&at_rest(&[instance])[0]), joints as usize);
        assert_eq!(row_of(&at_rest(&[instance])[0]), None);
    }
}

/// The text from `struct ShapeMove` to the end of `shape_move`.
fn snippet(source: &str) -> &str {
    let start = source.find("struct ShapeMove").expect("the shape code");
    let end = start + source[start..].find("\n}\n").expect("its end");
    &source[start..end]
}

#[test]
fn every_pass_that_draws_a_mesh_shares_one_copy_of_the_shape_code() {
    let expected = snippet(SHADERS[0].1);
    for (name, source) in SHADERS {
        assert_eq!(snippet(source), expected, "{name}");
        assert_eq!(source.matches("fn shape_move(").count(), 1, "{name}");
        assert!(source.contains("skin_word > 1023u"), "{name} tests the row");
    }
    // No other shader reads joints without the shapes, except the one that
    // draws only sprites: a 2D rig has no shapes.
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let path = entry.unwrap().path();
        let sprites = path.ends_with("lit_sprites.wgsl");
        if !sprites
            && path
                .extension()
                .is_some_and(|extension| extension == "wgsl")
        {
            let source = std::fs::read_to_string(&path).unwrap();
            assert_eq!(
                source.contains("skin_matrices"),
                source.contains("shape_deltas"),
                "{}",
                path.display()
            );
        }
    }
}

/// Storage buffers a shader's stages read, against wgpu's default limit,
/// which the editor and the player run with. The layouts hold a few more for
/// the fragment stage; creating them checks those.
#[test]
fn the_vertex_stage_stays_inside_the_default_storage_buffer_limit() {
    let limit = wgpu::Limits::default().max_storage_buffers_per_shader_stage as usize;
    for (name, source) in SHADERS {
        let source = match name {
            "scene" => default_shader().to_owned(),
            "surface" => surface_shader().to_owned(),
            "shadow_material_mask" => continue, // A template, filled in per material.
            _ => source.to_owned(),
        };
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let info = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        for (index, entry) in module.entry_points.iter().enumerate() {
            let read = module
                .global_variables
                .iter()
                .filter(|(handle, var)| {
                    matches!(var.space, wgpu::naga::AddressSpace::Storage { .. })
                        && !info.get_entry_point(index)[*handle].is_empty()
                })
                .count();
            assert!(read <= limit, "{name} {}: {read}", entry.name);
            if entry.stage == wgpu::naga::ShaderStage::Vertex {
                assert!(read <= 6, "{name} {}: {read}", entry.name);
            }
        }
    }
}
