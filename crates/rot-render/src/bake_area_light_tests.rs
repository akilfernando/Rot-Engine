use super::*;

pub(super) fn light(sides: u32, half_size: [f32; 2], center: Vec3, axis: Vec3) -> AreaLight {
    let right = axis.any_orthonormal_vector();
    let area = if sides == 4 {
        4.0 * half_size[0] * half_size[1]
    } else {
        PI * half_size[0] * half_size[1]
    };
    AreaLight {
        center,
        right,
        up: axis.cross(right),
        axis,
        half_size,
        sides,
        two_sided: false,
        radiance: Vec3::ONE / area,
        inverse_range_sq: 0.0,
    }
}

/// The same light as many small points over its shape.
fn many_points(light: &AreaLight, point: Vec3, normal: Vec3) -> f32 {
    const N: usize = 400;
    let area = light.radiance.x.recip();
    let mut sum = 0.0;
    for cell in 0..N * N {
        let u = ((cell % N) as f64 + 0.5) / N as f64;
        let v = ((cell / N) as f64 + 0.5) / N as f64;
        let [x, y] = if light.sides == 4 {
            [2.0 * u - 1.0, 2.0 * v - 1.0]
        } else {
            let angle = std::f64::consts::TAU * v;
            [u.sqrt() * angle.cos(), u.sqrt() * angle.sin()]
        };
        let to = light.center - point
            + light.right * (light.half_size[0] * x as f32)
            + light.up * (light.half_size[1] * y as f32);
        let d2 = f64::from(to.length_squared());
        sum += f64::from(to.dot(normal).max(0.0) * to.dot(light.axis).max(0.0)) / (d2 * d2);
    }
    (sum * f64::from(area * light.radiance.x)) as f32 / (N * N) as f32
}

#[test]
fn an_area_light_in_a_bake_matches_many_small_points() {
    let down = Vec3::Y;
    for (sides, half, center, axis) in [
        (4, [1.0, 0.5], Vec3::new(0.0, 2.0, 0.0), down),
        // Close, and longer than it is far.
        (4, [6.0, 0.05], Vec3::new(1.0, 0.4, 0.2), down),
        // A window in a wall that the floor's plane cuts.
        (4, [1.5, 1.5], Vec3::new(0.0, 0.3, -2.0), Vec3::NEG_Z),
        (16, [1.0, 1.0], Vec3::new(0.0, 1.0, 0.0), down),
        (16, [0.4, 0.4], Vec3::new(3.0, 1.0, 1.0), Vec3::X),
        // Small and far: the point formula takes over near here.
        (4, [0.05, 0.05], Vec3::new(1.0, 7.0, 0.0), down),
        (16, [0.05, 0.05], Vec3::new(0.0, 3.0, 2.0), down),
    ] {
        let light = light(sides, half, center, axis);
        for point in [
            Vec3::ZERO,
            Vec3::new(0.7, 0.0, 0.4),
            Vec3::new(-2.0, 0.0, 1.0),
        ] {
            let normal = Vec3::Y;
            let reference = many_points(&light, point, normal);
            let lit = light.arriving(point, normal, [0.5; 2], |_| true).x;
            assert!(
                (lit - reference).abs() <= 0.01 * reference + 1e-6,
                "{sides} sides {half:?} at {center} on {point}: {lit} against {reference}"
            );
        }
    }
}

#[test]
fn a_small_area_light_far_away_arrives_as_a_point_of_its_intensity() {
    for sides in [4, 16] {
        let light = light(sides, [0.1, 0.1], Vec3::new(0.0, 20.0, 0.0), Vec3::Y);
        let lit = light.arriving(Vec3::ZERO, Vec3::Y, [0.5; 2], |_| true).x;
        assert!((lit * 400.0 - 1.0).abs() < 1e-3, "{sides}: {lit}");
    }
}

#[test]
fn a_one_sided_area_light_leaves_its_back_dark_in_a_bake() {
    let mut light = light(4, [1.0, 1.0], Vec3::new(0.0, -1.0, 0.0), Vec3::Y);
    let below = |light: &AreaLight| {
        light
            .arriving(Vec3::ZERO, Vec3::NEG_Y, [0.5; 2], |_| true)
            .x
    };
    assert_eq!(below(&light), 0.0);
    light.two_sided = true;
    assert!(below(&light) > 0.1);
    // Its own plane, where nothing of the shape shows, is dark either way.
    assert_eq!(
        light
            .arriving(Vec3::new(3.0, -1.0, 0.0), Vec3::Y, [0.5; 2], |_| true)
            .x,
        0.0
    );
}

#[test]
fn a_blocker_over_half_an_area_light_takes_half_of_a_bakes_light() {
    let light = light(4, [1.0, 1.0], Vec3::new(0.0, 4.0, 0.0), Vec3::Y);
    let open = light.arriving(Vec3::ZERO, Vec3::Y, [0.5; 2], |_| true).x;
    let half = light
        .arriving(Vec3::ZERO, Vec3::Y, [0.5; 2], |to| to.x > 0.0)
        .x;
    assert!((half / open - 0.5).abs() < 1e-3, "{half} of {open}");
}
