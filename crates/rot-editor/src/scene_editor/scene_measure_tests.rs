use super::*;

#[test]
fn distances_show_their_parts_with_decimals_that_suit_their_size() {
    let origin = DVec3::ZERO;
    assert_eq!(
        measurement(origin, DVec3::new(3.0, 0.0, -4.0)),
        ("5.00".into(), "X 3.00   Y 0.00   Z -4.00".into())
    );
    assert_eq!(
        measurement(origin, DVec3::new(0.0, -0.0001, 0.25)),
        ("0.250".into(), "X 0.000   Y 0.000   Z 0.250".into())
    );
    assert_eq!(
        measurement(DVec3::new(-100.0, 0.0, 0.0), DVec3::new(150.0, 0.0, 0.0)).0,
        "250.0"
    );
}

#[test]
fn a_third_click_starts_again_and_leaving_forgets() {
    let mut tool = MeasureTool::default();
    tool.enter();
    for n in 1..=3 {
        tool.click(DVec3::splat(f64::from(n)));
    }
    assert_eq!(tool.points(), [DVec3::splat(3.0)]);
    tool.toggle_vertex();
    assert!(tool.vertex());
    tool.exit();
    assert!(!tool.active() && !tool.vertex() && tool.points().is_empty());
}
