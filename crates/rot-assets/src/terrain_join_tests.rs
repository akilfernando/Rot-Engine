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
        check_light(&made, *side, other, FADE + 2);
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
    // Once more changes next to nothing: near a corner two slopes compete.
    if let Some(again) = made.matched(&neighbors).unwrap() {
        let moved = (again.heights.iter().zip(&made.heights))
            .map(|(is, was)| is.abs_diff(*was))
            .max();
        println!("matched again: {moved:?} of 65,535");
        assert!(moved < Some(400), "{moved:?}");
        for (side, other) in &around {
            check_edge(&again, *side, other);
        }
    }
    // The order they are given in does not count.
    let mut turned = neighbors.clone();
    turned.reverse();
    assert_eq!(ours.matched(&turned).unwrap().unwrap(), made);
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
        "above or below",
    );
    refused(&[beside(East, &same), beside(East, &same)], "same side");
    let higher = ground(40, 40, [0, -39], 11.0, 0.0);
    refused(&[beside(East, &same), beside(North, &higher)], "corner");
    let narrow = ground(40, 4, [0, 0], 8.0, 0.0);
    let error = narrow
        .matched(&[beside(North, &ground(40, 40, [0, -39], 8.0, 0.0))])
        .unwrap_err();
    assert!(error.to_string().contains("at least 5 samples"));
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
