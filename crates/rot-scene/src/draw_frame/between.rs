//! A picture between two ticks, for a run that draws a Timeline at a rate
//! the game's ticks do not divide into. What moves smoothly is placed
//! between the two ticks; what switches (an object turned on, a light's
//! intensity, a sprite's cell, a text) holds the earlier tick's value until
//! the later one, so it changes at the moment its sound plays.
use super::{HierarchyDraw, SceneDrawFrame};
use crate::draw_frame::CameraBlend;
use crate::{Lighting, ResolvedPlayerView, Transform};
use glam::{DMat4, Mat3, Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

/// A step in one tick up to this many scene units is always motion. A
/// longer one is motion only if the tick before moved a fair part of it;
/// otherwise the object was placed somewhere else and shows no picture on
/// the way.
const PLACED: f32 = 1.0;

/// Whether an object that moved by `step` in this tick, and by `before` in
/// the one before, was placed rather than moved.
fn placed(step: Vec3, before: Option<Vec3>) -> bool {
    let length = step.length();
    length > PLACED && length > PLACED + 4.0 * before.map_or(0.0, Vec3::length)
}

/// The rotation of a matrix without its scale; none for a flat one.
fn rotation(linear: Mat3) -> Option<Quat> {
    let x = linear.x_axis.try_normalize()?;
    let y = (linear.y_axis - x * x.dot(linear.y_axis)).try_normalize()?;
    let z = x.cross(y);
    Some(Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize())
}

/// `alpha` of the way from `from` to `to`: both ends turned to the same
/// orientation on the way, then mixed, so a spin keeps its size.
fn matrix(from: Mat4, to: Mat4, alpha: f32) -> Mat4 {
    if from == to {
        return from;
    }
    let mixed = |a: Mat4, b: Mat4| a + (b - a) * alpha;
    let (a, b) = (Mat3::from_mat4(from), Mat3::from_mat4(to));
    let turn = (a.determinant().abs() > 1e-12)
        .then(|| rotation(b * a.inverse()))
        .flatten()
        .filter(|turn| turn.is_finite());
    let Some(turn) = turn else {
        return mixed(from, to);
    };
    let ahead = Mat3::from_quat(Quat::IDENTITY.slerp(turn, alpha)) * a;
    let back = Mat3::from_quat(Quat::IDENTITY.slerp(turn.inverse(), 1.0 - alpha)) * b;
    let linear = ahead + (back - ahead) * alpha;
    let place = from.w_axis.truncate().lerp(to.w_axis.truncate(), alpha);
    let result = Mat4::from_mat3_translation(linear, place);
    if result.is_finite() {
        result
    } else {
        from
    }
}

fn wrapped(from: f32, to: f32, alpha: f32) -> f32 {
    let turn =
        (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    from + turn * alpha
}

fn mix3(from: [f32; 3], to: [f32; 3], alpha: f32) -> [f32; 3] {
    Vec3::from_array(from)
        .lerp(Vec3::from_array(to), alpha)
        .to_array()
}

/// A light's pose. Its turn is held when the angles jump, as they do where
/// two sets of angles name one direction.
fn pose(from: &Transform, to: &Transform, alpha: f32) -> Transform {
    let near = (0..3).all(|axis| {
        (wrapped(from.rotation[axis], to.rotation[axis], 1.0) - from.rotation[axis]).abs() < 0.5
    });
    Transform {
        translation: mix3(from.translation, to.translation, alpha),
        rotation: if near {
            std::array::from_fn(|axis| wrapped(from.rotation[axis], to.rotation[axis], alpha))
        } else {
            from.rotation
        },
        scale: from.scale,
    }
}

fn orbit(from: ResolvedPlayerView, to: ResolvedPlayerView, alpha: f32) -> ResolvedPlayerView {
    let mix = |a: f32, b: f32| a + (b - a) * alpha;
    ResolvedPlayerView {
        anchor: mix3(from.anchor, to.anchor, alpha),
        yaw: wrapped(from.yaw, to.yaw, alpha),
        pitch: wrapped(from.pitch, to.pitch, alpha),
        distance: mix(from.distance, to.distance),
        vertical_fov_degrees: mix(from.vertical_fov_degrees, to.vertical_fov_degrees),
    }
}

/// Where each of `from`'s drawn rows is in `to`: none when the rows line up.
fn rows(from: &SceneDrawFrame, to: &SceneDrawFrame) -> Option<Vec<Option<usize>>> {
    if Arc::ptr_eq(&from.scene, &to.scene) {
        return None;
    }
    let (a, b) = (&from.scene.objects, &to.scene.objects);
    if a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.id == b.id) {
        return None;
    }
    let mut places = HashMap::with_capacity(b.len());
    for (index, object) in b.iter().enumerate() {
        // Rows that share an ID hold: which is which cannot be told.
        places
            .entry(object.id.as_str())
            .and_modify(|place| *place = None)
            .or_insert(Some(index));
    }
    Some(
        a.iter()
            .map(|object| places.get(object.id.as_str()).copied().flatten())
            .collect(),
    )
}

impl HierarchyDraw {
    /// Place this tick's rows, skins and lights between it and `next`.
    fn towards(
        &self,
        next: &Self,
        before: Option<&Self>,
        rows: Option<&[Option<usize>]>,
        alpha: f32,
    ) -> Self {
        let mut shown = self.clone();
        let mut skins: Option<Vec<Mat4>> = None;
        let matrices = self
            .matrices
            .iter()
            .enumerate()
            .map(|(row, &from)| {
                let at = rows.map_or(Some(row), |rows| rows.get(row).copied().flatten());
                let Some((at, &to)) = at.and_then(|at| Some((at, next.matrices.get(at)?))) else {
                    return from;
                };
                let origin = from.w_axis.truncate();
                let last = before
                    .filter(|_| rows.is_none())
                    .and_then(|before| before.matrices.get(row))
                    .map(|before| origin - before.w_axis.truncate());
                if placed(to.w_axis.truncate() - origin, last) {
                    return from;
                }
                let ((start, count), (to_start, to_count)) =
                    (self.skin_range(row), next.skin_range(at));
                if count != 0 && count == to_count {
                    let (start, to_start) = (start as usize, to_start as usize);
                    let bones = count as usize;
                    if let (Some(from), Some(to)) = (
                        self.skin_matrices.get(start..start + bones),
                        next.skin_matrices.get(to_start..to_start + bones),
                    ) {
                        if from != to {
                            let skins = skins.get_or_insert_with(|| (*self.skin_matrices).clone());
                            for (bone, (&from, &to)) in from.iter().zip(to).enumerate() {
                                skins[start + bone] = matrix(from, to, alpha);
                            }
                        }
                    }
                }
                matrix(from, to, alpha)
            })
            .collect::<Vec<_>>();
        shown.matrices = Arc::new(matrices);
        if let Some(skins) = skins {
            shown.skin_matrices = Arc::new(skins);
        }
        if let (Lighting::Authored { lights, .. }, Lighting::Authored { lights: later, .. }) =
            (self.lighting.as_ref(), next.lighting.as_ref())
        {
            let moved = |id: &String, light: &crate::Light| {
                later
                    .get(id)
                    .filter(|later| later.transform != light.transform)
                    .filter(|later| {
                        let step = Vec3::from_array(later.transform.translation)
                            - Vec3::from_array(light.transform.translation);
                        !placed(step, None)
                    })
                    .map(|later| pose(&light.transform, &later.transform, alpha))
            };
            if lights.iter().any(|(id, light)| moved(id, light).is_some()) {
                let mut lighting = (*self.lighting).clone();
                if let Lighting::Authored { lights, .. } = &mut lighting {
                    for (id, light) in lights {
                        if let Some(moved) = moved(id, light) {
                            light.transform = moved;
                        }
                    }
                }
                shown.lighting = Arc::new(lighting);
            }
        }
        for (light, later) in shown.lights_2d.iter_mut().zip(&next.lights_2d) {
            if light.owner_id == later.owner_id && !placed(later.center - light.center, None) {
                light.center = light.center.lerp(later.center, alpha);
            }
        }
        for (flare, later) in shown.flares.iter_mut().zip(&next.flares) {
            use crate::lens_flare::FlareSource::Place;
            if let (Place(from), Place(to)) = (&mut flare.source, &later.source) {
                if flare.component_id == later.component_id && !placed(*to - *from, None) {
                    *from = from.lerp(*to, alpha);
                }
            }
        }
        if let (Some(from), Some(to)) = (self.player_view, next.player_view) {
            shown.player_view = Some(orbit(from, to, alpha));
        }
        shown
    }
}

impl SceneDrawFrame {
    /// The picture `alpha` of the way from this tick to `next`, the tick
    /// after it. `before` is the tick before this one, to tell an object
    /// that moves fast from one placed somewhere else. 0 is this tick's own
    /// frame, and so is any picture across a change of scene.
    pub fn between(&self, next: &Self, before: Option<&Self>, alpha: f32) -> Self {
        let mut shown = self.clone();
        if alpha <= 0.0 || self.scene.id != next.scene.id {
            return shown;
        }
        let alpha = alpha.min(1.0);
        if next.shader_time >= self.shader_time {
            shown.shader_time += (next.shader_time - self.shader_time) * alpha;
        }
        let rows = rows(self, next);
        if let (Some(from), Some(to)) = (&self.hierarchy, &next.hierarchy) {
            let before = before
                .filter(|before| self::rows(before, self).is_none())
                .and_then(|before| before.hierarchy.as_deref());
            shown.hierarchy = Some(Arc::new(from.towards(to, before, rows.as_deref(), alpha)));
        }
        self.cameras_between(next, before, alpha, &mut shown);
        self.canvases_between(next, alpha, &mut shown);
        shown
    }

    fn cameras_between(&self, next: &Self, before: Option<&Self>, alpha: f32, shown: &mut Self) {
        let eye = |pose: crate::component_scene::TransformCameraPose| Vec3::from_array(pose.eye);
        let same = |id: Option<&super::ActiveCamera>, other: Option<&super::ActiveCamera>| {
            id.map(|camera| &camera.component_id) == other.map(|camera| &camera.component_id)
        };
        let blend = |from, to| CameraBlend::interpolate(from, to, f64::from(alpha));
        if let (Some(from), Some(to), true) = (
            self.transform_camera,
            next.transform_camera,
            same(self.active_camera(), next.active_camera()),
        ) {
            let last = before
                .filter(|before| same(before.active_camera(), self.active_camera()))
                .and_then(|before| before.transform_camera)
                .map(|before| eye(from) - eye(before));
            if !placed(eye(to) - eye(from), last) {
                shown.transform_camera = Some(blend(from, to));
            }
        }
        if let (Some(from), Some(to)) = (&mut shown.camera_blend, &next.camera_blend) {
            if from.started == to.started && from.source_id == to.source_id {
                let from = Arc::make_mut(from);
                from.from = blend(from.from, to.from);
                from.to = blend(from.to, to.to);
            }
        }
        if let (Some(from), Some(to)) = (&mut shown.camera_outputs, &next.camera_outputs) {
            for (from, to) in Arc::make_mut(from).iter_mut().zip(to.iter()) {
                if from.component_id == to.component_id
                    && !placed(eye(to.pose) - eye(from.pose), None)
                {
                    from.pose = blend(from.pose, to.pose);
                }
            }
        }
        if let (Some(from), Some(to)) = (&mut shown.camera_shakes, &next.camera_shakes) {
            for (from, to) in Arc::make_mut(from).iter_mut().zip(to.iter()) {
                if from.id == to.id {
                    let mix = |a: [f64; 3], b: [f64; 3]| {
                        std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * f64::from(alpha))
                    };
                    from.shake.offset = mix(from.shake.offset, to.shake.offset);
                    from.shake.turn = mix(from.shake.turn, to.shake.turn);
                }
            }
        }
    }

    /// Canvases in the world, and elements that follow an object.
    fn canvases_between(&self, next: &Self, alpha: f32, shown: &mut Self) {
        if let (Some(from), Some(to)) = (&mut shown.ui_world, &next.ui_world) {
            if from.objects.len() == to.objects.len() && from.objects != to.objects {
                let world = Arc::make_mut(from);
                let objects = world.objects.iter().zip(to.objects.iter());
                world.objects = objects
                    .map(|(from, to)| match (from, to) {
                        (Some(from), Some(to))
                            if !placed(
                                (to.w_axis.truncate() - from.w_axis.truncate()).as_vec3(),
                                None,
                            ) =>
                        {
                            Some(canvas(*from, *to, alpha))
                        }
                        _ => *from,
                    })
                    .collect();
            }
        }
        if let (Some(from), Some(to)) = (&mut shown.ui_follow, &next.ui_follow) {
            if from.points.len() == to.points.len() {
                for (from, to) in Arc::make_mut(from).points.iter_mut().zip(&to.points) {
                    from.towards(to, alpha);
                }
            }
        }
    }
}

fn canvas(from: DMat4, to: DMat4, alpha: f32) -> DMat4 {
    if from == to {
        return from;
    }
    let place = from
        .w_axis
        .truncate()
        .lerp(to.w_axis.truncate(), f64::from(alpha));
    let mut shown = matrix(from.as_mat4(), to.as_mat4(), alpha).as_dmat4();
    shown.w_axis = place.extend(1.0);
    shown
}

#[cfg(test)]
#[path = "between_tests.rs"]
mod tests;
