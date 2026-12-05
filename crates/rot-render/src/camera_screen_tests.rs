//! Lua's screen conversions against the matrices and rectangles the Game
//! view draws with.
use super::*;
use rot_scene::camera_screen::{self, GameScreen, ScreenTarget, ScreenView};
use rot_scene::component_scene::{CameraClip, TransformCameraPose, TransformProjection};

fn pose(projection: TransformProjection, aspect_ratio: Option<f32>) -> TransformCameraPose {
    let forward = Vec3::new(-0.2, -0.35, -1.0).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    TransformCameraPose {
        eye: [0.5, 3.0, 7.0],
        forward: forward.to_array(),
        up: right.cross(forward).to_array(),
        projection,
        aspect_ratio,
        clip: match projection {
            TransformProjection::Perspective { .. } => None,
            TransformProjection::Orthographic { .. } => Some(CameraClip {
                near: 0.2,
                far: Some(80.0),
            }),
        },
    }
}

/// Project with the renderer's own matrices into a pixel rectangle.
fn drawn(matrices: (Mat4, Mat4, Mat4), rect: [f64; 4], point: Vec3) -> [f64; 2] {
    let clip = matrices.1 * matrices.0 * point.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    [
        rect[0] + (f64::from(ndc.x) + 1.0) * 0.5 * rect[2],
        rect[1] + (1.0 - f64::from(ndc.y)) * 0.5 * rect[3],
    ]
}

fn points() -> [Vec3; 4] {
    [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.5, 0.5, -2.0),
        Vec3::new(-1.0, 1.5, 1.0),
        Vec3::new(0.3, -0.4, -6.0),
    ]
}

fn agree(
    case: &str,
    pose: &TransformCameraPose,
    view: &ScreenView,
    expected: [f64; 2],
    point: Vec3,
) {
    let screen = camera_screen::world_to_screen(pose, view, point.as_dvec3().to_array()).unwrap();
    let pixel = screen.pixel.unwrap();
    // Matrices are f32: a thousandth of a pixel at these sizes.
    assert!(
        (pixel[0] - expected[0]).abs() < 2e-3 && (pixel[1] - expected[1]).abs() < 2e-3,
        "{case}: {pixel:?} where the renderer draws {expected:?}"
    );
}

#[test]
fn lua_screen_points_match_the_gameplay_camera_as_drawn() {
    let lenses = [
        TransformProjection::Perspective {
            vertical_fov_degrees: 55.0,
        },
        TransformProjection::Orthographic { vertical_size: 9.0 },
    ];
    for projection in lenses {
        for (size, aspect) in [
            ([1279_u32, 721_u32], None),
            ([1001, 999], Some(16.0_f32 / 9.0)),
            ([333, 1111], Some(0.75)),
        ] {
            let pose = pose(projection, aspect);
            // The single-view path: bars from the fixed aspect, projection at
            // the fixed aspect or the view's own.
            let [x, y, w, h] = camera_content_pixels(size, aspect);
            let matrices =
                transform_camera_matrices(pose, size[0] as f32 / size[1] as f32).unwrap();
            let screen = GameScreen {
                size,
                split: false,
                active_aspect: aspect,
                active_viewport: None,
            };
            let view = ScreenView::resolve(
                Some(&screen),
                ScreenTarget::Gameplay { viewport: None },
                aspect,
            )
            .unwrap();
            for point in points() {
                // The mouse is measured from the content's corner.
                let mut expected = drawn(matrices, [0.0, 0.0, w.into(), h.into()], point);
                if aspect.is_none() {
                    // The renderer uses the window's shape; the conversion
                    // uses the same pixels' shape.
                    expected = drawn(
                        transform_camera_matrices(pose, w as f32 / h as f32).unwrap(),
                        [0.0, 0.0, w.into(), h.into()],
                        point,
                    );
                }
                agree(
                    &format!("{projection:?} {size:?} {x},{y}"),
                    &pose,
                    &view,
                    expected,
                    point,
                );
            }
        }
    }
}

#[test]
fn lua_screen_points_match_split_screen_viewports_and_render_textures() {
    let size = [1281_u32, 719_u32];
    let primary = [0.0_f32, 0.0, 0.5, 1.0];
    for projection in [
        TransformProjection::Perspective {
            vertical_fov_degrees: 70.0,
        },
        TransformProjection::Orthographic { vertical_size: 4.0 },
    ] {
        // The primary camera draws at its viewport's shape.
        let active = pose(projection, None);
        let region = camera_presentation_viewport(size, primary);
        let matrices = transform_camera_matrices(
            TransformCameraPose {
                aspect_ratio: None,
                ..active
            },
            region[2] as f32 / region[3] as f32,
        )
        .unwrap();
        let screen = GameScreen {
            size,
            split: true,
            active_aspect: None,
            active_viewport: Some(primary),
        };
        let view = ScreenView::resolve(
            Some(&screen),
            ScreenTarget::Gameplay {
                viewport: Some(primary),
            },
            None,
        )
        .unwrap();
        for point in points() {
            let expected = drawn(matrices, [0.0, 0.0, region[2], region[3]], point);
            agree("primary viewport", &active, &view, expected, point);
        }
        // A second viewport with its own fixed aspect, letterboxed inside its
        // rectangle, measured from the primary viewport's corner.
        let rect = [0.55_f32, 0.1, 0.4, 0.37];
        let second = pose(projection, Some(1.25));
        let outer = camera_presentation_viewport(size, rect);
        let [x, y, w, h] = camera_content_pixels([outer[2] as u32, outer[3] as u32], Some(1.25));
        let matrices = transform_camera_matrices(second, w as f32 / h as f32).unwrap();
        let view = ScreenView::resolve(Some(&screen), ScreenTarget::Viewport { rect }, Some(1.25))
            .unwrap();
        for point in points() {
            let expected = drawn(
                matrices,
                [
                    outer[0] + f64::from(x) - region[0],
                    outer[1] + f64::from(y) - region[1],
                    w.into(),
                    h.into(),
                ],
                point,
            );
            agree("second viewport", &second, &view, expected, point);
        }
        // A render texture: the texture's own pixels and shape.
        let texture = [300_u32, 171_u32];
        let matrices = transform_camera_matrices_at_aspect(second, 300.0 / 171.0).unwrap();
        let view =
            ScreenView::resolve(None, ScreenTarget::Texture { size: texture }, Some(1.25)).unwrap();
        for point in points() {
            let expected = drawn(matrices, [0.0, 0.0, 300.0, 171.0], point);
            agree("render texture", &second, &view, expected, point);
        }
    }
}

/// The presentation's viewport rectangle in the Game view, as `[x, y, w, h]`.
fn camera_presentation_viewport(size: [u32; 2], rect: [f32; 4]) -> [f64; 4] {
    let [x0, y0, x1, y1] = rot_scene::camera_screen::viewport_pixels(size, rect).unwrap();
    [x0, y0, x1 - x0, y1 - y0].map(f64::from)
}
