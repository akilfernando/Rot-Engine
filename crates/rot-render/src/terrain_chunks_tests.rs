use super::*;
use rot_assets::Terrain;

type Point = [i64; 2];

/// Numbers that look random and are the same on every machine.
struct Mixed(u64);
impl Mixed {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % end
    }
}

/// The triangles of every chunk, as column and row of their corners.
fn drawn(chunks: &Chunks, steps: &[usize]) -> Vec<[Point; 3]> {
    let mut indices = Vec::new();
    for chunk in 0..chunks.len() {
        let before = indices.len();
        chunks.triangles(chunk, steps, &mut indices);
        assert_eq!(
            chunks.triangle_count(chunk, steps),
            (indices.len() - before) / 3
        );
    }
    corners(chunks, &indices)
}

fn corners(chunks: &Chunks, indices: &[u32]) -> Vec<[Point; 3]> {
    let (triangles, rest) = indices.as_chunks::<3>();
    assert!(rest.is_empty());
    let point = |index: u32| {
        let index = index as usize;
        assert!(index < chunks.columns * chunks.rows);
        [
            (index % chunks.columns) as i64,
            (index / chunks.columns) as i64,
        ]
    };
    triangles
        .iter()
        .map(|triangle| triangle.map(point))
        .collect()
}

/// Every inner edge has a triangle on each side, every edge with one lies on
/// the rim of the ground and is as long as `apart` says, no triangle is flat
/// or upside down, and together they cover the ground once.
fn assert_covers(
    triangles: &[[Point; 3]],
    ground: impl Fn(Point) -> bool,
    area: usize,
    apart: impl Fn(Point, Point) -> i64,
) {
    let mut edges = Vec::with_capacity(triangles.len() * 3);
    let mut twice = 0;
    for &[a, b, c] in triangles {
        let turn = (c[0] - a[0]) * (b[1] - a[1]) - (b[0] - a[0]) * (c[1] - a[1]);
        assert!(turn > 0, "flat or upside down: {a:?} {b:?} {c:?}");
        twice += turn;
        edges.extend([(a, b), (b, c), (c, a)]);
    }
    edges.sort_unstable();
    for pair in edges.windows(2) {
        assert_ne!(pair[0], pair[1], "two triangles on one side of an edge");
    }
    assert_eq!(twice, 2 * area as i64, "ground missing or covered twice");
    for &(a, b) in &edges {
        if edges.binary_search(&(b, a)).is_ok() {
            continue;
        }
        let along = [b[0] - a[0], b[1] - a[1]];
        assert_eq!(
            along[0].abs() + along[1].abs(),
            apart(a, b),
            "a gap may open along {a:?} {b:?}"
        );
        let low = [a[0].min(b[0]), a[1].min(b[1])];
        let other = if along[0] == 0 {
            [low[0] - 1, low[1]]
        } else {
            [low[0], low[1] - 1]
        };
        assert_ne!(
            ground(low),
            ground(other),
            "{a:?} {b:?} is not on the rim of the ground"
        );
    }
}

/// Covered, with every sample of the rim in use.
fn assert_whole(triangles: &[[Point; 3]], ground: impl Fn(Point) -> bool, area: usize) {
    assert_covers(triangles, ground, area, |_, _| 1);
}

fn assert_chunks_whole(chunks: &Chunks, steps: &[usize]) {
    let ground = |[column, row]: Point| {
        (0..chunks.columns as i64 - 1).contains(&column)
            && (0..chunks.rows as i64 - 1).contains(&row)
            && !chunks.is_hole(column as usize, row as usize)
    };
    let area = (chunks.columns - 1) * (chunks.rows - 1)
        - chunks.holes.iter().filter(|&&hole| hole).count();
    assert_whole(&drawn(chunks, steps), ground, area);
}

#[test]
fn every_pair_of_steps_shares_its_edge_points() {
    // Every step beside every step, in both directions.
    let row = Chunks::new(2 * CHUNK + 1, CHUNK + 1, Vec::new());
    let column = Chunks::new(CHUNK + 1, 2 * CHUNK + 1, Vec::new());
    for first in STEPS {
        for second in STEPS {
            assert_chunks_whole(&row, &[first, second]);
            assert_chunks_whole(&column, &[first, second]);
        }
    }
    // One chunk between four others, for each way its sides can be: with the
    // points of a side as far apart as the finer of the two steps, it fits
    // whatever is beside it. The pairs above cover coarser neighbors.
    let chunks = Chunks::new(3 * CHUNK + 1, 3 * CHUNK + 1, Vec::new());
    let (start, end) = (CHUNK as i64, 2 * CHUNK as i64);
    let ground = |point: Point| point.iter().all(|at| (start..end).contains(at));
    let mut shapes = 0;
    for own in STEPS {
        let finer = || STEPS.into_iter().filter(move |&step| step <= own);
        for west in finer() {
            for south in finer() {
                for east in finer() {
                    for north in finer() {
                        let mut steps = [own; 9];
                        [steps[3], steps[7], steps[5], steps[1]] = [west, south, east, north];
                        let mut indices = Vec::new();
                        chunks.triangles(4, &steps, &mut indices);
                        let apart = |a: Point, b: Point| {
                            let side = match (a[0] == b[0], a[0] == start, a[1] == start) {
                                (true, true, _) => west,
                                (true, false, _) => east,
                                (false, _, true) => north,
                                (false, _, false) => south,
                            };
                            side as i64
                        };
                        let triangles = corners(&chunks, &indices);
                        assert_covers(&triangles, ground, CHUNK * CHUNK, apart);
                        shapes += 1;
                    }
                }
            }
        }
    }
    assert_eq!(shapes, 1 + 16 + 81 + 256 + 625);
}

#[test]
fn any_steps_fit_on_any_size_with_and_without_holes() {
    let mut mixed = Mixed(7);
    let mut held_back = 0;
    for round in 0..200 {
        let (columns, rows) = (2 + mixed.below(120), 2 + mixed.below(120));
        let mut holes = Vec::new();
        if round % 2 == 1 {
            holes = vec![false; (columns - 1) * (rows - 1)];
            for _ in 0..1 + mixed.below(6) {
                let hole = mixed.below(holes.len());
                holes[hole] = true;
            }
        }
        let chunks = Chunks::new(columns, rows, holes);
        let steps: Vec<_> = (0..chunks.len())
            .map(|_| STEPS[mixed.below(STEPS.len())])
            .collect();
        held_back += (0..chunks.len())
            .filter(|&chunk| steps[chunk] > chunks.coarsest(chunk))
            .count();
        assert_chunks_whole(&chunks, &steps);
    }
    assert!(held_back > 0);
}

#[test]
fn two_terrains_side_by_side_leave_no_gap() {
    let side = 2 * CHUNK;
    let chunks = Chunks::new(side + 1, side + 1, Vec::new());
    for left in STEPS {
        for right in STEPS {
            for beside in [[side as i64, 0], [0, side as i64]] {
                let mut triangles = drawn(&chunks, &[left; 4]);
                triangles.extend(drawn(&chunks, &[right; 4]).into_iter().map(|triangle| {
                    triangle.map(|[column, row]| [column + beside[0], row + beside[1]])
                }));
                let ends = [side as i64 + beside[0], side as i64 + beside[1]];
                let ground = |[column, row]: Point| {
                    (0..ends[0]).contains(&column) && (0..ends[1]).contains(&row)
                };
                assert_whole(&triangles, ground, 2 * side * side);
            }
        }
    }
}

#[test]
fn step_one_has_the_triangles_of_today() {
    for (columns, rows) in [(2, 2), (33, 33), (70, 41), (65, 97)] {
        for cut in [false, true] {
            let mut terrain = Terrain::flat([10.0, 10.0], 5.0, columns, rows).unwrap();
            let squares = (columns - 1) * (rows - 1);
            if cut && squares > 1 {
                terrain.holes = Some((0..squares).map(|square| square % 7 == 3).collect());
            }
            let mesh = terrain.to_mesh().unwrap();
            let chunks = Chunks::new(columns, rows, terrain.holes.clone().unwrap_or_default());
            let mut indices = Vec::new();
            for chunk in 0..chunks.len() {
                chunks.triangles(chunk, &vec![1; chunks.len()], &mut indices);
            }
            let sorted = |indices: &[u32]| {
                let mut triangles = indices.as_chunks::<3>().0.to_vec();
                triangles.sort_unstable();
                triangles
            };
            assert_eq!(sorted(&indices), sorted(&mesh.indices));
        }
    }
}

#[test]
fn a_chunk_with_a_hole_or_cut_short_stays_at_step_one() {
    let mut holes = vec![false; 80 * 64];
    holes[33 * 80 + 40] = true;
    let chunks = Chunks::new(81, 65, holes);
    let coarsest: Vec<_> = (0..chunks.len())
        .map(|chunk| chunks.coarsest(chunk))
        .collect();
    // The third chunk of a row is 16 squares wide; the hole is in the fifth.
    assert_eq!(coarsest, [16, 16, 1, 16, 1, 1]);
    let count = |chunk: usize| {
        let mut indices = Vec::new();
        chunks.triangles(chunk, &[16; 6], &mut indices);
        indices.len() / 3
    };
    assert_eq!(count(4), 2 * (CHUNK * CHUNK - 1));
    assert_eq!(count(2), 2 * 16 * CHUNK);
    assert!(count(0) < 200);
}

#[test]
fn far_ground_has_a_small_share_of_the_triangles() {
    let chunks = Chunks::new(513, 513, Vec::new());
    assert_eq!(chunks.len(), 256);
    let count = |step: usize| drawn(&chunks, &[step; 256]).len();
    assert_eq!(count(1), 524_288);
    // Only the outer edge keeps every sample.
    let inside = |step: usize| 2 * (512 / step) * (512 / step);
    for step in [2, 4, 8, 16] {
        assert_eq!(count(step), inside(step) + 4 * (512 - 512 / step));
    }
}
