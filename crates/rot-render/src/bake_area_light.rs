//! Area Lights in a lighting bake: the light the picture's shader gives an
//! unshadowed point, times how much of the shape shadow rays reach.
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// Shadow rays to one light from one point, over a grid on its shape.
const GRID: usize = 2;

/// An Area Light as the surface shader reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaLight {
    pub center: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    /// Points back from the light's rays.
    pub axis: Vec3,
    /// Half its width and height, or a disc's radius twice.
    pub half_size: [f32; 2],
    /// Four for a rectangle, sixteen for a disc.
    pub sides: u32,
    pub two_sided: bool,
    /// Colour times intensity over the shape's area.
    pub radiance: Vec3,
    pub inverse_range_sq: f32,
}

impl AreaLight {
    /// Light arriving at `point` times the cosine, where `reaches` says
    /// whether nothing stands between it and a point of the light.
    pub fn arriving(
        &self,
        point: Vec3,
        normal: Vec3,
        turn: [f32; 2],
        mut reaches: impl FnMut(Vec3) -> bool,
    ) -> Vec3 {
        let delta = self.center - point;
        let ahead = delta.dot(self.axis);
        if ahead.abs() < 1e-5 || (ahead < 0.0 && !self.two_sided) {
            return Vec3::ZERO;
        }
        let aside = [delta.dot(self.right), delta.dot(self.up)];
        let outside = if self.sides == 4 {
            (aside[0].abs() - self.half_size[0])
                .max(0.0)
                .hypot((aside[1].abs() - self.half_size[1]).max(0.0))
        } else {
            (aside[0].hypot(aside[1]) - self.half_size[0]).max(0.0)
        };
        let q = ((outside * outside + ahead * ahead) * self.inverse_range_sq).min(1.0);
        let smooth = 1.0 - q * q;
        if smooth <= 0.0 {
            return Vec3::ZERO;
        }
        let ax = self.right * self.half_size[0];
        let ay = self.up * self.half_size[1];
        // Off the surface as the shader is, against rounding in a wall that
        // the light is set into.
        let share = form_factor(delta - normal * 1e-4, ax, ay, self.sides, normal);
        if share <= 0.0 {
            return Vec3::ZERO;
        }
        let (mut seen, mut whole) = (0.0, 0.0);
        for cell in 0..GRID * GRID {
            let u = ((cell % GRID) as f32 + turn[0]) / GRID as f32;
            let v = ((cell / GRID) as f32 + turn[1]) / GRID as f32;
            let [x, y] = if self.sides == 4 {
                [2.0 * u - 1.0, 2.0 * v - 1.0]
            } else {
                let (sin, cos) = (TAU * v).sin_cos();
                [u.sqrt() * cos, u.sqrt() * sin]
            };
            let from_point = delta + ax * x + ay * y;
            let d2 = from_point.length_squared().max(1e-12);
            let weight =
                (from_point.dot(normal) * from_point.dot(self.axis).abs()).max(0.0) / (d2 * d2);
            if weight > 0.0 {
                whole += weight;
                if reaches(self.center + ax * x + ay * y) {
                    seen += weight;
                }
            }
        }
        if whole <= 0.0 {
            // Only a sliver is above the horizon, between the points.
            return Vec3::ZERO;
        }
        self.radiance * (PI * share * smooth * smooth * seen / whole)
    }
}

/// The share of the hemisphere's cosine a flat shape covers: the surface
/// shader's `rot_form_factor`.
fn form_factor(center: Vec3, ax: Vec3, ay: Vec3, sides: u32, normal: Vec3) -> f32 {
    let facing = ax.cross(ay).dot(center);
    let d2 = center.length_squared().max(1e-20);
    if ax.length_squared() + ay.length_squared() < 2.5e-4 * d2 {
        let area = if sides > 4 { PI } else { 4.0 };
        return facing.abs() * area * center.dot(normal).max(0.0) / (d2 * d2 * PI);
    }
    let (mut at, turn) = if sides > 4 {
        ([1.013_002_1, 0.0], [0.923_879_5, 0.382_683_43])
    } else {
        ([1.0, 1.0], [0.0, 1.0])
    };
    let mut sum = 0.0;
    let (mut leaves, mut enters) = (None, None);
    let mut p = center + ax * at[0] + ay * at[1];
    for _ in 0..sides {
        let next = [
            at[0] * turn[0] - at[1] * turn[1],
            at[0] * turn[1] + at[1] * turn[0],
        ];
        let q = center + ax * next[0] + ay * next[1];
        let e = ax * (next[0] - at[0]) + ay * (next[1] - at[1]);
        let (above, after) = (p.dot(normal), q.dot(normal));
        if above >= 0.0 && after >= 0.0 {
            sum += arc(p, q, e, normal);
        } else if above >= 0.0 {
            let t = above / (above - after);
            leaves = Some(p + e * t);
            sum += arc(p, p + e * t, e * t, normal);
        } else if after >= 0.0 {
            let t = above / (above - after);
            enters = Some(p + e * t);
            sum += arc(p + e * t, q, e * (1.0 - t), normal);
        }
        at = next;
        p = q;
    }
    if let (Some(leaves), Some(enters)) = (leaves, enters) {
        sum += arc(leaves, enters, enters - leaves, normal);
    }
    (sum * facing.signum()).max(0.0) / TAU
}

/// The angle between `p` and `q = p + e` along `normal`'s share of their
/// plane's normal.
fn arc(p: Vec3, q: Vec3, e: Vec3, normal: Vec3) -> f32 {
    let turned = p.cross(e);
    let sine = turned.length();
    if sine <= 1e-20 {
        return 0.0;
    }
    sine.atan2(p.dot(q)) * turned.dot(normal) / sine
}

#[cfg(test)]
#[path = "bake_area_light_tests.rs"]
mod tests;
