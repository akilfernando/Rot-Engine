//! Convert between a camera's view and pixels of the Game content with the
//! same rectangles and projection the renderer draws with.
//!
//! Pixels are physical window pixels measured from the top left of the area
//! `host.mouse_position()` reports in: the content of the camera the Game
//! view shows. Render Scale changes only the resolution the scene renders
//! at, which the composite stretches back over the same rectangle, so it
//! never enters these conversions.
use crate::component_scene::{TransformCameraPose, TransformProjection};
use glam::DVec3;

/// The renderer's near and far planes for a perspective camera without a
/// Clip setting.
pub const DEFAULT_NEAR: f64 = 0.1;
pub const DEFAULT_FAR: f64 = 1000.0;

/// Largest centered content rectangle in physical pixels, `[x, y, w, h]`.
/// An odd spare pixel falls on the right or bottom edge.
pub fn content_pixels(size: [u32; 2], aspect: Option<f32>) -> [u32; 4] {
    let [width, height] = size;
    let (mut w, mut h) = (width, height);
    if let Some(aspect) = aspect {
        let aspect = f64::from(aspect);
        if f64::from(width) > f64::from(height) * aspect {
            w = ((f64::from(height) * aspect).round() as u32).clamp(1, width);
        } else {
            h = ((f64::from(width) / aspect).round() as u32).clamp(1, height);
        }
    }
    [(width - w) / 2, (height - h) / 2, w, h]
}

/// A normalized viewport rectangle, measured from the bottom left, in a
/// parent of `size` pixels: `[min_x, min_y, max_x, max_y]` from the top left.
pub fn viewport_pixels(size: [u32; 2], [x, y, w, h]: [f32; 4]) -> Option<[u32; 4]> {
    let edge = |v: f32, axis: usize| {
        let extent = f64::from(size[axis]);
        // An endpoint computed as start + length can differ from the same
        // authored start by one f32 ulp (for example 0.1 + 0.6 and 0.7).
        // Treat both sides of a half-pixel tie as the upper pixel.
        let precise = (f64::from(v.clamp(0., 1.)) + f64::from(f32::EPSILON)) * extent;
        (precise.round() as u32).min(size[axis])
    };
    // Round vertical edges in the authored bottom-left direction as well so
    // every occurrence of a shared boundary snaps to the same physical pixel.
    let rect = [
        edge(x, 0),
        size[1] - edge(y + h, 1),
        edge(x + w, 0),
        size[1] - edge(y, 1),
    ];
    (rect[2] > rect[0] && rect[3] > rect[1]).then_some(rect)
}

/// Where a camera's image lies on the screen and the width-to-height ratio
/// its projection uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenView {
    /// Top-left corner in pixels from the origin of the pixel space.
    pub min: [f64; 2],
    pub size: [f64; 2],
    pub aspect: f64,
}

/// What a camera draws into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScreenTarget {
    /// A gameplay camera: the whole Game view, or its primary viewport.
    Gameplay { viewport: Option<[f32; 4]> },
    /// A viewport drawn beside or over the gameplay camera's.
    Viewport { rect: [f32; 4] },
    /// A render texture of this size.
    Texture { size: [u32; 2] },
}

/// The Game view the conversions measure in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameScreen {
    /// The Game view's size in physical pixels, before any bars.
    pub size: [u32; 2],
    /// Whether the frame draws more than one viewport.
    pub split: bool,
    /// The fixed aspect and primary viewport of the camera the view shows.
    pub active_aspect: Option<f32>,
    pub active_viewport: Option<[f32; 4]>,
}

impl ScreenView {
    fn from_pixels([x, y, w, h]: [u32; 4], aspect: Option<f32>) -> Option<Self> {
        (w > 0 && h > 0).then(|| Self {
            min: [f64::from(x), f64::from(y)],
            size: [f64::from(w), f64::from(h)],
            aspect: aspect.map_or(f64::from(w) / f64::from(h), f64::from),
        })
    }

    /// A render texture camera fills its texture at the texture's aspect.
    pub fn texture(size: [u32; 2]) -> Option<Self> {
        Self::from_pixels([0, 0, size[0], size[1]], None)
    }

    /// A gameplay camera with this fixed aspect and primary viewport, as the
    /// Game view would draw it, relative to the Game view's top left. Bars
    /// keep a fixed aspect; a split view draws the primary camera at its
    /// viewport's own shape.
    pub fn gameplay(
        surface: [u32; 2],
        split: bool,
        aspect: Option<f32>,
        viewport: Option<[f32; 4]>,
    ) -> Option<Self> {
        let parent = content_pixels(surface, aspect);
        if !split && viewport.is_none() {
            return Self::from_pixels(parent, aspect);
        }
        let [x0, y0, x1, y1] =
            viewport_pixels([parent[2], parent[3]], viewport.unwrap_or([0., 0., 1., 1.]))?;
        Self::from_pixels([parent[0] + x0, parent[1] + y0, x1 - x0, y1 - y0], None)
    }

    /// An additional viewport inside the gameplay camera's bars, with its
    /// own bars for a fixed aspect, relative to the Game view's top left.
    pub fn viewport(
        surface: [u32; 2],
        active_aspect: Option<f32>,
        rect: [f32; 4],
        aspect: Option<f32>,
    ) -> Option<Self> {
        let parent = content_pixels(surface, active_aspect);
        let [x0, y0, x1, y1] = viewport_pixels([parent[2], parent[3]], rect)?;
        let [x, y, w, h] = content_pixels([x1 - x0, y1 - y0], aspect);
        Self::from_pixels([parent[0] + x0 + x, parent[1] + y0 + y, w, h], aspect)
    }

    /// Resolve a camera's view in the pixel space of `host.mouse_position()`.
    /// A gameplay camera that is not the active one answers as if it were.
    pub fn resolve(
        screen: Option<&GameScreen>,
        target: ScreenTarget,
        aspect: Option<f32>,
    ) -> Option<Self> {
        match target {
            ScreenTarget::Texture { size } => Self::texture(size),
            ScreenTarget::Gameplay { viewport } => {
                let screen = screen?;
                let view = Self::gameplay(screen.size, screen.split, aspect, viewport)?;
                Some(view.measured_from(view.min))
            }
            ScreenTarget::Viewport { rect } => {
                let screen = screen?;
                let origin = Self::gameplay(
                    screen.size,
                    screen.split,
                    screen.active_aspect,
                    screen.active_viewport,
                )?
                .min;
                Some(
                    Self::viewport(screen.size, screen.active_aspect, rect, aspect)?
                        .measured_from(origin),
                )
            }
        }
    }

    fn measured_from(self, origin: [f64; 2]) -> Self {
        Self {
            min: [self.min[0] - origin[0], self.min[1] - origin[1]],
            ..self
        }
    }

    /// Normalized device coordinates of a pixel, or `None` outside the view.
    fn ndc(&self, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
        let u = (x - self.min[0]) / self.size[0];
        let v = (y - self.min[1]) / self.size[1];
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([2. * u - 1., 1. - 2. * v])
    }

    fn pixel(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.min[0] + (x + 1.) * 0.5 * self.size[0],
            self.min[1] + (1. - y) * 0.5 * self.size[1],
        ]
    }

    fn contains(&self, [x, y]: [f64; 2]) -> bool {
        (self.min[0]..=self.min[0] + self.size[0]).contains(&x)
            && (self.min[1]..=self.min[1] + self.size[1]).contains(&y)
    }
}

/// A world-space ray from the near plane through a pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRay {
    pub origin: [f64; 3],
    /// Unit length.
    pub direction: [f64; 3],
}

/// Where a world point appears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenPoint {
    /// `None` when the point is level with or behind the camera.
    pub pixel: Option<[f64; 2]>,
    /// Distance in front of the camera along its view direction.
    pub depth: f64,
    /// In front of the near plane, within the far plane and inside the view.
    pub visible: bool,
}

struct Lens {
    eye: DVec3,
    forward: DVec3,
    right: DVec3,
    up: DVec3,
    near: f64,
    far: f64,
    /// Half extents of the view: tangents for perspective, world units for
    /// orthographic.
    half: [f64; 2],
    perspective: bool,
}

impl Lens {
    fn new(pose: &TransformCameraPose, aspect: f64) -> Option<Self> {
        let eye = DVec3::from_array(pose.eye.map(f64::from));
        let forward = DVec3::from_array(pose.forward.map(f64::from)).try_normalize()?;
        let right = forward
            .cross(DVec3::from_array(pose.up.map(f64::from)))
            .try_normalize()?;
        let up = right.cross(forward);
        let near = pose.clip.map_or(DEFAULT_NEAR, |clip| f64::from(clip.near));
        let (half_height, perspective, far) = match pose.projection {
            TransformProjection::Perspective {
                vertical_fov_degrees,
            } => (
                (f64::from(vertical_fov_degrees).to_radians() * 0.5).tan(),
                true,
                match pose.clip {
                    None => DEFAULT_FAR,
                    Some(clip) => clip.far.map_or(f64::INFINITY, f64::from),
                },
            ),
            TransformProjection::Orthographic { vertical_size } => (
                f64::from(vertical_size) * 0.5,
                false,
                pose.clip
                    .and_then(|clip| clip.far)
                    .map_or(DEFAULT_FAR, f64::from),
            ),
        };
        (eye.is_finite() && half_height.is_finite() && aspect.is_finite() && aspect > 0.).then_some(
            Self {
                eye,
                forward,
                right,
                up,
                near,
                far,
                half: [half_height * aspect, half_height],
                perspective,
            },
        )
    }
}

/// The ray through a pixel of `view`, starting on the near plane. `None`
/// when the pixel is outside the camera's rectangle.
pub fn screen_ray(
    pose: &TransformCameraPose,
    view: &ScreenView,
    pixel: [f64; 2],
) -> Option<ScreenRay> {
    let [x, y] = view.ndc(pixel)?;
    let lens = Lens::new(pose, view.aspect)?;
    let side = lens.right * (x * lens.half[0]) + lens.up * (y * lens.half[1]);
    let (origin, direction) = if lens.perspective {
        let direction = (lens.forward + side).normalize();
        (
            lens.eye + direction * (lens.near / direction.dot(lens.forward)),
            direction,
        )
    } else {
        (lens.eye + side + lens.forward * lens.near, lens.forward)
    };
    (origin.is_finite() && direction.is_finite()).then(|| ScreenRay {
        origin: origin.to_array(),
        direction: direction.to_array(),
    })
}

/// Where a world point appears in `view`.
pub fn world_to_screen(
    pose: &TransformCameraPose,
    view: &ScreenView,
    point: [f64; 3],
) -> Option<ScreenPoint> {
    let lens = Lens::new(pose, view.aspect)?;
    let offset = DVec3::from_array(point) - lens.eye;
    let depth = offset.dot(lens.forward);
    if !depth.is_finite() {
        return None;
    }
    let pixel = (depth > 0.).then(|| {
        let scale = if lens.perspective { depth } else { 1. };
        view.pixel([
            offset.dot(lens.right) / (scale * lens.half[0]),
            offset.dot(lens.up) / (scale * lens.half[1]),
        ])
    });
    let pixel = pixel.filter(|pixel| pixel.iter().all(|value| value.is_finite()));
    Some(ScreenPoint {
        pixel,
        depth,
        visible: depth >= lens.near
            && depth <= lens.far
            && pixel.is_some_and(|pixel| view.contains(pixel)),
    })
}

/// The pose a Snap to Pixels camera draws from: its position rounded, along
/// its own right and up axes, to the world size of one drawn pixel, the
/// view's vertical size divided by the `drawn` height in pixels. The grid is
/// anchored on the world origin and, across an odd number of pixels, moved
/// half a pixel, so the world's whole-pixel positions fall on pixel edges.
/// A perspective pose, or an empty size, is returned unchanged. Only the
/// renderer uses the result; the camera's own pose is not changed.
pub fn snap_to_pixels(pose: TransformCameraPose, drawn: [u32; 2]) -> TransformCameraPose {
    let TransformProjection::Orthographic { vertical_size } = pose.projection else {
        return pose;
    };
    if drawn.contains(&0) || !(vertical_size.is_finite() && vertical_size > 0.0) {
        return pose;
    }
    let unit = f64::from(vertical_size) / f64::from(drawn[1]);
    let forward = DVec3::from_array(pose.forward.map(f64::from));
    let Some(right) = forward
        .cross(DVec3::from_array(pose.up.map(f64::from)))
        .try_normalize()
    else {
        return pose;
    };
    let Some(up) = right.cross(forward).try_normalize() else {
        return pose;
    };
    let eye = DVec3::from_array(pose.eye.map(f64::from));
    let round = |along: DVec3, pixels: u32| {
        let half = if pixels % 2 == 1 { 0.5 } else { 0.0 };
        let at = eye.dot(along) / unit;
        ((at - half).round() + half - at) * unit
    };
    let snapped = eye + right * round(right, drawn[0]) + up * round(up, drawn[1]);
    if !snapped.is_finite() {
        return pose;
    }
    TransformCameraPose {
        eye: snapped.as_vec3().to_array(),
        ..pose
    }
}

/// The orthographic Transform cameras with Snap to Pixels, sorted by
/// component ID; none when no camera snaps.
pub fn pixel_snap_cameras(
    scene: &crate::component_scene::ComponentScene,
) -> Option<std::sync::Arc<[std::sync::Arc<str>]>> {
    use crate::component_scene::{CameraView, Component, TransformLens};
    let mut cameras: Vec<std::sync::Arc<str>> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(lens)),
                ..
            } if lens.snap_to_pixels => Some(component.id.as_str().into()),
            _ => None,
        })
        .collect();
    cameras.sort();
    (!cameras.is_empty()).then(|| cameras.into())
}

/// Whether the camera with component ID `camera` is in a sorted list from
/// [`pixel_snap_cameras`].
pub fn snaps_to_pixels(cameras: &[std::sync::Arc<str>], camera: Option<&str>) -> bool {
    camera.is_some_and(|camera| {
        cameras
            .binary_search_by(|entry| entry.as_ref().cmp(camera))
            .is_ok()
    })
}

/// The pose an orbit camera draws with.
pub fn orbit_pose(view: crate::ResolvedPlayerView) -> TransformCameraPose {
    crate::draw_frame::orbit_pose(view)
}

#[cfg(test)]
#[path = "camera_screen_tests.rs"]
mod tests;
