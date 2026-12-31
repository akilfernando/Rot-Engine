use glam::{DQuat, DVec3, Vec3};
use rot_assets::{Terrain, TerrainBrush, TerrainBrushMode};

use super::*;
use crate::component_scene::ObjectNode;
use crate::Transform;

/// A road through `points`, with its owner at `owner` and the settings.
fn road(points: &[[f64; 3]], path: Path, settings: PathMesh, owner: DMat4) -> Arc<MadeMesh> {
    let points: Vec<DVec3> = points.iter().copied().map(DVec3::from).collect();
    over(&points, path, settings, owner, &[])
}

fn over(
    points: &[DVec3],
    path: Path,
    settings: PathMesh,
    owner: DMat4,
    terrains: &[(&Arc<Mesh>, DMat4)],
) -> Arc<MadeMesh> {
    let mut world = vec![owner];
    world.extend(points.iter().map(|&point| DMat4::from_translation(point)));
    let first = world.len();
    world.extend(terrains.iter().map(|&(_, matrix)| matrix));
    let planned = PlannedPathMesh {
        component_id: "road-mesh".into(),
        owner: 0,
        settings,
        path: Some(path),
        points: (1..first).collect(),
        grounds: terrains
            .iter()
            .enumerate()
            .map(|(index, &(mesh, _))| PlannedGround {
                owner: first + index,
                asset: format!("terrain-{index}").into(),
                mesh: Arc::clone(mesh),
                grid: height_grid(mesh).expect("a terrain is a height grid"),
            })
            .collect(),
        last: Last::default(),
    };
    planned.made(&world)
}

const STRAIGHT: Path = Path {
    smooth: false,
    closed: false,
};
const SMOOTH: Path = Path {
    smooth: true,
    closed: false,
};

fn plain(width: f32) -> PathMesh {
    PathMesh {
        width,
        height_offset: 0.0,
        ..PathMesh::default()
    }
}

fn world_points(made: &MadeMesh, owner: DMat4) -> Vec<DVec3> {
    made.mesh
        .vertices
        .iter()
        .map(|vertex| owner.transform_point3(DVec3::from_array(vertex.position.map(f64::from))))
        .collect()
}

/// Check the whole mesh: no empty triangle, each one facing the way its
/// vertex normals do, and nothing that is not finite. Returns the area of
/// what faces up as seen from above.
fn check(made: &MadeMesh, owner: DMat4) -> f64 {
    let mesh = &made.mesh;
    let points = world_points(made, owner);
    let count = mesh.vertices.len();
    assert_eq!(mesh.texcoords.as_ref().unwrap().len(), count);
    assert_eq!(mesh.tangents.as_ref().unwrap().len(), count);
    for (vertex, uv) in mesh.vertices.iter().zip(mesh.texcoords.as_ref().unwrap()) {
        assert!(vertex
            .position
            .iter()
            .chain(uv)
            .all(|value| value.is_finite()));
        let length = Vec3::from(vertex.normal).length();
        assert!((length - 1.0).abs() < 1e-3, "{length}");
    }
    let to_world = owner.inverse().transpose();
    let mut from_above = 0.0;
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| points[index as usize]);
        let area = (b - a).cross(c - a);
        assert!(area.length() > 1e-9, "an empty triangle at {a}");
        let normal: DVec3 = triangle
            .iter()
            .map(|&index| {
                let normal = Vec3::from(mesh.vertices[index as usize].normal).as_dvec3();
                to_world.transform_vector3(normal).normalize()
            })
            .sum();
        // A sliver in a steep bend can lean away from its shared normals and
        // still face up with the rest of the top.
        assert!(
            normal.dot(area) > 0.0 || normal.y * area.y > 0.0,
            "a triangle faces the wrong way at {a} {b} {c}: {normal} {area}"
        );
        if area.y > 0.0 {
            from_above += area.y * 0.5;
        }
    }
    from_above
}

/// How many vertices the top has; they come first.
fn top(made: &MadeMesh) -> usize {
    let vertices = &made.mesh.vertices;
    vertices
        .iter()
        .take_while(|vertex| vertex.normal[1] > 0.5)
        .count()
}

/// Every edge of the mesh is shared by two triangles that run it opposite
/// ways, once points at one place are one point: a closed solid.
fn sealed(made: &MadeMesh) -> bool {
    let key = |index: u32| {
        made.mesh.vertices[index as usize]
            .position
            .map(|value| (f64::from(value) * 1e4).round() as i64)
    };
    let mut edges = BTreeMap::<_, i32>::new();
    for [a, b, c] in made.mesh.indices.as_chunks::<3>().0 {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (from, to) = (key(*from), key(*to));
            if from < to {
                *edges.entry((from, to)).or_default() += 1;
            } else {
                *edges.entry((to, from)).or_default() -= 1;
            }
        }
    }
    edges.values().all(|&sum| sum == 0)
}

#[test]
fn a_straight_road_is_a_closed_slab_of_its_width_thickness_and_length() {
    let owner = DMat4::IDENTITY;
    let made = road(
        &[[0.0, 1.0, 0.0], [0.0, 1.0, 20.0]],
        STRAIGHT,
        plain(4.0),
        owner,
    );
    assert!((made.length - 20.0).abs() < 1e-9);
    assert!((check(&made, owner) - 80.0).abs() < 1e-3);
    assert!(sealed(&made));
    let points = world_points(&made, owner);
    let bounds = |axis: usize| {
        points
            .iter()
            .fold((f64::MAX, f64::MIN), |(least, most), point| {
                (least.min(point[axis]), most.max(point[axis]))
            })
    };
    for (axis, (least, most)) in [(-2.0, 2.0), (0.7, 1.0), (0.0, 20.0)]
        .into_iter()
        .enumerate()
    {
        let found = bounds(axis);
        assert!((found.0 - least).abs() < 1e-4 && (found.1 - most).abs() < 1e-4);
    }
    // Even cross-sections: every 2 metres, and the texture every 4.
    for (point, uv) in points.iter().zip(made.mesh.texcoords.as_ref().unwrap()) {
        assert!((point.z / 2.0 - (point.z / 2.0).round()).abs() < 1e-4);
        if point.z > 0.01 && point.z < 19.99 {
            assert!((f64::from(uv[1]) - point.z / 4.0).abs() < 1e-4);
        }
    }
    // The left edge going forward is U 0: a picture seen from above with
    // the road running up it is not mirrored.
    let first = made.mesh.texcoords.as_ref().unwrap()[0];
    assert_eq!(first[0], 0.0);
    assert!(points[0].x > 1.9);

    // Without thickness only the top is left.
    let sheet = road(
        &[[0.0, 1.0, 0.0], [0.0, 1.0, 20.0]],
        STRAIGHT,
        PathMesh {
            thickness: 0.0,
            ..plain(4.0)
        },
        owner,
    );
    assert!((check(&sheet, owner) - 80.0).abs() < 1e-3);
    assert_eq!(sheet.mesh.indices.len(), 10 * 6);
}

#[test]
fn corners_and_tight_bends_keep_their_width_and_do_not_fold() {
    let owner = DMat4::IDENTITY;
    // A right-angled corner: a mitre covers both legs with no gap.
    let corner = road(
        &[[0.0, 0.0, 0.0], [0.0, 0.0, 20.0], [20.0, 0.0, 20.0]],
        STRAIGHT,
        plain(4.0),
        owner,
    );
    assert!((check(&corner, owner) - 160.0).abs() < 1e-2);
    assert!(sealed(&corner));

    // Bends from gentle to sharper than the road is wide, both ways.
    for reach in [40.0, 12.0, 6.0, 3.0, 1.5] {
        for side in [-1.0, 1.0] {
            let points = [
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 20.0],
                [side * reach, 1.0, 24.0],
                [side * reach, 2.0, 0.0],
                [side * reach * 2.0, 0.0, -10.0],
            ];
            for path in [SMOOTH, STRAIGHT] {
                let made = road(&points, path, plain(6.0), owner);
                let area = check(&made, owner);
                assert!(area > 6.0 * 40.0, "{reach} {side} {path:?}: {area}");
            }
        }
    }
    // A zigzag no road could take, and a path that doubles straight back.
    let zigzag: Vec<[f64; 3]> = (0..40)
        .map(|index| [f64::from(index % 2) * 3.0, 0.0, f64::from(index) * 0.7])
        .collect();
    for path in [SMOOTH, STRAIGHT] {
        check(&road(&zigzag, path, plain(5.0), owner), owner);
        let back = road(
            &[[0.0, 0.0, 0.0], [0.0, 0.0, 30.0], [0.0, 0.0, 10.0]],
            path,
            plain(4.0),
            owner,
        );
        assert!(check(&back, owner) > 4.0 * 40.0);
    }
}

#[test]
fn four_hundred_scribbled_paths_have_no_flipped_or_empty_triangle() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |least: f64, most: f64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        least + (most - least) * (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for round in 0..400 {
        let count = next(2.0, 9.0) as usize;
        let mut points: Vec<[f64; 3]> = (0..count)
            .map(|_| [next(-20.0, 20.0), next(-4.0, 4.0), next(-20.0, 20.0)])
            .collect();
        // Some stand on the one before.
        if round % 5 == 0 {
            points[1] = points[0];
        }
        let path = Path {
            smooth: round % 2 == 0,
            closed: round % 3 == 0,
        };
        let settings = PathMesh {
            thickness: if round % 7 == 0 { 0.0 } else { 0.3 },
            ..plain(next(0.1, 12.0) as f32)
        };
        let made = road(&points, path, settings, DMat4::IDENTITY);
        if !made.is_empty() {
            check(&made, DMat4::IDENTITY);
        }
    }
}

#[test]
fn a_closed_road_meets_itself_with_whole_textures() {
    let owner = DMat4::IDENTITY;
    let square = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 30.0],
        [30.0, 0.0, 30.0],
        [30.0, 0.0, 0.0],
    ];
    for smooth in [false, true] {
        let path = Path {
            smooth,
            closed: true,
        };
        let made = road(&square, path, plain(5.0), owner);
        let area = check(&made, owner);
        assert!(sealed(&made), "smooth {smooth}");
        if !smooth {
            assert!((area - 5.0 * 120.0).abs() < 1e-2, "{area}");
        }
        // The first and last cross-sections of the top are the same points
        // and normals, a whole number of textures apart.
        let rows = top(&made);
        let uvs = made.mesh.texcoords.as_ref().unwrap();
        for side in 0..2 {
            let (first, last) = (side, rows - 2 + side);
            assert_eq!(made.mesh.vertices[first], made.mesh.vertices[last]);
            let copies = f64::from(uvs[last][1]) - f64::from(uvs[first][1]);
            assert!((copies - copies.round()).abs() < 1e-4, "{copies}");
            assert_eq!(copies.round(), (made.length / 4.0).round());
        }
    }
}

#[test]
fn steep_and_upright_paths_make_ramps_and_walls() {
    let owner = DMat4::IDENTITY;
    let ramp = road(
        &[[0.0, 0.0, 0.0], [0.0, 30.0, 10.0]],
        STRAIGHT,
        plain(4.0),
        owner,
    );
    assert!((check(&ramp, owner) - 40.0).abs() < 1e-3);
    assert!(sealed(&ramp));
    // Up a shaft, then on; straight up alone; and up a whole loop.
    for points in [
        vec![[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 10.0, 10.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
        vec![
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 10.0],
            [0.0, 10.0, 14.0],
            [0.0, 10.0, 4.0],
            [0.0, 0.0, 8.0],
            [0.0, 0.0, 20.0],
        ],
    ] {
        for path in [SMOOTH, STRAIGHT] {
            let made = road(
                &points,
                path,
                PathMesh {
                    thickness: 0.0,
                    ..plain(3.0)
                },
                owner,
            );
            assert!(!made.is_empty());
            for vertex in &made.mesh.vertices {
                assert!(vertex.position.iter().all(|value| value.is_finite()));
            }
            assert!(!made.mesh.indices.is_empty());
        }
    }
}

#[test]
fn a_path_without_length_draws_nothing_and_a_long_one_is_spaced_out() {
    for points in [
        vec![],
        vec![[1.0, 2.0, 3.0]],
        vec![[1.0, 2.0, 3.0]; 5],
        vec![[f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]],
    ] {
        for path in [SMOOTH, STRAIGHT] {
            let made = road(&points, path, plain(4.0), DMat4::IDENTITY);
            assert!(made.is_empty());
            assert_eq!(made.mesh.indices, [0, 1, 2]);
        }
    }
    // An object scaled flat has no space of its own to keep a mesh in.
    let flat = DMat4::from_scale(DVec3::new(1.0, 0.0, 1.0));
    assert!(road(&[[0.0; 3], [0.0, 0.0, 9.0]], SMOOTH, plain(4.0), flat).is_empty());
    // Repeated points are one point.
    let owner = DMat4::IDENTITY;
    let twice = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 9.0],
        [0.0, 0.0, 9.0],
    ];
    assert!((check(&road(&twice, SMOOTH, plain(4.0), owner), owner) - 36.0).abs() < 1e-3);

    let near = road(&[[0.0; 3], [0.0, 0.0, 8000.0]], STRAIGHT, plain(4.0), owner);
    assert!(!near.coarse);
    let far = road(&[[0.0; 3], [0.0, 0.0, 9000.0]], STRAIGHT, plain(4.0), owner);
    assert!(far.coarse);
    assert!(far.mesh.vertices.len() <= (MAX_RINGS + 2) * 8);
    assert!((check(&far, owner) - 36_000.0).abs() < 1.0);
}

#[test]
fn the_object_can_stand_anywhere_and_the_road_stays_on_its_path() {
    let points = [[3.0, 1.0, 0.0], [3.0, 1.0, 20.0], [12.0, 4.0, 30.0]];
    let still = road(&points, SMOOTH, plain(4.0), DMat4::IDENTITY);
    let at_rest = world_points(&still, DMat4::IDENTITY);
    for owner in [
        DMat4::from_translation(DVec3::new(100.0, -5.0, 7.0)),
        DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 0.5, 3.0),
            DQuat::from_euler(glam::EulerRot::XYZ, 0.4, 1.0, -0.3),
            DVec3::new(-4.0, 2.0, 9.0),
        ),
        // Mirrored: it still faces out where it is drawn.
        DMat4::from_scale(DVec3::new(-1.0, 1.0, 1.0)),
    ] {
        let made = road(&points, SMOOTH, plain(4.0), owner);
        check(&made, owner);
        assert_eq!(made.mesh.indices, still.mesh.indices);
        for (a, b) in world_points(&made, owner).iter().zip(&at_rest) {
            assert!(a.distance(*b) < 1e-4, "{a} {b}");
        }
    }
}

/// Rolling ground 64 by 64 with half-unit squares, up to about 5 high.
fn hills() -> Terrain {
    let mut terrain = Terrain::flat([64.0, 64.0], 8.0, 129, 129).unwrap();
    for row in 0..129 {
        for column in 0..129 {
            let (x, z) = (column as f32 * 0.5 - 32.0, row as f32 * 0.5 - 32.0);
            let height = 2.5 + 1.5 * (x * 0.2).sin() * (z * 0.15).cos() + x * 0.02;
            terrain.heights[row * 129 + column] = (height / 8.0 * 65535.0) as u16;
        }
    }
    terrain
}

const GROUND: PathMesh = PathMesh {
    width: 5.0,
    thickness: 0.4,
    uv_length: 4.0,
    follow_ground: true,
    height_offset: 0.1,
};

#[test]
fn follow_ground_puts_the_middle_and_both_edges_on_the_terrain() {
    let terrain = hills();
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let points = [
        DVec3::new(-25.0, 50.0, -20.0),
        DVec3::new(0.0, 50.0, 15.0),
        DVec3::new(25.0, 50.0, -10.0),
    ];
    let made = over(
        &points,
        SMOOTH,
        GROUND,
        DMat4::IDENTITY,
        &[(&mesh, DMat4::IDENTITY)],
    );
    assert!(made.on_ground);
    check(&made, DMat4::IDENTITY);
    assert!(sealed(&made));
    let across = 5 + 1;
    let top = top(&made);
    assert!(top > 60 * across, "{top}");
    for vertex in &made.mesh.vertices[..top] {
        let [x, y, z] = vertex.position;
        // The terrain's own reading blends all four corners of a square; the
        // mesh is two flat triangles, up to 3 mm from that here.
        let ground = terrain.height_at_point(x, z).unwrap();
        assert!((y - ground - 0.1).abs() < 4e-3, "{x} {z}: {y} {ground}");
    }

    // The same bits each time it is made, not from what was kept.
    let again = {
        MADE.lock().unwrap().clear();
        over(
            &points,
            SMOOTH,
            GROUND,
            DMat4::IDENTITY,
            &[(&mesh, DMat4::IDENTITY)],
        )
    };
    assert!(!Arc::ptr_eq(&made, &again));
    assert_eq!(made.mesh, again.mesh);
}

#[test]
fn ground_heights_hold_for_moved_turned_tilted_and_overlapping_terrains() {
    let terrain = hills();
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let grid = height_grid(&mesh).unwrap();
    let place = |matrix| Ground::new(&mesh, &grid, matrix).unwrap();
    for matrix in [
        DMat4::from_translation(DVec3::new(10.0, -3.0, 5.0)),
        DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 1.5, 0.5),
            DQuat::from_rotation_y(0.7),
            DVec3::new(1.0, 2.0, 3.0),
        ),
        DMat4::from_rotation_translation(
            DQuat::from_euler(glam::EulerRot::XYZ, 0.5, 0.3, -0.4),
            DVec3::new(1.0, 2.0, 3.0),
        ),
    ] {
        let ground = place(matrix);
        let mut met = 0;
        for index in 0..400_u32 {
            let (x, z) = (index % 20, index / 20);
            let (x, z) = (f64::from(x) * 2.9 - 27.3, f64::from(z) * 2.9 - 27.1);
            let local = DVec3::new(
                x,
                f64::from(terrain.height_at_point(x as f32, z as f32).unwrap()),
                z,
            );
            let there = matrix.transform_point3(local);
            let height = ground.height(there.x, there.z).expect("over the ground");
            // A tilted hill can overhang; then the highest place is found.
            assert!(height > there.y - 6e-3, "{height} {there}");
            met += u32::from((height - there.y).abs() < 6e-3);
        }
        assert!(met > 380, "{met}");
        assert_eq!(ground.height(500.0, 0.0), None);
    }
    let (low, high) = (
        place(DMat4::IDENTITY),
        place(DMat4::from_translation(DVec3::Y * 3.0)),
    );
    let expected = high.height(1.0, 2.0);
    assert_eq!(highest_of(&[low, high]), expected);

    // A model is not a terrain, however flat it is.
    for primitive in [crate::Primitive::Plane, crate::Primitive::Sphere] {
        assert!(height_grid(crate::builtin_mesh(primitive)).is_none());
    }
    // Nor is a grid stood on its edge, or one line of samples.
    let mut standing = (*mesh).clone();
    for vertex in &mut standing.vertices {
        vertex.position.swap(1, 2);
        vertex.position[2] = 0.0;
    }
    assert!(height_grid(&Arc::new(standing)).is_none());
    let mut line = (*mesh).clone();
    line.vertices.truncate(terrain.columns);
    assert!(height_grid(&Arc::new(line)).is_none());
}

fn highest_of(grounds: &[Ground]) -> Option<f64> {
    crate::path_ground::highest(grounds, 1.0, 2.0)
}

#[test]
fn over_a_hole_and_past_the_edge_the_road_joins_the_ground_either_side() {
    let mut terrain = Terrain::flat([40.0, 40.0], 8.0, 81, 81).unwrap();
    let whole = Arc::new(terrain.to_mesh().unwrap());
    terrain
        .sculpt(&TerrainBrush {
            mode: TerrainBrushMode::Hole { fill: false },
            center: [0.0, 0.0],
            radius: 5.0,
            strength: 1.0,
            height: 0.0,
        })
        .unwrap();
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let ground = Terrain::flat_level(8.0);
    let hole = height_grid(&mesh).unwrap();
    let at = |x, z| {
        Ground::new(&mesh, &hole, DMat4::IDENTITY)
            .unwrap()
            .height(x, z)
    };
    assert_eq!(at(0.3, 0.3), None);
    assert!((at(8.0, 0.0).unwrap() - f64::from(ground)).abs() < 1e-4);

    // From beside the terrain, over it and its hole, and off again: level
    // all the way, for a level path at any height.
    let points = [DVec3::new(-30.0, 9.0, 0.0), DVec3::new(30.0, 9.0, 0.0)];
    let level = |terrain: &Arc<Mesh>| {
        let made = over(
            &points,
            STRAIGHT,
            GROUND,
            DMat4::IDENTITY,
            &[(terrain, DMat4::IDENTITY)],
        );
        check(&made, DMat4::IDENTITY);
        for vertex in &made.mesh.vertices {
            let above = vertex.position[1] - ground;
            assert!((above - 0.1).abs() < 1e-4 || (above + 0.3).abs() < 1e-4);
        }
        made
    };
    assert_eq!(level(&mesh).mesh, level(&whole).mesh);

    // A closed path whose first point is over the hole.
    let ring = [
        DVec3::new(0.0, 4.0, 0.0),
        DVec3::new(0.0, 4.0, 15.0),
        DVec3::new(15.0, 4.0, 15.0),
    ];
    let closed = Path {
        smooth: true,
        closed: true,
    };
    let made = over(
        &ring,
        closed,
        GROUND,
        DMat4::IDENTITY,
        &[(&mesh, DMat4::IDENTITY)],
    );
    check(&made, DMat4::IDENTITY);
    assert!(sealed(&made));
    let highest = made
        .mesh
        .vertices
        .iter()
        .map(|vertex| vertex.position[1])
        .fold(f32::MIN, f32::max);
    assert!((highest - ground - 0.1).abs() < 1e-4, "{highest}");

    // No terrain at all: the path's own height.
    let alone = over(&points, STRAIGHT, GROUND, DMat4::IDENTITY, &[]);
    assert!(!alone.on_ground);
    assert!((alone.mesh.vertices[0].position[1] - 9.1).abs() < 1e-5);
}

fn node(id: &str, parent: Option<&str>, at: [f32; 3], kinds: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(Into::into),
        transform: Transform {
            translation: at,
            ..Transform::default()
        },
        components: kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

fn renderer(geometry: Geometry) -> Component {
    Component::MeshRenderer {
        geometry,
        tint: [1.0; 4],
        material: None,
        lod_levels: Vec::new(),
        cross_fade: false,
        shapes: Default::default(),
        cast_shadows: Default::default(),
        is_static: false,
    }
}

/// A road of three points over a terrain object.
fn scene() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&crate::Session::new(crate::Scene::empty("road")).unwrap())
            .unwrap();
    scene.objects = vec![
        node(
            "ground",
            None,
            [0.0; 3],
            vec![renderer(Geometry::Imported {
                asset: "hills".into(),
            })],
        ),
        node(
            "road",
            None,
            [0.0; 3],
            vec![
                Component::Path(SMOOTH),
                Component::PathMesh(GROUND),
                renderer(Geometry::Cube),
            ],
        ),
        node("a", Some("road"), [-20.0, 9.0, 0.0], Vec::new()),
        node("b", Some("road"), [0.0, 9.0, 5.0], Vec::new()),
        node("c", Some("road"), [20.0, 9.0, 0.0], Vec::new()),
        node(
            "crate",
            None,
            [0.0, 9.0, 0.0],
            vec![renderer(Geometry::Cube)],
        ),
    ];
    scene
}

#[test]
fn a_draw_plan_shows_the_made_mesh_and_makes_it_again_only_when_it_must() {
    use crate::draw_frame::ComponentDrawPlan;
    let mut scene = scene();
    let hierarchy = scene.validate().unwrap();
    let indices = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.clone(), index))
        .collect();
    let terrain = Arc::new(hills().to_mesh().unwrap());
    let meshes = MeshMap::from([("hills".to_owned(), Arc::clone(&terrain))]);
    let plan = |meshes: &MeshMap| {
        ComponentDrawPlan::new(&scene, &hierarchy, &indices, 0, &Default::default())
            .unwrap()
            .with_ground(&scene, &hierarchy, meshes)
    };
    let ready = plan(&meshes);
    let id = PathMesh::mesh_id("road-1");
    let mut world = scene.world_matrices_in(&hierarchy).unwrap();
    let rotations = vec![DQuat::IDENTITY; world.len()];
    let shown = |plan: &ComponentDrawPlan, world: &[DMat4]| {
        let frame = plan.build_frame(&scene, world, &rotations).unwrap();
        let row = frame
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "road")
            .unwrap();
        assert_eq!(row.mesh.as_deref(), Some(id.as_str()));
        assert!(row.primitive.is_none());
        Arc::clone(frame.generated_meshes().get(&id).unwrap())
    };
    let first = shown(&ready, &world);
    assert!(first.indices.len() > 1000);
    let top = |mesh: &Mesh| {
        mesh.vertices
            .iter()
            .map(|vertex| vertex.position[1])
            .fold(f32::MIN, f32::max)
    };
    assert!(top(&first) < 8.0, "on the hills, not at the points");
    // Nothing it reads moved: the same mesh, also for another plan.
    world[5] = DMat4::from_translation(DVec3::X);
    assert!(Arc::ptr_eq(&first, &shown(&ready, &world)));
    assert!(Arc::ptr_eq(&first, &shown(&plan(&meshes), &world)));
    // Without the project's meshes there is no ground to follow.
    assert!((top(&shown(&plan(&MeshMap::new()), &world)) - 9.1).abs() < 0.01);

    // A point, the road and the terrain each make it anew.
    for (index, by) in [(3, DVec3::Z * 4.0), (0, DVec3::Y), (1, DVec3::X * 3.0)] {
        let before = shown(&ready, &world);
        world[index] = DMat4::from_translation(by) * world[index];
        let after = shown(&ready, &world);
        assert!(!Arc::ptr_eq(&before, &after), "{index}");
        assert_ne!(before, after, "{index}");
    }
    let other = MeshMap::from([("hills".to_owned(), {
        let mut raised = hills();
        raised.heights.iter_mut().for_each(|height| *height += 4000);
        Arc::new(raised.to_mesh().unwrap())
    })]);
    assert!(!Arc::ptr_eq(
        &shown(&plan(&meshes), &world),
        &shown(&plan(&other), &world)
    ));

    // Turned off, the Mesh Renderer draws its own Geometry again.
    scene.objects[1].components[1].enabled = false;
    let off = ComponentDrawPlan::new(&scene, &hierarchy, &indices, 0, &Default::default()).unwrap();
    let frame = off.build_frame(&scene, &world, &rotations).unwrap();
    assert!(frame.generated_meshes().is_empty());
    assert!(frame.scene().objects[1].mesh.is_none());
}

#[test]
fn the_line_to_level_a_terrain_to_is_in_its_own_space() {
    let terrain = hills();
    let meshes = MeshMap::from([("hills".to_owned(), Arc::new(terrain.to_mesh().unwrap()))]);
    let level = |scene: &ComponentScene, meshes: &MeshMap, owner: usize| {
        let hierarchy = scene.validate().unwrap();
        level_line(
            scene,
            &hierarchy.parents,
            &hierarchy.effectively_enabled,
            meshes,
            &scene.world_matrices_in(&hierarchy).unwrap(),
            owner,
        )
    };
    // Following the ground: the terrain's own heights, evened out.
    let mut scene = scene();
    let followed = level(&scene, &meshes, 1).unwrap();
    assert_eq!(followed.asset, "hills");
    assert_eq!((followed.scale, followed.square), ([1.0, 1.0], 0.5));
    for [x, y, z] in &followed.line {
        let ground = terrain.height_at_point(*x, *z).unwrap();
        assert!((y - ground).abs() < 0.8, "{x} {z}: {y} {ground}");
    }
    assert!((followed.line[0][0] + 20.0).abs() < 1e-4);
    assert!((followed.line.last().unwrap()[0] - 20.0).abs() < 1e-4);

    // Not following it: the path's height, on a moved and stretched terrain.
    if let Component::PathMesh(mesh) = &mut scene.objects[1].components[1].kind {
        mesh.follow_ground = false;
    }
    scene.objects[0].transform.translation = [4.0, 1.0, 0.0];
    scene.objects[0].transform.scale = [2.0, 4.0, 1.0];
    let straight = level(&scene, &meshes, 1).unwrap();
    assert_eq!((straight.scale, straight.square), ([2.0, 1.0], 1.0));
    assert!((straight.line[0][0] + 12.0).abs() < 1e-4);
    assert!(straight.line.iter().all(|at| (at[1] - 2.0).abs() < 1e-4));

    scene.objects[0].transform.rotation = [0.2, 0.0, 0.0];
    assert_eq!(level(&scene, &meshes, 1).unwrap_err(), LevelError::Tilted);
    scene.objects[0].transform.rotation = [0.0; 3];
    scene.objects[0].transform.translation = [500.0, 0.0, 0.0];
    let away = level(&scene, &meshes, 1).unwrap_err();
    assert_eq!(away, LevelError::NoTerrain);
    let none = level(&scene, &MeshMap::new(), 1).unwrap_err();
    assert_eq!(none, LevelError::NoTerrain);
    assert_eq!(level(&scene, &meshes, 5).unwrap_err(), LevelError::NoMesh);
}

#[test]
fn a_path_mesh_is_written_plainly_and_checked() {
    let bare: ComponentInstance =
        serde_json::from_str(r#"{"id":"m","enabled":true,"type":"path_mesh"}"#).unwrap();
    assert_eq!(bare.kind, Component::PathMesh(PathMesh::default()));
    let mut scene = scene();
    let text = serde_json::to_string(&scene.objects).unwrap();
    assert!(text.contains(r#""type":"path_mesh","width":5.0"#), "{text}");
    let read: Vec<ObjectNode> = serde_json::from_str(&text).unwrap();
    assert_eq!(read, scene.objects);
    let second = scene.objects[1].components[1].clone();
    scene.objects[1].components.push(ComponentInstance {
        id: "second".into(),
        ..second
    });
    assert!(scene
        .validate()
        .unwrap_err()
        .to_string()
        .contains("one Path Mesh"));
    for settings in [
        PathMesh {
            width: 0.0,
            ..GROUND
        },
        PathMesh {
            thickness: -1.0,
            ..GROUND
        },
        PathMesh {
            uv_length: f32::NAN,
            ..GROUND
        },
        PathMesh {
            height_offset: 101.0,
            ..GROUND
        },
    ] {
        assert!(settings.validate("m").is_err(), "{settings:?}");
    }
}

/// Time to make a 500 metre road over a terrain, for the record.
/// `cargo test -p rot-scene -- --ignored --nocapture road_cost`
#[test]
#[ignore = "prints how long a rebuild takes"]
fn road_cost() {
    let terrain = Arc::new(hills().to_mesh().unwrap());
    let matrix = DMat4::from_scale(DVec3::new(8.0, 1.0, 8.0));
    let points: Vec<DVec3> = (0..26)
        .map(|index| {
            let along = f64::from(index) * 19.5;
            DVec3::new((along * 0.05).sin() * 20.0, 0.0, along - 245.0)
        })
        .collect();
    let mut times = Vec::new();
    let mut last = None;
    for turn in 0..20 {
        let mut points = points.clone();
        points[12].x += f64::from(turn) * 0.1;
        let start = std::time::Instant::now();
        let made = over(
            &points,
            SMOOTH,
            GROUND,
            DMat4::IDENTITY,
            &[(&terrain, matrix)],
        );
        times.push(start.elapsed());
        last = Some(made);
    }
    times.sort();
    let made = last.unwrap();
    println!(
        "{:.0} m, {} vertices, {} triangles: median {:?}, slowest {:?}",
        made.length,
        made.mesh.vertices.len(),
        made.mesh.indices.len() / 3,
        times[10],
        times[19]
    );
}
