use super::*;

const OPEN_STRAIGHT: Path = Path {
    smooth: false,
    closed: false,
};
const OPEN_SMOOTH: Path = Path {
    smooth: true,
    closed: false,
};

fn zigzag() -> Vec<DVec3> {
    vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(4.0, 0.0, 3.0),
        DVec3::new(8.0, 1.0, 0.0),
        DVec3::new(12.0, 0.0, 3.0),
    ]
}

/// The distance along `table` of each point, found by walking the line.
fn distance_of(table: &PathTable, point: DVec3) -> f64 {
    let steps = 20_000;
    (0..=steps)
        .map(|step| table.length() * step as f64 / steps as f64)
        .min_by(|a, b| {
            table
                .position_at(*a)
                .distance(point)
                .total_cmp(&table.position_at(*b).distance(point))
        })
        .unwrap()
}

#[test]
fn a_straight_path_runs_point_to_point_and_measures_its_length() {
    let points = zigzag();
    let table = PathTable::build(&points, OPEN_STRAIGHT).unwrap();
    let length: f64 = points
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum();
    assert!((table.length() - length).abs() < 1e-9);
    // Each point is where its distance says.
    let mut along = 0.0;
    for (index, point) in points.iter().enumerate() {
        if index > 0 {
            along += points[index - 1].distance(*point);
        }
        assert!(table.position_at(along).distance(*point) < 1e-9, "{index}");
    }
    // Halfway along the first stretch, on the straight line.
    let half = points[0].distance(points[1]) * 0.5;
    assert!(
        table
            .position_at(half)
            .distance(points[0].lerp(points[1], 0.5))
            < 1e-9
    );
    assert!((table.direction_at(half) - (points[1] - points[0]).normalize()).length() < 1e-9);
    // Beyond the ends an open path holds to them.
    assert!(table.position_at(-5.0).distance(points[0]) < 1e-9);
    assert!(table.position_at(1e6).distance(points[3]) < 1e-9);
}

#[test]
fn a_smooth_path_passes_through_every_point_and_bends_between_them() {
    let points = zigzag();
    let straight = PathTable::build(&points, OPEN_STRAIGHT).unwrap();
    let table = PathTable::build(&points, OPEN_SMOOTH).unwrap();
    assert!(table.length() > straight.length());
    for point in &points {
        let along = distance_of(&table, *point);
        assert!(
            table.position_at(along).distance(*point) < 1e-3,
            "{point} at {along}"
        );
    }
    // The ends are the first and last points.
    assert!(table.position_at(0.0).distance(points[0]) < 1e-9);
    assert!(table.position_at(table.length()).distance(points[3]) < 1e-9);
    // Between two points it leaves the straight line.
    let middle = distance_of(&table, points[1]) * 0.5;
    let off = table.position_at(middle);
    let chord = points[0].lerp(points[1], 0.5);
    assert!(off.distance(chord) > 0.05, "{off} {chord}");
    // The direction turns smoothly through a point: no corner.
    let at = distance_of(&table, points[1]);
    let before = table.direction_at(at - 0.01);
    let after = table.direction_at(at + 0.01);
    assert!(before.dot(after) > 0.99, "{before} {after}");
}

#[test]
fn a_closed_path_joins_its_last_point_to_its_first() {
    let points = zigzag();
    for smooth in [false, true] {
        let open = PathTable::build(
            &points,
            Path {
                smooth,
                closed: false,
            },
        )
        .unwrap();
        let table = PathTable::build(
            &points,
            Path {
                smooth,
                closed: true,
            },
        )
        .unwrap();
        assert!(table.length() > open.length() + 11.0);
        // Its end is its start, and distances wrap round.
        assert!(table.position_at(table.length()).distance(points[0]) < 1e-9);
        let a = table.position_at(table.length() + 1.0);
        assert!(a.distance(table.position_at(1.0)) < 1e-9);
        assert!(
            table
                .position_at(-1.0)
                .distance(table.position_at(table.length() - 1.0))
                < 1e-9
        );
        // Just before the end it is on the way back to the first point.
        let back = table.position_at(table.length() - 0.5);
        assert!(back.distance(points[0]) < 0.6, "{smooth}: {back}");
        if smooth {
            // No corner at the join either.
            let before = table.direction_at(table.length() - 1e-4);
            let after = table.direction_at(1e-4);
            assert!(before.dot(after) > 0.999, "{before} {after}");
        }
    }
    // A last point on the first is dropped, not a zero-length stretch.
    let mut ring = zigzag();
    ring.push(ring[0]);
    let closed = Path {
        smooth: true,
        closed: true,
    };
    assert_eq!(PathTable::build(&ring, closed).unwrap().points().len(), 4);
}

#[test]
fn equal_steps_of_distance_are_equal_steps_along_the_line() {
    // Points far apart and close together: a curve sampled by its own
    // parameter would bunch up near the close ones.
    let points = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(20.0, 0.0, 0.0),
        DVec3::new(21.0, 0.0, 1.0),
        DVec3::new(21.0, 0.0, 20.0),
    ];
    for path in [OPEN_STRAIGHT, OPEN_SMOOTH] {
        let table = PathTable::build(&points, path).unwrap();
        let count = 200;
        let step = table.length() / count as f64;
        let places: Vec<_> = (0..=count)
            .map(|index| table.position_at(step * index as f64))
            .collect();
        for pair in places.windows(2) {
            let gap = pair[0].distance(pair[1]);
            // A chord is never longer than its arc, and only a little
            // shorter where the line bends (a 45 degree corner: 0.92).
            assert!(gap <= step * 1.0001, "{gap} {step}");
            assert!(gap >= step * 0.9, "{path:?}: {gap} {step}");
        }
    }
}

#[test]
fn the_nearest_distance_is_the_place_on_the_line_closest_to_a_point() {
    let points = zigzag();
    let straight = PathTable::build(&points, OPEN_STRAIGHT).unwrap();
    // Off the middle of the first stretch, square to it.
    let along = points[0].distance(points[1]) * 0.5;
    let middle = straight.position_at(along);
    let side = DVec3::new(3.0, 0.0, -4.0).normalize() * 2.0;
    assert!((straight.nearest(middle + side) - along).abs() < 1e-9);
    // Beyond the start it is the start; beyond the end, the end.
    assert_eq!(straight.nearest(DVec3::new(-10.0, 0.0, -10.0)), 0.0);
    assert!((straight.nearest(DVec3::new(30.0, 0.0, 5.0)) - straight.length()).abs() < 1e-9);
    // On a smooth path the place found is at least as near as any other.
    let smooth = PathTable::build(&points, OPEN_SMOOTH).unwrap();
    for probe in [
        DVec3::new(2.0, 3.0, 0.0),
        DVec3::new(7.0, -1.0, 4.0),
        DVec3::new(11.0, 2.0, 1.0),
    ] {
        let found = smooth.position_at(smooth.nearest(probe)).distance(probe);
        let best = (0..=5000)
            .map(|step| {
                smooth
                    .position_at(smooth.length() * step as f64 / 5000.0)
                    .distance(probe)
            })
            .fold(f64::INFINITY, f64::min);
        assert!(found <= best + 1e-3, "{probe}: {found} {best}");
    }
}

#[test]
fn a_path_with_fewer_than_two_points_has_no_table() {
    assert_eq!(PathTable::build(&[], OPEN_SMOOTH), None);
    assert_eq!(PathTable::build(&[DVec3::ONE], OPEN_SMOOTH), None);
    // Two points in one place are one point.
    assert_eq!(
        PathTable::build(&[DVec3::ONE, DVec3::ONE], OPEN_STRAIGHT),
        None
    );
    let closed = Path {
        smooth: true,
        closed: true,
    };
    assert_eq!(PathTable::build(&[DVec3::ONE], closed), None);
    assert_eq!(
        PathTable::build(&[DVec3::ZERO, DVec3::new(f64::NAN, 0.0, 0.0)], closed),
        None
    );
    let cache = PathCache::default();
    assert!(cache.table(&[DVec3::ONE], closed).is_none());
    assert!(cache.table(&[DVec3::ONE], closed).is_none());
    assert_eq!(cache.builds(), 1);
}

/// A hairpin's two stretches lie a unit apart. Searching near the last
/// place keeps to the stretch the camera is on, where the nearest place
/// anywhere would jump across.
#[test]
fn searching_near_the_last_place_does_not_jump_across_a_hairpin() {
    let points = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(40.0, 0.0, 0.0),
        DVec3::new(40.0, 0.0, 1.0),
        DVec3::new(0.0, 0.0, 1.0),
    ];
    let table = PathTable::build(&points, OPEN_STRAIGHT).unwrap();
    // On the first stretch, 10 along; the target is just over the middle
    // line on the far side.
    let target = DVec3::new(10.0, 0.0, 0.6);
    let anywhere = table.nearest(target);
    assert!((anywhere - (40.0 + 1.0 + 30.0)).abs() < 1e-9, "{anywhere}");
    let reach = table.length() * 0.25;
    let near = table.nearest_around(target, 10.0, reach);
    assert!((near - 10.0).abs() < 1e-9, "{near}");
}

/// A figure of eight crosses itself in the middle. A target walking along
/// the stretch the camera is on, through the crossing, keeps the camera on
/// that stretch.
#[test]
fn a_target_through_a_figure_of_eight_crossing_keeps_to_its_own_stretch() {
    let points: Vec<_> = (0..16)
        .map(|index| {
            let angle = std::f64::consts::TAU * index as f64 / 16.0;
            // A lemniscate: crosses itself at the origin.
            DVec3::new(10.0 * angle.sin(), 0.0, 10.0 * angle.sin() * angle.cos())
        })
        .collect();
    let closed = Path {
        smooth: true,
        closed: true,
    };
    let table = PathTable::build(&points, closed).unwrap();
    let reach = table.length() * 0.25;
    // Walk the path from just before the crossing to just after it; the
    // target is the path's own place, so the camera should follow it
    // through the crossing without jumping to the other stretch.
    let start = table.nearest(DVec3::new(-2.0, 0.0, 2.0));
    let mut last = start;
    for step in 1..=40 {
        let along = start + step as f64 * 0.1;
        let target = table.position_at(along);
        let found = table.nearest_around(target, last, reach);
        assert!(
            table.toward(along, found).abs() < 0.01,
            "step {step}: wanted {along}, found {found}"
        );
        last = found;
    }
}

#[test]
fn the_cache_measures_again_only_when_a_point_moves() {
    let cache = PathCache::default();
    let mut points = zigzag();
    let first = cache.table(&points, OPEN_SMOOTH).unwrap();
    let again = cache.table(&points, OPEN_SMOOTH).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(cache.builds(), 1);
    points[2].y += 1.0;
    let moved = cache.table(&points, OPEN_SMOOTH).unwrap();
    assert_eq!(cache.builds(), 2);
    assert_ne!(first.length(), moved.length());
    cache.table(&points, OPEN_STRAIGHT).unwrap();
    assert_eq!(cache.builds(), 3);
}

#[test]
fn a_path_round_trips_with_every_field_written() {
    use crate::component_scene::{Component, ComponentInstance};
    let instance = ComponentInstance {
        id: "rail-path".into(),
        enabled: true,
        kind: Component::Path(Path {
            smooth: false,
            closed: true,
        }),
    };
    let text = serde_json::to_string(&instance).unwrap();
    assert_eq!(
        text,
        r#"{"id":"rail-path","enabled":true,"type":"path","smooth":false,"closed":true}"#
    );
    let back: ComponentInstance = serde_json::from_str(&text).unwrap();
    assert_eq!(back, instance);
    let bare: ComponentInstance =
        serde_json::from_str(r#"{"id":"p","enabled":true,"type":"path"}"#).unwrap();
    assert_eq!(bare.kind, Component::Path(Path::default()));
    assert!(serde_json::from_str::<ComponentInstance>(
        r#"{"id":"p","enabled":true,"type":"path","points":[]}"#
    )
    .is_err());
}
