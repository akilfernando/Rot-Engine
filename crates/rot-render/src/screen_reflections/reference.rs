//! The same mirrors on the CPU: where a flat floor must show a point, what a
//! ray through a room of boxes meets, and the shader's march over the depth
//! such a room leaves in a picture.
use super::*;
use glam::{Vec2, Vec3, Vec4Swizzles};

/// A camera and the size of its picture.
#[derive(Clone, Copy)]
pub(super) struct Lens {
    pub view: Mat4,
    pub projection: Mat4,
    pub size: [u32; 2],
}

impl Lens {
    pub fn new(eye: Vec3, target: Vec3, size: [u32; 2]) -> Self {
        let aspect = size[0] as f32 / size[1] as f32;
        Self {
            view: Mat4::look_at_rh(eye, target, Vec3::Y),
            projection: Mat4::perspective_rh(1.0, aspect, 0.1, 200.0),
            size,
        }
    }

    fn pixels(&self) -> Vec2 {
        Vec2::from(self.size.map(|edge| edge as f32))
    }

    /// Where a world point shows, in pixels with y down.
    pub fn pixel(&self, world: Vec3) -> Vec2 {
        let ndc = (self.projection * self.view).project_point3(world);
        Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * self.pixels()
    }

    /// The world ray through a place in the picture.
    pub fn ray(&self, at: Vec2) -> (Vec3, Vec3) {
        let ndc = at / self.pixels() * Vec2::new(2.0, -2.0) + Vec2::new(-1.0, 1.0);
        let back = (self.projection * self.view).inverse();
        let near = back.project_point3(ndc.extend(0.0));
        let far = back.project_point3(ndc.extend(1.0));
        let eye = self.view.inverse().w_axis.xyz();
        let from = if self.projection.w_axis.w == 1.0 {
            near
        } else {
            eye
        };
        (from, (far - near).normalize())
    }

    pub fn eye(&self) -> Vec3 {
        self.view.inverse().w_axis.xyz()
    }
}

/// Where a mirror in the plane through `on` with this normal shows `point`,
/// in pixels: where the point's image behind the mirror stands.
pub(super) fn mirrored_pixel(lens: &Lens, on: Vec3, normal: Vec3, point: Vec3) -> Vec2 {
    lens.pixel(point - normal * (2.0 * (point - on).dot(normal)))
}

/// Boxes by their lowest and highest corners, on a floor at height 0.
pub(super) struct Room(pub Vec<[Vec3; 2]>);

impl Room {
    /// How far a ray goes before it meets something, and which box; `None`
    /// is the floor.
    pub fn meets(&self, from: Vec3, along: Vec3) -> Option<(f32, Option<usize>)> {
        let floor = (-from.y / along.y, None);
        let boxes = self.0.iter().enumerate().map(|(index, [low, high])| {
            let (a, b) = ((*low - from) / along, (*high - from) / along);
            let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
            (if near <= far { near } else { -1.0 }, Some(index))
        });
        std::iter::once(floor)
            .chain(boxes)
            .filter(|(far, _)| *far > 1e-4)
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The distance in front of the camera at each pixel's centre.
    pub fn depth(&self, lens: &Lens) -> Vec<f32> {
        let [width, height] = lens.size;
        (0..width * height)
            .map(|index| {
                let at = Vec2::new((index % width) as f32, (index / width) as f32) + 0.5;
                let (from, along) = lens.ray(at);
                self.meets(from, along).map_or(1e30, |(far, _)| {
                    -lens.view.transform_point3(from + along * far).z
                })
            })
            .collect()
    }
}

/// Where the ray off a pixel's surface starts and which way it goes, as
/// `mirror_leaves` in `surfaces.wgsl` and `trace` in `screen_reflections.wgsl`
/// have it: none where it would lead into the mesh. `normal` is the shaded
/// normal and `face` the mesh's own, all in the view's space.
pub(super) fn leaving(
    packet: &Packet,
    point: Vec3,
    normal: Vec3,
    face: Vec3,
) -> Option<(Vec3, Vec3)> {
    let ortho = packet.counts[3] == 1;
    let look = if ortho {
        Vec3::NEG_Z
    } else {
        point.normalize()
    };
    let ray = look - normal * (2.0 * look.dot(normal));
    if ray.dot(face) * -look.dot(face) < 0.0 {
        return None;
    }
    let away = if ortho { 1.0 } else { -point.z };
    let across = away / (packet.projection[5] * packet.size[1] * 0.5);
    let off = 0.0005 + across.max(-point.z * 0.0005);
    Some((point + normal * off, ray))
}

/// `march` in `screen_reflections.wgsl`, step for step: where the ray from a
/// point in the view's space meets the picture, how far along it, or none.
pub(super) fn march(packet: &Packet, depth: &[f32], start: Vec3, ray: Vec3) -> Option<(Vec2, f32)> {
    let [width, height, near, _] = packet.size;
    let size = Vec2::new(width, height);
    let projection = Mat4::from_cols_array(&packet.projection);
    let [distance, thickness, ..] = packet.look;
    let distance_at = |at: Vec2| {
        let pixel = at.floor().clamp(Vec2::ZERO, size - 1.0);
        depth[pixel.y as usize * width as usize + pixel.x as usize]
    };
    let mut reach = distance;
    if ray.z > 0.0 {
        reach = reach.min((-near - start.z).max(0.0) / ray.z * 0.999);
    }
    let end = start + ray * reach;
    let (clip_start, clip_end) = (projection * start.extend(1.0), projection * end.extend(1.0));
    let w = Vec2::new(1.0 / clip_start.w, 1.0 / clip_end.w);
    let z = Vec2::new(-start.z, -end.z) * w;
    let pixel_of = |ndc: Vec2| Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * size;
    let from = pixel_of(clip_start.xy() * w.x);
    let span = pixel_of(clip_end.xy() * w.y) - from;
    let mut last = 1.0_f32;
    for axis in 0..2 {
        if span[axis].abs() > 1e-6 {
            let edge = if span[axis] > 0.0 { size[axis] } else { 0.0 };
            last = last.min((edge - from[axis]) / span[axis]);
        }
    }
    let pixels = span.abs().max_element() * last;
    if pixels.is_nan() || pixels < 1.0 {
        return None;
    }
    let mix = |pair: Vec2, share: f32| pair.x + (pair.y - pair.x) * share;
    let depth_of = |share: f32| mix(z, share) / mix(w, share);
    let steps = packet.counts[1] as f32;
    let growth = (pixels - steps).max(0.0) / (steps * (steps - 1.0));
    let (mut before, mut before_depth) = (0.0, -start.z);
    for index in 1..=packet.counts[1] {
        let count = index as f32;
        let along = (count * (1.0 + growth * (count - 1.0))).min(pixels);
        let share = along / pixels * last;
        let here = depth_of(share);
        let seen = distance_at(from + span * share);
        if here >= seen && here.min(before_depth) <= seen + thickness {
            let (mut low, mut high) = (before, share);
            for _ in 0..6 {
                let middle = 0.5 * (low + high);
                if depth_of(middle) >= distance_at(from + span * middle) {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            let at = from + span * high;
            if depth_of(low).min(depth_of(high)) <= distance_at(at) + thickness {
                return Some((at, reach * high * w.y / mix(w, high)));
            }
        }
        if along >= pixels {
            break;
        }
        (before, before_depth) = (share, here);
    }
    None
}
