use super::*;
use glam::DMat4;

fn pair(spread: f64, radius: f64) -> Vec<MemberPlace> {
    [-spread, spread]
        .into_iter()
        .map(|x| MemberPlace {
            position: DVec3::new(x, 1.0, 0.0),
            radius,
        })
        .collect()
}

/// Whether a member and its radius are inside an orthographic view of
/// `size` at `aspect`, centred on `centre`, facing -Z.
fn inside_orthographic(member: &MemberPlace, centre: DVec2, size: f64, aspect: f64) -> bool {
    let half = DVec2::new(size * 0.5 * aspect, size * 0.5);
    let gap = (DVec2::new(member.position.x, member.position.y) - centre).abs();
    gap.x + member.radius <= half.x + 1e-9 && gap.y + member.radius <= half.y + 1e-9
}

/// Whether a member's centre and the points of its sphere nearest each
/// edge are inside a perspective view.
fn inside_perspective(
    member: &MemberPlace,
    eye: DVec3,
    rotation: DQuat,
    fov: f64,
    aspect: f64,
) -> bool {
    let tan_v = (fov.to_radians() * 0.5).tan();
    let tan_h = tan_v * aspect;
    let local = rotation.inverse() * (member.position - eye);
    let depth = -local.z;
    // The sphere's widest reach seen from the eye, as an angle.
    let pad = (member.radius / local.length()).asin();
    let up = (local.y.abs() / depth).atan() + pad;
    let across = (local.x.abs() / depth).atan() + pad;
    depth > 0.0 && up.tan() <= tan_v + 1e-9 && across.tan() <= tan_h + 1e-9
}

#[test]
fn an_orthographic_view_holds_every_member_at_three_spreads_within_its_limits() {
    let fit = GroupFit {
        min: 4.0,
        max: 30.0,
        margin: 0.5,
        damping: 0.0,
    };
    let plane = FollowPlane::new(
        DMat4::from_translation(DVec3::new(0.0, 1.0, 10.0)),
        DQuat::IDENTITY,
    );
    let centre = DVec2::new(0.0, 1.0);
    let aspect = 16.0 / 9.0;
    let mut sizes = Vec::new();
    for spread in [1.0, 5.0, 10.0] {
        let members = pair(spread, 1.0);
        let size = fit.orthographic_size(&plane, centre, aspect, &members, None);
        assert!(members
            .iter()
            .all(|member| inside_orthographic(member, centre, size, aspect)));
        sizes.push(size);
    }
    // Close together the minimum holds; apart the view grows with them.
    assert_eq!(sizes[0], 4.0);
    assert!(sizes[1] > sizes[0] && sizes[2] > sizes[1], "{sizes:?}");
    // (10 + 1 + 0.5) across each side at 16:9.
    assert!((sizes[2] - 2.0 * 11.5 / aspect).abs() < 1e-9);
    // Far apart the maximum holds, and a cap from bounds holds below it.
    let wide = pair(100.0, 1.0);
    assert_eq!(
        fit.orthographic_size(&plane, centre, aspect, &wide, None),
        30.0
    );
    assert_eq!(
        fit.orthographic_size(&plane, centre, aspect, &wide, Some(12.0)),
        12.0
    );
    // A cap below the minimum gives way to the minimum.
    assert_eq!(
        fit.orthographic_size(&plane, centre, aspect, &wide, Some(1.0)),
        4.0
    );
}

#[test]
fn a_perspective_view_holds_every_member_at_three_spreads_within_its_limits() {
    let fit = GroupFit {
        min: 20.0,
        max: 100.0,
        margin: 0.5,
        damping: 0.0,
    };
    let eye = DVec3::new(0.0, 4.0, 20.0);
    let rotation =
        crate::camera_look_at::aim(eye, DVec3::new(0.0, 1.0, 0.0), DQuat::IDENTITY).unwrap();
    let aspect = 16.0 / 9.0;
    let mut fovs = Vec::new();
    for spread in [0.5, 6.0, 12.0] {
        let members = pair(spread, 1.0);
        let fov = fit.field_of_view(eye, rotation, aspect, &members);
        assert!(
            members
                .iter()
                .all(|member| inside_perspective(member, eye, rotation, fov, aspect)),
            "{spread}: {fov}"
        );
        fovs.push(fov);
    }
    assert_eq!(fovs[0], 20.0);
    assert!(fovs[1] > fovs[0] && fovs[2] > fovs[1], "{fovs:?}");
    // Very far apart, or one behind the camera, takes the maximum.
    assert_eq!(
        fit.field_of_view(eye, rotation, aspect, &pair(500.0, 1.0)),
        100.0
    );
    let behind = [MemberPlace {
        position: DVec3::new(0.0, 4.0, 30.0),
        radius: 1.0,
    }];
    assert_eq!(fit.field_of_view(eye, rotation, aspect, &behind), 100.0);
}

#[test]
fn damping_covers_95_percent_of_a_change_in_its_time_and_limits_are_checked() {
    let fit = GroupFit {
        damping: 0.5,
        ..GroupFit::new(4.0, 30.0)
    };
    let mut size = 4.0;
    for _ in 0..30 {
        size = fit.step(size, 14.0, 1.0 / 60.0);
    }
    assert!(((size - 4.0) / 10.0 - 0.9502).abs() < 1e-3, "{size}");
    let at_once = GroupFit {
        damping: 0.0,
        ..fit
    };
    assert_eq!(at_once.step(4.0, 14.0, 1.0 / 60.0), 14.0);
    assert!(fit.validate("c", GroupFit::SIZE).is_ok());
    for bad in [
        GroupFit::new(5.0, 4.0),
        GroupFit::new(0.0, 4.0),
        GroupFit {
            margin: -1.0,
            ..fit
        },
        GroupFit {
            damping: 11.0,
            ..fit
        },
    ] {
        assert!(bad.validate("c", GroupFit::SIZE).is_err(), "{bad:?}");
    }
    assert!(GroupFit::new(4.0, 30.0)
        .validate("c", GroupFit::FOV)
        .is_err());
    assert_eq!(
        serde_json::to_value(GroupFit {
            margin: 0.0,
            damping: 0.0,
            ..fit
        })
        .unwrap(),
        serde_json::json!({"min": 4.0, "max": 30.0})
    );
}
