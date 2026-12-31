use super::*;
use rot_scene::{builtin_cube, builtin_mesh, Primitive};

fn kit(name: &str) -> Mesh {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/modular-kit/Assets/Kit")
        .join(name);
    rot_assets::parse_obj(&std::fs::read(path).unwrap()).unwrap()
}

/// Charts do not overlap, stay inside the rectangle, and every point of
/// every charted triangle blends four texels of its own chart's rectangle,
/// one texel inside its edge.
fn check(mesh: &Mesh, layout: &Layout) {
    assert!(layout.width <= MAX_SIDE && layout.height <= MAX_SIDE);
    assert_eq!(layout.coords.len(), mesh.vertices.len());
    for (index, chart) in layout.charts.iter().enumerate() {
        let rect = chart.rect;
        assert!(rect.x + rect.width <= layout.width && rect.y + rect.height <= layout.height);
        assert!(rect.width > 2 * BORDER && rect.height > 2 * BORDER);
        for other in &layout.charts[index + 1..] {
            assert!(!rect.overlaps(&other.rect), "{rect:?} and {:?}", other.rect);
        }
        for &triangle in &chart.triangles {
            for corner in &mesh.indices[triangle as usize * 3..triangle as usize * 3 + 3] {
                let [u, v] = layout.coords[*corner as usize].expect("a charted vertex");
                // The blend reads floor(c - 0.5) and the texel after it; a
                // triangle's points lie between its corners.
                for (c, start, size) in [(u, rect.x, rect.width), (v, rect.y, rect.height)] {
                    assert!(c >= (start + BORDER) as f32 - 1e-3, "{c} before {start}");
                    assert!(
                        c <= (start + size - BORDER) as f32 + 1e-3,
                        "{c} after {start}+{size}"
                    );
                    let first = (c - 0.5).floor() as i64;
                    assert!(first > i64::from(start), "{c} reads the edge of {start}");
                    assert!(first + 2 < i64::from(start + size), "{c} reads past {size}");
                }
            }
        }
    }
    // Every vertex is in at most one chart, and charted triangles have all
    // their corners charted.
    let mut seen = vec![false; mesh.vertices.len()];
    for chart in &layout.charts {
        for &triangle in &chart.triangles {
            for &corner in &mesh.indices[triangle as usize * 3..triangle as usize * 3 + 3] {
                seen[corner as usize] = true;
            }
        }
    }
    for (vertex, coord) in layout.coords.iter().enumerate() {
        assert_eq!(coord.is_some(), seen[vertex]);
    }
    // The owner map gives each chart its own rectangle.
    let owners = layout.owners();
    for (index, chart) in layout.charts.iter().enumerate() {
        let rect = chart.rect;
        assert_eq!(
            owners[(rect.y * layout.width + rect.x) as usize],
            index as u32
        );
    }
}

#[test]
fn lightmap_layout_charts_a_cube_per_face() {
    let cube = builtin_cube();
    // A 4 by 0.1 by 4 metre slab at 8 texels a metre.
    let density = density(glam::Mat4::from_scale(Vec3::new(4.0, 0.1, 4.0)), 8.0);
    // In steps of 1/256.
    assert_eq!(density, [32.0, 205.0 / 256.0, 32.0]);
    let layout = layout(cube, density).unwrap();
    check(cube, &layout);
    assert_eq!(layout.charts.len(), 6);
    let mut sizes: Vec<_> = layout
        .charts
        .iter()
        .map(|chart| {
            let rect = chart.rect;
            (rect.width.max(rect.height), rect.width.min(rect.height))
        })
        .collect();
    sizes.sort_unstable();
    // Top and bottom: 32 by 32 texels; the four sides 32 by 1; each with
    // its border.
    assert_eq!(
        sizes,
        [(36, 5), (36, 5), (36, 5), (36, 5), (36, 36), (36, 36)]
    );
    assert!(layout.coords.iter().all(Option::is_some));
    // The same numbers lay out the same.
    assert_eq!(super::layout(cube, density).unwrap(), layout);
}

#[test]
fn lightmap_layout_charts_a_plane_as_one_rectangle() {
    let plane = builtin_mesh(Primitive::Plane);
    // The built-in plane is 10 by 10 metres.
    let layout = layout(plane, [2.0, 2.0, 2.0]).unwrap();
    check(plane, &layout);
    assert_eq!(layout.charts.len(), 1);
    let rect = layout.charts[0].rect;
    assert_eq!((rect.width, rect.height), (24, 24));
    assert_eq!((layout.width, layout.height), (24, 24));
}

#[test]
fn lightmap_layout_charts_an_imported_wall_with_a_window() {
    let wall = kit("Wall Window.obj");
    let layout = layout(&wall, density(glam::Mat4::IDENTITY, 16.0)).unwrap();
    check(&wall, &layout);
    assert!(layout.charts.len() >= 6, "{} charts", layout.charts.len());
    assert!(layout.coords.iter().all(Option::is_some));
}

#[test]
fn lightmap_layout_falls_back_for_round_or_oversized_meshes() {
    // One smooth group: nothing is flat, so the sphere keeps per-vertex.
    let sphere = builtin_mesh(Primitive::Sphere);
    assert_eq!(layout(sphere, [8.0; 3]), Err(Fallback::NoFlatChart));
    // A cylinder charts its caps and keeps per-vertex on its round side.
    let cylinder = builtin_mesh(Primitive::Cylinder);
    let charted = layout(cylinder, [8.0; 3]).unwrap();
    check(cylinder, &charted);
    assert!(charted.coords.iter().any(Option::is_none));
    assert!(charted.coords.iter().any(Option::is_some));
    // A face longer than the limit.
    let long = (MAX_SIDE + 1) as f32;
    assert_eq!(
        layout(builtin_cube(), [long, 1.0, 1.0]),
        Err(Fallback::TooLarge)
    );
    assert_eq!(
        layout(builtin_cube(), [0.0, 1.0, 1.0]),
        Err(Fallback::Invalid)
    );
    let mut broken = builtin_cube().clone();
    broken.indices[0] = 99;
    assert_eq!(layout(&broken, [1.0; 3]), Err(Fallback::Invalid));
}

#[test]
fn lightmap_layout_packs_large_faces_side_by_side_before_falling_back() {
    // A 15 metre slab at 64 texels per metre: two 964 texel faces.
    let cube = builtin_cube();
    let density = density(glam::Mat4::from_scale(Vec3::new(15.0, 1.0, 15.0)), 64.0);
    let layout = layout(cube, density).unwrap();
    check(cube, &layout);
    assert!(layout.width <= MAX_SIDE && layout.height <= MAX_SIDE);
    assert!(
        layout.width >= 2 * 964,
        "{}x{}",
        layout.width,
        layout.height
    );
}

/// A box's six sides are as large in its lightmap as they are in the world,
/// whatever its size. Rounding of a side's normal once let the side be laid
/// along its own normal, which left it one texel.
#[test]
fn lightmap_layout_keeps_every_side_of_a_box_of_any_size() {
    let sizes = [0.2, 0.3, 0.9, 1.0, 1.3, 1.5, 2.75, 3.2, 4.5, 8.0];
    let mut wrong = Vec::new();
    for x in sizes {
        for y in sizes {
            for z in sizes {
                let scale = Vec3::new(x, y, z);
                let density = density(glam::Mat4::from_scale(scale), 8.0);
                let layout = layout(rot_scene::builtin_cube(), density).unwrap();
                let texels = |a: usize, b: usize| {
                    let side = |axis: usize| density[axis].ceil() as u32 + 2 * BORDER;
                    let (a, b) = (side(a), side(b));
                    [a.max(b), a.min(b)]
                };
                let mut wanted =
                    [[0, 1], [0, 1], [0, 2], [0, 2], [1, 2], [1, 2]].map(|[a, b]| texels(a, b));
                let mut drawn: Vec<_> = layout
                    .charts
                    .iter()
                    .map(|chart| [chart.rect.width, chart.rect.height])
                    .collect();
                wanted.sort_unstable();
                drawn.sort_unstable();
                if drawn != wanted {
                    wrong.push((scale, drawn, wanted));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of 1000 boxes, first {:?}",
        wrong.len(),
        wrong[0]
    );
}
