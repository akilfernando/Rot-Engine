use super::*;

/// Rolling ground over the whole world, so terrains cut from it agree.
/// `lift` raises it and `seed` gives another ground.
fn ground(columns: usize, rows: usize, at: [i32; 2], lift: f32, seed: f32) -> Terrain {
    let size = [(columns - 1) as f32 * 0.5, (rows - 1) as f32 * 0.5];
    let mut terrain = Terrain::flat(size, 20.0, columns, rows).unwrap();
    let mut weights = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let (x, z) = ((at[0] + column as i32) as f32, (at[1] + row as i32) as f32);
            let height = (x * 0.09 + seed).sin() * 2.0 + (z * 0.07 - seed).cos() * 2.0 + lift;
            terrain.heights[row * columns + column] = (height / 20.0 * 65_535.0) as u16;
            weights.push([((x * 0.2 + seed).sin() * 60.0 + 60.0) as u8, 80, 9]);
        }
    }
    terrain.weights = Some(weights);
    terrain
}

fn beside(side: TerrainSide, terrain: &Terrain) -> TerrainNeighbor<'_> {
    TerrainNeighbor {
        side,
        terrain,
        rise: 0.0,
    }
}

/// The normals of the shared edge, seen from each terrain.
fn check_light(one: &Terrain, side: TerrainSide, other: &Terrain, skip: usize) {
    let (length, _) = one.edge(side);
    for along in skip..length - skip {
        let rise = |terrain: &Terrain, side, depth| {
            i32::from(terrain.heights[terrain.sample(side, along, depth)])
        };
        let ours = rise(one, side, 1) - rise(one, side, 0);
        let facing = side.opposite();
        let theirs = rise(other, facing, 0) - rise(other, facing, 1);
        assert_eq!(ours, theirs, "{side:?} {along}");
    }
}

fn check_edge(one: &Terrain, side: TerrainSide, other: &Terrain) {
    for along in 0..one.edge(side).0 {
        let (here, there) = (
            one.sample(side, along, 0),
            other.sample(side.opposite(), along, 0),
        );
        assert_eq!(one.heights[here], other.heights[there], "{side:?} {along}");
        assert_eq!(
            one.weights.as_ref().unwrap()[here],
            other.weights.as_ref().unwrap()[there],
            "{side:?} {along}"
        );
    }
}

#[test]
fn every_edge_meets_a_neighbor_in_height_slope_and_paint() {
    let ours = ground(90, 70, [0, 0], 8.0, 0.4);
    for side in TerrainSide::ALL {
        let (length, depths) = ours.edge(side);
        let other = ground(90, 70, [200, 31], 9.0, 2.0);
        let made = ours.matched(&[beside(side, &other)]).unwrap().unwrap();
        check_edge(&made, side, &other);
        check_light(&made, side, &other, 0);
        // It fades: far in the ground is as it was, and nothing jumps.
        let mut steepest = 0;
        for along in 0..length {
            for depth in 0..depths {
                let at = made.sample(side, along, depth);
                if depth >= FADE {
                    assert_eq!(made.heights[at], ours.heights[at]);
                    assert_eq!(
                        made.weights.as_ref().unwrap()[at],
                        ours.weights.as_ref().unwrap()[at]
                    );
                }
                if depth > 0 {
                    let last = made.sample(side, along, depth - 1);
                    steepest = steepest.max(made.heights[at].abs_diff(made.heights[last]));
                }
            }
        }
        // The two grounds are at most 9 units apart and 32 samples to join.
        let units = f32::from(steepest) / 65_535.0 * 20.0;
        assert!(units < 1.2, "{side:?} {units}");
        // It meets now, so there is nothing left to do.
        assert_eq!(made.matched(&[beside(side, &other)]).unwrap(), None);
    }
}

#[test]
fn a_neighbor_at_another_height_and_range_meets_in_the_world() {
    let ours = ground(60, 60, [0, 0], 8.0, 0.0);
    let mut other = ground(60, 60, [59, 0], 8.0, 1.0);
    other.height = 10.0;
    let made = ours
        .matched(&[TerrainNeighbor {
            side: TerrainSide::East,
            terrain: &other,
            rise: 3.5,
        }])
        .unwrap()
        .unwrap();
    for row in 0..60 {
        let (is, wanted) = (made.height_at(59, row), other.height_at(0, row) + 3.5);
        assert!((is - wanted).abs() < 0.001, "{is} {wanted}");
    }
    // Paint on a terrain that had none.
    let bare = Terrain {
        weights: None,
        ..ours.clone()
    };
    let painted = bare
        .matched(&[beside(TerrainSide::East, &other)])
        .unwrap()
        .unwrap();
    check_paint_starts_from_nothing(&painted, &other);
}

fn check_paint_starts_from_nothing(made: &Terrain, other: &Terrain) {
    let weights = made.weights.as_ref().unwrap();
    assert_eq!(weights[59], other.weights.as_ref().unwrap()[0]);
    assert_eq!(weights[0], [0; 3]);
}

#[test]
fn a_middle_terrain_meets_all_four_neighbors_at_once() {
    use TerrainSide::*;
    let ours = ground(80, 80, [0, 0], 8.0, 1.3);
    // Four that agree at the corners, around another ground.
    let around = [
        (West, ground(80, 80, [-79, 0], 9.0, 0.2)),
        (East, ground(80, 80, [79, 0], 9.0, 0.2)),
        (North, ground(80, 80, [0, -79], 9.0, 0.2)),
        (South, ground(80, 80, [0, 79], 9.0, 0.2)),
    ];
    let neighbors: Vec<_> = around
        .iter()
        .map(|(side, terrain)| beside(*side, terrain))
        .collect();
    let made = ours.matched(&neighbors).unwrap().unwrap();
    for (side, other) in &around {
        check_edge(&made, *side, other);
        // Up to the corner, where the two edges beside it meet.
        check_light(&made, *side, other, 2);
    }
    // No cliff anywhere, corners included.
    for row in 0..79 {
        for column in 0..79 {
            let here = made.height_at(column, row);
            for beside in [
                made.height_at(column + 1, row),
                made.height_at(column, row + 1),
            ] {
                assert!((here - beside).abs() < 1.2, "{column} {row}");
            }
        }
    }
    let middle = 40 * 80 + 40;
    assert_eq!(made.heights[middle], ours.heights[middle]);
    assert_eq!(made.matched(&neighbors).unwrap(), None, "once is enough");
    // The order they are given in does not count.
    let mut turned = neighbors.clone();
    turned.reverse();
    assert_eq!(ours.matched(&turned).unwrap().unwrap(), made);
}

/// The steepest step between two samples side by side, in units.
fn steepest(terrain: &Terrain) -> f32 {
    let mut most = 0.0_f32;
    for row in 0..terrain.rows - 1 {
        for column in 0..terrain.columns - 1 {
            let here = terrain.height_at(column, row);
            most = most
                .max((here - terrain.height_at(column + 1, row)).abs())
                .max((here - terrain.height_at(column, row + 1)).abs());
        }
    }
    most
}

#[test]
fn neighbors_whose_slopes_disagree_at_a_corner_still_meet_without_a_cliff() {
    use TerrainSide::*;
    let ours = ground(80, 80, [0, 0], 8.0, 1.3);
    let west = ground(80, 80, [-79, 0], 9.0, 0.2);
    // The same height at the corner as the west one, on another ground.
    let mut north = ground(80, 80, [300, 77], 9.0, 2.6);
    let corner = i32::from(west.heights[79]) - i32::from(north.heights[79 * 80]);
    for height in &mut north.heights {
        *height = (i32::from(*height) + corner) as u16;
    }
    north.weights.as_mut().unwrap()[79 * 80] = west.weights.as_ref().unwrap()[79];
    let neighbors = [beside(West, &west), beside(North, &north)];
    let made = ours.matched(&neighbors).unwrap().unwrap();
    for (side, other) in [(West, &west), (North, &north)] {
        check_edge(&made, side, other);
        check_light(&made, side, other, 2);
    }
    let units = steepest(&made);
    assert!(units < 1.2, "{units}");
    assert_eq!(made.matched(&neighbors).unwrap(), None);
}

#[test]
fn neighbors_with_other_paint_at_a_corner_are_refused_and_named() {
    use TerrainSide::*;
    let ours = ground(40, 40, [0, 0], 8.0, 1.3);
    let west = ground(40, 40, [-39, 0], 9.0, 0.2);
    let mut north = ground(40, 40, [0, -39], 9.0, 0.2);
    let agree = [beside(West, &west), beside(North, &north)];
    let met = ours.matched(&agree).unwrap().unwrap();
    // The same height at the corner, and one layer a single step apart.
    north.weights.as_mut().unwrap()[39 * 40][1] += 1;
    for neighbors in [
        [beside(West, &west), beside(North, &north)],
        [beside(North, &north), beside(West, &west)],
    ] {
        // Also where one of the two is met already.
        for terrain in [&ours, &met] {
            let why = terrain.matched(&neighbors).unwrap_err().to_string();
            assert!(why.contains("differ at a corner"), "{why}");
        }
    }
    // A side at a time works, and each has its own paint then.
    let first = ours.matched(&[beside(West, &west)]).unwrap().unwrap();
    let second = first.matched(&[beside(North, &north)]).unwrap().unwrap();
    check_edge(&second, North, &north);
}

/// Grounds of their own in a square of `side` by `side`, joined as the guide
/// says: the first stays, and each next one is matched to those before it,
/// a side at a time.
fn joined_in_turn(side: usize) -> Vec<Terrain> {
    use TerrainSide::*;
    let mut all: Vec<_> = (0..side * side)
        .map(|one| ground(70, 70, [one as i32 * 97, one as i32 * 41], 9.0, one as f32))
        .collect();
    for one in 1..all.len() {
        let before = [
            (one % side > 0).then(|| (West, one - 1)),
            (one >= side).then(|| (North, one - side)),
        ];
        for (edge, other) in before.into_iter().flatten() {
            let made = all[one].matched(&[beside(edge, &all[other])]).unwrap();
            all[one] = made.expect("they differ");
        }
    }
    all
}

#[test]
fn terrains_that_all_differ_at_a_corner_are_joined_a_side_at_a_time() {
    use TerrainSide::*;
    let apart: Vec<_> = (0..4)
        .map(|one| ground(70, 70, [one * 97, one * 41], 9.0, one as f32))
        .collect();
    for (one, along_x, along_z) in [
        (0, (East, 1), (South, 2)),
        (1, (West, 0), (South, 3)),
        (2, (East, 3), (North, 0)),
        (3, (West, 2), (North, 1)),
    ] {
        let both = [along_x, along_z].map(|(side, other)| beside(side, &apart[other]));
        let error = apart[one].matched(&both).unwrap_err().to_string();
        assert!(error.contains("one side"), "{one}: {error}");
    }
    for side in [2, 3] {
        let all = joined_in_turn(side);
        for (one, terrain) in all.iter().enumerate() {
            if one % side + 1 < side {
                check_edge(terrain, East, &all[one + 1]);
                check_light(terrain, East, &all[one + 1], 2);
            }
            if one + side < all.len() {
                check_edge(terrain, South, &all[one + side]);
                check_light(terrain, South, &all[one + side], 2);
            }
            assert!(steepest(terrain) < 1.2, "{one}: {}", steepest(terrain));
        }
    }
}

#[test]
fn the_smallest_terrain_meets_four_neighbors() {
    use TerrainSide::*;
    for samples in [4, 5] {
        let past = samples as i32 - 1;
        let ours = ground(samples, samples, [0, 0], 8.0, 1.3);
        let around = [
            (West, [-past, 0]),
            (East, [past, 0]),
            (North, [0, -past]),
            (South, [0, past]),
        ]
        .map(|(side, at)| (side, ground(samples, samples, at, 9.0, 0.2)));
        let neighbors = around.each_ref().map(|(side, one)| beside(*side, one));
        let made = ours.matched(&neighbors).unwrap().unwrap();
        for (side, other) in &around {
            check_edge(&made, *side, other);
            check_light(&made, *side, other, 2);
        }
        assert!(steepest(&made) < 1.2);
        assert_eq!(made.matched(&neighbors).unwrap(), None);
    }
}

#[test]
fn four_samples_are_enough_to_meet_a_neighbor() {
    for side in TerrainSide::ALL {
        let (ours, other) = if side.along_z() {
            (ground(4, 40, [0, 0], 8.0, 0.4), [4, 40])
        } else {
            (ground(40, 4, [0, 0], 8.0, 0.4), [40, 4])
        };
        let other = ground(other[0], other[1], [200, 31], 9.0, 2.0);
        let made = ours.matched(&[beside(side, &other)]).unwrap().unwrap();
        made.validate().unwrap();
        check_edge(&made, side, &other);
        check_light(&made, side, &other, 0);
        // The edge on the other side keeps its own match.
        check_edge(&made, side.opposite(), &mirrored(&ours, side));
        assert_eq!(made.matched(&[beside(side, &other)]).unwrap(), None);
        // That one may have a neighbor too: each has two rows.
        let back = ground(other.columns, other.rows, [90, 7], 8.0, 1.0);
        let both = [beside(side, &other), beside(side.opposite(), &back)];
        let made = ours.matched(&both).unwrap().unwrap();
        for one in both {
            check_edge(&made, one.side, one.terrain);
            check_light(&made, one.side, one.terrain, 0);
        }
        assert_eq!(made.matched(&both).unwrap(), None);
    }
}

/// A terrain whose edge toward `side` is the opposite edge of `one`.
fn mirrored(one: &Terrain, side: TerrainSide) -> Terrain {
    let mut made = one.clone();
    let (length, _) = one.edge(side);
    for along in 0..length {
        let (to, from) = (
            one.sample(side, along, 0),
            one.sample(side.opposite(), along, 0),
        );
        made.heights[to] = one.heights[from];
        made.weights.as_mut().unwrap()[to] = one.weights.as_ref().unwrap()[from];
    }
    made
}

#[test]
fn neighbors_that_cannot_be_met_say_why_and_nothing_changes() {
    use TerrainSide::*;
    let ours = ground(40, 40, [0, 0], 8.0, 0.0);
    let refused = |neighbors: &[TerrainNeighbor], part: &str| {
        let message = ours.matched(neighbors).unwrap_err().to_string();
        assert!(message.contains(part), "{message}");
        assert!(message.len() <= 80, "{message}");
    };
    let same = ground(40, 40, [39, 0], 8.0, 0.0);
    let mut wide = same.clone();
    wide.size[0] *= 1.5;
    refused(&[beside(East, &wide)], "another spacing");
    refused(
        &[beside(East, &ground(40, 39, [39, 0], 8.0, 0.0))],
        "another length",
    );
    refused(
        &[TerrainNeighbor {
            rise: 15.0,
            ..beside(East, &same)
        }],
        "reach ",
    );
    refused(&[beside(East, &same), beside(East, &same)], "same side");
    let higher = ground(40, 40, [0, -39], 11.0, 0.0);
    refused(&[beside(East, &same), beside(North, &higher)], "corner");
    let narrow = ground(40, 3, [0, 0], 8.0, 0.0);
    let error = narrow
        .matched(&[beside(North, &ground(40, 40, [0, -39], 8.0, 0.0))])
        .unwrap_err();
    assert!(error.to_string().contains("at least 4 samples"));
    assert_eq!(ours.matched(&[]).unwrap(), None);
}

#[test]
fn a_new_neighbor_carries_the_edge_on_and_meets_it() {
    let mut ours = ground(80, 70, [0, 0], 8.0, 0.8);
    ours.holes = Some((0..79 * 69).map(|square| square == 5).collect());
    for side in TerrainSide::ALL {
        let made = ours.neighbor(side).unwrap();
        made.validate().unwrap();
        assert_eq!(
            (made.size, made.height, made.columns, made.rows, &made.holes),
            (ours.size, ours.height, 80, 70, &None)
        );
        check_edge(&made, side.opposite(), &ours);
        check_light(&made, side.opposite(), &ours, 0);
        assert_eq!(
            made.matched(&[beside(side.opposite(), &ours)]).unwrap(),
            None
        );
        // Past the fade it is level, going out.
        let (length, depths) = made.edge(side);
        for along in 0..length {
            let far = |depth| made.heights[made.sample(side, along, depth)];
            assert_eq!(far(0), far(depths - FADE - 2));
        }
    }
    // Bare ground stays bare.
    ours.weights = None;
    assert_eq!(ours.neighbor(TerrainSide::East).unwrap().weights, None);
}

/// 9 by 9 samples and 8 units high: level at `inside` along every column, and
/// at `edge` on the last one, toward +X.
fn rim(inside: f32, edge: f32) -> Terrain {
    let mut terrain = Terrain::flat([8.0; 2], 8.0, 9, 9).unwrap();
    for (index, height) in terrain.heights.iter_mut().enumerate() {
        let units = if index % 9 == 8 { edge } else { inside };
        *height = (units / 8.0 * 65_535.0).round() as u16;
    }
    terrain
}

/// Level ground that may stand past that edge.
fn plain(units: f32) -> Terrain {
    rim(units, units)
}

#[test]
fn ground_that_cannot_go_on_past_an_edge_is_refused_with_what_would_help() {
    use TerrainSide::*;
    let check = |why: AssetError, parts: &[&str]| {
        let why = why.to_string();
        for part in parts {
            assert!(why.contains(part), "{why}");
        }
        assert!(why.len() <= 80, "{why}");
    };
    // 5, then 7, asks for 9 on the other side, and 8 is the most there is.
    let steep = rim(5.0, 7.0);
    check(
        steep.neighbor(East).unwrap_err(),
        &["rises to 9.00", "Height must be at least that"],
    );
    let beside_it = [beside(West, &steep)];
    check(
        plain(7.0).matched(&beside_it).unwrap_err(),
        &["reach 9.00", "Height must be at least that"],
    );
    // Also when the edge is there already, and the next row as high as it can
    // be: that is no match.
    let mut flat_top = plain(7.0);
    for row in 0..9 {
        flat_top.heights[row * 9 + 1] = u16::MAX;
    }
    check(
        flat_top.matched(&beside_it).unwrap_err(),
        &["Height must be at least"],
    );
    // With just that height both work, whatever is rounded on the way.
    let room = |terrain: &Terrain| terrain.resampled([8.0; 2], 9.0, 9, 9).unwrap();
    let (tall, other) = (room(&steep), room(&plain(7.0)));
    let made = tall.neighbor(East).unwrap();
    assert!((made.height_at(1, 4) - 9.0).abs() < 0.001);
    let met = other.matched(&beside_it).unwrap().unwrap();
    assert!((met.height_at(1, 4) - 9.0).abs() < 0.001);
    assert_eq!(met.matched(&beside_it).unwrap(), None);

    // 3, then 1, asks for 1 below nothing.
    let falls = rim(3.0, 1.0);
    check(
        falls.neighbor(East).unwrap_err(),
        &["falls below 0", "Soften"],
    );
    check(
        plain(1.0).matched(&[beside(West, &falls)]).unwrap_err(),
        &["below 0", "Lower this terrain or soften"],
    );
    // Lowered by 2 it has the room.
    let lowered = TerrainNeighbor {
        rise: 2.0,
        ..beside(West, &falls)
    };
    let met = plain(3.0).matched(&[lowered]).unwrap().unwrap();
    assert!((met.height_at(1, 4) - 1.0).abs() < 0.001);
    // The edge itself may be out of reach too.
    for (rise, part) in [(6.0, "reach 15.00"), (-9.0, "below 0")] {
        let one = TerrainNeighbor {
            rise,
            ..beside(West, &steep)
        };
        check(plain(7.0).matched(&[one]).unwrap_err(), &[part]);
    }
    // No Height is enough for this one.
    let one = TerrainNeighbor {
        rise: 9_999.0,
        ..beside(West, &steep)
    };
    check(plain(7.0).matched(&[one]).unwrap_err(), &["10000"]);
}

#[test]
fn a_corner_two_neighbors_share_stays_a_compromise() {
    use TerrainSide::*;
    // Only the sample beside the corner asks for more than there is.
    let mut west = plain(7.0);
    for row in 0..2 {
        west.heights[row * 9 + 7] = rim(5.0, 7.0).heights[0];
    }
    let north = plain(7.0);
    let ours = plain(6.0);
    assert!(ours.matched(&[beside(West, &west)]).is_err());
    let both = [beside(West, &west), beside(North, &north)];
    let made = ours.matched(&both).unwrap().unwrap();
    check_edge_heights(&made, West, &west);
    check_edge_heights(&made, North, &north);
    assert_eq!(made.matched(&both).unwrap(), None);
}

fn check_edge_heights(one: &Terrain, side: TerrainSide, other: &Terrain) {
    for along in 0..one.edge(side).0 {
        let there = other.sample(side.opposite(), along, 0);
        assert_eq!(
            one.heights[one.sample(side, along, 0)],
            other.heights[there]
        );
    }
}
