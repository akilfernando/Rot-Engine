use super::super::{TerrainBrushMode, MAX_TERRAIN_SAMPLES};
use super::*;

/// 9 by 9 samples over 16 by 16 units, 10 high: a painted, uneven field of
/// 8 by 8 squares, each 2 units wide.
fn field() -> Terrain {
    Terrain {
        size: [16.0, 16.0],
        height: 10.0,
        columns: 9,
        rows: 9,
        heights: (0..81u32).map(|i| (i * 7919 % 60_000) as u16).collect(),
        weights: Some((0..81).map(|i: u8| [i, (255 - i) / 2, 0]).collect()),
        holes: None,
    }
}

fn stamp(center: [f32; 2], radius: f32, fill: bool) -> TerrainBrush {
    TerrainBrush {
        mode: TerrainBrushMode::Hole { fill },
        center,
        radius,
        strength: 1.0,
        height: 0.0,
    }
}

fn cut_squares(terrain: &Terrain) -> Vec<(usize, usize)> {
    (0..terrain.rows - 1)
        .flat_map(|row| (0..terrain.columns - 1).map(move |column| (column, row)))
        .filter(|&(column, row)| terrain.is_hole(column, row))
        .collect()
}

#[test]
fn a_brush_cuts_whole_squares_and_filling_them_gives_the_file_and_mesh_back() {
    let whole = field();
    let (bytes, mesh) = (whole.to_bytes().unwrap(), whole.to_mesh().unwrap());
    let mut terrain = whole.clone();
    // A brush smaller than a square still cuts the one it points at.
    assert!(terrain.sculpt(&stamp([0.4, 0.4], 0.1, false)).unwrap());
    assert_eq!(cut_squares(&terrain), [(4, 4)]);
    assert!(!terrain.sculpt(&stamp([1.0, 1.0], 0.1, false)).unwrap());
    // A wider one takes the squares whose middle it covers.
    assert!(terrain.sculpt(&stamp([0.0, 0.0], 1.5, false)).unwrap());
    assert_eq!(cut_squares(&terrain), [(3, 3), (4, 3), (3, 4), (4, 4)]);
    assert_eq!(terrain.heights, whole.heights, "heights stay under a hole");
    assert_eq!(terrain.weights, whole.weights);

    let opened = terrain.to_mesh().unwrap();
    assert_eq!(opened.vertices, mesh.vertices, "normals beside it stay");
    assert_eq!(opened.tangents, mesh.tangents);
    assert_eq!(opened.colors, mesh.colors);
    assert_eq!(opened.texcoords, mesh.texcoords);
    assert_eq!(opened.indices.len(), mesh.indices.len() - 4 * 6);
    let squares = |mesh: &crate::Mesh| mesh.indices.as_chunks::<6>().0.to_vec();
    assert!(squares(&opened)
        .iter()
        .all(|square| squares(&mesh).contains(square)));

    let holed = terrain.to_bytes().unwrap();
    assert!(String::from_utf8_lossy(&holed).contains("\"version\": 2"));
    assert_eq!(Terrain::parse(&holed).unwrap(), terrain);

    // Filling part keeps the rest; filling the last is the first file again.
    assert!(terrain.sculpt(&stamp([1.0, 1.0], 0.5, true)).unwrap());
    assert_eq!(cut_squares(&terrain), [(3, 3), (4, 3), (3, 4)]);
    assert!(terrain.sculpt(&stamp([0.0, 0.0], 3.0, true)).unwrap());
    assert_eq!(terrain, whole);
    assert_eq!(terrain.to_bytes().unwrap(), bytes);
    assert_eq!(terrain.to_mesh().unwrap(), mesh);
    assert!(!terrain.sculpt(&stamp([0.0, 0.0], 3.0, true)).unwrap());
}

#[test]
fn the_ground_stops_at_a_hole_and_a_brush_can_still_point_at_it() {
    let mut terrain = field();
    terrain.sculpt(&stamp([1.0, 1.0], 0.5, false)).unwrap();
    for (x, z) in [(1.0, 1.0), (0.1, 1.9), (1.9, 0.1)] {
        assert_eq!(terrain.ground_at_point(x, z), None, "{x}, {z}");
        assert!(terrain.mesh_height_at_point(x, z).is_some());
    }
    for (x, z) in [(-0.1, 1.0), (2.1, 1.0), (1.0, -0.1), (1.0, 2.1)] {
        assert_eq!(
            terrain.ground_at_point(x, z),
            terrain.mesh_height_at_point(x, z)
        );
        assert!(terrain.ground_at_point(x, z).is_some());
    }
    assert_eq!(terrain.ground_at_point(8.1, 0.0), None);
    assert!(terrain
        .ray_hit([1.0, 50.0, 1.0], [0.0, -1.0, 0.0])
        .is_some());
}

#[test]
fn the_last_square_stays_and_a_brush_off_the_grid_cuts_nothing() {
    let mut terrain = field();
    assert!(!terrain.sculpt(&stamp([30.0, 0.0], 2.0, false)).unwrap());
    let error = terrain
        .sculpt(&stamp([0.0, 0.0], 100.0, false))
        .unwrap_err();
    assert!(error.to_string().contains("at least one square"), "{error}");
    assert_eq!(terrain, field(), "a refused stamp changes nothing");
    assert_eq!(
        TerrainBrushMode::from_name("fill_hole"),
        Some(TerrainBrushMode::Hole { fill: true })
    );
}

#[test]
fn a_mask_that_does_not_fit_or_a_version_that_does_not_match_is_refused() {
    let mut terrain = field();
    terrain.sculpt(&stamp([1.0, 1.0], 0.5, false)).unwrap();
    let text = String::from_utf8(terrain.to_bytes().unwrap()).unwrap();
    let mask = super::super::encode_base64(&pack(terrain.holes.as_ref().unwrap()));
    let packed = |bytes: &[u8]| super::super::encode_base64(bytes);
    for (from, to) in [
        (mask.as_str(), packed(&[1; 7])),
        (mask.as_str(), packed(&[0; 8])),
        (mask.as_str(), packed(&[255; 8])),
        ("\"version\": 2", "\"version\": 1".to_owned()),
        ("\"version\": 2", "\"version\": 3".to_owned()),
    ] {
        let broken = text.replacen(from, &to, 1);
        assert_ne!(broken, text);
        assert!(Terrain::parse(broken.as_bytes()).is_err(), "{from} -> {to}");
    }
    // A later version is refused by its number, whatever else it holds.
    let later = text
        .replacen("\"version\": 2", "\"version\": 3", 1)
        .replacen("\"holes\"", "\"caves\"", 1);
    let error = Terrain::parse(later.as_bytes()).unwrap_err().to_string();
    assert!(error.contains("version"), "{error}");
    // Bits past the last square must be clear: 2 by 2 squares use four.
    assert!(unpack(&[0b1_0001], 4).is_err());
    assert_eq!(unpack(&[0b0101], 4).unwrap(), [true, false, true, false]);
}

#[test]
fn the_largest_terrain_takes_a_hole_and_reads_back() {
    let mut terrain = Terrain::flat([256.0; 2], 8.0, MAX_TERRAIN_SAMPLES, 257).unwrap();
    terrain.sculpt(&stamp([0.0, 0.0], 10.0, false)).unwrap();
    let bytes = terrain.to_bytes().unwrap();
    assert_eq!(Terrain::parse(&bytes).unwrap(), terrain);
    let cut = cut_squares(&terrain).len();
    assert_eq!(
        terrain.to_mesh().unwrap().indices.len(),
        ((MAX_TERRAIN_SAMPLES - 1) * 256 - cut) * 6
    );
}
