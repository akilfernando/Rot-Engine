use super::*;
use crate::component_scene::{CameraClip, TransformCameraPose, TransformProjection};

fn pose(projection: TransformProjection, clip: Option<CameraClip>) -> TransformCameraPose {
    // Looking down and to the side so no axis lines up with the world's.
    let forward = DVec3::new(0.3, -0.4, -1.0).normalize();
    let right = forward.cross(DVec3::Y).normalize();
    let up = right.cross(forward);
    TransformCameraPose {
        eye: [1.5, 4.0, 9.0],
        forward: forward.as_vec3().to_array(),
        up: up.as_vec3().to_array(),
        projection,
        aspect_ratio: None,
        clip,
    }
}

fn perspective() -> TransformCameraPose {
    pose(
        TransformProjection::Perspective {
            vertical_fov_degrees: 60.,
        },
        None,
    )
}

fn orthographic() -> TransformCameraPose {
    pose(
        TransformProjection::Orthographic { vertical_size: 12. },
        Some(CameraClip {
            near: 0.5,
            far: Some(200.),
        }),
    )
}

/// Distance from `point` to the line of `ray`.
fn miss(ray: &ScreenRay, point: [f64; 3]) -> f64 {
    let origin = DVec3::from_array(ray.origin);
    let direction = DVec3::from_array(ray.direction);
    let offset = DVec3::from_array(point) - origin;
    (offset - direction * offset.dot(direction)).length()
}

fn views() -> Vec<(&'static str, ScreenView)> {
    let screen = |size, split, aspect, viewport| GameScreen {
        size,
        split,
        active_aspect: aspect,
        active_viewport: viewport,
    };
    vec![
        (
            "full odd size",
            ScreenView::resolve(
                Some(&screen([1279, 721], false, None, None)),
                ScreenTarget::Gameplay { viewport: None },
                None,
            )
            .unwrap(),
        ),
        (
            "fixed aspect with bars",
            ScreenView::resolve(
                Some(&screen([1001, 999], false, Some(16. / 9.), None)),
                ScreenTarget::Gameplay { viewport: None },
                Some(16. / 9.),
            )
            .unwrap(),
        ),
        (
            "left half of a split screen",
            ScreenView::resolve(
                Some(&screen([1280, 720], true, None, Some([0., 0., 0.5, 1.]))),
                ScreenTarget::Gameplay {
                    viewport: Some([0., 0., 0.5, 1.]),
                },
                None,
            )
            .unwrap(),
        ),
        (
            "corner viewport with its own aspect",
            ScreenView::resolve(
                Some(&screen([1280, 720], true, None, Some([0., 0., 0.5, 1.]))),
                ScreenTarget::Viewport {
                    rect: [0.7, 0.05, 0.27, 0.3],
                },
                Some(1.),
            )
            .unwrap(),
        ),
        ("render texture", ScreenView::texture([257, 129]).unwrap()),
        (
            "tall window",
            ScreenView::resolve(
                Some(&screen([333, 1111], false, None, None)),
                ScreenTarget::Gameplay { viewport: None },
                None,
            )
            .unwrap(),
        ),
    ]
}

#[test]
fn a_point_on_screen_and_back_lies_on_the_ray_for_every_camera_and_view() {
    let points = [
        [0.0, 0.0, 0.0],
        [2.5, 1.0, -3.0],
        [-1.0, 3.5, 2.0],
        [4.0, -2.0, -12.0],
    ];
    let mut inside = 0;
    for (camera, pose) in [
        ("perspective", perspective()),
        ("orthographic", orthographic()),
    ] {
        for (name, view) in views() {
            for point in points {
                let screen = world_to_screen(&pose, &view, point).unwrap();
                assert!(screen.depth > 0.0, "{camera} {name} {point:?}");
                let pixel = screen.pixel.expect("in front");
                if !view.contains(pixel) {
                    assert!(!screen.visible);
                    assert!(screen_ray(&pose, &view, pixel).is_none());
                    continue;
                }
                let ray = screen_ray(&pose, &view, pixel).unwrap();
                // 1e-9 of a unit per unit of depth: f64 throughout.
                assert!(
                    miss(&ray, point) < 1e-9 * screen.depth.max(1.0),
                    "{camera} {name} {point:?} missed by {}",
                    miss(&ray, point)
                );
                assert!((DVec3::from_array(ray.direction).length() - 1.0).abs() < 1e-12);
                inside += 1;
            }
        }
    }
    // Most of the 48 cases are on screen; the rest checked the refusal.
    assert!(inside >= 30, "only {inside} points were on screen");
}

#[test]
fn a_pixel_to_a_ray_and_back_returns_the_same_pixel() {
    for (camera, pose) in [
        ("perspective", perspective()),
        ("orthographic", orthographic()),
    ] {
        for (name, view) in views() {
            for [u, v] in [
                [0.5, 0.5],
                [0.0, 0.0],
                [1.0, 1.0],
                [0.13, 0.87],
                [0.999, 0.001],
            ] {
                let pixel = [
                    view.min[0] + u * view.size[0],
                    view.min[1] + v * view.size[1],
                ];
                let ray = screen_ray(&pose, &view, pixel).unwrap();
                let point = DVec3::from_array(ray.origin) + DVec3::from_array(ray.direction) * 7.0;
                let back = world_to_screen(&pose, &view, point.to_array()).unwrap();
                let back = back.pixel.unwrap();
                assert!(
                    (back[0] - pixel[0]).abs() < 1e-6 && (back[1] - pixel[1]).abs() < 1e-6,
                    "{camera} {name} {pixel:?} came back as {back:?}"
                );
            }
        }
    }
}

#[test]
fn the_centre_pixel_looks_straight_ahead_and_rays_start_on_the_near_plane() {
    let view = ScreenView::texture([200, 100]).unwrap();
    let pose = perspective();
    let ray = screen_ray(&pose, &view, [100., 50.]).unwrap();
    let forward = DVec3::from_array(pose.forward.map(f64::from)).normalize();
    assert!((DVec3::from_array(ray.direction) - forward).length() < 1e-6);
    let eye = DVec3::from_array(pose.eye.map(f64::from));
    let corner = screen_ray(&pose, &view, [0., 0.]).unwrap();
    let along = (DVec3::from_array(corner.origin) - eye).dot(forward);
    assert!((along - DEFAULT_NEAR).abs() < 1e-9);
    // An orthographic ray is parallel to the view and offset by half the size.
    let pose = orthographic();
    let top = screen_ray(&pose, &view, [100., 0.]).unwrap();
    let centre = screen_ray(&pose, &view, [100., 50.]).unwrap();
    assert_eq!(top.direction, centre.direction);
    let gap = DVec3::from_array(top.origin) - DVec3::from_array(centre.origin);
    assert!((gap.length() - 6.0).abs() < 1e-6);
}

#[test]
fn behind_and_outside_points_are_reported_not_placed() {
    let view = ScreenView::texture([640, 480]).unwrap();
    for pose in [perspective(), orthographic()] {
        let eye = DVec3::from_array(pose.eye.map(f64::from));
        let forward = DVec3::from_array(pose.forward.map(f64::from)).normalize();
        let behind = world_to_screen(&pose, &view, (eye - forward * 3.0).to_array()).unwrap();
        assert_eq!(behind.pixel, None);
        assert!(!behind.visible);
        assert!((behind.depth + 3.0).abs() < 1e-6);
        // Level with the eye is behind too: it has no place on the screen.
        let level = world_to_screen(&pose, &view, eye.to_array()).unwrap();
        assert_eq!(level.pixel, None);
        // Far to the side: a pixel outside the view, and not visible.
        let right = forward.cross(DVec3::from_array(pose.up.map(f64::from)));
        let wide = world_to_screen(
            &pose,
            &view,
            (eye + forward * 5.0 + right * 500.0).to_array(),
        )
        .unwrap();
        let pixel = wide.pixel.unwrap();
        assert!(pixel[0] > 640.0);
        assert!(!wide.visible);
        // Between the eye and the near plane: placed, but not drawn.
        let near = world_to_screen(&pose, &view, (eye + forward * 0.05).to_array()).unwrap();
        assert!(near.pixel.is_some() && !near.visible);
    }
    // Past a far plane.
    let pose = orthographic();
    let eye = DVec3::from_array(pose.eye.map(f64::from));
    let forward = DVec3::from_array(pose.forward.map(f64::from)).normalize();
    let far = world_to_screen(&pose, &view, (eye + forward * 250.0).to_array()).unwrap();
    assert!(far.pixel.is_some() && !far.visible);
    // Rays outside the rectangle are refused.
    for pixel in [[-0.5, 10.0], [10.0, 480.5], [641.0, 0.0]] {
        assert_eq!(screen_ray(&perspective(), &view, pixel), None);
    }
}

#[test]
fn views_are_measured_from_the_gameplay_cameras_content() {
    let screen = GameScreen {
        size: [1000, 1000],
        split: false,
        active_aspect: Some(2.0),
        active_viewport: None,
    };
    // Bars above and below; the mouse origin is the content's top left.
    let view = ScreenView::resolve(
        Some(&screen),
        ScreenTarget::Gameplay { viewport: None },
        Some(2.0),
    )
    .unwrap();
    assert_eq!(view.min, [0., 0.]);
    assert_eq!(view.size, [1000., 500.]);
    assert_eq!(view.aspect, 2.0);
    // A split screen: the right-hand viewport is measured from the left
    // one's corner, which is where the mouse is measured from.
    let screen = GameScreen {
        size: [1281, 720],
        split: true,
        active_aspect: None,
        active_viewport: Some([0., 0., 0.5, 1.]),
    };
    let left = ScreenView::resolve(
        Some(&screen),
        ScreenTarget::Gameplay {
            viewport: Some([0., 0., 0.5, 1.]),
        },
        None,
    )
    .unwrap();
    assert_eq!(left.min, [0., 0.]);
    assert_eq!(left.size, [641., 720.]);
    let right = ScreenView::resolve(
        Some(&screen),
        ScreenTarget::Viewport {
            rect: [0.5, 0., 0.5, 1.],
        },
        None,
    )
    .unwrap();
    assert_eq!(right.min, [641., 0.]);
    assert_eq!(right.size, [640., 720.]);
    assert!((right.aspect - 640. / 720.).abs() < 1e-12);
    // No Game view: gameplay and viewport cameras have no screen.
    for target in [
        ScreenTarget::Gameplay { viewport: None },
        ScreenTarget::Viewport {
            rect: [0., 0., 1., 1.],
        },
    ] {
        assert_eq!(ScreenView::resolve(None, target, None), None);
    }
    assert!(ScreenView::resolve(None, ScreenTarget::Texture { size: [4, 4] }, None).is_some());
}
